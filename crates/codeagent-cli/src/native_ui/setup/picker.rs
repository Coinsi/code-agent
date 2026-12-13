//! Use a dedicated STA so the native browser never blocks rendering or
//! changes COM initialization on the application's event-loop thread.
use super::{Field, PathBuf, Result, egui};
use std::sync::mpsc;
use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
            FOS_NOCHANGEDIR, FOS_NODEREFERENCELINKS, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
            FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, w},
};

pub(super) fn open(field: Field, ctx: egui::Context) -> mpsc::Receiver<Result<Option<PathBuf>>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(select(field).map_err(Into::into));
        ctx.request_repaint();
    });
    rx
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: created only after a successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() }
    }
}

fn select(field: Field) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: the STA, filters and other arguments outlive Show and all COM
    // objects are released before the matching CoUninitialize.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let _sta = Apartment;
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut flags = dialog.GetOptions()?
            | FOS_FORCEFILESYSTEM
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT
            | FOS_NODEREFERENCELINKS
            | FOS_PATHMUSTEXIST;
        if field == Field::Folder {
            flags |= FOS_PICKFOLDERS;
        } else {
            flags |= FOS_FILEMUSTEXIST;
            let filter = if field == Field::Runner {
                COMDLG_FILTERSPEC {
                    pszName: w!("llama-server.exe"),
                    pszSpec: w!("llama-server.exe"),
                }
            } else {
                COMDLG_FILTERSPEC {
                    pszName: w!("GGUF 模型"),
                    pszSpec: w!("*.gguf"),
                }
            };
            dialog.SetFileTypes(&[filter])?;
        }
        dialog.SetOptions(flags)?;
        dialog.SetTitle(&HSTRING::from(field.title()))?;
        match dialog.Show(None) {
            Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            other => other?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let value = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(PathBuf::from(value?)))
    }
}
