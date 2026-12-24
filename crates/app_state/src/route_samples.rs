use super::*;
use git_engine::*;

pub(super) trait Sample {
    fn sample() -> Self;
}

impl<T> Sample for Option<T> {
    fn sample() -> Self {
        None
    }
}

impl<T> Sample for Vec<T> {
    fn sample() -> Self {
        Vec::new()
    }
}

macro_rules! samples {
    ($($ty:ty => $value:expr),* $(,)?) => {
        $(impl Sample for $ty { fn sample() -> Self { $value } })*
    };
}

samples! {
    bool => true,
    u32 => 3,
    usize => 5,
    String => "fixture".into(),
    PathBuf => "dir/file".into(),
    GraphPaintRequest => Self::default(),
    NetworkDefaults => Self::default(),
    PushOptions => Self::default(),
    FlowConfig => Self::default(),
    diff_engine::DiffOptions => Self::default(),
    GcOptions => Self::default(),
    GcPrune => Self::default(),
    FetchOptions => Self::default(),
    PullOptions => Self::default(),
    WorktreeView => Self::default(),
    LfsOp => Self::Install,
    BisectMark => Self::Bad,
    IndexEditorSides => Self::default(),
    IndexFlag => Self::SkipWorktree,
    ResetMode => Self::Mixed,
    SubmoduleOp => Self::Synchronize,
    ConflictSide => Self::Ours,
    FlowKind => Self::Feature,
    MaintenanceTask => Self::Gc,
    PatchMode => Self::Index,
    DiffSpec => Self::IndexVsHead,
    SparseChange => Self::Disable,
    WorktreeBranch => Self::Detached { start: None },
    CheckoutTarget => Self::Branch { name: "main".into() },
    SubtreeOp => Self::Reset { prefix: "lib".into(), reference: "main".into() },
    crate::RefDeletion => Self { kind: crate::RefDeletionKind::Tag, remote: None, names: vec!["v1".into()], force: false },
    diff_engine::PatchRequest => Self { path: "file".into(), hunks: vec![], selected_deletes: vec![], selected_inserts: vec![] },
    CommitRequest => Self { message: "subject".into(), amend: false, no_verify: false, strip_comments: false, signoff: true, only: vec![] },
    IgnoreDraft => Self { scope: IgnoreScope::Folder, dir: "dir".into(), text: "build".into(), expected: None },
    MergeOptions => Self { source: "main".into(), no_fast_forward: false, squash: true, message: None },
    OctopusOptions => Self { sources: vec!["topic".into()], no_fast_forward: true, message: None },
    RebaseOptions => Self { onto: "main".into(), autostash: false, upstream: None },
    StashOptions => Self { message: "work".into(), include_untracked: true, keep_index: false },
    TagRequest => Self { name: "v1".into(), target: None, message: None, force: false },
    editable::Shape => Self { encoding: editable::TextEncoding::Utf8, bom: false, eol: editable::Eol::Lf, final_newline: true },
}
