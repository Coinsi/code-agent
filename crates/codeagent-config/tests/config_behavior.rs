use codeagent_config::{ApprovalPolicy, ConfigSource, ResolvedConfig, ToolExecution};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    home: PathBuf,
    cwd: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codeagent-config-{}-{nonce}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let home = root.join("home");
        let cwd = root.join("workspace");
        fs::create_dir(&cwd).unwrap();
        Self { root, home, cwd }
    }

    fn global(&self, contents: &str) {
        self.write(&self.home.join("config.toml"), contents);
    }
    fn project(&self, contents: &str) {
        self.write(&self.cwd.join(".codeagent/config.toml"), contents);
    }

    fn write(&self, path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn load(&self, profile: Option<&str>) -> anyhow::Result<ResolvedConfig> {
        ResolvedConfig::load(Some(&self.home), &self.cwd, profile)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Every fixture owns a new, uniquely created directory below temp_dir.
        // Failed cleanup must not replace an assertion failure with a panic.
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn defaults_need_no_credentials_and_have_no_filesystem_side_effects() {
    let fixture = Fixture::new();
    let resolved = fixture.load(None).unwrap();
    assert!(resolved.config.sandbox.required);
    assert!(!resolved.config.sandbox.network);
    assert_eq!(resolved.config.tools.execution, ToolExecution::Disabled);
    assert!(resolved.config.provider.model.is_none());
    assert!(resolved.config.provider.api_key_env.is_none());
    assert!(!resolved.config.features.exec);
    assert!(!resolved.config.features.patch);
    assert!(resolved.loaded_files.is_empty());
    assert!(
        !fixture.home.exists(),
        "read-only loading must not create home"
    );
    assert!(resolved.explain_json().unwrap().contains("sources"));
}

#[test]
fn explicit_home_does_not_import_other_products_or_ancestor_project_config() {
    let fixture = Fixture::new();
    fixture.write(
        &fixture.root.join(".codex/config.toml"),
        "invalid ignored config",
    );
    fixture.write(
        &fixture.root.join(".claude/config.toml"),
        "invalid ignored config",
    );
    fixture.write(
        &fixture.root.join(".codeagent/config.toml"),
        "invalid ignored config",
    );
    let resolved = fixture.load(None).unwrap();
    assert!(resolved.loaded_files.is_empty());
    assert!(resolved.home.ends_with("home"));
}

#[test]
fn global_profile_and_project_sources_are_reported_per_field() {
    let fixture = Fixture::new();
    fixture.global(
        r#"
schema_version = 1
[provider]
model = "global-model"
api_key_env = "CODEAGENT_TEST_UNSET_API_KEY"
[tools]
execution = "workspace_write"
[features]
patch = true
exec = true
[profiles.inspect.provider]
model = "profile-model"
"#,
    );
    fixture.project(
        r#"
[provider]
model = "project-model"
[tools]
execution = "read_only"
[features]
exec = false
[profiles.inspect.features]
patch = false
"#,
    );
    let resolved = fixture.load(Some("inspect")).unwrap();
    assert_eq!(
        resolved.config.provider.model.as_deref(),
        Some("project-model")
    );
    assert_eq!(resolved.config.tools.execution, ToolExecution::ReadOnly);
    assert!(!resolved.config.features.exec);
    assert!(!resolved.config.features.patch);
    assert_eq!(resolved.loaded_files.len(), 2);
    assert!(matches!(
        resolved.sources["provider.model"],
        ConfigSource::Project { profile: None, .. }
    ));
    assert!(
        matches!(&resolved.sources["features.patch"], ConfigSource::Project { profile: Some(name), .. } if name == "inspect")
    );
    assert!(matches!(
        resolved.sources["provider.api_key_env"],
        ConfigSource::Global { profile: None, .. }
    ));
    assert!(matches!(
        resolved.sources["sandbox.required"],
        ConfigSource::Default
    ));
    let output = resolved.explain_json().unwrap();
    assert!(output.contains("CODEAGENT_TEST_UNSET_API_KEY"));
}

#[test]
fn selected_global_profile_is_applied_before_project_ceiling() {
    let fixture = Fixture::new();
    fixture.global(
        r#"
[profiles.edit.tools]
execution = "workspace_write"
[profiles.edit.features]
patch = true
"#,
    );
    fixture.project("[tools]\nexecution = 'read_only'\n[features]\npatch = false");
    let resolved = fixture.load(Some("edit")).unwrap();
    assert_eq!(resolved.config.tools.execution, ToolExecution::ReadOnly);
    assert!(!resolved.config.features.patch);
}

#[test]
fn project_cannot_increase_any_security_capability() {
    for (contents, expected) in [
        ("[sandbox]\nrequired = false", "sandbox.required"),
        ("[sandbox]\nnetwork = true", "sandbox.network"),
        ("[tools]\nexecution = 'read_only'", "tools.execution"),
        ("[tools]\napproval = 'never'", "tools.approval"),
        ("[features]\npatch = true", "features.patch"),
        ("[features]\nexec = true", "features.exec"),
        ("[features]\nauto_memory = true", "features.auto_memory"),
        (
            "[provider]\nauto_compact_token_limit = 50000",
            "provider.auto_compact_token_limit",
        ),
    ] {
        let fixture = Fixture::new();
        fixture.project(contents);
        let error = fixture.load(None).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn global_may_opt_out_of_approval_without_implicitly_disabling_sandbox() {
    let fixture = Fixture::new();
    fixture.global("[tools]\napproval = 'never'");
    let resolved = fixture.load(None).unwrap();
    assert_eq!(resolved.config.tools.approval, ApprovalPolicy::Never);
    assert!(resolved.config.sandbox.required);
    assert_eq!(resolved.config.tools.execution, ToolExecution::Disabled);
    fixture.project("[tools]\napproval = 'strict'");
    assert_eq!(
        fixture.load(None).unwrap().config.tools.approval,
        ApprovalPolicy::Strict
    );
}

#[test]
fn project_profile_cannot_undo_project_restrictions() {
    let fixture = Fixture::new();
    fixture.global("[tools]\nexecution = 'workspace_write'");
    fixture.project(
        "[tools]\nexecution = 'disabled'\n[profiles.edit.tools]\nexecution = 'workspace_write'",
    );
    assert!(fixture
        .load(Some("edit"))
        .unwrap_err()
        .to_string()
        .contains("tools.execution"));
}

#[test]
fn project_can_require_sandbox_and_remove_network_from_global_opt_in() {
    let fixture = Fixture::new();
    fixture.global("[sandbox]\nrequired = false\nnetwork = true");
    fixture.project("[sandbox]\nrequired = true\nnetwork = false");
    let resolved = fixture.load(None).unwrap();
    assert!(resolved.config.sandbox.required);
    assert!(!resolved.config.sandbox.network);
}

#[test]
fn project_cannot_redirect_provider_credentials() {
    for contents in [
        "[provider]\nbase_url = 'https://other.example/v1'",
        "[provider]\napi_key_env = 'OTHER_SECRET'",
    ] {
        let fixture = Fixture::new();
        fixture.global("[provider]\nbase_url = 'https://trusted.example/v1'\napi_key_env = 'CODEAGENT_API_KEY'");
        fixture.project(contents);
        assert!(fixture
            .load(None)
            .unwrap_err()
            .to_string()
            .contains("project configuration cannot change provider."));
    }
}

#[test]
fn matching_project_provider_identity_is_allowed() {
    let fixture = Fixture::new();
    let content =
        "[provider]\nbase_url = 'https://trusted.example/v1'\napi_key_env = 'CODEAGENT_API_KEY'";
    fixture.global(content);
    fixture.project(content);
    fixture.load(None).unwrap();
}

#[test]
fn untrusted_layers_cannot_start_extension_processes_or_change_provider_protocol() {
    let executable = std::env::current_exe().unwrap();
    let quoted = serde_json::to_string(&executable).unwrap();
    for layer in [
        format!("[mcp_servers.example]\ncommand={quoted}\nenabled_tools=['echo']"),
        format!("[[hooks.before_turn]]\ncommand={quoted}"),
        "[features]\nsubagents=true".to_owned(),
        "[provider]\nprotocol='anthropic_messages'".to_owned(),
    ] {
        let fixture = Fixture::new();
        fixture.project(&layer);
        assert!(fixture.load(None).is_err());
    }
    let fixture = Fixture::new();
    fixture.global("[profiles.future.hooks]\nunknown_event=[]");
    assert!(fixture.load(None).is_err());
}

#[test]
fn unknown_fields_are_errors_in_every_layer_and_never_echo_secret_text() {
    for contents in [
        "api_key = 'secret-sentinel-never-echo'",
        "[provider]\napi_key = 'secret-sentinel-never-echo'",
        "[sandbox]\npermissive = true",
        "[tools]\nexecution = 'secret-sentinel-never-echo'",
        "[features]\nremote_control = true",
        "[profiles.future]\nunsafe = true",
        "[profiles.future.sandbox]\npermissive = true",
    ] {
        let fixture = Fixture::new();
        fixture.global(contents);
        let error = format!("{:#}", fixture.load(None).unwrap_err());
        assert!(error.contains("invalid configuration schema"), "{error}");
        assert!(!error.contains("secret-sentinel-never-echo"));
    }
}

#[test]
fn embedded_endpoint_credentials_are_rejected_without_echoing_them() {
    for endpoint in [
        "https://user:secret-sentinel@host.example/v1",
        "https://host.example/v1?key=secret-sentinel",
        "https://host.example/v1#secret-sentinel",
    ] {
        let fixture = Fixture::new();
        fixture.global(&format!("[provider]\nbase_url = '{endpoint}'"));
        let error = format!("{:#}", fixture.load(None).unwrap_err());
        assert!(error.contains("provider.base_url"));
        assert!(!error.contains("secret-sentinel"));
    }
}

#[test]
fn invalid_key_reference_does_not_echo_accidental_key() {
    let fixture = Fixture::new();
    fixture.global("[provider]\napi_key_env = 'sk-secret-sentinel'");
    let error = format!("{:#}", fixture.load(None).unwrap_err());
    assert!(error.contains("environment variable name"));
    assert!(!error.contains("sk-secret-sentinel"));
}

#[test]
fn missing_or_invalid_profile_and_unknown_schema_fail_closed() {
    let fixture = Fixture::new();
    assert!(fixture
        .load(Some("missing"))
        .unwrap_err()
        .to_string()
        .contains("not found"));
    assert!(fixture
        .load(Some("../bad"))
        .unwrap_err()
        .to_string()
        .contains("profile name"));
    fixture.global("schema_version = 999");
    assert!(format!("{:#}", fixture.load(None).unwrap_err())
        .contains("unsupported configuration schema version"));
}

#[test]
fn explicitly_targeting_other_product_homes_is_rejected() {
    let fixture = Fixture::new();
    for home in [
        fixture.root.join(".codex"),
        fixture.root.join(".claude/nested"),
    ] {
        let error = ResolvedConfig::load(Some(&home), &fixture.cwd, None).unwrap_err();
        assert!(error.to_string().contains("must be separate"));
    }
}

#[test]
fn example_configuration_is_valid_and_keeps_execution_disabled() {
    let fixture = Fixture::new();
    fixture.global(include_str!("../../../config.example.toml"));
    let resolved = fixture.load(None).unwrap();
    assert_eq!(resolved.config.tools.execution, ToolExecution::Disabled);
    let profile = fixture.load(Some("inspect")).unwrap();
    assert_eq!(profile.config.tools.execution, ToolExecution::ReadOnly);
}
