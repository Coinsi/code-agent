//! Bounded, workspace-rooted traversal, shared by list, grep and lexical search.
//! Ignore files are data. Parse them only from checked regular files. Never
//! discover configuration via ancestors outside the workspace or global Git.
use super::*;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{ffi::OsString, io::ErrorKind};

const MAX_ENTRIES: usize = 65_536;
const MAX_DEPTH: usize = 128;
const MAX_RULE_BYTES: usize = 1 << 20;
const MAX_RULES: usize = 8192;
const RULE_FILE: usize = 256 << 10;
const NAMES: [&str; 3] = [".codeagentignore", ".ignore", ".gitignore"];

struct Frame {
    dir: PathBuf,
    #[cfg(windows)]
    _pin: fs::File,
    names: std::vec::IntoIter<OsString>,
    rules: Vec<(usize, Gitignore)>,
}
#[derive(Default)]
struct Budget {
    bytes: usize,
    patterns: usize,
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Budget {
    fn matcher(&mut self, path: &Path) -> Result<Option<Gitignore>> {
        let Some(meta) = metadata(path)? else {
            return Ok(None);
        };
        ensure!(
            meta.is_file() && !redirected(&meta),
            "invalid_ignore: expected a regular ignore file"
        );
        let text = text_file(path, RULE_FILE).context("invalid_ignore: cannot open ignore file")?;
        self.bytes += text.len();
        ensure!(self.bytes <= MAX_RULE_BYTES, "ignore_limit: too many bytes");
        let mut builder = GitignoreBuilder::new(".");
        builder.case_insensitive(cfg!(windows))?;
        for line in text.lines() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            self.patterns += 1;
            ensure!(
                line.len() <= 2048 && self.patterns <= MAX_RULES,
                "ignore_limit: pattern too long or too many patterns"
            );
            builder
                .add_line(None, line)
                .map_err(|_| anyhow::anyhow!("invalid_ignore: invalid pattern"))?;
        }
        let rules = builder
            .build()
            .map_err(|_| anyhow::anyhow!("invalid_ignore: rules failed to compile"))?;
        Ok((!rules.is_empty()).then_some(rules))
    }
}

#[cfg(unix)]
fn names(dir: &Path, check: &dyn Fn() -> Result<()>) -> Result<Vec<OsString>> {
    use std::os::unix::ffi::OsStrExt;
    let mut entries = Vec::new();
    for name in rustix::fs::Dir::new(checked::directory_handle(dir)?)? {
        if entries.len().is_multiple_of(256) {
            check()?;
        }
        let entry = name?;
        let s = std::ffi::OsStr::from_bytes(entry.file_name().to_bytes());
        if s != "." && s != ".." {
            ensure!(
                entries.len() < MAX_ENTRIES,
                "search_limit: too many entries in directory"
            );
            entries.push(s.to_owned());
        }
    }
    Ok(entries)
}

#[cfg(windows)]
fn names(dir: &Path, check: &dyn Fn() -> Result<()>) -> Result<Vec<OsString>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if entries.len().is_multiple_of(256) {
            check()?;
        }
        ensure!(
            entries.len() < MAX_ENTRIES,
            "search_limit: too many entries in directory"
        );
        entries.push(entry?.file_name());
    }
    Ok(entries)
}

fn visible(name: &std::ffi::OsStr, m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
        if m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0 {
            return false;
        }
    }
    #[cfg(not(windows))]
    let _ = m;
    !name.as_encoded_bytes().starts_with(b".")
}

pub(crate) struct Files<'a> {
    c: &'a ResolvedConfig,
    scope: &'a Path,
    check: &'a dyn Fn() -> Result<()>,
    hidden: bool,
    stack: Vec<Frame>,
    user: Option<Gitignore>,
    budget: Budget,
    visited: usize,
    queued: usize,
    pub(crate) truncated: bool,
}

impl<'a> Files<'a> {
    pub(crate) fn new(
        c: &'a ResolvedConfig,
        scope: &'a Path,
        hidden: bool,
        check: &'a dyn Fn() -> Result<()>,
    ) -> Result<Self> {
        ensure!(
            scope.starts_with(&c.cwd),
            "path_denied: invalid search root"
        );
        let mut budget = Budget::default();
        let user = budget.matcher(&c.home.join("ignore"))?;
        let mut files = Self {
            c,
            scope,
            hidden,
            check,
            stack: Vec::new(),
            user,
            budget,
            visited: 0,
            queued: 0,
            truncated: false,
        };
        files.push(c.cwd.clone())?;
        Ok(files)
    }

    fn push(&mut self, dir: PathBuf) -> Result<()> {
        (self.check)()?;
        ensure!(
            self.stack.len() < MAX_DEPTH,
            "search_limit: too many nested directories"
        );
        let at_root = self.stack.is_empty();
        #[cfg(windows)]
        let pin = checked::pin_directory(&dir)?;
        let mut rules = Vec::new();
        let local_path = dir.strip_prefix(&self.c.cwd)?;
        let mut children = if let Ok(rest) = self.scope.strip_prefix(&dir)
            && let Some(next) = rest.iter().next()
        {
            // Narrow searches traverse just the ancestors. Each still contributes
            // its ignore rules, even if the parent has a million unrelated entries.
            vec![next.to_owned()]
        } else {
            names(&dir, self.check)?
        };
        self.queued += children.len();
        ensure!(
            self.queued <= MAX_ENTRIES * 2,
            "search_limit: directory stack too large"
        );
        children.sort_unstable();
        for (priority, name) in NAMES.iter().enumerate() {
            if !self.c.config.policy.denied(&local_path.join(name))
                && let Some(matcher) = self.budget.matcher(&dir.join(name))?
            {
                rules.push((priority, matcher));
            }
        }
        // Never follow gitdir: pointers into a different checkout.
        if at_root
            && !self.c.config.policy.denied(Path::new(".git/info/exclude"))
            && let Some(git) = metadata(&dir.join(".git"))?
            && git.is_dir()
            && !redirected(&git)
            && let Some(info) = metadata(&dir.join(".git/info"))?
            && info.is_dir()
            && !redirected(&info)
            && let Some(matcher) = self.budget.matcher(&dir.join(".git/info/exclude"))?
        {
            rules.push((NAMES.len(), matcher));
        }
        self.stack.push(Frame {
            dir,
            #[cfg(windows)]
            _pin: pin,
            names: children.into_iter(),
            rules,
        });
        Ok(())
    }

    fn ignored(&self, child: &Path, is_dir: bool) -> Result<bool> {
        if let Some(rules) = &self.user {
            let matched = rules.matched(child.strip_prefix(&self.c.cwd)?, is_dir);
            if !matched.is_none() {
                return Ok(matched.is_ignore());
            }
        }
        // More specific folders win within the same file type. User-wide rules
        // have priority, so a checkout can't re-include a user exclusion.
        let mut priority = usize::MAX;
        let mut ignore = false;
        for frame in self.stack.iter().rev() {
            for (level, matcher) in &frame.rules {
                if *level >= priority {
                    break;
                }
                let matched = matcher.matched(child.strip_prefix(&frame.dir)?, is_dir);
                if !matched.is_none() {
                    ignore = matched.is_ignore();
                    priority = *level;
                    break;
                }
            }
            if priority == 0 {
                break;
            }
        }
        Ok(ignore)
    }

    pub(crate) fn next_file(&mut self) -> Result<Option<PathBuf>> {
        while let Some(top) = self.stack.last_mut() {
            let Some(name) = top.names.next() else {
                self.stack.pop();
                continue;
            };
            self.queued -= 1;
            if self.visited.is_multiple_of(32) {
                (self.check)()?;
            }
            if self.visited >= MAX_ENTRIES {
                self.truncated = true;
                return Ok(None);
            }
            self.visited += 1;
            if !valid_component(&name) || private_component(&name) {
                continue;
            }
            let child = top.dir.join(&name);
            if child.starts_with(&self.c.home)
                || self
                    .c
                    .config
                    .policy
                    .denied(child.strip_prefix(&self.c.cwd)?)
            {
                continue;
            }
            let Some(meta) = metadata(&child)? else {
                continue;
            };
            if redirected(&meta)
                || (!self.hidden && !visible(&name, &meta))
                || self.ignored(&child, meta.is_dir())?
            {
                continue;
            }
            if meta.is_dir() {
                self.push(child)?;
            } else if meta.is_file() {
                return Ok(Some(child));
            }
        }
        Ok(None)
    }
}
