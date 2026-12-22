//! The Welcome dialog: what a picked folder is, and `git init` for one that is not a
//! repository (writes go through the system git).

use crate::{CommandSink, RepoHandle, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FolderKind {
    /// Inside a repository's working tree, as Open Repository finds it.
    Repository,
    Plain,
    Missing,
    File,
}

#[must_use]
pub fn folder_kind(path: &Path) -> FolderKind {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => FolderKind::File,
        Ok(_) => match RepoHandle::open(path) {
            Ok(_) | Err(crate::GitError::Unavailable(_)) => FolderKind::Repository,
            // One git cannot read is still not a folder to initialize over.
            Err(_) if path.join(".git").symlink_metadata().is_ok() => FolderKind::Repository,
            Err(_) => FolderKind::Plain,
        },
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::error!(error = ?err, path = %path.display(), context = "reading a folder's kind");
            }
            FolderKind::Missing
        }
    }
}

pub fn init_repository(path: &Path, journal: Option<&CommandSink>) -> Result<PathBuf> {
    let target = path.to_string_lossy();
    let args = ["init", "--", target.as_ref()];
    let command = crate::redact_command(&args);
    let started = std::time::Instant::now();
    tracing::info!(%command, "running git");
    let mut process = crate::runner::git_command();
    process.current_dir(std::env::temp_dir()).args(args);
    let record = crate::runner::process_record(
        path,
        journal,
        &command,
        started,
        crate::runner::OutputUse::Status,
        crate::children::output(&mut process),
    )?;
    if let Some(sink) = journal {
        sink(record.clone());
    }
    if record.exit_code == Some(0) {
        Ok(path.to_path_buf())
    } else {
        Err(record.into())
    }
}
