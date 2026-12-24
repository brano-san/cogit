use crate::{GitError, RepoHandle, Result};
use gix::config::Source;

/// What Repository ▸ Settings offers, in order; `cogit.*` keys are Cogit's own, git ignores them.
pub const REPO_SETTING_KEYS: &[&str] = &[
    "user.name",
    "user.email",
    "pull.rebase",
    "fetch.prune",
    "fetch.recurseSubmodules",
    "submodule.recurse",
    "cogit.initNewSubmodules",
    "push.default",
    "push.autoSetupRemote",
    "push.followTags",
    "cogit.hostingProvider",
    "commit.gpgSign",
    "tag.gpgSign",
    "user.signingKey",
    "gpg.format",
    "gpg.program",
    "push.recurseSubmodules",
    "i18n.commitEncoding",
    "i18n.logOutputEncoding",
    "rerere.enabled",
    "rerere.autoUpdate",
    "rebase.updateRefs",
    "http.proxy",
    "http.sslVerify",
    "http.sslCAInfo",
    "http.sslCert",
    "http.sslKey",
    "cogit.tagGroupSeparator",
    "cogit.tagGroupPatterns",
    "cogit.tagSinglePatterns",
    "cogit.textEncoding",
    "cogit.commitPrefixPattern",
    "cogit.commitPrefixTemplate",
    "cogit.issuePattern",
    "cogit.issueUrl",
];

/// Where issue numbers in messages link to (F-953): `bugtraq.*`, as TortoiseGit names them.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub struct IssueTracker {
    /// `cogit`, `config` or `.tgitconfig`.
    pub origin: String,
    /// With `%BUGID%` where the issue's id goes.
    pub url: Option<String>,
    /// One regular expression, or two on separate lines (TortoiseGit's form).
    pub log_regex: Option<String>,
    /// `bugtraq.message`, e.g. `Issue: %BUGID%`: how ids are found when there is no regex.
    pub message: Option<String>,
}

impl IssueTracker {
    fn read(
        origin: &str,
        value: impl Fn(&str) -> Option<String>,
        (url, regex, message): (&str, &str, Option<&str>),
    ) -> Option<Self> {
        let found = Self {
            origin: origin.to_owned(),
            url: value(url),
            log_regex: value(regex),
            message: message.and_then(&value),
        };
        (found.url.is_some() || found.log_regex.is_some() || found.message.is_some())
            .then_some(found)
    }
}

const BUGTRAQ: (&str, &str, Option<&str>) =
    ("bugtraq.url", "bugtraq.logregex", Some("bugtraq.message"));

/// TortoiseGit's file in the working tree, read like a git config file without includes.
pub const TGITCONFIG: &str = ".tgitconfig";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoSetting {
    pub key: String,
    /// Set in this repository's config (`.git/config`, or `config.worktree`).
    pub local: Option<String>,
    /// What applies when `local` is unset: the user's and the system's config.
    pub inherited: Option<String>,
    /// Where the value in effect comes from, as `git config --show-scope --show-origin`
    /// names it: `global` and `file:C:/Users/me/.gitconfig`, or an `includeIf` file.
    pub scope: Option<String>,
    pub origin: Option<String>,
}

/// `-z --show-scope --show-origin`: scope, origin, then key and value split by a newline.
fn parse_origins(output: &str) -> std::collections::HashMap<String, (String, String)> {
    let fields: Vec<&str> = output.split('\0').collect();
    let mut found = std::collections::HashMap::new();
    for chunk in fields.as_chunks::<3>().0 {
        let key = chunk[2].split_once('\n').map_or(chunk[2], |(key, _)| key);
        found.insert(
            key.to_ascii_lowercase(),
            (chunk[0].to_owned(), chunk[1].to_owned()),
        );
    }
    found
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoSettingChange {
    pub key: String,
    /// `None` removes the key from the repository's config.
    pub value: Option<String>,
}

fn is_local(source: Source) -> bool {
    matches!(source, Source::Local | Source::Worktree)
}

fn is_inherited(source: Source) -> bool {
    matches!(
        source,
        Source::GitInstallation | Source::System | Source::Git | Source::User
    )
}

impl RepoHandle {
    #[must_use]
    pub fn repo_settings(&self) -> Vec<RepoSetting> {
        let snapshot = self.repo.config_snapshot();
        let file = snapshot.plumbing();
        let origins = self.setting_origins();
        REPO_SETTING_KEYS
            .iter()
            .map(|key| {
                let origin = origins.get(&key.to_ascii_lowercase());
                RepoSetting {
                    scope: origin.map(|(scope, _)| scope.clone()),
                    origin: origin.map(|(_, origin)| origin.clone()),
                    key: (*key).to_owned(),
                    local: file
                        .string_filter(*key, |meta| is_local(meta.source))
                        .map(|value| value.to_string()),
                    inherited: file
                        .string_filter(*key, |meta| is_inherited(meta.source))
                        .map(|value| value.to_string()),
                }
            })
            .collect()
    }

    /// The last value git reads wins, so the last line for a key is the one in effect.
    fn setting_origins(&self) -> std::collections::HashMap<String, (String, String)> {
        let pattern = format!(
            "^({})$",
            REPO_SETTING_KEYS
                .iter()
                // git matches the pattern against the key it prints, lowercased.
                .map(|key| key.to_ascii_lowercase().replace('.', "\\."))
                .collect::<Vec<_>>()
                .join("|")
        );
        // As a reading command: a writing one sets a key of its own on the command line.
        let mut command = self.git_process(true);
        command.args([
            "config",
            "--show-scope",
            "--show-origin",
            "-z",
            "--get-regexp",
            &pattern,
        ]);
        match crate::children::output(&mut command) {
            Ok(output) if !matches!(output.status.code(), Some(0 | 1)) => {
                // Only stderr: stdout holds the config values (R-155).
                tracing::warn!(
                    exit_code = ?output.status.code(),
                    stderr = %String::from_utf8_lossy(&output.stderr),
                    context = "config origins for repository settings"
                );
                std::collections::HashMap::new()
            }
            Ok(output) => parse_origins(&String::from_utf8_lossy(&output.stdout)),
            Err(err) => {
                tracing::warn!(error = %err, context = "config origins for repository settings");
                std::collections::HashMap::new()
            }
        }
    }

    pub fn write_repo_settings(&self, changes: &[RepoSettingChange]) -> Result<()> {
        if let Some(stranger) = changes.iter().find(|change| offered(&change.key).is_none()) {
            return Err(GitError::InvalidState(format!(
                "{} is not a repository setting",
                stranger.key
            )));
        }
        for change in changes {
            let Some(value) = &change.value else { continue };
            match offered(&change.key) {
                Some("cogit.tagGroupPatterns" | "cogit.tagSinglePatterns") => {
                    tag_patterns(value)?;
                }
                Some("cogit.textEncoding")
                    if encoding_rs::Encoding::for_label(value.as_bytes()).is_none() =>
                {
                    return Err(GitError::InvalidState(format!(
                        "Unknown text encoding: {value}"
                    )));
                }
                _ => {}
            }
        }
        let current = self.repo_settings();
        for change in changes {
            let key = offered(&change.key).unwrap_or(&change.key);
            match &change.value {
                Some(value) => {
                    self.write_git(&["config", "--local", "--replace-all", "--", key, value])?;
                }
                // Asked first so that nothing already absent shows up as a failed command.
                None if current
                    .iter()
                    .any(|entry| entry.key == key && entry.local.is_some()) =>
                {
                    self.write_git(&["config", "--local", "--unset-all", "--", key])?;
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Every place that says where issue ids link to, the one that wins first: Repository ▸
    /// Settings (`cogit.issue*`), `bugtraq.*` in git config, then `.tgitconfig`.
    #[must_use]
    pub fn issue_trackers(&self) -> Vec<IssueTracker> {
        let snapshot = self.repo.config_snapshot();
        let config = |key: &str| snapshot.string(key).map(|value| value.to_string());
        let mut found: Vec<IssueTracker> = [
            IssueTracker::read(
                "cogit",
                config,
                ("cogit.issueUrl", "cogit.issuePattern", None),
            ),
            IssueTracker::read("config", config, BUGTRAQ),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(tracker) = self.tgitconfig_tracker() {
            found.push(tracker);
        }
        found
    }

    fn tgitconfig_tracker(&self) -> Option<IssueTracker> {
        let path = self.repo.workdir()?.join(TGITCONFIG);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
            Err(err) => {
                tracing::warn!(error = ?err, context = "reading .tgitconfig");
                return None;
            }
        };
        let file = match gix::config::File::from_bytes_no_includes(
            &bytes,
            gix::config::file::Metadata::from(Source::Local),
            gix::config::file::init::Options::default(),
        ) {
            Ok(file) => file,
            Err(err) => {
                tracing::warn!(error = ?err, context = "parsing .tgitconfig");
                return None;
            }
        };
        IssueTracker::read(
            TGITCONFIG,
            |key| file.string(key).map(|value| value.to_string()),
            BUGTRAQ,
        )
    }

    #[must_use]
    pub fn wants_new_submodules(&self) -> bool {
        self.repo
            .config_snapshot()
            .boolean("cogit.initNewSubmodules")
            .unwrap_or(false)
    }
}

fn offered(key: &str) -> Option<&'static str> {
    REPO_SETTING_KEYS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(key))
        .copied()
}

pub(crate) fn tag_patterns(value: &str) -> Result<Vec<regex::Regex>> {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| regex::Regex::new(s).map_err(|err| GitError::InvalidState(err.to_string())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_origins;

    #[test]
    fn the_last_origin_of_a_key_is_the_one_in_effect() {
        let out = "global\0file:C:/u/.gitconfig\0user.name\nAnn\0local\0file:.git/config\0user.name\nBo\0";
        let found = parse_origins(out);
        assert_eq!(
            found.get("user.name"),
            Some(&("local".to_owned(), "file:.git/config".to_owned()))
        );
    }
}
