//! Per-workbench sidebar hints. Files remain authoritative for selection,
//! content and resumption. The cache is bounded, private and rebuildable.
use crate::{session_ops, sessions, workspace};
use anyhow::{Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::SystemTime,
};

#[derive(Clone, Default)]
pub(super) struct Sidebar(Arc<Mutex<HashMap<PathBuf, Entry>>>);
#[derive(Clone)]
struct Entry {
    stamp: Stamp,
    session: Option<sessions::Session>,
    title: Option<String>,
}
#[derive(PartialEq, Clone)]
struct Stamp {
    size: u64,
    changed: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64, u64),
}
impl Stamp {
    fn from(m: &fs::Metadata) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: m.len(),
            changed: m.modified()?,
            created: m.created().ok(),
            #[cfg(unix)]
            identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.nlink()),
        })
    }
}
struct Candidate {
    session: sessions::Session,
    title: Option<String>,
    stamp: Stamp,
}

impl Sidebar {
    fn list(&self, c: &ResolvedConfig) -> Result<Vec<Candidate>> {
        let Some(engine) = crate::existing_engine_home(&c.home)? else {
            return Ok(Vec::new());
        };
        let mut dirs = vec![(engine.join("sessions"), 0)];
        let mut rows = Vec::new();
        let mut observed = HashSet::new();
        let mut ids = HashSet::new();
        while let Some((dir, depth)) = dirs.pop() {
            ensure!(depth < 12, "invalid_session: unexpected folder depth");
            let meta = match fs::symlink_metadata(&dir) {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            ensure!(
                meta.is_dir() && !workspace::redirected(&meta),
                "unsafe_state_path: redirected session folder"
            );
            for item in fs::read_dir(&dir)? {
                let item = item?;
                let m = item.metadata()?;
                if workspace::redirected(&m) {
                    continue;
                }
                let path = item.path();
                if m.is_dir() {
                    dirs.push((path, depth + 1));
                    continue;
                }
                if !m.is_file() || path.extension().is_none_or(|s| s != "jsonl") {
                    continue;
                }
                let stamp = Stamp::from(&m)?;
                observed.insert(path.clone());
                let cached = self
                    .0
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&path)
                    .filter(|e| e.stamp == stamp)
                    .cloned();
                let entry = if let Some(entry) = cached {
                    entry
                } else {
                    let s = sessions::inspect(&path, &c.cwd)?;
                    let entry = Entry {
                        stamp: stamp.clone(),
                        session: s,
                        title: None,
                    };
                    let mut map = self.0.lock().unwrap_or_else(|p| p.into_inner());
                    if map.len() < 8192 || map.contains_key(&path) {
                        map.insert(path, entry.clone());
                    }
                    entry
                };
                if let Some(session) = entry.session {
                    ensure!(
                        ids.insert(session.id.clone()),
                        "ambiguous_session: duplicate thread ID"
                    );
                    rows.push(Candidate {
                        session,
                        title: entry.title,
                        stamp,
                    });
                }
            }
        }
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|p, _| observed.contains(p));
        rows.sort_by(|a, b| {
            b.session
                .modified_ms
                .cmp(&a.session.modified_ms)
                .then_with(|| b.session.id.cmp(&a.session.id))
        });
        Ok(rows)
    }
    pub(super) fn query(&self, c: &ResolvedConfig, p: &Value) -> Result<Value> {
        let offset = p["offset"].as_u64().unwrap_or(0) as usize;
        let limit = p["limit"].as_u64().unwrap_or(100).min(200) as usize;
        let query = p["query"].as_str().unwrap_or("").to_lowercase();
        ensure!(
            query.len() <= 4096 && limit > 0,
            "invalid_page: check search length and page size"
        );
        let archived = p["archived"] == true;
        let mut result = Vec::new();
        let mut seen = 0;
        let rows = self.list(c)?;
        if rows.is_empty() {
            return Ok(json!([]));
        }
        let labels = session_ops::labels(c)?;
        for row in rows {
            let s = &row.session;
            let label = labels.get(&s.id);
            if label.is_some_and(|l| l.archived) != archived {
                continue;
            }
            let title = label.map(|l| l.title.as_str()).unwrap_or("");
            if !session_ops::redact(title).to_lowercase().contains(&query)
                && !s.id.contains(&query)
                && !session_ops::pages::has_text(&s.path, &query, &|| Ok(()))?
            {
                continue;
            }
            seen += 1;
            if seen <= offset {
                continue;
            }
            let title = if !title.is_empty() {
                session_ops::redact(title)
            } else if let Some(hint) = row.title {
                hint
            } else {
                let text = session_ops::title(&s.path).unwrap_or_default();
                if let Some(entry) = self
                    .0
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get_mut(&s.path)
                    && entry.stamp == row.stamp
                    && !text.is_empty()
                {
                    entry.title = Some(text.clone());
                }
                text
            };
            result.push(json!({"id":s.id,"cwd":s.cwd,"modified_ms":s.modified_ms,"title":title,"archived":archived}));
            if result.len() == limit {
                break;
            }
        }
        Ok(Value::Array(result))
    }
}
