//! Cooperating CodeAgent processes may use different private homes. Keep
//! the original home lease for backward compatibility and add an OS lease
//! for the physical checkout. No lock files are created in the user's tree.
use super::*;
use crate::workspace::checked;

pub(crate) struct WriteLease {
    _legacy: fs::File,
    _checkout: platform::Guard,
}

fn checkout(path: &Path) -> Result<&Path> {
    for dir in path.ancestors() {
        match fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

pub(crate) fn writing(c: &ResolvedConfig) -> Result<WriteLease> {
    let original = lock(&root(c)?, "write")?;
    let path = checkout(&c.cwd)?;
    let guard = platform::lease(path)?;
    Ok(WriteLease {
        _legacy: original,
        _checkout: guard,
    })
}

#[cfg(unix)]
mod platform {
    use super::*;
    pub(super) type Guard = fs::File;
    pub(super) fn lease(path: &Path) -> Result<Guard> {
        let dir = checked::directory_handle(path)?;
        dir.try_lock()
            .context("workspace_busy: checkout already in use or filesystem locking unavailable")?;
        Ok(dir)
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, SetLastError},
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
            FILE_READ_ATTRIBUTES, FileIdInfo, GetFileInformationByHandleEx,
        },
        System::Threading::CreateEventW,
    };
    pub(super) type Guard = OwnedHandle;

    pub(super) fn lease(path: &Path) -> Result<Guard> {
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_dir() && !redirected(&meta),
            "unsafe_state_path: checkout was redirected"
        );
        checked::windows_handle(&file, path, false)?;
        let mut id = FILE_ID_INFO::default();
        // SAFETY: id is initialized and sized for the selected FILE_INFO_BY_HANDLE_CLASS.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                std::mem::size_of_val(&id) as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error())
                .context("cannot identify the physical checkout");
        }
        let mut bytes = Vec::from(id.VolumeSerialNumber.to_le_bytes());
        bytes.extend_from_slice(&id.FileId.Identifier);
        let key = format!("Global\\CodeAgent-Checkout-v1-{}\0", digest(&bytes))
            .encode_utf16()
            .collect::<Vec<_>>();
        // The object's lifetime is the lease. There is no mutex owner thread
        // to pin an async task to. Never signal or wait on another instance.
        // SAFETY: key is valid UTF-16 and terminated. The handle is not inherited.
        let (raw, status) = unsafe {
            SetLastError(0);
            let raw = CreateEventW(std::ptr::null(), 1, 0, key.as_ptr());
            (raw, GetLastError())
        };
        if raw.is_null() {
            return Err(std::io::Error::from_raw_os_error(status as i32))
                .context("workspace_busy: cannot acquire checkout guard");
        }
        // SAFETY: a successful CreateEventW returned a new owned reference.
        let event = unsafe { OwnedHandle::from_raw_handle(raw) };
        ensure!(
            status != ERROR_ALREADY_EXISTS,
            "workspace_busy: another process owns this checkout"
        );
        Ok(event)
    }
}
