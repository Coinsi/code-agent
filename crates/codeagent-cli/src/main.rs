mod client;
mod desktop;
mod native_ui;
mod operations;
mod tui;
mod ui;
use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use codeagent_config::ResolvedConfig;
use codeagent_engine::{
    CodexEngineAdapter, Mode, RunOptions, RunRequest, context, review,
    sessions::{self, SessionAction},
    workspace,
};
use codeagent_protocol::{RunStatus, SCHEMA_VERSION, UPSTREAM_COMMIT};
use serde_json::json;
use std::{
    io::{BufRead, IsTerminal, Read, Write},
    path::PathBuf,
    time::Duration,
};

#[derive(Parser)]
#[command(
    name = "codeagent",
    version,
    about = "Independent Rust coding agent, powered by a pinned in-process engine"
)]
struct Cli {
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[arg(short = 'C', long, global = true, default_value = ".")]
    cwd: PathBuf,
    #[arg(long, global = true)]
    profile: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Operations(operations::Operations),
    /// Report build identity, toolchain and upstream revision without loading a workspace.
    BuildInfo,
    /// Start a private offline GGUF model and the local workspace. Use trusted llama.cpp binaries.
    Local {
        #[arg(long)]
        server: PathBuf,
        #[arg(long)]
        model: PathBuf,
        #[arg(long)]
        projector: Option<PathBuf>,
        #[arg(long, default_value = "auto")]
        device: String,
        #[arg(long,default_value_t=16384,value_parser=clap::value_parser!(i64).range(4096..=131072))]
        context: i64,
        /// Thinking tokens per completion for compatible llama.cpp models. 0 disables reasoning.
        #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u32).range(0..=2048))]
        reasoning_budget: u32,
        /// Offer versioned file edits with per-change approval. Commands remain disabled.
        #[arg(long)]
        edit: bool,
        #[arg(long)]
        no_open: bool,
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[command(subcommand)]
        front: Option<Box<LocalFront>>,
    },
    #[command(flatten)]
    Task(Box<ModelTask>),
    /// Full-screen terminal workspace with multiline editing, tool events and approval controls.
    Tui,
    /// List resumable sessions for this working directory, newest first.
    Sessions,
    /// Show repository instructions in the order applied.
    Rules {
        #[arg(long = "file")]
        files: Vec<PathBuf>,
    },
    /// List installed local skill packs and their sources.
    Plugins,
    /// Manage persistent notes belonging to this working directory.
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    /// Discover or inspect available skills.
    Skills {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Show the exact working tree diff supplied to review.
    Diff(Comparison),
    /// Inspect effective configuration and its sources. Credentials are never resolved.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Read-only installation, configuration and capability diagnosis.
    Doctor {
        #[arg(long)]
        connections: bool,
        /// Test directory writes with temporary files. May change directory timestamps.
        #[arg(long)]
        write_probe: bool,
        /// Also resolve the local Docker image, without pulling it or starting a container.
        #[arg(long)]
        sandbox_check: bool,
    },
    /// Read authoritative engine rollout history without resuming or replaying tools.
    History {
        #[arg(long)]
        thread: Option<String>,
    },
}

#[derive(Subcommand)]
enum ModelTask {
    /// Run one task. Use "-" or pipe stdin to supply a prompt.
    Exec(TurnArgs),
    /// Inspect the workspace and produce a plan with a read-only tool set.
    Plan(TurnArgs),
    /// Review staged, unstaged and untracked changes with a read-only tool set.
    Review {
        #[command(flatten)]
        turn: TurnArgs,
        #[command(flatten)]
        scope: Comparison,
    },
    /// Run a fresh, read-only investigation with no delegation.
    Investigate(TurnArgs),
    /// Continue an existing session. Use "last" for the latest in this directory.
    Resume {
        session: String,
        #[command(flatten)]
        turn: TurnArgs,
    },
    /// Create an independent session from committed conversation history.
    Fork {
        session: String,
        /// Only keep history through this completed user turn (starting at 1).
        #[arg(long)]
        after: Option<usize>,
        #[command(flatten)]
        turn: TurnArgs,
    },
    /// Summarize an existing session and continue it later. Defaults to the latest in this directory.
    Compact {
        #[arg(default_value = "last")]
        session: String,
        #[command(flatten)]
        run: RunArgs,
    },
    /// Multi-turn terminal conversation. Type /help for commands.
    Chat,
}

/// Kept as a subcommand set so top-level and offline modes share the
/// identical parser, file selection, output and approval semantics.
#[derive(Subcommand)]
enum LocalFront {
    /// Open the native window. The browser listener is opt-in.
    Desktop {
        /// Also print a private, full-access loopback URL to stdout.
        #[arg(long, conflicts_with = "screenshot")]
        web_link: bool,
        #[arg(long)]
        screenshot: Option<PathBuf>,
        #[arg(long,default_value="chat",value_parser=["chat","files","diff","settings","memory","jobs","stats"])]
        view: String,
    },
    /// Open the full-screen terminal in this process.
    Tui,
    /// Start JSON-RPC on stdin/stdout, for an editor or SDK.
    Rpc,
    #[command(flatten)]
    Task(Box<ModelTask>),
}

// The in-process engine needs more stack than Tokio's default on Windows,
// especially in debug builds. All hosts and integration tests share this constructor.
fn engine_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 << 20)
        .build()
}

impl Cli {
    fn expand_local(&mut self) -> Option<codeagent_engine::local_model::Options> {
        use operations::Operations;
        if !matches!(&self.command, Some(Command::Local { .. })) {
            return None;
        }
        let Some(Command::Local {
            server,
            model,
            projector,
            device,
            context,
            reasoning_budget,
            edit,
            no_open,
            port,
            front,
        }) = self.command.take()
        else {
            unreachable!()
        };
        self.command = Some(match front.map(|f| *f) {
            None => Command::Operations(Operations::Ui { port, no_open }),
            Some(LocalFront::Task(cmd)) => Command::Task(cmd),
            Some(LocalFront::Desktop {
                screenshot,
                view,
                web_link,
            }) => Command::Operations(Operations::Desktop {
                snapshot: false,
                web_link,
                close_after_ms: None,
                screenshot,
                view,
            }),
            Some(LocalFront::Tui) => Command::Tui,
            Some(LocalFront::Rpc) => Command::Operations(Operations::Serve {
                transport: "rpc".into(),
                allow_edits: false,
                port: 0,
                token_env: String::new(),
            }),
        });
        Some(codeagent_engine::local_model::Options {
            server,
            model,
            projector,
            device,
            context,
            reasoning_budget,
            edit,
        })
    }

    async fn connect(
        &self,
        local: Option<codeagent_engine::local_model::Options>,
    ) -> Result<(
        ResolvedConfig,
        Option<codeagent_engine::local_model::Service>,
    )> {
        let home = self.home.as_deref();
        match local {
            None => Ok((
                ResolvedConfig::load(home, &self.cwd, self.profile.as_deref())?,
                None,
            )),
            Some(options) => {
                anyhow::ensure!(
                    self.profile.is_none(),
                    "local mode uses the trusted base configuration, omit --profile"
                );
                eprintln!("CodeAgent • 正在校验并加载本机模型…");
                let (service, config) =
                    codeagent_engine::local_model::Service::start(options, home, &self.cwd).await?;
                Ok((config, Some(service)))
            }
        }
    }

    fn interactive(self, local: Option<codeagent_engine::local_model::Options>) -> Result<()> {
        let runtime = engine_runtime()?;
        let (config, service) = runtime.block_on(self.connect(local))?;
        let owner = service.map(|s| LocalOwner::start(runtime.handle(), s));
        let result = match self.command {
            Some(Command::Operations(operations::Operations::Desktop {
                close_after_ms,
                web_link,
                screenshot,
                view,
                ..
            })) => native_ui::launch(&runtime, config, close_after_ms, screenshot, view, web_link),
            _ => tui::launch(&runtime, config),
        };
        if let Some(owner) = owner {
            runtime.block_on(owner.shutdown())?;
        }
        result
    }
}

// Keep the service owned until the UI shuts down, including on startup
// failure. Unexpected exits invalidate the transient provider immediately.
struct LocalOwner {
    stop: tokio_util::sync::CancellationToken,
    task: tokio::task::JoinHandle<Result<()>>,
}
impl LocalOwner {
    fn start(
        runtime: &tokio::runtime::Handle,
        mut service: codeagent_engine::local_model::Service,
    ) -> Self {
        let stop = tokio_util::sync::CancellationToken::new();
        let shutdown = stop.clone();
        let task = runtime.spawn(async move {
            tokio::select! {
                _=shutdown.cancelled()=>service.stop().await,
                exited=service.stopped()=>exited,
            }
        });
        Self { stop, task }
    }
    async fn shutdown(self) -> Result<()> {
        self.stop.cancel();
        self.task.await?
    }
}

#[derive(Subcommand)]
enum SkillCommand {
    List,
    /// Resolve a task, /name or $name without making a model call.
    Preview {
        prompt: String,
    },
    Show {
        name: String,
    },
}
#[derive(Subcommand)]
enum MemoryCommand {
    List,
    /// Save a private local snapshot of the current project notes.
    Backup,
    /// Inspect integrity and available snapshots without revealing note contents.
    Backups,
    /// Convert a legacy notes file after checking the preview digest.
    Migrate {
        #[arg(long)]
        approve: Option<String>,
    },
    /// Recover a missing or broken file or roll back an unchanged migration.
    Restore {
        id: String,
        #[arg(long)]
        approve: Option<String>,
    },
    /// Remove one private backup without changing current notes.
    RemoveBackup {
        id: String,
        #[arg(long)]
        approve: Option<String>,
    },
    /// Show provenance, revision, expiry, pin and source freshness.
    Inspect,
    /// Search current notes by keywords or an explicitly selected local embedding model.
    Search {
        query: String,
        /// Local embedding model registered in models.json. Does not cache notes.
        #[arg(long)]
        model: Option<String>,
        #[arg(long, default_value_t = 16)]
        limit: u64,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    Set {
        key: String,
        value: String,
        #[arg(long)]
        source: Option<PathBuf>,
        #[arg(long, requires = "source")]
        source_sha256: Option<String>,
        #[arg(long)]
        pin: bool,
        /// Expiration time as Unix seconds.
        #[arg(long)]
        expires_utc: Option<i64>,
    },
    Forget {
        key: String,
    },
}

#[derive(Args)]
struct Comparison {
    /// Compare the current branch with its merge base with this reference.
    #[arg(long,conflicts_with_all=["commit","staged"])]
    base: Option<String>,
    /// Compare one commit against its first parent or the empty tree.
    #[arg(long, conflicts_with = "staged")]
    commit: Option<String>,
    /// Compare the index to HEAD only.
    #[arg(long)]
    staged: bool,
    /// Limit the comparison to literal workspace-relative files/directories. Repeatable.
    #[arg(long = "path")]
    paths: Vec<String>,
    /// Fail if the SHA-256 of the reviewed text has changed since preview.
    #[arg(long)]
    expected_sha256: Option<String>,
}
impl Comparison {
    fn scope(self) -> review::Scope {
        review::Scope {
            base: self.base,
            commit: self.commit,
            staged: self.staged,
            paths: self.paths,
            expected_sha256: self.expected_sha256,
        }
    }
}
#[derive(Args)]
struct TurnArgs {
    #[arg(skip)]
    comparison: Option<review::Scope>,
    prompt: Option<String>,
    /// Attach a transcript saved by session import as untrusted reference text.
    #[arg(long)]
    transcript: Option<String>,
    /// Include the verified text and image attachments from a v2 portable session.
    #[arg(long, requires = "transcript")]
    transcript_attachments: bool,
    #[command(flatten)]
    run: RunArgs,
    /// Attach a UTF-8 workspace file (repeatable).
    #[arg(long = "file")]
    files: Vec<PathBuf>,
    /// Attach a local workspace image (repeatable).
    #[arg(long = "image")]
    images: Vec<PathBuf>,
    /// Load a discovered skill for this turn (repeatable).
    #[arg(long = "skill")]
    skills: Vec<String>,
    /// Send a JSON schema for the final response to the configured provider.
    #[arg(long)]
    output_schema: Option<PathBuf>,
}
#[derive(Args)]
struct RunArgs {
    /// Require a substantive checkpointed edit for each selected path.
    #[arg(long = "require-change")]
    require_changes: Vec<String>,
    /// Limit this turn's model edits to exact paths (repeatable). Selected verification commands are separate.
    #[arg(long = "only-edit")]
    only_edit: Option<Vec<String>>,
    /// Apply one literal text condition (JSON object with path, kind, text) to a required change.
    #[arg(long = "file-rule")]
    file_rules: Vec<String>,
    /// Require a named check from the trusted checks.json before completion.
    #[arg(long = "require-check")]
    require_checks: Vec<String>,
    /// Continue after an unmet condition up to twice within the original budgets.
    #[arg(long,default_value_t=0,value_parser=clap::value_parser!(u8).range(0..=2))]
    repair_attempts: u8,
    /// Restrict the model to these product tools for this turn. Disables native tools, hooks and delegation.
    #[arg(long = "only-tool", value_delimiter = ',')]
    only_tools: Option<Vec<String>>,
    /// Do not expose any tools to the model during this turn.
    #[arg(long, conflicts_with = "only_tools")]
    no_tools: bool,
    /// Stop at the configured USD budget using explicit per-model rates and reported usage.
    #[arg(long)]
    max_cost_usd: Option<f64>,
    /// Stop at this run’s reported tokens, including worker calls. Earlier turns are excluded.
    #[arg(long,value_parser=clap::value_parser!(i64).range(1..))]
    max_tokens: Option<i64>,
    /// Maximum product-dispatched tool calls in this turn.
    #[arg(long)]
    max_tool_calls: Option<u64>,
    #[arg(long, value_enum, default_value = "text")]
    format: Output,
    #[arg(long, conflicts_with = "format")]
    json: bool,
    #[arg(long, default_value_t = 300,value_parser=clap::value_parser!(u64).range(1..))]
    timeout_secs: u64,
}

impl RunArgs {
    fn output(&self) -> Output {
        if self.json {
            Output::Ndjson
        } else {
            self.format
        }
    }
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Effective configuration and per-field sources.
    Explain,
    /// Names and source scopes of the available profiles.
    Profiles,
    /// Validate the current configuration without model requests or executable probes.
    Check {
        /// Also resolve all dormant profiles under the current policy.
        #[arg(long)]
        all: bool,
    },
    /// Write the JSON Schema for config.toml, even if local configuration is broken.
    Schema,
    /// Print a conservative starter config.toml. Redirect only to a new file.
    Example,
}
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum Output {
    Text,
    Json,
    Ndjson,
}

/// On a clap failure do not echo argv (it might contain a prompt or a pasted
/// credential). Respect an explicit machine format up to the end-of-options
/// delimiter, and leave --help, --version and ordinary human errors to clap.
fn failure_format(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<Output> {
    let mut mode = None;
    let mut take_format = false;
    for raw in args {
        let Some(s) = raw.to_str() else {
            take_format = false;
            continue;
        };
        if s == "--" {
            break;
        }
        if s == "--json" || s == "--format=ndjson" || take_format && s == "ndjson" {
            mode = Some(Output::Ndjson)
        }
        if s == "--format=json" || take_format && s == "json" {
            mode = Some(Output::Json)
        }
        take_format = s == "--format";
    }
    mode
}
fn parse_args() -> Cli {
    match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            if error.use_stderr()
                && let Some(format) = failure_format(std::env::args_os().skip(1))
            {
                let kind = match error.kind() {
                    clap::error::ErrorKind::UnknownArgument => "unknown argument",
                    clap::error::ErrorKind::InvalidSubcommand => "unknown command",
                    clap::error::ErrorKind::MissingRequiredArgument => "missing required argument",
                    clap::error::ErrorKind::MissingSubcommand => "missing command",
                    clap::error::ErrorKind::ArgumentConflict => "conflicting arguments",
                    clap::error::ErrorKind::InvalidValue
                    | clap::error::ErrorKind::ValueValidation => "invalid value",
                    _ => "invalid command line",
                };
                let value = startup_failure(
                    format,
                    format!("invalid_arguments: {kind}. Run codeagent <command> --help."),
                );
                let _ = writeln!(std::io::stdout(), "{}", value);
                std::process::exit(error.exit_code());
            }
            error.exit()
        }
    }
}

fn main() {
    #[cfg(unix)]
    codeagent_engine::executions::watch_entry();
    #[cfg(windows)]
    codeagent_engine::native::profile_entry();
    #[cfg(windows)]
    codeagent_engine::terminals::host_entry();
    // These helpers return before upstream dotenv/alias setup. Normal invocation deliberately
    // does not call arg0_dispatch_or_else, which otherwise touches the user's Codex home.
    let first = std::env::args_os()
        .nth(1)
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    if is_supported_helper(&first) {
        let _ = codex_core_api::arg0_dispatch_or_else(|_| async {
            anyhow::bail!("unknown engine helper")
        });
        std::process::exit(1);
    }
    let mut cli = parse_args();
    if matches!(cli.command, Some(Command::BuildInfo)) {
        if writeln!(std::io::stdout(), "{}", codeagent_protocol::build_info()).is_err() {
            std::process::exit(1);
        }
        return;
    }
    let local = cli.expand_local();
    if let Some(Command::Config { command }) = &cli.command {
        let document = match command {
            ConfigCommand::Schema => Some(codeagent_config::DOCUMENT_SCHEMA),
            ConfigCommand::Example => Some(include_str!("../../../config.example.toml")),
            _ => None,
        };
        if let Some(text) = document {
            if std::io::stdout().write_all(text.as_bytes()).is_err() {
                std::process::exit(1)
            }
            return;
        }
    }
    if matches!(
        &cli.command,
        Some(Command::Tui)
            | Some(Command::Operations(operations::Operations::Desktop {
                snapshot: false,
                ..
            }))
    ) || (cli.command.is_none()
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal())
    {
        // Winit must own the real main thread on macOS and Linux.
        if let Err(e) = cli.interactive(local) {
            eprintln!("{}", safe_text(&format!("{e:#}")));
            std::process::exit(1)
        }
        return;
    }
    let mode = match &cli.command {
        Some(Command::Task(task)) => match task.as_ref() {
            ModelTask::Exec(t)
            | ModelTask::Investigate(t)
            | ModelTask::Plan(t)
            | ModelTask::Review { turn: t, .. }
            | ModelTask::Resume { turn: t, .. }
            | ModelTask::Fork { turn: t, .. } => t.run.output(),
            ModelTask::Compact { run, .. } => run.output(),
            ModelTask::Chat => Output::Text,
        },
        None
        | Some(Command::Diff(_) | Command::Operations(operations::Operations::Serve { .. })) => {
            Output::Text
        }
        _ => Output::Json,
    };
    let result = std::thread::Builder::new()
        .name("codeagent-main".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || engine_runtime()?.block_on(run(cli, local)))
        .and_then(|t| {
            t.join()
                .map_err(|_| std::io::Error::other("runtime panicked"))
        });
    let code = match result {
        Ok(Ok(code)) => code,
        error => {
            let message = match error {
                Ok(Err(e)) => format!("{e:#}"),
                Err(e) => e.to_string(),
                _ => unreachable!(),
            };
            if mode == Output::Text {
                eprintln!("{}", safe_text(&message));
            } else {
                let _ = writeln!(std::io::stdout(), "{}", startup_failure(mode, message));
            }
            1
        }
    };
    std::process::exit(code);
}

fn is_supported_helper(arg: &str) -> bool {
    matches!(
        arg,
        "--codex-run-as-apply-patch" | "--codex-run-as-fs-helper"
    ) || (cfg!(unix) && arg == "--codex-run-as-arg0-exec-helper")
        || (cfg!(windows) && arg == "--run-as-windows-sandbox")
}

fn startup_failure(mode: Output, message: String) -> serde_json::Value {
    let prefix = message.split(':').next().unwrap_or("");
    let code = if prefix.contains('_')
        && prefix.len() <= 80
        && prefix
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        prefix
    } else if message.starts_with("invalid configuration")
        || message.starts_with("invalid profile")
        || message.starts_with("project configuration")
        || message.starts_with("profile name")
        || message.starts_with("unsupported configuration")
    {
        "invalid_configuration"
    } else {
        "configuration_or_runtime_error"
    };
    let failure = json!({"code":code,"message":message});
    if mode == Output::Ndjson {
        serde_json::to_value(codeagent_protocol::Event::new(
            1,
            "run.failed",
            json!({"status":"failed","error":failure}),
        ))
        .expect("event serializes")
    } else {
        json!({"schema_version":SCHEMA_VERSION,"status":"failed","thread_id":null,"turn_id":null,"message":null,"error":failure,"elapsed_ms":0,"tool_calls":0,"usage":null,"cost":null,"upstream_commit":UPSTREAM_COMMIT,"history_root":null})
    }
}

async fn execute_task(config: ResolvedConfig, task: ModelTask) -> Result<i32> {
    match task {
        ModelTask::Exec(turn) => once(config, turn, Mode::Work, SessionAction::New).await,
        ModelTask::Investigate(turn) => {
            once(config, turn, Mode::Investigate, SessionAction::New).await
        }
        ModelTask::Plan(turn) => once(config, turn, Mode::Plan, SessionAction::New).await,
        ModelTask::Review { mut turn, scope } => {
            turn.comparison = Some(scope.scope());
            once(config, turn, Mode::Review, SessionAction::New).await
        }
        ModelTask::Resume { session, turn } => {
            once(config, turn, Mode::Work, SessionAction::Resume(session)).await
        }
        ModelTask::Fork {
            session,
            turn,
            after,
        } => {
            let action = match after {
                Some(n) => SessionAction::ForkAfter(session, n),
                None => SessionAction::Fork(session),
            };
            once(config, turn, Mode::Work, action).await
        }
        ModelTask::Compact { session, run } => {
            let options = RunOptions {
                mode: Mode::Compact,
                session: SessionAction::Resume(session),
                ..Default::default()
            };
            run_once(config, String::new(), options, run).await
        }
        ModelTask::Chat => chat(config, SessionAction::New).await,
    }
}
async fn run(cli: Cli, local: Option<codeagent_engine::local_model::Options>) -> Result<i32> {
    let (config, service) = cli.connect(local).await?;
    if let Some(model) = service {
        if let Some(Command::Operations(operations::Operations::Ui { port, no_open })) = cli.command
        {
            ui::serve_local(config, port, no_open, Some(model)).await?;
            return Ok(0);
        }
        let command = cli.command.context("missing local action")?;
        let owner = LocalOwner::start(&tokio::runtime::Handle::current(), model);
        let result = dispatch(config, command).await;
        // A single task has already printed its terminal record.
        // Never append another JSON object after a shutdown error.
        if let Err(e) = owner.shutdown().await {
            eprintln!("{}", safe_text(&format!("{e:#}")));
            if result.as_ref().is_ok_and(|code| *code == 0) {
                return Ok(1);
            }
        }
        return result;
    }
    dispatch(
        config,
        cli.command
            .unwrap_or_else(|| Command::Task(Box::new(ModelTask::Chat))),
    )
    .await
}
async fn dispatch(config: ResolvedConfig, command: Command) -> Result<i32> {
    match command {
        Command::Local { .. } => bail!("internal error: managed model dispatch"),
        Command::Tui => bail!("tui requires the interactive main thread"),
        Command::BuildInfo => unreachable!("build-info returned before configuration"),
        Command::Operations(command) => return operations::run(&config, command).await,
        Command::Config { command } => match command {
            ConfigCommand::Explain => println!("{}", config.explain_json()?),
            ConfigCommand::Profiles => {
                println!("{}", serde_json::to_string_pretty(&config.profiles()?)?)
            }
            ConfigCommand::Check { all } => {
                println!("{}", serde_json::to_string_pretty(&config.check(all)?)?)
            }
            ConfigCommand::Example | ConfigCommand::Schema => unreachable!(),
        },
        Command::Doctor {
            connections,
            write_probe,
            sandbox_check,
        } => {
            let extended = codeagent_engine::packs::diagnostics(&config)
                .unwrap_or_else(|e| json!({"error":e.to_string()}));
            let mut isolation =
                codeagent_engine::isolation::check(&config, None, sandbox_check).await?;
            isolation["docker"] = json!(executable("docker"));
            let probes = if connections {
                codeagent_engine::integrations::connectivity(&config).await
            } else {
                serde_json::Value::Null
            };
            let credential_present = config
                .config
                .provider
                .api_key_env
                .as_ref()
                .map(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "schema_version":SCHEMA_VERSION,"product":"CodeAgent","version":env!("CARGO_PKG_VERSION"),
                    "build":codeagent_protocol::build_info(),"engine":{"kind":"in_process_rust","upstream_commit":UPSTREAM_COMMIT,"history":"upstream rollout + SQLite; single writer"},
                    "home":config.home,"home_exists":config.home.exists(),"cwd":config.cwd,
                    "provider":{"protocol":config.config.provider.protocol,"model":config.config.provider.model,"base_url":config.config.provider.base_url,"credential_present":credential_present,"live_call_tested":false},
                    "git": executable("git"),"shell": if cfg!(windows) {executable("pwsh").or_else(||executable("powershell"))} else {executable("sh")},
                    "sandbox":isolation,
                    "features":config.config.features,"config_files":config.loaded_files,
                    "capabilities":["full-screen TUI","desktop and local browser workspace","versioned RPC, VS Code and Node","project memory and history compaction","review, checkpoints, worktrees","streaming Responses, Messages and Chat Completions","trusted local extensions","MCP stdio, HTTP, SSE and OAuth","scheduled goals and teams","PTY, background processes, checks and artifacts"],
                    "limitations":["real model quality and billing are not assessed by doctor","native isolation depends on installed OS backend","remote side effects cannot be undone by file checkpoints"],
                    "extensions":extended,"connection_probes":probes,"platform":std::env::consts::OS,
                    "directory":{"cwd":config.cwd.is_dir(),"home":config.home.is_dir(),"write_probe":write_probe.then(||codeagent_engine::integrations::write_probe(&config))}
                }))?
            );
        }
        Command::Task(task) => return execute_task(config, *task).await,
        Command::Sessions => println!(
            "{}",
            serde_json::to_string_pretty(&codeagent_engine::session_ops::query(
                &config, "", false, 0, 1000
            )?)?
        ),
        Command::Rules { files } => println!(
            "{}",
            serde_json::to_string_pretty(&context::rules_for(&config, &files)?)?
        ),
        Command::Plugins => println!(
            "{}",
            serde_json::to_string_pretty(&codeagent_engine::extensions::plugins(&config)?)?
        ),
        Command::Memory { command } => {
            use codeagent_engine::memory;
            match command {
                MemoryCommand::Backup => println!(
                    "{}",
                    memory::backups::manage(&config, "backup", None, None)?
                ),
                MemoryCommand::Backups => println!(
                    "{}",
                    memory::backups::manage(&config, "backups", None, None)?
                ),
                MemoryCommand::Migrate { approve } => println!(
                    "{}",
                    memory::backups::manage(&config, "migrate", None, approve.as_deref())?
                ),
                MemoryCommand::Restore { id, approve } => println!(
                    "{}",
                    memory::backups::manage(&config, "restore", Some(&id), approve.as_deref())?
                ),
                MemoryCommand::RemoveBackup { id, approve } => println!(
                    "{}",
                    memory::backups::manage(
                        &config,
                        "remove-backup",
                        Some(&id),
                        approve.as_deref()
                    )?
                ),
                MemoryCommand::List => {
                    println!("{}", serde_json::to_string_pretty(&memory::list(&config)?)?)
                }
                MemoryCommand::Inspect => println!(
                    "{}",
                    serde_json::to_string_pretty(&memory::inspect(&config)?)?
                ),
                MemoryCommand::Search {
                    query,
                    limit,
                    offset,
                    model,
                } => {
                    let params = json!({"query":query,"limit":limit,"offset":offset,"model":model});
                    if model.is_some() {
                        println!("{}", memory::semantic(&config, &params).await?);
                    } else {
                        println!("{}", memory::recall(&config, &params)?);
                    }
                }
                MemoryCommand::Set {
                    key,
                    value,
                    source,
                    source_sha256,
                    pin,
                    expires_utc,
                } => memory::set(
                    &config,
                    &key,
                    &value,
                    memory::Metadata {
                        pinned: pin,
                        source,
                        source_sha256,
                        expires_utc,
                    },
                )?,
                MemoryCommand::Forget { key } => memory::update(&config, &key, None)?,
            }
        }
        Command::Skills { command } => {
            let all = context::skills(&config)?;
            match command {
                SkillCommand::Preview { prompt } => println!(
                    "{}",
                    serde_json::to_string_pretty(&codeagent_engine::skill_match::preview(
                        &config, &prompt
                    )?)?
                ),
                SkillCommand::List => println!(
                    "{}",
                    serde_json::to_string_pretty(&all.values().collect::<Vec<_>>())?
                ),
                SkillCommand::Show { name } => println!(
                    "{}",
                    safe_text(&workspace::text_file(
                        &all.get(&name)
                            .context("skill_not_found: unknown skill")?
                            .path,
                        64 << 10
                    )?)
                ),
            }
        }
        Command::Diff(scope) => {
            let diff = review::snapshot(&config, &scope.scope())?;
            print!("{}", safe_text(&diff.text));
        }
        Command::History { thread } => {
            if thread.as_ref().is_some_and(|s| {
                s.len() != 36 || !s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
            }) {
                bail!("invalid thread ID");
            }
            let Some(engine_home) = codeagent_engine::existing_engine_home(&config.home)? else {
                return Ok(0);
            };
            let root = engine_home.join("sessions");
            let mut files = Vec::new();
            sessions::files(&root, &mut files)?;
            files.sort();
            for file in files {
                if let Some(id) = &thread {
                    if !file
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .contains(id)
                    {
                        continue;
                    }
                    for (offset, line) in std::io::BufReader::new(std::fs::File::open(&file)?)
                        .lines()
                        .enumerate()
                    {
                        let data: serde_json::Value = serde_json::from_str(&line?)
                            .context("corrupt authoritative rollout; no tool replay attempted")?;
                        println!(
                            "{}",
                            json!({"schema_version":SCHEMA_VERSION,"kind":"history.record","offset":offset,"data":data})
                        );
                    }
                } else {
                    println!("{}", json!({"path":file}));
                }
            }
        }
    }
    Ok(0)
}

async fn once(
    config: ResolvedConfig,
    args: TurnArgs,
    mode: Mode,
    session: SessionAction,
) -> Result<i32> {
    let prompt = match args.prompt.as_deref() {
        None if mode == Mode::Review => "Review the current changes.".into(),
        None if args.run.output() == Output::Text
            && std::io::stdin().is_terminal()
            && !matches!(session, SessionAction::New) =>
        {
            return chat(config, session).await;
        }
        None if std::io::stdin().is_terminal() => {
            bail!("invalid_input: supply a prompt or pipe text on stdin")
        }
        None | Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .take((1 << 20) + 1)
                .read_to_string(&mut text)?;
            anyhow::ensure!(text.len() <= 1 << 20, "invalid_input: prompt exceeds 1 MiB");
            text
        }
        Some(s) => s.into(),
    };
    let schema = args
        .output_schema
        .map(|path| -> Result<_> {
            let path = workspace::checked_path(&config.cwd, &path, Some(&config.home))?;
            config
                .config
                .policy
                .check(path.strip_prefix(&config.cwd)?)?;
            let schema: serde_json::Value =
                serde_json::from_str(&workspace::text_file(&path, 64 << 10)?)?;
            anyhow::ensure!(
                schema.is_object(),
                "invalid_input: output schema must be a JSON object"
            );
            Ok(schema)
        })
        .transpose()?;
    let options = RunOptions {
        session,
        mode,
        files: args.files,
        transcript: args.transcript,
        review: args.comparison,
        transcript_attachments: args.transcript_attachments,
        images: args.images,
        skills: args.skills,
        output_schema: schema,
        ..Default::default()
    };
    run_once(config, prompt, options, args.run).await
}

async fn run_once(
    config: ResolvedConfig,
    prompt: String,
    mut options: RunOptions,
    args: RunArgs,
) -> Result<i32> {
    let output = args.output();
    options.only_tools = if args.no_tools {
        Some(Vec::new())
    } else {
        args.only_tools
    };
    options.require_changes = args.require_changes;
    options.only_edit = args.only_edit;
    options.file_rules = args
        .file_rules
        .iter()
        .map(|s| serde_json::from_str(s))
        .collect::<serde_json::Result<_>>()
        .context("invalid_input: invalid --file-rule JSON")?;
    options.require_checks = args.require_checks;
    options.repair_attempts = args.repair_attempts;
    options.max_tokens = args.max_tokens;
    options.max_tool_calls = args.max_tool_calls;
    options.max_cost_usd = args.max_cost_usd;
    let request = RunRequest {
        config,
        prompt,
        options,
        timeout: Duration::from_secs(args.timeout_secs),
    };
    let result = CodexEngineAdapter
        .drive(
            request,
            &mut |event| {
                if output == Output::Ndjson {
                    let mut stream = std::io::stdout().lock();
                    writeln!(stream, "{}", serde_json::to_string(&event)?)?;
                    stream.flush()?;
                }
                Ok(())
            },
            None,
        )
        .await?;
    match output {
        Output::Json => println!("{}", serde_json::to_string(&result)?),
        Output::Text => show(&result),
        Output::Ndjson => (),
    }
    Ok(exit_code(&result.status))
}

fn show(result: &codeagent_protocol::RunResult) {
    if let Some(text) = &result.message {
        println!("{}", safe_text(text));
    }
    if let Some(e) = &result.error {
        eprintln!("{}: {}", e.code, safe_text(&e.message));
    }
}

fn exit_code(status: &RunStatus) -> i32 {
    match status {
        RunStatus::Completed => 0,
        RunStatus::ApprovalRequired => 3,
        RunStatus::Cancelled => 130,
        RunStatus::BudgetExceeded => 4,
        RunStatus::Failed => 1,
    }
}

async fn chat(config: ResolvedConfig, mut session: SessionAction) -> Result<i32> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let interactive = std::io::stdin().is_terminal();
    let mut reader = BufReader::new(tokio::io::stdin());
    if interactive {
        eprintln!("CodeAgent · /help for commands");
    }
    let mut previous = 0;
    let mut history: std::collections::VecDeque<String> = Default::default();
    let commands = [
        "/help",
        "/new",
        "/resume",
        "/fork",
        "/sessions",
        "/compact",
        "/plan",
        "/review",
        "/diff",
        "/paste",
        "/history",
        "/complete",
        "/exit",
    ];
    loop {
        if interactive {
            eprint!("> ");
            std::io::stderr().flush()?;
        }
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(previous);
        }
        if line.trim() == "/paste" {
            line.clear();
            if interactive {
                eprintln!("Finish multiline input with /send on a separate line.");
            }
            loop {
                let mut part = String::new();
                if reader.read_line(&mut part).await? == 0 {
                    bail!("multiline input ended before /send")
                }
                if part.trim_end() == "/send" {
                    break;
                }
                line.push_str(&part);
                anyhow::ensure!(line.len() <= 1 << 20, "input too long");
            }
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if cmd == "/history" {
            for (i, s) in history.iter().enumerate() {
                println!("{} {}", i + 1, safe_text(s));
            }
            continue;
        }
        if cmd == "/complete" {
            for command in commands.iter().filter(|s| s.starts_with(rest.trim())) {
                println!("{command}");
            }
            continue;
        }
        let (mode, prompt) = match cmd {
            "/quit" | "/exit" => return Ok(previous),
            "/help" => {
                println!(
                    "/new  /resume <id|last>  /fork <id|last>  /sessions  /compact  /plan <task>  /review  /diff  /paste  /history  /complete <prefix>  /exit"
                );
                continue;
            }
            "/new" => {
                session = SessionAction::New;
                continue;
            }
            "/resume" | "/fork" => {
                let selected = codeagent_engine::session_ops::select(
                    &config,
                    if rest.trim().is_empty() {
                        "last"
                    } else {
                        rest.trim()
                    },
                )?;
                session = if cmd == "/resume" {
                    SessionAction::Resume(selected.id)
                } else {
                    SessionAction::Fork(selected.id)
                };
                continue;
            }
            "/sessions" => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&codeagent_engine::session_ops::query(
                        &config, "", false, 0, 1000
                    )?)?
                );
                continue;
            }
            "/diff" => {
                println!("{}", safe_text(&review::diff(&config)?));
                continue;
            }
            "/compact" => {
                if !rest.trim().is_empty() || matches!(session, SessionAction::New) {
                    eprintln!(
                        "Use /compact in an active conversation. Select one with /resume <id|last>."
                    );
                    previous = 1;
                    if !interactive {
                        return Ok(previous);
                    }
                    continue;
                }
                (Mode::Compact, "")
            }
            "/plan" => (Mode::Plan, rest),
            "/review" => (
                Mode::Review,
                if rest.is_empty() {
                    "Review the current changes."
                } else {
                    rest
                },
            ),
            _ => (Mode::Work, line),
        };
        if !prompt.is_empty() {
            if history.len() >= 100 {
                history.pop_front();
            }
            history.push_back(prompt.to_owned());
        }
        let request = RunRequest {
            config: config.clone(),
            prompt: prompt.into(),
            timeout: Duration::from_secs(300),
            options: RunOptions {
                session: session.clone(),
                mode,
                ..Default::default()
            },
        };
        let result = CodexEngineAdapter
            .drive(
                request,
                &mut |e| {
                    if interactive
                        && (e.kind.ends_with("dynamic_tool_call_request")
                            || e.kind.ends_with("exec_command_begin")
                            || e.kind.ends_with("patch_apply_begin"))
                    {
                        eprintln!(
                            "[{}]",
                            safe_text(
                                e.data
                                    .get("tool")
                                    .and_then(|t| t.as_str())
                                    .unwrap_or(&e.kind)
                            )
                        );
                    }
                    Ok(())
                },
                if interactive { Some(&mut reader) } else { None },
            )
            .await?;
        show(&result);
        previous = exit_code(&result.status);
        if previous == 0
            && let Some(id) = result.thread_id
        {
            session = SessionAction::Resume(id);
        }
        if previous != 0 && !interactive {
            return Ok(previous);
        }
    }
}

fn executable(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|p| {
            p.join(if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.into()
            })
        })
        .find(|p| p.is_file())
}
fn safe_text(text: &str) -> String {
    codeagent_engine::terminals::display_text(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_routes_are_the_same_task_parser() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let mut cli = Cli::try_parse_from([
            "ca",
            "local",
            "--model",
            "data.gguf",
            "--server",
            "trusted",
            "exec",
            "check",
            "--no-tools",
            "--format",
            "json",
        ])
        .unwrap();
        assert!(cli.expand_local().is_some());
        assert!(
            matches!(cli.command,Some(Command::Task(task)) if matches!(task.as_ref(),ModelTask::Exec(t) if t.run.no_tools && t.run.output()==Output::Json))
        );
    }
    #[test]
    fn machine_startup_failure_uses_versioned_event() {
        let value = startup_failure(Output::Ndjson, "sandbox_unavailable: test".into());
        let event = codeagent_protocol::Event::parse(&value.to_string()).unwrap();
        assert_eq!(event.data["error"]["code"], "sandbox_unavailable");
    }
    #[test]
    fn platform_mismatched_helper_never_reaches_upstream_dotenv_loader() {
        if cfg!(windows) {
            assert!(!is_supported_helper("--codex-run-as-arg0-exec-helper"));
        } else {
            assert!(!is_supported_helper("--run-as-windows-sandbox"));
        }
    }
    #[test]
    fn terminal_control_sequences_cannot_reach_terminal() {
        assert!(!safe_text("\u{1b}]52;c;payload\u{07}").contains('\u{1b}'));
    }
}
