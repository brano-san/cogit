import type { GcOptions, GcPrune, HealthFinding, HealthIssue, MaintenanceTask } from "$lib/ipc";

export interface HealthPlace {
  label: string;
  scope?: "Repository" | "Submodule";
  /** Where a broken path points, for the row it belongs to. */
  detail?: string;
}

export interface HealthWarning {
  /** Stable across opens and independent of how many places it covers: Ignore keys on it. */
  id: string;
  title: string;
  body: string;
  docs: string;
  places: HealthPlace[];
  /** Commands, each run inside the repository or submodule it is listed next to. */
  fixes: string[];
  /** A button that does the fix, when Cogit can. */
  action?: HealthAction;
}

export interface HealthAction {
  id: string;
  label: string;
  unavailable?: string;
  /** The submodules it acts in, as paths from the repository that was checked. */
  targets: string[];
}

/** The notice of a git that could not start: reopens the missing-git dialog. */
export const FIX_GIT = "fix-git";
export const FETCH_MODULES = "fetch-modules";
export const TRUST_DIRECTORY = "trust-directory";
export const RUN_GC = "run-gc";
export const WRITE_COMMIT_GRAPH = "write-commit-graph";
export const CLEAR_GC_LOCK = "clear-gc-lock";
export const CLEAR_COMMIT_GRAPH_LOCK = "clear-commit-graph-lock";
/** Runs `git worktree prune` once in each location; lists every worktree it forgets. */
export const PRUNE_WORKTREES = "prune-worktrees";

/** The confirmation a maintenance button asks before it runs (E2). */
export const MAINTENANCE: Record<string, { task: MaintenanceTask; question: string; done: string }> = {
  [RUN_GC]: {
    task: "gc",
    question:
      "Git packs objects, prunes old unreachable objects, and rewrites the commit graph. Choose any additional cleanup to run.",
    done: "Garbage collection finished, commit-graph written",
  },
  [WRITE_COMMIT_GRAPH]: {
    task: "commitGraph",
    question: "Write the commit-graph file? It only adds an index that speeds up history walks.",
    done: "Commit-graph generated successfully",
  },
  [CLEAR_GC_LOCK]: {
    task: "clearGcLock",
    question: "Remove gc.pid? Do this only if no git gc is running for this repository.",
    done: "gc.pid removed",
  },
  [CLEAR_COMMIT_GRAPH_LOCK]: {
    task: "clearCommitGraphLock",
    question:
      "Remove the commit-graph lock? Do this only if no git gc or git commit-graph is running for this repository now: removing the lock of a running write can leave a broken commit-graph.",
    done: "Commit-graph lock removed",
  },
};

export const BLOCKED_BY_COMMIT_GRAPH_LOCK =
  "A stale commit-graph lock stops git gc and commit-graph writes, so it has to go first.";

const LOCKED_BY_COMMIT_GRAPH: readonly string[] = [RUN_GC, WRITE_COMMIT_GRAPH];

export function maintenanceBlocker(
  actionId: string,
  warnings: readonly HealthWarning[],
  targets?: readonly string[],
): HealthAction | null {
  if (!LOCKED_BY_COMMIT_GRAPH.includes(actionId)) return null;
  const lock = warnings.find((warning) => warning.action?.id === CLEAR_COMMIT_GRAPH_LOCK)?.action;
  if (!lock) return null;
  if (targets === undefined) return lock;
  const affected = lock.targets.filter((path) => targets.includes(path));
  if (!affected.length) return null;
  const label = affected.length === 1 ? "Remove lock…" : `Remove lock (${affected.length})…`;
  return { ...lock, label, targets: affected };
}

/** Git's own default first; anything shorter asks again before it runs. */
export const GC_PRUNE: readonly (readonly [GcPrune, string])[] = [
  ["twoWeeks", "2 weeks"],
  ["oneWeek", "1 week"],
  ["oneDay", "1 day"],
  ["oneHour", "1 hour"],
  ["now", "Now"],
];

export const GC_LOST = "lost";
export const GC_CHECKS = [
  ["stashes", "Clear saved stashes"],
  [GC_LOST, "Delete lost commits now"],
  ["backups", "Remove Cogit recovery stash backups"],
] as const;

export function gcOptions(prune: string | null, checks: readonly string[]): GcOptions {
  return {
    prune: GC_PRUNE.find(([key]) => key === prune)?.[0] ?? "twoWeeks",
    clearStashes: checks.includes("stashes"),
    clearLostCommits: checks.includes(GC_LOST),
    clearRecoveryStashes: checks.includes("backups"),
  };
}

export function gcWarning(options: GcOptions): string | null {
  const warnings = [];
  if (options.clearLostCommits) {
    warnings.push("Git will expire unreachable reflog entries and immediately delete lost commits and other unreachable objects. Undo entries that need deleted objects will become unavailable.");
  } else {
    const warning = gcPruneWarning(options.prune);
    if (warning) warnings.push(warning);
  }
  if (options.clearStashes) {
    warnings.push("Every saved stash will be removed from the Stashes list.");
  }
  if (options.clearRecoveryStashes) {
    warnings.push("Cogit’s recovery stashes for discarded and other uncommitted changes will lose their backup refs.");
  } else if (options.clearLostCommits) {
    warnings.push("Cogit recovery stashes will be kept.");
  }
  return warnings.length ? warnings.join("\n\n") : null;
}

export function gcPruneWarning(prune: GcPrune): string | null {
  if (prune === "twoWeeks") return null;
  const what =
    prune === "now"
      ? "every unreachable object"
      : `the unreachable objects older than ${GC_PRUNE.find(([key]) => key === prune)?.[1] ?? prune}`;
  return `This deletes ${what} instead of keeping them for two weeks, as git does by default, and drops the reflog entries that still lead to them: a commit you reset away, a stash you dropped or content you staged and never committed cannot be recovered afterwards. This cannot be undone.`;
}

function bytes(count: number): string {
  if (count >= 1 << 30) return `${(count / (1 << 30)).toFixed(1)} GB`;
  if (count >= 1 << 20) return `${(count / (1 << 20)).toFixed(1)} MB`;
  return `${Math.round(count / 1024)} KB`;
}

export function placeOf(repoName: string, module: string): string {
  return module === "" ? repoName : `${repoName} [${module}]`;
}

/** Broken paths first: a wrong setting only bites on a rename, a missing folder always. */
const SEVERITY: Record<HealthIssue["kind"], number> = {
  danglingModule: 0,
  danglingWorktree: 1,
  missingModuleCommit: 2,
  ignoreCaseMismatch: 3,
  unsafeDirectory: -1,
  replacedHistory: 4,
  lfsPointers: 5,
  normalizationTwins: 6,
  precomposeUnicodeOff: 7,
  staleGcLock: 8,
  staleCommitGraphLock: 8,
  housekeepingDue: 9,
  noCommitGraph: 10,
  sparseCheckout: 11,
};

function idOf(issue: HealthIssue): string {
  switch (issue.kind) {
    case "ignoreCaseMismatch":
      return `ignoreCaseMismatch:${issue.configured}`;
    case "danglingModule":
    case "danglingWorktree":
      return `${issue.kind}:${issue.foreign ? "foreign" : "gone"}`;
    case "lfsPointers":
      return `lfsPointers:${issue.installed}`;
    case "unsafeDirectory":
      return issue.path.endsWith("/*") ? "unsafeDirectory:wildcard" : issue.kind;
    case "missingModuleCommit":
    case "replacedHistory":
    case "housekeepingDue":
    case "noCommitGraph":
    case "staleGcLock":
    case "staleCommitGraphLock":
    case "sparseCheckout":
    case "normalizationTwins":
    case "precomposeUnicodeOff":
      return issue.kind;
  }
}

function detailOf(issue: HealthIssue): string | undefined {
  switch (issue.kind) {
    case "ignoreCaseMismatch":
      return undefined;
    case "missingModuleCommit":
      return issue.commit.slice(0, 10);
    case "danglingModule":
    case "danglingWorktree":
      return issue.target;
    case "unsafeDirectory":
      return issue.path;
    case "replacedHistory":
      return `${issue.count} replacement(s)`;
    case "housekeepingDue":
      return `${issue.loose} loose object(s), ${issue.packs} pack(s), ${bytes(issue.packBytes)}`;
    case "staleGcLock":
      return `gc.pid is ${issue.hours} h old`;
    case "staleCommitGraphLock":
      return `the lock is ${issue.minutes} min old`;
    case "sparseCheckout":
      return `${issue.patterns} pattern(s)${issue.cone ? ", cone mode" : ""}`;
    case "lfsPointers":
      return `${issue.count} file(s): ${issue.sample.join(", ")}`;
    case "normalizationTwins":
      return issue.paths.join(", ");
    case "noCommitGraph":
    case "precomposeUnicodeOff":
      return undefined;
  }
}

const DOCS = {
  ignoreCase: "https://git-scm.com/docs/git-config#Documentation/git-config.txt-coreignoreCase",
  submodule: "https://git-scm.com/docs/git-submodule#Documentation/git-submodule.txt-absorbgitdirs",
  worktree: "https://git-scm.com/docs/git-worktree#Documentation/git-worktree.txt-repair",
  fetch: "https://git-scm.com/docs/git-fetch",
  replace: "https://git-scm.com/docs/git-replace",
  safeDirectory: "https://git-scm.com/docs/git-config#Documentation/git-config.txt-safedirectory",
  gc: "https://git-scm.com/docs/git-gc",
  commitGraph: "https://git-scm.com/docs/git-commit-graph",
  sparse: "https://git-scm.com/docs/git-sparse-checkout",
  lfs: "https://git-lfs.com",
  precompose: "https://git-scm.com/docs/git-config#Documentation/git-config.txt-coreprecomposeUnicode",
};

function shellArg(value: string): string {
  return /^[a-zA-Z0-9_./:-]+$/.test(value) ? value : `'${value.replaceAll("'", "'\\''")}'`;
}

function trustCommand(path: string): string {
  return `git config --global --add safe.directory ${shellArg(path)}`;
}

export function moduleFetchCommand(remote?: string): string {
  return "git fetch --progress --prune" + (remote ? ` ${shellArg(remote)}` : "");
}

const WRITE_GRAPH = "git commit-graph write --reachable --changed-paths --progress";

function describe(issue: HealthIssue): Omit<HealthWarning, "id" | "places"> {
  switch (issue.kind) {
    case "housekeepingDue":
      return {
        title: "The repository needs housekeeping",
        body:
          "There are more loose objects or packs than gc.auto and gc.autoPackLimit allow, so " +
          "every command reads more files than it needs to. git gc packs them together.",
        docs: DOCS.gc,
        fixes: [
          "git -c gc.writeCommitGraph=false -c gc.refs/stash.reflogExpire=never " +
            "-c gc.refs/stash.reflogExpireUnreachable=never gc --no-quiet --prune=2.weeks.ago",
          WRITE_GRAPH,
        ],
        action: { id: RUN_GC, label: "Run gc…", targets: [] },
      };
    case "noCommitGraph":
      return {
        title: "The repository has no commit-graph",
        body:
          "Without a commit-graph, history walks (the log, ahead/behind counts, merge bases) " +
          "read every commit object. Writing one changes no commit.",
        docs: DOCS.commitGraph,
        fixes: [WRITE_GRAPH],
        action: { id: WRITE_COMMIT_GRAPH, label: "Write commit-graph…", targets: [] },
      };
    case "staleGcLock":
      return {
        title: "A stale gc lock blocks automatic maintenance",
        body:
          "A previous git gc left gc.pid behind. While " +
          "it is there, every automatic gc is skipped. Remove it only if no gc is running.",
        docs: DOCS.gc,
        fixes: [],
        action: { id: CLEAR_GC_LOCK, label: "Remove gc.pid…", targets: [] },
      };
    case "staleCommitGraphLock":
      return {
        title: "A stale commit-graph lock blocks commit-graph writes",
        body:
          "The lock blocks commit-graph writes and git gc. Remove it only if " +
          "neither is running.",
        docs: DOCS.commitGraph,
        fixes: [],
        action: { id: CLEAR_COMMIT_GRAPH_LOCK, label: "Remove lock…", targets: [] },
      };
    case "sparseCheckout":
      return {
        title: "Sparse checkout is on",
        body:
          "Only the files the sparse patterns select are in the working tree. The others are " +
          "hidden, not deleted: with the skip-worktree switch on, Files lists them as " +
          "'Outside sparse checkout' (◌), and a commit leaves them as they are.",
        docs: DOCS.sparse,
        fixes: ["git sparse-checkout list", "git sparse-checkout disable"],
      };
    case "lfsPointers":
      return issue.installed
        ? {
            title: "Git LFS files are not downloaded",
            body:
              "These files are tracked through Git LFS, but the working tree holds their " +
              "pointers, not their content. Pulling the LFS objects replaces the pointers.",
            docs: DOCS.lfs,
            fixes: ["git lfs pull"],
          }
        : {
            title: "Git LFS is not installed",
            body:
              "This repository tracks files through Git LFS, and without it the working tree " +
              "holds small pointer files instead of their content. A commit would record the " +
              "pointers as they are, and nothing is lost, but the files cannot be used.",
            docs: DOCS.lfs,
            fixes: ["git lfs install", "git lfs pull"],
          };
    case "normalizationTwins":
      return {
        title: "File names differ only in Unicode normalization",
        body:
          "The index holds the same name twice, once composed (NFC) and once decomposed " +
          "(NFD). macOS and Windows treat them as one file, so a checkout there keeps only one " +
          "and shows the other as changed. Rename one of them.",
        docs: DOCS.precompose,
        fixes: ["git mv <one-form> <another-name>"],
      };
    case "precomposeUnicodeOff":
      return {
        title: "Git config option 'core.precomposeUnicode' is off",
        body:
          "macOS stores file names decomposed (NFD). With core.precomposeUnicode false, Git " +
          "records such names as they come from the disk, and on Linux and Windows they are " +
          "different names from what was typed.",
        docs: DOCS.precompose,
        fixes: ["git config core.precomposeUnicode true"],
      };
    case "replacedHistory":
      return {
        title: "Part of this repository's history is replaced",
        body:
          "refs/replace/ swaps some commits or objects for others. Cogit shows the history as " +
          "stored, while git log, rebase and other Git commands use the replacement. Pushes " +
          "and clones do not carry replacements unless they are pushed explicitly.",
        docs: DOCS.replace,
        fixes: ["git replace --list", "git --no-replace-objects log"],
      };
    case "unsafeDirectory":
      if (issue.path.endsWith("/*")) {
        return {
          title: "Git detected dubious ownership",
          body: "Git treats a trailing /* as permission to trust every repository under the parent folder.",
          docs: DOCS.safeDirectory,
          fixes: [],
          action: {
            id: TRUST_DIRECTORY, label: "Trust this folder", targets: [],
            unavailable: "Rename the folder to avoid granting wildcard access.",
          },
        };
      }
      return {
        title: "Git detected dubious ownership",
        body:
          "Git refuses to run in folders owned by another user. Only trust folders you recognize. " +
          "This adds the listed paths to your global Git configuration on the repository’s host.",
        docs: DOCS.safeDirectory,
        fixes: [trustCommand(issue.path)],
        action: { id: TRUST_DIRECTORY, label: "Trust this folder", targets: [] },
      };
    case "missingModuleCommit":
      return {
        title: "Submodule commit is not available locally",
        body:
          "The parent points to a commit missing from the submodule. Cogit fetches from its tracked remote, " +
          "then falls back to origin or the first configured remote if none is tracked. " +
          "Fetch also prunes obsolete remote-tracking branches.",
        docs: DOCS.fetch,
        fixes: [moduleFetchCommand()],
        action: { id: FETCH_MODULES, label: "Fetch in submodule", targets: [] },
      };
    case "ignoreCaseMismatch":
      return issue.actual
        ? {
            title: "Git config option 'core.ignoreCase' does not match your file system",
            body:
              "core.ignoreCase is false, but this folder does not tell upper case from lower " +
              "case. A rename that changes only case (Readme.md → README.md) will then be seen " +
              "as two files, and a checkout can fail or keep both. This is what a repository " +
              "cloned on Linux looks like when it is used from Windows.",
            docs: DOCS.ignoreCase,
            fixes: ["git config core.ignoreCase true"],
          }
        : {
            title: "Git config option 'core.ignoreCase' does not match your file system",
            body:
              "core.ignoreCase is true, but this folder tells upper case from lower case. Git " +
              "will then miss files that differ only in case, and a rename that changes only " +
              "case will not be recorded.",
            docs: DOCS.ignoreCase,
            fixes: ["git config core.ignoreCase false"],
          };
    case "danglingModule":
      return {
        title: issue.foreign
          ? "A submodule's .git file holds a path from another operating system"
          : "A submodule's .git file points to a folder that does not exist",
        body: issue.foreign
          ? "The submodule's .git file names its repository by an absolute path written on " +
            "another system, so Git cannot find it here. Absorbing the git directory into the " +
            "parent rewrites the path as a relative one that works on both."
          : "The folder the submodule's .git file names is gone. Initializing the submodule " +
            "again recreates it.",
        docs: DOCS.submodule,
        fixes: issue.foreign
          ? ["git submodule absorbgitdirs"]
          : ["git submodule deinit -f -- <path>", "git submodule update --init -- <path>"],
      };
    case "danglingWorktree":
      return issue.foreign
        ? {
            title: "A worktree is registered at a path from another operating system",
            body:
              `Worktree '${issue.name}' was registered on another system, so its path does ` +
              "not exist here. Repair tells Git where the worktree folder is on this machine.",
            docs: DOCS.worktree,
            fixes: ["git worktree repair <path-to-the-worktree-here>"],
          }
        : {
            title: "A worktree folder no longer exists",
            body:
              `Worktree '${issue.name}' is still registered, but its folder is gone. Pruning ` +
              "forgets it; nothing on disk is touched.",
            docs: DOCS.worktree,
            fixes: ["git worktree prune"],
            action: { id: PRUNE_WORKTREES, label: "Prune…", targets: [] },
          };
  }
}

/** What Prune on the missing-worktree warning asks before it runs. */
export function pruneQuestion(locations: number): string {
  const where = locations === 1 ? "" : ` in each of the ${locations} locations`;
  return (
    `Run git worktree prune${where}? Git forgets the listed worktrees whose folders are gone: ` +
    "only its own records of them are deleted. No branch, commit or working file is touched, " +
    "and locked worktrees are kept."
  );
}

/** One warning per problem, however many repositories and submodules share it. */
export function groupFindings(findings: readonly HealthFinding[], repoName: string): HealthWarning[] {
  const byId = new Map<string, HealthWarning & { rank: number }>();
  const seen = new Set<string>();
  for (const finding of findings) {
    const id = idOf(finding.issue);
    const key = `${id}:${finding.module}`;
    if (seen.has(key)) continue;
    const place: HealthPlace = {
      label: placeOf(repoName, finding.module),
      scope: finding.module ? "Submodule" : "Repository",
    };
    const detail = detailOf(finding.issue);
    if (detail !== undefined) place.detail = detail;

    const held = byId.get(id);
    if (held) {
      if (held.action && held.action.id !== PRUNE_WORKTREES) seen.add(key);
      if (finding.issue.kind === "unsafeDirectory" && !held.action?.unavailable) {
        held.fixes.push(trustCommand(finding.issue.path));
      }
      held.places.push(place);
      if (held.action && !held.action.targets.includes(finding.module)) held.action.targets.push(finding.module);
      continue;
    }
    const described = describe(finding.issue);
    if (described.action) {
      if (described.action.id !== PRUNE_WORKTREES) seen.add(key);
      described.action.targets.push(finding.module);
    }
    byId.set(id, {
      id,
      ...described,
      places: [place],
      rank: SEVERITY[finding.issue.kind],
    });
  }
  for (const { action } of byId.values()) {
    if (!action || action.targets.length < 2) continue;
    const count = action.targets.length;
    if (action.id === TRUST_DIRECTORY) action.label = `Trust all ${count} folders`;
    else if (action.id === FETCH_MODULES) action.label = `Fetch in ${count} submodules`;
    else action.label = `${action.label.replace("…", "")} (${count})…`;
  }
  return [...byId.values()]
    .sort((a, b) => a.rank - b.rank)
    .map(({ rank: _rank, ...warning }) => warning);
}

export function visibleWarnings(
  warnings: readonly HealthWarning[],
  ignored: ReadonlySet<string>,
  later: ReadonlySet<string>,
): HealthWarning[] {
  return warnings.filter((warning) => !ignored.has(warning.id) && !later.has(warning.id));
}
