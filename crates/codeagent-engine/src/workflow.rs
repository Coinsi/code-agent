//! User-initiated workflows. Parse a deliberately small Starlark subset to
//! an AST. No host evaluator, imports, file handles or process globals.
use crate::{changes, local_state::*, permissions, workspace};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use starlark_syntax::{
    dialect::Dialect,
    syntax::{
        AstModule,
        ast::{
            ArgumentP, AssignTargetP, AstAssignTarget, AstExpr, AstLiteral, AstStmt, BinOp, ExprP,
            StmtP,
        },
    },
};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Vars = BTreeMap<String, Value>;
const MAX_STEPS: usize = 4096;
const MAX_CALLS: usize = 64;
const MAX_OUTPUT: usize = 1 << 20;
const MAX_HEAP: usize = 12 << 20;
const MAX_DEPTH: usize = 36;
const MAX_PROGRAM: usize = 16 << 10;

fn dir(c: &ResolvedConfig) -> Result<PathBuf> {
    directory(&root(c)?, "workflows")
}
fn file(c: &ResolvedConfig, id: &str) -> Result<PathBuf> {
    Ok(dir(c)?.join(format!("{}.json", Uuid::parse_str(id)?)))
}
pub fn status(c: &ResolvedConfig, id: &str) -> Result<Value> {
    read_enabled(c)?;
    let p = file(c, id)?;
    let mut data: Value = read(&p)?;
    ensure!(
        data["version"] == 1 && data["id"] == id,
        "invalid workflow record"
    );
    if data["status"] == "running" && !crate::executions::leased(&p)? {
        data = read(&p)?;
        if data["status"] == "running" {
            data["status"] = json!("unknown");
        }
    }
    Ok(data)
}
pub fn cancel(c: &ResolvedConfig, id: &str) -> Result<Value> {
    ensure!(
        status(c, id)?["status"] == "running",
        "workflow is not running"
    );
    save(&file(c, id)?.with_extension("stop"), &true)?;
    Ok(json!({"id":id,"status":"stopping"}))
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    read_enabled(c)?;
    let mut records = Vec::new();
    for item in fs::read_dir(dir(c)?)? {
        let file = item?.path();
        if file.extension().is_some_and(|v| v == "json")
            && let Some(id) = file.file_stem().and_then(|v| v.to_str())
        {
            let mut data = status(c, id)?;
            if let Some(v) = data.as_object_mut() {
                v.remove("audit");
            }
            records.push(data);
        }
    }
    records.sort_by_key(|row| std::cmp::Reverse(row["created_ms"].as_i64().unwrap_or_default()));
    records.truncate(80);
    Ok(json!(records))
}
pub struct Start {
    pub path: PathBuf,
    pub expected: Option<String>,
    pub seconds: u64,
}
struct CallBudget {
    used: Arc<AtomicUsize>,
    limit: usize,
}
struct Env<'a> {
    c: &'a ResolvedConfig,
    model: bool,
    allow: Option<Vec<String>>,
    authority: String,
    source: Option<PathBuf>,
    audit: Value,
    record: PathBuf,
    ends: Instant,
    stop: CancellationToken,
    calls: CallBudget,
    steps: usize,
    spent: usize,
    output_bytes: usize,
    vars: Vars,
    reads: BTreeMap<String, String>,
    edits: Vec<Value>,
    results: Vec<Value>,
}
// Reject values built up in loops before a deep recursive clone or serialization.
fn size(v: &Value) -> Result<usize> {
    fn bound(v: &Value, depth: usize, left: &mut usize) -> Result<()> {
        ensure!(
            depth <= MAX_DEPTH && *left != 0,
            "workflow data budget exceeded"
        );
        *left -= 1;
        match v {
            Value::Array(a) => {
                for child in a {
                    bound(child, depth + 1, left)?;
                }
            }
            Value::Object(o) => {
                for child in o.values() {
                    bound(child, depth + 1, left)?;
                }
            }
            _ => (),
        }
        Ok(())
    }
    bound(v, 0, &mut 16384)?;
    Ok(serde_json::to_vec(v)?.len())
}
fn ident(target: &AstAssignTarget) -> Result<&str> {
    let AssignTargetP::Identifier(id) = &target.node else {
        bail!("expected a variable name")
    };
    let key = id.node.ident.as_str();
    ensure!(
        key.len() <= 80 && !matches!(key, "True" | "False" | "None"),
        "invalid variable name"
    );
    Ok(key)
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn at(v: &Value, key: &Value) -> Result<Value> {
    let selected = if let Some(text) = key.as_str() {
        v.get(text)
    } else {
        v.get(usize::try_from(
            key.as_u64()
                .context("expected a string key or nonnegative index")?,
        )?)
    };
    Ok(selected.context("missing value or invalid index")?.clone())
}
fn binary(x: Value, op: BinOp, y: Value) -> Result<Value> {
    match op {
        BinOp::Equal => Ok(json!(x == y)),
        BinOp::NotEqual => Ok(json!(x != y)),
        BinOp::In | BinOp::NotIn => {
            let found = match &y {
                Value::String(s) => s.contains(x.as_str().context("expected text to search")?),
                Value::Array(a) => a.contains(&x),
                Value::Object(o) => o.contains_key(x.as_str().context("expected a key")?),
                _ => bail!("membership requires a collection"),
            };
            Ok(json!(found == matches!(op, BinOp::In)))
        }
        BinOp::Add if x.is_string() && y.is_string() => Ok(Value::String(
            x.as_str().unwrap_or_default().to_owned() + y.as_str().unwrap_or_default(),
        )),
        BinOp::Add if x.is_array() && y.is_array() => {
            let (Value::Array(mut a), Value::Array(b)) = (x, y) else {
                unreachable!()
            };
            a.extend(b);
            Ok(Value::Array(a))
        }
        _ => {
            let x = x.as_i64().context("expected an integer")?;
            let y = y.as_i64().context("expected an integer")?;
            Ok(match op {
                BinOp::Add => json!(x.checked_add(y).context("overflow")?),
                BinOp::Subtract => json!(x.checked_sub(y).context("overflow")?),
                BinOp::Less => json!(x < y),
                BinOp::LessOrEqual => json!(x <= y),
                BinOp::Greater => json!(x > y),
                BinOp::GreaterOrEqual => json!(x >= y),
                _ => bail!("unsupported operation"),
            })
        }
    }
}
impl Env<'_> {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.stop.is_cancelled() && !self.record.with_extension("stop").try_exists()?,
            "workflow_cancelled"
        );
        ensure!(Instant::now() < self.ends, "workflow_timeout");
        Ok(())
    }
    fn tick(&mut self, depth: usize) -> Result<()> {
        self.steps += 1;
        ensure!(
            depth <= MAX_DEPTH && self.steps <= MAX_STEPS,
            "workflow instruction budget"
        );
        if self.steps.is_multiple_of(32) {
            self.check()?;
        }
        Ok(())
    }
    fn take(&mut self, value: &Value) -> Result<()> {
        let n = size(value)?;
        self.spent = self.spent.saturating_add(n + 32);
        ensure!(
            n <= MAX_OUTPUT && self.spent <= MAX_HEAP,
            "workflow data budget exceeded"
        );
        Ok(())
    }
    fn output(&mut self, value: Value) -> Result<()> {
        self.output_bytes += size(&value)?;
        ensure!(
            self.results.len() < 128 && self.output_bytes <= MAX_OUTPUT,
            "workflow output limit"
        );
        self.results.push(value);
        Ok(())
    }
    fn stmt(&mut self, s: &AstStmt, d: usize) -> Result<()> {
        self.tick(d)?;
        match &s.node {
            StmtP::Statements(items) => {
                for row in items {
                    self.stmt(row, d + 1)?;
                }
            }
            StmtP::Assign(a) => {
                let name = ident(&a.lhs)?;
                let value = self.expr(&a.rhs, d + 1)?;
                self.vars.insert(name.into(), value);
            }
            StmtP::Expression(e) => {
                self.expr(e, d + 1)?;
            }
            StmtP::If(e, yes) => {
                if truth(&self.expr(e, d + 1)?) {
                    self.stmt(yes, d + 1)?;
                }
            }
            StmtP::IfElse(e, choices) => {
                if truth(&self.expr(e, d + 1)?) {
                    self.stmt(&choices.0, d + 1)?;
                } else {
                    self.stmt(&choices.1, d + 1)?;
                }
            }
            StmtP::For(row) => {
                let name = ident(&row.var)?;
                let Value::Array(items) = self.expr(&row.over, d + 1)? else {
                    bail!("for expects a list")
                };
                ensure!(items.len() <= 128, "workflow loop limit");
                for item in items {
                    self.vars.insert(name.into(), item);
                    self.stmt(&row.body, d + 1)?;
                }
            }
            StmtP::Pass => (),
            _ => bail!("policy_denied: unsupported statement"),
        }
        Ok(())
    }
    fn expr(&mut self, e: &AstExpr, d: usize) -> Result<Value> {
        self.tick(d)?;
        let v = match &e.node {
            ExprP::Identifier(i) => match i.node.ident.as_str() {
                "True" => json!(true),
                "False" => json!(false),
                "None" => Value::Null,
                name => self.vars.get(name).context("unknown variable")?.clone(),
            },
            ExprP::Literal(AstLiteral::String(s)) => json!(s.node),
            ExprP::Literal(AstLiteral::Int(n)) => json!(n.node.to_string().parse::<i64>()?),
            ExprP::List(xs) | ExprP::Tuple(xs) => Value::Array(
                xs.iter()
                    .map(|v| self.expr(v, d + 1))
                    .collect::<Result<Vec<_>>>()?,
            ),
            ExprP::Dict(pairs) => {
                let mut map = serde_json::Map::new();
                for (key, value) in pairs {
                    let key = self
                        .expr(key, d + 1)?
                        .as_str()
                        .context("text keys required")?
                        .to_string();
                    ensure!(
                        map.insert(key, self.expr(value, d + 1)?).is_none(),
                        "duplicate key"
                    );
                }
                Value::Object(map)
            }
            ExprP::Index(pair) => at(&self.expr(&pair.0, d + 1)?, &self.expr(&pair.1, d + 1)?)?,
            ExprP::Dot(x, key) => at(&self.expr(x, d + 1)?, &json!(key.node))?,
            ExprP::Not(x) => json!(!truth(&self.expr(x, d + 1)?)),
            ExprP::If(parts) => {
                if truth(&self.expr(&parts.0, d + 1)?) {
                    self.expr(&parts.1, d + 1)?
                } else {
                    self.expr(&parts.2, d + 1)?
                }
            }
            ExprP::Op(left, op, right) => {
                let a = self.expr(left, d + 1)?;
                match op {
                    BinOp::And => {
                        if truth(&a) {
                            self.expr(right, d + 1)?
                        } else {
                            a
                        }
                    }
                    BinOp::Or => {
                        if truth(&a) {
                            a
                        } else {
                            self.expr(right, d + 1)?
                        }
                    }
                    _ => binary(a, *op, self.expr(right, d + 1)?)?,
                }
            }
            ExprP::Call(name, params) => {
                let ExprP::Identifier(f) = &name.node else {
                    bail!("policy_denied: direct calls only")
                };
                let mut args = Vec::new();
                for a in &params.args {
                    let ArgumentP::Positional(v) = &a.node else {
                        bail!("positional arguments required")
                    };
                    args.push(self.expr(v, d + 1)?);
                }
                self.call(f.node.ident.as_str(), args)?
            }
            _ => bail!("policy_denied: unsupported expression"),
        };
        self.take(&v)?;
        Ok(v)
    }
    fn call(&mut self, op: &str, args: Vec<Value>) -> Result<Value> {
        let s = |v: &Value| v.as_str().map(String::from).context("expected text");
        match (op, args.as_slice()) {
            ("len", [v]) => Ok(json!(match v {
                Value::String(s) => s.chars().count(),
                Value::Array(a) => a.len(),
                Value::Object(o) => o.len(),
                _ => bail!("len expects a collection"),
            })),
            ("emit", [result]) => {
                self.output(result.clone())?;
                Ok(Value::Null)
            }
            ("require", [condition]) => {
                ensure!(condition == true, "workflow assertion failed");
                Ok(json!(true))
            }
            ("read", [path]) => self.one("read_file", json!({"path":s(path)?})),
            ("read", [path, start, limit]) => self.one(
                "read_file",
                json!({"path":s(path)?,"start_line":start,"limit":limit}),
            ),
            ("read_many", [Value::Array(files)]) => {
                let inputs = files
                    .iter()
                    .map(|v| Ok(json!({"path":s(v)?})))
                    .collect::<Result<Vec<_>>>()?;
                Ok(Value::Array(self.batch("read_file", inputs)?))
            }
            ("files", [glob]) => self.one("list_dir", json!({"glob":s(glob)?})),
            ("grep", [pattern]) => self.one(
                "search_files",
                json!({"pattern":s(pattern)?,"literal":true}),
            ),
            ("grep", [pattern, glob]) => self.one(
                "search_files",
                json!({"pattern":s(pattern)?,"literal":true,"glob":s(glob)?}),
            ),
            ("tool", [name, params]) if params.is_object() => self.one(&s(name)?, params.clone()),
            ("propose", [Value::Object(_)]) if !self.model => {
                ensure!(self.edits.len() < 32, "at most 32 proposals");
                let mut edit = args[0].clone();
                let op = argument(&edit, "operation")?;
                ensure!(
                    matches!(op, "create" | "replace" | "splice" | "rename" | "delete"),
                    "invalid edit operation"
                );
                for (k, v) in edit.as_object().context("invalid proposal")? {
                    ensure!(
                        matches!(
                            k.as_str(),
                            "path" | "operation" | "old_text" | "text" | "destination"
                        ) && v.is_string(),
                        "invalid proposal field"
                    );
                }
                let path = argument(&edit, "path")?;
                if op != "create" {
                    edit["expected_sha256"] = json!(
                        self.reads
                            .get(path)
                            .context("read the complete target before making a proposal")?
                    );
                }
                self.edits.push(edit);
                Ok(json!(true))
            }
            _ => bail!("policy_denied: unknown workflow function or invalid arguments"),
        }
    }
    fn audit(&mut self, event: Value) -> Result<()> {
        self.audit["audit"]
            .as_array_mut()
            .context("bad workflow state")?
            .push(event);
        save(&self.record, &self.audit)
    }
    fn one(&mut self, op: &str, p: Value) -> Result<Value> {
        self.batch(op, vec![p])?
            .pop()
            .context("empty operation result")
    }
    fn batch(&mut self, op: &str, params: Vec<Value>) -> Result<Vec<Value>> {
        self.check()?;
        let tool = match op {
            "workspace.read" | "read_file" => "read_file",
            "workspace.search" if !self.model => "search_files",
            "search_files" => "search_files",
            "list_dir" => "list_dir",
            "session.list" if !self.model => "session.list",
            _ => bail!("policy_denied: unsupported workflow operation"),
        };
        ensure!(
            params.len() <= 32
                && self
                    .allow
                    .as_ref()
                    .is_none_or(|a| a.iter().any(|k| k == tool)),
            "policy_denied: excluded tool or large batch"
        );
        for p in &params {
            ensure!(
                !permissions::approval(self.c, tool, p)?,
                "approval_required: interactive tool excluded from workflow"
            );
            if tool != "session.list" && op != "workspace.search" {
                let spec = workspace::specs(self.c)
                    .into_iter()
                    .find_map(|s| match s {
                        codex_protocol::dynamic_tools::DynamicToolSpec::Function(f)
                            if f.name == tool =>
                        {
                            Some(f.input_schema)
                        }
                        _ => None,
                    })
                    .context("policy_denied: unavailable tool")?;
                crate::schema::validate(&spec, p, "arguments")?;
            }
        }
        let mut answers = Vec::new();
        for batch in params.chunks(4) {
            self.check()?;
            self.revalidate()?;
            let first = self
                .calls
                .used
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                    n.checked_add(batch.len())
                        .filter(|v| *v <= self.calls.limit)
                })
                .map_err(|_| anyhow::anyhow!("workflow tool budget"))?;
            for (i, p) in batch.iter().enumerate() {
                self.audit(json!({"call":first+i+1,"tool":tool,"phase":"started","arguments_sha256":digest(&serde_json::to_vec(p)?)}))?;
            }
            let ts = Instant::now();
            let results = std::thread::scope(|scope| {
                let mut tasks = Vec::new();
                for p in batch {
                    let script = &*self;
                    tasks.push(scope.spawn(move || {
                        if op == "workspace.search" {
                            crate::search::query_checked(
                                script.c,
                                argument(p, "query")?,
                                20,
                                &|| script.check(),
                            )
                        } else if op == "session.list" {
                            crate::session_ops::query_checked(
                                script.c,
                                p["query"].as_str().unwrap_or(""),
                                p["archived"] == true,
                                0,
                                100,
                                &|| script.check(),
                            )
                        } else {
                            let text =
                                workspace::execute_checked(script.c, tool, p, &|| script.check())?;
                            Ok(serde_json::from_str(&text)?)
                        }
                    }));
                }
                tasks
                    .into_iter()
                    .map(|task| {
                        task.join()
                            .unwrap_or_else(|_| Err(anyhow::anyhow!("read worker panicked")))
                    })
                    .collect::<Vec<_>>()
            });
            for (i, result) in results.iter().enumerate() {
                let output = result
                    .as_ref()
                    .ok()
                    .map(|v| digest(v.to_string().as_bytes()));
                self.audit(
                    json!({"call":first+i+1,"tool":tool,"phase":"finished","success":result.is_ok(),
                    "elapsed_batch_ms":ts.elapsed().as_millis(),"output_sha256":output}),
                )?;
            }
            for (p, result) in batch.iter().zip(results) {
                let v = result?;
                self.take(&v)?;
                if tool == "read_file" && v["complete"] == true {
                    self.reads
                        .insert(argument(p, "path")?.into(), argument(&v, "sha256")?.into());
                }
                answers.push(v);
            }
        }
        self.check()?;
        Ok(answers)
    }
    fn revalidate(&self) -> Result<()> {
        permissions::revalidate(self.c, &self.authority)?;
        if let Some(path) = &self.source {
            let p = workspace::checked_path(&self.c.cwd, path, Some(&self.c.home))?;
            ensure!(
                digest(&workspace::bytes_file(&p, 1 << 20)?) == self.audit["source_sha256"],
                "approval_expired: program changed"
            );
        }
        Ok(())
    }
    fn evaluate(&mut self, source: &str, legacy: bool, expected: Option<&str>) -> Result<Value> {
        self.check()?;
        if legacy {
            let spec: Value = serde_json::from_str(source)?;
            ensure!(spec["version"] == 1, "unsupported workflow version");
            let steps = spec["steps"].as_array().context("missing steps")?;
            ensure!(
                !steps.is_empty() && steps.len() <= MAX_CALLS,
                "workflow step budget"
            );
            for (i, step) in steps.iter().enumerate() {
                let method = argument(step, "method")?;
                ensure!(
                    matches!(
                        method,
                        "workspace.read" | "workspace.search" | "session.list"
                    ),
                    "policy_denied: unsupported workflow operation"
                );
                let v = self.one(
                    method,
                    step.get("params").cloned().unwrap_or_else(|| json!({})),
                )?;
                self.output(json!({"step":i,"method":method,"result":v}))?;
            }
        } else {
            ensure!(
                !source.trim().is_empty() && source.len() <= MAX_PROGRAM,
                "workflow source must be 1..16384 bytes"
            );
            // Bound AST construction and drop depth even for malformed syntax.
            ensure!(
                source
                    .bytes()
                    .filter(|b| !b.is_ascii_alphanumeric() && !b.is_ascii_whitespace())
                    .count()
                    <= 768
                    && source.split_ascii_whitespace().count() <= 1024,
                "program too complex"
            );
            let mut dialect = Dialect::Standard;
            dialect.enable_load = false;
            dialect.enable_def = false;
            dialect.enable_lambda = false;
            dialect.enable_top_level_stmt = true;
            let module =
                AstModule::parse("workflow.star", source.to_owned(), &dialect).map_err(|_| {
                    anyhow::anyhow!("invalid workflow syntax or unsupported language feature")
                })?;
            self.stmt(module.statement(), 0)?;
        }
        self.check()?;
        self.revalidate()?;
        let mut result = json!({"results":self.results});
        if self.edits.is_empty() {
            ensure!(expected.is_none(), "approval_expired: no edits");
            return Ok(result);
        }
        let c = self.c;
        write_enabled(c)?;
        ensure!(
            !self.model
                && !c.config.sandbox.native
                && c.config.sandbox.docker_image.is_none()
                && !c.config.sandbox.required
                && !(c.config.features.hooks && !c.config.hooks.is_empty()),
            "policy_denied: workflow edits require the direct file backend without external hooks"
        );
        let args = json!({"edits":self.edits});
        permissions::approval(c, "edit_files", &args)?;
        self.calls
            .used
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                n.checked_add(1).filter(|v| *v <= self.calls.limit)
            })
            .map_err(|_| anyhow::anyhow!("workflow tool budget"))?;
        let base = root(c)?;
        let _guard = writing(c)?;
        let patches = changes::proposed(c, &base, "edit_files", &args)?;
        ensure!(
            patches
                .as_array()
                .is_some_and(|ps| ps.iter().all(|p| p["unified"].is_string())),
            "preview_too_large: review a smaller batch"
        );
        let receipts = self.audit["audit"]
            .as_array()
            .context("invalid journal")?
            .iter()
            .map(|r| {
                json!([
                    r["call"],
                    r["tool"],
                    r["arguments_sha256"],
                    r["output_sha256"]
                ])
            })
            .collect::<Vec<_>>();
        let binding = json!([
            self.source,
            self.audit["source_sha256"],
            self.authority,
            args,
            patches,
            receipts
        ]);
        let binding_hash = digest(&serde_json::to_vec(&binding)?);
        let scope = expected
            .map(str::to_owned)
            .unwrap_or_else(|| digest(format!("{binding_hash}:{}", Uuid::new_v4()).as_bytes()));
        ensure!(
            scope.len() == 64 && scope.bytes().all(|b| b.is_ascii_hexdigit()),
            "approval_expired: invalid scope"
        );
        result["scope_sha256"] = json!(scope);
        result["proposed"] = patches;
        if expected.is_none() {
            let receipt = directory(&base, "workflow-approvals")?.join(format!("{scope}.json"));
            let expires = chrono::Utc::now().timestamp_millis() + 600_000;
            save(
                &receipt,
                &json!({"scope":scope,"binding":binding_hash,"used":false,"expires_ms":expires,"workflow":self.audit["id"]}),
            )?;
            self.audit(json!({"tool":"edit_files","phase":"preview","scope_sha256":scope,"count":self.edits.len()}))?;
            result["expires_ms"] = json!(expires);
            result["status"] = json!("approval_required");
            return Ok(result);
        };
        self.revalidate()?;
        self.check()?;
        let receipt = directory(&base, "workflow-approvals")?.join(format!("{scope}.json"));
        let grant: Value = read(&receipt).context("approval_expired: preview required")?;
        ensure!(
            grant["binding"] == binding_hash,
            "approval_expired: source, inputs, policy or proposed edits changed"
        );
        ensure!(
            grant["scope"] == scope
                && grant["used"] == false
                && grant["expires_ms"]
                    .as_i64()
                    .is_some_and(|t| t >= chrono::Utc::now().timestamp_millis()),
            "approval_expired: already used or expired"
        );
        save(
            &receipt,
            &json!({"scope":scope,"used":true,"workflow":self.audit["id"]}),
        )?;
        self.audit(json!({"tool":"edit_files","phase":"approved","scope_sha256":scope,"count":self.edits.len()}))?;
        self.check()?;
        let checkpoint = changes::batch_locked(c, &base, &args)?;
        self.audit(json!({"tool":"edit_files","phase":"finished","checkpoint":checkpoint["id"],"success":true}))?;
        result["checkpoint"] = checkpoint["id"].clone();
        Ok(result)
    }
}
struct Run {
    c: ResolvedConfig,
    input: Input,
    seconds: u64,
    calls: CallBudget,
    stop: CancellationToken,
    created: Instant,
}
enum Input {
    User {
        path: PathBuf,
        expected: Option<String>,
    },
    Model {
        script: String,
        allow: Vec<String>,
    },
}
impl Run {
    fn execute(self, id: &str) -> Result<Value> {
        let c = &self.c;
        let model = matches!(self.input, Input::Model { .. });
        let (script, source, legacy, expected, allow) = match self.input {
            Input::User { path, expected } => {
                let file = workspace::checked_path(&c.cwd, &path, Some(&c.home))?;
                c.config.policy.check(file.strip_prefix(&c.cwd)?)?;
                c.config.policy.check(&path)?;
                ensure!(
                    !c.config.policy.tool_ask("read_file"),
                    "approval_required: interactive read excluded from workflow"
                );
                let legacy = path.extension().is_none_or(|v| v != "star");
                (
                    workspace::bytes_file(&file, if legacy { 1 << 20 } else { MAX_PROGRAM })?,
                    Some(path),
                    legacy,
                    expected,
                    None,
                )
            }
            Input::Model { script, allow } => (script.into_bytes(), None, false, None, Some(allow)),
        };
        let authority = permissions::fingerprint(c)?;
        let record = file(c, id)?;
        let _lease = lock(&dir(c)?, id)?;
        let audit = json!({"id":id,"source_sha256":digest(&script),"source_kind":if model{"model"}else if legacy{"json"}else{"starlark"},
            "config_sha256":authority,"version":1,"created_ms":chrono::Utc::now().timestamp_millis(),"audit":[],"status":"running"});
        save(&record, &audit)?;
        let mut env = Env {
            c,
            model,
            allow,
            authority,
            record,
            audit,
            source,
            ends: self.created + Duration::from_secs(self.seconds),
            stop: self.stop,
            calls: self.calls,
            steps: 0,
            spent: 0,
            output_bytes: 0,
            vars: Vars::new(),
            reads: BTreeMap::new(),
            edits: Vec::new(),
            results: Vec::new(),
        };
        let evaluated = workspace::decode(&script)
            .and_then(|v| env.evaluate(&v.0, legacy, expected.as_deref()));
        env.audit["elapsed_ms"] = json!(self.created.elapsed().as_millis());
        env.audit["tool_calls"] = json!(env.calls.used.load(Ordering::SeqCst));
        env.audit["instructions"] = json!(env.steps);
        let (mut result, status) = match evaluated {
            Ok(v) => {
                let status = if v["status"] == "approval_required" {
                    "approval_required"
                } else {
                    "completed"
                };
                (v, status)
            }
            Err(error) => {
                let text = format!("{error:#}");
                let status = if text.starts_with("workflow_cancelled") {
                    "cancelled"
                } else if text.starts_with("workflow_timeout") {
                    "timeout"
                } else if env.audit["audit"]
                    .as_array()
                    .and_then(|a| a.last())
                    .is_some_and(|v| v["phase"] == "approved")
                {
                    "unknown"
                } else {
                    "failed"
                };
                (
                    json!({"error":crate::session_ops::redact(&text.chars().take(350).collect::<String>())}),
                    status,
                )
            }
        };
        env.audit["status"] = json!(status);
        save(&env.record, &env.audit)?;
        for key in [
            "id",
            "version",
            "status",
            "elapsed_ms",
            "tool_calls",
            "instructions",
            "source_sha256",
        ] {
            result[key] = env.audit[key].clone();
        }
        Ok(result)
    }
    async fn launch(self) -> Result<Value> {
        struct OnDrop(CancellationToken);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                self.0.cancel();
            }
        }
        let _guard = OnDrop(self.stop.clone());
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id = Uuid::new_v4().to_string();
        static RUNNING: std::sync::LazyLock<tokio::sync::Semaphore> =
            std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(4));
        let permit = RUNNING
            .try_acquire()
            .context("workflow_busy: four workflows running")?;
        std::thread::Builder::new()
            .name("workflow".into())
            .stack_size(12 << 20)
            .spawn(move || {
                let _permit = permit;
                let _ = tx.send(self.execute(&id));
            })?;
        rx.await
            .context("workflow worker stopped; inspect the workflow audit before retrying")?
    }
}
pub async fn run(c: &ResolvedConfig, start: Start, stop: CancellationToken) -> Result<Value> {
    read_enabled(c)?;
    ensure!(
        !c.config.policy.tool_denied("workflow") && !c.config.policy.tool_denied("read_file"),
        "policy_denied: workflows disabled"
    );
    ensure!(
        (1..=120).contains(&start.seconds),
        "workflow timeout must be 1..120 seconds"
    );
    let job = Run {
        c: c.clone(),
        input: Input::User {
            path: start.path,
            expected: start.expected,
        },
        seconds: start.seconds,
        calls: CallBudget {
            used: Default::default(),
            limit: MAX_CALLS,
        },
        stop,
        created: Instant::now(),
    };
    job.launch().await
}
pub(crate) async fn model(
    c: &ResolvedConfig,
    script: &str,
    allow: &[String],
    limit: usize,
    stop: CancellationToken,
) -> (usize, Result<String>) {
    let used: Arc<AtomicUsize> = Default::default();
    let job = Run {
        c: c.clone(),
        input: Input::Model {
            script: script.into(),
            allow: allow.into(),
        },
        seconds: 12,
        calls: CallBudget {
            used: used.clone(),
            limit: limit.min(16),
        },
        stop: stop.child_token(),
        created: Instant::now(),
    };
    let answer = job.launch().await.and_then(|v| {
        ensure!(
            v["status"] == "completed",
            "workflow failed ({}): {}",
            v["id"],
            v["error"]
        );
        let text = v.to_string();
        ensure!(
            text.len() <= 32768,
            "workflow output too large: emit a smaller selection"
        );
        Ok(text)
    });
    (used.load(Ordering::SeqCst), answer)
}
