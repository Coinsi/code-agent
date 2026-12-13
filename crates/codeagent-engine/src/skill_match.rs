//! Skill selection and prompt-only templates. No command, environment or
//! process expansion. Arguments are inserted once into untrusted context.
use crate::context::{self, Skill};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
type Catalog = BTreeMap<String, Skill>;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Policy {
    pub user_invocable: bool,
    pub allow_implicit: bool,
    pub argument_hint: Option<String>,
    pub parameters: Vec<String>,
    pub required: usize,
    pub config_sha256: Option<String>,
}
impl Policy {
    pub(crate) fn parse(
        header: Option<&serde_yaml::Value>,
        path: &Path,
        kind: &str,
    ) -> Result<Self> {
        let value = |k: &str| header.and_then(|v| v.get(k));
        let flag = |name: &str, default: bool| -> Result<bool> {
            value(name).map_or(Ok(default), |v| {
                v.as_bool()
                    .with_context(|| format!("invalid_skill: {name} must be a boolean"))
            })
        };
        let mut allow_implicit = !flag("disable-model-invocation", false)?;
        let mut config_sha256 = None;
        if kind == "skill" {
            let base = path.parent().context("invalid skill path")?;
            let rel = Path::new("agents/openai.yaml");
            if base.join(rel).try_exists()? {
                let p = crate::workspace::checked_path(base, rel, None)?;
                let raw = crate::workspace::bytes_file(&p, 64 << 10)?;
                config_sha256 = Some(crate::local_state::digest(&raw));
                let v: serde_yaml::Value = serde_yaml::from_slice(&raw)
                    .context("invalid_skill: invalid agents/openai.yaml")?;
                if let Some(entry) = v
                    .get("policy")
                    .and_then(|v| v.get("allow_implicit_invocation"))
                {
                    allow_implicit &= entry
                        .as_bool()
                        .context("invalid_skill: allow_implicit_invocation must be boolean")?;
                }
            }
        }
        let mut parameters = vec![];
        if let Some(names) = value("arguments") {
            for v in names
                .as_sequence()
                .context("invalid_skill: arguments must be a list")?
            {
                let name = v
                    .as_str()
                    .context("invalid_skill: expected an argument name")?;
                ensure!(
                    parameters.len() < 32
                        && name.len() <= 64
                        && name != "ARGUMENTS"
                        && name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
                        && name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                        && !parameters.iter().any(|p| p == name),
                    "invalid_skill: invalid or duplicate parameter"
                );
                parameters.push(name.to_owned());
            }
        }
        let required = value("codeagent-required-arguments").map_or(Ok(0), |v| {
            v.as_u64()
                .filter(|v| *v <= 32)
                .context("invalid_skill: codeagent-required-arguments must be 0-32")
        })? as usize;
        if required > 0 {
            allow_implicit = false;
        }
        let argument_hint = value("argument-hint")
            .and_then(|v| v.as_str())
            .map(|s| s.chars().take(240).collect());
        Ok(Self {
            allow_implicit,
            user_invocable: flag("user-invocable", true)?,
            argument_hint,
            parameters,
            required,
            config_sha256,
        })
    }
}

fn words(src: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let lower = src.to_lowercase();
    for piece in lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .take(2048)
    {
        if piece.is_ascii() {
            let word = piece
                .strip_suffix('s')
                .filter(|w| w.len() >= 4 && !w.ends_with('s'))
                .unwrap_or(piece);
            if (3..=60).contains(&word.len())
                && !matches!(
                    word,
                    "for"
                        | "from"
                        | "when"
                        | "the"
                        | "and"
                        | "this"
                        | "use"
                        | "user"
                        | "with"
                        | "into"
                        | "that"
                        | "you"
                        | "are"
                        | "not"
                        | "can"
                        | "please"
                        | "must"
                        | "skill"
                        | "help"
                        | "how"
                        | "using"
                        | "need"
                        | "should"
                )
            {
                keys.insert(word.to_owned());
            }
        } else {
            let chars = piece.chars().take(256).collect::<Vec<_>>();
            for pair in chars.windows(2) {
                if pair.iter().all(|c| !c.is_ascii()) {
                    let key = pair.iter().collect::<String>();
                    if !matches!(
                        key.as_str(),
                        "帮我"
                            | "请你"
                            | "进行"
                            | "一下"
                            | "这个"
                            | "如何"
                            | "需要"
                            | "一个"
                            | "可以"
                            | "能否"
                            | "使用"
                    ) {
                        keys.insert(key);
                    }
                }
            }
        }
    }
    keys
}
fn negative(prompt: &str) -> bool {
    let lower = format!(" {} ", prompt.to_lowercase());
    [
        " not ",
        "don't ",
        " do not",
        " without ",
        " avoid ",
        " never ",
        "instead of ",
        " no ",
        "不要",
        "别用",
        "无需",
        "不用",
        "不想",
        "不需要",
        "禁止",
        "排除",
        "不许",
        "并非",
        "不是",
    ]
    .iter()
    .any(|term| lower.contains(term))
}
#[derive(serde::Serialize, Clone)]
pub struct Match {
    pub name: String,
    pub score: usize,
    pub terms: Vec<String>,
    pub eligible: bool,
    pub user_invocable: bool,
}
pub fn suggest(catalog: &Catalog, prompt: &str) -> Vec<Match> {
    if negative(prompt) || prompt.trim_start().starts_with(['$', '/']) {
        return vec![];
    }
    let query = words(&prompt.chars().take(8192).collect::<String>());
    let mut found = vec![];
    for s in catalog.values().filter(|s| s.activation.allow_implicit) {
        let title = words(s.name.rsplit(':').next().unwrap_or(&s.name));
        let body = words(&s.description);
        let names = title.intersection(&query).count();
        let terms = body
            .union(&title)
            .filter(|s| query.contains(*s))
            .take(16)
            .cloned()
            .collect::<Vec<_>>();
        if terms.is_empty() {
            continue;
        }
        let score = terms.len() + names.min(3);
        let eligible =
            terms.len() >= 2 && (score >= 3 || body.len() <= 4 && terms.len() == body.len());
        found.push(Match {
            name: s.name.clone(),
            score,
            terms,
            eligible,
            user_invocable: s.activation.user_invocable,
        });
    }
    found.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
    found.truncate(8);
    found
}

fn split(src: &str) -> Result<Vec<String>> {
    let mut quote = None;
    let mut out = vec![];
    let mut current = String::new();
    let mut present = false;
    let mut chars = src.chars().peekable();
    while let Some(ch) = chars.next() {
        if quote == Some(ch) {
            quote = None;
            continue;
        }
        if ch == '\\'
            && quote != Some('\'')
            && chars.peek().is_some_and(|c| {
                matches!(*c, '"' | '\'' | '\\') || quote.is_none() && c.is_whitespace()
            })
        {
            current.push(chars.next().context("invalid escape")?);
            present = true;
            continue;
        }
        if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
            present = true;
            continue;
        }
        if quote.is_none() && ch.is_whitespace() {
            if present {
                out.push(std::mem::take(&mut current));
                present = false;
            }
            ensure!(out.len() <= 512, "skill_arguments: too many arguments");
        } else {
            current.push(ch);
            present = true;
        }
    }
    ensure!(
        quote.is_none(),
        "skill_arguments: unterminated quoted argument"
    );
    if present {
        out.push(current);
    }
    Ok(out)
}
pub fn render(skill: &Skill, args: &str) -> Result<String> {
    let source = context::read_skill(skill)?;
    let policy = &skill.activation;
    let re = regex::Regex::new(
        r"\\?\$(?:ARGUMENTS\[[0-9]+\]|ARGUMENTS\b|[0-9]+|[A-Za-z_][A-Za-z0-9_]*)",
    )?;
    let mut out = String::new();
    let mut previous = 0;
    let mut tokens = None;
    if policy.required > 0 {
        let fields = split(args)?;
        ensure!(
            fields.len() >= policy.required
                && fields[..policy.required]
                    .iter()
                    .all(|s| !s.trim().is_empty()),
            "skill_arguments: {} requires {} arguments. {}",
            skill.name,
            policy.required,
            policy.argument_hint.as_deref().unwrap_or_default()
        );
        tokens = Some(fields);
    }
    for m in re.find_iter(&source) {
        let raw = m.as_str();
        let id = raw.trim_start_matches('\\').trim_start_matches('$');
        let idx = id
            .strip_prefix("ARGUMENTS[")
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(id)
            .parse::<usize>()
            .ok();
        let named = policy.parameters.iter().position(|s| s == id);
        if id != "ARGUMENTS" && idx.is_none() && named.is_none() {
            continue;
        }
        out.push_str(&source[previous..m.start()]);
        if let Some(escaped) = raw.strip_prefix('\\') {
            out.push_str(escaped);
        } else if id == "ARGUMENTS" {
            out.push_str(args);
        } else if let Some(i) = idx.or(named) {
            if tokens.is_none() {
                tokens = Some(split(args)?);
            }
            out.push_str(
                tokens
                    .as_ref()
                    .and_then(|a| a.get(i))
                    .map_or(if named.is_some() { "" } else { raw }, String::as_str),
            );
        }
        previous = m.end();
        ensure!(
            out.len() <= 64 << 10,
            "context_too_large: expanded skill exceeds 64 KiB"
        );
    }
    out.push_str(&source[previous..]);
    ensure!(
        out.len() <= 64 << 10,
        "context_too_large: expanded skill exceeds 64 KiB"
    );
    Ok(out)
}
pub(crate) struct Selection {
    pub names: Vec<String>,
    pub args: String,
    pub matches: Vec<Match>,
    pub method: &'static str,
}
impl Selection {
    pub fn new(catalog: &Catalog, prompt: &str, manual: &[String], auto: bool) -> Result<Self> {
        let mut names = manual.to_vec();
        let mut args = prompt.trim();
        let mut method = if names.is_empty() {
            "catalog"
        } else {
            "explicit"
        };
        let first = args.split_whitespace().next().unwrap_or("");
        let token = first.strip_prefix('/').or_else(|| first.strip_prefix('$'));
        if let Some(key) = token.filter(|v| catalog.contains_key(*v)) {
            if !names.iter().any(|v| v == key) {
                names.push(key.into());
            }
            args = args[first.len()..].trim_start();
            method = if first.starts_with('/') {
                "slash"
            } else {
                "mention"
            };
        }
        let mut seen = BTreeSet::new();
        names.retain(|name| seen.insert(name.clone()));
        ensure!(names.len() <= 16, "skill_limit: at most 16 selected skills");
        for key in &names {
            let skill = catalog
                .get(key)
                .with_context(|| format!("skill_not_found: {key}"))?;
            ensure!(
                skill.activation.user_invocable,
                "skill_not_invocable: {key}"
            );
        }
        let matches = if names.is_empty() {
            suggest(catalog, args)
        } else {
            Vec::new()
        };
        if auto
            && let Some(first) = matches.first()
            && first.eligible
            && matches
                .get(1)
                .is_none_or(|other| !other.eligible || first.score >= other.score + 2)
        {
            names.push(first.name.clone());
            method = "automatic";
        }
        Ok(Self {
            names,
            args: args.into(),
            matches,
            method,
        })
    }
    pub fn audit(&self, catalog: &Catalog) -> Value {
        Value::Array(self.names.iter().filter_map(|name|catalog.get(name)).map(|s|json!({
            "name":s.name,"sha256":s.sha256,"path":s.path,"kind":s.kind,
            "mode":self.method,"config_sha256":s.activation.config_sha256,"arguments_sha256":crate::local_state::digest(self.args.as_bytes())
        })).collect())
    }
    pub(crate) fn permits(&self, skill: &Skill) -> bool {
        skill.activation.allow_implicit || self.names.contains(&skill.name)
    }
}
pub fn preview(c: &ResolvedConfig, prompt: &str) -> Result<Value> {
    ensure!(prompt.len() <= 64 << 10, "skill_arguments: input too long");
    ensure!(
        !c.config.policy.tool_denied("read_skill"),
        "policy_denied: reading skills disabled"
    );
    let catalog = context::skills(c)?;
    let selection = Selection::new(
        &catalog,
        prompt,
        &[],
        c.config.features.auto_skills
            && !c.config.policy.tool_denied("read_skill")
            && !c.config.policy.tool_ask("read_skill"),
    )?;
    let mut rendered = Vec::new();
    for name in &selection.names {
        let skill = &catalog[name];
        ensure!(
            !c.config.policy.tool_ask("read_skill"),
            "approval_required: skill preview unavailable under approval policy"
        );
        let text = render(skill, &selection.args)?;
        rendered.push(json!({"name":name,"sha256":skill.sha256,"rendered_sha256":crate::local_state::digest(text.as_bytes()),"body":text}));
    }
    Ok(
        json!({"activation":selection.method,"selected":selection.audit(&catalog),"matches":selection.matches,"rendered":rendered,
          "auto_skills":c.config.features.auto_skills,"permission_change":false,"model_calls":0}),
    )
}
pub(crate) fn same(c: &ResolvedConfig, original: &Skill) -> Result<()> {
    let current = context::skills(c)?;
    ensure!(
        current
            .get(&original.name)
            .is_some_and(|v| v.path == original.path
                && v.sha256 == original.sha256
                && v.activation.config_sha256 == original.activation.config_sha256),
        "skill_changed: selected skill or invocation policy changed, refresh catalog"
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes() {
        assert_eq!(
            split(r#"one "two words" 'three' four\ five "C:\docs\file" "" "#).unwrap(),
            vec![
                "one",
                "two words",
                "three",
                "four five",
                r"C:\docs\file",
                ""
            ]
        );
        assert!(split("two 'missing").is_err());
    }
    #[test]
    fn filters() {
        assert!(negative("do not translate this chapter"));
        assert!(negative("这一次先不要自动做翻译"));
        assert!(!negative("review notes about changes"));
    }
}
