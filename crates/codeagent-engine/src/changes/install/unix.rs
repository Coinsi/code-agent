use super::*;
use crate::workspace::checked::directory_handle;
use rustix::fs::{AtFlags, Mode, OFlags, linkat, openat, renameat, statat, unlinkat};
use std::fs;
use std::{
    ffi::OsString,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
};

pub(super) struct Directory {
    handle: File,
    parent: PathBuf,
    name: OsString,
}

fn same(file: &File, parent: &File, name: &std::ffi::OsStr) -> Result<()> {
    let selected = file.metadata()?;
    let entry = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    ensure!(
        entry.st_ino == selected.ino()
            && u64::try_from(i128::from(entry.st_dev))? == selected.dev()
            && selected.nlink() == 1
            && selected.is_file(),
        "path_denied: target was replaced or linked"
    );
    Ok(())
}

impl Directory {
    pub(super) fn acquire(root: &Path, path: &Path) -> Result<Self> {
        let parent = path.parent().context("missing parent")?;
        ensure!(parent.starts_with(root), "path_denied: not in workspace");
        let handle = directory_handle(parent)?;
        Ok(Self {
            handle,
            parent: parent.into(),
            name: path.file_name().context("missing filename")?.into(),
        })
    }
    fn verify(&self) -> Result<()> {
        let actual = directory_handle(&self.parent)?.metadata()?;
        let opened = self.handle.metadata()?;
        ensure!(
            actual.dev() == opened.dev() && actual.ino() == opened.ino(),
            "path_denied: directory changed"
        );
        Ok(())
    }
    pub(super) fn original(&self, _remove: bool) -> Result<File> {
        self.verify()?;
        let f = openat(
            &self.handle,
            &self.name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )?;
        let file = File::from(f);
        same(&file, &self.handle, &self.name)?;
        Ok(file)
    }
    pub(super) fn temporary(&self) -> Result<Temp<'_>> {
        self.verify()?;
        let name = OsString::from(format!(".ca-{}.tmp", Uuid::new_v4().simple()));
        let f = openat(
            &self.handle,
            &name,
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW,
            Mode::from_raw_mode(0o600),
        )?;
        Ok(Temp {
            dir: self,
            file: f.into(),
            name,
            keep: false,
        })
    }
    pub(super) fn remove_empty(&self) -> Result<()> {
        self.verify()?;
        unlinkat(&self.handle, &self.name, AtFlags::REMOVEDIR)?;
        self.handle.sync_all()?;
        Ok(())
    }
    pub(super) fn remove(&self, file: &File) -> Result<()> {
        self.verify()?;
        same(file, &self.handle, &self.name)?;
        unlinkat(&self.handle, &self.name, AtFlags::empty())?;
        self.handle.sync_all()?;
        Ok(())
    }
}

pub(super) struct Temp<'a> {
    pub(super) file: File,
    dir: &'a Directory,
    name: OsString,
    keep: bool,
}
impl Temp<'_> {
    pub(super) fn publish(mut self, source: Option<&File>) -> Result<()> {
        self.dir.verify()?;
        let d = &self.dir.handle;
        let out = &self.dir.name;
        same(&self.file, d, &self.name)?;
        if let Some(source) = source {
            // Do not propagate privilege bits from a previously executable file.
            let mode = source.metadata()?.permissions().mode() & 0o777;
            self.file
                .set_permissions(fs::Permissions::from_mode(mode))?;
            same(source, d, out)?;
            renameat(d, &self.name, d, out)?;
        } else {
            // linkat never removes a concurrently created destination.
            linkat(d, &self.name, d, out, AtFlags::empty())?;
            unlinkat(d, &self.name, AtFlags::empty())?;
        }
        self.keep = true;
        self.dir.handle.sync_all()?;
        Ok(())
    }
}
impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if !self.keep && same(&self.file, &self.dir.handle, &self.name).is_ok() {
            let _ = unlinkat(&self.dir.handle, &self.name, AtFlags::empty());
        }
    }
}
