//! Versioned local JSON-RPC, MCP stdio and loopback control.
mod server;
use crate::{control, local_state::*, search, session_ops, workspace};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
fn control_request(c: &ResolvedConfig, method: &str, p: &Value) -> Result<Value> {
    match method {
        "hello" => Ok(
            json!({"version":1,"capabilities":["control.list","control.cancel","control.steer"]}),
        ),
        "control.list" => control::active(c),
        "control.steer" | "control.cancel" => control::send(
            c,
            argument(p, "thread_id")?,
            method.trim_start_matches("control."),
            p["prompt"].as_str(),
        ),
        _ => bail!("method_not_found"),
    }
}
const VERSION: &str = "2025-11-25";
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}
pub async fn dispatch(c: &ResolvedConfig, method: &str, p: &Value) -> Result<Value> {
    match method {
        "initialize" => Ok(
            json!({"protocolVersion":VERSION,"serverInfo":{"name":"codeagent","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{},"resources":{},"prompts":{}}}),
        ),
        "server/discover" => Ok(
            json!({"resultType":"complete","supportedVersions":["2026-07-28"],"capabilities":{"resources":{},"tools":{},"prompts":{}},"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"codeagent","version":env!("CARGO_PKG_VERSION")}}}),
        ),
        "ping" => Ok(json!({})),
        "hello" => Ok(
            json!({"version":1,"capabilities":["settings.profiles","settings.check","session.list","session.usage","session.history","session.context","session.brief","session.brief.save","trace.acknowledge","workspace.search","workspace.read","control.list","control.cancel","control.steer","run.start","run.list","run.events","run.cancel","run.steer","run.queue","run.dequeue","run.answer","trace","stats","diff","files","grep","preview","state","rules","skills"]}),
        ),
        "session.list" => session_ops::query(
            c,
            p["query"].as_str().unwrap_or(""),
            p["archived"] == true,
            p["offset"].as_u64().unwrap_or(0) as usize,
            p["limit"].as_u64().unwrap_or(100).min(200) as usize,
        ),
        "session.usage" => session_ops::metrics(c),
        "workspace.search" => search::query(c, argument(p, "query")?, 20),
        "workspace.read" => Ok(serde_json::from_str(&workspace::execute(
            c,
            "read_file",
            p,
        )?)?),
        "control.list" | "control.steer" | "control.cancel" => control_request(c, method, p),
        "tools/list" => Ok(
            json!({"tools":[tool("workspace_search","Search current workspace sources",json!({"query":{"type":"string"}}),&["query"]),
          tool("workspace_read","Read numbered source lines",json!({"path":{"type":"string"}}),&["path"]),
          tool("code_plan","Run a bounded read-only CodeAgent plan",json!({"prompt":{"type":"string"}}),&["prompt"])]}),
        ),
        "tools/call" => {
            let args = &p["arguments"];
            let value = match argument(p, "name")? {
                "workspace_search" => search::query(c, argument(args, "query")?, 20)?,
                "workspace_read" => {
                    serde_json::from_str(&workspace::execute(c, "read_file", args)?)?
                }
                _ => bail!("unknown tool"),
            };
            Ok(json!({"content":[{"type":"text","text":value.to_string()}]}))
        }
        "resources/list" => Ok(
            json!({"resources":[{"uri":"codeagent://workspace/sessions","name":"Project sessions","mimeType":"application/json"}]}),
        ),
        "resources/templates/list" => Ok(
            json!({"resourceTemplates":[{"uriTemplate":"codeagent://workspace/file/{path}","name":"Workspace file"}]}),
        ),
        "resources/read" => {
            let uri = argument(p, "uri")?;
            let value = if uri == "codeagent://workspace/sessions" {
                session_ops::query(c, "", false, 0, 100)?
            } else {
                let path = uri
                    .strip_prefix("codeagent://workspace/file/")
                    .context("unknown resource")?;
                serde_json::from_str(&workspace::execute(c, "read_file", &json!({"path":path}))?)?
            };
            Ok(
                json!({"contents":[{"uri":uri,"mimeType":"application/json","text":value.to_string()}]}),
            )
        }
        "prompts/list" => Ok(
            json!({"prompts":[{"name":"review-file","description":"Review a workspace file","arguments":[{"name":"path","required":true}]}]}),
        ),
        "prompts/get" => {
            ensure!(p["name"] == "review-file", "unknown prompt");
            let path = argument(&p["arguments"], "path")?;
            Ok(
                json!({"messages":[{"role":"user","content":{"type":"text","text":format!("Review this workspace file: {path}")}}]}),
            )
        }
        _ => bail!("method_not_found"),
    }
}
pub async fn stdio(c: ResolvedConfig, mcp: bool, edits: bool) -> Result<()> {
    let app = crate::workbench::Workbench::new(c.clone());
    if mcp {
        let result = server::serve(&app, edits).await;
        app.shutdown().await;
        return result;
    }
    let mut input = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();
    let mut initialized = false;
    loop {
        let mut line = Vec::new();
        loop {
            let chunk = input.fill_buf().await?;
            if chunk.is_empty() {
                break;
            }
            let n = chunk
                .iter()
                .position(|b| *b == b'\n')
                .map_or(chunk.len(), |p| p + 1);
            line.extend_from_slice(&chunk[..n]);
            let end = line.last() == Some(&b'\n');
            input.consume(n);
            ensure!(line.len() <= 1 << 20, "RPC input exceeds limit");
            if end {
                break;
            }
        }
        if line.is_empty() {
            break;
        }
        let raw = serde_json::from_slice::<Value>(&line);
        let reply = if let Ok(v) = raw {
            let id = &v["id"];
            let method = v["method"].as_str().unwrap_or("");
            if id.is_null() && v.get("id").is_none() && v["jsonrpc"] == "2.0" && !method.is_empty()
            {
                continue;
            }
            let route = matches!(
                method,
                "hello"
                    | "state"
                    | "settings.profiles"
                    | "settings.check"
                    | "rules"
                    | "skills"
                    | "trace"
                    | "stats"
                    | "session.history"
                    | "session.context"
                    | "session.brief"
                    | "session.brief.save"
                    | "trace.acknowledge"
                    | "files"
                    | "grep"
                    | "preview"
                    | "diff"
                    | "run.start"
                    | "run.events"
                    | "run.list"
                    | "run.answer"
                    | "run.cancel"
                    | "run.steer"
                    | "run.queue"
                    | "run.dequeue"
                    | "session.list"
                    | "session.usage"
                    | "workspace.search"
                    | "workspace.read"
                    | "control.list"
                    | "control.cancel"
                    | "control.steer"
            );
            if v["jsonrpc"] != "2.0" || (!id.is_string() && !id.is_number()) {
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"invalid request"}})
            } else if !route {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"method not found"}})
            } else if !initialized && method != "hello" {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32002,"message":"initialize first"}})
            } else {
                if method == "hello" && v["params"]["version"] != 1 {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"unsupported version"}})
                } else {
                    let reply = if matches!(
                        method,
                        "state"
                            | "settings.profiles"
                            | "settings.check"
                            | "rules"
                            | "skills"
                            | "trace"
                            | "stats"
                            | "session.history"
                            | "session.list"
                            | "session.context"
                            | "session.brief"
                            | "session.brief.save"
                            | "trace.acknowledge"
                            | "files"
                            | "grep"
                            | "preview"
                            | "diff"
                            | "run.start"
                            | "run.events"
                            | "run.list"
                            | "run.answer"
                            | "run.cancel"
                            | "run.steer"
                            | "run.queue"
                            | "run.dequeue"
                    ) {
                        app.call(method, &v["params"]).await
                    } else {
                        dispatch(&c, method, &v["params"]).await
                    };
                    match reply {
                        Ok(result) => {
                            if method == "hello" {
                                initialized = true;
                            }
                            json!({"jsonrpc":"2.0","id":id,"result":result})
                        }
                        Err(e) => {
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":e.to_string()}})
                        }
                    }
                }
            }
        } else {
            json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}})
        };
        let mut out = serde_json::to_vec(&reply)?;
        out.push(b'\n');
        stdout.write_all(&out).await?;
        stdout.flush().await?;
    }
    app.shutdown().await;
    Ok(())
}
pub async fn listen(c: ResolvedConfig, port: u16, secret_env: &str) -> Result<()> {
    use axum::{
        Json, Router,
        extract::{DefaultBodyLimit, State},
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    let token = std::env::var(secret_env).context("control credential unavailable")?;
    ensure!(
        token.len() >= 24,
        "control credential requires at least 24 bytes"
    );
    let state = Arc::new((c, format!("Bearer {token}")));
    async fn handle(
        State(s): State<Arc<(ResolvedConfig, String)>>,
        h: HeaderMap,
        Json(v): Json<Value>,
    ) -> (StatusCode, Json<Value>) {
        if h.contains_key("origin")
            || h.get("authorization").and_then(|h| h.to_str().ok()) != Some(&s.1)
        {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error":"unauthorized"})),
            );
        }
        let method = v["method"].as_str().unwrap_or("");
        if !matches!(
            method,
            "control.list" | "control.cancel" | "control.steer" | "hello"
        ) || v["version"] != 1
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"unknown control request"})),
            );
        }
        match control_request(&s.0, method, &v["params"]) {
            Ok(out) => (StatusCode::OK, Json(out)),
            Err(e) => (StatusCode::CONFLICT, Json(json!({"error":e.to_string()}))),
        }
    }
    let app = Router::new()
        .route("/control", post(handle))
        .layer(DefaultBodyLimit::max(64 << 10))
        .with_state(state);
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!(
        "{}",
        json!({"endpoint":format!("http://{}/control",socket.local_addr()?),"version":1})
    );
    axum::serve(socket, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
