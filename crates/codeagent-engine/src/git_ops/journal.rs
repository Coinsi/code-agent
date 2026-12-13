//! Durable receipts for the exact point where an explicit worktree edit
//! crosses into Git. The caller holds the primary workspace write lease.
//! Never infer success from a matching commit alone or retry a crashed write.
use super::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: Uuid,
    worktree: String,
    action: String,
    started_ms: i64,
    state: String,
    base: Option<String>,
    observed: Option<String>,
    finished_ms: Option<i64>,
}
fn log(root: &Path) -> Result<PathBuf> {
    let path = root.join("worktree-receipts.json");
    clean_leaf(&path)?;
    Ok(path)
}
fn entries(root: &Path) -> Result<Vec<Entry>> {
    let path = log(root)?;
    let rows: Vec<Entry> = if path.try_exists()? {
        read(&path)?
    } else {
        Vec::new()
    };
    ensure!(
        rows.len() <= 64
            && rows.iter().all(|r| valid_key(&r.worktree)
                && matches!(
                    r.action.as_str(),
                    "create" | "commit" | "stage" | "merge" | "sync" | "remove"
                )
                && matches!(
                    r.state.as_str(),
                    "outcome_unknown"
                        | "applied"
                        | "git_failed"
                        | "conflicted"
                        | "reviewed_applied"
                        | "reviewed_absent"
                        | "reviewed_partial"
                )
                && (r.state == "outcome_unknown") == r.finished_ms.is_none()
                && [r.observed.as_deref(), r.base.as_deref()]
                    .into_iter()
                    .flatten()
                    .all(commit)),
        "worktree_receipt_corrupt: review the private journal"
    );
    Ok(rows)
}
fn commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
pub(super) fn list(root: &Path) -> Result<Value> {
    let data = entries(root)?;
    Ok(
        json!({"review_required":data.iter().any(|e|e.finished_ms.is_none()),"automatically_replayed":false,"entries":data}),
    )
}
pub(super) fn review(root: &Path, id: &str, outcome: Option<&str>) -> Result<Value> {
    let id = Uuid::parse_str(id).context("invalid receipt ID")?;
    let mut rows = entries(root)?;
    let entry = rows
        .iter_mut()
        .find(|r| r.id == id && r.finished_ms.is_none())
        .context("stale_decision: reload worktree receipts")?;
    entry.state = match outcome {
        Some("applied") => "reviewed_applied",
        Some("not-applied") => "reviewed_absent",
        Some("partial") => "reviewed_partial",
        _ => bail!(
            "invalid_outcome: inspect the working copy and choose applied, not-applied or partial"
        ),
    }
    .into();
    entry.finished_ms = Some(chrono::Utc::now().timestamp_millis());
    let response = json!({"entry":entry,"automatically_replayed":false});
    save(&log(root)?, &rows)?;
    Ok(response)
}
pub(super) fn ready(root: &Path) -> Result<()> {
    if let Some(e) = entries(root)?.iter().find(|e| e.finished_ms.is_none()) {
        bail!(
            "outcome_unknown: worktree {} operation {} stopped before confirmation. Inspect both checkouts, then run worktree acknowledge {} applied|not-applied|partial",
            e.worktree,
            e.action,
            e.id
        )
    }
    Ok(())
}

pub(super) struct Receipt {
    rows: Vec<Entry>,
    path: PathBuf,
}
impl Receipt {
    pub(super) fn start(root: &Path, name: &str, action: &str, base: Option<&str>) -> Result<Self> {
        ready(root)?;
        ensure!(base.is_none_or(commit), "invalid initial Git revision");
        let mut rows = entries(root)?;
        ensure!(
            rows.iter().all(|e| e.finished_ms.is_some()),
            "outcome_unknown: review worktree receipts"
        );
        rows.truncate(63);
        rows.insert(
            0,
            Entry {
                id: Uuid::new_v4(),
                worktree: name.to_owned(),
                action: action.into(),
                started_ms: chrono::Utc::now().timestamp_millis(),
                state: "outcome_unknown".into(),
                base: base.map(str::to_owned),
                observed: None,
                finished_ms: None,
            },
        );
        let path = log(root)?;
        save(&path, &rows)?;
        Ok(Self { rows, path })
    }
    fn uncertain(&self) -> String {
        format!(
            "outcome_unknown: no verified final result. Inspect worktree receipts for {} before retrying",
            self.rows[0].id
        )
    }
    pub(super) async fn run(&mut self, dir: &Path, args: &[&str]) -> Result<(i32, String)> {
        let (code, _, err) = super::git_process(dir, args, true)
            .await
            .with_context(|| self.uncertain())?;
        if code != 0 && self.rows[0].action != "sync" {
            // Even exit 128 can mean that a branch or checkout was already
            // created. Only the operator can distinguish a partial result.
            bail!(
                "{}: git_error ({code}): {}",
                self.uncertain(),
                err.chars().take(2048).collect::<String>()
            )
        }
        Ok((code, err))
    }
    pub(super) async fn head(&self, dir: &Path) -> Result<String> {
        sync::head(dir).await.with_context(|| self.uncertain())
    }
    pub(super) fn complete(&mut self, state: &str, observed: Option<&str>) -> Result<()> {
        ensure!(observed.is_none_or(commit), "{}", self.uncertain());
        let row = &mut self.rows[0];
        row.state = state.to_owned();
        row.finished_ms = Some(chrono::Utc::now().timestamp_millis());
        row.observed = observed.map(str::to_owned);
        save(&self.path, &self.rows).with_context(|| self.uncertain())
    }
}
