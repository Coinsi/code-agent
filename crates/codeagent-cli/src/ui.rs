//! Assets ship in the executable. No external scripts, cookies, proxy, or CORS.
mod drafts;
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use codeagent_config::ResolvedConfig;
use codeagent_engine::workbench::Workbench;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io::Write, sync::Arc};
use uuid::Uuid;

#[derive(Default)]
struct Updates {
    revision: std::sync::atomic::AtomicU64,
    focus: std::sync::Mutex<Option<(Option<String>, Option<String>)>>,
}
impl Updates {
    fn changed(&self) {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

struct Local {
    drafts: drafts::Store,
    desktop: Option<Arc<Updates>>,
    app: Workbench,
    scope: ResolvedConfig,
    grants: std::sync::Mutex<codeagent_engine::companion::Grants>,
    frames: std::sync::Mutex<std::collections::BTreeMap<String, Frame>>,
    host: String,
    origin: String,
    authorization: String,
    shutdown: tokio_util::sync::CancellationToken,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    version: u32,
    method: String,
    #[serde(default)]
    params: Value,
}

struct Frame {
    html: String,
    created: std::time::Instant,
}
async fn frame(
    State(state): State<Arc<Local>>,
    axum::extract::Path(ticket): axum::extract::Path<String>,
) -> Response {
    let grant = state
        .frames
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&ticket);
    if let Some(entry) = grant.filter(|v| v.created.elapsed().as_secs() < 60) {
        return Html(entry.html).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}
async fn companion(
    State(state): State<Arc<Local>>,
    h: axum::http::HeaderMap,
    Json(req): Json<Call>,
) -> Response {
    let Some(token) = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(String::from)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if req.version != 1 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let result = tokio::task::spawn_blocking(move || {
        let mut grants = state.grants.lock().unwrap_or_else(|p| p.into_inner());
        if !grants.accepts(&token, &req.method) {
            return Err(StatusCode::FORBIDDEN);
        }
        let c = state
            .app
            .config()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        grants
            .request(&c, &token, &req.method, req.params)
            .map_err(|_| StatusCode::CONFLICT)
    })
    .await;
    match result {
        Ok(Ok(value)) => Json(json!({"version":1,"result":value})).into_response(),
        Ok(Err(code)) => code.into_response(),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
async fn api(State(state): State<Arc<Local>>, Json(req): Json<Call>) -> Response {
    if req.version != 1 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"unsupported protocol version"})),
        )
            .into_response();
    }
    if state.shutdown.is_cancelled() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if matches!(req.method.as_str(), "draft.get" | "draft.save") {
        return match state.drafts.access(&req.method, req.params) {
            Ok(value) => Json(json!({"version":1,"result":value})).into_response(),
            Err(e) => (
                StatusCode::BAD_REQUEST,
                Json(json!({"version":1,"error":e.to_string()})),
            )
                .into_response(),
        };
    }
    if req.method == "shutdown" {
        state.shutdown.cancel();
        return Json(json!({"version":1,"result":true})).into_response();
    }
    if req.method == "desktop.show" {
        let Some(desktop) = &state.desktop else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let id = |name: &str| {
            req.params[name]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .map(|u| u.to_string())
        };
        let selection = (id("thread"), id("run"));
        if selection == (None, None) {
            return StatusCode::BAD_REQUEST.into_response();
        }
        *desktop.focus.lock().unwrap_or_else(|p| p.into_inner()) = Some(selection);
        desktop.changed();
        return Json(json!({"version":1,"result":true})).into_response();
    }
    if req.method.starts_with("remote.") {
        let app = state.clone();
        let result = tokio::task::spawn_blocking(move || {
            let c = if req.method == "remote.create" {
                app.app.config()?
            } else {
                app.scope.clone()
            };
            let mut grants = app.grants.lock().unwrap_or_else(|p| p.into_inner());
            let mut value = grants.owner(&c, &req.method, req.params)?;
            if let Some(Value::String(token)) =
                value.as_object_mut().and_then(|v| v.remove("invite"))
            {
                value["url"] = json!(format!("{}/companion#{token}", app.origin));
            }
            Ok::<_, anyhow::Error>(value)
        })
        .await;
        return match result {
            Ok(Ok(value)) => Json(json!({"version":1,"result":value})).into_response(),
            Ok(Err(e)) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"version":1,"error":e.to_string()})),
            )
                .into_response(),
            Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    }
    let result = state.app.call(&req.method, &req.params).await;
    if let Some(desktop) = &state.desktop
        && result.is_ok()
        && matches!(
            req.method.as_str(),
            "run.start"
                | "run.answer"
                | "run.cancel"
                | "run.queue"
                | "run.dequeue"
                | "session.rename"
                | "session.archive"
                | "session.restore"
                | "settings.save"
                | "route"
        )
    {
        desktop.changed();
    }
    match result {
        Ok(mut value) if req.method == "app.open" => {
            let Some(Value::String(html)) = value.as_object_mut().and_then(|v| v.remove("html"))
            else {
                return StatusCode::BAD_GATEWAY.into_response();
            };
            let ticket = Uuid::new_v4().simple().to_string();
            let mut frames = state.frames.lock().unwrap_or_else(|p| p.into_inner());
            frames.retain(|_, v| v.created.elapsed().as_secs() < 60);
            if frames.len() >= 8 {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            }
            frames.insert(
                ticket.clone(),
                Frame {
                    html,
                    created: std::time::Instant::now(),
                },
            );
            value["src"] = json!(format!("/embedded/{ticket}"));
            Json(json!({"version":1,"result":value})).into_response()
        }
        Ok(mut value) if req.method == "state" && state.desktop.is_some() => {
            value["desktop_owner"] = json!(true);
            Json(json!({"version":1,"result":value})).into_response()
        }
        Ok(value) => Json(json!({"version":1,"result":value})).into_response(),
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"version":1,"error":format!("{e:#}")})),
        )
            .into_response(),
    }
}
async fn protect(State(state): State<Arc<Local>>, req: Request, next: Next) -> Response {
    let h = req.headers();
    let embedded = req.uri().path().starts_with("/embedded/");
    if embedded
        && (h.get("sec-fetch-dest").is_none_or(|v| v != "iframe")
            || h.get("sec-fetch-site").is_none_or(|v| v != "same-origin"))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if h.get(header::HOST).and_then(|h| h.to_str().ok()) != Some(&state.host)
        || h.get(header::ORIGIN)
            .is_some_and(|s| s.as_bytes() != state.origin.as_bytes())
        || (req.uri().path() == "/companion-api"
            && (h.get("sec-fetch-site").is_some_and(|s| s != "same-origin")
                || h.get(header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<usize>().ok())
                    .is_none_or(|n| n > 32768)))
        || (req.uri().path() == "/api"
            && (h.get(header::AUTHORIZATION).and_then(|s| s.to_str().ok())
                != Some(&state.authorization)
                || h.get("sec-fetch-site").is_some_and(|s| s != "same-origin")))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    let policy = if embedded {
        "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; media-src data:; object-src 'none'; connect-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'"
    } else {
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src data: 'self'; media-src data:; connect-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'"
    };
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(policy),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
    );
    response
}
fn open(url: &str) -> Result<()> {
    #[cfg(windows)]
    let mut command = {
        let windir = std::env::var_os("SystemRoot").context("SystemRoot is missing")?;
        let mut command = std::process::Command::new(
            std::path::PathBuf::from(windir)
                .join("System32")
                .join("rundll32.exe"),
        );
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    let mut child = command
        .arg(url)
        .spawn()
        .context("could not launch browser")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
// A desktop-owned HTTP listener is an additional authorized client, not
// another session store. Stopping just the listener must not kill a shared run.
struct Endpoint {
    state: Arc<Local>,
    socket: tokio::net::TcpListener,
    router: Router,
    url: String,
}
impl Endpoint {
    async fn bind(app: Workbench, c: ResolvedConfig, port: u16, desktop: bool) -> Result<Self> {
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let host = socket.local_addr()?.to_string();
        let origin = format!("http://{host}");
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let url = format!("{origin}/#{token}");
        let state = Arc::new(Local {
            drafts: Default::default(),
            scope: c.clone(),
            grants: Default::default(),
            app,
            desktop: desktop.then(|| Arc::new(Updates::default())),
            frames: Default::default(),
            host,
            origin,
            authorization: format!("Bearer {token}"),
            shutdown: Default::default(),
        });
        let app = Router::new()
            .route(
                "/",
                get(|| async { Html(include_str!("../ui/index.html")) }),
            )
            .route(
                "/ui.css",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                        include_str!("../ui/ui.css"),
                    )
                }),
            )
            .route(
                "/ui.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        include_str!("../ui/ui.js"),
                    )
                }),
            )
            .route(
                "/drafts.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        include_str!("../ui/drafts.js"),
                    )
                }),
            )
            .route("/embedded/{ticket}", get(frame))
            .route(
                "/companion",
                get(|| async { Html(include_str!("../ui/companion.html")) }),
            )
            .route(
                "/companion.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        include_str!("../ui/companion.js"),
                    )
                }),
            )
            .route("/companion-api", post(companion))
            .route("/api", post(api))
            .layer(DefaultBodyLimit::max(2 << 20))
            .layer(middleware::from_fn_with_state(state.clone(), protect))
            .with_state(state.clone());

        Ok(Self {
            state,
            socket,
            router: app,
            url,
        })
    }
    async fn serve(self, signals: bool) -> Result<()> {
        let stop = self.state.shutdown.clone();
        axum::serve(self.socket, self.router)
            .with_graceful_shutdown(async move {
                tokio::select! {
                    _=stop.cancelled()=>{},
                    _=tokio::signal::ctrl_c(), if signals=>{},
                }
            })
            .await?;
        Ok(())
    }
}

pub(crate) struct DesktopBridge {
    updates: Arc<Updates>,
    url: String,
    stop: tokio_util::sync::CancellationToken,
    task: tokio::task::JoinHandle<Result<()>>,
}

impl DesktopBridge {
    pub async fn listen(app: Workbench) -> Result<Self> {
        let config = app.config()?;
        let server = Endpoint::bind(app, config, 0, true).await?;
        Ok(Self {
            url: server.url.clone(),
            updates: server
                .state
                .desktop
                .clone()
                .context("missing desktop owner")?,
            stop: server.state.shutdown.clone(),
            task: tokio::spawn(server.serve(false)),
        })
    }
    pub fn revision(&self) -> u64 {
        self.updates
            .revision
            .load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn take_focus(&self) -> Option<(Option<String>, Option<String>)> {
        self.updates
            .focus
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
    }
    pub fn online(&self) -> bool {
        !self.stop.is_cancelled() && !self.task.is_finished()
    }
    pub fn announce(&self) -> Result<()> {
        // Only the explicitly requested --web-link pipe can receive the secret.
        println!(
            "{}",
            json!({"url":self.url,"scope":"loopback","owner":"desktop","version":1})
        );
        std::io::stdout().flush()?;
        Ok(())
    }
    pub fn browse(&self, thread: Option<&str>, run: Option<&str>) -> Result<()> {
        let mut link = self.url.clone();
        for (key, id) in [("thread", thread), ("run", run)] {
            if let Some(id) = id.and_then(|v| Uuid::parse_str(v).ok()) {
                link.push_str(&format!("~{key}~{id}"));
            }
        }
        open(&link)
    }
    pub async fn stop(mut self) -> Result<()> {
        self.stop.cancel();
        match tokio::time::timeout(std::time::Duration::from_secs(5), &mut self.task).await {
            Ok(r) => r?,
            Err(_) => {
                self.task.abort();
                Ok(())
            }
        }
    }
}
impl Drop for DesktopBridge {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
pub async fn serve(c: ResolvedConfig, port: u16, manual: bool) -> Result<()> {
    serve_local(c, port, manual, None).await
}
pub async fn serve_local(
    c: ResolvedConfig,
    port: u16,
    manual: bool,
    mut model: Option<codeagent_engine::local_model::Service>,
) -> Result<()> {
    let server = Endpoint::bind(Workbench::new(c.clone()), c, port, false).await?;
    let state = server.state.clone();
    let url = server.url.clone();
    if manual {
        println!("{}", json!({"url":url,"version":1,"scope":"loopback"}));
        std::io::stdout().flush()?;
    } else {
        eprintln!("CodeAgent • 本机工作台已启动。按 Ctrl+C 退出。");
        if let Err(e) = open(&url) {
            eprintln!("{e}\n{url}");
        }
    }
    let handle = state.shutdown.clone();
    let server = server.serve(true);
    tokio::pin!(server);
    let result = if let Some(service) = &mut model {
        tokio::select! {
            done=&mut server=>done,
            reason=service.stopped()=>{
                handle.cancel();
                state.app.shutdown().await;
                let _=server.await;
                return reason;
            }
        }
    } else {
        server.await
    };
    state.app.shutdown().await;
    if let Some(mut service) = model {
        service.stop().await?;
    }
    result
}
