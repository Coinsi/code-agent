//! Timeline browsing reads the authoritative history. Stream past tool payloads
//! without retaining images or tool output. Only a bounded page reaches the renderer.
use super::*;
use crate::workspace::checked;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};

const MAX_RAW: usize = 256 << 20;
const MAX_RECORD: u64 = 32 << 20;
const MAX_PAGE: usize = 8 << 20;

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(rename = "type", borrow)]
    tag: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    payload: &'a serde_json::value::RawValue,
}

#[derive(Deserialize)]
struct Event<'a> {
    #[serde(rename = "type", borrow)]
    tag: std::borrow::Cow<'a, str>,
}

fn scan(
    path: &std::path::Path,
    timeline: bool,
    mut visit: impl FnMut(&str, Option<(&'static str, String)>, Option<&str>) -> Result<bool>,
) -> Result<String> {
    let file = checked::open(path, MAX_RAW)?;
    let len = file.metadata()?.len();
    let mut reader = BufReader::with_capacity(64 << 10, file.take(len));
    let mut bytes = Vec::new();
    let mut hash = Sha256::new();
    let mut total = 0;
    let mut turn = None::<String>;
    loop {
        bytes.clear();
        let used = reader
            .by_ref()
            .take(MAX_RECORD + 1)
            .read_until(b'\n', &mut bytes)?;
        if used == 0 {
            break;
        }
        total += used as u64;
        ensure!(
            used as u64 <= MAX_RECORD,
            "history_record_too_large: cannot display this turn"
        );
        if timeline {
            hash.update(&bytes)
        }
        let row: Row = serde_json::from_slice(&bytes)
            .context("invalid_session: damaged history, review a local backup")?;
        if row.tag == "compacted" && timeline {
            if visit(
                "notice",
                Some(("notice", "已压缩对话上下文".to_owned())),
                turn.as_deref(),
            )? {
                break;
            }
        } else if row.tag == "event_msg" {
            let item: Event = serde_json::from_str(row.payload.get())?;
            let tag = item.tag.as_ref();
            if matches!(tag, "user_message" | "agent_message" | "item_completed") {
                let value: Value = serde_json::from_slice(&bytes)?;
                if let Some((role, text)) = message(&value)
                    && visit(tag, Some((role, redact(&text))), turn.as_deref())?
                {
                    break;
                }
            } else if timeline {
                match tag {
                    "task_started" | "turn_started" | "turn_aborted" => {
                        turn = if tag == "turn_aborted" {
                            None
                        } else {
                            let event: Value = serde_json::from_str(row.payload.get())?;
                            event["turn_id"]
                                .as_str()
                                .filter(|id| id.len() <= 128)
                                .map(str::to_owned)
                        };
                        visit("reset", None, turn.as_deref())?;
                    }
                    "task_complete" | "turn_complete" => {
                        let event: Value = serde_json::from_str(row.payload.get())?;
                        visit(
                            if event["error"].is_null() {
                                "complete"
                            } else {
                                "reset"
                            },
                            None,
                            turn.as_deref(),
                        )?;
                        turn = None;
                    }
                    _ => (),
                }
            }
        }
    }
    if timeline {
        ensure!(
            total == len,
            "history_changed: history was shortened while reading"
        );
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn has_text(
    path: &std::path::Path,
    q: &str,
    guard: &dyn Fn() -> Result<()>,
) -> Result<bool> {
    let mut found = false;
    scan(path, false, |_, msg, _| {
        guard()?;
        found = msg.is_some_and(|(_, text)| text.to_lowercase().contains(q));
        Ok(found)
    })?;
    Ok(found)
}

pub fn history(c: &ResolvedConfig, id: &str, p: &Value) -> Result<Value> {
    let timeline = p["timeline"] == true;
    let paged = !p["limit"].is_null();
    ensure!(
        paged || p["before"].is_null() && p["revision"].is_null(),
        "invalid_page: missing limit"
    );
    let limit = if paged {
        ensure!(timeline, "invalid_page: request timeline for paging");
        p["limit"]
            .as_u64()
            .filter(|n| (1..=200).contains(n))
            .context("invalid_page: limit is 1 to 200")? as usize
    } else {
        usize::MAX
    };
    let through = if p["through_turn"].is_null() {
        None
    } else {
        ensure!(
            timeline && paged && p["before"].is_null(),
            "invalid_page: use through_turn with a timeline limit only"
        );
        Some(usize::try_from(
            p["through_turn"]
                .as_u64()
                .filter(|n| *n > 0)
                .context("invalid_page: expected a completed turn number")?,
        )?)
    };
    let before = if p["before"].is_null() {
        None
    } else {
        ensure!(
            p["revision"].is_string(),
            "invalid_page: revision required for earlier messages"
        );
        Some(usize::try_from(
            p["before"]
                .as_u64()
                .context("invalid_page: invalid offset")?,
        )?)
    };
    let s = select(c, id)?;
    let mut rows: VecDeque<(Value, usize)> = VecDeque::new();
    let mut completed = 0usize;
    let mut current = false;
    let mut answer = None;
    let mut len = 0;
    let mut bytes = 0;
    let revision = scan(&s.path, timeline, |tag, entry, turn| {
        // Hash the complete source even when the caller is restoring a fork
        // from an older turn. Later messages must not displace the fork point.
        if through == Some(completed) {
            return Ok(false);
        }
        if tag == "reset" || tag == "complete" {
            if current && tag == "complete" {
                completed += 1;
                if let Some(idx) = answer {
                    let end = len.min(before.unwrap_or(usize::MAX));
                    let start = end - rows.len();
                    if idx < end && idx >= start {
                        let row: &mut (Value, usize) = &mut rows[idx - start];
                        row.0["fork_after"] = json!(completed);
                    }
                }
            }
            current = false;
            answer = None;
        }
        if let Some((role, text)) = entry {
            if role == "user" {
                current = true;
                answer = None;
            }
            if role == "assistant" {
                answer = Some(len);
            }
            if before.is_none_or(|end| len < end) {
                let size = text.len() + 96;
                bytes += size;
                let mut row = json!({"role":role,"text":text});
                if timeline && p["include_turns"] == true {
                    row["turn_id"] = json!(turn);
                }
                rows.push_back((row, size));
                if paged {
                    while rows.len() > limit || bytes > MAX_PAGE && rows.len() > 1 {
                        bytes -= rows.pop_front().context("invalid page bounds")?.1;
                    }
                } else {
                    ensure!(
                        bytes <= 32 << 20,
                        "transcript_too_large: use paged session history"
                    );
                }
            }
            len += 1;
        }
        Ok(false)
    })?;
    if !p["revision"].is_null() {
        ensure!(
            p["revision"].as_str() == Some(revision.as_str()),
            "history_changed: reopen the session before paging"
        );
    }
    ensure!(
        through.is_none_or(|bound| completed == bound),
        "invalid_page: turn outside history"
    );
    let end = before.unwrap_or(len);
    ensure!(end <= len, "invalid_page: position outside history");
    let cursor = end - rows.len();
    let messages = rows.into_iter().map(|v| v.0).collect::<Vec<Value>>();
    let mut out = json!({"schema_version":1,"kind":if timeline{"codeagent_session_timeline"}else{"codeagent_session_transcript"},"id":s.id,"messages":messages});
    if paged {
        let label = labels(c)?.remove(&s.id);
        out["title"] = json!(if let Some(label) = label.filter(|v| !v.title.is_empty()) {
            redact(&label.title)
        } else {
            title(&s.path).unwrap_or_default()
        });
        out["total"] = json!(len);
        out["before"] = json!(cursor);
        out["revision"] = json!(revision);
    }
    Ok(out)
}
