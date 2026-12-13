use anyhow::{Context, Result, bail, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use codex_protocol::dynamic_tools::{DynamicToolFunctionSpec, DynamicToolSpec};
use regex::RegexBuilder;
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub(crate) mod checked;
pub(crate) mod walk;
pub(crate) use checked::{decode, encode};

pub const TEXT_LIMIT: usize = 1024 * 1024;
const OUTPUT_LIMIT: usize = 32 * 1024;

pub fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub(crate) fn private_component(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    [".git", ".codex", ".claude"]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
}

pub(crate) fn valid_component(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !name.is_empty()
        && !name.ends_with([' ', '.'])
        && !name.chars().any(|ch| {
            ch.is_control() || matches!(ch, ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        && !matches!(
            stem.as_str(),
            "NUL" | "AUX" | "PRN" | "CON" | "CONIN$" | "CONOUT$"
        )
        && !port.is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

pub fn checked_path(root: &Path, relative: &Path, private_home: Option<&Path>) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for component in relative.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(name) => {
                ensure!(
                    !private_component(name) && valid_component(name),
                    "path_denied: invalid or private path"
                );
                path.push(name);
                ensure!(
                    !redirected(&fs::symlink_metadata(&path)?),
                    "path_denied: links and reparse points are excluded"
                );
            }
            _ => bail!("path_denied: use a workspace-relative path without parent traversal"),
        }
    }
    let actual = fs::canonicalize(&path)?;
    ensure!(
        actual.starts_with(root)
            && !private_home.is_some_and(|home| actual.starts_with(home))
            && actual
                .strip_prefix(root)?
                .iter()
                .all(|name| valid_component(name) && !private_component(name)),
        "path_denied: outside the permitted workspace"
    );
    Ok(actual)
}

pub fn bytes_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = checked::open(path, limit)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "invalid_file: file too large");
    Ok(bytes)
}

pub fn text_file(path: &Path, limit: usize) -> Result<String> {
    let bytes = bytes_file(path, limit)?;
    Ok(decode(&bytes)?.0)
}

pub fn tool(
    name: &str,
    description: &str,
    properties: Value,
    required: &[&str],
) -> DynamicToolSpec {
    DynamicToolSpec::Function(DynamicToolFunctionSpec {
        name: name.into(),
        description: description.into(),
        defer_loading: false,
        input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
    })
}

pub fn specs(config: &ResolvedConfig) -> Vec<DynamicToolSpec> {
    let mut tools = Vec::new();
    if config.config.tools.execution == ToolExecution::Disabled {
        return tools;
    }
    if config.config.features.read {
        tools.push(tool("read_file", "Read numbered UTF-8 or BOM-marked UTF-16 lines, original byte hash, clipping and next page. Path is relative to the workspace.", json!({"path":{"type":"string"},"start_line":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":200}}), &["path"]));
    }
    if config.config.features.search {
        let browse = json!({"path":{"type":"string"},"glob":{"type":"string"},"hidden":{"type":"boolean"},"offset":{"type":"integer","minimum":0,"maximum":65536},"limit":{"type":"integer","minimum":1,"maximum":200}});
        tools.push(tool("list_dir", "List sorted workspace files recursively with ignore rules and optional hidden files, pagination, path and glob such as **/*.rs.", browse.clone(), &[]));
        if config.config.features.read {
            let mut props = browse;
            props["pattern"] = json!({"type":"string"});
            props["ignore_case"] = json!({"type":"boolean"});
            props["multiline"] = json!({"type":"boolean"});
            props["literal"] = json!({"type":"boolean"});
            props["context"] = json!({"type":"integer","minimum":0,"maximum":8});
            tools.push(tool("search_files", "Find regex or literal matches in workspace files. Optional context is lines on both sides. Multiline matches may span lines. Returns paths and line/column spans.", props, &["pattern"]));
        }
    }
    tools
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key]
        .as_str()
        .with_context(|| format!("invalid_input: {key} must be a string"))
}

fn number(args: &Value, key: &str, default: usize, max: usize) -> Result<usize> {
    if let Some(v) = args.get(key) {
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=max).contains(n))
            .with_context(|| format!("invalid_input: {key} is outside the supported range"))
    } else {
        Ok(default)
    }
}

fn offset(args: &Value, key: &str, max: usize) -> Result<usize> {
    args.get(key).map_or(Ok(0), |v| {
        v.as_u64()
            .filter(|n| *n <= max as u64)
            .map(|n| n as usize)
            .with_context(|| format!("invalid_input: invalid {key}"))
    })
}
fn excerpt(line: &str, from: usize) -> String {
    let start = line[..from]
        .char_indices()
        .rev()
        .nth(139)
        .map_or(0, |(idx, _)| idx);
    line[start..].chars().take(512).collect()
}

fn matches_in(
    text: &str,
    re: &regex::Regex,
    multi: bool,
    budget: usize,
) -> Vec<(usize, usize, usize, String)> {
    if !multi {
        return text
            .lines()
            .enumerate()
            .filter_map(|(i, line)| {
                let m = re.find(line)?;
                Some((
                    i,
                    i,
                    line[..m.start()].chars().count(),
                    excerpt(line, m.start()),
                ))
            })
            .take(budget)
            .collect();
    }
    let mut cursor = 0;
    let mut line = 0;
    let mut last_start = None;
    re.find_iter(text)
        .filter_map(|m| {
            line += text[cursor..m.start()]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            cursor = m.start();
            if last_start == Some(line) {
                return None;
            }
            last_start = Some(line);
            let end = line
                + m.as_str()
                    .trim_end_matches('\n')
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count();
            let start = text[..m.start()].rfind('\n').map_or(0, |i| i + 1);
            Some((
                line,
                end,
                text[start..m.start()].chars().count(),
                excerpt(&text[start..m.end()], m.start() - start),
            ))
        })
        .take(budget)
        .collect()
}

pub fn execute(config: &ResolvedConfig, name: &str, args: &Value) -> Result<String> {
    execute_checked(config, name, args, &|| Ok(()))
}
pub(crate) fn execute_checked(
    config: &ResolvedConfig,
    name: &str,
    args: &Value,
    guard: &dyn Fn() -> Result<()>,
) -> Result<String> {
    guard()?;
    let cwd = &config.cwd;
    let home = &config.home;
    ensure!(
        config.config.tools.execution >= ToolExecution::ReadOnly,
        "policy_denied: workspace tools disabled"
    );
    let limit = number(args, "limit", 80, 200)?;
    let policy = &config.config.policy;
    ensure!(
        !policy.tool_denied(name),
        "policy_denied: tool disabled by trusted policy"
    );
    let resolve = |p: &str| {
        policy.check(Path::new(p))?;
        let actual = checked_path(cwd, Path::new(p), Some(home))?;
        policy.check(actual.strip_prefix(cwd)?)?;
        Ok::<_, anyhow::Error>(actual)
    };
    if name == "read_file" && config.config.features.read {
        let path = resolve(required(args, "path")?)?;
        let raw = bytes_file(&path, crate::local_state::LIMIT)?;
        let (text, encoding) = decode(&raw)?;
        let start = number(args, "start_line", 1, usize::MAX)?;
        let mut rows = Vec::new();
        let mut size = 0;
        let mut truncated = false;
        for (index, line) in text.lines().enumerate().skip(start - 1) {
            let excerpt: String = line.chars().take(2000).collect();
            let row = json!({"line":index+1,"text":excerpt,"clipped":excerpt.len()<line.len()});
            let row_size = serde_json::to_vec(&row)?.len() + 1;
            if rows.len() == limit || size + row_size > OUTPUT_LIMIT {
                truncated = true;
                break;
            }
            size += row_size;
            rows.push(row);
        }
        let complete = start == 1 && !truncated && rows.iter().all(|r| r["clipped"] == false);
        return Ok(json!({"lines":rows,"complete":complete,"truncated":truncated,"bytes":raw.len(),"encoding":encoding,
            "total_lines":text.lines().count(),"final_newline":text.ends_with('\n'),"line_ending":if text.contains("\r\n"){"CRLF"}else if text.contains('\n'){"LF"}else{"none"},"next_line":truncated.then_some(start.saturating_add(rows.len())),
            "sha256":crate::local_state::digest(&raw)}).to_string());
    }
    ensure!(
        config.config.features.search
            && (name == "list_dir" || (name == "search_files" && config.config.features.read)),
        "policy_denied: tool unavailable"
    );
    let multi = args["multiline"] == true;
    let radius = offset(args, "context", 8)?;
    let first = offset(args, "offset", 65536)?;
    let regex = if name == "search_files" {
        let pattern = required(args, "pattern")?;
        ensure!(
            !pattern.is_empty() && pattern.len() <= 2048,
            "invalid_input: expression must be 1 to 2048 bytes"
        );
        let pattern = if args["literal"] == true {
            regex::escape(pattern)
        } else {
            pattern.to_owned()
        };
        Some(
            RegexBuilder::new(&pattern)
                .multi_line(multi)
                .dot_matches_new_line(multi)
                .case_insensitive(args["ignore_case"] == true)
                .size_limit(1 << 20)
                .build()?,
        )
    } else {
        None
    };
    let root = resolve(
        args.get("path")
            .map(|_| required(args, "path"))
            .transpose()?
            .unwrap_or("."),
    )?;
    ensure!(root.is_dir(), "invalid_path: expected a directory");
    let glob = args
        .get("glob")
        .map(|_| -> Result<_> {
            let pattern = required(args, "glob")?;
            ensure!(pattern.len() <= 1024, "invalid_input: glob too long");
            Ok(globset::GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()?
                .compile_matcher())
        })
        .transpose()?;
    let mut walker = walk::Files::new(config, &root, args["hidden"] == true, guard)?;
    let mut rows = Vec::new();
    let mut bytes = 0;
    let mut scanned = 0;
    let mut skipped = 0usize;
    let mut count = 0usize;
    let mut more = false;
    let mut files_scanned = 0usize;
    let mut truncated = false;
    'files: while let Some(entry) = walker.next_file()? {
        let relative = entry
            .strip_prefix(cwd)?
            .to_string_lossy()
            .replace('\\', "/");
        if glob.as_ref().is_some_and(|g| !g.is_match(&relative)) {
            continue;
        }
        if let Some(re) = &regex {
            let Ok(text) = resolve(&relative).and_then(|path| text_file(&path, 4 * TEXT_LIMIT))
            else {
                skipped += 1;
                continue;
            };
            files_scanned += 1;
            scanned += text.len();
            if scanned > 32 * TEXT_LIMIT {
                truncated = true;
                break;
            }
            let matches = matches_in(&text, re, multi, first.saturating_sub(count) + limit + 1);
            let lines = if radius > 0 && !matches.is_empty() {
                text.lines().collect::<Vec<_>>()
            } else {
                vec![]
            };
            for (n, end, col, snippet) in matches {
                count += 1;
                if count <= first {
                    continue;
                }
                let mut item = json!({"path":relative,"line":n+1,"column":col+1,"end_line":end+1,"text":snippet});
                if radius > 0 {
                    let context = |start: usize, stop: usize| {
                        (start..stop.min(lines.len()))
                            .map(|i| {
                                json!({
                        "line":i+1,"text":lines[i].chars().take(200).collect::<String>()})
                            })
                            .collect::<Vec<_>>()
                    };
                    item["before"] = json!(context(n.saturating_sub(radius), n));
                    item["after"] = json!(context(end + 1, end + 1 + radius));
                }
                bytes += item.to_string().len();
                if rows.len() >= limit || bytes > OUTPUT_LIMIT {
                    truncated = true;
                    more = true;
                    break 'files;
                }
                rows.push(item);
            }
        } else {
            count += 1;
            if count <= first {
                continue;
            }
            bytes += relative.len();
            if rows.len() >= limit || bytes > OUTPUT_LIMIT {
                truncated = true;
                more = true;
                break;
            }
            rows.push(json!(relative));
        }
    }
    truncated |= walker.truncated;
    let next = first + rows.len();
    Ok(json!({"results":rows,"truncated":truncated,"offset":first,
        "scan_limit":walker.truncated,"next_offset":(more&&!rows.is_empty()&&next<=65536).then_some(next),
        "files_scanned":files_scanned,"skipped":skipped,"scanned_bytes":scanned})
    .to_string())
}
