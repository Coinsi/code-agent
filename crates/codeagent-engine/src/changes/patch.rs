//! Freeform edits use the pinned Codex grammar and parser. An isolated
//! extension owns dispatch so policy, approval and checkpoints apply before
//! any write. It never hands a patch to a shell or an independent executor.
use crate::{changes, context, local_state::*, permissions, workspace};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use codex_apply_patch::{Hunk, UpdateFileChunk};
use codex_extension_api::{
    ExtensionData, FunctionCallError, JsonToolOutput, ToolCall, ToolContributor, ToolExecutor,
    ToolExecutorFuture, ToolName, ToolOutput, ToolPayload, ToolSpec,
};
use codex_protocol::dynamic_tools::DynamicToolCallRequest;
use codex_protocol::protocol::{Event, EventMsg};
use codex_tools::{FreeformTool, FreeformToolFormat};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

const GRAMMAR: &str =
    include_str!("../../../../vendor/codex/codex-rs/core/assets/tools/apply_patch.lark");
const INPUT: usize = 512 << 10;
const TOTAL: usize = 4 << 20;
pub(crate) type Reply = oneshot::Sender<(bool, String)>;
pub(crate) type Request = (Event, Reply);

#[derive(Clone)]
pub(crate) struct Extension(pub mpsc::Sender<Request>);
impl ToolContributor for Extension {
    fn tools(
        &self,
        _: &ExtensionData,
        _: &ExtensionData,
    ) -> Vec<Arc<dyn for<'a> ToolExecutor<ToolCall<'a>>>> {
        vec![Arc::new(self.clone())]
    }
}
impl<'call> ToolExecutor<ToolCall<'call>> for Extension {
    fn tool_name(&self) -> ToolName {
        ToolName::plain("apply_patch")
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec::Freeform(FreeformTool{
            name:"apply_patch".into(),defer_loading:None,
            description:"Create, delete, move and update text files as one reversible checkpoint. Send a raw patch, not JSON. Use existing workspace-relative parent directories. Use exact unique context and read_file before deleting, moving or appending. Preserve unrelated edits.".into(),
            format:FreeformToolFormat{r#type:"grammar".into(),syntax:"lark".into(),definition:GRAMMAR.into()}
        })
    }
    fn handle<'a>(&'a self, call: ToolCall<'call>) -> ToolExecutorFuture<'a>
    where
        'call: 'a,
    {
        Box::pin(async move {
            let ToolPayload::Custom { input } = call.payload else {
                return Err(FunctionCallError::RespondToModel(
                    "Use the freeform patch format".into(),
                ));
            };
            if input.len() > INPUT {
                return Err(FunctionCallError::RespondToModel(
                    "Patch exceeds 512 KiB".into(),
                ));
            }
            let (tx, rx) = oneshot::channel();
            let event = Event {
                id: call.turn_id.clone(),
                msg: EventMsg::DynamicToolCallRequest(DynamicToolCallRequest {
                    call_id: call.call_id,
                    turn_id: call.turn_id,
                    started_at_ms: chrono::Utc::now().timestamp_millis(),
                    namespace: None,
                    tool: "apply_patch".into(),
                    arguments: json!({"input":input}),
                }),
            };
            let cancelled = || FunctionCallError::Fatal("Patch request cancelled".into());
            self.0.send((event, tx)).await.map_err(|_| cancelled())?;
            let (ok, text) = rx.await.map_err(|_| cancelled())?;
            let result = if ok {
                serde_json::from_str(&text).unwrap_or(json!(text))
            } else {
                json!({"error":text})
            };
            Ok(Box::new(JsonToolOutput::with_success(result, Some(ok))) as Box<dyn ToolOutput>)
        })
    }
}

fn clean_line(s: &str) -> &str {
    s.strip_suffix("\r\n")
        .or_else(|| s.strip_suffix('\n'))
        .unwrap_or(s)
}
fn locate(
    lines: &[&str],
    from: usize,
    pattern: &[String],
    eof: bool,
    remaining: &mut usize,
) -> Result<usize> {
    ensure!(!pattern.is_empty(), "empty match");
    let mut found = None;
    let start = if eof {
        from.max(lines.len().saturating_sub(pattern.len()))
    } else {
        from
    };
    for (i, window) in lines[start..].windows(pattern.len()).enumerate() {
        let mut matches = true;
        for (line, expected) in window.iter().zip(pattern) {
            *remaining = remaining
                .checked_sub(1 + line.len().min(expected.len()))
                .context("patch_too_complex: use smaller changes")?;
            if clean_line(line) != expected {
                matches = false;
                break;
            }
        }
        if matches {
            ensure!(
                found.is_none(),
                "edit_conflict: ambiguous patch context, include more surrounding lines"
            );
            found = Some(i + start);
        }
    }
    found.context("edit_conflict: exact patch context not found; read the file again")
}
fn update(
    old: &str,
    chunks: &[UpdateFileChunk],
    observed: bool,
    remaining: &mut usize,
) -> Result<String> {
    ensure!(
        old.as_bytes().iter().filter(|b| **b == b'\n').count() <= 300_000 && chunks.len() <= 256,
        "patch_too_complex"
    );
    let lines: Vec<_> = old.split_inclusive('\n').collect();
    let mut output = String::new();
    let mut cursor = 0;
    let newline = if lines
        .iter()
        .find(|s| s.ends_with('\n'))
        .is_some_and(|s| s.ends_with("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    for h in chunks {
        let mut from = cursor;
        if let Some(context) = &h.change_context {
            from = locate(
                &lines,
                from,
                std::slice::from_ref(context),
                false,
                remaining,
            )? + 1;
        }
        let begin = if h.old_lines.is_empty() {
            ensure!(
                observed,
                "edit_conflict: append requires a complete read_file in the same turn"
            );
            lines.len()
        } else {
            locate(&lines, from, &h.old_lines, h.is_end_of_file, remaining)?
        };
        for line in &lines[cursor..begin] {
            output.push_str(line);
        }
        cursor = begin + h.old_lines.len();
        let mut contexts = h.context_line_indices.iter().copied().peekable();
        for (index, line) in h.new_lines.iter().enumerate() {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push_str(newline)
            }
            if let Some(&(before, after)) = contexts.peek()
                && index == after
            {
                let source = lines.get(begin + before).context("invalid context line")?;
                ensure!(clean_line(source) == line, "invalid context mapping");
                output.push_str(source);
                contexts.next();
            } else {
                output.push_str(line);
                if cursor != lines.len()
                    || old.is_empty()
                    || old.ends_with('\n')
                    || index + 1 < h.new_lines.len()
                {
                    let ending = lines
                        .get(begin)
                        .filter(|l| l.ends_with('\n'))
                        .map_or(newline, |s| if s.ends_with("\r\n") { "\r\n" } else { "\n" });
                    output.push_str(ending);
                }
            }
        }
    }
    for line in &lines[cursor..] {
        output.push_str(line);
    }
    Ok(output)
}

pub(crate) struct Prepared {
    files: Vec<super::Change>,
    pub args: Value,
}
impl Prepared {
    pub fn preview(&self, root: &Path) -> Result<Value> {
        super::preview_files(root, &self.files)
    }
    pub fn apply(
        self,
        c: &ResolvedConfig,
        root: &Path,
        thread_id: Option<String>,
    ) -> Result<Value> {
        super::apply_files(c, root, self.files, thread_id)
    }
}
fn name(path: &Path) -> Result<&str> {
    let s = path.to_str().context("path_denied: invalid encoding")?;
    ensure!(
        !s.is_empty()
            && !path.is_absolute()
            && s.len() <= 1024
            && s.split(['\\', '/'])
                .all(|n| !n.is_empty() && n != "." && n != "..")
            && s.chars().all(|c| !c.is_control()),
        "path_denied: use relative paths without parent traversal"
    );
    Ok(s)
}

/// Compile exactly once. Between preview and install only immutable content
/// hashes travel, never a freshly interpreted patch against a later revision.
pub(crate) fn resolve(
    c: &ResolvedConfig,
    root: &Path,
    input: &str,
    reads: Option<&BTreeMap<String, String>>,
) -> Result<Prepared> {
    write_enabled(c)?;
    let policy = &c.config.policy;
    ensure!(
        !policy.tool_denied("edit_files") && !policy.tool_denied("apply_patch"),
        "policy_denied: patches disabled"
    );
    ensure!(
        input.len() <= INPUT
            && !input.contains('\0')
            && input.trim_start().starts_with("*** Begin Patch"),
        "invalid_patch: expected a text patch up to 512 KiB"
    );
    let parsed = codex_apply_patch::parse_patch(input).context("invalid_patch")?;
    ensure!(
        parsed.environment_id.is_none()
            && parsed.workdir.is_none()
            && (1..=32).contains(&parsed.hunks.len()),
        "invalid_patch: expected 1-32 local targets"
    );
    let mut files = Vec::new();
    let mut total = 0;
    let mut remaining = 32 << 20;
    let mut seen = std::collections::BTreeSet::new();
    let mut distinct = |s: &str| -> Result<()> {
        let path = changes::target(c, s)?;
        ensure!(
            seen.insert(path.to_string_lossy().to_lowercase()),
            "edit_conflict: duplicate patch target"
        );
        Ok(())
    };
    for hunk in parsed.hunks {
        // Hunk::path() points to the destination on a move. Pin the source first.
        let path = name(match &hunk {
            Hunk::UpdateFile { path, .. }
            | Hunk::AddFile { path, .. }
            | Hunk::DeleteFile { path } => path,
        })?
        .to_string();
        distinct(&path)?;
        if let Hunk::AddFile { contents, .. } = hunk {
            ensure!(
                super::current(c, root, &path)?.is_none(),
                "edit_conflict: destination exists"
            );
            files.push(super::Change {
                path,
                before: None,
                after: Some(put(root, contents.as_bytes())?),
            });
            continue;
        }
        let before = super::current(c, root, &path)?.context("edit_conflict: source is missing")?;
        total += before.bytes;
        ensure!(
            total <= TOTAL as u64,
            "patch_too_large: existing files exceed 4 MiB"
        );
        let last = reads.and_then(|map| map.get(&path));
        ensure!(
            last.is_none_or(|s| s == &before.sha256),
            "edit_conflict: source changed after read_file"
        );
        let observed = reads.is_none() || last.is_some();
        let (old, encoding) = workspace::decode(&get(root, &before)?)?;
        match hunk {
            Hunk::DeleteFile { .. } => {
                ensure!(
                    observed,
                    "edit_conflict: deletion requires a complete read_file in the same turn"
                );
                files.push(super::Change {
                    path,
                    before: Some(before),
                    after: None,
                });
            }
            Hunk::UpdateFile {
                chunks, move_path, ..
            } => {
                let updated = update(&old, &chunks, observed, &mut remaining)?;
                let after = put(root, &workspace::encode(&updated, encoding)?)?;
                if let Some(destination) = move_path {
                    ensure!(
                        observed,
                        "edit_conflict: move requires a complete read_file in the same turn"
                    );
                    let destination = name(&destination)?.to_string();
                    distinct(&destination)?;
                    ensure!(
                        super::current(c, root, &destination)?.is_none(),
                        "edit_conflict: move destination exists"
                    );
                    files.push(super::Change {
                        path: destination,
                        before: None,
                        after: Some(after),
                    });
                    files.push(super::Change {
                        path,
                        before: Some(before),
                        after: None,
                    });
                } else {
                    ensure!(after != before, "edit_unchanged: patch changes no bytes");
                    files.push(super::Change {
                        path,
                        before: Some(before),
                        after: Some(after),
                    });
                }
            }
            _ => bail!("invalid_patch: unexpected operation"),
        }
    }
    let edits=files.iter().map(|f|json!({"path":f.path,
        "operation":if f.before.is_none(){"create"}else if f.after.is_none(){"delete"}else{"replace"},
        "expected_sha256":f.before.as_ref().map(|v|&v.sha256),"after":f.after})).collect::<Vec<_>>();
    Ok(Prepared {
        files,
        args: json!({"input":input,"edits":edits}),
    })
}

pub fn review(c: &ResolvedConfig, input: &str, approval: Option<&str>) -> Result<Value> {
    ensure!(
        !c.config.sandbox.required
            && !c.config.sandbox.native
            && c.config.sandbox.docker_image.is_none()
            && !(c.config.features.hooks && !c.config.hooks.is_empty()),
        "policy_denied: manual patch requires direct workspace edits without hooks"
    );
    let root = root(c)?;
    let _guard = writing(c)?;
    let prepared = resolve(c, &root, input, None)?;
    permissions::approval(c, "apply_patch", &prepared.args)?;
    let authority = permissions::fingerprint(c)?;
    let rules = context::ToolRules::for_edit(c, &prepared.args)?;
    let proposed = prepared.preview(&root)?;
    ensure!(
        proposed
            .as_array()
            .is_some_and(|ps| ps.iter().all(|p| p["unified"].is_string())),
        "preview_too_large: use a smaller patch"
    );
    let binding = digest(&serde_json::to_vec(&json!([
        authority,
        prepared.args,
        proposed,
        rules.fingerprint()
    ]))?);
    let scope = approval
        .map(String::from)
        .unwrap_or_else(|| digest(format!("{binding}:{}", Uuid::new_v4()).as_bytes()));
    ensure!(
        scope.len() == 64 && scope.bytes().all(|b| b.is_ascii_hexdigit()),
        "approval_expired: invalid scope"
    );
    let file = directory(&root, "patch-approvals")?.join(format!("{scope}.json"));
    let now = chrono::Utc::now().timestamp_millis();
    if approval.is_none() {
        save(
            &file,
            &json!({"scope":scope,"binding":binding,"expires_ms":now+600_000}),
        )?;
        return Ok(
            json!({"scope_sha256":scope,"status":"approval_required","proposed":proposed,"expires_ms":now+600_000}),
        );
    }
    let receipt: Value = read(&file).context("approval_expired: preview required")?;
    ensure!(
        receipt["scope"] == scope
            && receipt["binding"] == binding
            && receipt["expires_ms"].as_i64().is_some_and(|v| v >= now),
        "approval_expired: preview again after any change or expiry"
    );
    permissions::revalidate(c, &authority)?;
    rules.recheck(c)?;
    save(&file, &json!({"scope":scope,"used":true}))?;
    prepared.apply(c, &root, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(old: &str, part: &str, observed: bool) -> Result<String> {
        let p = codex_apply_patch::parse_patch(&format!(
            "*** Begin Patch\n*** Update File: f\n{part}\n*** End Patch"
        ))?;
        let Hunk::UpdateFile { chunks, .. } = &p.hunks[0] else {
            unreachable!()
        };
        let mut remaining = 1 << 20;
        update(old, chunks, observed, &mut remaining)
    }
    #[test]
    fn strict_context_preserves_bytes() {
        assert_eq!(
            apply(
                "head\r\n中文\r\nlast",
                "@@\n head\n-中文\n+测试\n last",
                false
            )
            .unwrap(),
            "head\r\n测试\r\nlast"
        );
        assert_eq!(
            apply("old\r\nold\r\n", "@@\n-old\n+new\n*** End of File", false).unwrap(),
            "old\r\nnew\r\n"
        );
        assert_eq!(apply("old", "@@\n-old\n+new", false).unwrap(), "new");
        assert_eq!(apply("old", "@@\n+new", true).unwrap(), "old\nnew");
        assert_eq!(
            apply("1\nx\n2\nx\n", "@@ 2\n-x\n+y", false).unwrap(),
            "1\nx\n2\ny\n"
        );
    }
    #[test]
    fn ambiguous_or_unobserved_changes_fail() {
        assert!(apply("a\na\n", "@@\n-a\n+b", false).is_err());
        assert!(apply("a \n", "@@\n-a\n+b", true).is_err());
        assert!(apply("a\n", "@@\n+b", false).is_err());
        assert!(apply("a\nb\n", "@@\n-b\n+c\n@@\n-a\n+d", true).is_err());
    }
}
