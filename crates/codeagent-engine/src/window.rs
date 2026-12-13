//! Bounded read-only context diagnostics. Never export arbitrary model input,
//! reasoning, tool output, credentials or raw attachments through this view.
use crate::{ledger, local_state::digest, session_ops};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::collections::VecDeque;

fn checkpoint(v: &Value, n: usize, anchors: &[&str]) -> Value {
    let data = &v["payload"];
    let summary = data["message"].as_str().unwrap_or_default();
    let rows = data["replacement_history"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut preserved = Vec::new();
    let mut original = 0;
    let mut rules = 0;
    let mut inputs = 0;
    for row in rows {
        if row["role"] != "user" && row["role"] != "developer" {
            continue;
        }
        let Some(kinds) =
            row["internal_chat_message_metadata_passthrough"]["content_item_kinds"].as_array()
        else {
            continue;
        };
        for (k, part) in kinds
            .iter()
            .zip(row["content"].as_array().into_iter().flatten())
        {
            let Some(text) = part["text"]
                .as_str()
                .filter(|_| part["type"] == "input_text")
            else {
                continue;
            };
            if k == "user.text" {
                inputs += 1;
                original += text.len();
                preserved.push(text);
            } else if k == "agents_md.instructions" {
                rules += text.len();
                preserved.push(text);
            }
        }
    }
    let flags = anchors
        .iter()
        .map(|anchor| {
            json!({"in_summary":summary.contains(anchor),
        "in_retained_text":preserved.iter().any(|v|v.contains(anchor))})
        })
        .collect::<Vec<_>>();
    let visible = summary
        .strip_prefix(include_str!(
            "../../../vendor/codex/codex-rs/prompts/templates/compact/summary_prefix.md"
        ))
        .unwrap_or(summary)
        .trim();
    let hidden = crate::memory::sensitive("summary", visible)
        || visible.to_ascii_lowercase().contains("<think>");
    let preview = if hidden {
        None
    } else {
        Some(
            visible
                .chars()
                .take(2048)
                .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                .collect::<String>(),
        )
    };
    json!({"number":n,"time":v["timestamp"].as_str(),"window_number":data["window_number"].as_u64(),
        "summary_sha256":digest(summary.as_bytes()),"summary_bytes":summary.len(),"summary_preview":preview,
        "preview_truncated":visible.chars().nth(2048).is_some(),"sensitive":hidden,
        "retained_items":rows.len(),"user_text_parts":inputs,"user_text_bytes":original,
        "instruction_bytes":rules,"anchors":flags})
}

pub fn inspect(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    let session = session_ops::select(c, selector)?;
    let trace = ledger::replay(c, &session.id, 0, 1)?;
    let sheet = crate::brief::receipt(c, &session.id)?;
    let anchors: Vec<_> = sheet["brief"]["pins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut entries = VecDeque::new();
    let raw = crate::workspace::bytes_file(&session.path, 256 << 20)?;
    let mut count = 0;
    let mut user_messages = 0;
    let mut tool_outputs = 0;
    let mut total_user_bytes = 0;
    let mut since = 0;
    let mut first = true;
    let mut complete = true;
    for line in raw.split_inclusive(|c| *c == b'\n') {
        if !line.ends_with(b"\n") && trace["active"] == true {
            complete = false;
            break;
        }
        let record: Value =
            serde_json::from_slice(line).context("invalid_session: corrupt history record")?;
        let kind = &record["type"];
        let payload = &record["payload"];
        if first {
            ensure!(
                kind == "session_meta" && payload["id"] == session.id,
                "invalid_session: metadata mismatch"
            );
            first = false;
        }
        if kind == "compacted" {
            count += 1;
            since = 0;
            if entries.len() == 16 {
                entries.pop_front();
            }
            entries.push_back(checkpoint(&record, count, &anchors));
        } else if kind == "response_item"
            && matches!(
                payload["type"].as_str(),
                Some("function_call_output" | "custom_tool_call_output")
            )
        {
            tool_outputs += 1;
        } else if let Some(("user", t)) = session_ops::message(&record) {
            user_messages += 1;
            since += 1;
            total_user_bytes += t.len();
        }
    }
    ensure!(!first, "invalid_session: empty history");
    let prefs = &c.config.provider;
    let usage = &trace["latest_result"]["usage"];
    let last = usage["last_token_usage"]["total_tokens"].as_u64();
    let capacity = usage["model_context_window"].as_u64();
    let mut projected = 0;
    let mut projection = None;
    let mut last_receipt = None;
    ledger::scan(&ledger::path(c, &session.id)?, |v| {
        let d = &v["data"];
        match v["kind"].as_str() {
            Some("context.projected") => {
                projected += 1;
                projection = Some(
                    json!({"previous_user_bytes":d["previous_user_bytes"].as_u64(),
                    "projected_user_bytes":d["projected_user_bytes"].as_u64(),"omitted":d["omitted"].as_u64(),
                    "shortened":d["shortened"].as_u64(),"at":v["timestamp"].as_str()}),
                );
            }
            Some("thread.started") => {
                last_receipt = Some(json!({"brief_revision":d["brief_revision"].as_u64(),
                 "historical_memory_filtered":d["historical_memory_filtered"],
                 "attachment_bytes":d["context_bytes"].as_u64(),"project_sources":d["source_count"].as_u64(),
                 "at":v["timestamp"].as_str()}))
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(
        json!({"schema_version":1,"id":session.id,"active":trace["active"],"complete_records":complete,
        "last_context_tokens":last,"last_effective_window":capacity,"last_available":capacity.zip(last).map(|(a,b)|a.saturating_sub(b)),
        "configured_window":prefs.context_window,"configured_threshold":prefs.auto_compact_token_limit,
        "projection_budget_bytes":crate::provider::projection_limit(prefs.context_window,prefs.auto_compact_token_limit),
        "projections":projected,"last_projection":projection,"last_request":last_receipt,
        "brief_revision":sheet["revision"],"pins":anchors,"history_bytes":raw.len(),"history_sha256":digest(&raw),
        "user_messages":user_messages,"user_bytes":total_user_bytes,"tool_outputs":tool_outputs,"since_checkpoint":since,
        "compactions":count,"checkpoints":entries.into_iter().rev().collect::<Vec<_>>()}),
    )
}
