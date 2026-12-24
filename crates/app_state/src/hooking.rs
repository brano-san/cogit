//! Hooks and the preset catalogue: reading them, writing them, running one by hand, and
//! the record of every time somebody went round them.

use crate::{AppState, PresetStatus, RepoId, presets};

impl AppState {
    pub(crate) fn local_hooks(
        &self,
        repo: RepoId,
    ) -> Result<git_engine::HookOverview, git_engine::GitError> {
        self.handle(repo)?.hooks()
    }

    pub(crate) fn local_read_hook(
        &self,
        repo: RepoId,
        name: &str,
    ) -> Result<String, git_engine::GitError> {
        self.handle(repo)?.read_hook(name)
    }

    pub(crate) fn local_write_hook(
        &self,
        repo: RepoId,
        name: &str,
        body: &str,
        expected: Option<&str>,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.save_hook(name, body, expected)
    }

    pub(crate) fn local_set_hook_enabled(
        &self,
        repo: RepoId,
        name: &str,
        enabled: bool,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?.set_hook_enabled(name, enabled)
    }

    /// Wires a versioned hook directory up. Never automatic: a hooks path inside the tree
    /// turns repository content into code that runs on commit (doc/modules/M10-hooks.md).
    pub(crate) fn local_use_hooks_path(
        &self,
        repo: RepoId,
        path: &str,
    ) -> Result<(), git_engine::GitError> {
        let _quiet = self.quiet(repo);
        self.handle(repo)?
            .write_git(&["config", "core.hooksPath", path])
    }

    /// Wiring up a team's hooks is two steps, and the second is the one people forget.
    pub(crate) fn local_adopt_hooks(
        &self,
        repo: RepoId,
        path: &str,
    ) -> Result<(), git_engine::GitError> {
        self.use_hooks_path(repo, path)?;
        self.handle(repo)?.add_eol_rule(path)
    }

    pub(crate) fn local_run_hook(
        &self,
        repo: RepoId,
        name: &str,
        stop: &git_engine::NetworkStop,
    ) -> Result<git_engine::HookRun, git_engine::GitError> {
        self.handle(repo)?.with_stop(stop.clone()).run_hook(name)
    }

    pub(crate) fn local_bypass_log(
        &self,
        repo: RepoId,
    ) -> Result<Vec<git_engine::Bypass>, git_engine::GitError> {
        self.handle(repo)?.bypass_log()
    }

    pub(crate) fn local_commit_template(
        &self,
        repo: RepoId,
    ) -> Result<Option<String>, git_engine::GitError> {
        self.handle(repo)?.message_seed()
    }

    pub(crate) fn local_recent_commits(
        &self,
        repo: RepoId,
        limit: u32,
    ) -> Result<Vec<git_engine::CommitDetails>, git_engine::GitError> {
        self.handle(repo)?.recent_commits(limit as usize)
    }

    /// Where the user's own presets live. Set once at startup from the app config dir.
    pub fn use_preset_dir(&self, dir: std::path::PathBuf) {
        *self.preset_dir.write() = Some(dir);
    }

    /// The catalogue told against one repository: tools resolved and config files checked.
    pub fn presets_for(&self, repo: RepoId) -> Result<Vec<PresetStatus>, git_engine::GitError> {
        let mut all: Vec<(git_engine::Preset, bool)> = git_engine::builtin_presets()
            .into_iter()
            .map(|preset| (preset, false))
            .collect();
        if let Some(dir) = self.preset_dir.read().clone() {
            all.extend(
                presets::user_presets(&dir)
                    .into_iter()
                    .map(|preset| (preset, true)),
            );
        }
        self.preset_statuses(repo, &all)
    }

    pub(crate) fn local_preset_statuses(
        &self,
        repo: RepoId,
        presets: &[(git_engine::Preset, bool)],
    ) -> Result<Vec<PresetStatus>, git_engine::GitError> {
        let root = self.get(repo).ok_or_else(|| crate::not_open(repo))?.root;
        Ok(presets
            .iter()
            .map(|(preset, user)| presets::status_for(preset.clone(), &root, *user))
            .collect())
    }

    /// Saves the hook as it stands now as a preset the user can install elsewhere.
    pub fn export_preset(
        &self,
        repo: RepoId,
        hook: &str,
        id: &str,
        name: &str,
        description: &str,
    ) -> Result<(), git_engine::GitError> {
        if !presets::valid_id(id) {
            return Err(git_engine::GitError::InvalidState(format!(
                "{id} is not a usable preset name"
            )));
        }
        if git_engine::builtin_presets().iter().any(|p| p.id == id) {
            return Err(git_engine::GitError::InvalidState(format!(
                "{id} is the name of a built-in preset"
            )));
        }
        let dir = self.preset_dir()?;
        let script = self.read_hook(repo, hook)?;
        presets::write_preset(&dir, id, name, hook, description, &script).map(drop)
    }

    pub fn remove_preset(&self, id: &str) -> Result<(), git_engine::GitError> {
        if !presets::valid_id(id) || git_engine::builtin_presets().iter().any(|p| p.id == id) {
            return Err(git_engine::GitError::InvalidState(format!(
                "{id} is not a preset of yours"
            )));
        }
        std::fs::remove_file(self.preset_dir()?.join(format!("{id}.toml")))?;
        Ok(())
    }

    fn preset_dir(&self) -> Result<std::path::PathBuf, git_engine::GitError> {
        self.preset_dir.read().clone().ok_or_else(|| {
            git_engine::GitError::InvalidState("no directory for your own presets".into())
        })
    }

    pub fn install_preset(&self, repo: RepoId, id: &str) -> Result<(), git_engine::GitError> {
        let saved = self
            .preset_dir
            .read()
            .clone()
            .map(|dir| presets::user_presets(&dir))
            .unwrap_or_default();
        let preset = git_engine::builtin_presets()
            .into_iter()
            .chain(saved)
            .find(|preset| preset.id == id)
            .ok_or_else(|| {
                git_engine::GitError::InvalidState(format!("there is no preset {id}"))
            })?;
        self.write_hook(repo, &preset.hook, &preset.script, None)
    }
}
