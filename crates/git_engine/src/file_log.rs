use crate::{RepoHandle, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileChange {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    /// A type change, or a status this reader does not know yet.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileRevision {
    pub oid: String,
    pub parents: Vec<String>,
    pub summary: String,
    pub author: String,
    pub email: String,
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
    /// The name the file had at this commit.
    pub path: String,
    /// The name before this commit, for a rename or a copy.
    pub previous_path: Option<String>,
    pub change: FileChange,
}

const RECORD: char = '\u{1e}';
const FIELD: char = '\u{1f}';

impl RepoHandle {
    /// Newest first, starting at `rev` (HEAD when `None`); `follow` crosses renames the
    /// way `git log --follow` does, which is why this read goes through the CLI (R-280).
    pub fn file_log(
        &self,
        path: &str,
        rev: Option<&str>,
        follow: bool,
        limit: usize,
    ) -> Result<Vec<FileRevision>> {
        if rev.is_none() && self.repo.head_id().is_err() {
            return Ok(Vec::new());
        }

        let count = format!("-{}", limit.clamp(1, 100_000));
        let format = format!("--format={RECORD}%H{FIELD}%P{FIELD}%aN{FIELD}%aE{FIELD}%at{FIELD}%s");
        let mut args = vec![
            "-c",
            "core.quotepath=off",
            // Off, git leaves the first commit without its file.
            "-c",
            "log.showRoot=true",
            "log",
            "--no-show-signature",
            "--encoding=UTF-8",
            "-M",
            "-z",
            "--name-status",
            "--no-color",
            &count,
            &format,
        ];
        if follow {
            args.push("--follow");
        }
        let rev = rev.unwrap_or("HEAD");
        if rev.starts_with('-') {
            args.push("--end-of-options");
        }
        args.push(rev);
        args.extend(["--", path]);

        parse_file_log(&self.run_git_bytes_literal(&args)?)
    }
}

fn parse_file_log(stdout: &[u8]) -> Result<Vec<FileRevision>> {
    let mut revisions = Vec::new();
    let mut fields = stdout.split(|b| *b == 0);
    let mut current = None;
    while let Some(field) = fields.next() {
        let field = String::from_utf8_lossy(field);
        let field = field.trim_start_matches('\n');
        if field.is_empty() {
            continue;
        }
        if let Some(header) = field.strip_prefix(RECORD) {
            if let Some(previous) = current.take() {
                revisions.push(previous);
            }
            current = revision_of(header);
        } else {
            apply_status(current.as_mut(), field, &mut fields)?;
        }
    }
    revisions.extend(current);
    Ok(revisions)
}

fn revision_of(header: &str) -> Option<FileRevision> {
    let mut fields = header.splitn(6, FIELD);
    let oid = fields.next()?.trim().to_owned();
    if oid.is_empty() {
        return None;
    }
    let parents = fields
        .next()?
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let author = fields.next()?.to_owned();
    let email = fields.next()?.to_owned();
    let timestamp = fields.next()?.parse().ok()?;
    let summary = fields.next().unwrap_or_default().trim_end().to_owned();
    Some(FileRevision {
        oid,
        parents,
        summary,
        author,
        email,
        timestamp,
        path: String::new(),
        previous_path: None,
        change: FileChange::Other,
    })
}

/// `-z --name-status` writes `M\0path\0`, or `R100\0old\0new\0` for a rename.
fn apply_status<'a>(
    revision: Option<&mut FileRevision>,
    status: &str,
    tokens: &mut impl Iterator<Item = &'a [u8]>,
) -> Result<()> {
    let change = match status.chars().next() {
        Some('A') => FileChange::Added,
        Some('M') => FileChange::Modified,
        Some('D') => FileChange::Deleted,
        Some('R') => FileChange::Renamed,
        Some('C') => FileChange::Copied,
        _ => FileChange::Other,
    };
    let mut path = || {
        std::str::from_utf8(tokens.next().unwrap_or_default())
            .map_err(|_| crate::worktree::unsupported_path())
    };
    let first = path()?;
    let second = matches!(change, FileChange::Renamed | FileChange::Copied)
        .then(path)
        .transpose()?;
    if let Some(revision) = revision.filter(|row| row.path.is_empty()) {
        revision.change = change;
        revision.path = second.unwrap_or(first).to_owned();
        revision.previous_path = second.map(|_| first.to_owned());
    }
    Ok(())
}

#[test]
fn log_records_consume_both_raw_rename_fields() {
    let head = "\x1ea\x1f\x1fname\x1fmail\x1f1\x1ftitle\x1emore\0";
    let rows = parse_file_log(
        format!("{head}\nR100\0\n\0\nb\x1ec\0M\0extra\0{head}{head}A\0\n\0").as_bytes(),
    )
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].summary, "title\x1emore");
    assert_eq!(rows[0].previous_path.as_deref(), Some("\n"));
    assert_eq!(rows[0].path, "\nb\x1ec");
    assert!(rows[1].path.is_empty());
    assert_eq!(rows[2].path, "\n");
}

#[test]
fn raw_log_paths_remain_strict_on_both_sides() {
    for pair in [b"old\0\xff\0".as_slice(), b"\xff\0new\0"] {
        let mut bytes = b"\x1ea\x1f\x1fname\x1fmail\x1f1\x1ftitle\0\nR100\0".to_vec();
        bytes.extend_from_slice(pair);
        assert!(parse_file_log(&bytes).is_err());
    }
}
