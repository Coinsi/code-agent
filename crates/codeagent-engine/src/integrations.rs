//! User-installed local integrations. The global registry, never project configuration, selects executable paths.
use crate::{
    local_state::*,
    workspace::{bytes_file, checked_path, text_file},
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
pub(crate) fn host(c: &ResolvedConfig) -> Result<()> {
    let conf = &c.config;
    ensure!(
        conf.features.exec
            && conf.features.read
            && conf.features.search
            && conf.tools.execution == ToolExecution::WorkspaceWrite
            && !conf.sandbox.required
            && !conf.sandbox.native
            && conf.sandbox.docker_image.is_none()
            && conf.sandbox.network,
        "policy_denied: external programs require trusted host execution (read, search, exec, workspace_write, network, no isolation). Inspect effective permissions with config explain"
    );
    Ok(())
}
pub fn write_probe(c: &ResolvedConfig) -> Value {
    let probe = |p: &Path| -> Value {
        if !p.is_dir() {
            return json!({"status":"absent"});
        }
        match tempfile::NamedTempFile::new_in(p).and_then(|f| f.close()) {
            Ok(()) => json!({"status":"writable"}),
            Err(e) => json!({"status":"error","kind":format!("{:?}",e.kind())}),
        }
    };
    json!({"home":probe(&c.home),"workspace":if crate::local_state::write_enabled(c).is_ok(){probe(&c.cwd)}else{json!({"status":"not_permitted"})}})
}
/// Optional network diagnostics. Never submit a prompt, invoke a tool or authenticate a model.
pub async fn connectivity(c: &ResolvedConfig) -> Value {
    let mut results = json!({"mcp":{},"model_invoked":false,"provider":"not_configured"});
    if !c.config.sandbox.network {
        return json!({"error":"network_disabled","model_invoked":false});
    }
    if let Some(url) = &c.config.provider.base_url {
        let probe = async {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(6))
                .build()?;
            let reply = client.head(url).send().await?;
            Ok::<_, anyhow::Error>(
                json!({"reachable":true,"status":reply.status().as_u16(),"authentication_tested":false}),
            )
        };
        results["provider"] = probe.await.unwrap_or_else(|_| json!({"reachable":false}));
    }
    let mut projected = c.clone();
    if let Err(e) = crate::packs::activate(&mut projected) {
        results["extensions_error"] = json!(e.to_string());
    }
    for (name, _) in projected.config.mcp_servers.iter().take(32) {
        let item = crate::mcp_http::inspect(&projected, name, "tools", json!({}), false, 8).await;
        results["mcp"][name] = match item {
            Ok(v) => {
                let tools=v["result"]["tools"].as_array().into_iter().flatten().map(|tool|{
                    let schema=crate::schema::check(&tool["inputSchema"],0);
                    json!({"name":tool["name"],"schema_supported":schema.is_ok(),"schema_error":schema.err().map(|e|e.to_string())})
                }).collect::<Vec<_>>();
                json!({"version":v["version"],"connected":true,"tools":tools})
            }
            Err(e) => json!({"connected":false,"error":e.to_string()}),
        };
    }
    results
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Program {
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub origin: Option<String>,
}
pub(crate) fn program(c: &ResolvedConfig, name: &str) -> Result<Program> {
    host(c)?;
    ensure!(valid_key(name), "invalid integration name");
    let reg: BTreeMap<String, Program> = read(&checked_path(
        &c.home,
        Path::new("integrations.json"),
        None,
    )?)?;
    let p = reg
        .into_iter()
        .find(|(k, _)| k == name)
        .context("integration_not_configured")?
        .1;
    ensure!(
        p.command.is_absolute() && p.command.is_file(),
        "invalid integration executable"
    );
    Ok(p)
}
pub(crate) fn env(c: &ResolvedConfig) -> HashMap<String, String> {
    let mut result = HashMap::new();
    for k in [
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
        if c.config.mcp_servers.values().any(|s| {
            s.bearer_token_env
                .as_ref()
                .is_some_and(|e| e.eq_ignore_ascii_case(k))
        }) || c
            .config
            .provider
            .api_key_env
            .as_deref()
            .is_some_and(|x| x.eq_ignore_ascii_case(k))
        {
            continue;
        }
        if let Ok(v) = std::env::var(k) {
            result.insert(k.into(), v);
        }
    }
    result
}
fn command(c: &ResolvedConfig, p: &Program) -> Command {
    let mut cmd = Command::new(&p.command);
    cmd.args(&p.args)
        .current_dir(&c.cwd)
        .env_clear()
        .envs(env(c))
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

pub(crate) async fn pipe(
    c: &ResolvedConfig,
    p: &Program,
    dir: &Path,
    input: &[u8],
    timeout: u64,
) -> Result<Vec<u8>> {
    use crate::executions::{Spec, Tree};
    host(c)?;
    let spec = Spec {
        program: p.command.to_string_lossy().into_owned(),
        args: p.args.clone(),
        timeout_secs: timeout,
        input: Some(String::new()),
    };
    let (mut tree, mut child) = Tree::start(c, dir, &spec)?;
    let mut stdin = child.stdin.take().context("converter stdin")?;
    let mut stdout = child
        .stdout
        .take()
        .context("converter stdout")?
        .take((LIMIT + 1) as u64);
    let stderr = child.stderr.take().context("converter stderr")?;
    let mut out = Vec::new();
    let run = async {
        let send = async {
            stdin.write_all(input).await?;
            stdin.shutdown().await?;
            drop(stdin);
            Ok::<_, anyhow::Error>(())
        };
        let receive = async {
            stdout.read_to_end(&mut out).await?;
            ensure!(out.len() <= LIMIT, "integration_output_limit: 16 MiB");
            Ok::<_, anyhow::Error>(())
        };
        let wait = async {
            let status = child.wait().await?;
            tree.stop()?;
            Ok::<_, anyhow::Error>(status)
        };
        let (status, _, _, (err, _)) =
            tokio::try_join!(wait, send, receive, crate::container::capture(stderr))?;
        ensure!(
            status.success(),
            "integration_failed: {} {}",
            status,
            crate::session_ops::redact(
                &err.lines()
                    .rfind(|line| !line.trim().is_empty())
                    .unwrap_or_default()
                    .chars()
                    .take(350)
                    .collect::<String>()
            )
        );
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result=tokio::time::timeout(Duration::from_secs(timeout),run)=>result.context("integration_timeout")??,
        _=tokio::signal::ctrl_c()=>bail!("integration_cancelled"),
    }
    Ok(out)
}

pub async fn transform(c: &ResolvedConfig, name: &str, path: &Path) -> Result<Value> {
    let p = program(c, name)?;
    let path = checked_path(&c.cwd, path, Some(&c.home))?;
    let data = bytes_file(&path, LIMIT)?;
    let input_sha256 = digest(&data);
    let authority = crate::permissions::fingerprint(c)?;
    let started = std::time::Instant::now();
    let bytes = pipe(c, &p, &c.cwd, &data, 40).await?;
    crate::permissions::revalidate(c, &authority)?;
    ensure!(
        input_sha256 == digest(&bytes_file(&path, LIMIT)?),
        "source_changed: repeat with the current file"
    );
    let object = crate::artifacts::publish(
        &root(c)?,
        &bytes,
        "integration",
        Some(path.strip_prefix(&c.cwd)?),
    )?;
    Ok(
        json!({"integration":name,"status":"completed","input_sha256":input_sha256,"elapsed_ms":started.elapsed().as_millis(),"artifact":object,"cost":null}),
    )
}
pub async fn terminal(
    c: &ResolvedConfig,
    program: &str,
    args: &[String],
    input: Option<&str>,
    rows: u16,
    cols: u16,
) -> Result<Value> {
    host(c)?;
    ensure!(rows > 0 && cols > 0, "invalid terminal size");
    use codex_utils_pty::{ChildFds, TerminalSize, spawn_pty_process};
    let mut proc = spawn_pty_process(
        program,
        args,
        &c.cwd,
        &env(c),
        &None,
        TerminalSize::default(),
        ChildFds::Attached(&[]),
    )
    .await?;
    proc.session.resize(TerminalSize { rows, cols })?;
    if let Some(input) = input {
        proc.session
            .writer_sender()
            .send(input.as_bytes().to_vec())
            .await?;
    }
    let collect = async {
        let mut output = Vec::new();
        let mut exit = None;
        let mut received = true;
        while exit.is_none() || received {
            tokio::select! {
                chunk=proc.stdout_rx.recv(),if received=>match chunk{Some(bytes)=>{ensure!(output.len()+bytes.len()<=1<<20,"PTY output exceeds limit");output.extend(bytes);},None=>received=false},
                code=&mut proc.exit_rx,if exit.is_none()=>{exit=Some(code?);}
            }
        }
        Ok::<_, anyhow::Error>(
            json!({"exit":exit,"output":String::from_utf8_lossy(&output),"rows":rows,"cols":cols}),
        )
    };
    let result = tokio::time::timeout(Duration::from_secs(30), collect).await;
    proc.session.terminate();
    result.context("PTY timeout")?
}

pub async fn runner(
    c: &ResolvedConfig,
    backend: &str,
    script: &str,
    integration: Option<&str>,
) -> Result<Value> {
    ensure!(
        c.config.features.exec
            && c.config.tools.execution >= ToolExecution::ReadOnly
            && !script.is_empty()
            && script.len() <= 32768,
        "policy_denied: runner unavailable"
    );
    if backend == "native" {
        crate::native::probe(c).await?;
        let output = crate::native::run(c, script).await?;
        return Ok(
            json!({"backend":"native","isolation":crate::native::mode(c),"platform":std::env::consts::OS,"output":serde_json::from_str::<Value>(&output)?}),
        );
    }
    if backend == "docker" {
        crate::container::require_scope(c)?;
        let image = crate::container::resolve_image(
            c.config
                .sandbox
                .docker_image
                .as_deref()
                .context("Docker image not configured")?,
        )
        .await?;
        let name = format!("codeagent-{}", uuid::Uuid::new_v4());
        let out = tokio::select! {r=tokio::time::timeout(Duration::from_secs(60),crate::container::run(c,&image,&name,script))=>r.unwrap_or_else(|_|Err(anyhow::anyhow!("runner timeout"))),_=tokio::signal::ctrl_c()=>Err(anyhow::anyhow!("cancelled"))};
        crate::container::cleanup(&name).await?;
        return Ok(json!({"backend":"docker","image":image,"output":out?}));
    }
    let p = program(
        c,
        integration.context("configured SSH integration required")?,
    )?;
    let host = p.origin.as_deref().context("missing SSH destination")?;
    ensure!(
        !host.is_empty()
            && !host.starts_with('-')
            && host
                .bytes()
                .all(|x| x.is_ascii_alphanumeric() || b"._@-".contains(&x)),
        "invalid SSH destination"
    );
    let mut cmd = command(c, &p);
    let o = tokio::time::timeout(
        Duration::from_secs(60),
        cmd.args([
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ClearAllForwardings=yes",
            "--",
            host,
            script,
        ])
        .stdin(Stdio::null())
        .output(),
    )
    .await
    .context("SSH timeout")??;
    ensure!(
        o.stdout.len() + o.stderr.len() <= 1 << 20,
        "SSH output too large"
    );
    Ok(
        json!({"backend":"ssh","host":host,"exit":o.status.code(),"stdout":String::from_utf8_lossy(&o.stdout),"stderr":String::from_utf8_lossy(&o.stderr)}),
    )
}
pub async fn browser(
    c: &ResolvedConfig,
    name: &str,
    path: &Path,
    width: u32,
    height: u32,
) -> Result<Value> {
    ensure!(
        (160..=4096).contains(&width) && (120..=4096).contains(&height),
        "invalid viewport"
    );
    let p = program(c, name)?;
    let file = checked_path(&c.cwd, path, Some(&c.home))?;
    let html = text_file(&file, 2 << 20)?;
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let route = format!("/{nonce}");
    let app = axum::Router::new().route(
        &route,
        axum::routing::get(move || {
            let s = html.clone();
            async move { axum::response::Html(s) }
        }),
    );
    let server = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}{}", server.local_addr()?, route);
    let task = tokio::spawn(async move {
        let _ = axum::serve(server, app).await;
    });
    let temp = tempfile::tempdir()?;
    let shot = temp.path().join("screenshot.png");
    let mut cmd = command(c, &p);
    cmd.args([
        "--headless=new",
        "--disable-gpu",
        "--no-first-run",
        "--disable-background-networking",
        "--disable-sync",
        "--disable-extensions",
        "--disable-component-update",
        "--enable-logging=stderr",
        "--log-level=0",
        "--virtual-time-budget=2000",
        "--dump-dom",
    ])
    .arg(format!(
        "--user-data-dir={}",
        temp.path().join("profile").display()
    ))
    .arg(format!("--window-size={width},{height}"))
    .arg(format!("--screenshot={}", shot.display()))
    .arg(url)
    .stdin(Stdio::null())
    .stderr(Stdio::piped());
    let result = tokio::time::timeout(Duration::from_secs(40), cmd.output()).await;
    task.abort();
    let o = result.context("browser timeout")??;
    ensure!(o.status.success(), "browser failed");
    let png = bytes_file(&shot, LIMIT)?;
    ensure!(
        png.starts_with(b"\x89PNG\r\n\x1a\n"),
        "browser produced no PNG screenshot"
    );
    let root = root(c)?;
    Ok(
        json!({"screenshot":crate::artifacts::publish(&root,&png,"screenshot",None)?,"dom":crate::artifacts::publish(&root,&o.stdout,"browser",None)?,
        "console":String::from_utf8_lossy(&o.stderr).lines().filter(|s|s.contains("CONSOLE")).take(100).collect::<Vec<_>>(),"width":width,"height":height}),
    )
}
pub fn panel(c: &ResolvedConfig, title: &str, path: &Path) -> Result<Value> {
    use base64::Engine;
    read_enabled(c)?;
    ensure!(title.len() <= 256, "invalid panel title");
    let actual = checked_path(&c.cwd, path, Some(&c.home))?;
    let relative = actual.strip_prefix(&c.cwd)?;
    c.config.policy.check(relative)?;
    let html = text_file(&actual, 256 << 10)?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(html);
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    let page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; frame-src data:; style-src 'unsafe-inline'; form-action 'none'\"><title>{title}</title><style>body{{font:16px system-ui;margin:1.5rem}}iframe{{border:0;width:100%;height:80vh}}</style><h1>{title}</h1><iframe title=\"{title}\" sandbox referrerpolicy=\"no-referrer\" src=\"data:text/html;base64,{encoded}\"></iframe></html>"
    );
    Ok(
        json!({"mime":"text/html","artifact":crate::artifacts::publish(&root(c)?,page.as_bytes(),"panel",Some(relative))?,"permissions":[]}),
    )
}
