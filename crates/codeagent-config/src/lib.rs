//! Product configuration, independent of Codex and Claude user state.
//!
//! Loading is read-only and never resolves credential references. Trusted global
//! configuration can opt into supported capabilities; project layers may only
//! narrow the resulting security ceiling. These settings are policy inputs, not
//! proof that an execution backend supplies a functioning sandbox.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
mod policy;
pub use policy::Policy;
pub const AVAILABLE_FEATURES: &[&str] = &[
    "engine",
    "read",
    "search",
    "patch",
    "exec",
    "skills",
    "mcp",
    "subagents",
    "worktree_workers",
    "code_mode",
    "memory",
    "auto_memory",
    "auto_skills",
    "claude_rules",
    "cursor_rules",
    "copilot_rules",
    "hooks",
    "plugins",
    "web",
];
pub const UNAVAILABLE_FEATURES: &[&str] = &[];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub provider: ProviderConfig,
    pub sandbox: SandboxConfig,
    pub tools: ToolConfig,
    pub features: FeatureConfig,
    pub mcp_servers: BTreeMap<String, McpServer>,
    pub hooks: BTreeMap<String, Vec<Hook>>,
    pub web: WebConfig,
    #[serde(default)]
    pub policy: Policy,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            provider: ProviderConfig::default(),
            sandbox: SandboxConfig::default(),
            tools: ToolConfig::default(),
            features: FeatureConfig::default(),
            mcp_servers: BTreeMap::new(),
            hooks: BTreeMap::new(),
            web: WebConfig::default(),
            policy: Policy::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub protocol: ProviderProtocol,
    pub model: Option<String>,
    pub base_url: Option<String>,
    /// Optional threshold for summarizing a conversation within the model's context window.
    pub auto_compact_token_limit: Option<i64>,
    pub context_window: Option<i64>,
    pub concise_instructions: Option<bool>,
    /// Local Responses server with a single leading system message template.
    pub single_system_message: Option<bool>,
    /// Request a direct answer after tools in planning mode on an opt-in, loopback llama.cpp server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub llama_plan_direct: Option<bool>,
    /// Upper bound on pre-stream retries (HTTP 429/502/503/504 only). Default: none.
    #[serde(default)]
    pub max_retries: Option<u8>,
    /// Use streaming requests on protocol adapters. Responses always streams.
    #[serde(default)]
    pub stream: Option<bool>,
    /// Explicit endpoint capability. Unset consults the selected model's bundled metadata.
    #[serde(default)]
    pub images: Option<bool>,
    /// The name of an environment variable. Its value is never read here.
    pub api_key_env: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderProtocol {
    #[default]
    Responses,
    ChatCompletions,
    AnthropicMessages,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SandboxConfig {
    #[serde(default)]
    pub native: bool,
    /// Offline Windows cmd.exe with disposable read-only workspace input.
    #[serde(default, skip_serializing_if = "is_off")]
    pub appcontainer: bool,
    /// Named, administrator-installed WSL distribution. Never select the default implicitly.
    pub wsl_distribution: Option<String>,
    pub required: bool,
    pub network: bool,
    pub docker_image: Option<String>,
}

fn is_off(value: &bool) -> bool {
    !*value
}
impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            native: false,
            appcontainer: false,
            wsl_distribution: None,
            required: true,
            network: false,
            docker_image: None,
        }
    }
}

/// OAuth for a pre-registered public native client. Secrets are never configuration values.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct McpOauth {
    pub issuer: String,
    pub client_id: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// A trusted MCP server. Only the named tools may be exposed.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    #[serde(default)]
    pub command: PathBuf,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub bearer_token_env: Option<String>,
    #[serde(default)]
    pub oauth: Option<McpOauth>,
    #[serde(default)]
    pub tasks: bool,
    #[serde(default)]
    pub elicitation: bool,
    #[serde(default)]
    pub sampling: bool,
    /// Inline, opaque-origin MCP App views in the foreground workspace only.
    #[serde(default)]
    pub apps: bool,
    #[serde(default)]
    pub protocol_version: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    pub enabled_tools: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WebConfig {
    pub search_url: Option<String>,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ToolConfig {
    pub execution: ToolExecution,
    pub approval: ApprovalPolicy,
}

/// Permission ceiling; this does not itself grant approval to an action.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecution {
    #[default]
    Disabled,
    ReadOnly,
    WorkspaceWrite,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalPolicy {
    #[default]
    Strict,
    /// Explicit trusted-global opt-in. This never disables sandbox requirements
    /// or raises the separate execution and feature permission ceilings.
    Never,
}

pub type ApprovalMode = ApprovalPolicy;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FeatureConfig {
    pub engine: bool,
    pub read: bool,
    pub search: bool,
    pub patch: bool,
    pub exec: bool,
    pub mcp: bool,
    pub hooks: bool,
    pub plugins: bool,
    pub subagents: bool,
    #[serde(default)]
    pub worktree_workers: bool,
    #[serde(default)]
    pub code_mode: bool,
    pub skills: bool,
    #[serde(default)]
    pub memory: bool,
    #[serde(default)]
    pub auto_memory: bool,
    pub auto_skills: bool,
    #[serde(default = "enabled_by_default")]
    pub claude_rules: bool,
    #[serde(default = "enabled_by_default")]
    pub cursor_rules: bool,
    #[serde(default = "enabled_by_default")]
    pub copilot_rules: bool,
    #[serde(default)]
    pub web: bool,
}

fn enabled_by_default() -> bool {
    true
}
impl Default for FeatureConfig {
    fn default() -> Self {
        Self {
            engine: true,
            read: true,
            search: true,
            patch: false,
            exec: false,
            mcp: false,
            hooks: false,
            plugins: false,
            subagents: false,
            worktree_workers: false,
            code_mode: false,
            skills: false,
            memory: false,
            auto_memory: false,
            auto_skills: false,
            claude_rules: true,
            cursor_rules: true,
            copilot_rules: true,
            web: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ConfigSource {
    Default,
    Cli,
    Environment {
        variable: String,
    },
    Global {
        path: PathBuf,
        profile: Option<String>,
    },
    Policy {
        files: Vec<PathBuf>,
    },
    Project {
        path: PathBuf,
        profile: Option<String>,
    },
}

/// Last writer for every resolved field, including unchanged explicit values.
pub type ConfigSources = BTreeMap<String, ConfigSource>;

/// A foreground-only provider. Its one-use service token is intentionally
/// outside Config and never part of config explain, snapshots or child envs.
#[derive(Clone)]
pub struct LocalMode {
    pub port: u16,
    pub model: String,
    pub fingerprint: String,
    pub context: i64,
    pub reasoning_budget: u32,
    pub images: bool,
    pub edit: bool,
    pub device: String,
    token: std::sync::Arc<str>,
    online: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl LocalMode {
    pub fn new(port: u16, model: String, fingerprint: String, token: String) -> Self {
        Self {
            port,
            model,
            fingerprint,
            context: 16384,
            reasoning_budget: 0,
            images: false,
            edit: false,
            device: "CPU".into(),
            token: token.into(),
            online: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }
    pub fn closed(&self) -> bool {
        !self.online.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn retire(&self) {
        self.online
            .store(false, std::sync::atomic::Ordering::Release);
    }
    pub fn token_for(&self, base: &str) -> Result<String> {
        if self.closed() {
            bail!("local_model_exited: restart the local workspace");
        }
        if base != self.base() {
            bail!("local provider identity changed");
        }
        Ok(self.token.to_string())
    }
    fn base(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }
}
impl std::fmt::Debug for LocalMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalMode")
            .field("model", &self.model)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ResolvedConfig {
    pub home: PathBuf,
    pub cwd: PathBuf,
    pub profile: Option<String>,
    pub config: Config,
    pub sources: ConfigSources,
    pub loaded_files: Vec<PathBuf>,
    /// Only permission fields changed by the combined policy. Never includes provider or hook data.
    pub policy_overrides: BTreeMap<String, serde_json::Value>,
    #[serde(skip)]
    pub local_mode: Option<LocalMode>,
}

/// Shape of the editable TOML. Schema users still need resolution to check trust boundaries.
pub const DOCUMENT_SCHEMA: &str = include_str!("../../../config.schema.json");

#[derive(Debug, Default, Serialize)]
pub struct ProfileEntry {
    pub global: bool,
    pub project: bool,
    pub active: bool,
}

impl ResolvedConfig {
    /// Report names and origins without exposing credentials or starting a provider.
    pub fn profiles(&self) -> Result<BTreeMap<String, ProfileEntry>> {
        let mut rows = BTreeMap::<String, ProfileEntry>::new();
        for (path, project) in [
            (self.home.join("config.toml"), false),
            (self.cwd.join(".codeagent").join("config.toml"), true),
        ] {
            if let Some(d) = read_document(&path)? {
                for name in d.profiles.keys() {
                    let row = rows.entry(name.clone()).or_default();
                    row.project |= project;
                    row.global |= !project;
                    row.active = self.profile.as_ref() == Some(name);
                }
            }
        }
        Ok(rows)
    }

    /// Validate inactive profiles at the same ceiling as the running product.
    /// No token values or trusted command arguments are included.
    pub fn check(&self, all: bool) -> Result<serde_json::Value> {
        let mut selected = vec![self.profile.clone()];
        if all {
            if self.profile.is_some() {
                selected.push(None)
            }
            for name in self.profiles()?.into_keys() {
                if self.profile.as_ref() != Some(&name) {
                    selected.push(Some(name))
                }
            }
        }
        let mut rows = Vec::new();
        for name in selected {
            let current;
            let c = if self.profile == name {
                self
            } else {
                current = Self::load(Some(&self.home), &self.cwd, name.as_deref()).with_context(
                    || {
                        format!(
                            "invalid_configuration: profile {}",
                            name.as_deref().unwrap_or("(default)")
                        )
                    },
                )?;
                &current
            };
            let cfg = &c.config;
            let mut warnings = Vec::<&str>::new();
            if cfg.provider.model.is_none() || cfg.provider.base_url.is_none() {
                warnings.push("provider_not_configured");
            }
            if !c.policy_overrides.is_empty() {
                warnings.push("policy_restricted");
            }
            if cfg.features.auto_memory && !cfg.features.memory {
                warnings.push("memory_disabled")
            }
            if cfg.features.auto_skills && !cfg.features.skills {
                warnings.push("skills_disabled")
            }
            if cfg.features.worktree_workers
                && !(cfg.features.subagents && cfg.features.patch && cfg.features.exec)
            {
                warnings.push("worktree_dependencies_disabled")
            }
            if cfg.sandbox.required && !cfg.sandbox.native && cfg.sandbox.docker_image.is_none() {
                warnings.push("sandbox_not_selected")
            }
            if cfg.features.exec && !cfg.sandbox.required && cfg.sandbox.docker_image.is_none() {
                warnings.push("host_execution_requested");
            }
            if cfg.features.patch && cfg.tools.execution != ToolExecution::WorkspaceWrite {
                warnings.push("edit_permission_missing");
            }
            rows.push(json!({"profile":name,"provider":cfg.provider.protocol,"execution":cfg.tools.execution,
              "approval":cfg.tools.approval,"sandbox_required":cfg.sandbox.required,"warnings":warnings,"policy_overrides":c.policy_overrides}));
        }
        Ok(
            json!({"status":"valid","schema_version":CONFIG_SCHEMA_VERSION,"files":self.loaded_files,
            "profiles":rows,"connectivity_checked":false,"runtime_checked":false}),
        )
    }
}

impl ResolvedConfig {
    /// Load global config, its selected profile, the exact cwd project config,
    /// then its selected profile. No ancestor search, directory creation, model
    /// request, credential lookup or other-product configuration read occurs.
    pub fn load(home_override: Option<&Path>, cwd: &Path, profile: Option<&str>) -> Result<Self> {
        Self::resolve(home_override, cwd, profile, None)
    }
    pub fn local(home: Option<&Path>, cwd: &Path, options: LocalMode) -> Result<Self> {
        Self::resolve(home, cwd, None, Some(options))
    }
    pub fn reload(&self) -> Result<Self> {
        Self::resolve(
            Some(&self.home),
            &self.cwd,
            self.profile.as_deref(),
            self.local_mode.clone(),
        )
    }
    fn apply_local(&mut self, local: &LocalMode) -> Result<()> {
        if local.port == 0
            || !(4096..=131072).contains(&local.context)
            || local.fingerprint.len() != 64
            || !local.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            || local.token.len() < 32
        {
            bail!("invalid local provider");
        }
        let c = &mut self.config;
        c.provider = ProviderConfig {
            protocol: ProviderProtocol::ChatCompletions,
            model: Some(local.model.clone()),
            base_url: Some(local.base()),
            context_window: Some(local.context),
            auto_compact_token_limit: Some(local.context * 7 / 10),
            concise_instructions: Some(true),
            llama_plan_direct: (local.reasoning_budget > 0).then_some(true),
            images: Some(local.images),
            stream: Some(true),
            ..ProviderConfig::default()
        };
        for (key, val) in &mut self.sources {
            if key.starts_with("provider.") {
                *val = ConfigSource::Cli
            }
        }
        // Use CLI defaults only for absent ceilings. A saved read-only mode,
        // explicit disabled feature or sandbox requirement is never weakened.
        let ceiling = if local.edit {
            ToolExecution::WorkspaceWrite
        } else {
            ToolExecution::ReadOnly
        };
        if matches!(
            self.sources.get("tools.execution"),
            Some(ConfigSource::Default) | None
        ) || c.tools.execution > ceiling
        {
            c.tools.execution = ceiling;
            self.sources
                .insert("tools.execution".into(), ConfigSource::Cli);
        }
        if matches!(
            self.sources.get("sandbox.required"),
            Some(ConfigSource::Default) | None
        ) && !c.sandbox.native
            && c.sandbox.docker_image.is_none()
        {
            c.sandbox.required = false;
            self.sources
                .insert("sandbox.required".into(), ConfigSource::Cli);
        }
        c.tools.approval = ApprovalPolicy::Strict;
        c.sandbox.network = false;
        for key in ["tools.approval", "sandbox.network"] {
            self.sources.insert(key.into(), ConfigSource::Cli);
        }
        let patch = local.edit
            && (c.features.patch
                || matches!(
                    self.sources.get("features.patch"),
                    Some(ConfigSource::Default) | None
                ));
        c.features.patch = patch;
        if patch || !local.edit {
            self.sources
                .insert("features.patch".into(), ConfigSource::Cli);
        }
        macro_rules! off{
            ($($k:ident),+)=>{$(
                c.features.$k=false;
                self.sources.insert(concat!("features.",stringify!($k)).into(),ConfigSource::Cli);
            )+};
        }
        off!(
            exec,
            mcp,
            hooks,
            web,
            plugins,
            worktree_workers,
            auto_memory
        );
        c.mcp_servers.clear();
        c.hooks.clear();
        Ok(())
    }
    fn resolve(
        home_override: Option<&Path>,
        cwd: &Path,
        profile: Option<&str>,
        local_mode: Option<LocalMode>,
    ) -> Result<Self> {
        let cwd = fs::canonicalize(cwd)
            .with_context(|| format!("cannot resolve working directory {}", cwd.display()))?;
        if !cwd.is_dir() {
            bail!("working directory is not a directory: {}", cwd.display());
        }
        let (home, home_source) = resolve_home(home_override, &cwd)?;
        let profile = profile.map(str::to_owned);
        if let Some(name) = &profile {
            validate_profile_name(name)?;
        }
        let config = Config::default();
        let mut sources = ConfigSources::new();
        insert_leaf_sources("", &serde_json::to_value(&config)?, &mut sources);
        sources.insert("home".into(), home_source);
        sources.insert("cwd".into(), ConfigSource::Cli);
        sources.insert(
            "profile".into(),
            if profile.is_some() {
                ConfigSource::Cli
            } else {
                ConfigSource::Default
            },
        );
        let mut resolved = Self {
            home,
            cwd,
            profile,
            config,
            sources,
            loaded_files: vec![],
            policy_overrides: BTreeMap::new(),
            local_mode: local_mode.clone(),
        };
        let global_path = resolved.home.join("config.toml");
        let project_path = resolved.cwd.join(".codeagent").join("config.toml");
        let global = read_document(&global_path)?;
        let project = read_document(&project_path)?;
        let mut profile_found = resolved.profile.is_none();
        for (document, path, project_layer) in
            [(global, global_path, false), (project, project_path, true)]
        {
            if project_layer {
                if let Some(local) = &local_mode {
                    resolved.apply_local(local)?;
                }
            }
            let Some(document) = document else { continue };
            resolved.loaded_files.push(path.clone());
            let source = layer_source(&path, None, project_layer);
            resolved.apply(&document.base, source, project_layer)?;
            if let Some(name) = resolved.profile.clone() {
                if let Some(layer) = document.profiles.get(&name) {
                    profile_found = true;
                    resolved.apply(
                        layer,
                        layer_source(&path, Some(name), project_layer),
                        project_layer,
                    )?;
                }
            }
        }
        if !profile_found {
            bail!("profile_not_found: selected profile was not found in global or project configuration");
        }
        if let Some(local) = &local_mode {
            if resolved.config.provider.model.as_ref() != Some(&local.model) {
                bail!("project configuration cannot redirect a managed local model");
            }
            if resolved.config.tools.execution < ToolExecution::WorkspaceWrite
                || !resolved.config.features.read
            {
                resolved.config.features.patch = false;
            }
        }
        let mut combined = None::<Policy>;
        let mut policy_files = Vec::new();
        for (kind, policy_path) in [
            ("user", resolved.home.join("policy.toml")),
            ("system", policy::system_file()?),
        ] {
            if let Some(policy) = Policy::load(&policy_path)? {
                if fs::canonicalize(&policy_path)?.starts_with(&resolved.cwd) {
                    bail!("policy_denied: managed policy must be outside the workspace");
                }
                combined = Some(match combined {
                    Some(current) => current.intersect(policy)?,
                    None => policy,
                });
                resolved.sources.insert(
                    format!("policy.{kind}"),
                    layer_source(&policy_path, None, false),
                );
                policy_files.push(policy_path.clone());
                resolved.loaded_files.push(policy_path);
            }
        }
        if let Some(policy) = combined {
            let source = ConfigSource::Policy {
                files: policy_files,
            };
            // Keep the combined policy authoritative even when both layers limit a field.
            let snapshot = |c: &Config| {
                json!({
                    "features":c.features,
                    "tools":{"execution":c.tools.execution,"approval":c.tools.approval},
                    "sandbox":{"network":c.sandbox.network,"required":c.sandbox.required}
                })
            };
            let requested = snapshot(&resolved.config);
            resolved.sources.insert("policy".into(), source.clone());
            if policy.require_approval {
                resolved.config.tools.approval = ApprovalPolicy::Strict;
                resolved
                    .sources
                    .insert("tools.approval".into(), source.clone());
            }
            if let Some(execution) = policy.max_execution {
                if resolved.config.tools.execution > execution {
                    resolved.config.tools.execution = execution;
                    resolved
                        .sources
                        .insert("tools.execution".into(), source.clone());
                }
            }
            if policy.require_sandbox {
                resolved.config.sandbox.required = true;
                resolved
                    .sources
                    .insert("sandbox.required".into(), source.clone());
            }
            if !policy.allow_network {
                resolved.config.sandbox.network = false;
                resolved
                    .sources
                    .insert("sandbox.network".into(), source.clone());
            }
            if !policy.provider_origins.is_empty() {
                if let Some(base) = &resolved.config.provider.base_url {
                    let origin = url::Url::parse(base)?.origin().ascii_serialization();
                    if !policy.provider_origins.contains(&origin) {
                        bail!("policy_denied: configured provider origin is not allowed");
                    }
                }
            }
            policy.apply(&mut resolved.config);
            let effective = snapshot(&resolved.config);
            for (group, fields) in [
                ("features", AVAILABLE_FEATURES),
                ("tools", &["execution", "approval"][..]),
                ("sandbox", &["required", "network"][..]),
            ] {
                for &name in fields {
                    let before = &requested[group][name];
                    let after = &effective[group][name];
                    if before != after {
                        let key = format!("{group}.{name}");
                        resolved.sources.insert(key.clone(), source.clone());
                        resolved
                            .policy_overrides
                            .insert(key, json!({"requested":before,"effective":after}));
                    }
                }
            }
            resolved.config.policy = policy;
        }
        if resolved
            .config
            .provider
            .context_window
            .zip(resolved.config.provider.auto_compact_token_limit)
            .is_some_and(|(window, limit)| limit > window * 9 / 10)
        {
            bail!(
                "provider.auto_compact_token_limit must be at most 90% of provider.context_window"
            );
        }
        let provider = &resolved.config.provider;
        if provider.llama_plan_direct == Some(true)
            && (provider.protocol != ProviderProtocol::ChatCompletions
                || !provider
                    .base_url
                    .as_deref()
                    .and_then(|s| url::Url::parse(s).ok())
                    .is_some_and(|uri| matches!(uri.host_str(), Some("127.0.0.1" | "[::1]"))))
        {
            bail!("provider.llama_plan_direct requires a loopback IP and chat_completions");
        }
        if resolved.config.sandbox.native
            && (!resolved.config.sandbox.required || resolved.config.sandbox.docker_image.is_some())
        {
            bail!("native sandbox requires sandbox.required and no Docker image");
        }
        if resolved.config.sandbox.appcontainer
            && (!cfg!(windows)
                || !resolved.config.sandbox.native
                || resolved.config.sandbox.network
                || resolved.config.sandbox.wsl_distribution.is_some())
        {
            bail!("sandbox.appcontainer requires Windows native isolation with network off and no WSL distribution");
        }
        if let Some(name) = &resolved.config.sandbox.wsl_distribution {
            if !resolved.config.sandbox.native || !cfg!(windows) {
                bail!("sandbox.wsl_distribution requires native isolation on Windows");
            }
            if name.len() > 100
                || !name
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                bail!("invalid sandbox.wsl_distribution");
            }
        }
        Ok(resolved)
    }

    /// Safe to show without API credentials: only environment variable names
    /// are present. Literal credentials are not part of the accepted schema.
    pub fn explain_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("cannot serialize configuration explanation")
    }

    fn apply(&mut self, layer: &ConfigLayer, source: ConfigSource, project: bool) -> Result<()> {
        if let Some(version) = layer.schema_version {
            if version != CONFIG_SCHEMA_VERSION {
                bail!("unsupported configuration schema version {version}");
            }
            self.sources.insert("schema_version".into(), source.clone());
        }
        if let Some(provider) = &layer.provider {
            // Project files must not redirect a trusted credential to a new
            // endpoint or request a different environment secret.
            if project {
                if provider
                    .protocol
                    .is_some_and(|p| p != self.config.provider.protocol)
                {
                    bail!("project configuration cannot change provider.protocol");
                }
                check_project_identity(
                    &provider.base_url,
                    &self.config.provider.base_url,
                    "provider.base_url",
                )?;
                check_project_identity(
                    &provider.api_key_env,
                    &self.config.provider.api_key_env,
                    "provider.api_key_env",
                )?;
                check_project_identity(
                    &provider.auto_compact_token_limit,
                    &self.config.provider.auto_compact_token_limit,
                    "provider.auto_compact_token_limit",
                )?;
                check_project_identity(
                    &provider.context_window,
                    &self.config.provider.context_window,
                    "provider.context_window",
                )?;
                check_project_identity(
                    &provider.concise_instructions,
                    &self.config.provider.concise_instructions,
                    "provider.concise_instructions",
                )?;
                check_project_identity(
                    &provider.single_system_message,
                    &self.config.provider.single_system_message,
                    "provider.single_system_message",
                )?;
                check_project_identity(
                    &provider.llama_plan_direct,
                    &self.config.provider.llama_plan_direct,
                    "provider.llama_plan_direct",
                )?;
                check_project_identity(
                    &provider.max_retries,
                    &self.config.provider.max_retries,
                    "provider.max_retries",
                )?;
                check_project_identity(
                    &provider.stream,
                    &self.config.provider.stream,
                    "provider.stream",
                )?;
                check_project_identity(
                    &provider.images,
                    &self.config.provider.images,
                    "provider.images",
                )?;
            }
            set_optional(
                &mut self.config.provider.context_window,
                &provider.context_window,
                "provider.context_window",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.concise_instructions,
                &provider.concise_instructions,
                "provider.concise_instructions",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.single_system_message,
                &provider.single_system_message,
                "provider.single_system_message",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.llama_plan_direct,
                &provider.llama_plan_direct,
                "provider.llama_plan_direct",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.max_retries,
                &provider.max_retries,
                "provider.max_retries",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.stream,
                &provider.stream,
                "provider.stream",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.images,
                &provider.images,
                "provider.images",
                &source,
                &mut self.sources,
            );
            set_if_some(
                &mut self.config.provider.protocol,
                provider.protocol,
                "provider.protocol",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.model,
                &provider.model,
                "provider.model",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.base_url,
                &provider.base_url,
                "provider.base_url",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.api_key_env,
                &provider.api_key_env,
                "provider.api_key_env",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.provider.auto_compact_token_limit,
                &provider.auto_compact_token_limit,
                "provider.auto_compact_token_limit",
                &source,
                &mut self.sources,
            );
        }
        if let Some(sandbox) = &layer.sandbox {
            if project
                && sandbox
                    .native
                    .is_some_and(|x| x != self.config.sandbox.native)
            {
                bail!("project configuration cannot change sandbox.native")
            }
            set_if_some(
                &mut self.config.sandbox.native,
                sandbox.native,
                "sandbox.native",
                &source,
                &mut self.sources,
            );
            if project
                && sandbox
                    .appcontainer
                    .is_some_and(|on| on != self.config.sandbox.appcontainer)
            {
                bail!("project configuration cannot change sandbox.appcontainer");
            }
            set_if_some(
                &mut self.config.sandbox.appcontainer,
                sandbox.appcontainer,
                "sandbox.appcontainer",
                &source,
                &mut self.sources,
            );
            if project {
                check_project_identity(
                    &sandbox.wsl_distribution,
                    &self.config.sandbox.wsl_distribution,
                    "sandbox.wsl_distribution",
                )?;
                check_project_identity(
                    &sandbox.docker_image,
                    &self.config.sandbox.docker_image,
                    "sandbox.docker_image",
                )?;
            }
            set_optional(
                &mut self.config.sandbox.wsl_distribution,
                &sandbox.wsl_distribution,
                "sandbox.wsl_distribution",
                &source,
                &mut self.sources,
            );
            set_optional(
                &mut self.config.sandbox.docker_image,
                &sandbox.docker_image,
                "sandbox.docker_image",
                &source,
                &mut self.sources,
            );
            if project && sandbox.required == Some(false) && self.config.sandbox.required {
                bail!("project configuration cannot relax sandbox.required");
            }
            if project && sandbox.network == Some(true) && !self.config.sandbox.network {
                bail!("project configuration cannot enable sandbox.network");
            }
            set_if_some(
                &mut self.config.sandbox.required,
                sandbox.required,
                "sandbox.required",
                &source,
                &mut self.sources,
            );
            set_if_some(
                &mut self.config.sandbox.network,
                sandbox.network,
                "sandbox.network",
                &source,
                &mut self.sources,
            );
        }
        if let Some(web) = &layer.web {
            if project {
                bail!("project configuration cannot change web access origins");
            }
            self.config.web = web.clone();
            self.sources.insert("web.search_url".into(), source.clone());
            self.sources.insert("web.timeout_ms".into(), source.clone());
            self.sources.insert("web.max_bytes".into(), source.clone());
            self.sources
                .insert("web.allowed_origins".into(), source.clone());
        }
        if let Some(hooks) = &layer.hooks {
            if project {
                bail!("project configuration cannot declare hook processes");
            }
            for (event, commands) in hooks {
                self.config.hooks.insert(event.clone(), commands.clone());
                self.sources
                    .insert(format!("hooks.{event}"), source.clone());
            }
        }
        if let Some(servers) = &layer.mcp_servers {
            if project {
                bail!("project configuration cannot declare MCP processes; use trusted global configuration");
            }
            for (name, server) in servers {
                self.config.mcp_servers.insert(name.clone(), server.clone());
                self.sources
                    .insert(format!("mcp_servers.{name}"), source.clone());
            }
        }
        if let Some(tools) = &layer.tools {
            if project
                && tools
                    .execution
                    .is_some_and(|mode| mode > self.config.tools.execution)
            {
                bail!("project configuration cannot increase tools.execution");
            }
            if project
                && tools.approval == Some(ApprovalPolicy::Never)
                && self.config.tools.approval == ApprovalPolicy::Strict
            {
                bail!("project configuration cannot relax tools.approval");
            }
            set_if_some(
                &mut self.config.tools.execution,
                tools.execution,
                "tools.execution",
                &source,
                &mut self.sources,
            );
            set_if_some(
                &mut self.config.tools.approval,
                tools.approval,
                "tools.approval",
                &source,
                &mut self.sources,
            );
        }
        if let Some(features) = &layer.features {
            macro_rules! apply_feature {
                ($name:ident) => {
                    if project && features.$name == Some(true) && !self.config.features.$name {
                        bail!(concat!(
                            "project configuration cannot enable features.",
                            stringify!($name)
                        ));
                    }
                    set_if_some(
                        &mut self.config.features.$name,
                        features.$name,
                        concat!("features.", stringify!($name)),
                        &source,
                        &mut self.sources,
                    );
                };
            }
            apply_feature!(engine);
            apply_feature!(read);
            apply_feature!(search);
            apply_feature!(patch);
            apply_feature!(exec);
            apply_feature!(mcp);
            apply_feature!(hooks);
            apply_feature!(plugins);
            apply_feature!(subagents);
            apply_feature!(worktree_workers);
            apply_feature!(code_mode);
            apply_feature!(skills);
            apply_feature!(memory);
            apply_feature!(auto_memory);
            apply_feature!(auto_skills);
            apply_feature!(claude_rules);
            apply_feature!(cursor_rules);
            apply_feature!(copilot_rules);
            apply_feature!(web);
        }
        Ok(())
    }
}

fn check_project_identity<T: PartialEq>(
    value: &Option<T>,
    ceiling: &Option<T>,
    name: &str,
) -> Result<()> {
    if value.is_some() && value != ceiling {
        bail!(
            "project configuration cannot change {name}; configure it in the trusted global file"
        );
    }
    Ok(())
}

fn set_if_some<T>(
    target: &mut T,
    value: Option<T>,
    name: &str,
    source: &ConfigSource,
    sources: &mut ConfigSources,
) {
    if let Some(value) = value {
        *target = value;
        sources.insert(name.into(), source.clone());
    }
}

fn set_optional<T: Clone>(
    target: &mut Option<T>,
    value: &Option<T>,
    name: &str,
    source: &ConfigSource,
    sources: &mut ConfigSources,
) {
    if let Some(value) = value {
        *target = Some(value.clone());
        sources.insert(name.into(), source.clone());
    }
}

fn layer_source(path: &Path, profile: Option<String>, project: bool) -> ConfigSource {
    if project {
        ConfigSource::Project {
            path: path.to_owned(),
            profile,
        }
    } else {
        ConfigSource::Global {
            path: path.to_owned(),
            profile,
        }
    }
}

fn insert_leaf_sources(prefix: &str, value: &serde_json::Value, sources: &mut ConfigSources) {
    if let serde_json::Value::Object(fields) = value {
        for (name, value) in fields {
            let name = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            insert_leaf_sources(&name, value, sources);
        }
    } else {
        sources.insert(prefix.into(), ConfigSource::Default);
    }
}

fn resolve_home(explicit: Option<&Path>, cwd: &Path) -> Result<(PathBuf, ConfigSource)> {
    let (path, source) = if let Some(path) = explicit {
        (path.to_owned(), ConfigSource::Cli)
    } else if let Some(path) = env::var_os("CODEAGENT_HOME") {
        (
            PathBuf::from(path),
            ConfigSource::Environment {
                variable: "CODEAGENT_HOME".into(),
            },
        )
    } else {
        (default_home()?, ConfigSource::Default)
    };
    if path.as_os_str().is_empty() {
        bail!("CodeAgent home directory cannot be empty");
    }
    let absolute = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    let absolute = normalize_absolute(&absolute)?;
    let absolute = canonicalize_existing_ancestor(&absolute)?;
    if absolute.components().any(|part| match part {
        Component::Normal(name) => name.to_str().is_some_and(|name| {
            name.eq_ignore_ascii_case(".codex") || name.eq_ignore_ascii_case(".claude")
        }),
        _ => false,
    }) {
        bail!("CodeAgent home must be separate from .codex and .claude directories");
    }
    Ok((absolute, source))
}

/// Resolve junctions/symlinks even when the final product directory is absent.
fn canonicalize_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut existing = path;
    let mut suffix = Vec::new();
    while !existing.exists() {
        suffix.push(
            existing
                .file_name()
                .context("cannot resolve home directory ancestor")?
                .to_owned(),
        );
        existing = existing
            .parent()
            .context("cannot resolve home directory ancestor")?;
    }
    if !existing.is_dir() {
        bail!("CodeAgent home or its ancestor is not a directory");
    }
    let mut resolved =
        fs::canonicalize(existing).context("cannot resolve CodeAgent home directory")?;
    for component in suffix.iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}

fn normalize_absolute(path: &Path) -> Result<PathBuf> {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    bail!("home path escapes the filesystem root");
                }
            }
            _ => result.push(component.as_os_str()),
        }
    }
    if !result.is_absolute() {
        bail!("CodeAgent home must resolve to an absolute directory");
    }
    Ok(result)
}

#[cfg(target_os = "windows")]
fn default_home() -> Result<PathBuf> {
    let root = env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .context("LOCALAPPDATA is unavailable; set CODEAGENT_HOME explicitly")?;
    Ok(PathBuf::from(root).join("CodeAgent"))
}

#[cfg(target_os = "macos")]
fn default_home() -> Result<PathBuf> {
    let root = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .context("HOME is unavailable; set CODEAGENT_HOME explicitly")?;
    Ok(PathBuf::from(root)
        .join("Library")
        .join("Application Support")
        .join("CodeAgent"))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn default_home() -> Result<PathBuf> {
    if let Some(root) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        let root = PathBuf::from(root);
        if !root.is_absolute() {
            bail!("XDG_CONFIG_HOME must be absolute");
        }
        return Ok(root.join("codeagent"));
    }
    let root = env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .context("HOME is unavailable; set CODEAGENT_HOME explicitly")?;
    Ok(PathBuf::from(root).join(".config").join("codeagent"))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigDocument {
    schema_version: Option<u32>,
    provider: Option<ProviderLayer>,
    sandbox: Option<SandboxLayer>,
    tools: Option<ToolLayer>,
    features: Option<FeatureLayer>,
    mcp_servers: Option<BTreeMap<String, McpServer>>,
    hooks: Option<BTreeMap<String, Vec<Hook>>>,
    web: Option<WebConfig>,
    #[serde(default)]
    profiles: BTreeMap<String, ConfigLayer>,
}

struct LoadedDocument {
    base: ConfigLayer,
    profiles: BTreeMap<String, ConfigLayer>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigLayer {
    schema_version: Option<u32>,
    provider: Option<ProviderLayer>,
    sandbox: Option<SandboxLayer>,
    tools: Option<ToolLayer>,
    features: Option<FeatureLayer>,
    mcp_servers: Option<BTreeMap<String, McpServer>>,
    hooks: Option<BTreeMap<String, Vec<Hook>>>,
    web: Option<WebConfig>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderLayer {
    context_window: Option<i64>,
    concise_instructions: Option<bool>,
    single_system_message: Option<bool>,
    llama_plan_direct: Option<bool>,
    max_retries: Option<u8>,
    stream: Option<bool>,
    images: Option<bool>,
    protocol: Option<ProviderProtocol>,
    model: Option<String>,
    base_url: Option<String>,
    api_key_env: Option<String>,
    auto_compact_token_limit: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SandboxLayer {
    native: Option<bool>,
    appcontainer: Option<bool>,
    wsl_distribution: Option<String>,
    required: Option<bool>,
    network: Option<bool>,
    docker_image: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolLayer {
    execution: Option<ToolExecution>,
    approval: Option<ApprovalPolicy>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureLayer {
    engine: Option<bool>,
    read: Option<bool>,
    search: Option<bool>,
    patch: Option<bool>,
    exec: Option<bool>,
    mcp: Option<bool>,
    hooks: Option<bool>,
    plugins: Option<bool>,
    subagents: Option<bool>,
    worktree_workers: Option<bool>,
    skills: Option<bool>,
    code_mode: Option<bool>,
    memory: Option<bool>,
    auto_memory: Option<bool>,
    auto_skills: Option<bool>,
    claude_rules: Option<bool>,
    cursor_rules: Option<bool>,
    copilot_rules: Option<bool>,
    web: Option<bool>,
}

fn read_document(path: &Path) -> Result<Option<LoadedDocument>> {
    use std::io::Read;
    let text = match fs::File::open(path) {
        Ok(file) => {
            if !file.metadata()?.is_file() {
                bail!("invalid_configuration: expected a regular config.toml")
            }
            let mut text = String::new();
            file.take((1 << 20) + 1)
                .read_to_string(&mut text)
                .with_context(|| {
                    format!(
                        "invalid_configuration: expected UTF-8 at {}",
                        path.display()
                    )
                })?;
            text
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot read configuration {}", path.display()))
        }
    };
    if text.len() > 1 << 20 {
        bail!("invalid_configuration: config.toml exceeds 1 MiB")
    }
    let document: ConfigDocument = toml::from_str(&text).map_err(|error: toml::de::Error| {
        // Displaying TOML errors includes source lines, which may contain a
        // mistakenly pasted credential. Only expose location information.
        let offset = error.span().map_or(0, |span| span.start).min(text.len());
        let prefix = &text.as_bytes()[..offset];
        let line = prefix.iter().filter(|byte| **byte == b'\n').count() + 1;
        let column = prefix.iter().rposition(|byte| *byte == b'\n').map_or(offset + 1, |last| offset - last);
        anyhow::anyhow!("invalid configuration schema at {}:{line}:{column}; unknown or malformed fields are rejected", path.display())
    })?;
    let base = ConfigLayer {
        schema_version: document.schema_version,
        provider: document.provider,
        sandbox: document.sandbox,
        tools: document.tools,
        features: document.features,
        mcp_servers: document.mcp_servers,
        hooks: document.hooks,
        web: document.web,
    };
    validate_layer(&base).with_context(|| format!("invalid configuration {}", path.display()))?;
    // Reject unsupported flags even in dormant profiles: loading old settings
    // must never silently make an unreviewed extension reachable later.
    for (name, layer) in &document.profiles {
        validate_profile_name(name)?;
        validate_layer(layer).with_context(|| format!("invalid profile in {}", path.display()))?;
    }
    Ok(Some(LoadedDocument {
        base,
        profiles: document.profiles,
    }))
}

// Child environments, shell startup and Git can all inherit operational names.
// Never use these as credential references, even if a different handler would
// filter the provider key. Match case-insensitively on every target.
fn credential_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(
            name.to_ascii_uppercase().as_str(),
            "PATH"
                | "PATHEXT"
                | "SYSTEMROOT"
                | "WINDIR"
                | "COMSPEC"
                | "SHELL"
                | "SYSTEMDRIVE"
                | "TEMP"
                | "TMP"
                | "TMPDIR"
                | "HOME"
                | "HOMEDRIVE"
                | "HOMEPATH"
                | "USERPROFILE"
                | "USERDOMAIN"
                | "USERNAME"
                | "USER"
                | "LOGNAME"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "PROGRAMFILES"
                | "PROGRAMW6432"
                | "PROGRAMDATA"
                | "NUMBER_OF_PROCESSORS"
                | "PROCESSOR_ARCHITECTURE"
                | "LANG"
                | "LC_ALL"
                | "LC_CTYPE"
                | "TERM"
                | "COLORTERM"
                | "TZ"
                | "__CF_USER_TEXT_ENCODING"
                | "PWSH"
                | "POWERSHELL"
                | "PSMODULEPATH"
                | "XDG_CONFIG_HOME"
                | "GIT_AUTHOR_NAME"
                | "GIT_AUTHOR_EMAIL"
                | "GIT_COMMITTER_NAME"
                | "GIT_COMMITTER_EMAIL"
                | "CODEAGENT_HOME"
                | "CODEX_HOME"
                | "CODEAGENT_HOOK_ACTIVE"
        )
}

fn validate_layer(layer: &ConfigLayer) -> Result<()> {
    if let Some(web) = &layer.web {
        if web.timeout_ms.is_some_and(|n| !(100..=60_000).contains(&n))
            || web
                .max_bytes
                .is_some_and(|n| !(1024..=524_288).contains(&n))
            || web.allowed_origins.len() > 128
        {
            bail!("invalid web limits: use 100–60000 ms, 1024–524288 bytes and up to 128 origins");
        }
        for url in web.search_url.iter().chain(web.allowed_origins.iter()) {
            if !url.starts_with("http://") && !url.starts_with("https://")
                || url.contains(['@', '?', '#', '\\'])
                || url.len() > 4096
                || url.chars().any(|c| c.is_whitespace() || c.is_control())
                || !url::Url::parse(url).is_ok_and(|u| u.has_host())
            {
                bail!("invalid web configuration: use HTTP(S) addresses without credentials, query or fragment");
            }
        }
        for origin in &web.allowed_origins {
            let parsed = url::Url::parse(origin)?;
            if parsed.path() != "/"
                || origin
                    .split_once("://")
                    .is_none_or(|(_, host)| host.strip_suffix('/').unwrap_or(host).contains('/'))
            {
                bail!("invalid web origin: supply only a scheme, host and optional port");
            }
        }
    }
    if layer
        .schema_version
        .is_some_and(|value| value != CONFIG_SCHEMA_VERSION)
    {
        bail!("unsupported configuration schema version");
    }
    if let Some(hooks) = &layer.hooks {
        for (event, commands) in hooks {
            if !matches!(
                event.as_str(),
                "session_start"
                    | "session_end"
                    | "before_turn"
                    | "after_turn"
                    | "before_tool"
                    | "after_tool"
            ) || commands.len() > 8
                || commands.iter().any(|h| {
                    !h.command.is_absolute()
                        || h.timeout_ms.is_some_and(|v| !(100..=30000).contains(&v))
                        || (!h.tools.is_empty()
                            && !matches!(event.as_str(), "before_tool" | "after_tool"))
                        || h.tools.len() > 128
                        || h.tools.iter().any(|s| {
                            s.is_empty() || s.len() > 128 || s.chars().any(char::is_control)
                        })
                })
            {
                bail!("invalid hook: use session_start, session_end, before_turn, after_turn, before_tool or after_tool with up to eight absolute executable paths; only tool events can filter tools");
            }
        }
    }
    if let Some(image) = layer.sandbox.as_ref().and_then(|s| s.docker_image.as_ref()) {
        if image.is_empty()
            || image.starts_with('-')
            || !image
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"./_:@-".contains(&c))
        {
            bail!("sandbox.docker_image must be a local image reference");
        }
    }
    if let Some(servers) = &layer.mcp_servers {
        for (name, server) in servers {
            let valid = |s: &str| {
                !s.is_empty()
                    && s.len() <= 64
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                    && !s.contains("__")
            };
            let endpoint_ok = if let Some(raw) = &server.url {
                let u = url::Url::parse(raw).context("invalid MCP URL")?;
                (u.scheme() == "https"
                    || (u.scheme() == "http"
                        && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.fragment().is_none()
                    && u.query().is_none()
                    && server.command.as_os_str().is_empty()
                    && server.args.is_empty()
            } else {
                server.command.is_absolute() && server.bearer_token_env.is_none()
            };
            if server
                .bearer_token_env
                .as_deref()
                .is_some_and(|v| !credential_name(v))
            {
                bail!("bearer_token_env requires a dedicated environment variable name");
            }
            if let Some(o) = &server.oauth {
                let issuer = url::Url::parse(&o.issuer).context("invalid MCP OAuth issuer")?;
                if server.url.is_none()
                    || server.bearer_token_env.is_some()
                    || !(issuer.scheme() == "https"
                        || (issuer.scheme() == "http"
                            && matches!(
                                issuer.host_str(),
                                Some("127.0.0.1" | "[::1]" | "localhost")
                            )))
                    || issuer.password().is_some()
                    || !issuer.username().is_empty()
                    || issuer.query().is_some()
                    || issuer.fragment().is_some()
                    || o.client_id.trim().is_empty()
                    || o.client_id.len() > 512
                    || o.client_id.chars().any(char::is_control)
                    || o.scopes.len() > 64
                    || o.scopes.iter().any(|v| {
                        v.is_empty()
                            || v.len() > 128
                            || !v
                                .bytes()
                                .all(|b| b.is_ascii_graphic() && !matches!(b, 34 | 92))
                    })
                {
                    bail!("invalid MCP OAuth configuration: use a public client and a trusted HTTPS issuer");
                }
            }
            if !valid(name)
                || !endpoint_ok
                || server.enabled_tools.len() > 128
                || server
                    .enabled_tools
                    .iter()
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    != server.enabled_tools.len()
                || server
                    .protocol_version
                    .as_deref()
                    .is_some_and(|v| !matches!(v, "2025-11-25" | "2026-07-28"))
                || server.enabled_tools.is_empty()
                || !server.enabled_tools.iter().all(|tool| valid(tool))
            {
                bail!("invalid MCP server: require an absolute executable and explicit tool names");
            }
        }
    }
    if let Some(provider) = &layer.provider {
        if provider
            .context_window
            .is_some_and(|n| !(2048..=16_777_216).contains(&n))
        {
            bail!("provider.context_window must be 2048..16777216");
        }
        if provider.max_retries.is_some_and(|n| n > 4) {
            bail!("provider.max_retries must be between 0 and 4");
        }
        if provider.auto_compact_token_limit.is_some_and(|n| n <= 0) {
            bail!("provider.auto_compact_token_limit must be positive");
        }
        if provider
            .api_key_env
            .as_deref()
            .is_some_and(|name| !credential_name(name))
        {
            bail!("provider.api_key_env must be a dedicated environment variable name, never a credential value");
        }
        if provider
            .model
            .as_ref()
            .is_some_and(|model| model.trim().is_empty() || model.chars().any(char::is_control))
        {
            bail!("provider.model must be a nonempty model identifier without control characters");
        }
        if let Some(url) = &provider.base_url {
            let parsed = url::Url::parse(url).context("invalid provider.base_url")?;
            if parsed.host_str().is_none() || parsed.port() == Some(0) {
                bail!("invalid provider.base_url host or port")
            }
            let suffix = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"));
            if suffix.is_none_or(|suffix| suffix.is_empty() || suffix.starts_with('/'))
                || url.contains(['@', '?', '#', '\\'])
                || url.chars().any(char::is_whitespace)
                || url.chars().any(char::is_control)
            {
                bail!("provider.base_url must be an HTTP(S) endpoint without embedded credentials, query or fragment");
            }
        }
    }
    Ok(())
}

fn validate_profile_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        bail!("profile name must contain only ASCII letters, digits, underscores or hyphens");
    }
    Ok(())
}
#[cfg(test)]
mod document_tests {
    use super::*;
    use std::collections::BTreeSet;
    #[test]
    fn local_tokens_expire_with_the_session() {
        let service = LocalMode::new(12345, "test".into(), "9".repeat(64), "secret".into());
        let copy = service.clone();
        assert!(copy.token_for("https://example.invalid").is_err());
        assert_eq!(copy.token_for(&service.base()).unwrap(), "secret");
        service.retire();
        assert!(copy.token_for(&service.base()).is_err());
    }
    #[test]
    fn editor_schema_matches_runtime_fields() {
        let schema: serde_json::Value = serde_json::from_str(DOCUMENT_SCHEMA).unwrap();
        // Include fields that intentionally skip the legacy default on serialization.
        let mut sample = Config::default();
        sample.sandbox.appcontainer = true;
        sample.provider.llama_plan_direct = Some(true);
        sample.web.max_bytes = Some(64 * 1024);
        sample.web.timeout_ms = Some(3000);
        let config = serde_json::to_value(sample).unwrap();
        let names = |v: &serde_json::Value| {
            v.as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>()
        };
        let mut top = names(&config);
        top.remove("policy");
        assert_eq!(names(&schema["definitions"]["layer"]["properties"]), top);
        top.insert("profiles".into());
        assert_eq!(names(&schema["properties"]), top);
        for key in ["provider", "sandbox", "features", "web", "tools"] {
            assert_eq!(
                names(&schema["definitions"][key]["properties"]),
                names(&config[key]),
                "{key}"
            );
        }
        let features: BTreeSet<_> = AVAILABLE_FEATURES.iter().map(|s| s.to_string()).collect();
        assert_eq!(names(&config["features"]), features);
        assert_eq!(
            schema["properties"]["schema_version"]["const"],
            CONFIG_SCHEMA_VERSION
        );
    }
}
