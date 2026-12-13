//! Append-only trace index. Authoritative message content remains in the upstream rollout.
//! No raw prompts, tool arguments, program output, or provider secrets are stored here.
pub(crate) mod meter;
use crate::{control, local_state::*, workspace};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use codeagent_protocol::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub input: f64,
    pub cached: f64,
    pub output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
}
impl Price {
    fn validate(&self) -> Result<()> {
        ensure!(
            [
                self.input,
                self.output,
                self.cached,
                self.cache_write.unwrap_or(0.)
            ]
            .into_iter()
            .all(|p| p.is_finite() && (0.0..=1e7).contains(&p)),
            "invalid per-million USD rates"
        );
        Ok(())
    }
    pub fn cost(&self, usage: &Value) -> Option<f64> {
        let u = usage
            .get("turn_token_usage")
            .unwrap_or(&usage["total_token_usage"]);
        let input = u["input_tokens"].as_u64()?;
        let output = u["output_tokens"].as_u64()?;
        let cached = u["cached_input_tokens"].as_u64().unwrap_or(0);
        let written = u["cache_write_input_tokens"].as_u64().unwrap_or(0);
        let rate = if written > 0 { self.cache_write? } else { 0.0 };
        let plain = input.checked_sub(cached)?.checked_sub(written)?;
        Some(
            (plain as f64 * self.input
                + cached as f64 * self.cached
                + written as f64 * rate
                + output as f64 * self.output)
                / 1e6,
        )
    }
}

/// Note that the owner trace can contain filenames and hashes. Only expose
/// this explicit, short allowlist of activity, independent of trace evolution.
pub(crate) fn companion(
    c: &ResolvedConfig,
    id: &str,
    after: u64,
    cache: &mut Option<(u64, u64, Value)>,
) -> Result<Value> {
    let p = path(c, id)?;
    clean_leaf(&p)?;
    let size = match fs::metadata(&p) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    if let Some((bytes, seq, v)) = cache
        && size == *bytes
        && after == *seq
    {
        return Ok(v.clone());
    }
    let mut rows = std::collections::VecDeque::new();
    let mut cursor = after;
    let mut omitted = false;
    let (latest, complete) = scan(&p, |e| {
        let kind = match e["kind"].as_str().unwrap_or("") {
            "thread.started" => "start",
            "upstream.turn_started" | "upstream.task_started" => "turn",
            "upstream.context_compacted" => "compact",
            "tool.started"
            | "upstream.exec_command_begin"
            | "upstream.patch_apply_begin"
            | "upstream.mcp_tool_call_begin" => "tool",
            "tool.completed"
            | "upstream.exec_command_end"
            | "upstream.patch_apply_end"
            | "upstream.mcp_tool_call_end" => "result",
            "run.completed" => "finish",
            "verification.result" => "check",
            "control.received" => "control",
            "approval.resolved" => "approval",
            "provider.retry" => "retry",
            "worker.finished" => "worker",
            _ => "",
        };
        let n = e["seq"].as_u64().unwrap_or_default();
        if n <= after || after != 0 && rows.len() >= 80 {
            return Ok(());
        }
        cursor = n;
        if kind.is_empty() {
            return Ok(());
        }
        let d = &e["data"];
        let mut row = json!({"seq":n,"kind":kind,"time":e["timestamp"]});
        if let Some(tool) = d["tool"].as_str() {
            row["tool"] = json!(match tool {
                "read_file"
                | "list_dir"
                | "search_files"
                | "edit_file"
                | "edit_files"
                | "apply_patch"
                | "run_command"
                | "run_program"
                | "verify"
                | "web_fetch"
                | "web_search"
                | "inspect_mcp"
                | "call_mcp_tool"
                | "search_memory"
                | "read_skill_resource" => tool,
                _ => "other",
            });
        }
        if let Some(status) = d["status"].as_str().filter(|s| {
            matches!(
                *s,
                "completed"
                    | "passed"
                    | "failed"
                    | "cancelled"
                    | "timed_out"
                    | "interrupted"
                    | "timeout"
                    | "budget_exceeded"
            )
        }) {
            row["status"] = json!(status);
        }
        if kind == "control"
            && let Some(id) = d["control_id"]
                .as_str()
                .and_then(|v| uuid::Uuid::parse_str(v).ok())
        {
            row["control_id"] = json!(id);
        }
        for k in ["success", "accepted"] {
            if let Some(b) = d[k].as_bool() {
                row[k] = json!(b);
            }
        }
        if let Some(ms) = d["elapsed_ms"].as_u64() {
            row["elapsed_ms"] = json!(ms)
        }
        if rows.len() == 80 {
            rows.pop_front();
            omitted = true;
        }
        rows.push_back(row);
        Ok(())
    })?;
    ensure!(after <= latest, "cursor expired");
    let result = json!({"events":rows,"cursor":cursor,"latest":latest,"earlier":omitted});
    if complete == size {
        // Subsequent idle polls avoid a full rescan. Do not cache partial writes.
        *cache = Some((size, after, result.clone()));
    }
    Ok(result)
}
pub fn price(c: &ResolvedConfig) -> Result<Option<Price>> {
    let Some(name) = &c.config.provider.model else {
        return Ok(None);
    };
    let p = c.home.join("prices.json");
    if !p.try_exists()? {
        return Ok(None);
    }
    let prices: BTreeMap<String, BTreeMap<String, Price>> = read(&p)?;
    let Some(&rate) = prices.get(&control::identity(c)).and_then(|r| r.get(name)) else {
        return Ok(None);
    };
    rate.validate()?;
    Ok(Some(rate))
}
pub fn set_price(c: &ResolvedConfig, model: &str, rate: Price) -> Result<Value> {
    ensure!(
        !model.trim().is_empty() && model.len() <= 150,
        "invalid model"
    );
    rate.validate()?;
    let home = crate::prepare_engine_home(&c.home)?;
    let _guard = lock(&home, "prices")?;
    let p = c.home.join("prices.json");
    let mut prices: BTreeMap<String, BTreeMap<String, Price>> = if p.try_exists()? {
        read(&p)?
    } else {
        Default::default()
    };
    prices
        .entry(control::identity(c))
        .or_default()
        .insert(model.to_owned(), rate);
    save(&p, &prices)?;
    Ok(json!({"model":model,"usd_per_million":rate}))
}
pub(crate) fn path(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    let id = uuid::Uuid::parse_str(id)?;
    Ok(directory(&root(c)?, "traces")?.join(format!("{id}.jsonl")))
}
pub(crate) fn scan<F: FnMut(Value) -> Result<()>>(
    p: &std::path::Path,
    mut callback: F,
) -> Result<(u64, u64)> {
    clean_leaf(p)?;
    if !p.try_exists()? {
        return Ok((0, 0));
    }
    let mut offset = 0;
    let mut seq = 0;
    let mut observed = BTreeMap::new();
    let expected_thread = p
        .file_stem()
        .and_then(|n| n.to_str())
        .context("invalid trace filename")?;
    let mut file = BufReader::new(fs::File::open(p)?);
    let mut line = Vec::new();
    loop {
        use std::io::Read;
        line.clear();
        let n = (&mut file).take(1 << 20).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        ensure!(n < 1 << 20, "trace record too large");
        if line.last() != Some(&b'\n') {
            break;
        }
        let mut r: Value = serde_json::from_slice(&line).context("invalid trace index")?;
        ensure!(
            r["version"] == 1 && r["thread_id"] == expected_thread,
            "trace schema or thread mismatch"
        );
        let id =
            uuid::Uuid::parse_str(argument(&r, "event_id")?).context("invalid trace event id")?;
        let position = r["seq"].as_u64().context("missing trace offset")?;
        r["seq"] = Value::Null;
        let hash = digest(&serde_json::to_vec(&r)?);
        r["seq"] = json!(position);
        offset += n as u64;
        if let Some(previous) = observed.get(&id) {
            ensure!(
                previous == &hash && position <= seq + 1 && position > 0,
                "conflicting duplicate trace event"
            );
            seq = seq.max(position);
            continue;
        }
        ensure!(position == seq + 1, "trace index is out of sequence");
        observed.insert(id, hash);
        seq = position;
        callback(r)?;
    }
    Ok((seq, offset))
}
pub(crate) struct Trace {
    file: fs::File,
    seq: u64,
    run: String,
    provider: String,
    model: Option<String>,
}
impl Trace {
    pub fn open(c: &ResolvedConfig, id: &str, run: &str) -> Result<Self> {
        let p = path(c, id)?;
        let (seq, offset) = scan(&p, |_| Ok(()))?;
        let file = fs::OpenOptions::new().create(true).append(true).open(&p)?;
        if file.metadata()?.len() != offset {
            // Append handles on Windows have FILE_APPEND_DATA but not
            // FILE_WRITE_DATA. Open a separate writer under the session lock
            // solely to remove an incomplete final JSON record.
            clean_leaf(&p)?;
            let repair = fs::OpenOptions::new()
                .write(true)
                .open(&p)
                .context("trace_repair: writer unavailable")?;
            ensure!(
                repair.metadata()?.len() == file.metadata()?.len()
                    && repair.metadata()?.len() > offset,
                "trace_repair: file changed"
            );
            repair
                .set_len(offset)
                .context("trace_repair: failed to remove partial record")?;
            repair.sync_all()?;
        }
        Ok(Self {
            file,
            seq,
            run: run.into(),
            provider: control::identity(c),
            model: c.config.provider.model.clone(),
        })
    }
    pub fn record(&mut self, event: &Event) -> Result<()> {
        if event.kind.ends_with("_delta") {
            return Ok(());
        }
        let d = &event.data;
        let mut data = json!({});
        if d["worktree"].is_string() {
            data["worktree"] = d["worktree"].clone();
        }
        for key in [
            "previous_user_bytes",
            "projected_user_bytes",
            "omitted",
            "shortened",
            "budget_bytes",
            "checkpoint_sha256",
            "context_window",
            "start_event_id",
            "outcome",
            "call_id",
            "tool",
            "success",
            "status",
            "exit_code",
            "elapsed_ms",
            "tool_calls",
            "cost",
            "mode",
            "forked_from",
            "action",
            "accepted",
            "bytes",
            "sha256",
            "source_count",
            "role",
            "child_cost",
            "child_tokens",
            "worker_id",
            "parent_thread_id",
            "child_thread_id",
            "child_model",
            "modified",
            "expired",
            "scope_sha256",
            "from",
            "to",
            "http_status",
            "attempt",
            "delay_ms",
        ] {
            if let Some(v) = d.get(key)
                && (v.is_boolean() || v.is_number() || v.as_str().is_some_and(|s| s.len() <= 256))
            {
                data[key] = v.clone();
            }
        }
        if event.kind == "control.received"
            && let Some(id) = d["id"].as_str().and_then(|v| uuid::Uuid::parse_str(v).ok())
        {
            data["control_id"] = json!(id);
        }
        // Web receipts are assembled by the network client from typed metadata.
        // Never persist the separate, user-facing citation URLs or titles.
        if event.kind == "tool.completed"
            && matches!(d["tool"].as_str(), Some("web_fetch" | "web_search"))
            && d["web"].is_object()
        {
            data["web"] = d["web"].clone();
        }
        if event.kind == "upstream.raw_response_completed" {
            if let Some(id) = d["response_id"].as_str() {
                data["response_id_sha256"] = json!(digest(id.as_bytes()));
            }
            data["token_usage"] = d["token_usage"].clone();
        }
        if let Some(id) = d["call_id"].as_str().filter(|s| s.len() > 256) {
            data["call_id"] = json!(format!("sha256-{}", digest(id.as_bytes())));
        }
        if let Some(args) = d.get("arguments") {
            data["arguments_sha256"] = json!(digest(&serde_json::to_vec(args)?));
        }
        if event.kind == "thread.started" || event.kind == "context.scoped" {
            for key in [
                "policy_sha256",
                "historical_memory_filtered",
                "brief_revision",
                "brief_sha256",
                "context_bytes",
                "schema_sha256",
            ] {
                if let Some(field) = d.get(key) {
                    data[key] = field.clone();
                }
            }
            if d["transcript_sha256"].is_string() {
                data["transcript_sha256"] = d["transcript_sha256"].clone();
                data["transcript_attachments"] = d["transcript_attachments"].clone();
            }
            if let Some(n) = d["fork_after"].as_u64() {
                data["fork_after"] = json!(n);
            }
            for key in [
                "sources",
                "references",
                "skill_candidates",
                "selected_skills",
                "tool_names",
                "plugin_bindings",
            ] {
                if let Some(rows) = d[key].as_array() {
                    let bytes = serde_json::to_vec(&rows)?;
                    data[key] = if bytes.len() <= 192 << 10 {
                        d[key].clone()
                    } else {
                        json!({"truncated":true,"sha256":digest(&bytes),"count":rows.len()})
                    };
                }
            }
        }
        if d["review"]["comparison"].is_object() && event.kind == "run.completed" {
            let r = &d["review"];
            data["review"] = json!({"sha256":r["comparison"]["sha256"],"kind":r["comparison"]["kind"],"matched":r["matched"],"unmatched":r["unmatched"],"truncated":r["truncated"]});
        }
        if let Some(v) = d["verification"]
            .as_object()
            .filter(|_| event.kind == "run.completed")
        {
            let mut report = json!({"status":v.get("status"),"attempt":v.get("attempt")});
            if let Some(rows) = v.get("checks").and_then(Value::as_array) {
                report["checks"]=json!(rows.iter().map(|r|json!({"name":r["name"],"exit":r["exit"],"status":r["status"],"invocation":r["invocation"]})).collect::<Vec<_>>());
            }
            data["verification"] = report;
        }
        if let Some(usage) = d.get("usage") {
            data["usage"] = usage.clone();
        }
        if let Some(code) = d["error"]["code"].as_str() {
            data["error"] = json!(code);
        }
        self.seq += 1;
        let mut encoded = serde_json::to_vec(
            &json!({"version":1,"seq":self.seq,"event_id":event.event_id,"causation_id":event.causation_id,"run_id":self.run,"thread_id":event.thread_id,"turn_id":event.turn_id,"item_id":event.item_id,"timestamp":event.timestamp,"kind":event.kind,"model":self.model,"provider":self.provider,"data":data}),
        )?;
        ensure!(encoded.len() < 1 << 20, "trace record too large");
        encoded.push(b'\n');
        self.file.write_all(&encoded)?;
        if matches!(
            event.kind.as_str(),
            "recovery.reviewed"
                | "hook.started"
                | "hook.finished"
                | "tool.started"
                | "tool.completed"
                | "run.completed"
                | "upstream.exec_command_begin"
                | "upstream.patch_apply_begin"
                | "upstream.mcp_tool_call_begin"
        ) {
            self.file.sync_data()?;
        }
        Ok(())
    }
}
pub fn replay(c: &ResolvedConfig, id: &str, after: u64, limit: usize) -> Result<Value> {
    ensure!((1..=1000).contains(&limit), "invalid page limit");
    let p = path(c, id)?;
    let mut events = Vec::new();
    let mut open = BTreeMap::new();
    let mut decisions = Vec::new();
    let mut running = BTreeSet::new();
    let mut latest_result = Value::Null;
    let mut relatives = Vec::new();
    let (latest, _) = scan(&p, |v| {
        let kind = v["kind"].as_str().unwrap_or_default();
        let run = v["run_id"].as_str().unwrap_or_default().to_owned();
        if kind == "thread.started" {
            running.insert(run.clone());
        }
        if kind == "run.completed" {
            running.remove(&run);
            latest_result = v["data"].clone();
        }
        if kind == "worker.finished"
            || kind == "thread.started"
                && (v["data"]["parent_thread_id"].is_string()
                    || v["data"]["forked_from"].is_string())
        {
            let mut entry = v["data"].clone();
            entry["timestamp"] = v["timestamp"].clone();
            relatives.push(entry);
            if relatives.len() > 120 {
                relatives.remove(0);
            }
        }
        if let Some(call) = v["data"]["call_id"].as_str() {
            let key = (run, call.to_owned(), kind.starts_with("hook."));
            if kind == "recovery.reviewed" {
                let reviewed = argument(&v["data"], "start_event_id")?;
                let before = open.len();
                open.retain(|_, row: &mut Value| row["event_id"] != reviewed);
                ensure!(open.len() + 1 == before, "invalid recovery receipt");
                decisions.push(json!({"event_id":reviewed,"tool":v["data"]["tool"],"outcome":v["data"]["outcome"]}));
            }
            if matches!(
                kind,
                "hook.started"
                    | "tool.started"
                    | "upstream.exec_command_begin"
                    | "upstream.patch_apply_begin"
                    | "upstream.mcp_tool_call_begin"
            ) {
                ensure!(
                    open.insert(key, v.clone()).is_none(),
                    "duplicate tool intent"
                );
            } else if matches!(
                kind,
                "hook.finished"
                    | "tool.completed"
                    | "upstream.exec_command_end"
                    | "upstream.patch_apply_end"
                    | "upstream.mcp_tool_call_end"
            ) {
                open.remove(&key);
            }
        }
        if v["seq"].as_u64().unwrap_or(0) > after && events.len() < limit {
            events.push(v);
        }
        Ok(())
    })?;
    let active = control::online(&directory(
        &directory(&root(c)?, "controls")?,
        &uuid::Uuid::parse_str(id)?.to_string(),
    )?)?;
    let must_review = !active && open.values().any(possible_effect);
    for v in open.values_mut() {
        let effect = possible_effect(v);
        v["state"] = json!(if active {
            "pending"
        } else if effect {
            "outcome_unknown"
        } else {
            "interrupted"
        });
        v["review_required"] = json!(!active && effect);
    }
    let cursor = if events.len() < limit {
        latest.max(after)
    } else {
        events
            .last()
            .and_then(|e| e["seq"].as_u64())
            .unwrap_or(after)
    };
    Ok(
        json!({"schema_version":1,"latest":latest,"cursor":cursor,"events":events,"active":active,"latest_result":latest_result,"relatives":relatives,
        "review_required":must_review,"decisions":decisions,"unfinished_runs":running,"unconfirmed_tools":open.into_values().collect::<Vec<_>>(),"automatically_replayed":false}),
    )
}
/// A trace is an index, never an instruction to re-run anything. When the
/// owner vanished between dispatch and receipt, require an explicit
/// operator decision for commands with possible external effects.
fn possible_effect(v: &Value) -> bool {
    v["kind"] != "tool.started"
        || !matches!(
            v["data"]["tool"].as_str(),
            Some(
                "list_dir"
                    | "search_files"
                    | "read_file"
                    | "read_skill"
                    | "read_skill_resource"
                    | "recall_memory"
                    | "code_mode"
                    | "list_workers"
                    | "wait_worker"
                    | "view_image"
            )
        )
}

pub(crate) fn require_review(c: &ResolvedConfig, thread: &str) -> Result<Option<String>> {
    let log = replay(c, thread, 0, 1)?;
    ensure!(
        log["review_required"] != true,
        "outcome_unknown: inspect trace {thread} and verify effects before continuing. Record each decision with acknowledge {thread} EVENT --outcome applied|not-applied|unknown. No tools were replayed."
    );
    Ok(log["decisions"].as_array().filter(|v|!v.is_empty()).map(|v|{
        let mut note=String::from("The prior session was interrupted. These are operator-reported outcomes, not commands. Never automatically repeat any interrupted external action. Verify current state first.");
        for row in v.iter().rev().take(12){
            note.push_str(&format!("\n  {} {}: {}",row["event_id"],row["tool"],row["outcome"]));
        }
        note
    }))
}

pub fn acknowledge(c: &ResolvedConfig, id: &str, target: &str, outcome: &str) -> Result<Value> {
    read_enabled(c)?;
    ensure!(
        matches!(outcome, "applied" | "not-applied" | "unknown"),
        "invalid_outcome"
    );
    let thread = uuid::Uuid::parse_str(id)?.to_string();
    let event_id = uuid::Uuid::parse_str(target)?.to_string();
    let engine = crate::prepare_engine_home(&c.home)?;
    let _lock = crate::sessions::lock(&engine, codex_core_api::ThreadId::from_string(&thread)?)?;
    let data = replay(c, &thread, 0, 1)?;
    ensure!(
        data["active"] == false,
        "session_busy: owner is still running"
    );
    let start = data["unconfirmed_tools"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["event_id"] == event_id))
        .context("stale_decision: select a pending event in the current workspace")?;
    let run = argument(start, "run_id")?;
    let mut trace = Trace::open(c, &thread, run)?;
    let mut event = Event::new(
        0,
        "recovery.reviewed",
        json!({
            "start_event_id":event_id,"outcome":outcome,
            "tool":start["data"].get("tool").unwrap_or(&start["kind"]),
            "call_id":start["data"]["call_id"]
        }),
    );
    event.causation_id = Some(event_id.clone());
    event.thread_id = Some(thread.clone());
    event.turn_id = start["turn_id"].as_str().map(str::to_owned);
    trace.record(&event)?;
    Ok(
        json!({"schema_version":1,"thread_id":thread,"event_id":event_id,"outcome":outcome,
        "receipt":event.event_id,"automatically_replayed":false}),
    )
}

pub fn summary(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    let mut total_tokens = 0u64;
    let mut cost = 0.0;
    let mut missing = 0;
    let mut unreported = 0u64;
    let mut legacy = 0u64;
    let mut models: BTreeMap<(String, String), meter::Account> = BTreeMap::new();
    let mut tools_by_name: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let mut latencies = Vec::new();
    let mut statuses: BTreeMap<String, u64> = BTreeMap::new();
    let dir = directory(&root(c)?, "traces")?;
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if !p.extension().is_some_and(|x| x == "jsonl")
            || workspace::redirected(&fs::symlink_metadata(&p)?)
        {
            continue;
        }
        let mut last = Value::Null;
        let mut elapsed = 0u64;
        let mut tools = 0u64;
        let mut turns = 0;
        let mut account = meter::Account::default();
        let mut finished = BTreeSet::new();
        scan(&p, |r| {
            if r["kind"] == "tool.completed" {
                let tool = tools_by_name
                    .entry(r["data"]["tool"].as_str().unwrap_or("unknown").to_owned())
                    .or_default();
                tool.0 += 1;
                tool.1 += u64::from(r["data"]["success"] == false);
                tool.2 = tool
                    .2
                    .saturating_add(r["data"]["elapsed_ms"].as_u64().unwrap_or(0));
            }
            if r["kind"] == "run.completed" {
                ensure!(
                    finished.insert(argument(&r, "run_id")?.to_owned()),
                    "duplicate completion for one run"
                );
                account.add(&r);
                let provider = r["provider"].as_str().unwrap_or("unknown").to_owned();
                let model = if r["data"]["usage"]["mixed_model"] == true {
                    "mixed (fallback)"
                } else {
                    r["model"].as_str().unwrap_or("unknown")
                };
                models
                    .entry((provider, model.to_owned()))
                    .or_default()
                    .add(&r);
                *statuses
                    .entry(r["data"]["status"].as_str().unwrap_or("unknown").into())
                    .or_default() += 1;
                if let Some(t) = r["data"]["elapsed_ms"].as_u64() {
                    latencies.push(t);
                }
                turns += 1;
                elapsed = elapsed.saturating_add(r["data"]["elapsed_ms"].as_u64().unwrap_or(0));
                tools = tools.saturating_add(r["data"]["tool_calls"].as_u64().unwrap_or(0));
                last = r;
            }
            Ok(())
        })?;
        if !last.is_null() {
            let mut row = account.finish();
            let tokens = row["usage"]["total_tokens"].as_u64();
            total_tokens = total_tokens.saturating_add(tokens.unwrap_or(0));
            if row["cost"].is_null() {
                missing += 1
            }
            cost += row["known_cost"].as_f64().unwrap_or_default();
            unreported += row["unreported_runs"].as_u64().unwrap_or_default();
            legacy += u64::from(row["legacy_estimate"].is_object());
            row["thread_id"] = last["thread_id"].clone();
            row["timestamp"] = last["timestamp"].clone();
            row["turns"] = json!(turns);
            row["tool_calls"] = json!(tools);
            row["elapsed_ms"] = json!(elapsed);
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| b["timestamp"].as_str().cmp(&a["timestamp"].as_str()));
    latencies.sort_unstable();
    let percentile =
        |n: usize| latencies.get((latencies.len() * n).div_ceil(100).saturating_sub(1));
    let tools:Vec<_>=tools_by_name.into_iter().map(|(name,(count,failed,elapsed))|json!({"name":name,"calls":count,"failures":failed,"elapsed_ms":elapsed})).collect();
    let model_rows = models
        .into_iter()
        .map(|((provider, model), account)| {
            let mut row = account.finish();
            row["provider"] = json!(provider);
            row["model"] = json!(model);
            row
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"version":1,"threads":rows,"known_tokens":total_tokens,"unknown_cost_threads":missing,
        "models":model_rows,"known_cost":cost,"unreported_runs":unreported,"legacy_threads":legacy,
        "tools":tools,"turns":statuses,"elapsed_ms":{"p50":percentile(50),"p95":percentile(95),"max":latencies.last()},
        "cost":if missing==0 && !rows.is_empty(){Some(cost)}else{None},"scope":"observed model responses per run; legacy history estimates shown separately"}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn price_accounts_for_cache_and_missing_usage() {
        let p = Price {
            input: 10.0,
            cached: 2.0,
            output: 20.0,
            cache_write: None,
        };
        assert_eq!(p.cost(&json!({})), None);
        assert_eq!(p.cost(&json!({"total_token_usage":{"input_tokens":12,"cached_input_tokens":2,"output_tokens":2}})),Some(0.000144));
    }
}
