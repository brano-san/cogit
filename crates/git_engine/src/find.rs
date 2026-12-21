use crate::line_history::{LogHeader, new_side, path_of};
use crate::text_search::contains_lowered;
use crate::{CommitQuery, GitError, GraphView, RepoHandle, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FoundKind {
    Branch,
    Tag,
    Commit,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub kind: FoundKind,
    pub label: String,
    pub detail: String,
    pub oid: String,
}

impl RepoHandle {
    /// Refs first, then commits, then files: a name the user types is far more likely to
    /// be a branch than a path that happens to contain it.
    pub fn find(&self, query: &str, limit: usize) -> Result<Vec<Found>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let mut found = Vec::new();
        for branch in self.named_branches()? {
            if contains_lowered(&branch.name, &needle) {
                found.push(Found {
                    kind: FoundKind::Branch,
                    label: branch.name,
                    detail: branch.full_name,
                    oid: branch.oid,
                });
                if found.len() == limit {
                    return Ok(found);
                }
            }
        }
        for tag in self.tags_matching(|name| contains_lowered(name, &needle))? {
            found.push(Found {
                kind: FoundKind::Tag,
                label: tag.name,
                detail: tag.full_name,
                oid: tag.oid,
            });
            if found.len() == limit {
                return Ok(found);
            }
        }

        // "added" or "cafe" is a word as often as a hash: both are looked for.
        let looks_like_hash = needle.len() >= 4 && needle.chars().all(|c| c.is_ascii_hexdigit());
        let by_prefix = if looks_like_hash {
            self.commits_by_prefix(&needle, limit - found.len())
        } else {
            Vec::new()
        };
        let mut listed: HashSet<gix::ObjectId> = by_prefix
            .iter()
            .filter_map(|item| gix::ObjectId::from_hex(item.oid.as_bytes()).ok())
            .collect();
        found.extend(by_prefix);
        if found.len() < limit {
            // Newest first, and streamed: the graph's order reads the whole walk before
            // the first row, and the limit stopped nothing.
            let search = CommitQuery {
                message: Some(needle.clone()),
                view: GraphView {
                    date_order: true,
                    ..GraphView::default()
                },
                ..CommitQuery::default()
            };
            let rows = crate::GraphRows {
                reuse: None,
                record: None,
                text: true,
                cut: None,
            };
            self.graph_commits(&search, 50.min(limit - found.len()), rows, |chunk| {
                for row in chunk {
                    if !listed.insert(row.id) {
                        continue;
                    }
                    found.push(Found {
                        kind: FoundKind::Commit,
                        label: row.text.summary,
                        detail: row.text.author_name.to_string(),
                        oid: row.id.to_string(),
                    });
                    if found.len() == limit {
                        return false;
                    }
                }
                true
            })?;
        }

        if found.len() == limit {
            return Ok(found);
        }
        for path in self.head_paths(&needle, limit - found.len())? {
            found.push(Found {
                kind: FoundKind::File,
                label: path,
                detail: "in the current tree".to_owned(),
                oid: String::new(),
            });
        }

        Ok(found)
    }

    /// Commits whose id starts with `hex`, read from the pack indexes instead of a walk that
    /// reads every commit's text. Unreachable commits are among them, as `git show` finds them.
    fn commits_by_prefix(&self, hex: &str, limit: usize) -> Vec<Found> {
        let Ok(prefix) = gix::hash::Prefix::from_hex(hex) else {
            return Vec::new();
        };
        let mut candidates = HashSet::new();
        if let Err(err) = self
            .repo
            .objects
            .lookup_prefix(prefix, Some(&mut candidates))
        {
            tracing::error!(error = ?err, context = "find: looking up an object id prefix");
            return Vec::new();
        }
        if candidates.is_empty() {
            return Vec::new();
        }
        let mut ids: Vec<gix::ObjectId> = candidates.into_iter().collect();
        ids.sort_unstable();
        let mailmap = self.mailmap();
        ids.into_iter()
            .filter(|id| {
                self.repo
                    .find_header(*id)
                    .is_ok_and(|header| header.kind() == gix::object::Kind::Commit)
            })
            .filter_map(|id| {
                let oid = id.to_string();
                let text = self.commit_text(&oid, &mailmap).ok()?;
                Some(Found {
                    kind: FoundKind::Commit,
                    label: text.summary,
                    detail: text.author_name.to_string(),
                    oid,
                })
            })
            .take(limit)
            .collect()
    }

    fn head_paths(&self, needle: &str, limit: usize) -> Result<Vec<String>> {
        let Ok(head) = self.repo.head_commit() else {
            return Ok(Vec::new());
        };
        let Ok(tree) = head.tree() else {
            return Ok(Vec::new());
        };

        let mut paths = Vec::new();
        let walked = crate::tree_files::each_file(&tree, |path, _| {
            if paths.len() >= limit {
                return std::ops::ControlFlow::Break(());
            }
            let path = crate::search::lossy(path);
            if contains_lowered(&path, needle) {
                paths.push(path.into_owned());
            }
            std::ops::ControlFlow::Continue(())
        });
        Ok(if walked.is_ok() { paths } else { Vec::new() })
    }
}

/// One edit to the fragment under investigation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct InvestigationStep {
    pub oid: String,
    pub summary: String,
    pub author: String,
    pub email: String,
    #[specta(type = specta_typescript::Number)]
    pub timestamp: i64,
    /// The path the file had at this commit, which a rename changes under the range.
    pub path: String,
    /// The unified diff of this edit, restricted to the range.
    pub diff: String,
}

/// Starts a record. A diff line can never begin with it: diff bodies start with `diff`,
/// `---`, `+++`, `@@`, a space, `+`, `-` or a backslash.
const STEP: &str = "<<cogit-step>>";

impl RepoHandle {
    /// Every commit that changed lines `from..=to` of `path`, newest first, each with the
    /// diff of that one edit.
    ///
    /// `git log -L` traces the range through edits and follows it across renames, which is
    /// why this one read goes through the CLI rather than `gix` (R-104).
    pub fn investigate(
        &self,
        path: &str,
        from: u32,
        to: u32,
        limit: usize,
    ) -> Result<Vec<InvestigationStep>> {
        if from == 0 {
            return Err(GitError::InvalidState("line numbers start at 1".to_owned()));
        }
        if to < from {
            return Err(GitError::InvalidState(format!(
                "range {from},{to} ends before it starts"
            )));
        }

        let range = format!("{from},{to}:{path}");
        let count = format!("-{}", limit.clamp(1, 1000));
        let output = self.read_bytes_with(
            &[
                "-c",
                "core.quotepath=off",
                "log",
                "--no-show-signature",
                "--encoding=UTF-8",
                "-L",
                &range,
                &count,
                "--no-color",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                &format!("--format={STEP}%H%x09%aN%x09%aE%x09%at%x09%s"),
            ],
            &[],
        )?;

        parse_investigation(&output)
    }
}

fn parse_investigation(stdout: &[u8]) -> Result<Vec<InvestigationStep>> {
    let mut steps: Vec<InvestigationStep> = Vec::new();
    let mut in_hunk = false;

    use gix::bstr::ByteSlice as _;
    for raw in stdout.lines() {
        let text = String::from_utf8_lossy(raw);
        let line = text.as_ref();
        if let Some(header) = line.strip_prefix(STEP) {
            if let Some(step) = header_to_step(header) {
                steps.push(step);
            }
            in_hunk = false;
            continue;
        }
        let Some(step) = steps.last_mut() else {
            continue;
        };
        in_hunk |= line.starts_with("@@");
        if !in_hunk
            && let Some(path) = path_of(raw)?
            && (step.path.is_empty() || new_side(line))
        {
            step.path = path;
        }
        step.diff.push_str(line);
        step.diff.push('\n');
    }

    for step in &mut steps {
        let trimmed = step.diff.trim_matches('\n').to_owned();
        step.diff = trimmed;
    }
    Ok(steps)
}

fn header_to_step(header: &str) -> Option<InvestigationStep> {
    let LogHeader {
        oid,
        author,
        email,
        timestamp,
        summary,
    } = LogHeader::parse(header)?;

    Some(InvestigationStep {
        oid,
        summary,
        author,
        email,
        timestamp,
        path: String::new(),
        diff: String::new(),
    })
}
