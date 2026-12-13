//! Validate the opened handle before consuming bytes. Path checks alone leave
//! a check/open window when another program replaces a file or its parent.
use super::*;
use std::fs::File;

/// A rename discarded the snapshot during open. Only state readers may
/// re-attempt a read. Link-count and policy failures are always permanent.
#[derive(Debug)]
pub(crate) struct Replaced;
impl std::fmt::Display for Replaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("path_denied: file changed during open")
    }
}
impl std::error::Error for Replaced {}

#[cfg(unix)]
pub(crate) fn directory_handle(dir: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, open as rust_open, openat};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut current = rust_open(
        if dir.is_absolute() { "/" } else { "." },
        flags,
        Mode::empty(),
    )?;
    for component in dir.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Normal(leaf) => {
                current = openat(&current, leaf, flags, Mode::empty())
                    .context("path_denied: indirect or unavailable parent")?
            }
            _ => bail!("path_denied: directory traversal"),
        }
    }
    Ok(current.into())
}

#[cfg(unix)]
fn open_raw(path: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, openat};
    let dir = directory_handle(path.parent().context("missing parent")?)?;
    let leaf = path.file_name().context("missing filename")?;
    Ok(openat(
        dir,
        leaf,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?
    .into())
}
#[cfg(windows)]
pub(crate) fn pin_directory(dir: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ,
    };
    let handle = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)
        .context("path_denied: could not lock directory")?;
    let info = handle.metadata()?;
    ensure!(
        info.is_dir() && !redirected(&info),
        "path_denied: redirected directory"
    );
    windows_handle(&handle, dir, false)?;
    Ok(handle)
}

#[cfg(windows)]
fn open_raw(path: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    Ok(fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?)
}

pub(crate) fn open(path: &Path, limit: usize) -> Result<File> {
    let before = fs::symlink_metadata(path)?;
    ensure!(
        before.is_file() && !redirected(&before) && before.len() <= limit as u64,
        "invalid_file: expected regular file of at most {limit} bytes"
    );
    let file = open_raw(path)?;
    let actual = file.metadata()?;
    ensure!(
        actual.is_file() && !redirected(&actual) && actual.len() <= limit as u64,
        "invalid_file: replaced or oversized file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            actual.nlink() <= 1 && before.nlink() <= 1,
            "path_denied: hard links are excluded"
        );
        if before.dev() != actual.dev()
            || before.ino() != actual.ino()
            || actual.nlink() == 0
            || before.nlink() == 0
        {
            return Err(Replaced.into());
        }
        if path.is_absolute() {
            ensure!(
                fs::canonicalize(path)? == path,
                "path_denied: indirect file path"
            );
        }
    }
    #[cfg(windows)]
    windows_handle(&file, path, true)?;
    Ok(file)
}

#[cfg(windows)]
pub(crate) fn windows_handle(file: &File, path: &Path, single_link: bool) -> Result<()> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut buf = vec![0u16; 32768];
    // SAFETY: the File owns a live handle and the buffer receives at most
    // its capacity in UTF-16 code units. Only the returned prefix is read.
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    ensure!(
        len > 0 && len < buf.len(),
        "path_denied: cannot verify the opened file"
    );
    let opened = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]));
    let expected = std::path::absolute(path)?;
    ensure!(
        dunce::simplified(&opened)
            .to_string_lossy()
            .eq_ignore_ascii_case(&dunce::simplified(&expected).to_string_lossy()),
        "path_denied: opened file is not the selected path"
    );
    if single_link {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns the handle and info is a writable, correctly sized value.
        ensure!(
            unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0
                && info.nNumberOfLinks == 1,
            "path_denied: hard links are excluded"
        );
    }
    Ok(())
}

pub(crate) fn decode(data: &[u8]) -> Result<(String, &'static str)> {
    let (text, encoding) = if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        ensure!(
            data.len().is_multiple_of(2),
            "invalid_file: odd UTF-16 byte count"
        );
        let le = data[0] == 0xff;
        let words = data[2..].as_chunks::<2>().0.iter().map(|p| {
            if le {
                u16::from_le_bytes(*p)
            } else {
                u16::from_be_bytes(*p)
            }
        });
        let decoded = char::decode_utf16(words)
            .collect::<Result<String, _>>()
            .context("invalid_file: malformed UTF-16")?;
        (decoded, if le { "utf-16le" } else { "utf-16be" })
    } else {
        let bytes = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        ensure!(!bytes.contains(&0), "invalid_file: binary data");
        (
            std::str::from_utf8(bytes)
                .context("invalid_file: expected UTF-8 or UTF-16 with BOM")?
                .to_owned(),
            if bytes.len() != data.len() {
                "utf-8-bom"
            } else {
                "utf-8"
            },
        )
    };
    ensure!(!text.contains('\0'), "invalid_file: binary data");
    Ok((text, encoding))
}
pub(crate) fn encode(text: &str, encoding: &str) -> Result<Vec<u8>> {
    ensure!(!text.contains('\0'), "invalid_file: not a text replacement");
    let mut data = Vec::new();
    match encoding {
        "utf-16le" | "utf-16be" => {
            let le = encoding == "utf-16le";
            for unit in std::iter::once(0xfeff).chain(text.encode_utf16()) {
                let bytes = if le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                data.extend_from_slice(&bytes);
            }
        }
        "utf-8" | "utf-8-bom" => {
            if encoding == "utf-8-bom" {
                data.extend_from_slice(b"\xef\xbb\xbf")
            }
            data.extend_from_slice(text.as_bytes());
        }
        _ => bail!("invalid_file: unsupported encoding"),
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_endianness_bom_and_supplementary_text() {
        for enc in ["utf-8", "utf-8-bom", "utf-16le", "utf-16be"] {
            let text = "alpha中文🧪\r\nβ";
            let data = encode(text, enc).unwrap();
            assert_eq!(decode(&data).unwrap(), (text.into(), enc));
        }
        for bytes in [&[0xfe, 0xff, 1][..], &[0xff, 0xfe, 0, 0xd8], &[0, 1, 2]] {
            assert!(decode(bytes).is_err());
        }
    }
}
