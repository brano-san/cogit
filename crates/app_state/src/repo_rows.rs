//! Rows of the Repositories list not on screen, by folder: a closed one has no `RepoId`.

use git_engine::{GitError, RepoHandle, Submodule};
use std::path::Path;

/// `parent` is a key from the top, `""` for the top (R-352).
pub fn submodule_outline(root: &Path, parent: &str) -> Result<Vec<Submodule>, GitError> {
    let handle = if parent.is_empty() {
        RepoHandle::open_root(root)?
    } else {
        RepoHandle::open_exact(&root.join(parent))?
    };
    handle.submodule_outline()
}

#[must_use]
pub fn pulse(root: &Path) -> git_engine::RepoPulse {
    git_engine::pulse(root)
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct RowSample {
    #[serde(flatten)]
    pub(crate) pulse: git_engine::RepoPulse,
    #[serde(default)]
    pub(crate) state: Option<git_engine::RepoState>,
}

pub(crate) fn sample(root: &Path) -> RowSample {
    match RepoHandle::open_root(root) {
        Ok(handle) => RowSample {
            pulse: handle.row_pulse(),
            state: handle.state().ok(),
        },
        Err(err) => {
            tracing::debug!(error = ?err, context = "pulse of missing repository");
            RowSample {
                pulse: git_engine::RepoPulse {
                    missing: true,
                    ..Default::default()
                },
                state: None,
            }
        }
    }
}

impl crate::AppState {
    /// Asks the server, writes nothing; a failure is logged and means "unknown" (R-354).
    /// Sends what is stored for the host, never asks (F-082).
    pub fn pull_probe(&self, root: &Path) -> Result<Option<bool>, GitError> {
        if self.exiting() {
            return Ok(None);
        }
        let (open, turn) = self.probe_turn(root);
        if self.exiting() {
            return Ok(None);
        }
        // Cancel in the footer stops it, here or in the agent (R-946), and so does a close:
        // registered before the look below, so one asked for in between is not missed.
        let run = self.network_stop(turn.operation);
        if let Some(repo) = open {
            if self.get(repo).is_none() {
                return Err(crate::not_open(repo));
            }
            if self.is_closing(repo) {
                return Ok(None);
            }
        }
        let _quiet = open.map(|repo| self.quiet_briefly(repo));
        self.pull_probe_until(root, Some(&run.token()))
    }

    /// `pull_probe` without a turn of the lane: the agent's side of it, `stop` its call's.
    pub(crate) fn pull_probe_until(
        &self,
        root: &Path,
        stop: Option<&git_engine::NetworkStop>,
    ) -> Result<Option<bool>, GitError> {
        let probed = self
            .on_host_of_until(root, stop, |root| crate::backend::Request::PullProbe {
                root,
            })
            .unwrap_or_else(|| {
                RepoHandle::open_root(root)
                    .and_then(|handle| handle.pull_probe_until(self.stored(), stop))
            });
        // What git answered the runner wrote already, whole.
        if let Err(err) = &probed
            && !matches!(err, GitError::Command(_))
        {
            tracing::warn!(root = %root.display(), error = %err, "pull probe failed");
        }
        probed
    }

    pub fn submodule_outline(&self, root: &Path, parent: &str) -> Result<Vec<Submodule>, GitError> {
        let modules = self
            .on_host_of(root, |root| crate::backend::Request::SubmoduleOutline {
                root,
                parent: parent.to_owned(),
            })
            .unwrap_or_else(|| submodule_outline(root, parent))?;
        Ok(module_paths(root, parent, modules))
    }

    pub(crate) fn pulse_of(&self, root: &Path, repo: Option<crate::RepoId>) -> RowSample {
        let request = |root| crate::backend::Request::Pulse { root };
        let result = if let Some(remote) = repo.and_then(|id| self.remote(id)) {
            Some(remote.ask(&request(remote.host().agent_path(root)), None))
        } else {
            self.on_host_of(root, request)
        };
        match result {
            Some(Ok(sample)) => sample,
            Some(Err(err)) => {
                tracing::error!(error = ?err, context = "pulse in the agent");
                RowSample::default()
            }
            None if repo.is_some() => sample(root),
            None => RowSample {
                pulse: pulse(root),
                state: None,
            },
        }
    }
}

pub fn list_submodules(
    state: &crate::AppState,
    repo: crate::RepoId,
    parent: &str,
) -> Result<Vec<Submodule>, GitError> {
    let root = state.root_of(repo)?;
    Ok(module_paths(
        &root,
        parent,
        state.submodules_under(repo, parent)?,
    ))
}

fn module_paths(root: &Path, parent: &str, mut modules: Vec<Submodule>) -> Vec<Submodule> {
    let owner = crate::location::RepoLocation::of(root);
    for module in &mut modules {
        use crate::location::RepoLocation;
        let backslash = parent.contains('\\') || module.path.contains('\\');
        module.desktop_root = match (&owner, backslash) {
            (RepoLocation::Local, true) | (RepoLocation::Wsl { .. }, false) => {
                let base = git_engine::native_path(root);
                let base = base.trim_end_matches('/');
                let path = &module.path;
                Some(if parent.is_empty() {
                    format!("{base}/{path}")
                } else {
                    format!("{base}/{parent}/{path}")
                })
            }
            _ => owner.module_url(parent, &module.path),
        };
    }
    modules
}

#[test]
fn only_wsl_loses_backslash_module_probes() {
    let f = test_fixtures::with_submodule().unwrap();
    let mut module = submodule_outline(f.path(), "").unwrap().remove(0);
    module.path = r"a\b".into();
    let project = |root: &str| {
        module_paths(Path::new(root), "", vec![module.clone()])
            .remove(0)
            .desktop_root
    };
    assert_eq!(project("//wsl$/Ubuntu/p"), None);
    assert_eq!(project("ssh://box/p").as_deref(), Some("ssh://box/p/a%5Cb"));
    assert_eq!(project("/p").as_deref(), Some(r"/p/a\b"));
}
