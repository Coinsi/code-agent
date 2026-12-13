//! Operator-initiated remote runs and document/media jobs. Manifests are
//! data. Only the trusted user directory can select endpoints, keys or
//! executables. No operation starts before a bounded, single-use preview.
use crate::{
    artifacts, executions, integrations, local_state::*, permissions, session_ops::redact,
    workspace,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod media;
mod ssh;

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub kind: String,
    pub name: String,
    pub path: PathBuf,
}
struct Output {
    name: String,
    bytes: Vec<u8>,
}
enum Backend {
    Ssh(Box<ssh::Run>),
    Media(Box<media::Run>),
}
struct Prepared {
    info: Value,
    backend: Backend,
    fingerprint: String,
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn dir(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&root(c)?, "transfers")
}
fn file(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    Ok(dir(c)?.join(format!("{}.json", Uuid::parse_str(id)?)))
}
fn registry<T: serde::de::DeserializeOwned>(
    c: &ResolvedConfig,
    name: &str,
) -> Result<BTreeMap<String, T>> {
    integrations::host(c)?;
    let path = c.home.join(name);
    clean_leaf(&path)?;
    if !path.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let map: BTreeMap<String, T> =
        serde_json::from_slice(&workspace::bytes_file(&path, 128 << 10)?)
            .with_context(|| format!("invalid {name}"))?;
    ensure!(
        map.len() <= 32 && map.keys().all(|n| valid_key(n)),
        "invalid registry or integration name"
    );
    Ok(map)
}
fn external(c: &ResolvedConfig, path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute(),
        "integration_dependency: absolute path outside the project required"
    );
    let resolved = fs::canonicalize(path).context("integration_dependency: file unavailable")?;
    ensure!(
        !resolved.starts_with(&c.cwd) && resolved.is_file(),
        "policy_denied: programs, host files and credentials must be outside the project"
    );
    Ok(dunce::simplified(&resolved).to_owned())
}
fn fingerprint(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    ensure!(
        file.metadata()?.len() <= 256 << 20,
        "integration_dependency: executable exceeds 256 MiB"
    );
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut chunk = vec![0; 128 << 10];
    let mut remaining = 256usize << 20;
    loop {
        let count = file.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(count)
            .context("integration_dependency: file grew beyond limit")?;
        hash.update(&chunk[..count]);
    }
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for byte in hash.finish().as_ref() {
        write!(&mut result, "{byte:02x}")?;
    }
    Ok(result)
}
fn input(c: &ResolvedConfig, path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = workspace::checked_path(&c.cwd, path, Some(&c.home))?;
    c.config.policy.check(file.strip_prefix(&c.cwd)?)?;
    workspace::bytes_file(&file, limit)
}
fn prepare(c: &ResolvedConfig, req: &Request) -> Result<Prepared> {
    integrations::host(c)?;
    ensure!(valid_key(&req.name), "invalid integration name");
    ensure!(req.path.as_os_str().len() <= 2048, "invalid path");
    let authority = permissions::fingerprint(c)?;
    let (backend, mut info) = match req.kind.as_str() {
        "ssh" => ssh::prepare(c, req)?,
        "media" => media::prepare(c, req)?,
        _ => bail!("invalid operation"),
    };
    info["request"] = json!(req);
    info["profile"] = json!(c.profile);
    let key = match &backend {
        Backend::Ssh(s) => s.identity(),
        Backend::Media(m) => m.identity(),
    };
    let fingerprint = digest(&serde_json::to_vec(&json!([authority, &info, key]))?);
    Ok(Prepared {
        backend,
        info,
        fingerprint,
    })
}
pub fn available(c: &ResolvedConfig, kind: &str) -> Result<Value> {
    match kind {
        "ssh" => ssh::list(c),
        "media" => media::list(c),
        _ => bail!("invalid operation"),
    }
}
pub fn preview(c: &ResolvedConfig, req: &Request) -> Result<Value> {
    let ready = prepare(c, req)?;
    let key = digest(format!("{}:{}", ready.fingerprint, Uuid::new_v4()).as_bytes());
    let expires = now() + 600_000;
    let p = directory(&dir(c)?, "approvals")?.join(format!("{key}.json"));
    save(
        &p,
        &json!({"expires_ms":expires,"fingerprint":ready.fingerprint,"used":false}),
    )?;
    Ok(
        json!({"scope_sha256":key,"expires_ms":expires,"preview":ready.info,"status":"approval_required"}),
    )
}
fn state(c: &ResolvedConfig, id: &str) -> Result<Value> {
    let p = file(c, id)?;
    let mut v: Value = read(&p)?;
    ensure!(
        v["id"] == id && v["version"] == 1,
        "invalid transfer record"
    );
    if v["status"] == "running" && !executions::leased(&p)? {
        v = read(&p)?;
        if v["status"] == "running" {
            v["status"] = json!("unknown");
            v["error"] = json!(
                "Local owner stopped. Check host effects and charges. Never retry automatically."
            );
        }
    }
    if let Some(o) = v.as_object_mut() {
        o.remove("binding");
    }
    Ok(v)
}
pub fn status(c: &ResolvedConfig, id: &str) -> Result<Value> {
    read_enabled(c)?;
    let v = state(c, id)?;
    if c.config.policy.restricted() {
        return Ok(json!({"id":id,"status":v["status"],"phase":v["phase"],"restricted":true}));
    }
    Ok(v)
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    read_enabled(c)?;
    let mut paths = vec![];
    for entry in fs::read_dir(dir(c)?)? {
        let p = entry?.path();
        if p.extension().is_some_and(|x| x == "json") {
            paths.push((fs::metadata(&p)?.modified()?, p));
        }
    }
    paths.sort_by_key(|t| std::cmp::Reverse(t.0));
    let mut rows = Vec::new();
    for (_, p) in paths.into_iter().take(100) {
        if let Some(id) = p.file_stem().and_then(|n| n.to_str()) {
            let mut row = status(c, id)?;
            if let Some(o) = row.as_object_mut() {
                o.remove("stdout");
                o.remove("stderr");
                o.remove("inputs");
            }
            rows.push(row);
        }
    }
    Ok(json!(rows))
}
pub fn cancel(c: &ResolvedConfig, id: &str) -> Result<Value> {
    ensure!(
        state(c, id)?["status"] == "running",
        "operation is not running"
    );
    save(&file(c, id)?.with_extension("stop"), &true)?;
    Ok(json!({"status":"stopping","id":id}))
}
pub(crate) struct Job {
    id: String,
    path: PathBuf,
    stop: CancellationToken,
    deadline: Instant,
    data: Value,
    _lease: fs::File,
}
impl Job {
    fn progress(&mut self, phase: &str, percent: u8) -> Result<()> {
        self.data["phase"] = json!(phase);
        self.data["progress"] = json!(percent);
        self.data["updated_ms"] = json!(now());
        save(&self.path, &self.data)
    }
    async fn interruption(&self) -> &'static str {
        loop {
            if self.stop.is_cancelled()
                || self
                    .path
                    .with_extension("stop")
                    .try_exists()
                    .unwrap_or(true)
            {
                return "cancelled";
            }
            if Instant::now() >= self.deadline {
                return "timeout";
            }
            tokio::select! {
                _=self.stop.cancelled()=>return "cancelled",
                _=tokio::time::sleep(Duration::from_millis(80))=>{}
            }
        }
    }
    fn stopping(&self) -> bool {
        self.stop.is_cancelled()
            || self
                .path
                .with_extension("stop")
                .try_exists()
                .unwrap_or(true)
            || Instant::now() >= self.deadline
    }
}
struct ResultSet {
    status: String,
    outputs: Vec<Output>,
}
impl ResultSet {
    fn end(status: &str) -> Self {
        Self {
            status: status.into(),
            outputs: vec![],
        }
    }
}

fn begin(
    c: &ResolvedConfig,
    req: &Request,
    key: &str,
    stop: CancellationToken,
) -> Result<(Job, Prepared)> {
    ensure!(
        key.len() == 64 && key.bytes().all(|v| v.is_ascii_hexdigit()),
        "approval_expired: expected preview key"
    );
    ensure!(!stop.is_cancelled(), "transfer_stopped");
    let prepared = prepare(c, req)?;
    ensure!(!stop.is_cancelled(), "transfer_stopped");
    let _guard = lock(&dir(c)?, "registry")?;
    let receipt = directory(&dir(c)?, "approvals")?.join(format!("{key}.json"));
    let grant: Value = read(&receipt).context("approval_expired: preview required")?;
    ensure!(
        grant["used"] == false
            && grant["fingerprint"] == prepared.fingerprint
            && grant["expires_ms"].as_i64().is_some_and(|n| n >= now()),
        "approval_expired: single-use approval required for the current input, command, destination and price"
    );
    let id = Uuid::new_v4().to_string();
    let path = file(c, &id)?;
    let lease = lock(&dir(c)?, &id)?;
    let seconds = prepared.info["timeout_secs"]
        .as_u64()
        .context("missing timeout")?;
    let data = json!({"version":1,"id":id,"request":req,"status":"running","phase":"approved","progress":0,
        "host":prepared.info["host"],"inputs":prepared.info["inputs"],"forward":prepared.info["forward"],
        "cost_limit_usd":prepared.info["cost_limit_usd"],"cost_usd":null,"charge_status":prepared.info["charge_status"],
        "timeout_secs":seconds,"output_type":prepared.info["output_type"],"outputs":[],
        "binding":prepared.fingerprint,"created_ms":now(),"updated_ms":now()});
    save(&receipt, &json!({"used":true,"id":id}))?;
    save(&path, &data)?;
    let job = Job {
        id,
        path,
        stop,
        deadline: Instant::now() + Duration::from_secs(seconds),
        data,
        _lease: lease,
    };
    Ok((job, prepared))
}
async fn complete(
    c: &ResolvedConfig,
    req: &Request,
    mut job: Job,
    prepared: Prepared,
) -> Result<Value> {
    let start = Instant::now();
    let executed:Result<String>=async{
        if job.stopping(){return Ok("cancelled".into())}
        let result=match prepared.backend{
            Backend::Ssh(s)=>s.execute(c,&mut job).await?,
            Backend::Media(m)=>m.execute(c,&mut job).await?,
        };
        if !result.outputs.is_empty(){
            job.progress("checking",90)?;
            let config=c.clone();
            let request=req.clone();
            let outputs=tokio::task::spawn_blocking(move || -> Result<_>{
                let fresh=prepare(&ResolvedConfig::load(Some(&config.home),&config.cwd,config.profile.as_deref())?,&request)?;
                ensure!(fresh.fingerprint==prepared.fingerprint,
                  "source_changed: inputs, program, destination or policy changed after dispatch. Output withheld. Check remote effects.");
                let base=root(&config)?;
                let mut outputs=Vec::new();
                for item in result.outputs{
                    let a=artifacts::publish(&base,&item.bytes,&request.kind,None)?;
                    outputs.push(json!({"name":item.name,"sha256":a.sha256,"bytes":a.bytes,"mime":artifacts::kind(&item.bytes)}));
                }
                Ok(outputs)
            }).await??;
            job.data["outputs"]=json!(outputs);
        }
        Ok(result.status)
    }.await;
    let state = match executed {
        Ok(v) => v,
        Err(e) => {
            let text = redact(&e.to_string().chars().take(480).collect::<String>());
            job.data["error"] = json!(text);
            if job.data["contact"] == "unconfirmed" {
                "unknown".into()
            } else {
                "failed".into()
            }
        }
    };
    job.data["status"] = json!(state);
    job.data["elapsed_ms"] = json!(start.elapsed().as_millis());
    job.progress("finished", 100)?;
    status(c, &job.id)
}
pub async fn run(c: &ResolvedConfig, req: Request, key: &str) -> Result<Value> {
    let stop = CancellationToken::new();
    let (job, ready) = begin(c, &req, key, stop.clone())?;
    let signal = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            stop.cancel()
        }
    });
    let result = complete(c, &req, job, ready).await;
    signal.abort();
    result
}
#[derive(Default, Clone)]
pub(crate) struct Pool {
    stop: CancellationToken,
    active: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}
impl Pool {
    pub(crate) fn start(&self, c: ResolvedConfig, req: Request, key: &str) -> Result<Value> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|h| !h.is_finished());
        ensure!(
            !self.stop.is_cancelled() && active.len() < 4,
            "transfer_busy: up to four operations per workbench"
        );
        let (job, ready) = begin(&c, &req, key, self.stop.child_token())?;
        let id = job.id.clone();
        active.push(tokio::spawn(async move {
            let _ = complete(&c, &req, job, ready).await;
        }));
        Ok(json!({"id":id,"status":"running"}))
    }
    pub(crate) async fn shutdown(&self) {
        self.stop.cancel();
        let active = std::mem::take(&mut *self.active.lock().unwrap_or_else(|e| e.into_inner()));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(7);
        for mut worker in active {
            if tokio::time::timeout_at(deadline, &mut worker)
                .await
                .is_err()
            {
                worker.abort()
            }
        }
    }
}
