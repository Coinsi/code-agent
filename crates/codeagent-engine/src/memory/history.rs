//! Project notes are dynamic references. Preserve prior tool receipts for
//! operators, but do not reuse historical note text as a fresh authority.
use codex_history::RolloutItem;
use codex_protocol::models::{ContentItem, FunctionCallOutputPayload, ResponseItem};
use serde::Serialize;
use std::collections::BTreeSet;

pub(crate) const LABEL: &str =
    "saved project notes (reference only; use recall_memory for full values)";

pub(crate) fn saved_preview(kind: &str) -> bool {
    let Some(s) = kind
        .strip_prefix("additional_content.")
        .and_then(|v| v.strip_prefix(LABEL))
    else {
        return false;
    };
    s.is_empty() || s.starts_with(" [content=")
}

#[derive(Default, Serialize)]
pub(crate) struct Filter {
    previews: usize,
    calls: usize,
    outputs: usize,
    #[serde(skip)]
    pending: BTreeSet<String>,
    #[serde(skip)]
    legacy: BTreeSet<(String, usize)>,
    #[serde(skip)]
    unidentified: bool,
}

impl Filter {
    pub fn empty(&self) -> bool {
        self.previews + self.calls + self.outputs == 0
    }
    pub fn historical(&mut self, items: &mut [RolloutItem]) {
        for item in items {
            match item {
                RolloutItem::ResponseItem(row) => self.scrub(&mut row.item),
                RolloutItem::Compacted(rollup) => {
                    if let Some(replacement) = &mut rollup.replacement_history {
                        self.pending.clear();
                        for row in replacement {
                            self.scrub(&mut row.item)
                        }
                    }
                }
                _ => {}
            }
        }
        self.pending.clear();
    }
    fn scrub(&mut self, item: &mut ResponseItem) {
        match item {
            ResponseItem::Message {
                id,
                role,
                content,
                internal_chat_message_metadata_passthrough: Some(meta),
                ..
            } if role == "user" => {
                let Some(kinds) = &meta.content_item_kinds else {
                    return;
                };
                // Never identify these fragments from their visible markers.
                if kinds.iter().any(|k| saved_preview(&k.0)) && kinds.len() != content.len() {
                    self.unidentified = true;
                }
                for (index, (kind, block)) in kinds.iter().zip(content).enumerate() {
                    if saved_preview(&kind.0) {
                        let ContentItem::InputText { text } = block else {
                            self.unidentified = true;
                            continue;
                        };
                        if let Some(id) = id {
                            self.legacy.insert((id.to_string(), index));
                        } else {
                            self.unidentified = true;
                        }
                        *text = "[Historical project notes omitted. Use current notes if enabled.]"
                            .into();
                        self.previews += 1;
                    }
                }
            }
            ResponseItem::FunctionCall {
                name,
                call_id,
                arguments,
                encrypted_function_args,
                encrypted_content,
                ..
            } => {
                self.pending.remove(call_id);
                if matches!(name.as_str(), "remember_memory" | "recall_memory") {
                    self.pending.insert(call_id.clone());
                    // Do not persist an old value through previous_value or a query.
                    *arguments = "{}".into();
                    *encrypted_function_args = None;
                    *encrypted_content = None;
                    self.calls += 1;
                }
            }
            ResponseItem::FunctionCallOutput {
                call_id,
                name,
                output,
                ..
            } => {
                let matches = call_id.as_ref().is_some_and(|id| self.pending.remove(id));
                if matches || matches!(name.as_deref(), Some("remember_memory" | "recall_memory")) {
                    *output=FunctionCallOutputPayload::from_text(
                        r#"{"historical":true,"note":"Previous memory result withheld. Check the current project notes if enabled."}"#.into());
                    self.outputs += 1;
                }
            }
            _ => {}
        }
    }
}

// Resume may reload a rollout under the upstream writer lock after initial
// history was prepared. Validate the provider's actual input as well, including
// inline compaction, retries and follow-up requests within a single turn.
use crate::local_state::digest;
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex};

pub(crate) struct View {
    config: ResolvedConfig,
    authority: String,
    prompt: Option<String>,
    receipts: Mutex<BTreeMap<String, String>>,
    historical: std::sync::OnceLock<BTreeSet<(String, usize)>>,
}

impl View {
    pub fn new(config: &ResolvedConfig, authority: &str, prompt: Option<&str>) -> Self {
        Self {
            config: config.clone(),
            authority: authority.into(),
            prompt: prompt.map(|p| p.chars().take(4096).collect()),
            receipts: Default::default(),
            historical: Default::default(),
        }
    }
    /// The upstream store can refresh the history when it acquires its writer
    /// lock. A live projection may omit typed fragment annotations, so retain
    /// the message IDs and offsets verified in the locked original history.
    /// No user content is copied to this index or used as an identifier.
    pub fn bind(&self, prior: &Filter) -> Result<()> {
        ensure!(
            !prior.unidentified,
            "memory_revalidation_failed: project notes missing message metadata"
        );
        ensure!(
            self.historical.set(prior.legacy.clone()).is_ok(),
            "memory view already bound"
        );
        Ok(())
    }
    // Bind to the product's actual local result, not provider-chosen call IDs alone.
    pub fn receipt(&self, id: &str, answer: &Result<String>) {
        let mut receipts = self.receipts.lock().unwrap_or_else(|p| p.into_inner());
        let text = match answer {
            Ok(text) => text.clone(),
            Err(e) => format!("{e:#}"),
        };
        receipts.insert(id.into(), digest(text.as_bytes()));
    }
    pub fn apply<'h>(
        &self,
        history: impl Iterator<Item = &'h ResponseItem>,
        input: &mut Value,
    ) -> Result<Option<Value>> {
        let offered = |name: &str| {
            input["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
        };
        let recall = offered("recall_memory");
        let remember = offered("remember_memory");
        let preview = self.prompt.as_ref().filter(|_| recall);
        let items = input["input"]
            .as_array_mut()
            .context("missing input for memory view")?;
        let mut old = BTreeSet::new();
        if let Some(ledger) = self.historical.get() {
            old.extend(ledger.iter().map(|(id, i)| (id.as_str(), *i)));
        }
        let mut users = BTreeSet::new();
        for item in history {
            let ResponseItem::Message {
                id,
                role,
                content,
                internal_chat_message_metadata_passthrough: Some(meta),
                ..
            } = item
            else {
                continue;
            };
            if role != "user" {
                continue;
            }
            let Some(kinds) = &meta.content_item_kinds else {
                continue;
            };
            if kinds.iter().any(|k| saved_preview(&k.0)) {
                ensure!(
                    kinds.len() == content.len(),
                    "invalid project notes metadata"
                );
                let id = id.as_deref().context("unidentified project notes")?;
                for (index, kind) in kinds.iter().enumerate() {
                    if saved_preview(&kind.0) {
                        old.insert((id, index));
                    }
                }
            }
            if kinds.iter().any(|k| k.0 == "user.text")
                && let Some(id) = id
            {
                users.insert(id.as_str());
            }
        }
        // Only results observed by this invocation can be reused. Keep tool
        // boundaries even when the provider reuses a call ID on a later turn.
        let receipts = self
            .receipts
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let active = if preview.is_some() || (recall && !receipts.is_empty()) {
            crate::permissions::revalidate(&self.config, &self.authority)?;
            super::rank(&self.config, preview.map_or("", String::as_str), true)?
        } else {
            vec![]
        };
        let mut pending = BTreeMap::new();
        let mut hidden = 0;
        let mut anchor = None;
        for (i, row) in items.iter_mut().enumerate() {
            if row["role"] == "user"
                && let Some(id) = row["id"].as_str().map(str::to_owned)
            {
                if users.contains(id.as_str()) {
                    anchor = Some(i)
                }
                if !old.is_empty()
                    && let Some(content) = row["content"].as_array_mut()
                {
                    for (index, block) in content.iter_mut().enumerate() {
                        if old.contains(&(id.as_str(), index)) {
                            *block = json!({"type":"input_text","text":"[Historical project notes omitted. Use current notes if enabled.]"});
                            hidden += 1;
                        }
                    }
                }
            }
            let Some(id) = row["call_id"].as_str().map(str::to_owned) else {
                continue;
            };
            match row["type"].as_str() {
                Some("function_call") => {
                    pending.remove(&id);
                    let lookup = row["name"] == "recall_memory";
                    if lookup || row["name"] == "remember_memory" {
                        pending.insert(id, lookup);
                        row["arguments"] = json!("{}");
                        if let Some(map) = row.as_object_mut() {
                            map.remove("encrypted_function_args");
                            map.remove("encrypted_content");
                        }
                    }
                }
                Some("function_call_output") => {
                    let lookup = pending.remove(&id).or_else(|| match row["name"].as_str() {
                        Some("recall_memory") => Some(true),
                        Some("remember_memory") => Some(false),
                        _ => None,
                    });
                    if let Some(lookup) = lookup {
                        // A summary persists past this exchange. A tool-free
                        // compaction must not copy even a still-current receipt.
                        let valid = (if lookup { recall } else { remember })
                            && row["output"].as_str().is_some_and(|s| {
                                if receipts.get(&id) != Some(&digest(s.as_bytes())) {
                                    return false;
                                }
                                if !lookup {
                                    return true;
                                }
                                let Ok(rows) = serde_json::from_str::<Vec<Value>>(s) else {
                                    return false;
                                };
                                rows.iter().all(|r| {
                                    active.iter().any(|(k, n)| {
                                        r["key"] == *k && super::view(k, n, false) == *r
                                    })
                                })
                            });
                        if !valid {
                            row["output"] = json!(
                                r#"{"historical":true,"note":"Previous memory result withheld. Check current notes if enabled."}"#
                            );
                            hidden += 1;
                        }
                    }
                }
                _ => {}
            }
        }
        let mut added = 0;
        if preview.is_some()
            && let Some(notes) = super::summary(&active)?
        {
            let text = format!("<external_{LABEL}>{notes}</external_{LABEL}>");
            added = text.len();
            // Place before the latest real user input. After a compaction
            // without a surviving user input, insert after instructions.
            let at = anchor.unwrap_or_else(|| {
                items
                    .iter()
                    .take_while(|r| matches!(r["role"].as_str(), Some("developer" | "system")))
                    .count()
            });
            items.insert(at,json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]}));
        }
        Ok((added > 0 || hidden > 0)
            .then(|| json!({"preview_bytes":added,"memory_records_withheld":hidden})))
    }
}
