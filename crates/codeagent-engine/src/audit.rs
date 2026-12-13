//! Explicit export of a minimized, signed snapshot. The local operator
//! controls the signing key. This is not a claim of hardware identity or
//! tamper-proof source history. No network or automatic data collection.
use crate::{ledger, local_state::*, workspace};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use codeagent_config::ResolvedConfig;
use ring::{
    rand::SystemRandom,
    signature::{self, Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const SCOPE: &str = "CodeAgent signed activity v1";
const MAX: usize = 12 << 20;
const MAX_ROWS: usize = 20000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema_version: u8,
    algorithm: String,
    public_key: String,
    key_sha256: String,
    payload_sha256: String,
    payload_base64: String,
    signature: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    schema_version: u8,
    domain: String,
    issued_at: String,
    workspace_id: String,
    policy_sha256: String,
    system_policy: bool,
    user_policy: bool,
    records: Vec<Row>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    thread_id: Uuid,
    run_id: Uuid,
    event_id: Uuid,
    seq: u64,
    timestamp: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    related: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    success: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    policy_sha256: Option<String>,
}

fn keyfile(c: &ResolvedConfig) -> Result<PathBuf> {
    ensure!(
        !c.home.starts_with(&c.cwd) && !c.cwd.starts_with(&c.home),
        "policy_denied: signing material requires a separate home"
    );
    crate::prepare_engine_home(&c.home)?;
    let p = directory(&c.home, "audit")?.join("signing-key.v1");
    clean_leaf(&p)?;
    Ok(p)
}
fn load_key(path: &Path) -> Result<Ed25519KeyPair> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let m = fs::symlink_metadata(path).context("audit_key: create a signing key first")?;
        // SAFETY: geteuid does not take pointers and has no preconditions.
        ensure!(
            m.permissions().mode() & 0o077 == 0
                && m.nlink() == 1
                && m.uid() == unsafe { libc::geteuid() },
            "audit_key: require owner-only private key"
        );
    }
    let data =
        workspace::bytes_file(path, 8192).context("audit_key: create a signing key first")?;
    let decoded = crate::mcp_auth::protect(&data, SCOPE, true)
        .context("audit_key: user vault unavailable")?;
    Ed25519KeyPair::from_pkcs8(&decoded)
        .map_err(|_| anyhow::anyhow!("audit_key: invalid signing key"))
}

pub fn status(c: &ResolvedConfig, create: bool) -> Result<Value> {
    let path = keyfile(c)?;
    let dir = path.parent().context("unknown key directory")?;
    let _lock = lock(dir, "signing")?;
    if !path.try_exists()? {
        if !create {
            return Ok(json!({"schema_version":1,"initialized":false}));
        }
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("audit key generation failed"))?;
        let wrapped = crate::mcp_auth::protect(key.as_ref(), SCOPE, false)?;
        atomic(&path, &wrapped)?;
    }
    let key = load_key(&path)?;
    Ok(
        json!({"schema_version":1,"algorithm":"Ed25519","initialized":true,
        "key_sha256":digest(key.public_key().as_ref()),"public_key":B64.encode(key.public_key().as_ref()),
        "storage":if cfg!(windows){"Windows DPAPI"}else{"0600"}}),
    )
}

pub(crate) fn policy_digest(c: &ResolvedConfig) -> Result<String> {
    Ok(digest(&serde_json::to_vec(&c.config.policy)?))
}

pub fn effective(c: &ResolvedConfig) -> Result<Value> {
    let p = &c.config.policy;
    Ok(json!({"schema_version":1,"policy_sha256":policy_digest(c)?,
       "system_policy":c.sources.contains_key("policy.system"),"user_policy":c.sources.contains_key("policy.user"),
       "require_approval":p.require_approval,"require_sandbox":p.require_sandbox,"max_execution":p.max_execution,
       "allow_network":p.allow_network,"allowed_providers":p.provider_origins.len(),
       "deny_paths":p.deny_paths.len(),"ask_edits":p.ask_edits.len(),
       "deny_tools":p.deny_tools.len(),"ask_tools":p.ask_tools.len(),
       "deny_origins":p.deny_origins.len(),"ask_origins":p.ask_origins.len()}))
}
fn normalized(kind: &str) -> Option<&str> {
    match kind {
        "thread.started"
        | "run.completed"
        | "hook.started"
        | "hook.finished"
        | "tool.started"
        | "tool.completed"
        | "approval.resolved"
        | "recovery.reviewed"
        | "verification.result"
        | "control.received"
        | "upstream.exec_command_begin"
        | "upstream.exec_command_end"
        | "upstream.patch_apply_begin"
        | "upstream.patch_apply_end"
        | "upstream.mcp_tool_call_begin"
        | "upstream.mcp_tool_call_end"
        | "upstream.context_compacted"
        | "provider.model_fallback"
        | "provider.retry"
        | "worker.finished" => Some(kind),
        _ => None,
    }
}
fn category(name: &str) -> &'static str {
    match name {
        "read_file"
        | "list_dir"
        | "search_files"
        | "read_skill"
        | "read_skill_resource"
        | "code_mode"
        | "language_query" => "inspect",
        "edit_file"
        | "edit_files"
        | "apply_patch"
        | "upstream.patch_apply_begin"
        | "upstream.patch_apply_end" => "change",
        "run_command"
        | "run_program"
        | "upstream.exec_command_begin"
        | "upstream.exec_command_end" => "command",
        "recall_memory" | "remember_memory" => "memory",
        "web_fetch" | "web_search" => "network",
        "call_mcp_tool"
        | "inspect_mcp"
        | "upstream.mcp_tool_call_begin"
        | "upstream.mcp_tool_call_end" => "extension",
        "delegate_edits" | "delegate_tasks" | "spawn_worker" | "wait_worker" | "cancel_worker"
        | "list_workers" | "send_worker" => "team",
        "verify" => "verify",
        _ => "other",
    }
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn row(v: &Value) -> Result<Option<Row>> {
    let Some(kind) = v["kind"].as_str().and_then(normalized) else {
        return Ok(None);
    };
    let d = &v["data"];
    let stamp = chrono::DateTime::parse_from_rfc3339(argument(v, "timestamp")?)?
        .to_utc()
        .to_rfc3339();
    let category = d["tool"].as_str().map(category).or_else(|| {
        if kind.starts_with("upstream.") && kind != "upstream.context_compacted" {
            Some(category(kind))
        } else {
            None
        }
    });
    let status = d["outcome"]
        .as_str()
        .or_else(|| d["status"].as_str())
        .filter(|s| {
            matches!(
                *s,
                "completed"
                    | "cancelled"
                    | "failed"
                    | "budget_exceeded"
                    | "approval_required"
                    | "passed"
                    | "unknown"
                    | "not-applied"
                    | "applied"
                    | "timeout"
            )
        });
    let related = if matches!(
        kind,
        "tool.completed" | "hook.finished" | "recovery.reviewed"
    ) {
        v["causation_id"]
            .as_str()
            .and_then(|s| Uuid::parse_str(s).ok())
    } else {
        None
    };
    Ok(Some(Row {
        thread_id: Uuid::parse_str(argument(v, "thread_id")?)?,
        run_id: Uuid::parse_str(argument(v, "run_id")?)?,
        event_id: Uuid::parse_str(argument(v, "event_id")?)?,
        seq: v["seq"].as_u64().context("invalid sequence")?,
        timestamp: stamp,
        kind: kind.into(),
        category: category.map(str::to_owned),
        related,
        outcome: status.map(str::to_owned),
        success: d["success"].as_bool().or_else(|| d["accepted"].as_bool()),
        elapsed_ms: d["elapsed_ms"].as_u64(),
        policy_sha256: d["policy_sha256"]
            .as_str()
            .filter(|v| valid_hash(v))
            .map(str::to_owned),
    }))
}

pub fn export(c: &ResolvedConfig, thread: Option<&str>, after: u64) -> Result<Value> {
    read_enabled(c)?;
    ensure!(
        thread.is_some() || after == 0,
        "audit_cursor: --after requires --thread"
    );
    let key = load_key(&keyfile(c)?)?;
    let dir = directory(&root(c)?, "traces")?;
    let mut files = Vec::new();
    if let Some(id) = thread {
        let p = dir.join(format!("{}.jsonl", Uuid::parse_str(id)?));
        ensure!(p.try_exists()?, "trace_not_found");
        files.push(p);
    } else {
        for e in fs::read_dir(&dir)? {
            let p = e?.path();
            if p.extension().is_some_and(|n| n == "jsonl") {
                files.push(p);
                ensure!(files.len() <= 2000, "audit_limit: select one thread");
            }
        }
        files.sort();
    }
    let mut records = Vec::new();
    let mut read_bytes = 0;
    for f in files {
        clean_leaf(&f)?;
        let m = fs::metadata(&f)?;
        read_bytes += m.len();
        ensure!(
            read_bytes <= 512 << 20,
            "audit_limit: choose a smaller window"
        );
        let (latest, completed) = ledger::scan(&f, |v| {
            if v["seq"].as_u64().is_some_and(|s| s > after)
                && let Some(r) = row(&v)?
            {
                records.push(r);
                ensure!(
                    records.len() <= MAX_ROWS,
                    "audit_limit: narrow the export to one thread and a later offset"
                );
            }
            Ok(())
        })?;
        ensure!(latest >= after, "invalid audit offset");
        ensure!(
            completed == m.len() && fs::metadata(&f)?.len() == completed,
            "audit_incomplete: trace in progress or partial final row"
        );
    }
    let report = Report {
        schema_version: 1,
        domain: SCOPE.into(),
        issued_at: chrono::Utc::now().to_rfc3339(),
        workspace_id: digest(c.cwd.as_os_str().as_encoded_bytes()),
        policy_sha256: policy_digest(c)?,
        system_policy: c.sources.contains_key("policy.system"),
        user_policy: c.sources.contains_key("policy.user"),
        records,
    };
    let payload = serde_json::to_vec(&report)?;
    ensure!(payload.len() <= MAX, "audit_limit: select a single thread");
    let envelope = Envelope {
        schema_version: 1,
        algorithm: "Ed25519".into(),
        public_key: B64.encode(key.public_key().as_ref()),
        key_sha256: digest(key.public_key().as_ref()),
        payload_sha256: digest(&payload),
        signature: B64.encode(key.sign(&payload).as_ref()),
        payload_base64: B64.encode(&payload),
    };
    serde_json::to_value(envelope).map_err(Into::into)
}

pub fn verify(data: &[u8], pin: &str) -> Result<Value> {
    ensure!(
        data.len() <= 18 << 20 && valid_hash(pin),
        "invalid packet size or trust pin"
    );
    let envelope: Envelope =
        serde_json::from_slice(data).context("audit_verify: malformed envelope")?;
    ensure!(
        envelope.schema_version == 1 && envelope.algorithm == "Ed25519",
        "invalid audit schema"
    );
    let key = B64.decode(envelope.public_key)?;
    ensure!(
        pin == digest(&key) && pin == envelope.key_sha256,
        "audit_verify: signer not trusted"
    );
    let bytes = B64.decode(envelope.payload_base64)?;
    ensure!(
        bytes.len() <= MAX && envelope.payload_sha256 == digest(&bytes),
        "audit_verify: checksum mismatch"
    );
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(&bytes, &B64.decode(envelope.signature)?)
        .map_err(|_| anyhow::anyhow!("audit_verify: bad signature"))?;
    let report: Report = serde_json::from_slice(&bytes)?;
    ensure!(
        report.domain == SCOPE && report.schema_version == 1 && report.records.len() <= MAX_ROWS,
        "unexpected audit report"
    );
    Ok(
        json!({"schema_version":1,"verified":true,"key_sha256":pin,"payload_sha256":envelope.payload_sha256,"report":report}),
    )
}
