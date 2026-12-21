use crate::line_match::{line_hunks, replaced_lines};
use crate::{RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What the commit that introduced a line did to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LineChange {
    /// Nothing stood at this position in the parent.
    Added,
    /// The line replaced a different one at the same position.
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BlameCommit {
    pub oid: String,
    pub summary: String,
    pub author: String,
    pub email: String,
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
    pub merge: bool,
    /// A root commit: blame could look no further back.
    pub boundary: bool,
    /// The working tree's own lines, which no commit holds yet.
    pub uncommitted: bool,
}

/// The file a commit's lines were read from before that commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviousFile {
    pub oid: String,
    pub path: String,
}

/// One commit and the file it wrote the lines into; `previous` is the same file one
/// step back, absent when the commit created it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BlameSource {
    pub commit: u32,
    pub path: String,
    pub previous: Option<PreviousFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OriginLine {
    pub line: u32,
    pub text: String,
    /// Index into `BlameReport::sources`.
    pub source: u32,
    /// The line's number in the source commit's version of the source file.
    pub orig_line: u32,
    pub change: LineChange,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BlameReport {
    pub commits: Vec<BlameCommit>,
    pub sources: Vec<BlameSource>,
    pub lines: Vec<OriginLine>,
}

pub(crate) const UNCOMMITTED: &str = "0000000000000000000000000000000000000000";

pub(crate) fn is_uncommitted(oid: &str) -> bool {
    is_full_oid(oid) && oid.bytes().all(|b| b == b'0')
}

fn is_full_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl RepoHandle {
    /// `git blame --porcelain -M -C -C`: every line with the commit, file and line it came
    /// from. `rev` of `None` blames the working tree file.
    pub fn blame_origins(
        &self,
        path: &str,
        rev: Option<&str>,
        ignore_whitespace: bool,
    ) -> Result<BlameReport> {
        let mut args = vec![
            "-c",
            "core.quotepath=off",
            "blame",
            "--porcelain",
            "-M",
            "-C",
            "-C",
        ];
        if ignore_whitespace {
            args.push("-w");
        }
        let resolved;
        if let Some(rev) = rev {
            if rev.starts_with('-') {
                resolved = crate::repo::rev_id(&self.repo, rev)
                    .map_err(|err| {
                        crate::GitError::InvalidState(format!("cannot resolve {rev}: {err}"))
                    })?
                    .to_string();
                args.push(&resolved);
            } else {
                args.push(rev);
            }
        }
        args.extend(["--", path]);

        let mut report = parse_porcelain(&self.read_blame_output(&args)?)?;
        for commit in &mut report.commits {
            commit.merge = !commit.uncommitted && self.parent_count(&commit.oid) > 1;
        }
        self.mark_changes(&mut report, ignore_whitespace);
        Ok(report)
    }

    pub(crate) fn parent_count(&self, oid: &str) -> usize {
        gix::ObjectId::from_hex(oid.as_bytes())
            .ok()
            .and_then(|id| self.repo.find_commit(id).ok())
            .map_or(0, |commit| commit.parent_ids().count())
    }

    /// Lines as text, `\r` dropped; `None` when the file is absent there.
    pub(crate) fn text_lines(&self, rev: &str, path: &str) -> Result<Option<Vec<String>>> {
        let bytes = if is_uncommitted(rev) {
            self.blob_on_disk(path)?
        } else {
            self.blob_at(rev, path)?
        };
        Ok(bytes.map(|bytes| split_lines(&String::from_utf8_lossy(&bytes))))
    }

    /// Diffs each source against its previous version: a line in a hunk that also
    /// removed lines was modified, one in a pure insertion was added.
    fn mark_changes(&self, report: &mut BlameReport, ignore_whitespace: bool) {
        let mut by_source = Vec::new();
        if report
            .sources
            .iter()
            .filter(|s| s.previous.is_some())
            .nth(1)
            .is_some()
        {
            by_source.resize_with(report.sources.len(), Vec::new);
            for (index, line) in report.lines.iter().enumerate() {
                let source = line.source as usize;
                if report
                    .sources
                    .get(source)
                    .is_some_and(|source| source.previous.is_some())
                {
                    by_source[source].push(index);
                }
            }
        }
        let mut flags = Vec::new();
        for (index, source) in report.sources.iter().enumerate() {
            let Some(previous) = &source.previous else {
                continue;
            };
            let Some(commit) = report.commits.get(source.commit as usize) else {
                continue;
            };
            let rev = if commit.uncommitted {
                UNCOMMITTED
            } else {
                commit.oid.as_str()
            };
            let (Ok(Some(mut before)), Ok(Some(mut after))) = (
                self.text_lines(&previous.oid, &previous.path),
                self.text_lines(rev, &source.path),
            ) else {
                tracing::debug!(path = %source.path, context = "no versions to mark changes from");
                continue;
            };
            if ignore_whitespace {
                for line in before.iter_mut().chain(&mut after) {
                    line.retain(|c| !c.is_whitespace());
                }
            }
            flags.clear();
            flags.resize(after.len(), false);
            for hunk in line_hunks(&before, &after) {
                let old = &before[hunk.before.start as usize..hunk.before.end as usize];
                let new = &after[hunk.after.start as usize..hunk.after.end as usize];
                for (at, replaced) in hunk.after.zip(replaced_lines(old, new)) {
                    if let Some(flag) = flags.get_mut(at as usize) {
                        *flag = replaced;
                    }
                }
            }
            #[cfg(test)]
            {
                let groups = by_source.capacity() * size_of::<Vec<usize>>()
                    + by_source
                        .iter()
                        .map(|rows| rows.capacity() * size_of::<usize>())
                        .sum::<usize>();
                HELD.set(HELD.get().max(flags.capacity() + groups));
            }
            let mark = |line: &mut OriginLine| {
                if flags
                    .get(line.orig_line.saturating_sub(1) as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    line.change = LineChange::Modified;
                }
            };
            if let Some(rows) = by_source.get(index) {
                for &row in rows {
                    mark(&mut report.lines[row]);
                }
            } else {
                report
                    .lines
                    .iter_mut()
                    .filter(|line| line.source as usize == index)
                    .for_each(mark);
            }
        }
    }
}

pub(crate) fn split_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect()
}

#[derive(Default)]
struct Parser {
    report: BlameReport,
    commits: HashMap<String, u32>,
    sources: HashMap<(u32, String), u32>,
    /// The last file each commit was reported with; porcelain names it only once.
    files: HashMap<u32, File>,
    commit: u32,
    orig_line: u32,
    final_line: u32,
    previous: Option<PreviousFile>,
}

enum File {
    Named(String, Option<PreviousFile>),
    Indexed(u32),
}

fn parse_porcelain(stdout: &str) -> Result<BlameReport> {
    let mut parser = Parser::default();
    for line in stdout.split('\n') {
        if let Some(text) = line.strip_prefix('\t') {
            parser.push_line(text);
        } else if !parser.header(line) {
            parser.detail(line)?;
        }
    }
    Ok(parser.report)
}

impl Parser {
    fn header(&mut self, line: &str) -> bool {
        let mut fields = line.split(' ');
        let (Some(oid), Some(orig), Some(fin)) = (fields.next(), fields.next(), fields.next())
        else {
            return false;
        };
        if !is_full_oid(oid) {
            return false;
        }
        let (Ok(orig), Ok(fin)) = (orig.parse(), fin.parse()) else {
            return false;
        };
        self.commit = self.commit_index(oid);
        self.orig_line = orig;
        self.final_line = fin;
        self.previous = None;
        true
    }

    fn commit_index(&mut self, oid: &str) -> u32 {
        if let Some(index) = self.commits.get(oid) {
            return *index;
        }
        let index = u32::try_from(self.report.commits.len()).unwrap_or(u32::MAX);
        self.report.commits.push(BlameCommit {
            oid: oid.to_owned(),
            summary: String::new(),
            author: String::new(),
            email: String::new(),
            timestamp: 0,
            merge: false,
            boundary: false,
            uncommitted: is_uncommitted(oid),
        });
        self.commits.insert(oid.to_owned(), index);
        index
    }

    fn detail(&mut self, line: &str) -> Result<()> {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key == "previous" {
            if let Some((oid, path)) = value.split_once(' ') {
                self.previous = Some(PreviousFile {
                    oid: oid.to_owned(),
                    path: unquote_path(path)?,
                });
            }
            return Ok(());
        }
        if key == "filename" {
            let file = File::Named(unquote_path(value)?, self.previous.take());
            self.files.insert(self.commit, file);
            return Ok(());
        }
        let Some(commit) = self.report.commits.get_mut(self.commit as usize) else {
            return Ok(());
        };
        match key {
            "author" => commit.author = value.to_owned(),
            "author-mail" => {
                commit.email = value
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_owned();
            }
            "author-time" => commit.timestamp = value.parse().unwrap_or_default(),
            "summary" => commit.summary = value.to_owned(),
            "boundary" => commit.boundary = true,
            _ => {}
        }
        Ok(())
    }

    fn push_line(&mut self, text: &str) {
        let file = self
            .files
            .entry(self.commit)
            .or_insert_with(|| File::Named(String::new(), None));
        let source = match file {
            File::Indexed(index) => *index,
            File::Named(path, previous) => {
                let key = (self.commit, std::mem::take(path));
                let index = *self
                    .sources
                    .entry(key)
                    .or_insert_with_key(|(commit, path)| {
                        let index = u32::try_from(self.report.sources.len()).unwrap_or(u32::MAX);
                        self.report.sources.push(BlameSource {
                            commit: *commit,
                            path: path.clone(),
                            previous: previous.take(),
                        });
                        index
                    });
                *file = File::Indexed(index);
                index
            }
        };
        self.report.lines.push(OriginLine {
            line: self.final_line,
            text: text.strip_suffix('\r').unwrap_or(text).to_owned(),
            source,
            orig_line: self.orig_line,
            change: LineChange::Added,
        });
        self.final_line += 1;
        self.orig_line += 1;
    }
}

/// Undoes git's C-style quoting of a path that holds `"`, `\` or control characters.
pub(crate) fn unquote_path(raw: &str) -> Result<String> {
    let (bytes, consumed) =
        gix::quote::ansi_c::undo(raw.into()).map_err(|_| crate::worktree::unsupported_path())?;
    if consumed != raw.len() || bytes.contains(&0) {
        return Err(crate::worktree::unsupported_path());
    }
    String::from_utf8(bytes.into_owned().into()).map_err(|_| crate::worktree::unsupported_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_controls_are_preserved() {
        assert!(unquote_path(r#""a"x"#).is_err());
        assert!(unquote_path(r#""\377""#).is_err());
        assert_eq!(unquote_path(r#""\a\b\v\f""#).unwrap(), "\x07\x08\x0b\x0c");
    }

    #[test]
    fn a_plain_path_is_left_alone() {
        assert_eq!(
            unquote_path("dir/naïve name.txt").unwrap(),
            "dir/naïve name.txt"
        );
    }

    #[test]
    fn a_quoted_path_loses_its_quotes_and_escapes() {
        assert_eq!(unquote_path(r#""a\"b\\c\td""#).unwrap(), "a\"b\\c\td");
        assert_eq!(unquote_path(r#""na\303\257ve""#).unwrap(), "naïve");
    }

    #[test]
    fn a_group_without_a_filename_reuses_the_commit_one() {
        let oid = "a".repeat(40);
        let text = format!(
            "{oid} 1 1 2\nauthor A\nsummary s\nprevious {} old.txt\nfilename new.txt\n\tone\n\
             {oid} 2 2\n\ttwo\n",
            "b".repeat(40)
        );

        let report = parse_porcelain(&text).unwrap();

        assert_eq!(report.lines.len(), 2);
        assert_eq!(report.lines[1].source, 0);
        assert_eq!(report.sources[0].path, "new.txt");
        assert_eq!(
            report.sources[0].previous.as_ref().map(|p| p.path.as_str()),
            Some("old.txt")
        );
    }

    #[test]
    fn source_indices_follow_each_commits_last_filename() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let text = format!(
            "{a} 1 1 1\nprevious {b} old.txt\nfilename first.txt\n\tone\n\
             {b} 2 2 1\nfilename second.txt\n\ttwo\n\
             {a} 3 3 1\n\tthree\n\
             {a} 4 4 1\nfilename third.txt\n\tfour\n\
             {b} 5 5 1\n\tfive\n\
             {a} 6 6 1\nfilename first.txt\n\tsix\n"
        );
        let report = parse_porcelain(&text).unwrap();
        assert_eq!(report.sources.len(), 3);
        assert_eq!(
            report
                .lines
                .iter()
                .map(|line| line.source)
                .collect::<Vec<_>>(),
            [0, 1, 0, 2, 1, 0]
        );
        assert_eq!(report.sources[0].previous.as_ref().unwrap().path, "old.txt");
    }

    #[test]
    fn sha256_names_are_read_and_their_zeros_are_the_working_tree() {
        let oid = "c".repeat(64);
        let zeros = "0".repeat(64);
        let text = format!(
            "{oid} 1 1 1\nauthor A\nsummary s\nfilename a.txt\n\tone\n\
             {zeros} 2 2 1\nauthor Not Committed Yet\nsummary s\nfilename a.txt\n\ttwo\n"
        );

        let report = parse_porcelain(&text).unwrap();

        assert_eq!(report.lines.len(), 2);
        assert_eq!(report.commits[0].oid, oid);
        assert!(!report.commits[0].uncommitted);
        assert!(report.commits[1].uncommitted);
        assert!(is_uncommitted(&zeros));
        assert!(is_uncommitted(UNCOMMITTED));
        assert!(!is_uncommitted(&oid));
    }
}

#[cfg(test)]
thread_local! {
    static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn flags_hold_one_revision() {
    let f = test_fixtures::linear(1).unwrap();
    let mut lines = vec!["original content"; 100];
    for i in 0..=4 {
        lines[i] = ["zero", "one", "two", "three", "four"][i];
        f.write_file("tracked", &lines.join("\n")).unwrap();
        f.git(&["add", "tracked"]).unwrap();
        f.commit_staged(i as i64 + 2, "edit").unwrap();
    }
    let repo = RepoHandle::open(f.path()).unwrap();
    HELD.set(0);
    let report = repo.blame_origins("tracked", Some("HEAD"), false).unwrap();
    assert_eq!(report.sources.len(), 5);
    assert!(
        report.lines[1..5]
            .iter()
            .all(|l| l.change == LineChange::Modified)
    );
    assert!(
        report.lines[5..]
            .iter()
            .all(|l| l.change == LineChange::Added)
    );
    assert!(HELD.get() < 400);
}

#[test]
fn dense_source_needs_only_flags() {
    let f = test_fixtures::linear(1).unwrap();
    for (i, text) in ["before", "after"].into_iter().enumerate() {
        f.write_file("tracked", &vec![text; 1024].join("\n"))
            .unwrap();
        f.git(&["add", "tracked"]).unwrap();
        f.commit_staged(i as i64 + 2, "replace").unwrap();
    }
    HELD.set(0);
    let report = RepoHandle::open(f.path())
        .unwrap()
        .blame_origins("tracked", Some("HEAD"), false)
        .unwrap();
    assert_eq!(report.sources.len(), 1);
    assert_eq!(report.lines.len(), 1024);
    assert!(
        report
            .lines
            .iter()
            .all(|l| l.change == LineChange::Modified)
    );
    assert_eq!(HELD.get(), 1024);
}
