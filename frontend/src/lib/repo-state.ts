import { bisectBanner } from "$lib/bisect";
import { shortOid } from "$lib/format";
import type { RepoState, RepoStatus, RepoSummary } from "$lib/ipc";

/** The bisect ones act on HEAD, the commit git checked out to test (F-567). */
export type BannerAction =
  | "continue"
  | "skip"
  | "abort"
  | "createBranch"
  | "markGood"
  | "markBad"
  | "markSkip"
  | "resetBisect"
  | "showFirstBad"
  | "deleteLock";

export interface Banner {
  title: string;
  detail: string;
  severity: "info" | "warning" | "error";
  actions: BannerAction[];
}

const INTERRUPTED: Partial<Record<RepoState["kind"], string>> = {
  merging: "Merge",
  rebasing: "Rebase",
  cherryPicking: "Cherry-pick",
  reverting: "Revert",
  applyingPatches: "Applying patches",
};

/** What the Working Tree row and the Repositories tree call a state that outlasts a command. */
const ONGOING: Partial<Record<RepoState["kind"], string>> = {
  merging: "merging",
  rebasing: "rebasing",
  cherryPicking: "cherry-picking",
  reverting: "reverting",
  bisecting: "bisecting",
  applyingPatches: "applying patches",
};

/** A merge has nothing to skip or continue: it ends with an ordinary commit (R-572). */
function interruptedActions(kind: RepoState["kind"]): BannerAction[] {
  if (kind === "merging") return ["abort"];
  return ["continue", "skip", "abort"];
}

function interruptedDetail(kind: RepoState["kind"]): string {
  if (kind === "merging") return "Resolve the conflicts and commit the merge, or abort to go back.";
  return "Resolve the conflicts and continue, or abort to go back.";
}

/** After a command that failed: it stopped half way (conflicts, a paused `am`) rather than
    being refused, so what it was given is in the repository already. */
export function stoppedHalfWay(before: Stoppable | null, after: Stoppable | null): boolean {
  if (!before || !after || before.repo !== after.repo) return false;
  return before.state.kind !== after.state.kind || after.status.conflicted > before.status.conflicted;
}

type Stoppable = Pick<RepoSummary, "repo" | "state" | "status">;

/** Entries in the index and the working tree, untracked included; a partly staged file counts
    in both, as the Files panel lists it twice. */
export function workingTreeCount(status: RepoStatus): number {
  return status.staged + status.unstaged + status.untracked + status.conflicted + status.dirtySubmodules;
}

/** Anything in the index or the working tree; null until it is read. */
export function workingTreeChanged(status: RepoStatus | undefined): boolean | null {
  return status ? workingTreeCount(status) > 0 : null;
}

export function workingTreeLabel(status: RepoStatus | undefined): string {
  if (!status) return "Working Tree/Index";
  const parts = [
    [status.unstaged + status.untracked, "changed"],
    [status.staged, "staged"],
    [status.conflicted, "conflicted"],
    [status.dirtySubmodules, status.dirtySubmodules === 1 ? "submodule with modifications" : "submodules with modifications"],
  ] as const;
  const said = parts.filter(([count]) => count > 0).map(([count, word]) => `${count} ${word}`);
  return `Working Tree/Index (${said.length > 0 ? said.join(", ") : "clean"})`;
}

export const STATE_TAG_HINT =
  "Stopped half way or on a detached HEAD: the banner in the Graph panel says what to do.";

/** `<merging>` beside a name in Repositories. A submodule is detached by design (R-130). */
export function repoStateTag(state: RepoState | null | undefined, submodule = false): string | null {
  if (!state) return null;
  if (state.kind === "detachedHead") return submodule ? null : "<detached>";
  const ongoing = ONGOING[state.kind];
  return ongoing ? `<${ongoing}>` : null;
}

/** `submodule`: a detached HEAD there is how submodules work, so no loss text and no Create
    Branch (doc/12-risks.md, R-130); it is still a warning strip (R-786). */
export function stateBanner(
  state: RepoState,
  indexLock: string | null,
  submodule = false,
  /** The subject of a commit the graph has loaded, for the bisect banner. */
  describe?: (oid: string) => string | null,
): Banner | null {
  // A stale lock blocks every write, so it outranks whatever else is going on.
  if (indexLock) {
    return {
      title: "The index is locked",
      detail: `${indexLock} — another Git process may still be running. Delete it only once you are sure none is.`,
      severity: "error",
      actions: ["deleteLock"],
    };
  }

  if (state.kind === "bisecting") return bisectBanner(state.bisect, describe);

  const interrupted = INTERRUPTED[state.kind];
  if (interrupted) {
    return {
      title: `${interrupted} in progress`,
      detail: interruptedDetail(state.kind),
      severity: "warning",
      actions: interruptedActions(state.kind),
    };
  }

  if (state.kind === "detachedHead") {
    if (submodule) {
      return {
        title: "Detached HEAD",
        detail: `On commit ${shortOid(state.oid)}, the one the parent repository records.`,
        severity: "warning",
        actions: [],
      };
    }
    return {
      title: "Detached HEAD",
      detail: `On commit ${shortOid(state.oid)}. New commits belong to no branch and are easy to lose.`,
      severity: "warning",
      actions: ["createBranch"],
    };
  }

  if (state.kind === "empty") {
    return {
      title: "No commits yet",
      detail: "Stage a file and make the first commit.",
      severity: "info",
      actions: [],
    };
  }

  if (state.kind === "bare") {
    return {
      title: "Bare repository",
      detail: "There is no working tree here, so nothing can be staged or committed.",
      severity: "info",
      actions: [],
    };
  }

  return null;
}

/** Abort and Skip write no journal entry Undo could use (`Recovery::None`): what was
    resolved or done so far goes for good, so they ask first. Continue does not. */
export function bannerQuestion(
  action: BannerAction,
  state: RepoState,
): { title: string; message: string; confirm: string; warning: true } | null {
  const operation = INTERRUPTED[state.kind] ?? "operation";
  if (action === "abort") {
    return {
      title: `Abort the ${operation}`,
      message:
        `Abort the ${operation} in progress? The conflicts resolved so far and the steps ` +
        "already done are thrown away, and Undo cannot bring them back.",
      confirm: "Abort",
      warning: true,
    };
  }
  if (action === "deleteLock") {
    return {
      title: "Delete index.lock",
      message: "Delete the lock file? If a Git process is still writing the index, deleting it can corrupt the index.",
      confirm: "Delete",
      warning: true,
    };
  }
  if (action === "skip") {
    return {
      title: "Skip This Commit",
      message: `Skip the commit the ${operation} stopped at? Its changes are left out, and Undo cannot bring them back.`,
      confirm: "Skip",
      warning: true,
    };
  }
  return null;
}

/** The error's title when a banner button fails. */
export function bannerFailure(action: BannerAction): string {
  if (action === "createBranch") return "Could not create the branch";
  if (action === "deleteLock") return "Could not delete index.lock";
  return `Could not ${action}`;
}

/** What Abort Operation In Progress runs: a bisect has no abort, it ends with Reset. */
export function abortAction(banner: Banner | null): BannerAction | null {
  if (banner?.actions.includes("abort")) return "abort";
  return banner?.actions.includes("resetBisect") ? "resetBisect" : null;
}
