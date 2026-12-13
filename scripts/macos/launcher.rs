//! Finder entry point. The sibling CLI also works on its own.
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

fn selected_project() -> io::Result<Option<PathBuf>> {
    // A fixed AppleScript dialog. The selected path is data, never program text.
    let output = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            r#"try
    set pickedFolder to choose folder with prompt "CodeAgent · 选择要打开的项目文件夹"
    return POSIX path of pickedFolder
on error number -128
    return ""
end try"#,
        ])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            "无法打开项目选择器。可通过终端运行 Contents/MacOS/codeagent。",
        ));
    }
    let mut bytes = output.stdout;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    let dir = PathBuf::from(String::from_utf8(bytes).map_err(io::Error::other)?);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(io::Error::other("所选项目路径无效。"));
    }
    Ok(Some(dir))
}

fn run() -> io::Result<()> {
    let cli = std::env::current_exe()?.with_file_name("codeagent");
    if !cli.symlink_metadata()?.file_type().is_file() {
        return Err(io::Error::other("CodeAgent 应用不完整，请重新解压。"));
    }
    let mut cmd = Command::new(cli);
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check")) {
        cmd.arg("build-info");
    } else {
        let Some(dir) = selected_project()? else {
            return Ok(());
        };
        cmd.current_dir(&dir)
            .arg("-C")
            .arg(dir)
            .args(["desktop", "--view", "setup"]);
    }
    Err(cmd.exec())
}

fn main() {
    if let Err(e) = run() {
        let _ = writeln!(io::stderr(), "{e}");
        std::process::exit(1);
    }
}
