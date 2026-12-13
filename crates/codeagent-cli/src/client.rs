//! View state shared between terminal and native desktop clients.
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use codeagent_engine::workbench::Workbench;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::{runtime::Handle, sync::mpsc};

#[derive(Default)]
struct Draft {
    prompt: String,
    attachments: Vec<Value>,
    edit_files: String,
    mode: String,
}

impl Draft {
    fn has_input(&self) -> bool {
        !self.prompt.is_empty()
            || !self.attachments.is_empty()
            || !self.edit_files.trim().is_empty()
    }
}

pub struct Client {
    pub app: Workbench,
    runtime: Handle,
    pub config: Value,
    local: Option<codeagent_config::LocalMode>,
    pub sessions: Vec<Value>,
    pub has_older: bool,
    pub before: u64,
    rev: String,
    pub thread: Option<String>,
    pub messages: Vec<(String, String)>,
    pub pending: Value,
    pub run: Value,
    pub prompt: String,
    pub answer: String,
    pub status: String,
    pub warning: String,
    pub partial: String,
    pub mode: String,
    pub search: String,
    pub attachments: Vec<Value>,
    pub terminal: Value,
    pub output: String,
    pub input: String,
    pub fork: bool,
    pub archived: bool,
    pub details: bool,
    pub budget: Value,
    pub edit_files: String,
    cursor: u64,
    draft: BTreeMap<String, Draft>,
    pub panel: String,
    pub panel_data: Value,
    pub panel_error: String,
    generation: u64,
    tx: mpsc::UnboundedSender<(u64, Result<Value>)>,
    rx: mpsc::UnboundedReceiver<(u64, Result<Value>)>,
}
pub fn val(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn compact(s: &str, len: usize) -> String {
    let mut chars = s.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut text = chars.by_ref().take(len).collect::<String>();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}
pub fn parse_budget(fields: &[&str]) -> Result<Value> {
    ensure!(
        fields.len() <= 3,
        "用法 /budget token上限 [工具次数] [美元上限]，以 - 略过一项"
    );
    let mut budget = json!({});
    for (field, key) in fields
        .iter()
        .zip(["max_tokens", "max_tool_calls", "max_cost_usd"])
    {
        let field = field.trim();
        if field == "-" || field.is_empty() {
            continue;
        }
        if key == "max_cost_usd" {
            let n = field.parse::<f64>().context("金额应为美元数字")?;
            ensure!(n.is_finite() && n > 0.0, "金额必须为正数");
            budget[key] = json!(n);
        } else {
            let n = field
                .parse::<i64>()
                .context("token 与工具次数需要填写整数")?;
            ensure!(n > 0, "限额必须为正整数");
            budget[key] = json!(n);
        }
    }
    Ok(budget)
}
pub fn limits(v: &Value) -> String {
    let mut items = vec![];
    if let Some(max) = v["max_tokens"].as_u64() {
        items.push(format!("{} tokens", max));
    }
    if let Some(max) = v["max_tool_calls"].as_u64() {
        items.push(format!("{} 次工具调用", max));
    }
    if let Some(max) = v["max_cost_usd"].as_f64() {
        items.push(format!("USD {max}"));
    }
    if items.is_empty() {
        "未设上限".into()
    } else {
        items.join("  ·  ")
    }
}
pub fn costs(v: &Value) -> String {
    v["cost"]
        .as_f64()
        .map(|n| format!("USD {n:.5}"))
        .unwrap_or_else(|| "费用未知".into())
}
pub fn mode_label(key: &str) -> &str {
    match key {
        "work" => "执行",
        "plan" => "计划",
        "review" => "审查",
        "investigate" => "调研",
        "compact" => "压缩",
        _ => key,
    }
}
fn phase(key: &str) -> &str {
    match key {
        "completed" => "已完成",
        "cancelled" => "已取消",
        "running" => "正在执行",
        "waiting" => "等待确认",
        "stopping" => "正在停止",
        "approval_required" => "等待审批",
        "budget_exceeded" => "达到预算",
        "failed" => "运行失败",
        _ => key,
    }
}

fn draft_key(run: &Value) -> String {
    run["id"]
        .as_str()
        .map(|id| format!("run:{id}"))
        .unwrap_or_default()
}
fn active(r: &Value) -> bool {
    matches!(val(&r["status"]), "waiting" | "running" | "stopping")
}
fn held(r: &Value) -> bool {
    r["queue_held"].is_string() && r["queue_length"].as_u64().unwrap_or(0) > 0
}
pub fn run_caption(r: &Value) -> String {
    let state = if held(r) {
        format!("已暂停 {} 条", r["queue_length"])
    } else {
        phase(val(&r["status"])).to_string()
    };
    format!("{state}  {}", compact(val(&r["prompt"]), 68))
}

// A running turn may already be partially persisted. Rebuild this turn
// once from its cursor, retaining older messages even with identical text.
fn timeline(page: &Value, run: &Value) -> Vec<(String, String)> {
    let mut rows = page["messages"].as_array().map_or(&[][..], Vec::as_slice);
    let running = active(run);
    if running
        && run["turn_id"].is_string()
        && let Some(at) = rows.iter().position(|m| m["turn_id"] == run["turn_id"])
    {
        rows = &rows[..at];
    }
    let mut messages = rows
        .iter()
        .map(|r| (val(&r["role"]).to_string(), val(&r["text"]).to_string()))
        .collect::<Vec<_>>();
    if running
        && run["mode"] != "compact"
        && !val(&run["prompt"]).is_empty()
        && !rows.last().is_some_and(|last| {
            last["turn_id"].is_null() && last["role"] == "user" && last["text"] == run["prompt"]
        })
    {
        messages.push(("user".into(), val(&run["prompt"]).to_owned()));
    }
    messages
}

impl Client {
    pub fn new(c: ResolvedConfig, runtime: Handle) -> Result<Self> {
        let local = c.local_mode.clone();
        let app = Workbench::new(c);
        let config = runtime.block_on(app.call("state", &json!({})))?;
        let (tx, rx) = mpsc::unbounded_channel();
        let mut client = Self {
            app,
            runtime,
            config,
            local,
            sessions: vec![],
            has_older: false,
            before: 0,
            rev: String::new(),
            thread: None,
            messages: vec![],
            pending: Value::Null,
            run: Value::Null,
            prompt: String::new(),
            answer: String::new(),
            status: String::new(),
            warning: String::new(),
            partial: String::new(),
            mode: "work".into(),
            search: String::new(),
            attachments: vec![],
            terminal: Value::Null,
            output: String::new(),
            input: String::new(),
            fork: false,
            archived: false,
            details: false,
            budget: json!({}),
            edit_files: String::new(),
            cursor: 0,
            draft: Default::default(),
            panel: String::new(),
            panel_data: Value::Null,
            panel_error: String::new(),
            generation: 0,
            tx,
            rx,
        };
        client.refresh()?;
        Ok(client)
    }
    pub fn api(&self, method: &str, p: Value) -> Result<Value> {
        self.runtime.block_on(self.app.call(method, &p))
    }
    pub fn record(&mut self, result: Result<()>) {
        if let Err(e) = result {
            self.warning = format!("{e:#}");
        }
    }
    pub fn refresh(&mut self) -> Result<()> {
        self.fetch_sessions(false)
    }
    pub fn more_sessions(&mut self) -> Result<()> {
        ensure!(self.has_older, "会话列表已全部载入");
        self.fetch_sessions(true)
    }
    fn fetch_sessions(&mut self, append: bool) -> Result<()> {
        let offset = if append { self.sessions.len() } else { 0 };
        let v = self.api(
            "session.list",
            json!({"query":self.search,"archived":self.archived,"limit":101,"offset":offset}),
        )?;
        let rows = v.as_array().context("expected sessions")?;
        self.has_older = rows.len() > 100;
        if !append {
            self.sessions.clear();
        }
        for row in rows.iter().take(100) {
            if !self.sessions.iter().any(|m| m["id"] == row["id"]) {
                self.sessions.push(row.clone());
            }
        }
        Ok(())
    }
    pub fn earlier(&mut self) -> Result<usize> {
        ensure!(!self.live(), "等当前任务结束后再加载之前的消息");
        ensure!(self.before > 0, "已显示最早的消息");
        let id = self.thread.as_ref().context("请先打开会话")?.clone();
        if self.rev.is_empty() {
            self.switch(Some(id))?;
            return Ok(0);
        }
        let page = self.api(
            "session.history",
            json!({"id":id,"timeline":true,"limit":64,"before":self.before,"revision":self.rev}),
        )?;
        let rows = page["messages"]
            .as_array()
            .context("missing session page")?;
        let n = rows.len();
        self.messages.splice(
            0..0,
            rows.iter()
                .map(|r| (val(&r["role"]).into(), val(&r["text"]).into())),
        );
        self.before = page["before"].as_u64().unwrap_or(0);
        Ok(n)
    }
    pub fn earlier_label(&self) -> String {
        if self.rev.is_empty() {
            "重新载入会话记录".into()
        } else {
            format!("加载更早的消息 · 还有 {} 条", self.before)
        }
    }
    pub fn load(&mut self, panel: &str, p: Value) {
        self.generation += 1;
        self.panel = panel.to_string();
        self.panel_data = Value::Null;
        self.panel_error.clear();
        let method = match panel {
            "files" => "files",
            "preview" => "preview",
            "diff" => "diff",
            "memory" => "memory.list",
            "jobs" => "job.list",
            "policy" => "audit.policy",
            "process" => "process.list",
            "checks" => "check.list",
            "brief" => "session.brief",
            "context" => "session.context",
            "skills" => "skills",
            "stats" => "stats",
            "changes" => "checkpoints",
            "trace" => "trace",
            "rules" => "rules",
            "job" => "job.status",
            "settings" => "state",
            "git" => "git.log",
            "grep" => "grep",
            "runs" => "run.list",
            _ => return,
        };
        let (tx, generation, app) = (self.tx.clone(), self.generation, self.app.clone());
        self.runtime.spawn(async move {
            let r = app.call(method, &p).await;
            let _ = tx.send((generation, r));
        });
    }

    pub fn switch(&mut self, id: Option<String>) -> Result<()> {
        self.restore(id, None)
    }

    /// Load the live state again instead of trusting the snapshot displayed by the panel.
    pub fn open_run(&mut self, run_id: &str) -> Result<()> {
        let latest = self.api("run.events", json!({"id":run_id,"after":u64::MAX}))?;
        let thread = latest["thread_id"].as_str().map(String::from);
        self.restore(thread, Some(latest))?;
        self.panel.clear();
        Ok(())
    }

    fn restore(&mut self, id: Option<String>, selected: Option<Value>) -> Result<()> {
        let mut run = selected.unwrap_or(Value::Null);
        if let Some(thread) = &id
            && run.is_null()
        {
            let all = self.api("run.list", json!({}))?;
            let candidates = || {
                all.as_array()
                    .into_iter()
                    .flatten()
                    .filter(|row| row["thread_id"] == *thread)
            };
            if let Some(row) = candidates()
                .find(|r| active(r))
                .or_else(|| candidates().find(|r| held(r)))
            {
                run = self.api("run.events", json!({"id":row["id"],"after":u64::MAX}))?;
            }
        }
        let page = match &id {
            Some(id) => self.api(
                "session.history",
                json!({"id":id,"timeline":true,"limit":64,"include_turns":true}),
            )?,
            None => Value::Null,
        };
        if matches!(self.panel.as_str(), "trace" | "brief" | "context") {
            self.generation += 1;
            self.panel.clear();
            self.details = false;
        }
        self.before = page["before"].as_u64().unwrap_or(0);
        self.rev = val(&page["revision"]).into();
        // A new turn can be selected before the engine assigns its thread ID.
        // Do not mix that temporary draft with the blank "new conversation" tab.
        let prev = self.thread.take().unwrap_or_else(|| draft_key(&self.run));
        let draft = Draft {
            prompt: std::mem::take(&mut self.prompt),
            attachments: std::mem::take(&mut self.attachments),
            edit_files: std::mem::take(&mut self.edit_files),
            mode: std::mem::replace(&mut self.mode, "work".into()),
        };
        if draft.has_input() || draft.mode != "work" {
            self.draft.insert(prev, draft);
        }
        self.thread = id;
        let key = self.thread.clone().unwrap_or_else(|| draft_key(&run));
        if let Some(draft) = self.draft.remove(&key).or_else(|| {
            run["id"]
                .is_string()
                .then(|| self.draft.remove(&draft_key(&run)))
                .flatten()
        }) {
            self.prompt = draft.prompt;
            self.attachments = draft.attachments;
            self.edit_files = draft.edit_files;
            self.mode = draft.mode;
        }
        self.messages = timeline(&page, &run);
        self.partial.clear();
        self.cursor = 0;
        self.pending = Value::Null;
        self.answer.clear();
        self.status.clear();
        self.warning.clear();
        self.fork = false;
        self.run = Value::Null;
        if active(&run) {
            self.rev.clear();
            self.mode = run["mode"]
                .as_str()
                .filter(|m| matches!(*m, "plan" | "review" | "work" | "investigate"))
                .unwrap_or("work")
                .into();
            self.run = run;
        } else {
            if held(&run) {
                self.run = run;
                self.status = "排队内容已暂停，请取回需要的文字。".into();
                self.messages.push(("notice".into(), self.status.clone()));
            }
            if let Some(id) = &self.thread
                && self
                    .api("trace", json!({"id":id}))
                    .is_ok_and(|v| v["review_required"] == true)
            {
                self.warning = "上次执行中断，请先在运行记录中核对结果。".into();
                self.load("trace", json!({"id":id}));
            }
        }
        Ok(())
    }
    pub fn unsent(&self) -> bool {
        !self.prompt.is_empty()
            || !self.attachments.is_empty()
            || !self.edit_files.trim().is_empty()
            || self.draft.values().any(Draft::has_input)
    }
    pub fn live(&self) -> bool {
        active(&self.run)
    }
    pub fn enqueue(&mut self, text: &str) -> Result<()> {
        ensure!(!self.local_stopped(), "本机模型进程已退出，请重新启动");
        ensure!(
            self.live() && self.run["can_queue"] == true,
            "当前轮次不支持排队"
        );
        ensure!(self.attachments.is_empty(), "排队仅支持文字，请先移除附件");
        let info = self.api(
            "run.queue",
            json!({"id":self.run["id"],"turn_id":self.run["turn_id"],
            "request_id":uuid::Uuid::new_v4().to_string(),"prompt":text}),
        )?;
        self.messages.push((
            "notice".into(),
            format!("排队第 {} 位 · {}", info["position"], compact(text, 120)),
        ));
        Ok(())
    }
    pub fn queue_items(&self) -> &[Value] {
        self.run["queue"].as_array().map_or(&[], Vec::as_slice)
    }
    pub fn withdraw(&mut self, index: usize) -> Result<String> {
        let item = self
            .queue_items()
            .get(index)
            .context("队列已更改，请刷新")?;
        let result = self.api(
            "run.dequeue",
            json!({"id":self.run["id"],"request_id":item["id"]}),
        )?;
        let id = &result["removed"]["id"];
        if let Some(list) = self.run["queue"].as_array_mut() {
            list.retain(|item| item["id"] != *id);
        }
        let text = val(&result["removed"]["prompt"]).to_owned();
        self.messages
            .push(("notice".into(), format!("已移出队列 · {text}")));
        Ok(text)
    }
    pub fn edit_scope(&self) -> Vec<String> {
        self.edit_files
            .lines()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect()
    }
    pub fn show_edit_scope(&self) -> String {
        let (caption, paths) = if self.live() {
            (
                "本轮仅改",
                self.run["only_edit"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect::<Vec<_>>(),
            )
        } else {
            ("下次执行仅改", self.edit_scope())
        };
        if paths.is_empty() {
            return String::new();
        }
        format!("{caption} · {}", paths.join("、"))
    }
    pub fn submit(&mut self, compact: bool) -> Result<()> {
        ensure!(!self.local_stopped(), "本机模型进程已退出，请重新启动");
        let text = if compact {
            String::new()
        } else {
            self.prompt.trim().to_string()
        };
        ensure!(compact || !text.is_empty(), "请先输入任务");
        if self.live() {
            ensure!(
                !compact
                    && self.pending.is_null()
                    && self.attachments.is_empty()
                    && self.run["can_steer"] == true,
                "当前任务仍在进行中"
            );
            self.api(
                "run.steer",
                json!({"id":self.run["id"],"turn_id":self.run["turn_id"],"prompt":text}),
            )?;
            self.prompt.clear();
            self.messages
                .push(("tool".into(), format!("已发送本轮补充 · {text}")));
            return Ok(());
        }
        ensure!(
            !held(&self.run) || self.queue_items().is_empty(),
            "请先取回暂停的排队内容"
        );
        let mut params = self.budget.clone();
        params["mode"] = if compact {
            json!("compact")
        } else {
            json!(self.mode)
        };
        params["session"] = json!(self.thread);
        params["prompt"] = json!(text);
        params["fork"] = json!(!compact && self.fork);
        if !compact {
            params["skills"] = json!(
                self.attachments
                    .iter()
                    .filter_map(|r| r["name"].as_str())
                    .collect::<Vec<_>>()
            );
            params["images"] = json!(
                self.attachments
                    .iter()
                    .filter(|r| r["kind"] == "image")
                    .map(|r| &r["path"])
                    .collect::<Vec<_>>()
            );
            params["image_sha256"] = json!(
                self.attachments
                    .iter()
                    .filter(|r| r["kind"] == "image")
                    .map(|r| &r["sha256"])
                    .collect::<Vec<_>>()
            );
            params["references"] = json!(
                self.attachments
                    .iter()
                    .filter(|r| r["kind"] == "text")
                    .map(|r| json!({"path":r["path"],"sha256":r["sha256"]}))
                    .collect::<Vec<_>>()
            );
        }
        let scoped = !compact && self.mode == "work" && !self.edit_files.trim().is_empty();
        if scoped {
            params["only_edit"] = json!(self.edit_scope());
        }
        self.run = self.api("run.start", params)?;
        if scoped {
            self.edit_files.clear()
        }
        self.rev.clear();
        self.status = "正在启动".into();
        self.warning.clear();
        self.partial.clear();
        self.cursor = 0;
        if !compact {
            self.messages.push(("user".into(), text));
            self.prompt.clear();
            self.attachments.clear();
            self.fork = false;
        }
        Ok(())
    }
    pub fn respond(&mut self, answer: &str) -> Result<()> {
        self.api(
            "run.answer",
            json!({"id":self.run["id"],"request_id":self.pending["id"],"answer":answer}),
        )?;
        self.answer.clear();
        self.pending = Value::Null;
        Ok(())
    }
    pub fn cancel(&mut self) -> Result<()> {
        self.api("run.cancel", json!({"id":self.run["id"]}))?;
        self.status = "正在停止".into();
        Ok(())
    }
    pub fn local_stopped(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(codeagent_config::LocalMode::closed)
    }
    pub fn poll(&mut self) -> Result<()> {
        if self.local_stopped() && self.config["local_model"]["stopped"] != true {
            self.config["local_model"]["stopped"] = json!(true);
            self.config["issues"] = json!(["local_model_exited"]);
            self.warning = "本机模型进程已退出，请保留草稿并重新启动 CodeAgent。".into();
        }
        while let Ok((id, response)) = self.rx.try_recv() {
            if self.generation == id {
                match response {
                    Ok(v) => self.panel_data = v,
                    Err(e) => self.panel_error = format!("{e:#}"),
                }
            }
        }
        if self.terminal.is_object() && self.terminal["finished"] != true {
            let page = self.api(
                "terminal.events",
                json!({"id":self.terminal["id"],"after":self.terminal["cursor"]}),
            )?;
            self.output.push_str(val(&page["output"]));
            if self.output.len() > 262144 {
                let from = self.output.ceil_char_boundary(self.output.len() - 196608);
                self.output.drain(..from);
            }
            self.terminal = page;
        }
        if !self.live() {
            return Ok(());
        }
        let mut page = self.api(
            "run.events",
            json!({"id":self.run["id"],"after":self.cursor}),
        )?;
        if let Some(thread) = page["thread_id"].as_str() {
            self.thread = Some(thread.to_string());
        }
        if page["gap"] == true {
            self.messages.push((
                "notice".into(),
                "部分实时事件已过期，请在运行记录核对结果。".into(),
            ));
        }
        if self.pending["id"] != page["pending"]["id"] {
            self.answer.clear();
        }
        self.pending = page["pending"].take();
        self.cursor = page["cursor"].as_u64().unwrap_or(0);
        let events = page["events"].take();
        self.status = phase(val(&page["status"])).into();
        for e in events.as_array().into_iter().flatten() {
            let d = &e["data"];
            match val(&e["kind"]) {
                "upstream.agent_message_content_delta" | "upstream.agent_message_delta" => {
                    self.partial.push_str(val(&d["delta"]))
                }
                "upstream.agent_message" => self.partial = val(&d["message"]).to_string(),
                "upstream.context_compacted" => self
                    .messages
                    .push(("notice".into(), "已压缩对话上下文".into())),
                "tool.rejected" => self.messages.push((
                    "notice".into(),
                    if d["code"] == "edit_scope_denied" {
                        "已拦截范围外的编辑".into()
                    } else {
                        format!("已拒绝工具请求 · {}", val(&d["code"]))
                    },
                )),
                "tool.started"
                | "upstream.exec_command_begin"
                | "upstream.mcp_tool_call_begin"
                | "upstream.patch_apply_begin" => {
                    if !self.partial.is_empty() {
                        self.messages
                            .push(("assistant".into(), std::mem::take(&mut self.partial)));
                    }
                    let tool = d["tool"].as_str().unwrap_or_else(|| val(&e["kind"]));
                    let args = d.get("arguments").or_else(|| d.get("command")).unwrap_or(d);
                    self.messages.push((
                        "tool".into(),
                        format!("{tool} · {}", compact(&args.to_string(), 350)),
                    ));
                }
                "tool.completed"
                | "upstream.exec_command_end"
                | "upstream.patch_apply_end"
                | "upstream.mcp_tool_call_end" => {
                    let details = d
                        .get("output")
                        .or_else(|| d.get("aggregated_output"))
                        .unwrap_or(d);
                    self.messages
                        .push(("output".into(), compact(&details.to_string(), 8192)));
                }
                "control.received" => self.messages.push((
                    "tool".into(),
                    format!(
                        "{} · {}",
                        val(&d["action"]),
                        if d["accepted"] == true {
                            "已接收"
                        } else {
                            "未接收"
                        }
                    ),
                )),
                _ => {}
            }
        }
        if self.cursor < page["latest"].as_u64().unwrap_or(0) {
            page["status"] = json!("running");
            page["can_steer"] = json!(false);
            page["can_queue"] = json!(false);
        }
        self.run = page;
        if !self.live() {
            let r = &self.run["result"];
            let final_text = r["message"].as_str().unwrap_or(&self.partial);
            if !final_text.is_empty() && self.run["mode"] != "compact" {
                self.messages.push(("assistant".into(), final_text.into()));
            }
            self.partial.clear();
            if let Some(e) = r["error"]["message"].as_str() {
                self.warning = e.to_owned();
            }
            let cost = costs(if r["team"].is_object() { &r["team"] } else { r });
            let amount = if r["team"].is_object() {
                &r["team"]["tokens"]
            } else {
                &r["usage"]["turn_token_usage"]["total_tokens"]
            };
            let tokens = amount
                .as_u64()
                .map(|n| format!("{n} tokens"))
                .unwrap_or_else(|| "用量未知".into());
            self.status = format!(
                "{} · {} · {:.1} 秒 · {}",
                self.status,
                tokens,
                r["elapsed_ms"].as_f64().unwrap_or_default() / 1000.,
                cost
            );
            if self.run["queue_held"].is_string() && !self.queue_items().is_empty() {
                self.messages.push((
                    "notice".into(),
                    "排队的输入已暂停，请取回需要的文字。".into(),
                ));
            }
            if let Some(next) = self.run["next_run"].as_str() {
                let mut task = self.api("run.events", json!({"id":next,"after":u64::MAX}))?;
                self.messages
                    .push(("user".into(), val(&task["prompt"]).to_string()));
                task["status"] = json!("running");
                task["can_steer"] = json!(false);
                task["can_queue"] = json!(false);
                self.run = task;
                self.status = "开始下一条排队任务".into();
                self.cursor = 0;
            }
            self.refresh()?;
        }
        Ok(())
    }
    pub fn start_terminal(&mut self) -> Result<()> {
        self.terminal = self.api("terminal.start", json!({}))?;
        self.output.clear();
        Ok(())
    }
    pub fn send_terminal(&mut self) -> Result<()> {
        self.api(
            "terminal.input",
            json!({"id":self.terminal["id"],"text":format!("{}\r",self.input)}),
        )?;
        self.input.clear();
        Ok(())
    }
}

pub fn context_lines(v: &Value) -> Vec<String> {
    let n = |key: &str| {
        v[key]
            .as_u64()
            .map(|x| x.to_string())
            .unwrap_or_else(|| "未知".into())
    };
    let mut notes = vec![
        format!(
            "最近上报 {} / {} tokens",
            n("last_context_tokens"),
            n("last_effective_window")
        ),
        format!(
            "历史消息 {} 条用户输入 · {} 次工具结果",
            n("user_messages"),
            n("tool_outputs")
        ),
        format!(
            "已压缩 {} 次 · 之后新增 {} 条输入",
            n("compactions"),
            n("since_checkpoint")
        ),
        format!(
            "原始会话 {} 字节 · {} 次请求缩短旧内容",
            n("history_bytes"),
            n("projections")
        ),
    ];
    if let Some(latest) = v["checkpoints"].as_array().and_then(|rows| rows.first()) {
        notes.push(format!(
            "最近摘要 {} 字节 · {} 个保留项",
            latest["summary_bytes"], latest["retained_items"]
        ));
        for (i, value) in v["pins"].as_array().into_iter().flatten().enumerate() {
            let f = &latest["anchors"][i];
            let label = if f["in_summary"] == true {
                "摘要中存在"
            } else if f["in_retained_text"] == true {
                "仅见于保留原文"
            } else {
                "未找到字面值"
            };
            notes.push(format!("{} · {label}", val(value)));
        }
        notes.push("关键字匹配无法判断语义或执行结果。".into());
    }
    notes
}

#[cfg(test)]
mod timeline_tests {
    use super::*;
    #[test]
    fn restore_one_live_turn() {
        let page = json!({"messages":[
          {"role":"user","turn_id":"old","text":"same"},
          {"role":"assistant","turn_id":"old","text":"done"},
          {"role":"user","turn_id":"new","text":"same"},
          {"role":"assistant","turn_id":"new","text":"partial"}]});
        let run = json!({"prompt":"same","turn_id":"new","status":"running"});
        let history = timeline(&page, &run);
        assert_eq!(history.len(), 3);
        assert_eq!(history[1].1, "done");
        assert_eq!(history[2].0, "user");
        assert_eq!(timeline(&page, &Value::Null).len(), 4);
        let page = json!({"messages":[{"role":"user","text":"same"}]});
        assert_eq!(timeline(&page, &run).len(), 1);
        assert_eq!(timeline(&Value::Null, &run).len(), 1);
    }
    #[test]
    fn paused_run_stays_visible_only_while_pending() {
        let mut task =
            json!({"status":"cancelled","queue_length":1,"queue_held":"cancelled","prompt":"old"});
        assert!(held(&task));
        assert!(run_caption(&task).contains("已暂停 1 条"));
        task["queue_length"] = json!(0);
        assert!(!held(&task));
    }
}
