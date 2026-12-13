//! Short-lived LSP client. Select only trusted commands from the user registry.
//! Each query pins the bytes it opened. Push diagnostics never cross documents.
use crate::{
    executions::{Spec, Tree},
    integrations,
    local_state::*,
    workspace,
};
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use url::Url;

const LIMIT_FILE: usize = 1 << 20;
const OPS: &[&str] = &[
    "definition",
    "references",
    "symbols",
    "diagnostics",
    "hover",
];
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    integration: String,
    extensions: Vec<String>,
    #[serde(default)]
    model: bool,
    #[serde(default)]
    options: Value,
    #[serde(default)]
    settings: Value,
}
fn registry(c: &ResolvedConfig) -> Result<BTreeMap<String, Server>> {
    let config = c.home.join("language-servers.json");
    if !config.try_exists()? {
        return Ok(Default::default());
    }
    let rows: BTreeMap<String, Server> = read(&config)?;
    ensure!(rows.len() <= 32, "too many language servers");
    for (name, r) in &rows {
        ensure!(
            valid_key(name)
                && valid_key(&r.integration)
                && !r.extensions.is_empty()
                && r.extensions.len() <= 64
                && r.extensions.iter().all(|s| valid_key(s))
                && (r.settings.is_object() || r.settings.is_null())
                && serde_json::to_vec(r)?.len() <= 65536,
            "invalid language server profile"
        );
    }
    Ok(rows)
}
pub fn list(c: &ResolvedConfig) -> Result<Value> {
    integrations::host(c)?;
    ensure!(
        !c.config.policy.tool_denied("language_query"),
        "policy_denied: language servers disabled"
    );
    Ok(Value::Array(
        registry(c)?
            .into_iter()
            .map(|(name, r)| {
                json!({"name":name,"extensions":r.extensions,
        "model":r.model,"available":integrations::program(c,&r.integration).is_ok()})
            })
            .collect(),
    ))
}
pub(crate) fn tool(
    c: &ResolvedConfig,
) -> Result<Option<codex_protocol::dynamic_tools::DynamicToolSpec>> {
    if integrations::host(c).is_err() || c.config.policy.tool_denied("language_query") {
        return Ok(None);
    }
    let rows = registry(c)?;
    let names = rows
        .iter()
        .filter(|(_, r)| r.model)
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(None);
    }
    let description = names
        .iter()
        .map(|k| format!("{} ({})", k, rows[*k].extensions.join(",")))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(Some(workspace::tool(
        "language_query",
        &format!(
            "Use an explicitly configured local language server. Servers: {description}. UTF-16 line and column start at 0. Pass the current read_file SHA256 if available. Only workspace locations are returned."
        ),
        json!({"server":{"type":"string","enum":names},"operation":{"type":"string","enum":OPS},"path":{"type":"string"},
             "line":{"type":"integer","minimum":0,"maximum":1000000},"column":{"type":"integer","minimum":0,"maximum":1000000},
             "sha256":{"type":"string","minLength":64,"maxLength":64}}),
        &["server", "operation", "path"],
    )))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub server: String,
    pub operation: String,
    pub path: PathBuf,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub column: u32,
    pub sha256: Option<String>,
}
struct Ready {
    command: Spec,
    config: Server,
    file: PathBuf,
    text: String,
    version: String,
    authority: String,
}
fn check_position(text: &str, line: u32, column: u32) -> Result<()> {
    let raw = text
        .split('\n')
        .nth(line as usize)
        .context("lsp_position: line outside document")?;
    let row = raw.strip_suffix('\r').unwrap_or(raw);
    let mut units = 0;
    for ch in row.chars() {
        if units >= column as usize {
            break;
        }
        units += ch.len_utf16();
    }
    ensure!(
        units == column as usize,
        "lsp_position: expected a UTF-16 boundary within this line"
    );
    Ok(())
}
fn ready(c: &ResolvedConfig, q: &Query, model: bool, legacy: bool) -> Result<Ready> {
    integrations::host(c)?;
    ensure!(
        !c.config.policy.tool_denied("language_query") && !c.config.policy.tool_denied("read_file"),
        "policy_denied: language server or reads disabled"
    );
    ensure!(
        OPS.contains(&q.operation.as_str()),
        "unsupported LSP operation"
    );
    let file = workspace::checked_path(&c.cwd, &q.path, Some(&c.home))?;
    c.config.policy.check(&q.path)?;
    c.config.policy.check(file.strip_prefix(&c.cwd)?)?;
    let config = match registry(c)?.remove(&q.server) {
        Some(r) => {
            let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
            ensure!(
                r.extensions.iter().any(|v| ext.eq_ignore_ascii_case(v)),
                "lsp_extension: file type not allowed for this server"
            );
            r
        }
        None if legacy && !model => Server {
            integration: q.server.clone(),
            model: false,
            extensions: vec![],
            options: Value::Null,
            settings: Value::Null,
        },
        None => bail!("integration_not_configured: no matching language server"),
    };
    ensure!(
        !model || config.model,
        "policy_denied: server not enabled for model access"
    );
    let p = integrations::program(c, &config.integration)?;
    let raw = workspace::bytes_file(&file, LIMIT_FILE)?;
    let version = digest(&raw);
    ensure!(
        q.sha256.as_ref().is_none_or(|v| v == &version),
        "lsp_stale: file changed, read it again"
    );
    let text = workspace::decode(&raw)?.0;
    if matches!(q.operation.as_str(), "definition" | "references" | "hover") {
        check_position(&text, q.line, q.column)?;
    }
    let command = Spec {
        program: p
            .command
            .to_str()
            .context("invalid program path")?
            .to_owned(),
        args: p.args,
        input: Some(String::new()),
        timeout_secs: 25,
    };
    let authority = digest(&serde_json::to_vec(&json!([
        command,
        config,
        version,
        q.server,
        q.operation,
        q.path,
        q.line,
        q.column
    ]))?);
    Ok(Ready {
        command,
        config,
        file,
        text,
        version,
        authority,
    })
}
pub(crate) fn approval(c: &ResolvedConfig, p: &Value) -> Result<Value> {
    let info = ready(c, &serde_json::from_value(p.clone())?, true, false)?;
    Ok(
        json!({"command":info.command.program,"args":info.command.args,"content_sha256":info.version,"scope":info.authority}),
    )
}
async fn frame(w: &mut tokio::process::ChildStdin, v: Value) -> Result<()> {
    let data = serde_json::to_vec(&v)?;
    w.write_all(format!("Content-Length: {}\r\n\r\n", data.len()).as_bytes())
        .await?;
    w.write_all(&data).await?;
    w.flush().await?;
    Ok(())
}
async fn packet(
    r: &mut BufReader<tokio::process::ChildStdout>,
    remaining: &mut usize,
) -> Result<Value> {
    let mut size = None;
    let mut ended = false;
    for _ in 0..16 {
        let mut line = String::new();
        let n = (&mut *r).take(2049).read_line(&mut line).await?;
        ensure!(n > 0, "lsp_disconnected: language server closed its output");
        ensure!(n <= 2048 && line.ends_with("\r\n"), "invalid LSP header");
        if line == "\r\n" {
            ended = true;
            break;
        }
        let (field, value) = line.trim().split_once(':').context("invalid LSP header")?;
        if field.eq_ignore_ascii_case("content-length") {
            ensure!(size.is_none(), "duplicate LSP content length");
            size = Some(value.trim().parse::<usize>()?);
        }
    }
    let n = size.context("missing LSP content length")?;
    ensure!(
        ended && n > 0 && n <= 4 << 20 && n <= *remaining,
        "invalid or oversized LSP response"
    );
    *remaining -= n;
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)
        .await
        .context("lsp_disconnected: partial packet")?;
    let object: Value = serde_json::from_slice(&bytes)?;
    ensure!(object["jsonrpc"] == "2.0", "invalid LSP envelope");
    Ok(object)
}
struct Connection<'a> {
    child: &'a mut crate::executions::Child,
    out: BufReader<tokio::process::ChildStdout>,
    remaining: usize,
    packets: usize,
    workspace: Value,
    uri: Url,
    settings: Value,
    diagnostics: Option<Value>,
}
impl Connection<'_> {
    async fn send(&mut self, msg: Value) -> Result<()> {
        frame(
            self.child
                .stdin
                .as_mut()
                .context("no language server input")?,
            msg,
        )
        .await
    }
    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
            .await
    }
    async fn request(&mut self, id: u32, method: &str, params: Value) -> Result<Value> {
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params,"id":id}))
            .await?;
        loop {
            if let Some(v) = self.next().await? {
                ensure!(v["id"] == id, "unexpected language server response ID");
                if let Some(e) = v.get("error") {
                    let detail = e["message"]
                        .as_str()
                        .unwrap_or("unknown error")
                        .chars()
                        .take(350)
                        .collect::<String>();
                    bail!(
                        "lsp_request_failed: {} {}",
                        e["code"],
                        crate::session_ops::redact(&detail)
                    );
                }
                return v.get("result").cloned().context("missing LSP result");
            }
        }
    }
    async fn next(&mut self) -> Result<Option<Value>> {
        self.packets += 1;
        ensure!(self.packets <= 1024, "too many LSP packets");
        let v = packet(&mut self.out, &mut self.remaining).await?;
        let Some(method) = v["method"].as_str() else {
            return Ok(Some(v));
        };
        let p = &v["params"];
        if let Some(id) = v.get("id") {
            let result = match method {
                "workspace/configuration" => {
                    let items = p["items"]
                        .as_array()
                        .context("bad workspace/configuration request")?;
                    ensure!(items.len() <= 64, "too many configuration requests");
                    Value::Array(
                        items
                            .iter()
                            .map(|q| {
                                let mut selected = &self.settings;
                                if let Some(section) = q["section"].as_str() {
                                    for name in section.split('.') {
                                        selected = &selected[name];
                                    }
                                }
                                selected.clone()
                            })
                            .collect(),
                    )
                }
                "workspace/workspaceFolders" => json!([self.workspace]),
                "window/workDoneProgress/create"
                | "client/registerCapability"
                | "client/unregisterCapability"
                | "workspace/diagnostic/refresh"
                | "workspace/semanticTokens/refresh"
                | "workspace/inlayHint/refresh" => Value::Null,
                "workspace/applyEdit" => {
                    json!({"applied":false,"failureReason":"Read-only LSP query"})
                }
                "window/showMessageRequest" => Value::Null,
                _ => {
                    self.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unsupported server request"}})).await?;
                    return Ok(None);
                }
            };
            self.send(json!({"jsonrpc":"2.0","id":id,"result":result}))
                .await?;
        } else if method == "textDocument/publishDiagnostics"
            && (p["version"].is_null() || p["version"] == 1)
            && p["uri"]
                .as_str()
                .and_then(|s| Url::parse(s).ok())
                .is_some_and(|u| u.to_file_path() == self.uri.to_file_path())
        {
            self.diagnostics = Some(
                p["diagnostics"]
                    .as_array()
                    .cloned()
                    .context("invalid diagnostics")?
                    .into(),
            );
        }
        Ok(None)
    }
    async fn query(
        &mut self,
        q: &Query,
        info: &Ready,
        root: &Url,
    ) -> Result<(&'static str, Value)> {
        let initial=self.request(1,"initialize",json!({"processId":null,"rootUri":root,"rootPath":root.to_file_path().ok(),
            "clientInfo":{"name":"CodeAgent","version":env!("CARGO_PKG_VERSION")},"trace":"off",
            "capabilities":{"general":{"positionEncodings":["utf-16"]},"window":{"workDoneProgress":true},
                "workspace":{"workspaceFolders":true,"configuration":true,"applyEdit":false},
                "textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true},"publishDiagnostics":{"versionSupport":true},
                   "definition":{"linkSupport":true},"references":{},"hover":{"contentFormat":["plaintext","markdown"]},"diagnostic":{"relatedDocumentSupport":false}}},
            "workspaceFolders":[self.workspace],"initializationOptions":info.config.options})).await?;
        let caps = &initial["capabilities"];
        ensure!(
            caps["positionEncoding"]
                .as_str()
                .is_none_or(|v| v.eq_ignore_ascii_case("utf-16")),
            "unsupported LSP position encoding"
        );
        self.notify("initialized", json!({})).await?;
        // With workspaceFolders advertised Pyright waits for the initial
        // configuration notification even when its settings are empty.
        let settings = if self.settings.is_null() {
            json!({})
        } else {
            self.settings.clone()
        };
        self.notify(
            "workspace/didChangeConfiguration",
            json!({"settings":settings}),
        )
        .await?;
        let language = match info
            .file
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("plaintext")
        {
            "py" | "pyi" => "python",
            "rs" => "rust",
            "ts" => "typescript",
            "tsx" => "typescriptreact",
            "js" | "mjs" | "cjs" => "javascript",
            "jsx" => "javascriptreact",
            "md" => "markdown",
            "yml" => "yaml",
            "htm" => "html",
            s => s,
        };
        self.notify("textDocument/didOpen",json!({"textDocument":{"uri":self.uri,"text":info.text,"languageId":language,"version":1}})).await?;
        let mut params = json!({"textDocument":{"uri":self.uri}});
        let method = match q.operation.as_str() {
            "symbols" => "documentSymbol",
            "definition" | "references" | "hover" => {
                params["position"] = json!({"line":q.line,"character":q.column});
                if q.operation == "references" {
                    params["context"] = json!({"includeDeclaration":true});
                }
                q.operation.as_str()
            }
            "diagnostics"
                if caps["diagnosticProvider"].is_object() || caps["diagnosticProvider"] == true =>
            {
                if let Some(id) = caps["diagnosticProvider"]["identifier"].as_str() {
                    params["identifier"] = json!(id);
                }
                let value = self.request(2, "textDocument/diagnostic", params).await?;
                ensure!(
                    value["kind"] == "full" && value["items"].is_array(),
                    "lsp_incomplete: expected a full diagnostic report"
                );
                return Ok(("pull", value["items"].clone()));
            }
            "diagnostics" => {
                // Do not mistake a quiet, disconnected or unsupported server for a clean file.
                while self.diagnostics.is_none() {
                    self.next().await?;
                }
                // Some servers send syntax, semantic, then suggestion diagnostics.
                // A cancelled partial header must not be reused, so this is the
                // last read in the session. Only the most recent complete array counts.
                while let Ok(r) =
                    tokio::time::timeout(Duration::from_millis(500), self.next()).await
                {
                    r?;
                }
                return Ok((
                    "push",
                    self.diagnostics
                        .take()
                        .context("lsp_incomplete: no diagnostic report")?,
                ));
            }
            _ => bail!("unsupported LSP query"),
        };
        let data = self
            .request(2, &format!("textDocument/{method}"), params)
            .await?;
        Ok(("response", data))
    }
}
fn absolute_uri(path: &Path) -> Result<Url> {
    Url::from_file_path(dunce::simplified(path))
        .map_err(|_| anyhow::anyhow!("invalid workspace file URI"))
}
fn local(c: &ResolvedConfig, uri: &str) -> Option<String> {
    let u = Url::parse(uri).ok()?;
    if u.scheme() != "file" || u.host().is_some() || u.fragment().is_some() || u.query().is_some() {
        return None;
    }
    let f = u.to_file_path().ok()?;
    let f = dunce::simplified(&f);
    let rel = f.strip_prefix(dunce::simplified(&c.cwd)).ok()?;
    if c.config.policy.denied(rel) {
        return None;
    }
    let path = workspace::checked_path(&c.cwd, rel, Some(&c.home)).ok()?;
    let relative = path.strip_prefix(&c.cwd).ok()?;
    if c.config.policy.denied(relative) {
        return None;
    }
    Some(relative.to_str()?.replace('\\', "/"))
}
fn entries(c: &ResolvedConfig, q: &Query, v: &Value) -> Result<(Value, usize)> {
    // Keep result objects useful for CLI callers, and produce only checked
    // workspace coordinates for clickable links and model context.
    fn add(c: &ResolvedConfig, base: &str, v: &Value, items: &mut Vec<Value>, omitted: &mut usize) {
        let location = v.get("location").unwrap_or(v);
        let path = if let Some(uri) = location.get("uri").or_else(|| location.get("targetUri")) {
            let Some(path) = uri.as_str().and_then(|s| local(c, s)) else {
                *omitted += 1;
                return;
            };
            path
        } else {
            base.to_owned()
        };
        let Some(range) = [
            "targetSelectionRange",
            "selectionRange",
            "range",
            "targetRange",
        ]
        .into_iter()
        .find_map(|k| location.get(k)) else {
            return;
        };
        if items.len() >= 256 {
            *omitted += 1;
            return;
        }
        let pos = &range["start"];
        if let (Some(line), Some(col)) = (pos["line"].as_u64(), pos["character"].as_u64()) {
            let raw = v["name"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .unwrap_or("");
            let detail = crate::session_ops::redact(&raw.chars().take(720).collect::<String>());
            items.push(
                json!({"path":path,"line":line,"column":col,"end":range["end"],"label":detail,
                "severity":v["severity"],"kind":v["kind"],"source":v["source"]}),
            );
        }
        if let Some(children) = v["children"].as_array() {
            for child in children {
                add(c, base, child, items, omitted);
            }
        }
    }
    let mut items = vec![];
    let mut omitted = 0;
    let path = q
        .path
        .to_str()
        .context("invalid file path")?
        .replace('\\', "/");
    if let Some(all) = v.as_array() {
        for row in all {
            add(c, &path, row, &mut items, &mut omitted)
        }
    } else if !v.is_null() {
        add(c, &path, v, &mut items, &mut omitted)
    }
    Ok((Value::Array(items), omitted))
}
pub async fn query(
    c: &ResolvedConfig,
    q: Query,
    model: bool,
    legacy: bool,
    expected: Option<&str>,
) -> Result<Value> {
    let info = ready(c, &q, model, legacy)?;
    ensure!(
        expected.is_none_or(|v| v == info.authority),
        "approval_expired: language server settings or document changed"
    );
    let uri = absolute_uri(&info.file)?;
    let root = Url::from_directory_path(dunce::simplified(&c.cwd))
        .map_err(|_| anyhow::anyhow!("invalid LSP root"))?;
    let (mut tree, mut child) = Tree::start(c, &c.cwd, &info.command)?;
    let out = BufReader::new(child.stdout.take().context("no language server output")?);
    let mut err = child
        .stderr
        .take()
        .context("no language server error pipe")?;
    let drain = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut err, &mut tokio::io::sink()).await;
    });
    let mut conn = Connection {
        child: &mut child,
        out,
        remaining: 12 << 20,
        packets: 0,
        workspace: json!({"name":"workspace","uri":root}),
        uri,
        settings: info.config.settings.clone(),
        diagnostics: None,
    };
    let answer = tokio::time::timeout(
        Duration::from_secs(info.command.timeout_secs),
        conn.query(&q, &info, &root),
    )
    .await;
    let packets = conn.packets;
    if matches!(answer, Ok(Ok(_))) {
        let _ = tokio::time::timeout(Duration::from_millis(400), async {
            conn.notify(
                "textDocument/didClose",
                json!({"textDocument":{"uri":conn.uri}}),
            )
            .await?;
            conn.request(3, "shutdown", Value::Null).await?;
            conn.notify("exit", Value::Null).await
        })
        .await;
    }
    drop(conn);
    child.stdin.take();
    let _ = tokio::time::timeout(Duration::from_millis(180), child.wait()).await;
    let _ = tree.stop();
    let _ = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
    drain.abort();
    let (kind, data) =
        answer.context("lsp_timeout: language server did not produce a complete answer")??;
    ensure!(
        ready(c, &q, model, legacy)?.authority == info.authority,
        "lsp_stale: source or registry changed during analysis"
    );
    let (items, omitted) = entries(c, &q, &data)?;
    let mut result = json!({"entries":items,"omitted_locations":omitted,"content_sha256":info.version,"path":q.path,
        "server":q.server,"operation":q.operation,"transport":kind,"position_encoding":"utf-16","version":1,"packets":packets});
    if q.operation == "hover" {
        let contents = &data["contents"];
        if !contents.is_null() {
            result["hover"] = Value::String(crate::session_ops::redact(
                &contents
                    .as_str()
                    .or_else(|| contents["value"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| contents.to_string())
                    .chars()
                    .take(8192)
                    .collect::<String>(),
            ));
        }
    }
    if legacy && !model {
        result["notifications"] = if kind == "push" {
            json!([{"uri":absolute_uri(&info.file)?,"diagnostics":data}])
        } else {
            json!([])
        };
        result["result"] = data;
    }
    Ok(result)
}
pub(crate) async fn model(
    c: &ResolvedConfig,
    value: &Value,
    scope: Option<&str>,
) -> Result<String> {
    let mut data = query(
        c,
        serde_json::from_value(value.clone())?,
        true,
        false,
        scope,
    )
    .await?;
    while data.to_string().len() > 32768 {
        let a = data["entries"].as_array_mut().context("missing result")?;
        ensure!(a.len() > 1, "language server result too large");
        let left = a.len() / 2;
        let omitted = a.len() - left;
        a.truncate(left);
        data["omitted_locations"] =
            json!(data["omitted_locations"].as_u64().unwrap_or_default() + omitted as u64);
    }
    Ok(data.to_string())
}
#[cfg(test)]
mod tests {
    #[test]
    fn utf16_is_not_a_byte_index() {
        for (i, ok) in [
            (0, true),
            (1, true),
            (2, false),
            (3, true),
            (4, true),
            (5, false),
        ] {
            assert_eq!(super::check_position("字🙂b\r\n", 0, i).is_ok(), ok)
        }
        assert!(super::check_position("text\n", 1, 0).is_ok());
        assert!(super::check_position("text", 1, 0).is_err());
    }
}
