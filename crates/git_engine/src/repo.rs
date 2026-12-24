use crate::{GitError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Assuming "HEAD is a branch" crashes on an unborn or detached checkout (INV-07).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Head {
    Branch { name: String, oid: String },
    Detached { oid: String },
    Unborn { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum BranchKind {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    pub name: String,
    pub full_name: String,
    pub kind: BranchKind,
    pub oid: String,
    pub is_head: bool,
    /// Short name of the tracking branch, e.g. `origin/main`.
    pub upstream: Option<String>,
    /// `branch.<name>.pushRemote`, else `remote.pushDefault`, else the upstream's remote.
    pub push_remote: Option<String>,
    /// Where a push lands when that is not the upstream (a triangular workflow).
    pub push_target: Option<String>,
    /// Against the upstream, as every view names them.
    pub ahead: u32,
    pub behind: u32,
    /// `ahead` and `behind` against `push_target`, only while there is one: what a push
    /// would send, and whether it could.
    #[specta(optional)]
    pub push_ahead: Option<u32>,
    #[specta(optional)]
    pub push_behind: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub name: String,
    pub full_name: String,
    /// Peeled through every tag object, so the label sits on the commit (R-157).
    pub oid: String,
    pub is_annotated: bool,
    /// False for a tag on a tree or a blob: it cannot start a walk, so its box is off.
    pub points_to_commit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// Ignores inherited `GIT_*` variables: `gix` honours `GIT_INDEX_FILE` and friends,
/// which is right for a hook and wrong for a client (doc/12-risks.md, R-22).
/// Enough for the topological window of the graph walk several times over.
const OBJECT_CACHE_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn rooted_at(found: &Path, root: &Path) -> Result<()> {
    let same = found == root
        || matches!(
            (std::fs::canonicalize(found), std::fs::canonicalize(root)),
            (Ok(found), Ok(root)) if found == root
        );
    if same {
        Ok(())
    } else {
        Err(GitError::RepoNotFound(format!(
            "{} is no longer a repository",
            root.display()
        )))
    }
}

pub(crate) fn readable_refs(repo: &gix::Repository, path: &Path) -> Result<()> {
    let config = repo.config_snapshot();
    match config.string("extensions.refStorage") {
        Some(format) if !format.eq_ignore_ascii_case(b"files") => {
            Err(GitError::Unavailable(format!(
                "{} keeps its references in the {format} format, which Cogit cannot read yet. \
                 To open it here, convert it in a terminal: git refs migrate --ref-format=files",
                path.display()
            )))
        }
        _ => Ok(()),
    }
}

pub(crate) fn not_opened(path: &Path, err: &dyn std::fmt::Display) -> GitError {
    if object_format(path).as_deref() == Some("sha256") {
        return GitError::Unavailable(format!(
            "{} names its objects with SHA-256, which Cogit cannot read yet",
            path.display()
        ));
    }
    GitError::RepoNotFound(format!("{}: {err}", path.display()))
}

fn object_format(path: &Path) -> Option<String> {
    let (found, _) = gix::discover::upwards(path).ok()?;
    let (git_dir, _) = found.into_repository_and_work_tree_directories();
    let mut process = crate::runner::git_command();
    process
        .current_dir(path)
        .env("GIT_DIR", &git_dir)
        .args(["rev-parse", "--show-object-format"]);
    let output = crate::children::output(&mut process)
        .inspect_err(
            |err| tracing::error!(error = ?err, context = "asking a repository's object format"),
        )
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// gix asks `git config --show-origin --show-scope` where the installation config is, once
/// per process, and every open waits for that answer: five repositories restored at startup
/// all took its 60-190 ms (R-731). Asked here on a thread of its own, while the window loads.
pub fn warm_up() {
    let spawned = std::thread::Builder::new()
        .name("git-probe".to_owned())
        .spawn(|| {
            let started = std::time::Instant::now();
            let found = gix::path::env::installation_config().is_some();
            tracing::info!(
                found,
                elapsed_ms = started.elapsed().as_millis(),
                "git installation config probed"
            );
        });
    if let Err(err) = spawned {
        tracing::error!(error = ?err, context = "git probe warm-up");
    }
}

pub(crate) fn env_free() -> gix::open::Options {
    let mut options = gix::open::Options::default();
    options.permissions.env.git_prefix = gix::sec::Permission::Deny;
    options.config_overrides(["core.useReplaceRefs=false", "gitoxide.core.useNsec=true"])
}

const WALKED_APART: usize = 512;

pub(crate) type DivergenceGraph<'repo, 'cache> = gix::revwalk::Graph<
    'repo,
    'cache,
    gix::revwalk::graph::Commit<gix::revision::plumbing::merge_base::Flags>,
>;

#[derive(Clone)]
pub struct RepoHandle {
    pub(crate) repo: gix::Repository,
    pub(crate) mailmap_cache: std::sync::Arc<crate::mailmap::Cache>,
    root: PathBuf,
    commit_encoding: std::cell::OnceCell<Option<String>>,
    journal: Option<crate::CommandSink>,
    pub(crate) stop: Option<crate::NetworkStop>,
    pub(crate) signed: Vec<(String, crate::Credential)>,
}

impl std::fmt::Debug for RepoHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoHandle")
            .field("root", &self.root)
            .finish()
    }
}

pub(crate) fn rev_id<'r>(repo: &'r gix::Repository, rev: &str) -> gix::Result<gix::Id<'r>> {
    if rev.len() == repo.object_hash().len_in_hex()
        && let Ok(id) = gix::ObjectId::from_hex(rev.as_bytes())
        && repo.has_object(id)
    {
        return Ok(gix::prelude::ObjectIdExt::attach(id, repo));
    }
    repo.rev_parse_single(rev)
}

impl RepoHandle {
    pub fn open(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Err(GitError::RepoMissing(path.display().to_string()));
        }
        let repo = gix::discover_opts(path, gix::discover::upwards::Options::default(), env_free())
            .map_err(|err| not_opened(path, &err))?;
        readable_refs(&repo, path)?;
        Ok(Self::from_repo(repo))
    }

    /// The repository whose root is `root`, never one above it: once `root/.git` is gone,
    /// the search upwards finds whatever repository holds the folder.
    pub fn open_root(root: &Path) -> Result<Self> {
        let handle = Self::open(root)?;
        rooted_at(handle.root(), root)?;
        Ok(handle)
    }

    pub(crate) fn from_repo(repo: gix::Repository) -> Self {
        Self::with_mailmap(repo, std::sync::Arc::default())
    }

    pub(crate) fn with_mailmap(
        mut repo: gix::Repository,
        mailmap_cache: std::sync::Arc<crate::mailmap::Cache>,
    ) -> Self {
        // The graph walk reads a commit for its parents and again, up to 2 048 commits
        // later, for its message; without a cache that second read unpacks it again.
        repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
        let root = repo
            .workdir()
            .unwrap_or_else(|| repo.git_dir())
            .to_path_buf();
        Self {
            repo,
            mailmap_cache,
            root,
            commit_encoding: std::cell::OnceCell::new(),
            journal: None,
            stop: None,
            signed: Vec::new(),
        }
    }

    #[must_use]
    pub fn commit_encoding(&self) -> Option<&str> {
        self.commit_encoding
            .get_or_init(|| {
                self.repo
                    .config_snapshot()
                    .string("i18n.commitEncoding")
                    .map(|label| String::from_utf8_lossy(&label).into_owned())
            })
            .as_deref()
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn with_journal(mut self, sink: crate::CommandSink) -> Self {
        self.journal = Some(sink);
        self
    }

    /// A fetch, pull or push through this handle ends as soon as `stop` is asked to.
    #[must_use]
    pub fn with_stop(mut self, stop: crate::NetworkStop) -> Self {
        self.stop = Some(stop);
        self
    }

    #[must_use]
    pub fn signed_for_submodules(
        mut self,
        urls: &[&str],
        credential: impl Fn(&str) -> Option<crate::Credential>,
    ) -> Self {
        let modules = self
            .module_urls()
            .inspect_err(|err| tracing::warn!(error = ?err, context = "submodule credentials"))
            .unwrap_or_default();
        let known = modules.iter().map(|(_, url)| url.as_str());
        self.signed = urls
            .iter()
            .copied()
            .chain(known)
            .filter_map(|url| Some((url.to_owned(), credential(url)?)))
            .collect();
        self
    }

    pub(crate) fn journal(&self) -> Option<&crate::CommandSink> {
        self.journal.as_ref()
    }

    #[must_use]
    pub fn git_dir(&self) -> &Path {
        self.repo.git_dir()
    }

    /// Where refs, config and hooks live. The same as `git_dir`, except in a linked
    /// worktree, whose own git directory holds only HEAD, the index and the like.
    #[must_use]
    pub fn common_dir(&self) -> &Path {
        self.repo.common_dir()
    }

    #[must_use]
    pub fn is_bare(&self) -> bool {
        self.repo.is_bare()
    }

    pub fn head(&self) -> Result<Head> {
        let head = self
            .repo
            .head()
            .map_err(|err| GitError::Internal(format!("cannot read HEAD: {err}")))?;

        if head.is_unborn() {
            let name = head
                .referent_name()
                .map_or_else(|| "main".to_owned(), |name| name.shorten().to_string());
            return Ok(Head::Unborn { name });
        }

        let oid = head
            .id()
            .ok_or_else(|| GitError::InvalidState("HEAD resolves to no object".to_owned()))?
            .detach()
            .to_string();

        if head.is_detached() {
            return Ok(Head::Detached { oid });
        }

        let name = head
            .referent_name()
            .ok_or_else(|| GitError::InvalidState("attached HEAD without a name".to_owned()))?
            .shorten()
            .to_string();
        Ok(Head::Branch { name, oid })
    }

    #[must_use]
    pub fn head_upstream(&self) -> Option<String> {
        let head = self
            .repo
            .head_ref()
            .inspect_err(|err| tracing::warn!(error = ?err, context = "fetch target"))
            .ok()??;
        if head.try_id().is_none() || !head.name().as_bstr().starts_with(b"refs/heads/") {
            return None;
        }
        let tracking = self
            .upstream_ref(head.name())?
            .inspect_err(|err| tracing::warn!(error = ?err, context = "fetch tracking branch"))
            .ok()?;
        Some(tracking.shorten().to_string())
    }

    /// The ref the upstream of a branch is read from: the remote-tracking one, or a local
    /// branch itself.
    pub(crate) fn upstream_ref(
        &self,
        branch: &gix::refs::FullNameRef,
    ) -> Option<gix::Result<gix::refs::FullName>> {
        use gix::remote::Direction::Fetch;
        if self.tracks_local(branch) {
            return self.repo.branch_remote_ref_name(branch, Fetch);
        }
        self.repo.branch_remote_tracking_ref_name(branch, Fetch)
    }

    /// `branch.<name>.remote = .`, as `git switch -c topic --track main` writes it.
    pub(crate) fn tracks_local(&self, branch: &gix::refs::FullNameRef) -> bool {
        self.repo
            .branch_remote_name(branch.shorten(), gix::remote::Direction::Fetch)
            .is_some_and(|remote| remote.as_bstr() == ".")
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        self.branch_list(true)
    }

    /// `branches` without ahead and behind, left at 0: the upstream is a config read, the
    /// divergence a walk per tracking branch. For callers that need
    /// only names, tips and upstreams — a search as the user types, a branch to delete.
    pub fn branches_without_divergence(&self) -> Result<Vec<Branch>> {
        self.branch_list(false)
    }

    #[must_use]
    pub fn direct_ref_oid(&self, name: &str) -> Option<String> {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Direct);
        let reference = self
            .repo
            .try_find_reference(name)
            .inspect_err(|err| tracing::warn!(error = ?err, name, context = "mainline lookup"))
            .ok()??;
        if reference.name().as_bstr() != name.as_bytes() {
            return None;
        }
        let path = self.common_dir().join(name);
        let file = path.file_name()?;
        if path.is_file()
            && path.with_file_name(file.to_ascii_uppercase()).is_file()
            && !std::fs::read_dir(path.parent()?)
                .ok()?
                .flatten()
                .any(|entry| entry.file_name() == file)
        {
            return None;
        }
        reference.try_id().map(|id| id.detach().to_string())
    }

    fn branch_tips(&self) -> Result<(Vec<Branch>, usize)> {
        let platform = self
            .repo
            .references()
            .map_err(|err| GitError::Internal(format!("cannot read references: {err}")))?;

        let head_name = self.repo.head_name().ok().flatten();
        let mut branches = Vec::new();

        let local = platform
            .local_branches()
            .map_err(|err| GitError::Internal(format!("cannot list local branches: {err}")))?;
        collect(
            self.loose_or("refs/heads", local),
            BranchKind::Local,
            head_name.as_ref(),
            &mut branches,
        );

        let local_count = branches.len();
        let remote = platform
            .remote_branches()
            .map_err(|err| GitError::Internal(format!("cannot list remote branches: {err}")))?;
        collect(
            remote,
            BranchKind::Remote,
            head_name.as_ref(),
            &mut branches,
        );

        Ok((branches, local_count))
    }

    pub(crate) fn named_branches(&self) -> Result<Vec<Branch>> {
        let (mut branches, _) = self.branch_tips()?;
        branches.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(branches)
    }

    fn branch_list(&self, divergence: bool) -> Result<Vec<Branch>> {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Branches);
        let (mut branches, local_count) = self.branch_tips()?;
        let reader = divergence.then(|| crate::graph_walk::CommitReader::new(&self.repo));
        let mut graph = reader
            .as_ref()
            .map(crate::graph_walk::CommitReader::divergence_graph);
        let simple = std::cell::LazyCell::new(|| {
            local_count > 1
                && self
                    .repo
                    .config_snapshot()
                    .string("push.default")
                    .is_none_or(|value| value.as_slice() == b"simple")
        });
        let mut uses_upstream = std::collections::HashMap::new();
        let (local, remote) = branches.split_at_mut(local_count);
        let tips = std::cell::LazyCell::new(|| {
            remote
                .iter()
                .filter(|branch| !branch.full_name.contains(char::REPLACEMENT_CHARACTER))
                .map(|branch| (branch.full_name.as_bytes(), branch.oid.as_bytes()))
                .collect::<std::collections::HashMap<_, _>>()
        });
        let known = |name: &gix::refs::FullName| {
            if local_count < 2 {
                return None;
            }
            let hex = tips.get::<[u8]>(name.as_bstr().as_ref())?;
            gix::ObjectId::from_hex(hex).ok()
        };
        for branch in local {
            self.fill_upstream(
                branch,
                reader.as_ref().zip(graph.as_mut()),
                &|| *simple,
                &mut uses_upstream,
                &known,
            );
        }

        branches.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(branches)
    }

    fn triangular_push_tracking(
        &self,
        full: &gix::refs::FullNameRef,
    ) -> Option<gix::refs::FullName> {
        let short = full.shorten();
        let push = self
            .repo
            .branch_remote_name(short, gix::remote::Direction::Push)?;
        let fetch = self
            .repo
            .branch_remote_name(short, gix::remote::Direction::Fetch)?;
        if push.as_bstr() == fetch.as_bstr() {
            return None;
        }
        let simple = self
            .repo
            .config_snapshot()
            .string("push.default")
            .is_none_or(|value| value.as_slice() == b"simple");
        if !simple {
            return None;
        }
        let remote = self
            .repo
            .branch_remote(short, gix::remote::Direction::Push)?
            .ok()?;
        if !remote.refspecs(gix::remote::Direction::Push).is_empty() {
            return None;
        }
        let group = gix::refspec::MatchGroup::from_fetch_specs(
            remote
                .refspecs(gix::remote::Direction::Fetch)
                .iter()
                .map(gix::refspec::RefSpec::to_ref),
        );
        let outcome = group.match_lhs(std::iter::once(gix::refspec::match_group::Item {
            full_ref_name: full.as_bstr(),
            target: None,
            object: None,
        }));
        let rhs = outcome.mappings.into_iter().next()?.rhs?;
        gix::refs::FullName::try_from(rhs.into_owned()).ok()
    }

    fn fill_upstream(
        &self,
        branch: &mut Branch,
        walk: Option<(
            &crate::graph_walk::CommitReader<'_>,
            &mut DivergenceGraph<'_, '_>,
        )>,
        simple: &dyn Fn() -> bool,
        uses_upstream: &mut std::collections::HashMap<Vec<u8>, bool>,
        known: &dyn Fn(&gix::refs::FullName) -> Option<gix::ObjectId>,
    ) {
        let Ok(full) = <&gix::refs::FullNameRef>::try_from(branch.full_name.as_str()) else {
            return;
        };
        use gix::remote::Direction::{Fetch, Push};
        let push = self.repo.branch_remote_name(full.shorten(), Push);
        branch.push_remote = push.as_ref().map(|name| name.as_bstr().to_string());
        let Some(Ok(tracking)) = self.upstream_ref(full) else {
            return;
        };
        let shared = simple()
            && push.is_some_and(|push| {
                let name = push.as_bstr();
                if !self
                    .repo
                    .branch_remote_name(full.shorten(), Fetch)
                    .is_some_and(|fetch| fetch.as_bstr() == name)
                {
                    return false;
                }
                if let Some(&shared) = uses_upstream.get::<[u8]>(name.as_ref()) {
                    return shared;
                }
                let shared = self
                    .repo
                    .branch_remote(full.shorten(), Push)
                    .is_some_and(|remote| {
                        remote.is_ok_and(|remote| remote.refspecs(Push).is_empty())
                    });
                uses_upstream.insert(name.to_vec(), shared);
                shared
            });
        let pushed = if shared {
            None
        } else {
            match self.repo.branch_remote_tracking_ref_name(full, Push) {
                Some(found) => found.ok(),
                None => self.triangular_push_tracking(full),
            }
            .filter(|pushed| pushed.as_ref() != tracking.as_ref())
        };
        branch.push_target = pushed.as_ref().map(|name| name.shorten().to_string());
        branch.upstream = Some(tracking.shorten().to_string());
        let Some((reader, graph)) = walk else {
            return;
        };
        let tip_of = |name: &gix::refs::FullName| {
            if let Some(id) = known(name)
                && reader.level(&id).is_some()
            {
                return Some(id);
            }
            let mut reference = self.repo.find_reference(name.as_ref()).ok()?;
            match reference.try_id() {
                Some(id) if reader.level(&id.detach()).is_some() => Some(id.detach()),
                _ => reference.peel_to_id().ok().map(gix::Id::detach),
            }
        };
        let pushed_id = pushed.as_ref().and_then(tip_of);
        let Some(upstream_id) = tip_of(&tracking) else {
            return;
        };
        let Ok(local_id) = gix::ObjectId::from_hex(branch.oid.as_bytes()) else {
            return;
        };

        if let Some((ahead, behind)) = self.divergence_by(reader, graph, local_id, upstream_id) {
            branch.ahead = ahead;
            branch.behind = behind;
        }
        if let Some((ahead, behind)) =
            pushed_id.and_then(|id| self.divergence_by(reader, graph, local_id, id))
        {
            branch.push_ahead = Some(ahead);
            branch.push_behind = Some(behind);
        }
    }

    /// Commits each side has that the other lacks, as `rev-list --left-right --count`: not
    /// from one merge base, which unrelated histories lack and a criss-cross has two of.
    /// Through `gix`: a `rev-list` per branch would mean one process per row in a
    /// 500-branch repository.
    pub(crate) fn count_divergence(
        &self,
        local: gix::ObjectId,
        upstream: gix::ObjectId,
    ) -> Option<(u32, u32)> {
        if local == upstream {
            return Some((0, 0));
        }
        let reader = crate::graph_walk::CommitReader::new(&self.repo);
        self.divergence_by(&reader, &mut reader.divergence_graph(), local, upstream)
    }

    fn divergence_by(
        &self,
        reader: &crate::graph_walk::CommitReader<'_>,
        graph: &mut DivergenceGraph<'_, '_>,
        local: gix::ObjectId,
        upstream: gix::ObjectId,
    ) -> Option<(u32, u32)> {
        if local == upstream {
            return Some((0, 0));
        }
        if reader.level(&local).is_none() || reader.level(&upstream).is_none() {
            let count = |tip, hidden| {
                crate::published::reachable_within(reader, tip, hidden, WALKED_APART)
                    .and_then(|found| u32::try_from(found.len()).ok())
            };
            if let (Some(ahead), Some(behind)) = (count(local, upstream), count(upstream, local)) {
                return Some((ahead, behind));
            }
        }
        let counts = self
            .repo
            .ahead_behind_counts_with_graph(local, upstream, graph)
            .inspect_err(|err| tracing::warn!(error = %err, "ahead and behind not counted"))
            .ok()?;
        Some((
            u32::try_from(counts.ahead).ok()?,
            u32::try_from(counts.behind).ok()?,
        ))
    }

    pub fn tags(&self) -> Result<Vec<Tag>> {
        #[cfg(feature = "test-probes")]
        crate::probes::hit(crate::probes::Operation::Tags);
        self.tags_matching(|_| true)
    }

    pub(crate) fn tags_matching(&self, matches: impl Fn(&str) -> bool) -> Result<Vec<Tag>> {
        let platform = self
            .repo
            .references()
            .map_err(|err| GitError::Internal(format!("cannot read references: {err}")))?;
        let refs = platform
            .tags()
            .map_err(|err| GitError::Internal(format!("cannot list tags: {err}")))?;

        let snapshot = self.repo.config_snapshot();
        let patterns = |key: &str| {
            snapshot
                .string(key)
                .and_then(|value| {
                    crate::repo_settings::tag_patterns(&value.to_string())
                        .inspect_err(|err| tracing::warn!(%err, key, "invalid tag patterns"))
                        .ok()
                })
                .unwrap_or_default()
        };
        let single = patterns("cogit.tagSinglePatterns");
        let groups = patterns("cogit.tagGroupPatterns");
        let mut tags = Vec::new();
        for reference in self.loose_or("refs/tags", refs).flatten() {
            let name = crate::search::lossy(reference.name().shorten());
            if !matches(&name) {
                continue;
            }
            let name = name.into_owned();
            let full_name = reference.name().as_bstr().to_string();
            let direct = reference.try_id().map(|id| id.detach());
            let direct_kind = direct.and_then(|id| {
                self.repo
                    .find_header(id)
                    .ok()
                    .map(|header| (id, header.kind()))
            });
            let (peeled, kind) = match direct_kind {
                Some((id, kind)) if kind != gix::object::Kind::Tag => (id, Some(kind)),
                _ => {
                    let Ok(peeled) = reference.into_fully_peeled_id() else {
                        tracing::warn!(tag = %name, "skipping a tag that does not peel to an object");
                        continue;
                    };
                    let peeled = peeled.detach();
                    let kind = self
                        .repo
                        .find_header(peeled)
                        .ok()
                        .map(|header| header.kind());
                    (peeled, kind)
                }
            };
            let group = if single.iter().any(|pattern| pattern.is_match(&name)) {
                Some(String::new())
            } else {
                groups.iter().find_map(|pattern| {
                    let matched = pattern.captures(&name)?;
                    Some(
                        matched
                            .get(1)
                            .or_else(|| matched.get(0))?
                            .as_str()
                            .to_owned(),
                    )
                })
            };
            tags.push(Tag {
                group,
                name,
                full_name,
                oid: peeled.to_string(),
                is_annotated: direct != Some(peeled),
                points_to_commit: kind == Some(gix::object::Kind::Commit),
            });
        }
        tags.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(tags)
    }

    /// What `refs/tags/<name>` holds itself: an annotated tag's tag object rather than the
    /// commit it names, so putting it back brings the annotation back too.
    #[must_use]
    pub fn tag_target(&self, name: &str) -> Option<String> {
        let full = format!("refs/tags/{name}");
        let reference = self.repo.find_reference(full.as_str()).ok()?;
        reference.try_id().map(|id| id.detach().to_string())
    }
}

fn collect<'a>(
    references: impl Iterator<Item = gix::Result<gix::Reference<'a>>>,
    kind: BranchKind,
    head_name: Option<&gix::refs::FullName>,
    out: &mut Vec<Branch>,
) {
    for reference in references {
        let Ok(reference) = reference else {
            tracing::warn!(?kind, "skipping an unreadable reference");
            continue;
        };
        let Some(id) = reference.try_id() else {
            continue;
        };
        let full_name = reference.name();
        out.push(Branch {
            name: full_name.shorten().to_string(),
            full_name: full_name.as_bstr().to_string(),
            kind,
            oid: id.detach().to_string(),
            is_head: head_name.is_some_and(|head| head.as_ref() == full_name),
            upstream: None,
            push_remote: None,
            push_target: None,
            push_ahead: None,
            push_behind: None,
            ahead: 0,
            behind: 0,
        });
    }
}
