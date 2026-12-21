use super::*;
use std::sync::atomic::AtomicUsize;

fn session(state: &AppState, shows: Arc<AtomicUsize>) -> (Remote, crate::agent_events::Sink) {
    session_on(
        state,
        shows,
        Host::Loopback("fixture".into()),
        Arc::default(),
    )
}

fn session_on(
    state: &AppState,
    shows: Arc<AtomicUsize>,
    host: Host,
    paths: Arc<Mutex<Vec<String>>>,
) -> (Remote, crate::agent_events::Sink) {
    serving(state, shows, host, paths, None)
}

type Pause = (
    std::sync::mpsc::Sender<()>,
    Mutex<std::sync::mpsc::Receiver<()>>,
);

fn serving(
    state: &AppState,
    shows: Arc<AtomicUsize>,
    host: Host,
    paths: Arc<Mutex<Vec<String>>>,
    close: Option<Pause>,
) -> (Remote, crate::agent_events::Sink) {
    let sink = crate::agent_events::Sink {
        launch: Arc::default(),
        host: host.clone(),
        remotes: Arc::downgrade(&state.remotes),
        journal: state.journal.clone(),
        events: state.events.clone(),
        rows: state.cached_rows.clone(),
    };
    let (input, send) = std::io::pipe().unwrap();
    let (receive, output) = std::io::pipe().unwrap();
    std::thread::spawn(move || {
        let id = std::sync::atomic::AtomicU32::new(1);
        agent::serve(
            input,
            output,
            |_| {},
            |request, call| {
                let entry = crate::SafetyEntry {
                    repo: RepoId(1),
                    id: 1,
                    description: "fixture".into(),
                    undoable: true,
                };
                match serde_json::from_value::<Request>(request).unwrap() {
                    Request::Close { .. } => {
                        if let Some((entered, resume)) = &close {
                            entered.send(()).unwrap();
                            resume.lock().recv_timeout(Duration::from_secs(5)).unwrap();
                            id.fetch_add(1, Ordering::SeqCst);
                        }
                        answer(Ok(true))
                    }
                    Request::Open { path, .. } => {
                        paths.lock().push(path.clone());
                        answer(Ok(Opened {
                            summary: RepoSummary {
                                repo: RepoId(id.load(Ordering::SeqCst)),
                                name: "fixture".into(),
                                root: path,
                                is_bare: false,
                                head: git_engine::Head::Unborn {
                                    name: "main".into(),
                                },
                                branches: vec![],
                                tags: vec![],
                                status: Default::default(),
                                state: git_engine::RepoState::Clean,
                                index_lock: None,
                                tag_group_separator: "/".into(),
                            },
                            preferences: true,
                            packed_lines: true,
                            verified_cleanup: true,
                            checked_editor: true,
                            verified_export: true,
                            group_reads: true,
                            stage_snapshot: true,
                            bulk_modes: true,
                            fetch_target: true,
                            diff_preview: true,
                            native_roots: true,
                            lane: None,
                            common_dir: None,
                            graph_wire: None,
                        }))
                    }
                    Request::Scan { .. } => {
                        for path in ["/p/a/b", r"/p/a\b"] {
                            call.required_chunk(to_raw(&git_engine::discover::Found {
                                path: path.into(),
                                name: "test".into(),
                                bare: false,
                            }));
                        }
                        answer(Ok(()))
                    }
                    Request::PullProbe { root } => {
                        paths.lock().push(root);
                        answer(Ok(Some(false)))
                    }
                    Request::Stream(_) => answer(Ok(())),
                    Request::SafetyLog => answer(Ok(vec![entry])),
                    Request::Undo { .. } => answer(Ok(entry)),
                    Request::Show { .. } => {
                        shows.fetch_add(1, Ordering::Relaxed);
                        answer(Ok(()))
                    }
                    _ => Err(to_raw(&GitError::Unavailable("transport failed".into()))),
                }
            },
        )
        .unwrap();
    });
    let agent = Arc::new(Agent {
        launch: sink.launch.clone(),
        visibility: Mutex::new(Some(None)),
        host: host.clone(),
        key: None,
        pid: 0,
        client: Some(Arc::new(agent::Client::connect(receive, send).unwrap())),
        leaving: Arc::default(),
        words: Arc::default(),
    });
    state.agents.lock().insert(host, agent.clone());
    let remote = Remote {
        undo: Arc::default(),
        agent,
        id: RepoId(1),
        preferences: true,
        verified_cleanup: true,
        checked_editor: true,
        verified_export: true,
        group_reads: true,
        stage_snapshot: true,
        bulk_modes: true,
        fetch_target: true,
        diff_preview: true,
        packed_lines: true,
        graph_wire: Some(crate::graph_wire::WIRE_VERSION),
    };
    (remote, sink)
}

#[test]
fn incomplete_agent_scan_is_not_a_clean_worktree() {
    let state = AppState::new();
    let remote = session(&state, Arc::default()).0;
    assert!(
        matches!(state.scan_through(&remote, "path", &|| false, &|_| {}), Err(GitError::Unavailable(message)) if message.contains("every stage"))
    );
    assert!(
        state
            .scan_through(&remote, "path", &|| true, &|_| {})
            .is_ok()
    );
}

#[test]
fn old_undo_cannot_target_a_new_launch() {
    let state = AppState::new();
    let repo = RepoId(4);
    let first = session(&state, Arc::default()).0;
    state.remotes.write().insert(repo, first);
    let id = state.safety_log()[0].id;
    assert_eq!(id, state.safety_log()[0].id);
    let second = session(&state, Arc::default()).0;
    state.remotes.write().insert(repo, second);
    let fresh = state.safety_log()[0].id;
    assert!(state.undo_entry(repo, id).is_err());
    assert_eq!(state.undo_entry(repo, fresh).unwrap().id, fresh);
}

#[test]
fn retired_sink_cannot_address_the_new_launch() {
    let state = AppState::new();
    let (first, old) = session(&state, Arc::default());
    let (current, new) = session(&state, Arc::default());
    state.remotes.write().insert(RepoId(4), current);
    let mut heard = state.subscribe();
    let notice = serde_json::json!({"WatchLimited":{"repo":1,"error":"limit"}});
    old.take(notice.clone());
    assert!(heard.try_recv().is_err());
    state.remotes.write().insert(RepoId(7), first.clone());
    old.take(notice.clone());
    assert!(matches!(
        heard.try_recv(),
        Ok(crate::AppEvent::WatchLimited {
            repo: RepoId(7),
            ..
        })
    ));
    assert!(
        state
            .adopt(
                &first.agent,
                &Request::Open {
                    path: "late".into(),
                    compact: false
                },
                None,
                state.closes_so_far()
            )
            .is_err()
    );
    new.take(notice);
    assert!(matches!(
        heard.try_recv(),
        Ok(crate::AppEvent::WatchLimited {
            repo: RepoId(4),
            ..
        })
    ));
}

#[test]
fn graph_failure_is_distinct_from_a_missing_generation() {
    let state = AppState::new();
    let remote = session(&state, Arc::default()).0;
    state.remotes.write().insert(RepoId(4), remote);
    assert!(state.try_graph_window_wire(RepoId(4), 1, 0, 1).is_err());
    state
        .remotes
        .write()
        .get_mut(&RepoId(4))
        .unwrap()
        .graph_wire = None;
    assert!(state.try_graph_window_wire(RepoId(4), 1, 0, 1).is_err());
}

#[test]
fn hidden_agent_needs_no_repeated_show() {
    let state = AppState::new();
    let count = Arc::new(AtomicUsize::default());
    let remote = session(&state, count.clone()).0;
    state.remotes.write().insert(RepoId(4), remote);
    for _ in 0..64 {
        state.show_repository(None);
    }
    assert_eq!(count.load(Ordering::Relaxed), 0);
    state.show_repository(Some(RepoId(4)));
    state.show_repository(None);
    assert_eq!(count.load(Ordering::Relaxed), 2);
}

#[test]
fn a_terminal_client_stops_the_monitor() {
    let (input, mut output) = std::io::pipe().unwrap();
    let welcome = agent::FromAgent::Welcome {
        protocol: agent::PROTOCOL,
        version: "fixture".into(),
    };
    agent::write_frame(&mut output, &welcome).unwrap();
    let client = Arc::new(agent::Client::connect(input, std::io::sink()).unwrap());
    agent::write_frame(&mut output, &welcome).unwrap();
    let start = Instant::now();
    while !client.is_gone() && start.elapsed() < Duration::from_secs(2) {
        std::thread::yield_now();
    }
    assert!(client.is_gone());
    let mut polls = 0;
    assert!(!monitor_connection(
        &Arc::downgrade(&client),
        || {
            polls += 1;
            polls > 3
        },
        Duration::from_secs(1),
        Duration::from_secs(1),
        Duration::ZERO
    ));
}

#[test]
fn handshake_timeout_does_not_wait_for_pipe_eof() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel::<()>();
    let (done, finished) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let result = during_handshake(&mut child, Duration::from_millis(10), move || {
            receive.recv()
        });
        let _ = child.wait();
        let _ = done.send(result.is_none());
    });
    let timed_out = finished.recv_timeout(Duration::from_secs(2));
    drop(send);
    worker.join().unwrap();
    assert_eq!(timed_out, Ok(true));
}

#[test]
fn remote_open_probe_and_reconnect_preserve_the_same_path() {
    for (url, native) in [
        ("ssh://box/s/lib%2520x", "/s/lib%20x"),
        ("ssh://box/s/lib%20x", "/s/lib x"),
        ("ssh://box/s/%23a%5Cb", r"/s/#a\b"),
        ("//wsl$/Ubuntu/s/X", "/s/X"),
        ("//wsl.localhost/ubuntu/s/x", "/s/x"),
    ] {
        let state = AppState::new();
        let host = Host::of(Path::new(url)).unwrap();
        let paths = Arc::new(Mutex::new(Vec::new()));
        let (old, _) = session_on(&state, Arc::default(), host.clone(), paths.clone());
        let opened = state.open_repository_on(&host, Path::new(url)).unwrap();
        let root = Path::new(&opened.root);
        assert_eq!(state.registered_root(root), Some(opened.repo));
        assert_eq!(state.pull_probe(root).unwrap(), Some(false));
        let (new, _) = session_on(&state, Arc::default(), host, paths.clone());
        assert!(
            state
                .reconnect(opened.repo, &old, false)
                .unwrap()
                .same_route(&new)
        );
        assert_eq!(paths.lock().as_slice(), [native, native, native]);
    }
}

#[test]
fn wsl_scan_never_offers_a_backslash_sibling() {
    let state = AppState::new();
    let root = Path::new("//wsl$/Ubuntu/p");
    let host = Host::of(root).unwrap();
    session_on(&state, Arc::default(), host.clone(), Arc::default());
    let mut hits = Vec::new();
    let result = state.find_repositories_through(&host, root, 3, &|| false, &mut |hit| {
        hits.push(host.agent_path(&hit.path));
        true
    });
    assert_eq!(hits, ["/p/a/b"]);
    assert!(matches!(result, Err(GitError::InvalidState(_))));
}

#[test]
fn reopen_waits_for_the_previous_agent_close() {
    let state = AppState::new();
    let host = Host::Loopback("pause".into());
    let (entered, paused) = std::sync::mpsc::channel();
    let (resume, wait) = std::sync::mpsc::channel();
    serving(
        &state,
        Arc::default(),
        host.clone(),
        Arc::default(),
        Some((entered, Mutex::new(wait))),
    );
    let open = || {
        state
            .open_repository_on(&host, Path::new("same"))
            .unwrap()
            .repo
    };
    let first = open();
    std::thread::scope(|scope| {
        scope.spawn(|| state.close_repository(first));
        paused.recv_timeout(Duration::from_secs(3)).unwrap();
        let (done, receive) = std::sync::mpsc::channel();
        scope.spawn(move || done.send(open()).unwrap());
        let early = receive.recv_timeout(Duration::from_millis(150));
        resume.send(()).unwrap();
        let second =
            early.unwrap_or_else(|_| receive.recv_timeout(Duration::from_secs(3)).unwrap());
        assert_eq!(state.remote(second).unwrap().id, RepoId(2));
    });
}

#[test]
fn old_loss_cannot_hide_a_healthy_replacement() {
    let state = AppState::new();
    let (old, _) = session(&state, Arc::default());
    let lost = state.on_agent_loss(old.host(), &old.agent.launch);
    state.remotes.write().insert(RepoId(7), old);
    let (new, _) = session(&state, Arc::default());
    let mut heard = state.subscribe();
    lost("old".into());
    assert!(heard.try_recv().is_err());
    state.on_agent_loss(new.host(), &new.agent.launch)("new".into());
    assert!(matches!(
        heard.try_recv(),
        Ok(crate::AppEvent::Backend {
            state: BackendState::Lost { .. },
            ..
        })
    ));
}

#[test]
fn process_exit_retires_calls_before_inherited_stdout_closes() {
    let (input, mut held) = std::io::pipe().unwrap();
    agent::write_frame(
        &mut held,
        &agent::FromAgent::Welcome {
            protocol: agent::PROTOCOL,
            version: "test".into(),
        },
    )
    .unwrap();
    let client = agent::Client::connect(input, std::io::sink()).unwrap();
    let (tell, lost) = std::sync::mpsc::channel();
    let child = Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let spawned = Spawned {
        child,
        words: Arc::default(),
        listener: std::thread::spawn(|| std::thread::sleep(Duration::from_millis(100))),
    };
    let agent = Agent::watch(
        &Host::Loopback("test".into()),
        client,
        spawned,
        move |_| tell.send(()).unwrap(),
        None,
    );
    let connection = agent.client.clone().unwrap();
    let caller = std::thread::spawn(move || connection.call(Value::Null, None));
    lost.recv_timeout(Duration::from_secs(5)).unwrap();
    let gone = agent.is_gone();
    drop(held);
    assert!(caller.join().unwrap().is_err());
    assert!(gone);
}
