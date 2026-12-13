//! A repair step is the single, terminal writer of a bounded graph. The
//! operator approves its exact scope before queueing. Interactive approvals
//! inside that scope are still enforced by the normal engine.
use super::*;
use crate::{FileRule, RunOptions, changes, context, control, live::Hub, verification, workspace};
use codeagent_config::ApprovalPolicy;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repair {
    pub files: Vec<String>,
    #[serde(default)]
    pub rules: Vec<FileRule>,
    #[serde(default)]
    pub checks: Vec<String>,
    #[serde(default)]
    pub repair_attempts: u8,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    pub versions: BTreeMap<String, Option<String>>,
    pub instructions: String,
    pub commands: Value,
    pub approval_required: bool,
    pub binding: String,
}

#[derive(Clone)]
pub(crate) struct Scope {
    pub grant: Grant,
    pub interactive: bool,
    pub job: String,
    pub context: String,
}

fn permitted() -> Vec<String> {
    [
        "read_file",
        "list_dir",
        "search_files",
        "edit_file",
        "edit_files",
        "verify",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub(super) fn repair(plan: &Plan) -> Option<&Repair> {
    plan.steps.iter().find_map(|s| s.repair.as_ref())
}

pub(super) fn validate(plan: &Plan) -> Result<()> {
    let Some(r) = repair(plan) else { return Ok(()) };
    ensure!(
        plan.steps.iter().filter(|s| s.repair.is_some()).count() == 1
            && plan.calendar.is_none()
            && plan.repeat_secs.is_none(),
        "a job has one non-repeating repair step"
    );
    let last = plan.steps.last().context("missing step")?;
    ensure!(
        last.repair.is_some()
            && last.retries == 0
            && last.expect.is_none()
            && last.needs.len() + 1 == plan.steps.len(),
        "the final repair step must depend on every earlier step, with no text expectation or automatic retries"
    );
    ensure!(
        plan.max_runs >= plan.steps.len() as u32
            && plan.max_tool_calls.is_some_and(|n| (1..=2048).contains(&n))
            && plan.max_tokens.is_some_and(|n| n >= 1)
            && !plan.goal.trim().is_empty(),
        "repair jobs require a goal and explicit token, step and tool budgets"
    );
    ensure!(
        (1..=32).contains(&r.files.len())
            && r.repair_attempts <= 2
            && r.rules.len() <= 32
            && r.checks.len() <= 8,
        "invalid repair limits"
    );
    ensure!(
        r.files.iter().all(|p| p.len() <= 1024
            && !p.is_empty()
            && !p.contains('\\')
            && p.split('/').all(|part| !matches!(part, "" | "." | "..")))
            && r.files
                .iter()
                .map(|s| s.to_lowercase())
                .collect::<BTreeSet<_>>()
                .len()
                == r.files.len(),
        "use distinct exact workspace paths with forward slashes"
    );
    ensure!(
        !r.checks.is_empty()
            || r.files
                .iter()
                .all(|path| r.rules.iter().any(|rule| &rule.path == path)),
        "select a trusted check or at least one literal condition for each target"
    );
    Ok(())
}

pub(crate) fn rules_hash(sources: &[context::Source]) -> Result<String> {
    Ok(digest(&serde_json::to_vec(
        &sources
            .iter()
            .map(|s| (&s.path, &s.scope, &s.sha256))
            .collect::<Vec<_>>(),
    )?))
}

fn current(c: &ResolvedConfig, p: &str) -> Result<Option<String>> {
    let target = changes::target(c, p)?;
    if !target.try_exists()? {
        return Ok(None);
    }
    let data = workspace::bytes_file(&target, LIMIT)?;
    workspace::decode(&data)?;
    Ok(Some(digest(&data)))
}

impl Grant {
    pub(crate) fn start(
        &self,
        c: &ResolvedConfig,
        sources: &[context::Source],
        commands: &Value,
    ) -> Result<()> {
        ensure!(
            rules_hash(sources)? == self.instructions && commands == &self.commands,
            "approval_expired: instructions or checks changed before the repair"
        );
        for (p, version) in &self.versions {
            ensure!(
                current(c, p)? == *version,
                "approval_expired: target changed before the repair"
            );
        }
        Ok(())
    }
    pub(crate) fn check_edit(
        &self,
        args: &Value,
        edited: &BTreeMap<String, Option<String>>,
        observed: &BTreeMap<String, String>,
    ) -> Result<()> {
        for change in args["edits"]
            .as_array()
            .map_or(std::slice::from_ref(args), Vec::as_slice)
        {
            let path = argument(change, "path")?;
            let initial = self
                .versions
                .get(path)
                .context("job_scope_denied: target was not approved")?;
            ensure!(
                change.get("destination").is_none(),
                "job_scope_denied: no move destinations"
            );
            if let Some(latest) = edited.get(path).unwrap_or(initial) {
                ensure!(
                    matches!(argument(change, "operation")?, "replace" | "splice")
                        && observed.get(path) == Some(latest)
                        && change["expected_sha256"] == *latest,
                    "job_scope_denied: read the approved version in full and use splice or replace"
                );
            } else {
                ensure!(
                    change["operation"] == "create",
                    "job_scope_denied: only create may add a file"
                );
            }
        }
        Ok(())
    }
}

fn snapshot(
    c: &ResolvedConfig,
    plan: &Plan,
    due: i64,
    job: Option<&Job>,
) -> Result<(Grant, Value)> {
    let repair = repair(plan).context("read-only plan has no repair scope")?;
    let mut cfg = c.clone();
    if let Some(model) = control::model(c, "work")? {
        cfg.config.provider.model = Some(model);
    }
    let cfgp = &cfg.config;
    let policy = &cfgp.policy;
    let can = |tool: &str| !policy.tool_denied(tool);
    ensure!(
        !cfgp.sandbox.required
            && cfgp.sandbox.docker_image.is_none()
            && !cfgp.sandbox.native
            && can("read_file")
            && can("edit_file")
            && can("edit_files"),
        "policy_denied: repair requires checkpointed workspace edits"
    );
    ensure!(
        !cfgp.features.hooks || cfgp.hooks.is_empty(),
        "policy_denied: turn hooks cannot be combined with a fixed tool budget"
    );
    if !repair.checks.is_empty() {
        ensure!(
            can("verify") && can("run_program"),
            "policy_denied: verification disabled"
        );
    }
    let prices = crate::ledger::price(&cfg)?;
    let fallback = control::model(c, "fallback")?;
    ensure!(
        plan.max_cost_usd.is_none() || prices.is_some() && fallback.is_none(),
        "cost_unknown: configure the work model price and disable fallback"
    );
    let paths = repair.files.iter().map(PathBuf::from).collect::<Vec<_>>();
    let versions = repair
        .files
        .iter()
        .map(|path| Ok((path.clone(), current(c, path)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let sources = context::initial_rules(&cfg, &paths)?;
    let instructions = rules_hash(&sources)?;
    let gate = verification::Gate::new(
        &cfg,
        &RunOptions {
            only_tools: Some(permitted()),
            require_changes: repair.files.clone(),
            file_rules: repair.rules.clone(),
            repair_attempts: repair.repair_attempts,
            require_checks: repair.checks.clone(),
            max_tool_calls: plan.max_tool_calls,
            ..Default::default()
        },
    )?;
    let commands = gate.commands();
    let approval_required = cfgp.tools.approval == ApprovalPolicy::Strict
        || permitted().iter().any(|n| policy.tool_ask(n))
        || paths.iter().any(|p| policy.ask_edit(p))
        || !repair.checks.is_empty() && policy.tool_ask("run_program");
    let details = json!({
        "workspace":dunce::simplified(&c.cwd),"model":cfgp.provider.model,"endpoint":c.local_mode.as_ref().map(|m|format!("gguf:{}",m.fingerprint)).or_else(||cfgp.provider.base_url.clone()),
        "protocol":cfgp.provider.protocol,"fallback":fallback,"price":prices,"versions":versions,
        "instructions_sha256":instructions,"checks":commands,"approval_required":approval_required,
        "tools":permitted(),"operations":["create","replace","splice"],"host_checks":!repair.checks.is_empty(),
        "goal":plan.goal,"steps":plan.steps,"max_runs":plan.max_runs,"max_tokens":plan.max_tokens,
        "max_tool_calls":plan.max_tool_calls,"max_cost_usd":plan.max_cost_usd,"timeout_secs":plan.timeout_secs,
        "stop_after_utc":plan.stop_after_utc,"due_utc":due,"messages":job.map_or(&[][..],|j|j.messages.as_slice())
    });
    let scope = json!([authority(c)?, plan, due, details]);
    let binding = digest(&serde_json::to_vec(&scope)?);
    Ok((
        Grant {
            versions,
            instructions,
            commands,
            approval_required,
            binding,
        },
        details,
    ))
}

fn receipts(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&root(c)?, "job-approvals")
}

pub(super) fn preview(
    c: &ResolvedConfig,
    plan: &Plan,
    due: i64,
    job: Option<&Job>,
) -> Result<Value> {
    let (grant, details) = snapshot(c, plan, due, job)?;
    let nonce = digest(&serde_json::to_vec(&(Uuid::new_v4(), &grant.binding))?);
    let expires = now() + 600;
    save(
        &receipts(c)?.join(format!("{nonce}.json")),
        &json!({"expires":expires,"job":job.map(|j|&j.id),
        "attempts":job.map(|j|j.attempts),"binding":grant.binding}),
    )?;
    Ok(json!({"approval_sha256":nonce,"expires_utc":expires,"scope":details}))
}

pub(super) fn accept(
    c: &ResolvedConfig,
    plan: &Plan,
    due: i64,
    job: Option<&Job>,
    approved: Option<&str>,
) -> Result<Option<Grant>> {
    if repair(plan).is_none() {
        ensure!(approved.is_none(), "unexpected repair approval");
        return Ok(None);
    }
    let key = approved.context("approval_required: use job preview or job scope and --approve")?;
    ensure!(
        key.len() == 64 && key.bytes().all(|v| v.is_ascii_hexdigit()),
        "invalid approval"
    );
    let dir = receipts(c)?;
    let _guard = lock(&dir, key)?;
    let path = dir.join(format!("{key}.json"));
    let receipt: Value = read(&path).context("approval_expired: preview required")?;
    let (grant, _) = snapshot(c, plan, due, job)?;
    ensure!(
        receipt["expires"].as_i64().is_some_and(|d| d >= now())
            && receipt["job"] == json!(job.map(|j| &j.id))
            && receipt["attempts"] == json!(job.map(|j| j.attempts))
            && receipt["binding"] == grant.binding,
        "approval_expired: changed job, targets, checks, rules, settings or expired preview"
    );
    std::fs::remove_file(path)?;
    Ok(Some(grant))
}

pub(super) fn changed(c: &ResolvedConfig, j: &Job) -> Result<bool> {
    if j.cancelled || j.states.values().all(|v| v == "done") {
        return Ok(false);
    }
    if j.authority != authority(c)? {
        return Ok(true);
    }
    if repair(&j.plan).is_none() {
        return Ok(false);
    }
    let Some(grant) = j.grant.as_ref() else {
        return Ok(true);
    };
    let final_step = j.plan.steps.last().context("missing step")?;
    if matches!(
        j.states[&final_step.name].as_str(),
        "done" | "running" | "cancelled" | "unknown"
    ) {
        return Ok(false);
    }
    Ok(!snapshot(c, &j.plan, j.due_utc, Some(j)).is_ok_and(|(s, _)| s.binding == grant.binding))
}

/// If the scheduler is shut down or its future is dropped while awaiting
/// the engine, stop this particular run. Never transfer a pending approval.
struct Running<'a> {
    hub: &'a Hub,
    c: &'a ResolvedConfig,
    id: String,
}
impl Drop for Running<'_> {
    fn drop(&mut self) {
        let _ = self
            .hub
            .request(self.c, "run.cancel", &json!({"id":self.id}));
    }
}

pub(super) async fn execute(
    c: &ResolvedConfig,
    claim: &Claim,
    hub: &Hub,
    interactive: bool,
) -> Result<Value> {
    let repair = claim.step.repair.as_ref().context("no repair")?;
    let scope = Scope {
        grant: claim.grant.clone().context("missing scope")?,
        interactive,
        job: claim.job.clone(),
        context: claim.context.clone(),
    };
    let input = json!({"mode":"work","prompt":claim.step.prompt,"timeout_secs":claim.ttl,
        "max_tokens":claim.tokens,"max_cost_usd":claim.cost,"max_tool_calls":claim.tools,
        "only_tools":permitted(),"require_changes":repair.files,"file_rules":repair.rules,
        "require_checks":repair.checks,"repair_attempts":repair.repair_attempts});
    let current = c.reload()?;
    ensure!(
        authority(&current)? == claim.authority,
        "approval_expired: configuration changed"
    );
    let id = hub.repair(current, &input, scope)?;
    let running = Running { hub, c, id };
    let p = path(c, &claim.job)?;
    let dir = p.parent().context("missing job directory")?;
    {
        let _guard = job_guard(dir, &claim.job).await?;
        let mut j = load(&p)?;
        ensure!(!j.cancelled, "cancelled");
        j.live_id = Some(running.id.clone());
        save(&p, &j)?;
    }
    loop {
        if let Some(result) = hub.result(&running.id)? {
            return Ok(result);
        }
        tokio::time::sleep(Duration::from_millis(90)).await;
    }
}

/// Keep the ephemeral GGUF service credential in process. A job cannot
/// obtain access to tools beyond the plan-mode ceiling.
pub(super) async fn plan_local(c: &ResolvedConfig, claim: &Claim, hub: &Hub) -> Result<Value> {
    let current = c.reload()?;
    ensure!(
        authority(&current)? == claim.authority,
        "job_authorization_changed: settings or model changed"
    );
    let input = json!({"mode":"plan","prompt":claim.text,"timeout_secs":claim.ttl,
        "max_tokens":claim.tokens,"max_cost_usd":claim.cost,"max_tool_calls":claim.tools});
    let id = argument(&hub.start(current, &input)?, "id")?.to_owned();
    let running = Running { hub, c, id };
    loop {
        if let Some(result) = hub.result(&running.id)? {
            return Ok(result);
        }
        ensure!(
            !hub.request(c, "run.events", &json!({"id":running.id,"after":u64::MAX}))?["pending"]
                .is_object(),
            "approval_required: a scheduled read requires operator approval"
        );
        tokio::time::sleep(Duration::from_millis(90)).await;
    }
}
