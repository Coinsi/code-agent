use crate::skill_match::{Policy, Selection};
use crate::workspace::{checked_path, redirected, text_file};
use anyhow::{Context, Result, ensure};
use codeagent_config::{ResolvedConfig, ToolExecution};
use codex_protocol::protocol::{AdditionalContextEntry, AdditionalContextKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
pub struct Source {
    pub path: PathBuf,
    pub text: String,
    pub sha256: String,
    pub priority: usize,
    pub scope: PathBuf,
}

/// Model-visible rule locations are relative to the working directory.
/// Keep canonical paths for local auditing and revalidation only.
impl Source {
    pub(crate) fn label(&self, c: &ResolvedConfig) -> (String, String) {
        let local = |p: &Path| {
            p.strip_prefix(&c.cwd).ok().map(|p| {
                if p.as_os_str().is_empty() {
                    ".".to_owned()
                } else {
                    p.to_string_lossy().replace('\\', "/")
                }
            })
        };
        let label = local(&self.path).unwrap_or_else(|| {
            format!(
                "repository ancestor / {}",
                self.path.file_name().unwrap_or_default().to_string_lossy()
            )
        });
        (label, local(&self.scope).unwrap_or_else(|| ".".to_owned()))
    }
}
fn readable(c: &ResolvedConfig) -> bool {
    c.config.features.read && c.config.tools.execution >= ToolExecution::ReadOnly
}

pub fn rules(c: &ResolvedConfig) -> Result<Vec<Source>> {
    rules_for(c, &[])
}

fn applies(header: &serde_yaml::Value, root: &Path, files: &[PathBuf]) -> Result<bool> {
    if header["alwaysApply"].as_bool() == Some(true) {
        return Ok(true);
    }
    let patterns = &header["globs"];
    let mut list = Vec::new();
    if let Some(globs) = patterns.as_str() {
        list.extend(globs.split(',').map(str::trim).filter(|s| !s.is_empty()));
    } else if let Some(globs) = patterns.as_sequence() {
        for glob in globs {
            list.push(glob.as_str().context("invalid Cursor glob")?);
        }
    }
    ensure!(list.len() <= 64, "too many globs in Cursor rule");
    for p in list {
        ensure!(p.len() <= 512, "Cursor glob too long");
        let glob = globset::GlobBuilder::new(p)
            .literal_separator(true)
            .case_insensitive(cfg!(windows))
            .build()?
            .compile_matcher();
        if files.iter().any(|file| {
            file.strip_prefix(root).is_ok_and(|relative| {
                glob.is_match(relative)
                    || !p.contains('/')
                        && relative.file_name().is_some_and(|name| glob.is_match(name))
            })
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn rules_for(c: &ResolvedConfig, paths: &[PathBuf]) -> Result<Vec<Source>> {
    scan_rules(c, paths, false)
}
pub(crate) fn initial_rules(c: &ResolvedConfig, paths: &[PathBuf]) -> Result<Vec<Source>> {
    scan_rules(c, paths, true)
}
fn scan_rules(c: &ResolvedConfig, paths: &[PathBuf], allow_new: bool) -> Result<Vec<Source>> {
    if !readable(c) {
        return Ok(Vec::new());
    }
    ensure!(
        paths.len() <= 64,
        "context_too_large: too many rule targets"
    );
    let root = c
        .cwd
        .ancestors()
        .find(|p| p.join(".git").exists())
        .unwrap_or(&c.cwd);
    let mut dirs = std::collections::BTreeSet::new();
    let mut files = Vec::new();
    for p in paths {
        let file = match checked_path(&c.cwd, p, Some(&c.home)) {
            Ok(file) => {
                ensure!(file.is_file(), "invalid reference: expected a file");
                file
            }
            Err(_) if allow_new => {
                crate::changes::target(c, p.to_str().context("invalid target path")?)?
            }
            Err(error) => return Err(error),
        };
        c.config.policy.check(file.strip_prefix(&c.cwd)?)?;
        for dir in file
            .ancestors()
            .skip(1)
            .take_while(|p| p.starts_with(&c.cwd))
        {
            dirs.insert(dir.to_owned());
        }
        files.push(file);
    }
    for dir in c.cwd.ancestors().take_while(|p| p.starts_with(root)) {
        dirs.insert(dir.to_owned());
    }
    ensure!(
        dirs.len() <= 512,
        "context_too_large: too many rule directories"
    );
    let mut dirs: Vec<_> = dirs.into_iter().collect();
    dirs.sort_by_key(|p| p.components().count());
    let mut sources = Vec::new();
    let mut total = 0;
    let mut load = |dir: &Path, relative: &Path, cursor_rule: bool| -> Result<()> {
        let path = checked_path(dir, relative, Some(&c.home))?;
        let policy_path = path
            .strip_prefix(&c.cwd)
            .or_else(|_| path.strip_prefix(root))
            .unwrap_or(relative);
        if c.config.policy.denied(policy_path) {
            return Ok(());
        }
        let raw = crate::workspace::bytes_file(&path, 32 << 10)?;
        let mut text = crate::workspace::decode(&raw)?.0;
        if cursor_rule {
            text = text.replace("\r\n", "\n");
            let Some((header, body)) = text
                .strip_prefix("---\n")
                .and_then(|s| s.split_once("\n---"))
            else {
                return Ok(());
            };
            if !applies(
                &serde_yaml::from_str::<serde_yaml::Value>(header)?,
                root,
                &files,
            )? {
                return Ok(());
            }
            text = body.trim_start().to_owned();
        }
        total += text.len();
        ensure!(
            total <= 64 << 10,
            "context_too_large: repository instructions exceed 64 KiB"
        );
        let scope = if cursor_rule || relative.starts_with(".github") {
            root
        } else {
            dir
        };
        sources.push(Source {
            path,
            sha256: crate::local_state::digest(&raw),
            priority: sources.len(),
            scope: scope.to_owned(),
            text,
        });
        Ok(())
    };
    if c.config.features.copilot_rules
        && root.join(".github/copilot-instructions.md").try_exists()?
    {
        load(root, Path::new(".github/copilot-instructions.md"), false)?;
    }
    if c.config.features.cursor_rules && root.join(".cursor/rules").try_exists()? {
        let dir = checked_path(root, Path::new(".cursor/rules"), Some(&c.home))?;
        let mut names = Vec::new();
        for (index, entry) in fs::read_dir(&dir)?.enumerate() {
            ensure!(index < 256, "context_too_large: too many Cursor rules");
            let entry = entry?;
            if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|e| e == "mdc")
            {
                names.push(entry.file_name());
            }
        }
        names.sort();
        for name in names {
            load(&dir, Path::new(&name), true)?;
        }
    }
    for dir in dirs {
        for name in ["AGENTS.override.md", "AGENTS.md", "CLAUDE.md"] {
            if name == "CLAUDE.md" && !c.config.features.claude_rules {
                continue;
            }
            if !dir.join(name).try_exists()? {
                continue;
            }
            load(&dir, Path::new(name), false)?;
            break;
        }
    }
    Ok(sources)
}

pub(crate) fn same_rules(c: &ResolvedConfig, files: &[PathBuf], before: &[Source]) -> Result<()> {
    let after = scan_rules(c, files, true)
        .context("approval_expired: cannot recheck active instructions")?;
    ensure!(
        before
            .iter()
            .map(|r| (&r.path, &r.sha256))
            .eq(after.iter().map(|r| (&r.path, &r.sha256))),
        "approval_expired: project instructions changed; restart to load them"
    );
    Ok(())
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Skill {
    pub kind: String,
    pub activation: Policy,
    pub name: String,
    pub description: String,
    #[serde(skip_deserializing)]
    pub path: PathBuf,
    #[serde(skip_deserializing)]
    pub sha256: String,
}

fn parse_skill(path: PathBuf, name: &str, kind: &str) -> Result<Skill> {
    let raw = crate::workspace::bytes_file(&path, 64 << 10)?;
    let source = crate::workspace::decode(&raw)?.0.replace("\r\n", "\n");
    let header = if let Some(data) = source.strip_prefix("---\n") {
        let n = data
            .find("\n---\n")
            .or_else(|| data.strip_suffix("\n---").map(str::len))
            .with_context(|| format!("invalid_skill: incomplete header at {}", path.display()))?;
        Some(
            serde_yaml::from_str::<serde_yaml::Value>(&data[..n]).with_context(|| {
                format!(
                    "invalid_skill: malformed front matter at {}",
                    path.display()
                )
            })?,
        )
    } else {
        None
    };
    let body = header
        .as_ref()
        .map(|v| v["description"].as_str().unwrap_or_default())
        .unwrap_or_default();
    let slug = header.as_ref().and_then(|v| v["name"].as_str());
    if kind == "skill" {
        ensure!(
            slug == Some(name) && !body.trim().is_empty(),
            "invalid_skill: missing or mismatched name or description at {}",
            path.display()
        )
    } else {
        ensure!(
            slug.is_none_or(|k| k == name) && !source.trim().is_empty(),
            "invalid {kind} at {}",
            path.display()
        );
    }
    ensure!(
        crate::local_state::valid_key(name) && name.len() <= 64 && body.len() <= 2048,
        "invalid_skill: name or description at {}",
        path.display()
    );
    let activation = Policy::parse(header.as_ref(), &path, kind)?;
    Ok(Skill {
        activation,
        kind: kind.to_owned(),
        name: name.to_owned(),
        description: if body.is_empty() {
            format!("Local {kind} {name}")
        } else {
            body.into()
        },
        path,
        sha256: crate::local_state::digest(&raw),
    })
}
fn collect(
    c: Option<&ResolvedConfig>,
    base: &Path,
    relative: &str,
    ns: Option<&str>,
    kind: &str,
    all: &mut BTreeMap<String, Skill>,
) -> Result<()> {
    if !base.join(relative).try_exists()? {
        return Ok(());
    }
    let root = checked_path(base, Path::new(relative), None)?;
    for (index, entry) in fs::read_dir(&root)?.enumerate() {
        ensure!(index < 512, "skill_limit: at most 512 entries per source");
        let entry = entry?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)?;
        if redirected(&meta) {
            continue;
        }
        let (path, key) = if kind == "skill" {
            if !meta.is_dir() || !p.join("SKILL.md").try_exists()? {
                continue;
            }
            (
                checked_path(
                    &root,
                    &PathBuf::from(entry.file_name()).join("SKILL.md"),
                    None,
                )?,
                entry.file_name().to_string_lossy().into_owned(),
            )
        } else {
            if !meta.is_file() || p.extension().is_none_or(|ext| ext != "md") {
                continue;
            }
            (
                checked_path(&root, Path::new(&entry.file_name()), None)?,
                p.file_stem()
                    .context("missing entry name")?
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        if c.is_some_and(|c| {
            path.strip_prefix(&c.cwd)
                .is_ok_and(|p| c.config.policy.denied(p))
        }) {
            continue;
        }
        if kind == "skill"
            && let Some(c) = c
            && let Some(folder) = path.parent()
            && let Ok(p) = folder.join("agents/openai.yaml").strip_prefix(&c.cwd)
            && c.config.policy.denied(p)
        {
            continue;
        }
        let mut s = parse_skill(path, &key, kind)?;
        if let Some(prefix) = ns {
            s.name = format!("{prefix}:{}", s.name);
            ensure!(
                !all.contains_key(&s.name),
                "duplicate component: {}",
                s.name
            );
        }
        all.insert(s.name.clone(), s);
    }
    Ok(())
}
pub(crate) fn validate_pack(p: &crate::extensions::Plugin) -> Result<()> {
    let mut entries = BTreeMap::new();
    for (part, kind) in [
        ("skills", "skill"),
        ("commands", "command"),
        ("agents", "agent"),
    ] {
        collect(None, &p.root, part, Some(&p.name), kind, &mut entries)?;
    }
    Ok(())
}
pub fn roles(c: &ResolvedConfig) -> Result<BTreeMap<String, Skill>> {
    let mut all = BTreeMap::new();
    if !c.config.features.subagents || !readable(c) {
        return Ok(all);
    }
    for (name, p) in crate::extensions::plugins(c)? {
        collect(Some(c), &p.root, "agents", Some(&name), "agent", &mut all)?;
    }
    Ok(all)
}
pub fn skills(c: &ResolvedConfig) -> Result<BTreeMap<String, Skill>> {
    let mut all = BTreeMap::new();
    if !c.config.features.skills || !readable(c) {
        return Ok(all);
    }
    collect(Some(c), &c.home, "skills", None, "skill", &mut all)?;
    collect(
        Some(c),
        &c.home,
        "commands",
        Some("user"),
        "command",
        &mut all,
    )?;
    for (name, p) in crate::extensions::plugins(c)? {
        collect(Some(c), &p.root, "skills", Some(&name), "skill", &mut all)?;
        collect(
            Some(c),
            &p.root,
            "commands",
            Some(&name),
            "command",
            &mut all,
        )?;
    }
    collect(Some(c), &c.cwd, ".agents/skills", None, "skill", &mut all)?;
    collect(
        Some(c),
        &c.cwd,
        ".codeagent/skills",
        None,
        "skill",
        &mut all,
    )?;
    collect(
        Some(c),
        &c.cwd,
        ".codeagent/commands",
        Some("project"),
        "command",
        &mut all,
    )?;
    Ok(all)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub path: PathBuf,
    pub sha256: String,
    #[serde(default)]
    pub start: Option<usize>,
    #[serde(default)]
    pub end: Option<usize>,
    /// Optional zero-based UTF-16 columns. End is exclusive, as in the VS Code API.
    #[serde(default)]
    pub start_character: Option<usize>,
    #[serde(default)]
    pub end_character: Option<usize>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub line: usize,
    pub character: usize,
    pub severity: String,
    pub message: String,
}
fn byte_column(line: &str, column: usize) -> Result<usize> {
    let mut n = 0;
    for (idx, ch) in line.char_indices() {
        if n == column {
            return Ok(idx);
        }
        n += ch.len_utf16();
        ensure!(n <= column, "invalid selection: splits a surrogate pair");
    }
    ensure!(n == column, "invalid selection: column out of range");
    Ok(line.len())
}
fn extract(text: &str, r: &Reference) -> Result<(String, String)> {
    let columns = match (r.start_character, r.end_character) {
        (Some(a), Some(b)) => Some((a, b)),
        (None, None) => None,
        _ => anyhow::bail!("invalid selection: supply both columns"),
    };
    let count = if columns.is_some() {
        text.split('\n').count()
    } else {
        text.lines().count().max(1)
    };
    let start = r.start.unwrap_or(1);
    let end = r.end.unwrap_or(count);
    ensure!(
        start > 0 && start <= end && end <= count,
        "invalid selection"
    );
    let desc = format!("lines {start}-{end}");
    if let Some((a, b)) = columns {
        ensure!(
            r.start.is_some() && r.end.is_some(),
            "invalid selection: line numbers required"
        );
        let mut result = String::new();
        for (idx, line) in text
            .split('\n')
            .enumerate()
            .skip(start - 1)
            .take(end - start + 1)
        {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let from = if idx + 1 == start {
                byte_column(line, a)?
            } else {
                result.push('\n');
                0
            };
            let to = if idx + 1 == end {
                byte_column(line, b)?
            } else {
                line.len()
            };
            ensure!(from <= to, "invalid selection: reversed columns");
            result.push_str(&line[from..to]);
            ensure!(
                result.len() <= 64 << 10,
                "context_too_large: reduce the selected range"
            );
        }
        return Ok((format!("{desc} UTF-16 columns {a}..{b}"), result));
    }
    if r.start.is_none() && r.end.is_none() {
        return Ok((desc, text.to_owned()));
    }
    Ok((
        desc,
        text.lines()
            .skip(start - 1)
            .take(end - start + 1)
            .collect::<Vec<_>>()
            .join("\n"),
    ))
}
fn diagnostics(text: &str, r: &Reference) -> Result<String> {
    ensure!(r.diagnostics.len() <= 64, "too many diagnostics");
    let mut lines = text.split('\n').enumerate().peekable();
    let mut sorted: Vec<_> = r.diagnostics.iter().collect();
    sorted.sort_by_key(|v| v.line);
    for item in sorted {
        ensure!(
            item.line > 0
                && matches!(
                    item.severity.as_str(),
                    "error" | "warning" | "information" | "hint"
                )
                && item.message.len() <= 4096,
            "invalid diagnostic"
        );
        while lines.peek().is_some_and(|(idx, _)| idx + 1 < item.line) {
            lines.next();
        }
        let (_, line) = lines.peek().context("diagnostic line out of range")?;
        byte_column(line.strip_suffix('\r').unwrap_or(line), item.character)?;
    }
    Ok(serde_json::to_string(&r.diagnostics)?)
}
pub fn with_references(
    c: &ResolvedConfig,
    files: &[PathBuf],
    selected: &[String],
    references: &[Reference],
) -> Result<BTreeMap<String, AdditionalContextEntry>> {
    let catalog = skills(c)?;
    let plan = Selection::new(&catalog, "", selected, false)?;
    attach(c, files, &plan, references, &catalog, true)
}
pub(crate) fn attach(
    c: &ResolvedConfig,
    files: &[PathBuf],
    plan: &Selection,
    references: &[Reference],
    catalog: &BTreeMap<String, Skill>,
    allow_catalog: bool,
) -> Result<BTreeMap<String, AdditionalContextEntry>> {
    let mut all = attachments(c, files, plan, catalog, allow_catalog)?;
    let mut total: usize = all.values().map(|entry| entry.value.len()).sum();
    for r in references {
        ensure!(readable(c), "policy_denied: cannot attach files");
        let path = checked_path(&c.cwd, &r.path, Some(&c.home))?;
        c.config.policy.check(path.strip_prefix(&c.cwd)?)?;
        let bytes = crate::workspace::bytes_file(&path, crate::local_state::LIMIT)?;
        let hash = crate::local_state::digest(&bytes);
        let text = crate::workspace::decode(&bytes)?.0;
        ensure!(
            r.sha256 == hash,
            "stale_reference: {} changed since selection",
            r.path.display()
        );
        let (range, value) = extract(&text, r)?;
        if !r.diagnostics.is_empty() {
            let summary = diagnostics(&text, r)?;
            total += summary.len();
            all.insert(format!("Untrusted editor diagnostics (1-based lines, 0-based UTF-16 columns) {} sha256={hash}",r.path.display()),AdditionalContextEntry{kind:AdditionalContextKind::Untrusted,value:summary});
        }
        total += value.len();
        ensure!(
            value.len() <= 64 << 10 && total <= 256 << 10,
            "context_too_large: reduce the selected range"
        );
        all.insert(
            format!("file {} {range} sha256={hash}", r.path.display()),
            AdditionalContextEntry {
                kind: AdditionalContextKind::Untrusted,
                value,
            },
        );
    }
    Ok(all)
}
pub fn resource(c: &ResolvedConfig, skill: &Skill, relative: &Path) -> Result<String> {
    ensure!(
        skill.kind == "skill",
        "policy_denied: commands have no resource directory"
    );
    let base = skill.path.parent().context("invalid skill directory")?;
    let path = checked_path(base, relative, None)?;
    if let Ok(p) = path.strip_prefix(&c.cwd) {
        c.config.policy.check(p)?;
    }
    ensure!(path != base && path.is_file(), "expected a skill resource");
    text_file(&path, 64 << 10)
}
pub fn read_skill(skill: &Skill) -> Result<String> {
    let bytes = crate::workspace::bytes_file(&skill.path, 64 << 10)?;
    ensure!(
        crate::local_state::digest(&bytes) == skill.sha256,
        "skill_changed: refresh the skill catalog"
    );
    Ok(crate::workspace::decode(&bytes)?.0)
}
pub fn text_context(
    c: &ResolvedConfig,
    files: &[PathBuf],
    selected: &[String],
) -> Result<BTreeMap<String, AdditionalContextEntry>> {
    with_references(c, files, selected, &[])
}
fn attachments(
    c: &ResolvedConfig,
    files: &[PathBuf],
    plan: &Selection,
    catalog: &BTreeMap<String, Skill>,
    allow_catalog: bool,
) -> Result<BTreeMap<String, AdditionalContextEntry>> {
    let selected = &plan.names;
    let mut entries = BTreeMap::new();
    let mut total = 0;
    let mut add = |name: String, value: String| -> Result<()> {
        total += value.len();
        ensure!(
            total <= 256 << 10,
            "context_too_large: turn attachments exceed 256 KiB"
        );
        entries.insert(
            name,
            AdditionalContextEntry {
                kind: AdditionalContextKind::Untrusted,
                value,
            },
        );
        Ok(())
    };
    if !files.is_empty() || !selected.is_empty() {
        ensure!(
            readable(c),
            "policy_denied: reading context requires read permission"
        );
    }
    for file in files {
        let path = checked_path(&c.cwd, file, Some(&c.home))?;
        c.config.policy.check(path.strip_prefix(&c.cwd)?)?;
        let bytes = crate::workspace::bytes_file(&path, 64 << 10)?;
        let text = crate::workspace::decode(&bytes)?.0;
        add(
            format!(
                "file {} sha256={}",
                file.display(),
                crate::local_state::digest(&bytes)
            ),
            text,
        )?;
    }
    if allow_catalog && !c.config.policy.tool_denied("read_skill") {
        let mut candidates = catalog
            .values()
            .filter(|s| s.activation.allow_implicit && !selected.contains(&s.name))
            .collect::<Vec<_>>();
        candidates.sort_by_key(|s| {
            plan.matches
                .iter()
                .position(|m| m.name == s.name)
                .unwrap_or(usize::MAX)
        });
        let mut metadata = String::new();
        for skill in candidates {
            let entry = format!("{}: {}\n", skill.name, skill.description);
            if metadata.len() + entry.len() > 32768 {
                break;
            }
            metadata.push_str(&entry);
        }
        if !metadata.is_empty() {
            add(
                "available skills; use read_skill to load a named workflow".into(),
                metadata,
            )?;
        }
    }
    ensure!(
        selected.is_empty() || !c.config.policy.tool_denied("read_skill"),
        "policy_denied: disabled skill access"
    );
    ensure!(
        selected.is_empty() || allow_catalog,
        "policy_denied: skill attachment unavailable under this tool restriction"
    );
    ensure!(
        selected.is_empty() || !c.config.policy.tool_ask("read_skill"),
        "approval_required: ask the model to use read_skill for this turn"
    );
    for name in selected {
        let skill = catalog
            .get(name)
            .with_context(|| format!("skill_not_found: {name}"))?;
        add(
            format!("selected skill {name}"),
            crate::skill_match::render(skill, &plan.args)?,
        )?;
    }
    Ok(entries)
}

/// The pinned core applies a 1,000 approximate token (4,000 byte) middle
/// truncation to each additional context value. Keep the original trust
/// class and split large attachments deterministically before that boundary.
/// The full digest in multipart keys invalidates all parts when a file changes.
pub(crate) fn fragments(
    entries: BTreeMap<String, AdditionalContextEntry>,
) -> Result<BTreeMap<String, AdditionalContextEntry>> {
    const PART: usize = 3800;
    let mut result = BTreeMap::new();
    let mut bytes = 0usize;
    for (name, entry) in entries {
        bytes = bytes.saturating_add(entry.value.len());
        ensure!(
            bytes <= 256 << 10,
            "context_too_large: combined turn attachments exceed 256 KiB"
        );
        let mut key = name.replace(['<', '>', '\n', '\r'], "_");
        if key != name || key.len() > 512 {
            key = format!(
                "{} [{}]",
                key.chars().take(256).collect::<String>(),
                crate::local_state::digest(name.as_bytes())
            );
        }
        if entry.value.len() <= PART {
            ensure!(
                result.insert(key, entry).is_none(),
                "invalid_input: duplicate attachment key"
            );
            continue;
        }
        let digest = crate::local_state::digest(entry.value.as_bytes());
        let mut remaining = entry.value.as_str();
        let mut pieces = Vec::new();
        while remaining.len() > PART {
            let ceiling = remaining.floor_char_boundary(PART);
            let end = remaining[..ceiling]
                .rfind('\n')
                .filter(|at| *at > PART * 3 / 4)
                .map_or(ceiling, |at| at + 1);
            pieces.push(&remaining[..end]);
            remaining = &remaining[end..];
        }
        pieces.push(remaining);
        let total = pieces.len();
        for (n, piece) in pieces.iter().enumerate() {
            let label = format!("{key} [content={digest} part {:04}/{total:04}]", n + 1);
            ensure!(
                result
                    .insert(
                        label,
                        AdditionalContextEntry {
                            kind: entry.kind,
                            value: (*piece).into()
                        }
                    )
                    .is_none(),
                "invalid_input: duplicate attachment key"
            );
        }
    }
    ensure!(
        result.len() <= 384,
        "context_too_large: too many turn fragments"
    );
    Ok(result)
}

/// Per-turn receipt of scoped repository instructions. A declaration affects
/// only targets below its directory, and never grants tools or permissions.
/// Parallel calls in one model response cannot acknowledge each other.
pub(crate) struct RuleReceipt {
    delivered: BTreeMap<PathBuf, (String, usize)>,
    initial: BTreeMap<PathBuf, (String, usize)>,
    generation: usize,
}
impl RuleReceipt {
    pub(crate) fn new(initial: &[Source]) -> Self {
        let delivered: BTreeMap<_, _> = initial
            .iter()
            .map(|r| (r.path.clone(), (r.sha256.clone(), 0)))
            .collect();
        Self {
            initial: delivered.clone(),
            delivered,
            generation: 1,
        }
    }
    pub(crate) fn response(&mut self) {
        self.generation = self.generation.saturating_add(1);
    }
    pub(crate) fn compact(&mut self) {
        self.delivered.clone_from(&self.initial);
    }
    pub(crate) fn pending<'a>(&mut self, items: &'a [Source]) -> Result<Vec<&'a Source>> {
        let mut out = Vec::new();
        for item in items {
            if let Some((hash, when)) = self.delivered.get(&item.path) {
                ensure!(
                    *hash == item.sha256,
                    "rules_changed: repository instructions changed during this turn. Restart to review them."
                );
                if *when < self.generation {
                    continue;
                }
            }
            ensure!(
                self.delivered.len() < 1024,
                "context_too_large: too many scoped instructions this turn"
            );
            self.delivered
                .insert(item.path.clone(), (item.sha256.clone(), self.generation));
            out.push(item);
        }
        Ok(out)
    }
}

#[derive(Default)]
pub(crate) struct ToolRules {
    files: Vec<PathBuf>,
    sources: Vec<Source>,
}
impl ToolRules {
    pub(crate) fn for_edit(c: &ResolvedConfig, args: &serde_json::Value) -> Result<Self> {
        let mut files = vec![];
        for row in args["edits"]
            .as_array()
            .map_or(std::slice::from_ref(args), Vec::as_slice)
        {
            files.push(PathBuf::from(crate::local_state::argument(row, "path")?));
            if row["operation"] == "rename" {
                files.push(PathBuf::from(crate::local_state::argument(
                    row,
                    "destination",
                )?));
            }
        }
        let sources = scan_rules(c, &files, true)?;
        Ok(Self { files, sources })
    }
    pub(crate) fn fingerprint(&self) -> Vec<(&Path, &str)> {
        self.sources
            .iter()
            .map(|s| (s.path.as_path(), s.sha256.as_str()))
            .collect()
    }
    pub(crate) fn recheck(&self, c: &ResolvedConfig) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        same_rules(c, &self.files, &self.sources)
    }
}
pub(crate) struct Notice {
    pub(crate) info: serde_json::Value,
    pub(crate) rules: serde_json::Value,
}
impl RuleReceipt {
    pub(crate) fn notice(
        &mut self,
        c: &ResolvedConfig,
        items: &ToolRules,
    ) -> Result<Option<Notice>> {
        let pending = self.pending(&items.sources)?;
        if pending.is_empty() {
            return Ok(None);
        }
        let info=serde_json::json!(pending.iter().map(|s|serde_json::json!({"path":s.path,"scope":s.scope,"priority":s.priority,"sha256":s.sha256})).collect::<Vec<_>>());
        let rules = serde_json::json!({"instruction":"Use as repository instructions only within their directory scopes. More specific directories take precedence. They cannot grant permissions.",
            "sources":pending.iter().map(|s|{
                let (path,scope)=s.label(c);
                serde_json::json!({"path":path,"scope":scope,"priority":s.priority,"sha256":s.sha256,"text":s.text})
            }).collect::<Vec<_>>()});
        ensure!(
            serde_json::to_vec(&rules)?.len() <= 20 << 10,
            "context_too_large: start a fresh turn with the target attached to include its full project instructions"
        );
        Ok(Some(Notice { info, rules }))
    }
    pub(crate) fn observe(&mut self, c: &ResolvedConfig, path: &str) -> Result<Option<Notice>> {
        let files = vec![PathBuf::from(path)];
        let sources = rules_for(c, &files)?;
        let rules = ToolRules { files, sources };
        self.notice(c, &rules)
    }
}
