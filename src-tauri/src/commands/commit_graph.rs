//! The commit graph: the walk, windows of its rows and their paint, lookups over it (M4).

use super::blocking;
use app_state::{GraphReport, RepoId};
use git_engine::{CommitQuery, CommitRow, Found, GitError};

/// The walk and its layout stay in Rust; the channel only says how far it got and the
/// rows go out by `graph_window` (R-193). Dropping the channel cancels the walk.
#[tauri::command]
#[specta::specta]
pub async fn load_commits(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    query: CommitQuery,
    on_progress: tauri::ipc::Channel<GraphReport>,
) -> Result<Vec<git_engine::SkippedRef>, GitError> {
    let app_state = state.state.clone();
    let started = std::time::Instant::now();
    let generation = app_state.begin_graph();

    let (sent, skipped) = blocking("load_commits", move || {
        let mut sent = 0;
        let result = app_state.stream_commits(repo, &query, generation, |progress| {
            sent = progress.total;
            on_progress.send(progress).is_ok()
        });
        result.map(|skipped| (sent, skipped))
    })
    .await?;

    git_engine::log_timed!(
        started.elapsed(),
        repo = repo.0,
        commits = sent,
        skipped = skipped.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "commit graph streamed"
    );
    Ok(skipped)
}

/// Columns of the rows in base64 (`AppState::graph_window_wire`): one string for the
/// `postMessage` transport to carry, not a JSON array of numbers (R-192, R-194). Empty
/// once a newer graph replaced `generation`, as the answer would be for other rows.
#[tauri::command]
#[specta::specta]
pub async fn graph_window(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    generation: u32,
    start: u32,
    count: u32,
) -> Result<String, GitError> {
    let app_state = state.state.clone();
    // Blocking: a window with texts nobody read yet reads up to `count` commits from disk.
    blocking("graph_window", move || {
        app_state.try_graph_window_wire(repo, generation, start, count)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn graph_row_of(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    generation: u32,
    oid: String,
) -> Result<Option<u32>, GitError> {
    let app_state = state.state.clone();
    blocking("graph_row_of", move || {
        Ok(app_state.graph_row_of(repo, generation, &oid))
    })
    .await
}

/// The Working Tree row of a merge in progress, laid out with graph `generation` (07 §4).
#[tauri::command]
#[specta::specta]
pub async fn graph_working_tree(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    generation: u32,
) -> Result<Option<graph_engine::GraphRow>, GitError> {
    let app_state = state.state.clone();
    blocking("graph_working_tree", move || {
        Ok(app_state.graph_working_tree(repo, generation))
    })
    .await
}

/// Colours and dimming for rows of graph `generation`, painted over the whole graph and
/// kept until the rows or the request change. `None` once a newer graph replaced it.
#[tauri::command]
#[specta::specta]
pub async fn graph_overlay(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    generation: u32,
    start: u32,
    count: u32,
    request: app_state::graph_overlay::GraphPaintRequest,
) -> Result<Option<app_state::graph_overlay::GraphOverlay>, GitError> {
    let app_state = state.state.clone();
    blocking("graph_overlay", move || {
        Ok(app_state.graph_overlay(repo, generation, start, count, &request))
    })
    .await
}

/// Every lost commit, newest first, in chunks; the answer is how many were sent.
#[tauri::command]
#[specta::specta]
pub async fn lost_commits(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    on_chunk: tauri::ipc::Channel<Vec<CommitRow>>,
) -> Result<u32, GitError> {
    let app_state = state.state.clone();
    super::blocking_chunks(
        "lost_commits",
        move || app_state.lost_commits(repo, u32::MAX),
        move |chunk| on_chunk.send(chunk).map_err(super::stream_error),
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn find_object(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    query: String,
    limit: u32,
) -> Result<Vec<Found>, GitError> {
    let app_state = state.state.clone();
    blocking("find_object", move || app_state.find(repo, &query, limit)).await
}

#[tauri::command]
#[specta::specta]
pub async fn ref_dates(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
) -> Result<Vec<git_engine::RefDate>, GitError> {
    let app_state = state.state.clone();
    blocking("ref_dates", move || app_state.ref_dates(repo)).await
}

#[tauri::command]
#[specta::specta]
pub async fn other_refs(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
) -> Result<Vec<git_engine::OtherRef>, GitError> {
    let app_state = state.state.clone();
    blocking("other_refs", move || app_state.other_refs(repo)).await
}

/// `spawn_blocking` matters here: the engine fans out with rayon, which must never run on
/// a Tokio worker (INV-01).
#[tauri::command]
#[specta::specta]
pub async fn overlap_window(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    base: String,
    window: Vec<String>,
) -> Result<Vec<git_engine::OverlapRow>, GitError> {
    let app_state = state.state.clone();
    blocking("overlap_window", move || {
        app_state.overlap_window(repo, &base, &window)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn graph_rows(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    generation: u32,
    oids: Vec<String>,
) -> Result<Option<Vec<Option<u32>>>, GitError> {
    let app_state = state.state.clone();
    blocking("graph_rows", move || {
        app_state.graph_rows(repo, generation, &oids)
    })
    .await
}
