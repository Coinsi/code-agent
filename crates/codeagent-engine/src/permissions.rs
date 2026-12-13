//! Tool authorization occurs after before-tool hooks, immediately before dispatch.
use crate::local_state::digest;
use anyhow::{Context, Result, ensure};
use codeagent_config::{ApprovalPolicy, ResolvedConfig};
use serde_json::{Value, json};
use std::path::Path;

pub fn approval(c: &ResolvedConfig, name: &str, args: &Value) -> Result<bool> {
    let policy = &c.config.policy;
    ensure!(!policy.tool_denied(name), "policy_denied: blocked tool");
    let mut ask = policy.tool_ask(name)
        || (c.config.tools.approval == ApprovalPolicy::Strict
            && matches!(
                name,
                "edit_file"
                    | "edit_files"
                    | "apply_patch"
                    | "run_command"
                    | "run_program"
                    | "language_query"
                    | "remember_memory"
                    | "delegate_edits"
                    | "call_mcp_tool"
                    | "inspect_mcp"
            ));
    if name == "read_skill_resource" {
        ensure!(
            !policy.tool_denied("read_skill"),
            "policy_denied: disabled skill access"
        );
        ask |= policy.tool_ask("read_skill");
    }
    if matches!(name, "language_query" | "search_files") {
        ensure!(
            !policy.tool_denied("read_file"),
            "policy_denied: workspace reads disabled"
        );
        ask |= policy.tool_ask("read_file");
    }
    if let Some(raw) = match name {
        "web_fetch" => args["url"].as_str(),
        "web_search" => c.config.web.search_url.as_deref(),
        _ => None,
    } {
        let origin = url::Url::parse(raw)
            .context("invalid URL")?
            .origin()
            .ascii_serialization();
        ensure!(
            !policy.deny_origins.contains(&origin),
            "policy_denied: blocked web origin"
        );
        ask |= policy.ask_origins.contains(&origin);
    }
    if matches!(name, "edit_file" | "edit_files" | "apply_patch") {
        for change in args["edits"]
            .as_array()
            .map_or(std::slice::from_ref(args), Vec::as_slice)
        {
            for key in ["path", "destination"] {
                if let Some(value) = change[key].as_str() {
                    let path = Path::new(value);
                    policy.check(path)?;
                    ask |= policy.ask_edit(path);
                }
            }
        }
    }
    Ok(ask)
}
pub fn fingerprint(c: &ResolvedConfig) -> Result<String> {
    let mut config = c.config.clone();
    if let Some(m) = &c.local_mode {
        config.provider.base_url = Some(format!("gguf:{}", m.fingerprint));
    }
    Ok(digest(&serde_json::to_vec(
        &json!({"home":c.home,"cwd":c.cwd,"profile":c.profile,"config":config,"extensions":crate::packs::authority(c)?}),
    )?))
}
pub fn revalidate(c: &ResolvedConfig, expected: &str) -> Result<()> {
    let current = c
        .reload()
        .context("approval_expired: configuration no longer valid")?;
    ensure!(
        fingerprint(&current)? == expected,
        "approval_expired: effective permissions or configuration changed, start another turn"
    );
    Ok(())
}
pub fn bind(
    c: &ResolvedConfig,
    params: &Value,
    details: &mut Value,
    digest_before: &str,
) -> Result<String> {
    details["workspace"] = json!(dunce::simplified(&c.cwd));
    details["permissions"] = json!(c.config.tools);
    details["arguments"] = params.clone();
    let key = digest(&serde_json::to_vec(&json!([details, digest_before]))?);
    details["scope_sha256"] = json!(key);
    Ok(key)
}
