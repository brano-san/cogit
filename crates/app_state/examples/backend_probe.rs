//! The same repository reads timed on any root: `C:` against `\\wsl.localhost\…` (M15).
//!
//! `cargo run --release -p app_state --example backend_probe -- [--agent <cogit-agent>] <root>…`
//! Per read: the first run, the median, and the answer as JSON — what an agent would send.

use app_state::{AppState, DEFAULT_CHUNK_SIZE};
use std::path::Path;
use std::time::Instant;

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const RUNS: usize = 5;

fn out(line: &str) {
    std::io::Write::write_all(&mut std::io::stdout(), format!("{line}\n").as_bytes()).ok();
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn time<T: serde::Serialize>(what: &str, mut work: impl FnMut() -> T) {
    let mut answer = None;
    let samples: Vec<f64> = (0..RUNS)
        .map(|_| {
            let started = Instant::now();
            answer = Some(std::hint::black_box(work()));
            ms(started)
        })
        .collect();
    let first = samples[0];
    let started = Instant::now();
    let json = serde_json::to_vec(&answer).unwrap_or_default();
    let encode = ms(started);
    out(&format!(
        "  {what:<16} first {first:>8.1} ms  median {:>8.1} ms  json {:>9} B in {encode:.2} ms",
        median(samples),
        json.len()
    ));
}

fn main() {
    let state = AppState::new();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let host = (args.first().map(String::as_str) == Some("--agent") && args.len() > 1)
        .then(|| app_state::Host::Loopback(args.drain(..2).nth(1).unwrap_or_default().into()));
    let first_screen = args.first().is_some_and(|arg| arg == "--first-screen");
    if first_screen {
        args.remove(0);
    }
    let open = |path: &Path| match &host {
        Some(host) => state.open_repository_on(host, path),
        None => state.open_repository(path),
    };
    for root in args {
        let path = Path::new(&root);
        out(&format!(
            "{root} ({:?})",
            app_state::location::RepoLocation::of(path)
        ));
        let started = Instant::now();
        let repo = match open(path) {
            Ok(summary) => summary.repo,
            Err(err) => {
                out(&format!("  cannot open: {err}"));
                continue;
            }
        };
        if first_screen {
            let open_ms = ms(started);
            let started = Instant::now();
            let generation = state.begin_graph();
            let query = git_engine::CommitQuery {
                long_link_rows: Some(40),
                ..Default::default()
            };
            let mut first = None;
            let mut total = 0;
            let result =
                state.build_graph(repo, &query, generation, DEFAULT_CHUNK_SIZE, |progress| {
                    total = progress.total;
                    if total > 0 && first.is_none() {
                        let wire = state.graph_window_wire(repo, generation, 0, 128);
                        first = Some((ms(started), wire.len()));
                    }
                    true
                });
            match (result, first) {
                (Err(err), _) => out(&format!("  graph failed: {err}")),
                (_, Some((first, bytes))) if bytes > 0 => out(&format!(
                    "  open={open_ms:.1} first={first:.1} full={:.1} rows={total} wire={bytes}",
                    ms(started)
                )),
                _ => out("  no graph window"),
            }
        }
        time("open_repository", || open(path).map_err(|e| e.to_string()));
        time("screen wire", || -> Result<usize, git_engine::GitError> {
            let id = open(path)?.repo;
            state.working_state(id)?;
            state.health(id)?;
            state.flow_status(id)?;
            let g = state.begin_graph();
            state.build_graph(
                id,
                &git_engine::CommitQuery::default(),
                g,
                DEFAULT_CHUNK_SIZE,
                |_| true,
            )?;
            Ok(state.graph_window_wire(id, g, 0, 200).len())
        });
        time("repo_status", || {
            state.repo_status(repo).map_err(|e| e.to_string())
        });
        time("worktree_files", || {
            state
                .worktree_files(repo, git_engine::WorktreeView::default())
                .map_err(|e| e.to_string())
        });
        let mut generation = 0;
        time("load_commits", || {
            generation = state.begin_graph();
            state
                .build_graph(
                    repo,
                    &git_engine::CommitQuery::default(),
                    generation,
                    DEFAULT_CHUNK_SIZE,
                    |_| true,
                )
                .map(|skipped| skipped.len())
                .map_err(|e| e.to_string())
        });
        time("graph_wire 200", || {
            state.graph_window_wire(repo, generation, 0, 200)
        });
        time("graph_window 200", || {
            state.graph_window(repo, generation, 0, 200)
        });
        // Every file HEAD changed, as Files asks for a commit: the rename lookup was per path.
        let spec = git_engine::DiffSpec::CommitVsParent {
            oid: "HEAD".to_owned(),
        };
        let paths: Vec<String> = state
            .commit_files(repo, "HEAD")
            .map(|files| files.into_iter().map(|file| file.path).collect())
            .unwrap_or_default();
        if !paths.is_empty() {
            time(&format!("diff_files HEAD {}", paths.len()), || {
                state
                    .diff_files(repo, &spec, &paths, &diff_engine::DiffOptions::default(), 0)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
        }
        // Every staged file, as Files asks for the index: its sides come from the index, not
        // from two trees.
        let staged: Vec<String> = state
            .worktree_files(repo, git_engine::WorktreeView::default())
            .map(|files| files.staged.iter().map(|file| file.path.clone()).collect())
            .unwrap_or_default();
        if !staged.is_empty() {
            let spec = git_engine::DiffSpec::IndexVsHead;
            time(&format!("diff_files index {}", staged.len()), || {
                state
                    .diff_files(
                        repo,
                        &spec,
                        &staged,
                        &diff_engine::DiffOptions::default(),
                        0,
                    )
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
        }
    }
}
