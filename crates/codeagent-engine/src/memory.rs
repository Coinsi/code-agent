//! Versioned, workspace-local notes. Model recall never includes stale, expired
//! or unreadable sources. The operator can still inspect and correct the record.
pub mod backups;
pub(crate) mod history;
use crate::{
    local_state::*,
    session_ops::redact,
    workspace::{bytes_file, checked_path, redirected},
};
use anyhow::{Context, Result, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default, deny_unknown_fields)]
struct Note {
    value: String,
    updated_ms: i64,
    origin: String,
    thread_id: Option<String>,
    source: Option<PathBuf>,
    sha256: Option<String>,
    expires_utc: Option<i64>,
    pinned: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u64,
    #[serde(deserialize_with = "unique_entries")]
    notes: BTreeMap<String, Note>,
}

// Never silently collapse repeated keys while upgrading or rewriting a store.
fn unique_entries<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct Entries<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Entries<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("project memory with unique keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, T>()? {
                if result.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate project memory key"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Entries(std::marker::PhantomData))
}
impl Default for Store {
    fn default() -> Self {
        Self {
            version: 2,
            notes: BTreeMap::new(),
        }
    }
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Metadata {
    pub pinned: bool,
    pub source: Option<PathBuf>,
    pub source_sha256: Option<String>,
    pub expires_utc: Option<i64>,
}
fn path(c: &ResolvedConfig) -> Result<Option<PathBuf>> {
    ensure!(c.config.features.memory, "feature_disabled: memory");
    let Some(engine) = crate::existing_engine_home(&c.home)? else {
        return Ok(None);
    };
    let dir = engine.join("project-memory");
    if !dir.try_exists()? {
        return Ok(None);
    }
    ensure!(
        !redirected(&fs::symlink_metadata(&dir)?) && dir.is_dir(),
        "unsafe_state_path: project memory directory"
    );
    let file = dir.join(format!(
        "{}.json",
        digest(c.cwd.as_os_str().as_encoded_bytes())
    ));
    clean_leaf(&file)?;
    Ok(Some(file))
}
fn load(c: &ResolvedConfig) -> Result<Store> {
    let Some(p) = path(c)? else {
        return Ok(Store::default());
    };
    if !p.try_exists()? {
        return Ok(Store::default());
    }
    decode(&bytes_file(&p, 256 << 10)?).map(|(store, _)| store)
}
fn decode(raw: &[u8]) -> Result<(Store, u8)> {
    let v: Value = serde_json::from_slice(raw).context("invalid stored memory")?;
    let legacy = !v["version"].is_number();
    let store = if !legacy {
        serde_json::from_slice::<Store>(raw).context("invalid memory schema")?
    } else {
        let entries: BTreeMap<String, String> =
            unique_entries(&mut serde_json::Deserializer::from_slice(raw))
                .context("invalid legacy memory")?;
        Store {
            version: 2,
            notes: entries
                .into_iter()
                .map(|(k, value)| {
                    (
                        k,
                        Note {
                            value,
                            origin: "legacy".into(),
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        }
    };
    ensure!(
        store.version == 2 && store.notes.len() <= 64,
        "invalid memory version or entry count"
    );
    Ok((store, if legacy { 1 } else { 2 }))
}
fn source_hash(c: &ResolvedConfig, source: &Path) -> Result<String> {
    read_enabled(c)?;
    let p = checked_path(&c.cwd, source, Some(&c.home))?;
    c.config.policy.check(p.strip_prefix(&c.cwd)?)?;
    Ok(digest(&bytes_file(&p, 1 << 20)?))
}
pub(crate) fn sensitive(key: &str, v: &str) -> bool {
    static EXTRA: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----|(?:gh[pousr]_|github_pat_|xox[bpa]-)[a-z0-9_-]{12,}|https?://[^/\s@]+:[^/\s@]+@").unwrap()
    });
    let text = format!("{key}={v}");
    EXTRA.is_match(&text) || redact(&text) != text
}
fn state(c: &ResolvedConfig, k: &str, n: &Note) -> &'static str {
    if sensitive(k, &n.value) {
        return "sensitive";
    }
    if n.expires_utc
        .is_some_and(|t| t <= chrono::Utc::now().timestamp())
    {
        return "expired";
    }
    if let Some(source) = &n.source {
        return match source_hash(c, source) {
            Err(_) => "unavailable",
            Ok(hash) if n.sha256.as_deref() != Some(hash.as_str()) => "stale",
            Ok(_) => "active",
        };
    }
    "active"
}
fn revision(n: &Note) -> Result<String> {
    Ok(digest(&serde_json::to_vec(n)?))
}
pub fn list(c: &ResolvedConfig) -> Result<BTreeMap<String, String>> {
    Ok(load(c)?
        .notes
        .into_iter()
        .map(|(k, n)| {
            let v = if sensitive(&k, &n.value) {
                "[redacted]".into()
            } else {
                n.value
            };
            (k, v)
        })
        .collect())
}
pub fn inspect(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for (k, n) in load(c)?.notes {
        let mut row = json!(n);
        row["key"] = json!(k);
        row["status"] = json!(state(c, &k, &n));
        row["revision"] = json!(revision(&n)?);
        if row["status"] == "sensitive" {
            row["value"] = json!("[redacted]");
        }
        rows.push(row);
    }
    rows.sort_by_key(|n| std::cmp::Reverse((n["pinned"] == true, n["updated_ms"].as_i64())));
    Ok(json!(rows))
}

pub fn update(c: &ResolvedConfig, key: &str, value: Option<&str>) -> Result<()> {
    edit(c, key, value, None, None, None, None)
}
pub fn set(c: &ResolvedConfig, key: &str, value: &str, metadata: Metadata) -> Result<()> {
    edit(c, key, Some(value), None, None, Some(metadata), None)
}
pub fn compare_update(c: &ResolvedConfig, params: &Value, forget: bool) -> Result<()> {
    let meta = params
        .get("metadata")
        .map(|v| serde_json::from_value::<Metadata>(v.clone()))
        .transpose()?;
    let value = if forget {
        None
    } else {
        Some(argument(params, "value")?)
    };
    edit(
        c,
        argument(params, "key")?,
        value,
        Some(params["previous"].as_str()),
        params["revision"].as_str(),
        meta,
        None,
    )
}

fn locked(c: &ResolvedConfig) -> Result<(PathBuf, fs::File)> {
    ensure!(c.config.features.memory, "feature_disabled: memory");
    let engine = crate::prepare_engine_home(&c.home)?;
    directory(&engine, "project-memory")?;
    let path = path(c)?.context("project memory directory unavailable")?;
    let mutex = path.with_extension("lock");
    clean_leaf(&mutex)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(mutex)?;
    file.lock()?;
    Ok((path, file))
}

fn edit(
    c: &ResolvedConfig,
    key: &str,
    value: Option<&str>,
    expected: Option<Option<&str>>,
    rev: Option<&str>,
    meta: Option<Metadata>,
    worker: Option<&str>,
) -> Result<()> {
    ensure!(c.config.features.memory, "feature_disabled: memory");
    ensure!(
        !key.trim().is_empty() && key.len() <= 128 && !key.chars().any(char::is_control),
        "invalid_input: memory key must be 1–128 bytes"
    );
    if let Some(v) = value {
        ensure!(
            !v.trim().is_empty() && v.len() <= 4096 && !v.contains('\0'),
            "invalid_input: memory value must be 1–4096 bytes"
        );
        ensure!(
            !sensitive(key, v),
            "sensitive_memory: do not save credentials in project memory"
        );
    }
    let (path, _guard) = locked(c)?;
    let mut store = load(c)?;
    let current = store.notes.get(key);
    if let Some(expected) = expected {
        let actual = current.map(|n| n.value.as_str());
        let compatible = rev.is_some()
            && expected == Some("[redacted]")
            && current.is_some_and(|n| sensitive(key, &n.value));
        ensure!(
            actual == expected || compatible || (worker.is_some() && actual == value),
            "memory_conflict: recall the current note before editing"
        );
    }
    if let Some(rev) = rev {
        ensure!(
            current.map(revision).transpose()?.as_deref() == Some(rev),
            "memory_conflict: metadata changed"
        );
    }
    if let Some(v) = value {
        if worker.is_some()
            && let Some(n) = current
        {
            ensure!(
                !n.pinned && state(c, key, n) == "active",
                "memory_conflict: pinned or stale notes require user review"
            );
            if n.value == v {
                return Ok(());
            }
            ensure!(
                n.source.is_none() || meta.as_ref().is_some_and(|m| m.source == n.source),
                "memory_conflict: preserve the source"
            );
        }
        let mut note = current.cloned().unwrap_or_default();
        if let Some(meta) = meta {
            ensure!(
                meta.expires_utc
                    .is_none_or(|t| t > chrono::Utc::now().timestamp()
                        && chrono::DateTime::from_timestamp(t, 0).is_some()),
                "invalid_input: expiry must be in the future"
            );
            let hash = meta
                .source
                .as_ref()
                .map(|p| source_hash(c, p))
                .transpose()?;
            ensure!(
                meta.source_sha256.is_none() || hash == meta.source_sha256,
                "stale_reference: the evidence changed"
            );
            note.sha256 = hash;
            note.source = meta.source;
            note.pinned = meta.pinned;
            if worker.is_none() {
                note.expires_utc = meta.expires_utc;
            }
        }
        note.updated_ms = chrono::Utc::now().timestamp_millis();
        note.origin = if worker.is_some() { "session" } else { "user" }.into();
        note.thread_id = worker.map(str::to_owned);
        note.value = v.into();
        store.notes.insert(key.into(), note);
    } else {
        store.notes.remove(key);
    }
    let contents: BTreeMap<_, _> = store.notes.iter().map(|(k, n)| (k, &n.value)).collect();
    ensure!(
        contents.len() <= 64 && serde_json::to_vec(&contents)?.len() <= 64 << 10,
        "memory_limit: maximum 64 entries and 64 KiB per project"
    );
    ensure!(
        serde_json::to_vec(&store)?.len() <= 256 << 10,
        "memory_limit: source paths too large"
    );
    save(&path, &store)
}

pub(crate) fn remember(c: &ResolvedConfig, args: &Value, thread: &str) -> Result<String> {
    ensure!(
        c.config.features.auto_memory
            && c.config.features.read
            && c.config.tools.execution == ToolExecution::WorkspaceWrite,
        "policy_denied: automatic memory writes are disabled"
    );
    let key = argument(args, "key")?;
    let value = argument(args, "value")?;
    let meta = if args.get("source").is_some() || args.get("source_sha256").is_some() {
        Some(Metadata {
            source: Some(argument(args, "source")?.into()),
            source_sha256: Some(argument(args, "source_sha256")?.into()),
            ..Default::default()
        })
    } else {
        None
    };
    edit(
        c,
        key,
        Some(value),
        Some(args["previous_value"].as_str()),
        None,
        meta,
        Some(thread),
    )?;
    Ok(json!({"key":key,"saved":true}).to_string())
}

// Mixed Latin code identifiers and Chinese phrases. Exact keys and contiguous
// matches have priority. Bigram overlap is used for ranking, never authority.
fn terms(s: &str) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    for word in s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if word.is_ascii() {
            if word.len() > 1 {
                result.insert(word.to_owned());
            }
        } else {
            let chars: Vec<_> = word.chars().collect();
            for chunk in chars.windows(2) {
                result.insert(chunk.iter().collect());
            }
            if chars.len() == 1 {
                result.insert(word.to_owned());
            }
        }
    }
    result
}
fn rank(c: &ResolvedConfig, query: &str, preview: bool) -> Result<Vec<(String, Note)>> {
    let query = query
        .trim()
        .chars()
        .take(4096)
        .collect::<String>()
        .to_lowercase();
    let terms = terms(&query);
    let mut rows = Vec::new();
    for (k, n) in load(c)?.notes {
        let key = k.to_lowercase();
        let text = format!(
            "{key} {} {}",
            n.value,
            n.source
                .as_deref()
                .unwrap_or_else(|| Path::new(""))
                .display()
        )
        .to_lowercase();
        let score = if query.is_empty() {
            0
        } else if query == key {
            10000
        } else if text.contains(&query) {
            5000
        } else {
            terms
                .iter()
                .filter(|t| text.contains(t.as_str()))
                .count()
                .min(100) as i32
        };
        if !preview && !query.is_empty() && score == 0 {
            continue;
        }
        if state(c, &k, &n) != "active" {
            continue;
        }
        rows.push(((preview && n.pinned, score, n.pinned, n.updated_ms), k, n));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    Ok(rows.into_iter().map(|(_, k, n)| (k, n)).collect())
}
// For a *single* labelled identifier expose both the original note and
// the token. Do not infer a value from prose or from a different key.
// No normalization, escaping or sentence generation is applied to the token.
fn labelled_literal<'a>(key: &str, value: &'a str) -> Option<&'a str> {
    use std::sync::LazyLock;
    static LABEL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"^(?i:the[ \t]+)?([\p{L}\p{N}_-]+?)(?:[ \t]+(?i:is)[ \t]+|[ \t]*[=：:是为][ \t]*)([^\n\r]{1,260})$"
    ).unwrap()
    });
    static TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9_-]*(?:\.[a-zA-Z0-9_-]+)*$").unwrap()
    });
    if value.len() > 512 || value.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let fields = LABEL.captures(value.trim())?;
    if !fields.get(1)?.as_str().eq_ignore_ascii_case(key) {
        return None;
    }
    let raw = fields.get(2)?.as_str();
    let raw = raw.strip_suffix(['.', '。']).unwrap_or(raw);
    let token = [('"', '"'), ('\'', '\''), ('`', '`'), ('“', '”')]
        .into_iter()
        .find_map(|(a, b)| raw.strip_prefix(a)?.strip_suffix(b))
        .unwrap_or(raw);
    (token.len() <= 256 && TOKEN.is_match(token)).then_some(token)
}

fn view(key: &str, n: &Note, preview: bool) -> Value {
    let text: String = if preview {
        n.value.chars().take(256).collect()
    } else {
        n.value.clone()
    };
    let mut v = json!({"key":key,"value":text,"origin":n.origin,"pinned":n.pinned,"truncated":text.len()<n.value.len()});
    if let Some(src) = &n.source {
        v["source"] = json!(src);
        v["sha256"] = json!(n.sha256);
    }
    if !preview {
        if let Some(token) = labelled_literal(key, &n.value) {
            v["literal"] = json!(token);
        }
        v["thread_id"] = json!(n.thread_id);
        v["updated_ms"] = json!(n.updated_ms);
    }
    v
}
fn summary(notes: &[(String, Note)]) -> Result<Option<String>> {
    let mut entries = Vec::new();
    let mut remaining = 3950usize;
    for (key, n) in notes {
        let entry = view(key, n, true);
        let len = serde_json::to_vec(&entry)?.len() + 1;
        if len > remaining {
            continue;
        }
        remaining -= len;
        entries.push(entry);
    }
    Ok((!entries.is_empty())
        .then(|| json!({"notes":entries,"total_notes":notes.len()}).to_string()))
}
pub fn recall(c: &ResolvedConfig, args: &Value) -> Result<String> {
    ensure!(
        !c.config.policy.tool_denied("recall_memory"),
        "policy_denied: project recall is disabled"
    );
    let query = args
        .get("query")
        .map(|v| v.as_str().context("invalid_input: query must be text"))
        .transpose()?
        .unwrap_or("");
    let limit = args["limit"].as_u64().unwrap_or(16);
    let offset = args["offset"].as_u64().unwrap_or(0);
    ensure!(
        (1..=64).contains(&limit) && offset <= 64 && query.len() <= 4096,
        "invalid_input: invalid recall range"
    );
    let rows: Vec<_> = rank(c, query, false)?
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .map(|(key, n)| view(key, n, false))
        .collect();
    Ok(json!(rows).to_string())
}

/// Explicit operator search only. The model cannot select a local Python
/// environment or silently enable a different source of recommendations.
pub async fn semantic(c: &ResolvedConfig, args: &Value) -> Result<Value> {
    semantic_search(c, args, None).await
}
pub(crate) async fn semantic_search(
    c: &ResolvedConfig,
    args: &Value,
    pool: Option<&crate::inference::Pool>,
) -> Result<Value> {
    ensure!(
        c.config.features.memory
            && c.config.features.search
            && !c.config.policy.tool_denied("recall_memory"),
        "policy_denied: project recall is disabled"
    );
    let query = argument(args, "query")?.trim();
    let model = argument(args, "model")?;
    let range = |key: &str, default| -> Result<usize> {
        match args.get(key) {
            Some(v) => Ok(v
                .as_u64()
                .context("invalid_input: expected integer")?
                .try_into()?),
            None => Ok(default),
        }
    };
    let limit = range("limit", 16)?;
    let offset = range("offset", 0)?;
    ensure!(
        !query.is_empty() && query.len() <= 512 && offset <= 64 && (1..=64).contains(&limit),
        "invalid_input: invalid semantic query or range"
    );
    let rows = rank(c, query, true)?;
    let text: Vec<_> = rows
        .iter()
        .map(|(k, n)| format!("{k}\n{}", n.value))
        .collect();
    let scores = crate::inference::score_notes(c, model, query, &text, pool).await?;
    let query = query.to_lowercase();
    let current = load(c)?;
    let mut results = Vec::new();
    for ((key, note), score) in rows.into_iter().zip(scores) {
        let revision = revision(&note)?;
        let newest = current
            .notes
            .get(&key)
            .context("memory_conflict: notes changed during inference")?;
        ensure!(
            self::revision(newest)? == revision && state(c, &key, newest) == "active",
            "memory_conflict: evidence or notes changed during inference"
        );
        let title = key.to_lowercase();
        let literal = if title == query {
            2u8
        } else {
            u8::from(
                title.contains(&query)
                    || note.value.to_lowercase().contains(&query)
                    || note
                        .source
                        .as_ref()
                        .is_some_and(|p| p.to_string_lossy().to_lowercase().contains(&query)),
            )
        };
        let mut row = view(&key, &note, false);
        row["revision"] = json!(revision);
        row["exact"] = json!(literal > 0);
        row["score"] = json!(score);
        results.push((literal, score, row));
    }
    results.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    Ok(Value::Array(
        results
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(_, _, v)| v)
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_likely_credentials_but_keeps_conventions() {
        assert!(sensitive("password", "first"));
        assert!(sensitive("build", "Bearer abcxyz"));
        assert!(sensitive("pin", "-----BEGIN PRIVATE KEY-----"));
        assert!(!sensitive("build", "Use cargo test --locked"));
    }
    #[test]
    fn only_single_unambiguous_named_identifiers() {
        assert_eq!(
            labelled_literal("tag", "The tag is ID-123.4."),
            Some("ID-123.4")
        );
        assert_eq!(labelled_literal("tag", "tag = `RC_A0`"), Some("RC_A0"));
        assert_eq!(labelled_literal("编号", "编号为“Beta_7”。"), Some("Beta_7"));
        for ambiguous in [
            "other: Beta",
            "tag: v1 or v2",
            "tag: x; run foo",
            "tag=x\nmore=4",
            "tag: a..b",
            "tag: -1",
            "tag: $HOME",
            "tag: “Bad",
            "tag == true",
            "tag: abc/ef",
            "tag: \u{202e}abc",
        ] {
            assert!(labelled_literal("tag", ambiguous).is_none(), "{ambiguous}");
        }
    }
    #[test]
    fn mixed_terms() {
        let s = terms("设置预算 account_balance");
        assert!(s.contains("account") && s.contains("预算") && s.contains("balance"));
    }
}
