pub(crate) mod pages;
use crate::{local_state::*, sessions, workspace::bytes_file};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
pub use pages::history as history_page;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub title: String,
    pub archived: bool,
}
fn labels_path(c: &ResolvedConfig) -> Result<PathBuf> {
    Ok(root(c)?.join("session-labels.json"))
}
pub(crate) fn labels(c: &ResolvedConfig) -> Result<BTreeMap<String, Label>> {
    let p = labels_path(c)?;
    if p.try_exists()? {
        read(&p)
    } else {
        Ok(BTreeMap::new())
    }
}
pub fn select(c: &ResolvedConfig, selector: &str) -> Result<sessions::Session> {
    if selector != "last" {
        return sessions::select(&c.home, &c.cwd, selector);
    }
    let sessions = sessions::list(&c.home, &c.cwd)?;
    if sessions.is_empty() {
        bail!("session_not_found: no matching conversation")
    }
    let labels = labels(c)?;
    sessions
        .into_iter()
        .find(|s| !labels.get(&s.id).is_some_and(|l| l.archived))
        .context("session_not_found: no active conversation")
}
pub fn manage(c: &ResolvedConfig, op: &str, selector: &str, text: &str) -> Result<Value> {
    let list = sessions::list(&c.home, &c.cwd)?;
    let root = root(c)?;
    let _lock = lock(&root, "session-labels")?;
    let mut labels = labels(c)?;
    let s = if selector == "last" {
        list.iter()
            .find(|s| !labels.get(&s.id).is_some_and(|l| l.archived))
    } else {
        list.iter().find(|s| s.id == selector)
    }
    .context("session_not_found")?;
    let label = labels.entry(s.id.clone()).or_default();
    match op {
        "rename" => {
            ensure!(
                !text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control),
                "invalid title"
            );
            label.title = text.into();
        }
        "archive" => label.archived = true,
        "restore" => label.archived = false,
        _ => bail!("unknown session operation"),
    }
    let out = json!({"id":s.id,"label":label});
    save(&labels_path(c)?, &labels)?;
    Ok(out)
}
pub fn query(
    c: &ResolvedConfig,
    search: &str,
    archived: bool,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    query_checked(c, search, archived, offset, limit, &|| Ok(()))
}
pub(crate) fn query_checked(
    c: &ResolvedConfig,
    search: &str,
    archived: bool,
    offset: usize,
    limit: usize,
    guard: &dyn Fn() -> Result<()>,
) -> Result<Value> {
    let sessions = sessions::list(&c.home, &c.cwd)?;
    if sessions.is_empty() {
        return Ok(json!([]));
    }
    let labels = labels(c)?;
    let search = search.to_lowercase();
    let mut result = Vec::new();
    let mut skip = offset;
    for s in sessions {
        guard()?;
        if result.len() >= limit.min(1000) {
            break;
        }
        let label = labels.get(&s.id);
        if label.is_some_and(|l| l.archived) != archived {
            continue;
        }
        let title = label.map_or("", |l| l.title.as_str());
        if !redact(title).to_lowercase().contains(&search)
            && !s.id.contains(&search)
            && !pages::has_text(&s.path, &search, guard)?
        {
            continue;
        }
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let mut row = serde_json::to_value(s)?;
        row["title"] = json!(redact(title));
        row["archived"] = json!(archived);
        result.push(row);
    }
    Ok(Value::Array(result))
}
pub fn inspect_bundle(v: &Value) -> Result<Value> {
    if v["schema_version"] == 2 {
        return crate::recovery::portable::inspect(v);
    }
    ensure!(
        v["schema_version"] == 1 && v["kind"] == "codeagent_session_transcript",
        "unsupported session export"
    );
    ensure!(
        v.as_object().is_some_and(|o| o.keys().all(|k| [
            "schema_version",
            "kind",
            "id",
            "messages"
        ]
        .contains(&k.as_str()))),
        "unknown export field"
    );
    let id = v["id"].as_str().context("missing session ID")?;
    uuid::Uuid::parse_str(id)?;
    let rows = v["messages"].as_array().context("missing messages")?;
    ensure!(
        rows.iter()
            .all(|v| v.as_object().is_some_and(|o| o.len() == 2)
                && matches!(v["role"].as_str(), Some("user" | "assistant"))
                && v["text"].is_string()),
        "invalid message"
    );
    let messages: Vec<_> = rows
        .iter()
        .map(|r| json!({"role":r["role"],"text":redact(r["text"].as_str().unwrap_or(""))}))
        .collect();
    Ok(
        json!({"schema_version":1,"id":id,"messages":rows.len(),"preview_only":true,"preview":{"messages":messages}}),
    )
}
pub(crate) fn title(path: &std::path::Path) -> Result<String> {
    use std::io::{BufRead, BufReader, Read};
    clean_leaf(path)?;
    let mut reader =
        BufReader::new(crate::workspace::checked::open(path, usize::MAX)?).take(1 << 20);
    let mut line = String::new();
    while reader.read_line(&mut line)? > 0 {
        if let Ok(r) = serde_json::from_str::<Value>(&line)
            && let Some(("user", t)) = message(&r)
        {
            return Ok(redact(&t)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(70)
                .collect());
        }
        line.clear();
    }
    Ok(String::new())
}
pub(crate) fn message(r: &Value) -> Option<(&'static str, String)> {
    if r["type"] != "event_msg" {
        return None;
    }
    let payload = &r["payload"];
    let role = match payload["type"].as_str()? {
        "user_message" => "user",
        "agent_message" => "assistant",
        "item_completed" => {
            let item = &payload["item"];
            let role = match item["type"].as_str()? {
                "UserMessage" => "user",
                "AgentMessage" => "assistant",
                _ => return None,
            };
            let parts = item["content"]
                .as_array()?
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>();
            if parts.is_empty() {
                return None;
            }
            return Some((role, parts.join("\n")));
        }
        _ => return None,
    };
    Some((role, payload["message"].as_str()?.to_owned()))
}
/// Recover only prior user-authored input from recent, non-archived sessions.
/// No second log is created. Omit incomplete, sensitive or oversized entries.
pub fn input_history(c: &ResolvedConfig) -> Result<Vec<String>> {
    read_enabled(c)?;
    let names = labels(c)?;
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut total = 0;
    let mut used = 0;
    for session in sessions::list(&c.home, &c.cwd)?
        .into_iter()
        .filter(|s| !names.get(&s.id).is_some_and(|l| l.archived))
        .take(16)
    {
        if used >= 32 << 20 || rows.len() >= 150 {
            break;
        }
        let Ok(bytes) = bytes_file(&session.path, (32 << 20) - used) else {
            continue;
        };
        used += bytes.len();
        for line in bytes.rsplit(|b| *b == b'\n') {
            if line.len() > 96 << 10 {
                continue;
            }
            let Ok(r) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let Some(("user", text)) = message(&r) else {
                continue;
            };
            if text.len() > 16 << 10
                || text.trim().is_empty()
                || text.trim_start().starts_with('/')
                || text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
                || crate::memory::sensitive("prompt", &text)
                || !seen.insert(digest(text.as_bytes()))
            {
                continue;
            }
            total += text.len();
            if total > 256 << 10 || rows.len() >= 150 {
                break;
            }
            rows.push(text.replace("\r\n", "\n"));
        }
    }
    rows.reverse();
    Ok(rows)
}

pub fn transcript(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    pages::history(c, selector, &Value::Null)
}

pub fn timeline(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    pages::history(c, selector, &json!({"timeline":true}))
}

pub(crate) fn redact(text: &str) -> String {
    static SECRET: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)(?:-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
            r"|(?:https?|ssh|postgres(?:ql)?|mysql|redis|mongodb(?:\+srv)?)://[^\s/@]+:[^\s/@]+@",
            r"|(?:bearer|basic)\s+[a-z0-9_.+/=-]{6,}|(?:github_pat_|gh[oprsu]_|xox[baprs]-|sk-)[a-z0-9_-]{8,}",
            r#"|(?:api[_-]?key|password|secret|token|passwd|access[_-]?key)["']?\s*[:=]\s*(?:"[^"\n]*"|'[^'\n]*'|[^\s,}]+))"#
        )).unwrap()
    });
    SECRET.replace_all(text, "[redacted]").into()
}
pub fn metrics(c: &ResolvedConfig) -> Result<Value> {
    let mut records = Vec::new();
    for session in sessions::list(&c.home, &c.cwd)? {
        for line in std::str::from_utf8(&bytes_file(&session.path, 32 << 20)?)?.lines() {
            let v: Value = serde_json::from_str(line)?;
            if v["type"] == "event_msg"
                && v["payload"]["type"] == "token_count"
                && v["payload"]["info"].is_object()
            {
                records.push(json!({"thread_id":session.id,"timestamp":v["timestamp"],"usage":v["payload"]["info"],"cost":null}));
            }
        }
    }
    Ok(json!({"version":1,"samples":records,"cost":null}))
}
pub fn backup(c: &ResolvedConfig, restore: Option<&str>) -> Result<Value> {
    let root = root(c)?;
    let _lock = lock(&root, "session-labels")?;
    let labels = labels_path(c)?;
    let backups = directory(&root, "backups")?;
    if let Some(id) = restore {
        ensure!(valid_key(id), "invalid backup id");
        let item: Artifact = read(&backups.join(format!("{id}.json")))?;
        ensure!(item.sha256 == id, "backup manifest mismatch");
        let data = get(&root, &item)?;
        let map: BTreeMap<String, Label> = serde_json::from_slice(&data)?;
        save(&labels, &map)?;
        return Ok(json!({"restored":id,"scope":"session_labels"}));
    }
    let data = serde_json::to_vec(&self::labels(c)?)?;
    let item = put(&root, &data)?;
    save(&backups.join(format!("{}.json", item.sha256)), &item)?;
    Ok(json!({"backup":item.sha256,"scope":"session_labels"}))
}
pub fn audit(c: &ResolvedConfig) -> Result<Value> {
    let mut events = Vec::new();
    for session in sessions::list(&c.home, &c.cwd)? {
        for line in std::str::from_utf8(&bytes_file(&session.path, 32 << 20)?)?.lines() {
            let v: Value = serde_json::from_str(line)?;
            if v["type"] == "event_msg" {
                events.push(json!({"thread_id":session.id,"timestamp":v["timestamp"],"event":v["payload"]["type"]}));
            }
        }
    }
    Ok(json!({"schema_version":1,"events":events}))
}
pub fn exported_input(path: &std::path::Path) -> Result<Value> {
    read(path)
}
pub(crate) fn poll_file(path: &std::path::Path) -> Result<Option<Value>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let data = read(path)?;
    fs::remove_file(path)?;
    Ok(Some(data))
}
