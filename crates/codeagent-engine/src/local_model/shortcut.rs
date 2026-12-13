//! A desktop-only shortcut. No project, edit permission or service secret is
//! stored. A selection never grants consent to run an executable automatically.
use super::*;
use crate::local_state;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub(super) version: u8,
    pub server: PathBuf,
    pub model: PathBuf,
    pub projector: Option<PathBuf>,
    pub device: String,
    pub context: i64,
    #[serde(default, skip_serializing_if = "no_reasoning")]
    pub reasoning_budget: u32,
    pub(super) fingerprint: String,
}

fn no_reasoning(n: &u32) -> bool {
    *n == 0
}

impl Shortcut {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1
                && self.fingerprint.len() == 64
                && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
                && (4096..=131072).contains(&self.context)
                && self.reasoning_budget <= 2048
                && !self.device.is_empty()
                && self.device.len() <= 64
                && self
                    .device
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)),
            "invalid_local_shortcut"
        );
        for path in [&self.server, &self.model]
            .into_iter()
            .chain(self.projector.as_ref())
        {
            ensure!(
                path.is_absolute()
                    && path.to_str().is_some_and(|s| s.len() <= 8192
                        && !s.chars().any(|c| c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))),
                "invalid_local_shortcut"
            );
        }
        Ok(())
    }

    fn path(c: &ResolvedConfig) -> Result<PathBuf> {
        ensure!(
            !c.home.starts_with(&c.cwd),
            "local_shortcut_needs_private_home"
        );
        Ok(crate::prepare_engine_home(&c.home)?.join("local-model.json"))
    }
    pub fn load(c: &ResolvedConfig) -> Result<Option<Self>> {
        if c.home.starts_with(&c.cwd) {
            return Ok(None);
        }
        let Some(root) = crate::existing_engine_home(&c.home)? else {
            return Ok(None);
        };
        let path = root.join("local-model.json");
        local_state::clean_leaf(&path)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let current: Option<Self> = local_state::read(&path)?;
        if let Some(v) = &current {
            v.validate()?;
        }
        Ok(current)
    }
    pub fn forget(&self, c: &ResolvedConfig) -> Result<()> {
        let path = Self::path(c)?;
        let _lock = local_state::lock(path.parent().context("missing home")?, "local-model")?;
        ensure!(
            Self::load(c)?.as_ref() == Some(self),
            "local_shortcut_changed"
        );
        local_state::save(&path, &Option::<Self>::None)
    }
    pub fn matches(&self, options: &Options) -> bool {
        self.server == options.server
            && self.model == options.model
            && self.projector == options.projector
    }
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
}

impl Service {
    pub fn remember(&self, c: &ResolvedConfig, previous: Option<&Shortcut>) -> Result<Shortcut> {
        let path = Shortcut::path(c)?;
        let _lock = local_state::lock(path.parent().context("missing home")?, "local-model")?;
        ensure!(
            Shortcut::load(c)?.as_ref() == previous,
            "local_shortcut_changed"
        );
        ensure!(
            c.local_mode.as_ref().is_some_and(
                |m| m.fingerprint == self.scope.fingerprint && m.port == self.scope.port
            ) && self.child.id().is_some(),
            "local_model_mismatch"
        );
        self.shortcut.validate()?;
        local_state::save(&path, &self.shortcut)?;
        Ok(self.shortcut.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_a_pinned_project_independent_selection() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("state");
        let project = root.path().join("my-project");
        std::fs::create_dir(&project)?;
        let c = ResolvedConfig::load(Some(&home), &project, None)?;
        let runner = root.path().join("llama-server.exe");
        let model = root.path().join("model.gguf");
        std::fs::write(&runner, b"fake-app")?;
        std::fs::write(&model, b"GGUForiginal")?;
        let options = || Options {
            server: runner.canonicalize().unwrap(),
            model: model.canonicalize().unwrap(),
            device: "cpu".into(),
            projector: None,
            context: 8192,
            reasoning_budget: 0,
            edit: true,
        };
        let check = prepare(options(), Some(&home), &project)?;
        assert!(Shortcut::load(&c)?.is_none());
        let path = Shortcut::path(&c)?;
        local_state::save(&path, &check.shortcut)?;
        let saved = Shortcut::load(&c)?.unwrap();
        assert_eq!(saved, check.shortcut);
        assert_eq!(saved.reasoning_budget, 0);
        assert!(!std::fs::read_to_string(&path)?.contains("reasoning_budget"));
        let mut opts = options();
        opts.reasoning_budget = 768;
        let deep = prepare(opts, Some(&home), &project)?;
        let args = &deep.spec.args;
        for pair in [
            ["--reasoning", "on"],
            ["--reasoning-format", "deepseek"],
            ["--reasoning-budget", "768"],
        ] {
            assert!(args.windows(2).any(|entry| entry == pair));
        }
        assert_eq!(deep.shortcut.reasoning_budget, 768);
        assert_eq!(deep.shortcut.fingerprint, saved.fingerprint);
        let mut invalid = options();
        invalid.reasoning_budget = 2049;
        assert!(prepare(invalid, Some(&home), &project).is_err());
        let bytes = std::fs::read_to_string(&path)?;
        assert!(
            !bytes.contains("my-project") && !bytes.contains("edit") && !bytes.contains(&check.key)
        );
        std::fs::write(&model, b"GGUFmodified")?;
        let changed = prepare(options(), Some(&home), &project)?;
        assert!(changed.validate_pin(&saved).is_err());
        local_state::save(&path, &changed.shortcut)?;
        assert!(saved.forget(&c).is_err());
        changed.shortcut.forget(&c)?;
        assert!(Shortcut::load(&c)?.is_none());
        Ok(())
    }
}
