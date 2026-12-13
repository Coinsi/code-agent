//! Worktree integration is operator-driven. Simulate using immutable Git
//! objects, merge into the isolated checkout only, and keep the primary
//! checkout fast-forward-only. No automatic reset or conflict resolution.
use super::*;
use crate::{changes, workspace};

pub(super) async fn head(dir: &Path) -> Result<String> {
    git(dir, &["rev-parse", "--verify", "HEAD"]).await
}
pub(super) async fn pending(dir: &Path) -> Result<Option<String>> {
    let path = git(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "MERGE_HEAD",
        ],
    )
    .await?;
    let path = PathBuf::from(path);
    ensure!(path.is_absolute(), "invalid merge metadata");
    if !path.try_exists()? {
        return Ok(None);
    }
    let id = git(dir, &["rev-parse", "--verify", "MERGE_HEAD"]).await?;
    Ok(Some(id))
}

pub(super) async fn ignored(dir: &Path) -> Result<bool> {
    let entries = git(
        dir,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "-z",
        ],
    )
    .await?;
    Ok(!entries.is_empty())
}

pub(super) async fn unresolved(dir: &Path) -> Result<Vec<String>> {
    let s = git(dir, &["diff", "--name-only", "--diff-filter=U", "-z", "--"]).await?;
    Ok(s.split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

pub(super) fn safe_merge_settings(c: &ResolvedConfig) -> Result<()> {
    let names = crate::review::git(
        &c.cwd,
        &["config", "--null", "--name-only", "--list"],
        1 << 20,
    )?;
    for raw in names.split(|v| *v == 0) {
        let key = std::str::from_utf8(raw)?.to_ascii_lowercase();
        ensure!(
            !(key.starts_with("merge.") && key.ends_with(".driver")
                || key.starts_with("branch.") && key.ends_with(".mergeoptions")),
            "worktree_manual_merge_required: review custom drivers and merge options in Git"
        );
    }
    Ok(())
}

/// Files with skip-worktree or assume-unchanged can hide local modifications
/// even when status is clean. Leave them for manual Git operations.
pub(super) async fn ordinary_index(dir: &Path) -> Result<()> {
    let flags = git(dir, &["ls-files", "-v", "-z"]).await?;
    ensure!(
        flags
            .split('\0')
            .filter(|v| !v.is_empty())
            .all(|v| v.starts_with("H ") || v.starts_with("M ")),
        "worktree_manual_merge_required: sparse or hidden index entries"
    );
    let metadata = PathBuf::from(git(dir, &["rev-parse", "--absolute-git-dir"]).await?);
    for state in [
        "rebase-apply",
        "rebase-merge",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "sequencer",
    ] {
        ensure!(
            !metadata.join(state).try_exists()?,
            "worktree_manual_merge_required: another Git operation is pending"
        );
    }
    Ok(())
}

/// Include raw bytes of untracked, unmerged and modified files in the
/// confirmation digest. A rendered diff may skip some or normalize line endings.
async fn local_stamp(target: &ResolvedConfig) -> Result<String> {
    let files = git(
        &target.cwd,
        &[
            "ls-files",
            "--modified",
            "--deleted",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
        ],
    )
    .await?;
    let mut changed = Vec::new();
    let mut remaining = 32_usize << 20;
    for name in files.split('\0').filter(|n| !n.is_empty()) {
        ensure!(
            changed.len() < 128,
            "worktree_too_large: review changes in Git"
        );
        let path = target.cwd.join(name);
        let value = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
            Ok(_) => {
                let path =
                    workspace::checked_path(&target.cwd, Path::new(name), Some(&target.home))?;
                let bytes = workspace::bytes_file(&path, remaining.min(8 << 20))?;
                remaining -= bytes.len();
                Some(digest(&bytes))
            }
        };
        changed.push((name, value));
    }
    Ok(digest(&serde_json::to_vec(&changed)?))
}

pub(super) async fn revision(c: &ResolvedConfig, target: &ResolvedConfig) -> Result<String> {
    let dir = &target.cwd;
    let stamp = json!({
        "permissions":crate::permissions::fingerprint(c)?,
        "workspace":dir,
        "primary":head(&c.cwd).await?,
        "primary_ref":git(&c.cwd,&["rev-parse","--abbrev-ref","HEAD"]).await?,
        "head":head(dir).await?,
        "merge":pending(dir).await?,
        "status":git(dir,&["status","--porcelain","-uall","-z"]).await?,
        "index":digest(git(dir,&["diff-index","--cached","--raw","--no-abbrev","--no-ext-diff","--no-textconv","-z","HEAD","--"]).await?.as_bytes()),
        "local":local_stamp(target).await?,
    });
    Ok(digest(&serde_json::to_vec(&stamp)?))
}
pub(super) async fn consistency(
    c: &ResolvedConfig,
    target: &ResolvedConfig,
    expected: &str,
) -> Result<()> {
    ensure!(
        expected == revision(c, target).await?,
        "worktree_changed: review the updated changes before confirming"
    );
    Ok(())
}

async fn plan(c: &ResolvedConfig, target: &ResolvedConfig) -> Result<Value> {
    let dir = &target.cwd;
    let primary = head(&c.cwd).await?;
    let worker = head(dir).await?;
    ensure!(
        pending(dir).await?.is_none(),
        "worktree_merge_pending: finish the current merge first"
    );
    ensure!(
        git(dir, &["status", "--porcelain", "-uall"])
            .await?
            .is_empty(),
        "worker has uncommitted changes"
    );
    ordinary_index(dir).await?;
    let base = git(&c.cwd, &["merge-base", &primary, &worker]).await?;
    let mut conflicts = Vec::new();
    let mut tree = String::new();
    let kind = if primary == worker {
        "same"
    } else if base == primary {
        "fast_forward"
    } else if base == worker {
        "behind"
    } else {
        safe_merge_settings(c)?;
        safe_merge_settings(target)?;
        let (code, out, _) = result(
            dir,
            &[
                "merge-tree",
                "--write-tree",
                "-z",
                "--no-messages",
                "--name-only",
                &worker,
                &primary,
            ],
        )
        .await?;
        ensure!(
            matches!(code, 0 | 1),
            "worktree_merge_preview_failed: Git with merge-tree --write-tree is required"
        );
        let mut parts = out.split('\0');
        tree = parts.next().context("missing tree id")?.to_owned();
        ensure!(
            matches!(tree.len(), 40 | 64) && tree.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid merge-tree output"
        );
        if code == 1 {
            conflicts = parts
                .take_while(|s| !s.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>();
            "conflict"
        } else {
            "diverged"
        }
    };
    let delta = |from: &str, to: &str| {
        vec![
            "-c".to_owned(),
            "core.quotePath=false".into(),
            "diff".into(),
            "--no-color".into(),
            "--no-ext-diff".into(),
            "--no-textconv".into(),
            from.into(),
            to.into(),
            "--".into(),
        ]
    };
    let diff = async |from: &str, to: &str| -> Result<String> {
        let argv = delta(from, to);
        git(dir, &argv.iter().map(String::as_str).collect::<Vec<_>>()).await
    };
    let primary_diff = diff(&base, &primary).await?;
    let worker_diff = diff(&base, &worker).await?;
    let rev = revision(c, target).await?;
    ensure!(
        primary == head(&c.cwd).await? && worker == head(dir).await?,
        "worktree_changed: HEAD moved"
    );
    let scope = digest(&serde_json::to_vec(&json!([
        rev, kind, tree, conflicts, base, worker, primary
    ]))?);
    Ok(
        json!({"kind":kind,"base":base,"head":worker,"primary":primary,"conflicts":conflicts,
        "primary_diff":primary_diff,"worker_diff":worker_diff,"revision":rev,"scope_sha256":scope}),
    )
}
pub(super) async fn sync(
    c: &ResolvedConfig,
    target: &ResolvedConfig,
    name: &str,
    approval: Option<&str>,
) -> Result<Value> {
    let mut preview = plan(c, target).await?;
    let Some(approval) = approval else {
        return Ok(preview);
    };
    ensure!(
        preview["scope_sha256"] == approval,
        "worktree_changed: synchronization preview expired"
    );
    ensure!(
        matches!(preview["kind"].as_str(), Some("diverged" | "conflict")),
        "worktree_sync_unavailable: expected two divergent branches"
    );
    let id = argument(&preview, "primary")?.to_string();
    let dir = &target.cwd;
    consistency(c, target, argument(&preview, "revision")?).await?;
    let mut write = Receipt::start(&root(c)?, name, "sync", preview["head"].as_str())?;
    let (code, err) = write
        .run(
            dir,
            &[
                "-c",
                "rerere.enabled=false",
                "merge",
                "--no-commit",
                "--no-ff",
                "--no-autostash",
                "--no-overwrite-ignore",
                "--no-edit",
                &id,
            ],
        )
        .await?;
    let paths = unresolved(dir).await?;
    ensure!(
        pending(dir).await?.as_deref() == Some(id.as_str())
            && (code == 0 || code == 1 && !paths.is_empty()),
        "worktree_sync_incomplete: inspect the isolated directory before retrying. {}",
        err.chars().take(300).collect::<String>()
    );
    write.complete(
        if paths.is_empty() {
            "applied"
        } else {
            "conflicted"
        },
        preview["head"].as_str(),
    )?;
    preview["conflicts"] = json!(paths);
    preview["status"] = json!(if paths.is_empty() {
        "ready_to_commit"
    } else {
        "resolve_conflicts"
    });
    preview["primary_unchanged"] = json!(head(&c.cwd).await? == id);
    Ok(preview)
}

fn stage_blob(target: &ResolvedConfig, hash: &str) -> Result<Value> {
    ensure!(
        matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid Git blob"
    );
    let bytes = crate::review::git(&target.cwd, &["cat-file", "blob", hash], 256 << 10)?;
    let (text, encoding) = workspace::decode(&bytes)?;
    Ok(json!({"text":text,"encoding":encoding,"sha256":digest(&bytes)}))
}

pub(super) async fn conflict(target: &ResolvedConfig, path: &str) -> Result<Value> {
    ensure!(
        unresolved(&target.cwd).await?.iter().any(|p| p == path),
        "unknown_conflict: reload the worktree"
    );
    let actual = changes::target(target, path)?;
    let index = git(
        &target.cwd,
        &[
            "--literal-pathspecs",
            "ls-files",
            "--unmerged",
            "-z",
            "--",
            path,
        ],
    )
    .await?;
    let mut report = json!({"path":path});
    for item in index.split('\0').filter(|s| !s.is_empty()) {
        let (entry, key) = item.split_once('\t').context("invalid conflict entry")?;
        let parts = entry.split_whitespace().collect::<Vec<_>>();
        ensure!(
            parts.len() == 3 && key == path && matches!(parts[0], "100644" | "100755"),
            "worktree_manual_merge_required: expected a regular file"
        );
        let side = match parts[2] {
            "1" => "base",
            "2" => "worker",
            "3" => "incoming",
            _ => bail!("invalid conflict stage"),
        };
        report[side] = stage_blob(target, parts[1])?;
    }
    ensure!(
        report["worker"].is_object() && report["incoming"].is_object(),
        "worktree_manual_merge_required: deletion or rename, use Git in the isolated checkout"
    );
    let bytes = workspace::bytes_file(&actual, 256 << 10)?;
    let (text, encoding) = workspace::decode(&bytes)?;
    report["current"] = json!({"text":text,"encoding":encoding,"sha256":digest(&bytes)});
    report["index_sha256"] = json!(digest(index.as_bytes()));
    Ok(report)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolution {
    path: String,
    text: String,
    expected_sha256: String,
    index_sha256: String,
}

pub(super) async fn resolve(target: &ResolvedConfig, input: &str) -> Result<Value> {
    ensure!(input.len() <= 2 << 20, "resolution too large");
    let r: Resolution = serde_json::from_str(input).context("expected resolution JSON")?;
    let before = conflict(target, &r.path).await?;
    ensure!(
        before["index_sha256"] == r.index_sha256
            && before["current"]["sha256"] == r.expected_sha256,
        "worktree_changed: conflict changed since preview"
    );
    ensure!(
        r.text.len() <= 256 << 10 && !markers(&r.text),
        "worktree_manual_merge_required: unresolved markers or content too large"
    );
    // Only replace the reviewed file. Staging is a separate, visible action.
    let current = argument(&before["current"], "text")?;
    let mut content = r.text;
    if current.contains("\r\n") && !content.contains('\r') {
        content = content.replace('\n', "\r\n");
    }
    let changed = if current == content {
        None
    } else {
        Some(changes::batch_locked(
            target,
            &root(target)?,
            &json!({"edits":[{"operation":"replace",
            "path":r.path,"text":content,"expected_sha256":r.expected_sha256}]}),
        )?)
    };
    Ok(json!({"file":r.path,"checkpoint":changed,"staged":false,"commit":false}))
}

pub(super) fn markers(text: &str) -> bool {
    text.lines().any(|line| {
        ["<<<<<<<", ">>>>>>>", "=======", "|||||||"]
            .iter()
            .any(|token| {
                line.starts_with(token)
                    && line[token.len()..]
                        .chars()
                        .next()
                        .is_none_or(|x| x.is_whitespace() || token.starts_with(x))
            })
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unmerged_lines() {
        assert!(markers("<<<<<".repeat(2).as_str()));
        assert!(markers("one\r\n||||||| base\r\ntwo"));
        assert!(markers(">>>>>>> other"));
        assert!(!markers("value = a < b\n"));
    }
}
