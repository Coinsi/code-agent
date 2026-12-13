//! User-invoked Git operations run on an explicitly writable host workspace.
use crate::local_state::*;
mod journal;
use journal::Receipt;
pub mod pulls;
mod sync;
// Local Git commands must not inherit provider or PR credentials. Preserve
// author configuration, but disable implicit fetch and external prompting.
pub(crate) fn environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| {
            matches!(
                name.to_string_lossy().to_ascii_uppercase().as_str(),
                "PATH"
                    | "HOME"
                    | "TMPDIR"
                    | "TMP"
                    | "TEMP"
                    | "PROGRAMDATA"
                    | "COMSPEC"
                    | "SYSTEMROOT"
                    | "WINDIR"
                    | "PATHEXT"
                    | "USERPROFILE"
                    | "HOMEDRIVE"
                    | "HOMEPATH"
                    | "LANG"
                    | "LC_ALL"
                    | "LOCALAPPDATA"
                    | "APPDATA"
                    | "XDG_CONFIG_HOME"
                    | "GIT_AUTHOR_NAME"
                    | "GIT_AUTHOR_EMAIL"
                    | "GIT_COMMITTER_NAME"
                    | "GIT_COMMITTER_EMAIL"
            )
        })
        .collect()
}
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;
fn allowed(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.features.exec
            && c.config.policy.deny_paths.is_empty()
            && c.config.features.read
            && c.config.features.search
            && !c.config.sandbox.required
            && !c.config.sandbox.native
            && c.config.sandbox.docker_image.is_none()
            && c.config.sandbox.network
            && c.config.tools.execution == ToolExecution::WorkspaceWrite,
        "policy_denied: Git changes require trusted host command execution"
    );
    Ok(())
}
async fn result(dir: &Path, args: &[&str]) -> Result<(i32, String, String)> {
    git_process(dir, args, false).await
}
async fn git_process(dir: &Path, args: &[&str], writing: bool) -> Result<(i32, String, String)> {
    use crate::executions::{Spec, Tree};
    let mut options = vec![
        "--no-pager",
        "--no-replace-objects",
        "-c",
        "core.hooksPath=",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "gc.auto=0",
        "-c",
        "maintenance.auto=false",
        "-c",
        "submodule.recurse=false",
    ];
    if !writing {
        options.push("--no-optional-locks");
    }
    options.extend_from_slice(args);
    // A read that compares the index to disk can start a clean filter.
    // Supervise those helpers just like checkout and staging commands.
    let compares_worktree = args
        .iter()
        .take_while(|arg| **arg != "--")
        .any(|arg| matches!(*arg, "status" | "diff" | "merge-tree" | "--modified"));
    let (mut tree, mut child) = if writing || compares_worktree {
        let spec = Spec {
            program: "git".into(),
            args: options.into_iter().map(str::to_owned).collect(),
            input: None,
            timeout_secs: 30,
        };
        let mut env = std::collections::HashMap::new();
        for (k, v) in environment() {
            env.insert(
                k.into_string()
                    .map_err(|_| anyhow::anyhow!("invalid Git environment name"))?,
                v.into_string()
                    .map_err(|_| anyhow::anyhow!("invalid Git environment value"))?,
            );
        }
        env.insert("GIT_NO_LAZY_FETCH".into(), "1".into());
        env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
        let (owner, child) = Tree::start_env(dir, &spec, env)?;
        (Some(owner), child)
    } else {
        let child = Command::new("git")
            .current_dir(dir)
            .kill_on_drop(true)
            .env_clear()
            .envs(environment())
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(options)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        (None, child)
    };
    const LIMIT: usize = 4 << 20;
    async fn read_pipe(pipe: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>> {
        use tokio::io::AsyncReadExt;
        let mut data = Vec::new();
        pipe.take(LIMIT as u64 + 1).read_to_end(&mut data).await?;
        ensure!(data.len() <= LIMIT, "Git output exceeds limit");
        Ok(data)
    }
    let out = child.stdout.take().context("Git stdout")?;
    let err = child.stderr.take().context("Git stderr")?;
    let result = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(
            async { child.wait().await.map_err(anyhow::Error::from) },
            read_pipe(out),
            read_pipe(err)
        )
    })
    .await;
    if let Some(owner) = tree.as_mut() {
        owner.stop()?;
    } else if !matches!(&result, Ok(Ok(_))) {
        let _ = child.start_kill();
    }
    if !matches!(&result, Ok(Ok(_))) {
        let _ = tokio::time::timeout(Duration::from_secs(4), child.wait()).await;
    }
    let (status, stdout, stderr) = result.context("git_timeout")??;
    Ok((
        status.code().context("git_failed: process interrupted")?,
        String::from_utf8(stdout)?,
        String::from_utf8_lossy(&stderr).into_owned(),
    ))
}
async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let (code, out, err) = result(dir, args).await?;
    ensure!(
        code == 0,
        "git_error: {}",
        err.chars().take(2048).collect::<String>()
    );
    Ok(out.trim_end_matches(['\r', '\n']).into())
}
async fn run_tests(c: &ResolvedConfig, dir: &Path, integration: &str) -> Result<Value> {
    let p = crate::integrations::program(c, integration)?;
    let head = git(dir, &["rev-parse", "HEAD"]).await?;
    let spec = crate::executions::Spec {
        program: p.command.to_string_lossy().into_owned(),
        args: p.args,
        timeout_secs: 60,
        input: None,
    };
    let result = crate::executions::run_locked(c, dir, &spec).await?;
    ensure!(
        result["status"] == "completed" && result["exit"] == 0,
        "worktree_test_failed: {} {} {}",
        result["status"],
        result["stderr"]["text"],
        result["error"]
    );
    ensure!(
        git(dir, &["status", "--porcelain"]).await?.is_empty()
            && git(dir, &["rev-parse", "HEAD"]).await? == head,
        "worktree changed during verification"
    );
    Ok(
        json!({"commit":head,"integration":integration,"stdout":result["stdout"]["text"],"exit":result["exit"],"evidence":result["id"],"command_sha256":digest(&serde_json::to_vec(&spec)?)}),
    )
}
pub async fn command(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    value: Option<&str>,
) -> Result<Value> {
    allowed(c)?;
    let _lock = writing(c)?;
    command_locked(c, op, name, value).await
}

pub(crate) async fn command_locked(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    value: Option<&str>,
) -> Result<Value> {
    execute_locked(c, op, name, value, None).await
}

pub async fn command_reviewed(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    value: Option<&str>,
    revision: Option<&str>,
) -> Result<Value> {
    allowed(c)?;
    if matches!(
        op,
        "stage" | "commit" | "resolve" | "verify" | "merge" | "remove"
    ) {
        ensure!(
            revision.is_some(),
            "worktree_changed: open a fresh preview before confirming"
        );
    }
    let _lock = writing(c)?;
    execute_locked(c, op, name, value, revision).await
}

async fn execute_locked(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    value: Option<&str>,
    revision: Option<&str>,
) -> Result<Value> {
    allowed(c)?;
    let root = root(c)?;
    match op {
        "receipts" => return journal::list(&root),
        "acknowledge" => return journal::review(&root, name, value),
        "create" | "stage" | "commit" | "verify" | "merge" | "remove" | "resolve" => {
            journal::ready(&root)?
        }
        "sync" if value.is_some() => journal::ready(&root)?,
        _ => {}
    }
    let parent = c
        .home
        .parent()
        .context("a separate worktree directory is required")?;
    let base = parent.join("codeagent-worktrees");
    ensure!(
        !base.starts_with(&c.cwd) && !base.starts_with(&c.home),
        "choose a product home outside the project for managed worktrees"
    );
    let base = directory(
        &directory(parent, "codeagent-worktrees")?,
        &digest(root.as_os_str().as_encoded_bytes()),
    )?;
    if op == "list" {
        let mut rows = Vec::new();
        for entry in std::fs::read_dir(base)? {
            let e = entry?;
            let key = e.file_name().to_string_lossy().into_owned();
            let m = std::fs::symlink_metadata(e.path())?;
            if !valid_key(&key) || !m.is_dir() || crate::workspace::redirected(&m) {
                continue;
            }
            let src = dunce::simplified(&e.path()).to_owned();
            let expected = format!("codeagent/{key}");
            if git(&src, &["symbolic-ref", "--short", "HEAD"])
                .await
                .ok()
                .as_ref()
                != Some(&expected)
            {
                continue;
            }
            let tid = directory(&root, "workers")?.join(format!("{key}.json"));
            let session = if tid.try_exists()? {
                read::<Value>(&tid)?
            } else {
                Value::Null
            };
            rows.push(json!({"name":key,"worktree":src,"branch":expected,"session":session}));
        }
        rows.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        return Ok(json!(rows));
    }
    ensure!(
        valid_key(name) && !name.starts_with('-'),
        "invalid branch name"
    );
    let branch = format!("codeagent/{name}");
    let dest = base.join(name);
    let work = dunce::simplified(&dest).to_owned();
    let origin = git(&c.cwd, &["rev-parse", "--show-toplevel"]).await?;
    ensure!(
        std::fs::canonicalize(origin)? == c.cwd,
        "choose the repository root"
    );
    let mut target = None;
    let _tree_guard = if op != "create" {
        ensure!(
            work.is_dir()
                && !crate::workspace::redirected(&std::fs::symlink_metadata(&work)?)
                && std::fs::canonicalize(&work)? == dest,
            "unknown managed worktree"
        );
        ensure!(
            git(&work, &["symbolic-ref", "--short", "HEAD"]).await? == branch,
            "worktree branch changed"
        );
        let common = git(
            &work,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        let original = git(
            &c.cwd,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await?;
        ensure!(
            std::fs::canonicalize(common)? == std::fs::canonicalize(original)?,
            "worktree repository changed"
        );
        let mut config = c.clone();
        config.cwd = dest.clone();
        let lease = writing(&config)?;
        target = Some(config);
        Some(lease)
    } else {
        None
    };
    let selected = || target.as_ref().context("missing worktree");
    if let Some(expected) = revision {
        sync::consistency(c, selected()?, expected).await?;
    }
    if matches!(op, "remove" | "merge" | "verify" | "commit") {
        sync::ordinary_index(&work).await?;
        if op != "commit" {
            ensure!(
                sync::pending(&work).await?.is_none(),
                "worktree_merge_pending: commit the resolved merge first"
            );
        }
    }
    match op {
        "sync" => sync::sync(c, selected()?, name, value).await,
        "conflict" => {
            sync::conflict(selected()?, value.context("a conflict path is required")?).await
        }
        "resolve" => sync::resolve(selected()?, value.context("expected resolution JSON")?).await,
        "create" => {
            ensure!(!work.try_exists()?, "worktree already exists");
            let (exists, _, _) = result(
                &c.cwd,
                &[
                    "show-ref",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{branch}"),
                ],
            )
            .await?;
            ensure!(
                exists != 0,
                "worktree_branch_exists: branch retained, choose another name"
            );
            ensure!(
                exists == 1,
                "git_error: cannot verify whether the branch exists"
            );
            let start = git(&c.cwd, &["rev-parse", "--verify", "HEAD"]).await?;
            ensure!(
                value.is_none_or(|commit| commit == start),
                "worktree_conflict: HEAD moved"
            );
            let path = work.to_str().context("non-UTF-8 worktree")?;
            let mut write = Receipt::start(&root, name, op, Some(&start))?;
            write
                .run(&c.cwd, &["worktree", "add", "-b", &branch, path, &start])
                .await?;
            write.complete("applied", Some(&start))?;
            Ok(json!({"branch":branch,"worktree":work,"base":start,"name":name}))
        }
        "history" => {
            let id = value.context("missing thread")?;
            crate::session_ops::timeline(target.as_ref().context("missing worktree")?, id)
        }
        "compare" => {
            let reviewed = sync::revision(c, selected()?).await?;
            ensure!(work.is_dir(), "unknown managed worktree");
            let diff = git(
                &c.cwd,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    &format!("HEAD...{branch}"),
                    "--",
                ],
            )
            .await?;
            let local = crate::review::diff(target.as_ref().context("missing worktree")?)?;
            let proof_path = directory(&root, "tree-tests")?.join(format!("{name}.json"));
            let proof = if proof_path.try_exists()? {
                read::<Value>(&proof_path)?
            } else {
                Value::Null
            };
            let head = git(&work, &["rev-parse", "HEAD"]).await?;
            let current = proof["integration"]
                .as_str()
                .and_then(|name| crate::integrations::program(c, name).ok())
                .map(|p| crate::executions::Spec {
                    program: p.command.to_string_lossy().into_owned(),
                    args: p.args,
                    timeout_secs: 60,
                    input: None,
                })
                .and_then(|s| serde_json::to_vec(&s).ok())
                .map(|serialized| digest(&serialized));
            let status = git(
                &work,
                &[
                    "-c",
                    "core.quotePath=false",
                    "status",
                    "--porcelain",
                    "-uall",
                ],
            )
            .await?;
            let merge = sync::pending(&work).await?;
            let primary = sync::head(&c.cwd).await?;
            let base = git(&work, &["merge-base", &head, &primary]).await?;
            let conflicts = sync::unresolved(&work).await?;
            let has_ignored = sync::ignored(&work).await?;
            sync::consistency(c, selected()?, &reviewed).await?;
            let verified = merge.is_none()
                && proof["commit"] == head
                && status.is_empty()
                && current
                    .as_deref()
                    .is_some_and(|hash| proof["command_sha256"] == hash);
            Ok(
                json!({"branch":branch,"worktree":work,"diff":diff,"local_diff":local,
                "head":head,"verified":verified,"verification":proof,"working_tree":status,
                "revision":reviewed,"primary":primary,"base":base,"merge_pending":merge,
                "has_ignored":has_ignored,"unmerged":conflicts.join("\n"),"conflicts":conflicts}),
            )
        }
        "commit" => {
            let msg = value.context("commit message required")?;
            ensure!(!msg.is_empty() && msg.len() <= 4096, "invalid message");
            ensure!(work.is_dir(), "unknown managed worktree");
            ensure!(
                sync::unresolved(&work).await?.is_empty(),
                "worktree_manual_merge_required: resolve and stage all conflicts"
            );
            let start = sync::head(&work).await?;
            if sync::pending(&work).await?.is_none() {
                let (code, _, _) = result(
                    &work,
                    &[
                        "diff-index",
                        "--cached",
                        "--quiet",
                        "--no-ext-diff",
                        "--no-textconv",
                        &start,
                        "--",
                    ],
                )
                .await?;
                ensure!(code != 0, "nothing_staged: stage a file before committing");
                ensure!(code == 1, "git_error: cannot inspect the staged changes");
            }
            let mut write = Receipt::start(&root, name, op, Some(&start))?;
            write.run(&work, &["commit", "-m", msg]).await?;
            let head = write.head(&work).await?;
            write.complete("applied", Some(&head))?;
            Ok(json!({"commit":head}))
        }
        "stage" => {
            ensure!(work.is_dir(), "unknown managed worktree");
            let relative = value.context("file path required")?;
            let rel = PathBuf::from(relative);
            ensure!(
                !relative.is_empty()
                    && !relative.contains('\\')
                    && !relative
                        .split('/')
                        .any(|s| s.is_empty() || matches!(s, "." | "..")),
                "expected an individual repository path using /"
            );
            c.config.policy.check(&rel)?;
            ensure!(rel.components().all(|c|matches!(c,std::path::Component::Normal(n)if !crate::workspace::private_component(n)&&crate::workspace::valid_component(n))),"invalid stage path");
            let path = work.join(&rel);
            let unmerged = sync::unresolved(&work).await?;
            if path.try_exists()? {
                let actual = crate::workspace::checked_path(
                    &std::fs::canonicalize(&work)?,
                    &rel,
                    Some(&c.home),
                )?;
                ensure!(actual.is_file(), "stage an individual file");
                if unmerged.iter().any(|s| s == relative) {
                    let bytes = crate::workspace::bytes_file(&actual, 256 << 10)?;
                    ensure!(
                        !sync::markers(&crate::workspace::decode(&bytes)?.0),
                        "worktree_manual_merge_required: unresolved conflict markers"
                    );
                }
            } else {
                ensure!(
                    matches!(std::fs::symlink_metadata(&path),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
                    "invalid stage path"
                );
                let files = git(
                    &work,
                    &[
                        "--literal-pathspecs",
                        "ls-files",
                        "-z",
                        "--deduplicate",
                        "--error-unmatch",
                        "--",
                        relative,
                    ],
                )
                .await?;
                ensure!(files == format!("{relative}\0"), "stage an individual file");
                ensure!(
                    !unmerged.iter().any(|s| s == relative),
                    "worktree_manual_merge_required: review deletion in Git"
                );
            }
            let mut write = Receipt::start(&root, name, op, None)?;
            write
                .run(
                    &work,
                    &[
                        "--literal-pathspecs",
                        "add",
                        "--",
                        rel.to_str().context("invalid file path")?,
                    ],
                )
                .await?;
            write.complete("applied", None)?;
            Ok(json!({"staged":rel}))
        }
        "verify" => {
            ensure!(
                work.is_dir() && git(&work, &["status", "--porcelain"]).await?.is_empty(),
                "worker has uncommitted changes"
            );
            let evidence = run_tests(
                c,
                &work,
                value.context("trusted test integration name required")?,
            )
            .await?;
            save(
                &directory(&root, "tree-tests")?.join(format!("{name}.json")),
                &evidence,
            )?;
            Ok(evidence)
        }
        "merge" => {
            ensure!(
                work.is_dir() && git(&work, &["status", "--porcelain"]).await?.is_empty(),
                "worker has uncommitted changes"
            );
            ensure!(
                git(&c.cwd, &["status", "--porcelain"]).await?.is_empty(),
                "primary workspace has uncommitted changes"
            );
            let reviewed = git(&work, &["rev-parse", "--verify", "HEAD"]).await?;
            sync::ordinary_index(&c.cwd).await?;
            ensure!(
                sync::pending(&c.cwd).await?.is_none(),
                "worktree_merge_pending: primary has an unfinished merge"
            );
            let required = value.context("trusted test integration name required")?;
            {
                let proof: Value =
                    read(&directory(&root, "tree-tests")?.join(format!("{name}.json")))?;
                let p = crate::integrations::program(c, required)?;
                let spec = crate::executions::Spec {
                    program: p.command.to_string_lossy().into_owned(),
                    args: p.args,
                    timeout_secs: 60,
                    input: None,
                };
                ensure!(
                    proof["integration"] == required
                        && proof["command_sha256"] == digest(&serde_json::to_vec(&spec)?)
                        && proof["commit"] == reviewed,
                    "branch lacks current test evidence"
                );
            }
            let primary = git(&c.cwd, &["rev-parse", "--verify", "HEAD"]).await?;
            ensure!(
                git(&c.cwd, &["merge-base", &primary, &reviewed]).await? == primary,
                "worktree_conflict: cannot fast-forward, resolve divergence in the retained branch"
            );
            sync::safe_merge_settings(c)?;
            let mut write = Receipt::start(&root, name, op, Some(&primary))?;
            write
                .run(
                    &c.cwd,
                    &[
                        "merge",
                        "--ff-only",
                        "--no-autostash",
                        "--no-overwrite-ignore",
                        &reviewed,
                    ],
                )
                .await?;
            let head = write.head(&c.cwd).await?;
            ensure!(
                head == reviewed,
                "worktree_conflict: HEAD changed during merge, inspect the primary workspace"
            );
            write.complete("applied", Some(&head))?;
            let post=run_tests(c,&c.cwd,required).await.with_context(||format!("post_merge_test_failed: fast-forward applied at {head}, inspect the primary workspace"))?;
            Ok(json!({"merged":branch,"head":head,"post_merge_test":post}))
        }
        "remove" => {
            ensure!(
                work.is_dir() && git(&work, &["status", "--porcelain"]).await?.is_empty(),
                "worktree has changes"
            );
            ensure!(
                !sync::ignored(&work).await?,
                "worktree has ignored files: preserve them before removal"
            );
            let path = work.to_str().context("invalid path")?;
            let start = sync::head(&work).await?;
            let mut write = Receipt::start(&root, name, op, Some(&start))?;
            write.run(&c.cwd, &["worktree", "remove", path]).await?;
            write.complete("applied", None)?;
            Ok(json!({"removed_worktree":name,"retained_branch":branch}))
        }
        "pr-preview" => {
            ensure!(work.is_dir(), "unknown managed worktree");
            let base = value.unwrap_or("HEAD");
            ensure!(valid_key(base) && !base.starts_with('-'), "invalid base");
            Ok(
                json!({"head":branch,"base":base,"commits":git(&c.cwd,&["log","--oneline",&format!("{base}..{branch}")]).await?,"remote_write":false}),
            )
        }
        _ => bail!("unknown Git operation"),
    }
}
