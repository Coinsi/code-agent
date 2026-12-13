//! Scope of the configured command runner. Configuration never counts as a
//! successful probe. In particular Docker image lookup does not execute a
//! project image and makes no claim that the guest or mounts will work.
use anyhow::{Result, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use serde_json::{Value, json};

pub fn policy(c: &ResolvedConfig) -> Value {
    let cfg = &c.config;
    let sandbox = &cfg.sandbox;
    let backend = if sandbox.native {
        if sandbox.appcontainer {
            "appcontainer"
        } else if sandbox.wsl_distribution.is_some() {
            "wsl"
        } else if cfg!(target_os = "macos") {
            "seatbelt"
        } else if cfg!(target_os = "linux") {
            "bubblewrap"
        } else {
            "missing"
        }
    } else if sandbox.docker_image.is_some() {
        "docker"
    } else if sandbox.required {
        "missing"
    } else {
        "host"
    };
    let isolated = !matches!(backend, "host" | "missing");
    let enabled = cfg.features.exec
        && cfg.features.read
        && cfg.features.search
        && cfg.tools.execution != ToolExecution::Disabled
        && if isolated {
            !cfg.policy.tool_denied("run_command")
        } else {
            backend == "host"
                && crate::integrations::host(c).is_ok()
                && (!cfg.policy.tool_denied("run_program")
                    || !cfg.policy.tool_denied("exec_command"))
        };
    let files = match backend {
        "host" => "host_user",
        "missing" => "unavailable",
        "appcontainer" => "filtered_readonly_snapshot",
        _ if cfg.tools.execution == ToolExecution::WorkspaceWrite => "workspace_write",
        _ => "workspace_readonly",
    };
    let network = match backend {
        "host" => "host_user",
        "missing" => "unavailable",
        "appcontainer" => "no_capabilities",
        "docker" if sandbox.network => "bridge",
        "docker" => "none",
        "seatbelt" if !sandbox.network => "seatbelt_deny",
        _ if sandbox.network => "host_network",
        _ => "private_namespace",
    };
    let processes = match backend {
        "host" => "host_user",
        "appcontainer" => "appcontainer_job",
        "docker" => "container_pid",
        "wsl" | "bubblewrap" => "private_pid",
        "seatbelt" => "seatbelt_profile",
        _ => "unavailable",
    };
    let capabilities = json!({
        "scope":"command_runner",
        "backend":backend,"required":sandbox.required,"configured":isolated,
        "command_permitted_by_config":enabled,"workspace":files,"network":network,"processes":processes,
        "network_requested":sandbox.network,
        "writes_back":if !enabled{false}else{matches!(files,"host_user"|"workspace_write")},
        "versioned_file_edits_separate":true,"provider_and_external_services_separate":true,
        "job_object_is_sandbox":false,
        "limits":if backend=="docker" {json!({"pids":96,"memory_mib":512,"cpus":2,"uid":65534})}else{Value::Null},
        "wsl_distribution":sandbox.wsl_distribution,"image":sandbox.docker_image,
        "execution":cfg.tools.execution
    });
    let digest =
        crate::local_state::digest(&serde_json::to_vec(&capabilities).expect("serializable value"));
    json!({"revision":digest,"policy":capabilities})
}

pub async fn check(
    c: &ResolvedConfig,
    revision: Option<&str>,
    lookup_image: bool,
) -> Result<Value> {
    let mut report = policy(c);
    ensure!(
        revision.is_none_or(|id| report["revision"] == id),
        "configuration_changed: refresh command isolation settings"
    );
    let sb = &c.config.sandbox;
    let mut facts = Vec::new();
    let mut image_id = None;
    let mut error = None;
    let mut passed = None;
    let mut kind = "none";
    let status = if sb.native {
        kind = "isolated_smoke";
        match crate::native::probe(c).await {
            Ok(()) => {
                passed = Some(true);
                if sb.appcontainer {
                    facts.extend([
                        "cmd_output",
                        "appcontainer_token",
                        "appcontainer_sid",
                        "zero_capabilities",
                    ]);
                } else if cfg!(target_os = "macos") {
                    facts.push("sandbox_exec_output");
                } else {
                    facts.extend([
                        "shell_output",
                        "workspace_mount",
                        "hidden_host_paths",
                        "zero_capabilities",
                        "pid1_bwrap",
                        "readonly_probe_mount",
                    ]);
                    if !sb.network {
                        facts.push("no_external_network_interface")
                    }
                }
                "native_configured"
            }
            Err(e) => {
                error = Some(crate::terminals::display_text(&format!("{e:#}")));
                passed = Some(false);
                "unavailable"
            }
        }
    } else if let Some(image) = &sb.docker_image {
        if lookup_image {
            kind = "local_image_only";
            let check = async {
                crate::container::validate_workspace(&c.cwd, &c.home)?;
                crate::container::resolve_image(image).await
            }
            .await;
            match check {
                Ok(id) => {
                    facts.extend(["workspace_path", "local_image_digest"]);
                    image_id = Some(id);
                    "docker_configured"
                }
                Err(e) => {
                    error = Some(crate::terminals::display_text(&format!("{e:#}")));
                    "unavailable"
                }
            }
        } else {
            "docker_configured"
        }
    } else if sb.required {
        "unavailable"
    } else {
        "unisolated"
    };
    report["status"] = json!(status);
    report["probe_kind"] = json!(kind);
    report["probe_passed"] = json!(passed);
    report["probe_error"] = json!(error);
    report["observed"] = json!(facts);
    report["image_id"] = json!(image_id);
    report["required"] = json!(sb.required);
    report["native_path"] = json!(crate::native::available_for(c).ok());
    report["native_mode"] = json!(sb.native.then(|| crate::native::mode(c)));
    report["wsl_distribution"] = json!(sb.wsl_distribution);
    report["appcontainer"] = json!(sb.appcontainer);
    report["docker_image"] = json!(sb.docker_image);
    report["job_object_is_sandbox"] = json!(false);
    Ok(report)
}
