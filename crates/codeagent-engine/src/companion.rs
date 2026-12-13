//! Ephemeral, per-workspace companion grants for the loopback UI. No API for
//! starting runs, acknowledging approvals, opening files or reading prompts.
use crate::{
    control, ledger,
    local_state::{digest, read, root},
    permissions, sessions,
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ApprovalPolicy, ResolvedConfig};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Default)]
pub struct Grants(BTreeMap<String, Grant>);
struct Grant {
    name: String,
    thread: String,
    // A pending invite turns into a different access key on first use.
    key: String,
    paired: bool,
    created: Instant,
    ttl: Duration,
    invite: Duration,
    cancel: bool,
    steer: bool,
    authority: String,
    used: BTreeSet<Uuid>,
    feed: Option<(u64, u64, Value)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    id: String,
    name: String,
    seconds: u64,
    #[serde(default)]
    cancel: bool,
    #[serde(default)]
    steer: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Select {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    turn: String,
    request_id: Uuid,
    prompt: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    #[serde(default)]
    after: u64,
}

fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
impl Grant {
    fn ttl(&self) -> Duration {
        (if self.paired { self.ttl } else { self.invite }).saturating_sub(self.created.elapsed())
    }
    fn info(&self) -> Value {
        json!({"name":self.name,"paired":self.paired,"cancel":self.cancel,"steer":self.steer,"remaining":self.ttl().as_secs()})
    }
    fn summary(&self, id: &str) -> Value {
        let mut v = self.info();
        v["id"] = json!(id);
        v
    }
    fn events(&mut self, c: &ResolvedConfig, after: u64) -> Result<Value> {
        let mut v = ledger::companion(c, &self.thread, after, &mut self.feed)?;
        let base = root(c)?;
        let relative = std::path::Path::new("controls").join(&self.thread);
        let p = base.join(&relative);
        let mut turn = Value::Null;
        let mut can_steer = false;
        if p.try_exists()? {
            let file = crate::workspace::checked_path(&base, &relative.join("active.json"), None);
            if let Ok(file) = file {
                let current: Value = read(&file)?;
                if current["active"] == true && control::online(&p)? {
                    turn = current["turn"].clone();
                    can_steer =
                        current["guidance"] == true && current["authority"] == self.authority;
                }
            }
        }
        v["turn"] = turn;
        v["can_steer"] = json!(self.steer && can_steer);
        v["grant"] = self.info();
        Ok(v)
    }
}
impl Grants {
    fn expire(&mut self) {
        self.0.retain(|_, g| !g.ttl().is_zero());
    }
    pub fn owner(&mut self, c: &ResolvedConfig, method: &str, p: Value) -> Result<Value> {
        self.expire();
        match method {
            "remote.create" => {
                let v: Create = serde_json::from_value(p)?;
                let name = v.name.trim();
                ensure!(
                    !name.is_empty()
                        && !name.chars().any(char::is_control)
                        && name.chars().count() <= 48,
                    "invalid name"
                );
                ensure!((5..=14400).contains(&v.seconds), "invalid lifetime");
                ensure!(self.0.len() < 16, "too many device connections");
                let thread = Uuid::parse_str(&v.id)?.to_string();
                sessions::select(&c.home, &c.cwd, &thread)?;
                ensure!(
                    !v.steer || c.config.tools.approval == ApprovalPolicy::Strict,
                    "远程补充指令需要开启严格审批"
                );
                let token = secret();
                let id = Uuid::new_v4().to_string();
                let g = Grant {
                    name: name.into(),
                    thread,
                    key: digest(token.as_bytes()),
                    paired: false,
                    created: Instant::now(),
                    ttl: Duration::from_secs(v.seconds),
                    invite: Duration::from_secs(v.seconds.min(120)),
                    cancel: v.cancel,
                    steer: v.steer,
                    used: BTreeSet::new(),
                    authority: permissions::fingerprint(c)?,
                    feed: None,
                };
                let mut info = g.summary(&id);
                self.0.insert(id, g);
                info["invite"] = json!(token);
                Ok(info)
            }
            "remote.list" => {
                let sel: Select = serde_json::from_value(p)?;
                Ok(Value::Array(
                    self.0
                        .iter()
                        .filter(|(_, g)| g.thread == sel.id)
                        .map(|(k, g)| g.summary(k))
                        .collect(),
                ))
            }
            "remote.revoke" => {
                let sel: Select = serde_json::from_value(p)?;
                Ok(json!(self.0.remove(&sel.id).is_some()))
            }
            _ => bail!("invalid companion method"),
        }
    }
    pub fn accepts(&mut self, secret: &str, method: &str) -> bool {
        self.expire();
        let key = digest(secret.as_bytes());
        self.0
            .values()
            .any(|g| g.key == key && g.paired != (method == "exchange"))
    }
    pub fn request(
        &mut self,
        c: &ResolvedConfig,
        cred: &str,
        method: &str,
        p: Value,
    ) -> Result<Value> {
        let key = digest(cred.as_bytes());
        self.expire();
        let (id, g) = self
            .0
            .iter_mut()
            .find(|(_, g)| g.key == key && g.paired != (method == "exchange"))
            .context("expired")?;
        if method == "disconnect" {
            let id = id.clone();
            self.0.remove(&id);
            return Ok(json!(true));
        }
        if method == "exchange" {
            ensure!(p == json!({}), "unexpected fields");
            let access = secret();
            g.key = digest(access.as_bytes());
            g.paired = true;
            return Ok(json!({"access":access,"grant":g.info()}));
        }
        if method == "events" {
            let pos: Position = serde_json::from_value(p)?;
            let v = g.events(c, pos.after)?;
            ensure!(!g.ttl().is_zero(), "expired");
            return Ok(v);
        }
        ensure!(
            (method == "cancel" && g.cancel) || (method == "steer" && g.steer),
            "access denied"
        );
        let cmd: Command = serde_json::from_value(p)?;
        ensure!(
            cmd.turn.len() <= 128 && !cmd.turn.is_empty(),
            "invalid turn"
        );
        if method == "steer" {
            ensure!(
                cmd.prompt
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty() && p.len() <= 4096),
                "invalid request"
            );
            permissions::revalidate(c, &g.authority)?;
        } else {
            ensure!(cmd.prompt.is_none(), "invalid request")
        }
        // Record the id before admission. Network retries cannot cause
        // duplicate instructions, even if the first response was lost.
        ensure!(
            !g.ttl().is_zero() && g.used.len() < 128 && g.used.insert(cmd.request_id),
            "duplicate or expired"
        );
        let queued = control::remote(
            c,
            &g.thread,
            method,
            cmd.prompt.as_deref(),
            &cmd.turn,
            &g.authority,
        )?;
        Ok(json!({"status":"queued","control_id":queued["id"]}))
    }
}
