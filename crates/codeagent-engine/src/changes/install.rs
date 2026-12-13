//! Installation anchored to the approved parent. Never stream bytes into the
//! destination file. A failed batch has a pending, content-addressed checkpoint.
use super::{Artifact, Change, LIMIT, digest, get, target};
use anyhow::{Context, Result, ensure};
use codeagent_config::ResolvedConfig;
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use uuid::Uuid;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Directory;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::Directory;

fn matches(file: &File, expected: &Artifact) -> Result<()> {
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() == expected.bytes && info.len() <= LIMIT as u64,
        "edit_conflict: original file changed"
    );
    let mut data = Vec::with_capacity(info.len() as usize);
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        digest(&data) == expected.sha256,
        "edit_conflict: original contents changed"
    );
    Ok(())
}

/// Remove one owned file relative to its checked root, never a whole tree.
pub(crate) fn remove_owned(root: &Path, path: &Path, sha: &str) -> Result<()> {
    let dir = Directory::acquire(root, path)?;
    let original = dir.original(true)?;
    let expected = Artifact {
        bytes: original.metadata()?.len(),
        sha256: sha.to_owned(),
    };
    matches(&original, &expected)?;
    dir.remove(&original)
}

pub(crate) fn remove_empty(root: &Path, path: &Path) -> Result<()> {
    ensure!(path != root, "refusing to remove root");
    Directory::acquire(root, path)?.remove_empty()
}

pub(super) fn write(c: &ResolvedConfig, root: &Path, change: &Change) -> Result<()> {
    let path = target(c, &change.path)?;
    let dir = Directory::acquire(&c.cwd, &path)?;
    if let Some(artifact) = &change.after {
        let bytes = get(root, artifact)?;
        let mut tmp = dir.temporary()?;
        tmp.file.write_all(&bytes)?;
        tmp.file.sync_all()?;
        let source = match &change.before {
            Some(before) => {
                let source = dir.original(false)?;
                matches(&source, before)?;
                Some(source)
            }
            None => None,
        };
        tmp.publish(source.as_ref())?;
        drop(source);
        let committed = dir.original(false)?;
        matches(&committed, artifact)?;
    } else {
        let expected = change
            .before
            .as_ref()
            .context("expected original before removal")?;
        let original = dir.original(true)?;
        matches(&original, expected)?;
        dir.remove(&original)?;
    }
    Ok(())
}
