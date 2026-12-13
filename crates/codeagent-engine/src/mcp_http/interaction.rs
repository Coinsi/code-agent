//! Interactive client requests exist only in a foreground workbench operation.
//! No MCP server can invoke the model or obtain a form response unattended.
use super::{MAX, STABLE, inspect_controlled};
use crate::{local_state::argument, permissions, schema};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ProviderProtocol, ResolvedConfig};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct Pending {
    id: String,
    kind: String,
    data: Value,
    reply: oneshot::Sender<Value>,
}
#[derive(Default)]
struct State {
    progress: Vec<Value>,
    pending: Option<Pending>,
    result: Option<Value>,
    error: Option<String>,
}
#[derive(Default)]
struct Operation {
    state: Mutex<State>,
    stop: CancellationToken,
}
impl Operation {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn done(&self) -> bool {
        let v = self.lock();
        v.result.is_some() || v.error.is_some()
    }
}
#[derive(Default, Clone)]
pub(super) struct Channel(Option<Arc<Operation>>);
impl Channel {
    pub fn interactive(&self) -> bool {
        self.0.is_some()
    }
    pub fn progress(&self, p: &Value) {
        if let Some(op) = &self.0 {
            let mut state = op.lock();
            state.progress.push(json!({"progress":p["progress"],"total":p["total"].as_f64(),"message":p["message"].as_str().unwrap_or("").chars().take(1024).collect::<String>()}));
        }
    }
    async fn ask(&self, kind: &str, data: Value) -> Result<Value> {
        let op = self.0.as_ref().context("no interactive channel")?;
        ensure!(
            serde_json::to_vec(&data)?.len() <= 96 << 10,
            "request too large"
        );
        let (reply, answer) = oneshot::channel();
        {
            let mut v = op.lock();
            ensure!(v.pending.is_none(), "already waiting");
            v.pending = Some(Pending {
                id: Uuid::new_v4().to_string(),
                kind: kind.into(),
                data,
                reply,
            });
        }
        let response = answer.await?;
        ensure!(!op.stop.is_cancelled(), "cancelled");
        Ok(response)
    }
    pub async fn reply(&self, c: &ResolvedConfig, name: &str, v: &Value) -> Value {
        match self.handle(c, name, v).await {
            Ok(data) => json!({"result":data}),
            Err(e) if e.to_string() == "unsupported" => {
                json!({"error":{"code":-32601,"message":"Client capability unavailable"}})
            }
            Err(_) => json!({"error":{"code":-32602,"message":"Request refused or invalid"}}),
        }
    }
    async fn handle(&self, c: &ResolvedConfig, name: &str, v: &Value) -> Result<Value> {
        let srv = c.config.mcp_servers.get(name).context("unknown server")?;
        ensure!(
            srv.protocol_version.as_deref().unwrap_or(STABLE) == STABLE,
            "unsupported"
        );
        let fp = permissions::fingerprint(c)?;
        let p = &v["params"];
        ensure!(
            p.is_object() && serde_json::to_vec(p)?.len() <= 65536 && p.get("task").is_none(),
            "invalid request"
        );
        match v["method"].as_str() {
            Some("elicitation/create") if srv.elicitation => {
                ensure!(
                    p.get("mode").is_none_or(|v| v == "form") && p["message"].is_string(),
                    "unsupported"
                );
                let form = &p["requestedSchema"];
                schema::check(form, 0)?;
                let props = form["properties"].as_object().context("invalid form")?;
                ensure!(
                    form["type"] == "object"
                        && props.len() <= 24
                        && props.iter().all(|(k, v)| {
                            !k.is_empty()
                                && k.len() <= 64
                                && matches!(
                                    v["type"].as_str(),
                                    Some("boolean" | "string" | "integer" | "number")
                                )
                                && !matches!(k.as_str(), "__proto__" | "constructor" | "prototype")
                                && ![
                                    "key",
                                    "pass",
                                    "token",
                                    "secret",
                                    "credential",
                                    "密码",
                                    "密钥",
                                    "令牌",
                                ]
                                .iter()
                                .any(|s| k.to_lowercase().contains(s))
                        }),
                    "invalid form"
                );
                let r = self
                    .ask(
                        "form",
                        json!({"server":name,"message":p["message"],"schema":form}),
                    )
                    .await?;
                if r["action"] == "decline" || r["action"] == "cancel" {
                    return Ok(json!({"action":r["action"]}));
                }
                ensure!(
                    r["action"] == "accept"
                        && r["content"]
                            .as_object()
                            .is_some_and(|o| o.keys().all(|k| props.contains_key(k))),
                    "invalid answer"
                );
                schema::validate(form, &r["content"], "fields")?;
                permissions::revalidate(c, &fp)?;
                Ok(json!({"action":"accept","content":r["content"]}))
            }
            Some("sampling/createMessage") if srv.sampling => {
                let model = c
                    .config
                    .provider
                    .model
                    .as_deref()
                    .context("model unavailable")?;
                let payload = sample_body(c, p, model)?;
                let r = self
                    .ask("sample", json!({"server":name,"model":model,"request":p}))
                    .await?;
                ensure!(r["action"] == "accept", "sampling declined");
                permissions::revalidate(c, &fp)?;
                let answer = sample(c, payload).await?;
                let r = self
                    .ask("share", json!({"server":name,"model":model,"text":answer}))
                    .await?;
                ensure!(r["action"] == "accept", "response declined");
                permissions::revalidate(c, &fp)?;
                Ok(
                    json!({"model":model,"role":"assistant","content":{"type":"text","text":answer},"stopReason":"endTurn"}),
                )
            }
            _ => bail!("unsupported"),
        }
    }
}
fn sample_body(c: &ResolvedConfig, p: &Value, model: &str) -> Result<Value> {
    ensure!(
        c.config.features.engine
            && p.get("tools").is_none()
            && p.get("toolChoice").is_none()
            && p.get("includeContext").is_none_or(|s| s == "none"),
        "unsupported"
    );
    let limit = p["maxTokens"]
        .as_u64()
        .filter(|n| (1..=2048).contains(n))
        .context("invalid limit")?;
    let version = c.config.provider.protocol;
    let mut messages = Vec::new();
    if let Some(s) = p.get("systemPrompt")
        && version != ProviderProtocol::AnthropicMessages
    {
        messages
            .push(json!({"role":"system","content":s.as_str().context("invalid instructions")?}));
    }
    let rows = p["messages"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 64)
        .context("invalid messages")?;
    for m in rows {
        let content = &m["content"];
        ensure!(
            matches!(m["role"].as_str(), Some("user" | "assistant"))
                && content["type"] == "text"
                && content["text"].is_string(),
            "only text is supported"
        );
        messages.push(json!({"role":m["role"],"content":content["text"]}));
    }
    Ok(match version {
        ProviderProtocol::Responses => {
            json!({"model":model,"input":messages,"max_output_tokens":limit,"store":false,"stream":false})
        }
        ProviderProtocol::AnthropicMessages => {
            let mut payload =
                json!({"model":model,"messages":messages,"max_tokens":limit,"stream":false});
            if let Some(s) = p.get("systemPrompt") {
                payload["system"] = json!(s.as_str().context("invalid system prompt")?);
            }
            payload
        }
        _ => json!({"model":model,"messages":messages,"max_tokens":limit,"stream":false}),
    })
}
async fn sample(c: &ResolvedConfig, payload: Value) -> Result<String> {
    let p = &c.config.provider;
    let base = p
        .base_url
        .as_deref()
        .context("provider endpoint unavailable")?;
    let path = match p.protocol {
        ProviderProtocol::Responses => "responses",
        ProviderProtocol::AnthropicMessages => "messages",
        _ => "chat/completions",
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(40))
        .build()?;
    let mut request = client
        .post(format!("{}/{path}", base.trim_end_matches('/')))
        .json(&payload);
    let anthropic = p.protocol == ProviderProtocol::AnthropicMessages;
    if anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if let Some(key) = &p.api_key_env {
        let token = std::env::var(key)?;
        request = if anthropic {
            request.header("x-api-key", token)
        } else {
            request.bearer_auth(token)
        };
    }
    let mut r = request.send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(data) = r.chunk().await? {
        ensure!(bytes.len() + data.len() <= MAX, "sampling result too large");
        bytes.extend(data);
    }
    let v: Value = serde_json::from_slice(&bytes)?;
    let answer = match p.protocol {
        ProviderProtocol::Responses => v["output"]
            .as_array()
            .and_then(|a| a.iter().find(|i| i["type"] == "message"))
            .and_then(|m| m["content"][0]["text"].as_str()),
        ProviderProtocol::AnthropicMessages => v["content"][0]["text"].as_str(),
        _ => v["choices"][0]["message"]["content"].as_str(),
    }
    .context("missing text")?;
    ensure!(answer.len() <= 65536, "sampling answer too large");
    Ok(answer.to_owned())
}

#[derive(Default, Clone)]
pub struct Operations(Arc<Mutex<BTreeMap<String, Arc<Operation>>>>);
impl Operations {
    pub fn start(&self, c: ResolvedConfig, p: &Value) -> Result<Value> {
        let server = argument(p, "server")?.to_owned();
        let op = argument(p, "operation")?.to_owned();
        let args = p.get("arguments").cloned().unwrap_or_else(|| json!({}));
        super::route(
            &op,
            &args,
            c.config
                .mcp_servers
                .get(&server)
                .context("unknown MCP server")?,
        )?;
        let timeout = p["timeout_secs"].as_u64().unwrap_or(150).clamp(1, 600);
        let id = Uuid::new_v4().to_string();
        let job = Arc::new(Operation::default());
        {
            let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if map.len() >= 12 {
                map.retain(|_, v| !v.done());
            }
            ensure!(
                map.values().filter(|v| !v.done()).count() < 4,
                "too many active MCP calls"
            );
            map.insert(id.clone(), job.clone());
        }
        tokio::spawn(async move {
            let result = inspect_controlled(
                &c,
                &server,
                &op,
                args,
                false,
                timeout,
                Channel(Some(job.clone())),
                super::Caller::Operator,
                job.stop.clone(),
            )
            .await;
            let mut v = job.lock();
            v.pending = None;
            match result {
                Ok(result) => v.result = Some(result),
                Err(e) => v.error = Some(e.to_string()),
            }
        });
        Ok(json!({"id":id}))
    }
    pub fn request(&self, method: &str, p: &Value) -> Result<Value> {
        let id = argument(p, "id")?;
        let job = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .context("mcp_call_expired")?;
        let mut state = job.lock();
        if method == "mcp.answer" {
            let key = argument(p, "request_id")?;
            ensure!(
                !job.stop.is_cancelled() && state.pending.as_ref().is_some_and(|v| v.id == key),
                "mcp_request_expired"
            );
            let pending = state.pending.take().context("mcp_request_expired")?;
            let _ = pending.reply.send(p["answer"].clone());
        }
        if method == "mcp.cancel" {
            job.stop.cancel();
        }
        let pending = state
            .pending
            .as_ref()
            .map(|ask| json!({"id":ask.id,"kind":ask.kind,"data":ask.data}));
        Ok(
            json!({"id":id,"pending":pending,"progress":state.progress,"result":state.result,"error":state.error,
            "done":state.error.is_some()||state.result.is_some()}),
        )
    }
    pub fn shutdown(&self) {
        for job in self.0.lock().unwrap_or_else(|e| e.into_inner()).values() {
            job.stop.cancel();
        }
    }
}
