//! Optional per-turn allowlist for model edits. A completion criterion alone
//! does not imply permission to change or prohibit changes to other files.
use crate::{Mode, changes};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) struct EditScope<'a>(&'a [String]);

impl<'a> EditScope<'a> {
    pub fn new(
        c: &ResolvedConfig,
        mode: Mode,
        paths: Option<&'a [String]>,
        required: &[String],
    ) -> Result<Option<Self>> {
        let Some(paths) = paths else { return Ok(None) };
        ensure!(
            mode == Mode::Work
                && (1..=32).contains(&paths.len())
                && serde_json::to_vec(paths)?.len() <= 8192,
            "invalid_edit_scope: select 1–32 exact file paths (8 KiB maximum) in work mode"
        );
        crate::local_state::write_enabled(c)?;
        ensure!(
            !c.config.policy.tool_denied("edit_file") || !c.config.policy.tool_denied("edit_files"),
            "policy_denied: no checkpoint editor enabled"
        );
        let mut seen = BTreeSet::new();
        for path in paths {
            ensure!(
                !path.is_empty()
                    && path.len() <= 1024
                    && !path.contains('\\')
                    && !path.chars().any(char::is_control)
                    && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
                "invalid_edit_scope: use exact workspace paths with / and no . or .. components"
            );
            let key = if cfg!(windows) {
                path.to_lowercase()
            } else {
                path.to_owned()
            };
            ensure!(seen.insert(key), "invalid_edit_scope: duplicate file");
            // Refuse symlinks, private names, unsupported parents and denied targets
            // before a model request. Revalidate in the normal editor at dispatch.
            let target = changes::target(c, path)?;
            ensure!(
                !target.try_exists()? || target.is_file(),
                "invalid_edit_scope: expected a file"
            );
        }
        ensure!(
            required.iter().all(|x| paths.contains(x)),
            "invalid_edit_scope: every required change must be inside the selected files"
        );
        Ok(Some(Self(paths)))
    }

    // Keep the set explicit. Any future tool must be reviewed before being
    // exposed in this mode. Only separately selected checks can start programs.
    pub fn permits(name: &str) -> bool {
        matches!(
            name,
            "read_file"
                | "list_dir"
                | "search_files"
                | "read_skill"
                | "read_skill_resource"
                | "recall_memory"
                | "update_plan"
                | "edit_file"
                | "edit_files"
        )
    }

    pub fn check(&self, tool: &str, args: &Value) -> Result<()> {
        let edits = match tool {
            "edit_file" => std::slice::from_ref(args),
            "edit_files" => args["edits"]
                .as_array()
                .context("invalid_edit_scope: missing edits")?
                .as_slice(),
            _ => return Ok(()),
        };
        for edit in edits {
            self.file(&edit["path"])?;
            if edit["operation"] == "rename" || edit.get("destination").is_some() {
                self.file(&edit["destination"])?;
            }
        }
        Ok(())
    }

    fn file(&self, value: &Value) -> Result<()> {
        ensure!(
            value
                .as_str()
                .is_some_and(|s| self.0.iter().any(|p| p == s)),
            "edit_scope_denied: no changes made. Use exact source and destination paths from this list only: {}. Treat all other files as read-only, including dependencies, tests and fixtures.",
            serde_json::to_string(self.0)?
        );
        Ok(())
    }
}
