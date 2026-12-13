use super::*;
use crate::workspace::{checked::windows_handle, redirected};
use std::{
    fs::OpenOptions,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::PathBuf,
};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, GENERIC_WRITE},
    Storage::FileSystem::*,
};

pub(super) struct Directory {
    // Omit FILE_SHARE_DELETE and FILE_SHARE_WRITE on every ancestor.
    // Hold these handles until both publication and postcondition checks finish.
    _guards: Vec<File>,
    dest: PathBuf,
}
impl Directory {
    pub(super) fn acquire(root: &Path, path: &Path) -> Result<Self> {
        let parent = path.parent().context("missing parent")?;
        let mut guards = Vec::new();
        ensure!(parent.starts_with(root), "path_denied: not in workspace");
        let mut dirs = parent
            .ancestors()
            .take_while(|p| p.starts_with(root))
            .collect::<Vec<_>>();
        dirs.reverse();
        for dir in dirs {
            guards.push(crate::workspace::checked::pin_directory(dir)?);
        }
        Ok(Self {
            _guards: guards,
            dest: path.to_owned(),
        })
    }
    pub(super) fn original(&self, remove: bool) -> Result<File> {
        let file = OpenOptions::new()
            .access_mode(GENERIC_READ | if remove { DELETE } else { 0 })
            .share_mode(FILE_SHARE_READ | if remove { 0 } else { FILE_SHARE_DELETE })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.dest)
            .context("edit_conflict: original locked or unavailable")?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && !redirected(&meta),
            "path_denied: not a regular file"
        );
        windows_handle(&file, &self.dest, true)?;
        Ok(file)
    }
    pub(super) fn temporary(&self) -> Result<Temp<'_>> {
        let path = self
            .dest
            .with_file_name(format!(".ca-{}.tmp", Uuid::new_v4().simple()));
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)?;
        let tmp = Temp {
            file,
            dir: self,
            keep: false,
        };
        windows_handle(&tmp.file, &path, true)?;
        Ok(tmp)
    }
    pub(super) fn remove_empty(&self) -> Result<()> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | DELETE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.dest)?;
        let info = file.metadata()?;
        ensure!(
            info.is_dir() && !redirected(&info),
            "path_denied: invalid removal directory"
        );
        windows_handle(&file, &self.dest, false)?;
        erase(&file)
    }
    pub(super) fn remove(&self, file: &File) -> Result<()> {
        windows_handle(file, &self.dest, true)?;
        erase(file)
    }
}

fn erase(file: &File) -> Result<()> {
    let mark = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: mark matches the documented type and the handle stays open throughout.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const mark).cast(),
            std::mem::size_of_val(&mark) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("cannot remove selected file");
    }
    Ok(())
}

pub(super) struct Temp<'a> {
    pub(super) file: File,
    dir: &'a Directory,
    keep: bool,
}
impl Temp<'_> {
    pub(super) fn publish(mut self, source: Option<&File>) -> Result<()> {
        // FileRenameInfoEx swaps the staged file atomically even with the original
        // open for reading. No fallback to an unchecked path-based replace.
        const REPLACE: u32 = 1;
        const POSIX: u32 = 2;
        let name = self.dir.dest.as_os_str().encode_wide().collect::<Vec<_>>();
        let n = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
        let bytes = (n + (name.len() + 1) * 2).max(std::mem::size_of::<FILE_RENAME_INFO>());
        let mut storage = vec![0usize; bytes.div_ceil(std::mem::size_of::<usize>())];
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        let flags = if let Some(f) = source {
            windows_handle(f, &self.dir.dest, true)?;
            REPLACE | POSIX
        } else {
            0
        };
        // SAFETY: storage is zero-initialized, aligned for FILE_RENAME_INFO,
        // and large enough for the counted UTF-16 name and an extra terminator.
        let ok = unsafe {
            (*info).Anonymous.Flags = flags;
            (*info).FileNameLength = (name.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(
                name.as_ptr(),
                std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(),
                name.len(),
            );
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileRenameInfoEx,
                info.cast(),
                bytes as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error())
                .context("edit_conflict: cannot install selected file");
        }
        self.keep = true;
        Ok(())
    }
}
impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if !self.keep {
            let _ = erase(&self.file);
        }
    }
}
