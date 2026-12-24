//! Patches out (`format-patch`, `diff --binary`) and in (`apply`, `am`), F-948.

use crate::{GitError, RepoHandle, Result};
use serde::{Deserialize, Serialize};

#[test]
fn incomplete_new_file_diff_is_never_exported() {
    let fixture = test_fixtures::linear(1).unwrap();
    let repo = RepoHandle::open(fixture.path()).unwrap();
    std::fs::write(fixture.path().join("new.txt"), "new content\n").unwrap();
    crate::children::FAIL_PIPE.set(Some(false));
    let Err(GitError::Command(error)) = repo.new_file_patch("new.txt") else {
        panic!("incomplete diff was not reported as a command error");
    };
    assert_eq!(error.exit_code, Some(1));
    assert!(error.stdout.contains("+new content"));
    assert!(error.stderr.contains("Incomplete stdout"));
    assert!(error.command.contains("--no-index"));
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl PatchFile {
    pub fn write_to(&self, directory: &std::path::Path) -> Result<std::path::PathBuf> {
        use std::io::Write as _;
        let options = gix::validate::path::component::Options {
            protect_windows: cfg!(windows),
            protect_ntfs: cfg!(windows),
            protect_hfs: cfg!(target_os = "macos"),
        };
        gix::validate::path::component(self.name.as_bytes().into(), None, options)
            .map_err(|err| GitError::InvalidState(format!("Invalid patch filename: {err}")))?;
        let target = directory.join(&self.name);
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&self.bytes)?;
        file.persist(&target).map_err(|err| err.error)?;
        Ok(target)
    }
}

/// `apply` to the working tree, `apply --3way` to the index too, `am --3way` for commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PatchMode {
    WorkTree,
    Index,
    Mailbox,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PatchStat {
    pub path: String,
    pub old_path: Option<String>,
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PatchPreview {
    pub files: Vec<PatchStat>,
    pub problem: Option<String>,
    pub conflicts: bool,
}

/// A clipboard holds anything; only text with a diff in it is taken for a patch.
#[must_use]
pub fn looks_like_patch(text: &str) -> bool {
    text.lines().any(|line| {
        line.starts_with("diff --git ") || line.starts_with("+++ ") || line == "GIT binary patch"
    }) && text
        .lines()
        .any(|line| line.starts_with("@@ ") || line == "GIT binary patch")
}

/// CRLF on every line, git's header lines too, is a clipboard's conversion: git writes none.
#[must_use]
pub fn pasted_patch(text: &str) -> String {
    let lines = text.matches('\n').count();
    if lines > 0 && text.matches("\r\n").count() == lines {
        text.replace("\r\n", "\n")
    } else {
        text.to_owned()
    }
}

/// What `git apply` can read back whatever the user's config says: Git for Windows converts
/// `.docx` and `.pdf` to text by default, `diff.noprefix` drops the prefixes, and
/// `diff.context=0` the lines a change is found by. Of a submodule a patch carries the commit.
const PATCH_DIFF: &[&str] = &[
    "diff",
    "--binary",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--unified=3",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--submodule=short",
    "--ignore-submodules=dirty",
];

/// The same for `format-patch`, which reads `format.*` as well. `format.useAutoBase` fails
/// on commits below the upstream.
const MAIL_PATCH: &[&str] = &[
    "format-patch",
    "--unified=3",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--ignore-submodules=dirty",
    "--encoding=UTF-8",
    "--no-cover-letter",
    "--no-base",
];

impl RepoHandle {
    /// Oldest first; a merge is refused, as `format-patch` would silently leave it out.
    pub fn format_patches(&self, commits: &[String]) -> Result<Vec<PatchFile>> {
        if commits.is_empty() {
            return Err(GitError::InvalidState("no commit to save".to_owned()));
        }
        let oids = commits
            .iter()
            .map(|rev| self.resolve_commit(rev).map(|id| id.to_string()))
            .collect::<Result<Vec<_>>>()?;
        let mut merges = vec!["rev-list", "--no-walk", "--merges"];
        merges.extend(oids.iter().map(String::as_str));
        if let Some(merge) = self.read_git(&merges)?.lines().next() {
            return Err(GitError::InvalidState(format!(
                "{} is a merge commit: a patch cannot carry a merge",
                &merge[..merge.len().min(8)]
            )));
        }

        let dir = tempfile::tempdir()?;
        let out = dir.path().to_string_lossy().into_owned();
        // `--root`: a root commit given alone is otherwise skipped without a word.
        let mut args = MAIL_PATCH.to_vec();
        args.extend(["--root", "--no-walk", "-o", &out]);
        args.extend(oids.iter().map(String::as_str));
        self.write_git(&args)?;

        let mut names = std::fs::read_dir(dir.path())?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<std::io::Result<Vec<_>>>()?;
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let bytes = std::fs::read(dir.path().join(&name))?;
                Ok(PatchFile { name, bytes })
            })
            .collect()
    }

    /// `diff --binary [--cached]` of the paths; untracked ones as new files.
    pub fn worktree_patch(&self, paths: &[String], staged: bool) -> Result<Vec<u8>> {
        if paths.is_empty() {
            return Err(GitError::InvalidState("no file to save".to_owned()));
        }
        let paths = if staged {
            self.with_rename_sources(paths)?
        } else {
            self.with_unstaged_rename_sources(paths)?
        };
        let mut patch = Vec::new();
        for batch in crate::runner::command_line_batches(&paths) {
            let mut args = PATCH_DIFF.to_vec();
            if staged {
                args.push("--cached");
            }
            args.push("--");
            args.extend(batch.iter().map(String::as_str));
            patch.extend(self.run_git_bytes_literal(&args)?);
        }
        if !staged {
            for path in self.untracked_among(&paths)? {
                patch.extend(self.new_file_patch(&path)?);
            }
        }
        if patch.is_empty() {
            return Err(GitError::InvalidState(
                "the chosen files have no changes here".to_owned(),
            ));
        }
        Ok(patch)
    }

    fn untracked_among(&self, paths: &[String]) -> Result<Vec<String>> {
        let mut tracked = std::collections::HashSet::new();
        for batch in crate::runner::command_line_batches(paths) {
            let mut args = vec!["ls-files", "-z", "--"];
            args.extend(batch.iter().map(String::as_str));
            let listed = self.read_literal_paths(&args)?;
            tracked.extend(listed.split('\0').map(str::to_owned));
        }
        Ok(paths
            .iter()
            .filter(|path| !tracked.contains(*path) && self.root().join(path).is_file())
            .cloned()
            .collect())
    }

    /// `diff --no-index` exits 1 when the sides differ, which they always do here.
    fn new_file_patch(&self, path: &str) -> Result<Vec<u8>> {
        let mut args = PATCH_DIFF.to_vec();
        args.extend(["--no-index", "--", "/dev/null", path]);
        let started = std::time::Instant::now();
        let mut command = self.base_git(&args);
        let output = self.raw_output(&mut command, &args, None, started)?;
        if matches!(output.status.code(), Some(0 | 1)) {
            return Ok(output.stdout);
        }
        Err(self.failed(crate::runner::redact_command(&args), &output, started))
    }

    pub fn patch_preview(&self, text: &str, mode: PatchMode) -> Result<PatchPreview> {
        let (code, stdout, stderr) = self.quiet_apply(&["--numstat", "-z"], text)?;
        if code != Some(0) {
            return Ok(PatchPreview {
                problem: Some(stderr),
                ..PatchPreview::default()
            });
        }
        let files = parse_numstat(&stdout);
        let check: &[&str] = match mode {
            PatchMode::WorkTree => &["--check"],
            PatchMode::Index => &["--check", "--3way"],
            // `am` commits on top of HEAD and refuses a dirty index, so the index is HEAD.
            PatchMode::Mailbox => &["--check", "--3way", "--cached"],
        };
        let (code, _, stderr) = self.quiet_apply(check, text)?;
        Ok(PatchPreview {
            files,
            conflicts: code == Some(0) && stderr.contains("with conflicts"),
            problem: (code != Some(0)).then_some(stderr),
        })
    }

    /// Out of the journal: a refused check is shown in the dialog, not as an error notice.
    fn quiet_apply(&self, args: &[&str], text: &str) -> Result<(Option<i32>, String, String)> {
        let mut all = vec!["apply"];
        all.extend_from_slice(args);
        all.push("-");
        let mut command = self.base_git(&all);
        let output = self.raw_output(
            &mut command,
            &all,
            Some(text.as_bytes()),
            std::time::Instant::now(),
        )?;
        let stderr = String::from_utf8_lossy(&output.stderr)
            .trim_end()
            .to_owned();
        tracing::debug!(args = ?all, code = ?output.status.code(), %stderr, "patch check");
        Ok((
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr,
        ))
    }

    /// `--3way` and `am` may stop on conflicts and leave the rest to the user.
    pub fn apply_user_patch(&self, text: &str, mode: PatchMode) -> Result<()> {
        if text.trim().is_empty() {
            return Err(GitError::InvalidState("an empty patch".to_owned()));
        }
        let args: &[&str] = match mode {
            PatchMode::WorkTree => &["apply", "-"],
            PatchMode::Index => &["apply", "--3way", "-"],
            PatchMode::Mailbox => &["am", "--3way"],
        };
        tracing::info!(?mode, bytes = text.len(), "applying a patch");
        self.write_git_fed(args, text.as_bytes())
    }

    pub fn unapply_user_patch(&self, text: &str, index: bool) -> Result<()> {
        let mut args = vec!["apply", "--reverse"];
        if index {
            args.push("--index");
        }
        args.push("-");
        self.write_git_fed(&args, text.as_bytes())
    }
}

/// `apply --numstat -z`: `added\tremoved\tpath\0`, or for a rename an empty path followed
/// by `old\0new\0`; `-` counts for a binary file.
#[must_use]
pub fn parse_numstat(out: &str) -> Vec<PatchStat> {
    let mut fields = out.split('\0');
    let mut stats = Vec::new();
    while let Some(head) = fields.next() {
        let mut parts = head.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (old_path, path) = if path.is_empty() {
            let old = fields.next().unwrap_or_default().to_owned();
            let new = fields.next().unwrap_or_default().to_owned();
            (Some(old), new)
        } else {
            (None, path.to_owned())
        };
        stats.push(PatchStat {
            path,
            old_path,
            added: added.parse().ok(),
            removed: removed.parse().ok(),
        });
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_export_keeps_completed_patches_on_pipe_failure() {
        let f = test_fixtures::linear(2).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let repo = RepoHandle::open(f.path())
            .unwrap()
            .with_journal(std::sync::Arc::new(move |r| send.send(r).unwrap()));
        let commits = ["HEAD".to_owned()];
        let clean = repo.format_patches(&commits).unwrap();
        crate::children::fail_pipe_for(&["format-patch"], false);
        let saved = repo.format_patches(&commits).unwrap();
        assert_eq!(saved[0].bytes, clean[0].bytes);
        assert_eq!(saved[0].name, clean[0].name);
        let warnings: Vec<_> = receive
            .try_iter()
            .filter(|r| r.severity == crate::Severity::Warning)
            .collect();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].summary.contains("Incomplete stdout"));
    }

    #[test]
    fn saving_a_patch_keeps_the_server_filename_inside_the_selected_folder() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("patches");
        std::fs::create_dir(&folder).unwrap();
        let patch = |name: &str| PatchFile {
            name: name.to_owned(),
            bytes: b"patch".to_vec(),
        };
        for name in ["../elsewhere", "/other/file", "./", ".git"] {
            assert!(patch(name).write_to(&folder).is_err(), "{name}");
        }
        assert!(!directory.path().join("elsewhere").exists());
        let saved = patch("0001-change.patch").write_to(&folder).unwrap();
        assert_eq!(std::fs::read(saved).unwrap(), b"patch");
    }

    #[test]
    fn numstat_reads_counts_binaries_and_renames() {
        let stats = parse_numstat("1\t2\ta.txt\0-\t-\tb.bin\x000\t0\t\0old.txt\0new.txt\0");
        assert_eq!(
            stats,
            vec![
                PatchStat {
                    path: "a.txt".into(),
                    old_path: None,
                    added: Some(1),
                    removed: Some(2)
                },
                PatchStat {
                    path: "b.bin".into(),
                    old_path: None,
                    added: None,
                    removed: None
                },
                PatchStat {
                    path: "new.txt".into(),
                    old_path: Some("old.txt".into()),
                    added: Some(0),
                    removed: Some(0)
                },
            ]
        );
    }

    #[test]
    fn a_patch_is_told_from_other_text() {
        assert!(looks_like_patch(
            "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n"
        ));
        assert!(!looks_like_patch("https://example.com/repo.git"));
        assert!(!looks_like_patch("+++ not a hunk"));
    }

    #[test]
    fn crlf_on_every_line_is_taken_off_and_mixed_endings_stay() {
        assert_eq!(pasted_patch("a\r\nb\r\n"), "a\nb\n");
        assert_eq!(pasted_patch("a\nb\r\n"), "a\nb\r\n");
    }
}
