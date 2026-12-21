//! The diff view's editor: what it reads, what a save writes, and when it refuses (F-722).
// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::editable::{EditableFile, SaveOutcome};
use git_engine::{DiffSpec, RepoHandle};

fn read(repo: &RepoHandle, spec: &DiffSpec) -> EditableFile {
    repo.read_editable(spec, "file0.txt").unwrap()
}

#[test]
fn a_save_keeps_crlf_and_the_left_side_is_the_index() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join("file0.txt"), "one\r\ntwo\r\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    let EditableFile::Text {
        base,
        text,
        shape,
        stamp,
    } = read(&repo, &DiffSpec::WorkTreeVsIndex)
    else {
        panic!("refused");
    };
    assert_eq!(text, "one\ntwo");
    assert!(!base.is_empty() && !base.contains('\r'), "{base:?}");

    let saved = repo
        .save_editable("file0.txt", "one\nnew\ntwo", shape, &stamp, false)
        .unwrap();
    assert!(matches!(saved, SaveOutcome::Saved { .. }));
    assert_eq!(
        std::fs::read(f.path().join("file0.txt")).unwrap(),
        b"one\r\nnew\r\ntwo\r\n"
    );
}

#[test]
fn a_file_changed_since_it_was_read_is_not_overwritten_unless_forced() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let EditableFile::Text { shape, stamp, .. } = read(&repo, &DiffSpec::WorkTreeVsIndex) else {
        panic!("refused");
    };
    std::fs::write(f.path().join("file0.txt"), "theirs\n").unwrap();

    let saved = repo
        .save_editable("file0.txt", "mine", shape.clone(), &stamp, false)
        .unwrap();
    assert!(matches!(saved, SaveOutcome::ChangedOnDisk));
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "theirs\n"
    );

    repo.save_editable("file0.txt", "mine", shape, &stamp, true)
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.path().join("file0.txt")).unwrap(),
        "mine\n"
    );
}

#[test]
fn a_staged_or_committed_side_is_never_editable() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    assert!(matches!(
        read(&repo, &DiffSpec::IndexVsHead),
        EditableFile::Refused { .. }
    ));
    let head = repo.commit_details("HEAD").unwrap().oid;
    let commits = DiffSpec::CommitVsCommit {
        a: head.clone(),
        b: head,
    };
    assert!(matches!(
        read(&repo, &commits),
        EditableFile::Refused { .. }
    ));
}

#[test]
fn save_never_truncates_a_linked_file() {
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let EditableFile::Text { shape, stamp, .. } = read(&repo, &DiffSpec::WorkTreeVsIndex) else {
        panic!()
    };
    let alias = f.path().join("alias");
    std::fs::hard_link(f.path().join("file0.txt"), &alias).unwrap();
    let saved = repo.save_editable("file0.txt", "new", shape, &stamp, false);
    assert_eq!(std::fs::read_to_string(alias).unwrap(), "content 0\n");
    assert!(saved.is_err());
}

#[test]
fn cr2_equal_bytes_do_not_authorize_another_destination() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("second", "content 0\n").unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    let EditableFile::Text { shape, stamp, .. } = read(&repo, &DiffSpec::WorkTreeVsIndex) else {
        panic!()
    };
    for force in [true, false] {
        assert!(matches!(
            repo.save_editable("second", "draft", shape.clone(), &stamp, force)
                .unwrap(),
            SaveOutcome::ChangedOnDisk
        ));
    }
    let sides = repo.index_editor_sides("file0.txt").unwrap();
    assert!(
        repo.save_editor_pair("second", None, Some("draft"), &sides)
            .is_err()
    );
    assert_eq!(
        std::fs::read(f.path().join("second")).unwrap(),
        b"content 0\n"
    );
}

#[cfg(unix)]
#[test]
fn cr2_retarget_before_save() {
    use std::os::unix::fs::symlink;
    let f = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();
    f.write_file("second", "content 0\n").unwrap();
    let link = f.path().join("link");
    f.write_file("link", "content 0\n").unwrap();
    let sides = repo.index_editor_sides("link").unwrap();
    let EditableFile::Text { shape, stamp, .. } = repo
        .read_editable(&DiffSpec::WorkTreeVsIndex, "link")
        .unwrap()
    else {
        panic!()
    };
    std::fs::remove_file(&link).unwrap();
    symlink("second", &link).unwrap();
    assert!(
        repo.save_editor_pair("link", None, Some("draft"), &sides)
            .is_err()
    );
    for force in [true, false] {
        assert!(
            repo.save_editable("link", "draft", shape.clone(), &stamp, force)
                .is_err()
        );
    }
    assert_eq!(
        std::fs::read(f.path().join("second")).unwrap(),
        b"content 0\n"
    );
}
