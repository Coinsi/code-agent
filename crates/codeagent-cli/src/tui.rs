//! Interactive, alternate-screen terminal UI. The line protocol remains available
//! as "chat" and on redirected stdin/stdout.
use crate::client::{Client, costs, limits, mode_label, parse_budget, val};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute, queue,
    style::{Color, Print, ResetColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use serde_json::json;
use std::{
    io::{self, IsTerminal, Write},
    time::Duration,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const HELP:&str="/new   /resume [ID]   /fork [ID]   /sessions [查询]  /more  /earlier  /compact\n/plan  /work  /review  /investigate  /file 路径  /skill 名称  /clear-files\n/only-edit 路径（可重复添加） /clear-edits 清空下次执行的指定文件\n/diff  /files  /grep 正则  /rules  /memory  /skills  /stats  /runs  /jobs\n/model ID  /budget tokens [工具次数] [金额]  /trace  /brief  /context  /policy  /ack 事件ID applied|not-applied|unknown
/runs [序号]  /queue [下一条任务]  /unqueue 序号  /rename 标题  /archive  /archived  /restore ID  /process  /checks  /history  /details  /cancel  /close  /exit";
const CMDS: &[&str] = &[
    "/new",
    "/queue",
    "/unqueue",
    "/resume",
    "/fork",
    "/sessions",
    "/more",
    "/earlier",
    "/compact",
    "/plan",
    "/work",
    "/review",
    "/investigate",
    "/file",
    "/skill",
    "/clear-files",
    "/only-edit",
    "/clear-edits",
    "/diff",
    "/files",
    "/grep",
    "/rules",
    "/memory",
    "/skills",
    "/stats",
    "/runs",
    "/jobs",
    "/model",
    "/budget",
    "/details",
    "/cancel",
    "/close",
    "/exit",
    "/help",
    "/trace",
    "/ack",
    "/brief",
    "/context",
    "/policy",
    "/rename",
    "/archive",
    "/archived",
    "/restore",
    "/process",
    "/checks",
    "/history",
];
struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            ResetColor,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}
#[derive(Default)]
struct Editor {
    text: String,
    cursor: usize,
    history: Vec<String>,
    pos: usize,
    draft: String,
    scroll: usize,
}
impl Editor {
    fn set(&mut self, s: String) {
        self.cursor = s.len();
        self.text = s;
    }
    fn push(&mut self, value: &str) {
        let value = crate::safe_text(&value.replace("\r\n", "\n").replace('\r', "\n"));
        if self.text.len() + value.len() > 1 << 20 {
            return;
        }
        self.text.insert_str(self.cursor, &value);
        self.cursor += value.len();
    }
    fn left(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |v| v.0)
    }
    fn right(&self) -> usize {
        self.cursor
            + self.text[self.cursor..]
                .graphemes(true)
                .next()
                .map_or(0, str::len)
    }
    fn prev(&mut self) {
        if self.pos == self.history.len() {
            self.draft = self.text.clone();
        }
        if self.pos > 0 {
            self.pos -= 1;
            self.set(self.history[self.pos].clone());
        }
    }
    fn next(&mut self) {
        if self.pos < self.history.len() {
            self.pos += 1;
            self.set(
                self.history
                    .get(self.pos)
                    .cloned()
                    .unwrap_or_else(|| self.draft.clone()),
            );
        }
    }
    fn submitted(&mut self, save: bool) {
        if save && !self.text.trim().is_empty() && self.history.last() != Some(&self.text) {
            self.history.push(self.text.clone());
            if self.history.len() > 150 {
                self.history.remove(0);
            }
        }
        self.pos = self.history.len();
        self.set(String::new());
        self.draft.clear();
        self.scroll = 0;
    }
}
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for cluster in text.graphemes(true) {
        if matches!(cluster, "\n" | "\r\n") {
            lines.push(std::mem::take(&mut line));
            used = 0;
            continue;
        }
        let cluster = if cluster == "\t" {
            " "
        } else if cluster.chars().any(|ch| {
            ch.is_control() || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        }) {
            continue;
        } else {
            cluster
        };
        let w = cluster.width();
        if used > 0 && used + w > width {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        line.push_str(cluster);
        used += w;
    }
    lines.push(line);
    lines
}
fn row_text(text: &str, width: usize) -> String {
    let lines = wrap(text, width);
    if lines.len() == 1 {
        return lines.into_iter().next().unwrap_or_default();
    }
    let mut result = lines[0].as_str();
    while result.width() >= width && !result.is_empty() {
        result = &result[..result.grapheme_indices(true).next_back().map_or(0, |x| x.0)];
    }
    format!("{}…", result.trim_end())
}
fn heading(project: &str, mode: &str, model: &str, local: bool, width: usize) -> String {
    let model = if local {
        format!("本机 · {model}")
    } else {
        model.to_owned()
    };
    let title = format!("CodeAgent  /  {project}  ·  {mode}  ·  {model}");
    let compact = format!("CodeAgent · {mode} · {project}");
    let short = format!("CodeAgent {mode}");
    let chosen = if title.width() <= width {
        title
    } else if compact.width() <= width {
        compact
    } else if short.width() <= width {
        short
    } else {
        mode.to_owned()
    };
    row_text(&chosen, width)
}

fn draw(c: &Client, editor: &Editor) -> Result<()> {
    let (cols, rows) = terminal::size()?;
    let width = cols.saturating_sub(3).max(2) as usize;
    let mut out = io::stdout().lock();
    queue!(out, Hide, MoveTo(0, 0), Clear(ClearType::All))?;
    if rows < 7 || cols < 14 {
        queue!(out, Print("CodeAgent"))?;
        out.flush()?;
        return Ok(());
    }
    let mut lines: Vec<(Color, String)> = Vec::new();
    let mut add =
        |color, text: &str| lines.extend(wrap(text, width).into_iter().map(|s| (color, s)));
    let head = heading(
        val(&c.config["project"]),
        mode_label(&c.mode),
        val(&c.config["provider"]["model"]),
        c.config["local_model"].is_object(),
        width,
    );
    queue!(
        out,
        MoveTo(1, 0),
        SetForegroundColor(Color::Cyan),
        Print(head)
    )?;
    if !c.panel.is_empty() {
        add(Color::Green, &format!("{}   ·   Esc 关闭", c.panel));
        if !c.panel_error.is_empty() {
            add(Color::Red, &c.panel_error);
        } else if let Some(s) = c.panel_data["text"].as_str() {
            add(Color::Reset, s);
        } else if c.panel_data.is_null() {
            add(Color::Reset, "正在加载…");
        } else if c.panel == "context" {
            for line in super::client::context_lines(&c.panel_data) {
                add(Color::Reset, &line);
            }
            if let Some(note) = c.panel_data["checkpoints"][0]["summary_preview"].as_str() {
                add(Color::Cyan, note);
            }
        } else if c.panel == "runs" {
            let rows = c.panel_data.as_array().map_or(&[][..], Vec::as_slice);
            for (n, r) in rows.iter().enumerate().rev() {
                add(
                    Color::Reset,
                    &format!("{}   {}", n + 1, crate::client::run_caption(r)),
                );
            }
            add(
                Color::Cyan,
                if rows.is_empty() {
                    "暂无后台会话"
                } else {
                    "/runs 序号  重新打开会话"
                },
            );
        } else if c.panel == "stats" {
            let v = &c.panel_data;
            add(
                Color::Cyan,
                "各会话按最近一次累计用量统计，包含继承的上下文",
            );
            for item in v["threads"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .take(15)
                .rev()
            {
                add(
                    Color::Reset,
                    &format!(
                        "{}   {} 轮 · {} 次工具 · {} ms · {}",
                        val(&item["thread_id"]),
                        item["turns"],
                        item["tool_calls"],
                        item["elapsed_ms"],
                        costs(item)
                    ),
                );
            }
            if let Some(p95) = v["elapsed_ms"]["p95"].as_u64() {
                add(
                    Color::Reset,
                    &format!(
                        "单轮耗时    中位数 {} ms  ·  P95 {p95} ms",
                        v["elapsed_ms"]["p50"]
                    ),
                );
            }
            add(
                Color::Cyan,
                &format!(
                    "已知用量    {} tokens  ·  {}  ·  {} 个会话费用未知",
                    v["known_tokens"],
                    costs(v),
                    v["unknown_cost_threads"]
                ),
            );
            add(Color::Green, &format!("后续任务    {}", limits(&c.budget)));
        } else {
            add(Color::Reset, &serde_json::to_string_pretty(&c.panel_data)?);
        }
    } else {
        if c.messages.is_empty() {
            add(Color::Reset, "输入任务，或使用 /help 查看命令。");
        }
        if c.before > 0 && !c.live() {
            add(Color::Reset, &format!("{}    /earlier", c.earlier_label()));
        }
        for (role, text) in c.messages.iter().rev().take(160).rev() {
            let (color, prefix) = match role.as_str() {
                "user" => (Color::Green, "› "),
                "assistant" => (Color::Reset, "  "),
                "output" if !c.details => continue,
                "output" => (Color::Reset, "  "),
                _ => (Color::Cyan, "· "),
            };
            add(color, &format!("{prefix}{text}"));
        }
        if !c.partial.is_empty() {
            add(Color::Reset, &c.partial);
        }
    }
    if !c.warning.is_empty() {
        add(Color::Red, &c.warning);
    }
    let scope = c.show_edit_scope();
    if !scope.is_empty() {
        add(Color::Cyan, &scope);
    }
    if !c.attachments.is_empty() {
        add(
            Color::Cyan,
            &c.attachments
                .iter()
                .map(|r| {
                    r["path"]
                        .as_str()
                        .or_else(|| r["name"].as_str())
                        .unwrap_or("")
                })
                .collect::<Vec<_>>()
                .join("  "),
        );
    }
    if !c.pending.is_null() {
        let data = &c.pending["data"];
        if let Some(files) = data["proposed"].as_array()
            && !c.details
        {
            for file in files {
                add(Color::Yellow, val(&file["path"]));
                if let Some(diff) = file["unified"].as_str() {
                    for line in diff.lines() {
                        add(
                            if line.starts_with('+') {
                                Color::Green
                            } else if line.starts_with('-') {
                                Color::Red
                            } else {
                                Color::Reset
                            },
                            line,
                        );
                    }
                } else {
                    add(Color::Yellow, "无法完整预览，请按 F2 核对参数");
                }
            }
            add(Color::Reset, "F2 查看完整参数  ·  PgUp 查看上方内容");
        } else if c.pending["kind"] == "question" && !c.details {
            add(Color::Yellow, val(&data["question"]));
            for opt in data["options"].as_array().into_iter().flatten() {
                add(
                    Color::Cyan,
                    &format!("{}  {}", val(&opt["label"]), val(&opt["description"])),
                );
            }
        } else {
            add(Color::Yellow, &serde_json::to_string_pretty(data)?);
        }
        add(
            Color::Yellow,
            if c.pending["kind"] == "approval" {
                "只允许此次操作？输入 y 或 n 后回车"
            } else {
                "输入回复并按回车"
            },
        );
    }
    let input = wrap(&editor.text, width - 2);
    let prefix = wrap(&editor.text[..editor.cursor], width - 2);
    let inputrows = input.len().min((rows as usize / 3).clamp(1, 7));
    let first = prefix.len().saturating_sub(inputrows);
    let available = rows as usize - 4 - inputrows;
    let end = lines
        .len()
        .saturating_sub(editor.scroll.min(lines.len().saturating_sub(available)));
    for (y, (color, line)) in lines[end.saturating_sub(available)..end].iter().enumerate() {
        queue!(
            out,
            MoveTo(1, (y + 1) as u16),
            SetForegroundColor(*color),
            Print(line)
        )?;
    }
    let mut status = if c.status.is_empty() {
        let execution = match c.config["tools"]["execution"].as_str().unwrap_or_default() {
            "disabled" => "工具已关闭",
            "read_only" => "只读",
            "workspace_write" => "工作区可写",
            other => other,
        };
        let isolation = match c.config["isolation"].as_str().unwrap_or_default() {
            "unavailable" => "隔离不可用",
            "unisolated" => "未隔离",
            "appcontainer" => "AppContainer",
            "wsl" => "WSL",
            "docker" => "Docker",
            other => other,
        };
        format!("{execution}  ·  {isolation}")
    } else {
        c.status.clone()
    };
    if c.budget.as_object().is_some_and(|o| !o.is_empty()) {
        status.push_str(&format!("   /   后续任务 {}", limits(&c.budget)));
    }
    queue!(
        out,
        MoveTo(1, (available + 1) as u16),
        SetForegroundColor(Color::Reset),
        Print(row_text(&status, width))
    )?;
    for (i, line) in input.iter().skip(first).take(inputrows).enumerate() {
        queue!(
            out,
            MoveTo(1, (available + 2 + i) as u16),
            SetForegroundColor(Color::Green),
            Print(if i == 0 { "› " } else { "  " }),
            ResetColor,
            Print(line)
        )?;
    }
    let footer = if width < 43 {
        if c.live() {
            if c.pending.is_object() {
                "Enter 回答 · Ctrl+C 停止"
            } else {
                "Ctrl+C 停止 · F2 详情"
            }
        } else if width >= 28 {
            "Enter 发送 · Alt+Enter 换行"
        } else {
            "Enter 发送"
        }
    } else if c.live() {
        if c.pending.is_object() {
            "Enter 回答  ·  Ctrl+C 停止  ·  PgUp/PgDn 滚动"
        } else if c.run["can_queue"] == true {
            "Enter 补充本轮  ·  /queue 下一轮  ·  Ctrl+C 停止  ·  F2 详情"
        } else if c.run["can_steer"] == true {
            "Enter 补充本轮  ·  Ctrl+C 停止  ·  PgUp/PgDn 滚动  ·  F2 详情"
        } else {
            "Ctrl+C 停止  ·  PgUp/PgDn 滚动  ·  F2 工具详情"
        }
    } else {
        "Enter 发送  ·  Alt+Enter 换行  ·  Tab 补全  ·  F2 工具详情  ·  Ctrl+D 退出"
    };
    queue!(
        out,
        MoveTo(1, rows - 1),
        SetForegroundColor(Color::Reset),
        Print(row_text(footer, width)),
        ResetColor,
        MoveTo(
            (3 + UnicodeWidthStr::width(prefix.last().unwrap().as_str())) as u16,
            (available + 1 + prefix.len() - first) as u16
        ),
        Show
    )?;
    out.flush()?;
    Ok(())
}
fn dispatch(c: &mut Client, line: &str) -> Result<bool> {
    let line = line.trim();
    let (cmd, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    if !c.pending.is_null() {
        if cmd == "/cancel" {
            c.cancel()?;
            return Ok(true);
        }
        let answer = if c.pending["kind"] == "approval" {
            match line.to_ascii_lowercase().as_str() {
                "y" | "yes" => "yes",
                "n" | "no" | "" => "no",
                _ => anyhow::bail!("请输入 y 或 n"),
            }
        } else {
            line
        };
        c.respond(answer)?;
        return Ok(true);
    }
    match cmd {
        "/quit" | "/exit" => return Ok(false),
        "/new" => c.switch(None)?,
        "/help" => {
            c.panel.clear();
            c.messages.push(("help".into(), HELP.into()));
        }
        "/close" => c.panel.clear(),
        "/details" => c.details = !c.details,
        "/cancel" => c.cancel()?,
        "/queue" if !rest.is_empty() => c.enqueue(rest)?,
        "/queue" => {
            let rows = c
                .queue_items()
                .iter()
                .enumerate()
                .map(|(i, v)| format!("{}   {}", i + 1, val(&v["prompt"])))
                .collect::<Vec<_>>();
            let text = if rows.is_empty() {
                "没有排队的输入".to_string()
            } else {
                rows.join("\n")
            };
            c.messages.push(("notice".into(), text));
            c.panel.clear();
        }
        "/unqueue" => {
            let n = rest
                .parse::<usize>()
                .ok()
                .filter(|n| *n > 0)
                .context("用法 /unqueue 序号")?;
            c.withdraw(n - 1)?;
            c.panel.clear();
        }
        "/compact" => c.submit(true)?,
        "/earlier" => {
            let n = c.earlier()?;
            c.panel.clear();
            if n > 0 {
                c.panel = "earlier".into();
                c.panel_error.clear();
                let text = c
                    .messages
                    .iter()
                    .take(n)
                    .map(|(role, text)| format!("{role}   {text}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                c.panel_data = json!({"text":format!("{text}\n还剩 {} 条早期消息    /earlier 继续    Esc 返回",c.before)});
            }
        }
        "/sessions" | "/archived" | "/more" => {
            let start = if cmd == "/more" {
                let start = c.sessions.len();
                c.more_sessions()?;
                start
            } else {
                c.archived = cmd == "/archived";
                c.search = rest.to_owned();
                c.refresh()?;
                0
            };
            c.panel.clear();
            c.messages.push((
                "sessions".into(),
                c.sessions
                    .iter()
                    .enumerate()
                    .skip(start)
                    .map(|(i, s)| format!("{}  {}  {}", i + 1, val(&s["id"]), val(&s["title"])))
                    .collect::<Vec<_>>()
                    .join("\n")
                    + if c.has_older {
                        "\n/more 加载更多会话"
                    } else {
                        ""
                    },
            ));
        }
        "/fork" | "/resume" => {
            let default = c.thread.clone().or_else(|| {
                c.sessions
                    .first()
                    .and_then(|v| v["id"].as_str().map(String::from))
            });
            let id = if rest.is_empty() || rest == "last" {
                default
            } else if let Ok(n) = rest.parse::<usize>() {
                n.checked_sub(1)
                    .and_then(|i| c.sessions.get(i))
                    .map(|s| val(&s["id"]).to_string())
            } else {
                Some(rest.to_owned())
            };
            ensure!(id.is_some(), "未找到会话");
            c.switch(id)?;
            c.fork = cmd == "/fork";
            c.panel.clear();
        }
        "/runs" if !rest.is_empty() => {
            let n = rest
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .context("用法 /runs 序号")?;
            ensure!(c.panel == "runs", "先输入 /runs 查看后台会话");
            let id = c.panel_data[n]["id"]
                .as_str()
                .context("没有这个序号")?
                .to_owned();
            c.open_run(&id)?;
        }
        "/diff" | "/memory" | "/stats" | "/jobs" | "/skills" | "/rules" | "/runs" | "/files" => {
            c.load(&cmd[1..], json!({"limit":200}))
        }
        "/trace" | "/brief" | "/context" => {
            let id = c
                .thread
                .clone()
                .ok_or_else(|| anyhow::anyhow!("请先打开会话"))?;
            c.load(&cmd[1..], json!({"id":id}));
        }
        "/policy" | "/process" | "/checks" => c.load(&cmd[1..], json!({})),
        "/ack" => {
            let id = c
                .thread
                .clone()
                .ok_or_else(|| anyhow::anyhow!("请先打开会话"))?;
            let (event, outcome) = rest.split_once(' ').ok_or_else(|| {
                anyhow::anyhow!("先用 /trace 核对，再输入 /ack 事件ID applied|not-applied|unknown")
            })?;
            c.api(
                "trace.acknowledge",
                json!({"id":id,"event_id":event,"outcome":outcome.trim()}),
            )?;
            c.status = "已记录核对结果，未重复执行。".into();
            c.load("trace", json!({"id":id}));
        }
        "/history" => {
            c.panel.clear();
            c.messages.push((
                "history".into(),
                "上下键浏览最近输入。自动跳过归档会话和疑似密钥。".into(),
            ));
        }
        "/rename" | "/archive" | "/restore" => {
            let id = if cmd == "/restore" {
                ensure!(!rest.is_empty(), "请指定要恢复的会话 ID");
                rest.to_string()
            } else {
                c.thread
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("请先打开会话"))?
            };
            ensure!(cmd != "/rename" || !rest.is_empty(), "请输入新标题");
            c.api(
                &format!("session.{}", &cmd[1..]),
                json!({"id":id,"title":rest}),
            )?;
            if cmd == "/archive" {
                c.switch(None)?;
            }
            c.archived = false;
            c.search.clear();
            c.refresh()?;
            c.status = "已更新会话".into();
        }
        "/grep" => c.load("grep", json!({"pattern":rest})),
        "/file" => {
            let f = c.api("preview", json!({"path":rest}))?;
            c.attachments
                .push(json!({"kind":f["kind"],"path":rest,"sha256":f["sha256"]}));
            c.panel.clear();
        }
        "/skill" => {
            c.attachments.push(json!({"name":rest}));
            c.panel.clear();
        }
        "/clear-files" => c.attachments.clear(),
        "/only-edit" => {
            anyhow::ensure!(!c.live(), "本轮已启动，无法更改文件范围");
            let file = rest.trim();
            anyhow::ensure!(
                !file.is_empty() && !file.contains(['\r', '\n']),
                "请填写一个相对路径。可重复添加文件"
            );
            let mut files = c.edit_scope();
            if !files.iter().any(|p| p == file) {
                files.push(file.to_owned());
            }
            anyhow::ensure!(files.len() <= 32, "最多选择 32 个文件");
            c.edit_files = files.join("\n");
            c.messages.push((
                "notice".into(),
                "仅允许模型修改指定文件。命令工具、MCP 和委派已关闭。/clear-edits 可清空列表。"
                    .into(),
            ));
            c.panel.clear();
        }
        "/clear-edits" => {
            anyhow::ensure!(!c.live(), "本轮已启动，无法更改文件范围");
            c.edit_files.clear();
            c.status = "已清空下次执行的文件限制".into();
        }
        "/model" => {
            c.config = c.api("route", json!({"role":c.mode,"model":rest}))?;
            c.status = format!("已选择 {rest}");
        }
        "/budget" => {
            let fields = rest.split_whitespace().collect::<Vec<_>>();
            c.budget = parse_budget(&fields)?;
            c.messages.push((
                "notice".into(),
                format!("后续任务预算  {}", limits(&c.budget)),
            ));
            c.panel.clear();
        }
        _ => {
            let text = if matches!(cmd, "/plan" | "/work" | "/review" | "/investigate") {
                c.mode = cmd[1..].into();
                rest
            } else {
                line
            };
            c.panel.clear();
            if !text.is_empty() {
                c.prompt = text.into();
                c.submit(false)?;
            }
        }
    }
    Ok(true)
}

pub fn launch(runtime: &tokio::runtime::Runtime, config: ResolvedConfig) -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "tui requires an interactive terminal; use chat for line input"
    );
    let history = if config.config.features.read
        && config.config.tools.execution >= codeagent_config::ToolExecution::ReadOnly
    {
        codeagent_engine::session_ops::input_history(&config).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut c = Client::new(config, runtime.handle().clone())?;
    terminal::enable_raw_mode()?;
    let guard = Screen;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    let mut editor = Editor {
        pos: history.len(),
        history,
        ..Editor::default()
    };
    let mut dirty = true;
    let mut pending = String::new();
    let mut paused = None;
    loop {
        let before =
            c.live() || (!c.panel.is_empty() && c.panel_data.is_null() && c.panel_error.is_empty());
        let just_stopped = c.local_stopped() && c.config["local_model"]["stopped"] != true;
        let r = c.poll();
        dirty |= just_stopped;
        c.record(r);
        if pending != val(&c.pending["id"]) {
            if c.pending.is_null() {
                if let Some((text, cursor)) = paused.take() {
                    editor.text = text;
                    editor.cursor = cursor;
                }
            } else {
                if paused.is_none() {
                    paused = Some((std::mem::take(&mut editor.text), editor.cursor));
                }
                editor.set(String::new());
                editor.scroll = 0;
            }
            pending = val(&c.pending["id"]).to_owned();
            dirty = true;
        }
        if dirty || before {
            draw(&c, &editor)?;
            dirty = false
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        dirty = true;
        match event::read()? {
            Event::Resize(..) => {}
            Event::Paste(text) => editor.push(&text),
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                match k.code {
                    KeyCode::Char('c') if ctrl => {
                        if c.live() {
                            let r = c.cancel();
                            c.record(r);
                        } else if editor.text.is_empty() {
                            break;
                        } else {
                            editor.set(String::new());
                        }
                    }
                    KeyCode::Char('d') if ctrl => break,
                    KeyCode::Char('l') if ctrl => {
                        c.panel.clear();
                        c.warning.clear();
                    }
                    KeyCode::Char('j') if ctrl => editor.push("\n"),
                    KeyCode::Char(ch) if !ctrl => editor.push(&ch.to_string()),
                    KeyCode::Backspace => {
                        let i = editor.left();
                        editor.text.drain(i..editor.cursor);
                        editor.cursor = i;
                    }
                    KeyCode::Delete => {
                        let i = editor.right();
                        editor.text.drain(editor.cursor..i);
                    }
                    KeyCode::Left => editor.cursor = editor.left(),
                    KeyCode::Right => editor.cursor = editor.right(),
                    KeyCode::Home => editor.cursor = 0,
                    KeyCode::End => editor.cursor = editor.text.len(),
                    KeyCode::Up if c.pending.is_null() => editor.prev(),
                    KeyCode::Down if c.pending.is_null() => editor.next(),
                    KeyCode::PageUp => editor.scroll = editor.scroll.saturating_add(10),
                    KeyCode::PageDown => editor.scroll = editor.scroll.saturating_sub(10),
                    KeyCode::Esc => {
                        c.panel.clear();
                        c.warning.clear();
                        editor.scroll = 0;
                    }
                    KeyCode::F(2) => c.details = !c.details,
                    KeyCode::Tab if c.pending.is_null() => {
                        let matches = CMDS
                            .iter()
                            .filter(|v| v.starts_with(&editor.text))
                            .copied()
                            .collect::<Vec<_>>();
                        if matches.len() == 1 {
                            editor.set(format!("{} ", matches[0]));
                        } else if !matches.is_empty() {
                            c.status = matches.join("  ");
                        }
                    }
                    KeyCode::Enter
                        if k.modifiers
                            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
                    {
                        editor.push("\n")
                    }
                    KeyCode::Enter => {
                        let save =
                            c.pending.is_null() && !editor.text.trim_start().starts_with("/ack ");
                        c.warning.clear();
                        match dispatch(&mut c, &editor.text) {
                            Ok(false) => break,
                            Ok(true) => editor.submitted(save),
                            Err(e) => c.warning = format!("{e:#}"),
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    drop(guard);
    runtime.block_on(c.app.shutdown());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budget_validation() {
        assert_eq!(
            parse_budget(&["-", "4", "0.5"]).unwrap(),
            json!({"max_tool_calls":4,"max_cost_usd":0.5})
        );
        assert!(parse_budget(&["3", "2", "inf"]).is_err());
        assert!(parse_budget(&["-1"]).is_err());
        assert_eq!(limits(&parse_budget(&[]).unwrap()), "未设上限");
    }
    #[test]
    fn narrow_display_keeps_mode_and_whole_graphemes() {
        let label = heading("project", "执行", "a-long-name", false, 33);
        assert_eq!(label, "CodeAgent · 执行 · project");
        assert_eq!(row_text("输入多行文字", 7), "输入多…");
        assert_eq!(row_text("label\nmore", 12), "label…");
        assert_eq!(wrap("ab👩‍💻e\u{301}汉", 4), ["ab👩‍💻", "e\u{301}汉"]);
        let mut e = Editor::default();
        e.push("中👩‍💻e\u{301}");
        e.cursor = e.left();
        assert_eq!(&e.text[..e.cursor], "中👩‍💻");
        e.cursor = e.left();
        assert_eq!(&e.text[..e.cursor], "中");
        assert_eq!(&e.text[e.cursor..e.right()], "👩‍💻");
    }

    #[test]
    fn editing_unicode_and_safe_wrapping() {
        let mut e = Editor::default();
        e.push("a汉🙂");
        e.cursor = e.left();
        e.push("字");
        assert_eq!(e.text, "a汉字🙂");
        assert_eq!(wrap("a汉字", 3), ["a汉", "字"]);
        assert!(!wrap("\u{1b}]52;bad\u{7}", 80)[0].contains('\u{1b}'));
        e.submitted(true);
        e.push("draft");
        e.prev();
        assert_eq!(e.text, "a汉字🙂");
        e.next();
        assert_eq!(e.text, "draft");
    }
}
