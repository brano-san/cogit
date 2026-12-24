//! Git config files, remote URLs and the health report.

use crate::{AppState, RepoId};
use std::path::PathBuf;

impl AppState {
    /// Resolved here on every call: the frontend names a scope, never a path to write.
    fn config_target(
        &self,
        repo: Option<RepoId>,
        scope: git_engine::ConfigScope,
    ) -> Result<PathBuf, git_engine::GitError> {
        match scope {
            git_engine::ConfigScope::User => git_engine::user_config_path(),
            git_engine::ConfigScope::Repository => {
                let repo = repo.ok_or_else(|| {
                    git_engine::GitError::InvalidState("no repository is open".to_owned())
                })?;
                Ok(self.handle(repo)?.config_path())
            }
        }
    }

    pub fn config_file(
        &self,
        repo: Option<RepoId>,
        scope: git_engine::ConfigScope,
    ) -> Result<git_engine::ConfigFile, git_engine::GitError> {
        if let Some(remote) = repo.and_then(|repo| self.remote(repo)) {
            let request = crate::backend::Request::ConfigFile {
                repo: remote.id(),
                scope,
            };
            return remote.ask(&request, None);
        }
        git_engine::read_config(&self.config_target(repo, scope)?)
    }

    pub fn save_config_file(
        &self,
        repo: Option<RepoId>,
        scope: git_engine::ConfigScope,
        text: &str,
        crlf: bool,
        opened: Option<&str>,
    ) -> Result<(), git_engine::GitError> {
        if let Some(remote) = repo.and_then(|repo| self.remote(repo)) {
            let request = crate::backend::Request::SaveConfigFile {
                repo: remote.id(),
                scope,
                text: text.to_owned(),
                crlf,
                opened: opened.map(str::to_owned),
            };
            return remote.ask(&request, None);
        }
        git_engine::save_config(&self.config_target(repo, scope)?, text, crlf, opened)?;
        if matches!(scope, git_engine::ConfigScope::User) {
            self.handles.forget_all();
        }
        Ok(())
    }

    /// Preferences ▸ Network (F-942): this machine's global config, also for WSL repositories.
    pub fn global_network_settings(
        &self,
    ) -> Result<Vec<git_engine::GlobalSetting>, git_engine::GitError> {
        git_engine::global_network_settings()
    }

    /// Into the journal like any run, with no repository of its own.
    pub fn set_global_network_setting(
        &self,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), git_engine::GitError> {
        git_engine::set_global_setting(key, value, Some(&self.unowned_sink()))?;
        self.handles.forget_all();
        Ok(())
    }

    pub(crate) fn local_remote_url(
        &self,
        repo: RepoId,
        name: &str,
    ) -> Result<Option<String>, git_engine::GitError> {
        Ok(self.handle(repo)?.remote_url(name))
    }

    /// The repository and every submodule below it; 72 ms on a tree of twenty-one.
    pub(crate) fn local_health(
        &self,
        repo: RepoId,
    ) -> Result<Vec<git_engine::HealthFinding>, git_engine::GitError> {
        Ok(self.handle(repo)?.health_report())
    }

    pub(crate) fn local_trust_directory(&self, repo: RepoId) -> Result<(), git_engine::GitError> {
        self.handle(repo)?.trust_directory()?;
        self.handles.forget(repo);
        Ok(())
    }
}

#[test]
fn review_first_global_write_updates_existing_handles() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".gitconfig");
    if std::env::var_os("COGIT_TEST_GLOBAL").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env("COGIT_TEST_GLOBAL", &path)
            .env("GIT_CONFIG_GLOBAL", &path)
            .env("HOME", dir.path())
            .env("USERPROFILE", dir.path())
            .args([
                "--exact",
                "config::review_first_global_write_updates_existing_handles",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    assert_eq!(
        std::env::var_os("GIT_CONFIG_GLOBAL"),
        std::env::var_os("COGIT_TEST_GLOBAL")
    );
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(1, ".gitmodules", "").unwrap();
    let state = AppState::new();
    let repo = state.register(f.path().to_path_buf(), "local".into());
    assert!(!state.checkout_changes_modules(repo, "HEAD~1").unwrap());
    assert_eq!(state.repositories_held(), 1);
    state
        .set_global_network_setting("submodule.recurse", Some("true"))
        .unwrap();
    assert_eq!(state.repositories_held(), 0);
    assert!(state.checkout_changes_modules(repo, "HEAD~1").unwrap());
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn user_config_rejects_non_unicode_discovery() {
    use std::os::unix::ffi::OsStrExt;
    if let Some(path) = std::env::var_os("COGIT_TEST_RAW_GLOBAL") {
        assert_eq!(Some(path), std::env::var_os("GIT_CONFIG_GLOBAL"));
        let state = AppState::new();
        let scope = git_engine::ConfigScope::User;
        assert!(state.config_file(None, scope).is_err());
        assert!(
            state
                .save_config_file(None, scope, "[new]\n", false, None)
                .is_err()
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"cfg\xff"));
    let sibling = dir.path().join("cfg\u{fffd}");
    std::fs::write(&sibling, "[other]\n").unwrap();
    for body in ["", "[user]\nname = Ada\n"] {
        std::fs::write(&path, body).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env("COGIT_TEST_RAW_GLOBAL", &path)
            .env("GIT_CONFIG_GLOBAL", &path)
            .env("HOME", dir.path())
            .args([
                "--exact",
                "config::user_config_rejects_non_unicode_discovery",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "[other]\n");
    }
}
