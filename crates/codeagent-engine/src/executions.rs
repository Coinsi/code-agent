//! Non-interactive commands. No shell interpolation. Every start has a
//! durable, unique intent and every stop is delivered through an owned lease.
//! Recovery never signals a persisted PID and never repeats an unknown action.
use crate::{artifacts, integrations, local_state::*, permissions, session_ops::redact};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
#[cfg(unix)]
mod watch;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
pub(crate) use tokio::process::Child;
use uuid::Uuid;
#[cfg(unix)]
pub use watch::dispatch as watch_entry;

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub input: Option<String>,
}
fn default_timeout() -> u64 {
    300
}
impl Spec {
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            !self.program.trim().is_empty()
                && self.program.len() <= 4096
                && !self.program.contains('\0')
                && self.args.len() <= 512
                && self.args.iter().map(String::len).sum::<usize>() <= 64 << 10
                && self.args.iter().all(|s| !s.contains('\0'))
                && (1..=86400).contains(&self.timeout_secs)
                && self.input.as_ref().is_none_or(|s| s.len() <= 1 << 20),
            "invalid_input: invalid command, arguments or deadline"
        );
        #[cfg(windows)]
        ensure!(
            ![".cmd", ".bat"]
                .iter()
                .any(|ext| self.program.to_lowercase().ends_with(ext)),
            "invalid_input: batch files require an explicit command interpreter"
        );
        Ok(())
    }
}
pub(crate) struct Tree {
    #[cfg(windows)]
    job: codex_utils_pty::JobObject,
    #[cfg(unix)]
    owner: std::os::unix::net::UnixStream,
    ended: bool,
}
impl Tree {
    pub(crate) fn start(c: &ResolvedConfig, dir: &Path, spec: &Spec) -> Result<(Self, Child)> {
        Self::start_env(dir, spec, integrations::env(c))
    }
    pub(crate) fn start_hook(c: &ResolvedConfig, spec: &Spec) -> Result<(Self, Child)> {
        let mut env = integrations::env(c);
        env.retain(|k, _| {
            matches!(
                k.as_str(),
                "PATH"
                    | "SYSTEMROOT"
                    | "WINDIR"
                    | "COMSPEC"
                    | "PATHEXT"
                    | "TEMP"
                    | "TMP"
                    | "TMPDIR"
                    | "LANG"
            )
        });
        env.insert("CODEAGENT_HOOK_ACTIVE".into(), "1".into());
        Self::start_env(&c.cwd, spec, env)
    }
    #[cfg(unix)]
    pub(crate) fn pty(c: &ResolvedConfig, spec: &Spec, slave: fs::File) -> Result<(Self, Child)> {
        spec.check()?;
        watch::spawn(&c.cwd, spec, integrations::env(c), Some(slave))
    }
    pub(crate) fn start_env(
        dir: &Path,
        spec: &Spec,
        env: std::collections::HashMap<String, String>,
    ) -> Result<(Self, Child)> {
        spec.check()?;
        #[cfg(unix)]
        {
            watch::spawn(dir, spec, env, None)
        }
        #[cfg(windows)]
        {
            use std::process::Stdio;
            let mut cmd = tokio::process::Command::new(&spec.program);
            cmd.current_dir(dir)
                .env_clear()
                .envs(env)
                .args(&spec.args)
                .stdin(if spec.input.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let job = codex_utils_pty::JobObject::create_without_breakaway()?;
            // Unlike the compatibility helper, do not resume after a failed assignment.
            let child = job
                .spawn_contained(&mut cmd)
                .context("process_spawn_failed")?;
            Ok((Self { job, ended: false }, child))
        }
    }
    pub(crate) fn stop(&mut self) -> Result<()> {
        if self.ended {
            return Ok(());
        }
        #[cfg(windows)]
        self.job.terminate()?;
        #[cfg(unix)]
        watch::stop(&mut self.owner)?;
        self.ended = true;
        Ok(())
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
fn dir(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&root(c)?, "executions")
}
fn file(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    Ok(dir(c)?.join(format!("{}.json", Uuid::parse_str(id)?)))
}
fn prepare(c: &ResolvedConfig, s: &Spec, id: &str) -> Result<Value> {
    integrations::host(c)?;
    s.check()?;
    let path = file(c, id)?;
    ensure!(!path.try_exists()?, "duplicate_process_id");
    let data = json!({"schema_version":1,"id":id,"created_ms":chrono::Utc::now().timestamp_millis(),
        "status":"queued","program":redact(&s.program),"arguments_sha256":digest(&serde_json::to_vec(&s.args)?),
        "timeout_secs":s.timeout_secs,"authority":permissions::fingerprint(c)?,"invocation":digest(&serde_json::to_vec(s)?)});
    save(&path, &data)?;
    Ok(data)
}
pub(crate) fn leased(p: &Path) -> Result<bool> {
    let lock = p.with_extension("lock");
    clean_leaf(&lock)?;
    if !lock.try_exists()? {
        return Ok(false);
    }
    let f = fs::OpenOptions::new().read(true).write(true).open(&lock)?;
    match f.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}
pub fn status(c: &ResolvedConfig, id: &str) -> Result<Value> {
    read_enabled(c)?;
    let path = file(c, id)?;
    let mut item: Value = read(&path)?;
    ensure!(
        item["id"] == id && item["schema_version"] == 1,
        "invalid process record"
    );
    if matches!(item["status"].as_str(), Some("running" | "queued")) && !leased(&path)? {
        item = read(&path)?;
        let age = chrono::Utc::now().timestamp_millis() - item["created_ms"].as_i64().unwrap_or(0);
        if item["status"] == "running" || item["status"] == "queued" && age > 20_000 {
            item["status"] = json!("unknown");
            item["error"] = json!("Supervisor stopped. Inspect workspace effects before retrying.");
        }
    }
    if let Some(m) = item.as_object_mut() {
        m.remove("authority");
        m.remove("invocation");
    }
    if !c.config.policy.deny_paths.is_empty() {
        bail!("policy_denied: host output restricted by active file policy")
    }
    Ok(item)
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    read_enabled(c)?;
    let mut rows = Vec::new();
    for entry in fs::read_dir(dir(c)?)? {
        let p = entry?.path();
        if p.extension().is_some_and(|ext| ext == "json")
            && let Some(id) = p.file_stem().and_then(|f| f.to_str())
        {
            let mut row = status(c, id)?;
            if let Some(m) = row.as_object_mut() {
                m.remove("stdout");
                m.remove("stderr");
            }
            rows.push(row);
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r["created_ms"].as_i64()));
    rows.truncate(200);
    Ok(json!(rows))
}
pub fn cancel(c: &ResolvedConfig, id: &str) -> Result<Value> {
    let path = file(c, id)?;
    let entry: Value = read(&path)?;
    ensure!(
        entry["id"] == id && matches!(entry["status"].as_str(), Some("running" | "queued")),
        "process already finished"
    );
    ensure!(
        leased(&path)? || entry["status"] == "queued",
        "unknown_process: no supervisor owns this command"
    );
    atomic(&path.with_extension("cancel"), id.as_bytes())?;
    Ok(json!({"id":id,"status":"stopping"}))
}
pub async fn wait(c: &ResolvedConfig, id: &str, seconds: u64) -> Result<Value> {
    ensure!(seconds <= 86400, "timeout out of range");
    let start = Instant::now();
    loop {
        let item = status(c, id)?;
        if !matches!(item["status"].as_str(), Some("queued" | "running"))
            || start.elapsed().as_secs() >= seconds
        {
            return Ok(item);
        }
        tokio::time::sleep(Duration::from_millis(90)).await;
    }
}
async fn cancelled(p: &Path) -> Result<()> {
    let cancel = p.with_extension("cancel");
    loop {
        if cancel.try_exists()? {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(85)).await;
    }
}
pub(crate) async fn capture(mut pipe: impl AsyncRead + Unpin, buf: &mut Vec<u8>) -> Result<()> {
    let mut chunk = [0u8; 16384];
    loop {
        let n = pipe.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        let count = n.min(LIMIT - buf.len());
        buf.extend_from_slice(&chunk[..count]);
        ensure!(count == n, "output_limit: pipe exceeded 16 MiB");
    }
}
async fn dispatch(
    c: &ResolvedConfig,
    dir: &Path,
    s: &Spec,
    path: &Path,
    data: &mut Value,
) -> Result<()> {
    if path.with_extension("cancel").try_exists()? {
        data["status"] = json!("cancelled");
        return Ok(());
    }
    let (mut tree, mut child) = Tree::start(c, dir, s)?;
    let stdout = child.stdout.take().context("missing stdout")?;
    let stderr = child.stderr.take().context("missing stderr")?;
    let mut stdin = child.stdin.take();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut exit = None;
    let mut cleanup_requested = false;
    let status = async {
        let input = async {
            if let (Some(pipe), Some(content)) = (&mut stdin, &s.input) {
                pipe.write_all(content.as_bytes()).await?;
                pipe.shutdown().await?;
            }
            drop(stdin);
            Ok::<_, anyhow::Error>(())
        };
        let waiting = async {
            let status = child.wait().await?;
            exit = status.code();
            // Close descendants before awaiting EOF. A grandchild may hold both pipes.
            cleanup_requested = true;
            tree.stop()?;
            Ok::<_, anyhow::Error>(status.success())
        };
        let (ok, _, _, _) = tokio::try_join!(
            waiting,
            capture(stdout, &mut out),
            capture(stderr, &mut err),
            input
        )?;
        Ok::<_, anyhow::Error>(if ok { "completed" } else { "failed" })
    };
    let state = tokio::select! {
        state=status=>state,
        result=cancelled(path)=>result.map(|_|"cancelled"),
        _=tokio::signal::ctrl_c()=>Ok("cancelled"),
        _=tokio::time::sleep(Duration::from_secs(s.timeout_secs))=>Ok("timeout"),
    };
    // The owner sends exactly one receipt. Keep its original error instead
    // of overwriting it with EOF on a second read of that receipt.
    if !cleanup_requested {
        tree.stop()?;
    }
    if !matches!(state, Ok("completed" | "failed")) {
        let _ = tokio::time::timeout(Duration::from_secs(4), child.wait())
            .await
            .context("shutdown_unconfirmed: child wait timeout")??;
        data["incomplete"] = json!(true);
    }
    data["exit"] = json!(exit);
    data["status"] = json!(state.as_ref().copied().unwrap_or("failed"));
    if let Err(error) = state {
        data["error"] = json!(format!("{error:#}"));
    }
    let root = root(c)?;
    for (key, bytes) in [("stdout", out), ("stderr", err)] {
        let length = bytes.len();
        let clean = redact(&String::from_utf8_lossy(&bytes));
        let mut stream = json!({"bytes":length,"truncated":length>8192 || clean.len()>8192,
            "text":crate::verification::excerpt(&clean,8192)});
        if length > 0 {
            let object = artifacts::publish(&root, &bytes, "execution", None)?;
            stream["artifact"] = json!(object.sha256);
        }
        data[key] = stream;
    }
    Ok(())
}
async fn run_claim(
    c: &ResolvedConfig,
    dir: &Path,
    spec: &Spec,
    id: &str,
    own_lock: bool,
) -> Result<Value> {
    let path = file(c, id)?;
    let _claim = lock(&self::dir(c)?, id)?;
    let mut data: Value = read(&path)?;
    ensure!(
        data["id"] == id
            && data["status"] == "queued"
            && data["invocation"] == digest(&serde_json::to_vec(spec)?),
        "duplicate or changed process intent"
    );
    let start = Instant::now();
    let attempt = async {
        integrations::host(c)?;
        let _writing = if own_lock { Some(writing(c)?) } else { None };
        let authority = argument(&data, "authority")?.to_owned();
        ensure!(
            authority == permissions::fingerprint(c)?,
            "approval_expired: changed command configuration"
        );
        permissions::revalidate(c, &authority)?;
        data["status"] = json!("running");
        save(&path, &data)?;
        dispatch(c, dir, spec, &path, &mut data).await
    }
    .await;
    if let Err(e) = attempt {
        data["status"] = json!("failed");
        data["error"] = json!(redact(&format!("{e:#}")));
    }
    data["elapsed_ms"] = json!(start.elapsed().as_millis());
    save(&path, &data)?;
    status(c, id)
}
pub(crate) async fn run_locked(c: &ResolvedConfig, dir: &Path, s: &Spec) -> Result<Value> {
    let id = Uuid::new_v4().to_string();
    prepare(c, s, &id)?;
    run_claim(c, dir, s, &id, false).await
}
pub async fn launch(c: &ResolvedConfig, s: &Spec, background: bool) -> Result<Value> {
    let id = Uuid::new_v4().to_string();
    prepare(c, s, &id)?;
    if !background {
        return run_claim(c, &c.cwd, s, &id, true).await;
    }
    let mut cmd = tokio::process::Command::new(std::env::current_exe()?);
    cmd.arg("--home").arg(&c.home).arg("-C").arg(&c.cwd);
    if let Some(profile) = &c.profile {
        cmd.arg("--profile").arg(profile);
    }
    #[cfg(windows)]
    {
        // Stdio::null changes the child's standard streams, but CreateProcess
        // can still duplicate the parent's inherited pipe handles. That keeps
        // callers waiting for EOF until every background process has exited.
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{
            HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
        };
        for h in [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ] {
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                // SAFETY: these are borrowed, live standard handles. Removing
                // the inheritance bit neither closes nor transfers ownership.
                if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) } == 0 {
                    let error = std::io::Error::last_os_error();
                    // A detached GUI can have no usable console handle.
                    if error.raw_os_error() != Some(6) {
                        return Err(error.into());
                    }
                }
            }
        }
        cmd.creation_flags(0x08000000);
    }
    #[cfg(unix)]
    cmd.process_group(0);
    cmd.args(["supervise", &id])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut supervisor = cmd.spawn()?;
    let mut w = supervisor
        .stdin
        .take()
        .context("worker stdin unavailable")?;
    w.write_all(&serde_json::to_vec(s)?).await?;
    w.shutdown().await?;
    drop(w);
    tokio::spawn(async move {
        let _ = supervisor.wait().await;
    });
    let begin = Instant::now();
    loop {
        let result = status(c, &id)?;
        if result["status"] != "queued" || begin.elapsed() >= Duration::from_secs(5) {
            return Ok(result);
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}
pub async fn supervise(c: &ResolvedConfig, id: &str) -> Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin().take(8 << 20).read_to_end(&mut bytes)?;
    let s: Spec = serde_json::from_slice(&bytes)?;
    run_claim(c, &c.cwd, &s, id, true).await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    integration: String,
    kind: String,
    #[serde(default)]
    repeatable: bool,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
}
fn registry(c: &ResolvedConfig) -> Result<std::collections::BTreeMap<String, Check>> {
    integrations::host(c)?;
    let p = c.home.join("checks.json");
    if !p.try_exists()? {
        return Ok(Default::default());
    }
    let map: std::collections::BTreeMap<String, Check> = read(&p)?;
    ensure!(
        map.len() <= 64
            && map.iter().all(|(name, d)| valid_key(name)
                && valid_key(&d.integration)
                && matches!(
                    d.kind.as_str(),
                    "test" | "build" | "lint" | "typecheck" | "other"
                )
                && (1..=3600).contains(&d.timeout_secs)),
        "invalid check registry"
    );
    Ok(map)
}
pub fn checks(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for (name, d) in registry(c)? {
        let p = integrations::program(c, &d.integration)?;
        rows.push(json!({"name":name,"kind":d.kind,"timeout_secs":d.timeout_secs,"repeatable":d.repeatable,
            "program":p.command,"args":p.args.iter().map(|s|redact(s)).collect::<Vec<_>>()}));
    }
    Ok(json!(rows))
}
pub(crate) struct CheckRun {
    pub name: String,
    kind: String,
    pub repeatable: bool,
    spec: Spec,
}
impl CheckRun {
    pub fn describe(&self) -> Value {
        json!({"name":self.name,"kind":self.kind,"program":self.spec.program,
            "args":self.spec.args.iter().map(|s|redact(s)).collect::<Vec<_>>(),"timeout_secs":self.spec.timeout_secs,
            "repeatable":self.repeatable,"sha256":digest(&serde_json::to_vec(&self.spec).unwrap_or_default())})
    }
    pub fn validate(&self, c: &ResolvedConfig) -> Result<()> {
        let latest = selected(c, std::slice::from_ref(&self.name))?;
        ensure!(
            latest[0].describe() == self.describe(),
            "approval_expired: verification command changed"
        );
        Ok(())
    }
}
pub(crate) fn selected(c: &ResolvedConfig, names: &[String]) -> Result<Vec<CheckRun>> {
    let map = registry(c)?;
    let names = if names.is_empty() {
        map.keys().cloned().collect::<Vec<_>>()
    } else {
        names.to_vec()
    };
    ensure!(
        !names.is_empty() && names.len() <= 32,
        "configure 1-32 named checks"
    );
    let mut todo = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        let d = map.get(&name).context("unknown check")?;
        ensure!(seen.insert(name.clone()), "duplicate check");
        let p = integrations::program(c, &d.integration)?;
        let spec = Spec {
            program: p.command.to_string_lossy().into_owned(),
            args: p.args,
            timeout_secs: d.timeout_secs,
            input: None,
        };
        spec.check()?;
        todo.push(CheckRun {
            name,
            kind: d.kind.clone(),
            repeatable: d.repeatable,
            spec,
        });
    }
    Ok(todo)
}
pub async fn verify(
    c: &ResolvedConfig,
    names: &[String],
    retries: u32,
    stop_on_failure: bool,
) -> Result<Value> {
    let checks = selected(c, names)?;
    let _write = writing(c)?;
    verify_selected(c, &checks, retries, stop_on_failure).await
}
pub(crate) async fn verify_selected(
    c: &ResolvedConfig,
    todo: &[CheckRun],
    retries: u32,
    stop_on_failure: bool,
) -> Result<Value> {
    ensure!(retries <= 2, "at most two retries");
    let mut rows = Vec::new();
    let mut failed = 0usize;
    let mut passed = 0usize;
    for d in todo {
        let (name, s) = (&d.name, &d.spec);
        if failed > 0 && stop_on_failure {
            rows.push(json!({"name":name,"kind":d.kind,"status":"skipped","attempts":[]}));
            continue;
        }
        let mut attempts = Vec::new();
        let status = loop {
            d.validate(c)?;
            let r = run_locked(c, &c.cwd, s).await?;
            let ok = r["status"] == "completed" && r["exit"] == 0;
            let retry = !ok
                && r["status"] == "failed"
                && r["exit"].is_i64()
                && d.repeatable
                && attempts.len() < retries as usize;
            attempts.push(r);
            if ok {
                passed += 1;
                break "passed";
            }
            if !retry {
                failed += 1;
                break "failed";
            }
        };
        rows.push(json!({"name":name,"kind":d.kind,"status":status,"attempts":attempts,
            "command":{"program":s.program,"args":s.args.iter().map(|s|redact(s)).collect::<Vec<_>>()}}));
    }
    let result = json!({"schema_version":1,"status":if failed==0{"passed"}else{"failed"},"passed":passed,"failed":failed,
        "skipped":rows.len()-passed-failed,"checks":rows,"finished_ms":chrono::Utc::now().timestamp_millis()});
    save(&root(c)?.join("latest-checks.json"), &result)?;
    Ok(result)
}
pub fn latest(c: &ResolvedConfig) -> Result<Value> {
    integrations::host(c)?;
    let p = root(c)?.join("latest-checks.json");
    if !p.try_exists()? {
        return Ok(Value::Null);
    }
    read(&p)
}
