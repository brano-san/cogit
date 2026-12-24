// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::RepoHandle;

fn open(f: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(f.path()).unwrap()
}

fn head_branch(repo: &RepoHandle) -> git_engine::Branch {
    repo.branches()
        .unwrap()
        .into_iter()
        .find(|b| b.is_head)
        .expect("a fixture always checks out a branch")
}

#[test]
fn a_branch_without_a_remote_has_no_upstream() {
    let f = test_fixtures::linear(2).unwrap();
    let branch = head_branch(&open(&f));

    assert!(branch.upstream.is_none());
    assert_eq!(branch.ahead, 0);
    assert_eq!(branch.behind, 0);
}

#[test]
fn a_tracked_branch_names_its_upstream() {
    let f = test_fixtures::with_remote().unwrap();
    let branch = head_branch(&open(&f));

    assert_eq!(branch.upstream.as_deref(), Some("origin/main"));
}

#[test]
fn divergence_is_counted_in_both_directions() {
    let f = test_fixtures::with_remote().unwrap();
    let branch = head_branch(&open(&f));

    assert_eq!(branch.ahead, 2, "two local commits the remote has not seen");
    assert_eq!(branch.behind, 1, "one remote commit not yet merged");
}

#[test]
fn a_branch_in_step_with_its_upstream_counts_zero() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["reset", "--hard", "origin/main"]).unwrap();
    let branch = head_branch(&open(&f));

    assert_eq!((branch.ahead, branch.behind), (0, 0));
}

#[test]
fn remote_branches_never_claim_an_upstream_of_their_own() {
    let f = test_fixtures::with_remote().unwrap();

    let remotes: Vec<git_engine::Branch> = open(&f)
        .branches()
        .unwrap()
        .into_iter()
        .filter(|b| b.kind == git_engine::BranchKind::Remote)
        .collect();

    assert!(!remotes.is_empty());
    assert!(remotes.iter().all(|b| b.upstream.is_none()));
}

/// `git rev-list --left-right --count local...upstream`.
fn git_counts(f: &test_fixtures::Fixture, local: &str, upstream: &str) -> (u32, u32) {
    let out = f
        .git(&[
            "rev-list",
            "--left-right",
            "--count",
            &format!("{local}...{upstream}"),
        ])
        .unwrap();
    let (ahead, behind) = out.trim().split_once('\t').unwrap();
    (ahead.parse().unwrap(), behind.parse().unwrap())
}

// Counted from the merge base, a history rewritten on the server (filter-repo, an orphan
// branch) had none and showed 0/0, "in step", where git says the two have diverged.
#[test]
fn an_upstream_that_shares_no_history_counts_every_commit_on_both_sides() {
    let f = test_fixtures::with_remote().unwrap();
    let tree = f.oid("HEAD^{tree}").unwrap();
    let root = f
        .git_at(40, &["commit-tree", &tree, "-m", "rewritten root"])
        .unwrap();
    let tip = f
        .git_at(
            41,
            &["commit-tree", &tree, "-p", root.trim(), "-m", "rewritten"],
        )
        .unwrap();
    f.git(&["update-ref", "refs/remotes/origin/main", tip.trim()])
        .unwrap();

    let branch = head_branch(&open(&f));

    assert_eq!(
        (branch.ahead, branch.behind),
        git_counts(&f, "main", "origin/main")
    );
    assert_eq!(branch.behind, 2);
}

// A criss-cross merge has two merge bases; counting from the first one put the commits of
// the second on both sides.
#[test]
fn a_criss_cross_history_counts_as_git_does() {
    let f = test_fixtures::linear(1).unwrap();
    f.git(&["branch", "other"]).unwrap();
    let mine = f.commit_file(10, "mine.txt", "m\n").unwrap();
    f.git(&["switch", "-q", "other"]).unwrap();
    let theirs = f.commit_file(11, "theirs.txt", "t\n").unwrap();
    f.merge(12, &[&mine], "theirs takes mine").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    f.merge(13, &[&theirs], "mine takes theirs").unwrap();
    f.git(&["remote", "add", "origin", &f.path().to_string_lossy()])
        .unwrap();
    f.git(&["update-ref", "refs/remotes/origin/main", "other"])
        .unwrap();
    f.git(&["branch", "--set-upstream-to=origin/main", "main"])
        .unwrap();

    let branch = head_branch(&open(&f));

    assert_eq!(
        (branch.ahead, branch.behind),
        git_counts(&f, "main", "origin/main")
    );
    assert_eq!((branch.ahead, branch.behind), (1, 1));
}

#[test]
fn an_unborn_head_does_not_panic() {
    let f = test_fixtures::empty().unwrap();
    assert!(open(&f).branches().unwrap().is_empty());
}

#[test]
fn counting_does_not_spawn_a_process_per_branch() {
    use std::sync::{Arc, Mutex};

    let f = test_fixtures::with_remote().unwrap();
    for i in 0..20 {
        f.git(&["branch", &format!("topic-{i}")]).unwrap();
    }

    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let repo = RepoHandle::open(f.path()).unwrap().with_journal(Arc::new(
        move |out: git_engine::GitOutput| {
            if let Ok(mut entries) = sink.lock() {
                entries.push(out.command);
            }
        },
    ));

    repo.branches().unwrap();

    let commands = log.lock().unwrap().clone();
    assert!(
        commands.is_empty(),
        "reads go through gix; 500 branches must not mean 500 processes, got {commands:?}"
    );
}

// Find Object counted the divergence of every tracking branch on every keystroke, though it
// reads only names and tips (GE-027).
#[test]
fn the_list_without_divergence_is_the_same_list_but_for_ahead_and_behind() {
    let f = test_fixtures::with_remote().unwrap();
    let repo = open(&f);
    let full = repo.branches().unwrap();
    assert!(full.iter().any(|b| b.ahead > 0 || b.behind > 0), "{full:?}");

    let light = repo.branches_without_divergence().unwrap();

    assert_eq!(light.len(), full.len());
    for (light, full) in light.iter().zip(&full) {
        assert_eq!(
            (&light.name, &light.oid, &light.upstream, light.is_head),
            (&full.name, &full.oid, &full.upstream, full.is_head)
        );
        assert_eq!((light.ahead, light.behind), (0, 0));
    }
}

// A fork workflow: pull from origin, push to the fork. Ahead and behind name the upstream,
// as every view labels them; what the fork lacks is counted apart, for pushing.
#[test]
fn a_push_remote_other_than_the_upstream_is_counted_apart() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["remote", "add", "fork", "https://example.invalid/fork.git"])
        .unwrap();
    f.git(&["config", "remote.pushDefault", "fork"]).unwrap();
    f.git(&["update-ref", "refs/remotes/fork/main", "HEAD"])
        .unwrap();

    let branch = head_branch(&open(&f));

    assert_eq!(branch.push_remote.as_deref(), Some("fork"));
    assert_eq!(branch.push_target.as_deref(), Some("fork/main"));
    let against_upstream: u32 = f
        .git(&["rev-list", "--count", "origin/main..HEAD"])
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!((branch.ahead, branch.behind), (against_upstream, 1));
    assert_eq!(
        (branch.push_ahead, branch.push_behind),
        (Some(0), Some(0)),
        "the fork already has every local commit"
    );
}

#[test]
fn a_plain_upstream_is_also_the_push_target() {
    let f = test_fixtures::with_remote().unwrap();
    let branch = head_branch(&open(&f));

    assert_eq!(branch.push_remote.as_deref(), Some("origin"));
    assert!(branch.push_target.is_none());
    assert_eq!(
        (branch.push_ahead, branch.push_behind),
        (None, None),
        "ahead and behind already say it"
    );
}

#[test]
fn divergence_through_the_commit_graph_matches_git() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["reset", "-q", "--hard", "HEAD~1"]).unwrap();
    f.commit_file(10, "local.txt", "local\n").unwrap();
    f.commit_file(11, "local.txt", "local again\n").unwrap();
    f.git(&["commit-graph", "write", "--reachable"]).unwrap();

    let branch = head_branch(&open(&f));

    assert_eq!(
        (branch.ahead, branch.behind),
        git_counts(&f, "main", "origin/main")
    );
    assert!(branch.ahead > 1 && branch.behind > 0);
}

#[test]
fn a_divergence_past_the_bounded_walk_matches_git() {
    use std::io::Write as _;
    let f = test_fixtures::with_remote().unwrap();
    let tip = f.oid("HEAD").unwrap();
    let mut stream = String::new();
    for index in 0..700 {
        let from = if index == 0 {
            format!("from {tip}\n")
        } else {
            String::new()
        };
        stream.push_str(&format!(
            "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata 1\nx\n{from}\n",
            1_800_000_000 + index
        ));
    }
    let mut import = test_fixtures::git_command_in(f.path())
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(import.wait().unwrap().success());

    let branch = head_branch(&open(&f));

    assert_eq!(
        (branch.ahead, branch.behind),
        git_counts(&f, "main", "origin/main")
    );
    assert!(branch.ahead >= 700);
}

#[test]
fn explicit_push_mapping_overrides_simple_tracking() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["branch", "--track", "another", "origin/main"])
        .unwrap();
    f.git(&["config", "push.default", "simple"]).unwrap();
    f.git(&[
        "config",
        "remote.origin.push",
        "refs/heads/main:refs/heads/other",
    ])
    .unwrap();
    let branch = head_branch(&open(&f));
    assert_eq!(branch.upstream.as_deref(), Some("origin/main"));
    assert_eq!(branch.push_target.as_deref(), Some("origin/other"));
}

#[test]
fn simple_tracking_is_scoped_to_one_remote_and_listing() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["branch", "--track", "another", "origin/main"])
        .unwrap();
    f.git(&["remote", "add", "mirror", "."]).unwrap();
    f.git(&["update-ref", "refs/remotes/mirror/topic", "HEAD"])
        .unwrap();
    f.git(&["branch", "--track", "topic", "mirror/topic"])
        .unwrap();
    f.git(&[
        "config",
        "remote.mirror.push",
        "refs/heads/topic:refs/heads/public",
    ])
    .unwrap();
    f.git(&["config", "push.default", "simple"]).unwrap();
    f.git(&["commit-graph", "write", "--reachable"]).unwrap();
    let repo = open(&f);
    let list = repo.branches().unwrap();
    let branch = |name| list.iter().find(|b| b.name == name).unwrap();
    assert_eq!(branch("main").push_target, None);
    assert_eq!(branch("another").upstream.as_deref(), Some("origin/main"));
    assert_eq!(
        branch("topic").push_target.as_deref(),
        Some("mirror/public")
    );
    assert_eq!((branch("main").ahead, branch("main").behind), (2, 1));
    f.git(&["update-ref", "refs/remotes/origin/main", "HEAD"])
        .unwrap();
    let refreshed = head_branch(&repo);
    assert_eq!((refreshed.ahead, refreshed.behind), (0, 0));
}

fn tracking_main_locally() -> test_fixtures::Fixture {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["switch", "-q", "-c", "topic", "--track", "main"])
        .unwrap();
    f.commit_file(5, "topic.txt", "t\n").unwrap();
    f
}

// `branch.<name>.remote = .`: `git switch -c topic --track main`.
#[test]
fn a_branch_may_track_a_local_one() {
    let f = tracking_main_locally();
    let repo = open(&f);

    let branch = head_branch(&repo);

    assert_eq!(branch.upstream.as_deref(), Some("main"));
    assert_eq!((branch.ahead, branch.behind), (1, 0));
    assert_eq!(branch.push_target, None);
    assert_eq!(repo.head_upstream().as_deref(), Some("main"));
    assert_eq!(repo.head_divergence(), Some((1, 0)));
    assert_eq!(repo.tool_metadata("", false).unwrap().upstream, "main");
    let pulse = git_engine::pulse(f.path());
    assert!(pulse.tracked);
    assert_eq!((pulse.ahead, pulse.behind), (1, 0));
}

// Push on a detached HEAD sends every branch that is ahead: to `.`, that would move `main`.
#[test]
fn a_branch_tracking_a_local_one_is_not_pushed_into_it() {
    let f = tracking_main_locally();
    let main = f.oid("main").unwrap();
    f.git(&["switch", "-q", "--detach"]).unwrap();

    let pushed = open(&f).push_pushable(|_| None, |_| {}).unwrap();

    assert_eq!(pushed.branches, Vec::<String>::new());
    assert_eq!(f.oid("main").unwrap(), main);
}

#[test]
fn pulling_a_branch_that_tracks_a_local_one_takes_that_one() {
    let f = test_fixtures::with_remote().unwrap();
    f.git(&["switch", "-q", "-c", "topic", "--track", "main"])
        .unwrap();
    f.commit_file(50, "topic.txt", "t\n").unwrap();
    f.git(&["switch", "-q", "main"]).unwrap();
    f.commit_file(51, "later.txt", "l\n").unwrap();
    f.git(&["switch", "-q", "topic"]).unwrap();
    let repo = open(&f);

    repo.pull_options(
        "origin",
        git_engine::PullOptions::default(),
        |_| None,
        |_| {},
    )
    .unwrap();

    assert!(f.path().join("later.txt").is_file());
    assert_eq!(head_branch(&open(&f)).ahead, 1);
}
