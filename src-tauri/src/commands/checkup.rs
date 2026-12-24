//! Maintenance, ignore rules, LFS locks, signatures, rerere and range-diff.

use super::{blocking, mutating, mutating_titled};
use app_state::{OperationKind, RepoId};
use git_engine::GitError;

/// Asked for after confirmation, with Git's progress on the status bar.
#[tauri::command]
#[specta::specta]
pub async fn run_maintenance(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    task: git_engine::MaintenanceTask,
    options: git_engine::GcOptions,
    on_progress: tauri::ipc::Channel<String>,
) -> Result<(), GitError> {
    let app_state = state.state.clone();
    let title = match task {
        git_engine::MaintenanceTask::Gc => "Running Git maintenance",
        git_engine::MaintenanceTask::CommitGraph => "Writing commit graph",
        _ => "Removing stale Git lock",
    };
    mutating_titled(
        &state.state,
        repo,
        OperationKind::Other,
        title,
        "run_maintenance",
        move || {
            app_state.run_maintenance_with(repo, task, options, |line| {
                let _ = on_progress.send(line.to_owned());
            })
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn add_to_exclude(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    paths: Vec<String>,
) -> Result<(), GitError> {
    let app_state = state.state.clone();
    mutating(
        &state.state,
        repo,
        OperationKind::Stage,
        "add_to_exclude",
        move || app_state.add_to_exclude(repo, &paths),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn ignore_rules(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    paths: Vec<String>,
) -> Result<Vec<git_engine::IgnoreRule>, GitError> {
    let app_state = state.state.clone();
    blocking("ignore_rules", move || app_state.ignore_rules(repo, &paths)).await
}

#[tauri::command]
#[specta::specta]
pub async fn ignore_files(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    dir: String,
) -> Result<Vec<git_engine::IgnoreFile>, GitError> {
    let app_state = state.state.clone();
    blocking("ignore_files", move || app_state.ignore_files(repo, &dir)).await
}

#[tauri::command]
#[specta::specta]
pub async fn ignore_preview(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    drafts: Vec<git_engine::IgnoreDraft>,
) -> Result<git_engine::IgnorePreview, GitError> {
    let app_state = state.state.clone();
    blocking("ignore_preview", move || {
        app_state.ignore_preview(repo, &drafts)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn save_ignore_file(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    draft: git_engine::IgnoreDraft,
) -> Result<(), GitError> {
    let app_state = state.state.clone();
    mutating(
        &state.state,
        repo,
        OperationKind::Other,
        "save_ignore_file",
        move || app_state.save_ignore_file(repo, &draft),
    )
    .await
}

/// Asks the LFS server: run on demand, never on a refresh.
#[tauri::command]
#[specta::specta]
pub async fn lfs_locks(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
) -> Result<Vec<git_engine::LfsLock>, GitError> {
    let app_state = state.state.clone();
    blocking("lfs_locks", move || app_state.lfs_locks(repo)).await
}

/// The Files LFS column: `.gitattributes` and the local lock cache, no network.
#[tauri::command]
#[specta::specta]
pub async fn lfs_file_states(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    paths: Vec<String>,
) -> Result<Vec<git_engine::LfsFileState>, GitError> {
    let app_state = state.state.clone();
    blocking("lfs_file_states", move || {
        app_state.lfs_file_states(repo, &paths)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn commit_signature(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<git_engine::SignatureCheck, GitError> {
    let app_state = state.state.clone();
    blocking("commit_signature", move || {
        app_state.commit_signature(repo, &rev)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn commit_signatures(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    oids: Vec<String>,
) -> Result<Vec<git_engine::SignatureStatus>, GitError> {
    let app_state = state.state.clone();
    blocking("commit_signatures", move || {
        app_state.commit_signatures(repo, &oids)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn checkout_changes_modules(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<bool, GitError> {
    let app_state = state.state.clone();
    blocking("checkout_changes_modules", move || {
        app_state.checkout_changes_modules(repo, &rev)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn unportable_paths(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<Vec<String>, GitError> {
    let app_state = state.state.clone();
    blocking("unportable_paths", move || {
        app_state.unportable_paths(repo, &rev)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn rerere_status(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
) -> Result<git_engine::RerereStatus, GitError> {
    let app_state = state.state.clone();
    blocking("rerere_status", move || app_state.rerere_status(repo)).await
}

#[tauri::command]
#[specta::specta]
pub async fn rerere_forget(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    paths: Vec<String>,
) -> Result<(), GitError> {
    let app_state = state.state.clone();
    mutating(
        &state.state,
        repo,
        OperationKind::Other,
        "rerere_forget",
        move || app_state.rerere_forget(repo, &paths),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn range_diff(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    before: String,
    after: String,
) -> Result<git_engine::GitOutput, GitError> {
    let app_state = state.state.clone();
    blocking("range_diff", move || {
        app_state.range_diff(repo, &before, &after)
    })
    .await
}
