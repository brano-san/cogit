#![allow(clippy::unwrap_used, clippy::expect_used)]

use app_state::{AppState, Host};
use git_engine::WorktreeView;
use serde::Serialize;
use serde_json::Value;

fn loopback() -> Host {
    Host::Loopback(env!("CARGO_BIN_EXE_cogit-agent").into())
}

fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

fn without_id(summary: &app_state::RepoSummary) -> Value {
    let mut value = json(summary);
    value.as_object_mut().unwrap().remove("repo");
    value
}

fn changed() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(3).unwrap();
    f.write_file("file0.txt", "edited\n").unwrap();
    f.write_file("new.txt", "new\n").unwrap();
    f.git(&["add", "new.txt"]).unwrap();
    f
}

#[test]
fn compact_replies_are_opt_in_and_decode_as_the_same_dtos() {
    use std::process::{Command, Stdio};
    let f = changed();
    f.git(&["tag", "release/1"]).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cogit-agent"))
        .arg("serve")
        .env("COGIT_INSIDE_AGENT", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let client =
        agent::Client::connect(child.stdout.take().unwrap(), child.stdin.take().unwrap()).unwrap();
    let call = |request| client.call(request, None).unwrap().unwrap();
    let opened = |compact| {
        let mut request = serde_json::json!({"Open":{"path":f.path()}});
        if compact {
            request["Open"]["compact"] = true.into();
        }
        let answer = call(request);
        let value: Value = serde_json::from_str(answer.get()).unwrap();
        assert_eq!(value["verified_cleanup"], true);
        assert_eq!(value["packed_lines"], true);
        assert_eq!(value["fetch_target"], true);
        assert_eq!(value["diff_preview"], true);
        let summary: app_state::RepoSummary =
            serde_json::from_value(value["summary"].clone()).unwrap();
        (answer.get().len(), summary)
    };
    let (plain, old) = opened(false);
    let (packed, new) = opened(true);
    assert_eq!(json(&old), json(&new));
    assert!(packed < plain, "{packed} vs {plain}");
    let repo = old.repo;
    let compare = |mut request: Value, decode: fn(&str) -> Value| {
        let old = call(request.clone());
        let args = request["Repo"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap();
        args["compact"] = true.into();
        let new = call(request);
        assert_eq!(decode(old.get()), decode(new.get()));
        assert!(new.get().len() < old.get().len());
    };
    compare(
        serde_json::json!({"Repo":{"repo_refs":{"repo":repo}}}),
        |s| json(&serde_json::from_str::<app_state::RepoRefs>(s).unwrap()),
    );
    compare(
        serde_json::json!({"Repo":{"commit_files":{"repo":repo,"rev":"HEAD"}}}),
        |s| json(&serde_json::from_str::<Vec<git_engine::FileEntry>>(s).unwrap()),
    );
    compare(
        serde_json::json!({"Repo":{"worktree_files":{"repo":repo,"view":{}}}}),
        |s| json(&serde_json::from_str::<git_engine::WorktreeFiles>(s).unwrap()),
    );
    let remote = AppState::new();
    let id = remote
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let spec = git_engine::DiffSpec::WorkTreeVsIndex;
    let options = diff_engine::DiffOptions::default();
    let paths = vec!["file0.txt".to_owned()];
    let legacy = |name: &str, args: Value| {
        let response = call(serde_json::json!({"Repo":{(name):args}}));
        serde_json::from_str::<Value>(response.get()).unwrap()
    };
    assert_eq!(
        legacy(
            "diff_file",
            serde_json::json!({"repo":repo,"path":paths[0],"spec":spec,"options":options})
        ),
        json(&remote.diff_file(id, &spec, &paths[0], &options).unwrap())
    );
    assert_eq!(
        legacy(
            "diff_files",
            serde_json::json!({"repo":repo,"paths":paths,"spec":spec,"options":options,"request":0})
        ),
        json(&remote.diff_files(id, &spec, &paths, &options, 0).unwrap())
    );
    assert_eq!(
        legacy(
            "blame",
            serde_json::json!({"repo":repo,"path":paths[0],"rev":"HEAD"})
        ),
        json(&remote.blame(id, &paths[0], "HEAD").unwrap())
    );
    drop(client);
    assert!(child.wait().unwrap().success());
}

#[test]
fn paired_agent_preserves_file_and_graph_results_and_gates_cleanup() {
    let legacy = std::env::var_os("COGIT_TEST_LEGACY_AGENT");
    let host = legacy
        .as_ref()
        .map_or_else(loopback, |path| Host::Loopback(path.into()));
    for (f, merging) in [
        (test_fixtures::diamond().unwrap(), false),
        (test_fixtures::conflicted().unwrap(), true),
    ] {
        f.write_file("base.txt", "changed\n").unwrap();
        f.write_file("α.txt", "test\n").unwrap();
        std::fs::write(f.path().join("preview.png"), b"\x89PNG\r\n\x1a\nold").unwrap();
        f.git(&["add", "preview.png"]).unwrap();
        std::fs::write(f.path().join("preview.png"), b"\x89PNG\r\n\x1a\nnew").unwrap();
        let (local, remote) = (AppState::new(), AppState::new());
        let near = local.open_repository(f.path()).unwrap();
        let far = remote.open_repository_on(&host, f.path()).unwrap();
        assert_eq!(without_id(&near), without_id(&far));
        let (x, y) = (near.repo, far.repo);
        assert_eq!(
            without_id(&local.reread_repository(x).unwrap()),
            without_id(&remote.reread_repository(y).unwrap())
        );
        let files = |state: &AppState, id| {
            json(&(
                state.repo_refs(id).unwrap(),
                state.repo_status(id).unwrap(),
                state.worktree_files(id, WorktreeView::default()).unwrap(),
                state.commit_files(id, "HEAD").unwrap(),
                state.compare_files(id, "HEAD~1", "HEAD").unwrap(),
                state.review_files(id, "HEAD~1", "HEAD", false).unwrap(),
                state.commit_files(id, "bogus_revs").unwrap_err(),
            ))
        };
        assert_eq!(files(&local, x), files(&remote, y));
        assert_eq!(
            local.fetch_target(x).unwrap(),
            remote.fetch_target(y).unwrap()
        );
        let spec = git_engine::DiffSpec::WorkTreeVsIndex;
        let options = diff_engine::DiffOptions::default();
        for path in ["base.txt", "preview.png"] {
            let expected = local.diff_preview(x, &spec, path, &options).unwrap();
            let (diff, images) = remote.diff_preview(y, &spec, path, &options).unwrap();
            if path == "preview.png" && legacy.is_none() {
                assert!(matches!(images, Some((Some(_), Some(_)))));
            }
            let images = if legacy.is_some()
                && images.is_none()
                && matches!(diff, diff_engine::FileDiff::Image { .. })
            {
                Some(remote.image_sides(y, &spec, path).unwrap())
            } else {
                images
            };
            assert_eq!(json(&expected), json(&(diff, images)));
        }
        let folder = test_fixtures::tempdir().unwrap();
        let marker = folder.path().join("unrelated.txt");
        std::fs::write(&marker, "keep").unwrap();
        let path = folder.path().to_str().unwrap();
        let probe = remote.worktree_leftover(y, path);
        if legacy.is_some() {
            assert!(
                matches!(probe, Err(git_engine::GitError::Unavailable(_))),
                "{probe:?}"
            );
            assert!(matches!(
                remote.delete_worktree_leftover(y, path),
                Err(git_engine::GitError::Unavailable(_))
            ));
        } else {
            assert!(!probe.unwrap());
            assert!(remote.delete_worktree_leftover(y, path).is_err());
        }
        assert_eq!(std::fs::read_to_string(marker).unwrap(), "keep");
        let generation = remote.begin_graph();
        let mut last = None;
        remote
            .stream_commits(y, &Default::default(), generation, |progress| {
                last = Some(json(&progress));
                true
            })
            .unwrap();
        let last = last.unwrap();
        assert_eq!(last["isLast"], true);
        let tree = remote.graph_working_tree(y, generation);
        assert_eq!(tree.is_some(), merging);
        if legacy.is_none() {
            assert_eq!(last.get("workingTree"), Some(&json(&tree)));
        }
        for (from, count) in [(0, 200), (1, 2)] {
            let window = remote.graph_window(y, generation, from, count).unwrap();
            assert_eq!(
                remote.graph_window_wire(y, generation, from, count),
                diff_engine::base64(&app_state::graph_wire::encode(&window))
            );
        }
    }
}

#[test]
fn a_repository_opened_through_the_agent_reads_as_the_local_one() {
    let f = changed();
    let (local, remote) = (AppState::new(), AppState::new());
    let near = local.open_repository(f.path()).unwrap();
    let far = remote.open_repository_on(&loopback(), f.path()).unwrap();

    assert!(remote.is_remote(far.repo));
    assert_eq!(local.is_remote(near.repo), cfg!(feature = "loopback"));
    assert_eq!(without_id(&far), without_id(&near));
    assert_eq!(
        json(&remote.repo_status(far.repo).unwrap()),
        json(&local.repo_status(near.repo).unwrap())
    );
    assert_eq!(
        json(
            &remote
                .worktree_files(far.repo, WorktreeView::default())
                .unwrap()
        ),
        json(
            &local
                .worktree_files(near.repo, WorktreeView::default())
                .unwrap()
        )
    );
    assert_eq!(
        json(&remote.repo_refs(far.repo).unwrap()),
        json(&local.repo_refs(near.repo).unwrap())
    );
    let row = |state: &AppState| {
        let mut rows = json(&state.overviews());
        rows[0].as_object_mut().unwrap().remove("repo");
        rows
    };
    assert_eq!(row(&remote), row(&local));
    assert_eq!(row(&remote)[0]["dirty"], true);
}

#[test]
fn trusting_an_agent_submodule_writes_only_its_root_once() {
    let name = "trusting_an_agent_submodule_writes_only_its_root_once";
    let Some(path) = std::env::var_os("COGIT_TEST_TRUST_CONFIG") else {
        let home = test_fixtures::tempdir().unwrap();
        let config = home.path().join(".gitconfig");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .env("COGIT_TEST_TRUST_CONFIG", &config)
            .env("GIT_CONFIG_GLOBAL", &config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .args(["--exact", name])
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    assert_eq!(std::env::var_os("GIT_CONFIG_GLOBAL"), Some(path.clone()));
    let f = test_fixtures::with_submodule().unwrap();
    let state = AppState::new();
    let owner = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let child = state.open_submodule(owner, "vendor/lib").unwrap().repo;
    assert!(state.is_remote(child));
    assert_eq!(state.agent_process_id(owner), state.agent_process_id(child));
    state.health(owner).unwrap();
    state.trust_directory(child).unwrap();
    state.trust_directory(child).unwrap();
    let config = std::fs::read_to_string(&path).unwrap();
    let target = git_engine::slash_path(&state.get(child).unwrap().root);
    assert_eq!(config.matches(&target).count(), 1, "{config}");
    assert_eq!(config.matches("directory =").count(), 1, "{config}");
    let lock = std::path::PathBuf::from(path).with_file_name(".gitconfig.lock");
    std::fs::write(&lock, "").unwrap();
    let git_engine::GitError::Command(failure) = state.trust_directory(owner).unwrap_err() else {
        panic!("expected the original Git error");
    };
    assert!(failure.command.contains("safe.directory"));
    assert_ne!(failure.exit_code.unwrap(), 0);
    assert!(failure.stderr.contains("lock"), "{failure:?}");
    assert!(!state.health(owner).unwrap().iter().any(|finding| {
        matches!(
            finding.issue,
            git_engine::HealthIssue::UnsafeDirectory { .. }
        )
    }));
}

#[test]
fn an_error_in_the_agent_arrives_as_the_same_git_error() {
    let folder = test_fixtures::tempdir().unwrap();
    let near = AppState::new().open_repository(folder.path()).unwrap_err();
    let far = AppState::new()
        .open_repository_on(&loopback(), folder.path())
        .unwrap_err();
    assert_eq!(json(&far), json(&near));
}

#[test]
fn local_and_agent_repositories_keep_their_own_ids() {
    let (one, two, three) = (
        test_fixtures::linear(1).unwrap(),
        changed(),
        test_fixtures::linear(2).unwrap(),
    );
    let state = AppState::new();
    let host = loopback();
    let near = state.open_repository(one.path()).unwrap();
    let first = state.open_repository_on(&host, two.path()).unwrap();
    let second = state.open_repository_on(&host, three.path()).unwrap();

    let pid = state.agent_process_id(first.repo).unwrap();
    assert_eq!(state.agent_process_id(second.repo), Some(pid));
    let ids = [near.repo, first.repo, second.repo];
    assert_eq!(
        ids.len(),
        ids.iter().collect::<std::collections::HashSet<_>>().len()
    );
    assert_eq!(state.repo_status(near.repo).unwrap().unstaged, 0);
    assert_eq!(state.repo_status(first.repo).unwrap().unstaged, 1);
    assert_eq!(state.repo_status(second.repo).unwrap().unstaged, 0);
    assert_eq!(state.get(first.repo).unwrap().root, dunce_root(two.path()));
}

#[test]
fn a_closed_agent_repository_answers_like_a_closed_local_one() {
    let f = changed();
    let state = AppState::new();
    let far = state.open_repository_on(&loopback(), f.path()).unwrap();
    assert!(state.close_repository(far.repo));
    assert!(!state.is_remote(far.repo));

    let near = AppState::new();
    let gone = near.open_repository(f.path()).unwrap();
    near.close_repository(gone.repo);
    assert_eq!(
        json(&state.repo_status(far.repo).unwrap_err()),
        json(&near.repo_status(gone.repo).unwrap_err())
    );
}

fn dunce_root(path: &std::path::Path) -> std::path::PathBuf {
    let state = AppState::new();
    let repo = state.open_repository(path).unwrap().repo;
    state.get(repo).unwrap().root
}

const BY_HAND: [&str; 18] = [
    "move_to_trash",
    "start_merge_tool",
    "presets_for",
    "export_preset",
    "install_preset",
    "build_graph",
    "graph_window_wire",
    "search_contents",
    "origin_candidates",
    "scan_worktree_removal",
    "show_repository",
    "undo_last",
    "undo_entry",
    "open_submodule",
    "reread_repository",
    "open_worktree",
    "config_file",
    "save_config_file",
];

const ON_WINDOWS: [(&str, &str); 24] = [
    (
        "try_graph_window_wire",
        "selects compact or named window RPC on the desktop",
    ),
    (
        "stream_commits",
        "paces IPC progress locally or requests paced progress from the agent",
    ),
    (
        "refresh_repository",
        "rebinds the desktop ID and delegates the reread to its backend",
    ),
    ("background_turn", "the queue of Windows"),
    ("cancel_merge_tool", "the merge tool runs on Windows"),
    ("merge_tools_running", "the merge tool runs on Windows"),
    (
        "start_diff_tool",
        "a Windows program on Windows paths; refused for a WSL repository (R-955)",
    ),
    (
        "run_user_command",
        "the user's own program, run on Windows with Windows paths (F-954)",
    ),
    (
        "preview_user_command",
        "expands desktop paths; Git metadata is routed",
    ),
    (
        "repository_tools",
        "reads desktop trust settings; the command file is routed",
    ),
    (
        "trust_repository_tools",
        "writes desktop trust settings against a routed file hash",
    ),
    // The patch is made by routed `format_patches` / `worktree_patch`; only the file the
    // user chose, or the text for the clipboard, is on the Windows side (F-948).
    ("save_commit_patches", "writes the patch to a Windows path"),
    ("commit_patch_text", "patch text for the Windows clipboard"),
    ("save_worktree_patch", "writes the patch to a Windows path"),
    (
        "ci_statuses",
        "hosting API calls with the Windows password store; the remote URL is routed",
    ),
    (
        "generate_commit_message",
        "the AI request with the Windows password store; the staged diff is routed (F-962)",
    ),
    (
        "worktree_patch_text",
        "patch text for the Windows clipboard",
    ),
    ("agent_process_id", "the agent process itself"),
    ("is_remote", "the routing table itself"),
    ("close_repository", "the registry; tells the agent itself"),
    ("unregister", "the registry"),
    ("get", "the registry"),
    ("root_of", "the registry"),
    ("forget_row", "the Windows tree-row cache"),
];

fn repo_methods() -> Vec<String> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for piece in text.split("pub fn ").skip(1) {
            let name: String = piece
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let params = piece.split(")").next().unwrap_or_default();
            if !name.is_empty() && params.contains("RepoId") && params.contains("&self") {
                found.push(name);
            }
        }
    }
    found
}

fn routed() -> Vec<String> {
    let routes = include_str!("../src/routes.rs");
    let list = routes.split("routed! {").nth(1).unwrap();
    list.lines()
        .filter_map(|line| line.trim().strip_prefix("fn "))
        .map(|rest| rest.split('(').next().unwrap().to_owned())
        .collect()
}

#[test]
fn every_repository_method_goes_through_the_agent_or_says_why_not() {
    let routed = routed();
    let accounted = |name: &str| {
        routed.iter().any(|r| r == name)
            || BY_HAND.contains(&name)
            || ON_WINDOWS.iter().any(|(n, _)| *n == name)
    };
    let mut strays: Vec<String> = repo_methods()
        .into_iter()
        .filter(|name| !accounted(name))
        .collect();
    strays.sort();
    strays.dedup();
    assert!(
        strays.is_empty(),
        "INV-13: a method taking RepoId goes into routed! (src/routes.rs) or into a list of \
         this test with the reason it stays on Windows: {strays:?}"
    );
    assert!(
        routed.len() > 150,
        "routed! lost its list: {}",
        routed.len()
    );
}

fn graph_of(state: &AppState, repo: app_state::RepoId) -> (Value, Vec<Value>) {
    let generation = state.begin_graph();
    let mut steps = Vec::new();
    let skipped = state
        .build_graph(
            repo,
            &git_engine::CommitQuery::default(),
            generation,
            7,
            |progress| {
                steps.push(json(&progress));
                true
            },
        )
        .unwrap();
    let window = state.graph_window(repo, generation, 0, 100).unwrap();
    assert!(window.complete);
    assert_eq!(
        state.graph_window_wire(repo, generation, 0, 100),
        diff_engine::base64(&app_state::graph_wire::encode(&window))
    );
    assert_eq!(
        state.graph_window_wire(repo, generation.wrapping_add(1), 0, 100),
        ""
    );
    (json(&(skipped, window)), steps)
}

#[test]
fn streamed_progress_carries_the_working_tree_locally_and_through_the_agent() {
    for (f, merging) in [
        (test_fixtures::conflicted().unwrap(), true),
        (test_fixtures::linear(3).unwrap(), false),
    ] {
        for remote in [false, true] {
            let state = AppState::new();
            let repo = if remote {
                state.open_repository_on(&loopback(), f.path())
            } else {
                state.open_repository(f.path())
            }
            .unwrap()
            .repo;
            for _ in 0..2 {
                let generation = state.begin_graph();
                let mut updates = Vec::new();
                state
                    .stream_commits(repo, &Default::default(), generation, |update| {
                        updates.push(json(&update));
                        true
                    })
                    .unwrap();
                let last = updates.last().unwrap();
                assert_eq!(last["isLast"], true);
                let row = state.graph_working_tree(repo, generation);
                assert_eq!(row.is_some(), merging);
                assert_eq!(last.get("workingTree"), Some(&json(&row)));
            }
        }
    }
}

#[test]
fn a_graph_walked_in_the_agent_arrives_as_the_local_one() {
    let f = test_fixtures::linear(30).unwrap();
    let (local, remote) = (AppState::new(), AppState::new());
    let near = local.open_repository(f.path()).unwrap().repo;
    let far = remote
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;

    let (near_graph, near_steps) = graph_of(&local, near);
    let (far_graph, far_steps) = graph_of(&remote, far);
    assert_eq!(far_graph, near_graph);
    assert_eq!(far_steps, near_steps);
    assert!(far_steps.len() > 1, "{far_steps:?}");
}

#[test]
fn a_graph_the_window_gives_up_on_stops_in_the_agent() {
    let f = test_fixtures::linear(200).unwrap();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let generation = state.begin_graph();
    let mut heard = 0;
    state
        .build_graph(
            repo,
            &git_engine::CommitQuery::default(),
            generation,
            1,
            |_| {
                heard += 1;
                false
            },
        )
        .unwrap();
    assert_eq!(heard, 1);
    let (graph, _) = graph_of(&state, repo);
    assert!(graph.to_string().contains("\"complete\":true"));
}

#[test]
fn a_command_and_a_change_in_the_agent_reach_the_window() {
    let f = changed();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    state.show_repository(Some(repo));
    let mut events = state.subscribe();

    state.stage_paths(repo, &["file0.txt".to_owned()]).unwrap();
    let rows = state.command_rows();
    assert!(
        rows.iter().any(|row| row.command.contains("add")),
        "{rows:?}"
    );
    let mut recorded = false;
    let mut changed = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while state.watcher_is_quiet(repo) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    f.write_file("later.txt", "later\n").unwrap();
    while !(recorded && changed) && std::time::Instant::now() < deadline {
        match events.try_recv() {
            Ok(app_state::AppEvent::CommandRecorded(notice)) => {
                recorded |= state.command_outcome(notice.id).is_some();
            }
            Ok(app_state::AppEvent::RepoChanged {
                repo: changed_repo, ..
            }) => {
                changed |= changed_repo == repo;
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    assert!(recorded, "no command reached the window's journal");
    assert!(
        changed,
        "no change reached the window from the agent's watcher"
    );
}

fn kill(pid: u32) {
    let status = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output()
    };
    assert!(status.unwrap().status.success());
}

#[test]
fn a_lost_agent_is_told_and_a_refresh_starts_it_again() {
    let f = changed();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let mut events = state.subscribe();
    kill(state.agent_process_id(repo).unwrap());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let reason = loop {
        assert!(
            std::time::Instant::now() < deadline,
            "no word of the lost agent"
        );
        match events.try_recv() {
            Ok(app_state::AppEvent::Backend {
                state: app_state::BackendState::Lost { reason },
                ..
            }) => break reason,
            Ok(_) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    assert!(reason.contains("exited"), "{reason}");
    let lost = state.repo_status(repo).unwrap_err();
    assert!(
        matches!(&lost, git_engine::GitError::Unavailable(text) if text.contains("F5")),
        "{lost:?}"
    );

    state.reread_repository(repo).unwrap();
    assert_eq!(state.repo_status(repo).unwrap().unstaged, 1);
}

// Logs of 0.13.6 and 0.14.0: `agent lost … exit code 1073807364` at ERROR a moment before
// `cogit stopped`, when Windows ended the session and took wsl.exe first (R-1013).
#[test]
fn an_agent_ended_with_the_session_is_not_lost() {
    let f = changed();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let mut events = state.subscribe();
    state.end_of_session(true);
    kill(state.agent_process_id(repo).unwrap());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while std::time::Instant::now() < deadline {
        match events.try_recv() {
            Ok(app_state::AppEvent::Backend {
                state: app_state::BackendState::Lost { reason },
                ..
            }) => panic!("told of a loss at the end of the session: {reason}"),
            Ok(_) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

#[test]
#[ignore = "needs WSL with git and a musl cogit-agent in COGIT_AGENT_BIN; distro in COGIT_TEST_DISTRO"]
fn a_repository_in_wsl_opens_through_its_agent() {
    let agent = std::fs::read(std::env::var("COGIT_AGENT_BIN").unwrap()).unwrap();
    app_state::provide_agent_binary(Box::leak(agent.into_boxed_slice()));
    let distro = std::env::var("COGIT_TEST_DISTRO").unwrap_or_else(|_| "Ubuntu-22.04".to_owned());
    let folder = format!("/tmp/cogit-wsl-test-{}", std::process::id());
    let made = std::process::Command::new("wsl.exe")
        .args(["-d", &distro, "-e", "sh", "-c"])
        .arg(r#"set -e; rm -rf "$1"; mkdir -p "$1"; cd "$1"; git init -q; git config user.name Cogit; git config user.email cogit@example.com; echo a > a.txt; echo b > b.txt; git add b.txt"#)
        .args(["sh", &folder])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");

    let state = AppState::new();
    let path = format!(r"\\wsl.localhost\{distro}{}", folder.replace('/', r"\"));
    let summary = state.open_repository(std::path::Path::new(&path)).unwrap();
    assert!(state.is_remote(summary.repo));
    assert_eq!(summary.root, path.replace('\\', "/"));
    let status = state.repo_status(summary.repo).unwrap();
    assert_eq!((status.staged, status.untracked), (1, 1), "{status:?}");

    let mut events = state.subscribe();
    state
        .write_hook(
            summary.repo,
            "pre-commit",
            "#!/bin/sh\nread -r parent < \"/proc/$PPID/comm\" && [ \"$parent\" = cogit-agent ] && kill -KILL \"$PPID\"\n",
            None,
        )
        .unwrap();
    let stopped = state.run_hook(
        summary.repo,
        "pre-commit",
        &git_engine::NetworkStop::default(),
    );
    assert!(
        matches!(stopped, Err(git_engine::GitError::Unavailable(_))),
        "{stopped:?}"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !matches!(
        events.try_recv(),
        Ok(app_state::AppEvent::Backend {
            state: app_state::BackendState::Lost { .. },
            ..
        })
    ) {
        assert!(
            std::time::Instant::now() < deadline,
            "no word of the lost agent"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(matches!(
        state.repo_status(summary.repo),
        Err(git_engine::GitError::Unavailable(_))
    ));
    state.reread_repository(summary.repo).unwrap();
    assert_eq!(state.repo_status(summary.repo).unwrap().untracked, 1);

    let wsl = |script: &str| {
        let out = std::process::Command::new("wsl.exe")
            .args(["-d", &distro, "-e", "sh", "-c", script, "sh", &folder])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    state
        .write_hook(
            summary.repo,
            "pre-commit",
            "#!/bin/sh\nuname -s > \"$(git rev-parse --git-dir)/hook-ran\"\n",
            None,
        )
        .unwrap();
    state
        .commit(
            summary.repo,
            &git_engine::CommitRequest {
                message: "first".to_owned(),
                amend: false,
                no_verify: false,
                strip_comments: false,
                signoff: false,
                only: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!(wsl(r#"cat "$1/.git/hook-ran""#).trim(), "Linux");

    let clone = format!("{path}-clone");
    let parent_folder = format!(r"\\wsl.localhost\{distro}\tmp");
    let request = git_engine::CloneRequest {
        source: path.clone(),
        target: clone.clone(),
        submodules: false,
        all_branches: true,
        branch: None,
        depth: None,
        skip_larger_than: None,
    };
    let mut lines = 0;
    let cloned = state
        .clone_repository(&request, None, &git_engine::NetworkStop::default(), |_| {
            lines += 1
        })
        .unwrap();
    assert_eq!(cloned, std::path::PathBuf::from(&clone));
    let listing = state
        .remote_branches(&path, None, Some(std::path::Path::new(&parent_folder)))
        .unwrap();
    assert!(listing.default_branch.is_some(), "{listing:?}");
    let copy = state.open_repository(&cloned).unwrap();
    assert!(state.is_remote(copy.repo));
    assert_eq!(wsl(r#"git -C "$1-clone" log --format=%s"#).trim(), "first");

    let fresh = format!("{path}-init");
    let made = state.init_repository(std::path::Path::new(&fresh)).unwrap();
    assert_eq!(made, std::path::PathBuf::from(&fresh));
    wsl(r#"test -d "$1-init/.git""#);

    let parent = format!(r"\\wsl.localhost\{distro}\tmp");
    let mut found = Vec::new();
    state
        .scan_for_repositories(
            std::path::Path::new(&parent),
            1,
            || false,
            |hit| {
                found.push(hit);
                true
            },
        )
        .unwrap();
    for (root, open) in [(&path, true), (&clone, true), (&fresh, false)] {
        let root = root.replace('\\', "/");
        let hit = found.iter().find(|hit| hit.root == root);
        assert_eq!(
            hit.map(|hit| hit.already_open),
            Some(open),
            "{root}: {found:?}"
        );
    }

    let helper = wsl(concat!(
        r#"printf 'protocol=https\nhost=h.example\n\n' | "#,
        r#"COGIT_CREDENTIAL_0_URL=https://h.example COGIT_CREDENTIAL_0_USERNAME=ann COGIT_CREDENTIAL_0_SECRET=pw "#,
        r#""$(ls -d "$HOME"/.cache/cogit/agent/*/cogit-agent | head -n 1)" cogit-credential 0 get"#
    ));
    assert!(
        helper.contains("username=ann") && helper.contains("password=pw"),
        "{helper}"
    );
    wsl(r#"rm -rf "$1" "$1-clone" "$1-init""#);
    assert!(state.close_repository(summary.repo));
}

/// M15 acceptance: a file changed in the distribution's own terminal shows in the panels
/// without Refresh. The loopback test covers the watcher in the agent; this one, inotify
/// on ext4 inside WSL, which is what a user of a WSL repository has.
#[test]
#[ignore = "needs WSL with git and a musl cogit-agent in COGIT_AGENT_BIN; distro in COGIT_TEST_DISTRO"]
fn a_change_made_inside_wsl_reaches_the_window_without_a_refresh() {
    let agent = std::fs::read(std::env::var("COGIT_AGENT_BIN").unwrap()).unwrap();
    app_state::provide_agent_binary(Box::leak(agent.into_boxed_slice()));
    let distro = std::env::var("COGIT_TEST_DISTRO").unwrap_or_else(|_| "Ubuntu-22.04".to_owned());
    let folder = format!("/tmp/cogit-wsl-watch-{}", std::process::id());
    let wsl = |script: &str| {
        let out = std::process::Command::new("wsl.exe")
            .args(["-d", &distro, "-e", "sh", "-c", script, "sh", &folder])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    wsl(
        r#"set -e; rm -rf "$1"; mkdir -p "$1"; cd "$1"; git init -q; git config user.name Cogit; git config user.email cogit@example.com; echo a > a.txt; git add a.txt; git commit -qm first"#,
    );

    let state = AppState::new();
    let path = format!(r"\\wsl.localhost\{distro}{}", folder.replace('/', r"\"));
    let repo = state
        .open_repository(std::path::Path::new(&path))
        .unwrap()
        .repo;
    assert!(state.is_remote(repo));
    state.show_repository(Some(repo));
    let mut events = state.subscribe();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while state.watcher_is_quiet(repo) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    wsl(r#"echo later > "$1/later.txt""#);
    let mut changed = false;
    while !changed && std::time::Instant::now() < deadline {
        match events.try_recv() {
            Ok(app_state::AppEvent::RepoChanged {
                repo: changed_repo, ..
            }) => changed = changed_repo == repo,
            Ok(_) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
    assert!(changed, "the change inside WSL never reached the window");
    assert_eq!(state.repo_status(repo).unwrap().untracked, 1);

    wsl(r#"rm -rf "$1""#);
    assert!(state.close_repository(repo));
}

#[test]
fn review_agent_preserves_autostash_and_automatic_maintenance() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["switch", "-c", "pick-this"]).unwrap();
    f.commit_file(1, "other.txt", "incoming\n").unwrap();
    f.git(&["switch", "-"]).unwrap();
    f.write_file("file0.txt", "staged work\n").unwrap();
    f.git(&["add", "file0.txt"]).unwrap();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    state
        .cherry_pick(repo, true, &["pick-this".into()])
        .unwrap();
    assert_eq!(
        f.git(&["show", ":file0.txt"]).unwrap().trim(),
        "staged work"
    );
    assert_eq!(
        f.git(&["show", "HEAD:other.txt"]).unwrap().trim(),
        "incoming"
    );
    let options = git_engine::GcOptions {
        automatic: true,
        clear_stashes: true,
        ..Default::default()
    };
    assert!(matches!(
        state.run_maintenance_with(repo, git_engine::MaintenanceTask::Gc, options, |_| {}),
        Err(git_engine::GitError::InvalidState(_))
    ));
}

#[test]
fn remote_command_failure_points_at_its_own_output() {
    let f = changed();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    for _ in 0..5 {
        let _ = git_engine::next_output_id();
    }
    let git_engine::GitError::Command(error) =
        state.stage_paths(repo, &["absent".into()]).unwrap_err()
    else {
        panic!()
    };
    assert_eq!(
        state.command_outcome(error.id).unwrap().command,
        error.command
    );
}

#[tokio::test]
async fn remote_write_forgets_the_cached_row() {
    let f = changed();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    assert_ne!(state.overviews()[0].branch.as_deref(), Some("fresh"));
    let permit = state
        .enqueue(repo, app_state::OperationKind::Branch, "Branch")
        .await;
    state.create_branch(repo, "fresh", None, true).unwrap();
    permit.finish(true);
    assert_eq!(state.overviews()[0].branch.as_deref(), Some("fresh"));
}

#[test]
fn remote_pulse_does_not_open_a_desktop_handle() {
    let f = changed();
    let state = AppState::new();
    state.open_repository_on(&loopback(), f.path()).unwrap();
    let _ = state.overviews();
    let _ = state.pulse(f.path());
    assert_eq!(state.repositories_held(), 0);
}

#[test]
fn wsl_aliases_have_one_pool_key() {
    let hosts =
        ["//wsl$/Ubuntu/x", "//wsl.localhost/ubuntu/X"].map(|p| Host::of(p.as_ref()).unwrap());
    assert_eq!(
        hosts
            .into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn agent_lists_and_opens_both_backslash_worktrees() {
    let fixture = test_fixtures::linear(3).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), fixture.path())
        .unwrap()
        .repo;
    let base = folder.path().canonicalize().unwrap();
    let paths = [base.join(r"a\b"), base.join("a/b")];
    for (path, start) in paths.iter().zip(["HEAD", "HEAD~1"]) {
        state
            .add_worktree(
                repo,
                path.to_str().unwrap(),
                &git_engine::WorktreeBranch::Detached {
                    start: Some(start.into()),
                },
            )
            .unwrap();
    }
    let entries = state.worktrees(repo, false).unwrap();
    let heads = paths.map(|path| {
        let path = path.to_str().unwrap();
        let entry = entries.iter().find(|row| row.path == path).unwrap();
        let opened = state.open_worktree(repo, path).unwrap();
        assert_eq!(opened.root, path);
        let git_engine::Head::Detached { oid } = opened.head else {
            panic!()
        };
        assert_eq!(entry.head, oid);
        oid
    });
    assert_ne!(heads[0], heads[1]);
}

#[test]
fn agent_preserves_literal_replacements_and_batches_selection_actions() {
    let fixture = changed();
    let path = "real\u{fffd}.txt";
    fixture.write_file(path, "plain\n").unwrap();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), fixture.path())
        .unwrap()
        .repo;
    let files = state.worktree_files(repo, WorktreeView::default()).unwrap();
    assert!(files.state.exact_paths.contains(&path.as_bytes().to_vec()));
    fixture.write_file("arrived.txt", "later\n").unwrap();
    state.stage_paths(repo, &[path.to_owned()]).unwrap();
    assert_eq!(
        fixture.git(&["show", &format!(":{path}")]).unwrap().trim(),
        "plain"
    );
    assert!(
        fixture
            .git(&["ls-files", "arrived.txt"])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        state
            .stage_modes(
                repo,
                &[(path.to_owned(), true), ("file0.txt".into(), false)]
            )
            .unwrap(),
        Some(vec![])
    );
    assert!(
        fixture
            .git(&["ls-files", "--stage", path])
            .unwrap()
            .starts_with("100755")
    );
    let ids = vec![fixture.oid("HEAD").unwrap()];
    let generation = state.begin_graph();
    state
        .stream_commits(repo, &Default::default(), generation, |_| true)
        .unwrap();
    assert_eq!(
        state.graph_rows(repo, generation, &ids).unwrap(),
        Some(vec![Some(0)])
    );
    let messages = state.commit_messages(repo, &ids).unwrap().unwrap();
    assert_eq!(
        messages[0],
        state.commit_details(repo, "HEAD").unwrap().summary
    );
}

#[test]
fn queued_stage_does_not_expand_a_copy_into_a_rename() {
    let fixture = test_fixtures::linear(1).unwrap();
    // Written before the open, so the first status walk already sees it.
    fixture.write_file("copy.txt", "content 0\n").unwrap();
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), fixture.path())
        .unwrap()
        .repo;
    let files = state.worktree_files(repo, WorktreeView::default()).unwrap();
    let row = files
        .unstaged
        .iter()
        .find(|row| row.path == "copy.txt")
        .unwrap();
    assert!(row.old_path.is_none());
    std::fs::remove_file(fixture.path().join("file0.txt")).unwrap();
    state
        .stage_snapshot(repo, std::slice::from_ref(&row.path))
        .unwrap();
    assert_eq!(
        fixture.git(&["show", ":file0.txt"]).unwrap().trim(),
        "content 0"
    );
    assert_eq!(
        fixture.git(&["show", ":copy.txt"]).unwrap().trim(),
        "content 0"
    );
}

// The agent held every read of the repository, and of its worktrees, until gc ended.
#[test]
fn reads_answer_while_the_agent_runs_gc() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["repack", "-d"]).unwrap();
    f.commit_file(9, "later.txt", "later\n").unwrap();
    f.git(&["repack", "-d"]).unwrap();
    f.git(&["config", "gc.auto", "6700"]).unwrap();
    f.git(&["config", "gc.autoPackLimit", "1"]).unwrap();
    let hooks = f.path().join(".git/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-auto-gc");
    std::fs::write(
        &hook,
        "#!/bin/sh\n: > gc-began\ni=0\nwhile [ ! -e gc-go ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let state = AppState::new();
    let repo = state
        .open_repository_on(&loopback(), f.path())
        .unwrap()
        .repo;
    let (state, files) = (&state, f.path());
    std::thread::scope(|scope| {
        let gc = scope.spawn(move || {
            let options = git_engine::GcOptions {
                automatic: true,
                ..Default::default()
            };
            state.run_maintenance_with(repo, git_engine::MaintenanceTask::Gc, options, |_| {})
        });
        let began = || ["gc-began", ".git/gc-began"].map(|name| files.join(name).exists());
        while began() == [false, false] {
            assert!(!gc.is_finished(), "gc had nothing to do");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (done, answered) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let _ = done.send(state.repo_refs(repo));
        });
        let refs = answered.recv_timeout(std::time::Duration::from_secs(20));
        std::fs::write(files.join("gc-go"), "").unwrap();
        std::fs::write(files.join(".git/gc-go"), "").unwrap();
        gc.join().unwrap().unwrap();
        refs.expect("the read waited for gc").unwrap();
    });
}
