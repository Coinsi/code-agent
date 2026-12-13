//! MCP stdio multiplexing. One writer owns stdout. Client request ids never
//! substitute for the one-shot id of a pending engine question.
use super::{argument, dispatch, tool};
use crate::workbench::Workbench;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const MODERN: &str = "2026-07-28";
const LIMIT: usize = 1 << 20;

#[derive(Default)]
struct Connection {
    initialized: bool,
    form: bool,
    edits: bool,
    calls: BTreeMap<String, Call>,
}
struct Call {
    id: Value,
    run: String,
    modern: bool,
    cursor: u64,
    progress: Option<Value>,
    last: u64,
    pending: Option<Prompt>,
}
struct Prompt {
    outbound: String,
    request: String,
    approval: bool,
}
fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn success(id: &Value, mut data: Value, modern: bool) -> Value {
    if modern {
        data["resultType"] = json!("complete");
    }
    json!({"jsonrpc":"2.0","id":id,"result":data})
}
fn valid_id(id: &Value) -> bool {
    id.is_i64() || id.is_u64() || id.as_str().is_some_and(|s| s.len() <= 256)
}
fn form_prompt(p: &Value) -> Option<(Prompt, Value)> {
    let request = p["id"].as_str()?.to_string();
    let approval = match p["kind"].as_str()? {
        "approval" => true,
        "question" => false,
        _ => return None,
    };
    let data = &p["data"];
    let (message, schema) = if approval {
        let display=serde_json::to_string_pretty(&json!({"workspace":data["workspace"],"tool":data["tool"],
            "arguments":data["arguments"],"proposal":data["proposed"],"scope":data["scope_sha256"]})).ok()?;
        if display.len() > 65536 {
            return None;
        }
        (
            format!(
                "CodeAgent requests permission for this action only. Review the untrusted proposal:\n{display}"
            ),
            json!({"type":"object","properties":{"approve":{"type":"boolean","title":"Approve this action","default":false}},"required":["approve"]}),
        )
    } else {
        if data["is_secret"] == true {
            return None;
        }
        let question = data["question"].as_str()?;
        if question.len() > 4096 {
            return None;
        }
        let mut answer = json!({"type":"string","minLength":1,"maxLength":8192});
        if let Some(opts) = data["options"].as_array() {
            let labels: Vec<_> = opts.iter().filter_map(|v| v["label"].as_str()).collect();
            if !labels.is_empty() {
                answer["enum"] = json!(labels);
            }
        }
        (
            format!("CodeAgent asks (never provide secrets): {question}"),
            json!({"type":"object","properties":{"answer":answer},"required":["answer"]}),
        )
    };
    let outbound = format!("question-{}", uuid::Uuid::new_v4());
    let query = json!({"jsonrpc":"2.0","id":outbound,"method":"elicitation/create",
        "params":{"mode":"form","message":message,"requestedSchema":schema}});
    Some((
        Prompt {
            outbound,
            request,
            approval,
        },
        query,
    ))
}

impl Connection {
    async fn cancel(&mut self, app: &Workbench, id: &Value) {
        if let Some(call) = self.calls.remove(&id.to_string()) {
            let _ = app.call("run.cancel", &json!({"id":call.run})).await;
        }
    }
    async fn answer(&mut self, app: &Workbench, reply: &Value) {
        let Some(id) = reply["id"].as_str() else {
            return;
        };
        let Some(call) = self
            .calls
            .values_mut()
            .find(|c| c.pending.as_ref().is_some_and(|p| p.outbound == id))
        else {
            return;
        };
        let Some(p) = call.pending.take() else { return };
        let accept = reply.get("error").is_none() && reply["result"]["action"] == "accept";
        let content = &reply["result"]["content"];
        let answer = if p.approval {
            Some(if accept && content["approve"] == true {
                "yes"
            } else {
                "no"
            })
        } else {
            content["answer"]
                .as_str()
                .filter(|s| accept && !s.is_empty() && s.len() <= 8192)
        };
        if let Some(answer) = answer {
            let _ = app
                .call(
                    "run.answer",
                    &json!({"id":call.run,"request_id":p.request,"answer":answer}),
                )
                .await;
        } else {
            let _ = app.call("run.cancel", &json!({"id":call.run})).await;
        }
    }
    fn start(&mut self, app: &Workbench, id: &Value, p: &Value, modern: bool) -> Result<()> {
        ensure!(self.calls.len() < 6, "busy: six active requests");
        let edit = p["name"] == "code_edit";
        ensure!(
            !edit || (self.edits && self.form && !modern),
            "policy_denied: editing requires explicit server opt-in and form support"
        );
        let args = &p["arguments"];
        let prompt = argument(args, "prompt")?;
        ensure!(
            prompt.len() <= 32768 && args.as_object().is_some_and(|args| args.len() == 1),
            "expected a single prompt, max 32 KiB"
        );
        let progress = p["_meta"].get("progressToken").cloned();
        ensure!(
            progress.as_ref().is_none_or(valid_id),
            "invalid progress token"
        );
        let config = app.config()?;
        ensure!(
            !config
                .config
                .policy
                .tool_denied(if edit { "code_edit" } else { "code_plan" }),
            "policy_denied"
        );
        let result = app.runs.service(
            config,
            &json!({"mode":if edit{"work"}else{"plan"},"prompt":prompt,"timeout_secs":120,
            "max_tool_calls":if edit{Some(32)}else{None}}),
            edit,
        )?;
        let run = argument(&result, "id")?.to_owned();
        self.calls.insert(
            id.to_string(),
            Call {
                id: id.clone(),
                run,
                modern,
                cursor: 0,
                progress,
                last: 0,
                pending: None,
            },
        );
        Ok(())
    }
    async fn receive(&mut self, app: &Workbench, message: Value) -> Option<Value> {
        let id = &message["id"];
        let method = message["method"].as_str().unwrap_or("");
        let p = &message["params"];
        if message["jsonrpc"] != "2.0" {
            return Some(error(&Value::Null, -32600, "invalid request"));
        }
        if method.is_empty()
            && valid_id(id)
            && (message.get("result").is_some() || message.get("error").is_some())
        {
            self.answer(app, &message).await;
            return None;
        }
        if message.get("id").is_none() && !method.is_empty() {
            if method == "notifications/cancelled" {
                self.cancel(app, &p["requestId"]).await;
            }
            return None;
        }
        if !valid_id(id) || method.is_empty() {
            return Some(error(&Value::Null, -32600, "invalid request"));
        }
        if self.calls.contains_key(&id.to_string()) {
            return Some(error(&Value::Null, -32600, "request id still in use"));
        }
        let version = p["_meta"].get("io.modelcontextprotocol/protocolVersion");
        let modern = version.is_some_and(|v| v == MODERN);
        if version.is_some() && !modern {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32022,"message":"Unsupported protocol version",
                "data":{"supported":[MODERN,super::VERSION],"requested":version}}}),
            );
        }
        if !matches!(
            method,
            "initialize"
                | "server/discover"
                | "ping"
                | "tools/list"
                | "tools/call"
                | "resources/list"
                | "resources/read"
                | "resources/templates/list"
                | "prompts/list"
                | "prompts/get"
        ) {
            return Some(error(id, -32601, "method not found"));
        }
        if !modern && !self.initialized && method != "initialize" {
            return Some(error(id, -32002, "initialize first"));
        }
        if method == "initialize" {
            if self.initialized || modern {
                return Some(error(id, -32600, "unexpected initialize"));
            }
            self.initialized = true;
            self.form = p["capabilities"]["elicitation"]
                .as_object()
                .is_some_and(|cap| cap.is_empty() || cap.get("form").is_some_and(Value::is_object));
        }
        if method == "tools/call" && matches!(p["name"].as_str(), Some("code_plan" | "code_edit")) {
            return self
                .start(app, id, p, modern)
                .err()
                .map(|e| error(id, -32000, &e.to_string()));
        }
        let cfg = match app.config() {
            Ok(c) => c,
            Err(_) => return Some(error(id, -32000, "invalid configuration")),
        };
        if method == "tools/call"
            && cfg
                .config
                .policy
                .tool_denied(p["name"].as_str().unwrap_or_default())
        {
            return Some(error(id, -32000, "policy_denied"));
        }
        match dispatch(&cfg, method, p).await {
            Ok(mut result) => {
                if method == "tools/list"
                    && let Some(items) = result["tools"].as_array_mut()
                {
                    if self.edits
                        && self.form
                        && !modern
                        && cfg.config.features.patch
                        && cfg.config.features.read
                        && cfg.config.tools.execution
                            == codeagent_config::ToolExecution::WorkspaceWrite
                        && !cfg.config.sandbox.required
                        && cfg.config.sandbox.docker_image.is_none()
                    {
                        items.push(tool("code_edit","Propose versioned file edits with mandatory, individual approval. No shell or MCP.",json!({"prompt":{"type":"string","maxLength":32768}}),&["prompt"]));
                    }
                    items.retain(|item| {
                        !cfg.config
                            .policy
                            .tool_denied(item["name"].as_str().unwrap_or_default())
                    });
                }
                Some(success(id, result, modern))
            }
            Err(e) => Some(error(id, -32000, &e.to_string())),
        }
    }

    async fn tick(&mut self, app: &Workbench) -> Vec<Value> {
        let mut replies = Vec::new();
        let mut done = Vec::new();
        for (key, c) in &mut self.calls {
            let Ok(page) = app
                .call("run.events", &json!({"id":c.run,"after":c.cursor}))
                .await
            else {
                done.push(key.clone());
                replies.push(error(&c.id, -32000, "run expired"));
                continue;
            };
            c.cursor = page["cursor"].as_u64().unwrap_or(c.cursor);
            if let Some(token) = &c.progress
                && c.cursor > c.last
            {
                c.last = c.cursor;
                replies.push(
                    json!({"jsonrpc":"2.0","method":"notifications/progress","params":{
                    "progressToken":token,"progress":c.cursor,"message":page["status"]}}),
                );
            }
            if !page["result"].is_null() {
                let mut result = page["result"].clone();
                if let Some(map) = result.as_object_mut() {
                    map.remove("history_root");
                }
                let failed = result["status"] != "completed";
                replies.push(success(
                    &c.id,
                    json!({"content":[{"type":"text","text":result.to_string()}],"isError":failed}),
                    c.modern,
                ));
                done.push(key.clone());
            } else if !page["pending"].is_null() && c.pending.is_none() {
                if self.form
                    && !c.modern
                    && let Some((request, msg)) = form_prompt(&page["pending"])
                {
                    c.pending = Some(request);
                    replies.push(msg);
                } else {
                    let _ = app.call("run.cancel", &json!({"id":c.run})).await;
                    done.push(key.clone());
                    replies.push(error(
                        &c.id,
                        -32000,
                        "approval_required: client cannot present this request",
                    ));
                }
            }
        }
        for key in done {
            self.calls.remove(&key);
        }
        replies
    }
}
pub(super) async fn serve(app: &Workbench, edits: bool) -> Result<()> {
    let mut state = Connection {
        edits,
        ..Default::default()
    };
    let mut input = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    let mut interval = tokio::time::interval(Duration::from_millis(65));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut line = Vec::new();
    loop {
        let mut bounded = (&mut input).take((LIMIT + 1 - line.len()) as u64);
        let replies: Vec<Value> = tokio::select! {
            _=interval.tick(),if !state.calls.is_empty()=>state.tick(app).await,
            bytes=bounded.read_until(b'\n',&mut line)=>{
                if bytes?==0&&line.is_empty(){break}
                ensure!(line.len()<=LIMIT,"MCP message too large");
                let data=serde_json::from_slice(&line);
                line.clear();
                match data {
                    Err(_)=>vec![error(&Value::Null,-32700,"parse error")],
                    Ok(v)=>state.receive(app,v).await.into_iter().collect(),
                }
            }
        };
        for reply in replies {
            let mut data = serde_json::to_vec(&reply)?;
            data.push(b'\n');
            stdout.write_all(&data).await.context("MCP output closed")?;
            stdout.flush().await?;
        }
    }
    Ok(())
}
