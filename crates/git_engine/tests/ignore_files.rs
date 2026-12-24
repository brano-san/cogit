#![allow(clippy::unwrap_used, clippy::expect_used)]

use git_engine::{IgnoreDraft, IgnoreHit, IgnoreScope, RepoHandle};

fn repo_with_global(f: &test_fixtures::Fixture) -> (RepoHandle, std::path::PathBuf) {
    let global = f.path().parent().unwrap().join(format!(
        "{}-global-ignore",
        f.path().file_name().unwrap().to_string_lossy()
    ));
    std::fs::write(&global, "*.tmp\n").unwrap();
    f.git(&["config", "core.excludesFile", &global.to_string_lossy()])
        .unwrap();
    (RepoHandle::open(f.path()).unwrap(), global)
}

fn draft(scope: IgnoreScope, dir: &str, text: &str) -> IgnoreDraft {
    IgnoreDraft {
        scope,
        dir: dir.to_owned(),
        text: text.to_owned(),
        expected: None,
    }
}

/// A draft of `file` as the editor opened it, saying `text` now.
fn edited(file: &git_engine::IgnoreFile, text: &str) -> IgnoreDraft {
    IgnoreDraft {
        expected: Some(file.text.clone()),
        ..draft(file.scope, &file.dir, text)
    }
}

fn hit<'a>(hits: &'a [IgnoreHit], path: &str) -> Option<&'a IgnoreHit> {
    hits.iter().find(|hit| hit.path == path)
}

#[test]
fn the_three_files_of_a_folder_are_listed() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "target/\n").unwrap();
    let (repo, global) = repo_with_global(&f);

    let files = repo.ignore_files("").unwrap();
    let scopes: Vec<IgnoreScope> = files.iter().map(|file| file.scope).collect();
    assert_eq!(
        scopes,
        [
            IgnoreScope::Folder,
            IgnoreScope::Exclude,
            IgnoreScope::Global
        ]
    );
    assert_eq!(files[0].text, "target/\n");
    assert!(files[0].exists);
    assert!(files[1].path.ends_with("info/exclude"));
    assert_eq!(files[2].text, "*.tmp\n");
    assert_eq!(
        std::path::Path::new(&files[2].path).file_name(),
        global.file_name()
    );

    let nested = repo.ignore_files("docs").unwrap();
    assert!(!nested[0].exists);
    assert!(nested[0].path.ends_with("docs/.gitignore"));
}

#[test]
fn the_preview_follows_the_draft_not_the_disk() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("a.log", "").unwrap();
    f.write_file("keep.log", "").unwrap();
    f.write_file("build/out.bin", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Folder, "", "*.log\nbuild/\n!keep.log\n")])
        .unwrap();

    let log = hit(&preview.hits, "a.log").unwrap();
    assert_eq!(
        (log.scope, log.line, log.pattern.as_str()),
        (IgnoreScope::Folder, 1, "*.log")
    );
    assert_eq!(hit(&preview.hits, "build/").unwrap().line, 2);
    assert!(hit(&preview.hits, "keep.log").is_none());
    assert!(!f.path().join(".gitignore").exists());
}

#[test]
fn the_exclude_file_and_the_global_one_take_part() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("x.tmp", "").unwrap();
    f.write_file("local.txt", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Exclude, "", "local.txt\n")])
        .unwrap();

    assert_eq!(
        hit(&preview.hits, "x.tmp").unwrap().scope,
        IgnoreScope::Global
    );
    assert_eq!(
        hit(&preview.hits, "local.txt").unwrap().scope,
        IgnoreScope::Exclude
    );
}

#[test]
fn a_tracked_file_a_rule_matches_is_marked_tracked() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("app.log", "kept\n").unwrap();
    f.git(&["add", "app.log"]).unwrap();
    f.commit_staged(2, "track a log").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Folder, "", "*.log\n")])
        .unwrap();

    assert!(hit(&preview.hits, "app.log").unwrap().tracked);
}

#[test]
fn a_deeper_gitignore_on_disk_wins_over_the_draft() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("sub/.gitignore", "!*.log\n").unwrap();
    f.git(&["add", "sub/.gitignore"]).unwrap();
    f.commit_staged(2, "nested rules").unwrap();
    f.write_file("sub/b.log", "").unwrap();
    f.write_file("c.log", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Folder, "", "*.log\n")])
        .unwrap();

    assert!(hit(&preview.hits, "c.log").is_some());
    assert!(hit(&preview.hits, "sub/b.log").is_none());
}

#[test]
fn saving_keeps_the_line_endings_the_file_had() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "a\r\nb\r\n").unwrap();
    let (repo, _) = repo_with_global(&f);

    repo.save_ignore_file(&draft(IgnoreScope::Folder, "", "a\nb\nc\n"))
        .unwrap();
    assert_eq!(
        std::fs::read(f.path().join(".gitignore")).unwrap(),
        b"a\r\nb\r\nc\r\n"
    );

    repo.save_ignore_file(&draft(IgnoreScope::Folder, "docs", "*.pdf"))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.path().join("docs/.gitignore")).unwrap(),
        "*.pdf\n"
    );
}

#[test]
fn files_under_an_ignored_folder_are_ignored_too() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("build/.gitkeep", "").unwrap();
    f.write_file("build/x.txt", "").unwrap();
    f.git(&["add", "build"]).unwrap();
    f.commit_staged(2, "track build").unwrap();
    f.write_file("build/a.o", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Folder, "", "build/\n!build/a.o\n")])
        .unwrap();

    let untracked = hit(&preview.hits, "build/a.o").unwrap();
    assert_eq!((untracked.line, untracked.tracked), (1, false));
    assert!(hit(&preview.hits, "build/x.txt").unwrap().tracked);
}

#[test]
fn an_untracked_gitignore_takes_part() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("README.md", "").unwrap();
    f.git(&["add", "README.md"]).unwrap();
    f.commit_staged(2, "readme").unwrap();
    f.write_file(".gitignore", "*.bak\n").unwrap();
    f.write_file("old.bak", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Exclude, "", "")])
        .unwrap();

    assert_eq!(hit(&preview.hits, "old.bak").unwrap().line, 1);
}

#[test]
fn a_bare_repository_has_no_ignore_files_to_edit() {
    let f = test_fixtures::bare().unwrap();
    let repo = RepoHandle::open(f.path()).unwrap();

    assert!(repo.ignore_files("").is_err());
    assert!(repo.ignore_preview(&[]).is_err());
    assert!(
        repo.save_ignore_file(&draft(IgnoreScope::Folder, "", "x\n"))
            .is_err()
    );
    assert!(!f.path().join(".gitignore").exists());
}

#[test]
fn a_file_under_an_ignored_folder_names_that_folder() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("out/sub/.gitkeep", "").unwrap();
    f.git(&["add", "out"]).unwrap();
    f.commit_staged(2, "track out").unwrap();
    f.write_file("out/sub/a.o", "").unwrap();
    f.write_file("a.log", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Folder, "", "out/sub/\n*.log\n")])
        .unwrap();

    let under = hit(&preview.hits, "out/sub/a.o").unwrap();
    assert_eq!(under.under_folder.as_deref(), Some("out/sub"));
    assert_eq!(hit(&preview.hits, "a.log").unwrap().under_folder, None);
}

#[test]
fn a_conflicted_path_is_listed_once_and_its_gitignore_counts() {
    let f = test_fixtures::linear(1).unwrap();
    f.commit_file(2, ".gitignore", "*.old\n").unwrap();
    f.git(&["switch", "-c", "dev"]).unwrap();
    f.commit_file(3, ".gitignore", "*.bak\n").unwrap();
    f.git(&["switch", "main"]).unwrap();
    f.commit_file(4, ".gitignore", "*.bak\n*.orig\n").unwrap();
    let _ = f.git_at(5, &["merge", "--no-edit", "dev"]);
    assert!(!f.git(&["ls-files", "-u"]).unwrap().is_empty());
    f.write_file("x.bak", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let preview = repo
        .ignore_preview(&[draft(IgnoreScope::Exclude, "", ".gitignore\n")])
        .unwrap();

    let listed = preview
        .hits
        .iter()
        .filter(|hit| hit.path == ".gitignore")
        .count();
    assert_eq!(listed, 1);
    assert_eq!(
        hit(&preview.hits, "x.bak").unwrap().scope,
        IgnoreScope::Folder
    );
}

/// "# Привет" in windows-1251, then a rule.
const LEGACY: &[u8] = b"# \xcf\xf0\xe8\xe2\xe5\xf2\n*.o\n";

#[test]
fn a_file_that_is_not_utf8_is_left_as_it_is() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join(".gitignore"), LEGACY).unwrap();
    let (repo, _) = repo_with_global(&f);

    let saved = repo.save_ignore_file(&draft(IgnoreScope::Folder, "", "*.o\n*.log\n"));

    assert!(saved.is_err());
    assert_eq!(std::fs::read(f.path().join(".gitignore")).unwrap(), LEGACY);
}

#[test]
fn a_file_that_is_not_utf8_opens_for_reading_with_the_reason() {
    let f = test_fixtures::linear(1).unwrap();
    std::fs::write(f.path().join(".gitignore"), LEGACY).unwrap();
    f.write_file("a.o", "").unwrap();
    let (repo, _) = repo_with_global(&f);

    let files = repo.ignore_files("").unwrap();

    assert!(files[0].problem.as_deref().unwrap().contains("UTF-8"));
    assert_eq!(files[1].problem, None);
    let preview = repo.ignore_preview(&[]).unwrap();
    assert!(hit(&preview.hits, "a.o").is_some());
}

#[test]
fn a_file_changed_since_it_was_opened_is_not_overwritten() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "a\r\n").unwrap();
    let (repo, global) = repo_with_global(&f);
    let files = repo.ignore_files("").unwrap();
    f.write_file(".gitignore", "a\r\nadded\r\n").unwrap();

    assert!(
        repo.save_ignore_file(&edited(&files[0], "a\nmine\n"))
            .is_err()
    );
    assert_eq!(
        std::fs::read(f.path().join(".gitignore")).unwrap(),
        b"a\r\nadded\r\n"
    );

    repo.save_ignore_file(&edited(&files[2], "*.tmp\n*.bak\n"))
        .unwrap();
    assert_eq!(std::fs::read(&global).unwrap(), b"*.tmp\n*.bak\n");
}

#[test]
fn a_file_created_since_it_was_opened_as_missing_is_not_overwritten() {
    let f = test_fixtures::linear(1).unwrap();
    let (repo, _) = repo_with_global(&f);
    let files = repo.ignore_files("").unwrap();
    assert!(!files[0].exists);
    f.write_file(".gitignore", "added\n").unwrap();

    assert!(repo.save_ignore_file(&edited(&files[0], "mine\n")).is_err());
    assert_eq!(
        std::fs::read(f.path().join(".gitignore")).unwrap(),
        b"added\n"
    );
}

#[cfg(unix)]
#[test]
fn a_linked_folder_file_is_refused_and_a_linked_global_one_is_followed() {
    use std::os::unix::fs::symlink;
    let f = test_fixtures::linear(1).unwrap();
    let elsewhere = test_fixtures::tempdir().unwrap();
    let outside = elsewhere.path().join("rules");
    std::fs::write(&outside, "outside\n").unwrap();
    symlink(&outside, f.path().join(".gitignore")).unwrap();
    let (repo, global) = repo_with_global(&f);
    let dotfile = elsewhere.path().join("dotfile");
    std::fs::rename(&global, &dotfile).unwrap();
    symlink(&dotfile, &global).unwrap();
    let files = repo.ignore_files("").unwrap();

    assert!(files[0].problem.is_some());
    assert!(repo.save_ignore_file(&edited(&files[0], "x\n")).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"outside\n");

    assert_eq!(files[2].problem, None);
    repo.save_ignore_file(&edited(&files[2], "*.bak\n"))
        .unwrap();
    assert!(global.is_symlink());
    assert_eq!(std::fs::read(&dotfile).unwrap(), b"*.bak\n");
}

#[cfg(windows)]
fn attributes(path: &std::path::Path) -> u32 {
    use std::os::windows::fs::MetadataExt as _;
    path.metadata().unwrap().file_attributes()
}

#[cfg(windows)]
fn run(program: &str, flag: &str, path: &std::path::Path) {
    let done = std::process::Command::new(program)
        .arg(flag)
        .arg(path)
        .output()
        .unwrap();
    assert!(done.status.success(), "{program} {flag}: {done:?}");
}

// Git makes `.gitignore` hidden itself with `core.hideDotFiles=true`.
#[cfg(windows)]
#[test]
fn a_file_with_windows_attributes_is_saved_and_keeps_them() {
    for flag in ["+H", "+S", "+I"] {
        let f = test_fixtures::linear(1).unwrap();
        f.write_file(".gitignore", "a\nlonger than the text saved over it\n")
            .unwrap();
        let file = f.path().join(".gitignore");
        let plain = attributes(&file);
        run("attrib", flag, &file);
        let marked = attributes(&file);
        assert_ne!(plain, marked, "{flag}");
        let (repo, _) = repo_with_global(&f);
        let opened = repo.ignore_files("").unwrap();

        repo.save_ignore_file(&edited(&opened[0], "b\n")).unwrap();

        assert_eq!(std::fs::read(&file).unwrap(), b"b\n", "{flag}");
        assert_eq!(attributes(&file), marked, "{flag}");
        run("attrib", &flag.replace('+', "-"), &file);
    }
}

#[cfg(windows)]
#[test]
fn files_of_a_compressed_folder_are_saved() {
    const COMPRESSED: u32 = 0x800;
    let f = test_fixtures::linear(1).unwrap();
    let hooks = f.git_dir().join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    run("compact", "/c", f.path());
    run("compact", "/c", &hooks);
    f.write_file(".gitignore", "a\n").unwrap();
    std::fs::write(hooks.join("pre-commit"), "one\n").unwrap();
    let file = f.path().join(".gitignore");
    assert_ne!(attributes(&file) & COMPRESSED, 0);
    let (repo, _) = repo_with_global(&f);
    let opened = repo.ignore_files("").unwrap();

    repo.save_ignore_file(&edited(&opened[0], "b\n")).unwrap();
    repo.save_hook("pre-commit", "two\n", Some("one\n"))
        .unwrap();

    assert_eq!(std::fs::read(&file).unwrap(), b"b\n");
    assert_eq!(std::fs::read(hooks.join("pre-commit")).unwrap(), b"two\n");
}

#[test]
fn a_hard_linked_file_is_saved_under_both_names() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "a\nb\nc\n").unwrap();
    let other = f.path().join("other");
    std::fs::hard_link(f.path().join(".gitignore"), &other).unwrap();
    let (repo, _) = repo_with_global(&f);
    let opened = repo.ignore_files("").unwrap();
    std::fs::write(&other, "a\nchanged\n").unwrap();
    assert!(repo.save_ignore_file(&edited(&opened[0], "b\n")).is_err());
    assert_eq!(std::fs::read(&other).unwrap(), b"a\nchanged\n");
    let opened = repo.ignore_files("").unwrap();

    repo.save_ignore_file(&edited(&opened[0], "b\n")).unwrap();

    assert_eq!(std::fs::read(&other).unwrap(), b"b\n");
}

#[test]
fn a_read_only_file_is_refused_with_what_to_do_about_it() {
    let f = test_fixtures::linear(1).unwrap();
    f.write_file(".gitignore", "a\n").unwrap();
    let file = f.path().join(".gitignore");
    let writable = file.metadata().unwrap().permissions();
    let mut locked = writable.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&file, locked).unwrap();
    let (repo, _) = repo_with_global(&f);
    let opened = repo.ignore_files("").unwrap();

    let refused = repo
        .save_ignore_file(&edited(&opened[0], "b\n"))
        .unwrap_err()
        .to_string();

    std::fs::set_permissions(&file, writable).unwrap();
    assert!(refused.contains("is read-only"), "{refused}");
    assert_eq!(std::fs::read(&file).unwrap(), b"a\n");
}

// Dotfiles kept elsewhere and linked in: git reads and creates the file through the link.
#[test]
fn a_global_file_linked_to_a_missing_one_creates_it() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let f = test_fixtures::linear(1).unwrap();
    let elsewhere = test_fixtures::tempdir().unwrap();
    let (repo, global) = repo_with_global(&f);
    std::fs::remove_file(&global).unwrap();
    let made = symlink(elsewhere.path().join("rules"), &global);
    #[cfg(windows)]
    if made
        .as_ref()
        .is_err_and(|err| err.raw_os_error() == Some(1314))
    {
        return;
    }
    made.unwrap();
    let opened = repo.ignore_files("").unwrap();

    repo.save_ignore_file(&edited(&opened[2], "*.bak\n"))
        .unwrap();

    assert!(global.is_symlink());
    let rules = std::fs::read(elsewhere.path().join("rules")).unwrap();
    assert_eq!(rules, b"*.bak\n");
}

#[cfg(unix)]
#[test]
fn a_new_file_gets_the_mode_any_new_file_gets() {
    use std::os::unix::fs::PermissionsExt as _;
    let f = test_fixtures::linear(1).unwrap();
    f.write_file("plain", "").unwrap();
    let mode = |name: &str| f.path().join(name).metadata().unwrap().permissions().mode();
    let (repo, _) = repo_with_global(&f);

    repo.save_ignore_file(&draft(IgnoreScope::Folder, "", "a\n"))
        .unwrap();

    assert_eq!(mode(".gitignore"), mode("plain"));
}
