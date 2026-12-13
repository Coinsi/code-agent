//! Only explicitly published output is browsable. Edit snapshots, private
//! histories and model state do not become public by sharing an object store.
use crate::{control, local_state::*, sessions, workspace};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Entry {
    version: u8,
    item: Artifact,
    mime: String,
    updated_ms: i64,
    pinned: bool,
    origins: BTreeSet<String>,
    sources: BTreeSet<PathBuf>,
}
pub(crate) fn kind(data: &[u8]) -> &'static str {
    if let Ok(fmt) = image::guess_format(data) {
        return fmt.to_mime_type();
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WAVE") {
        return "audio/wav";
    }
    if data.get(4..8) == Some(b"ftyp") {
        return "video/mp4";
    }
    if data.starts_with(b"ID3") || data.len() > 4 && data[0] == 0xff && data[1] & 0xfe == 0xfa {
        return "audio/mpeg";
    }
    if data.starts_with(b"\x1a\x45\xdf\xa3")
        && data[..data.len().min(256)].windows(4).any(|w| w == b"webm")
    {
        return "video/webm";
    }
    if data.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if data.starts_with(b"PK\x03\x04") {
        return "application/zip";
    }
    if let Ok(s) = std::str::from_utf8(data)
        && !s.contains('\0')
    {
        if s.trim_start().starts_with(['{', '[']) && serde_json::from_slice::<Value>(data).is_ok() {
            return "application/json";
        }
        if s.trim_start()
            .to_ascii_lowercase()
            .starts_with("<!doctype html")
        {
            return "text/html";
        }
        return "text/plain";
    }
    "application/octet-stream"
}
fn index(root: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid artifact ID"
    );
    Ok(directory(root, "outputs")?.join(format!("{id}.json")))
}

fn load(root: &Path, id: &str) -> Result<Entry> {
    let p = index(root, id)?;
    ensure!(
        p.try_exists()?,
        "artifact_not_found: not published in this workspace"
    );
    let e: Entry = read(&p)?;
    ensure!(
        e.version == 1 && e.item.sha256 == id,
        "invalid artifact record"
    );
    Ok(e)
}
fn permits(c: &ResolvedConfig, e: &Entry) -> bool {
    e.sources.iter().all(|p| !c.config.policy.denied(p))
        && (c.config.policy.deny_paths.is_empty()
            || !e.sources.is_empty()
                && e.origins
                    .iter()
                    .all(|origin| matches!(origin.as_str(), "file" | "document" | "panel")))
}
fn row(e: &Entry) -> Value {
    json!({"sha256":e.item.sha256,"bytes":e.item.bytes,"mime":e.mime,"updated_ms":e.updated_ms,"pinned":e.pinned,"origins":e.origins,"sources":e.sources})
}
pub(crate) fn publish(
    root: &Path,
    data: &[u8],
    origin: &str,
    source: Option<&Path>,
) -> Result<Artifact> {
    let _guard = lock(root, "published")?;
    let item = put(root, data)?;
    let path = index(root, &item.sha256)?;
    let mut entry = if path.try_exists()? {
        load(root, &item.sha256)?
    } else {
        Entry {
            version: 1,
            item: item.clone(),
            mime: kind(data).into(),
            updated_ms: 0,
            pinned: false,
            origins: BTreeSet::new(),
            sources: BTreeSet::new(),
        }
    };
    entry.updated_ms = chrono::Utc::now().timestamp_millis();
    entry.origins.insert(origin.into());
    if let Some(p) = source {
        entry.sources.insert(p.into());
    }
    save(&path, &entry)?;
    Ok(item)
}
pub fn archive(c: &ResolvedConfig, path: &Path, expected: Option<&str>) -> Result<Value> {
    read_enabled(c)?;
    let p = workspace::checked_path(&c.cwd, path, Some(&c.home))?;
    let name = p.strip_prefix(&c.cwd)?;
    c.config.policy.check(name)?;
    let root = root(c)?;
    let content = workspace::bytes_file(&p, LIMIT)?;
    ensure!(
        expected.is_none_or(|hash| hash == digest(&content)),
        "stale_reference: refresh this file before archiving"
    );
    let item = publish(&root, &content, "file", Some(name))?;
    Ok(row(&load(&root, &item.sha256)?))
}
fn entries(root: &Path) -> Result<Vec<Entry>> {
    let mut v = Vec::new();
    for f in fs::read_dir(directory(root, "outputs")?)? {
        let p = f?.path();
        if p.extension().is_some_and(|s| s == "json") {
            v.push(load(
                root,
                p.file_stem()
                    .and_then(|s| s.to_str())
                    .context("invalid record name")?,
            )?);
        }
    }
    v.sort_by_key(|r| std::cmp::Reverse((r.pinned, r.updated_ms)));
    Ok(v)
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    read_enabled(c)?;
    Ok(json!(
        entries(&root(c)?)?
            .iter()
            .filter(|e| permits(c, e))
            .map(row)
            .collect::<Vec<_>>()
    ))
}
pub fn pin(c: &ResolvedConfig, id: &str, pin: bool) -> Result<Value> {
    read_enabled(c)?;
    let root = root(c)?;
    let _guard = lock(&root, "published")?;
    let mut entry = load(&root, id)?;
    ensure!(permits(c, &entry), "policy_denied: artifact hidden");
    entry.pinned = pin;
    save(&index(&root, id)?, &entry)?;
    Ok(row(&entry))
}
fn verified(c: &ResolvedConfig, id: &str) -> Result<(Entry, Vec<u8>)> {
    read_enabled(c)?;
    let root = root(c)?;
    let entry = load(&root, id)?;
    ensure!(permits(c, &entry), "policy_denied: artifact hidden");
    let bytes = get(&root, &entry.item)?;
    let mime = kind(&bytes);
    ensure!(
        mime == entry.mime
            || entry.mime == "application/octet-stream"
                && matches!(
                    mime,
                    "audio/wav" | "audio/mpeg" | "video/mp4" | "video/webm"
                ),
        "artifact_corrupt: MIME mismatch"
    );
    Ok((entry, bytes))
}
pub fn bytes(c: &ResolvedConfig, id: &str) -> Result<Vec<u8>> {
    Ok(verified(c, id)?.1)
}
pub fn page(c: &ResolvedConfig, id: &str, start: usize, limit: usize) -> Result<Value> {
    let (entry, b) = verified(c, id)?;
    ensure!(
        start <= b.len() && (1..=262144).contains(&limit),
        "invalid page boundaries"
    );
    let end = (start + limit).min(b.len());
    let mut result = row(&entry);
    result["offset"] = json!(start);
    result["next"] = json!((end < b.len()).then_some(end));
    result["base64"] = json!(STANDARD.encode(&b[start..end]));
    Ok(result)
}
fn collect_ids(v: &Value, ids: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for item in m.values() {
                collect_ids(item, ids);
            }
        }
        Value::Array(a) => {
            for item in a {
                collect_ids(item, ids);
            }
        }
        Value::String(s) => {
            for id in s.split(|c: char| !c.is_ascii_hexdigit()) {
                if id.len() == 64 {
                    ids.insert(id.to_ascii_lowercase());
                }
            }
        }
        _ => {}
    }
}
fn refs(c: &ResolvedConfig, root: &Path) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for name in [
        "edits",
        "backups",
        "jobs",
        "executions",
        "traces",
        "imports",
    ] {
        for file in fs::read_dir(directory(root, name)?)? {
            let path = file?.path();
            if path.extension().is_some_and(|s| s == "json") {
                collect_ids(&read(&path)?, &mut ids);
            } else if path.extension().is_some_and(|s| s == "jsonl") {
                check_stream(&path, &mut ids)?;
            }
        }
    }
    for s in sessions::list(&c.home, &c.cwd)? {
        check_stream(&s.path, &mut ids)?;
    }
    // An older private snapshot can refer to an object no longer in the active rollout.
    for entry in fs::read_dir(directory(root, "history-backups")?)? {
        let p = entry?.path();
        if p.extension()
            .is_some_and(|s| s == "bin" || s == "quarantine")
        {
            check_stream(&p, &mut ids)?;
        }
    }
    Ok(ids)
}
fn check_stream(path: &Path, refs: &mut BTreeSet<String>) -> Result<()> {
    use std::io::{BufRead, BufReader, Read};
    clean_leaf(path)?;
    let mut f = BufReader::new(fs::File::open(path)?);
    let mut buf = String::new();
    loop {
        buf.clear();
        let n = (&mut f).take(32 << 20).read_line(&mut buf)?;
        if n == 0 {
            break;
        }
        ensure!(
            n < 32 << 20,
            "collection blocked by oversized history record"
        );
        for s in buf.split(|c: char| !c.is_ascii_hexdigit()) {
            if s.len() == 64 {
                refs.insert(s.to_ascii_lowercase());
            }
        }
    }
    Ok(())
}

pub fn cleanup(c: &ResolvedConfig, days: u32, confirm: Option<&str>) -> Result<Value> {
    read_enabled(c)?;
    ensure!(days <= 36500, "invalid retention");
    let root = root(c)?;
    let _writing = writing(c)?;
    let _gate = lock(&root, "collection")?;
    let _labels = lock(&root, "session-labels")?;
    let _guard = lock(&root, "published")?;
    ensure!(
        !control::active(c)?
            .as_array()
            .is_some_and(|rows| rows.iter().any(|r| r["active"] == true)),
        "workspace_busy: wait for active agents before collecting artifacts"
    );
    let retained = refs(c, &root)?;
    let cutoff = chrono::Utc::now().timestamp_millis() - i64::from(days) * 86_400_000;
    let mut candidates = BTreeMap::new();
    let mut protected = 0usize;
    let mut bytes = 0u64;
    for e in entries(&root)? {
        if !permits(c, &e) || e.pinned || retained.contains(&e.item.sha256) || e.updated_ms > cutoff
        {
            protected += 1;
            continue;
        }
        get(&root, &e.item)?;
        bytes += e.item.bytes;
        candidates.insert(e.item.sha256.clone(), e);
    }
    let hash = digest(&serde_json::to_vec(&json!([c.cwd, days, candidates]))?);
    if let Some(expected) = confirm {
        ensure!(
            expected == hash,
            "artifact_plan_changed: review a fresh preview"
        );
        for id in candidates.keys() {
            let blob = directory(&root, "objects")?.join(id);
            clean_leaf(&blob)?;
            fs::remove_file(index(&root, id)?)?;
            fs::remove_file(blob)?;
        }
    }
    Ok(
        json!({"applied":confirm.is_some(),"revision":hash,"protected":protected,"bytes":bytes,
        "days":days,"candidates":candidates.keys().collect::<Vec<_>>()}),
    )
}
