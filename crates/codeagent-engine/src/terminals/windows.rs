use crate::integrations::env;
// Keep the PTY's foreground program and all its descendants in a nested
// non-breakaway job. The upstream ConPTY job preserves descendants after
// normal root exit. This owner closes its own job before exiting instead.
use super::*;
use codex_utils_pty::{ChildFds, JobObject, SpawnedProcess, spawn_pty_process};
use std::{
    os::windows::io::AsRawHandle,
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::{
    JobObjects::AssignProcessToJobObject, Threading::GetCurrentProcess,
};

const FLAG: &str = "--codeagent-terminal-host-v1";

pub fn dispatch() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != FLAG) {
        return;
    }
    let code = run(args).unwrap_or_else(|e| {
        eprintln!("terminal_spawn_failed: {e}");
        125
    });
    std::process::exit(code);
}

unsafe extern "system" fn console_event(event: u32) -> i32 {
    // The foreground application receives Ctrl+C separately. Keep the owner
    // alive to wait for it and retire its job.
    i32::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
}

fn run(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<i32> {
    ensure!(
        std::io::IsTerminal::is_terminal(&std::io::stdin()),
        "expected an attached terminal"
    );
    let program = args.next().context("missing terminal program")?;
    // SAFETY: the handler has static lifetime, does not allocate and only
    // examines the integer event. This process does nothing else before exit.
    ensure!(
        unsafe { SetConsoleCtrlHandler(Some(console_event), 1) } != 0,
        "could not install console control handler"
    );
    let job = JobObject::create_without_breakaway()?;
    // SAFETY: The handle belongs to the newly created private job. Only this
    // single-purpose host process is assigned. The controller is unaffected.
    let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), GetCurrentProcess()) };
    if assigned == 0 {
        return Err(std::io::Error::last_os_error()).context("terminal job assignment failed");
    }
    // The foreground child inherits both jobs before it can execute. Keep the
    // non-inheritable job handle until ExitProcess closes it. Dropping it early
    // would terminate this host itself and lose the actual exit status.
    std::mem::forget(job);
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()?;
    Ok(status.code().unwrap_or(125))
}

pub(super) async fn spawn(
    c: &ResolvedConfig,
    spec: &crate::executions::Spec,
    size: TerminalSize,
) -> Result<SpawnedProcess> {
    let host = std::env::current_exe()?;
    let host = dunce::simplified(&host)
        .to_str()
        .context("terminal host path must be Unicode")?;
    let mut args = vec![FLAG.to_string(), spec.program.clone()];
    if !Path::new(&spec.program).is_absolute()
        && spec.program.eq_ignore_ascii_case("powershell.exe")
        && let Some(system_root) = std::env::var_os("SystemRoot")
    {
        args[1] = Path::new(&system_root)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
            .to_string_lossy()
            .into_owned();
    }
    args.extend(spec.args.iter().cloned());
    spawn_pty_process(
        host,
        &args,
        &c.cwd,
        &env(c),
        &None,
        size,
        ChildFds::Attached(&[]),
    )
    .await
}
