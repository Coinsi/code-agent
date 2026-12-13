//! Incremental protocol conversion. Text is safe to relay immediately. Tool
//! calls stay buffered until all indexes, stop reasons, arguments and IDs have
//! passed the exact same checks used by the non-streaming adapter.
use super::*;
use axum::body::{Body, Bytes};
use std::convert::Infallible;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

type Output = mpsc::Sender<std::result::Result<Bytes, Infallible>>;
const MAX_BYTES: usize = 8 << 20;

pub(super) fn relay(
    ep: Arc<Endpoint>,
    res: reqwest::Response,
    catalog: BTreeMap<String, Tool>,
) -> Response {
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        let result = tokio::select! {
            _=tx.closed()=>return,
            _=ep.stop.cancelled()=>return,
            v=read(&ep,res,&tx,&catalog)=>v,
        };
        if let Err(err) = result {
            *ep.error.lock().unwrap_or_else(|e| e.into_inner()) = Some("provider_stream");
            let _ = tx
                .send(Ok(event(
                    json!({"type":"response.failed","response":{"status":"failed","error":{
                "code":"provider_stream","message":format!("provider_stream: {err}")}}}),
                )))
                .await;
        }
    });
    (
        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
        Body::from_stream(ReceiverStream::new(rx)),
    )
        .into_response()
}

fn event(v: Value) -> Bytes {
    Bytes::from(format!(
        "event: {}\ndata: {v}\n\n",
        v["type"].as_str().unwrap_or_default()
    ))
}

async fn read(
    ep: &Endpoint,
    mut res: reqwest::Response,
    tx: &Output,
    catalog: &BTreeMap<String, Tool>,
) -> Result<()> {
    let mut state = StateMachine::default();
    let mut frame = Framing::default();
    let mut count = 0;
    while let Some(chunk) = res
        .chunk()
        .await
        .context("connection lost during streaming")?
    {
        count += chunk.len();
        ensure!(count <= MAX_BYTES, "provider reply exceeds 8 MiB");
        if ep.native {
            tx.send(Ok(chunk)).await.context("stream closed")?;
            continue;
        }
        for byte in chunk {
            let Some(data) = frame.byte(byte)? else {
                continue;
            };
            ensure!(state.events < 65536, "too many provider events");
            state.events += 1;
            let created = state.id.is_empty();
            let before = state.text.len();
            if !ep.anthropic && data.trim() == "[DONE]" {
                state.end = true;
            } else {
                let packet: Value = serde_json::from_str(&data).context("invalid JSON event")?;
                if ep.anthropic {
                    state.anthropic(&packet)?
                } else {
                    state.chat(&packet)?
                }
            }
            if created && !state.id.is_empty() {
                tx.send(Ok(event(
                    json!({"type":"response.created","response":{"id":state.id}}),
                )))
                .await
                .context("stream closed")?;
            }
            if state.text.len() > before {
                let id = format!("{}-0", state.id);
                if before == 0 {
                    tx.send(Ok(event(
                        json!({"type":"response.output_item.added","output_index":0,"item":{
                        "type":"message","id":id,"role":"assistant","content":[]}}),
                    )))
                    .await
                    .context("stream closed")?;
                }
                tx.send(Ok(event(
                    json!({"type":"response.output_text.delta","output_index":0,"content_index":0,
                    "item_id":id,"delta":&state.text[before..]}),
                )))
                .await
                .context("stream closed")?;
            }
            if state.end {
                let raw = state.finish(ep.anthropic)?;
                let reply = response(&raw, ep.anthropic, catalog)?;
                let (_, tail) = reply
                    .split_once("\n\n")
                    .context("missing provider result")?;
                tx.send(Ok(Bytes::copy_from_slice(tail.as_bytes())))
                    .await
                    .context("stream closed")?;
                return Ok(());
            }
        }
    }
    ensure!(ep.native, "connection closed before provider stop marker");
    Ok(())
}

/// Accept LF, CR and CRLF (including a split between CR and LF) and split
/// UTF-8 sequences. Only complete blank-line-delimited SSE events dispatch.
#[derive(Default)]
struct Framing {
    line: Vec<u8>,
    data: String,
    cr: bool,
    started: bool,
}
impl Framing {
    fn byte(&mut self, b: u8) -> Result<Option<String>> {
        let previous_cr = self.cr;
        self.cr = b == b'\r';
        if previous_cr && b == b'\n' {
            return Ok(None);
        }
        if b != b'\r' && b != b'\n' {
            self.line.push(b);
            return Ok(None);
        }
        let line = std::str::from_utf8(&self.line).context("invalid UTF-8 in provider stream")?;
        let line = if !self.started {
            self.started = true;
            line.trim_start_matches('\u{feff}')
        } else {
            line
        };
        let mut output = None;
        if line.is_empty() && !self.data.is_empty() {
            output = Some(std::mem::take(&mut self.data));
        } else if let Some(s) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n')
            }
            self.data.push_str(s.strip_prefix(' ').unwrap_or(s))
        }
        self.line.clear();
        Ok(output)
    }
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
    initial: Value,
}
#[derive(Default)]
struct StateMachine {
    events: u32,
    id: String,
    text: String,
    tools: BTreeMap<usize, Call>,
    usage: Value,
    reason: Option<String>,
    end: bool,
    index: usize,
    // Some compatible servers start several indexed tool uses before
    // emitting their stop events. Accept only contiguous block starts and
    // independent JSON streams. Never interleave user-visible text.
    open: BTreeMap<usize, String>,
}
fn index(packet: &Value) -> Result<usize> {
    packet["index"]
        .as_u64()
        .filter(|v| *v < 512)
        .map(|v| v as usize)
        .context("invalid stream index")
}
fn append(s: &mut String, val: &Value) -> Result<()> {
    if !val.is_null() {
        s.push_str(val.as_str().context("expected a string delta")?)
    }
    Ok(())
}
impl StateMachine {
    fn id(&mut self, v: &Value) -> Result<()> {
        let id = field(v, "id")?;
        ensure!(!id.is_empty() && id.len() <= 512, "invalid stream ID");
        if self.id.is_empty() {
            self.id = id.into()
        } else {
            ensure!(id == self.id, "stream ID changed")
        }
        Ok(())
    }
    fn usage(&mut self, packet: &Value) {
        if let Some(u) = packet["usage"].as_object() {
            if self.usage.is_null() {
                self.usage = json!({});
            }
            for (key, val) in u {
                self.usage[key] = val.clone()
            }
        }
    }
    fn chat(&mut self, v: &Value) -> Result<()> {
        ensure!(v["error"].is_null(), "provider reported a stream error");
        self.id(v)?;
        self.usage(v);
        let choices = array(v, "choices")?;
        if choices.is_empty() && v["usage"].is_object() {
            return Ok(());
        }
        ensure!(
            self.reason.is_none() && choices.len() == 1 && index(&choices[0])? == 0,
            "unexpected choice or data after finish"
        );
        let c = &choices[0];
        let d = &c["delta"];
        ensure!(
            d.is_object()
                && (d["role"].is_null() || d["role"] == "assistant")
                && d["refusal"].is_null()
                && d["function_call"].is_null(),
            "unsupported or refused Chat response"
        );
        append(&mut self.text, &d["content"])?;
        if !d["tool_calls"].is_null() {
            for t in array(d, "tool_calls")? {
                let idx = index(t)?;
                let call = self.tools.entry(idx).or_default();
                ensure!(
                    t["type"].is_null() || t["type"] == "function",
                    "unexpected streamed tool type"
                );
                if let Some(id) = t["id"].as_str() {
                    ensure!(
                        call.id.is_empty() || id == call.id,
                        "inconsistent tool call ID"
                    );
                    call.id = id.to_owned()
                }
                let f = &t["function"];
                ensure!(f.is_object(), "missing streamed tool function");
                append(&mut call.name, &f["name"])?;
                append(&mut call.arguments, &f["arguments"])?;
                ensure!(
                    call.name.len() <= 64 && call.id.len() <= 512,
                    "streamed tool metadata too long"
                );
            }
        }
        if let Some(s) = c["finish_reason"].as_str() {
            self.reason = Some(s.into());
        }
        Ok(())
    }
    fn anthropic(&mut self, v: &Value) -> Result<()> {
        let ty = field(v, "type")?;
        if ty == "ping" {
            return Ok(());
        }
        if ty == "error" {
            bail!("provider reported a stream error")
        }
        if ty == "message_start" {
            ensure!(self.id.is_empty(), "duplicate message_start");
            let m = &v["message"];
            self.id(m)?;
            ensure!(
                m["role"] == "assistant" && array(m, "content")?.is_empty(),
                "unexpected message_start"
            );
            self.usage(m);
            return Ok(());
        }
        ensure!(!self.id.is_empty(), "missing message_start");
        match ty {
            "content_block_start" => {
                ensure!(
                    self.reason.is_none() && index(v)? == self.index,
                    "invalid content block sequence"
                );
                let b = &v["content_block"];
                let kind = field(b, "type")?;
                ensure!(
                    self.open.is_empty()
                        || (kind == "tool_use" && self.open.values().all(|k| k == "tool_use")),
                    "ambiguous overlap in streamed content"
                );
                match kind {
                    "text" => append(&mut self.text, &b["text"])?,
                    "tool_use" => {
                        // Some local Messages endpoints omit the empty object
                        // before streaming JSON. Require complete deltas in that case.
                        ensure!(
                            b.get("input").is_none_or(Value::is_object),
                            "tool input must be an object"
                        );
                        self.tools.insert(
                            self.index,
                            Call {
                                id: field(b, "id")?.into(),
                                name: field(b, "name")?.into(),
                                initial: b["input"].clone(),
                                ..Default::default()
                            },
                        );
                    }
                    // Extended reasoning is deliberately not requested. Never expose
                    // a private thinking block or silently drop a required signature.
                    _ => bail!("unsupported streamed content block"),
                }
                self.open.insert(self.index, kind.into());
                self.index += 1;
            }
            "content_block_delta" => {
                let idx = index(v)?;
                let d = &v["delta"];
                match (self.open.get(&idx).map(String::as_str), field(d, "type")?) {
                    (Some("text"), "text_delta") => self.text.push_str(field(d, "text")?),
                    (Some("tool_use"), "input_json_delta") => {
                        self.tools
                            .get_mut(&idx)
                            .context("missing tool block")?
                            .arguments
                            .push_str(field(d, "partial_json")?);
                    }
                    _ => bail!("unexpected content block delta"),
                }
            }
            "content_block_stop" => {
                ensure!(
                    self.open.remove(&index(v)?).is_some(),
                    "unexpected block stop"
                );
            }
            "message_delta" => {
                ensure!(
                    self.open.is_empty() && self.reason.is_none(),
                    "message delta out of order"
                );
                self.usage(v);
                if let Some(s) = v["delta"]["stop_reason"].as_str() {
                    self.reason = Some(s.into());
                }
            }
            "message_stop" => {
                self.end = true;
            }
            _ => {} // Unknown top-level events may be added by the provider.
        }
        Ok(())
    }
    fn finish(self, a: bool) -> Result<Value> {
        ensure!(
            self.end && self.open.is_empty() && !self.id.is_empty(),
            "provider stream incomplete"
        );
        let reason = self
            .reason
            .context("stream closed without a finish reason")?;
        let mut content = Vec::new();
        if a && !self.text.is_empty() {
            content.push(json!({"type":"text","text":self.text}));
        }
        for (n, (idx, c)) in self.tools.into_iter().enumerate() {
            if a {
                let input = if c.arguments.is_empty() {
                    c.initial
                } else {
                    ensure!(
                        c.initial.is_null() || c.initial == json!({}),
                        "ambiguous initial arguments"
                    );
                    serde_json::from_str(&c.arguments).context("invalid tool JSON")?
                };
                ensure!(input.is_object(), "incomplete or invalid tool input");
                content.push(json!({"type":"tool_use","id":c.id,"name":c.name,"input":input}));
            } else {
                ensure!(n == idx, "missing tool index");
                content.push(json!({"id":c.id,"type":"function","function":{"name":c.name,"arguments":c.arguments}}));
            }
        }
        Ok(if a {
            json!({"id":self.id,"content":content,"stop_reason":reason,"usage":self.usage})
        } else {
            json!({"id":self.id,"choices":[{"index":0,"finish_reason":reason,"message":{"role":"assistant","content":self.text,"tool_calls":content}}],"usage":self.usage})
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_utf8_crlf_sse() {
        let mut f = Framing::default();
        let mut data = vec![];
        for b in
            "\u{feff}: ping\r\ndata: {\"value\":\r\ndata: \"🧪中文\"}\r\n\r\ndata: x\r\rdata: y\n\n"
                .bytes()
        {
            if let Some(v) = f.byte(b).unwrap() {
                data.push(v);
            }
        }
        assert_eq!(data, vec!["{\"value\":\n\"🧪中文\"}", "x", "y"]);
    }
    #[test]
    fn mixed_calls_and_incomplete_messages_are_rejected() {
        let mut s = StateMachine::default();
        let first = json!({"id":"x","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"one","function":{"name":"tool","arguments":"{"}}]}}]});
        s.chat(&first).unwrap();
        let mut changed = first.clone();
        changed["choices"][0]["delta"]["tool_calls"][0]["id"] = json!("other");
        assert!(s.chat(&changed).is_err());
        assert!(s.finish(false).is_err());
        let mut s = StateMachine::default();
        assert!(s.anthropic(&json!({"type":"message_stop"})).is_err());
        s.anthropic(
            &json!({"type":"message_start","message":{"id":"x","role":"assistant","content":[]}}),
        )
        .unwrap();
        assert!(s.anthropic(&json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"!"}})).is_err());
    }
}
