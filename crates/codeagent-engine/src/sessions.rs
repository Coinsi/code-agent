use crate::workspace::redirected;
use anyhow::{Context, Result, bail, ensure};
use codex_core_api::{EventMsg, InitialHistory, ThreadId};
use codex_history::RolloutItem;
use codex_rollout::{ResumedHistory, RolloutRecorder};
use serde::Serialize;
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub enum SessionAction {
    #[default]
    New,
    Resume(String),
    Fork(String),
    ForkAfter(String, usize),
}
impl SessionAction {
    pub(crate) fn fork_after(&self) -> Option<usize> {
        if let Self::ForkAfter(_, n) = self {
            Some(*n)
        } else {
            None
        }
    }
}

#[derive(Serialize, Clone)]
pub struct Session {
    pub id: String,
    pub cwd: PathBuf,
    pub path: PathBuf,
    pub modified_ms: u128,
}

pub fn files(root: &Path, output: &mut Vec<PathBuf>) -> Result<()> {
    let meta = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_dir() && !redirected(&meta),
        "unsafe_state_path: redirected history directory"
    );
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path)?;
        if redirected(&meta) {
            continue;
        }
        if meta.is_dir() {
            files(&path, output)?;
        } else if meta.is_file() && path.extension().is_some_and(|x| x == "jsonl") {
            output.push(path);
        }
    }
    Ok(())
}

pub(crate) fn roots(home: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    if let Some(engine) = crate::existing_engine_home(home)? {
        files(&engine.join("sessions"), &mut paths)?;
    }
    Ok(paths)
}

pub(crate) fn inspect(path: &Path, cwd: &Path) -> Result<Option<Session>> {
    let file = crate::workspace::checked::open(path, usize::MAX)?;
    let mut first = Vec::new();
    BufReader::new(&file)
        .take(2 << 20)
        .read_until(b'\n', &mut first)?;
    #[derive(serde::Deserialize)]
    struct Meta {
        id: String,
        cwd: PathBuf,
        source: String,
        model_provider: String,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        r#type: String,
        payload: Meta,
    }
    let Ok(line) = serde_json::from_slice::<Entry>(&first) else {
        return Ok(None);
    };
    let meta = line.payload;
    if line.r#type != "session_meta" || meta.source != "exec" || meta.model_provider != "codeagent"
    {
        return Ok(None);
    }
    if !meta.cwd.is_absolute()
        || dunce::simplified(&meta.cwd) != dunce::simplified(cwd)
        || ThreadId::from_string(&meta.id).is_err()
    {
        return Ok(None);
    }
    let modified_ms = file
        .metadata()?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    Ok(Some(Session {
        id: meta.id,
        cwd: cwd.into(),
        path: path.into(),
        modified_ms,
    }))
}

pub(crate) fn order(rows: &mut [Session]) {
    rows.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| b.id.cmp(&a.id))
    });
}

pub fn list(home: &Path, cwd: &Path) -> Result<Vec<Session>> {
    let mut sessions = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for path in roots(home)? {
        if let Some(s) = inspect(&path, cwd)? {
            ensure!(
                ids.insert(s.id.clone()),
                "ambiguous_session: duplicate thread ID"
            );
            sessions.push(s);
        }
    }
    order(&mut sessions);
    Ok(sessions)
}

pub fn select(home: &Path, cwd: &Path, selector: &str) -> Result<Session> {
    if selector != "last" {
        ThreadId::from_string(selector)
            .context("invalid_session: expected a thread UUID or last")?;
        let suffix = format!("-{selector}.jsonl");
        let mut matches = roots(home)?.into_iter().filter(|path| {
            path.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("rollout-") && s.ends_with(&suffix))
        });
        if let Some(path) = matches.next() {
            ensure!(
                matches.next().is_none(),
                "ambiguous_session: duplicate thread ID"
            );
            let s = inspect(&path, cwd)?.context(
                "session_not_found: session belongs to another workspace or is unavailable",
            )?;
            ensure!(
                s.id == selector,
                "invalid_session: metadata and filename do not match"
            );
            return Ok(s);
        }
    }
    list(home, cwd)?
        .into_iter()
        .find(|s| selector == "last" || s.id == selector)
        .context("session_not_found: no matching CodeAgent session in this working directory")
}

pub fn lock(engine: &Path, id: ThreadId) -> Result<fs::File> {
    let dir = engine.join("locks");
    fs::create_dir_all(&dir)?;
    ensure!(
        !redirected(&fs::symlink_metadata(&dir)?),
        "unsafe_state_path: redirected lock directory"
    );
    let path = dir.join(id.to_string());
    if let Ok(m) = fs::symlink_metadata(&path) {
        ensure!(
            m.is_file() && !redirected(&m),
            "unsafe_state_path: invalid lock file"
        );
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.try_lock()
        .context("session_busy: another CodeAgent process owns this session")?;
    Ok(file)
}

/// Inspect only the requested timeline, after a fork cut and the last
/// compaction. Do not silently remove pixels when switching to a text model.
pub(crate) fn has_images(state: &InitialHistory) -> bool {
    use codex_protocol::models::{
        ContentItem, FunctionCallOutputBody, FunctionCallOutputContentItem, ResponseItem,
    };
    fn present(item: &ResponseItem) -> bool {
        match item {
            ResponseItem::Message { content, .. } => content
                .iter()
                .any(|p| matches!(p, ContentItem::InputImage { .. })),
            ResponseItem::FunctionCallOutput { output, .. }
            | ResponseItem::CustomToolCallOutput { output, .. } => {
                matches!(&output.body, FunctionCallOutputBody::ContentItems(parts) if parts.iter().any(|p| matches!(p, FunctionCallOutputContentItem::InputImage{..})))
            }
            _ => false,
        }
    }
    if let InitialHistory::Resumed(h) = state {
        for item in h.history.iter().rev() {
            match item {
                RolloutItem::ResponseItem(row) if present(&row.item) => return true,
                RolloutItem::Compacted(rollup) => {
                    if let Some(rows) = &rollup.replacement_history {
                        return rows.iter().any(|row| present(&row.item));
                    }
                }
                _ => {}
            }
        }
    }
    false
}
pub(crate) async fn model_history(
    session: &Session,
    fork: bool,
    after: Option<usize>,
    notes: &mut crate::memory::history::Filter,
) -> Result<InitialHistory> {
    let mut state = history(session, fork, after).await?;
    if let InitialHistory::Resumed(h) = &mut state {
        let items = Arc::get_mut(&mut h.history).context("unexpected shared rollout")?;
        notes.historical(items);
        h.history_revision = None;
    }
    Ok(state)
}
pub async fn history(
    session: &Session,
    fork: bool,
    after: Option<usize>,
) -> Result<InitialHistory> {
    ensure!(
        session.path.metadata()?.len() <= 256 << 20,
        "invalid_session: rollout exceeds supported size"
    );
    let (mut items, id, errors) = RolloutRecorder::load_rollout_items(&session.path).await?;
    let id = id.context("invalid_session: no session metadata")?;
    ensure!(
        errors == 0 && id.to_string() == session.id,
        "invalid_session: corrupt or mismatched rollout"
    );
    let mut running = false;
    let mut user = false;
    let mut completed = 0usize;
    let mut cut = None;
    for (i, item) in items.iter().enumerate() {
        match item {
            RolloutItem::EventMsg(EventMsg::TurnStarted(_)) => {
                running = true;
                user = false;
            }
            RolloutItem::EventMsg(EventMsg::UserMessage(_)) => user = true,
            RolloutItem::EventMsg(EventMsg::ItemCompleted(e))
                if matches!(e.item, codex_protocol::items::TurnItem::UserMessage(_)) =>
            {
                user = true
            }
            RolloutItem::EventMsg(EventMsg::TurnComplete(e)) => {
                if user && e.error.is_none() {
                    completed += 1;
                    if after == Some(completed) {
                        cut = Some(i + 1);
                        break;
                    }
                }
                running = false;
                user = false;
            }
            RolloutItem::EventMsg(EventMsg::TurnAborted(_)) => {
                running = false;
                user = false;
            }
            _ => (),
        }
    }
    if after.is_some() {
        ensure!(fork, "invalid fork");
        items.truncate(
            cut.context("invalid_fork_point: choose a completed user turn starting at 1")?,
        );
    }
    if running && !fork {
        bail!("unfinished_session: fork the committed history to continue safely");
    }
    Ok(InitialHistory::Resumed(ResumedHistory {
        conversation_id: id,
        history: Arc::new(items),
        history_revision: None,
        rollout_path: Some(session.path.clone()),
    }))
}
