//! Content-addressed file edits and conditional undo. Every write has a durable intent.
pub(crate) mod install;
pub mod patch;
use crate::{
    local_state::*,
    workspace::{bytes_file, checked_path},
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Change {
    path: String,
    before: Option<Artifact>,
    after: Option<Artifact>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Edit {
    version: u8,
    id: String,
    status: String,
    files: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
}

pub(crate) fn target(c: &ResolvedConfig, name: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    c.config.policy.check(path)?;
    let leaf = path
        .file_name()
        .and_then(|v| v.to_str())
        .context("path_denied: invalid filename")?;
    ensure!(
        !name
            .split(['\\', '/'])
            .any(|s| s.eq_ignore_ascii_case(".codeagent"))
            && !crate::workspace::private_component(leaf.as_ref())
            && crate::workspace::valid_component(leaf.as_ref()),
        "path_denied: reserved filename"
    );
    let dir = checked_path(
        &c.cwd,
        path.parent().unwrap_or(Path::new("")),
        Some(&c.home),
    )?;
    let full = dir.join(leaf);
    let relative = full.strip_prefix(&c.cwd)?;
    ensure!(
        !relative
            .iter()
            .any(|name| name.eq_ignore_ascii_case(".codeagent")),
        "path_denied: configuration path"
    );
    c.config.policy.check(relative)?;
    ensure!(!full.starts_with(&c.home) && dir.is_dir(), "path_denied");
    clean_leaf(&full)?;
    Ok(full)
}
fn current(c: &ResolvedConfig, root: &Path, name: &str) -> Result<Option<Artifact>> {
    let path = target(c, name)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    Ok(Some(put(root, &bytes_file(&path, LIMIT)?)?))
}
fn record_dir(root: &Path) -> Result<PathBuf> {
    directory(root, "edits")
}
fn record_path(root: &Path, id: &str) -> Result<PathBuf> {
    let id = Uuid::parse_str(id).context("invalid edit id")?;
    Ok(record_dir(root)?.join(format!("{id}.json")))
}
fn install(c: &ResolvedConfig, root: &Path, changes: &[Change]) -> Result<()> {
    for f in changes {
        ensure!(
            current(c, root, &f.path)? == f.before,
            "edit_conflict: {} was modified",
            f.path
        );
        if let Some(a) = &f.after {
            get(root, a)?;
        }
    }
    for f in changes {
        install::write(c, root, f)?;
    }
    Ok(())
}
fn new_edit(
    c: &ResolvedConfig,
    root: &Path,
    files: Vec<Change>,
    thread_id: Option<String>,
) -> Result<Value> {
    let id = Uuid::new_v4().to_string();
    let mut edit = Edit {
        version: 1,
        id: id.clone(),
        status: "pending".into(),
        files,
        created_ms: Some(chrono::Utc::now().timestamp_millis()),
        thread_id,
    };
    let p = record_path(root, &id)?;
    save(&p, &edit)?;
    install(c, root, &edit.files)?;
    edit.status = "applied".into();
    save(&p, &edit)?;
    Ok(serde_json::to_value(edit)?)
}
/// A reference to this turn's observations, never to a fresh filesystem read.
/// Materialize before approval and preserve the pinned digest through installation.
pub(crate) fn resolve_reads(
    args: &mut Value,
    reads: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    fn one(item: &mut Value, reads: &std::collections::BTreeMap<String, String>) -> Result<()> {
        // Only a complete read can supply an implicit hash. Explicit digests
        // never fall back to a later read, including on stale-file conflicts.
        if item["expected_sha256"] == "last_read"
            || (item.get("expected_sha256").is_none()
                && matches!(item["operation"].as_str(), Some("replace" | "splice")))
        {
            let path = argument(item, "path")?;
            let hash=reads.get(path).context("edit_conflict: no successful read_file for this path in the current turn; read it fully or supply its SHA256 explicitly")?;
            item["expected_sha256"] = json!(hash);
        }
        Ok(())
    }
    if let Some(items) = args.get_mut("edits").and_then(Value::as_array_mut) {
        for change in items {
            one(change, reads)?;
        }
    } else {
        one(args, reads)?;
    }
    Ok(())
}

pub fn edit(c: &ResolvedConfig, args: &Value) -> Result<Value> {
    write_enabled(c)?;
    ensure!(
        !c.config.policy.tool_denied("edit_file"),
        "policy_denied: edits disabled"
    );
    let root = root(c)?;
    let _guard = writing(c)?;
    new_edit(c, &root, prepare(c, &root, args)?, None)
}
fn prepare(c: &ResolvedConfig, root: &Path, args: &Value) -> Result<Vec<Change>> {
    write_enabled(c)?;
    let name = argument(args, "path")?;
    let before = current(c, root, name)?;
    let op = argument(args, "operation")?;
    if op == "create" {
        ensure!(before.is_none(), "edit_conflict: destination exists");
    } else {
        let a = before
            .as_ref()
            .context("edit_conflict: source is missing")?;
        ensure!(
            args["expected_sha256"].as_str() == Some(a.sha256.as_str()),
            "edit_conflict: source hash changed"
        );
    }
    let mut files = Vec::new();
    match op {
        "create" | "replace" | "splice" => {
            let original = before
                .as_ref()
                .map(|a| get(root, a))
                .transpose()?
                .unwrap_or_default();
            let (old, encoding) = crate::workspace::decode(&original)?;
            let text = argument(args, "text")?;
            let replacement;
            let updated = if op == "splice" {
                let needle = argument(args, "old_text")?;
                ensure!(
                    !needle.is_empty() && needle != text,
                    "edit_conflict: an exact non-empty change is required"
                );
                let start = old
                    .find(needle)
                    .context("edit_conflict: old_text not found")?;
                let width = needle.chars().next().context("empty needle")?.len_utf8();
                ensure!(
                    !old[start + width..].contains(needle),
                    "edit_conflict: old_text matches multiple locations; include more context"
                );
                replacement = old.replacen(needle, text, 1);
                replacement.as_str()
            } else {
                // Some clients send a full old_text as an extra precondition. Never treat
                // an arbitrary substring as consent to replace the whole file.
                if !args["old_text"].is_null() {
                    let supplied = argument(args, "old_text")?;
                    ensure!(
                        op == "replace" && supplied == old,
                        "edit_conflict: replace expects the entire file in text. Omit old_text, or supply the complete original including its last newline. Use splice for a partial match."
                    );
                }
                text
            };
            let after = put(root, &crate::workspace::encode(updated, encoding)?)?;
            files.push(Change {
                path: name.into(),
                before,
                after: Some(after),
            });
        }
        "delete" => files.push(Change {
            path: name.into(),
            before,
            after: None,
        }),
        "rename" => {
            let dest = argument(args, "destination")?;
            ensure!(
                current(c, root, dest)?.is_none(),
                "edit_conflict: destination exists"
            );
            files.push(Change {
                path: dest.into(),
                before: None,
                after: before.clone(),
            });
            files.push(Change {
                path: name.into(),
                before,
                after: None,
            });
        }
        _ => bail!("unknown edit operation"),
    }
    Ok(files)
}
fn prepare_batch(c: &ResolvedConfig, root: &Path, args: &Value) -> Result<Vec<Change>> {
    let mut files = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let changes = args["edits"].as_array().context("edits must be an array")?;
    ensure!((1..=32).contains(&changes.len()), "expected 1-32 edits");
    for edit in changes {
        for change in prepare(c, root, edit)? {
            let name = target(c, &change.path)?.to_string_lossy().to_lowercase();
            ensure!(seen.insert(name), "edit_conflict: duplicate batch target");
            files.push(change);
        }
    }
    Ok(files)
}
pub fn batch(c: &ResolvedConfig, args: &Value) -> Result<Value> {
    write_enabled(c)?;
    ensure!(
        !c.config.policy.tool_denied("edit_files"),
        "policy_denied: batch edits disabled"
    );
    let root = root(c)?;
    let _guard = writing(c)?;
    batch_locked(c, &root, args)
}
pub(crate) fn batch_locked(c: &ResolvedConfig, root: &Path, args: &Value) -> Result<Value> {
    write_enabled(c)?;
    ensure!(
        !c.config.policy.tool_denied("edit_files"),
        "policy_denied: batch edits disabled"
    );
    new_edit(c, root, prepare_batch(c, root, args)?, None)
}
pub(crate) fn apply_tool(
    c: &ResolvedConfig,
    root: &Path,
    tool: &str,
    args: &Value,
    thread_id: String,
) -> Result<Value> {
    let files = if tool == "edit_files" {
        prepare_batch(c, root, args)?
    } else {
        prepare(c, root, args)?
    };
    apply_files(c, root, files, Some(thread_id))
}
fn apply_files(
    c: &ResolvedConfig,
    root: &Path,
    files: Vec<Change>,
    thread_id: Option<String>,
) -> Result<Value> {
    // Returning a description of the same code with a different line ending
    // is a common failed edit. Keep intentional formatting possible outside
    // verification, but report the exact effect to the model and the client.
    ensure!(
        files.iter().any(|f| f.before != f.after),
        "edit_unchanged: the proposed bytes match the original; apply the actual requested change"
    );
    let mut cosmetic = Vec::new();
    for f in &files {
        if let (Some(a), Some(b)) = (&f.before, &f.after) {
            let old = crate::workspace::decode(&get(root, a)?)?.0;
            let new = crate::workspace::decode(&get(root, b)?)?.0;
            if old.replace("\r\n", "\n").trim_end_matches('\n')
                == new.replace("\r\n", "\n").trim_end_matches('\n')
            {
                cosmetic.push(f.path.clone());
            }
        }
    }
    let mut result = new_edit(c, root, files, thread_id)?;
    if !cosmetic.is_empty() {
        result["line_endings_only"] = json!(cosmetic);
        result["warning"] = json!(
            "Only line endings changed in these files. The implementation is unchanged. Re-read the files before further edits."
        );
    }
    Ok(result)
}
pub(crate) fn proposed(c: &ResolvedConfig, root: &Path, tool: &str, args: &Value) -> Result<Value> {
    let files = if tool == "edit_files" {
        prepare_batch(c, root, args)?
    } else {
        prepare(c, root, args)?
    };
    preview_files(root, &files)
}
fn preview_files(root: &Path, files: &[Change]) -> Result<Value> {
    let mut patches = Vec::new();
    let mut remaining = 128 << 10;
    for f in files {
        let before = f
            .before
            .as_ref()
            .map(|a| get(root, a))
            .transpose()?
            .unwrap_or_default();
        let after = f
            .after
            .as_ref()
            .map(|a| get(root, a))
            .transpose()?
            .unwrap_or_default();
        let text = if before.len() + after.len() <= 256 << 10 {
            crate::workspace::decode(&before)
                .ok()
                .zip(crate::workspace::decode(&after).ok())
        } else {
            None
        };
        let diff = text
            .as_ref()
            .map(|((a, _), (b, _))| {
                similar::TextDiff::from_lines(a, b)
                    .unified_diff()
                    .context_radius(3)
                    .header(
                        if f.before.is_some() {
                            &f.path
                        } else {
                            "/dev/null"
                        },
                        if f.after.is_some() {
                            &f.path
                        } else {
                            "/dev/null"
                        },
                    )
                    .to_string()
            })
            .filter(|d| d.len() <= remaining);
        remaining -= diff.as_ref().map_or(0, String::len);
        let preview = text
            .filter(|((a, _), (b, _))| a.len() + b.len() <= remaining)
            .map(|((a, _), (b, _))| {
                remaining -= a.len() + b.len();
                json!({"original":a,"modified":b})
            });
        patches.push(json!({"path":f.path,"before":f.before,"after":f.after,"unified":diff,"preview":preview}));
    }
    Ok(json!(patches))
}
pub fn inspect(c: &ResolvedConfig, id: Option<&str>) -> Result<Value> {
    read_enabled(c)?;
    let root = root(c)?;
    if let Some(id) = id {
        let e: Edit = read(&record_path(&root, id)?)?;
        let mut states = Vec::new();
        let mut differences = Vec::new();
        for f in &e.files {
            let cur = current(c, &root, &f.path)?;
            states.push(if cur == f.after {
                "after"
            } else if cur == f.before {
                "before"
            } else {
                "diverged"
            });
            let before = f
                .before
                .as_ref()
                .map(|a| get(&root, a))
                .transpose()?
                .unwrap_or_default();
            let after = f
                .after
                .as_ref()
                .map(|a| get(&root, a))
                .transpose()?
                .unwrap_or_default();
            let diff = if before.len() + after.len() <= 256 << 10 {
                crate::workspace::decode(&before)
                    .ok()
                    .zip(crate::workspace::decode(&after).ok())
                    .map(|((a, _), (b, _))| {
                        similar::TextDiff::from_lines(&a, &b)
                            .unified_diff()
                            .header(
                                if f.before.is_some() {
                                    &f.path
                                } else {
                                    "/dev/null"
                                },
                                if f.after.is_some() {
                                    &f.path
                                } else {
                                    "/dev/null"
                                },
                            )
                            .to_string()
                    })
            } else {
                None
            };
            differences.push(json!({"path":f.path,"unified":diff}));
        }
        Ok(json!({"edit":e,"current":states,"diff":differences}))
    } else {
        let mut out = Vec::new();
        for file in fs::read_dir(record_dir(&root)?)? {
            let p = file?.path();
            if p.extension().is_some_and(|v| v == "json") {
                let e: Edit = read(&p)?;
                if e.files
                    .iter()
                    .any(|f| c.config.policy.denied(Path::new(&f.path)))
                {
                    continue;
                }
                out.push(e);
            }
        }
        out.sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then(a.id.cmp(&b.id)));
        Ok(json!(out))
    }
}
pub fn undo(c: &ResolvedConfig, id: &str) -> Result<Value> {
    write_enabled(c)?;
    let root = root(c)?;
    let _guard = writing(c)?;
    let path = record_path(&root, id)?;
    let mut e: Edit = read(&path)?;
    ensure!(
        e.version == 1 && e.status != "undone",
        "already undone or unknown record version"
    );
    let mut undo = Vec::new();
    for f in e.files.iter().rev() {
        let cur = current(c, &root, &f.path)?;
        if cur == f.before && e.status != "applied" {
            continue;
        }
        ensure!(
            cur == f.after,
            "edit_conflict: subsequent change in {}",
            f.path
        );
        undo.push(Change {
            path: f.path.clone(),
            before: f.after.clone(),
            after: f.before.clone(),
        });
    }
    e.status = "undo_pending".into();
    save(&path, &e)?;
    install(c, &root, &undo)?;
    e.status = "undone".into();
    save(&path, &e)?;
    Ok(json!(e))
}
