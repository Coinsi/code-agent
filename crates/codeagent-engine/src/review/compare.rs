//! Pin a review to a concrete Git comparison. Treat model citations as claims,
//! match them to actual +/- hunk lines, and never infer semantic correctness.
use super::{allowed, git, working};
use crate::{local_state::digest, workspace::private_component};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
pub struct Scope {
    /// Compare merge-base(base, HEAD) to HEAD without index or workspace changes.
    pub base: Option<String>,
    /// Compare exactly this commit to its first parent, including root commits.
    pub commit: Option<String>,
    pub staged: bool,
    /// Literal workspace-relative paths, including removed files.
    pub paths: Vec<String>,
    /// Optional equality check for a previously previewed diff.
    pub expected_sha256: Option<String>,
}
impl Scope {
    fn validate(&self) -> Result<()> {
        ensure!(
            usize::from(self.staged)
                + usize::from(self.base.is_some())
                + usize::from(self.commit.is_some())
                <= 1,
            "invalid_input: choose only one of base, commit and staged"
        );
        ensure!(
            self.paths.len() <= 32,
            "invalid_input: specify at most 32 review paths"
        );
        let mut unique = BTreeSet::new();
        for path in &self.paths {
            ensure!(
                !path.is_empty()
                    && path.len() <= 1024
                    && !path.contains(['\\', ':'])
                    && !path.chars().any(char::is_control)
                    && !Path::new(path).is_absolute()
                    && path.split('/').all(|s| !s.is_empty()
                        && s != "."
                        && s != ".."
                        && !s.ends_with([' ', '.'])
                        && !private_component(s.as_ref()))
                    && unique.insert(path),
                "path_denied: review paths must be unique literal relative names"
            );
        }
        Ok(())
    }
}

pub struct Snapshot {
    pub text: String,
    meta: Value,
    lines: LineIndex,
}

fn oid(s: &str) -> Result<String> {
    ensure!(
        matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "review_unavailable: invalid object ID"
    );
    Ok(s.to_owned())
}
fn resolve(cwd: &Path, name: &str) -> Result<String> {
    ensure!(
        name.len() <= 256
            && name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && !name.contains("..")
            && !name.ends_with('/')
            && !name.contains("//")
            && name
                .chars()
                .all(|x| x.is_alphanumeric() || "._/-".contains(x)),
        "invalid_input: use a branch, tag or commit hash without revision operators"
    );
    let hash = git(
        cwd,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
        512,
    )
    .context("review_unavailable: cannot resolve revision to an existing commit")?;
    oid(std::str::from_utf8(&hash)?.trim())
}

pub(super) fn pathspec(args: &mut Vec<String>, paths: &[String]) {
    args.push("--".into());
    if paths.is_empty() {
        args.push(".".into())
    }
    for path in paths {
        args.push(format!(":(literal){path}"));
    }
    for name in [".git", ".claude", ".codex"] {
        args.push(format!(":(exclude,icase,glob)**/{name}/**"));
        args.push(format!(":(exclude,icase,glob)**/{name}"));
    }
}
pub(super) fn git_text(
    c: &ResolvedConfig,
    mut args: Vec<String>,
    paths: &[String],
    max: usize,
) -> Result<String> {
    pathspec(&mut args, paths);
    let bytes = git(
        &c.cwd,
        &args.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        max,
    )?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
pub(super) fn diff_objects(
    c: &ResolvedConfig,
    paths: &[String],
    old: Option<&str>,
    new: Option<&str>,
    max: usize,
) -> Result<String> {
    let mut args: Vec<_> = [
        "-c",
        "core.quotePath=false",
        "-c",
        "diff.noprefix=false",
        "-c",
        "diff.mnemonicPrefix=false",
    ]
    .map(str::to_string)
    .into();
    args.extend(
        if old.is_none() && new.is_some() {
            vec!["diff-tree", "--root", "-r", "--no-commit-id", "-p"]
        } else if new.is_none() {
            vec!["diff", "--cached"]
        } else {
            vec!["diff"]
        }
        .into_iter()
        .map(str::to_owned),
    );
    args.extend(
        [
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--ignore-submodules=all",
            "--relative",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=3",
        ]
        .map(str::to_string),
    );
    for rev in old.into_iter().chain(new) {
        args.push(rev.into());
    }
    git_text(c, args, paths, max)
}

pub fn snapshot(c: &ResolvedConfig, scope: &Scope) -> Result<Snapshot> {
    allowed(c)?;
    scope.validate()?;
    let mut meta = json!({"paths":scope.paths});
    let mut text = String::new();
    if let Some(base) = &scope.base {
        let compare = resolve(&c.cwd, base)?;
        let head = resolve(&c.cwd, "HEAD")?;
        let bytes = git(&c.cwd, &["merge-base", &compare, &head], 512)
            .context("review_unavailable: branches have no common ancestor")?;
        let from = oid(std::str::from_utf8(&bytes)?.trim())?;
        meta["kind"] = json!("branch");
        meta["base"] = json!(compare);
        meta["from"] = json!(from);
        meta["to"] = json!(head);
        text.push_str(&format!("Branch changes: merge base {from} to {head}\n"));
        text.push_str(&diff_objects(
            c,
            &scope.paths,
            Some(&from),
            Some(&head),
            128 << 10,
        )?);
    } else if let Some(reference) = &scope.commit {
        let target = resolve(&c.cwd, reference)?;
        let bytes = git(
            &c.cwd,
            &["rev-list", "--parents", "-n", "1", &target],
            64 << 10,
        )?;
        let mut values = std::str::from_utf8(&bytes)?.split_whitespace();
        ensure!(
            values.next() == Some(target.as_str()),
            "review_unavailable: cannot read commit"
        );
        let parent = values.next().map(oid).transpose()?;
        if parent.is_none() {
            // A shallow boundary must not be treated as the initial commit.
            let raw = git(&c.cwd, &["cat-file", "commit", &target], 4 << 20)?;
            ensure!(
                !raw.split(|b| *b == b'\n')
                    .take_while(|s| !s.is_empty())
                    .any(|s| s.starts_with(b"parent ")),
                "review_unavailable: missing parent in shallow checkout"
            );
        }
        meta["kind"] = json!("commit");
        meta["from"] = json!(parent);
        meta["to"] = json!(target);
        text.push_str(&format!(
            "Commit {target} compared with {}\n",
            parent.as_deref().unwrap_or("empty tree")
        ));
        text.push_str(&diff_objects(
            c,
            &scope.paths,
            parent.as_deref(),
            Some(&target),
            128 << 10,
        )?);
    } else if scope.staged {
        meta["kind"] = json!("staged");
        text.push_str("Staged changes\n");
        text.push_str(&diff_objects(c, &scope.paths, None, None, 128 << 10)?);
    } else {
        meta["kind"] = json!("workspace");
        text = working(c, &scope.paths)?;
    }
    ensure!(
        text.len() <= 128 << 10,
        "review_too_large: select fewer files"
    );
    let sha = digest(text.as_bytes());
    if let Some(expected) = &scope.expected_sha256 {
        ensure!(
            expected == &sha,
            "review_changed: Git changes differ from the preview. Preview the current comparison again."
        );
    }
    let lines = index(&text);
    meta["sha256"] = json!(sha);
    meta["files_with_hunks"] = json!(lines.len());
    meta["line_locations"] = json!(lines.values().map(BTreeMap::len).sum::<usize>());
    meta["bytes"] = json!(text.len());
    Ok(Snapshot { text, meta, lines })
}

// Parse unified hunks by declared counts. A changed line beginning '+++'
// or '---' is content and cannot impersonate a new file header.
type LineIndex = BTreeMap<String, BTreeMap<(usize, bool), String>>;
fn index(diff: &str) -> LineIndex {
    static HUNK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^@@ -([0-9]+)(?:,([0-9]+))? \+([0-9]+)(?:,([0-9]+))? @@").unwrap()
    });
    let mut lines = LineIndex::new();
    let (mut before, mut after) = ("", "");
    let (mut old, mut left, mut new, mut right) = (0usize, 0usize, 0usize, 0usize);
    for line in diff.lines() {
        if left > 0 || right > 0 {
            let (path, number, added) = match line.as_bytes().first() {
                Some(b' ') if left > 0 && right > 0 => {
                    old += 1;
                    new += 1;
                    left -= 1;
                    right -= 1;
                    continue;
                }
                Some(b'-') if left > 0 => {
                    left -= 1;
                    old += 1;
                    (before, old - 1, false)
                }
                Some(b'+') if right > 0 => {
                    right -= 1;
                    new += 1;
                    (after, new - 1, true)
                }
                Some(b'\\') => continue,
                _ => {
                    left = 0;
                    right = 0;
                    continue;
                }
            };
            if !path.is_empty() {
                let excerpt = line[1..].chars().take(480).collect::<String>();
                lines
                    .entry(path.to_owned())
                    .or_default()
                    .insert((number, added), excerpt);
            }
        } else if let Some(name) = line.strip_prefix("--- ") {
            before = name.trim_end_matches('\t').strip_prefix("a/").unwrap_or("");
            after = "";
        } else if let Some(name) = line.strip_prefix("+++ ") {
            after = name.trim_end_matches('\t').strip_prefix("b/").unwrap_or("");
        } else if let Some(c) = HUNK.captures(line) {
            let num = |i| c.get(i).map_or(1, |n| n.as_str().parse().unwrap_or(0));
            old = num(1);
            left = num(2);
            new = num(3);
            right = num(4);
        }
    }
    lines
}
impl Snapshot {
    pub fn preview(&self) -> Value {
        json!({"comparison":self.meta,"text":self.text})
    }
    pub(crate) fn existing(&self, c: &ResolvedConfig) -> Vec<PathBuf> {
        self.lines
            .keys()
            .map(PathBuf::from)
            .filter(|p| c.cwd.join(p).is_file())
            .collect()
    }
    pub(crate) fn report(&self, answer: &str) -> Value {
        static LOCATION: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"([^\s`:*<>\[\]()，。]+):([1-9][0-9]{0,7})\b").unwrap()
        });
        // Some providers use two adjacent Markdown fields, for example
        // **File:** followed immediately by **Line:**. The pair only identifies
        // a location. Never infer whether the finding itself is valid.
        static FILE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)^\s*(?:[-*]\s+)?\*{0,2}(?:file(?:\s+path)?|文件(?:路径)?)\*{0,2}\s*[:：]\*{0,2}\s*[`]?([^`\r\n]+?)[`]?\s*$").unwrap()
        });
        static LINE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)^\s*(?:[-*]\s+)?\*{0,2}(?:line(?:\s+number)?|行号?)\*{0,2}\s*[:：]\*{0,2}\s*[`]?L?([1-9][0-9]{0,7})[`]?\s*$").unwrap()
        });
        let mut previous = None::<&str>;
        let mut seen = BTreeSet::new();
        let mut claims = Vec::new();
        let mut matches = 0;
        let mut more = false;
        'outer: for (idx, line) in answer.lines().enumerate() {
            let pair = previous.take().and_then(|file| {
                LINE.captures(line)
                    .map(|m| (file.to_owned(), m[1].parse::<usize>().unwrap_or(0)))
            });
            if let Some(file) = FILE.captures(line).and_then(|m| m.get(1)) {
                let file = file.as_str().trim();
                if !file.is_empty() && file.len() <= 4096 {
                    previous = Some(file);
                }
            }
            if pair.is_none() && !line.contains(':') {
                continue;
            }
            let direct = LOCATION.captures_iter(line).map(|cap| {
                let n = cap[2].parse::<usize>().unwrap_or(0);
                let start = cap.get(1).expect("path").end();
                let prefix = &line[..start];
                let path = self
                    .lines
                    .keys()
                    .filter(|k| {
                        prefix.strip_suffix(k.as_str()).is_some_and(|s| {
                            s.chars()
                                .next_back()
                                .is_none_or(|x| x.is_whitespace() || "`([*".contains(x))
                        })
                    })
                    .max_by_key(|k| k.len())
                    .map_or_else(|| cap[1].to_owned(), Clone::clone);
                (path, n)
            });
            for (path, n) in pair.into_iter().chain(direct) {
                let path = path.strip_prefix("./").unwrap_or(&path);
                if !seen.insert((path.to_owned(), n)) {
                    continue;
                }
                if claims.len() >= 64 {
                    more = true;
                    break 'outer;
                }
                let hit = self.lines.get(path).and_then(|m| {
                    m.get(&(n, true))
                        .map(|s| ("added", s))
                        .or_else(|| m.get(&(n, false)).map(|s| ("removed", s)))
                });
                let mut row = json!({"path":path.chars().take(1024).collect::<String>(),"line":n,"answer_line":idx+1,"matched":hit.is_some()});
                if let Some((side, content)) = hit {
                    row["side"] = json!(side);
                    row["excerpt"] = json!(content);
                    matches += 1;
                }
                claims.push(row);
            }
        }
        json!({"comparison":self.meta,"citations":claims,"matched":matches,"unmatched":claims.len()-matches,
            "truncated":more,"validation":"location_only"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markers_removals_and_unicode() {
        let text = "--- a/文 件.py\n+++ b/文 件.py\n@@ -1,2 +1,2 @@\n one\n--- a/fake\n+++ b/fake\n--- a/p.py\n+++ /dev/null\n@@ -33 +0,0 @@\n-nope\n";
        let lines = index(text);
        assert!(!lines.contains_key("fake"));
        let s = Snapshot {
            text: text.into(),
            meta: Value::Null,
            lines,
        };
        let r = s.report("`文 件.py:2` bug\nwrong.py:32\np.py:33\np.py:33");
        assert_eq!(r["matched"], 2);
        assert_eq!(r["unmatched"], 1);
        assert_eq!(r["citations"][0]["excerpt"], "++ b/fake");
        assert_eq!(r["citations"][2]["side"], "removed");
        let answer = "**File:** `文 件.py`\n**Line:** 2\n文件：p.py\n行号：33\nFile: nowhere.py\nLine: 20\nFile: p.py\naside\nLine: 34\n";
        let fields = s.report(answer);
        assert_eq!(fields["matched"], 2);
        assert_eq!(fields["unmatched"], 1);
        assert_eq!(fields["citations"][0]["answer_line"], 2);
        assert_eq!(fields["citations"][1]["side"], "removed");
    }
}
