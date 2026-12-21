//! What ran and what runs: the command journal, the safety journal with Undo, the queue.

use super::{blocking_or_default, mutating};
use app_state::{CommandRow, OperationKind, RepoId, SafetyEntry};
use git_engine::{GitError, GitOutput};

/// Everything queued or running, for a panel that has just been opened again (P1.5).
#[tauri::command]
#[specta::specta]
pub async fn list_operations(
    state: tauri::State<'_, crate::AppContext>,
) -> Result<Vec<app_state::Operation>, GitError> {
    Ok(state.state.operations())
}

#[tauri::command]
#[specta::specta]
pub async fn exit_operations(
    state: tauri::State<'_, crate::AppContext>,
    active: bool,
    update: bool,
) -> Result<Vec<app_state::Operation>, GitError> {
    Ok(state.state.exit_operations(active, update))
}

/// Stops a running read. `false` when it had already finished.
#[tauri::command]
#[specta::specta]
pub fn cancel_operation(state: tauri::State<'_, crate::AppContext>, id: u32) -> bool {
    let stopped = state.state.cancel_read(id);
    tracing::debug!(id, stopped, "cancel requested");
    stopped
}

/// In the blocking pool: the rows are copied under the lock of a journal of megabyte entries.
#[tauri::command]
#[specta::specta]
pub async fn command_log(app: tauri::AppHandle) -> Vec<CommandRow> {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("command_log", move || state.command_rows()).await
}

/// Copy log: every entry with its output, as text.
#[tauri::command]
#[specta::specta]
pub async fn command_log_text(app: tauri::AppHandle, ids: Vec<u32>) -> String {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("command_log_text", move || state.command_log_text(&ids)).await
}

/// One entry in full. The notice that opened the window carried only its summary.
#[tauri::command]
#[specta::specta]
pub async fn command_outcome(app: tauri::AppHandle, id: u32) -> Option<GitOutput> {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("command_outcome", move || state.command_outcome(id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn command_problems(app: tauri::AppHandle) -> u32 {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("command_problems", move || state.command_problems()).await
}

#[tauri::command]
#[specta::specta]
pub async fn clear_command_log(app: tauri::AppHandle) {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("clear_command_log", move || state.clear_command_log()).await;
}

#[tauri::command]
#[specta::specta]
pub async fn safety_log(app: tauri::AppHandle) -> Vec<SafetyEntry> {
    let state = tauri::Manager::state::<crate::AppContext>(&app)
        .state
        .clone();
    blocking_or_default("safety_log", move || state.safety_log()).await
}

/// Any entry from the journal, not only the newest (T5.7).
#[tauri::command]
#[specta::specta]
pub async fn undo_entry(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    id: u32,
) -> Result<SafetyEntry, GitError> {
    let app_state = state.state.clone();
    let entry = mutating(
        &state.state,
        repo,
        OperationKind::Undo,
        "undo_entry",
        move || app_state.undo_entry(repo, id),
    )
    .await?;

    tracing::info!(repo = repo.0, entry = %entry.description, "operation undone");
    Ok(entry)
}
