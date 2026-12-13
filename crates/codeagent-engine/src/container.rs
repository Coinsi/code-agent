use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

fn docker() -> Command {
    let mut cmd = Command::new("docker");
    let endpoint = if cfg!(windows) {
        "npipe:////./pipe/docker_engine"
    } else {
        "unix:///var/run/docker.sock"
    };
    // Do not inherit provider or integration secrets into the local Docker CLI.
    cmd.args(["--host", endpoint])
        .env_clear()
        .kill_on_drop(true);
    for key in [
        "PATH",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "TMPDIR",
        "USERPROFILE",
        "HOME",
        "LANG",
        "PATHEXT",
        "PROGRAMDATA",
        "LOCALAPPDATA",
        "APPDATA",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd
}

pub async fn resolve_image(reference: &str) -> Result<String> {
    let output = tokio::time::timeout(
        Duration::from_secs(12),
        docker()
            .args(["image", "inspect", "--format", "{{.Id}}", reference])
            .output(),
    )
    .await
    .context("sandbox_unavailable: Docker image lookup timed out")?
    .context("sandbox_unavailable: local Docker CLI unavailable")?;
    let id = String::from_utf8(output.stdout)?.trim().to_owned();
    ensure!(
        output.status.success()
            && id
                .strip_prefix("sha256:")
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "sandbox_unavailable: image must already exist in the local Docker daemon"
    );
    Ok(id)
}

pub fn validate_workspace(cwd: &Path, home: &Path) -> Result<String> {
    ensure!(
        cwd.parent().is_some() && !home.starts_with(cwd) && !cwd.starts_with(home),
        "sandbox_denied: choose a working directory separate from the product home and filesystem root"
    );
    let path = dunce::simplified(cwd)
        .to_str()
        .context("workspace must have a UTF-8 path")?;
    ensure!(
        !path.contains([',', '"', '\n', '\r']),
        "sandbox_denied: invalid Docker bind path"
    );
    Ok(path.to_owned())
}

pub(crate) async fn capture(mut pipe: impl AsyncRead + Unpin) -> Result<(String, bool)> {
    let mut kept = Vec::new();
    let mut buf = [0u8; 4096];
    let mut clipped = false;
    loop {
        let n = pipe.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let take = n.min((16usize << 10).saturating_sub(kept.len()));
        kept.extend_from_slice(&buf[..take]);
        clipped |= take < n;
    }
    Ok((String::from_utf8_lossy(&kept).into_owned(), clipped))
}

pub(crate) fn require_scope(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.features.exec
            && c.config.features.read
            && c.config.features.search
            && c.config.tools.execution >= ToolExecution::ReadOnly
            && !c.config.policy.tool_denied("run_command")
            && c.config.sandbox.docker_image.is_some()
            && !c.config.sandbox.native,
        "policy_denied: Docker runner requires exec, read, search and run_command"
    );
    Ok(())
}

pub async fn run(c: &ResolvedConfig, image: &str, name: &str, command: &str) -> Result<String> {
    ensure!(
        !command.trim().is_empty() && command.len() <= 32 << 10,
        "invalid_input: shell command must be 1–32768 bytes"
    );
    require_scope(c)?;
    let source = validate_workspace(&c.cwd, &c.home)?;
    let ro = if c.config.tools.execution == ToolExecution::WorkspaceWrite {
        ""
    } else {
        ",readonly"
    };
    let mount = format!("type=bind,source={source},target=/workspace{ro}");
    let network = if c.config.sandbox.network {
        "bridge"
    } else {
        "none"
    };
    let mut child = docker()
        .args([
            "run",
            "--rm",
            "--pull",
            "never",
            "--name",
            name,
            "--network",
            network,
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--pids-limit=96",
            "--memory=512m",
            "--cpus=2",
            "--user",
            "65534:65534",
            "--mount",
            &mount,
            "--workdir",
            "/workspace",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=64m",
            "--entrypoint",
            "/bin/sh",
            image,
            "-c",
            command,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().context("Docker stdout")?;
    let stderr = child.stderr.take().context("Docker stderr")?;
    let (status, (stdout, out_cut), (stderr, err_cut)) = tokio::try_join!(
        async { Ok::<_, anyhow::Error>(child.wait().await?) },
        capture(stdout),
        capture(stderr)
    )?;
    if status.code() == Some(125) {
        bail!("sandbox_failed: {stderr}");
    }
    Ok(serde_json::json!({"exit_code":status.code(),"stdout":stdout,"stderr":stderr,"truncated":out_cut || err_cut}).to_string())
}

pub async fn cleanup(name: &str) -> Result<()> {
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        docker().args(["rm", "-f", name]).output(),
    )
    .await??;
    ensure!(
        result.status.success()
            || String::from_utf8_lossy(&result.stderr).contains("No such container"),
        "sandbox_cleanup_failed: cannot confirm stopped container"
    );
    Ok(())
}
