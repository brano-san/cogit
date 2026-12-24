use crate::backend::{Request, answer};
use crate::{AppState, RepoId};
use git_engine::{GitError, NetworkStop};
use serde::{Deserialize, Serialize};

use crate::DiffBatch;
use crate::FileContent;
use crate::RepoRefs;
use crate::SolverData;
use crate::UndoRewrite;
use crate::graph_cache::GraphWindow;
use crate::graph_overlay::{GraphOverlay, GraphPaintRequest};
use git_engine::BisectMark;
use git_engine::BlameReport;
use git_engine::FileRevision;
use git_engine::IndexEditorSides;
use git_engine::IndexFlag;
use git_engine::LfsOp;
use git_engine::NetworkDefaults;
use git_engine::PushOptions;
use git_engine::PushPreview;
use git_engine::RemoteInfo;
use git_engine::RepoSetting;
use git_engine::RepoSettingChange;
use git_engine::ResetMode;
use git_engine::SubmoduleOp;
use git_engine::SubtreeOp;
use std::borrow::Borrow;
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "route_samples.rs"]
mod samples;

macro_rules! call_fields {
    ($name:ident { $($(#[$attr:meta])* $field:ident: $ty:ty,)* }) => {
        #[allow(non_camel_case_types)]
        #[derive(Debug, Serialize, Deserialize)]
        pub(crate) struct $name {
            repo: RepoId,
            $($(#[$attr])* $field: $ty,)*
        }

        #[cfg(test)]
        impl $name {
            fn sample() -> Self {
                Self { repo: RepoId(37), $($field: samples::Sample::sample(),)* }
            }
        }
    };
}

macro_rules! routed {
    ($(fn $name:ident($($args:tt)*) -> $answer:ty = $local:ident $(, $mode:ident)?;)*) => {
        #[allow(non_camel_case_types)]
        #[derive(Debug, Serialize, Deserialize)]
        pub(crate) enum RepoCall {
            $($name($name),)*
        }

        #[test]
        fn every_routed_command_round_trips() {
            $({
                let request = Request::Repo(RepoCall::$name($name::sample()));
                let bytes = serde_json::to_vec(&request).unwrap();
                let decoded: Request = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(serde_json::to_vec(&decoded).unwrap(), bytes, "{}", stringify!($name));
            })*
        }

        impl RepoCall {
            pub(crate) fn run(self, state: &AppState, call: &agent::Call) -> Result<agent::Json, agent::Json> {
                match self {
                    $(Self::$name(each) => $name::run(each, state, call),)*
                }
            }

            pub(crate) fn repo(&self) -> RepoId {
                match self {
                    $(Self::$name(each) => each.repo,)*
                }
            }

            pub(crate) fn name(&self) -> &'static str {
                match self {
                    $(Self::$name(_) => stringify!($name),)*
                }
            }
        }

        $(route!(@munch [call agent] [$($mode)?] $name $local [$answer] [] [] [] [] [] [None] [None]; $($args)*);)*
    };
}

macro_rules! route {
    (@fallback fetch_target $agent:ident $state:ident $repo:ident;) => {
        if !$agent.fetch_target {
            let names = $state.remotes($repo)?;
            let upstream = $state.repo_refs($repo)
                .inspect_err(|err| tracing::warn!(error = ?err, context = "legacy fetch target"))
                .ok().and_then(|refs| {
                    let git_engine::Head::Branch { name, .. } = refs.head else { return None };
                    refs.branches.into_iter().find(|branch| branch.kind == git_engine::BranchKind::Local && branch.name == name)
                        .and_then(|branch| branch.upstream)
                });
            return Ok((names, upstream));
        }
    };
    (@fallback diff_preview $agent:ident $state:ident $repo:ident; $($args:tt)*) => {
        if !$agent.diff_preview {
            return $state.diff_file($repo, $($args)*).map(|diff| (diff, None));
        }
    };
    (@fallback $name:ident $agent:ident $state:ident $repo:ident; $($args:tt)*) => {};
    (@munch [$call:ident $agent:ident] [attributions] $name:ident $local:ident [$answer:ty] [] [] [] [] [] [None] [None]; $($rest:tt)*) => {
        route!(@munch [$call $agent] [blame_reply] $name $local [$answer] [] [#[serde(default)] compact: bool, #[serde(default)] indexed: bool,] [compact: true, indexed: true,] [] [] [None] [None]; $($rest)*);
    };
    (@reply [blame_reply] $call:ident $result:expr) => {
        crate::agent_wire::blame_reply($result, $call.compact, $call.indexed)
    };
    (@send [blame_reply] $agent:ident $($args:tt)*) => {
        $agent.call::<crate::agent_wire::Blame>($($args)*).map(|reply| reply.0)
    };
    (@munch [$call:ident $agent:ident] [lines] $name:ident $local:ident [$answer:ty] [] [] [] [] [] [None] [None]; $($rest:tt)*) => {
        route!(@munch [$call $agent] [line_reply] $name $local [$answer] [] [#[serde(default)] packed_lines: bool,] [packed_lines: $agent.packed_lines,] [] [] [None] [None]; $($rest)*);
    };
    (@reply [line_reply] $call:ident $result:expr) => {
        crate::agent_lines::reply($result, $call.packed_lines)
    };
    (@reply [output] $call:ident $result:expr) => {
        answer($result)
    };
    (@send [output] $agent:ident $($args:tt)*) => {
        $agent.call($($args)*).map(|output| $agent.translate_output(output))
    };
    (@send [line_reply] $agent:ident $($args:tt)*) => {
        $agent.lines($($args)*)
    };
    (@reply [export] $call:ident $result:expr) => { answer($result) };
    (@send [export] $agent:ident &$request:expr, $stop:expr, $sink:expr,) => {
        export_through(&$agent, $request)
    };
    (@reply [snapshot] $call:ident $result:expr) => {
        answer($result)
    };
    (@send [snapshot] $agent:ident $request:expr, $stop:expr, $sink:expr,) => {
        if $agent.stage_snapshot {
            $agent.call($request, $stop, $sink)
        } else {
            legacy_stage(&$agent, $request)
        }
    };
    (@reply [modes] $call:ident $result:expr) => {
        answer($result)
    };
    (@send [modes] $agent:ident $($args:tt)*) => {
        if $agent.bulk_modes { $agent.call($($args)*) } else { Ok(None) }
    };
    (@reply [group] $call:ident $result:expr) => {
        answer($result)
    };
    (@send [group] $agent:ident $($args:tt)*) => {
        if $agent.group_reads { $agent.call($($args)*) } else { Ok(None) }
    };
    (@send [$($mode:ident)?] $agent:ident $($args:tt)*) => {
        $agent.call($($args)*)
    };
    (@munch [$call:ident $agent:ident] [compact] $name:ident $local:ident [$answer:ty] [] [] [] [] [] [None] [None]; $($rest:tt)*) => {
        route!(@munch [$call $agent] [packed] $name $local [$answer] [] [#[serde(default)] compact: bool,] [compact: true,] [] [] [None] [None]; $($rest)*);
    };
    (@reply [packed] $call:ident $result:expr) => {
        crate::agent_wire::reply($result, $call.compact)
    };
    (@reply [] $call:ident $result:expr) => {
        answer($result)
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: &NetworkStop $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer] [$($p)* $n: &NetworkStop,] [$($f)*] [$($o)*] [$($l)* $agent.stop(),] [$($c)* $n,] [Some($n)] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: impl FnMut(&str) $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* mut $n: impl FnMut(&str),]
            [$($f)*]
            [$($o)*]
            [$($l)* |line: &str| {
                $agent.chunk(crate::backend::to_raw(&line));
            },]
            [$($c)* $n,] [$stop] [Some(&mut $n as &mut dyn FnMut(&str))]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: Option<&crate::SignIn> $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* $n: Option<&crate::SignIn>,] [$($f)* $n: Option<crate::SignIn>,]
            [$($o)* $n: $n.filter(|_| !matches!($agent.host(), crate::Host::Ssh { .. })).cloned(),]
            [$($l)* $call.$n.as_ref(),] [$($c)* $n,] [$stop] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: &DesktopPath $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* $n: &Path,] [$($f)* $n: PathBuf,]
            [$($o)* $n: desktop_destination($agent.host(), $n)?,]
            [$($l)* &$call.$n,] [$($c)* $n,] [$stop] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: Option<&$t:ty> $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* $n: Option<&$t>,]
            [$($f)* $n: Option<<$t as ToOwned>::Owned>,]
            [$($o)* $n: $n.map(ToOwned::to_owned),]
            [$($l)* $call.$n.as_ref().map(<<$t as ToOwned>::Owned as Borrow<$t>>::borrow),]
            [$($c)* $n,] [$stop] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: &$t:ty $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* $n: &$t,]
            [$($f)* $n: <$t as ToOwned>::Owned,]
            [$($o)* $n: $n.to_owned(),]
            [$($l)* <<$t as ToOwned>::Owned as Borrow<$t>>::borrow(&$call.$n),]
            [$($c)* $n,] [$stop] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $n:ident: WireFlag, $($rest:tt)*) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)*] [$($f)* #[serde(default)] $n: bool,] [$($o)* $n: true,]
            [$($l)* $call.$n,] [$($c)* true,] [$stop] [$sink]; $($rest)*);
    };
    (@munch [$call:ident $agent:ident] [$($mode:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];
        $(#[$attr:meta])* $n:ident: $t:ty $(, $($rest:tt)*)?) => {
        route!(@munch [$call $agent] [$($mode)?] $name $local [$answer]
            [$($p)* $n: $t,] [$($f)* $(#[$attr])* $n: $t,] [$($o)* $n,] [$($l)* $call.$n,] [$($c)* $n,] [$stop] [$sink]; $($($rest)*)?);
    };
    (@munch [$call:ident $agent:ident] [quiet] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];) => {
        call_fields!($name { $($f)* });

        impl $name {
            #[allow(unused_variables)]
            fn run($call: Self, state: &AppState, $agent: &agent::Call) -> Result<agent::Json, agent::Json> {
                answer(Ok::<_, GitError>(state.$local($call.repo, $($l)*)))
            }
        }

        impl AppState {
            #[allow(clippy::too_many_arguments)]
            pub fn $name(&self, repo: RepoId, $($p)*) -> $answer {
                match self.remote(repo) {
                    None => self.$local(repo, $($c)*),
                    Some($agent) => $agent
                        .call(
                            &Request::Repo(RepoCall::$name($name { repo: $agent.id(), $($o)* })),
                            $stop,
                            $sink,
                        )
                        .unwrap_or_else(|err| {
                            tracing::error!(error = ?err, context = stringify!($name));
                            Default::default()
                        }),
                }
            }
        }
    };
    (@munch [$call:ident $agent:ident] [$($compact:ident)?] $name:ident $local:ident [$answer:ty] [$($p:tt)*] [$($f:tt)*] [$($o:tt)*] [$($l:tt)*] [$($c:tt)*] [$stop:expr] [$sink:expr];) => {
        call_fields!($name { $($f)* });

        impl $name {
            #[allow(unused_variables)]
            fn run($call: Self, state: &AppState, $agent: &agent::Call) -> Result<agent::Json, agent::Json> {
                route!(@reply [$($compact)?] $call state.$local($call.repo, $($l)*))
            }
        }

        impl AppState {
            #[allow(clippy::too_many_arguments)]
            pub fn $name(&self, repo: RepoId, $($p)*) -> $answer {
                match self.remote(repo) {
                    None => self.$local(repo, $($c)*),
                    Some($agent) => {
                        route!(@fallback $name $agent self repo; $($c)*);
                        route!(@send [$($compact)?] $agent
                            &Request::Repo(RepoCall::$name($name { repo: $agent.id(), $($o)* })),
                            $stop,
                            $sink,
                        )
                    },
                }
            }
        }
    };
}

fn legacy_stage(agent: &crate::backend::Remote, request: &Request) -> Result<(), GitError> {
    let Request::Repo(RepoCall::stage_snapshot(snapshot)) = request else {
        return Err(GitError::Internal("Expected a stage snapshot".into()));
    };
    let repo = agent.id();
    let files: git_engine::WorktreeFiles = agent.call(
        &Request::Repo(RepoCall::worktree_files(worktree_files {
            repo,
            view: Default::default(),
            compact: false,
        })),
        None,
        None,
    )?;
    let selected: std::collections::HashSet<_> = snapshot.paths.iter().collect();
    if files.unstaged.iter().any(|file| {
        selected.contains(&file.path)
            && file
                .old_path
                .as_ref()
                .is_some_and(|old| !selected.contains(old))
    }) {
        return Err(GitError::InvalidState(
            "The rename changed. Refresh the files and select them again.".into(),
        ));
    }
    agent.call(
        &Request::Repo(RepoCall::stage_paths(stage_paths {
            repo,
            paths: snapshot.paths.clone(),
        })),
        None,
        None,
    )
}

pub(crate) type ConflictsReader = Box<dyn Fn() -> Result<Vec<String>, GitError> + Send>;

fn export_through(
    remote: &crate::backend::Remote,
    mut request: Request,
) -> Result<PathBuf, GitError> {
    let Request::Repo(RepoCall::export_read_only(call)) = &mut request else {
        return Err(GitError::Internal("Expected a file export request.".into()));
    };
    let desktop = call.dir.clone();
    let wsl = matches!(remote.host(), crate::Host::Wsl { .. });
    if wsl {
        let mapped = remote.host().source_path(&desktop.to_string_lossy());
        if !mapped.starts_with('/') || mapped.starts_with("//") {
            return Err(GitError::Unavailable(
                "WSL cannot access the read-only export folder.".into(),
            ));
        }
        call.dir = PathBuf::from(mapped);
    }
    let dir = call.dir.clone();
    let copy: PathBuf = remote.call(&request, None, None)?;
    if !wsl {
        return Ok(copy);
    }
    let local = desktop_export(&desktop, &dir, &copy)?;
    let meta = local.symlink_metadata()?;
    if !meta.is_file() || !meta.permissions().readonly() {
        return Err(GitError::Unavailable(
            "WSL did not publish a read-only file in the desktop cache.".into(),
        ));
    }
    Ok(local)
}

fn desktop_export(desktop: &Path, dir: &Path, copy: &Path) -> Result<PathBuf, GitError> {
    let relative = copy.strip_prefix(dir).map_err(|_| {
        GitError::InvalidState("The exported file is outside the desktop cache.".into())
    })?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(GitError::InvalidState(
            "The exported file has an invalid cache path.".into(),
        ));
    }
    Ok(desktop.join(relative))
}

#[test]
fn wsl_export_round_trips_the_desktop_folder() {
    let host = crate::Host::Wsl {
        distro: "Ubuntu".into(),
    };
    let desktop = Path::new(r"D:\Cache Folder");
    let dir = PathBuf::from(host.source_path(&desktop.to_string_lossy()));
    assert_eq!(dir, Path::new("/mnt/d/Cache Folder"));
    assert_eq!(
        desktop_export(desktop, &dir, &dir.join("old/f")).unwrap(),
        desktop.join("old/f")
    );
    assert!(desktop_export(desktop, &dir, &dir.join("../escape")).is_err());
    assert!(desktop_export(desktop, &dir, Path::new("/tmp/other")).is_err());
}

fn desktop_destination(host: &crate::Host, path: &Path) -> Result<PathBuf, GitError> {
    if matches!(host, crate::Host::Ssh { .. }) {
        Err(GitError::InvalidState(
            "This action requires a file on this computer. The repository is on an SSH server."
                .into(),
        ))
    } else {
        Ok(path.to_owned())
    }
}

impl AppState {
    pub(crate) fn conflicts_reader(&self, repo: RepoId) -> Result<ConflictsReader, GitError> {
        Ok(match self.remote(repo) {
            Some(remote) => Box::new(move || {
                remote.ask(
                    &Request::Repo(RepoCall::conflicted_paths(conflicted_paths {
                        repo: remote.id(),
                    })),
                    None,
                )
            }),
            None => {
                let handle = self.handle(repo)?;
                Box::new(move || handle.conflicted_paths())
            }
        })
    }
}

routed! {
    fn tool_metadata(global_pattern: &str, issue: bool) -> Result<git_engine::ToolMetadata, GitError> = local_tool_metadata;
    fn repository_tool_file() -> Result<Option<crate::user_commands::ToolFile>, GitError> = local_repository_tool_file;
    fn preset_statuses(presets: &[(git_engine::Preset, bool)]) -> Result<Vec<crate::PresetStatus>, GitError> = local_preset_statuses;
    fn merge_sides(path: &str) -> Result<crate::solver::MergeSides, GitError> = local_merge_sides;
    fn merge_tool_config() -> Result<git_engine::MergeToolConfig, GitError> = local_merge_tool_config;
    fn fetch(remote: &str, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<(), GitError> = local_fetch;
    fn pull(remote: &str, autostash: bool, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::PullOutcome, GitError> = local_pull;
    fn push(remote: &str, force: bool, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<Option<git_engine::Pushed>, GitError> = local_push;
    fn fetch_more(remote: &str, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<bool, GitError> = local_fetch_more;
    fn fetch_depth(remote: &str, depth: u32, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<(), GitError> = local_fetch_depth;
    fn push_to(remote: &str, refspec: &str, track: bool, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<(), GitError> = local_push_to;
    fn fetch_with(remote: &str, options: git_engine::FetchOptions, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::NotesFetch, GitError> = local_fetch_with;
    fn pull_with(remote: &str, options: git_engine::PullOptions, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::Pulled, GitError> = local_pull_with;
    fn push_with(options: &PushOptions, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::PushOutcome, GitError> = local_push_with;
    fn push_dry_run(options: &PushOptions, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::GitOutput, GitError> = local_push_dry_run, output;
    fn push_notes(remote: &str, stop: &NetworkStop, sign_in: Option<&crate::SignIn>, on_line: impl FnMut(&str)) -> Result<git_engine::PushOutcome, GitError> = local_push_notes;
    fn delete_remote_branch(remote: &str, branch: &str, stop: &NetworkStop, sign_in: Option<&crate::SignIn>) -> Result<git_engine::RemoteDeletion, GitError> = local_delete_remote_branch;
    fn delete_remote_tag(remote: &str, name: &str, stop: &NetworkStop, sign_in: Option<&crate::SignIn>) -> Result<(), GitError> = local_delete_remote_tag;
    fn delete_refs(request: &crate::RefDeletion, stop: &NetworkStop, sign_in: Option<&crate::SignIn>) -> Result<crate::RefDeletionReport, GitError> = local_delete_refs;
    fn graph_window(generation: u32, start: u32, count: u32) -> Option<GraphWindow> = local_graph_window, quiet;
    fn graph_working_tree(generation: u32) -> Option<graph_engine::GraphRow> = local_graph_working_tree, quiet;
    fn graph_rows(generation: u32, oids: &[String]) -> Result<Option<Vec<Option<u32>>>, GitError> = local_graph_rows, group;
    fn graph_row_of(generation: u32, oid: &str) -> Option<u32> = local_graph_row_of, quiet;
    fn graph_overlay(generation: u32, start: u32, count: u32, request: &GraphPaintRequest) -> Option<GraphOverlay> = local_graph_overlay, quiet;
    fn graph_texts_read() -> usize = local_graph_texts_read, quiet;
    fn graph_texts_filling() -> bool = local_graph_texts_filling, quiet;
    fn graph_footprint() -> usize = local_graph_footprint, quiet;
    fn watcher_is_quiet() -> bool = local_watcher_is_quiet, quiet;
    fn repo_status() -> Result<git_engine::RepoStatus, GitError> = local_repo_status;
    fn message_context(subjects: usize) -> Result<git_engine::MessageContext, GitError> = local_message_context;
    fn worktree_files(view: git_engine::WorktreeView) -> Result<std::sync::Arc<git_engine::WorktreeFiles>, GitError> = local_worktree_files, compact;
    fn fetch_target() -> Result<(Vec<String>, Option<String>), GitError> = local_fetch_target;
    fn repo_refs() -> Result<RepoRefs, GitError> = local_repo_refs, compact;
fn bisect_start(bad: &str, good: Option<&str>) -> Result<(), GitError> = local_bisect_start;
    fn bisect_mark(mark: BisectMark, rev: Option<&str>) -> Result<(), GitError> = local_bisect_mark;
    fn bisect_reset() -> Result<(), GitError> = local_bisect_reset;
    fn checkout(target: &git_engine::CheckoutTarget) -> Result<(), git_engine::GitError> = local_checkout;
    fn create_branch(name: &str, start: Option<&str>, switch: bool) -> Result<(), git_engine::GitError> = local_create_branch;
    fn rename_branch(from: &str, to: &str, force: bool) -> Result<(), git_engine::GitError> = local_rename_branch;
    fn set_upstream(branch: &str, upstream: Option<&str>) -> Result<(), git_engine::GitError> = local_set_upstream;
    fn delete_branch(name: &str, force: bool) -> Result<git_engine::BranchDeletion, git_engine::GitError> = local_delete_branch;
    fn create_tag(request: &git_engine::TagRequest) -> Result<(), git_engine::GitError> = local_create_tag;
    fn delete_tag(name: &str) -> Result<(), git_engine::GitError> = local_delete_tag;
    fn run_maintenance(task: git_engine::MaintenanceTask, prune: git_engine::GcPrune) -> Result<(), GitError> = local_run_maintenance;
    fn run_maintenance_with(task: git_engine::MaintenanceTask, options: git_engine::GcOptions, on_line: impl FnMut(&str)) -> Result<(), GitError> = local_run_maintenance_with;
    fn add_to_exclude(paths: &[String]) -> Result<(), GitError> = local_add_to_exclude;
    fn ignore_rules(paths: &[String]) -> Result<Vec<git_engine::IgnoreRule>, GitError> = local_ignore_rules;
    fn ignore_files(dir: &str) -> Result<Vec<git_engine::IgnoreFile>, GitError> = local_ignore_files;
    fn ignore_preview(drafts: &[git_engine::IgnoreDraft]) -> Result<git_engine::IgnorePreview, GitError> = local_ignore_preview;
    fn save_ignore_file(draft: &git_engine::IgnoreDraft) -> Result<(), GitError> = local_save_ignore_file;
    fn lfs_locks() -> Result<Vec<git_engine::LfsLock>, GitError> = local_lfs_locks;
    fn lfs_file_states(paths: &[String]) -> Result<Vec<git_engine::LfsFileState>, GitError> = local_lfs_file_states;
    fn commit_signature(rev: &str) -> Result<git_engine::SignatureCheck, GitError> = local_commit_signature;
    fn commit_signatures(oids: &[String]) -> Result<Vec<git_engine::SignatureStatus>, GitError> = local_commit_signatures;
    fn checkout_changes_modules(rev: &str) -> Result<bool, GitError> = local_checkout_changes_modules;
    fn unportable_paths(rev: &str) -> Result<Vec<String>, GitError> = local_unportable_paths;
    fn rerere_status() -> Result<git_engine::RerereStatus, GitError> = local_rerere_status;
    fn rerere_forget(paths: &[String]) -> Result<(), GitError> = local_rerere_forget;
    fn range_diff(before: &str, after: &str) -> Result<git_engine::GitOutput, GitError> = local_range_diff, output;
    fn remote_url(name: &str) -> Result<Option<String>, git_engine::GitError> = local_remote_url;
    fn health() -> Result<Vec<git_engine::HealthFinding>, git_engine::GitError> = local_health;
    fn trust_directory() -> Result<(), git_engine::GitError> = local_trust_directory;
    fn conflicted_paths() -> Result<Vec<String>, git_engine::GitError> = local_conflicted_paths;
    fn conflict_text(path: &str) -> Result<git_engine::ConflictText, git_engine::GitError> = local_conflict_text;
    fn resolve_conflict(path: &str, side: git_engine::ConflictSide, expected: Option<&git_engine::ConflictStages>) -> Result<(), git_engine::GitError> = local_resolve_conflict;
    fn resolve_conflict_text(path: &str, text: &str, expected: Option<&git_engine::ConflictStages>) -> Result<(), git_engine::GitError> = local_resolve_conflict_text;
    fn save_conflict_text(path: &str, text: &str, expected: Option<&git_engine::ConflictStages>) -> Result<(), git_engine::GitError> = local_save_conflict_text;
    fn diff_preview(spec: &git_engine::DiffSpec, path: &str, options: &diff_engine::DiffOptions) -> Result<crate::DiffPreview, git_engine::GitError> = local_diff_preview, lines;
    fn diff_file(spec: &git_engine::DiffSpec, path: &str, options: &diff_engine::DiffOptions) -> Result<diff_engine::FileDiff, git_engine::GitError> = local_diff_file, lines;
    fn diff_edited(spec: &git_engine::DiffSpec, path: &str, text: &str, shape: git_engine::editable::Shape, options: &diff_engine::DiffOptions) -> Result<diff_engine::FileDiff, git_engine::GitError> = local_diff_edited, lines;
    fn file_content(spec: &git_engine::DiffSpec, path: &str, limit: Option<u64>) -> Result<FileContent, git_engine::GitError> = local_file_content;
    fn diff_files(spec: &git_engine::DiffSpec, paths: &[String], options: &diff_engine::DiffOptions, request: u32) -> Result<DiffBatch, git_engine::GitError> = local_diff_files, lines;
    fn stage_selection(request: &diff_engine::PatchRequest, reverse: bool) -> Result<(), git_engine::GitError> = local_stage_selection;
    fn discard_selection(request: &diff_engine::PatchRequest) -> Result<(), git_engine::GitError> = local_discard_selection;
    fn merge_preview(path: &str) -> Result<Vec<diff_engine::Region>, git_engine::GitError> = local_merge_preview;
    fn image_sides(spec: &git_engine::DiffSpec, path: &str) -> Result<(Option<String>, Option<String>), git_engine::GitError> = local_image_sides;
    fn remove_from_repository(paths: &[String], delete_local: bool) -> Result<(), GitError> = local_remove_from_repository;
    fn move_path(from: &str, to: &str) -> Result<(), GitError> = local_move_path;
    fn set_index_flag(paths: &[String], flag: IndexFlag, on: bool) -> Result<(), GitError> = local_set_index_flag;
    fn read_editable(legacy_encoding: WireFlag, spec: &git_engine::DiffSpec, path: &str) -> Result<git_engine::editable::EditableFile, GitError> = local_read_editable;
    fn save_editable(path: &str, text: &str, shape: git_engine::editable::Shape, stamp: &str, force: bool) -> Result<git_engine::editable::SaveOutcome, GitError> = local_save_editable;
    fn index_editor_sides(path: &str) -> Result<IndexEditorSides, GitError> = local_index_editor_sides;
    fn save_index_editor(path: &str, index: Option<&str>, worktree: Option<&str>, expected: &IndexEditorSides) -> Result<(), GitError> = local_save_index_editor;
    fn write_index_editor(path: &str, index: Option<&str>, worktree: Option<&str>) -> Result<(), GitError> = local_write_index_editor;
    fn save_blob(rev: &str, path: &str, target: &DesktopPath) -> Result<(), GitError> = local_save_blob;
    fn export_read_only(rev: &str, path: &str, dir: &DesktopPath) -> Result<PathBuf, GitError> = local_export_read_only, export;
    fn apply_commit_file(rev: &str, path: &str, old_path: Option<&str>, reverse: bool) -> Result<(), GitError> = local_apply_commit_file;
    fn present_on_disk(paths: &[String]) -> Result<Vec<String>, GitError> = local_present_on_disk;
    fn flow_status() -> Result<git_engine::FlowStatus, git_engine::GitError> = local_flow_status;
    fn flow_init(config: &git_engine::FlowConfig) -> Result<(), git_engine::GitError> = local_flow_init;
    fn flow_start(kind: git_engine::FlowKind, name: &str) -> Result<String, git_engine::GitError> = local_flow_start;
    fn flow_finish(kind: git_engine::FlowKind, name: &str, tag: Option<&str>) -> Result<(), git_engine::GitError> = local_flow_finish;
    fn commit_messages(oids: &[String]) -> Result<Option<Vec<String>>, GitError> = local_commit_messages, group;
    fn commit_details(rev: &str) -> Result<git_engine::CommitDetails, git_engine::GitError> = local_commit_details;
    fn commit_files(rev: &str) -> Result<Vec<git_engine::FileEntry>, git_engine::GitError> = local_commit_files, compact;
    fn tree_files(rev: &str) -> Result<Vec<String>, git_engine::GitError> = local_tree_files;
    fn file_count(rev: Option<&str>) -> Result<u32, git_engine::GitError> = local_file_count;
    fn find(query: &str, limit: u32) -> Result<Vec<git_engine::Found>, git_engine::GitError> = local_find;
    fn ref_dates() -> Result<Vec<git_engine::RefDate>, git_engine::GitError> = local_ref_dates;
    fn other_refs() -> Result<Vec<git_engine::OtherRef>, git_engine::GitError> = local_other_refs;
    fn lost_commits(limit: u32) -> Result<Vec<git_engine::CommitRow>, git_engine::GitError> = local_lost_commits;
    fn blame(path: &str, rev: &str) -> Result<Vec<git_engine::BlameLine>, git_engine::GitError> = local_blame, attributions;
    fn line_history(path: &str, rev: &str, line: u32, limit: usize) -> Result<Vec<git_engine::LineVersion>, git_engine::GitError> = local_line_history;
    fn file_revisions(path: &str, rev: &str, limit: usize) -> Result<Vec<git_engine::CommitRow>, git_engine::GitError> = local_file_revisions;
    fn investigate(path: &str, from: u32, to: u32, limit: u32) -> Result<Vec<git_engine::InvestigationStep>, git_engine::GitError> = local_investigate;
    fn hooks() -> Result<git_engine::HookOverview, git_engine::GitError> = local_hooks;
    fn read_hook(name: &str) -> Result<String, git_engine::GitError> = local_read_hook;
    fn write_hook(name: &str, body: &str, expected: Option<&str>) -> Result<(), git_engine::GitError> = local_write_hook;
    fn set_hook_enabled(name: &str, enabled: bool) -> Result<(), git_engine::GitError> = local_set_hook_enabled;
    fn use_hooks_path(path: &str) -> Result<(), git_engine::GitError> = local_use_hooks_path;
    fn adopt_hooks(path: &str) -> Result<(), git_engine::GitError> = local_adopt_hooks;
    fn run_hook(name: &str, stop: &NetworkStop) -> Result<git_engine::HookRun, git_engine::GitError> = local_run_hook;
    fn bypass_log() -> Result<Vec<git_engine::Bypass>, git_engine::GitError> = local_bypass_log;
    fn commit_template() -> Result<Option<String>, git_engine::GitError> = local_commit_template;
    fn recent_commits(limit: u32) -> Result<Vec<git_engine::CommitDetails>, git_engine::GitError> = local_recent_commits;
    fn file_log(path: &str, rev: Option<&str>, follow: bool) -> Result<Vec<FileRevision>, GitError> = local_file_log;
    fn blame_origins(path: &str, rev: Option<&str>, ignore_whitespace: bool) -> Result<BlameReport, GitError> = local_blame_origins;
    fn remotes() -> Result<Vec<String>, git_engine::GitError> = local_remotes;
    fn delete_merged_branches() -> Result<Vec<git_engine::BranchMerge>, git_engine::GitError> = local_delete_merged_branches;
    fn branch_merges() -> Result<Vec<git_engine::BranchMerge>, git_engine::GitError> = local_branch_merges;
    fn merge_notes(remote: &str, namespace: &str) -> Result<(), GitError> = local_merge_notes;
    fn push_preview(local: &str, remote: &str, branch: &str, limit: usize) -> Result<PushPreview, GitError> = local_push_preview;
    fn push_tags_preview(options: &PushOptions) -> Result<Vec<String>, GitError> = local_push_tags_preview;
    fn push_atomic_support(options: &PushOptions) -> Result<Option<bool>, GitError> = local_push_atomic_support;
    fn network_defaults() -> Result<NetworkDefaults, GitError> = local_network_defaults;
    fn save_network_defaults(defaults: &NetworkDefaults) -> Result<(), GitError> = local_save_network_defaults;
    fn reset_to(rev: &str, mode: ResetMode) -> Result<(), GitError> = local_reset_to;
    fn undo_rewrite_info() -> Result<Option<UndoRewrite>, GitError> = local_undo_rewrite_info;
    fn undo_rewrite() -> Result<(), GitError> = local_undo_rewrite;
    fn is_ancestor(ancestor: &str, descendant: &str) -> Result<bool, GitError> = local_is_ancestor;
    fn compare_files(from: &str, to: &str) -> Result<Vec<git_engine::FileEntry>, GitError> = local_compare_files, compact;
    fn review_base(branch: &str) -> Result<Option<String>, GitError> = local_review_base;
    fn branch_review(base: &str, branch: &str) -> Result<git_engine::BranchReview, GitError> = local_branch_review;
    fn review_files(merge_base: &str, branch: &str, worktree: bool) -> Result<Vec<git_engine::FileEntry>, GitError> = local_review_files, compact;
    fn review_line_counts(spec: &git_engine::DiffSpec, files: &[crate::ReviewPath]) -> Result<Vec<crate::LineCounts>, GitError> = local_review_line_counts;
    fn tag_name_problem(name: &str) -> Result<Option<String>, GitError> = local_tag_name_problem;
    fn tag_message(name: &str) -> Result<Option<String>, GitError> = local_tag_message;
    fn rename_tag(from: &str, to: &str) -> Result<(), GitError> = local_rename_tag;
    fn branch_reflog(branch: &str) -> Result<Vec<git_engine::ReflogEntry>, GitError> = local_branch_reflog;
    fn restore_branch(branch: &str, oid: &str) -> Result<(), GitError> = local_restore_branch;
    fn move_branch(branch: &str, oid: &str) -> Result<(), GitError> = local_move_branch;
    fn noted_commits() -> Result<Vec<String>, GitError> = local_noted_commits;
    fn commit_notes(rev: &str) -> Result<Vec<git_engine::CommitNote>, GitError> = local_commit_notes;
    fn set_note(rev: &str, text: &str) -> Result<(), GitError> = local_set_note;
    fn rename_stash(oid: &str, message: &str) -> Result<(), GitError> = local_rename_stash;
    fn edit_author(rev: &str, name: &str, email: &str) -> Result<(), GitError> = local_edit_author;
    fn submodules_under(parent: &str) -> Result<Vec<git_engine::Submodule>, git_engine::GitError> = local_submodules_under;
    fn update_submodule(path: &str, init: bool) -> Result<(), git_engine::GitError> = local_update_submodule;
    fn remote_info(name: &str) -> Result<RemoteInfo, GitError> = local_remote_info;
    fn add_remote(name: &str, url: &str) -> Result<(), GitError> = local_add_remote;
    fn rename_remote(from: &str, to: &str) -> Result<(), GitError> = local_rename_remote;
    fn remove_remote(name: &str) -> Result<(), GitError> = local_remove_remote;
    fn set_remote_properties(name: &str, url: &str, background_fetch: bool) -> Result<(), GitError> = local_set_remote_properties;
    fn submodule_op(op: SubmoduleOp, paths: &[String], stop: &NetworkStop) -> Result<(), GitError> = local_submodule_op;
    fn add_submodule(url: &str, path: &str, branch: Option<&str>, stop: &NetworkStop) -> Result<(), GitError> = local_add_submodule;
    fn subtree_op(op: &SubtreeOp, stop: &NetworkStop) -> Result<(), GitError> = local_subtree_op;
    fn subtree_prefixes() -> Result<Vec<String>, GitError> = local_subtree_prefixes;
    fn lfs_op(op: &LfsOp, stop: &NetworkStop) -> Result<(), GitError> = local_lfs_op;
    fn repo_settings() -> Result<Vec<RepoSetting>, GitError> = local_repo_settings;
    fn issue_trackers() -> Result<Vec<git_engine::IssueTracker>, GitError> = local_issue_trackers;
    fn write_repo_settings(changes: &[RepoSettingChange]) -> Result<(), GitError> = local_write_repo_settings;
    fn abort_operation() -> Result<(), git_engine::GitError> = local_abort_operation;
    fn remove_index_lock() -> Result<(), git_engine::GitError> = local_remove_index_lock;
    fn continue_operation() -> Result<(), git_engine::GitError> = local_continue_operation;
    fn rollback_to(rev: &str, paths: &[String]) -> Result<(), git_engine::GitError> = local_rollback_to;
    fn overlap_window(base: &str, window: &[String]) -> Result<Vec<git_engine::OverlapRow>, git_engine::GitError> = local_overlap_window;
    fn rebase_progress() -> Result<Option<git_engine::RebaseProgress>, git_engine::GitError> = local_rebase_progress;
    fn edit_rebase_todo(steps: &[git_engine::RebaseStep]) -> Result<(), git_engine::GitError> = local_edit_rebase_todo;
    fn rebase_todo(base: &str) -> Result<Vec<git_engine::TodoEntry>, git_engine::GitError> = local_rebase_todo;
    fn interactive_rebase(base: &str, plan: &[git_engine::TodoEntry], paused: bool) -> Result<(), git_engine::GitError> = local_interactive_rebase;
    fn fixup_into(rev: &str) -> Result<(), git_engine::GitError> = local_fixup_into;
    fn protecting_refs(rev: &str) -> Result<Vec<String>, git_engine::GitError> = local_protecting_refs;
    fn is_published(rev: &str) -> Result<bool, git_engine::GitError> = local_is_published;
    fn unpushed() -> Result<Vec<String>, git_engine::GitError> = local_unpushed;
    fn is_merged_into_head(rev: &str) -> Result<bool, git_engine::GitError> = local_is_merged_into_head;
    fn split_off(rev: &str, paths: &[String], message: &str, split_first: bool) -> Result<(), git_engine::GitError> = local_split_off;
    fn split_preview(rev: &str) -> Result<crate::SplitPreview, GitError> = local_split_preview;
    fn split_commit_blocked(rev: &str) -> Result<Option<String>, GitError> = local_split_commit_blocked;
    fn split_commit(rev: &str, parts: &[crate::SplitPart]) -> Result<(), GitError> = local_split_commit;
    fn merge(#[serde(default)] autostash: bool, options: &git_engine::MergeOptions) -> Result<(), git_engine::GitError> = local_merge;
    fn merge_octopus(#[serde(default)] autostash: bool, options: &git_engine::OctopusOptions) -> Result<(), git_engine::GitError> = local_merge_octopus;
    fn sparse_state() -> Result<git_engine::SparseState, GitError> = local_sparse_state;
    fn sparse_folders(dir: &str) -> Result<Vec<git_engine::SparseFolder>, GitError> = local_sparse_folders;
    fn sparse_preview(change: &git_engine::SparseChange) -> Result<git_engine::SparsePreview, GitError> = local_sparse_preview;
    fn sparse_apply(change: &git_engine::SparseChange, stop: &NetworkStop) -> Result<(), GitError> = local_sparse_apply;
    fn rebase(options: &git_engine::RebaseOptions) -> Result<(), git_engine::GitError> = local_rebase;
    fn skip_operation() -> Result<(), git_engine::GitError> = local_skip_operation;
    fn cherry_pick(#[serde(default)] autostash: bool, commits: &[String]) -> Result<(), git_engine::GitError> = local_cherry_pick;
    fn revert(commits: &[String]) -> Result<(), git_engine::GitError> = local_revert;
    fn solver_data(path: &str) -> Result<SolverData, GitError> = local_solver_data;
    fn mark_conflict_resolved(path: &str) -> Result<(), GitError> = local_mark_conflict_resolved;
    fn working_state() -> Result<git_engine::WorkingState, git_engine::GitError> = local_working_state;
    fn stage_snapshot(paths: &[String]) -> Result<(), git_engine::GitError> = local_stage_snapshot, snapshot;
    fn stage_paths(paths: &[String]) -> Result<(), git_engine::GitError> = local_stage_paths;
    fn stage_all(files: usize) -> Result<(), git_engine::GitError> = local_stage_all;
    fn unstage_paths(paths: &[String]) -> Result<(), git_engine::GitError> = local_unstage_paths;
    fn discard_paths(paths: &[String]) -> Result<(), git_engine::GitError> = local_discard_paths;
    fn add_to_gitignore(paths: &[String]) -> Result<(), git_engine::GitError> = local_add_to_gitignore;
    fn stage_modes(changes: &[(String, bool)]) -> Result<Option<Vec<String>>, GitError> = local_stage_modes, modes;
    fn stage_mode(path: &str, executable: bool) -> Result<(), git_engine::GitError> = local_stage_mode;
    fn commit(request: &git_engine::CommitRequest) -> Result<String, git_engine::GitError> = local_commit;
    fn wants_maintenance() -> Result<bool, git_engine::GitError> = local_wants_maintenance;
    fn maintain_after_commit() -> Result<(), git_engine::GitError> = local_maintain_after_commit;
    fn stashes() -> Result<Vec<git_engine::StashEntry>, git_engine::GitError> = local_stashes;
    fn stash_selection(paths: &[String], message: &str) -> Result<(), git_engine::GitError> = local_stash_selection;
    fn stash_contents(index: u32) -> Result<git_engine::StashContents, git_engine::GitError> = local_stash_contents;
    fn stash_push(options: &git_engine::StashOptions) -> Result<(), git_engine::GitError> = local_stash_push;
    fn stash_keeping_worktree(message: &str) -> Result<(), git_engine::GitError> = local_stash_keeping_worktree;
    fn stash_apply(oid: &str, pop: bool, restore_index: bool) -> Result<(), git_engine::GitError> = local_stash_apply;
    fn stash_apply_paths(oid: &str, paths: &[String], restore_index: bool) -> Result<(), git_engine::GitError> = local_stash_apply_paths;
    fn stash_hunks(requests: &[diff_engine::PatchRequest], message: &str) -> Result<(), git_engine::GitError> = local_stash_hunks;
    fn format_patches(commits: &[String]) -> Result<Vec<git_engine::PatchFile>, GitError> = local_format_patches;
    fn worktree_patch(paths: &[String], staged: bool) -> Result<Vec<u8>, GitError> = local_worktree_patch;
    fn patch_preview(text: &str, mode: git_engine::PatchMode) -> Result<git_engine::PatchPreview, GitError> = local_patch_preview;
    fn apply_user_patch(text: &str, mode: git_engine::PatchMode) -> Result<(), GitError> = local_apply_user_patch;
    fn switch_with_autostash(target: &git_engine::CheckoutTarget, message: &str, drop_after_clean: bool) -> Result<git_engine::AutostashOutcome, git_engine::GitError> = local_switch_with_autostash;
    fn stash_drop(oid: &str) -> Result<(), git_engine::GitError> = local_stash_drop;
    fn worktrees() -> Result<Vec<git_engine::WorktreeEntry>, git_engine::GitError> = local_worktrees;
    fn worktree_holding(branch: &str) -> Result<Option<git_engine::WorktreeEntry>, git_engine::GitError> = local_worktree_holding;
    fn add_worktree(path: &str, branch: &git_engine::WorktreeBranch) -> Result<(), git_engine::GitError> = local_add_worktree;
    fn check_revision(rev: &str) -> Result<git_engine::RevisionCheck, git_engine::GitError> = local_check_revision;
    fn check_branch_name(name: &str) -> Result<Option<String>, git_engine::GitError> = local_check_branch_name;
    fn remove_worktree(path: &str, force: bool) -> Result<(), git_engine::GitError> = local_remove_worktree;
    fn worktree_leftover(path: &str) -> Result<bool, git_engine::GitError> = local_worktree_leftover;
    fn delete_worktree_leftover(path: &str) -> Result<(), git_engine::GitError> = local_delete_worktree_leftover;
    fn prune_worktrees() -> Result<(), git_engine::GitError> = local_prune_worktrees;
    fn prune_worktree(path: &str) -> Result<(), git_engine::GitError> = local_prune_worktree;
    fn repair_worktree(path: &str) -> Result<(), git_engine::GitError> = local_repair_worktree;
    fn lock_worktree(path: &str, reason: Option<&str>) -> Result<(), git_engine::GitError> = local_lock_worktree;
    fn move_worktree(path: &str, to: &str) -> Result<(), git_engine::GitError> = local_move_worktree;
    fn unlock_worktree(path: &str) -> Result<(), git_engine::GitError> = local_unlock_worktree;
}

impl RepoCall {
    pub(crate) fn legacy_maintenance(&self, version: &str) -> Result<Option<Request>, GitError> {
        let Self::run_maintenance_with(call) = self else {
            return Ok(None);
        };
        let options = call.options;
        if !options.automatic {
            if matches!(
                version,
                "0.13.2" | "0.13.3" | "0.13.4" | "0.13.5" | "0.13.6" | "0.14.0"
            ) {
                return Ok(None);
            }
            if call.task == git_engine::MaintenanceTask::CommitGraph
                && !options.clear_stashes
                && !options.clear_lost_commits
                && !options.clear_recovery_stashes
            {
                return Ok(Some(Request::Repo(Self::run_maintenance(
                    run_maintenance {
                        repo: call.repo,
                        task: call.task,
                        prune: options.prune,
                    },
                ))));
            }
        }
        Err(GitError::InvalidState(
            "Update the remote Cogit agent to run this maintenance task.".into(),
        ))
    }

    pub(crate) fn check_capabilities(
        &self,
        preferences: bool,
        verified_cleanup: bool,
        checked_editor: bool,
        verified_export: bool,
    ) -> Result<(), GitError> {
        if !verified_export && matches!(self, Self::export_read_only(_)) {
            return Err(GitError::Unavailable(
                "Update the remote Cogit agent to open verified historical files.".into(),
            ));
        }
        if !checked_editor && matches!(self, Self::save_index_editor(_)) {
            return Err(GitError::Unavailable(
                "Update the remote Cogit agent to save safely from the Index Editor.".into(),
            ));
        }
        if !verified_cleanup
            && let Self::worktree_leftover(worktree_leftover { path, .. })
            | Self::delete_worktree_leftover(delete_worktree_leftover { path, .. }) = self
        {
            return Err(GitError::Unavailable(format!(
                "The remote agent cannot verify leftover worktree folders. Check {path} manually or update the agent."
            )));
        }
        if preferences {
            return Ok(());
        }
        let required = match self {
            Self::merge(call) => call.autostash,
            Self::merge_octopus(call) => call.autostash,
            Self::cherry_pick(call) => call.autostash,
            Self::run_maintenance_with(_) => true,
            Self::checkout_changes_modules(_) => true,
            _ => false,
        };
        if required {
            return Err(GitError::InvalidState(
                "Update the remote Cogit agent to use this option.".into(),
            ));
        }
        Ok(())
    }
}

#[test]
fn review_legacy_replays_default_to_no_autostash() {
    for call in [
        RepoCall::merge(merge::sample()),
        RepoCall::merge_octopus(merge_octopus::sample()),
        RepoCall::cherry_pick(cherry_pick::sample()),
    ] {
        let mut value = serde_json::to_value(&call).unwrap();
        value[call.name()]
            .as_object_mut()
            .unwrap()
            .remove("autostash");
        let decoded: RepoCall = serde_json::from_value(value).unwrap();
        assert_eq!(
            serde_json::to_value(decoded).unwrap()[call.name()]["autostash"],
            false
        );
    }
}

#[test]
fn both_cleanup_calls_require_explicit_verification_support() {
    for call in [
        RepoCall::worktree_leftover(worktree_leftover::sample()),
        RepoCall::delete_worktree_leftover(delete_worktree_leftover::sample()),
    ] {
        for preferences in [true, false] {
            assert!(matches!(
                call.check_capabilities(preferences, false, false, false),
                Err(GitError::Unavailable(_))
            ));
            assert!(
                call.check_capabilities(preferences, true, false, false)
                    .is_ok()
            );
        }
    }
}

#[test]
fn review_older_agents_must_not_silently_change_writes() {
    let mut gc = run_maintenance_with::sample();
    gc.options.automatic = true;
    for call in [
        RepoCall::merge(merge::sample()),
        RepoCall::merge_octopus(merge_octopus::sample()),
        RepoCall::cherry_pick(cherry_pick::sample()),
        RepoCall::run_maintenance_with(gc),
        RepoCall::checkout_changes_modules(checkout_changes_modules::sample()),
    ] {
        assert!(call.check_capabilities(false, true, false, false).is_err());
        assert!(call.check_capabilities(true, false, false, false).is_ok());
    }
    let mut pick = cherry_pick::sample();
    pick.autostash = false;
    assert!(
        RepoCall::cherry_pick(pick)
            .check_capabilities(false, false, false, false)
            .is_ok()
    );
    assert!(
        RepoCall::run_maintenance_with(run_maintenance_with::sample())
            .check_capabilities(false, false, false, false)
            .is_err()
    );
}

#[test]
fn editor_requires_explicit_agent_support_for_checked_saves() {
    let checked = RepoCall::save_index_editor(save_index_editor::sample());
    assert!(matches!(
        checked.check_capabilities(true, true, false, false),
        Err(GitError::Unavailable(_))
    ));
    assert!(
        checked
            .check_capabilities(false, false, true, false)
            .is_ok()
    );
    let legacy = RepoCall::write_index_editor(write_index_editor::sample());
    assert!(
        legacy
            .check_capabilities(false, false, false, false)
            .is_ok()
    );
    let old: IndexEditorSides =
        serde_json::from_str(r#"{"head":null,"index":null,"worktree":null,"binary":false}"#)
            .unwrap();
    assert!(old.index_identity.is_none());
}

#[test]
fn cr2_legacy_export_refused_before_reading_cache() {
    let request = RepoCall::export_read_only(export_read_only::sample());
    assert!(
        request
            .check_capabilities(false, false, false, true)
            .is_ok()
    );
    assert!(matches!(
        request.check_capabilities(true, true, true, false),
        Err(GitError::Unavailable(_))
    ));
}

#[test]
fn legacy_maintenance_selects_a_known_request_before_dispatch() {
    let mut call = run_maintenance_with::sample();
    call.options = git_engine::GcOptions::default();
    call.task = git_engine::MaintenanceTask::CommitGraph;
    let call = RepoCall::run_maintenance_with(call);
    assert!(matches!(
        call.legacy_maintenance("0.13.1"),
        Ok(Some(Request::Repo(RepoCall::run_maintenance(_))))
    ));
    assert!(call.legacy_maintenance("0.13.2").unwrap().is_none());
}

impl crate::backend::Remote {
    pub(crate) fn legacy_window(
        &self,
        generation: u32,
        start: u32,
        count: u32,
    ) -> Result<Option<GraphWindow>, GitError> {
        self.ask(
            &Request::Repo(RepoCall::graph_window(graph_window {
                repo: self.id(),
                generation,
                start,
                count,
            })),
            None,
        )
    }
}
