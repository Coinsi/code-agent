//! Opt-in platform confinement. Always probe the selected backend before using a provider.
#[cfg(windows)]
mod windows;
use crate::executions::{Spec, Tree};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use std::{collections::HashMap, path::PathBuf, time::Duration};
#[cfg(windows)]
pub use windows::dispatch as profile_entry;

pub fn available_for(c: &ResolvedConfig) -> Result<PathBuf> {
    #[cfg(not(windows))]
    let _ = c;
    let path: PathBuf = match std::env::consts::OS {
        "linux" => "/usr/bin/bwrap".into(),
        "macos" => "/usr/bin/sandbox-exec".into(),
        #[cfg(windows)]
        "windows" if c.config.sandbox.appcontainer => {
            windows::system()?.join("System32").join("cmd.exe")
        }
        #[cfg(windows)]
        "windows" if c.config.sandbox.wsl_distribution.is_some() => {
            windows::system()?.join("System32").join("wsl.exe")
        }
        _ => bail!(
            "sandbox_unavailable: choose Windows AppContainer, Docker, Linux bubblewrap, macOS sandbox-exec or configure a WSL distribution with bubblewrap"
        ),
    };
    ensure!(
        path.is_absolute() && path.is_file(),
        "sandbox_unavailable: {}",
        path.display()
    );
    Ok(path)
}

pub fn mode(c: &ResolvedConfig) -> &'static str {
    if c.config.sandbox.appcontainer {
        "appcontainer"
    } else if c.config.sandbox.wsl_distribution.is_some() {
        "wsl"
    } else {
        "native"
    }
}

// Do not bind '.' or depend on the WSL startup directory. Require an explicit,
// absolute drive path with the standard WSL automount layout.
fn mount_path(path: &str) -> Result<String> {
    let b = path.as_bytes();
    ensure!(
        b.len() >= 4
            && b[0].is_ascii_alphabetic()
            && b[1..3] == *b":\\"
            && !path[3..].contains([':', '/'])
            && !path[3..].split('\\').any(|p| matches!(p, "" | "." | "..")),
        "sandbox_denied: WSL requires a local drive path"
    );
    Ok(format!(
        "/mnt/{}/{}",
        b[0].to_ascii_lowercase() as char,
        path[3..].replace('\\', "/")
    ))
}

// macOS sh needs to open the root directory to establish the current
// working directory. Match exactly that vnode, never the subtree below it.
// PROJECT comes from sandbox-exec -D and is never interpolated into SBPL.
fn seatbelt_rules(write: bool, network: bool) -> String {
    let mut rules = String::from(
        r#"(version 1)
(deny default)
(allow process-fork)
(allow process-exec)
(allow signal (target self))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read-data (literal "/"))
(allow file-read*
    (subpath "/System")
    (subpath "/usr/bin")
    (subpath "/usr/lib")
    (subpath "/usr/libexec")
    (subpath "/usr/share")
    (subpath "/bin")
    (subpath "/Library/Apple")
    (literal "/dev/null")
    (subpath (param "PROJECT")))
(allow file-write* (literal "/dev/null"))
"#,
    );
    if write {
        rules.push_str(r#"(allow file-write* (subpath (param "PROJECT")))"#);
    }
    if network {
        rules.push_str("(allow network*)");
    }
    rules
}

fn command(
    c: &ResolvedConfig,
    script: &str,
    write: bool,
    timeout_secs: u64,
) -> Result<(Spec, HashMap<String, String>)> {
    let path = crate::container::validate_workspace(&c.cwd, &c.home)?;
    let program = available_for(c)?;
    let mut env = HashMap::new();
    let mut args: Vec<String> = Vec::new();
    let mut add = |parts: &[&str]| args.extend(parts.iter().map(|part| part.to_string()));
    if cfg!(target_os = "macos") {
        let rules = seatbelt_rules(write, c.config.sandbox.network);
        add(&["-D", &format!("PROJECT={path}"), "-p", &rules]);
        env.insert("PATH".into(), "/usr/bin:/bin".into());
        env.insert("LANG".into(), "C".into());
    } else {
        let root = if let Some(distro) = &c.config.sandbox.wsl_distribution {
            for key in [
                "SystemRoot",
                "WINDIR",
                "USERPROFILE",
                "LOCALAPPDATA",
                "TEMP",
                "TMP",
            ] {
                if let Ok(val) = std::env::var(key) {
                    env.insert(key.into(), val);
                }
            }
            env.insert("WSL_UTF8".into(), "1".into());
            // WSL services may outlive the client process. Bound the Linux side too.
            add(&[
                "--distribution",
                distro,
                "--cd",
                "/",
                "--exec",
                "/usr/bin/timeout",
                "--kill-after=2",
                &timeout_secs.to_string(),
                "/usr/bin/bwrap",
            ]);
            mount_path(&path)?
        } else {
            path
        };
        add(&[
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--setenv",
            "HOME",
            "/tmp",
        ]);
        if c.config.sandbox.network {
            add(&[
                "--share-net",
                "--ro-bind-try",
                "/etc/ssl/certs",
                "/etc/ssl/certs",
                "--ro-bind-try",
                "/etc/resolv.conf",
                "/etc/resolv.conf",
            ]);
        }
        add(&["--ro-bind", "/usr", "/usr", "--ro-bind", "/bin", "/bin"]);
        for target in ["/sbin", "/lib", "/lib64"] {
            add(&["--ro-bind-try", target, target]);
        }
        add(&[
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            if write { "--bind" } else { "--ro-bind" },
            &root,
            "/workspace",
            "--chdir",
            "/workspace",
            "--",
        ]);
    }
    add(&["/bin/sh", "-c", script]);
    let spec = Spec {
        program: program.to_str().context("invalid backend path")?.into(),
        args,
        input: None,
        timeout_secs,
    };
    Ok((spec, env))
}

async fn invoke(
    c: &ResolvedConfig,
    script: &str,
    write: bool,
    seconds: u64,
) -> Result<serde_json::Value> {
    let (spec, env) = command(c, script, write, seconds)?;
    let (mut owner, mut child) =
        Tree::start_env(&c.cwd, &spec, env).context("native sandbox launch failed")?;
    let out = child.stdout.take().context("missing native stdout")?;
    let err = child.stderr.take().context("missing native stderr")?;
    let (status, (stdout, a), (stderr, b)) =
        tokio::time::timeout(Duration::from_secs(seconds + 3), async {
            tokio::try_join!(
                async {
                    let status = child.wait().await?;
                    owner.stop()?;
                    Ok::<_, anyhow::Error>(status)
                },
                crate::container::capture(out),
                crate::container::capture(err)
            )
        })
        .await
        .context("native sandbox timeout")??;
    Ok(serde_json::json!({"exit":status.code(),"stdout":stdout,"stderr":stderr,"truncated":a||b}))
}

pub async fn probe(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.sandbox.native && c.config.sandbox.required,
        "policy_denied: native isolation not configured"
    );
    #[cfg(windows)]
    if c.config.sandbox.appcontainer {
        crate::container::validate_workspace(&c.cwd, &c.home)?;
        return windows::probe()
            .await
            .context("sandbox_unavailable: Windows AppContainer probe failed");
    }
    let mut test = if cfg!(target_os = "macos") {
        String::new()
    } else {
        // This fixed program neither writes into the workspace nor makes an
        // outbound request. Do not use the result as proof of host isolation
        // for provider calls or other integrations.
        String::from(
            r#"set -eu
test "$PWD" = /workspace
test ! -e /mnt/c
test ! -e /root
grep -q '^CapEff:[[:space:]]*0000000000000000$' /proc/self/status
grep -q '^Name:[[:space:]]*bwrap$' /proc/1/status
grep -Eq '^[^ ]+ [^ ]+ [^ ]+ [^ ]+ /workspace ro(,| )' /proc/self/mountinfo
"#,
        )
    };
    if !cfg!(target_os = "macos") && !c.config.sandbox.network {
        test.push_str(
            r#"test -r /proc/net/dev
while IFS=: read -r device rest; do
    case "$device" in *"|"*|"" ) ;; *) test "$(printf %s "$device" | tr -d ' ')" = lo;; esac
done < /proc/net/dev
"#,
        );
    }
    test.push_str("printf codeagent-ready");
    // Booting a stopped WSL distribution can include first-login startup.
    // Only the fixed, read-only readiness probe gets this startup allowance.
    // User commands retain their own deadlines and outer turn cancellation.
    let probe_seconds = if c.config.sandbox.wsl_distribution.is_some() {
        42
    } else {
        12
    };
    let result = invoke(c, &test, false, probe_seconds)
        .await
        .context("sandbox_unavailable: native isolation check failed")?;
    ensure!(
        result["exit"] == 0 && result["stdout"] == "codeagent-ready",
        "sandbox_unavailable: native isolation check failed; verify the platform, workspace mount and backend installation"
    );
    Ok(())
}

pub(crate) fn snapshot(c: &ResolvedConfig) -> Result<serde_json::Value> {
    ensure!(
        c.config.sandbox.appcontainer,
        "sandbox_unavailable: use Windows AppContainer"
    );
    #[cfg(windows)]
    {
        windows::approval(c)
    }
    #[cfg(not(windows))]
    bail!("sandbox_unavailable: requires Windows")
}
pub(crate) struct CheckedSnapshot {
    #[cfg(windows)]
    data: windows::Snapshot,
}
pub(crate) fn check_snapshot(
    c: &ResolvedConfig,
    scope: &serde_json::Value,
) -> Result<CheckedSnapshot> {
    ensure!(
        c.config.sandbox.appcontainer && scope["backend"] == "appcontainer",
        "approval_expired: backend changed"
    );
    #[cfg(windows)]
    {
        Ok(CheckedSnapshot {
            data: windows::check_snapshot(c, scope)?,
        })
    }
    #[cfg(not(windows))]
    bail!("sandbox_unavailable: requires Windows")
}
pub async fn run(c: &ResolvedConfig, script: &str) -> Result<String> {
    run_checked(c, script, None).await
}
pub(crate) async fn run_checked(
    c: &ResolvedConfig,
    script: &str,
    scope: Option<CheckedSnapshot>,
) -> Result<String> {
    ensure!(
        c.config.sandbox.native
            && c.config.sandbox.required
            && c.config.features.exec
            && c.config.features.read
            && c.config.features.search
            && c.config.tools.execution >= ToolExecution::ReadOnly
            && !c.config.policy.tool_denied("run_command"),
        "policy_denied: native backend is disabled"
    );
    ensure!(
        !script.trim().is_empty() && script.len() <= 32768 && !script.contains('\0'),
        "invalid native command"
    );
    #[cfg(windows)]
    if c.config.sandbox.appcontainer {
        return windows::run(c, script, scope.map(|v| v.data)).await;
    }
    ensure!(scope.is_none(), "approval_expired: backend changed");
    Ok(invoke(
        c,
        script,
        c.config.tools.execution == ToolExecution::WorkspaceWrite,
        60,
    )
    .await?
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seatbelt_root_access_is_literal_and_write_requires_a_project() {
        let read = seatbelt_rules(false, false);
        assert!(read.contains(r#"(allow file-read-data (literal "/"))"#));
        assert!(!read.contains(r#"(subpath "/")"#));
        assert!(!read.contains(r#"(subpath "/usr")"#));
        assert!(!read.contains("network*"));
        assert_eq!(read.matches("file-write").count(), 1);
        let write = seatbelt_rules(true, false);
        assert_eq!(
            write.strip_prefix(&read).unwrap(),
            r#"(allow file-write* (subpath (param "PROJECT")))"#
        );
        assert_eq!(
            seatbelt_rules(false, true).strip_prefix(&read).unwrap(),
            "(allow network*)"
        );
    }

    #[test]
    fn wsl_workspace_drive_argument() {
        assert_eq!(
            mount_path(r"C:\工作 目录\ok").unwrap(),
            "/mnt/c/工作 目录/ok"
        );
        for bad in [
            r"\\server\share",
            r"C:\",
            r"c:\a\..\b",
            r"D:\a:other",
            "a",
            r"D:foo",
        ] {
            assert!(mount_path(bad).is_err());
        }
    }
}
