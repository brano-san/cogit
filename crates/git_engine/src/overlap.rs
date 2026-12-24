use crate::{GitError, RepoHandle, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ops::ControlFlow;

impl RepoHandle {
    /// Against the first parent, as `git log` does for a merge. Names only, not bytes.
    pub fn changed_paths(&self, rev: &str) -> Result<Vec<String>> {
        changed_paths_in(&self.repo, rev, &mut None)
    }
}

/// Free-standing for rayon: `gix::Repository` is deliberately not `Sync`.
fn changed_paths_in(
    repo: &gix::Repository,
    rev: &str,
    cache: &mut Option<gix::diff::blob::Platform>,
) -> Result<Vec<String>> {
    let (parent_tree, tree) = crate::commit::commit_trees(repo, rev)?;
    let mut paths = Vec::new();
    let mut changes = parent_tree
        .changes()
        .map_err(|err| GitError::Internal(format!("cannot start a tree diff: {err}")))?;
    let resources = match cache {
        Some(cache) => cache,
        None => cache.insert(
            repo.diff_resource_cache(gix::diff::blob::pipeline::Mode::ToGit, Default::default())
                .map_err(|err| GitError::Internal(format!("tree diff failed: {err}")))?,
        ),
    };
    changes
        .options(|options| {
            options.track_path();
            // A rename collapses two paths into one entry; an overlap needs both.
            options.track_rewrites(None);
        })
        .for_each_to_obtain_tree_with_cache(&tree, resources, |change| {
            // `-r` in git recurses and reports blobs; a tree entry is not a path.
            if !change.entry_mode().is_tree() {
                let path = change.location().to_string();
                paths.push(if path.contains('\\') {
                    path.replace('\\', "/")
                } else {
                    path
                });
            }
            Ok::<_, gix::Error>(ControlFlow::Continue(()))
        })
        .map_err(|err| GitError::Internal(format!("tree diff failed: {err}")))?;

    paths.sort_unstable();
    paths.dedup();
    Ok(paths)
}

/// The table in doc/modules/M13-commit-overlap.md, so the two cannot drift.
const HEAVY_FRACTION: f32 = 1.0 / 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Overlap {
    None,
    Slight,
    Heavy,
    Same,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OverlapRow {
    pub oid: String,
    pub overlap: Overlap,
    pub is_base: bool,
    pub shared: Vec<String>,
    pub shared_total: u32,
}

const TOOLTIP_PATHS: usize = 10;

/// The table from doc/modules/M13, over the number of paths in both.
#[must_use]
fn classify(shared: usize, base_len: usize, other_len: usize) -> Overlap {
    if base_len == 0 || other_len == 0 || shared == 0 {
        return Overlap::None;
    }
    if shared == base_len && shared == other_len {
        return Overlap::Same;
    }
    #[allow(clippy::cast_precision_loss)]
    if shared as f32 / base_len as f32 > HEAVY_FRACTION {
        Overlap::Heavy
    } else {
        Overlap::Slight
    }
}

impl RepoHandle {
    /// Only the visible window: the whole history is tree comparisons nobody looks at.
    pub fn overlap_window(&self, base: &str, window: &[String]) -> Result<Vec<OverlapRow>> {
        let base_paths = self.changed_paths(base)?;
        // Built once for the whole window: a linear scan per row turned this into
        // millions of string comparisons on a commit that touches many files.
        let base_set = std::sync::LazyLock::new(|| {
            base_paths
                .iter()
                .map(String::as_str)
                .collect::<HashSet<_>>()
        });
        let shared_repo = self.repo.clone().into_sync();

        Ok(window
            .par_iter()
            .with_min_len(
                (window.len() / rayon::current_num_threads().next_power_of_two()).clamp(1, 8),
            )
            .map_init(
                || (shared_repo.to_thread_local(), None),
                |(repo, cache), oid| {
                    let is_base = oid == base;
                    let (overlap, shared_total, shared) = if is_base {
                        (
                            Overlap::Same,
                            base_paths.len(),
                            base_paths.iter().take(TOOLTIP_PATHS).cloned().collect(),
                        )
                    } else {
                        // One unreadable commit must not cost the whole column.
                        let paths = changed_paths_in(repo, oid, cache).unwrap_or_default();
                        let other_len = paths.len();
                        let mut matches = paths
                            .into_iter()
                            .filter(|path| base_set.contains(path.as_str()));
                        let shared: Vec<_> = matches.by_ref().take(TOOLTIP_PATHS).collect();
                        let total = shared.len() + matches.count();
                        (classify(total, base_paths.len(), other_len), total, shared)
                    };
                    OverlapRow {
                        oid: oid.clone(),
                        is_base,
                        overlap,
                        shared_total: u32::try_from(shared_total).unwrap_or(u32::MAX),
                        shared,
                    }
                },
            )
            .collect())
    }
}

#[test]
fn an_overlap_is_a_share_of_the_base() {
    assert_eq!(classify(0, 1, 1), Overlap::None);
    assert_eq!(classify(2, 2, 2), Overlap::Same);
    assert_eq!(classify(1, 3, 1), Overlap::Slight, "a third or less");
    assert_eq!(classify(2, 3, 2), Overlap::Heavy, "more than a third");
    assert_eq!(classify(1, 2, 1), Overlap::Heavy, "a part of the base");
    assert_eq!(classify(1, 1, 2), Overlap::Heavy, "more than the base");
    for (base, other) in [(0, 1), (1, 0), (0, 0)] {
        assert_eq!(classify(0, base, other), Overlap::None);
    }
}
