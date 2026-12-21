//! Rows of the Repositories list that are not on screen, addressed by folder (R-352).

use super::blocking;
use git_engine::{GitError, Submodule};
use std::path::PathBuf;

#[tauri::command]
#[specta::specta]
pub async fn submodule_outline(
    state: tauri::State<'_, crate::AppContext>,
    root: String,
    parent: String,
) -> Result<Vec<Submodule>, GitError> {
    let app_state = state.state.clone();
    blocking("submodule_outline", move || {
        app_state.submodule_outline(&PathBuf::from(root), &parent)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn repo_pulse(
    state: tauri::State<'_, crate::AppContext>,
    root: String,
) -> Result<git_engine::RepoPulse, GitError> {
    let app_state = state.state.clone();
    blocking("repo_pulse", move || {
        Ok(app_state.pulse(&PathBuf::from(root)))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn repository_keys(roots: Vec<String>) -> Result<Vec<String>, GitError> {
    blocking("repository_keys", move || {
        Ok(roots
            .iter()
            .map(|root| app_state::location::RepoLocation::lexical_key(std::path::Path::new(root)))
            .collect())
    })
    .await
}

/// Per root, the backend it lives on, as the list labels it (M15).
#[tauri::command]
#[specta::specta]
#[must_use]
pub async fn backend_labels(roots: Vec<String>) -> Vec<String> {
    roots
        .iter()
        .map(|root| {
            app_state::location::RepoLocation::checked(std::path::Path::new(root)).map_or_else(
                |_| "invalid SSH address".to_owned(),
                |location| location.label(),
            )
        })
        .collect()
}

#[tauri::command]
#[specta::specta]
pub async fn pull_probe(
    state: tauri::State<'_, crate::AppContext>,
    root: String,
) -> Result<Option<bool>, GitError> {
    let app_state = state.state.clone();
    blocking("pull_probe", move || {
        app_state.pull_probe(&PathBuf::from(root))
    })
    .await
}
