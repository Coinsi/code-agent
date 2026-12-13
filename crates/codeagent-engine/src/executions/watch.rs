//! Own an ordinary Unix command's process group across a crash of the
//! interactive client. This is lifecycle management, not a security boundary.
//! An intentional daemon can leave its group and needs an OS sandbox.
use super::{Spec, Tree};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        io::{AsRawFd, FromRawFd, RawFd},
        net::UnixStream,
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::process::Child;

static REGISTERED: AtomicBool = AtomicBool::new(false);
const FLAG: &str = "--codeagent-process-watch-v1";

/// Called by the CLI before initializing threads, logging or the async runtime.
pub fn dispatch() {
    REGISTERED.store(true, Ordering::Release);
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != FLAG) {
        return;
    }
    let code = match watch() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("process_watch_failed: {e}");
            125
        }
    };
    std::process::exit(code);
}

pub(super) fn spawn(
    dir: &Path,
    spec: &Spec,
    env: std::collections::HashMap<String, String>,
    slave: Option<fs::File>,
) -> Result<(Tree, Child)> {
    ensure!(
        REGISTERED.load(Ordering::Acquire),
        "process owner helper has not been initialized"
    );
    let (mut owner, watcher) = UnixStream::pair()?;
    owner.set_read_timeout(Some(Duration::from_secs(15)))?;
    owner.set_write_timeout(Some(Duration::from_secs(15)))?;
    let fd = watcher.as_raw_fd();
    ensure!(fd > 2, "invalid owner channel");
    let mut cmd = tokio::process::Command::new(std::env::current_exe()?);
    cmd.current_dir(dir)
        .env_clear()
        .envs(env)
        .args([FLAG, &std::process::id().to_string(), &fd.to_string()])
        .kill_on_drop(false);
    let pty = slave.is_some();
    if let Some(terminal) = slave {
        cmd.stdin(terminal.try_clone()?)
            .stdout(terminal.try_clone()?)
            .stderr(terminal);
    } else {
        cmd.stdin(if spec.input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    }
    // SAFETY: Only async-signal-safe operations in this callback. The live peer
    // fd is owned through spawn and its flags change only in the child.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() == -1 || libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let data = serde_json::to_vec(&(&spec.program, &spec.args, pty))?;
    ensure!(data.len() <= 512 << 10, "command payload too large");
    let child = cmd.spawn().context("could not launch process owner")?;
    drop(watcher);
    owner.write_all(&(data.len() as u32).to_le_bytes())?;
    owner.write_all(&data)?;
    let mut ack = [0; 5];
    owner
        .read_exact(&mut ack)
        .context("process owner did not confirm launch")?;
    if ack[0] != 1 {
        bail!(
            "process_spawn_failed: {}",
            io::Error::from_raw_os_error(i32::from_le_bytes([ack[1], ack[2], ack[3], ack[4]]))
        );
    }
    owner.set_read_timeout(Some(Duration::from_secs(3)))?;
    Ok((
        Tree {
            owner,
            ended: false,
        },
        child,
    ))
}

pub(super) fn stop(owner: &mut UnixStream) -> Result<()> {
    // The reader replies after it has signalled the command group. It can
    // already have sent the receipt and closed its end on normal completion.
    let _ = owner.shutdown(std::net::Shutdown::Write);
    let mut ack = [0; 1];
    owner
        .read_exact(&mut ack)
        .context("shutdown_unconfirmed: process owner lost")?;
    ensure!(ack == [2], "shutdown_unconfirmed: group cleanup failed");
    Ok(())
}

fn peer(fd: RawFd, parent: u32) -> Result<UnixStream> {
    // SAFETY: getppid returns a value and dereferences no pointers.
    ensure!(
        parent > 0 && unsafe { libc::getppid() } as u32 == parent && fd > 2,
        "missing owner process"
    );
    // SAFETY: Duplicate the descriptor first. It can be invalid on manual
    // invocation, so never claim ownership of the handle supplied by the user.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    ensure!(copy != -1, "invalid owner descriptor");
    // SAFETY: copy is a new descriptor owned solely by this call.
    let socket = unsafe { UnixStream::from_raw_fd(copy) };
    socket.peer_addr().context("missing owner socket")?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let parent_file = fs::metadata(format!("/proc/{parent}/exe"))?;
        let file = fs::metadata("/proc/self/exe")?;
        ensure!(
            file.dev() == parent_file.dev() && file.ino() == parent_file.ino(),
            "invalid owner executable"
        );
    }
    // Descriptors are closed only in the freshly exec'ed, single-threaded
    // helper. No inherited handles other than stdio pass to the command.
    let entries = fs::read_dir(if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    })?;
    for entry in entries {
        let Ok(n) = entry?.file_name().to_string_lossy().parse::<RawFd>() else {
            continue;
        };
        if n > 2 {
            // SAFETY: fcntl sets per-descriptor flags without dereferencing memory.
            let rc = unsafe { libc::fcntl(n, libc::F_SETFD, libc::FD_CLOEXEC) };
            if rc < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EBADF) {
                return Err(io::Error::last_os_error().into());
            }
        }
    }
    Ok(socket)
}

// Darwin keeps a dead group leader visible to proc_listpgrppids until wait,
// yet excludes zombies when signalling a group. kill(-pid, SIGKILL) can then
// return EPERM. Accept that result only while waitid has reserved *our* exited
// leader and the kernel confirms there is no second member. A failed query,
// a running command, or a group with a descendant must never pass this test.
#[cfg(target_os = "macos")]
fn exited_leader_only(pid: libc::pid_t) -> bool {
    let mut members = [0 as libc::pid_t; 2];
    // SAFETY: libproc takes the buffer length in bytes and returns the number
    // of PIDs. The buffer has space for two, enough to reject a larger group.
    let count = unsafe {
        libc::proc_listpgrppids(
            pid,
            members.as_mut_ptr().cast(),
            std::mem::size_of_val(&members) as libc::c_int,
        )
    };
    count == 1 && members[0] == pid
}

fn watch() -> Result<i32> {
    let mut args = std::env::args().skip(2);
    let parent = args.next().context("missing owner")?.parse()?;
    let mut socket = peer(args.next().context("missing socket")?.parse()?, parent)?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut size = [0; 4];
    socket.read_exact(&mut size)?;
    let len = u32::from_le_bytes(size) as usize;
    ensure!(len <= 512 << 10, "command payload too large");
    let mut data = vec![0; len];
    socket.read_exact(&mut data)?;
    let (program, argv, pty): (String, Vec<String>, bool) = serde_json::from_slice(&data)?;
    if pty {
        setup_terminal_owner()?;
    }
    let mut cmd = Command::new(program);
    cmd.args(argv);
    // SAFETY: Only establish a separate session, set the controlling terminal
    // when requested and restore standard signal handlers before exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if pty {
                if libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                for signo in [
                    libc::SIGHUP,
                    libc::SIGINT,
                    libc::SIGTERM,
                    libc::SIGQUIT,
                    libc::SIGCHLD,
                    libc::SIGPIPE,
                ] {
                    libc::signal(signo, libc::SIG_DFL);
                }
            }
            Ok(())
        });
    }
    if disconnected(&socket, 0)? {
        return Ok(125);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            let mut ack = [0; 5];
            ack[1..].copy_from_slice(&err.raw_os_error().unwrap_or(libc::EINVAL).to_le_bytes());
            socket.write_all(&ack)?;
            return Ok(125);
        }
    };
    let pid = child.id() as libc::pid_t;
    // Keep the group leader unreaped until all signals have been sent, so no
    // unrelated process can acquire the same PID between observation and kill.
    let watched = (|| -> Result<bool> {
        socket.write_all(&[1, 0, 0, 0, 0])?;
        loop {
            // SAFETY: no pointers inside a zeroed siginfo_t are dereferenced.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: the supplied pid belongs to our direct child, info is writable.
            let n = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as _,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err.into());
            }
            // SAFETY: waitid succeeded, WNOHANG leaves si_pid zero when idle.
            if unsafe { info.si_pid() } == pid {
                return Ok(true);
            }
            if disconnected(&socket, 40)? {
                return Ok(false);
            }
        }
    })();
    // SAFETY: child created a new session and its PID is reserved by waitid.
    let sent = unsafe { libc::kill(-pid, libc::SIGKILL) };
    let errno = (sent != 0)
        .then(io::Error::last_os_error)
        .and_then(|e| e.raw_os_error());
    let stopped = sent == 0 || errno == Some(libc::ESRCH);
    #[cfg(target_os = "macos")]
    let stopped = stopped
        || (errno == Some(libc::EPERM) && matches!(watched, Ok(true)) && exited_leader_only(pid));
    if !stopped {
        let _ = child.kill();
    }
    let status = child.wait()?;
    #[cfg(target_os = "linux")]
    let stopped = (!pty || reap_terminal_children()) && stopped;
    let _ = socket.write_all(&[if stopped { 2 } else { 3 }]);
    watched?;
    ensure!(stopped, "command group could not be stopped");
    Ok(status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

fn disconnected(socket: &UnixStream, timeout: i32) -> Result<bool> {
    let mut f = libc::pollfd {
        fd: socket.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: f is one valid entry, owned for the duration of poll.
    let n = unsafe { libc::poll(&mut f, 1, timeout) };
    if n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
        return Err(io::Error::last_os_error().into());
    }
    Ok(n > 0)
}

fn setup_terminal_owner() -> Result<()> {
    // This helper has no other workload. Interactive shells may launch foreground
    // and background jobs in their own groups. Linux re-parents them here when
    // the owning shell exits, so cleanup never relies on a persisted PID.
    #[cfg(target_os = "linux")]
    {
        // SAFETY: no pointer arguments and this flag affects only the owner.
        if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn reap_terminal_children() -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let pid = std::process::id();
    while std::time::Instant::now() < deadline {
        // SAFETY: the single-threaded owner has reaped its command, has no
        // unrelated children and is the only process that can reap the rest.
        let status = unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) };
        if status > 0 {
            continue;
        }
        if status < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return err.raw_os_error() == Some(libc::ECHILD);
        }
        // The children file may be incomplete as tasks exit. Recheck with
        // waitpid until ECHILD. A direct child cannot be reused until reaped.
        let Ok(list) = fs::read_to_string(format!("/proc/self/task/{pid}/children")) else {
            return false;
        };
        for child in list
            .split_whitespace()
            .filter_map(|s| s.parse::<libc::pid_t>().ok())
            .filter(|p| *p > 1)
        {
            // SAFETY: read from this helper's own child list with no concurrent reaper.
            unsafe {
                libc::kill(child, libc::SIGKILL);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}
