//! Ephemeral, owner-only snapshots for a browser tab. Not part of the provider
//! context, activity log, transcript, sync API, or companion protocol.
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const MAX_TAB: usize = 1536 << 10;
const MAX_TOTAL: usize = 16 << 20;
const MAX_TABS: usize = 64;
const TTL: Duration = Duration::from_secs(2 * 3600);

#[derive(Default)]
pub(super) struct Store(Mutex<HashMap<Uuid, Snapshot>>);

struct Snapshot {
    revision: Uuid,
    updated: Instant,
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    tab: Uuid,
    revision: Option<Uuid>,
    state: Option<Value>,
}

impl Store {
    pub fn access(&self, method: &str, params: Value) -> Result<Value> {
        let Request {
            tab,
            revision,
            state,
        } = serde_json::from_value(params)?;
        ensure!(!tab.is_nil(), "draft_invalid");
        let mut tabs = self.0.lock().unwrap_or_else(|p| p.into_inner());
        tabs.retain(|_, v| v.updated.elapsed() < TTL);
        let current = tabs.get(&tab);
        if method == "draft.get" {
            ensure!(revision.is_none() && state.is_none(), "draft_invalid");
            let Some(saved) = current else {
                return Ok(Value::Null);
            };
            return Ok(
                json!({"revision":saved.revision,"state":serde_json::from_slice::<Value>(&saved.bytes)?}),
            );
        }
        ensure!(
            method == "draft.save" && current.map(|s| s.revision) == revision,
            "draft_changed"
        );
        let Some(value) = state else {
            tabs.remove(&tab);
            return Ok(Value::Null);
        };
        ensure!(value.is_object(), "draft_invalid");
        let bytes = serde_json::to_vec(&value)?;
        let other_bytes: usize = tabs
            .iter()
            .filter(|(id, _)| **id != tab)
            .map(|(_, row)| row.bytes.len())
            .sum();
        ensure!(
            (current.is_some() || tabs.len() < MAX_TABS)
                && bytes.len() <= MAX_TAB
                && bytes.len() + other_bytes <= MAX_TOTAL,
            "draft_capacity"
        );
        let next = Uuid::new_v4();
        tabs.insert(
            tab,
            Snapshot {
                revision: next,
                updated: Instant::now(),
                bytes,
            },
        );
        Ok(json!({"revision":next}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_tab_and_overflow_cannot_replace_another_snapshot() -> Result<()> {
        let store = Store::default();
        let tab = Uuid::new_v4();
        let get = json!({"tab":tab});
        let start = json!({"tab":tab,"state":{"text":"草稿"}});
        let v = store.access("draft.save", start.clone())?;
        assert!(store.access("draft.save", start.clone()).is_err());
        assert!(
            store
                .access(
                    "draft.save",
                    json!({"tab":tab,"revision":v["revision"],"state":{"text":"a".repeat(MAX_TAB)}})
                )
                .is_err()
        );
        assert_eq!(
            store.access("draft.get", get.clone())?["state"],
            start["state"]
        );
        let other = Uuid::new_v4();
        assert!(store.access("draft.get", json!({"tab":other}))?.is_null());
        assert!(
            store
                .access("draft.save", json!({"tab":other,"revision":v["revision"]}))
                .is_err()
        );
        store.access("draft.save", json!({"tab":tab,"revision":v["revision"]}))?;
        assert!(store.access("draft.get", get.clone())?.is_null());
        store.access("draft.save", start)?;
        store.0.lock().unwrap().get_mut(&tab).unwrap().updated -= TTL;
        assert!(store.access("draft.get", get)?.is_null());
        Ok(())
    }
}
