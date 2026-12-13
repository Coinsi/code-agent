//! Companion for Windows Explorer. Build with rustc, no package download needed.
//! Never resolve the CLI via a shell or a directory supplied by the project.
#![cfg(windows)]
#![windows_subsystem = "windows"]

use std::os::windows::fs::MetadataExt;
use std::{
    ffi::{OsString, c_void},
    fs,
    io::{self, Read},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, body: *const u16, title: *const u16, flags: u32) -> i32;
}

fn launch(root: &Path, mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let cli = root.join("codeagent.exe");
    let info = fs::symlink_metadata(&cli)
        .map_err(|_| "请先完整解压安装包。没有找到同目录下的 codeagent.exe。")?;
    if !info.is_file()
        || (info.file_attributes() & 0x400) != 0
        || fs::canonicalize(&cli).ok().as_ref() != Some(&cli)
    {
        return Err("请使用安装包中原有的 codeagent.exe。".into());
    }
    let mut cmd = Command::new(&cli);
    cmd.current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    if let Some(path) = args.next() {
        if !Path::new(&path).is_absolute() || !Path::new(&path).is_dir() || args.next().is_some() {
            return Err("可把一个项目文件夹拖到启动图标上，或直接双击启动。".into());
        }
        cmd.arg("-C").arg(path);
    }
    cmd.args(["desktop", "--view", "setup"]);
    let mut child = cmd.spawn().map_err(|e| format!("桌面启动失败\n{e}"))?;
    // Bound the last error message. Drain stderr continuously so the
    // application's own diagnostics can never fill the pipe.
    let mut tail = Vec::<u8>::new();
    if let Some(mut pipe) = child.stderr.take() {
        let mut chunk = [0u8; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if n + tail.len() > 4096 {
                        tail.drain(..n + tail.len() - 4096);
                    }
                    tail.extend_from_slice(&chunk[..n]);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
    let status = child.wait().map_err(|err| err.to_string())?;
    if !status.success() {
        let message: String = String::from_utf8_lossy(&tail)
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\r'))
            .collect();
        return Err(format!(
            "桌面未正常退出。可在终端运行 codeagent.exe doctor 检查配置。\n{status}\n{}",
            message.trim()
        ));
    }
    Ok(())
}
fn main() {
    let outcome = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|err| err.to_string())
        .and_then(|exe| {
            launch(
                exe.parent().ok_or("安装路径不可用")?,
                std::env::args_os().skip(1),
            )
        });
    if let Err(msg) = outcome {
        let title: Vec<u16> = "CodeAgent\0".encode_utf16().collect();
        let body: Vec<u16> = msg.encode_utf16().chain([0]).collect();
        // Both buffers are terminated and live until MessageBoxW returns.
        unsafe { MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), 0x10) };
        std::process::exit(1)
    }
}
