//! Product wire types. Upstream payloads are explicitly namespaced, not wire-compatible promises.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA_VERSION: u32 = 1;
pub const UPSTREAM_COMMIT: &str = "a3d93e1e692f1144cf8685175a5d1f6bf7294f57";

/// Reproducible digest of project inputs. This identifies an artifact, not a signature.
pub fn build_info() -> Value {
    serde_json::json!({
        "schema":1,"version":env!("CARGO_PKG_VERSION"),"protocol":SCHEMA_VERSION,
        "upstream_commit":UPSTREAM_COMMIT,"source_sha256":env!("CODEAGENT_BUILD_SOURCE"),
        "lock_sha256":env!("CODEAGENT_BUILD_LOCK"),"inputs":env!("CODEAGENT_BUILD_INPUTS").parse::<usize>().unwrap(),
        "rustc":env!("CODEAGENT_BUILD_COMPILER"),"rust_version":env!("CARGO_PKG_RUST_VERSION"),
        "profile":env!("CODEAGENT_BUILD_PROFILE"),"host":env!("CODEAGENT_BUILD_HOST"),
        "target":env!("CODEAGENT_BUILD_TARGET"),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub schema_version: u32,
    pub event_id: String,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub item_id: Option<String>,
    /// Monotonic within this live stream. Durable replay uses the authoritative rollout offset.
    pub seq: u64,
    pub timestamp: String,
    pub causation_id: Option<String>,
    pub kind: String,
    pub data: Value,
}

impl Event {
    pub fn new(seq: u64, kind: impl Into<String>, data: Value) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            event_id: uuid::Uuid::new_v4().to_string(),
            thread_id: None,
            turn_id: None,
            item_id: None,
            seq,
            timestamp: chrono::Utc::now().to_rfc3339(),
            causation_id: None,
            kind: kind.into(),
            data,
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let event: Self = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if event.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported event schema version {}",
                event.schema_version
            ));
        }
        Ok(event)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Completed,
    Failed,
    Cancelled,
    ApprovalRequired,
    BudgetExceeded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunResult {
    pub schema_version: u32,
    pub status: RunStatus,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub message: Option<String>,
    pub error: Option<Failure>,
    pub elapsed_ms: u128,
    pub tool_calls: u64,
    pub usage: Option<Value>,
    pub cost: Option<f64>,
    /// usage.turn_token_usage is per run. Team totals add each worker once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<Value>,
    /// Location checks against the diff actually supplied, independent of semantic accuracy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Value>,
    pub upstream_commit: String,
    /// The engine rollout is the only authoritative history, never this output projection.
    pub history_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn future_event_kind_preserved_but_future_schema_rejected() {
        let mut event = Event::new(7, "future.kind", serde_json::json!({"opaque":true}));
        let encoded = serde_json::to_string(&event).unwrap();
        assert_eq!(Event::parse(&encoded).unwrap().kind, "future.kind");
        event.schema_version = 2;
        assert!(Event::parse(&serde_json::to_string(&event).unwrap()).is_err());
    }
}
