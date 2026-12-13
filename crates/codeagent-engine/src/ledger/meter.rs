//! Price only completed model responses observed during this run.
//! Engine TokenCount is a cumulative history projection, including inherited
//! messages on resume and fork. It is useful for context display, never billing.
use super::Price;
use codeagent_protocol::RunResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct Tokens {
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_write_input_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
    total_tokens: u64,
}
impl Tokens {
    fn valid(self) -> bool {
        self.cached_input_tokens <= self.input_tokens
            && self.cache_write_input_tokens <= self.input_tokens - self.cached_input_tokens
            && self.reasoning_output_tokens <= self.output_tokens
            && self.input_tokens.checked_add(self.output_tokens) == Some(self.total_tokens)
    }
    fn merge(&mut self, other: Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.cache_write_input_tokens = self
            .cache_write_input_tokens
            .saturating_add(other.cache_write_input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.reasoning_output_tokens = self
            .reasoning_output_tokens
            .saturating_add(other.reasoning_output_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
    }
}

#[derive(Default)]
pub(crate) struct Meter {
    known: Tokens,
    responses: u64,
    missing: u64,
    session: Value,
}
impl Meter {
    pub fn observe(&mut self, usage: &Value) {
        self.responses += 1;
        if let Ok(v) = serde_json::from_value::<Tokens>(usage.clone())
            && v.valid()
            && usage["total_tokens"].is_u64()
        {
            self.known.merge(v);
        } else {
            self.missing += 1;
        }
    }
    pub fn session(&mut self, info: Value) {
        self.session = info;
    }
    pub fn apply(&self, result: &mut RunResult, price: Option<Price>) {
        let complete = self.responses > 0 && self.missing == 0;
        let mut usage = if self.session.is_object() {
            self.session.clone()
        } else {
            json!({})
        };
        usage["measurement"] = json!("responses_in_run_v1");
        usage["responses"] = json!(self.responses);
        usage["unreported_responses"] = json!(self.missing);
        usage["known_turn_usage"] = json!(self.known);
        usage["turn_token_usage"] = if complete {
            json!(self.known)
        } else {
            Value::Null
        };
        result.cost = price.and_then(|p| p.cost(&usage));
        result.usage = Some(usage);
    }
    pub fn missing(&self) -> bool {
        self.missing > 0
    }
}

/// Polymorphic only for older on-disk results. A present null turn total
/// must never fall back to (or charge) the history total.
pub(crate) fn direct(usage: &Value) -> Option<u64> {
    usage
        .get("turn_token_usage")
        .unwrap_or(&usage["total_token_usage"])["total_tokens"]
        .as_u64()
}

#[derive(Default)]
pub(super) struct Account {
    totals: Tokens,
    has_totals: bool,
    known_cost: f64,
    unknown_cost: bool,
    unknown_usage: bool,
    legacy: Option<Value>,
    pub incomplete: u64,
}
impl Account {
    pub fn add(&mut self, row: &Value) {
        let data = &row["data"];
        let usage = &data["usage"];
        if usage["measurement"] != "responses_in_run_v1" {
            if usage["total_token_usage"].is_object() {
                self.legacy = Some(data.clone())
            } else {
                self.unknown_usage = true;
                self.unknown_cost = true;
                self.incomplete += 1;
            }
            return;
        }
        if direct(usage).is_none() {
            self.incomplete += 1;
            self.unknown_usage = true;
        }
        if let Ok(t) = serde_json::from_value::<Tokens>(usage["known_turn_usage"].clone())
            && t.valid()
        {
            self.has_totals |= direct(usage).is_some() || t.total_tokens > 0;
            self.totals.merge(t);
        }
        if let Some(cost) = data["cost"].as_f64() {
            self.known_cost += cost
        } else {
            self.unknown_cost = true
        }
    }
    pub fn finish(mut self) -> Value {
        // Historic traces did not distinguish inherited totals. Preserve those as
        // a separate estimate so old charges and fork history are never added twice.
        let historical = self.legacy.take();
        let legacy = historical
            .as_ref()
            .map(|data| json!({"usage":data["usage"]["total_token_usage"],"cost":data["cost"]}));
        if legacy.is_some() {
            self.unknown_cost = true;
            self.unknown_usage = true;
        }
        json!({"usage":self.has_totals.then_some(self.totals),"cost":(!self.unknown_cost).then_some(self.known_cost),
            "known_cost":self.known_cost,"unreported_runs":self.incomplete,"usage_complete":!self.unknown_usage,"legacy_estimate":legacy})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_is_not_history() {
        assert_eq!(
            direct(&json!({"turn_token_usage":null,"total_token_usage":{"total_tokens":100}})),
            None
        );
        assert_eq!(
            direct(&json!({"total_token_usage":{"total_tokens":100}})),
            Some(100)
        );
        let mut account = Account::default();
        account.add(&json!({"data":{"usage":{"total_token_usage":{"total_tokens":100}},"cost":1}}));
        let data = json!({"data":{"usage":{"measurement":"responses_in_run_v1","turn_token_usage":{"total_tokens":5},"known_turn_usage":{"input_tokens":4,"output_tokens":1,"total_tokens":5}},"cost":0.02}});
        account.add(&data);
        account.add(&data);
        let v = account.finish();
        assert_eq!(v["usage"]["total_tokens"], 10);
        assert_eq!(v["legacy_estimate"]["usage"]["total_tokens"], 100);
        assert!(v["cost"].is_null());
        assert_eq!(v["known_cost"], 0.04);
    }
}
