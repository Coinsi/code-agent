mod compare;
use crate::workspace::{TEXT_LIMIT, checked_path, text_file};
use anyhow::{Context, Result, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
pub use compare::{Scope, snapshot};
use similar::TextDiff;
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn git(cwd: &Path, args: &[&str], limit: usize) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    if args.first() == Some(&"ls-files") && args.contains(&"--modified") {
        // Discover names only, then prevent Git from launching configured clean
        // or long-running filters when it checks the index against worktree data.
        let keys = git(cwd, &["config", "--null", "--name-only", "--list"], 1 << 20)?;
        for key in keys
            .split(|b| *b == 0)
            .filter_map(|b| std::str::from_utf8(b).ok())
        {
            if key.starts_with("filter.")
                && (key.ends_with(".clean")
                    || key.ends_with(".process")
                    || key.ends_with(".required"))
            {
                ensure!(
                    !key.contains(['=', '\n', '\r']),
                    "unsupported Git filter name"
                );
                let value = if key.ends_with(".required") {
                    "false"
                } else {
                    ""
                };
                cmd.args(["-c", &format!("{key}={value}")]);
            }
        }
    }
    let child = cmd
        .current_dir(cwd)
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args)
        .env_clear()
        .envs(crate::git_ops::environment())
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("review_unavailable: Git is required")?;
    read_git(child, limit, std::time::Duration::from_secs(30))
}

// The reviewer runs on synchronous entry points too. Drain the pipe while
// waiting, enforce the limit before waiting for EOF, and keep the deadline
// active even when the process has already closed its stdout.
fn read_git(
    mut child: std::process::Child,
    limit: usize,
    deadline: std::time::Duration,
) -> Result<Vec<u8>> {
    use std::sync::mpsc::{RecvTimeoutError, sync_channel};
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let result = (|| -> Result<Vec<u8>> {
        let pipe = child.stdout.take().context("Git stdout")?;
        let (tx, rx) = sync_channel(1);
        std::thread::Builder::new()
            .name("git-reader".into())
            .spawn(move || {
                let mut data = Vec::new();
                let result = pipe
                    .take((limit as u64).saturating_add(1))
                    .read_to_end(&mut data);
                let _ = tx.send(result.map(|_| data));
            })?;
        let data = rx
            .recv_timeout(deadline.saturating_sub(start.elapsed()))
            .map_err(|e| match e {
                RecvTimeoutError::Timeout => {
                    anyhow::anyhow!("git_timeout: review command timed out")
                }
                RecvTimeoutError::Disconnected => {
                    anyhow::anyhow!("review_unavailable: Git reader stopped")
                }
            })??;
        ensure!(
            data.len() <= limit,
            "review_too_large: Git output exceeded the review budget"
        );
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(
                    status.success(),
                    "review_unavailable: Git could not read this worktree"
                );
                return Ok(data);
            }
            ensure!(
                start.elapsed() < deadline,
                "git_timeout: review command timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

/// Staged diffs compare objects, with external diff and text conversion disabled.
/// Working changes are compared in-process so repository filters never execute.
pub fn diff(c: &ResolvedConfig) -> Result<String> {
    Ok(snapshot(c, &Scope::default())?.text)
}

fn allowed(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.policy.deny_paths.is_empty(),
        "policy_denied: aggregate Git diff disabled by path restrictions"
    );
    ensure!(
        c.config.features.read
            && c.config.features.search
            && c.config.tools.execution >= ToolExecution::ReadOnly,
        "policy_denied: review requires workspace read and search"
    );
    ensure!(
        !c.home.starts_with(&c.cwd) && !c.cwd.starts_with(&c.home),
        "policy_denied: review requires separate product home and workspace"
    );
    Ok(())
}

fn working(c: &ResolvedConfig, paths: &[String]) -> Result<String> {
    let mut out = String::from("Staged changes\n");
    out.push_str(&compare::diff_objects(c, paths, None, None, 64 << 10)?);
    out.push_str("\nUnstaged changes\n");
    let mut args = vec![
        "ls-files",
        "--modified",
        "--deleted",
        "--others",
        "--exclude-standard",
        "--deduplicate",
        "-z",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    compare::pathspec(&mut args, paths);
    let names = git(
        &c.cwd,
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
        256 << 10,
    )?;
    let mut seen = std::collections::BTreeSet::new();
    for field in names.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let name = std::str::from_utf8(field)?;
        if Path::new(name)
            .components()
            .any(|c| crate::workspace::private_component(c.as_os_str()))
        {
            continue;
        }
        ensure!(
            !name.chars().any(char::is_control),
            "review_unavailable: control character in path"
        );
        if !seen.insert(name) {
            continue;
        }
        ensure!(
            seen.len() <= 128,
            "review_too_large: more than 128 changed paths"
        );
        let relative = Path::new(name);
        let path = c.cwd.join(relative);
        let work = if fs_missing(&path) {
            String::new()
        } else {
            let path = checked_path(&c.cwd, relative, Some(&c.home))?;
            match text_file(&path, TEXT_LIMIT) {
                Ok(body) => body,
                Err(_) => {
                    out.push_str(&format!(
                        "Skipped binary, special or oversized file: {name}\n"
                    ));
                    continue;
                }
            }
        };
        let index = git(
            &c.cwd,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--stage",
                "-z",
                "--",
                name,
            ],
            64 << 10,
        )?;
        let old = if index.is_empty() {
            String::new()
        } else {
            let line = std::str::from_utf8(&index)?
                .split('\t')
                .next()
                .context("invalid Git index")?;
            let mut fields = line.split_whitespace();
            if line.split_whitespace().nth(2) != Some("0") {
                out.push_str(&format!(
                    "Unresolved merge conflict (index stages differ): {name}\n"
                ));
                continue;
            }
            let mode = fields.next();
            if !matches!(mode, Some("100644" | "100755")) {
                out.push_str(&format!("Skipped special index entry: {name}\n"));
                continue;
            }
            let hash = fields.next().context("missing Git object")?;
            ensure!(
                (hash.len() == 40 || hash.len() == 64)
                    && hash.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid Git object"
            );
            let blob = git(&c.cwd, &["cat-file", "blob", hash], TEXT_LIMIT)?;
            if blob.contains(&0) {
                out.push_str(&format!("Skipped binary file: {name}\n"));
                continue;
            }
            String::from_utf8_lossy(&blob).into_owned()
        };
        if old.is_empty() && work.is_empty() {
            out.push_str(&format!("Empty path change: {name}\n"));
        }
        out.push_str(
            &TextDiff::from_lines(&old, &work)
                .unified_diff()
                .context_radius(3)
                .header(&format!("a/{name}"), &format!("b/{name}"))
                .to_string(),
        );
        ensure!(
            out.len() <= 128 << 10,
            "review_too_large: diff exceeds 128 KiB"
        );
    }
    Ok(out)
}

fn fs_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

pub fn inspect(c: &ResolvedConfig, action: &str, path: Option<&str>) -> Result<serde_json::Value> {
    use serde_json::json;
    crate::local_state::read_enabled(c)?;
    ensure!(
        c.config.features.search && !c.cwd.starts_with(&c.home) && !c.home.starts_with(&c.cwd),
        "policy_denied: Git requires separate home and read/search access"
    );
    let text = |args: &[&str]| -> Result<String> {
        Ok(String::from_utf8_lossy(&git(&c.cwd, args, 256 << 10)?)
            .trim_end()
            .to_string())
    };
    Ok(match action {
        "info" => {
            let root = text(&["rev-parse", "--show-toplevel"])?;
            let branch = text(&["symbolic-ref", "--short", "HEAD"]).ok();
            let head = text(&["rev-parse", "--short", "--verify", "HEAD"]).ok();
            json!({"root":root,"branch":branch,"head":head})
        }
        "log" => {
            json!({"text":text(&["log","--no-show-signature","--no-decorate","--no-notes","--no-ext-diff","--no-textconv","-30","--format=%h  %cs  %an  %s","--","."])?})
        }
        "blame" => {
            let name = path.context("path required")?;
            c.config.policy.check(Path::new(name))?;
            checked_path(&c.cwd, Path::new(name), Some(&c.home))?;
            json!({"text":text(&["--literal-pathspecs","blame","--no-textconv","--date=short","HEAD","--",name])?})
        }
        _ => anyhow::bail!("unknown Git query"),
    })
}

#[cfg(test)]
mod git_deadline_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn blocked_reader_and_oversized_output_do_not_wait_for_git_forever() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let command = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .env_clear()
                .envs(crate::git_ops::environment())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        };
        let blocked = command(&["hash-object", "--stdin"])?;
        let e = read_git(blocked, 1024, Duration::from_millis(130)).unwrap_err();
        assert!(e.to_string().contains("git_timeout"), "{e}");
        let long = command(&["--version"])?;
        let e = read_git(long, 1, Duration::from_secs(20)).unwrap_err();
        assert!(e.to_string().contains("review_too_large"), "{e}");
        Ok(())
    }
}
