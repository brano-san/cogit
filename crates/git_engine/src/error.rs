//! INV-05: when the `git` CLI fails the user sees exactly what Git said — `stderr`
//! carries the pre-receive message and the reason a push was rejected.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[error("Command `{command}` failed (exit code {exit_code:?})")]
#[serde(rename_all = "camelCase")]
pub struct GitCommandError {
    /// The journal entry this came from, so the window can offer the full record.
    pub id: u32,
    pub repo: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// What to call this in the window title. Derived from `command`, so the heading
    /// and the output below it always describe the same run (R-87).
    pub operation: String,
    /// One line over the output, never instead of it.
    pub summary: String,
    /// The remote turned down the credentials, or none could be asked for: Cogit asks for
    /// them and runs the command again. Set by whoever knows which host it was.
    pub auth_required: Option<AuthRequired>,
}

/// The host a remote wants a sign-in for, and the username last tried there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AuthRequired {
    pub host: String,
    pub username: Option<String>,
    /// An ssh remote: the Sign in dialog opens on its SSH key tab.
    pub ssh: bool,
}

impl GitCommandError {
    /// Built from a finished run, so the two records cannot describe different things.
    #[must_use]
    pub fn from_output(output: crate::GitOutput) -> Self {
        Self {
            id: output.id,
            repo: output.repo,
            operation: output.operation,
            summary: output.summary,
            command: output.command,
            exit_code: output.exit_code,
            stdout: output.stdout,
            stderr: output.stderr,
            auth_required: None,
        }
    }
}

impl From<GitCommandError> for GitError {
    fn from(error: GitCommandError) -> Self {
        Self::Command(Box::new(error))
    }
}

impl From<crate::GitOutput> for GitError {
    fn from(output: crate::GitOutput) -> Self {
        GitCommandError::from_output(output).into()
    }
}

#[derive(Debug, thiserror::Error, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", content = "data", rename_all = "camelCase")]
pub enum GitError {
    /// Boxed: it carries both streams, and an unboxed variant makes every `Result` in
    /// the crate as wide as the largest failure it could ever hold.
    #[error(transparent)]
    Command(Box<GitCommandError>),

    #[error("repository not found at {0}")]
    RepoNotFound(String),

    /// The folder itself is gone: deleted or moved since it was listed.
    #[error("repository folder is gone: {0}")]
    RepoMissing(String),

    #[error("invalid repository state: {0}")]
    InvalidState(String),

    #[error("io error: {0}")]
    Io(String),

    /// The program to run is not there: no git on PATH, or the one set in Preferences is gone.
    #[error("git was not found: {0}")]
    GitNotFound(String),

    #[error("internal error: {0}")]
    Internal(String),

    /// A submodule that cannot be opened, with the reason rather than "not a repository".
    #[error("{0}")]
    ModuleUnavailable(crate::ModuleProblem),

    /// Git refused a config file's text; nothing was written.
    #[error("{0}")]
    ConfigInvalid(crate::ConfigProblem),

    /// The user stopped it: a fetch, pull or push cancelled from the footer. Carries the
    /// command, as the journal wrote it.
    #[error("canceled: {0}")]
    Cancelled(String),

    #[error("{0}")]
    Unavailable(String),
}

impl GitError {
    pub(crate) fn with_recovery(self, note: &str) -> Self {
        match self {
            Self::Command(mut cmd) => {
                cmd.summary = format!("{} {note}", cmd.summary);
                Self::Command(cmd)
            }
            err => Self::InvalidState(format!("{err} {note}")),
        }
    }
}

impl From<std::io::Error> for GitError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display_names_the_command() {
        let err = GitCommandError::from_output(crate::GitOutput::record(
            std::path::Path::new("."),
            "git push origin main".to_owned(),
            Some(1),
            "",
            "protected branch hook declined",
            0,
        ));
        assert!(err.to_string().contains("git push origin main"));
    }

    /// R-87: the heading and the output below it must describe the same run.
    #[test]
    fn the_operation_is_the_command_that_actually_ran() {
        let err = GitCommandError::from_output(crate::GitOutput::record(
            std::path::Path::new("."),
            "git push origin main".to_owned(),
            Some(1),
            "",
            "error: failed to push some refs",
            0,
        ));
        assert_eq!(err.operation, "Push");
        assert_eq!(err.summary, "error: failed to push some refs");
    }

    /// R-615: the window shows it, so it is spelled as the window is.
    #[test]
    fn a_canceled_run_names_its_command() {
        let err = GitError::Cancelled("git fetch origin".to_owned());
        assert_eq!(err.to_string(), "canceled: git fetch origin");
    }
}
