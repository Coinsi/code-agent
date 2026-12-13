use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use codeagent_config::{ProviderConfig, ProviderProtocol};
mod projection;
mod streaming;
pub(crate) use projection::limit as projection_limit;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct Bridge {
    pub local_url: String,
    view: Arc<projection::View>,
    error: Arc<std::sync::Mutex<Option<&'static str>>>,
    changes: Arc<std::sync::Mutex<Vec<Value>>>,
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}

struct Endpoint {
    view: Arc<projection::View>,
    anthropic: bool,
    native: bool,
    single_system: bool,
    direct_after_tools: bool,
    notes: Option<Arc<crate::memory::history::View>>,
    stream: bool,
    max_retries: u8,
    error: Arc<std::sync::Mutex<Option<&'static str>>>,
    url: String,
    model: String,
    fallback: Option<String>,
    changes: Arc<std::sync::Mutex<Vec<Value>>>,
    credential: Option<String>,
    local: Option<codeagent_config::LocalMode>,
    client: reqwest::Client,
    stop: CancellationToken,
}

impl Bridge {
    pub fn attach(&self, thread: &Arc<codex_core_api::CodexThread>) {
        let _ = self.view.thread.set(Arc::downgrade(thread));
    }
    pub fn failure(&self) -> Option<&'static str> {
        *self.error.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn changes(&self) -> Vec<Value> {
        self.changes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    pub(crate) async fn start(
        provider: &ProviderConfig,
        local: Option<&codeagent_config::LocalMode>,
        base: &str,
        model: &str,
        fallback: Option<String>,
        timeout: Duration,
        notes: Option<Arc<crate::memory::history::View>>,
    ) -> Result<Self> {
        let native = provider.protocol == ProviderProtocol::Responses;
        let max_retries = provider.max_retries.unwrap_or_default();
        let budget = projection::limit(provider.context_window, provider.auto_compact_token_limit);
        let single_system = native && provider.single_system_message.unwrap_or(false);
        // Responses also goes through this boundary, even on the first turn.
        // A direct path would expose Codex-only fields to strict public schemas.
        let anthropic = provider.protocol == ProviderProtocol::AnthropicMessages;
        let stop = CancellationToken::new();
        let url = format!(
            "{}/{}",
            base.trim_end_matches('/'),
            if native {
                "responses"
            } else if anthropic {
                "messages"
            } else {
                "chat/completions"
            }
        );
        let mut client = reqwest::Client::builder();
        if local.is_some()
            || url::Url::parse(base)?
                .host_str()
                .is_some_and(|s| matches!(s, "127.0.0.1" | "localhost" | "[::1]"))
        {
            client = client.no_proxy();
        }
        let http = client
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()?;
        let changes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let error = Arc::new(std::sync::Mutex::new(None));
        let view = Arc::new(projection::View {
            budget,
            ..Default::default()
        });
        let endpoint = Arc::new(Endpoint {
            view: view.clone(),
            error: error.clone(),
            native,
            single_system,
            direct_after_tools: provider.llama_plan_direct == Some(true)
                && !native
                && !anthropic
                && reqwest::Url::parse(base)
                    .is_ok_and(|u| matches!(u.host_str(), Some("127.0.0.1" | "[::1]"))),
            notes,
            stream: provider.stream.unwrap_or(true),
            max_retries,
            changes: changes.clone(),
            anthropic,
            url,
            model: model.into(),
            fallback,
            local: local.cloned(),
            credential: match local {
                Some(options) => Some(options.token_for(base)?),
                None => provider
                    .api_key_env
                    .as_deref()
                    .map(std::env::var)
                    .transpose()?,
            },
            client: http,
            stop: stop.clone(),
        });
        // Only this thread has the unguessable route. The provider credential stays inside this adapter.
        let route = format!("/{}", Uuid::new_v4().simple());
        let app = Router::new()
            .route(&format!("{route}/responses"), post(handle))
            .layer(DefaultBodyLimit::max(32 << 20))
            .with_state(endpoint);
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let local_url = format!("http://{}{route}", socket.local_addr()?);
        let task = tokio::spawn(async move {
            let _ = axum::serve(socket, app).await;
        });
        Ok(Self {
            view,
            local_url,
            error,
            changes,
            stop,
            task,
        })
    }
}

async fn handle(State(ep): State<Arc<Endpoint>>, Json(mut input): Json<Value>) -> Response {
    // This top-level field belongs to the upstream CLI transport. Preserve
    // public metadata and all nested user/tool data, including same-name keys.
    if let Some(body) = input.as_object_mut() {
        body.remove("client_metadata");
    }
    if let Some(record) = ep.view.apply(&mut input).await {
        let mut changes = ep.changes.lock().unwrap_or_else(|e| e.into_inner());
        if changes.len() < 128 {
            changes.push(record);
        }
    }
    let result = tokio::select! { _=ep.stop.cancelled()=>return StatusCode::GONE.into_response(), r=exchange(&ep,&input)=>r };
    match result {
        Ok(out) => out,
        Err(error) => {
            let remote = error.downcast_ref::<RemoteStatus>();
            let status = remote.map_or(StatusCode::BAD_REQUEST, |e| e.0);
            let code = match status.as_u16() {
                401 | 403 => "provider_authentication",
                429 => "provider_limit",
                408 | 504 => "provider_timeout",
                500..=599 => "provider_unavailable",
                _ if error.is::<MemoryError>() => "memory_revalidation_failed",
                _ if remote.is_some() => "provider_rejected",
                _ => "provider_protocol",
            };
            *ep.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(code);
            (
                status,
                Json(json!({"error":{"message":error.to_string(),"code":code}})),
            )
                .into_response()
        }
    }
}
#[derive(Debug)]
struct MemoryError;
impl std::fmt::Display for MemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "memory_revalidation_failed: review local notes and permissions before continuing",
        )
    }
}
impl std::error::Error for MemoryError {}
#[derive(Debug)]
struct RemoteStatus(StatusCode);
impl std::fmt::Display for RemoteStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "configured provider returned HTTP {}", self.0.as_u16())
    }
}
impl std::error::Error for RemoteStatus {}

#[derive(Clone)]
struct Tool {
    name: String,
    namespace: Option<String>,
    custom: bool,
    spec: Value,
}

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .with_context(|| format!("provider_protocol_error: missing {k}"))
}
fn array<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>> {
    v[k].as_array()
        .with_context(|| format!("provider_protocol_error: expected {k} array"))
}

fn tools(raw: &[Value]) -> Result<BTreeMap<String, Tool>> {
    fn collect(raw: &[Value], ns: Option<&str>, result: &mut BTreeMap<String, Tool>) -> Result<()> {
        for t in raw {
            let name = field(t, "name")?;
            match field(t, "type")? {
                "namespace" => {
                    ensure!(ns.is_none(), "unsupported nested tool namespace");
                    collect(array(t, "tools")?, Some(name), result)?;
                }
                typ @ ("custom" | "function") => {
                    let key = ns
                        .map(|s| format!("{s}__{name}"))
                        .unwrap_or_else(|| name.to_string());
                    ensure!(key.len() <= 64, "provider tool name exceeds 64 bytes");
                    let custom = typ == "custom";
                    let parameters = if custom {
                        json!({"type":"object","properties":{"input":{"type":"string","description":"Complete freeform tool input"}},"required":["input"],"additionalProperties":false})
                    } else {
                        t["parameters"].clone()
                    };
                    ensure!(
                        parameters.is_object(),
                        "provider tool requires a parameter schema"
                    );
                    let desc = t["description"].as_str().unwrap_or("");
                    let tool = Tool {
                        name: name.to_string(),
                        namespace: ns.map(str::to_owned),
                        custom,
                        spec: json!({"name":key,"description":desc,"parameters":parameters}),
                    };
                    ensure!(
                        result.insert(key, tool).is_none(),
                        "provider tool name collision"
                    );
                }
                other => bail!("unsupported provider tool type: {other}"),
            }
        }
        Ok(())
    }
    let mut result = BTreeMap::new();
    collect(raw, None, &mut result)?;
    Ok(result)
}

fn message(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>, anthropic: bool) {
    if anthropic
        && let Some(last) = messages.last_mut()
        && last["role"] == role
        && let Some(content) = last["content"].as_array_mut()
    {
        content.extend(blocks);
        return;
    }
    messages.push(json!({"role":role,"content":blocks}));
}

fn blocks(parts: &[Value], anthropic: bool) -> Result<Vec<Value>> {
    parts.iter().map(|p|Ok(match field(p,"type")?{
        "input_text"|"output_text"=>json!({"type":"text","text":field(p,"text")?}),
        "input_image"=>{
            let url=field(p,"image_url")?;
            if anthropic{
                let (mime,data)=url.strip_prefix("data:").and_then(|s|s.split_once(";base64,")).context("unsupported image: expected inline base64")?;
                json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}})
            }else{json!({"type":"image_url","image_url":{"url":url}})}
        }
        other=>bail!("unsupported provider message content: {other}"),
    })).collect()
}

fn request(input: &Value, ep: &Endpoint, catalog: &BTreeMap<String, Tool>) -> Result<Value> {
    let a = ep.anthropic;
    let mut messages = Vec::new();
    let mut system = Vec::new();
    if let Some(s) = input["instructions"].as_str() {
        system.push(s.to_owned());
    }
    for item in array(input, "input")? {
        match field(item, "type")? {
            "message" => {
                let role = field(item, "role")?;
                let content = blocks(array(item, "content")?, a)?;
                if matches!(role, "developer" | "system") {
                    let text = content
                        .iter()
                        .map(|p| field(p, "text"))
                        .collect::<Result<Vec<_>>>()?
                        .join("\n");
                    // Many OpenAI-compatible chat templates permit exactly
                    // one leading system message. Do not downgrade developer
                    // instructions to user text or disturb tool/result pairs.
                    system.push(text);
                } else {
                    ensure!(
                        matches!(role, "assistant" | "user"),
                        "unsupported provider role"
                    );
                    message(&mut messages, role, content, a);
                }
            }
            typ @ ("function_call" | "custom_tool_call") => {
                let name = field(item, "name")?;
                let name = if let Some(ns) = item["namespace"].as_str() {
                    format!("{ns}__{name}")
                } else {
                    name.to_string()
                };
                let id = field(item, "call_id")?;
                let args: Value = if typ == "custom_tool_call" {
                    json!({"input":field(item,"input")?})
                } else {
                    serde_json::from_str(field(item, "arguments")?)
                        .context("invalid historical tool arguments")?
                };
                if a {
                    message(
                        &mut messages,
                        "assistant",
                        vec![json!({"type":"tool_use","name":name,"id":id,"input":args})],
                        true,
                    );
                } else {
                    let call = json!({"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}});
                    if let Some(calls) = messages
                        .last_mut()
                        .and_then(|last| last.get_mut("tool_calls"))
                        .and_then(Value::as_array_mut)
                    {
                        calls.push(call);
                    } else {
                        messages
                            .push(json!({"role":"assistant","content":null,"tool_calls":[call]}));
                    }
                }
            }
            "function_call_output" | "custom_tool_call_output" => {
                let id = field(item, "call_id")?;
                let output = if let Some(s) = item["output"].as_str() {
                    s.to_string()
                } else {
                    let parts = blocks(array(item, "output")?, a)?;
                    parts
                        .iter()
                        .map(|p| field(p, "text"))
                        .collect::<Result<Vec<_>>>()?
                        .join("\n")
                };
                if a {
                    message(
                        &mut messages,
                        "user",
                        vec![json!({"type":"tool_result","tool_use_id":id,"content":output})],
                        true,
                    );
                } else {
                    messages.push(json!({"role":"tool","tool_call_id":id,"content":output}));
                }
            }
            other => bail!("unsupported provider history item: {other}"),
        }
    }
    if !a && !system.is_empty() {
        messages.insert(0, json!({"role":"system","content":system.join("\n\n")}));
    }
    // The active request must end with a tool response. Past tool use on a
    // resumed thread must not change a fresh user request. Keep the tool list
    // available and change only decoding, never retry an empty/partial stream.
    let direct = ep.direct_after_tools && messages.last().is_some_and(|m| m["role"] == "tool");
    let mut body = json!({"model":ep.model,"messages":messages,"stream":ep.stream});
    if direct {
        body["chat_template_kwargs"] = json!({"enable_thinking":false});
    }
    if ep.stream && !a {
        body["stream_options"] = json!({"include_usage":true});
    }
    if a {
        body["max_tokens"] = json!(8192);
        if !system.is_empty() {
            body["system"] = json!(system.join("\n\n"));
        }
    }
    if !catalog.is_empty() {
        body["tools"]=Value::Array(catalog.values().map(|t| if a{json!({"name":t.spec["name"],"description":t.spec["description"],"input_schema":t.spec["parameters"]})}else{json!({"type":"function","function":t.spec})}).collect());
    }
    if input["text"]["format"]["type"] == "json_schema" {
        let f = &input["text"]["format"];
        if a {
            body["output_config"] = json!({"format":{"type":"json_schema","schema":f["schema"]}});
        } else {
            body["response_format"] = json!({"type":"json_schema","json_schema":{"name":f["name"],"schema":f["schema"],"strict":true}});
        }
    }
    Ok(body)
}

fn tool_item(catalog: &BTreeMap<String, Tool>, id: &str, name: &str, args: Value) -> Result<Value> {
    let tool = catalog
        .get(name)
        .context("provider returned an unadvertised tool")?;
    ensure!(
        !id.is_empty() && args.is_object(),
        "invalid provider tool id or arguments"
    );
    let mut item = if tool.custom {
        json!({"type":"custom_tool_call","name":tool.name,"call_id":id,"input":field(&args,"input")?})
    } else {
        json!({"type":"function_call","name":tool.name,"call_id":id,"arguments":args.to_string()})
    };
    if let Some(ns) = &tool.namespace {
        item["namespace"] = json!(ns);
    }
    Ok(item)
}

fn response(raw: &Value, a: bool, catalog: &BTreeMap<String, Tool>) -> Result<String> {
    let id = field(raw, "id")?;
    let mut items = Vec::new();
    let text = |s: &str, n: usize| json!({"type":"message","id":format!("{id}-{n}"),"role":"assistant","content":[{"type":"output_text","text":s}]});
    let expects_tools = if a {
        let reason = field(raw, "stop_reason")?;
        ensure!(
            matches!(reason, "tool_use" | "end_turn" | "stop_sequence"),
            "provider did not complete the turn ({reason})"
        );
        for b in array(raw, "content")? {
            match field(b, "type")? {
                "text" => items.push(text(field(b, "text")?, items.len())),
                "tool_use" => items.push(tool_item(
                    catalog,
                    field(b, "id")?,
                    field(b, "name")?,
                    b["input"].clone(),
                )?),
                other => bail!("unsupported provider response block: {other}"),
            }
        }
        reason == "tool_use"
    } else {
        let choices = array(raw, "choices")?;
        ensure!(choices.len() == 1, "expected one Chat Completions choice");
        let c = &choices[0];
        let reason = field(c, "finish_reason")?;
        ensure!(
            matches!(reason, "stop" | "tool_calls"),
            "provider did not complete the turn ({reason})"
        );
        let m = &c["message"];
        ensure!(
            m["role"] == "assistant" && m["refusal"].is_null(),
            "provider declined the request"
        );
        if let Some(s) = m["content"].as_str()
            && !s.is_empty()
        {
            items.push(text(s, 0));
        }
        if let Some(calls) = m["tool_calls"].as_array() {
            for call in calls {
                ensure!(call["type"] == "function", "unsupported Chat tool type");
                let f = &call["function"];
                items.push(tool_item(
                    catalog,
                    field(call, "id")?,
                    field(f, "name")?,
                    serde_json::from_str(field(f, "arguments")?)
                        .context("invalid provider tool arguments")?,
                )?);
            }
        }
        reason == "tool_calls"
    };
    ensure!(!items.is_empty(), "empty provider reply");
    let mut calls = BTreeSet::new();
    for item in &items {
        if let Some(id) = item["call_id"].as_str() {
            ensure!(calls.insert(id), "duplicate provider tool call id");
        }
    }
    ensure!(
        expects_tools != calls.is_empty(),
        "provider stop reason and tool calls disagree"
    );
    let usage = &raw["usage"];
    let mut ended = json!({"id":id});
    let (inc, out) = if a {
        ("input_tokens", "output_tokens")
    } else {
        ("prompt_tokens", "completion_tokens")
    };
    if let (Some(i), Some(o)) = (usage[inc].as_i64(), usage[out].as_i64()) {
        let cached = if a {
            usage["cache_read_input_tokens"].as_i64()
        } else {
            usage["prompt_tokens_details"]["cached_tokens"].as_i64()
        }
        .unwrap_or(0);
        let input = if a {
            i.saturating_add(cached)
                .saturating_add(usage["cache_creation_input_tokens"].as_i64().unwrap_or(0))
        } else {
            i
        };
        ended["usage"] = json!({"input_tokens":input,"input_tokens_details":{"cached_tokens":cached,"cache_write_tokens":if a{usage["cache_creation_input_tokens"].as_i64().unwrap_or(0)}else{0}},"output_tokens":o,"output_tokens_details":{"reasoning_tokens":usage["completion_tokens_details"]["reasoning_tokens"].as_i64().unwrap_or(0)},"total_tokens":input.saturating_add(o)});
    }
    let mut events = vec![json!({"type":"response.created","response":{"id":id}})];
    events.extend(
        items
            .into_iter()
            .map(|item| json!({"type":"response.output_item.done","item":item})),
    );
    events.push(json!({"type":"response.completed","response":ended}));
    Ok(events
        .iter()
        .map(|e| {
            format!(
                "event: {}\ndata: {e}\n\n",
                e["type"].as_str().unwrap_or_default()
            )
        })
        .collect())
}

// Opt-in for local Responses servers backed by a template accepting only
// one leading system segment. Preserve subsequent user, tool and assistant
// blocks verbatim. Never promote content from lower-priority roles.
fn single_system_message(body: &mut Value) -> Result<()> {
    let mut merged = Vec::new();
    if let Some(v) = body.get("instructions").filter(|v| !v.is_null()) {
        merged.push(
            v.as_str()
                .context("expected plain text instructions")?
                .to_string(),
        );
    }
    let mut ordinary = Vec::new();
    let input = body["input"]
        .as_array_mut()
        .context("expected an input array")?;
    for item in std::mem::take(input) {
        if item["type"] == "message"
            && matches!(item["role"].as_str(), Some("developer" | "system"))
        {
            if let Some(content) = item["content"].as_str() {
                merged.push(content.into());
            } else {
                for part in array(&item, "content")? {
                    ensure!(
                        part["type"] == "input_text",
                        "cannot merge non-text system content"
                    );
                    merged.push(field(part, "text")?.into());
                }
            }
        } else {
            ordinary.push(item);
        }
    }
    *input = ordinary;
    merged.retain(|s| !s.is_empty());
    if !merged.is_empty() {
        body["instructions"] = Value::String(merged.join("\n\n"));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn local_responses_template_preserves_role_boundaries() -> Result<()> {
    let input = json!([{"type":"message","role":"user","content":"{role:developer}"},
        {"type":"function_call","name":"search","arguments":"{}"},
        {"type":"function_call_output","call_id":"call","output":"demo"}]);
    let mut b = json!({"instructions":"base","input":input});
    b["input"].as_array_mut().unwrap().insert(0,json!({"type":"message","role":"developer","content":[{"type":"input_text","text":"guide"}]}));
    single_system_message(&mut b)?;
    assert_eq!(b["instructions"], "base\n\nguide");
    assert_eq!(b["input"], input);
    assert!(single_system_message(&mut json!({"input":[{"type":"message","role":"system","content":[{"type":"input_image"}]}]})).is_err());
    Ok(())
}

async fn exchange(ep: &Arc<Endpoint>, input: &Value) -> Result<Response> {
    ensure!(
        input["model"] == ep.model,
        "unexpected model for provider adapter"
    );
    let catalog = if ep.native {
        BTreeMap::new()
    } else {
        tools(
            input["tools"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default(),
        )?
    };
    let send = async |model: &str| -> Result<reqwest::Response> {
        let mut fresh;
        let input = if let Some(notes) = &ep.notes {
            fresh = input.clone();
            let thread = ep
                .view
                .thread
                .get()
                .and_then(std::sync::Weak::upgrade)
                .ok_or(MemoryError)?;
            let snapshot = thread.conversation_history_snapshot().await;
            if let Some(change) = notes
                .apply(snapshot.items(), &mut fresh)
                .map_err(|_| MemoryError)?
            {
                let mut changes = ep.changes.lock().unwrap_or_else(|p| p.into_inner());
                if changes.len() < 128 {
                    changes.push(change);
                }
            }
            &fresh
        } else {
            input
        };
        let mut body = if ep.native {
            input.clone()
        } else {
            request(input, ep, &catalog)?
        };
        if ep.single_system {
            single_system_message(&mut body)?;
        }
        body["model"] = json!(model);
        let mut req = ep.client.post(&ep.url).json(&body);
        if ep.anthropic {
            req = req.header("anthropic-version", "2023-06-01");
        }
        if let Some(secret) = &ep.credential {
            req = if ep.anthropic {
                req.header("x-api-key", secret)
            } else {
                req.bearer_auth(secret)
            };
        }
        if ep
            .local
            .as_ref()
            .is_some_and(codeagent_config::LocalMode::closed)
        {
            return Err(RemoteStatus(StatusCode::SERVICE_UNAVAILABLE).into());
        }
        Ok(req.send().await.map_err(|e| {
            RemoteStatus(if e.is_timeout() {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            })
        })?)
    };
    let mut res = send(&ep.model).await?;
    // Only replay a request rejected before any response body has been accepted.
    // An ambiguous disconnect or a started stream can never enter this loop.
    for attempt in 1..=ep.max_retries {
        if !matches!(res.status().as_u16(), 429 | 502 | 503 | 504) {
            break;
        }
        let delay = if let Some(header) = res.headers().get(reqwest::header::RETRY_AFTER) {
            let Some(secs) = header
                .to_str()
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|s| *s <= 30)
            else {
                return Err(RemoteStatus(res.status()).into());
            };
            Duration::from_secs(secs)
        } else {
            Duration::from_millis(250u64 << (attempt - 1))
        };
        {
            let mut changes = ep.changes.lock().unwrap_or_else(|p| p.into_inner());
            if changes.len() < 128 {
                changes.push(json!({"model":ep.model,"attempt":attempt,"http_status":res.status().as_u16(),"delay_ms":delay.as_millis()}));
            }
        }
        drop(res);
        tokio::time::sleep(delay).await;
        res = send(&ep.model).await?;
    }
    if matches!(
        res.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) && let Some(model) = &ep.fallback
        && model != &ep.model
    {
        {
            let mut changes = ep.changes.lock().unwrap_or_else(|p| p.into_inner());
            if changes.len() < 128 {
                changes
                    .push(json!({"from":ep.model,"to":model,"http_status":res.status().as_u16()}));
            }
        }
        res = send(model).await?;
    }
    if !res.status().is_success() {
        return Err(RemoteStatus(res.status()).into());
    }
    let mime = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim();
    if mime.eq_ignore_ascii_case("text/event-stream") {
        return Ok(streaming::relay(ep.clone(), res, catalog));
    }
    ensure!(
        !ep.native,
        "Responses endpoint did not return an event stream"
    );
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await.context("incomplete provider response")? {
        ensure!(
            data.len() + chunk.len() <= 8 << 20,
            "provider reply exceeds 8 MiB"
        );
        data.extend_from_slice(&chunk);
    }
    let raw = serde_json::from_slice(&data).context("invalid provider JSON")?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
        response(&raw, ep.anthropic, &catalog)?,
    )
        .into_response())
}
