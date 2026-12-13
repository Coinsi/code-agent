use crate::local_state::*;
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Active {
    pub path: PathBuf,
    pub run: String,
    guidance: bool,
    authority: String,
    _lease: fs::File,
}
pub(crate) fn online(dir: &Path) -> Result<bool> {
    let p = dir.join("active-lease.lock");
    clean_leaf(&p)?;
    if !p.try_exists()? {
        return Ok(false);
    }
    let f = fs::OpenOptions::new().read(true).write(true).open(p)?;
    match f.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}
impl Active {
    pub fn open(c: &ResolvedConfig, thread: &str, guidance: bool, authority: &str) -> Result<Self> {
        let root = root(c)?;
        let gate = root.join("collection.lock");
        clean_leaf(&gate)?;
        let gate = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(gate)?;
        gate.try_lock_shared()
            .context("workspace_busy: collecting artifacts")?;
        let dir = directory(&directory(&root, "controls")?, thread)?;
        let run = uuid::Uuid::new_v4().to_string();
        let lease = lock(&dir, "active-lease")?;
        save(
            &dir.join("active.json"),
            &json!({"run":run,"turn":null,"active":true}),
        )?;
        Ok(Self {
            path: dir,
            run,
            guidance,
            authority: authority.to_owned(),
            _lease: lease,
        })
    }
    // Close the admission window under the same short lock as submit().
    // Expire any request that lost the race with completion before starting
    // another turn (including a verification continuation).
    pub async fn seal(&self, end: bool) -> Result<Vec<Value>> {
        let guard = acquire(&self.path, "submit", std::time::Duration::from_secs(3)).await?;
        let p = self.path.join("active.json");
        let mut state: Value = read(&p)?;
        ensure!(state["run"] == self.run, "invalid control owner");
        if end {
            save(&p, &json!({"run":self.run,"active":false}))?;
        } else {
            // Verification may still be running. Keep cancellation available.
            state["guidance"] = json!(false);
            state["steer"] = json!(false);
            save(&p, &state)?;
        }
        let mut expired = Vec::new();
        if let Some(msg) = self.receive()? {
            expired.push(msg);
        }
        if end
            && let Some(msg) =
                crate::session_ops::poll_file(&self.path.join(format!("{}-stop.json", self.run)))?
        {
            expired.push(msg);
        }
        drop(guard);
        Ok(expired)
    }
    pub async fn started(&self, turn: &str, steer: bool) -> Result<Vec<Value>> {
        let _guard = acquire(&self.path, "submit", std::time::Duration::from_secs(3)).await?;
        let mut expired = Vec::new();
        if let Some(msg) = self.receive()? {
            expired.push(msg);
        }
        if let Some(msg) =
            crate::session_ops::poll_file(&self.path.join(format!("{}-stop.json", self.run)))?
        {
            expired.push(msg);
        }
        save(
            &self.path.join("active.json"),
            &json!({"run":self.run,"turn":turn,"active":true,"steer":steer,"guidance":self.guidance && steer,"authority":self.authority}),
        )?;
        Ok(expired)
    }
    pub fn receive(&self) -> Result<Option<Value>> {
        let p = self.path.join(format!("{}.json", self.run));
        crate::session_ops::poll_file(&p)
    }
    // Run outside the tool/approval future. A blocking tool may never yield a model event.
    pub async fn cancelled(&self) -> Result<Value> {
        let path = self.path.join(format!("{}-stop.json", self.run));
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(125)).await;
            if let Some(cmd) = crate::session_ops::poll_file(&path)? {
                let current: Value = read(&self.path.join("active.json"))?;
                if cmd["turn"] == current["turn"]
                    && cmd["action"] == "cancel"
                    && current["active"] == true
                {
                    return Ok(cmd);
                }
            }
        }
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        let _ = save(
            &self.path.join("active.json"),
            &json!({"run":self.run,"active":false}),
        );
    }
}
pub fn send(c: &ResolvedConfig, id: &str, op: &str, prompt: Option<&str>) -> Result<Value> {
    send_bound(c, id, op, prompt, None)
}
pub fn send_bound(
    c: &ResolvedConfig,
    id: &str,
    op: &str,
    prompt: Option<&str>,
    turn: Option<&str>,
) -> Result<Value> {
    submit(c, id, op, prompt, turn, None)
}
pub(crate) fn remote(
    c: &ResolvedConfig,
    id: &str,
    op: &str,
    prompt: Option<&str>,
    turn: &str,
    authority: &str,
) -> Result<Value> {
    submit(c, id, op, prompt, Some(turn), Some(authority))
}
fn submit(
    c: &ResolvedConfig,
    id: &str,
    op: &str,
    prompt: Option<&str>,
    turn: Option<&str>,
    remote: Option<&str>,
) -> Result<Value> {
    let tid = uuid::Uuid::parse_str(id)?.to_string();
    ensure!(matches!(op, "cancel" | "steer"), "invalid command");
    ensure!(
        op != "steer" || prompt.is_some_and(|p| !p.trim().is_empty() && p.len() <= 32768),
        "invalid steering prompt"
    );
    let path = root(c)?.join("controls").join(&tid);
    let dir = crate::workspace::checked_path(
        &root(c)?,
        Path::new("controls").join(&tid).as_path(),
        None,
    )?;
    ensure!(path == dir && dir.is_dir(), "not an active session");
    let _lock = lock(&dir, "submit")?;
    let state: Value = read(&dir.join("active.json"))?;
    ensure!(
        state["active"] == true && state["turn"].is_string() && online(&dir)?,
        "session is offline"
    );
    let run = state["run"].as_str().context("invalid active record")?;
    ensure!(
        turn.is_none_or(|id| state["turn"] == id),
        "turn_changed: the active turn has changed"
    );
    ensure!(
        op != "steer" || state["steer"] == true,
        "turn_changed: not accepting guidance"
    );
    if let Some(expected) = remote
        && op == "steer"
    {
        ensure!(
            state["guidance"] == true && state["authority"] == expected,
            "turn is not eligible for remote guidance"
        );
    }
    uuid::Uuid::parse_str(run)?;
    let dest = dir.join(if op == "cancel" {
        format!("{run}-stop.json")
    } else {
        format!("{run}.json")
    });
    ensure!(!dest.try_exists()?, "control request already pending");
    let id = uuid::Uuid::new_v4().to_string();
    save(
        &dest,
        &json!({"id":id,"turn":state["turn"],"action":op,"prompt":prompt}),
    )?;
    Ok(json!({"id":id,"turn":state["turn"],"status":"queued"}))
}
pub fn error_code(info: Option<&codex_protocol::protocol::CodexErrorInfo>) -> &'static str {
    use codex_protocol::protocol::CodexErrorInfo as E;
    match info {
        Some(E::Unauthorized) => "provider_authentication",
        Some(E::RateLimitExceeded | E::UsageLimitExceeded) => "provider_limit",
        Some(E::ServerOverloaded | E::InternalServerError) => "provider_unavailable",
        Some(E::ContextWindowExceeded) => "context_window_exceeded",
        Some(E::ResponseStreamDisconnected { .. } | E::ResponseStreamConnectionFailed { .. }) => {
            "provider_stream"
        }
        Some(E::HttpConnectionFailed { .. }) => "provider_connection",
        _ => "engine_error",
    }
}
pub fn route(c: &ResolvedConfig, model: &str, role: &str) -> Result<()> {
    ensure!(
        !model.is_empty() && model.len() <= 150 && !model.chars().any(char::is_control),
        "invalid model"
    );
    ensure!(
        c.local_mode.is_none(),
        "local_model_fixed: restart with the desired model"
    );
    ensure!(valid_key(role), "invalid role");
    let root = root(c)?;
    let _guard = lock(&root, "model-routes")?;
    let p = root.join("model-routes.json");
    let mut v: Value = if p.exists() { read(&p)? } else { json!({}) };
    v[identity(c)][role] = json!(model);
    save(&p, &v)
}
pub fn model(c: &ResolvedConfig, role: &str) -> Result<Option<String>> {
    if c.local_mode.is_some() {
        return Ok(None);
    }
    let Some(engine) = crate::existing_engine_home(&c.home)? else {
        return Ok(None);
    };
    let dir = engine
        .join("workspaces")
        .join(digest(c.cwd.as_os_str().as_encoded_bytes()));
    if !dir.join("model-routes.json").try_exists()? {
        return Ok(None);
    }
    let root = root(c)?;
    let v: Value = read(&root.join("model-routes.json"))?;
    if let Some(model) = v[identity(c)][role].as_str() {
        return Ok(Some(model.to_owned()));
    }
    let r = &v[role];
    if r.is_null() {
        return Ok(None);
    }
    if r["base"] != json!(c.config.provider.base_url)
        || r["protocol"] != json!(c.config.provider.protocol)
    {
        return Ok(None);
    }
    Ok(r["model"].as_str().map(str::to_owned))
}
pub(crate) fn identity(c: &ResolvedConfig) -> String {
    if let Some(m) = &c.local_mode {
        return digest(format!("gguf:v1:{}", m.fingerprint).as_bytes());
    }
    digest(
        format!(
            "{:?}|{}",
            c.config.provider.protocol,
            c.config.provider.base_url.as_deref().unwrap_or("")
        )
        .as_bytes(),
    )
}
pub(crate) fn check_identity(c: &ResolvedConfig, id: &str) -> Result<()> {
    let p = directory(&root(c)?, "providers")?.join(format!("{id}.json"));
    ensure!(
        p.try_exists()?,
        "provider_unknown: no verified provider for this history. Preview a redacted transcript and start a new thread"
    );
    let old: String = read(&p)?;
    if old != identity(c) {
        bail!("provider_changed: start a fresh conversation for this endpoint or protocol")
    }
    Ok(())
}
pub(crate) fn mark_identity(c: &ResolvedConfig, id: &str) -> Result<()> {
    let p = directory(&root(c)?, "providers")?.join(format!("{id}.json"));
    save(&p, &identity(c))
}
pub fn active(c: &ResolvedConfig) -> Result<Value> {
    let dir = directory(&root(c)?, "controls")?;
    let mut rows = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if uuid::Uuid::parse_str(&id).is_err() {
            continue;
        }
        let p = crate::workspace::checked_path(&entry.path(), Path::new("active.json"), None);
        if let Ok(p) = p {
            let mut v: Value = read(&p)?;
            v["active"] = json!(v["active"] == true && online(&entry.path())?);
            if let Some(fields) = v.as_object_mut() {
                fields.remove("authority");
                fields.remove("guidance");
            }
            v["thread_id"] = json!(id);
            rows.push(v);
        }
    }
    Ok(json!(rows))
}
