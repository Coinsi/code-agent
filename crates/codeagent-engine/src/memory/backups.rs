//! Operator-only migration and restore for a single project. No backup is
//! silently created by recall, normal edits or "forget". The only reversible
//! overwrite of a well-formed store is an exact, unmodified v1 -> v2 migration.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::io::ErrorKind;

const MAX: usize = 256 << 10;
const MAX_ARCHIVES: usize = 24;
const MAX_ARCHIVE_BYTES: usize = 360 << 10;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    version: u8,
    workspace: String,
    created_ms: i64,
    format: u8,
    sha256: String,
    notes: usize,
    payload: String,
}

fn project(c: &ResolvedConfig) -> String {
    digest(c.cwd.as_os_str().as_encoded_bytes())
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn checkpoint(c: &ResolvedConfig, dir: &Path, id: &str) -> Result<(Archive, Vec<u8>)> {
    ensure!(valid_id(id), "invalid_input: memory backup ID");
    let path = dir.join(format!("{id}.snapshot"));
    let data = bytes_file(&path, MAX_ARCHIVE_BYTES)?;
    ensure!(
        digest(&data) == id,
        "backup_corrupt: memory snapshot checksum"
    );
    let item: Archive = serde_json::from_slice(&data).context("backup_corrupt: invalid record")?;
    ensure!(
        item.version == 1 && item.workspace == project(c),
        "backup_corrupt: incompatible memory backup"
    );
    let raw = STANDARD
        .decode(&item.payload)
        .context("backup_corrupt: invalid payload")?;
    ensure!(
        raw.len() <= MAX && digest(&raw) == item.sha256,
        "backup_corrupt: invalid memory content"
    );
    let (store, version) = decode(&raw)?;
    ensure!(
        item.notes == store.notes.len() && item.format == version,
        "backup_corrupt: memory schema"
    );
    Ok((item, raw))
}

fn info(id: &str, item: &Archive) -> Value {
    json!({"id":id,"created_ms":item.created_ms,"version":item.format,"notes":item.notes,
           "sha256":item.sha256,"status":"verified"})
}

fn inventory(dir: &Path) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for entry in fs::read_dir(dir)? {
        let file = entry?.path();
        if file.extension().is_none_or(|e| e != "snapshot") {
            continue;
        }
        let Some(id) = file
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid_id(s))
        else {
            continue;
        };
        ensure!(
            result.len() < MAX_ARCHIVES,
            "memory_archive_limit: too many snapshots"
        );
        result.push(id.to_owned());
    }
    result.sort();
    Ok(result)
}

fn archive(c: &ResolvedConfig, dir: &Path, raw: &[u8]) -> Result<Value> {
    let (store, version) = decode(raw)?;
    let hash = digest(raw);
    let ids = inventory(dir)?;
    for id in &ids {
        if let Ok((item, _)) = checkpoint(c, dir, id)
            && item.sha256 == hash
        {
            return Ok(info(id, &item));
        }
    }
    ensure!(
        ids.len() < MAX_ARCHIVES,
        "memory_archive_limit: review retained snapshots before creating another"
    );
    let item = Archive {
        version: 1,
        workspace: project(c),
        created_ms: chrono::Utc::now().timestamp_millis(),
        format: version,
        sha256: hash,
        notes: store.notes.len(),
        payload: STANDARD.encode(raw),
    };
    let encoded = serde_json::to_vec(&item)?;
    ensure!(
        encoded.len() <= MAX_ARCHIVE_BYTES,
        "memory_limit: archive too large"
    );
    let id = digest(&encoded);
    let target = dir.join(format!("{id}.snapshot"));
    ensure!(!target.try_exists()?, "backup_conflict: file exists");
    atomic(&target, &encoded)?;
    checkpoint(c, dir, &id)?;
    Ok(info(&id, &item))
}

fn current(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Some(bytes_file(path, MAX)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn revision_of(content: Option<&[u8]>) -> String {
    content.map_or_else(|| "missing".to_owned(), digest)
}

fn summary(data: Option<&[u8]>) -> Value {
    let Some(raw) = data else {
        return json!({"status":"missing"});
    };
    if let Ok((store, format)) = decode(raw) {
        return json!({"status":if format==1 {"legacy"} else {"valid"},
            "version":format,"notes":store.notes.len(),"sha256":digest(raw)});
    }
    // A syntactically valid, newer or unrecognised schema is not a torn write.
    let status = if serde_json::from_slice::<Value>(raw).is_ok() {
        "unsupported"
    } else {
        "corrupt"
    };
    json!({"status":status,"sha256":digest(raw)})
}

fn encoded_upgrade(raw: &[u8]) -> Result<Vec<u8>> {
    let (store, version) = decode(raw)?;
    ensure!(
        version == 1,
        "memory_conflict: only a legacy record can be migrated"
    );
    let bytes = serde_json::to_vec(&store)?;
    ensure!(
        bytes.len() <= MAX,
        "memory_limit: converted notes would exceed storage limit"
    );
    Ok(bytes)
}

fn decision(
    c: &ResolvedConfig,
    op: &str,
    id: &str,
    before: &str,
    after: &str,
    approve: Option<&str>,
) -> Result<(String, bool)> {
    let key = digest(&serde_json::to_vec(&(
        "memory-v1",
        op,
        project(c),
        id,
        before,
        after,
    ))?);
    ensure!(
        approve.is_none_or(|given| given == key),
        "memory_conflict: preview expired"
    );
    Ok((key, approve.is_some()))
}

// Listing and previews must work with read-only state, including a fresh home.
fn existing_dir(c: &ResolvedConfig) -> Result<Option<std::path::PathBuf>> {
    let Some(mut path) = crate::existing_engine_home(&c.home)? else {
        return Ok(None);
    };
    for name in ["workspaces", &project(c), "memory-backups"] {
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(m) => ensure!(
                m.is_dir() && !redirected(&m),
                "unsafe_state_path: memory backup directory"
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(Some(path))
}

/// Keep the same per-project lock across validation, backup and replacement.
/// The original is preserved byte-for-byte before a migration or repair.
pub fn manage(
    c: &ResolvedConfig,
    op: &str,
    id: Option<&str>,
    approval: Option<&str>,
) -> Result<Value> {
    ensure!(c.config.features.memory, "feature_disabled: memory");
    let writing = op == "backup" || approval.is_some();
    let (path, _guard, dir) = if writing {
        let (path, guard) = super::locked(c)?;
        (
            Some(path),
            Some(guard),
            Some(directory(&root(c)?, "memory-backups")?),
        )
    } else {
        (super::path(c)?, None, existing_dir(c)?)
    };
    if op == "remove-backup" {
        let id = id.context("invalid_input: backup id required")?;
        ensure!(valid_id(id), "invalid_input: memory backup ID");
        let file = dir
            .context("backup_missing: no snapshots")?
            .join(format!("{id}.snapshot"));
        let hash = digest(&bytes_file(&file, MAX_ARCHIVE_BYTES)?);
        let (approve, apply) = decision(c, op, id, &hash, "remove", approval)?;
        if apply {
            ensure!(
                digest(&bytes_file(&file, MAX_ARCHIVE_BYTES)?) == hash,
                "backup_conflict: backup changed"
            );
            fs::remove_file(file)?;
        }
        return Ok(json!({"id":id,"sha256":hash,"approval_sha256":approve,"removed":apply}));
    }
    let existing = path.as_deref().map(current).transpose()?.flatten();
    let bytes = existing.as_deref();
    let before = revision_of(bytes);
    match op {
        "backups" => {
            let mut items = Vec::new();
            let Some(dir) = dir else {
                return Ok(json!({"current":summary(bytes),"backups":[],"limit":MAX_ARCHIVES}));
            };
            for id in inventory(&dir)? {
                items.push(match checkpoint(c, &dir, &id) {
                    Ok((item, _)) => info(&id, &item),
                    Err(_) => json!({"id":id,"status":"corrupt"}),
                });
            }
            items.sort_by_key(|v| std::cmp::Reverse(v["created_ms"].as_i64()));
            Ok(json!({"current":summary(bytes),"backups":items,"limit":MAX_ARCHIVES}))
        }
        "backup" => archive(
            c,
            dir.as_deref().context("backup directory required")?,
            bytes.context("memory_missing: no project memory")?,
        ),
        "migrate" => {
            let raw = bytes.context("memory_missing: no legacy memory")?;
            let new = encoded_upgrade(raw)?;
            let after = digest(&new);
            let (approve, apply) = decision(c, op, "", &before, &after, approval)?;
            let mut result = json!({"from":1,"to":2,"current":summary(bytes),"new_sha256":after,
                                 "approval_sha256":approve,"applied":false});
            if apply {
                let path = path.context("memory file required")?;
                result["backup"] =
                    archive(c, dir.as_deref().context("backup directory required")?, raw)?;
                ensure!(
                    current(&path)? == existing,
                    "memory_conflict: data changed during migration"
                );
                atomic(&path, &new)?;
                result["applied"] = json!(true);
            }
            Ok(result)
        }
        "restore" => {
            let id = id.context("invalid_input: memory backup id required")?;
            let dir = dir.context("backup_missing: no snapshots")?;
            let (item, raw) = checkpoint(c, &dir, id)?;
            let view = summary(bytes);
            let reason = if item.sha256 == before {
                "unchanged"
            } else if bytes.is_none() {
                "missing"
            } else if view["status"] == "corrupt" {
                "corrupt"
            } else if item.format == 1 && encoded_upgrade(&raw)? == bytes.unwrap_or_default() {
                "rollback"
            } else {
                "diverged"
            };
            let mut result = json!({"id":id,"status":reason,"current":view,
                                  "backup":info(id,&item),"applied":false});
            if !matches!(reason, "corrupt" | "missing" | "rollback") {
                ensure!(
                    approval.is_none(),
                    "memory_conflict: current notes must be preserved"
                );
                return Ok(result);
            }
            let (approve, apply) = decision(c, op, id, &before, &item.sha256, approval)?;
            result["approval_sha256"] = json!(approve);
            if apply {
                let path = path.context("memory file required")?;
                if reason == "corrupt" {
                    let target = dir.join(format!("{before}.quarantine"));
                    if !target.try_exists()? {
                        atomic(
                            &target,
                            bytes.context("memory_conflict: current record missing")?,
                        )?;
                    }
                    ensure!(
                        digest(&bytes_file(&target, MAX)?) == before,
                        "backup_corrupt: invalid quarantine"
                    );
                    result["quarantined_sha256"] = json!(before);
                }
                ensure!(
                    current(&path)? == existing,
                    "memory_conflict: data changed during restore"
                );
                atomic(&path, &raw)?;
                result["applied"] = json!(true);
            }
            Ok(result)
        }
        _ => anyhow::bail!("invalid_input: unknown memory operation"),
    }
}
