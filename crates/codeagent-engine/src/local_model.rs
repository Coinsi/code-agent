//! One foreground llama.cpp backend. The HTTP port and service key last for
//! this process only. Conversation continuity relies on the file digests.
mod shortcut;
use crate::executions::{Child, Spec, Tree};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{LocalMode, ResolvedConfig};
use ring::digest::{Context as Hasher, SHA256};
pub use shortcut::Shortcut;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub struct Options {
    pub server: PathBuf,
    pub model: PathBuf,
    pub projector: Option<PathBuf>,
    pub device: String,
    pub context: i64,
    pub reasoning_budget: u32,
    pub edit: bool,
}

pub struct Service {
    tree: Tree,
    child: Child,
    scope: LocalMode,
    shortcut: Shortcut,
}
impl Drop for Service {
    fn drop(&mut self) {
        self.scope.retire();
    }
}

fn regular(path: &Path, gguf: bool) -> Result<(PathBuf, String)> {
    let path = path
        .canonicalize()
        .context("local_model_missing: file not found")?;
    ensure!(path.is_file(), "invalid local file");
    if gguf {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("gguf")),
            "local_model_invalid: expected a GGUF file"
        );
    }
    let mut f = File::open(&path)?;
    let meta = f.metadata()?;
    ensure!(
        (4..=512_u64 << 30).contains(&meta.len()),
        "local_model_invalid: file size"
    );
    let mut h = Hasher::new(&SHA256);
    let mut block = vec![0u8; 1 << 20];
    let mut n = 0;
    loop {
        let size = f.read(&mut block)?;
        if size == 0 {
            break;
        }
        if n == 0 && gguf {
            ensure!(
                block[..size].starts_with(b"GGUF"),
                "local_model_invalid: GGUF header missing"
            );
        }
        h.update(&block[..size]);
        n += size as u64;
    }
    let current = path.metadata()?;
    ensure!(
        current.len() == n && meta.len() == n && current.modified()? == meta.modified()?,
        "local_model_changed: restart with unchanged files"
    );
    let digest = h
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    Ok((path, digest))
}

fn file(p: &Path) -> Result<String> {
    Ok(dunce::simplified(p)
        .to_str()
        .context("local path must be UTF-8")?
        .to_owned())
}
struct Launch {
    shortcut: Shortcut,
    config: ResolvedConfig,
    spec: Spec,
    dir: PathBuf,
    key: String,
    origin: String,
    model: String,
}

impl Launch {
    fn validate_pin(&self, pin: &Shortcut) -> Result<()> {
        ensure!(
            pin.server == self.shortcut.server
                && pin.model == self.shortcut.model
                && pin.projector == self.shortcut.projector
                && pin.fingerprint == self.shortcut.fingerprint,
            "本机模型或程序已变更，已阻止启动。请先清除记录并重新核对可信文件"
        );
        Ok(())
    }
}

fn prepare(input: Options, home: Option<&Path>, cwd: &Path) -> Result<Launch> {
    let Options {
        server,
        model,
        projector,
        device,
        context,
        reasoning_budget,
        edit,
    } = input;
    ensure!(
        reasoning_budget <= 2048,
        "invalid reasoning budget: use 0–2048 tokens"
    );
    ensure!(
        !device.is_empty()
            && device.len() <= 64
            && device.as_bytes()[0].is_ascii_alphanumeric()
            && device
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b)),
        "invalid device name"
    );
    let (server, runner) = regular(&server, false)?;
    #[cfg(windows)]
    ensure!(
        server
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
        "the local service must be an executable"
    );
    let (model, weights) = regular(&model, true)?;
    let projector = projector.as_deref().map(|p| regular(p, true)).transpose()?;
    let fingerprint = crate::local_state::digest(&serde_json::to_vec(&(
        &runner,
        &weights,
        projector.as_ref().map(|(_, sha)| sha),
    ))?);
    let shortcut = Shortcut {
        version: 1,
        server: server.clone(),
        model: model.clone(),
        projector: projector.as_ref().map(|(p, _)| p.clone()),
        context,
        reasoning_budget,
        device: device.clone(),
        fingerprint: fingerprint.clone(),
    };
    let alias = model
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 100
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && s.as_bytes()[0].is_ascii_alphanumeric()
        })
        .map(str::to_owned)
        .unwrap_or_else(|| format!("local-{}", &weights[..12]));
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = socket.local_addr()?.port();
    let origin = format!("http://127.0.0.1:{port}");
    let key = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let mut local = LocalMode::new(port, alias.clone(), fingerprint, key.clone());
    local.context = context;
    local.reasoning_budget = reasoning_budget;
    local.images = projector.is_some();
    local.edit = edit;
    local.device = device.clone();
    let config = ResolvedConfig::local(home, cwd, local)?;
    ensure!(
        !config.home.starts_with(&config.cwd),
        "policy_denied: local mode needs a private home outside the project"
    );
    ensure!(
        !config.config.sandbox.required && config.config.sandbox.docker_image.is_none(),
        "policy_denied: a sandbox is required here. Use the configured provider or a separate home with trusted settings"
    );
    ensure!(
        !edit
            || config.config.features.patch
                && config.config.features.read
                && config.config.tools.execution == codeagent_config::ToolExecution::WorkspaceWrite,
        "policy_denied: workspace edits are disabled. Run without --edit for read-only access"
    );
    let dir = server
        .parent()
        .context("missing server directory")?
        .to_path_buf();
    let mut args = [
        "--offline",
        "--no-ui",
        "--no-ui-mcp-proxy",
        "--log-disable",
        "--cors-origins",
        &origin,
        "-m",
        &file(&model)?,
        "--alias",
        &alias,
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--parallel",
        "1",
        "--ctx-size",
        &context.to_string(),
        "--batch-size",
        "512",
        "--ubatch-size",
        "256",
        "-t",
        "4",
        "-tb",
        "4",
        "--jinja",
        "--reasoning",
        if reasoning_budget == 0 { "off" } else { "on" },
        "--temp",
        "0.15",
        "--seed",
        "37",
        "-n",
        "4096",
    ]
    .map(String::from)
    .to_vec();
    if reasoning_budget != 0 {
        // Separate the private stream at the serving boundary. Only answer
        // text and tool calls enter the conversation.
        args.extend([
            "--reasoning-format".to_owned(),
            "deepseek".to_owned(),
            "--reasoning-budget".to_owned(),
            reasoning_budget.to_string(),
        ]);
    }
    if let Some((p, _)) = projector {
        args.extend(["--mmproj".into(), file(&p)?]);
    } else {
        args.push("--no-mmproj".into());
    }
    if device.eq_ignore_ascii_case("cpu") {
        args.extend(["-ngl", "0"].map(String::from));
    } else if !device.eq_ignore_ascii_case("auto") {
        args.extend(["--device", &device, "--split-mode", "none", "-ngl", "80"].map(String::from));
    }
    Ok(Launch {
        shortcut,
        config,
        spec: Spec {
            program: file(&server)?,
            args,
            timeout_secs: 300,
            input: None,
        },
        dir,
        key,
        origin,
        model: alias,
    })
}

async fn discard(mut pipe: impl tokio::io::AsyncRead + Unpin) {
    let _ = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await;
}
impl Service {
    pub async fn start(
        input: Options,
        home: Option<&Path>,
        cwd: &Path,
    ) -> Result<(Self, ResolvedConfig)> {
        Self::start_confirmed(input, home, cwd, None).await
    }
    pub async fn start_confirmed(
        input: Options,
        home: Option<&Path>,
        cwd: &Path,
        expected: Option<&Shortcut>,
    ) -> Result<(Self, ResolvedConfig)> {
        let h = home.map(Path::to_path_buf);
        let wd = cwd.to_path_buf();
        let launch =
            tokio::task::spawn_blocking(move || prepare(input, h.as_deref(), &wd)).await??;
        if let Some(saved) = expected {
            launch.validate_pin(saved)?;
        }
        let mut env = crate::integrations::env(&launch.config);
        env.insert("LLAMA_API_KEY".into(), launch.key.clone());
        let (tree, mut child) = Tree::start_env(&launch.dir, &launch.spec, env)?;
        tokio::spawn(discard(
            child.stdout.take().context("missing local output")?,
        ));
        tokio::spawn(discard(
            child.stderr.take().context("missing local diagnostics")?,
        ));
        let scope = launch
            .config
            .local_mode
            .clone()
            .context("missing local provider scope")?;
        let mut service = Self {
            tree,
            child,
            scope,
            shortcut: launch.shortcut,
        };
        let check = async {
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(4))
                .build()?;
            let started = Instant::now();
            loop {
                ensure!(
                    started.elapsed() < Duration::from_secs(240),
                    "local_model_timeout: check the server version, device and available memory"
                );
                if client
                    .get(format!("{}/health", launch.origin))
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
                {
                    let url = format!("{}/v1/models", launch.origin);
                    let unauth = client.get(&url).send().await?.status();
                    ensure!(
                        matches!(unauth.as_u16(), 401 | 403),
                        "local_model_authentication: unauthenticated access is enabled"
                    );
                    let mut r = client
                        .get(url)
                        .bearer_auth(&launch.key)
                        .send()
                        .await?
                        .error_for_status()?;
                    let mut data = Vec::new();
                    while let Some(block) = r.chunk().await? {
                        ensure!(
                            block.len() + data.len() <= 256 << 10,
                            "local model catalog too large"
                        );
                        data.extend_from_slice(&block);
                    }
                    let catalog: serde_json::Value = serde_json::from_slice(&data)?;
                    ensure!(
                        catalog["data"]
                            .as_array()
                            .is_some_and(|s| s.iter().any(|v| v["id"] == launch.model)),
                        "local_model_changed: model alias missing"
                    );
                    return Ok::<_, anyhow::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        };
        tokio::select! {
            outcome=check=>outcome?,
            stopped=service.child.wait()=>bail!("local_model_start_failed: {}. Check llama-server, GGUF, device, projector and available memory",stopped?),
            _=tokio::signal::ctrl_c()=>bail!("cancelled: model startup interrupted")
        }
        Ok((service, launch.config))
    }
    pub async fn stopped(&mut self) -> Result<()> {
        let result = self.child.wait().await;
        self.scope.retire();
        let status = result?;
        bail!("local_model_exited: {status}. Restart the local workspace to continue.")
    }
    pub async fn stop(&mut self) -> Result<()> {
        self.scope.retire();
        self.tree.stop()?;
        tokio::time::timeout(Duration::from_secs(10), self.child.wait())
            .await
            .context("local model shutdown unconfirmed")??;
        Ok(())
    }
}
