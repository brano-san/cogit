//! Repository warnings; nothing here repairs anything (doc/12-risks.md, R-150).

use crate::gitlink::is_foreign_path;
use crate::{GitError, ModuleProblem, RepoHandle};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HealthIssue {
    /// `configured` is what `core.ignoreCase` says, `actual` what the folder does.
    IgnoreCaseMismatch {
        configured: bool,
        actual: bool,
    },
    DanglingModule {
        target: String,
        foreign: bool,
    },
    DanglingWorktree {
        name: String,
        target: String,
        foreign: bool,
    },
    /// The parent records a commit the submodule's repository does not have.
    MissingModuleCommit {
        commit: String,
    },
    /// Owned by another user and not listed in `safe.directory`: the git CLI refuses it.
    UnsafeDirectory {
        path: String,
    },
    /// `refs/replace/*` swap objects: the history shown is not the one stored.
    ReplacedHistory {
        count: u32,
    },
    /// More loose objects or packs than `gc.auto` / `gc.autoPackLimit` allow.
    HousekeepingDue {
        #[specta(type = specta_typescript::Number)]
        loose: u64,
        #[specta(type = specta_typescript::Number)]
        packs: u64,
        #[specta(type = specta_typescript::Number)]
        pack_bytes: u64,
    },
    NoCommitGraph,
    /// `gc.pid` left by a gc that died: every later auto gc skips.
    StaleGcLock {
        #[specta(type = specta_typescript::Number)]
        hours: u64,
    },
    StaleCommitGraphLock {
        #[specta(type = specta_typescript::Number)]
        minutes: u64,
    },
    SparseCheckout {
        cone: bool,
        patterns: u32,
    },
    /// Files tracked through LFS whose content on disk is still the pointer.
    LfsPointers {
        count: u32,
        installed: bool,
        sample: Vec<String>,
    },
    NormalizationTwins {
        paths: Vec<String>,
    },
    PrecomposeUnicodeOff,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HealthFinding {
    /// Path from the repository that was checked; empty for that repository itself.
    pub module: String,
    pub issue: HealthIssue,
}

/// Tried, not assumed: WSL folders and case-sensitive NTFS directories exist. A name already
/// there is looked up in the other case, so nothing is written: a probe file was a change in
/// the folder, and in a submodule cloned in place, a reload of the parent (R-591). Only an
/// empty folder gets a probe file.
pub fn case_sensitive(dir: &Path) -> std::io::Result<bool> {
    let mut names = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.file_name());
    while let Some(name) = names.next() {
        let Ok(name) = name.into_string() else {
            continue;
        };
        let flipped: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect();
        if flipped == name {
            continue;
        }
        if names.any(|other| other == flipped.as_str()) {
            return Ok(true);
        }
        return match std::fs::symlink_metadata(dir.join(&flipped)) {
            Ok(_) => Ok(false),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(err) => Err(err),
        };
    }
    let name = format!("cogit-case-probe-{}", std::process::id());
    let lower = dir.join(&name);
    std::fs::write(&lower, b"")?;
    let other = dir.join(name.to_uppercase());
    let sensitive = !other.exists();
    std::fs::remove_file(&lower)?;
    Ok(sensitive)
}

impl RepoHandle {
    /// Owned by another user and not in `safe.directory`: every git command refuses here
    /// ("detected dubious ownership"). gix reads it all the same; the health check says why
    /// and offers to trust it (`UnsafeDirectory`).
    #[must_use]
    pub fn git_refuses(&self) -> bool {
        self.repo.git_dir_trust() == gix::sec::Trust::Reduced
    }

    pub fn trust_directory(&self) -> crate::Result<()> {
        static TRUST: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = TRUST
            .lock()
            .map_err(|err| GitError::Internal(err.to_string()))?;
        let path = crate::slash_path(self.root());
        if !self.root().is_absolute() || Path::new(&path) != self.root() || path.ends_with("/*") {
            return Err(GitError::InvalidState(format!(
                "Cannot safely represent {} as a single safe.directory entry",
                self.root().display()
            )));
        }
        let config = gix::config::File::from_globals().map_err(|err| {
            GitError::InvalidState(format!("Cannot read Git configuration: {err}"))
        })?;
        if config
            .strings("safe.directory")
            .unwrap_or_default()
            .iter()
            .rev()
            .take_while(|value| !value.is_empty())
            .any(|value| value == path.as_bytes() || value == b"*")
        {
            return Ok(());
        }
        self.write_git(&["config", "--global", "--add", "safe.directory", &path])?;
        Ok(())
    }

    #[must_use]
    pub fn health_report(&self) -> Vec<HealthFinding> {
        let mut found = Vec::new();
        self.collect_health("", 0, &mut found);
        found
    }

    fn collect_health(&self, prefix: &str, depth: usize, found: &mut Vec<HealthFinding>) {
        for issue in self.own_health() {
            found.push(HealthFinding {
                module: prefix.to_owned(),
                issue,
            });
        }
        if depth >= MAX_DEPTH {
            return;
        }

        let Ok(modules) = self.module_links() else {
            return;
        };
        for (path, recorded) in modules {
            let opened = RepoHandle::open_exact(&self.root().join(&path));
            let key = if prefix.is_empty() {
                path
            } else {
                format!("{prefix}/{path}")
            };
            match opened {
                Ok(inner) => {
                    if !recorded.is_empty()
                        && let Ok(crate::Head::Branch { oid, .. } | crate::Head::Detached { oid }) =
                            inner.head()
                        && oid != recorded
                        && inner.module_position(&oid, &recorded).0
                            == crate::SubmoduleState::Unknown
                    {
                        found.push(HealthFinding {
                            module: key.clone(),
                            issue: HealthIssue::MissingModuleCommit { commit: recorded },
                        });
                    }
                    inner.collect_health(&key, depth + 1, found);
                }
                Err(GitError::ModuleUnavailable(ModuleProblem::DanglingGitFile {
                    target,
                    foreign,
                    ..
                })) => found.push(HealthFinding {
                    module: key,
                    issue: HealthIssue::DanglingModule { target, foreign },
                }),
                // Not checked out is a state, not a fault; the tree already says so.
                Err(_) => {}
            }
        }
    }

    fn own_health(&self) -> Vec<HealthIssue> {
        let mut issues = Vec::new();
        if self.repo.git_dir_trust() == gix::sec::Trust::Reduced {
            issues.push(HealthIssue::UnsafeDirectory {
                path: crate::slash_path(self.root()),
            });
        }
        if let Some(issue) = self.ignore_case_issue() {
            issues.push(issue);
        }
        let replaced = self
            .repo
            .references()
            .ok()
            .and_then(|platform| platform.prefixed("refs/replace/").ok().map(Iterator::count))
            .unwrap_or(0);
        if replaced > 0 {
            issues.push(HealthIssue::ReplacedHistory {
                count: u32::try_from(replaced).unwrap_or(u32::MAX),
            });
        }
        issues.extend(self.worktree_issues());
        issues.extend(self.housekeeping_issues());
        issues
    }

    fn ignore_case_issue(&self) -> Option<HealthIssue> {
        let configured = self
            .repo
            .config_snapshot()
            .boolean("core.ignoreCase")
            .unwrap_or(false);
        let actual = match case_sensitive(self.repo.git_dir()) {
            Ok(sensitive) => !sensitive,
            Err(err) => {
                tracing::warn!(error = %err, context = "case probe", "cannot probe the file system");
                return None;
            }
        };
        (configured != actual).then_some(HealthIssue::IgnoreCaseMismatch { configured, actual })
    }

    fn worktree_issues(&self) -> Vec<HealthIssue> {
        let Ok(entries) = std::fs::read_dir(self.repo.common_dir().join("worktrees")) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let admin = entry.path();
                let target = std::fs::read_to_string(admin.join("gitdir")).ok()?;
                let target = target.trim();
                // Relative to the admin entry with `worktree.useRelativePaths`; `join` keeps an
                // absolute one as it is.
                (!admin.join(target).exists()).then(|| HealthIssue::DanglingWorktree {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    foreign: is_foreign_path(target),
                    target: target.to_owned(),
                })
            })
            .collect()
    }
}

#[test]
fn reduced_trust_is_rechecked_against_protected_config() {
    let Some(config) = std::env::var_os("COGIT_TEST_REDUCED") else {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join(".gitconfig");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env("COGIT_TEST_REDUCED", &config)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .args([
                "--exact",
                "health::reduced_trust_is_rechecked_against_protected_config",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    assert_eq!(std::env::var_os("GIT_CONFIG_GLOBAL"), Some(config.clone()));
    let f = test_fixtures::linear(1).unwrap();
    let path = crate::slash_path(f.path());
    f.git(&["config", "safe.directory", &path]).unwrap();
    let open = || {
        let mut opts = crate::repo::env_free().with_trust(gix::sec::Trust::Reduced);
        // `env_free` ignores GIT_CONFIG_NOSYSTEM; CI images trust `*` system-wide.
        opts.permissions.config.system = false;
        opts.permissions.config.git_binary = false;
        RepoHandle::from_repo(gix::open_opts(f.path(), opts).unwrap())
    };
    let refused = |handle: &RepoHandle| {
        handle.health_report().iter().any(|finding| {
            matches!(&finding.issue, HealthIssue::UnsafeDirectory { path: p } if p == &path)
        })
    };
    let handle = open();
    assert!(refused(&handle));
    handle.trust_directory().unwrap();
    assert!(!refused(&open()));
    handle.trust_directory().unwrap();
    assert_eq!(
        std::fs::read_to_string(config)
            .unwrap()
            .matches(&path)
            .count(),
        1
    );
}
