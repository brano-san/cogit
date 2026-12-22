// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{FileStatus, RepoHandle};

fn open(fixture: &test_fixtures::Fixture) -> RepoHandle {
    RepoHandle::open(fixture.path()).unwrap()
}

fn paths(files: &[git_engine::FileEntry]) -> Vec<&str> {
    files.iter().map(|f| f.path.as_str()).collect()
}

#[test]
fn commit_details_carry_the_summary_and_both_signatures() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    let head = f.oid("HEAD").unwrap();

    let details = repo.commit_details(&head).unwrap();

    assert_eq!(details.oid, head);
    assert_eq!(details.summary, "commit 0");
    assert!(details.body.is_empty());
    assert_eq!(details.author.name, details.committer.name);
    assert!(!details.author.email.is_empty());
    assert!(details.parents.is_empty());
}

#[test]
fn a_multi_line_message_splits_into_summary_and_body() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("more.txt"), "more\n").unwrap();
    f.git(&["add", "--", "more.txt"]).unwrap();
    f.commit_staged(1, "subject line\n\nbody first\nbody second\n")
        .unwrap();

    let repo = open(&f);
    let details = repo.commit_details(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(details.summary, "subject line");
    assert_eq!(details.body, "body first\nbody second");
}

#[test]
fn a_root_commit_reports_every_file_as_added() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(paths(&files), ["file0.txt"]);
    assert_eq!(files[0].status, FileStatus::Added);
}

#[test]
fn a_later_commit_reports_only_what_it_changed() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);

    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(paths(&files), ["file2.txt"]);
}

#[test]
fn a_modification_is_reported_as_modified() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "changed\n").unwrap();
    f.git(&["add", "--", "file0.txt"]).unwrap();
    f.commit_staged(1, "edit file0").unwrap();

    let repo = open(&f);
    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(files.len(), 1);
    assert_eq!(files[0].status, FileStatus::Modified);
}

#[test]
fn a_deletion_is_reported_as_deleted() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["rm", "--", "file0.txt"]).unwrap();
    f.commit_staged(2, "drop file0").unwrap();

    let repo = open(&f);
    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(paths(&files), ["file0.txt"]);
    assert_eq!(files[0].status, FileStatus::Deleted);
}

#[test]
fn a_rename_keeps_the_path_it_came_from() {
    let f = test_fixtures::renames().unwrap();
    let repo = open(&f);

    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(files.len(), 1, "a rename is one entry, not a pair");
    assert_eq!(files[0].status, FileStatus::Renamed);
    assert_eq!(files[0].path, "new-name.txt");
    assert_eq!(files[0].old_path.as_deref(), Some("old-name.txt"));
}

#[test]
fn a_mode_change_is_reported_as_modified() {
    let f = test_fixtures::filemode_change().unwrap();
    let repo = open(&f);

    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(paths(&files), ["script.sh"]);
    assert_eq!(files[0].status, FileStatus::Modified);
}

#[test]
fn a_merge_is_diffed_against_its_first_parent() {
    let f = test_fixtures::diamond().unwrap();
    let repo = open(&f);
    let merge = f.oid("HEAD").unwrap();

    let details = repo.commit_details(&merge).unwrap();
    assert_eq!(details.parents.len(), 2);

    let files = repo.commit_files(&merge).unwrap();
    assert_eq!(
        paths(&files),
        ["dev.txt"],
        "against the first parent only the side branch is new"
    );
}

#[test]
fn nested_paths_cross_the_boundary_with_forward_slashes() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::create_dir_all(f.path().join("src/deep")).unwrap();
    std::fs::write(f.path().join("src/deep/mod.rs"), "fn main() {}\n").unwrap();
    f.git(&["add", "--", "src/deep/mod.rs"]).unwrap();
    f.commit_staged(1, "add a nested file").unwrap();

    let repo = open(&f);
    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert_eq!(paths(&files), ["src/deep/mod.rs"]);
}

#[test]
fn unicode_paths_survive_the_round_trip() {
    let f = test_fixtures::unicode_paths().unwrap();
    let repo = open(&f);

    let files = repo.commit_files(&f.oid("HEAD").unwrap()).unwrap();

    assert!(
        files.iter().all(|e| !e.path.contains('\\')),
        "octal escaping or backslashes leaked into {:?}",
        paths(&files)
    );
}

#[test]
fn an_unknown_oid_is_a_typed_error() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);

    assert!(repo.commit_details("0".repeat(40).as_str()).is_err());
    assert!(repo.commit_files("not-a-hex-oid").is_err());
}

#[test]
fn an_empty_repository_answers_without_panicking() {
    let f = test_fixtures::empty().unwrap();
    let repo = open(&f);

    assert!(repo.commit_details("HEAD").is_err());
}

/// A changed submodule is a gitlink, and the Files panel draws it with the submodule
/// icon rather than as a file (doc/12-risks.md, R-143).
#[test]
fn a_changed_submodule_is_reported_as_one() {
    let f = test_fixtures::with_submodule().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let head = f.oid("HEAD").unwrap();

    let files = repo.commit_files(&head).unwrap();
    let module = files
        .iter()
        .find(|entry| entry.path == "vendor/lib")
        .expect("the commit that added the submodule lists it");

    assert_eq!(module.mode, git_engine::FileMode::Submodule);
}

#[test]
fn an_ordinary_file_is_reported_as_plain() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let head = f.oid("HEAD").unwrap();

    let files = repo.commit_files(&head).unwrap();

    assert!(
        files
            .iter()
            .all(|entry| entry.mode == git_engine::FileMode::Plain),
        "{files:?}"
    );
}

#[test]
fn notes_from_every_namespace_reach_the_commit_details() {
    let f = test_fixtures::linear(2).unwrap();
    f.git(&["notes", "add", "-m", "reviewed", "HEAD"]).unwrap();
    f.git(&["notes", "--ref", "ci", "add", "-m", "build 42", "HEAD"])
        .unwrap();

    let details = git_engine::RepoHandle::open(f.path())
        .unwrap()
        .commit_details("HEAD")
        .unwrap();

    let notes: Vec<(&str, &str)> = details
        .notes
        .iter()
        .map(|note| (note.namespace.as_str(), note.text.as_str()))
        .collect();
    assert_eq!(notes, [("ci", "build 42"), ("commits", "reviewed")]);
}

#[test]
fn set_note_writes_replaces_and_removes_the_note() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = open(&f);
    let notes = |repo: &RepoHandle| repo.commit_details("HEAD").unwrap().notes;

    repo.set_note("HEAD", "first\nsecond").unwrap();
    assert_eq!(notes(&repo)[0].text, "first\nsecond");
    repo.set_note("HEAD", "replaced").unwrap();
    assert_eq!(notes(&repo)[0].text, "replaced");
    repo.set_note("HEAD", "  \n").unwrap();
    assert!(notes(&repo).is_empty());
    repo.set_note("HEAD", "").unwrap();
}

#[test]
fn noted_commits_lists_every_namespace_once_and_none_without_notes() {
    let f = test_fixtures::linear(3).unwrap();
    let repo = open(&f);
    assert!(repo.noted_commits().is_empty());

    let head = f.oid("HEAD").unwrap();
    let first = f.oid("HEAD~2").unwrap();
    f.git(&["notes", "add", "-m", "a", "HEAD"]).unwrap();
    f.git(&["notes", "--ref", "ci", "add", "-m", "b", "HEAD"])
        .unwrap();
    f.git(&["notes", "add", "-m", "c", "HEAD~2"]).unwrap();

    let mut noted = open(&f).noted_commits();
    noted.sort();
    let mut expected = vec![head, first];
    expected.sort();
    assert_eq!(noted, expected);
}

fn mktree(f: &test_fixtures::Fixture, entries: &str) -> String {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = test_fixtures::git_command_in(f.path())
        .arg("mktree")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(entries.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn noted_commits_reads_fanned_out_notes_trees() {
    let f = test_fixtures::linear(1).unwrap();
    let head = f.oid("HEAD").unwrap();
    f.git(&["notes", "add", "-m", "x", "HEAD"]).unwrap();
    let note = f.oid(&format!("refs/notes/commits:{head}")).unwrap();
    let inner = mktree(&f, &format!("100644 blob {note}\t{}\n", &head[2..]));
    let outer = mktree(&f, &format!("040000 tree {inner}\t{}\n", &head[..2]));
    let commit = f.git(&["commit-tree", &outer, "-m", "fan"]).unwrap();
    f.git(&["update-ref", "refs/notes/commits", commit.trim()])
        .unwrap();

    assert_eq!(open(&f).noted_commits(), vec![head]);
}

/// HEAD rewritten to carry exactly these message bytes.
fn amend_raw(f: &test_fixtures::Fixture, message: &[u8]) {
    let file = f.path().join(".git/raw-message");
    std::fs::write(&file, message).unwrap();
    f.git(&[
        "commit",
        "-q",
        "--amend",
        "--cleanup=verbatim",
        "-F",
        &file.to_string_lossy(),
    ])
    .unwrap();
}

#[test]
fn the_subject_ends_where_git_ends_it() {
    let cases: [&[u8]; 6] = [
        b"Subject\r\n\r\nBody one\r\nBody two\r\n\r\nSigned-off-by: A <a@b>\r\n",
        b"Subject\n \nBody one\n",
        b"\n \nFirst\nsecond\n\t\n\n  Indented body\n",
        b"Subject\n\n\n\nBody",
        b"Subject\r\nsecond\r\n\r\nBody\r\n",
        b"Subject alone",
    ];
    for raw in cases {
        let f = test_fixtures::linear(1).unwrap();
        amend_raw(&f, raw);
        let repo = open(&f);

        let details = repo.commit_details("HEAD").unwrap();

        let git = |format: &str| f.git(&["log", "-1", format]).unwrap().replace('\r', "");
        assert_eq!(details.summary, git("--format=%s").trim_end_matches('\n'));
        assert_eq!(details.body, git("--format=%b").trim_end());
        let mut graph = None;
        repo.search_commits(&git_engine::CommitQuery::default(), 1, |rows| {
            graph = rows.into_iter().next().map(|row| row.summary);
            true
        })
        .unwrap();
        assert_eq!(graph.as_deref(), Some(details.summary.as_str()));
    }
}

#[test]
fn trailers_of_a_crlf_message_are_found() {
    let f = test_fixtures::linear(1).unwrap();
    amend_raw(&f, b"Subject\r\n\r\nWhy.\r\n\r\nSigned-off-by: A <a@b>\r\n");

    let details = open(&f).commit_details("HEAD").unwrap();

    assert_eq!(details.trailers.len(), 1);
    assert_eq!(details.trailers[0].value, "A <a@b>");
}

#[test]
fn a_configured_commit_encoding_leaves_utf8_messages_alone() {
    let f = test_fixtures::linear(1).unwrap();
    amend_raw(&f, "Привет café".as_bytes());
    f.git(&["config", "i18n.commitEncoding", "windows-1251"])
        .unwrap();

    let details = open(&f).commit_details("HEAD").unwrap();

    assert_eq!(details.summary, "Привет café");
    assert_eq!(details.encoding, None);
}

fn shallow_clone(upstream: &test_fixtures::Fixture, into: &std::path::Path) -> RepoHandle {
    let url = format!(
        "file://{}",
        upstream.path().to_string_lossy().replace('\\', "/")
    );
    let target = into.join("shallow");
    let status = test_fixtures::git_command_in(into)
        .args(["clone", "-q", "--depth", "1", &url])
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success());
    RepoHandle::open(&target).unwrap()
}

// The oldest commit of a shallow clone names a parent that is not there: git shows it as
// one that added every file.
#[test]
fn the_oldest_commit_of_a_shallow_clone_adds_every_file() {
    let upstream = test_fixtures::linear(3).unwrap();
    let dir = test_fixtures::tempdir().unwrap();
    let repo = shallow_clone(&upstream, dir.path());

    let files = repo.commit_files("HEAD").unwrap();

    assert_eq!(paths(&files), ["file0.txt", "file1.txt", "file2.txt"]);
    assert!(files.iter().all(|file| file.status == FileStatus::Added));
    assert_eq!(repo.changed_paths("HEAD").unwrap().len(), 3);
    assert_eq!(repo.file_before("HEAD", "file0.txt").unwrap(), None);
}

#[test]
fn the_oldest_commit_of_a_shallow_clone_has_an_empty_old_side() {
    let upstream = test_fixtures::linear(3).unwrap();
    let dir = test_fixtures::tempdir().unwrap();
    let repo = shallow_clone(&upstream, dir.path());
    let spec = git_engine::DiffSpec::CommitVsParent {
        oid: upstream.oid("HEAD").unwrap(),
    };

    let (old, new) = repo.diff_sides(&spec, "file0.txt").unwrap();

    assert_eq!(old, None);
    assert!(new.is_some());
}

#[test]
fn the_oldest_commit_of_a_shallow_clone_is_found_by_file_name() {
    let upstream = test_fixtures::linear(3).unwrap();
    let dir = test_fixtures::tempdir().unwrap();
    let repo = shallow_clone(&upstream, dir.path());
    let query = git_engine::CommitQuery {
        text: Some("file0".to_owned()),
        text_in: git_engine::TextFields {
            message: false,
            name: true,
            ..git_engine::TextFields::default()
        },
        ..git_engine::CommitQuery::default()
    };

    let mut found = 0;
    repo.search_commits(&query, 10, |rows| {
        found += rows.len();
        true
    })
    .unwrap();

    assert_eq!(found, 1);
}

#[test]
fn a_parent_missing_from_a_full_clone_stays_an_error() {
    let f = test_fixtures::empty().unwrap();
    let parent = f.commit_file(1, "a.txt", "a\n").unwrap();
    f.commit_file(2, "b.txt", "b\n").unwrap();
    let (folder, name) = parent.split_at(2);
    let object = f.git_dir().join("objects").join(folder).join(name);
    std::fs::rename(&object, f.git_dir().join("taken-away")).unwrap();

    assert!(open(&f).commit_files("HEAD").is_err());
}
