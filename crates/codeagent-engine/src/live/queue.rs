//! In-memory, owner-only follow-up turns. A retry of a client request
//! must never enqueue the same step twice. A failed or cancelled run can
//! only hand queued text back to the operator, never to a provider.
use super::*;
use crate::permissions;
use std::collections::BTreeSet;

const LIMIT: usize = 8;
const MAX_CHAIN: usize = 128;

#[derive(Clone, serde::Serialize)]
pub(super) struct Item {
    id: Uuid,
    prompt: String,
}

#[derive(Clone)]
pub(super) struct Policy {
    original: String,
    params: Value,
    // Every queued action resumes the exact successful parent turn.
    after: Option<String>,
    pub parent: Option<String>,
    pub request: Option<Uuid>,
}

#[derive(Clone, Default)]
pub(super) struct Inbox {
    items: VecDeque<Item>,
    seen: BTreeSet<Uuid>,
    declined: bool,
    closed: bool,
    pub handing_off: bool,
    next: Option<String>,
    held: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Continuation {
    pub policy: Option<Policy>,
    pub inbox: Inbox,
}

fn authority(c: &ResolvedConfig, mode: &str) -> Result<String> {
    let mut resolved = c.clone();
    let model = control::model(c, mode)?;
    if model.is_some() {
        resolved.config.provider.model = model.clone();
    }
    Ok(digest(&serde_json::to_vec(&json!([
        permissions::fingerprint(c)?,
        model,
        control::model(c, "fallback")?,
        crate::ledger::price(&resolved)?
    ]))?))
}

impl Policy {
    pub fn new(c: &ResolvedConfig, p: &Start) -> Result<Option<Self>> {
        // No automatic replay of an earlier set of write targets, a
        // verification contract, skill arguments, or a comparison.
        if !matches!(p.mode.as_str(), "plan" | "work" | "investigate")
            || p.only_edit.is_some()
            || !p.require_changes.is_empty()
            || !p.require_checks.is_empty()
            || !p.file_rules.is_empty()
            || p.output_schema.is_some()
        {
            return Ok(None);
        }
        Ok(Some(Self {
            original: authority(c, &p.mode)?,
            params: json!({"mode":p.mode,"only_tools":p.only_tools,"timeout_secs":p.timeout_secs,
                "max_tokens":p.max_tokens,"max_tool_calls":p.max_tool_calls,"max_cost_usd":p.max_cost_usd}),
            after: None,
            parent: None,
            request: None,
        }))
    }
    fn validate(&self, c: &ResolvedConfig) -> Result<()> {
        ensure!(
            authority(c, argument(&self.params, "mode")?)? == self.original,
            "queue_changed: model, permissions or limits changed"
        );
        Ok(())
    }
}

impl Interaction {
    pub(crate) fn verify_follow_up(&self, c: &ResolvedConfig, thread: &str) -> Result<()> {
        let Some(policy) = &self.0.queue else {
            return Ok(());
        };
        let Some(turn) = &policy.after else {
            return Ok(());
        };
        policy.validate(&c.reload()?)?;
        // Validate after acquiring the session lease. A different client
        // could have written to this thread between the two runs.
        let mut last = Value::Null;
        let (_, len) = crate::ledger::scan(&crate::ledger::path(c, thread)?, |item| {
            last = item;
            Ok(())
        })?;
        ensure!(
            len > 0
                && last["kind"] == "run.completed"
                && last["turn_id"] == *turn
                && last["data"]["status"] == "completed",
            "queue_changed: conversation changed after the queued turn"
        );
        Ok(())
    }
}

impl Inbox {
    pub fn event(&mut self, event: &Event) {
        match event.kind.as_str() {
            "approval.resolved" if event.data["accepted"] != true => self.declined = true,
            "upstream.task_started" | "upstream.turn_started" => self.closed = false,
            "upstream.task_complete" | "upstream.turn_complete" | "upstream.turn_aborted" => {
                self.closed = true
            }
            "run.completed" | "run.failed" => {
                self.closed = true;
                self.handing_off = !self.items.is_empty();
            }
            _ => {}
        }
    }
    pub(super) fn discardable(&self) -> bool {
        !self.handing_off && self.items.is_empty()
    }
    pub fn open(&self) -> bool {
        !self.closed && !self.declined
    }
    pub fn describe(&self, owner: &Run, s: &Stream, to: &mut Value, details: bool) {
        to["can_steer"] = json!(
            !self.closed
                && s.final_state.is_none()
                && !owner.stop.is_cancelled()
                && s.turn.is_some()
                && owner.mode != "compact"
                && owner.repair.is_none()
                && s.pending.is_none()
        );
        if let Some(q) = &owner.queue {
            to["can_queue"] = json!(
                self.open()
                    && s.final_state.is_none()
                    && !owner.stop.is_cancelled()
                    && s.turn.is_some()
                    && self.items.len() < LIMIT
                    && self.seen.len() < MAX_CHAIN
            );
            to["queue_length"] = json!(self.items.len());
            if let Some(id) = &q.parent {
                to["previous_run"] = json!(id);
            }
            if let Some(id) = &q.request {
                to["queued_input_id"] = json!(id);
            }
            if let Some(id) = &self.next {
                to["next_run"] = json!(id);
            }
            if let Some(code) = self.held {
                to["queue_held"] = json!(code);
            }
            if details {
                to["queue"] = json!(self.items);
            }
            if self.handing_off {
                to["status"] = json!("running");
                to["result"] = Value::Null;
                to["handoff"] = json!(true);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    id: String,
    turn_id: String,
    request_id: Uuid,
    prompt: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    id: String,
    request_id: Uuid,
}
impl Run {
    pub(super) fn enqueue(&self, c: &ResolvedConfig, params: &Value) -> Result<Value> {
        let add: Add = serde_json::from_value(params.clone())
            .context("invalid_input: queue needs turn_id, request_id and prompt")?;
        ensure!(
            add.id == self.id && !add.prompt.trim().is_empty() && add.prompt.len() <= 32768,
            "invalid_input: queued text must be 1–32768 bytes"
        );
        let policy = self
            .queue
            .as_ref()
            .context("queue_unavailable: cannot queue in this mode or verification scope")?;
        policy.validate(&c.reload()?)?;
        let mut s = self.lock();
        if s.inbox.seen.contains(&add.request_id) {
            bail!("duplicate_request: already received this input");
        }
        ensure!(
            s.final_state.is_none()
                && !self.stop.is_cancelled()
                && s.inbox.open()
                && s.turn.as_ref() == Some(&add.turn_id)
                && s.thread.is_some(),
            "turn_changed: cannot queue after this turn"
        );
        ensure!(
            s.inbox.items.len() < LIMIT && s.inbox.seen.len() < MAX_CHAIN,
            "queue_full: start a fresh turn"
        );
        s.inbox.seen.insert(add.request_id);
        s.inbox.items.push_back(Item {
            id: add.request_id,
            prompt: add.prompt,
        });
        Ok(
            json!({"status":"queued","request_id":add.request_id,"position":s.inbox.items.len(),"turn_id":add.turn_id}),
        )
    }
    pub(super) fn dequeue(&self, params: &Value) -> Result<Value> {
        let drop: Remove = serde_json::from_value(params.clone())
            .context("invalid_input: expected a single queue ID")?;
        let mut s = self.lock();
        ensure!(
            drop.id == self.id && !s.inbox.handing_off,
            "turn_changed: refresh queued inputs"
        );
        let pos = s
            .inbox
            .items
            .iter()
            .position(|i| i.id == drop.request_id)
            .context("request_expired: input already removed or started")?;
        Ok(json!({"removed":s.inbox.items.remove(pos)}))
    }
}

impl Hub {
    /// Called only after the engine future and both its leases have dropped.
    pub(super) fn advance(&self, owner: &Run, config: Option<&ResolvedConfig>) {
        let Some(policy) = &owner.queue else { return };
        let (mut inbox, thread, turn) = {
            let mut s = owner.lock();
            if !s.inbox.handing_off {
                return;
            }
            let hold = if s.inbox.declined {
                Some("approval_declined")
            } else if owner.stop.is_cancelled() || self.1.is_cancelled() {
                Some("cancelled")
            } else if s
                .final_state
                .as_ref()
                .is_none_or(|r| r["status"] != "completed")
                || s.thread.is_none()
                || s.turn.is_none()
            {
                Some("previous_incomplete")
            } else {
                None
            };
            if let Some(code) = hold {
                s.inbox.handing_off = false;
                s.inbox.held = Some(code);
                return;
            }
            (s.inbox.clone(), s.thread.clone(), s.turn.clone())
        };
        let next = (|| -> Result<Value> {
            let item = inbox.items.pop_front().context("empty follow-up")?;
            inbox.handing_off = false;
            inbox.closed = false;
            let config = config.context("missing original workspace")?.reload()?;
            policy.validate(&config)?;
            let mut params = policy.params.clone();
            params["session"] = json!(thread);
            params["prompt"] = json!(item.prompt);
            let mut next = policy.clone();
            next.after = turn;
            next.parent = Some(owner.id.clone());
            next.request = Some(item.id);
            self.launch(
                config,
                &params,
                None,
                false,
                None,
                Some(Continuation {
                    policy: Some(next),
                    inbox,
                }),
            )
        })();
        let mut s = owner.lock();
        if let Some(id) = next.as_ref().ok().and_then(|r| r["id"].as_str()) {
            s.inbox.next = Some(id.to_owned());
            s.inbox.items.clear();
        } else {
            s.inbox.held = Some("cannot_start");
        }
        s.inbox.handing_off = false;
    }
}

impl Inbox {
    pub(super) fn hold(&mut self) {
        self.handing_off = false;
        self.held = Some("cannot_start");
    }
}
