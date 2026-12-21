use crate::backend::{Remote, Request, answer, to_raw};
use crate::graph_cache::{GraphProgress, GraphReport, PROGRESS_EVERY, progress_due};
use crate::{AppState, RepoId, WorktreeScanChunk};
use git_engine::{CommitQuery, GitError, OriginQuery, OriginReport, SearchScope, SkippedRef};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum StreamCall {
    BuildGraph {
        repo: RepoId,
        query: CommitQuery,
        generation: u32,
        chunk_size: usize,
        #[serde(default)]
        paced: bool,
    },
    SearchContents {
        repo: RepoId,
        query: String,
        is_regex: bool,
        scope: SearchScope,
    },
    OriginCandidates {
        repo: RepoId,
        query: OriginQuery,
    },
    ScanWorktreeRemoval {
        repo: RepoId,
        path: String,
    },
}

impl StreamCall {
    pub(crate) fn run(
        self,
        state: &AppState,
        call: &agent::Call,
    ) -> Result<agent::Json, agent::Json> {
        let stopped = || call.stop().is_stopped();
        match self {
            Self::BuildGraph {
                repo,
                query,
                generation,
                chunk_size,
                paced,
            } => {
                state.adopt_graph_generation(generation, call.stop());
                if paced {
                    return answer(state.local_stream_commits(
                        repo,
                        &query,
                        generation,
                        stopped,
                        |progress| call.chunk(to_raw(&progress)),
                    ));
                }
                answer(
                    state.build_graph(repo, &query, generation, chunk_size, |progress| {
                        call.chunk(to_raw(&progress)) && !stopped()
                    }),
                )
            }
            Self::SearchContents {
                repo,
                query,
                is_regex,
                scope,
            } => {
                let request = git_engine::SearchRequest {
                    query: &query,
                    is_regex,
                    scope,
                };
                answer(
                    state.search_contents(repo, &request, &stopped, &mut |batch| {
                        call.required_chunk(to_raw(&batch));
                    }),
                )
            }
            Self::OriginCandidates { repo, query } => {
                answer(state.origin_candidates(repo, &query, &stopped))
            }
            Self::ScanWorktreeRemoval { repo, path } => {
                let stop = call.stop().clone();
                answer(state.scan_worktree_removal(
                    repo,
                    &path,
                    move || stop.is_stopped(),
                    |chunk| {
                        call.required_chunk(to_raw(&chunk));
                    },
                ))
            }
        }
    }
}

fn each<T: DeserializeOwned>(
    failure: &mut Option<GitError>,
    mut take: impl FnMut(T),
) -> impl FnMut(agent::Json) {
    move |value| match serde_json::from_str(value.get()) {
        Ok(item) if failure.is_none() => take(item),
        Ok(_) => {}
        Err(err) => {
            failure.get_or_insert_with(|| {
                GitError::Unavailable(format!("Invalid agent stream data: {err}"))
            });
        }
    }
}

#[test]
fn a_late_request_cannot_detach_an_active_agent_stop() {
    let fixture = test_fixtures::stress(16).unwrap();
    let state = AppState::new();
    let repo = state.register(fixture.path().to_owned(), "test".into());
    let stop = git_engine::NetworkStop::default();
    state.adopt_graph_generation(3, &stop);
    state.adopt_graph_generation(2, &git_engine::NetworkStop::default());
    assert!(!stop.is_stopped());
    let query = CommitQuery {
        message: Some("commit".into()),
        ..Default::default()
    };
    state
        .build_graph(repo, &query, 3, 1, |progress| {
            assert_eq!(progress.total, 1);
            assert!(!progress.is_last);
            stop.stop();
            true
        })
        .unwrap();
    let partial = state.graph_window(repo, 3, 0, 16).unwrap();
    assert_eq!(partial.total, 1);
    assert!(!partial.complete);
    let generation = state.begin_graph();
    state
        .build_graph(repo, &query, generation, 4, |_| true)
        .unwrap();
    let retry = state.graph_window(repo, generation, 0, 16).unwrap();
    assert_eq!(retry.total, 16);
    assert!(retry.complete);
}

#[test]
fn a_stopped_agent_search_cannot_cache_an_empty_result() {
    let fixture = test_fixtures::stress(16).unwrap();
    for paced in [true, false] {
        let state = AppState::new();
        let repo = state.register(fixture.path().to_owned(), "test".into());
        let query = CommitQuery {
            message: Some("absent".into()),
            ..Default::default()
        };
        let mut input = Vec::new();
        agent::write_frame(
            &mut input,
            &agent::ToAgent::Hello {
                protocol: agent::PROTOCOL,
                version: agent::VERSION.into(),
            },
        )
        .unwrap();
        agent::write_frame(
            &mut input,
            &agent::ToAgent::Call {
                id: 1,
                stopped: true,
                request: serde_json::to_value(Request::Stream(StreamCall::BuildGraph {
                    repo,
                    query: query.clone(),
                    generation: 1,
                    chunk_size: 128,
                    paced,
                }))
                .unwrap(),
            },
        )
        .unwrap();
        agent::serve(
            &input[..],
            std::io::sink(),
            |_| {},
            |request, call| {
                crate::backend::serve_agent(&state, request, call).unwrap();
                Ok(to_raw(&()))
            },
        )
        .unwrap();
        assert!(
            state
                .graph_window(repo, 1, 0, 1)
                .is_none_or(|window| !window.complete)
        );
        let mut completed = false;
        state
            .build_graph(repo, &query, state.begin_graph(), 128, |progress| {
                assert!(progress.base.is_none());
                completed = progress.is_last;
                true
            })
            .unwrap();
        assert!(completed);
    }
}

impl AppState {
    pub fn stream_commits(
        &self,
        repo: RepoId,
        query: &CommitQuery,
        generation: u32,
        mut send: impl FnMut(GraphReport) -> bool,
    ) -> Result<Vec<SkippedRef>, GitError> {
        let Some(remote) = self.remote(repo) else {
            return self.local_stream_commits(repo, query, generation, || false, send);
        };
        let mut due = progress_due(PROGRESS_EVERY);
        self.stream_graph(
            &remote,
            query,
            generation,
            crate::DEFAULT_CHUNK_SIZE,
            true,
            &mut |p: GraphReport| (p.working_tree.is_none() && !due(p.is_last)) || send(p),
        )
    }

    fn local_stream_commits(
        &self,
        repo: RepoId,
        query: &CommitQuery,
        generation: u32,
        stopped: impl Fn() -> bool,
        mut send: impl FnMut(GraphReport) -> bool,
    ) -> Result<Vec<SkippedRef>, GitError> {
        let mut due = progress_due(PROGRESS_EVERY);
        self.build_graph(repo, query, generation, crate::DEFAULT_CHUNK_SIZE, |p| {
            !stopped()
                && (!due(p.is_last)
                    || send(GraphReport {
                        generation: p.generation,
                        total: p.total,
                        is_last: p.is_last,
                        base: p.base,
                        kept: p.kept,
                        working_tree: Some(self.local_graph_working_tree(repo, generation)),
                    }))
        })
    }

    pub(crate) fn graph_through(
        &self,
        remote: &Remote,
        query: &CommitQuery,
        generation: u32,
        chunk_size: usize,
        on_progress: &mut dyn FnMut(GraphProgress) -> bool,
    ) -> Result<Vec<SkippedRef>, GitError> {
        self.stream_graph(remote, query, generation, chunk_size, false, on_progress)
    }

    fn stream_graph<T: DeserializeOwned>(
        &self,
        remote: &Remote,
        query: &CommitQuery,
        generation: u32,
        chunk_size: usize,
        paced: bool,
        on_progress: &mut dyn FnMut(T) -> bool,
    ) -> Result<Vec<SkippedRef>, GitError> {
        let ended = Cell::new(false);
        let request = Request::Stream(StreamCall::BuildGraph {
            repo: remote.id(),
            query: query.clone(),
            generation,
            chunk_size,
            paced,
        });
        let mut failure = None;
        let result = remote.stream(
            &request,
            &|| ended.get() || !self.is_current_graph(generation),
            &mut each(&mut failure, |progress| {
                if ended.get() || !self.is_current_graph(generation) || !on_progress(progress) {
                    ended.set(true);
                }
            }),
            Some(&mut |wake| {
                let mut active = self.graph_generation.lock();
                if active.current(generation) {
                    active.wake = Some(wake);
                }
            }),
        )?;
        failure.map_or(Ok(result), Err)
    }

    pub(crate) fn search_through(
        &self,
        remote: &Remote,
        request: &git_engine::SearchRequest<'_>,
        cancelled: &dyn Fn() -> bool,
        on_batch: &mut dyn FnMut(Vec<git_engine::ContentMatch>),
    ) -> Result<(), GitError> {
        let request = Request::Stream(StreamCall::SearchContents {
            repo: remote.id(),
            query: request.query.to_owned(),
            is_regex: request.is_regex,
            scope: request.scope,
        });
        let mut failure = None;
        remote.stream::<()>(&request, cancelled, &mut each(&mut failure, on_batch), None)?;
        failure.map_or(Ok(()), Err)
    }

    pub(crate) fn origins_through(
        &self,
        remote: &Remote,
        query: &OriginQuery,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<OriginReport>, GitError> {
        let request = Request::Stream(StreamCall::OriginCandidates {
            repo: remote.id(),
            query: query.clone(),
        });
        remote.stream(&request, cancelled, &mut |_| {}, None)
    }

    pub(crate) fn scan_through(
        &self,
        remote: &Remote,
        path: &str,
        stop: &dyn Fn() -> bool,
        send: &dyn Fn(WorktreeScanChunk),
    ) -> Result<(), GitError> {
        let request = Request::Stream(StreamCall::ScanWorktreeRemoval {
            repo: remote.id(),
            path: path.to_owned(),
        });
        let mut failure = None;
        let mut seen = 0;
        remote.stream::<()>(
            &request,
            stop,
            &mut each(&mut failure, |chunk| {
                use crate::WorktreeScanStage;
                let stage = match &chunk {
                    WorktreeScanChunk::Changes { .. } => WorktreeScanStage::Changes,
                    WorktreeScanChunk::Submodules { .. } => WorktreeScanStage::Submodules,
                    WorktreeScanChunk::Unpushed { .. } => WorktreeScanStage::Unpushed,
                    WorktreeScanChunk::Failed { stage, .. } => *stage,
                    _ => return,
                };
                seen |= 1 << (stage as u8);
                if !stop() {
                    send(chunk);
                }
            }),
            None,
        )?;
        if let Some(err) = failure {
            return Err(err);
        }
        if seen != 7 && !stop() {
            return Err(GitError::Unavailable(
                "The worktree scan ended before every stage arrived.".into(),
            ));
        }
        Ok(())
    }
}
