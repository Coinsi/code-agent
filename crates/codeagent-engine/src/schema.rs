use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

const TYPES: &[&str] = &[
    "object", "array", "string", "integer", "number", "boolean", "null",
];
const KEYS: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "const",
    "anyOf",
    "oneOf",
    "allOf",
    "not",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minLength",
    "maxLength",
    "pattern",
    "minProperties",
    "maxProperties",
    "title",
    "description",
    "$schema",
    "default",
    "examples",
    "$comment",
];

/// Validate the portable subset locally before a task starts. Unknown constraints are rejected.
pub fn check(s: &Value, depth: usize) -> Result<()> {
    ensure!(depth < 48, "schema nesting limit exceeded");
    let obj = s.as_object().context("expected a schema object")?;
    for key in obj.keys() {
        ensure!(
            KEYS.contains(&key.as_str()),
            "unsupported schema keyword {key}"
        );
    }
    if let Some(dialect) = s.get("$schema") {
        // Declaration only. Never retrieve remote vocabularies or silently
        // accept unimplemented constraints from a custom dialect.
        let uri = dialect.as_str().context("invalid schema dialect")?;
        let uri = uri.strip_suffix('#').unwrap_or(uri);
        ensure!(
            depth == 0
                && matches!(
                    uri,
                    "https://json-schema.org/draft/2020-12/schema"
                        | "https://json-schema.org/draft/2019-09/schema"
                        | "https://json-schema.org/draft-07/schema"
                        | "http://json-schema.org/draft-07/schema"
                ),
            "unsupported schema dialect"
        );
    }
    ensure!(
        s.get("examples").is_none_or(Value::is_array),
        "examples must be an array"
    );
    if let Some(t) = s.get("type") {
        ensure!(
            t.as_str().is_some_and(|t| TYPES.contains(&t))
                || t.as_array().is_some_and(|a| !a.is_empty()
                    && a.iter()
                        .all(|t| t.as_str().is_some_and(|s| TYPES.contains(&s)))),
            "invalid schema type"
        );
    }
    if let Some(props) = s.get("properties") {
        for child in props
            .as_object()
            .context("properties must be an object")?
            .values()
        {
            check(child, depth + 1)?;
        }
    }
    if let Some(req) = s.get("required") {
        ensure!(
            req.as_array()
                .is_some_and(|a| a.iter().all(Value::is_string)),
            "required must list property names"
        );
    }
    if let Some(add) = s.get("additionalProperties")
        && !add.is_boolean()
    {
        check(add, depth + 1)?;
    }
    if let Some(items) = s.get("items") {
        check(items, depth + 1)?;
    }
    for k in ["anyOf", "oneOf", "allOf"] {
        if let Some(options) = s.get(k) {
            let options = options
                .as_array()
                .filter(|a| !a.is_empty())
                .with_context(|| format!("{k} must contain schemas"))?;
            for child in options {
                check(child, depth + 1)?;
            }
        }
    }
    if let Some(n) = s.get("not") {
        check(n, depth + 1)?;
    }
    if let Some(v) = s.get("uniqueItems") {
        ensure!(v.is_boolean(), "uniqueItems must be boolean");
    }
    for name in ["title", "description", "$comment"] {
        ensure!(
            s.get(name).is_none_or(Value::is_string),
            "{name} must be text"
        );
    }
    for (a, b) in [
        ("minLength", "maxLength"),
        ("minItems", "maxItems"),
        ("minProperties", "maxProperties"),
    ] {
        ensure!(
            [a, b].iter().all(|k| s.get(k).is_none_or(Value::is_u64)),
            "expected nonnegative {a} or {b}"
        );
        ensure!(
            s[a].as_u64().unwrap_or(0) <= s[b].as_u64().unwrap_or(u64::MAX),
            "inverted range {a} / {b}"
        );
    }
    for key in ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"] {
        ensure!(
            s.get(key).is_none_or(Value::is_number),
            "{key} must be a number"
        );
    }
    if let Some(p) = s.get("pattern") {
        pattern(p.as_str().context("pattern must be text")?)?;
    }
    if let Some(values) = s.get("enum") {
        ensure!(
            values.as_array().is_some_and(|a| !a.is_empty()),
            "enum must contain values"
        );
    }
    Ok(())
}
fn pattern(p: &str) -> Result<regex::Regex> {
    ensure!(p.len() <= 2048, "pattern too long");
    Ok(regex::RegexBuilder::new(p).size_limit(1 << 20).build()?)
}

fn is_type(name: &str, v: &Value) -> bool {
    match name {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|n| n.fract() == 0.0),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => false,
    }
}

pub(crate) fn validate(s: &Value, v: &Value, path: &str) -> Result<()> {
    if let Some(t) = s.get("type") {
        let valid = if let Some(name) = t.as_str() {
            is_type(name, v)
        } else {
            t.as_array()
                .is_some_and(|a| a.iter().any(|t| is_type(t.as_str().unwrap_or_default(), v)))
        };
        ensure!(valid, "{path}: unexpected value type");
    }
    if let Some(value) = s.get("const") {
        ensure!(value == v, "{path}: const mismatch");
    }
    if let Some(n) = v.as_f64() {
        ensure!(
            s["minimum"].as_f64().is_none_or(|x| n >= x)
                && s["maximum"].as_f64().is_none_or(|x| n <= x),
            "{path}: outside allowed range"
        );
        ensure!(
            s["exclusiveMinimum"].as_f64().is_none_or(|x| n > x)
                && s["exclusiveMaximum"].as_f64().is_none_or(|x| n < x),
            "{path}: outside exclusive range"
        );
    }
    if let Some(text) = v.as_str() {
        let n = text.chars().count() as u64;
        ensure!(
            s["minLength"].as_u64().is_none_or(|x| n >= x)
                && s["maxLength"].as_u64().is_none_or(|x| n <= x),
            "{path}: invalid string length"
        );
        if let Some(p) = s["pattern"].as_str() {
            ensure!(pattern(p)?.is_match(text), "{path}: pattern mismatch");
        }
    }
    if let Some(n) = v.as_array().map(|a| a.len() as u64) {
        ensure!(
            s["minItems"].as_u64().is_none_or(|x| n >= x)
                && s["maxItems"].as_u64().is_none_or(|x| n <= x),
            "{path}: invalid array length"
        );
        if s["uniqueItems"] == true {
            let mut seen = std::collections::HashSet::new();
            for item in v.as_array().into_iter().flatten() {
                ensure!(seen.insert(item), "{path}: duplicate items");
            }
        }
    }
    if let Some(allowed) = s["enum"].as_array() {
        ensure!(allowed.contains(v), "{path}: value outside enum");
    }
    if let Some(options) = s["anyOf"].as_array() {
        ensure!(
            options.iter().any(|o| validate(o, v, path).is_ok()),
            "{path}: no matching alternative"
        );
    }
    if let Some(options) = s["oneOf"].as_array() {
        ensure!(
            options
                .iter()
                .filter(|o| validate(o, v, path).is_ok())
                .take(2)
                .count()
                == 1,
            "{path}: expected exactly one matching schema"
        );
    }
    if let Some(options) = s["allOf"].as_array() {
        for child in options {
            validate(child, v, path)?;
        }
    }
    if let Some(n) = s.get("not") {
        ensure!(
            validate(n, v, path).is_err(),
            "{path}: matched excluded schema"
        );
    }
    if let Some(obj) = v.as_object() {
        let n = obj.len() as u64;
        ensure!(
            s["minProperties"].as_u64().is_none_or(|x| n >= x)
                && s["maxProperties"].as_u64().is_none_or(|x| n <= x),
            "{path}: invalid number of properties"
        );
        for key in s["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            ensure!(
                obj.contains_key(key),
                "{path}: missing required property {key}"
            );
        }
        for (key, child) in obj {
            if let Some(sub) = s["properties"].get(key) {
                validate(sub, child, &format!("{path}/{key}"))?;
            } else if s["additionalProperties"] == false {
                bail!("{path}: unexpected property {key}");
            } else if s["additionalProperties"].is_object() {
                validate(&s["additionalProperties"], child, &format!("{path}/{key}"))?;
            }
        }
    }
    if let (Some(array), Some(items)) = (v.as_array(), s.get("items")) {
        for (n, child) in array.iter().enumerate() {
            validate(items, child, &format!("{path}/{n}"))?;
        }
    }
    Ok(())
}

pub fn response(s: &Value, message: Option<&str>) -> Result<()> {
    let json: Value = serde_json::from_str(message.context("missing structured output")?)
        .context("invalid JSON response")?;
    validate(s, &json, "$")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn standard_dialect_is_not_an_override() {
        let s = json!({"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object",
            "properties":{"count":{"type":"integer","default":7,"examples":[7,9]}},"required":["count"]});
        check(&s, 0).unwrap();
        assert!(validate(&s, &json!({}), "$").is_err());
        assert!(validate(&s, &json!({"count":1}), "$").is_ok());
        assert!(check(&json!({"$schema":"https://example.invalid/schema"}), 0).is_err());
        assert!(check(&json!({"$schema":"http://json-schema.org/draft-07/schema#","$ref":"https://example.invalid/x"}),0).is_err());
    }
    #[test]
    fn portable_constraints() {
        let s = json!({"type":"array","minItems":1,"uniqueItems":true,"items":{"oneOf":[{"type":"integer","minimum":1,"exclusiveMaximum":5},{"type":"string","pattern":"^好","maxLength":2}]}});
        check(&s, 0).unwrap();
        assert!(validate(&s, &json!([2, "好啊"]), "$").is_ok());
        for value in [
            json!([]),
            json!([5]),
            json!([1, 1]),
            json!([0]),
            json!(["好好好"]),
            json!(["hi"]),
        ] {
            assert!(validate(&s, &value, "$").is_err());
        }
        for bad in [
            json!({"pattern":"("}),
            json!({"minLength":-1}),
            json!({"oneOf":[]}),
            json!({"minItems":2,"maxItems":1}),
        ] {
            assert!(check(&bad, 0).is_err());
        }
    }
}
