//! File-scoped search. Compute lexical features in memory only. Paths, lines
//! and revisions are taken from current bytes, never from a persisted lexicon.
use crate::{
    local_state::*,
    workspace::{self, checked_path, text_file},
};
use anyhow::{Result, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
struct Terms {
    words: HashMap<String, u32>,
    count: usize,
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff
        | 0xac00..=0xd7af | 0xf900..=0xfaff | 0x20000..=0x323af)
}

impl Terms {
    fn add(&mut self, word: &str) {
        if !word.is_empty() && self.count < 100_000 {
            let key: String = word.chars().take(96).flat_map(char::to_lowercase).collect();
            *self.words.entry(key).or_default() += 1;
            self.count += 1;
        }
    }

    fn tokens(&mut self, word: &str) {
        if word.is_empty() || self.count >= 100_000 {
            return;
        }
        if word.starts_with(cjk) {
            let mut chars = word.char_indices().peekable();
            while let Some((start, _)) = chars.next() {
                if self.count == 100_000 {
                    break;
                }
                if let Some((index, next)) = chars.peek() {
                    self.add(&word[start..*index + next.len_utf8()]);
                } else if start == 0 {
                    self.add(word);
                }
            }
            return;
        }
        // Keep an identifier as well as its components. HTTPServer_id should
        // match the whole name and the terms http, server and id.
        self.add(word);
        let mut start = 0;
        let mut chars = word.char_indices().peekable();
        let mut prev = None::<char>;
        while let Some((i, ch)) = chars.next() {
            if self.count == 100_000 {
                break;
            }
            if ch == '_' {
                self.add(&word[start..i]);
                start = i + 1;
            } else if i > start
                && ch.is_uppercase()
                && (prev.is_some_and(|p| p.is_lowercase() || p.is_numeric())
                    || chars.peek().is_some_and(|(_, c)| c.is_lowercase()))
            {
                self.add(&word[start..i]);
                start = i;
            }
            prev = Some(ch);
        }
        if start > 0 {
            self.add(&word[start..]);
        }
    }
}

fn terms(text: &str) -> Terms {
    let mut terms = Terms::default();
    for token in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let mut start = 0;
        let mut asian = token.starts_with(cjk);
        for (i, ch) in token.char_indices() {
            if cjk(ch) != asian {
                terms.tokens(&token[start..i]);
                start = i;
                asian = !asian;
            }
        }
        terms.tokens(&token[start..]);
        if terms.count == 100_000 {
            break;
        }
    }
    terms
}
fn cosine(a: &Terms, b: &Terms) -> f64 {
    let norm = |x: &Terms| {
        x.words
            .values()
            .map(|n| f64::from(*n).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    let dot = a
        .words
        .iter()
        .map(|(k, n)| f64::from(*n) * f64::from(*b.words.get(k).unwrap_or(&0)))
        .sum::<f64>();
    dot / (norm(a) * norm(b)).max(1.0)
}
pub fn query(c: &ResolvedConfig, query: &str, limit: usize) -> Result<Value> {
    query_checked(c, query, limit, &|| Ok(()))
}
pub(crate) fn query_checked(
    c: &ResolvedConfig,
    query: &str,
    limit: usize,
    guard: &dyn Fn() -> Result<()>,
) -> Result<Value> {
    read_enabled(c)?;
    ensure!(
        !c.config.policy.tool_denied("search_files") && !c.config.policy.tool_denied("read_file"),
        "policy_denied: search disabled"
    );
    ensure!(
        c.config.features.search
            && !query.trim().is_empty()
            && query.len() <= 1024
            && (1..=100).contains(&limit),
        "invalid search or search disabled"
    );
    let query = query.trim();
    let key = query.to_lowercase();
    let q = terms(query);
    let mut hits = Vec::new();
    let mut processed = 0;
    let mut truncated = false;
    let mut walk = workspace::walk::Files::new(c, &c.cwd, false, guard)?;
    let mut skipped = 0usize;
    while let Some(entry) = walk.next_file()? {
        guard()?;
        let rel = entry.strip_prefix(&c.cwd)?;
        let Ok(path) = checked_path(&c.cwd, rel, Some(&c.home)) else {
            skipped += 1;
            continue;
        };
        if c.config.policy.denied(path.strip_prefix(&c.cwd)?) {
            continue;
        }
        let Ok(raw) = workspace::bytes_file(&path, 1 << 20) else {
            skipped += 1;
            continue;
        };
        processed += raw.len();
        if processed > 32 << 20 {
            truncated = true;
            break;
        }
        let Ok((text, _)) = workspace::decode(&raw) else {
            skipped += 1;
            continue;
        };
        let t = terms(&text);
        let line = text
            .lines()
            .position(|l| l.to_lowercase().contains(&key))
            .map(|i| i + 1);
        let score = cosine(&q, &t);
        if line.is_some() || score > 0. {
            hits.push((
                line.is_some(),
                score,
                rel.to_string_lossy().replace('\\', "/"),
                line,
                digest(&raw),
            ));
        }
    }
    hits.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut results = Vec::new();
    for (_, score, path, line, sha) in hits {
        guard()?;
        if results.len() == limit {
            truncated = true;
            break;
        }
        let current = checked_path(&c.cwd, Path::new(&path), Some(&c.home)).and_then(|p| {
            c.config.policy.check(p.strip_prefix(&c.cwd)?)?;
            workspace::bytes_file(&p, 1 << 20)
        });
        if !current.is_ok_and(|bytes| digest(&bytes) == sha) {
            skipped += 1;
            continue;
        }
        results.push(json!({"path":path,"line":line,"score":score,"sha256":sha}));
    }
    Ok(
        json!({"method":"exact then term-frequency cosine","truncated":truncated || walk.truncated,
              "skipped":skipped,"scan_limit":walk.truncated,"results":results}),
    )
}
pub fn doc(c: &ResolvedConfig, path: &Path) -> Result<Value> {
    c.config.policy.check(path)?;
    read_enabled(c)?;
    let p = checked_path(&c.cwd, path, Some(&c.home))?;
    c.config.policy.check(p.strip_prefix(&c.cwd)?)?;
    let text = text_file(&p, 1 << 20)?;
    let headings: Vec<_> = text
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let n = line.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&n) && line[n..].starts_with(' ') {
                Some(json!({"line":i+1,"level":n,"title":line[n..].trim()}))
            } else {
                None
            }
        })
        .collect();
    let root = root(c)?;
    let object = crate::artifacts::publish(
        &root,
        text.as_bytes(),
        "document",
        Some(p.strip_prefix(&c.cwd)?),
    )?;
    Ok(
        json!({"artifact":object,"format":"text/markdown","headings":headings,"words":text.split_whitespace().count()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers_and_asian_scripts() {
        let t = terms("HTTPServer_id TextBuffer XMLLoader 页面组件3次 reload_v2");
        for word in [
            "httpserver_id",
            "http",
            "server",
            "id",
            "text",
            "buffer",
            "xml",
            "loader",
            "页面",
            "面组",
            "组件",
            "3",
            "次",
            "reload",
            "v2",
        ] {
            assert_eq!(t.words.get(word), Some(&1), "{word}");
        }
        assert!(cosine(&terms("删除文件"), &terms("如何批量删除工作区文件")) > 0.);
        assert!(
            (cosine(&terms("delivery blueberry"), &terms("blueberry delivery")) - 1.).abs()
                < 0.0001
        );
    }
}
