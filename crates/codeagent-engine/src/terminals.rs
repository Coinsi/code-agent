//! A bounded terminal pool for a single foreground workbench. No PID is ever
//! persisted or reused. Losing the process owner ends access to its handles.
use crate::{integrations::host, local_state::*};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use codex_utils_pty::TerminalSize;
mod plain;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;
#[cfg(windows)]
pub use windows::dispatch as host_entry;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as backend;

pub fn display_text(text: &str) -> String {
    plain::Plain::default().write(text)
}
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

enum Action {
    Write(Vec<u8>),
    Size(TerminalSize),
    Stop,
}
struct Control(Action, oneshot::Sender<Result<()>>);
#[derive(Default)]
struct Output {
    plain: plain::Plain,
    tail: Vec<u8>,
    data: VecDeque<(u64, String)>,
    size: usize,
    next: u64,
    bytes: u64,
    exit: Option<i32>,
    finished: bool,
    error: Option<String>,
    artifact: Option<String>,
}
impl Output {
    fn add(&mut self, chunk: &[u8]) {
        self.bytes += chunk.len() as u64;
        self.tail.extend_from_slice(chunk);
        let mut s = String::new();
        let mut used = 0;
        while used < self.tail.len() {
            let current = &self.tail[used..];
            match std::str::from_utf8(current) {
                Ok(text) => {
                    s.push_str(text);
                    used = self.tail.len();
                }
                Err(e) => {
                    s.push_str(
                        std::str::from_utf8(&current[..e.valid_up_to()]).unwrap_or_default(),
                    );
                    used += e.valid_up_to();
                    if let Some(n) = e.error_len() {
                        s.push('\u{fffd}');
                        used += n;
                    } else if chunk.is_empty() {
                        s.push('\u{fffd}');
                        used = self.tail.len();
                    } else {
                        break;
                    }
                }
            }
        }
        self.tail.drain(..used);
        let s = self.plain.write(&s);
        if s.is_empty() {
            return;
        }
        self.next += 1;
        self.size += s.len();
        self.data.push_back((self.next, s));
        while self.size > 512 << 10 || self.data.len() > 4096 {
            if let Some((_, s)) = self.data.pop_front() {
                self.size -= s.len();
            }
        }
    }
}
struct Terminal {
    program: String,
    id: String,
    started: Instant,
    tx: mpsc::Sender<Control>,
    state: Arc<Mutex<Output>>,
}
#[cfg(test)]
mod output_tests {
    use super::*;
    #[test]
    fn split_unicode_does_not_emit_replacement_characters() {
        let mut stream = Output::default();
        let input = "你好🔍 ab";
        for b in input.as_bytes() {
            stream.add(&[*b]);
        }
        stream.add(&[]);
        assert_eq!(
            stream
                .data
                .iter()
                .map(|(_, s)| s.as_str())
                .collect::<String>(),
            input
        );
        assert_eq!(stream.bytes, input.len() as u64);
        stream.add(&[0xff, 0xef]);
        stream.add(&[]);
        assert_eq!(stream.data.back().unwrap().1, "\u{fffd}");
    }
}
impl Terminal {
    fn snapshot(&self, after: Option<u64>) -> Value {
        let data = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut v = json!({"id":self.id,"program":self.program,"finished":data.finished,"exit":data.exit,"error":data.error,
            "bytes":data.bytes,"artifact":data.artifact,"cursor":data.next});
        if let Some(after) = after {
            let first = data.data.front().map_or(data.next + 1, |e| e.0);
            v["truncated"] = json!(first > after.saturating_add(1));
            v["output"] = json!(
                data.data
                    .iter()
                    .filter(|(seq, _)| *seq > after)
                    .map(|(_, s)| s.as_str())
                    .collect::<String>()
            );
        }
        v
    }
}
#[derive(Default, Clone)]
pub struct Pool(Arc<Mutex<BTreeMap<String, Arc<Terminal>>>>);
fn size(p: &Value) -> Result<TerminalSize> {
    let rows = p["rows"].as_u64().unwrap_or(25);
    let cols = p["cols"].as_u64().unwrap_or(96);
    ensure!(
        (2..=500).contains(&rows) && (8..=600).contains(&cols),
        "invalid terminal dimensions"
    );
    Ok(TerminalSize {
        rows: rows as u16,
        cols: cols as u16,
    })
}
impl Pool {
    fn all(&self) -> Vec<Arc<Terminal>> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
    pub async fn shutdown(&self) {
        let all = self.all();
        for t in &all {
            let _ = t.tx.try_send(Control(Action::Stop, oneshot::channel().0));
        }
        let end = Instant::now() + Duration::from_secs(4);
        while all.iter().any(|t| t.snapshot(None)["finished"] != true) && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
    pub async fn call(&self, c: &ResolvedConfig, method: &str, p: &Value) -> Result<Value> {
        if method != "terminal.stop" {
            host(c)?;
        }
        if method == "terminal.list" {
            return Ok(json!(
                self.all()
                    .iter()
                    .map(|t| t.snapshot(None))
                    .collect::<Vec<_>>()
            ));
        }
        if method == "terminal.start" {
            let shell = if cfg!(windows) {
                "powershell.exe"
            } else {
                "/bin/sh"
            };
            let program = p["program"].as_str().unwrap_or(shell).to_string();
            let args: Vec<String> = if let Some(args) = p.get("args") {
                serde_json::from_value(args.clone())?
            } else if cfg!(windows) && p["program"].is_null() {
                vec!["-NoLogo".into(), "-NoProfile".into()]
            } else {
                vec![]
            };
            let ttl = p["timeout_secs"].as_u64().unwrap_or(3600);
            ensure!(
                !program.trim().is_empty()
                    && program.len() <= 4096
                    && args.len() <= 256
                    && args.iter().map(|s| s.len()).sum::<usize>() <= 64 << 10
                    && (1..=86400).contains(&ttl),
                "invalid terminal options"
            );
            let spec = crate::executions::Spec {
                program: program.clone(),
                args,
                timeout_secs: ttl,
                input: None,
            };
            spec.check()?;
            let size = size(p)?;
            let root = root(c)?;
            let (tx, mut rx) = mpsc::channel::<Control>(16);
            let state = Arc::new(Mutex::new(Output::default()));
            let id = Uuid::new_v4().to_string();
            let t = Arc::new(Terminal {
                program: program.clone(),
                id: id.clone(),
                started: Instant::now(),
                state: state.clone(),
                tx,
            });
            {
                let mut sessions = self.0.lock().unwrap_or_else(|e| e.into_inner());
                ensure!(
                    sessions
                        .values()
                        .filter(|r| r.snapshot(None)["finished"] != true)
                        .count()
                        < 4,
                    "terminal_limit: four active sessions"
                );
                if sessions.len() >= 16
                    && let Some(old) = sessions
                        .values()
                        .filter(|r| r.snapshot(None)["finished"] == true)
                        .min_by_key(|r| r.started)
                        .map(|r| r.id.clone())
                {
                    sessions.remove(&old);
                }
                sessions.insert(id.clone(), t.clone());
            }
            let mut proc = match backend::spawn(c, &spec, size).await {
                Ok(proc) => proc,
                Err(e) => {
                    self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    return Err(e);
                }
            };
            tokio::spawn(async move {
                let mut output = Vec::new();
                let mut exit = None;
                let mut receiving = true;
                let mut error = None;
                let deadline = tokio::time::sleep(Duration::from_secs(ttl));
                tokio::pin!(deadline);
                let mut closing = false;
                while receiving || exit.is_none() {
                    tokio::select! {
                        bytes=proc.stdout_rx.recv(),if receiving=>match bytes{
                            Some(bytes)=>{
                                state.lock().unwrap_or_else(|e|e.into_inner()).add(&bytes);
                                if output.len()+bytes.len()>LIMIT{
                                    error=Some("output limit reached (16 MiB); terminal stopped, artifact incomplete".to_string());
                                    break;
                                }
                                output.extend_from_slice(&bytes);
                            },None=>receiving=false
                        },
                        code=&mut proc.exit_rx,if exit.is_none()=>match code{
                            Ok(code)=>exit=Some(code),Err(_)=>{error=Some("exit status unconfirmed".into());break}
                        },
                        ctrl=rx.recv(),if !closing=>{
                            let Some(Control(action,reply))=ctrl else{break};
                            let result=match action {
                                Action::Write(bytes)=>proc.session.writer_sender().try_send(bytes).context("stdin closed or busy"),
                                Action::Size(size)=>proc.session.resize(size),
                                Action::Stop=>{
                                    proc.session.terminate();
                                    closing=true;
                                    deadline.as_mut().reset(tokio::time::Instant::now()+Duration::from_secs(3));
                                    Ok(())
                                }
                            };
                            let _=reply.send(result);
                        },
                        _=&mut deadline=>{error=Some(if closing{"exit status unconfirmed"}else{"terminal timeout"}.into());break;}
                    }
                }
                proc.session.terminate();
                let artifact = if output.is_empty() {
                    None
                } else {
                    match crate::artifacts::publish(&root, &output, "terminal", None) {
                        Ok(a) => Some(a.sha256),
                        Err(e) => {
                            error = Some(format!("could not store output: {e}"));
                            None
                        }
                    }
                };
                let mut data = state.lock().unwrap_or_else(|e| e.into_inner());
                data.add(&[]);
                data.exit = exit;
                data.error = error;
                data.finished = true;
                data.artifact = artifact;
            });
            return Ok(t.snapshot(None));
        }
        let t = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(argument(p, "id")?)
            .cloned()
            .context("terminal unavailable; it belongs to a different or expired process")?;
        let action = match method {
            "terminal.events" => return Ok(t.snapshot(Some(p["after"].as_u64().unwrap_or(0)))),
            "terminal.stop" => Action::Stop,
            "terminal.resize" => Action::Size(size(p)?),
            "terminal.input" => {
                let input = argument(p, "text")?;
                ensure!(input.len() <= 64 << 10, "terminal input too large");
                Action::Write(input.as_bytes().to_vec())
            }
            _ => bail!("unknown terminal method"),
        };
        let (tx, rx) = oneshot::channel();
        t.tx.try_send(Control(action, tx))
            .map_err(|_| anyhow::anyhow!("terminal exited or busy"))?;
        tokio::time::timeout(Duration::from_secs(4), rx).await???;
        Ok(t.snapshot(None))
    }
}
