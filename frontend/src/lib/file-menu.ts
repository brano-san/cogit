import type { ContextItem } from "./ipc";
import { revealLabel } from "./platform";
import { SEPARATOR, item, offer, submenu, tidy } from "./context-menu";

/** The Working Tree's two lists: unstaged changes are the working tree, staged the index. */
export type FileSection = "worktree" | "index";

export interface WorktreeFileTarget {
  section: FileSection;
  /** One status per file the menu acts on; the right-clicked one first. */
  statuses: readonly string[];
  desktopBlock?: string | null;
  staged: boolean;
  /** Some of those files have unstaged changes, untracked ones included. */
  unstaged: boolean;
  fileManager: string;
  /** Why Edit has nothing to open for the right-clicked file (`editRoute`), or null. */
  editBlocked?: string | null;
  modeChanged?: boolean;
}

const NO_HISTORY = new Set(["untracked", "added"]);

/** Why these files cannot be ignored, discarded or deleted, or null when they can. The
    Files menu and the buttons on an Unstaged row read the same rules. */
function ignoreBlocked(statuses: readonly string[]): string | null {
  return statuses.length > 0 && statuses.every((status) => status === "untracked")
    ? null
    : "Only an untracked file can be ignored";
}

/** A filter over a clean tree lists unchanged files: nothing in them to stage or discard. */
function stageBlocked(statuses: readonly string[]): string | null {
  return statuses.length > 0 && statuses.every((status) => status === "unchanged") ? "No changes" : null;
}

function discardBlocked(statuses: readonly string[]): string | null {
  if (statuses.some((status) => status === "untracked"))
    return "An untracked file has no version to go back to; Delete removes it";
  return stageBlocked(statuses);
}

/** Why `git difftool` has nothing to show for the right-clicked file of a Working Tree list. */
function diffToolBlocked(status: string): string | null {
  if (status === "untracked") return "untracked: Git has no other version";
  if (status === "conflicted") return "conflicted: use Resolve ▸ Open in External Tool";
  if (status === "unchanged" || status === "ignored") return "no changes";
  return null;
}

function deleteBlocked(statuses: readonly string[]): string | null {
  return statuses.some((status) => status !== "deleted") ? null : "Not on disk";
}

/** A patch of the Staged list is the index against HEAD, of Unstaged the working tree
    against the index (F-948): something has to differ there. */
function patchable(at: WorktreeFileTarget): boolean {
  if (at.statuses.some((status) => status === "conflicted")) return false;
  return at.section === "index" ? at.staged : at.unstaged && stageBlocked(at.statuses) === null;
}

/** The buttons on an Unstaged row (FilesPanel). */
/** The Files panel on the Working Tree, in a fixed order (#40). */
export function worktreeFileMenu(at: WorktreeFileTarget): ContextItem[] {
  const [status = "modified"] = at.statuses;
  const one = at.statuses.length <= 1;
  const all = (wanted: string) => at.statuses.length > 0 && at.statuses.every((s) => s === wanted);
  const untracked = at.statuses.some((s) => s === "untracked");
  const onDisk = status !== "deleted";
  const conflicted = all("conflicted");
  const history = one && !NO_HISTORY.has(status);
  const single = one ? null : "one file only";
  const worktreeOnly = at.section === "worktree" ? null : "working tree only";
  const unstagedRename = at.section === "worktree" && at.statuses.includes("renamed");
  const stageRename = unstagedRename ? "Stage the rename first" : null;
  const flaggable = worktreeOnly ?? (untracked ? "untracked" : stageRename);

  return tidy([
    offer("file-open", "Open File", at.desktopBlock ?? single ?? (onDisk ? null : "not on disk")),
    offer("file-reveal", revealLabel(at.fileManager), at.desktopBlock ?? single ?? (onDisk ? null : "not on disk")),
    offer("file-changes", "Show Changes", single),
    offer("file-edit", "Edit", single ?? at.editBlocked ?? (onDisk ? null : "not on disk")),
    offer("file-diff-tool", "Open in External Diff Tool", at.desktopBlock ?? single ?? stageRename ?? diffToolBlocked(status)),
    offer("file-external-editor", "Open in External Editor", at.desktopBlock ?? single ?? (onDisk ? null : "not on disk")),
    item("file-log", "Log", history),
    item("file-blame", "Blame", history),
    item("file-investigate", "Investigate", history),
    SEPARATOR,
    item("file-commit", "Commit…", !conflicted),
    item("file-stash", "Stash Selection…", !conflicted),
    item("file-save-patch", "Save as Patch…", patchable(at)),
    item("file-copy-patch", "Copy as Patch", patchable(at)),
    SEPARATOR,
    item("file-stage", "Stage", at.unstaged && stageBlocked(at.statuses) === null),
    item("file-stage-mode", "Stage Mode Change Only", at.unstaged && at.modeChanged === true),
    item("file-unstage", "Unstage", at.staged),
    offer("file-index-editor", "Index Editor…", single ?? (conflicted ? "resolve first" : null)),
    offer(
      "file-move",
      "Move or Rename…",
      single ?? (!onDisk ? "not on disk" : conflicted ? "resolve first" : null),
    ),
    SEPARATOR,
    submenu(
      "file-resolve",
      "Resolve",
      [
        offer("file-resolve-solver", "Resolve…", single),
        SEPARATOR,
        item("file-resolve-theirs", "Take Theirs"),
        item("file-resolve-ours", "Take Ours"),
        SEPARATOR,
        offer("file-resolve-external", "Open in External Tool", at.desktopBlock ?? single),
      ],
      conflicted,
    ),
    SEPARATOR,
    item("file-ignore", "Ignore", ignoreBlocked(at.statuses) === null),
    item("file-ignore-locally", "Ignore Locally", ignoreBlocked(at.statuses) === null),
    item("file-why-ignored", "Why Ignored?", all("ignored")),
    item("file-edit-ignore", "Edit .gitignore…"),
    item("file-discard", "Discard…", at.unstaged && discardBlocked(at.statuses) === null, "CmdOrCtrl+Z"),
    item("file-remove", "Remove…", !untracked && !unstagedRename),
    item("file-delete", "Delete…", deleteBlocked(at.statuses) === null),
    SEPARATOR,
    item("file-copy-name", "Copy Name"),
    item("file-copy-path", "Copy Path"),
    item("file-copy-relative", "Copy Relative Path"),
    SEPARATOR,
    offer("file-assume-unchanged", "Toggle 'Assume Unchanged'", flaggable),
    offer("file-skip-worktree", "Toggle 'Skip Worktree'", flaggable),
  ]);
}

/** A path as the list shows it: the source of a rename and an unchanged file are rows of
    the list, not files of the commit. */
export function shownRow<F extends { path: string }>(
  path: string,
  rows: readonly F[],
  files: readonly F[],
): F | undefined {
  return rows.find((row) => row.path === path) ?? files.find((file) => file.path === path);
}

export interface CommitFileTarget {
  status: string;
  desktopBlock?: string | null;
  count: number;
  onDisk: boolean;
  fileManager: string;
}

/** A file of a commit from the history (#41). */
export function commitFileMenu(at: CommitFileTarget): ContextItem[] {
  const single = at.count <= 1 ? null : "one file only";
  const inCommit = single ?? (at.status === "deleted" ? "deleted in this commit" : null);

  return tidy([
    offer("file-changes", "Show Changes", single),
    offer("file-compare-worktree", "Compare with Working Tree", single),
    offer("file-open-version", "Open File", at.desktopBlock ?? inCommit),
    offer("file-diff-tool", "Open in External Diff Tool", at.desktopBlock ?? single),
    offer(
      "file-external-editor",
      "Open in External Editor",
      at.desktopBlock ?? single ?? (at.status === "deleted" ? "deleted in this commit" : at.onDisk ? null : "not in the working tree"),
    ),
    offer(
      "file-reveal",
      revealLabel(at.fileManager),
      at.desktopBlock ?? single ?? (at.onDisk ? null : "not in the working tree"),
      "CmdOrCtrl+Shift+E",
    ),
    SEPARATOR,
    offer("file-save-as", "Save As…", at.desktopBlock ?? inCommit),
    offer("file-log", "Log", single),
    offer("file-blame", "Blame", inCommit),
    offer("file-investigate", "Investigate", inCommit),
    SEPARATOR,
    offer("file-cherry-pick", "Cherry-Pick", single),
    offer("file-revert", "Revert", single),
    SEPARATOR,
    item("file-copy-path", "Copy Path"),
    item("file-copy-relative", "Copy Relative Path"),
    item("file-copy-name", "Copy Name"),
  ]);
}

export function menuRows<F extends { path: string; modeChange?: unknown }>(
  paths: readonly string[], first: readonly F[], second: readonly F[], extra: readonly F[] = [],
) {
  const single = paths.length === 1;
  const wanted = single ? null : new Set(paths);
  const hits = new Map<string, F>();
  function scan(rows: readonly F[]): boolean {
    let found = false;
    for (const row of rows) {
      const path = row.path;
      if (wanted ? !wanted.has(path) : path !== paths[0]) continue;
      if (!hits.has(path)) hits.set(path, row);
      found = true;
      if (single) break;
    }
    return found;
  }
  const inFirst = scan(first);
  const inSecond = scan(second);
  scan(extra);
  function hasModeChange(rows: readonly F[]) {
    return rows.some((row) => row.modeChange != null && (wanted ? wanted.has(row.path) : row.path === paths[0]));
  }
  return { hits, inFirst, inSecond, hasModeChange };
}

export function modeSelection(paths: readonly string[], files: readonly { path: string; modeChange?: string | null }[]): [string, boolean][] {
  const modes = new Map<string, boolean>();
  for (const file of files) {
    if (file.modeChange === "executable" || file.modeChange === "plain") {
      modes.set(file.path, file.modeChange === "executable");
    }
  }
  const changes: [string, boolean][] = [];
  for (const path of paths) {
    const bit = modes.get(path);
    if (bit !== undefined) changes.push([path, bit]);
  }
  return changes;
}
