//! Bounded, thread-local operator notes and a model-maintained checklist.
//! Checklist progress never satisfies a required verification. User-owned
//! constraints can only be changed via the UI/CLI while a thread is idle.
use crate::{local_state::*, memory::sensitive, session_ops, sessions};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Brief {
    goal: String,
    constraints: Vec<String>,
    acceptance: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pins: Vec<String>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Item {
    step: String,
    status: String,
}
#[derive(Clone, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Progress {
    #[serde(default)]
    explanation: Option<String>,
    plan: Vec<Item>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    version: u32,
    revision: u64,
    thread_id: String,
    brief: Brief,
    progress: Progress,
    modified_utc: i64,
    last_writer: String,
}
fn text_ok(value: &str, limit: usize) -> bool {
    !value.contains('\0') && value.len() <= limit && !sensitive("note", value)
}
fn check(brief: &Brief, plan: &Progress) -> Result<()> {
    ensure!(
        brief.constraints.len() <= 24
            && brief.acceptance.len() <= 24
            && text_ok(&brief.goal, 3072)
            && brief
                .constraints
                .iter()
                .chain(&brief.acceptance)
                .all(|v| !v.trim().is_empty() && text_ok(v, 768)),
        "invalid_brief: keep the goal under 3 KiB, at most 24 short non-empty items per list, and omit credentials"
    );
    ensure!(
        brief.pins.len() <= 16
            && brief.pins.iter().all(|v| !v.trim().is_empty()
                && v.trim() == v
                && text_ok(v, 192)
                && !v.chars().any(char::is_control))
            && brief
                .pins
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == brief.pins.len(),
        "invalid_brief: up to 16 distinct exact values of 192 bytes each, no credentials or control characters"
    );
    ensure!(
        plan.plan.len() <= 32
            && plan.explanation.as_deref().is_none_or(|s| text_ok(s, 1024))
            && plan
                .plan
                .iter()
                .filter(|x| x.status == "in_progress")
                .count()
                <= 1
            && plan.plan.iter().all(|x| matches!(
                x.status.as_str(),
                "pending" | "in_progress" | "completed" | "blocked"
            ) && !x.step.trim().is_empty()
                && text_ok(&x.step, 768)),
        "invalid_plan: up to 32 short steps, at most one in_progress, no credentials"
    );
    ensure!(
        serde_json::to_vec(&(brief, plan))?.len() <= 12288,
        "brief_too_large: plan and brief exceed 12 KiB"
    );
    Ok(())
}
fn path(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    let tid = uuid::Uuid::parse_str(id)?.to_string();
    ensure!(tid == id, "invalid session id");
    Ok(directory(&root(c)?, "briefs")?.join(format!("{tid}.json")))
}
fn load(c: &ResolvedConfig, id: &str) -> Result<Sheet> {
    let p = path(c, id)?;
    clean_leaf(&p)?;
    if !p.try_exists()? {
        return Ok(Sheet {
            version: 1,
            thread_id: id.into(),
            revision: 0,
            brief: Brief::default(),
            progress: Progress::default(),
            modified_utc: 0,
            last_writer: "none".into(),
        });
    }
    let sheet: Sheet = read(&p)?;
    ensure!(
        sheet.version == 1 && sheet.thread_id == id,
        "unsupported brief"
    );
    check(&sheet.brief, &sheet.progress)?;
    Ok(sheet)
}
fn update(c: &ResolvedConfig, sheet: &mut Sheet, who: &str) -> Result<()> {
    check(&sheet.brief, &sheet.progress)?;
    sheet.revision = sheet.revision.checked_add(1).context("revision overflow")?;
    sheet.modified_utc = chrono::Utc::now().timestamp();
    sheet.last_writer = who.to_string();
    save(&path(c, &sheet.thread_id)?, sheet)
}
/// Session instructions are contextual references only. Never reinterpret a
/// project rule, a permission setting, or a previous tool result as a grant.
pub(crate) fn context(c: &ResolvedConfig, id: &str) -> Result<Option<(u64, String)>> {
    let sheet = load(c, id)?;
    if sheet.brief.goal.is_empty()
        && sheet.brief.constraints.is_empty()
        && sheet.brief.acceptance.is_empty()
        && sheet.brief.pins.is_empty()
        && sheet.progress.plan.is_empty()
    {
        return Ok(None);
    }
    Ok(Some((
        sheet.revision,
        json!({"operator_brief":sheet.brief,"unverified_progress":sheet.progress}).to_string(),
    )))
}
pub(crate) fn receipt(c: &ResolvedConfig, id: &str) -> Result<Value> {
    Ok(serde_json::to_value(load(c, id)?)?)
}
pub fn inspect(c: &ResolvedConfig, selector: &str) -> Result<Value> {
    let session = session_ops::select(c, selector)?;
    let mut info = receipt(c, &session.id)?;
    let trace = crate::ledger::replay(c, &session.id, 0, 1)?;
    info["active"] = trace["active"].clone();
    info["latest_run"] = json!({"status":trace["latest_result"]["status"],"verification":trace["latest_result"]["verification"]});
    Ok(info)
}
pub fn save_user(c: &ResolvedConfig, selector: &str, input: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Revision {
        revision: u64,
        brief: Brief,
        #[serde(default)]
        progress: Option<Progress>,
    }
    let args: Revision = serde_json::from_value(input.clone())?;
    let s = session_ops::select(c, selector)?;
    let id = codex_core_api::ThreadId::from_string(&s.id)?;
    let _lock = sessions::lock(&crate::prepare_engine_home(&c.home)?, id)?;
    let mut sheet = load(c, &s.id)?;
    ensure!(
        sheet.revision == args.revision,
        "brief_conflict: session plan changed, reload first"
    );
    sheet.brief = args.brief;
    if let Some(plan) = args.progress {
        sheet.progress = plan;
    }
    update(c, &mut sheet, "operator")?;
    Ok(serde_json::to_value(sheet)?)
}
pub(crate) fn progress(c: &ResolvedConfig, id: &str, args: &Value) -> Result<String> {
    // The engine holds the session lock for the full lifetime of a turn.
    let proposed: Progress = serde_json::from_value(args.clone())?;
    ensure!(!proposed.plan.is_empty(), "empty plan");
    let mut sheet = load(c, id)?;
    sheet.progress = proposed;
    update(c, &mut sheet, "assistant")?;
    Ok(json!({"revision":sheet.revision,"saved":true,"verified":false}).to_string())
}

pub(crate) fn tool() -> codex_protocol::dynamic_tools::DynamicToolSpec {
    crate::workspace::tool(
        "update_plan",
        "Replace this session's progress checklist. Use one in_progress step at most. Preserve blocked steps. A completed step is not evidence of verification. Never include credentials.",
        json!({"explanation":{"type":"string"},"plan":{"type":"array","minItems":1,"maxItems":32,
            "items":{"type":"object","additionalProperties":false,"required":["step","status"],"properties":{
            "step":{"type":"string","minLength":1,"maxLength":768},"status":{"type":"string","enum":["pending","in_progress","completed","blocked"]}}}
        }}),
        &["plan"],
    )
}
