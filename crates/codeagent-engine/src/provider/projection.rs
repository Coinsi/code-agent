//! Model-facing view for small windows. Upstream keeps as much as 20k
//! tokens of original user messages *in addition* to its summary. That
//! floor alone can exceed a local model's entire window. Only a typed
//! checkpoint in the live engine can authorize this lossy projection.
//! No edits to the rollout, original UI transcript or tool call history.
use codex_core_api::CodexThread;
use codex_protocol::models::{ContentItem, ResponseItem};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{OnceLock, Weak},
};

#[derive(Default)]
pub(super) struct View {
    pub thread: OnceLock<Weak<CodexThread>>,
    pub budget: Option<usize>,
}

pub(crate) fn limit(window: Option<i64>, threshold: Option<i64>) -> Option<usize> {
    // Unit is deliberately bytes, not a tokenizer-dependent promise. Leave
    // room for instructions, tools, the summary, and the next request.
    window
        .into_iter()
        .chain(threshold)
        .min()
        .filter(|n| *n <= 65_536)
        .map(|n| n.clamp(768, 65_536) as usize)
}

impl View {
    pub async fn apply(&self, body: &mut Value) -> Option<Value> {
        let budget = self.budget?;
        let items = body["input"].as_array_mut()?;
        let host = self.thread.get()?.upgrade()?;
        let snapshot = host.conversation_history_snapshot().await;
        let mut eligible = HashSet::<&str>::new();
        let mut checkpoint = None;
        let mut pending = HashSet::new();
        for item in snapshot.items() {
            let ResponseItem::Message {
                id: Some(id),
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
            let Some(kinds) = meta
                .content_item_kinds
                .as_ref()
                .filter(|k| !k.is_empty() && k.len() == content.len())
            else {
                continue;
            };
            if kinds.len() == 1 && kinds[0].0 == "compaction.summary" {
                checkpoint = Some(id.as_str());
                eligible.extend(pending.drain());
            } else if kinds.iter().all(|k| k.0 == "user.text")
                && content
                    .iter()
                    .all(|p| matches!(p, ContentItem::InputText { .. }))
            {
                pending.insert(id.as_str());
            }
        }
        project(items, &eligible, checkpoint?, budget)
    }
}

fn project(
    items: &mut Vec<Value>,
    ids: &HashSet<&str>,
    checkpoint: &str,
    budget: usize,
) -> Option<Value> {
    let end = items
        .iter()
        .position(|row| row["id"].as_str() == Some(checkpoint) && row["role"] == "user")?;
    let mut sizes = Vec::new();
    for (i, row) in items[..end].iter().enumerate() {
        if row["role"] != "user" || !row["id"].as_str().is_some_and(|id| ids.contains(id)) {
            continue;
        }
        let Some(blocks) = row["content"].as_array() else {
            continue;
        };
        if blocks.len() != 1 || blocks[0]["type"] != "input_text" {
            continue;
        }
        let Some(v) = blocks[0]["text"].as_str() else {
            continue;
        };
        sizes.push((i, v.len()));
    }
    let before = sizes.iter().map(|v| v.1).sum::<usize>();
    if before <= budget {
        return None;
    }
    // Water filling: keep short requirements intact, then split the remaining
    // space among long requests. For hundreds of old prompts, favor recency.
    let omit = sizes.len().saturating_sub((budget / 256).max(2));
    let dropped: HashSet<_> = sizes.drain(..omit).map(|v| v.0).collect();
    let mut left = budget;
    sizes.sort_by_key(|v| v.1);
    let mut shortened = 0;
    for (pos, &(index, len)) in sizes.iter().enumerate() {
        let allowance = left / (sizes.len() - pos);
        let block = &mut items[index]["content"][0]["text"];
        let text = block.as_str()?;
        if len > allowance {
            let hash = crate::local_state::digest(text.as_bytes());
            let marker = format!(
                "\n[Older request shortened after compaction, original {len} bytes, sha256 {hash}]\n"
            );
            let space = allowance.saturating_sub(marker.len());
            let head = text.floor_char_boundary(space / 2);
            let tail = text.ceil_char_boundary(len - (space - head));
            *block = json!(format!("{}{}{}", &text[..head], marker, &text[tail..]));
            shortened += 1;
        }
        left = left.saturating_sub(block.as_str()?.len());
    }
    let mut index = 0;
    items.retain(|_| {
        index += 1;
        !dropped.contains(&(index - 1))
    });
    Some(
        json!({"previous_user_bytes":before,"projected_user_bytes":budget-left,"shortened":shortened,
        "omitted":omit,"budget_bytes":budget,"checkpoint_sha256":crate::local_state::digest(checkpoint.as_bytes())}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn msg(id: &str, text: &str) -> Value {
        json!({"type":"message","role":"user","id":id,"content":[{"type":"input_text","text":text}]})
    }
    #[test]
    fn preserves_rules_current_turn_unicode_and_short_requirements() {
        let long = "界🙂".repeat(1000);
        let mut rows = vec![
            msg("req", "保留中国区"),
            msg("rules", &long),
            msg("large", &long),
            msg("s", "handoff"),
            msg("now", &long),
        ];
        let before = rows.clone();
        let ids = HashSet::from(["req", "large", "now"]);
        assert!(project(&mut rows, &ids, "absent", 1000).is_none());
        assert_eq!(rows, before);
        let r = project(&mut rows, &ids, "s", 1000).unwrap();
        for n in [0, 1, 3, 4] {
            assert_eq!(rows[n], before[n]);
        }
        assert_eq!(r["shortened"], 1);
        assert!(r["projected_user_bytes"].as_u64().unwrap() <= 1000);
        assert!(
            rows[2]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("sha256")
        );
    }
    #[test]
    fn many_old_prompts_do_not_starve_the_latest() {
        let names = (0..200).map(|i| i.to_string()).collect::<Vec<_>>();
        let mut rows = names
            .iter()
            .map(|s| msg(s, &"abc".repeat(400)))
            .collect::<Vec<_>>();
        rows.push(msg("s", "ok"));
        let ids = names.iter().map(String::as_str).collect();
        let r = project(&mut rows, &ids, "s", 768).unwrap();
        assert_eq!(r["omitted"], 197);
        assert_eq!(rows[2]["id"], "199");
        assert_eq!(rows.len(), 4);
    }
}
