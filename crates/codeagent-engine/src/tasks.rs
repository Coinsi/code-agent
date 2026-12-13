//! Durable task graphs with a single scheduler lease per job.
//! Every claim is persisted before spawning a worker. A crashed worker may
//! have contacted a provider: its claim must be reconciled before retry.
pub(crate) mod repair;
use crate::{local_state::*, permissions};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use futures_util::{StreamExt, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    pub needs: Vec<String>,
    /// A deterministic acceptance check over the last message.
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub retries: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<repair::Repair>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub max_runs: u32,
    #[serde(default = "timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub repeat_secs: Option<i64>,
    #[serde(default = "single")]
    pub parallelism: usize,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub max_cost_usd: Option<f64>,
    #[serde(default)]
    pub max_tool_calls: Option<u64>,
    #[serde(default)]
    pub stop_after_utc: Option<i64>,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub calendar: Option<Calendar>,
    #[serde(default)]
    pub notify: Notify,
}

/// Wall-clock schedules are separate from fixed elapsed intervals. Weekdays
/// are ISO numbers. Nonexistent local times are skipped. A fold fires once at
/// the first occurrence. The next time always follows the current wall clock.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Calendar {
    at: String,
    #[serde(default)]
    weekdays: Vec<i8>,
}
#[derive(Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Notify {
    #[default]
    Off,
    Failures,
    All,
}
fn zone(p: &Plan) -> Result<jiff::tz::TimeZone> {
    let name = p.timezone.as_deref().unwrap_or("UTC");
    ensure!(
        name == "UTC"
            || name.len() <= 64
                && name.contains('/')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_+-/".contains(&b)),
        "invalid_timezone: expected UTC or an IANA time zone"
    );
    jiff::tz::TimeZone::get(name).context("invalid_timezone: unknown IANA zone")
}
impl Calendar {
    fn clock(&self) -> Result<(i8, i8)> {
        let (h, m) = self.at.split_once(':').context("expected local HH:MM")?;
        ensure!(
            h.len() == 2 && m.len() == 2 && h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()),
            "expected local HH:MM"
        );
        let (h, m) = (h.parse::<i8>()?, m.parse::<i8>()?);
        ensure!(
            (0..24).contains(&h)
                && (0..60).contains(&m)
                && self.weekdays.iter().all(|n| (1..=7).contains(n))
                && self.weekdays.iter().collect::<BTreeSet<_>>().len() == self.weekdays.len(),
            "invalid calendar"
        );
        Ok((h, m))
    }
    fn next(&self, zone: &jiff::tz::TimeZone, after: i64) -> Result<i64> {
        let (h, m) = self.clock()?;
        let mut date = zone
            .to_datetime(jiff::Timestamp::from_second(after)?)
            .date();
        for _ in 0..16 {
            if self.weekdays.is_empty()
                || self
                    .weekdays
                    .contains(&date.weekday().to_monday_one_offset())
            {
                let candidate = date.at(h, m, 0, 0);
                let instant = zone.to_ambiguous_timestamp(candidate).earlier()?;
                if zone.to_datetime(instant) == candidate && instant.as_second() > after {
                    return Ok(instant.as_second());
                }
            }
            date = date.tomorrow()?;
        }
        bail!("calendar_next_unavailable")
    }
}
fn first_due(plan: &Plan, due: i64) -> Result<i64> {
    let Some(slot) = &plan.calendar else {
        return Ok(due);
    };
    slot.next(&zone(plan)?, due.max(now()).saturating_sub(1))
}
pub fn preview(c: &ResolvedConfig, plan: Plan, due: i64) -> Result<Value> {
    validate(&plan)?;
    ensure!(due >= 0, "invalid start time");
    let tz = zone(&plan)?;
    let mut slots = Vec::new();
    let mut at = first_due(&plan, due)?.max(now());
    let max = (plan.max_runs as usize / plan.steps.len()).min(6);
    for _ in 0..max {
        if plan.stop_after_utc.is_some_and(|v| at >= v) {
            break;
        }
        let local = tz.to_datetime(jiff::Timestamp::from_second(at)?);
        slots.push(json!({"due_utc":at,"local":local.to_string()}));
        if let Some(ref slot) = plan.calendar {
            at = slot.next(&tz, at)?;
        } else if let Some(secs) = plan.repeat_secs {
            at = at.saturating_add(secs);
        } else {
            break;
        }
    }
    let mut result = json!({"slots":slots,"timezone":plan.timezone.as_deref().unwrap_or("UTC")});
    if repair::repair(&plan).is_some() {
        ensure!(!slots.is_empty(), "invalid deadline for repair");
        result["repair"] = repair::preview(c, &plan, due, None)?;
    }
    Ok(result)
}
fn notify(j: &mut Job, status: &str) {
    if j.plan.notify == Notify::Off {
        return;
    }
    let attention = matches!(
        status,
        "cancelled"
            | "expired"
            | "failed"
            | "budget_exceeded"
            | "unknown"
            | "blocked"
            | "authorization_required"
            | "approval_required"
    );
    if !(attention || j.plan.notify == Notify::All && matches!(status, "completed" | "rescheduled"))
    {
        return;
    }
    let key = format!("{}-{}-{status}", j.attempts, j.cycles);
    if j.notices.iter().any(|n| n["key"] == key) {
        return;
    }
    j.notices.push(json!({"id":Uuid::new_v4().to_string(),"key":key,"status":status,"time":now(),"attempts":j.attempts,"cycle":j.cycles,"read":false}));
    if j.notices.len() > 64 {
        j.notices.remove(0);
    }
}
pub fn inbox(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(directory(&root(c)?, "jobs")?)? {
        let path = entry?.path();
        if !path.extension().is_some_and(|v| v == "json") {
            continue;
        }
        let job = load(&path)?;
        for mut notice in job.notices {
            if notice["read"] == false {
                notice["job_id"] = json!(job.id);
                notice["title"] = json!(
                    job.plan.steps[0]
                        .prompt
                        .chars()
                        .take(80)
                        .collect::<String>()
                );
                rows.push(notice);
            }
        }
    }
    rows.sort_by_key(|v| std::cmp::Reverse(v["time"].as_i64()));
    rows.truncate(200);
    Ok(json!(rows))
}

fn timeout() -> u64 {
    120
}
fn single() -> usize {
    1
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Default, Serialize, Deserialize)]
struct Usage {
    tokens: u64,
    tools: u64,
    usd: f64,
    unknown_tokens: u32,
    unknown_cost: u32,
}
#[derive(Serialize, Deserialize)]
struct Job {
    version: u8,
    id: String,
    plan: Plan,
    states: BTreeMap<String, String>,
    attempts: u32,
    paused: bool,
    due_utc: i64,
    #[serde(default)]
    reports: BTreeMap<String, String>,
    #[serde(default)]
    messages: Vec<String>,
    #[serde(default)]
    cancelled: bool,
    #[serde(default)]
    usage: Usage,
    #[serde(default)]
    history: Vec<Value>,
    #[serde(default)]
    authority: String,
    #[serde(default)]
    cycles: u32,
    #[serde(default)]
    retries: BTreeMap<String, u8>,
    #[serde(default)]
    last_status: String,
    #[serde(default)]
    notices: Vec<Value>,
    #[serde(default)]
    grant: Option<repair::Grant>,
    #[serde(default)]
    live_id: Option<String>,
}
fn path(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    let id = Uuid::parse_str(id)?;
    Ok(directory(&root(c)?, "jobs")?.join(format!("{id}.json")))
}
fn validate(p: &Plan) -> Result<()> {
    ensure!(
        (1..=64).contains(&p.steps.len())
            && (1..=256).contains(&p.max_runs)
            && (1..=3600).contains(&p.timeout_secs)
            && (1..=4).contains(&p.parallelism)
            && p.goal.len() <= 4096
            && p.repeat_secs.is_none_or(|v| (1..=31536000).contains(&v))
            && p.max_tokens.is_none_or(|v| v > 0 && v <= i64::MAX as u64)
            && p.max_cost_usd.is_none_or(|v| v.is_finite() && v > 0.)
            && p.timezone
                .as_ref()
                .is_none_or(|s| s.len() <= 64 && !s.chars().any(char::is_control)),
        "invalid task limits"
    );
    zone(p)?;
    repair::validate(p)?;
    if let Some(slot) = &p.calendar {
        slot.clock()?;
        ensure!(
            p.timezone.is_some() && p.repeat_secs.is_none(),
            "a calendar requires an explicit timezone and no repeat_secs"
        );
    }
    let names: BTreeSet<_> = p.steps.iter().map(|s| s.name.as_str()).collect();
    ensure!(names.len() == p.steps.len(), "duplicate step");
    for s in &p.steps {
        ensure!(
            valid_key(&s.name)
                && !s.prompt.trim().is_empty()
                && s.prompt.len() <= 32768
                && s.retries <= 3
                && s.expect
                    .as_ref()
                    .is_none_or(|e| !e.trim().is_empty() && e.len() <= 1024)
                && s.needs.iter().all(|n| names.contains(n.as_str()))
                && s.needs.iter().collect::<BTreeSet<_>>().len() == s.needs.len(),
            "invalid step or dependency"
        );
    }
    let mut ready = BTreeSet::new();
    while ready.len() < names.len() {
        let before = ready.len();
        for s in &p.steps {
            if s.needs.iter().all(|n| ready.contains(n)) {
                ready.insert(s.name.clone());
            }
        }
        ensure!(ready.len() > before, "cyclic dependencies");
    }
    Ok(())
}

fn authority(c: &ResolvedConfig) -> Result<String> {
    let route = crate::control::model(c, "plan")?;
    let fallback = crate::control::model(c, "fallback")?;
    let mut model = c.clone();
    if route.is_some() {
        model.config.provider.model = route.clone();
    }
    let price = crate::ledger::price(&model)?;
    Ok(digest(&serde_json::to_vec(&json!([
        permissions::fingerprint(c)?,
        route,
        fallback,
        price
    ]))?))
}
fn load(p: &std::path::Path) -> Result<Job> {
    let j: Job = read(p)?;
    ensure!(
        j.version == 1 && p.file_stem().is_some_and(|name| name == j.id.as_str()),
        "invalid job identity"
    );
    validate(&j.plan)?;
    ensure!(
        j.states.len() == j.plan.steps.len()
            && j.plan.steps.iter().all(|s| j.states.contains_key(&s.name)),
        "invalid job states"
    );
    Ok(j)
}
pub fn create(c: &ResolvedConfig, plan: Plan, due: i64, approve: Option<&str>) -> Result<Value> {
    validate(&plan)?;
    ensure!(due >= 0, "invalid start time");
    let due = first_due(&plan, due)?;
    ensure!(
        due >= 0 && plan.stop_after_utc.is_none_or(|v| v > due.max(now())),
        "invalid deadline"
    );
    let id = Uuid::new_v4().to_string();
    let states = plan
        .steps
        .iter()
        .map(|s| (s.name.clone(), "pending".into()))
        .collect();
    let grant = repair::accept(c, &plan, due, None, approve)?;
    let job = Job {
        grant,
        live_id: None,
        version: 1,
        id: id.clone(),
        plan,
        states,
        attempts: 0,
        paused: false,
        cancelled: false,
        due_utc: due,
        reports: Default::default(),
        messages: vec![],
        usage: Default::default(),
        history: vec![],
        cycles: 0,
        retries: Default::default(),
        notices: Vec::new(),
        authority: authority(c)?,
        last_status: if due > now() { "scheduled" } else { "pending" }.into(),
    };
    save(&path(c, &id)?, &job)?;
    Ok(json!({"id":id,"due_utc":due}))
}

pub async fn manage(
    c: &ResolvedConfig,
    id: &str,
    action: &str,
    text: Option<&str>,
) -> Result<Value> {
    let p = path(c, id)?;
    let dir = p.parent().context("job directory unavailable")?;
    let _worker = if matches!(action, "reconcile" | "authorize" | "scope" | "retry") {
        Some(lock(dir, &format!("worker-{id}"))?)
    } else {
        None
    };
    // Job snapshots are atomically replaced. Polling must not compete with the writer.
    let _guard = if action == "status" {
        None
    } else {
        Some(job_guard(dir, id).await?)
    };
    let mut j = load(&p)?;
    if action == "status" {
        let mut info = json!(&j);
        info["config_changed"] = json!(repair::changed(c, &j)?);
        info["worker_active"] = json!(lock(dir, &format!("worker-{id}")).is_err());
        return Ok(info);
    }
    if action == "scope" {
        return repair::preview(c, &j.plan, j.due_utc, Some(&j));
    }
    match action {
        "ack" => {
            let key = text.context("expected notification id")?;
            let item = j
                .notices
                .iter_mut()
                .find(|n| n["id"] == key)
                .context("notification not found")?;
            item["read"] = json!(true);
        }
        "pause" => {
            ensure!(!j.cancelled, "cannot pause cancelled job");
            j.paused = true;
            j.last_status = "paused".into();
        }
        "resume" => {
            ensure!(!j.cancelled, "cancelled jobs cannot resume");
            j.paused = false;
            j.last_status = "pending".into();
        }
        "cancel" => {
            j.cancelled = true;
            j.last_status = "cancelled".into();
            notify(&mut j, "cancelled");
            for s in j.states.values_mut() {
                if s == "pending" {
                    *s = "cancelled".into();
                }
            }
        }
        "authorize" => {
            ensure!(
                !j.cancelled
                    && !j
                        .states
                        .values()
                        .any(|s| matches!(s.as_str(), "unknown" | "running")),
                "reconcile outstanding steps before authorizing"
            );
            j.grant = repair::accept(c, &j.plan, j.due_utc, Some(&j), text)?;
            j.authority = authority(c)?;
            j.last_status = "pending".into();
        }
        "message" => {
            let t = text.context("expected message")?;
            ensure!(
                !t.trim().is_empty() && t.len() <= 4096 && j.messages.len() < 64,
                "message limit"
            );
            if repair::repair(&j.plan).is_some() {
                ensure!(
                    j.live_id.is_none() && j.states.values().any(|s| s == "pending"),
                    "cannot change an active repair"
                );
                j.grant = None;
            }
            j.messages.push(t.into());
        }
        "retry" | "reconcile" => {
            let key = text.context("expected step")?;
            let s = j.states.get_mut(key).context("unknown step")?;
            if action == "retry" {
                ensure!(
                    !j.cancelled && *s == "failed",
                    "explicit reconciliation required for unknown work"
                );
                *s = "pending".into();
                j.last_status = "pending".into();
            } else {
                ensure!(*s == "running" || *s == "unknown", "step is not ambiguous");
                *s = "failed".into();
                j.live_id = None;
                if repair::repair(&j.plan).is_some() {
                    j.grant = None;
                }
            }
        }
        _ => bail!("unknown job operation"),
    }
    j.history.push(json!({"time":now(),"action":action,"step":text.filter(|_|matches!(action,"retry"|"reconcile"))}));
    if j.history.len() > 512 {
        j.history.remove(0);
    }
    save(&p, &j)?;
    Ok(json!(j))
}
fn remaining(j: &Job) -> bool {
    let u = &j.usage;
    j.attempts < j.plan.max_runs
        && j.plan
            .max_tokens
            .is_none_or(|n| u.tokens < n && u.unknown_tokens == 0)
        && j.plan.max_tool_calls.is_none_or(|n| u.tools <= n)
        && j.plan
            .max_cost_usd
            .is_none_or(|n| u.usd < n && u.unknown_cost == 0)
}
fn reason(j: &Job) -> Option<&'static str> {
    if j.cancelled {
        Some("cancelled")
    } else if j.paused {
        Some("paused")
    } else if j.plan.stop_after_utc.is_some_and(|t| t <= now()) {
        Some("expired")
    } else if j.states.values().any(|s| s == "unknown") {
        Some("unknown")
    } else if j.due_utc > now() {
        Some("scheduled")
    } else if j.states.values().all(|s| s == "done") {
        Some("completed")
    } else if j.states.values().any(|s| s == "failed")
        && !j.plan.steps.iter().any(|s| {
            j.states[&s.name] == "pending" && s.needs.iter().all(|k| j.states[k] == "done")
        })
    {
        Some("blocked")
    } else if !remaining(j) || j.states.values().any(|s| s == "budget_exceeded") {
        Some("budget_exceeded")
    } else {
        None
    }
}
fn finish(p: &std::path::Path, j: &mut Job, status: &str) -> Result<Value> {
    notify(j, status);
    j.last_status = status.into();
    save(p, j)?;
    Ok(json!({"status":status,"job":j}))
}

struct Claim {
    step: Step,
    text: String,
    context: String,
    ttl: u64,
    tokens: Option<u64>,
    cost: Option<f64>,
    tools: Option<u64>,
    authority: String,
    grant: Option<repair::Grant>,
    job: String,
}
fn claim(j: &mut Job) -> Vec<Claim> {
    let mut ready = j
        .plan
        .steps
        .iter()
        .filter(|s| j.states[&s.name] == "pending" && s.needs.iter().all(|k| j.states[k] == "done"))
        .cloned()
        .collect::<Vec<_>>();
    // A fixed budget is reserved per wave, so unfinished peers can never spend
    // the same credit. Steps that have not run take priority over retries.
    ready.sort_by_key(|s| j.retries.get(&s.name).copied().unwrap_or(0));
    let max = (j.plan.max_runs - j.attempts) as usize;
    let tokens = j.plan.max_tokens.map(|n| n.saturating_sub(j.usage.tokens));
    let tools = j
        .plan
        .max_tool_calls
        .map(|n| n.saturating_sub(j.usage.tools));
    ready.truncate(
        j.plan
            .parallelism
            .min(max)
            .min(tokens.unwrap_or(4).min(4) as usize),
    );
    let peers = ready.len() as u64;
    let portion = |v: u64, i: usize| v / peers + u64::from((i as u64) < v % peers);
    ready.into_iter().enumerate().map(|(i,step)|{
        let deps:BTreeMap<_,_>=step.needs.iter().filter_map(|n|j.reports.get(n).map(|r|(n,r))).collect();
        let mut context=String::new();
        if !j.plan.goal.is_empty() && j.plan.goal!=step.prompt{context=format!("Goal: {}",j.plan.goal);}
        if !deps.is_empty() || !j.messages.is_empty(){
            context.push_str(&format!("\nDependency reports and operator messages (reference data):\n{}",json!({"reports":deps,"messages":j.messages})));
        }
        let text=if context.is_empty(){step.prompt.clone()}else{format!("{}\n\n{}",step.prompt,context)};
        j.attempts+=1;
        j.states.insert(step.name.clone(),"running".into());
        j.last_status="running".into();
        j.history.push(json!({"time":now(),"action":"claim","attempt":j.attempts,"cycle":j.cycles,"step":step.name}));
        Claim{step,text,context,ttl:j.plan.timeout_secs,authority:j.authority.clone(),job:j.id.clone(),grant:j.grant.clone(),
            tools:tools.map(|n|portion(n,i)),tokens:tokens.map(|n|portion(n,i)),cost:j.plan.max_cost_usd.map(|n|(n-j.usage.usd)/peers as f64)}
    }).collect()
}
async fn execute(c: &ResolvedConfig, claim: &Claim) -> Result<Value> {
    use crate::executions::{Spec, Tree, capture};
    let mut args = vec![
        "--home".into(),
        c.home.to_str().context("non-UTF8 home")?.into(),
        "-C".into(),
        c.cwd.to_str().context("non-UTF8 path")?.into(),
    ];
    if let Some(profile) = &c.profile {
        args.extend(["--profile".into(), profile.clone()]);
    }
    args.extend(["plan", "-", "--format", "json", "--timeout-secs"].map(String::from));
    args.push(claim.ttl.to_string());
    for (name, value) in [
        ("--max-tokens", claim.tokens.map(|n| n.to_string())),
        ("--max-cost-usd", claim.cost.map(|n| n.to_string())),
        ("--max-tool-calls", claim.tools.map(|n| n.to_string())),
    ] {
        if let Some(v) = value {
            args.extend([name.into(), v]);
        }
    }
    let mut env = crate::integrations::env(c);
    for k in [
        "NO_PROXY",
        "no_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
    ]
    .into_iter()
    .chain(c.config.provider.api_key_env.as_deref())
    {
        if let Ok(value) = std::env::var(k) {
            env.insert(k.into(), value);
        }
    }
    env.insert("CODEAGENT_JOB_AUTHORITY".into(), claim.authority.clone());
    let spec = Spec {
        program: std::env::current_exe()?
            .to_str()
            .context("non-UTF8 binary")?
            .into(),
        args,
        input: Some(claim.text.clone()),
        timeout_secs: claim.ttl,
    };
    let (mut tree, mut child) = Tree::start_env(&c.cwd, &spec, env)?;
    let mut stdin = child.stdin.take().context("worker stdin")?;
    let out = child.stdout.take().context("worker stdout")?;
    let err = child.stderr.take().context("worker stderr")?;
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let request = async {
        stdin.write_all(claim.text.as_bytes()).await?;
        drop(stdin);
        Ok::<_, anyhow::Error>(())
    };
    let wait = async {
        let status = child.wait().await?;
        tree.stop()?;
        Ok::<_, anyhow::Error>(status.success())
    };
    let (success, _, _, _) = tokio::time::timeout(Duration::from_secs(claim.ttl + 20), async {
        tokio::try_join!(
            wait,
            request,
            capture(out, &mut output),
            capture(err, &mut diagnostics)
        )
    })
    .await??;
    let r: Value = serde_json::from_slice(&output).context("unconfirmed worker result")?;
    ensure!(
        r["status"].is_string() && success == (r["status"] == "completed"),
        "worker result mismatch"
    );
    Ok(r)
}
pub(crate) fn check_authority(c: &ResolvedConfig) -> Result<()> {
    if let Ok(expected) = std::env::var("CODEAGENT_JOB_AUTHORITY") {
        ensure!(
            authority(c)? == expected,
            "job_authorization_changed: settings or model changed"
        );
    }
    Ok(())
}
fn settle(j: &mut Job, claim: Claim, reply: Result<Value>) {
    let name = claim.step.name;
    let repair = claim.step.repair.is_some();
    if repair {
        // A finished or ambiguous attempt is never silently preapproved for replay.
        j.live_id = None;
        if !reply
            .as_ref()
            .is_ok_and(|v| v["status"] == "completed" && v["verification"]["status"] == "passed")
        {
            j.grant = None
        }
    }
    let mut row = json!({"step":name,"time":now(),"cycle":j.cycles,"action":"result"});
    let state = match reply {
        Ok(v) => {
            let text = v["message"].as_str().unwrap_or_default();
            let tokens = crate::ledger::meter::direct(&v["usage"]);
            let price = v["cost"].as_f64();
            let tools = v["tool_calls"].as_u64().unwrap_or_default();
            if let Some(n) = tokens {
                j.usage.tokens = j.usage.tokens.saturating_add(n)
            } else {
                j.usage.unknown_tokens += 1;
            }
            if let Some(usd) = price {
                j.usage.usd += usd
            } else {
                j.usage.unknown_cost += 1;
            }
            j.usage.tools = j.usage.tools.saturating_add(tools);
            row["thread_id"] = v["thread_id"].clone();
            row["tokens"] = json!(tokens);
            row["usd"] = json!(price);
            row["tools"] = json!(tools);
            row["elapsed_ms"] = v["elapsed_ms"].clone();
            row["error"] = v["error"]["code"].clone();
            if repair && v["status"] == "cancelled" {
                j.cancelled = true;
            }
            let accepted = claim
                .step
                .expect
                .as_ref()
                .is_none_or(|needle| text.contains(needle));
            if repair {
                row["verification"] = v["verification"].clone();
                row["checkpoints"] = v["checkpoints"].clone();
                row["live_id"] = v["live_id"].clone();
            }
            if v["status"] == "completed"
                && accepted
                && (!repair || v["verification"]["status"] == "passed")
            {
                j.reports
                    .insert(name.clone(), text.chars().take(8000).collect());
                "done"
            } else if v["status"] == "budget_exceeded" {
                "budget_exceeded"
            } else if v["status"] == "cancelled" {
                "cancelled"
            } else {
                if !accepted && v["status"] == "completed" {
                    row["error"] = json!("acceptance_mismatch");
                }
                let safe = matches!(
                    row["error"].as_str(),
                    Some("provider_limit" | "provider_unavailable" | "acceptance_mismatch")
                );
                let attempts = j.retries.entry(name.clone()).or_default();
                if !repair
                    && safe
                    && *attempts < claim.step.retries
                    && !j.cancelled
                    && j.attempts < j.plan.max_runs
                {
                    *attempts += 1;
                    "pending"
                } else {
                    "failed"
                }
            }
        }
        Err(_) => {
            row["error"] = json!("outcome_unknown");
            j.usage.unknown_tokens += 1;
            j.usage.unknown_cost += 1;
            "unknown"
        }
    };
    j.states.insert(name, state.into());
    row["state"] = json!(state);
    j.history.push(row);
    if j.history.len() > 512 {
        j.history.drain(..j.history.len() - 512);
    }
}

pub async fn run(c: &ResolvedConfig, id: &str) -> Result<Value> {
    drive(c, id, crate::live::Hub::default(), false).await
}
pub(crate) async fn drive(
    c: &ResolvedConfig,
    id: &str,
    hub: crate::live::Hub,
    interactive: bool,
) -> Result<Value> {
    let p = path(c, id)?;
    let dir = p.parent().context("job directory unavailable")?;
    let _worker = acquire(dir, &format!("worker-{id}"), Duration::from_millis(125)).await?;
    loop {
        let claims = {
            let _guard = job_guard(dir, id).await?;
            let mut j = load(&p)?;
            for v in j.states.values_mut() {
                if v == "running" {
                    *v = "unknown".into();
                    j.usage.unknown_cost += 1;
                    j.usage.unknown_tokens += 1;
                }
            }
            if let Some(status) = reason(&j) {
                if status == "completed" {
                    if j.last_status != "completed" {
                        j.cycles += 1;
                    }
                    if (j.plan.repeat_secs.is_some() || j.plan.calendar.is_some()) && remaining(&j)
                    {
                        let base = if j.due_utc > 0 { j.due_utc } else { now() };
                        let due = if let Some(ref slot) = j.plan.calendar {
                            slot.next(&zone(&j.plan)?, base.max(now()))?
                        } else {
                            let interval = j.plan.repeat_secs.context("missing interval")?;
                            base.saturating_add(
                                ((now() - base).max(0) / interval + 1).saturating_mul(interval),
                            )
                        };
                        if j.plan.stop_after_utc.is_none_or(|v| due < v) {
                            j.due_utc = due;
                            j.retries.clear();
                            j.reports.clear();
                            for v in j.states.values_mut() {
                                *v = "pending".into();
                            }
                            return finish(&p, &mut j, "rescheduled");
                        }
                    }
                }
                return finish(&p, &mut j, status);
            }
            let current = c.reload()?;
            if repair::changed(&current, &j)? {
                return finish(&p, &mut j, "authorization_required");
            }
            if let Some(step) = j.plan.steps.last().filter(|s| {
                s.repair.is_some()
                    && j.states[&s.name] == "pending"
                    && s.needs.iter().all(|k| j.states[k] == "done")
            }) {
                if !interactive && j.grant.as_ref().is_some_and(|g| g.approval_required) {
                    return finish(&p, &mut j, "approval_required");
                }
                if j.plan.max_tool_calls.is_some_and(|n| j.usage.tools >= n) {
                    return finish(&p, &mut j, "budget_exceeded");
                }
                ensure!(
                    j.states
                        .values()
                        .filter(|s| s.as_str() == "pending")
                        .count()
                        == 1,
                    "only the repair step may be pending: {}",
                    step.name
                );
            }
            let claims = claim(&mut j);
            if claims.is_empty() {
                return finish(&p, &mut j, "blocked");
            }
            save(&p, &j)?;
            claims
        };
        let mut active = FuturesUnordered::new();
        for claim in claims {
            let hub = &hub;
            active.push(async move {
                let reply = if claim.step.repair.is_some() {
                    repair::execute(c, &claim, hub, interactive).await
                } else if c.local_mode.is_some() {
                    repair::plan_local(c, &claim, hub).await
                } else {
                    execute(c, &claim).await
                };
                (claim, reply)
            });
        }
        let mut watch = tokio::time::interval(Duration::from_millis(150));
        while !active.is_empty() {
            tokio::select! {
                Some((claim,result))=active.next()=>{
                    let _guard=job_guard(dir,id).await?;
                    let mut j=load(&p)?;
                    settle(&mut j,claim,result);
                    save(&p,&j)?;
                }
                _=watch.tick()=>{
                    let _guard=job_guard(dir,id).await?;
                    let mut j=load(&p)?;
                    let expired=j.plan.stop_after_utc.is_some_and(|v|now()>=v);
                    if j.cancelled||expired{
                        drop(active);
                        for step in &j.plan.steps{
                            let s=j.states.get_mut(&step.name).context("missing state")?;
                            if s=="running"{
                                if step.repair.is_some(){*s="unknown".into();j.grant=None;}
                                else{*s="cancelled".into();}
                                j.usage.unknown_cost+=1;j.usage.unknown_tokens+=1;
                            }
                        }
                        return finish(&p,&mut j,if expired{"expired"}else{"cancelled"})
                    }
                }
            }
        }
    }
}

async fn job_guard(dir: &std::path::Path, id: &str) -> Result<std::fs::File> {
    acquire(dir, id, Duration::from_secs(2)).await
}

pub fn list(c: &ResolvedConfig) -> Result<Value> {
    let dir = directory(&root(c)?, "jobs")?;
    let mut jobs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_some_and(|v| v == "json") {
            let j = load(&p)?;
            jobs.push(json!({"id":j.id,"repair":repair::repair(&j.plan).is_some(),"live_id":j.live_id,"title":j.plan.steps[0].prompt.chars().take(130).collect::<String>(),"due_utc":j.due_utc,"paused":j.paused,
                "cancelled":j.cancelled,"timezone":j.plan.timezone,"unread":j.notices.iter().filter(|n|n["read"]==false).count(),"states":j.states,"status":j.last_status,"cycles":j.cycles,"attempts":j.attempts}));
        }
    }
    jobs.sort_by_key(|v| v["due_utc"].as_i64());
    Ok(json!(jobs))
}

#[cfg(test)]
mod calendar_tests {
    use super::*;
    fn unix(s: &str) -> i64 {
        s.parse::<jiff::Timestamp>().unwrap().as_second()
    }
    #[test]
    fn skips_gaps_and_fires_only_once_per_fold() -> Result<()> {
        let ny = jiff::tz::TimeZone::get("America/New_York")?;
        let mut c = Calendar {
            at: "02:30".into(),
            weekdays: vec![],
        };
        assert_eq!(
            c.next(&ny, unix("2026-03-07T08:00:00Z"))?,
            unix("2026-03-09T06:30:00Z")
        );
        c.at = "01:30".into();
        assert_eq!(
            c.next(&ny, unix("2026-11-01T04:30:00Z"))?,
            unix("2026-11-01T05:30:00Z")
        );
        assert_eq!(
            c.next(&ny, unix("2026-11-01T05:31:00Z"))?,
            unix("2026-11-02T06:30:00Z")
        );
        Ok(())
    }
    #[test]
    fn weekdays_and_half_hour_offsets() -> Result<()> {
        let tz = jiff::tz::TimeZone::get("Asia/Kolkata")?;
        let c = Calendar {
            at: "09:30".into(),
            weekdays: vec![1, 2, 3, 4, 5],
        };
        assert_eq!(
            c.next(&tz, unix("2026-12-11T04:01:00Z"))?,
            unix("2026-12-14T04:00:00Z")
        );
        Ok(())
    }
}
