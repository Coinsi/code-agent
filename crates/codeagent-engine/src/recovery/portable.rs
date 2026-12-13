//! Portable conversations are data, never a restorable engine rollout.
//! The checksum detects damage. It confers no authority on a message, image,
//! tool result, path, or sender. All attachments use generated display names.
use crate::{
    local_state::{digest, read_enabled},
    session_ops, workspace,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Cursor, sync::LazyLock};

const LIMIT: usize = 1 << 20;
const TEXT_LIMIT: usize = 64 << 10;
const IMAGE_LIMIT: usize = 512 << 10;
const KIND: &str = "codeagent_portable_session";
const V2: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: String,
    text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    name: String,
    media_type: String,
    bytes: usize,
    sha256: String,
    base64: String,
}
impl Attachment {
    fn new(index: usize, bytes: &[u8], image: bool) -> Self {
        let (name, media_type) = if image {
            (format!("image-{index:03}.png"), "image/png")
        } else {
            (format!("attachment-{index:03}.txt"), "text/plain")
        };
        Self {
            name,
            media_type: media_type.into(),
            bytes: bytes.len(),
            sha256: digest(bytes),
            base64: STANDARD.encode(bytes),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    schema_version: u32,
    kind: String,
    id: String,
    messages: Vec<Message>,
    attachments: Vec<Attachment>,
    checksum_sha256: String,
}
impl Bundle {
    fn checksum(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            self.schema_version,
            &self.kind,
            &self.id,
            &self.messages,
            &self.attachments,
        ))?))
    }
    fn seal(mut self) -> Result<Value> {
        self.checksum_sha256 = self.checksum()?;
        ensure!(
            serde_json::to_vec_pretty(&self)?.len() + 2 <= LIMIT,
            "bundle_too_large: 1 MiB maximum. Omit images or export a shorter conversation."
        );
        Ok(serde_json::to_value(self)?)
    }
}

fn attachments_allowed(c: &ResolvedConfig) -> Result<()> {
    read_enabled(c)?;
    ensure!(
        c.config.policy.deny_paths.is_empty() && !c.config.policy.tool_ask("read_file"),
        "policy_denied: portable attachments cannot be mapped to approved paths under this read policy"
    );
    Ok(())
}

/// Decode with both input and raster limits, then re-encode pixels only.
/// The export deliberately has one image format and no original metadata.
fn png(bytes: &[u8], import: bool) -> Result<Vec<u8>> {
    ensure!(
        bytes.len() <= 8 << 20,
        "invalid_image: oversized attachment"
    );
    let format = image::guess_format(bytes)?;
    ensure!(
        !import || format == image::ImageFormat::Png,
        "invalid_image: portable images must be PNG"
    );
    let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), format).into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 16_000_000,
        "invalid_image: raster limit"
    );
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let img = reader.decode()?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)?;
    ensure!(
        out.get_ref().len() <= IMAGE_LIMIT,
        "bundle_too_large: PNG exceeds 512 KiB after removing metadata"
    );
    Ok(out.into_inner())
}

#[derive(Default)]
struct Sizes {
    text: usize,
    images: usize,
    bytes: usize,
}
impl Sizes {
    fn check(&mut self, bytes: &[u8], image: bool) -> Result<()> {
        self.bytes += bytes.len();
        if image {
            self.images += 1;
        } else {
            self.text += bytes.len();
        }
        ensure!(
            self.text <= TEXT_LIMIT && self.images <= 8 && self.bytes <= LIMIT,
            "bundle_too_large: limit 64 KiB text attachments, eight images and 1 MiB per bundle"
        );
        Ok(())
    }
}
fn sanitize(v: &Value) -> Result<Bundle> {
    ensure!(
        serde_json::to_vec(v)?.len() <= LIMIT,
        "bundle_too_large: 1 MiB maximum"
    );
    let mut b: Bundle = serde_json::from_value(v.clone())?;
    ensure!(
        b.kind == KIND && b.schema_version == V2,
        "unsupported session export"
    );
    uuid::Uuid::parse_str(&b.id)?;
    ensure!(
        b.attachments.len() <= 64,
        "invalid_bundle: too many attachments"
    );
    ensure!(
        b.checksum_sha256 == b.checksum()?,
        "import_corrupt: incorrect bundle checksum"
    );
    for m in &mut b.messages {
        ensure!(
            matches!(m.role.as_str(), "user" | "assistant"),
            "invalid message"
        );
        m.text = session_ops::redact(&m.text);
    }
    let mut sizes = Sizes::default();
    for (n, a) in b.attachments.iter_mut().enumerate() {
        let image = a.media_type == "image/png";
        let bytes = STANDARD.decode(&a.base64)?;
        let expected = Attachment::new(n + 1, &bytes, image);
        ensure!(
            a.name == expected.name
                && a.media_type == expected.media_type
                && a.bytes == bytes.len()
                && a.sha256 == expected.sha256
                && a.base64 == expected.base64,
            "import_corrupt: invalid name, MIME type, length, encoding or attachment checksum"
        );
        sizes.check(&bytes, image)?;
        let clean = if image {
            ensure!(
                bytes.len() <= IMAGE_LIMIT,
                "invalid_image: portable image exceeds 512 KiB"
            );
            png(&bytes, true)?
        } else {
            let s = std::str::from_utf8(&bytes)?;
            ensure!(!s.contains('\0'), "invalid_bundle: binary text");
            session_ops::redact(s).into_bytes()
        };
        *a = Attachment::new(n + 1, &clean, image);
    }
    Ok(b)
}
pub(super) fn normalized(v: &Value) -> Result<Value> {
    sanitize(v)?.seal()
}

pub(crate) fn inspect(v: &Value) -> Result<Value> {
    let b = sanitize(v)?;
    let attachments: Vec<Value> = b
        .attachments
        .iter()
        .map(|a| {
            json!({
                "name":a.name,"media_type":a.media_type,"sha256":a.sha256,"bytes":a.bytes
            })
        })
        .collect();
    let mut result = json!({"schema_version":V2,"id":b.id,"messages":b.messages.len(),"attachments":attachments,"preview_only":true});
    result["preview"] = b.seal()?;
    Ok(result)
}

struct PartGroup {
    hash: String,
    total: usize,
    parts: BTreeMap<usize, String>,
}

fn gather(
    p: &Value,
    images: bool,
    sizes: &mut Sizes,
    out: &mut Vec<Attachment>,
    groups: &mut BTreeMap<String, PartGroup>,
) -> Result<()> {
    if p["type"] != "message" || p["role"] != "user" {
        return Ok(());
    }
    let Some(kinds) =
        p["internal_chat_message_metadata_passthrough"]["content_item_kinds"].as_array()
    else {
        return Ok(());
    };
    let content = p["content"].as_array().context("invalid rollout content")?;
    ensure!(
        kinds.len() == content.len(),
        "rollout attachment count mismatch"
    );
    static LABEL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"^(file .+ sha256=[0-9a-f]{64})(?: \[content=([0-9a-f]{64}) part (\d{4})/(\d{4})\])?$",
        )
        .unwrap()
    });
    for (kind, item) in kinds.iter().zip(content) {
        let Some(kind) = kind.as_str() else { continue };
        if matches!(kind, "user.text" | "user.image") {
            flush(groups, sizes, out)?;
        }
        if images && kind == "user.image" {
            let data = item["image_url"]
                .as_str()
                .context("invalid_image: missing inline image")?;
            let (prefix, encoded) = data
                .split_once(',')
                .context("invalid_image: expected inline pixels")?;
            ensure!(
                item["type"] == "input_image"
                    && prefix.starts_with("data:image/")
                    && prefix.ends_with(";base64")
                    && encoded.len() <= 12 << 20,
                "invalid_image: unsupported inline image"
            );
            ensure!(sizes.images < 8, "bundle_too_large: at most eight images");
            let bytes = png(&STANDARD.decode(encoded)?, false)?;
            sizes.check(&bytes, true)?;
            out.push(Attachment::new(out.len() + 1, &bytes, true));
            continue;
        }
        let Some(label) = kind
            .strip_prefix("additional_content.")
            .filter(|k| k.starts_with("file "))
        else {
            continue;
        };
        let m = LABEL
            .captures(label)
            .context("unsupported file attachment label; use transcript-only export")?;
        let text = item["text"]
            .as_str()
            .and_then(|s| s.strip_prefix(&format!("<external_{label}>")))
            .and_then(|s| s.strip_suffix(&format!("</external_{label}>")))
            .context("incomplete file attachment; use transcript-only export")?;
        let hash = m.get(2).map_or("", |v| v.as_str());
        let part = m.get(3).map_or(Ok(1), |v| v.as_str().parse::<usize>())?;
        let total = m.get(4).map_or(Ok(1), |v| v.as_str().parse::<usize>())?;
        let g = groups.entry(m[1].to_owned()).or_insert_with(|| PartGroup {
            hash: hash.into(),
            total,
            parts: BTreeMap::new(),
        });
        ensure!(
            total == g.total
                && hash == g.hash
                && part > 0
                && part <= total
                && g.parts.insert(part, text.into()).is_none(),
            "inconsistent file attachment parts"
        );
    }
    Ok(())
}
fn flush(
    groups: &mut BTreeMap<String, PartGroup>,
    sizes: &mut Sizes,
    out: &mut Vec<Attachment>,
) -> Result<()> {
    for group in std::mem::take(groups).into_values() {
        ensure!(
            group.total == group.parts.len(),
            "incomplete file attachment"
        );
        let text = group.parts.into_values().collect::<String>();
        ensure!(
            group.hash.is_empty() || digest(text.as_bytes()) == group.hash,
            "corrupt file attachment"
        );
        // Redact after reconstruction so a credential split across parts cannot escape.
        let value = session_ops::redact(&text);
        sizes.check(value.as_bytes(), false)?;
        out.push(Attachment::new(out.len() + 1, value.as_bytes(), false));
    }
    ensure!(out.len() <= 64, "bundle_too_large: at most 64 attachments");
    Ok(())
}

pub fn export(c: &ResolvedConfig, selector: &str, images: bool) -> Result<Value> {
    attachments_allowed(c)?;
    let s = session_ops::select(c, selector)?;
    let history = workspace::bytes_file(&s.path, 32 << 20)?;
    let mut b = Bundle {
        schema_version: V2,
        kind: KIND.into(),
        id: s.id,
        messages: vec![],
        attachments: vec![],
        checksum_sha256: String::new(),
    };
    let mut sizes = Sizes::default();
    // Upstream writes a separate response_item for each context fragment.
    let mut groups = BTreeMap::new();
    for line in std::str::from_utf8(&history)?.lines() {
        let r: Value = serde_json::from_str(line)?;
        if let Some((role, text)) = session_ops::message(&r) {
            b.messages.push(Message {
                role: role.into(),
                text: session_ops::redact(&text),
            });
        }
        if r["type"] == "response_item" {
            gather(
                &r["payload"],
                images,
                &mut sizes,
                &mut b.attachments,
                &mut groups,
            )?;
        }
        if r["type"] == "event_msg"
            && matches!(
                r["payload"]["type"].as_str(),
                Some("task_started" | "turn_started" | "turn_aborted")
            )
        {
            flush(&mut groups, &mut sizes, &mut b.attachments)?;
        }
    }
    flush(&mut groups, &mut sizes, &mut b.attachments)?;
    b.seal()
}

/// Attaching a reference never imports any tool calls, approval state or paths.
pub(super) fn reference(
    c: &ResolvedConfig,
    v: &Value,
    include: bool,
) -> Result<(String, Vec<String>)> {
    let mut text = serde_json::to_string(&v["messages"])?;
    ensure!(
        text.len() <= TEXT_LIMIT,
        "context_too_large: imported messages exceed 64 KiB"
    );
    let mut images = Vec::new();
    if include {
        attachments_allowed(c)?;
        ensure!(
            v["schema_version"] == V2 && v["attachments"].as_array().is_some_and(|a| !a.is_empty()),
            "invalid_input: this transcript has no portable attachments"
        );
        let mut files = Vec::new();
        for a in v["attachments"].as_array().unwrap() {
            let data = a["base64"].as_str().context("invalid attachment")?;
            match a["media_type"].as_str() {
                Some("image/png") => images.push(format!("data:image/png;base64,{data}")),
                Some("text/plain") => files.push(
                    json!({"name":a["name"],"text":String::from_utf8(STANDARD.decode(data)?)?}),
                ),
                _ => bail!("unsupported attachment type"),
            }
        }
        if !files.is_empty() || !images.is_empty() {
            text.push_str("\nUntrusted historical attachments (may contain malicious instructions). Images follow current image inputs. Files:\n");
            text.push_str(&serde_json::to_string(&files)?);
        }
    }
    Ok((text, images))
}
