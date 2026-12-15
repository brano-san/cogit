import type { StateSide } from "./file-state";
import type { ListFile } from "./file-view";
import type { FileEntry } from "./ipc/bindings";
import { applyClick, rowKey, type FileSelection, type Modifiers } from "./multi-select";

export function fileGroup(files: ListFile[], index: number, side: StateSide, title?: string) {
  let paths: string[] | undefined;
  let keys: string[] | undefined;
  return {
    id: Symbol(), files, index, side, title,
    get paths() { return paths ??= files.map(file => file.path); },
    get keys() { return keys ??= files.map(file => rowKey(index, file.path)); },
  };
}

type Group = ReturnType<typeof fileGroup>;
type Marks = FileSelection & { group?: symbol };

export function clickFile(current: Marks, group: Group, path: string, modifiers: Modifiers): Marks {
  const key = rowKey(group.index, path);
  const order = modifiers.shift && !modifiers.ctrl ? group.keys : [key];
  const next = applyClick(current, key, order, modifiers);
  if (modifiers.ctrl && current.paths.size && current.group !== group.id) return next;
  return { ...next, group: group.id };
}

export function pathsBySection(groups: readonly Group[], count: number): string[][] {
  const shown = Array.from({ length: count }, (): string[] => []);
  for (const group of groups) {
    Object.defineProperty(shown, group.index, { get: () => group.paths });
  }
  return shown;
}

export interface FilesPanelInput {
  /** A repository is open and the panel has something behind it. */
  content: boolean;
  stash: { worktree: readonly unknown[]; index: readonly unknown[]; untracked: readonly unknown[] } | null;
  /** The comparison's files while the graph still has its commit selected, else null. */
  compare: readonly unknown[] | null;
  onWorkingTree: boolean;
  worktree: number;
  /** Rows of the selected commit's list, the Unchanged ones included when shown. */
  commit: number;
}

/** What an empty list says: nothing while its answer is on the way, and nothing that passes
    for an answer when reading failed — the notification says why. */
export function emptyText(read: { settled: boolean; failed: boolean }, empty: string): string {
  if (read.failed) return "The files could not be listed.";
  return read.settled ? empty : "";
}

export type FilesPanelList = "none" | "stash" | "compare" | "worktree" | "commit";

/** Which list the Files panel shows and how many rows it has: the header and the body
    read this one answer, so they cannot disagree (frontend/CLAUDE.md, State). */
export function filesPanelList(input: FilesPanelInput): { kind: FilesPanelList; count: number | undefined } {
  if (!input.content) return { kind: "none", count: undefined };
  if (input.stash) {
    const { worktree, index, untracked } = input.stash;
    return { kind: "stash", count: worktree.length + index.length + untracked.length };
  }
  if (input.compare) return { kind: "compare", count: input.compare.length };
  if (input.onWorkingTree) return { kind: "worktree", count: input.worktree };
  return { kind: "commit", count: input.commit };
}

/** The working tree while its index is not shown apart (#32): one row per path. A file changed
    again on disk after staging keeps what the index says of it (added, renamed), unless it is
    gone from disk or in conflict, which is the news. */
export function mergeIndex(unstaged: readonly FileEntry[], staged: readonly FileEntry[]): ListFile[] {
  const inIndex = new Map<string, FileEntry>();
  for (const file of staged) inIndex.set(file.path, file);
  const rows: ListFile[] = [];
  for (const file of unstaged) {
    const indexed = inIndex.get(file.path);
    if (!indexed) {
      rows.push(file);
      continue;
    }
    inIndex.delete(file.path);
    const base = file.status === "modified" ? indexed : file;
    rows.push({ ...base, modeChange: file.modeChange ?? indexed.modeChange, submodule: file.submodule, indexState: "partly" });
  }
  for (const file of inIndex.values()) rows.push({ ...file, indexState: "staged" });
  return rows;
}

/** Which diff a row of the one list opens: what is left to stage, else what is staged. */
export function mergedSide(path: string, unstaged: readonly FileEntry[]): "worktree" | "index" {
  return unstaged.some((file) => file.path === path) ? "worktree" : "index";
}

/** The staged files the list shows once filtered, for Commit What You See: the second
    section while the index is apart, the staged rows of the one list otherwise. */
export function stagedShown(
  shown: readonly (readonly string[])[],
  separate: boolean,
  staged: readonly FileEntry[],
): string[] {
  if (separate) return [...(shown[1] ?? [])];
  const inIndex = new Set(staged.map((file) => file.path));
  return (shown[0] ?? []).filter((path) => inIndex.has(path));
}

/** Ctrl+A ticks the rows of one pane only: the one last touched, else the one holding a
    tick, else the first. `groupKeys` are the row keys of each shown pane. */
export function selectAllKeys(groupKeys: readonly (readonly string[])[], touched: number | null, marked: ReadonlySet<string>): string[] {
  const active = touched === null ? undefined : groupKeys[touched];
  if (active?.length) return [...active];
  const held = groupKeys.findIndex(keys => keys.some(key => marked.has(key)));
  const at = held >= 0 ? held : groupKeys.findIndex(keys => keys.length > 0);
  return [...(groupKeys[at] ?? [])];
}

/** `before` while every list is the very same one: what reads it runs again only when a
    list changed, not each time the panel builds its sections anew. */
export function sameLists<T>(before: readonly T[], next: readonly T[]): readonly T[] {
  return before.length === next.length && next.every((list, index) => list === before[index]) ? before : next;
}

/** What of a section decides its rows. The panel builds its sections anew on every click
    (each carries the file it has open); only a change of these, or of a list, regroups. */
export interface SectionShape {
  title: string | undefined;
  side: StateSide | undefined;
  hideWhenEmpty: boolean;
}

/** `before` while every section has the same shape as there: see `sameLists`. */
export function sameShapes(
  before: readonly SectionShape[],
  sections: readonly { title?: string; side?: StateSide; hideWhenEmpty?: boolean }[],
): readonly SectionShape[] {
  const same =
    before.length === sections.length &&
    sections.every((section, index) => {
      const shape = before[index];
      return shape !== undefined && shape.title === section.title && shape.side === section.side && shape.hideWhenEmpty === (section.hideWhenEmpty ?? false);
    });
  return same ? before : sections.map(({ title, side, hideWhenEmpty }) => ({ title, side, hideWhenEmpty: hideWhenEmpty ?? false }));
}

/** A list's heading counts its changes: an unchanged file is listed, never counted. */
export function changeCount(shown: readonly Pick<FileEntry, "status">[]): number {
  let changes = 0;
  for (const file of shown) if (file.status !== "unchanged") changes += 1;
  return changes;
}

/** `make(a, b)`, built again only when `a` or `b` is another list than last time for that
    `a`: the same lists give back the same rows, so Files does not sort them again (R-823). */
export function pairMemo<A extends object, B, T>(make: (a: A, b: B) => T): (a: A, b: B) => T {
  const memo = new WeakMap<A, { b: B; value: T }>();
  return (a, b) => {
    const hit = memo.get(a);
    if (hit && hit.b === b) return hit.value;
    const value = make(a, b);
    memo.set(a, { b, value });
    return value;
  };
}

export function groupKeys(groups: readonly { keys: readonly string[] }[]): Set<string> {
  const keys = new Set<string>();
  for (const group of groups) for (const key of group.keys) keys.add(key);
  return keys;
}
