use app_state::{OperationKind, RepoId};
use git_engine::GitError;

async fn blocking_chunks<T: Send + 'static>(
    label: &'static str,
    load: impl FnOnce() -> Result<Vec<T>, GitError> + Send + 'static,
    mut send: impl FnMut(Vec<T>) -> Result<(), GitError> + Send + 'static,
) -> Result<u32, GitError> {
    blocking(label, move || {
        let items = load()?;
        let total = u32::try_from(items.len()).unwrap_or(u32::MAX);
        for chunk in in_chunks(items, app_state::DEFAULT_CHUNK_SIZE) {
            send(chunk)?;
        }
        Ok(total)
    })
    .await
}

fn stream_error(err: tauri::Error) -> GitError {
    GitError::Internal(format!("Cannot deliver the operation results: {err}"))
}

pub mod ai;
pub mod avatars;
pub mod bisect;
pub mod branches;
pub mod checkup;
pub mod clone;
pub mod commit_window;
pub mod conflicts;
pub mod desktop;
pub mod file_ops;
pub mod flow;
pub mod hooks;
pub mod hosting;
pub mod investigate;
pub mod network;
pub mod patches;
pub mod presets;
pub mod ref_ops;
pub mod remote_ops;
pub mod remotes;
pub mod repo_rows;
pub mod review;
pub mod sparse;
pub mod spelling;
pub mod stash;
pub mod toolbar;
pub mod tools;
pub mod worktrees;

pub mod app;
pub mod commit_graph;
pub mod contents;
pub mod file_history;
pub mod journal;
pub mod repository;
pub mod rewrite;
pub mod staging;
pub mod terminal;
pub mod windows;

// Globbed, so these commands keep their `commands::<name>` path and the hidden macros
// that `collect_commands!` looks up beside each one.
pub use app::*;
pub use commit_graph::*;
pub use contents::*;
pub use file_history::*;
pub use journal::*;
pub use repository::*;
pub use rewrite::*;
pub use staging::*;
pub use terminal::*;
pub use windows::*;

/// `items` handed out `size` at a time, moved: a channel takes its chunks by value, and a
/// copy of each would clone every string in them.
fn in_chunks<T>(items: Vec<T>, size: usize) -> impl Iterator<Item = Vec<T>> {
    let mut rest = items.into_iter();
    std::iter::from_fn(move || {
        let chunk: Vec<T> = rest.by_ref().take(size.max(1)).collect();
        (!chunk.is_empty()).then_some(chunk)
    })
}

/// Every blocking command goes through here, so the profile log holds one line per IPC
/// call: what ran, how long it took and whether it worked.
async fn blocking<T, F>(label: &'static str, work: F) -> Result<T, GitError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, GitError> + Send + 'static,
{
    let started = std::time::Instant::now();
    let joined = tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| GitError::Internal(format!("{label} task failed: {err}")))?;
    crate::profile::call(label, started.elapsed(), joined.as_ref().err());
    joined
}

/// `blocking` for a command whose answer is not a `Result`: a task that failed to run is
/// logged and answers the default.
async fn blocking_or_default<T, F>(label: &'static str, work: F) -> T
where
    T: Default + Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    blocking(label, move || Ok(work()))
        .await
        .unwrap_or_else(|err| {
            tracing::error!(error = ?err, context = label);
            T::default()
        })
}

/// A mutation waits for its turn in the repository's lane before it starts (P1.3).
///
/// Three clicks on push are three pushes, one after the other, in the order they landed —
/// not three `git push` processes racing for the same ref lock, and not two of them
/// silently dropped.
async fn mutating<T, F>(
    state: &std::sync::Arc<app_state::AppState>,
    repo: RepoId,
    kind: OperationKind,
    label: &'static str,
    work: F,
) -> Result<T, GitError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, GitError> + Send + 'static,
{
    mutating_titled(state, repo, kind, kind.title(), label, work).await
}

/// `mutating` with a footer line of its own, for work the kind's title says too little about.
async fn mutating_titled<T, F>(
    state: &std::sync::Arc<app_state::AppState>,
    repo: RepoId,
    kind: OperationKind,
    title: &str,
    label: &'static str,
    work: F,
) -> Result<T, GitError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, GitError> + Send + 'static,
{
    let queued = std::time::Instant::now();
    let permit = state.enqueue(repo, kind, title).await;
    crate::profile::queued(label, queued.elapsed());
    state.root_of(repo)?;
    blocking_write(label, permit, None, work).await
}

async fn blocking_write<T: Send + 'static>(
    label: &'static str,
    permit: app_state::OperationPermit<'static>,
    run: Option<app_state::NetworkRun<'static>>,
    work: impl FnOnce() -> Result<T, GitError> + Send + 'static,
) -> Result<T, GitError> {
    blocking(label, move || {
        let result = work();
        drop(run);
        permit.finish(result.is_ok());
        result
    })
    .await
}

#[cfg(test)]
mod tests;
