//! The walk and its lane layout, chunk by chunk (R-51, R-161, R-162).

use crate::GraphChunk;

/// A filtered history is a flat list, not a graph: the parents of a match are usually
/// filtered out, so lanes drawn between survivors would claim a lineage that is not
/// there. Other clients do the same. Narrowing the visible refs is exempt — it drops
/// whole tips, never a commit from inside a surviving lineage (R-51). Show Graph While
/// Filtering draws the lines anyway, down first parents through what the filter left out
/// (F-561, R-575).
pub(crate) fn lay_out(
    handle: &git_engine::RepoHandle,
    mut request: git_engine::GraphRequest<'_>,
    chunk_size: usize,
    rows: git_engine::GraphRows<'_, '_>,
    topology: Option<&mut dyn git_engine::Topology>,
    mut on_chunk: impl FnMut(GraphChunk) -> bool,
) -> Result<Vec<git_engine::SkippedRef>, git_engine::GitError> {
    let query = request.query();
    let flat = query.filters_rows();
    let lines = flat && query.view.filtered_graph;
    let shown = (flat && !lines).then(|| handle.shown_filter(query));
    let passed = git_engine::PassedCommits::default();
    // The walk follows first parents itself (R-301); a merge shows its first line only (#26).
    let first_parent = query.view.first_parent && !flat;

    // Read once per load: a column that moved half way down would be worse than none.
    // A line passed through left-out commits is placed as they come, never held back.
    let long_links = if lines {
        0
    } else {
        query.long_link_rows.unwrap_or(0)
    };
    // The long-link window is also how far a new line's length is known (07 §3).
    let mut cursor = graph_engine::LayoutCursor::with_mainline(mainline_of(
        handle,
        request.heads(handle).head,
        query,
        shown.as_ref(),
    ))
    .with_long_links(long_links);
    let mut cancelled = false;
    let mut view = graph_view(handle, &mut request, flat)?;
    let mut tree = WorkingTree::of(request.heads(handle), query, flat, first_parent);
    // A shallow boundary or an unreadable parent: a line to it ends in an arrow (07 §4).
    let cut = git_engine::CutParents::default();
    let carry = rows.text || flat;
    let rows = git_engine::GraphRows {
        cut: Some(&cut),
        ..rows
    };

    // One order for the graph and the filtered list: by date, never a parent above a
    // child (R-162). A line to a parent the list will not show ends in an arrow (R-161).
    let on_commits = |mut commits: Vec<git_engine::GraphCommit>| {
        if first_parent {
            for commit in &mut commits {
                commit.parents.truncate(1);
            }
        }
        if let Some(view) = view.as_mut() {
            commits.retain_mut(|c| view.admit(&c.id, &mut c.parents));
        }
        let laid: Vec<crate::graph_cache::Node> =
            commits.iter().map(crate::graph_cache::Node::of).collect();
        let texts: Vec<git_engine::CommitText> = if carry {
            commits
                .iter_mut()
                .map(crate::graph_cache::take_text)
                .collect()
        } else {
            Vec::new()
        };
        let mut nodes: Vec<graph_engine::CommitNode<git_engine::ObjectId>> = commits
            .into_iter()
            .enumerate()
            .map(|(index, c)| graph_engine::CommitNode {
                hidden: if let Some(shown) = &shown {
                    c.parents
                        .iter()
                        .filter(|parent| {
                            hidden_parent(**parent, laid.get(index + 1).map(|node| node.id), |id| {
                                shown.shows_id(handle, id)
                            })
                        })
                        .copied()
                        .collect()
                } else if cut.is_empty() {
                    Vec::new()
                } else {
                    c.parents
                        .iter()
                        .filter(|parent| cut.hides(&c.id, parent))
                        .copied()
                        .collect()
                },
                oid: c.id,
                parents: c.parents,
            })
            .collect();
        if let Some(tree) = tree.as_mut() {
            tree.insert(&mut nodes);
        }
        let rows = if lines {
            let mut passes = passed.take().into_iter().peekable();
            let mut rows = Vec::with_capacity(nodes.len());
            for (at, node) in nodes.into_iter().enumerate() {
                while let Some(pass) = passes.next_if(|pass| pass.before <= at) {
                    graph_engine::pass_through(&mut cursor, &pass.oid, pass.first_parent.as_ref());
                }
                // One at a time, between the commits passed through, onto the chunk's rows.
                graph_engine::push_into(std::iter::once(node), &mut cursor, &mut rows);
            }
            for pass in passes {
                graph_engine::pass_through(&mut cursor, &pass.oid, pass.first_parent.as_ref());
            }
            rows
        } else {
            graph_engine::push(nodes, &mut cursor)
        };
        let folds = view
            .as_mut()
            .map(graph_engine::ViewFilter::take_folds)
            .unwrap_or_default();
        let mut rows = rows;
        let working_tree = tree.as_mut().and_then(|tree| tree.take(&mut rows));

        let keep = on_chunk(GraphChunk {
            commits: laid,
            texts,
            rows,
            folds,
            working_tree,
            is_last: false,
        });
        cancelled = !keep;
        keep
    };

    let skipped = handle.walk_graph(
        request.with_filter(shown.as_ref()),
        chunk_size,
        rows,
        lines.then_some(&passed),
        topology,
        on_commits,
    )?;

    if !cancelled {
        // The rows held back to see how far their links reach (R-330).
        let mut rows = graph_engine::finish(&mut cursor);
        let working_tree = tree.as_mut().and_then(|tree| tree.take(&mut rows));
        on_chunk(GraphChunk {
            commits: Vec::new(),
            texts: Vec::new(),
            rows,
            working_tree,
            folds: view
                .as_mut()
                .map(graph_engine::ViewFilter::take_folds)
                .unwrap_or_default(),
            is_last: true,
        });
    }
    Ok(skipped)
}

/// Collapsed merges (#26). First parents only is the walk's own business (R-301), and a
/// filtered list is flat already.
fn graph_view(
    handle: &git_engine::RepoHandle,
    request: &mut git_engine::GraphRequest<'_>,
    flat: bool,
) -> Result<Option<graph_engine::ViewFilter<git_engine::ObjectId>>, git_engine::GitError> {
    let view = &request.query().view;
    if flat || view.first_parent || !view.collapse_merged {
        return Ok(None);
    }
    let roots = request.roots(handle)?;
    Ok(Some(graph_engine::ViewFilter::collapse_merged(
        roots.iter().copied(),
        view.expanded
            .iter()
            .filter_map(|hex| git_engine::ObjectId::from_hex(hex.as_bytes()).ok()),
    )))
}

/// HEAD, then `master`, then `main` — of those the graph draws: the line drawn as the main
/// one from there down. It picks no column; the top commit has column 0 (R-783).
fn mainline_of(
    handle: &git_engine::RepoHandle,
    head: Option<git_engine::ObjectId>,
    query: &git_engine::CommitQuery,
    filter: Option<&git_engine::ShownBy<'_>>,
) -> Option<git_engine::ObjectId> {
    let ticked = |name: &str| {
        query
            .visible_refs
            .as_ref()
            .is_none_or(|refs| refs.iter().any(|rev| rev == name))
    };
    // `head()`, not the branch marked as HEAD: a detached HEAD is a line worth keeping
    // straight too, and it belongs to no branch.
    let head = head.filter(|_| ticked("HEAD")).map(|id| id.to_string());
    let tip = head.or_else(|| {
        graph_engine::MAINLINE_NAMES.into_iter().find_map(|name| {
            let full = format!("refs/heads/{name}");
            if !ticked(&full) {
                return None;
            }
            handle.direct_ref_oid(&full)
        })
    })?;
    // Lines through left-out commits keep the main line on HEAD's first parents all the way.
    let shown = filter.is_none_or(|filter| filter.shows(handle, &tip));
    shown
        .then(|| git_engine::ObjectId::from_hex(tip.as_bytes()).ok())
        .flatten()
}

/// A merge in progress is drawn as if it were done (07 §4): above both parents a node
/// for the working tree, with HEAD and MERGE_HEAD for parents, goes through the layout like
/// a commit. Its row is taken out of the list, which keeps one row per commit, and drawn as
/// the Working Tree row.
struct WorkingTree {
    parents: git_engine::Parents,
    /// The node's own id: the null id, which no commit has.
    oid: git_engine::ObjectId,
    /// What a cut link to the node is named on the wire, renamed to HEAD's.
    oid_hex: String,
    head_hex: String,
    /// Nodes pushed so far, then the row the node got.
    pushed: u32,
    row: Option<u32>,
}

impl WorkingTree {
    fn of(
        heads: &git_engine::GraphHeads,
        query: &git_engine::CommitQuery,
        flat: bool,
        first_parent: bool,
    ) -> Option<Self> {
        let ticked = query
            .visible_refs
            .as_ref()
            .is_none_or(|refs| refs.iter().any(|rev| rev == "HEAD"));
        if flat || !ticked {
            return None;
        }
        let merge = heads.merge?;
        let head = heads.head?;
        let head_hex = head.to_string();
        let oid = git_engine::ObjectId::null(head.kind());
        let mut parents = git_engine::Parents::from_buf([head, merge]);
        if first_parent {
            parents.truncate(1);
        }
        Some(Self {
            parents,
            oid,
            oid_hex: oid.to_string(),
            head_hex,
            pushed: 0,
            row: None,
        })
    }

    fn insert(&mut self, nodes: &mut Vec<graph_engine::CommitNode<git_engine::ObjectId>>) {
        let at = if self.row.is_none() {
            nodes
                .iter()
                .position(|node| self.parents.contains(&node.oid))
        } else {
            None
        };
        if let Some(at) = at {
            nodes.insert(
                at,
                graph_engine::CommitNode {
                    oid: self.oid,
                    parents: self.parents.clone(),
                    hidden: Vec::new(),
                },
            );
            self.row = Some(self.pushed + u32::try_from(at).unwrap_or(u32::MAX));
        }
        self.pushed = self
            .pushed
            .saturating_add(u32::try_from(nodes.len()).unwrap_or(u32::MAX));
    }

    /// Its row out of `rows`, and the rows after it one up.
    fn take(&self, rows: &mut Vec<graph_engine::GraphRow>) -> Option<graph_engine::GraphRow> {
        let at = self.row?;
        let mut taken = None;
        rows.retain_mut(|row| {
            if row.row == at {
                row.kind = graph_engine::NodeKind::WorkingTree;
                taken = Some(row.clone());
                return false;
            }
            if row.row > at {
                row.row -= 1;
            }
            for link in &mut row.links {
                if link.oid == self.oid_hex {
                    link.oid.clone_from(&self.head_hex);
                }
            }
            true
        });
        taken
    }
}

fn hidden_parent(
    parent: git_engine::ObjectId,
    next: Option<git_engine::ObjectId>,
    shows: impl FnOnce(git_engine::ObjectId) -> bool,
) -> bool {
    next != Some(parent) && !shows(parent)
}

#[test]
fn direct_lookup_ignores_symbolic_branches() {
    let f = test_fixtures::linear(2).unwrap();
    let repo = git_engine::RepoHandle::open(f.path()).unwrap();
    f.git(&["branch", "fallback", "HEAD~1"]).unwrap();
    f.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/fallback"])
        .unwrap();
    assert_eq!(repo.direct_ref_oid("refs/heads/alias"), None);
    let fallback = f.oid("HEAD~1").unwrap();
    assert_eq!(
        repo.direct_ref_oid("refs/heads/fallback"),
        Some(fallback.clone())
    );
    f.git(&["pack-refs", "--all"]).unwrap();
    assert_eq!(repo.direct_ref_oid("refs/heads/fallback"), Some(fallback));
}

#[test]
fn the_main_line_is_heads_then_masters_then_mains() {
    let f = test_fixtures::linear(4).unwrap();
    let [first, second, third] = ["HEAD~3", "HEAD~2", "HEAD~1"].map(|rev| f.oid(rev).unwrap());
    let tip = |at: Option<&str>| {
        let repo = git_engine::RepoHandle::open(f.path()).unwrap();
        let head = at.map(|oid| git_engine::ObjectId::from_hex(oid.as_bytes()).unwrap());
        mainline_of(&repo, head, &Default::default(), None).map(|oid| oid.to_string())
    };
    // HEAD is a commit here, so a detached one counts the same as a branch.
    assert_eq!(tip(Some(&first)), Some(first.clone()));
    f.git(&["checkout", "-q", "--detach"]).unwrap();
    f.git(&["branch", "-D", "main"]).unwrap();
    f.git(&["branch", "topic", &first]).unwrap();
    assert_eq!(tip(None), None);
    f.git(&["branch", "main", &second]).unwrap();
    assert_eq!(tip(None), Some(second));
    f.git(&["branch", "master", &third]).unwrap();
    assert_eq!(tip(None), Some(third));
    assert_eq!(tip(Some(&first)), Some(first));
}

#[test]
fn mainline_respects_loose_branch_case_before_and_after_packing() {
    let f = test_fixtures::linear(2).unwrap();
    let main = f.oid("main").unwrap();
    f.git(&["branch", "Master", "HEAD~1"]).unwrap();
    f.git(&["symbolic-ref", "HEAD", "refs/heads/unborn"])
        .unwrap();
    for pack in [false, true] {
        if pack {
            f.git(&["pack-refs", "--all"]).unwrap();
        }
        let repo = git_engine::RepoHandle::open(f.path()).unwrap();
        assert!(matches!(
            repo.head().unwrap(),
            git_engine::Head::Unborn { .. }
        ));
        assert_eq!(
            mainline_of(&repo, None, &Default::default(), None)
                .unwrap()
                .to_string(),
            main
        );
    }
}

#[test]
fn builder_counts_real_multichunk_layout_operations() {
    use git_engine::probes::{Operation::*, trace};
    let f = test_fixtures::linear(9).unwrap();
    f.git(&["tag", "visible"]).unwrap();
    f.git(&["tag", "blob", "HEAD:file0.txt"]).unwrap();
    let state = crate::AppState::new();
    let repo = state.open_repository(f.path()).unwrap().repo;
    let mut baseline = None;
    let mut counts = Vec::new();
    for (flat, collapsed) in [(false, false), (true, false), (false, true)] {
        let tip = if collapsed {
            "refs/heads/main"
        } else {
            "refs/tags/visible"
        };
        let mut query = git_engine::CommitQuery {
            visible_refs: Some(vec![tip.into(), "refs/tags/blob".into()]),
            text: flat.then(|| "commit".into()),
            text_in: git_engine::TextFields {
                message: true,
                notes: true,
                refs: true,
                ..Default::default()
            },
            ..Default::default()
        };
        query.view.collapse_merged = collapsed;
        let generation = state.begin_graph();
        let (skipped, events) = trace(|| {
            state
                .build_graph(repo, &query, generation, 3, |_| true)
                .unwrap()
        });
        counts.push(
            [Branches, Direct, Matcher, Predicate, Tips]
                .map(|op| events.iter().filter(|&&e| e == op).count()),
        );
        let window = state.graph_window(repo, generation, 0, 20).unwrap();
        assert_eq!(window.commits.len(), 9);
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].name, "refs/tags/blob");
        let ids = window
            .commits
            .into_iter()
            .map(|row| row.oid)
            .collect::<Vec<_>>();
        let arrows = window
            .rows
            .iter()
            .map(|row| row.segments.iter().map(|s| s.arrow).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let result = (ids, arrows, skipped);
        assert_eq!(baseline.get_or_insert_with(|| result.clone()), &result);
    }
    if !state.is_remote(repo) {
        assert_eq!(counts, [[0, 0, 0, 0, 1], [0, 0, 1, 2, 1], [0, 1, 0, 0, 1]]);
    }
}
