//! Local session recovery. Backup bytes never enter the public artifact store.
//! A snapshot targets one canonical workspace and one previously known provider.
//! External transcripts are inert reference material, never rollout files.
pub mod portable;
use crate::{control, ledger, local_state::*, session_ops, sessions, workspace};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use codex_core_api::ThreadId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use uuid::Uuid;

const HISTORY_MAX: usize = 256 << 20;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    thread_id: String,
    provider: String,
    workspace: String,
    created_utc: i64,
    relative: PathBuf,
    sha256: String,
    bytes: usize,
}

fn vault(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&root(c)?, "history-backups")
}
fn check_digest(id: &str) -> Result<()> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid digest"
    );
    Ok(())
}
fn manifest(c: &ResolvedConfig, id: &str) -> Result<Manifest> {
    check_digest(id)?;
    let bytes = workspace::bytes_file(&vault(c)?.join(format!("{id}.json")), 64 << 10)?;
    ensure!(
        digest(&bytes) == id,
        "backup_corrupt: manifest hash mismatch"
    );
    let m: Manifest = serde_json::from_slice(&bytes)?;
    ensure!(
        m.version == 1
            && m.bytes <= HISTORY_MAX
            && m.workspace == digest(c.cwd.as_os_str().as_encoded_bytes()),
        "wrong backup version or workspace"
    );
    Uuid::parse_str(&m.thread_id)?;
    check_digest(&m.sha256)?;
    Ok(m)
}
fn location(c: &ResolvedConfig, m: &Manifest, create: bool) -> Result<PathBuf> {
    let mut dir = directory(&crate::prepare_engine_home(&c.home)?, "sessions")?;
    let mut parts = m.relative.iter().peekable();
    while let Some(part) = parts.next() {
        let name = part.to_str().context("invalid backup path")?;
        if parts.peek().is_none() {
            ensure!(
                name.starts_with("rollout-")
                    && name.ends_with(&format!("-{}.jsonl", m.thread_id))
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "unexpected rollout filename"
            );
            let p = dir.join(name);
            clean_leaf(&p)?;
            return Ok(p);
        }
        ensure!(
            !name.is_empty() && name.len() <= 4 && name.bytes().all(|b| b.is_ascii_digit()),
            "invalid rollout date"
        );
        if create {
            dir = directory(&dir, name)?
        } else {
            dir.push(name);
            if dir.try_exists()? {
                let meta = fs::symlink_metadata(&dir)?;
                ensure!(
                    meta.is_dir() && !workspace::redirected(&meta),
                    "unsafe history directory"
                );
            }
        }
    }
    anyhow::bail!("invalid history path")
}
fn validate_history(c: &ResolvedConfig, thread: &str, b: &[u8]) -> Result<()> {
    let mut lines = std::str::from_utf8(b)?.lines();
    let first: Value = serde_json::from_str(lines.next().context("empty history")?)?;
    let p = &first["payload"];
    ensure!(
        first["type"] == "session_meta"
            && p["id"] == thread
            && p["source"] == "exec"
            && p["model_provider"] == "codeagent"
            && fs::canonicalize(p["cwd"].as_str().context("missing workspace")?)? == c.cwd,
        "invalid_session: wrong identity"
    );
    for line in lines {
        let v: Value =
            serde_json::from_str(line).context("invalid_session: corrupted rollout record")?;
        ensure!(
            v["type"].is_string() && v.get("payload").is_some(),
            "invalid_session: incomplete record"
        );
    }
    Ok(())
}
pub async fn snapshot(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    let s = session_ops::select(c, selector)?;
    let engine = crate::prepare_engine_home(&c.home)?;
    let _lock = sessions::lock(&engine, ThreadId::from_string(&s.id)?)?;
    control::check_identity(c, &s.id)?;
    sessions::history(&s, false, None).await?;
    let bytes = workspace::bytes_file(&s.path, HISTORY_MAX)?;
    validate_history(c, &s.id, &bytes)?;
    let path = vault(c)?;
    let m = Manifest {
        version: 1,
        thread_id: s.id,
        workspace: digest(c.cwd.as_os_str().as_encoded_bytes()),
        provider: control::identity(c),
        created_utc: chrono::Utc::now().timestamp(),
        relative: s.path.strip_prefix(engine.join("sessions"))?.to_owned(),
        sha256: digest(&bytes),
        bytes: bytes.len(),
    };
    ensure!(
        location(c, &m, false)? == s.path,
        "unexpected history location"
    );
    let file = path.join(format!("{}.bin", m.sha256));
    if file.try_exists()? {
        ensure!(
            digest(&workspace::bytes_file(&file, HISTORY_MAX)?) == m.sha256,
            "backup_corrupt: existing content changed"
        );
    } else {
        atomic(&file, &bytes)?;
    }
    let encoded = serde_json::to_vec(&m)?;
    let id = digest(&encoded);
    atomic(&path.join(format!("{id}.json")), &encoded)?;
    Ok(
        json!({"backup":id,"thread_id":m.thread_id,"scope":"private_rollout","bytes":m.bytes,"sha256":m.sha256,"created_utc":m.created_utc}),
    )
}
pub fn available(c: &ResolvedConfig) -> Result<Value> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(vault(c)?)? {
        let p = entry?.path();
        if p.extension().is_some_and(|s| s == "json")
            && let Some(id) = p.file_stem().and_then(|s| s.to_str())
        {
            match manifest(c,id){
                Ok(m)=>entries.push(json!({"backup":id,"thread_id":m.thread_id,"bytes":m.bytes,"sha256":m.sha256,"created_utc":m.created_utc})),
                Err(_)=>entries.push(json!({"backup":id,"status":"corrupt"})),
            }
        }
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a["created_utc"].as_i64()));
    Ok(json!(entries))
}
pub async fn recover(
    c: &ResolvedConfig,
    id: &str,
    apply: bool,
    expected: Option<&str>,
) -> Result<Value> {
    let m = manifest(c, id)?;
    ensure!(
        m.provider == control::identity(c),
        "provider_changed: cannot restore under a different endpoint"
    );
    let _guard = sessions::lock(
        &crate::prepare_engine_home(&c.home)?,
        ThreadId::from_string(&m.thread_id)?,
    )?;
    control::check_identity(c, &m.thread_id)?;
    let dir = vault(c)?;
    let bytes = workspace::bytes_file(&dir.join(format!("{}.bin", m.sha256)), HISTORY_MAX)?;
    ensure!(
        bytes.len() == m.bytes && digest(&bytes) == m.sha256,
        "backup_corrupt: history checksum mismatch"
    );
    validate_history(c, &m.thread_id, &bytes)?;
    let path = location(c, &m, apply)?;
    let existing = sessions::list(&c.home, &c.cwd)?
        .into_iter()
        .find(|s| s.id == m.thread_id);
    ensure!(
        existing.as_ref().is_none_or(|s| s.path == path),
        "history_conflict: a different file claims this ID"
    );
    let mut result = json!({"backup":id,"thread_id":m.thread_id,"sha256":m.sha256,"bytes":m.bytes,"status":"missing","applied":false});
    if path.try_exists()? {
        let current = workspace::bytes_file(&path, HISTORY_MAX)?;
        let actual = digest(&current);
        result["current_sha256"] = json!(actual);
        if actual == m.sha256 {
            result["status"] = json!("unchanged");
            return Ok(result);
        }
        let healthy = if let Some(s) = existing {
            sessions::history(&s, true, None).await.is_ok()
                && validate_history(c, &m.thread_id, &current).is_ok()
        } else {
            false
        };
        result["status"] = json!(if healthy { "diverged" } else { "corrupt" });
        if !apply {
            return Ok(result);
        }
        ensure!(
            !healthy,
            "history_conflict: refusing to overwrite a valid history"
        );
        ensure!(
            expected == Some(actual.as_str()),
            "history_conflict: review the current corrupt file hash first"
        );
        atomic(&dir.join(format!("{actual}.quarantine")), &current)?;
        result["quarantined_sha256"] = json!(actual);
        ensure!(
            digest(&workspace::bytes_file(&path, HISTORY_MAX)?) == actual,
            "history_conflict: data changed during recovery"
        );
    } else if !apply {
        return Ok(result);
    } else {
        ensure!(
            expected.is_none() || expected == Some("missing"),
            "history_conflict: history is now missing"
        );
    }
    control::mark_identity(c, &m.thread_id)?;
    atomic(&path, &bytes)?;
    let s = sessions::select(&c.home, &c.cwd, &m.thread_id)?;
    sessions::history(&s, false, None).await?;
    result["status"] = json!("restored");
    result["applied"] = json!(true);
    Ok(result)
}

pub fn diagnostic(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    let s = session_ops::select(c, selector)?;
    let history = workspace::bytes_file(&s.path, HISTORY_MAX)?;
    let mut sizes = Vec::new();
    let mut counts = std::collections::BTreeMap::new();
    let mut bad = 0usize;
    for line in history.split(|b| *b == b'\n').filter(|r| !r.is_empty()) {
        let Ok(row) = serde_json::from_slice::<Value>(line) else {
            bad += 1;
            continue;
        };
        let k = if row["type"] == "event_msg" {
            &row["payload"]["type"]
        } else {
            &row["type"]
        };
        let key = k
            .as_str()
            .filter(|s| valid_key(s))
            .unwrap_or("unknown")
            .to_owned();
        *counts.entry(key).or_insert(0usize) += 1;
    }
    let mut ops = Vec::new();
    let mut cursor = 0;
    let status = loop {
        let trace = ledger::replay(c, &s.id, cursor, 1000)?;
        for e in trace["events"].as_array().context("invalid events")? {
            let d = &e["data"];
            for f in d["references"].as_array().into_iter().flatten() {
                if sizes.len() < 128 {
                    sizes.push(json!({"path_sha256":digest(f["path"].as_str().unwrap_or("").as_bytes()),"sha256":f["sha256"],"start":f["start"],"end":f["end"]}));
                }
            }
            if matches!(
                e["kind"].as_str(),
                Some(
                    "tool.completed"
                        | "run.completed"
                        | "provider.retry"
                        | "approval.resolved"
                        | "worker.finished"
                )
            ) {
                ops.push(json!({"seq":e["seq"],"kind":e["kind"],"tool":d["tool"],"success":d["success"],"status":d["status"],"elapsed_ms":d["elapsed_ms"],"error_code":d["error"]}));
            }
        }
        cursor = trace["cursor"].as_u64().context("missing cursor")?;
        if trace["latest"] == cursor || ops.len() >= 1500 {
            break json!({"read_through":cursor,"latest":trace["latest"],"active":trace["active"],"uncertain_operations":trace["unconfirmed_tools"].as_array().map_or(0,Vec::len),"unfinished":trace["unfinished_runs"].as_array().map_or(0,Vec::len)});
        }
    };
    Ok(
        json!({"kind":"codeagent_diagnostics","schema_version":1,"thread_id":s.id,"os":std::env::consts::OS,
        "arch":std::env::consts::ARCH,"upstream":codeagent_protocol::UPSTREAM_COMMIT,"protocol":c.config.provider.protocol,
        "metadata_only":true,"rollout":{"bytes":history.len(),"sha256":digest(&history),"counts":counts,"damaged_lines":bad},
        "references":sizes,"index":status,"operations":ops}),
    )
}

fn normalize(bundle: &Value) -> Result<Value> {
    if bundle["schema_version"] == 2 {
        return portable::normalized(bundle);
    }
    session_ops::inspect_bundle(bundle)?;
    let mut rows = bundle.clone();
    for m in rows["messages"]
        .as_array_mut()
        .context("expected messages")?
    {
        m["text"] = json!(session_ops::redact(argument(m, "text")?));
    }
    Ok(rows)
}
pub fn import(c: &ResolvedConfig, bundle: &Value) -> Result<Value> {
    let rows = normalize(bundle)?;
    let bytes = serde_json::to_vec(&rows)?;
    ensure!(
        bytes.len() <= 1 << 20,
        "invalid_input: imported transcript exceeds 1 MiB"
    );
    let id = digest(&bytes);
    let dir = directory(&root(c)?, "imports")?;
    atomic(&dir.join(format!("{id}.json")), &bytes)?;
    Ok(
        json!({"reference":id,"source_id":bundle["id"],"messages":rows["messages"].as_array().map(Vec::len),"read_only":true}),
    )
}
pub fn imported(c: &ResolvedConfig, id: &str) -> Result<Value> {
    check_digest(id)?;
    let data = workspace::bytes_file(
        &directory(&root(c)?, "imports")?.join(format!("{id}.json")),
        1 << 20,
    )?;
    ensure!(digest(&data) == id, "import_corrupt: content hash changed");
    let value = serde_json::from_slice(&data)?;
    normalize(&value)
}
pub fn reference(c: &ResolvedConfig, id: &str, include: bool) -> Result<(String, Vec<String>)> {
    read_enabled(c)?;
    let transcript = imported(c, id)?;
    portable::reference(c, &transcript, include)
}
