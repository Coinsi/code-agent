//! The shared desktop, terminal, browser and local SDK surface. All paths and
//! permissions are resolved by the engine, never by a renderer.
mod sidebar;
use crate::{
    changes, context, control, extensions, integrations, ledger, live::Hub, local_state::*, memory,
    review, session_ops, tasks, workspace,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Workbench {
    base: ResolvedConfig,
    sidebar: sidebar::Sidebar,
    pub runs: Hub,
    pub terminals: crate::terminals::Pool,
    logins: crate::mcp_auth::Logins,
    calls: crate::mcp_http::Operations,
    transfers: crate::transfer::Pool,
    inference: crate::inference::Pool,
    launched: Arc<Mutex<BTreeMap<String, Value>>>,
}

fn global(c: &ResolvedConfig) -> Result<String> {
    let p = c.home.join("config.toml");
    clean_leaf(&p)?;
    if p.try_exists()? {
        workspace::text_file(&p, 1 << 20)
    } else {
        Ok(String::new())
    }
}
fn state(c: &ResolvedConfig) -> Result<Value> {
    let mut expanded = c.clone();
    if crate::packs::activate(&mut expanded).is_err() {
        expanded = c.clone();
    }
    let cfg = &expanded.config;
    let credential = cfg
        .provider
        .api_key_env
        .as_ref()
        .map(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    let sandbox = if cfg.sandbox.native {
        if crate::native::available_for(c).is_ok() {
            crate::native::mode(c)
        } else {
            "unavailable"
        }
    } else if cfg.sandbox.docker_image.is_some() {
        "docker"
    } else if cfg.sandbox.required {
        "unavailable"
    } else {
        "unisolated"
    };
    let mut roles = json!({});
    for role in [
        "work",
        "plan",
        "review",
        "investigate",
        "compact",
        "fallback",
    ] {
        if let Some(model) = control::model(c, role)? {
            roles[role] = json!(model);
        }
    }
    let mut issues = Vec::new();
    if !cfg.features.engine {
        issues.push("engine_disabled")
    }
    if cfg.provider.base_url.is_none() || cfg.provider.model.is_none() {
        issues.push("provider_not_configured")
    }
    if credential == Some(false) {
        issues.push("credential_missing")
    }
    if sandbox == "unavailable" {
        issues.push("sandbox_unavailable")
    }
    let text = global(c)?;
    let base: toml::Value =
        toml::from_str(&text).map_err(|_| anyhow::anyhow!("invalid configuration"))?;
    let mut user = json!({});
    for section in ["provider", "tools", "features", "sandbox", "web"] {
        if let Some(val) = base.get(section) {
            user[section] = json!(val);
        }
    }
    Ok(
        json!({"version":1,"os":std::env::consts::OS,"product":"CodeAgent","release":env!("CARGO_PKG_VERSION"),"build":codeagent_protocol::build_info(),"workspace":dunce::simplified(&c.cwd),
        "project":c.cwd.file_name().unwrap_or_default().to_string_lossy(),"home":dunce::simplified(&c.home),
        "local_model":c.local_mode.as_ref().map(|l|json!({"fingerprint":l.fingerprint,"device":l.device,"reasoning_budget":l.reasoning_budget,"images":l.images,"edit":l.edit})),
        "workspace_id":digest(c.cwd.as_os_str().as_encoded_bytes()),"profile":c.profile,"provider":cfg.provider,
        "roles":roles,"tools":cfg.tools,"features":cfg.features,"web":cfg.web,"sandbox":cfg.sandbox,"isolation":sandbox,"isolation_policy":crate::isolation::policy(c),"policy":cfg.policy,
        "host_exec":integrations::host(c).is_ok(),"credential_present":credential,"issues":issues,
        "price":ledger::price(c)?,"global":user,"revision":digest(text.as_bytes()),"sources":c.sources,"policy_overrides":c.policy_overrides,
        "mcp":cfg.mcp_servers.iter().map(|(name,server)|json!({"name":name,"tools":server.enabled_tools,
            "transport":if server.url.is_some(){"http"}else{"stdio"},"version":server.protocol_version,
            "apps":server.apps,"sampling":server.sampling,"elicitation":server.elicitation,"tasks":server.tasks,"oauth":server.oauth.is_some()})).collect::<Vec<_>>(),
        "hooks":cfg.hooks.keys().collect::<Vec<_>>()}),
    )
}
/// Only the foreground, local app may update settings. The RPC and remote
/// control surfaces deliberately have no global-config writer.
fn settings(c: &ResolvedConfig, p: &Value) -> Result<Value> {
    ensure!(
        c.local_mode.is_none(),
        "local_mode: restart without local to edit global settings"
    );
    ensure!(
        c.profile.is_none(),
        "profile_active: edit the base configuration without a profile"
    );
    ensure!(
        !c.home.starts_with(&c.cwd),
        "policy_denied: set a product home outside the project"
    );
    let engine = crate::prepare_engine_home(&c.home)?;
    let _lock = lock(&engine, "settings")?;
    let old = global(c)?;
    ensure!(
        p["revision"] == digest(old.as_bytes()),
        "settings_changed: reload settings before saving"
    );
    let mut doc = old
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| anyhow::anyhow!("invalid global configuration"))?;
    let changes = p["changes"].as_object().context("expected changes")?;
    for (name, v) in changes {
        let (section, key) = name.split_once('.').context("use section.key settings")?;
        let item = match name.as_str() {
            "provider.base_url"
            | "provider.model"
            | "provider.api_key_env"
            | "provider.protocol"
            | "tools.execution"
            | "web.search_url"
            | "sandbox.docker_image"
            | "sandbox.wsl_distribution" => {
                let s = v.as_str().context("expected string option")?.trim();
                ensure!(
                    s.len() <= if name == "web.search_url" { 4096 } else { 2048 },
                    "setting too long"
                );
                if name == "provider.api_key_env" {
                    ensure!(
                        !s.starts_with("sk-")
                            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                        "use an environment variable name, never a credential"
                    );
                }
                if name == "provider.base_url" && !s.is_empty() {
                    let u = url::Url::parse(s).context("invalid endpoint")?;
                    ensure!(
                        u.scheme() == "https"
                            || (u.scheme() == "http"
                                && matches!(
                                    u.host_str(),
                                    Some("localhost" | "127.0.0.1" | "[::1]")
                                )),
                        "use HTTPS or a local endpoint"
                    );
                }
                if s.is_empty() {
                    toml_edit::Item::None
                } else {
                    toml_edit::value(s)
                }
            }
            "web.allowed_origins" => {
                let mut origins = toml_edit::Array::new();
                let values = v.as_array().context("expected web origins")?;
                ensure!(values.len() <= 128, "too many web origins");
                for row in values {
                    origins.push(row.as_str().context("expected web origin")?.trim());
                }
                toml_edit::value(origins)
            }
            "web.timeout_ms" | "web.max_bytes" => {
                if v.is_null() {
                    toml_edit::Item::None
                } else {
                    toml_edit::value(v.as_i64().context("invalid web limits")?)
                }
            }
            "provider.context_window" => {
                if v.is_null() {
                    toml_edit::Item::None
                } else {
                    toml_edit::value(v.as_i64().context("invalid context size")?)
                }
            }
            "provider.auto_compact_token_limit" => {
                if v.is_null() {
                    toml_edit::Item::None
                } else {
                    toml_edit::value(
                        v.as_i64()
                            .filter(|n| *n > 0)
                            .context("invalid compaction threshold")?,
                    )
                }
            }
            "provider.max_retries" => {
                if v.is_null() {
                    toml_edit::Item::None
                } else {
                    toml_edit::value(
                        v.as_i64()
                            .filter(|n| (0..=4).contains(n))
                            .context("invalid retry count")?,
                    )
                }
            }
            "provider.stream"
            | "provider.images"
            | "provider.concise_instructions"
            | "provider.llama_plan_direct"
            | "provider.single_system_message" => match v.as_str() {
                Some("") => toml_edit::Item::None,
                Some("true") => toml_edit::value(true),
                Some("false") => toml_edit::value(false),
                _ if v.is_null() => toml_edit::Item::None,
                _ => toml_edit::value(v.as_bool().context("expected boolean option")?),
            },
            "features.worktree_workers"
            | "features.code_mode"
            | "features.claude_rules"
            | "features.cursor_rules"
            | "features.copilot_rules"
            | "features.memory"
            | "features.auto_memory"
            | "features.skills"
            | "features.auto_skills"
            | "features.subagents"
            | "features.patch"
            | "features.exec"
            | "features.read"
            | "features.search"
            | "features.plugins"
            | "features.mcp"
            | "features.hooks"
            | "features.web"
            | "sandbox.required"
            | "sandbox.network"
            | "sandbox.appcontainer"
            | "sandbox.native" => toml_edit::value(v.as_bool().context("expected boolean option")?),
            "tools.approval" if v == "strict" => toml_edit::value("strict"),
            _ => bail!("unsupported setting: {name}"),
        };
        if doc.get(section).is_none() {
            doc[section] = toml_edit::Item::Table(toml_edit::Table::new())
        }
        let table = doc[section].as_table_like_mut().context("expected table")?;
        if item.is_none() {
            table.remove(key);
        } else {
            table.insert(key, item);
        }
    }
    let updated = doc.to_string();
    let temp = tempfile::tempdir_in(&engine)?;
    atomic(&temp.path().join("config.toml"), updated.as_bytes())?;
    if c.home.join("policy.toml").try_exists()? {
        atomic(
            &temp.path().join("policy.toml"),
            &workspace::bytes_file(&c.home.join("policy.toml"), 64 << 10)?,
        )?;
    }
    let candidate = ResolvedConfig::load(Some(temp.path()), &c.cwd, None)?;
    if candidate.config.features.exec
        && !candidate.config.sandbox.required
        && candidate.config.sandbox.docker_image.is_none()
    {
        ensure!(
            candidate.config.sandbox.network
                && candidate.config.tools.execution
                    == codeagent_config::ToolExecution::WorkspaceWrite,
            "unisolated execution requires network and workspace_write"
        );
    }
    if candidate.config.features.auto_skills {
        ensure!(candidate.config.features.skills, "enable skills first");
    }
    if candidate.config.features.auto_memory {
        ensure!(
            candidate.config.features.memory,
            "enable project memory first"
        );
    }
    ensure!(
        global(c)? == old,
        "settings_changed: global settings changed"
    );
    if !old.is_empty() {
        atomic(&engine.join("config.previous.toml"), old.as_bytes())?;
    }
    atomic(&c.home.join("config.toml"), updated.as_bytes())?;
    state(&ResolvedConfig::load(Some(&c.home), &c.cwd, None)?)
}

fn preview(c: &ResolvedConfig, p: &Value) -> Result<Value> {
    read_enabled(c)?;
    let name = argument(p, "path")?;
    let path = workspace::checked_path(&c.cwd, Path::new(name), Some(&c.home))?;
    c.config.policy.check(path.strip_prefix(&c.cwd)?)?;
    let bytes = workspace::bytes_file(&path, 8 << 20)?;
    let hash = digest(&bytes);
    if let Ok(format) = image::guess_format(&bytes) {
        ensure!(
            matches!(
                format,
                image::ImageFormat::Png
                    | image::ImageFormat::Jpeg
                    | image::ImageFormat::Gif
                    | image::ImageFormat::WebP
            ),
            "unsupported image format"
        );
        let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
            .into_dimensions()?;
        ensure!(
            u64::from(width) * u64::from(height) <= 32_000_000,
            "image exceeds decoded pixel limit"
        );
        let mime = format.to_mime_type();
        return Ok(
            json!({"kind":"image","path":name,"sha256":hash,"width":width,"height":height,"mime":mime,"bytes":bytes.len(),"src":format!("data:{mime};base64,{}",STANDARD.encode(&bytes))}),
        );
    }
    ensure!(
        bytes.len() <= workspace::TEXT_LIMIT,
        "invalid_file: larger than 1 MiB, use read_file for paged text"
    );
    let (text, encoding) = workspace::decode(&bytes)?;
    Ok(
        json!({"kind":"text","path":name,"encoding":encoding,"sha256":hash,"bytes":bytes.len(),"lines":text.lines().count(),"text":text}),
    )
}

impl Workbench {
    pub fn new(base: ResolvedConfig) -> Self {
        Self {
            base,
            sidebar: Default::default(),
            runs: Hub::default(),
            terminals: Default::default(),
            logins: Default::default(),
            calls: Default::default(),
            transfers: Default::default(),
            inference: Default::default(),
            launched: Default::default(),
        }
    }
    pub fn config(&self) -> Result<ResolvedConfig> {
        self.base.reload()
    }
    pub async fn shutdown(&self) {
        let _ = self.inference.release().await;
        self.calls.shutdown();
        self.logins.shutdown();
        self.transfers.shutdown().await;
        self.terminals.shutdown().await;
        self.runs.shutdown().await;
    }
    pub async fn call(&self, method: &str, p: &Value) -> Result<Value> {
        if matches!(
            method,
            "run.events"
                | "run.list"
                | "run.cancel"
                | "run.answer"
                | "run.steer"
                | "run.queue"
                | "run.dequeue"
        ) {
            return self.runs.request(&self.base, method, p);
        }
        if matches!(method, "mcp.answer" | "mcp.poll" | "mcp.cancel") {
            return self.calls.request(method, p);
        }
        if method == "model.release" {
            return self.inference.release().await;
        }
        let mut c = self.config()?;
        if matches!(method, "state" | "memory.semantic") || method.starts_with("model.") {
            self.inference.check_config(&c).await?;
        }
        if method.starts_with("mcp.") || method.starts_with("app.") {
            crate::packs::activate(&mut c)?;
        }
        let id = || argument(p, "id");
        match method {
            "state" => state(&c),
            "settings.save" => settings(&c, p),
            "settings.profiles" => Ok(json!(c.profiles()?)),
            "settings.isolation" => {
                crate::isolation::check(&c, Some(argument(p, "revision")?), true).await
            }
            "settings.check" => c.check(p["all"].as_bool().unwrap_or(false)),
            "run.start" => self.runs.request(&c, method, p),
            "session.list" => {
                let hints = self.sidebar.clone();
                let params = p.clone();
                tokio::task::spawn_blocking(move || hints.query(&c, &params)).await?
            }
            "session.context" => {
                let id = id()?.to_owned();
                tokio::task::spawn_blocking(move || crate::window::inspect(&c, &id)).await?
            }
            "session.brief" => crate::brief::inspect(&c, id()?),
            "session.brief.save" => crate::brief::save_user(&c, id()?, &p["value"]),
            "session.history" => {
                let params = p.clone();
                tokio::task::spawn_blocking(move || {
                    session_ops::pages::history(&c, argument(&params, "id")?, &params)
                })
                .await?
            }
            "session.bundle" => {
                let target = id()?.to_owned();
                let images = p["include_images"] == true;
                tokio::task::spawn_blocking(move || {
                    crate::recovery::portable::export(&c, &target, images)
                })
                .await?
            }
            "session.diagnostics" => crate::recovery::diagnostic(&c, id()?),
            "session.snapshot" => crate::recovery::snapshot(&c, id()?).await,
            "session.snapshots" => crate::recovery::available(&c),
            "session.recover" => {
                crate::recovery::recover(
                    &c,
                    id()?,
                    p["apply"] == true,
                    p["expected_sha256"].as_str(),
                )
                .await
            }
            "session.import" | "session.import-preview" => {
                let v = p["bundle"].clone();
                let preview = method == "session.import-preview";
                tokio::task::spawn_blocking(move || {
                    if preview {
                        session_ops::inspect_bundle(&v)
                    } else {
                        crate::recovery::import(&c, &v)
                    }
                })
                .await?
            }
            "session.imported" => crate::recovery::imported(&c, id()?),
            "model.list" => Ok(json!(crate::inference::list(&c)?)),
            "model.clear" => {
                self.inference.release().await?;
                crate::inference::clear(&c, argument(p, "model")?)
            }
            "model.search" => {
                crate::inference::embedding(
                    &c,
                    argument(p, "model")?,
                    argument(p, "query")?,
                    &serde_json::from_value::<Vec<PathBuf>>(p["files"].clone())?,
                    p["limit"].as_u64().unwrap_or(5).try_into()?,
                    Some(&self.inference),
                )
                .await
            }
            "model.speech" => {
                crate::inference::speech(
                    &c,
                    argument(p, "model")?,
                    Path::new(argument(p, "path")?),
                    p["language"].as_str(),
                    p["sha256"].as_str(),
                    Some(&self.inference),
                )
                .await
            }
            "integration.transform" => {
                integrations::transform(&c, argument(p, "name")?, Path::new(argument(p, "path")?))
                    .await
            }
            "language.list" => crate::language::list(&c),
            "language.query" => {
                crate::language::query(&c, serde_json::from_value(p.clone())?, false, false, None)
                    .await
            }
            "workflow.run" => {
                crate::workflow::run(
                    &c,
                    crate::workflow::Start {
                        path: argument(p, "path")?.into(),
                        expected: p["scope_sha256"].as_str().map(String::from),
                        seconds: p["seconds"].as_u64().unwrap_or(30),
                    },
                    tokio_util::sync::CancellationToken::new(),
                )
                .await
            }
            "workflow.list" => crate::workflow::list(&c),
            "workflow.cancel" => crate::workflow::cancel(&c, id()?),
            "workflow.status" => crate::workflow::status(&c, id()?),
            method @ ("transfer.available" | "transfer.preview" | "transfer.start"
            | "transfer.status" | "transfer.list" | "transfer.cancel") => {
                let method = method.to_owned();
                let transfers = self.transfers.clone();
                let p = p.clone();
                tokio::task::spawn_blocking(move || match method.as_str() {
                    "transfer.available" => crate::transfer::available(&c, argument(&p, "kind")?),
                    "transfer.preview" => crate::transfer::preview(&c, &serde_json::from_value(p)?),
                    "transfer.start" => transfers.start(
                        c,
                        serde_json::from_value(p["request"].clone())?,
                        argument(&p, "scope_sha256")?,
                    ),
                    "transfer.status" => crate::transfer::status(&c, argument(&p, "id")?),
                    "transfer.list" => crate::transfer::list(&c),
                    _ => crate::transfer::cancel(&c, argument(&p, "id")?),
                })
                .await?
            }
            "browser.list" => Ok(json!(crate::browser::list(&c)?)),
            "browser.preview" => {
                crate::browser::preview(&c, argument(p, "host")?, Path::new(argument(p, "path")?))
            }
            "browser.run" => {
                crate::browser::run(
                    &c,
                    argument(p, "host")?,
                    Path::new(argument(p, "path")?),
                    argument(p, "sha256")?,
                )
                .await
            }
            "artifact.list" => crate::artifacts::list(&c),
            "artifact.archive" => crate::artifacts::archive(
                &c,
                Path::new(argument(p, "path")?),
                p["expected_sha256"].as_str(),
            ),
            "artifact.page" => crate::artifacts::page(
                &c,
                id()?,
                p["offset"].as_u64().unwrap_or(0).try_into()?,
                262144,
            ),
            "artifact.pin" => crate::artifacts::pin(
                &c,
                id()?,
                p["pin"].as_bool().context("pin must be boolean")?,
            ),
            "artifact.cleanup" => crate::artifacts::cleanup(
                &c,
                p["days"].as_u64().unwrap_or(30).try_into()?,
                p["revision"].as_str(),
            ),
            "session.rename" | "session.archive" | "session.restore" => {
                session_ops::manage(&c, &method[8..], id()?, p["title"].as_str().unwrap_or(""))
            }
            "trace.acknowledge" => {
                ledger::acknowledge(&c, id()?, argument(p, "event_id")?, argument(p, "outcome")?)
            }
            "trace" => ledger::replay(&c, id()?, p["after"].as_u64().unwrap_or(0), 200),
            "stats" => ledger::summary(&c),
            "audit.policy" => crate::audit::effective(&c),
            "audit.key" => crate::audit::status(&c, p["create"] == true),
            "audit.export" => {
                let id = p["thread"].as_str().map(str::to_owned);
                let after = p["after"].as_u64().unwrap_or(0);
                tokio::task::spawn_blocking(move || crate::audit::export(&c, id.as_deref(), after))
                    .await?
            }
            "process.list" => crate::executions::list(&c),
            "process.start" => {
                crate::executions::launch(&c, &serde_json::from_value(p.clone())?, true).await
            }
            "process.status" => crate::executions::status(&c, id()?),
            "process.cancel" => crate::executions::cancel(&c, id()?),
            "check.list" => crate::executions::checks(&c),
            "check.latest" => crate::executions::latest(&c),
            "check.run" => {
                crate::executions::verify(
                    &c,
                    &serde_json::from_value::<Vec<String>>(p["names"].clone())?,
                    p["retries"].as_u64().unwrap_or(0).try_into()?,
                    p["fail_fast"] == true,
                )
                .await
            }
            "files" | "grep" => Ok(serde_json::from_str(&workspace::execute(
                &c,
                if method == "files" {
                    "list_dir"
                } else {
                    "search_files"
                },
                p,
            )?)?),
            "preview" => preview(&c, p),
            "diff" => {
                let scope = serde_json::from_value::<review::Scope>(p.clone())?;
                tokio::task::spawn_blocking(move || {
                    review::snapshot(&c, &scope).map(|s| s.preview())
                })
                .await?
            }
            // Branch metadata is optional on ordinary (non-Git) folders.
            "git.summary" => Ok(review::inspect(&c, "info", None)
                .ok()
                .and_then(|v| {
                    v["branch"]
                        .as_str()
                        .or(v["head"].as_str())
                        .map(|s| json!(s))
                })
                .unwrap_or(Value::Null)),
            "git.info" | "git.log" | "git.blame" => {
                review::inspect(&c, &method[4..], p["path"].as_str())
            }
            "edit" => changes::edit(&c, p),
            "patch.preview" => changes::patch::review(&c, argument(p, "input")?, None),
            "patch.apply" => {
                changes::patch::review(&c, argument(p, "input")?, Some(argument(p, "approve")?))
            }
            "checkpoints" => changes::inspect(&c, p["id"].as_str()),
            "rewind" => changes::undo(&c, id()?),
            "rules" => {
                let targets = p
                    .get("paths")
                    .map(|v| serde_json::from_value::<Vec<PathBuf>>(v.clone()))
                    .transpose()?
                    .unwrap_or_default();
                Ok(json!(context::rules_for(&c, &targets)?))
            }
            "skill.preview" => crate::skill_match::preview(&c, argument(p, "prompt")?),
            "skills" => Ok(json!(
                context::skills(&c)?.into_values().collect::<Vec<_>>()
            )),
            "plugins" => Ok(json!(extensions::plugins(&c)?)),
            "extensions.diagnose" => crate::packs::diagnostics(&c),
            "package.catalog" => crate::packs::sources::catalog(&c),
            "package" => {
                let op = argument(p, "action")?;
                if p["commit"].is_string() || p["catalog"].is_string() {
                    return crate::packs::sources::sourced(
                        &c,
                        op,
                        p["name"].as_str().unwrap_or(""),
                        p["source"].as_str().map(Path::new),
                        p["commit"].as_str(),
                        p["catalog"].as_str(),
                        p["approve"].as_str(),
                    )
                    .await;
                }
                if op == "retained" {
                    return crate::packs::retained(&c);
                }
                if op == "purge" {
                    return crate::packs::purge(&c, argument(p, "name")?, p["approve"].as_str());
                }
                let sha = if matches!(op, "install" | "upgrade") {
                    Some(argument(p, "sha256")?)
                } else {
                    None
                };
                crate::packs::command_checked(
                    &c,
                    op,
                    p["name"].as_str().unwrap_or(""),
                    p["source"].as_str().map(Path::new),
                    sha,
                )
            }
            "memory.semantic" => memory::semantic_search(&c, p, Some(&self.inference)).await,
            "memory.list" => Ok(json!(memory::list(&c)?)),
            "memory.inspect" => memory::inspect(&c),
            "memory.backup"
            | "memory.backups"
            | "memory.migrate"
            | "memory.restore"
            | "memory.remove-backup" => memory::backups::manage(
                &c,
                method.trim_start_matches("memory."),
                p["id"].as_str(),
                p["approve"].as_str(),
            ),
            "memory.search" => Ok(serde_json::from_str(&memory::recall(&c, p)?)?),
            "memory.set" | "memory.forget" => {
                memory::compare_update(&c, p, method == "memory.forget")?;
                Ok(json!(memory::list(&c)?))
            }
            "job.list" => tasks::list(&c),
            "job.preview" => tasks::preview(
                &c,
                serde_json::from_value(p["plan"].clone())?,
                p["due_utc"].as_i64().unwrap_or(0),
            ),
            "job.inbox" => tasks::inbox(&c),
            "job.create" => tasks::create(
                &c,
                serde_json::from_value(p["plan"].clone())?,
                p["due_utc"].as_i64().unwrap_or(0),
                p["approve"].as_str(),
            ),
            "job.run" => {
                let id = id()?.to_owned();
                let state = self.launched.clone();
                let hub = self.runs.clone();
                tasks::manage(&c, &id, "status", None).await?;
                {
                    let mut map = state.lock().unwrap_or_else(|p| p.into_inner());
                    ensure!(
                        map.get(&id).is_none_or(|v| v["status"] != "running"),
                        "job already running"
                    );
                    map.insert(id.clone(), json!({"status":"running"}));
                }
                tokio::spawn(async move {
                    let result = tasks::drive(&c, &id, hub, true)
                        .await
                        .unwrap_or_else(|e| json!({"status":"failed","error":format!("{e:#}")}));
                    let summary = json!({"status":result["status"],"error":result["error"]});
                    state
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(id, summary);
                });
                Ok(json!({"status":"running"}))
            }
            "job.scope" | "job.status" | "job.ack" | "job.pause" | "job.resume" | "job.cancel"
            | "job.authorize" | "job.retry" | "job.reconcile" | "job.message" => {
                let mut v = tasks::manage(
                    &c,
                    id()?,
                    &method[4..],
                    if method == "job.authorize" {
                        p["approve"].as_str()
                    } else {
                        p["text"].as_str()
                    },
                )
                .await?;
                v["worker"] = json!(
                    self.launched
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .get(id()?)
                );
                Ok(v)
            }
            "terminal.start" | "terminal.events" | "terminal.input" | "terminal.resize"
            | "terminal.stop" | "terminal.list" => self.terminals.call(&c, method, p).await,
            "price.set" => ledger::set_price(
                &c,
                argument(p, "model")?,
                serde_json::from_value(p["rates"].clone())?,
            ),
            "route" => {
                control::route(&c, argument(p, "model")?, argument(p, "role")?)?;
                state(&c)
            }
            "pull.receipts" => crate::git_ops::pulls::receipts(&c),
            "pull.list" => crate::git_ops::pulls::list(&c),
            "pull.preview" => {
                crate::git_ops::pulls::preview(&c, &serde_json::from_value(p["proposal"].clone())?)
            }
            "pull.create" => {
                crate::git_ops::pulls::create(
                    &c,
                    &serde_json::from_value(p["proposal"].clone())?,
                    id()?,
                )
                .await
            }
            "pull.status" => crate::git_ops::pulls::status(&c, id()?),
            "pull.reconcile" => crate::git_ops::pulls::reconcile(&c, id()?).await,
            "worktree" => {
                let op = argument(p, "action")?;
                if op == "merge" {
                    argument(p, "value")
                        .context("trusted verification required for workbench merge")?;
                }
                crate::git_ops::command_reviewed(
                    &c,
                    op,
                    p["name"].as_str().unwrap_or_default(),
                    p["value"].as_str(),
                    p["revision"].as_str(),
                )
                .await
            }
            "app.open" | "app.call" => {
                crate::mcp_http::application(&c, p, method == "app.call").await
            }
            "mcp.health" => {
                crate::mcp_http::inspect(&c, argument(p, "server")?, "health", json!({}), false, 10)
                    .await
            }
            "mcp.start" => self.calls.start(c, p),
            "mcp.auth" => crate::mcp_auth::status(&c, argument(p, "server")?),
            "mcp.login" => self.logins.begin(&c, argument(p, "server")?).await,
            "mcp.pending" | "mcp.cancel_login" => self
                .logins
                .poll(argument(p, "id")?, method == "mcp.cancel_login"),
            "mcp.logout" => crate::mcp_auth::logout(&c, argument(p, "server")?),
            _ => bail!("method_not_found"),
        }
    }
}
