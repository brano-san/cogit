mod ancestry;
mod apply;
mod atomic_file;
mod backup;
mod bisect;
mod blame;
mod blame_origins;
mod blobs;
mod branch_review;
mod branches;
mod bypass;
pub mod children;
mod cloning;
mod commit;
mod commit_write;
mod config_file;
mod conflicts;
mod credentials;
mod detached;
mod difftool;
pub mod discover;
pub mod editable;
mod error;
mod file_log;
mod file_ops;
mod find;
mod flow;
mod git_candidates;
mod git_probe;
mod gitlink;
mod graph_walk;
mod health;
mod history;
mod hook_run;
mod hooks;
mod host_key;
mod housekeeping;
mod ignore_files;
mod ignored;
mod init;
mod interactive;
mod lenient;
mod lfs;
mod line_history;
mod line_match;
mod listing;
mod log_timed;
mod loose_refs;
mod mailmap;
mod maintenance;
mod merged_by_patch;
mod merging;
mod message_context;
mod module_ops;
mod network;
mod network_config;
mod network_options;
mod notes;
mod operations;
mod origin_search;
pub mod outcome;
pub mod output_text;
mod overlap;
mod patches;
pub mod phases;
mod presets;
#[cfg(feature = "test-probes")]
pub mod probes;
mod progress;
mod published;
mod pulse;
mod ref_meta;
mod reflog;
mod remotes;
mod replay;
mod repo;
mod repo_settings;
mod rerere;
mod reset;
mod revision;
mod runner;
mod search;
mod shared;
mod side_modes;
mod smart_order;
mod solver;
mod sparse;
mod split_commit;
mod staging;
mod stash;
mod stash_hunks;
mod stash_paths;
mod stash_rename;
mod state;
mod status;
mod submodules;
mod subtrees;
mod surgery;
mod tags;
mod text_search;
mod textconv;
mod topo;
mod tree_files;
mod undo_paths;
mod user_command;
mod worktree;
mod worktree_scan;
mod worktrees;

pub use atomic_file::{Readers, replace_file};
pub use backup::ResetBackup;
pub use bisect::{BisectMark, BisectState, BisectTerms};
pub use blame::BlameLine;
pub use blame_origins::{
    BlameCommit, BlameReport, BlameSource, LineChange, OriginLine, PreviousFile,
};
pub use blobs::{
    DiffAttributes, DiffContent, DiffSides, DiffSnapshot, DiffSpec, MAX_HASHED_BYTES,
    RenameProjection,
};
pub use branch_review::{BranchReview, ReviewCommit};
pub use branches::{BranchDeletion, CheckoutTarget, RemoteDeletion, windows_forbidden};
pub use bypass::Bypass;
pub use cloning::{
    CloneDestination, CloneRequest, RemoteBranches, clone_destination, clone_repository,
    remote_branches, repository_url_in,
};
pub use commit::{
    CommitDetails, ConflictKind, DEFAULT_SIMILARITY, FileEntry, FileMode, FileStatus, Signature,
    SignatureCheck, SignatureStatus, SubmoduleChange, Trailer,
};
pub use commit_write::CommitRequest;
pub use config_file::{
    ConfigFile, ConfigProblem, ConfigScope, read_config, save_config, user_config_by_rules,
    user_config_path,
};
pub use conflicts::{ConflictSide, ConflictSides, ConflictStages, ConflictText, EntryKind};
pub use credentials::{
    CREDENTIAL_HELPER_ARG, Credential, CredentialTrouble, credential_env, credential_trouble,
    refused_url, run_as_helper, ssh_command, wants_auth,
};
pub use detached::{PullOutcome, Pushed};
pub use difftool::{NO_TOOL as NO_DIFF_TOOL, diff_tool_from_listing, difftool_args};
pub use error::{AuthRequired, GitCommandError, GitError};
pub use file_log::{FileChange, FileRevision};
pub use file_ops::{IgnoreRule, IndexEditorSides, IndexFlag, KeptFile, KeptKind};
pub use find::{Found, FoundKind};
pub use flow::{FlowBranch, FlowConfig, FlowKind, FlowStatus};
pub use git_candidates::{
    GitCandidate, MIN_GIT, find_git_candidates, git_for_windows_install, is_below_min_git,
};
pub use git_probe::{GitProbe, parse_git_version, probe_git, switch_git};
pub use gitlink::{ModuleProblem, is_foreign_path};
pub use gix::ObjectId;
pub use gix::hash::Kind as HashKind;
pub use gix::hashtable::HashMap as ObjectMap;
pub use graph_walk::{CutParents, KnownCommits, Parents, Reuse, Topology, WalkedHistory};
pub use health::{HealthFinding, HealthIssue, case_sensitive};
pub use history::{CommitRow, CommitText, Names};
pub use hook_run::HookRun;
pub use hooks::{Hook, HookOverview, HookSource, HookState};
pub use host_key::{
    HOST_KEY_ASK_LIMIT, HostKeyAsker, HostKeyQuestion, RepositoryAskpass, SshPrompt, ask_host_keys,
    host_key_summary, read_prompt, repository_ssh,
};
pub use housekeeping::{GcOptions, GcPrune, MaintenanceTask};
pub use ignore_files::{IgnoreDraft, IgnoreFile, IgnoreHit, IgnorePreview, IgnoreScope};
pub use ignored::IgnoredPaths;
pub use init::{FolderKind, folder_kind, init_repository};
pub use interactive::{TodoAction, TodoEntry, render_todo, render_todo_paused};
pub use lfs::{LfsFileState, LfsLock, LfsOp, lfs_version, lfs_version_from};
pub use line_history::LineVersion;
pub use listing::{
    BATCH, ContentMatch, MAX_SEARCH_BYTES, PREVIEW_CHARS, SearchRequest, SearchScope,
};
pub use log_timed::NOTABLE;
pub use mailmap::Mailmap;
pub use merged_by_patch::{BranchMerge, MERGE_SCAN_CAP, MergeCache, MergeKind};
pub use merging::{MergeOptions, OctopusOptions};
pub use message_context::{MessageContext, Omitted, StagedFile};
pub use module_ops::SubmoduleOp;
pub use network::NetworkStop;
pub use network_config::{
    GlobalSetting, NETWORK_CONFIG_KEYS, global_network_settings, set_global_setting,
};
pub use network_options::{
    FetchOptions, NetworkDefaults, NotesFetch, PullMethod, PullOptions, Pulled, PushCommit,
    PushOptions, PushOutcome, PushPreview, TagsMode,
};
pub use notes::CommitNote;
pub use operations::RebaseOptions;
pub use origin_search::{
    DeeperTarget, Likelihood, LineMatch, OriginCandidate, OriginKind, OriginQuery, OriginReport,
    OriginText,
};
pub use outcome::{Expected, Severity};
pub use overlap::{Overlap, OverlapRow};
pub use patches::{
    PatchFile, PatchMode, PatchPreview, PatchStat, looks_like_patch, parse_numstat, pasted_patch,
};
pub use presets::{
    Preset, PresetTool, builtin_presets, find_tool, parse_preset, preset_toml, tool_search_places,
};
pub use progress::{RebaseProgress, RebaseStep};
pub use pulse::{ASKPASS_REFUSAL_VAR, RepoPulse, pulse};
pub use ref_meta::{OtherRef, RefDate};
pub use reflog::{Reachable, ReflogEntry, StackedMove};
pub use remotes::RemoteInfo;
pub use repo::{Branch, BranchKind, Head, RepoHandle, Tag, warm_up};
pub use repo_settings::{IssueTracker, REPO_SETTING_KEYS, RepoSetting, RepoSettingChange};
pub use rerere::RerereStatus;
pub use reset::ResetMode;
pub use revision::{CommitPreview, RevisionCheck};
pub use runner::{
    CommandSink, GitOutput, git_program, git_version, gix_version, next_output_id, redact_arg,
    redact_command, redact_words, use_git_program,
};
pub use search::{
    CommitQuery, GraphCommit, GraphHeads, GraphRequest, GraphRows, GraphView, Passed,
    PassedCommits, ShownBy, SkippedRef,
};
pub use shared::SharedRepo;
pub use solver::{
    ConflictContext, ConflictOperation, MergeToolConfig, SideName, marker_labels, merge_target,
    merge_tool_from_listing,
};
pub use sparse::{SparseChange, SparseFolder, SparsePreview, SparseState};
pub use split_commit::{SplitCut, SplitMove};
pub use stash::{AutostashOutcome, StashContents, StashEntry, StashOptions};
pub use stash_paths::StashPick;
pub use state::RepoState;
pub use status::{RepoStatus, WorkingState};
pub use submodules::{Submodule, SubmodulePointer, SubmoduleState};
pub use subtrees::SubtreeOp;
pub use tags::TagRequest;
pub use text_search::TextFields;
pub use user_command::{ToolMetadata, UserCommand};
pub use worktree::{WorktreeFiles, WorktreeView};
pub use worktree_scan::{UnpushedInSubmodule, WorktreeScan, WorktreeSubmodules};
pub use worktrees::{
    FailedWorktreeRemoval, WorktreeBranch, WorktreeEntry, worktree_folder_problem, worktree_path,
};

pub type Result<T> = std::result::Result<T, GitError>;

pub use apply::PatchTarget;
pub use find::InvestigationStep;

/// A path as it crosses IPC: `/` on every platform.
#[must_use]
pub fn slash_path(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[must_use]
pub fn native_path(path: &std::path::Path) -> String {
    native_path_with(path, std::path::MAIN_SEPARATOR)
}

fn native_path_with(path: &std::path::Path, separator: char) -> String {
    if separator == '/' {
        path.to_string_lossy().into_owned()
    } else {
        slash_path(path)
    }
}

#[cfg(test)]
mod tests {
    use super::slash_path;

    #[test]
    fn a_unix_agent_keeps_literal_backslashes_in_roots() {
        let path = Path::new(r"/srv/a\b");
        assert_eq!(super::native_path_with(path, '/'), r"/srv/a\b");
    }
    use std::path::Path;

    #[test]
    fn every_backslash_becomes_a_slash_and_nothing_else_changes() {
        let cases = [
            (r"C:\Users\Аня\repo", "C:/Users/Аня/repo"),
            (r"\\?\C:\x", "//?/C:/x"),
            (r"\\?\UNC\srv\share", "//?/UNC/srv/share"),
            ("/home/ann/repo", "/home/ann/repo"),
        ];
        for (path, shown) in cases {
            assert_eq!(slash_path(Path::new(path)), shown);
        }
    }
}
