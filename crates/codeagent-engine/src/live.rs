//! A run stays owned by the product, not its view. A client may disconnect, change
//! conversations or miss notifications and catch up from an explicit cursor.
mod queue;
use crate::{
    CodexEngineAdapter, Mode, RunOptions, RunRequest, control, local_state::*,
    sessions::SessionAction,
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use codeagent_protocol::Event;
use queue::{Continuation, Inbox, Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_ACTIVE: usize = 6;
const MAX_RUNS: usize = 48;
const MAX_EVENTS: usize = 2048;
const MAX_BYTES: usize = 4 << 20;

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Start {
    request_id: Option<Uuid>,
    prompt: String,
    mode: String,
    session: Option<String>,
    fork: bool,
    fork_after: Option<usize>,
    files: Vec<PathBuf>,
    images: Vec<PathBuf>,
    image_sha256: Option<Vec<String>>,
    skills: Vec<String>,
    references: Vec<crate::context::Reference>,
    output_schema: Option<Value>,
    transcript: Option<String>,
    transcript_attachments: bool,
    review: Option<crate::review::Scope>,
    timeout_secs: Option<u64>,
    max_tokens: Option<i64>,
    max_tool_calls: Option<u64>,
    only_tools: Option<Vec<String>>,
    file_rules: Vec<crate::FileRule>,
    require_changes: Vec<String>,
    only_edit: Option<Vec<String>>,
    require_checks: Vec<String>,
    repair_attempts: u8,
    max_cost_usd: Option<f64>,
}

struct Request {
    id: String,
    kind: String,
    data: Value,
    sender: oneshot::Sender<String>,
}

#[derive(Default)]
struct Stream {
    inbox: Inbox,
    thread: Option<String>,
    turn: Option<String>,
    events: VecDeque<(usize, Event)>,
    next: u64,
    bytes: usize,
    usage: Option<Value>,
    model: Option<String>,
    pending: Option<Request>,
    final_state: Option<Value>,
    checkpoints: Vec<String>,
}
struct Run {
    start_digest: Option<String>,
    queue: Option<Policy>,
    only_edit: Option<Vec<String>>,
    service_edit: bool,
    repair: Option<crate::tasks::repair::Scope>,
    id: String,
    mode: String,
    parent: Option<String>,
    fork_after: Option<usize>,
    worker: Option<crate::agents::Worker>,
    prompt: String,
    created: String,
    start: Instant,
    stop: CancellationToken,
    stream: Mutex<Stream>,
}
impl Run {
    fn lock(&self) -> MutexGuard<'_, Stream> {
        self.stream.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn push(&self, mut event: Event) -> Result<()> {
        let mut s = self.lock();
        ensure!(s.final_state.is_none(), "run already closed");
        if let Some(thread) = &event.thread_id {
            s.thread = Some(thread.clone());
        }
        if let Some(turn) = &event.turn_id {
            s.turn = Some(turn.clone());
        }
        s.inbox.event(&event);
        if event.kind == "thread.started" {
            s.model = event.data["model"].as_str().map(str::to_owned);
        }
        if event.kind == "usage.updated" {
            s.usage = Some(event.data.clone());
        }
        if self.repair.is_some()
            && event.kind == "tool.completed"
            && event.data["success"] == true
            && matches!(
                event.data["tool"].as_str(),
                Some("edit_file" | "edit_files")
            )
            && let Some(key) = event.data["checkpoint"].as_str()
        {
            s.checkpoints.push(key.into());
        }
        if matches!(event.kind.as_str(), "run.completed" | "run.failed") {
            s.pending = None;
            s.final_state = Some(event.data.clone());
        }
        s.next += 1;
        event.seq = s.next;
        let mut bytes = serde_json::to_vec(&event)?.len();
        if bytes > MAX_BYTES / 2 {
            event.data = json!({"truncated":true,"bytes":bytes});
            bytes = serde_json::to_vec(&event)?.len();
        }
        s.events.push_back((bytes, event));
        s.bytes += bytes;
        while s.events.len() > MAX_EVENTS || s.bytes > MAX_BYTES {
            if let Some((n, _)) = s.events.pop_front() {
                s.bytes -= n;
            }
        }
        Ok(())
    }
    fn failed(&self, message: String) {
        let code = message
            .split(':')
            .next()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
            .unwrap_or("runtime_error");
        let mut e = Event::new(
            0,
            "run.failed",
            json!({"status":"failed","error":{"code":code,"message":message},"elapsed_ms":self.start.elapsed().as_millis()}),
        );
        {
            let s = self.lock();
            e.thread_id = s.thread.clone();
            e.turn_id = s.turn.clone();
        }
        let _ = self.push(e);
    }
    fn snapshot(&self, after: Option<u64>) -> Value {
        let s = self.lock();
        let first = s.events.front().map_or(s.next + 1, |(_, e)| e.seq);
        let status = s
            .final_state
            .as_ref()
            .map(|v| v["status"].clone())
            .unwrap_or_else(|| {
                json!(if self.stop.is_cancelled() {
                    "stopping"
                } else if s.pending.is_some() {
                    "waiting"
                } else {
                    "running"
                })
            });
        let mut v = json!({"id":self.id,"mode":self.mode,"parent":self.parent,"prompt":self.prompt,
            "created":self.created,"thread_id":s.thread,"turn_id":s.turn,"status":status,"fork_after":self.fork_after,
            "elapsed_ms":s.final_state.as_ref().and_then(|v|v["elapsed_ms"].as_u64()).unwrap_or(self.start.elapsed().as_millis() as u64),"latest":s.next});
        if let Some(paths) = &self.only_edit {
            v["only_edit"] = json!(paths);
        }
        if let Some(job) = &self.repair {
            v["job_id"] = json!(job.job);
        }
        if let Some(cursor) = after {
            let events: Vec<_> = s
                .events
                .iter()
                .filter(|(_, e)| e.seq > cursor)
                .take(256)
                .map(|(_, e)| e)
                .collect();
            v["cursor"] = json!(events.last().map_or(cursor, |e| e.seq));
            v["first"] = json!(first);
            v["gap"] = json!(cursor.saturating_add(1) < first);
            v["events"] = json!(events);
            v["pending"] = s
                .pending
                .as_ref()
                .map(|p| json!({"id":p.id,"kind":p.kind,"data":p.data}))
                .unwrap_or(Value::Null);
            v["result"] = json!(s.final_state);
        }
        s.inbox.describe(self, &s, &mut v, after.is_some());
        v
    }
}

#[derive(Clone)]
pub struct Interaction(Arc<Run>);
impl Interaction {
    pub(crate) fn stop(&self) -> CancellationToken {
        self.0.stop.clone()
    }
    pub(crate) fn repair(&self) -> Option<&crate::tasks::repair::Scope> {
        self.0.repair.as_ref()
    }
    pub(crate) fn service_edit(&self) -> bool {
        self.0.service_edit
    }
    pub(crate) fn worker(&self) -> Option<&crate::agents::Worker> {
        self.0.worker.as_ref()
    }
    pub(crate) async fn ask(&self, kind: &str, data: &Value) -> Result<String> {
        if self.repair().is_some_and(|scope| !scope.interactive) {
            bail!("approval_required: open this job in the workbench");
        }
        if let Some(worker) = self.worker() {
            ensure!(
                kind == "approval",
                "approval_required: worker cannot answer user questions"
            );
            let (parent, gate) = worker
                .relay
                .as_ref()
                .context("approval_required: no parent for worker approval")?;
            let _guard = gate.lock().await;
            let mut details = data.clone();
            details["worktree"] = json!(worker.tree);
            details["worker_id"] = json!(self.0.id);
            return parent.ask_direct(kind, &details).await;
        }
        self.ask_direct(kind, data).await
    }
    async fn ask_direct(&self, kind: &str, data: &Value) -> Result<String> {
        struct Expire(Arc<Run>, String);
        impl Drop for Expire {
            fn drop(&mut self) {
                let mut s = self.0.lock();
                if s.pending.as_ref().is_some_and(|p| p.id == self.1) {
                    s.pending = None;
                }
            }
        }
        let (sender, receiver) = oneshot::channel();
        let id = Uuid::new_v4().to_string();
        {
            let mut s = self.0.lock();
            ensure!(
                s.pending.is_none() && s.final_state.is_none(),
                "interaction closed"
            );
            s.pending = Some(Request {
                id: id.clone(),
                kind: kind.into(),
                data: data.clone(),
                sender,
            });
        }
        let _expire = Expire(self.0.clone(), id);
        Ok(receiver.await?)
    }
}

#[derive(Default, Clone)]
pub struct Hub(
    Arc<Mutex<BTreeMap<String, Arc<Run>>>>,
    CancellationToken,
    // A retired run ID is never admitted twice in this service. The bound
    // caps memory without silently expiring replay protection.
    Arc<Mutex<std::collections::BTreeSet<Uuid>>>,
);
impl Hub {
    fn get(&self, id: &str) -> Result<Arc<Run>> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .cloned()
            .context("run_not_found: use history to reopen the session")
    }
    pub fn list(&self) -> Value {
        let mut runs: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect();
        runs.sort_by_key(|r| std::cmp::Reverse(r.start));
        Value::Array(runs.iter().map(|r| r.snapshot(None)).collect())
    }
    pub fn start(&self, config: ResolvedConfig, params: &Value) -> Result<Value> {
        self.launch(
            config,
            params,
            None,
            false,
            None,
            Some(Continuation::default()),
        )
    }
    /// Only the local stdio MCP host can request this narrower mode.
    pub(crate) fn service(
        &self,
        config: ResolvedConfig,
        params: &Value,
        edit: bool,
    ) -> Result<Value> {
        self.launch(config, params, None, edit, None, None)
    }
    pub(crate) fn child(
        &self,
        config: ResolvedConfig,
        params: &Value,
        worker: crate::agents::Worker,
    ) -> Result<String> {
        let started = self.launch(config, params, Some(worker), false, None, None)?;
        Ok(argument(&started, "id")?.to_owned())
    }
    pub(crate) fn repair(
        &self,
        config: ResolvedConfig,
        params: &Value,
        scope: crate::tasks::repair::Scope,
    ) -> Result<String> {
        let v = self.launch(config, params, None, false, Some(scope), None)?;
        Ok(argument(&v, "id")?.to_owned())
    }
    pub(crate) fn result(&self, id: &str) -> Result<Option<Value>> {
        let r = self.get(id)?;
        let s = r.lock();
        Ok(s.final_state.as_ref().map(|result| {
            let mut value = result.clone();
            value["live_id"] = json!(id);
            value["checkpoints"] = json!(s.checkpoints);
            value
        }))
    }
    pub(crate) fn report(&self, id: &str) -> Result<Value> {
        let run = self.get(id)?;
        let mut row = run.snapshot(None);
        let s = run.lock();
        let w = run.worker.as_ref().context("not a worker")?;
        row["role"] = json!(w.role);
        row["parent_thread_id"] = json!(w.parent);
        if let Some(name) = &w.tree {
            row["worktree"] = json!(name);
        }
        row["model"] = json!(s.model);
        if let Some(usage) = &s.usage {
            row["reported_tokens"] = json!(crate::ledger::meter::direct(&usage["usage"]));
            row["reported_cost"] = usage["cost"].clone();
        }
        if let Some(result) = &s.final_state {
            row["status"] = result["status"].clone();
            row["tokens"] = json!(crate::ledger::meter::direct(&result["usage"]));
            for key in ["error", "message", "tool_calls", "cost"] {
                row[key] = result[key].clone();
            }
        } else if s.thread.is_none() && !run.stop.is_cancelled() {
            row["status"] = json!("starting");
        }
        Ok(row)
    }
    fn launch(
        &self,
        config: ResolvedConfig,
        params: &Value,
        worker: Option<crate::agents::Worker>,
        service_edit: bool,
        repair: Option<crate::tasks::repair::Scope>,
        chain: Option<Continuation>,
    ) -> Result<Value> {
        let mut p: Start = serde_json::from_value(params.clone())
            .context("invalid_input: invalid run parameters")?;
        if let Some(key) = p.request_id {
            ensure!(
                key.get_version_num() == 4
                    && worker.is_none()
                    && !service_edit
                    && repair.is_none()
                    && chain.is_some(),
                "invalid_input: request_id requires a fresh UUID v4 for a user run"
            );
        }
        if p.mode.is_empty() {
            p.mode = "work".into();
        }
        let mode = match p.mode.as_str() {
            "work" => Mode::Work,
            "plan" => Mode::Plan,
            "review" => Mode::Review,
            "investigate" => Mode::Investigate,
            "compact" => Mode::Compact,
            _ => bail!("invalid_input: unknown mode"),
        };
        ensure!(
            p.review.is_none() || mode == Mode::Review,
            "invalid_input: review comparison requires review mode"
        );
        crate::edit_scope::EditScope::new(
            &config,
            mode,
            p.only_edit.as_deref(),
            &p.require_changes,
        )?;
        if mode == Mode::Review && p.prompt.trim().is_empty() {
            p.prompt = "Review the current Git changes.".into();
        }
        ensure!(
            mode == Mode::Compact || !p.prompt.trim().is_empty(),
            "invalid_input: empty task"
        );
        let ttl = p.timeout_secs.unwrap_or(600);
        ensure!(
            (1..=86400).contains(&ttl)
                && p.prompt.len() <= 1 << 20
                && p.files.len() + p.references.len() <= 32
                && p.images.len() <= 8
                && p.image_sha256
                    .as_ref()
                    .is_none_or(|hashes| hashes.len() == p.images.len()
                        && hashes
                            .iter()
                            .all(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())))
                && p.skills.len() <= 16
                && p.max_tokens.is_none_or(|n| n > 0)
                && p.max_cost_usd.is_none_or(|n| n.is_finite() && n > 0.0),
            "invalid_input: invalid limits"
        );
        ensure!(
            p.fork_after
                .is_none_or(|n| n > 0 && p.fork && p.session.is_some())
                && !(mode == Mode::Compact && p.fork),
            "invalid_fork_point: requires a source and a successful turn"
        );
        let session = match &p.session {
            Some(id) if p.fork_after.is_some() => {
                SessionAction::ForkAfter(id.clone(), p.fork_after.unwrap_or_default())
            }
            Some(id) if p.fork => SessionAction::Fork(id.clone()),
            Some(id) => SessionAction::Resume(id.clone()),
            None if p.fork || mode == Mode::Compact => {
                bail!("session_required: select a conversation")
            }
            None => SessionAction::New,
        };
        let runtime = tokio::runtime::Handle::try_current()?;
        if let Some(w) = &worker {
            ensure!(
                mode == if w.tree.is_some() {
                    Mode::Work
                } else {
                    Mode::Investigate
                } && matches!(session, SessionAction::New),
                "only fresh workers can be delegated"
            );
        }
        let allow_queue = chain.is_some();
        let Continuation { mut policy, inbox } = chain.unwrap_or_default();
        if allow_queue && policy.is_none() {
            policy = Policy::new(&config, &p)?;
        }
        let handoff_config = policy.as_ref().map(|_| config.clone());
        let hub = self.clone();
        let start_digest = p
            .request_id
            .map(|_| serde_json::to_vec(params).map(|raw| digest(&raw)))
            .transpose()?;
        let run = Arc::new(Run {
            start_digest,
            queue: policy,
            only_edit: p.only_edit.clone(),
            service_edit,
            repair,
            id: p.request_id.unwrap_or_else(Uuid::new_v4).to_string(),
            mode: p.mode,
            parent: p.session,
            fork_after: p.fork_after,
            worker,
            prompt: p.prompt.chars().take(32768).collect(),
            created: chrono::Utc::now().to_rfc3339(),
            start: Instant::now(),
            stop: CancellationToken::new(),
            stream: Mutex::new(Stream {
                inbox,
                ..Default::default()
            }),
        });
        {
            let mut book = self.0.lock().unwrap_or_else(|p| p.into_inner());
            ensure!(!self.1.is_cancelled(), "service_closing");
            if let Some(previous) = book.get(&run.id) {
                ensure!(
                    run.start_digest.is_some() && run.start_digest == previous.start_digest,
                    "request_conflict: this run ID is already bound to a different request"
                );
                let mut original = previous.snapshot(None);
                original["replayed"] = json!(true);
                return Ok(original);
            }
            if let Some(id) = p.request_id {
                let used = self.2.lock().unwrap_or_else(|e| e.into_inner());
                ensure!(
                    !used.contains(&id),
                    "request_expired: review history before issuing a new request"
                );
                ensure!(
                    used.len() < 65536,
                    "service_capacity: restart the service to admit more user runs"
                );
            }
            ensure!(
                book.values()
                    .filter(|r| r.lock().final_state.is_none())
                    .count()
                    < MAX_ACTIVE,
                "busy: six running tasks"
            );
            if book.len() >= MAX_RUNS
                && let Some(oldest) = book
                    .values()
                    .filter(|r| {
                        let s = r.lock();
                        s.final_state.is_some() && s.inbox.discardable()
                    })
                    .min_by_key(|r| r.start)
                    .map(|r| r.id.clone())
            {
                book.remove(&oldest);
            }
            ensure!(
                book.len() < MAX_RUNS,
                "busy: retrieve or remove held inputs before starting a new task"
            );
            if let Some(id) = p.request_id {
                self.2.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
            }
            book.insert(run.id.clone(), run.clone());
        }
        let response = run.snapshot(None);
        let options = RunOptions {
            mode,
            session,
            review: p.review,
            only_tools: p.only_tools,
            require_changes: p.require_changes,
            only_edit: p.only_edit,
            file_rules: p.file_rules,
            require_checks: p.require_checks,
            repair_attempts: p.repair_attempts,
            files: p.files,
            images: p.images,
            image_sha256: p.image_sha256,
            skills: p.skills,
            references: p.references,
            output_schema: p.output_schema,
            transcript: p.transcript,
            transcript_attachments: p.transcript_attachments,
            max_tokens: p.max_tokens,
            max_tool_calls: p.max_tool_calls,
            max_cost_usd: p.max_cost_usd,
            interaction: Some(Interaction(run.clone())),
        };
        let request = RunRequest {
            config,
            prompt: p.prompt,
            options,
            timeout: Duration::from_secs(ttl),
        };
        let owner = run.clone();
        if let Err(e)=std::thread::Builder::new().name("codeagent-live".into()).stack_size(8<<20).spawn(move||{
            let finished=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||runtime.block_on(async {
                let _lease=if let Some(worker)=&owner.worker {
                    tokio::select!{
                        permits=worker.acquire()=>Some(permits?),
                        _=owner.stop.cancelled()=>{
                            owner.push(Event::new(0,"run.completed",json!({"status":"cancelled","elapsed_ms":owner.start.elapsed().as_millis(),"tool_calls":0})))?;
                            return Ok::<_,anyhow::Error>(())
                        }
                    }
                }else{None};
                let mut request=request;
                request.timeout=request.timeout.saturating_sub(owner.start.elapsed());
                ensure!(!request.timeout.is_zero(),"time_budget_exceeded: worker expired in queue");
                CodexEngineAdapter.drive(request,&mut |event|owner.push(event),None).await?;
                Ok(())
            })));
            match finished {
                Ok(Ok(_))=>{},
                Ok(Err(error))=>owner.failed(format!("{error:#}")),
                Err(_)=>owner.failed("runtime_error: engine worker exited unexpectedly".into()),
            }
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
                let _entered=runtime.enter();
                hub.advance(&owner, handoff_config.as_ref());
            })).is_err() {
                owner.lock().inbox.hold();
            }
        }){run.failed(e.to_string());return Err(e.into())}
        Ok(response)
    }
    pub fn request(&self, config: &ResolvedConfig, method: &str, params: &Value) -> Result<Value> {
        if method == "run.list" {
            return Ok(self.list());
        }
        if method == "run.start" {
            return self.start(config.clone(), params);
        }
        let r = self.get(argument(params, "id")?)?;
        match method {
            "run.queue" => r.enqueue(config, params),
            "run.dequeue" => r.dequeue(params),
            "run.events" => Ok(r.snapshot(Some(params["after"].as_u64().unwrap_or(0)))),
            "run.answer" => {
                let id = argument(params, "request_id")?;
                let answer = argument(params, "answer")?;
                ensure!(answer.len() <= 32768, "invalid answer");
                let mut s = r.lock();
                let req = s
                    .pending
                    .as_ref()
                    .context("request_expired: no pending input")?;
                ensure!(
                    req.id == id && !r.stop.is_cancelled(),
                    "request_expired: action changed"
                );
                if req.kind == "approval" {
                    ensure!(matches!(answer, "yes" | "no"), "expected yes or no")
                }
                let req = s.pending.take().context("request expired")?;
                req.sender
                    .send(answer.to_owned())
                    .map_err(|_| anyhow::anyhow!("request_expired"))?;
                Ok(json!({"accepted":true,"request_id":id}))
            }
            "run.cancel" => {
                ensure!(r.lock().final_state.is_none(), "run already finished");
                r.stop.cancel();
                Ok(json!({"status":"stopping"}))
            }
            "run.steer" => {
                ensure!(
                    r.repair.is_none(),
                    "job_scope_denied: repair instructions are bound to the approved goal"
                );
                let s = r.lock();
                ensure!(
                    s.final_state.is_none()
                        && s.turn.is_some()
                        && s.pending.is_none()
                        && !r.stop.is_cancelled()
                        && params
                            .get("turn_id")
                            .is_none_or(|t| t.as_str() == s.turn.as_deref()),
                    "wait for the active turn"
                );
                control::send_bound(
                    config,
                    s.thread.as_deref().context("thread not ready")?,
                    "steer",
                    Some(argument(params, "prompt")?),
                    s.turn.as_deref(),
                )
            }
            _ => bail!("method_not_found"),
        }
    }
    pub(crate) fn cancel_all(&self) {
        for run in self.0.lock().unwrap_or_else(|p| p.into_inner()).values() {
            run.stop.cancel();
        }
    }
    pub async fn shutdown(&self) {
        self.1.cancel();
        let tasks: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .cloned()
            .collect();
        for r in &tasks {
            r.stop.cancel();
        }
        let until = Instant::now() + Duration::from_secs(25);
        while tasks.iter().any(|r| r.lock().final_state.is_none()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}
