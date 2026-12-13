//! Intersect system and user ceilings. Neither layer grants permissions.
//! Project configuration cannot supply or disable these policies.
use super::{Config, ToolExecution};
use anyhow::{ensure, Context, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, sync::OnceLock};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub version: u8,
    pub max_execution: Option<ToolExecution>,
    pub require_sandbox: bool,
    pub require_approval: bool,
    pub allow_network: bool,
    pub provider_origins: Vec<String>,
    pub deny_paths: Vec<String>,
    pub ask_edits: Vec<String>,
    pub deny_tools: Vec<String>,
    pub ask_tools: Vec<String>,
    pub deny_origins: Vec<String>,
    pub ask_origins: Vec<String>,
    #[serde(skip)]
    blocked: OnceLock<GlobSet>,
    #[serde(skip)]
    ask: OnceLock<GlobSet>,
}
impl PartialEq for Policy {
    fn eq(&self, other: &Self) -> bool {
        serde_json::to_value(self).ok() == serde_json::to_value(other).ok()
    }
}
impl Eq for Policy {}

impl Default for Policy {
    fn default() -> Self {
        Self {
            version: 1,
            max_execution: None,
            require_sandbox: false,
            require_approval: false,
            allow_network: true,
            provider_origins: vec![],
            deny_paths: vec![],
            ask_edits: vec![],
            deny_tools: vec![],
            ask_tools: vec![],
            deny_origins: vec![],
            ask_origins: vec![],
            blocked: OnceLock::new(),
            ask: OnceLock::new(),
        }
    }
}
fn compile(patterns: &[String]) -> Result<GlobSet> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        ensure!(
            !p.is_empty()
                && p.len() <= 1024
                && !p.contains('\\')
                && !p.starts_with('/')
                && !p.split('/').any(|c| c == ".."),
            "invalid policy glob"
        );
        b.add(
            GlobBuilder::new(p)
                .case_insensitive(cfg!(any(windows, target_os = "macos")))
                .literal_separator(true)
                .build()
                .context("invalid policy glob")?,
        );
    }
    Ok(b.build()?)
}
fn match_path(patterns: &[String], compiled: &OnceLock<GlobSet>, name: &Path) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let mut path = std::path::PathBuf::new();
    for part in name.components() {
        match part {
            std::path::Component::Normal(p) => path.push(p),
            std::path::Component::CurDir => {}
            _ => return true,
        }
    }
    let Some(set) = compiled.get() else {
        return true;
    };
    path.ancestors().any(|p| set.is_match(p))
}

impl Policy {
    /// Intersection of trusted ceilings. Never interpret a disjoint allowlist
    /// as the empty (unrestricted) list.
    pub(super) fn intersect(mut self, other: Self) -> Result<Self> {
        self.max_execution = match (self.max_execution, other.max_execution) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (x, y) => x.or(y),
        };
        self.require_sandbox |= other.require_sandbox;
        self.require_approval |= other.require_approval;
        self.allow_network &= other.allow_network;
        if self.provider_origins.is_empty() {
            self.provider_origins = other.provider_origins;
        } else if !other.provider_origins.is_empty() {
            self.provider_origins
                .retain(|v| other.provider_origins.contains(v));
            ensure!(
                !self.provider_origins.is_empty(),
                "policy_denied: trusted provider policies do not overlap"
            );
        }
        self.deny_paths.extend(other.deny_paths);
        self.ask_edits.extend(other.ask_edits);
        self.deny_tools.extend(other.deny_tools);
        self.ask_tools.extend(other.ask_tools);
        self.deny_origins.extend(other.deny_origins);
        self.ask_origins.extend(other.ask_origins);
        self.blocked = OnceLock::from(compile(&self.deny_paths)?);
        self.ask = OnceLock::from(compile(&self.ask_edits)?);
        Ok(self)
    }
    pub(super) fn load(path: &Path) -> Result<Option<Self>> {
        let m = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(
            m.is_file() && !m.is_symlink() && m.len() <= 65536,
            "invalid trusted policy file"
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                m.file_attributes() & 0x400 == 0,
                "policy file must not be redirected"
            );
        }
        let mut p: Policy = toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| anyhow::anyhow!("invalid trusted policy schema"))?;
        ensure!(p.version == 1, "unsupported trusted policy version");
        for list in [
            &p.deny_paths,
            &p.ask_edits,
            &p.deny_origins,
            &p.ask_origins,
            &p.provider_origins,
            &p.deny_tools,
            &p.ask_tools,
        ] {
            ensure!(
                list.len() <= 256
                    && list.iter().all(|v| !v.is_empty()
                        && v.len() <= 1024
                        && !v.chars().any(char::is_control)),
                "invalid policy list"
            );
        }
        for s in p
            .deny_origins
            .iter_mut()
            .chain(&mut p.ask_origins)
            .chain(&mut p.provider_origins)
        {
            let u = url::Url::parse(s).context("invalid policy origin")?;
            ensure!(
                matches!(u.scheme(), "https" | "http")
                    && u.host_str().is_some()
                    && u.path() == "/"
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none(),
                "policy expects HTTP(S) origins"
            );
            *s = u.origin().ascii_serialization();
        }
        p.blocked = OnceLock::from(compile(&p.deny_paths)?);
        p.ask = OnceLock::from(compile(&p.ask_edits)?);
        Ok(Some(p))
    }
    pub fn denied(&self, path: &Path) -> bool {
        match_path(&self.deny_paths, &self.blocked, path)
    }
    pub fn check(&self, path: &Path) -> Result<()> {
        ensure!(
            !self.denied(path),
            "policy_denied: file is excluded by trusted policy"
        );
        Ok(())
    }
    pub fn ask_edit(&self, path: &Path) -> bool {
        match_path(&self.ask_edits, &self.ask, path)
    }
    fn covers(rule: &str, name: &str) -> bool {
        rule == "*"
            || rule == name
            || matches!(
                (rule, name),
                ("edit_file", "edit_files" | "apply_patch")
                    | ("edit_files", "apply_patch")
                    | ("read_skill", "read_skill_resource")
            )
    }
    pub fn tool_denied(&self, name: &str) -> bool {
        self.deny_tools.iter().any(|t| Self::covers(t, name))
    }
    pub fn tool_ask(&self, name: &str) -> bool {
        self.ask_tools.iter().any(|t| Self::covers(t, name))
    }
    pub fn restricted(&self) -> bool {
        !self.deny_paths.is_empty()
            || !self.ask_edits.is_empty()
            || !self.deny_tools.is_empty()
            || !self.ask_tools.is_empty()
            || !self.ask_origins.is_empty()
            || !self.deny_origins.is_empty()
    }
    pub(super) fn apply(&self, c: &mut Config) {
        if self.restricted() {
            // These opaque handlers cannot enforce per-file/tool/origin restrictions.
            c.features.exec = false;
            c.features.mcp = false;
            c.features.hooks = false;
        }
        if c.tools.execution < ToolExecution::WorkspaceWrite {
            c.features.patch = false;
            c.features.exec = false;
            c.features.hooks = false;
            c.features.mcp = false;
            c.features.auto_memory = false;
        }
        if self.tool_denied("read_file") {
            c.features.read = false;
        }
        if self.tool_denied("search_files") && self.tool_denied("list_dir") {
            c.features.search = false;
        }
        if self.tool_denied("recall_memory") {
            c.features.auto_memory = false;
        }
        if self.tool_denied("read_skill") {
            c.features.skills = false;
        }
        if self.tool_denied("delegate_tasks") {
            c.features.subagents = false;
        }
        if self.tool_denied("edit_file") && self.tool_denied("edit_files") {
            c.features.patch = false;
        }
        if self.tool_denied("remember_memory") {
            c.features.auto_memory = false;
        }
        if !self.allow_network {
            c.features.web = false;
            c.features.hooks = false;
            c.features.mcp = false;
            if !c.sandbox.required {
                c.features.exec = false;
            }
        }
    }
}

/// This path is independent of profiles, workspace-level environment files,
/// the selected user directory, and environment variables like PROGRAMDATA.
#[cfg(windows)]
pub(super) fn system_file() -> Result<std::path::PathBuf> {
    use std::{os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::{
        core::w,
        Win32::System::{
            Registry::{
                RegGetValueW, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
                RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
            },
            SystemInformation::GetSystemWindowsDirectoryW,
        },
    };
    // SHGetKnownFolderPath expands %SystemDrive% against the process
    // environment. Sandboxed callers may omit or override it. Use the OS
    // machine setting and expand only the system drive, from the kernel.
    let mut wide = vec![0u16; 32768];
    let mut bytes = (wide.len() * 2) as u32;
    // SAFETY: static NUL terminated names, writable aligned buffer of the
    // specified byte length and a valid in/out length. No key is retained.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\ProfileList"),
            w!("ProgramData"),
            RRF_NOEXPAND | RRF_RT_REG_EXPAND_SZ | RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            wide.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    ensure!(
        result == 0 && bytes >= 4 && bytes.is_multiple_of(2) && bytes as usize <= wide.len() * 2,
        "policy_unavailable: ProgramData machine setting lookup failed ({result})"
    );
    wide.truncate((bytes / 2 - 1) as usize);
    ensure!(
        !wide.contains(&0),
        "policy_unavailable: invalid ProgramData setting"
    );
    let prefix = b"%SystemDrive%";
    if wide.len() > prefix.len()
        && wide
            .iter()
            .zip(prefix)
            .all(|(a, b)| u8::try_from(*a).is_ok_and(|v| v.eq_ignore_ascii_case(b)))
    {
        let mut win = [0u16; 32768];
        // SAFETY: the supplied length is the number of writable UTF-16 code units.
        let n = unsafe { GetSystemWindowsDirectoryW(win.as_mut_ptr(), win.len() as u32) } as usize;
        ensure!(
            n > 2
                && n < win.len()
                && win[1] == u16::from(b':')
                && wide[prefix.len()] == u16::from(b'\\'),
            "policy_unavailable: system drive unavailable"
        );
        wide.splice(..prefix.len(), win[..2].iter().copied());
    }
    let folder = PathBuf::from(std::ffi::OsString::from_wide(&wide));
    ensure!(
        folder.is_absolute() && !wide.contains(&u16::from(b'%')) && folder.is_dir(),
        "policy_unavailable: invalid ProgramData machine setting"
    );
    Ok(folder.join("CodeAgent").join("policy.toml"))
}
#[cfg(unix)]
pub(super) fn system_file() -> Result<std::path::PathBuf> {
    Ok(if cfg!(target_os = "macos") {
        "/Library/Managed Preferences/CodeAgent/policy.toml".into()
    } else {
        "/etc/codeagent/policy.toml".into()
    })
}

#[cfg(test)]
mod ceiling_tests {
    use super::*;
    #[test]
    fn intersection_never_adds_permission() {
        let system = Policy {
            require_sandbox: true,
            require_approval: true,
            allow_network: false,
            max_execution: Some(ToolExecution::ReadOnly),
            provider_origins: vec!["https://a".into(), "https://b".into()],
            deny_paths: vec!["admin/**".into()],
            deny_tools: vec!["read_skill".into()],
            ..Policy::default()
        };
        let user = Policy {
            provider_origins: vec!["https://b".into(), "https://c".into()],
            max_execution: Some(ToolExecution::WorkspaceWrite),
            deny_paths: vec!["private/**".into()],
            ask_tools: vec!["read_file".into()],
            ..Policy::default()
        };
        let final_policy = system.clone().intersect(user).unwrap();
        assert_eq!(final_policy.provider_origins, vec!["https://b"]);
        assert!(
            final_policy.denied(Path::new("admin/x"))
                && final_policy.denied(Path::new("private/x"))
        );
        assert!(
            final_policy.tool_denied("read_skill_resource") && final_policy.tool_ask("read_file")
        );
        assert_eq!(final_policy.max_execution, Some(ToolExecution::ReadOnly));
        assert!(
            final_policy.require_sandbox
                && final_policy.require_approval
                && !final_policy.allow_network
        );
        assert!(system
            .intersect(Policy {
                provider_origins: vec!["https://c".into()],
                ..Policy::default()
            })
            .is_err());
    }
}
