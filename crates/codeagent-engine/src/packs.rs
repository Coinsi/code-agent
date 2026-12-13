//! Local declarative packages. No install scripts. Executables require a separate,
//! user-owned binding for the exact package bytes.
mod purge;
pub use purge::{purge, retained};
pub mod sources;
use crate::{
    extensions::Plugin,
    local_state::*,
    workspace::{bytes_file, checked_path, redirected},
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Installed {
    active: Option<String>,
    previous: Option<String>,
    enabled: bool,
    hashes: BTreeMap<String, String>,
    sources: BTreeMap<String, Value>,
    pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cleanup: Option<purge::Inventory>,
}
fn shelf(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&crate::prepare_engine_home(&c.home)?, "packages")
}
fn existing_shelf(c: &ResolvedConfig) -> Result<Option<PathBuf>> {
    let Some(engine) = crate::existing_engine_home(&c.home)? else {
        return Ok(None);
    };
    let path = engine.join("packages");
    let meta = match fs::symlink_metadata(&path) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_dir() && !redirected(&meta),
        "unsafe_state_path: invalid package directory"
    );
    Ok(Some(path))
}
fn state(dir: &Path) -> Result<BTreeMap<String, Installed>> {
    let p = dir.join("registry.json");
    if p.try_exists()? {
        read(&p)
    } else {
        Ok(Default::default())
    }
}
const MANIFESTS: [(&str, &str); 3] = [
    ("plugin.json", "portable"),
    (".codex-plugin/plugin.json", "codex"),
    (".claude-plugin/plugin.json", "claude"),
];
fn locate(root: &Path) -> Result<Option<(&'static str, &'static str)>> {
    for (path, format) in MANIFESTS {
        if root.join(path).try_exists()? {
            checked_path(root, Path::new(path), None)?;
            return Ok(Some((path, format)));
        }
    }
    Ok(None)
}
fn manifest(root: &Path) -> Result<(Plugin, Value)> {
    let (src, format) = locate(root)?.context("plugin_manifest_missing")?;
    let bytes = bytes_file(&checked_path(root, Path::new(src), None)?, 64 << 10)?;
    let v: Value = serde_json::from_slice(&bytes).context("invalid plugin manifest")?;
    let mut plugin: Plugin =
        serde_json::from_value(v.clone()).context("invalid plugin metadata")?;
    ensure!(
        valid_key(&plugin.name) && plugin.name.len() <= 64,
        "invalid plugin name"
    );
    ensure!(
        plugin
            .version
            .as_ref()
            .is_none_or(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)),
        "invalid plugin version"
    );
    plugin.root = root.to_owned();
    plugin.format = format.to_owned();
    plugin.manifest = src.to_owned();
    plugin.sha256 = digest(&bytes);
    Ok((plugin, v))
}
pub(crate) fn local(dir: &Path) -> Result<Option<Plugin>> {
    if locate(dir)?.is_none() {
        return Ok(None);
    }
    Ok(Some(manifest(dir)?.0))
}
fn fields(v: &Value) -> Value {
    let mut result = json!({});
    if let Some(m) = v.as_object() {
        for (k, value) in m {
            let status = match k.as_str() {
                "name" | "description" | "version" => "supported",
                "skills" | "agents" | "commands"
                    if value
                        .as_str()
                        .is_some_and(|s| s.trim_start_matches("./").trim_end_matches('/') == k) =>
                {
                    "supported"
                }
                "skills" | "agents" | "commands" => "standard_directory_only",
                "homepage" | "author" | "license" | "keywords" | "repository" | "$schema"
                | "interface" => "metadata_only",
                "hooks" | "mcpServers" | "mcp" | "extensions" => "requires_local_binding",
                _ => "unsupported",
            };
            result[k] = json!(status);
        }
    }
    result
}
fn safe_entry(p: &Path) -> Result<()> {
    let name = p.file_name().context("missing file name")?;
    let raw = name.to_str().context("invalid UTF-8 name")?;
    ensure!(
        !crate::workspace::private_component(name)
            && !raw.contains(['\\', ':'])
            && !raw.ends_with([' ', '.']),
        "invalid package path"
    );
    ensure!(
        !redirected(&fs::symlink_metadata(p)?),
        "package links unsupported"
    );
    Ok(())
}
#[derive(Default)]
struct Snapshot {
    files: BTreeMap<String, String>,
    directories: std::collections::BTreeSet<String>,
    bytes: usize,
    count: usize,
}
impl Snapshot {
    fn take(&mut self, root: &Path, path: &Path, target: Option<&Path>) -> Result<()> {
        safe_entry(path)?;
        let rel = path.strip_prefix(root)?;
        ensure!(rel.components().count() <= 20, "package path too deep");
        let canonical = checked_path(root, rel, None)?;
        let m = fs::symlink_metadata(&canonical)?;
        self.count += 1;
        ensure!(self.count <= 1024, "too many package entries");
        if m.is_dir() {
            self.directories
                .insert(rel.to_string_lossy().replace('\\', "/"));
            for entry in fs::read_dir(&canonical)? {
                self.take(root, &entry?.path(), target)?;
            }
        } else {
            ensure!(m.is_file(), "invalid package file");
            let bytes = bytes_file(&canonical, 8 << 20)?;
            self.bytes += bytes.len();
            ensure!(self.bytes <= 32 << 20, "plugin too large");
            self.files
                .insert(rel.to_string_lossy().replace('\\', "/"), digest(&bytes));
            if let Some(dst) = target {
                let new = dst.join(rel);
                fs::create_dir_all(new.parent().context("missing directory")?)?;
                atomic(&new, &bytes)?;
            }
        }
        Ok(())
    }
    fn package(p: &Plugin, target: Option<&Path>) -> Result<Self> {
        let mut s = Self::default();
        s.take(&p.root, &p.root.join(&p.manifest), target)?;
        for relative in [
            "skills",
            "agents",
            "commands",
            "hooks/hooks.json",
            ".mcp.json",
            "mcp.json",
        ] {
            let path = p.root.join(relative);
            if path.try_exists()? {
                s.take(&p.root, &path, target)?;
            }
        }
        Ok(s)
    }
    fn fingerprint(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&self.files)?))
    }
}
fn from_source(c: &ResolvedConfig, source: Option<&Path>) -> Result<PathBuf> {
    read_enabled(c)?;
    ensure!(
        c.config.policy.deny_paths.is_empty(),
        "policy_denied: package import unavailable with path restrictions"
    );
    let from = checked_path(
        &c.cwd,
        source.context("source directory required")?,
        Some(&c.home),
    )?;
    ensure!(
        from.is_dir() && !c.home.starts_with(&from),
        "invalid package source"
    );
    Ok(from)
}
pub fn inspect(c: &ResolvedConfig, source: &Path) -> Result<Value> {
    let from = from_source(c, Some(source))?;
    inspect_at(&from)
}
fn hook_binding(event: &str) -> Option<&'static str> {
    match event {
        "SessionStart" | "session_start" => Some("session_start"),
        "SessionEnd" | "session_end" => Some("session_end"),
        "PreToolUse" | "before_tool" => Some("before_tool"),
        "PostToolUse" | "after_tool" => Some("after_tool"),
        "UserPromptSubmit" | "before_turn" => Some("before_turn"),
        "Stop" | "after_turn" => Some("after_turn"),
        _ => None,
    }
}

// Report every declared event. The package never contributes a command line to
// the local binding, including when both standard and inline hooks are present.
fn inspect_hooks(from: &Path, v: &Value) -> Result<(Value, Value)> {
    let mut events = json!({});
    let mut bindings = json!({});
    let mut inspect = |hooks: &Value| {
        if let Some(declared) = hooks.get("hooks").unwrap_or(hooks).as_object() {
            for key in declared.keys() {
                if let Some(name) = hook_binding(key) {
                    bindings[key] = json!(name);
                    events[key] = json!("requires_local_binding");
                } else {
                    events[key] = json!("unsupported");
                }
            }
        }
    };
    inspect(&v["hooks"]);
    let rel = Path::new("hooks/hooks.json");
    if from.join(rel).try_exists()? {
        inspect(&read::<Value>(&checked_path(from, rel, None)?)?);
    }
    Ok((events, bindings))
}

fn inspect_at(from: &Path) -> Result<Value> {
    let (p, v) = manifest(from)?;
    let content = Snapshot::package(&p, None)?;
    let entries = |part: &str, ext: &str| {
        content
            .files
            .keys()
            .filter(|k| k.starts_with(part) && k.ends_with(ext))
            .collect::<Vec<_>>()
    };
    let (hook_events, hook_bindings) = inspect_hooks(from, &v)?;
    Ok(
        json!({"name":p.name,"format":p.format,"version":p.version,"manifest":p.manifest,
        "manifest_sha256":p.sha256,"sha256":content.fingerprint()?,"fields":fields(&v),"hook_events":hook_events,"hook_bindings":hook_bindings,
        "skills":entries("skills/","/SKILL.md"),"agents":entries("agents/",".md"),"commands":entries("commands/",".md"),
        "bytes":content.bytes,"files":content.files.len(),"executes_install_scripts":false,"embedded_executables_enabled":false}),
    )
}
fn resolve(dir: &Path, name: &str, s: &Installed) -> Result<Plugin> {
    let id = s.active.as_deref().context("no active version")?;
    ensure!(valid_key(name) && valid_key(id), "invalid package registry");
    let root = checked_path(dir, &PathBuf::from(name).join(id), None)?;
    let (mut item, _) = manifest(&root)?;
    ensure!(item.name == name, "package name mismatch");
    item.sha256 = Snapshot::package(&item, None)?.fingerprint()?;
    if let Some(expected) = s.hashes.get(id) {
        ensure!(
            expected == &item.sha256,
            "plugin_integrity_error: {name} content changed"
        );
    }
    item.managed = true;
    item.pinned = s.pinned;
    Ok(item)
}
pub(crate) fn managed(c: &ResolvedConfig) -> Result<Vec<Plugin>> {
    let Some(dir) = existing_shelf(c)? else {
        return Ok(vec![]);
    };
    state(&dir)?
        .iter()
        .filter(|(_, p)| p.enabled)
        .map(|(k, p)| resolve(&dir, k, p))
        .collect()
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    let Some(dir) = existing_shelf(c)? else {
        return Ok(json!([]));
    };
    let rows=state(&dir)?.iter().filter(|(_,p)|p.active.is_some()).map(|(k,p)|{
        let mut row=json!({"name":k,"enabled":p.enabled,"pinned":p.pinned,"rollback":p.previous.is_some(),"locked":p.active.as_ref().is_some_and(|id|p.hashes.contains_key(id))});
        if let Some(source)=p.active.as_ref().and_then(|id|p.sources.get(id)){row["provenance"]=source.clone();}
        match resolve(&dir,k,p){
            Ok(item)=>row["package"]=json!(item),
            Err(e)=>row["error"]=json!(e.to_string()),
        }
        row
    }).collect::<Vec<_>>();
    Ok(Value::Array(rows))
}
pub fn command(c: &ResolvedConfig, op: &str, name: &str, source: Option<&Path>) -> Result<Value> {
    command_checked(c, op, name, source, None)
}
pub(crate) fn command_checked(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    source: Option<&Path>,
    expected: Option<&str>,
) -> Result<Value> {
    ensure!(c.config.features.plugins, "feature_disabled: plugins");
    if op == "list" {
        return list(c);
    }
    if op == "inspect" {
        return inspect(c, source.unwrap_or_else(|| Path::new(name)));
    }
    ensure!(valid_key(name), "invalid package name");
    ensure!(
        !c.config.policy.tool_denied("package") && !c.config.policy.tool_ask("package"),
        "policy_denied: package management"
    );
    if matches!(op, "install" | "upgrade") {
        let from = from_source(c, source)?;
        let provenance = json!({"source":{"kind":"directory","path":source}});
        return install(c, op, name, &from, expected, provenance);
    }
    let dir = shelf(c)?;
    let _lease = lock(&dir, "registry")?;
    let mut db = state(&dir)?;
    {
        let p = db
            .get_mut(name)
            .filter(|p| p.active.is_some())
            .context("unknown package")?;
        match op {
            "enable" => {
                resolve(&dir, name, p)?;
                p.enabled = true;
            }
            "disable" => p.enabled = false,
            "pin" => {
                let item = resolve(&dir, name, p)?;
                p.hashes
                    .insert(p.active.clone().context("no version")?, item.sha256);
                p.pinned = true;
            }
            "unpin" => p.pinned = false,
            "rollback" => {
                ensure!(
                    !p.pinned && p.previous.is_some(),
                    "no previous version or package is pinned"
                );
                std::mem::swap(&mut p.previous, &mut p.active);
                resolve(&dir, name, p)?;
            }
            "uninstall" => {
                *p = Installed {
                    hashes: std::mem::take(&mut p.hashes),
                    ..Default::default()
                };
            }
            _ => bail!("unknown package action"),
        }
    }
    save(&dir.join("registry.json"), &db)?;
    Ok(
        json!({"name":name,"installed":db.get(name).filter(|p|p.active.is_some()),"retained_data":op=="uninstall"}),
    )
}

fn install(
    c: &ResolvedConfig,
    op: &str,
    name: &str,
    from: &Path,
    expected: Option<&str>,
    provenance: Value,
) -> Result<Value> {
    ensure!(
        valid_key(name) && matches!(op, "install" | "upgrade"),
        "invalid package name or operation"
    );
    let dir = shelf(c)?;
    let _lease = lock(&dir, "registry")?;
    let mut db = state(&dir)?;
    let (item, _) = manifest(from)?;
    ensure!(item.name == name, "manifest name mismatch");
    ensure!(
        op != "upgrade" || db.get(name).is_some_and(|p| p.active.is_some()),
        "unknown package"
    );
    ensure!(
        !db.get(name).is_some_and(|s| s.pinned),
        "package_pinned: unpin explicitly before upgrading"
    );
    ensure!(
        !db.keys().any(|k| k != name && k.eq_ignore_ascii_case(name)),
        "ambiguous package name"
    );
    let parent = directory(&dir, name)?;
    let staging = tempfile::tempdir_in(&parent)?;
    let snapshot = Snapshot::package(&item, Some(staging.path()))?;
    let hash = snapshot.fingerprint()?;
    ensure!(
        expected.is_none_or(|v| v == hash),
        "plugin_changed: inspect the source again before installing"
    );
    let id = uuid::Uuid::new_v4().to_string();
    let staged = fs::canonicalize(staging.path())?;
    let (mut check, _) = manifest(&staged)?;
    ensure!(
        check.name == name && Snapshot::package(&check, None)?.fingerprint()? == hash,
        "package changed during staging"
    );
    check.sha256 = hash.clone();
    crate::context::validate_pack(&check)?;
    let p = db.entry(name.into()).or_default();
    ensure!(
        p.cleanup.is_none(),
        "cleanup_interrupted: finish the pending purge before reinstalling"
    );
    let changed = p.active.as_ref().and_then(|i| p.hashes.get(i)) != Some(&hash);
    if changed {
        fs::rename(staging.path(), parent.join(&id))?;
        p.sources.insert(id.clone(), provenance.clone());
        p.hashes.insert(id.clone(), hash);
        p.previous = p.active.replace(id);
    } else {
        resolve(&dir, name, p)?;
        if let Some(id) = &p.active {
            p.sources.insert(id.clone(), provenance.clone());
        }
    }
    if op == "install" {
        p.enabled = true;
    }

    save(&dir.join("registry.json"), &db)?;
    Ok(json!({"name":name,"installed":db.get(name),"provenance":provenance}))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Binding {
    sha256: String,
    #[serde(default)]
    hooks: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    mcp: BTreeMap<String, BoundServer>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundServer {
    integration: String,
    protocol_version: Option<String>,
    enabled_tools: Vec<String>,
}
fn bindings(c: &ResolvedConfig) -> Result<BTreeMap<String, Binding>> {
    if !c.config.features.plugins || !c.home.join("plugin-bindings.json").try_exists()? {
        return Ok(BTreeMap::new());
    }
    read(&checked_path(
        &c.home,
        Path::new("plugin-bindings.json"),
        None,
    )?)
}
/// Additional authority is defined only by the user. A marketplace manifest
/// can never provide argv, environment values or even an executable name.
pub fn activate(c: &mut ResolvedConfig) -> Result<Vec<Value>> {
    let bindings = bindings(c)?;
    if bindings.is_empty() || (!c.config.features.hooks && !c.config.features.mcp) {
        return Ok(Vec::new());
    }
    let mut active = Vec::new();
    for plugin in managed(c)? {
        let Some(b) = bindings.get(&plugin.name) else {
            continue;
        };
        if b.sha256 != plugin.sha256 {
            continue;
        }
        let mut hooks = Vec::new();
        let mut servers = Vec::new();
        if c.config.features.hooks {
            for (event, programs) in &b.hooks {
                let event = hook_binding(event).context("unsupported plugin hook event")?;
                for program in programs {
                    let spec = crate::integrations::program(c, program)?;
                    let entries = c.config.hooks.entry(event.to_owned()).or_default();
                    ensure!(entries.len() < 8, "hook limit");
                    entries.push(codeagent_config::Hook {
                        command: spec.command,
                        args: spec.args,
                        timeout_ms: None,
                        tools: Vec::new(),
                    });
                    hooks.push(event);
                }
            }
        }
        if c.config.features.mcp {
            for (key, server) in &b.mcp {
                let name = format!("{}-{key}", plugin.name);
                ensure!(
                    valid_key(key)
                        && name.len() <= 64
                        && !name.contains("__")
                        && !c.config.mcp_servers.contains_key(&name),
                    "invalid or duplicate plugin server"
                );
                ensure!(
                    server
                        .protocol_version
                        .as_deref()
                        .is_none_or(|v| matches!(v, "2025-11-25" | "2026-07-28"))
                        && !server.enabled_tools.is_empty()
                        && server
                            .enabled_tools
                            .iter()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == server.enabled_tools.len()
                        && server.enabled_tools.len() <= 128
                        && server
                            .enabled_tools
                            .iter()
                            .all(|n| valid_key(n) && !n.contains("__") && n.len() <= 64),
                    "invalid plugin tool list"
                );
                let spec = crate::integrations::program(c, &server.integration)?;
                let definition = serde_json::from_value(
                    json!({"command":spec.command,"args":spec.args,"enabled_tools":server.enabled_tools,"protocol_version":server.protocol_version}),
                )?;
                c.config.mcp_servers.insert(name.clone(), definition);
                servers.push(name);
            }
        }
        active.push(
            json!({"name":plugin.name,"sha256":plugin.sha256,"hooks":hooks,"servers":servers}),
        );
    }
    Ok(active)
}
pub(crate) fn authority(c: &ResolvedConfig) -> Result<Option<String>> {
    if !c.config.features.plugins {
        return Ok(None);
    }
    let mut parts = BTreeMap::new();
    for rel in [
        "engine/packages/registry.json",
        "plugin-bindings.json",
        "integrations.json",
    ] {
        if c.home.join(rel).try_exists()? {
            let path = checked_path(&c.home, Path::new(rel), None)?;
            parts.insert(rel, digest(&bytes_file(&path, LIMIT)?));
        }
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Ok(Some(digest(&serde_json::to_vec(&parts)?)))
}
pub fn diagnostics(c: &ResolvedConfig) -> Result<Value> {
    let mut paths = Vec::new();
    let mut services = Vec::new();
    let mut warnings = Vec::new();
    let mut effective = c.clone();
    let enabled = match activate(&mut effective) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(e.to_string());
            Vec::new()
        }
    };
    if let Ok(bindings) = bindings(c)
        && let Ok(packs) = managed(c)
    {
        for p in packs {
            if let Some(b) = bindings.get(&p.name)
                && b.sha256 != p.sha256
            {
                warnings.push(format!(
                    "plugin_binding_changed: {} requires updated local trust",
                    p.name
                ));
            }
        }
    }
    for (event, items) in &effective.config.hooks {
        for h in items {
            paths.push(json!({"event":event,"executable":h.command,"exists":h.command.is_file(),"enabled":effective.config.features.hooks}));
        }
    }
    for (name, s) in &effective.config.mcp_servers {
        let state = if s.url.is_some() {
            "http"
        } else if !s.command.is_file() {
            "missing_executable"
        } else {
            "stdio"
        };
        let auth = crate::mcp_auth::status(&effective, name)
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        services.push(json!({"name":name,"status":state,"tool_allowlist":s.enabled_tools,"auth":auth,"enabled":effective.config.features.mcp,
            "checked_connection":false,"schema_probe":format!("codeagent mcp {name} tools")}));
    }
    let skills = match crate::context::skills(c) {
        Ok(s) => json!(
            s.into_values()
                .map(|s| json!({"name":s.name,"path":s.path,"sha256":s.sha256}))
                .collect::<Vec<_>>()
        ),
        Err(e) => {
            warnings.push(e.to_string());
            json!([])
        }
    };
    let packages = if !c.config.features.plugins {
        json!([])
    } else {
        list(c).unwrap_or_else(|e| {
            warnings.push(e.to_string());
            json!([])
        })
    };
    let roles = crate::context::roles(c)
        .map(|r| r.into_keys().collect::<Vec<_>>())
        .unwrap_or_else(|e| {
            warnings.push(e.to_string());
            vec![]
        });
    Ok(
        json!({"roles":roles,"packages":packages,"bindings":enabled,"warnings":warnings,"programs":paths,"mcp":services,"skills":skills,"live":false}),
    )
}
