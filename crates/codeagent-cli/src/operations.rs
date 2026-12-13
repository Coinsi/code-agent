use anyhow::{Context, Result, ensure};
use clap::Subcommand;
use codeagent_config::ResolvedConfig;
use codeagent_engine::{
    changes, control, git_ops, integrations, mcp_http, packs, rpc, search, session_ops, tasks,
    workspace,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Subcommand)]
pub enum Operations {
    /// Run a literal argv with bounded stdout and stderr. No implicit shell.
    Run {
        #[arg(long)]
        background: bool,
        #[arg(long, default_value_t = 300)]
        timeout_secs: u64,
        #[arg(long)]
        input: Option<String>,
        program: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Inspect or stop an owned command without a PID.
    Process {
        #[arg(value_parser=["list","status","wait","cancel"])]
        action: String,
        id: Option<String>,
        #[arg(long, default_value_t = 60)]
        timeout_secs: u64,
    },
    #[command(hide = true)]
    Supervise { id: String },
    /// Run checks from trusted checks.json. Optional retries require repeatable=true.
    Verify {
        names: Vec<String>,
        #[arg(long)]
        list: bool,
        #[arg(long)]
        last: bool,
        #[arg(long, default_value_t = 0)]
        retries: u32,
        #[arg(long)]
        fail_fast: bool,
    },
    /// Launch the local CodeAgent workspace. --no-open prints the private loopback URL.
    Ui {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long)]
        no_open: bool,
    },
    /// Read Git branch metadata, recent commits, a path's blame or the working diff.
    Git {
        #[arg(value_parser=["info","log","blame","diff","status"])]
        action: String,
        path: Option<String>,
    },
    /// Replay the ordered metadata index without re-executing tools.
    Trace {
        thread: String,
        #[arg(long, default_value_t = 0)]
        after: u64,
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },
    /// Acknowledge a single interrupted tool after checking its actual effects. Never replays it.
    Acknowledge {
        thread: String,
        event: String,
        #[arg(long,value_parser=["applied","not-applied","unknown"])]
        outcome: String,
    },
    /// Report per-session cumulative usage, tool counts and elapsed time.
    Stats,
    /// Set explicit USD prices per million input, cached input and output tokens.
    Price {
        model: String,
        #[arg(long)]
        input: f64,
        #[arg(long)]
        cached: f64,
        #[arg(long)]
        output: f64,
        #[arg(long)]
        cache_write: Option<f64>,
    },
    /// Open the native Rust workspace, or emit a portable snapshot without a GUI.
    Desktop {
        #[arg(long)]
        snapshot: bool,
        /// Start a desktop-owned browser listener and print its private, full-access link.
        #[arg(long, conflicts_with_all=["snapshot","screenshot"])]
        web_link: bool,
        /// Save the first fully laid-out native frame as a PNG.
        #[arg(long, conflicts_with = "snapshot")]
        screenshot: Option<PathBuf>,
        #[arg(long,default_value="chat",value_parser=["chat","files","diff","settings","memory","jobs","terminal","stats","setup"])]
        view: String,
        #[arg(long, hide = true)]
        close_after_ms: Option<u32>,
    },
    /// Open the legacy Windows read-only viewer.
    Viewer,
    /// Apply an edits array from a workspace JSON document as one conditional checkpoint.
    EditBatch { path: PathBuf },
    /// Preview a freeform patch on stdin and approve its exact scope within 10 minutes.
    ApplyPatch {
        #[arg(long)]
        approve: Option<String>,
    },
    /// Create, replace, rename or delete a file, recording a reversible change.
    Edit {
        #[arg(value_parser=["create","replace","splice","rename","delete"])]
        operation: String,
        path: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        expected_sha256: Option<String>,
        #[arg(long)]
        old_text: Option<String>,
        #[arg(long)]
        destination: Option<String>,
    },
    /// Inspect a recorded change and detect later edits before restoring.
    Checkpoint { id: Option<String> },
    /// Undo a versioned file operation. Subsequent changes cause a conflict.
    Rewind { id: String },
    /// Store a workspace file or print an existing content-addressed artifact.
    Artifact {
        #[arg(value_parser=["put","get","list","page","pin","unpin","cleanup"])]
        action: String,
        value: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 65536)]
        limit: usize,
        #[arg(long, default_value_t = 30)]
        days: u32,
        /// Supply the exact revision from a dry-run to remove unreferenced output.
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Search, rename, archive, restore or export project conversations.
    Session {
        #[arg(value_parser=["search","rename","archive","restore","export","bundle","import-preview","import","imported","diagnostics","snapshot","snapshots","timeline","page"])]
        action: String,
        #[arg(default_value = "last")]
        selector: String,
        #[arg(long, default_value = "")]
        text: String,
        #[arg(long)]
        archived: bool,
        /// Include unredacted image pixels in a portable bundle. Check them before sharing.
        #[arg(long)]
        include_images: bool,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// Page backward from a known message offset, bound to the supplied revision.
        #[arg(long, requires = "revision")]
        before: Option<usize>,
        #[arg(long, requires = "before")]
        revision: Option<String>,
    },
    /// Inspect the last window, handoff checkpoints and retained literals.
    Context {
        #[arg(default_value = "last")]
        selector: String,
    },
    /// Inspect the session plan. Save operator constraints with a revision-checked workspace JSON file.
    Brief {
        #[arg(default_value = "last")]
        selector: String,
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// Create a recoverable backup of session metadata or restore its recorded version.
    Backup {
        #[arg(long)]
        restore: Option<String>,
    },
    /// Check a private history snapshot before recovery. Valid later history is protected.
    Recover {
        backup: String,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        expected_sha256: Option<String>,
    },
    /// Read observed token counts and timestamps from durable session history.
    Usage,
    /// Export a versioned audit log containing event types, times and thread IDs.
    Audit,
    /// Show the effective system and user restrictions without rule text.
    Policy,
    /// Inspect or create a private local signing key. Share the public pin separately.
    AuditKey {
        #[arg(long)]
        create: bool,
    },
    /// Sign an allowlisted activity report. Does not send it anywhere.
    AuditExport {
        #[arg(long)]
        thread: Option<String>,
        #[arg(long, default_value_t = 0)]
        after: u64,
    },
    /// Verify a signed packet from stdin using an independently trusted signer pin.
    AuditVerify {
        #[arg(long)]
        key_sha256: String,
    },
    /// Query current files by exact text and term-vector similarity.
    Search {
        query: String,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Register a project model for a work, plan, review, compact or investigate role.
    Model {
        #[arg(value_parser=["work","plan","review","compact","investigate","fallback"])]
        role: String,
        model: String,
    },
    /// List active sessions or send a turn-bound cancellation or steering request.
    Control {
        #[arg(value_parser=["list","cancel","steer"])]
        action: String,
        thread: Option<String>,
        prompt: Option<String>,
    },
    /// Create, run, inspect, pause, resume or reconcile a durable job.
    Job {
        #[arg(value_parser=["create","preview","scope","inbox","ack","run","list","status","pause","resume","cancel","authorize","retry","reconcile","message","tick","serve"])]
        action: String,
        value: Option<String>,
        text: Option<String>,
        #[arg(long, default_value_t = 0)]
        due_utc: i64,
        #[arg(long, default_value_t = 15)]
        interval_secs: u64,
        /// Single-use scope digest printed by job preview or job scope.
        #[arg(long)]
        approve: Option<String>,
    },
    /// List GitHub targets, preview a local proposal JSON file, approve it once or check a receipt.
    Pr {
        #[arg(value_parser=["list","receipts","preview","create","status","reconcile"])]
        action: String,
        /// Project-relative proposal file for preview/create or receipt id for status/reconcile.
        value: Option<String>,
        #[arg(long, required_if_eq("action", "create"))]
        approve: Option<String>,
    },
    /// Manage isolated Git worktrees, their commits and fast-forward integration.
    Worktree {
        #[arg(value_parser=["list","create","stage","commit","compare","verify","merge","remove","pr-preview","history","sync","conflict","resolve","receipts","acknowledge"])]
        action: String,
        #[arg(default_value = "")]
        name: String,
        /// sync accepts a preview digest. resolve accepts JSON or "-" to read JSON from stdin.
        value: Option<String>,
        /// Reject a changed worktree since compare. Required for guarded user interface writes.
        #[arg(long)]
        revision: Option<String>,
    },
    /// Manage inspected local, commit-pinned, or catalog declarative packages.
    #[command(visible_alias = "plugin")]
    Package {
        #[arg(value_parser=["list","inspect","install","upgrade","pin","unpin","enable","disable","rollback","uninstall","retained","purge","diagnose","catalog","archive","doctor"])]
        action: String,
        #[arg(default_value = "")]
        name: String,
        source: Option<PathBuf>,
        /// Import from local Git objects without checkout. Use the full commit hash.
        #[arg(long, conflicts_with = "catalog")]
        commit: Option<String>,
        /// Select an entry in the user-owned plugin-catalog.json.
        #[arg(long)]
        catalog: Option<String>,
        /// Pin installation to the previewed source and digest.
        #[arg(long)]
        approve: Option<String>,
    },
    /// Inspect configured MCP servers, or use auth, login and logout. Arguments are JSON.
    Mcp {
        server: String,
        operation: String,
        #[arg(default_value = "{}")]
        arguments: String,
        #[arg(long)]
        legacy_sse: bool,
        #[arg(long, default_value_t = 20)]
        timeout_secs: u64,
    },
    /// MCP server (read-only by default), app RPC, or loopback control.
    Serve {
        #[arg(value_parser=["mcp","rpc","control"])]
        transport: String,
        /// Permit individual file-edit proposals via an MCP client with form elicitation.
        #[arg(long)]
        allow_edits: bool,
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long, default_value = "CODEAGENT_CONTROL_TOKEN")]
        token_env: String,
    },
    /// Query a configured language server using zero-based UTF-16 positions.
    Lsp {
        server: String,
        #[arg(value_parser=["symbols","definition","references","diagnostics","hover"])]
        operation: String,
        path: PathBuf,
        #[arg(long, default_value_t = 0)]
        line: u32,
        #[arg(long, default_value_t = 0)]
        column: u32,
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Run a command in a real PTY and capture its output.
    Terminal {
        #[arg(long)]
        input: Option<String>,
        #[arg(long, default_value_t = 24)]
        rows: u16,
        #[arg(long, default_value_t = 80)]
        cols: u16,
        program: String,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Read named headings and store a Markdown document as an artifact.
    Document { path: PathBuf },
    /// Run a trusted local converter over a workspace file; save its output by hash.
    Transform { integration: String, path: PathBuf },
    /// List trusted local embedding and speech adapters.
    LocalModels,
    /// Rank passages in explicit workspace files using local vectors and literal matches.
    LocalSearch {
        model: String,
        query: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
    /// Delete a model's cached project embeddings.
    ClearVectors { model: String },
    /// Transcribe a local WAV file. Does not send a prompt.
    Transcribe {
        model: String,
        path: PathBuf,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        expected_sha256: Option<String>,
    },
    /// Run a JSON read sequence or a restricted .star workflow. Review edits first.
    Workflow {
        path: PathBuf,
        #[arg(long)]
        approve: Option<String>,
        #[arg(long, default_value_t = 30)]
        timeout_secs: u64,
    },
    /// List workflows, inspect a step audit or cancel a live workflow by ID.
    Flows {
        #[arg(value_parser=["list","status","cancel"],default_value="list")]
        action: String,
        id: Option<String>,
    },
    /// Preview a local Playwright plan, or run the approved version by SHA-256.
    BrowserFlow {
        host: String,
        path: PathBuf,
        #[arg(long)]
        approve: Option<String>,
    },
    /// Render a workspace HTML document in a fresh headless browser.
    Browser {
        integration: String,
        path: PathBuf,
        #[arg(long, default_value_t = 1200)]
        width: u32,
        #[arg(long, default_value_t = 800)]
        height: u32,
    },
    /// Preview a named SSH run or media converter. Approve the exact preview once.
    Transfer {
        #[arg(value_parser=["ssh","media"])]
        kind: String,
        name: String,
        path: PathBuf,
        #[arg(long)]
        approve: Option<String>,
    },
    /// Inspect configured SSH/media presets, list recent operations or stop one.
    Transfers {
        #[arg(value_parser=["ssh","media","list","status","cancel"],default_value="list")]
        action: String,
        id: Option<String>,
    },
    /// Run a command on the configured native, Docker or trusted SSH backend.
    Runner {
        #[arg(value_parser=["native","docker","ssh"])]
        backend: String,
        command: String,
        #[arg(long)]
        integration: Option<String>,
    },
    /// Render a read-only local HTML tool panel.
    AppView { title: String, path: PathBuf },
}
fn read_json(c: &ResolvedConfig, path: &Path) -> Result<Value> {
    ensure!(
        c.config.features.read
            && c.config.tools.execution >= codeagent_config::ToolExecution::ReadOnly,
        "policy_denied: workspace reads disabled"
    );
    let p = workspace::checked_path(&c.cwd, path, Some(&c.home))?;
    c.config.policy.check(p.strip_prefix(&c.cwd)?)?;
    Ok(serde_json::from_str(&workspace::text_file(&p, 1 << 20)?)?)
}
async fn tick(c: &ResolvedConfig) -> Result<Value> {
    let mut rows = Vec::new();
    for v in tasks::list(c)?.as_array().context("invalid job list")? {
        if v["paused"] == false
            && v["cancelled"] != true
            && !matches!(
                v["status"].as_str(),
                Some(
                    "authorization_required"
                        | "approval_required"
                        | "expired"
                        | "budget_exceeded"
                        | "unknown"
                        | "blocked"
                )
            )
            && v["due_utc"].as_i64().unwrap_or(i64::MAX) <= chrono::Utc::now().timestamp()
            && v["states"]
                .as_object()
                .is_some_and(|states| states.values().any(|s| s == "pending" || s == "running"))
        {
            let id = v["id"].as_str().context("invalid job ID")?;
            match tasks::run(c, id).await {
                Ok(r) => rows.push(json!({"id":id,"status":r["status"]})),
                Err(e) => rows.push(json!({"id":id,"error":e.to_string()})),
            }
        }
    }
    Ok(json!(rows))
}
pub async fn run(c: &ResolvedConfig, command: Operations) -> Result<i32> {
    use Operations::*;
    use codeagent_engine::executions;
    let out = match command {
        Supervise { id } => return executions::supervise(c, &id).await.map(|_| 0),
        Run {
            background,
            timeout_secs,
            input,
            program,
            args,
        } => {
            let v = executions::launch(
                c,
                &executions::Spec {
                    program,
                    args,
                    input,
                    timeout_secs,
                },
                background,
            )
            .await?;
            return checked_result(&v);
        }
        Process {
            action,
            id,
            timeout_secs,
        } => {
            let id = || id.as_deref().context("process ID required");
            match action.as_str() {
                "list" => executions::list(c)?,
                "status" => executions::status(c, id()?)?,
                "cancel" => executions::cancel(c, id()?)?,
                _ => executions::wait(c, id()?, timeout_secs).await?,
            }
        }
        Verify {
            names,
            list,
            last,
            retries,
            fail_fast,
        } => {
            if list {
                executions::checks(c)?
            } else if last {
                executions::latest(c)?
            } else {
                let v = executions::verify(c, &names, retries, fail_fast).await?;
                return checked_result(&v);
            }
        }
        Ui { port, no_open } => {
            crate::ui::serve(c.clone(), port, no_open).await?;
            return Ok(0);
        }
        Git { action, path } => match action.as_str() {
            "diff" => json!({"text":codeagent_engine::review::diff(c)?}),
            "status" => {
                json!({"repository":codeagent_engine::review::inspect(c,"info",None)?,"changes":codeagent_engine::review::diff(c)?})
            }
            _ => codeagent_engine::review::inspect(c, &action, path.as_deref())?,
        },
        Stats => codeagent_engine::ledger::summary(c)?,
        Acknowledge {
            thread,
            event,
            outcome,
        } => codeagent_engine::ledger::acknowledge(c, &thread, &event, &outcome)?,
        Trace {
            thread,
            after,
            limit,
        } => codeagent_engine::ledger::replay(c, &thread, after, limit)?,
        Price {
            model,
            input,
            cached,
            output,
            cache_write,
        } => codeagent_engine::ledger::set_price(
            c,
            &model,
            codeagent_engine::ledger::Price {
                input,
                cached,
                output,
                cache_write,
            },
        )?,
        Desktop { snapshot: true, .. } => crate::desktop::model(c)?,
        Desktop { .. } => anyhow::bail!("desktop must run on the main thread"),
        Viewer => {
            crate::desktop::show(crate::desktop::model(c)?, None)?;
            return Ok(0);
        }
        ApplyPatch { approve } => {
            use std::io::Read;
            let mut patch = String::new();
            std::io::stdin()
                .take((512 << 10) + 1)
                .read_to_string(&mut patch)?;
            changes::patch::review(c, &patch, approve.as_deref())?
        }
        EditBatch { path } => changes::batch(c, &read_json(c, &path)?)?,
        Edit {
            operation,
            path,
            text,
            expected_sha256,
            old_text,
            destination,
        } => changes::edit(
            c,
            &json!({"operation":operation,"path":path,"text":text,"old_text":old_text,"expected_sha256":expected_sha256,"destination":destination}),
        )?,
        Checkpoint { id } => changes::inspect(c, id.as_deref())?,
        Rewind { id } => changes::undo(c, &id)?,
        Artifact {
            action,
            value,
            offset,
            limit,
            days,
            confirm,
        } => {
            use codeagent_engine::artifacts;
            let target = || value.as_deref().context("expected file or artifact ID");
            match action.as_str() {
                "list" => artifacts::list(c)?,
                "cleanup" => artifacts::cleanup(c, days, confirm.as_deref())?,
                "pin" | "unpin" => artifacts::pin(c, target()?, action == "pin")?,
                "put" => artifacts::archive(c, Path::new(target()?), None)?,
                "page" => artifacts::page(c, target()?, offset, limit)?,
                _ => {
                    std::io::stdout().write_all(&artifacts::bytes(c, target()?)?)?;
                    return Ok(0);
                }
            }
        }
        Session {
            action,
            selector,
            text,
            archived,
            include_images,
            before,
            revision,
            offset,
            limit,
        } => match action.as_str() {
            "search" => session_ops::query(c, &text, archived, offset, limit)?,
            "export" => session_ops::transcript(c, &selector)?,
            "bundle" => codeagent_engine::recovery::portable::export(c, &selector, include_images)?,
            "timeline" => session_ops::timeline(c, &selector)?,
            "page" => session_ops::history_page(
                c,
                &selector,
                &json!({"timeline":true,"before":before,"revision":revision,"limit":limit}),
            )?,
            "diagnostics" => codeagent_engine::recovery::diagnostic(c, &selector)?,
            "snapshot" => codeagent_engine::recovery::snapshot(c, &selector).await?,
            "snapshots" => codeagent_engine::recovery::available(c)?,
            "import" => {
                codeagent_engine::recovery::import(c, &read_json(c, Path::new(&selector))?)?
            }
            "imported" => codeagent_engine::recovery::imported(c, &selector)?,
            "import-preview" => session_ops::inspect_bundle(&read_json(c, Path::new(&selector))?)?,
            _ => session_ops::manage(c, &action, &selector, &text)?,
        },
        Context { selector } => codeagent_engine::window::inspect(c, &selector)?,
        Brief { selector, save } => match save {
            Some(path) => codeagent_engine::brief::save_user(c, &selector, &read_json(c, &path)?)?,
            None => codeagent_engine::brief::inspect(c, &selector)?,
        },
        Backup { restore } => session_ops::backup(c, restore.as_deref())?,
        Recover {
            backup,
            apply,
            expected_sha256,
        } => {
            codeagent_engine::recovery::recover(c, &backup, apply, expected_sha256.as_deref())
                .await?
        }
        Usage => session_ops::metrics(c)?,
        Audit => session_ops::audit(c)?,
        Policy => codeagent_engine::audit::effective(c)?,
        AuditKey { create } => codeagent_engine::audit::status(c, create)?,
        AuditExport { thread, after } => {
            codeagent_engine::audit::export(c, thread.as_deref(), after)?
        }
        AuditVerify { key_sha256 } => {
            use std::io::Read;
            let mut data = Vec::new();
            std::io::stdin()
                .take((18 << 20) + 1)
                .read_to_end(&mut data)?;
            codeagent_engine::audit::verify(&data, &key_sha256)?
        }
        Search { query, limit } => search::query(c, &query, limit)?,
        Model { role, model } => {
            control::route(c, &model, &role)?;
            json!({"role":role,"model":model})
        }
        Control {
            action,
            thread,
            prompt,
        } => {
            if action == "list" {
                control::active(c)?
            } else {
                control::send(
                    c,
                    &thread.context("thread id required")?,
                    &action,
                    prompt.as_deref(),
                )?
            }
        }
        Job {
            action,
            value,
            text,
            due_utc,
            interval_secs,
            approve,
        } => match action.as_str() {
            "preview" => tasks::preview(
                c,
                serde_json::from_value(read_json(
                    c,
                    Path::new(&value.context("plan JSON path required")?),
                )?)?,
                due_utc,
            )?,
            "inbox" => tasks::inbox(c)?,
            "create" => tasks::create(
                c,
                serde_json::from_value(read_json(
                    c,
                    Path::new(&value.context("plan JSON path required")?),
                )?)?,
                due_utc,
                approve.as_deref(),
            )?,
            "run" => tasks::run(c, &value.context("job id required")?).await?,
            "list" => tasks::list(c)?,
            "tick" => tick(c).await?,
            "serve" => {
                ensure!((1..=3600).contains(&interval_secs), "invalid interval");
                loop {
                    println!("{}", tick(c).await?);
                    tokio::select! {_=tokio::signal::ctrl_c()=>return Ok(0),_=tokio::time::sleep(Duration::from_secs(interval_secs))=>{}}
                }
            }
            _ => {
                tasks::manage(
                    c,
                    &value.context("job id required")?,
                    &action,
                    if action == "authorize" {
                        approve.as_deref()
                    } else {
                        text.as_deref()
                    },
                )
                .await?
            }
        },
        Pr {
            action,
            value,
            approve,
        } => {
            use codeagent_engine::git_ops::pulls;
            let arg = || {
                value
                    .as_deref()
                    .context("missing proposal file or receipt ID")
            };
            match action.as_str() {
                "list" => pulls::list(c)?,
                "receipts" => pulls::receipts(c)?,
                "status" => pulls::status(c, arg()?)?,
                "reconcile" => pulls::reconcile(c, arg()?).await?,
                _ => {
                    let proposal = serde_json::from_value(read_json(c, Path::new(arg()?))?)?;
                    if action == "preview" {
                        pulls::preview(c, &proposal)?
                    } else {
                        let v = pulls::create(
                            c,
                            &proposal,
                            approve.as_deref().context("preview required")?,
                        )
                        .await?;
                        println!("{}", serde_json::to_string_pretty(&v)?);
                        return Ok(if v["status"] == "created" { 0 } else { 1 });
                    }
                }
            }
        }
        Worktree {
            action,
            name,
            mut value,
            revision,
        } => {
            if action == "resolve" && value.as_deref() == Some("-") {
                use std::io::Read;
                let mut text = String::new();
                std::io::stdin()
                    .take((2 << 20) + 1)
                    .read_to_string(&mut text)?;
                value = Some(text);
            }
            if revision.is_some() {
                git_ops::command_reviewed(c, &action, &name, value.as_deref(), revision.as_deref())
                    .await?
            } else {
                git_ops::command(c, &action, &name, value.as_deref()).await?
            }
        }
        Package {
            action,
            name,
            source,
            commit,
            catalog,
            approve,
        } => {
            if commit.is_some() || catalog.is_some() {
                let path = if action == "inspect" && !name.is_empty() {
                    Some(Path::new(&name))
                } else {
                    source.as_deref()
                };
                packs::sources::sourced(
                    c,
                    &action,
                    &name,
                    path,
                    commit.as_deref(),
                    catalog.as_deref(),
                    approve.as_deref(),
                )
                .await?
            } else if action == "retained" {
                packs::retained(c)?
            } else if action == "purge" {
                anyhow::ensure!(source.is_none(), "purge accepts only the uninstalled name");
                packs::purge(c, &name, approve.as_deref())?
            } else if action == "catalog" {
                packs::sources::catalog(c)?
            } else if action == "archive" {
                std::io::stdout().write_all(&packs::sources::archive(c, Path::new(&name))?)?;
                return Ok(0);
            } else if matches!(action.as_str(), "diagnose" | "doctor") {
                packs::diagnostics(c)?
            } else {
                anyhow::ensure!(
                    approve.is_none(),
                    "--approve is for --commit, --catalog or purge"
                );
                packs::command(c, &action, &name, source.as_deref())?
            }
        }
        Mcp {
            server,
            operation,
            arguments,
            legacy_sse,
            timeout_secs,
        } => {
            use codeagent_engine::mcp_auth;
            let mut c = c.clone();
            packs::activate(&mut c)?;
            let c = &c;
            match operation.as_str() {
                "auth" => mcp_auth::status(c, &server)?,
                "logout" => mcp_auth::logout(c, &server)?,
                "login" => {
                    let request = mcp_auth::Login::start(c, &server).await?;
                    eprintln!("Open in your browser: {}", request.url());
                    tokio::select! {
                        result=request.wait(timeout_secs,Default::default())=>result?,
                        _=tokio::signal::ctrl_c()=>anyhow::bail!("oauth_cancelled"),
                    }
                }
                _ => {
                    mcp_http::inspect(
                        c,
                        &server,
                        &operation,
                        serde_json::from_str(&arguments)?,
                        legacy_sse,
                        timeout_secs,
                    )
                    .await?
                }
            }
        }
        Serve {
            transport,
            port,
            token_env,
            allow_edits,
        } => {
            anyhow::ensure!(
                !allow_edits || transport == "mcp",
                "--allow-edits is for MCP stdio only"
            );
            if transport == "control" {
                rpc::listen(c.clone(), port, &token_env).await?;
            } else {
                rpc::stdio(c.clone(), transport == "mcp", allow_edits).await?;
            }
            return Ok(0);
        }
        Lsp {
            server,
            operation,
            path,
            line,
            column,
            sha256,
        } => {
            use codeagent_engine::language;
            tokio::select! {
                reply=language::query(c,language::Query{server,operation,path,line,column,sha256},false,true,None)=>reply?,
                _=tokio::signal::ctrl_c()=>anyhow::bail!("lsp_cancelled"),
            }
        }
        Terminal {
            program,
            args,
            input,
            rows,
            cols,
        } => integrations::terminal(c, &program, &args, input.as_deref(), rows, cols).await?,
        Document { path } => search::doc(c, &path)?,
        LocalModels => json!(codeagent_engine::inference::list(c)?),
        LocalSearch {
            model,
            query,
            files,
            limit,
        } => codeagent_engine::inference::search(c, &model, &query, &files, limit).await?,
        ClearVectors { model } => codeagent_engine::inference::clear(c, &model)?,
        Transcribe {
            model,
            path,
            language,
            expected_sha256,
        } => {
            codeagent_engine::inference::transcribe(
                c,
                &model,
                &path,
                language.as_deref(),
                expected_sha256.as_deref(),
            )
            .await?
        }
        Transform { integration, path } => integrations::transform(c, &integration, &path).await?,
        Flows { action, id } => {
            use codeagent_engine::workflow;
            match action.as_str() {
                "list" => workflow::list(c)?,
                "cancel" => workflow::cancel(c, id.as_deref().context("workflow id required")?)?,
                _ => workflow::status(c, id.as_deref().context("workflow id required")?)?,
            }
        }
        Workflow {
            path,
            approve,
            timeout_secs,
        } => {
            use codeagent_engine::workflow;
            let stop = tokio_util::sync::CancellationToken::new();
            let cancel = stop.clone();
            let signal = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    cancel.cancel();
                }
            });
            let value = workflow::run(
                c,
                workflow::Start {
                    path,
                    expected: approve,
                    seconds: timeout_secs,
                },
                stop,
            )
            .await;
            signal.abort();
            return checked_result(&value?);
        }
        BrowserFlow {
            host,
            path,
            approve,
        } => match approve {
            Some(expected) => {
                return checked_result(
                    &codeagent_engine::browser::run(c, &host, &path, &expected).await?,
                );
            }
            None => codeagent_engine::browser::preview(c, &host, &path)?,
        },
        Browser {
            integration,
            path,
            width,
            height,
        } => integrations::browser(c, &integration, &path, width, height).await?,
        Runner {
            backend,
            command,
            integration,
        } => integrations::runner(c, &backend, &command, integration.as_deref()).await?,
        Transfer {
            kind,
            name,
            path,
            approve,
        } => {
            use codeagent_engine::transfer;
            let req = transfer::Request { kind, name, path };
            match approve {
                Some(key) => return checked_result(&transfer::run(c, req, &key).await?),
                None => transfer::preview(c, &req)?,
            }
        }
        Transfers { action, id } => {
            use codeagent_engine::transfer;
            match action.as_str() {
                "list" => transfer::list(c)?,
                "ssh" | "media" => transfer::available(c, &action)?,
                "status" => transfer::status(c, id.as_deref().context("transfer id required")?)?,
                _ => transfer::cancel(c, id.as_deref().context("transfer id required")?)?,
            }
        }
        AppView { title, path } => integrations::panel(c, &title, &path)?,
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(0)
}
fn checked_result(v: &Value) -> Result<i32> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(match v["status"].as_str() {
        Some("completed" | "running" | "queued" | "passed") => 0,
        Some("cancelled") => 130,
        Some("approval_required") => 3,
        Some("timeout") => 124,
        _ => v["exit"]
            .as_i64()
            .filter(|n| (1..=255).contains(n))
            .unwrap_or(1) as i32,
    })
}
