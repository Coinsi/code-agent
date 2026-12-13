use crate::workspace::{checked_path, redirected};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Deserialize, Serialize)]
pub struct Plugin {
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
    #[serde(skip_deserializing)]
    pub root: PathBuf,
    #[serde(skip_deserializing)]
    pub format: String,
    #[serde(skip_deserializing)]
    pub sha256: String,
    #[serde(skip_deserializing)]
    pub manifest: String,
    #[serde(skip_deserializing)]
    pub managed: bool,
    #[serde(skip_deserializing)]
    pub pinned: bool,
}

/// Installed skill packs. Executable declarations have a separate trust path.
pub fn plugins(c: &ResolvedConfig) -> Result<BTreeMap<String, Plugin>> {
    let mut all = BTreeMap::new();
    if !c.config.features.plugins {
        return Ok(all);
    }
    for pack in crate::packs::managed(c)? {
        all.insert(pack.name.clone(), pack);
    }
    if !c.home.join("plugins").try_exists()? {
        return Ok(all);
    }
    let root = checked_path(&c.home, Path::new("plugins"), None)?;
    for (n, entry) in fs::read_dir(&root)?.enumerate() {
        ensure!(
            n < 256,
            "plugin_limit: at most 256 local plugin directories"
        );
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        if !meta.is_dir() || redirected(&meta) {
            continue;
        }
        let dir = checked_path(&root, Path::new(&entry.file_name()), None)?;
        let Some(plugin) = crate::packs::local(&dir)? else {
            continue;
        };
        ensure!(
            all.insert(plugin.name.clone(), plugin).is_none(),
            "duplicate plugin name"
        );
    }
    Ok(all)
}

pub async fn hooks(c: &ResolvedConfig, event: &str, data: Value) -> Result<()> {
    apply_hooks(c, event, data).await.map(|_| ())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HookOutput {
    #[serde(default)]
    version: Option<u8>,
    #[serde(default)]
    decision: Option<String>,
    #[serde(default)]
    arguments: Option<Value>,
    #[serde(default)]
    reason: Option<String>,
}

/// A hook may transform only the argument object of a known dynamic tool.
/// The caller must validate the new object and recompute the entire approval.
pub async fn apply_hooks(
    c: &ResolvedConfig,
    event: &str,
    mut data: Value,
) -> Result<Option<Value>> {
    let Some(hooks) = c.config.hooks.get(event) else {
        return Ok(None);
    };
    ensure!(
        std::env::var_os("CODEAGENT_HOOK_ACTIVE").is_none(),
        "recursive hooks rejected"
    );
    data["version"] = serde_json::json!(1);
    let mut replacement = None;
    for hook in hooks {
        if !hook.tools.is_empty() && !hook.tools.iter().any(|s| data["tool"] == *s) {
            continue;
        }
        let body = serde_json::to_vec(&data)?;
        ensure!(body.len() <= 1 << 20, "hook input exceeds 1 MiB");
        let stdout = tokio::time::timeout(
            Duration::from_millis(hook.timeout_ms.unwrap_or(5000)),
            async {
                let spec = crate::executions::Spec {
                    program: hook
                        .command
                        .to_str()
                        .context("invalid hook executable")?
                        .to_owned(),
                    args: hook.args.clone(),
                    input: Some(String::new()),
                    timeout_secs: 30,
                };
                let (_tree, mut child) = crate::executions::Tree::start_hook(c, &spec)
                    .context("hook executable could not start")?;
                let mut stderr = child
                    .stderr
                    .take()
                    .context("hook stderr unavailable")?
                    .take(65537);
                let mut stdin = child.stdin.take().context("hook input unavailable")?;
                let mut stdout = child
                    .stdout
                    .take()
                    .context("hook output unavailable")?
                    .take(65537);
                let mut buffer = Vec::new();
                let write = async move {
                    stdin.write_all(&body).await?;
                    stdin.shutdown().await
                };
                let read = async {
                    stdout.read_to_end(&mut buffer).await?;
                    if buffer.len() > 65536 {
                        return Err(std::io::Error::other("hook output exceeds 64 KiB"));
                    }
                    Ok(())
                };
                let drain = async {
                    let n = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await?;
                    if n > 65536 {
                        return Err(std::io::Error::other("hook diagnostics exceed 64 KiB"));
                    }
                    Ok(())
                };
                let (_, (), (), status) = tokio::try_join!(write, read, drain, child.wait())?;
                ensure!(status.success(), "hook {event} exited with {status}");
                Ok::<_, anyhow::Error>(buffer)
            },
        )
        .await
        .context("hook deadline exceeded")??;
        if stdout.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let out: HookOutput = serde_json::from_slice(&stdout).context("invalid hook output")?;
        ensure!(
            out.version.is_none_or(|v| v == 1),
            "unsupported hook version"
        );
        let decision = out.decision.as_deref().unwrap_or("allow");
        ensure!(
            matches!(decision, "allow" | "deny"),
            "invalid hook decision"
        );
        if decision == "deny" {
            let reason = out.reason.unwrap_or_default();
            anyhow::bail!(
                "hook_denied: {event} {}",
                reason
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(300)
                    .collect::<String>()
            );
        }
        if let Some(args) = out.arguments {
            ensure!(
                event == "before_tool" && args.is_object(),
                "only before_tool may replace arguments"
            );
            data["arguments"] = args.clone();
            replacement = Some(args);
        }
    }
    Ok(replacement)
}
