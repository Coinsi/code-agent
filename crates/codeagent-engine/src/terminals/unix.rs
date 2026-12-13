//! PTY connected to the same process owner as ordinary commands. Keeping
//! the owner separate from the controlling terminal lets it detect EOF on
//! a private socket even when the interactive front end is killed.
use super::*;
use crate::executions::{Spec, Tree};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::{AsRawFd, FromRawFd},
};
use tokio::{io::unix::AsyncFd, task::JoinHandle};

fn dimensions(size: TerminalSize) -> libc::winsize {
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}
fn open(size: TerminalSize) -> Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    let mut dims = dimensions(size);
    // SAFETY: Both fd outputs and the size are initialized writable objects.
    // Null name/termios request no name buffer and the platform defaults.
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::addr_of_mut!(dims),
        )
    } < 0
    {
        return Err(io::Error::last_os_error()).context("unable to allocate PTY");
    }
    // SAFETY: successful openpty transferred both new descriptors to us.
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for file in [&master, &slave] {
        // SAFETY: the descriptor remains live throughout fcntl.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    let fd = master.as_raw_fd();
    // SAFETY: Preserve the original master flags and enable non-blocking I/O.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok((master, slave))
}

pub(super) struct Process {
    pub(super) session: Session,
    pub(super) stdout_rx: mpsc::Receiver<Vec<u8>>,
    pub(super) exit_rx: oneshot::Receiver<i32>,
}

pub(super) struct Session {
    tree: Tree,
    master: Arc<AsyncFd<File>>,
    writer: mpsc::Sender<Vec<u8>>,
    read_task: JoinHandle<()>,
    write_task: JoinHandle<()>,
}

impl Session {
    pub(super) fn writer_sender(&self) -> &mpsc::Sender<Vec<u8>> {
        &self.writer
    }
    pub(super) fn terminate(&mut self) {
        self.write_task.abort();
        let _ = self.tree.stop();
    }
    pub(super) fn resize(&self, size: TerminalSize) -> Result<()> {
        let dims = dimensions(size);
        // SAFETY: The live master and a properly sized winsize are passed to ioctl.
        if unsafe {
            libc::ioctl(
                self.master.get_ref().as_raw_fd(),
                libc::TIOCSWINSZ as _,
                &dims,
            )
        } < 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.terminate();
        self.read_task.abort();
    }
}

async fn read(master: Arc<AsyncFd<File>>, tx: mpsc::Sender<Vec<u8>>) -> io::Result<()> {
    let mut buf = vec![0; 16384];
    loop {
        let mut ready = master.readable().await?;
        match ready.try_io(|inner| inner.get_ref().read(&mut buf)) {
            Ok(Ok(0)) => return Ok(()),
            Ok(Ok(n)) => {
                if tx.send(buf[..n].to_vec()).await.is_err() {
                    return Ok(());
                }
            }
            Ok(Err(err)) if err.raw_os_error() == Some(libc::EIO) => return Ok(()),
            Ok(Err(err)) if err.kind() != io::ErrorKind::Interrupted => return Err(err),
            _ => continue,
        }
    }
}
async fn write(master: Arc<AsyncFd<File>>, mut rx: mpsc::Receiver<Vec<u8>>) -> io::Result<()> {
    while let Some(bytes) = rx.recv().await {
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let mut ready = master.writable().await?;
            match ready.try_io(|inner| inner.get_ref().write(rest)) {
                Ok(Ok(0)) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(Ok(n)) => rest = &rest[n..],
                Ok(Err(err)) if err.kind() != io::ErrorKind::Interrupted => return Err(err),
                _ => continue,
            }
        }
    }
    Ok(())
}

pub(super) async fn spawn(c: &ResolvedConfig, spec: &Spec, size: TerminalSize) -> Result<Process> {
    let (master, slave) = open(size)?;
    let master = Arc::new(AsyncFd::new(master)?);
    let (tree, mut child) = Tree::pty(c, spec, slave)?;
    let (stdout_tx, stdout_rx) = mpsc::channel(64);
    let (writer, rx) = mpsc::channel(16);
    let (exit_tx, exit_rx) = oneshot::channel();
    let output = master.clone();
    let input = master.clone();
    let read_task = tokio::spawn(async move {
        let _ = read(output, stdout_tx).await;
    });
    let write_task = tokio::spawn(async move {
        let _ = write(input, rx).await;
    });
    tokio::spawn(async move {
        if let Ok(status) = child.wait().await
            && let Some(code) = status.code()
        {
            let _ = exit_tx.send(code);
        }
    });
    Ok(Process {
        session: Session {
            tree,
            master,
            writer,
            read_task,
            write_task,
        },
        stdout_rx,
        exit_rx,
    })
}
