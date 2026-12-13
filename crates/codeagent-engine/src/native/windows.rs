//! Windows AppContainer shell. Only the scratch copy receives an ACL, never
//! the original project. The profile owner reclaims it when its pipe closes.
use anyhow::{Context, Result, bail, ensure};
use codeagent_config::ResolvedConfig;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        *,
    },
    Storage::FileSystem::CreateDirectoryW,
    System::{
        Com::CoTaskMemFree, JobObjects::*, SystemInformation::GetSystemWindowsDirectoryW,
        Threading::*,
    },
};
// Keep the generated ABI in one declaration. This avoids enabling the full
// isolation catalog on every dependency of windows-sys.
#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateAppContainerProfile(
        name: *const u16,
        display: *const u16,
        desc: *const u16,
        caps: *const SID_AND_ATTRIBUTES,
        count: u32,
        sid: *mut PSID,
    ) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut PSID) -> i32;
    fn GetAppContainerFolderPath(text: *const u16, path: *mut *mut u16) -> i32;
    fn DeleteAppContainerProfile(name: *const u16) -> i32;
}

fn wide(value: impl AsRef<std::ffi::OsStr>) -> Result<Vec<u16>> {
    let mut v: Vec<_> = value.as_ref().encode_wide().collect();
    ensure!(!v.contains(&0), "invalid NUL in sandbox parameter");
    v.push(0);
    Ok(v)
}
fn checked(status: i32) -> Result<()> {
    if status == 0 {
        Err(io::Error::last_os_error().into())
    } else {
        Ok(())
    }
}
pub(super) fn system() -> Result<PathBuf> {
    let mut b = vec![0u16; 32768];
    // SAFETY: buffer size is in UTF16 code units and the returned count excludes the terminator.
    let n = unsafe { GetSystemWindowsDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    ensure!(n > 0 && n < b.len(), "missing Windows system directory");
    let p = PathBuf::from(String::from_utf16(&b[..n])?);
    ensure!(p.is_absolute(), "invalid Windows system directory");
    Ok(p)
}
struct Local(*mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
struct Sid(PSID);
impl Drop for Sid {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.0);
        }
    }
}
fn sid_string(sid: PSID) -> Result<String> {
    let mut buf = null_mut();
    // SAFETY: valid SID from a successful token query or derivation. Win32
    // allocates and terminates the SID string, which is owned until copied.
    unsafe {
        checked(ConvertSidToStringSidW(sid, &mut buf))?;
        let _guard = Local(buf.cast());
        let mut len = 0;
        while *buf.add(len) != 0 {
            len += 1;
        }
        Ok(String::from_utf16(std::slice::from_raw_parts(buf, len))?)
    }
}
fn token(process: HANDLE) -> Result<OwnedHandle> {
    let mut handle = null_mut();
    unsafe {
        checked(OpenProcessToken(process, TOKEN_QUERY, &mut handle))?;
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}
fn query(token: &OwnedHandle, mode: TOKEN_INFORMATION_CLASS) -> Result<Vec<usize>> {
    let mut bytes = 0;
    // SAFETY: allocate an aligned buffer of the requested size. Keep this
    // allocation alive while accessing any SID embedded in the result.
    unsafe {
        GetTokenInformation(token.as_raw_handle(), mode, null_mut(), 0, &mut bytes);
        ensure!(
            (4..=65536).contains(&bytes),
            "token information unavailable"
        );
        let mut buf = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        checked(GetTokenInformation(
            token.as_raw_handle(),
            mode,
            buf.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        ))?;
        Ok(buf)
    }
}

struct BoxId(Sid);
impl BoxId {
    fn derive(name: &str) -> Result<Self> {
        let mut sid = null_mut();
        let hr =
            unsafe { DeriveAppContainerSidFromAppContainerName(wide(name)?.as_ptr(), &mut sid) };
        ensure!(
            hr == 0 && !sid.is_null(),
            "app identity unavailable: HRESULT {hr:#x}"
        );
        Ok(Self(Sid(sid)))
    }
    fn root(&self) -> Result<PathBuf> {
        let mut buf = null_mut();
        let sid = wide(sid_string((self.0).0)?)?;
        // SAFETY: on success the API returns an owned NUL-terminated buffer.
        unsafe {
            let hr = GetAppContainerFolderPath(sid.as_ptr(), &mut buf);
            ensure!(
                hr == 0 && !buf.is_null(),
                "app directory unavailable: HRESULT {hr:#x}"
            );
            let mut n = 0;
            while *buf.add(n) != 0 {
                n += 1;
            }
            let path = String::from_utf16(std::slice::from_raw_parts(buf, n));
            CoTaskMemFree(buf.cast());
            Ok(PathBuf::from(path?))
        }
    }
    fn folder(&self, path: &Path) -> Result<()> {
        let user = query(&token(unsafe { GetCurrentProcess() })?, TokenUser)?;
        let owner = sid_string(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })?;
        let package = sid_string((self.0).0)?;
        let rules = wide(format!(
            "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{owner})(A;OICI;FRFX;;;{package})"
        ))?;
        // SAFETY: allocate a new protected DACL atomically with the directory.
        // A pre-existing path is always an error. Never propagate ACLs into
        // an existing tree, workspace, installed runtime, or product home.
        unsafe {
            let mut sd = null_mut();
            checked(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                1,
                &mut sd,
                null_mut(),
            ))?;
            let _sd = Local(sd);
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            checked(CreateDirectoryW(wide(path)?.as_ptr(), &sa))
                .context("create disposable app directory")?;
        }
        Ok(())
    }
    fn verify(&self, process: &OwnedHandle) -> Result<()> {
        let token = token(process.as_raw_handle())?;
        let is_app = query(&token, TokenIsAppContainer)?;
        ensure!(is_app[0] == 1, "unexpected isolation token");
        let package = query(&token, TokenAppContainerSid)?;
        let actual = unsafe {
            (*package.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer
        };
        ensure!(
            !actual.is_null() && unsafe { EqualSid(actual, (self.0).0) } != 0,
            "sandbox identity mismatch"
        );
        let caps = query(&token, TokenCapabilities)?;
        ensure!(
            unsafe { *caps.as_ptr().cast::<u32>() } == 0,
            "unexpected capability grants"
        );
        Ok(())
    }
}

struct Attributes(Vec<usize>);
impl Attributes {
    fn new(count: u32) -> Result<Self> {
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
            ensure!(
                bytes > 0 && bytes < 1 << 20,
                "invalid process attribute size"
            );
            let mut v = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            checked(InitializeProcThreadAttributeList(
                v.as_mut_ptr().cast(),
                count,
                0,
                &mut bytes,
            ))?;
            Ok(Self(v))
        }
    }
    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
    // Values are stored by reference until this list is deleted.
    unsafe fn set<T>(&mut self, id: u32, value: &T) -> Result<()> {
        unsafe {
            checked(UpdateProcThreadAttribute(
                self.raw(),
                0,
                id as usize,
                std::ptr::from_ref(value).cast(),
                size_of_val(value),
                null_mut(),
                null(),
            ))
        }
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.raw()) }
    }
}
fn job() -> Result<OwnedHandle> {
    unsafe {
        let handle = CreateJobObjectW(null(), null());
        ensure!(!handle.is_null(), "failed to create job");
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        limits.BasicLimitInformation.ActiveProcessLimit = 24;
        limits.JobMemoryLimit = 1024 * 1024 * 1024;
        checked(SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        Ok(job)
    }
}

struct Process {
    job: OwnedHandle,
    process: OwnedHandle,
    out: Option<io::PipeReader>,
    err: Option<io::PipeReader>,
}

impl Process {
    fn spawn(id: &BoxId, cwd: &Path, script: &str, private: &Path) -> Result<Self> {
        let job = job()?;
        let root = system()?;
        let sys = root.join("System32");
        let cmd = sys.join("cmd.exe");
        let executable = wide(&cmd)?;
        // cmd.exe caches the output code page at process startup. Change it
        // inside this private, windowless console before starting the shell
        // that runs the approved command. /U would mix UTF-16 built-ins with
        // UTF-8 output from external programs on the same anonymous pipe.
        let inner = format!(r#""{}" /D /A /V:OFF /S /C"#, cmd.display());
        ensure!(
            inner.encode_utf16().count() + script.encode_utf16().count() + 3 < 8192,
            "invalid_input: AppContainer command exceeds cmd.exe limit"
        );
        // Some restricted tokens cannot open the NUL device on Windows
        // Server. Sink only chcp's status text in the disposable scratch
        // directory. Neither the live project nor the snapshot is touched.
        // The bootstrap is fixed. Expand the script only after the outer
        // shell parsed quotes and operators, so the inner cmd interprets it
        // exactly once. Neither shell can run before the token check below.
        let mut command = wide(format!(
            r#""{}" /D /A /V:ON /S /C ""{}" 65001 >"%TEMP%\codeagent-page.txt" && {inner} "!CODEAGENT_SHELL_INPUT!"""#,
            cmd.display(),
            sys.join("chcp.com").display(),
        ))?;
        let target = cwd.to_path_buf();
        let cwd = wide(cwd)?;
        let mut env = Vec::new();
        for (k, v) in [
            ("APPDATA", private),
            ("CODEAGENT_SANDBOX", &target),
            ("CODEAGENT_SHELL_INPUT", Path::new(script)),
            ("ComSpec", &cmd),
            ("LOCALAPPDATA", private),
            ("PATH", &sys),
            ("SystemRoot", &root),
            ("TEMP", private),
            ("TMP", private),
            ("USERPROFILE", private),
            ("WINDIR", &root),
        ] {
            env.extend(wide(format!("{k}={}", v.display()))?);
        }
        env.push(0);
        let (stdin, w) = io::pipe()?;
        drop(w);
        let (out, o) = io::pipe()?;
        let (err, e) = io::pipe()?;
        let handles = [stdin.as_raw_handle(), o.as_raw_handle(), e.as_raw_handle()];
        let jobs = [job.as_raw_handle()];
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: (id.0).0,
            ..Default::default()
        };
        let mut attrs = Attributes::new(3)?;
        unsafe {
            // SAFETY: jobs, handles and capability data remain in scope
            // through CreateProcessW. The three attributes are not mutated.
            attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
            attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
            attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
            let mut start = STARTUPINFOEXW::default();
            start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            start.StartupInfo.hStdInput = handles[0];
            start.StartupInfo.hStdOutput = handles[1];
            start.StartupInfo.hStdError = handles[2];
            start.lpAttributeList = attrs.raw();
            let mut info = PROCESS_INFORMATION::default();
            // Only the child ends of the three anonymous pipes can cross
            // the boundary. Join the job atomically at creation, and verify
            // the token before any guest instructions can run.
            for h in handles {
                checked(SetHandleInformation(
                    h,
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                ))?
            }
            let status = checked(CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &start.StartupInfo,
                &mut info,
            ));
            drop(attrs);
            drop((stdin, o, e));
            status.context("AppContainer CreateProcessW")?;
            let process = OwnedHandle::from_raw_handle(info.hProcess);
            let thread = OwnedHandle::from_raw_handle(info.hThread);
            let child = Self {
                job,
                process,
                out: Some(out),
                err: Some(err),
            };
            id.verify(&child.process)?;
            ensure!(
                ResumeThread(thread.as_raw_handle()) == 1,
                "failed to resume protected process"
            );
            Ok(child)
        }
    }
    fn poll(&self) -> Result<Option<u32>> {
        unsafe {
            let proc = self.process.as_raw_handle();
            match WaitForSingleObject(proc, 0) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    checked(GetExitCodeProcess(proc, &mut code))?;
                    Ok(Some(code))
                }
                _ => Err(io::Error::last_os_error().into()),
            }
        }
    }
    fn stop(&self) -> Result<()> {
        checked(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })?;
        let start = Instant::now();
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        loop {
            checked(unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    std::ptr::from_mut(&mut info).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                )
            })?;
            if info.ActiveProcesses == 0 {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(2),
                "AppContainer job shutdown timed out"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

// The host supervisor lives outside the command job. Closing the pipe (also
// when the owner is killed) releases only the profile created by this helper.
// Never accept a name, directory, script or PID from a caller for cleanup.
const OWNER: &str = "--codeagent-app-profile-v1";
const PREFIX: &str = "codeagent.temp.";

pub fn dispatch() {
    if std::env::args_os().nth(1).is_none_or(|v| v != OWNER) {
        return;
    }
    if let Err(err) = own_profile() {
        eprintln!("sandbox_unavailable: {err:#}");
        std::process::exit(125);
    }
    std::process::exit(0);
}
fn own_profile() -> Result<()> {
    let label = wide("CodeAgent disposable command")?;
    let identity = format!("{PREFIX}{}", uuid::Uuid::new_v4().simple());
    let name = wide(&identity)?;
    let mut sid = null_mut();
    // No profile reuse. A collision must not take ownership of the other profile.
    let hr = unsafe {
        CreateAppContainerProfile(
            name.as_ptr(),
            label.as_ptr(),
            label.as_ptr(),
            null(),
            0,
            &mut sid,
        )
    };
    ensure!(
        hr == 0,
        "create temporary AppContainer profile: HRESULT {hr:#x}"
    );
    if !sid.is_null() {
        drop(Sid(sid))
    }
    let handshake = (|| -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(identity.as_bytes())?;
        out.flush()?;
        let _ = io::stdin().read(&mut [0u8; 1])?;
        Ok(())
    })();
    let start = Instant::now();
    loop {
        let hr = unsafe { DeleteAppContainerProfile(name.as_ptr()) };
        if hr == 0 {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(5),
            "temporary profile cleanup failed: {hr:#x}"
        );
        std::thread::sleep(Duration::from_millis(80));
    }
    handshake.context("profile pipe closed")
}
struct Owner(std::process::Child);
impl Owner {
    fn create() -> Result<(Self, String)> {
        use std::os::windows::process::CommandExt;
        let root = system()?;
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.env_clear()
            .env("SystemRoot", &root)
            .env("WINDIR", &root)
            .env("PATH", root.join("System32"))
            .current_dir(root.join("System32"));
        for key in ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP"] {
            if let Some(v) = std::env::var_os(key) {
                cmd.env(key, v);
            }
        }
        let mut owner = Self(
            cmd.arg(OWNER)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .context("could not start profile owner")?,
        );
        let mut buf = vec![0u8; PREFIX.len() + 32];
        let mut out = owner.0.stdout.take().context("profile owner pipe")?;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut n = 0;
        while n < buf.len() {
            ensure!(Instant::now() < deadline, "AppContainer profile timeout");
            let Some(bytes) = ready(&out)? else {
                bail!("AppContainer profile creation failed")
            };
            if bytes == 0 {
                std::thread::sleep(Duration::from_millis(12));
                continue;
            }
            let got = out.read(&mut buf[n..])?;
            ensure!(got > 0, "AppContainer handshake failed");
            n += got;
        }
        let name = String::from_utf8(buf)?;
        ensure!(
            name.strip_prefix(PREFIX)
                .is_some_and(|s| s.bytes().all(|x| x.is_ascii_hexdigit())),
            "invalid profile name"
        );
        Ok((owner, name))
    }
    fn close(&mut self) -> Result<()> {
        if self.0.stdin.take().is_none() {
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_secs(7);
        loop {
            if let Some(status) = self.0.try_wait()? {
                ensure!(
                    status.success(),
                    "AppContainer profile could not be removed"
                );
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "profile cleanup still in progress"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

fn ready(pipe: &impl AsRawHandle) -> Result<Option<usize>> {
    use windows_sys::Win32::{
        Foundation::{ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED},
        System::Pipes::PeekNamedPipe,
    };
    let mut n = 0;
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut n,
            null_mut(),
        )
    } != 0
    {
        return Ok(Some(n as usize));
    }
    let e = io::Error::last_os_error();
    if matches!(
        e.raw_os_error().map(|v| v as u32),
        Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)
    ) {
        return Ok(None);
    }
    Err(e.into())
}
#[derive(Default)]
struct Capture {
    bytes: Vec<u8>,
    truncated: bool,
}
impl Capture {
    fn drain(&mut self, pipe: &mut io::PipeReader) -> Result<bool> {
        let mut buf = [0u8; 8192];
        // Yield even on an infinite stream so timeouts and stderr cannot starve.
        for _ in 0..16 {
            let Some(n) = ready(pipe)? else {
                return Ok(true);
            };
            if n == 0 {
                return Ok(false);
            }
            let count = n.min(buf.len());
            let got = pipe.read(&mut buf[..count])?;
            if got == 0 {
                return Ok(true);
            }
            let keep = got.min((32usize << 10).saturating_sub(self.bytes.len()));
            self.bytes.extend_from_slice(&buf[..keep]);
            self.truncated |= keep < got;
        }
        Ok(false)
    }
    fn text(&self) -> String {
        use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
        let data = &self.bytes;
        let raw = if let Ok(s) = std::str::from_utf8(data) {
            s.to_owned()
        } else {
            let mut words = vec![0u16; data.len()];
            let n = unsafe {
                MultiByteToWideChar(
                    CP_OEMCP,
                    0,
                    data.as_ptr(),
                    data.len() as i32,
                    words.as_mut_ptr(),
                    words.len() as i32,
                )
            };
            if n > 0 {
                String::from_utf16_lossy(&words[..n as usize])
            } else {
                String::from_utf8_lossy(data).into_owned()
            }
        };
        crate::terminals::display_text(&raw)
    }
}

// A private snapshot has the same policy and ignore behavior as a visible
// workspace search. Its source list is sorted before binding any approval.
pub(super) struct Snapshot {
    files: std::collections::BTreeMap<PathBuf, Vec<u8>>,
    scope: Value,
}
impl Snapshot {
    fn build(c: &ResolvedConfig) -> Result<Self> {
        crate::container::validate_workspace(&c.cwd, &c.home)?;
        let mut walk = crate::workspace::walk::Files::new(c, &c.cwd, false, &|| Ok(()))?;
        let mut files = std::collections::BTreeMap::new();
        let mut bytes = 0;
        while let Some(path) = walk.next_file()? {
            ensure!(
                files.len() < 4096,
                "snapshot_limit: use ignore rules or choose a smaller project"
            );
            let relative = path.strip_prefix(&c.cwd)?;
            let path = crate::workspace::checked_path(&c.cwd, relative, Some(&c.home))?;
            c.config.policy.check(relative)?;
            let data = crate::workspace::bytes_file(&path, 16 << 20)?;
            bytes += data.len();
            ensure!(
                bytes <= 64 << 20,
                "snapshot_limit: visible files exceed 64 MiB"
            );
            files.insert(relative.to_owned(), data);
        }
        ensure!(
            !walk.truncated,
            "snapshot_limit: workspace listing truncated"
        );
        let versions = files
            .iter()
            .map(|(name, data)| (name, crate::local_state::digest(data)))
            .collect::<Vec<_>>();
        let sha = crate::local_state::digest(&serde_json::to_vec(&versions)?);
        let scope = json!({"backend":"appcontainer","shell":"cmd.exe","project":"read_only_snapshot",
            "visible_files":files.len(),"bytes":bytes,"sha256":sha,"network":false,"write_back":false});
        Ok(Self { files, scope })
    }
    fn stage(&self, to: &Path) -> Result<()> {
        for (name, data) in &self.files {
            let path = to.join(name);
            fs::create_dir_all(path.parent().context("snapshot parent")?)?;
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)?
                .write_all(data)?;
        }
        Ok(())
    }
}

pub(super) fn approval(c: &ResolvedConfig) -> Result<Value> {
    Ok(Snapshot::build(c)?.scope)
}

fn start(script: &str, snapshot: Option<&Snapshot>) -> Result<(Owner, Process)> {
    ensure!(
        !script.contains(['\0', '\r', '\n']),
        "invalid_input: use a single cmd.exe command line"
    );
    ensure!(
        script.encode_utf16().count() <= 8000,
        "invalid_input: AppContainer command exceeds 8000 characters"
    );
    let (owner, name) = Owner::create()?;
    let id = BoxId::derive(&name)?;
    let root = id.root()?;
    let ac = root.canonicalize()?;
    ensure!(
        ac.file_name().is_some_and(|n| n.eq_ignore_ascii_case("AC")),
        "invalid app data path"
    );
    let path = ac.parent().context("missing app profile path")?;
    ensure!(
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&name))
            && !crate::workspace::redirected(&fs::symlink_metadata(&root)?),
        "unexpected app profile directory"
    );
    let private = path
        .parent()
        .and_then(Path::parent)
        .context("invalid profile root")?;
    let work = path.join("Snapshot");
    id.folder(&work)?;
    let _pin = crate::workspace::checked::pin_directory(&work)?;
    if let Some(snapshot) = snapshot {
        snapshot.stage(&work)?
    }
    let child = Process::spawn(
        &id,
        dunce::simplified(&work),
        script,
        dunce::simplified(private),
    )?;
    Ok((owner, child))
}

async fn execute(script: &str, snapshot: Option<&Snapshot>, secs: u64) -> Result<Value> {
    let (mut owner, task) = start(script, snapshot)?;
    // Destruction order matters on cancellation: terminate the job, close
    // command pipes, then signal the profile owner to remove its storage.
    let mut task = task;
    let mut out = task.out.take().context("missing app stdout")?;
    let mut err = task.err.take().context("missing app stderr")?;
    let (mut stdout, mut stderr) = (Capture::default(), Capture::default());
    let deadline = Instant::now() + Duration::from_secs(secs);
    let code = loop {
        if let Some(status) = task.poll()? {
            break status;
        }
        stdout.drain(&mut out)?;
        stderr.drain(&mut err)?;
        ensure!(Instant::now() < deadline, "native sandbox timeout");
        tokio::time::sleep(Duration::from_millis(8)).await;
    };
    task.stop()?;
    drop(task);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let a = stdout.drain(&mut out)?;
        let b = stderr.drain(&mut err)?;
        if a && b {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "AppContainer output handles did not close"
        );
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    drop((out, err));
    owner.close()?;
    Ok(
        json!({"exit":code,"stdout":stdout.text(),"stderr":stderr.text(),
              "truncated":stdout.truncated||stderr.truncated,"scope":snapshot.map(|s|&s.scope)}),
    )
}
pub(super) async fn probe() -> Result<()> {
    let result = execute("echo codeagent-ready", None, 12).await?;
    let matched = result["stdout"]
        .as_str()
        .is_some_and(|s| s.trim() == "codeagent-ready");
    ensure!(
        result["exit"] == 0 && matched,
        "AppContainer readiness check failed (exit {}, stdout matched {matched}, stderr bytes {})",
        result["exit"],
        result["stderr"].as_str().map_or(0, str::len)
    );
    Ok(())
}
pub(super) fn check_snapshot(c: &ResolvedConfig, scope: &Value) -> Result<Snapshot> {
    let snapshot = Snapshot::build(c).context("approval_expired: cannot revalidate workspace")?;
    ensure!(
        scope == &snapshot.scope,
        "approval_expired: workspace changed after sandbox preview"
    );
    Ok(snapshot)
}
pub(super) async fn run(
    c: &ResolvedConfig,
    script: &str,
    checked: Option<Snapshot>,
) -> Result<String> {
    ensure!(
        !c.config.sandbox.network && c.config.sandbox.wsl_distribution.is_none(),
        "appcontainer requires offline mode"
    );
    let snapshot = match checked {
        Some(s) => s,
        None => Snapshot::build(c)?,
    };
    Ok(execute(script, Some(&snapshot), 60).await?.to_string())
}
