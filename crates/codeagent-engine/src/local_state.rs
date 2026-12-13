//! Durable, bounded product state. Workspace resources are keyed by the canonical cwd.
mod checkout;
use crate::workspace::{bytes_file, redirected};
use anyhow::{Context, Result, ensure};
pub(crate) use checkout::writing;
use codeagent_config::ResolvedConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) const LIMIT: usize = 16 << 20;
pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}
pub(crate) fn clean_leaf(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) => ensure!(
            m.is_file() && !redirected(&m),
            "unsafe_state_path: expected a regular file"
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
pub(crate) fn directory(parent: &Path, name: &str) -> Result<PathBuf> {
    ensure!(valid_key(name), "invalid state directory");
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e.into()),
    }
    let m = fs::symlink_metadata(&path)?;
    ensure!(
        m.is_dir() && !redirected(&m),
        "unsafe_state_path: invalid state directory"
    );
    Ok(path)
}
pub(crate) fn root(c: &ResolvedConfig) -> Result<PathBuf> {
    let engine = crate::prepare_engine_home(&c.home)?;
    let root = directory(&engine, "workspaces")?;
    directory(&root, &digest(c.cwd.as_os_str().as_encoded_bytes()))
}
pub(crate) fn lock(root: &Path, name: &str) -> Result<fs::File> {
    ensure!(valid_key(name), "invalid lock name");
    let path = root.join(format!("{name}.lock"));
    clean_leaf(&path)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock()
        .context("workspace_busy: another operation owns this workspace resource")?;
    Ok(file)
}
/// Serialize short metadata transactions without holding the lock across a model request.
pub(crate) async fn acquire(
    root: &Path,
    name: &str,
    wait: std::time::Duration,
) -> Result<fs::File> {
    let end = std::time::Instant::now() + wait;
    loop {
        match lock(root, name) {
            Ok(f) => return Ok(f),
            Err(e)
                if e.to_string().starts_with("workspace_busy:")
                    && std::time::Instant::now() < end =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            Err(e) => return Err(e),
        }
    }
}
pub(crate) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    // An atomic replacement between the metadata check and the handle check
    // invalidates the snapshot. Reopen only a private state file from scratch.
    // Never retry a parse error, a user workspace read, or the operation itself.
    let mut delays = [1_u64, 3, 7, 15, 31, 63].into_iter();
    let bytes = loop {
        match bytes_file(path, LIMIT) {
            Ok(b) => break b,
            Err(e) => {
                let changed = e.is::<crate::workspace::checked::Replaced>()
                    || (cfg!(windows)
                        && e.to_string() == "path_denied: opened file is not the selected path");
                let sharing = cfg!(windows)
                    && e.downcast_ref::<std::io::Error>()
                        .is_some_and(|e| matches!(e.raw_os_error(), Some(5 | 32 | 33)));
                let Some(delay) = delays.next().filter(|_| changed || sharing) else {
                    return Err(e);
                };
                std::thread::sleep(std::time::Duration::from_millis(delay));
                clean_leaf(path)?;
            }
        }
    };
    serde_json::from_slice(&bytes).context("invalid stored JSON")
}
pub(crate) fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    clean_leaf(path)?;
    let parent = path.parent().context("missing directory")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    #[cfg(not(windows))]
    temp.persist(path)?;
    #[cfg(windows)]
    {
        // MoveFileEx may transiently return access denied while a reader
        // still holds the old file. Keep the synced temporary file intact,
        // never unlink the destination and never re-run the associated tool.
        let mut delays = [2_u64, 4, 8, 16, 32, 64, 128, 192, 256].into_iter();
        loop {
            match temp.persist(path) {
                Ok(_) => break,
                Err(e) => {
                    let Some(ms) = delays
                        .next()
                        .filter(|_| matches!(e.error.raw_os_error(), Some(5 | 32 | 33)))
                    else {
                        return Err(e.into());
                    };
                    temp = e.file;
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    clean_leaf(path)?;
                }
            }
        }
    }
    Ok(())
}
pub(crate) fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    ensure!(data.len() <= LIMIT, "stored record exceeds limit");
    atomic(path, &data)
}
pub(crate) fn write_enabled(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.features.patch
            && c.config.features.read
            && c.config.tools.execution == codeagent_config::ToolExecution::WorkspaceWrite,
        "policy_denied: workspace file edits require patch, read and workspace_write"
    );
    Ok(())
}
pub(crate) fn read_enabled(c: &ResolvedConfig) -> Result<()> {
    ensure!(
        c.config.features.read
            && c.config.tools.execution >= codeagent_config::ToolExecution::ReadOnly,
        "policy_denied: workspace reads disabled"
    );
    Ok(())
}
pub(crate) fn argument<'a>(args: &'a serde_json::Value, key: &str) -> Result<&'a str> {
    args[key]
        .as_str()
        .with_context(|| format!("invalid_input: expected {key} string"))
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub sha256: String,
    pub bytes: u64,
}
pub(crate) fn put(root: &Path, data: &[u8]) -> Result<Artifact> {
    ensure!(data.len() <= LIMIT, "artifact_too_large");
    let id = digest(data);
    let path = directory(root, "objects")?.join(&id);
    let item = Artifact {
        sha256: id,
        bytes: data.len() as u64,
    };
    if path.try_exists()? {
        get(root, &item)?;
    } else {
        atomic(&path, data)?;
    }
    Ok(item)
}
pub(crate) fn get(root: &Path, item: &Artifact) -> Result<Vec<u8>> {
    ensure!(
        item.sha256.len() == 64 && item.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid artifact ID"
    );
    let data = bytes_file(&directory(root, "objects")?.join(&item.sha256), LIMIT)?;
    ensure!(
        data.len() as u64 == item.bytes && digest(&data) == item.sha256,
        "artifact_corrupt"
    );
    Ok(data)
}

#[cfg(test)]
mod atomic_tests {
    use super::*;

    #[test]
    fn readers_observe_only_whole_revisions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().canonicalize()?.join("snapshot.json");
        save(&path, &(0_u32, 0_u32))?;
        std::thread::scope(|scope| {
            let mut readers = Vec::new();
            for _ in 0..4 {
                readers.push(scope.spawn(|| -> Result<()> {
                    for _ in 0..180 {
                        let (x, y): (u32, u32) = read(&path)?;
                        ensure!(x == y, "incomplete snapshot");
                    }
                    Ok(())
                }));
            }
            for index in 1..=48u32 {
                save(&path, &(index, index))?;
            }
            for reader in readers {
                reader.join().expect("reader panicked")?;
            }
            let final_pair: (u32, u32) = read(&path)?;
            assert_eq!(final_pair, (48, 48));
            Ok(())
        })
    }

    #[test]
    #[cfg(unix)]
    fn hard_link_is_not_a_retryable_snapshot_change() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let filename = root.join("original.json");
        let alias = root.join("alias.json");
        save(&filename, &"private")?;
        fs::hard_link(&filename, &alias)?;
        let err = read::<String>(&alias).unwrap_err();
        assert!(!err.is::<crate::workspace::checked::Replaced>());
        assert!(err.to_string().contains("hard links"));
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn temporary_delete_denial_does_not_lose_a_record() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("supervisor.json");
        save(&path, &"queued")?;
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)?;
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(95));
            drop(held);
        });
        save(&path, &"running")?;
        release.join().expect("release reader");
        assert_eq!(read::<String>(&path)?, "running");
        Ok(())
    }
}
