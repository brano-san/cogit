//! What a commit or the working tree holds: details, file lists, diffs, images, search.

use super::blocking;
use app_state::RepoId;
use diff_engine::{DiffOptions, FileDiff};
use git_engine::{CommitDetails, DiffSpec, FileEntry, GitError};
use serde::Serialize;

#[tauri::command]
#[specta::specta]
pub async fn commit_details(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<CommitDetails, GitError> {
    let app_state = state.state.clone();
    blocking("commit_details", move || {
        app_state.commit_details(repo, &rev)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn commit_files(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<Vec<FileEntry>, GitError> {
    let app_state = state.state.clone();
    let started = std::time::Instant::now();

    let files = blocking("commit_files", move || app_state.commit_files(repo, &rev)).await?;

    tracing::debug!(
        repo = repo.0,
        files = files.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "commit files listed"
    );
    Ok(files)
}

/// Every file of a commit's tree: the Files panel's Unchanged switch on a commit.
#[tauri::command]
#[specta::specta]
pub async fn commit_tree_files(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: String,
) -> Result<Vec<String>, GitError> {
    let app_state = state.state.clone();
    blocking("commit_tree_files", move || {
        app_state.tree_files(repo, &rev)
    })
    .await
}

/// How many files a commit's tree holds, or the index without `rev`: "N files hidden".
#[tauri::command]
#[specta::specta]
pub async fn file_count(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    rev: Option<String>,
) -> Result<u32, GitError> {
    let app_state = state.state.clone();
    blocking("file_count", move || {
        app_state.file_count(repo, rev.as_deref())
    })
    .await
}

/// An unchanged or ignored file shown whole in the Diff panel; `limit` is Show anyway's.
#[tauri::command]
#[specta::specta]
pub async fn file_content(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    path: String,
    limit: Option<u32>,
) -> Result<app_state::FileContent, GitError> {
    let app_state = state.state.clone();
    blocking("file_content", move || {
        app_state.file_content(repo, &spec, &path, limit.map(u64::from))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn diff_preview(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    path: String,
    options: DiffOptions,
) -> Result<app_state::DiffPreview, GitError> {
    let app_state = state.state.clone();
    blocking("diff_preview", move || {
        app_state.diff_preview(repo, &spec, &path, &options)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn diff_file(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    path: String,
    options: DiffOptions,
) -> Result<FileDiff, GitError> {
    let app_state = state.state.clone();
    let started = std::time::Instant::now();
    let logged = path.clone();

    let diff = blocking("diff_file", move || {
        app_state.diff_file(repo, &spec, &path, &options)
    })
    .await?;

    tracing::debug!(
        repo = repo.0,
        path = %logged,
        elapsed_ms = started.elapsed().as_millis(),
        "file diff computed"
    );
    Ok(diff)
}

/// The working file being edited, diffed as its save would write it (F-722).
#[tauri::command]
#[specta::specta]
pub async fn diff_edited(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    path: String,
    text: String,
    shape: git_engine::editable::Shape,
    options: DiffOptions,
) -> Result<FileDiff, GitError> {
    let app_state = state.state.clone();
    blocking("diff_edited", move || {
        app_state.diff_edited(repo, &spec, &path, &text, shape, &options)
    })
    .await
}

/// Every file of a commit in one round trip, diffed in parallel (doc/08-diff-engine.md §9).
#[tauri::command]
#[specta::specta]
pub async fn diff_files(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    paths: Vec<String>,
    options: DiffOptions,
    request: u32,
) -> Result<app_state::DiffBatch, GitError> {
    let app_state = state.state.clone();
    let started = std::time::Instant::now();
    let requested = paths.len();

    let batch = blocking("diff_files", move || {
        app_state.diff_files(repo, &spec, &paths, &options, request)
    })
    .await?;

    tracing::debug!(
        repo = repo.0,
        files = requested,
        request,
        superseded = matches!(batch, app_state::DiffBatch::Superseded),
        elapsed_ms = started.elapsed().as_millis(),
        "commit files diffed"
    );
    Ok(batch)
}

#[tauri::command]
#[specta::specta]
pub async fn image_sides(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    spec: DiffSpec,
    path: String,
) -> Result<(Option<String>, Option<String>), GitError> {
    let app_state = state.state.clone();
    blocking("image_sides", move || {
        app_state.image_sides(repo, &spec, &path)
    })
    .await
}

/// What travels up the channel while a content search runs.
///
/// `Started` comes first and carries the id, so the panel can cancel a search long before
/// it has an answer — which is the point when the user is typing.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SearchChunk {
    Started {
        id: u32,
    },
    Matches {
        matches: Vec<git_engine::ContentMatch>,
    },
    Done {
        total: u32,
        cancelled: bool,
    },
}

/// Searches inside files, streaming matches as they are found.
///
/// Cancellable: the id arrives on the first chunk and `cancel_operation` stops it.
/// Binary files and anything over two megabytes are skipped without being opened.
#[tauri::command]
#[specta::specta]
pub async fn search_file_contents(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    query: String,
    is_regex: bool,
    scope: git_engine::SearchScope,
    on_chunk: tauri::ipc::Channel<SearchChunk>,
) -> Result<(), GitError> {
    let app_state = state.state.clone();

    let run = state.state.start_read();
    let cancel = run.token();
    on_chunk
        .send(SearchChunk::Started { id: run.id() })
        .map_err(super::stream_error)?;

    let token = cancel.clone();
    let channel = on_chunk.clone();
    let counted = blocking("search_file_contents", move || {
        let request = git_engine::SearchRequest {
            query: &query,
            is_regex,
            scope,
        };

        let mut total = 0_u32;
        let mut delivery = Ok(());
        app_state.search_contents(repo, &request, &|| token.is_cancelled(), &mut |batch| {
            total = total.saturating_add(u32::try_from(batch.len()).unwrap_or(u32::MAX));
            if delivery.is_ok() {
                delivery = channel.send(SearchChunk::Matches { matches: batch });
            }
        })?;
        delivery.map_err(super::stream_error)?;
        Ok(total)
    })
    .await;

    drop(run);
    let total = counted?;

    on_chunk
        .send(SearchChunk::Done {
            total,
            cancelled: cancel.is_cancelled(),
        })
        .map_err(super::stream_error)
}

#[tauri::command]
#[specta::specta]
pub async fn commit_messages(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    oids: Vec<String>,
) -> Result<Option<Vec<String>>, GitError> {
    let app_state = state.state.clone();
    blocking("commit_messages", move || {
        app_state.commit_messages(repo, &oids)
    })
    .await
}
