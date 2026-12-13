//! Optional local Playwright host. Browser, Node, package, and any live origin are
//! fixed by the operator. Plans can only name workspace assets and bounded actions.
use crate::{
    executions::{Spec, Tree},
    integrations,
    local_state::*,
    workspace,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncReadExt;
use url::Url;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Host {
    node: PathBuf,
    playwright: PathBuf,
    browser: PathBuf,
    origin: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    entry: String,
    #[serde(default)]
    assets: Vec<String>,
    steps: Vec<Step>,
    width: Option<u32>,
    height: Option<u32>,
    timeout_ms: Option<u32>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    op: String,
    selector: Option<String>,
    value: Option<String>,
    checked: Option<bool>,
}
fn hosts(c: &ResolvedConfig) -> Result<BTreeMap<String, Host>> {
    integrations::host(c)?;
    let file = c.home.join("browsers.json");
    clean_leaf(&file)?;
    if !file.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let map: BTreeMap<String, Host> =
        serde_json::from_slice(&workspace::bytes_file(&file, 64 << 10)?)?;
    ensure!(
        map.len() <= 16 && map.keys().all(|n| valid_key(n)),
        "invalid browser name"
    );
    Ok(map)
}
pub fn list(c: &ResolvedConfig) -> Result<Vec<Value>> {
    Ok(hosts(c)?
        .into_iter()
        .map(|(name, host)| json!({"name":name,"origin":host.origin}))
        .collect())
}
fn trusted(c: &ResolvedConfig, path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && path.is_file(),
        "browser_dependency_missing: absolute path to executable or Playwright package entry required"
    );
    let path = path.canonicalize()?;
    ensure!(
        !path.starts_with(&c.cwd),
        "policy_denied: browser bridge programs must be outside the workspace"
    );
    Ok(dunce::simplified(&path).to_owned())
}
fn file(c: &ResolvedConfig, name: &Path, limit: usize) -> Result<Vec<u8>> {
    c.config.policy.check(name)?;
    let p = workspace::checked_path(&c.cwd, name, Some(&c.home))?;
    c.config.policy.check(p.strip_prefix(&c.cwd)?)?;
    workspace::bytes_file(&p, limit)
}
fn validate(plan: &Plan) -> Result<()> {
    ensure!(
        plan.version == 1
            && plan.entry.len() <= 2048
            && !plan.entry.is_empty()
            && plan.assets.len() <= 96
            && plan.steps.len() <= 48
            && (240..=2560).contains(&plan.width.unwrap_or(1200))
            && (120..=1800).contains(&plan.height.unwrap_or(800))
            && (250..=15000).contains(&plan.timeout_ms.unwrap_or(5000)),
        "invalid browser plan or budget"
    );
    for step in &plan.steps {
        let val = step.value.as_deref().unwrap_or("");
        let target = step.selector.as_deref().unwrap_or("");
        let locator = matches!(
            step.op.as_str(),
            "click" | "fill" | "check" | "select" | "visible" | "text" | "press"
        );
        ensure!(
            target.len() <= 512
                && !target.contains('\0')
                && (!target.is_empty()) == locator
                && val.len() <= 4096,
            "invalid browser selector or value"
        );
        match step.op.as_str() {
            "click" | "visible" | "back" => {
                ensure!(step.value.is_none(), "unexpected browser step value")
            }
            "path" => ensure!(
                val.starts_with('/') && !val.starts_with("//"),
                "expected path"
            ),
            "press" => ensure!(
                matches!(
                    val,
                    "Enter"
                        | "Escape"
                        | "Space"
                        | "Tab"
                        | "ArrowDown"
                        | "ArrowUp"
                        | "ArrowRight"
                        | "ArrowLeft"
                ),
                "invalid key"
            ),
            "check" => ensure!(step.checked.is_some(), "checked required"),
            "fill" | "select" | "text" => ensure!(step.value.is_some(), "missing value"),
            _ => bail!("unsupported browser action"),
        }
    }
    Ok(())
}
struct Prepared {
    payload: Value,
    config: Host,
    preview: Value,
}
fn prepare(c: &ResolvedConfig, host: &str, path: &Path) -> Result<Prepared> {
    ensure!(
        !c.config.policy.tool_denied("browser_flow"),
        "policy_denied"
    );
    let mut config = hosts(c)?.remove(host).context("unknown browser")?;
    config.browser = trusted(c, &config.browser)?;
    config.node = trusted(c, &config.node)?;
    config.playwright = trusted(c, &config.playwright)?;
    let bytes = file(c, path, 128 << 10)?;
    let plan: Plan = serde_json::from_slice(&bytes).context("invalid browser plan")?;
    validate(&plan)?;
    let mut assets = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    let mut size = 0;
    let live = config.origin.is_some();
    let mut entry = if let Some(origin) = &config.origin {
        let url = Url::parse(origin)?;
        ensure!(
            url.scheme() == "http"
                && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
                && url.port().is_some()
                && url.origin().ascii_serialization() == *origin
                && !c.config.policy.deny_origins.contains(origin)
                && plan.assets.is_empty(),
            "policy_denied: configure an exact loopback development origin without any path or credentials"
        );
        url
    } else {
        let mut seen = BTreeSet::new();
        let origin = Url::parse("https://workspace.invalid")?;
        for rel in std::iter::once(&plan.entry).chain(&plan.assets) {
            ensure!(
                rel.len() <= 2048
                    && !rel.contains(['#', '\\', '?', '%'])
                    && rel.split('/').all(|p| !p.starts_with('.') && !p.is_empty()),
                "invalid asset path"
            );
            ensure!(seen.insert(rel), "duplicate asset");
            let mime = match Path::new(rel)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase()
                .as_str()
            {
                "html" | "htm" => "text/html; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "js" | "mjs" => "text/javascript; charset=utf-8",
                "json" => "application/json",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "svg" => "image/svg+xml",
                "webp" => "image/webp",
                "woff2" => "font/woff2",
                "gif" => "image/gif",
                "txt" => "text/plain; charset=utf-8",
                _ => bail!("unsupported asset type"),
            };
            let data = file(c, Path::new(rel), 4 << 20)?;
            size += data.len();
            ensure!(size <= 12 << 20, "asset budget exceeded");
            let url = origin.join(rel)?;
            ensure!(url.origin() == origin.origin(), "invalid asset origin");
            hashes.insert(rel, digest(&data));
            assets.insert(
                url.path().to_owned(),
                json!({"mime":mime,"data":STANDARD.encode(&data)}),
            );
        }
        origin
    };
    let origin = entry.origin().ascii_serialization();
    entry = entry.join(&plan.entry)?;
    ensure!(
        entry.origin().ascii_serialization() == origin
            && entry.username().is_empty()
            && entry.password().is_none()
            && entry.query().is_none()
            && entry.fragment().is_none(),
        "invalid entry path"
    );
    let hash = digest(&serde_json::to_vec(&json!([
        digest(&bytes),
        hashes,
        config.node,
        config.playwright,
        config.browser,
        config.origin,
        crate::permissions::fingerprint(c)?
    ]))?);
    let preview = json!({"sha256":hash,"host":host,"plan":plan,"origin":config.origin,"files":hashes,"bytes":size});
    let payload = json!({"url":entry.as_str(),"origin":origin,"assets":assets,"localServer":live,"steps":plan.steps,
        "browser":config.browser,"playwright":config.playwright,
        "viewport":{"width":plan.width.unwrap_or(1200),"height":plan.height.unwrap_or(800)},"timeout_ms":plan.timeout_ms.unwrap_or(5000)});
    Ok(Prepared {
        payload,
        config,
        preview,
    })
}
pub fn preview(c: &ResolvedConfig, host: &str, path: &Path) -> Result<Value> {
    Ok(prepare(c, host, path)?.preview)
}

pub async fn run(c: &ResolvedConfig, host: &str, path: &Path, expected: &str) -> Result<Value> {
    let request = prepare(c, host, path)?;
    ensure!(
        request.preview["sha256"] == expected,
        "browser_plan_changed: re-open the preview"
    );
    let temp = tempfile::tempdir()?;
    let script = temp.path().join("browser.cjs");
    std::fs::write(&script, include_bytes!("browser.cjs"))?;
    std::fs::write(
        temp.path().join("plan.json"),
        serde_json::to_vec(&request.payload)?,
    )?;
    let spec = Spec {
        program: request.config.node.to_string_lossy().into_owned(),
        args: vec!["browser.cjs".into()],
        timeout_secs: 90,
        input: None,
    };
    let (mut tree, mut child) = Tree::start(c, temp.path(), &spec)?;
    let mut out = Vec::new();
    let mut stdout = child.stdout.take().context("browser stdout")?.take(1048577);
    let stderr = child.stderr.take().context("browser stderr")?;
    let drive = async {
        let read = async {
            stdout.read_to_end(&mut out).await?;
            ensure!(out.len() <= 1 << 20, "browser_report_too_large");
            Ok::<_, anyhow::Error>(())
        };
        let (status, _, (err, _)) = tokio::try_join!(
            async {
                let status = child.wait().await?;
                tree.stop()?;
                Ok::<_, anyhow::Error>(status)
            },
            read,
            crate::container::capture(stderr)
        )?;
        ensure!(
            status.success(),
            "browser_bridge_failed: {}",
            crate::session_ops::redact(err.lines().next().unwrap_or("unknown"))
        );
        Ok::<_, anyhow::Error>(())
    };
    tokio::select! {
        result=tokio::time::timeout(Duration::from_secs(90),drive)=>result.context("browser_timeout")??,
        _=tokio::signal::ctrl_c()=>bail!("browser_cancelled"),
    }
    let mut report: Value =
        serde_json::from_slice(&out).context("invalid browser bridge response")?;
    report["plan_sha256"] = json!(expected);
    report["session"] = json!("new isolated profile, discarded at completion");
    let shot = temp.path().join("view.png");
    if shot.try_exists()? {
        let data = workspace::bytes_file(&shot, LIMIT)?;
        ensure!(
            data.starts_with(b"\x89PNG\r\n\x1a\n"),
            "browser produced no PNG screenshot"
        );
        report["screenshot"] = json!(crate::artifacts::publish(
            &root(c)?,
            &data,
            "screenshot",
            None
        )?);
    } else {
        ensure!(
            report["status"] != "completed",
            "browser screenshot missing"
        );
    }
    Ok(report)
}
