import type { FileEntry } from "./ipc/bindings";
import { keepRows, sameData } from "./same-data";

export function keepFileList(before: FileEntry[], next: FileEntry[]): FileEntry[] {
  return keepRows(before, next, (a, b) => a.path === b.path && a.status === b.status && a.mode === b.mode
    && a.oldPath === b.oldPath && a.modeChange === b.modeChange && a.similarity === b.similarity
    && a.conflict === b.conflict && sameData(a.submodule, b.submodule));
}

export function searchFiles(files: FileEntry[], searching: boolean) {
  const unstaged: FileEntry[] = [];
  const found: FileEntry[] = [];
  for (const file of files) {
    if (file.status !== "unchanged") unstaged.push(file);
    else if (searching) found.push(file);
  }
  return { unstaged, found };
}

/** The switches above the file list, in their order and their words. */
export interface FileView {
  unchanged: boolean;
  untracked: boolean;
  ignored: boolean;
  /** Skip-worktree and assume-unchanged alike: Git does not look at either file (R-420). */
  skipped: boolean;
  renameSources: boolean;
  directories: boolean;
  separateIndex: boolean;
  /** These two are listed beside the others; Cogit had them always on (issue 11). */
  modified: boolean;
  missing: boolean;
  /** The filter field reads the text as a pattern rather than a substring. */
  regex: boolean;
  /** Look inside the files, not only at their names (issue 10.3). */
  contents: boolean;
}

export const DEFAULT_VIEW: FileView = {
  unchanged: false,
  untracked: true,
  ignored: false,
  skipped: false,
  renameSources: false,
  directories: false,
  separateIndex: true,
  modified: true,
  missing: true,
  regex: false,
  contents: false,
};

export interface BackendView {
  unchanged: boolean;
  ignored: boolean;
  assumeUnchanged: boolean;
  skipped: boolean;
}

/** Only these four cost the backend extra reading; the rest filter what is already here. */
export function backendView(view: FileView): BackendView {
  return {
    unchanged: view.unchanged,
    ignored: view.ignored,
    assumeUnchanged: view.skipped,
    skipped: view.skipped,
  };
}

/** A switch that changes what the backend is asked for; the others need no new read (R-43). */
export function readsAgain(before: FileView, after: FileView): boolean {
  const was = backendView(before);
  const now = backendView(after);
  return (Object.keys(now) as (keyof BackendView)[]).some((key) => was[key] !== now[key]);
}

const GATED: Partial<Record<FileEntry["status"], keyof FileView>> = {
  untracked: "untracked",
  unchanged: "unchanged",
  ignored: "ignored",
  assumeUnchanged: "skipped",
  skipped: "skipped",
  sparse: "skipped",
  modified: "modified",
  deleted: "missing",
};

export function visibleFiles<F extends FileEntry>(files: readonly F[], view: FileView): F[] {
  const shown: F[] = [];
  for (const file of files) {
    const gate = GATED[file.status];
    if (gate && !view[gate]) continue;
    shown.push(file);
    if (view.renameSources && file.status === "renamed" && file.oldPath) {
      shown.push({ ...file, path: file.oldPath, oldPath: null, status: "deleted" });
    }
  }
  return shown;
}

export function untrackedCount(lists: readonly (readonly FileEntry[])[]): number {
  const paths = new Set<string>();
  for (const list of lists) {
    for (const file of list) if (file.status === "untracked") paths.add(file.path);
  }
  return paths.size;
}

export function fileCounts(lists: readonly (readonly FileEntry[])[], worktree: boolean) {
  const general = () => ({ distinct: false, untracked: worktree ? untrackedCount(lists) : 0 });
  let single: readonly FileEntry[] | undefined;
  for (const list of lists) {
    if (!list.length) continue;
    if (single) return general();
    single = list;
  }
  let previous: string | undefined;
  let untracked = 0;
  for (const file of single ?? []) {
    if (previous !== undefined && previous >= file.path) return general();
    previous = file.path;
    if (worktree && file.status === "untracked") untracked++;
  }
  return { distinct: true, untracked };
}

/** "N files hidden" (R-871): the files of the revision less the ones the list shows.
    `total` is a commit's tree, or the working tree's index, to which its untracked files
    are added. A shown row of a file outside them (ignored; deleted by a commit) does not
    count, so the answer is never below zero. */
export function hiddenFiles(
  total: number,
  untracked: number,
  groups: readonly { files: readonly FileEntry[] }[],
  worktree: boolean,
  distinct = false,
): number {
  if (distinct) {
    let shown = 0;
    for (const group of groups) {
      for (const file of group.files) if (inRevision(file, worktree)) shown++;
    }
    return Math.max(0, total + untracked - shown);
  }
  const inside = new Set<string>();
  for (const group of groups) {
    for (const file of group.files) if (inRevision(file, worktree)) inside.add(file.path);
  }
  return Math.max(0, total + untracked - inside.size);
}

function inRevision(file: FileEntry, worktree: boolean) {
  return file.status !== "ignored" && (worktree || file.status !== "deleted");
}

/** A row of the list: the one working-tree list also says how much of it is staged (#32). */
export type ListFile = FileEntry & { indexState?: "staged" | "partly" };

export type ViewRow =
  | { kind: "dir"; path: string; count: number; open: boolean }
  | { kind: "file"; file: ListFile };

const NONE: ReadonlySet<string> = new Set();

export type FilePaneRow = ViewRow | ListFile;

export function fileNavigation(rows: readonly FilePaneRow[], nested: boolean) {
  const indices = nested ? new Uint32Array(rows.length) : null;
  let length = rows.length;
  if (indices) {
    length = 0;
    for (let i = 0; i < rows.length; i++) {
      const entry = rows[i]!;
      if (!("kind" in entry) || entry.kind === "file") indices[length++] = i;
    }
  }
  const row = (i: number) => indices ? indices[i]! : i;
  const path = (i: number) => {
    const entry = i >= 0 && i < length ? rows[row(i)] : undefined;
    if (!entry) return undefined;
    if (!("kind" in entry)) return entry.path;
    return entry.kind === "file" ? entry.file.path : undefined;
  };
  function indexOf(wanted: string | null) {
    if (wanted !== null) {
      for (let i = 0; i < length; i++) if (path(i) === wanted) return i;
    }
    return -1;
  }
  return { length, row, path, indexOf };
}

/** Unchanged files a filter found go under the changes, which stay on top as they were sorted. */
export function changesFirst<T extends Pick<FileEntry, "status">>(files: readonly T[]): T[] {
  const changes: T[] = [];
  const unchanged: T[] = [];
  for (const file of files) (file.status === "unchanged" ? unchanged : changes).push(file);
  return changes.concat(unchanged);
}

/** The repository root is `""`, not `"/"`: a leading slash reads like an absolute path. A
    folder in `collapsed` keeps its heading, with its count, and hides its files. */
export function groupByDirectory(
  files: readonly ListFile[],
  on: boolean,
  collapsed: ReadonlySet<string> = NONE,
): ViewRow[] {
  if (!on) return files.map((file) => ({ kind: "file", file }));
  return directoryRows(indexDirectories(files), collapsed);
}

export function indexDirectories(files: readonly ListFile[]) {
  const groups = new Map<string, ListFile[]>();
  let directory = "";
  let bucket: ListFile[] | undefined;
  for (const file of files) {
    const path = file.path;
    const end = path.lastIndexOf("/") + 1;
    if (!bucket || directory.length !== end || !path.startsWith(directory)) {
      directory = path.slice(0, end);
      bucket = groups.get(directory);
      if (!bucket) groups.set(directory, (bucket = []));
    }
    bucket.push(file);
  }
  return groups;
}

export function directoryRows(groups: ReadonlyMap<string, ListFile[]>, collapsed: ReadonlySet<string>): ViewRow[] {
  const rows: ViewRow[] = [];
  for (const [directory, bucket] of groups) {
    const open = !collapsed.has(directory);
    rows.push({ kind: "dir", path: directory, count: bucket.length, open });
    if (open) for (const file of bucket) rows.push({ kind: "file", file });
  }
  return rows;
}

/** The folders the tree draws, in its order: what Collapse All folds. */
export function foldersOf(rows: readonly ViewRow[]): string[] {
  const paths: string[] = [];
  for (const row of rows) if (row.kind === "dir") paths.push(row.path);
  return paths;
}

export function mergeView(stored: unknown): FileView {
  const merged = { ...DEFAULT_VIEW };
  if (typeof stored !== "object" || stored === null) return merged;

  const source = stored as Record<string, unknown>;
  for (const key of Object.keys(DEFAULT_VIEW) as (keyof FileView)[]) {
    if (typeof source[key] === "boolean") merged[key] = source[key];
  }
  return merged;
}

/** An empty Staged pane is a splitter and a heading around nothing. */
export function shownSections<S extends { files: readonly unknown[]; hideWhenEmpty?: boolean }>(
  sections: readonly S[],
): S[] {
  return sections.filter((section) => section.files.length > 0 || !section.hideWhenEmpty);
}

/** Headings belong to a list of several sections, even while one of them is hidden: they
    carry Stage all and Unstage all. Separate panes stay separate with one of them hidden. */
export function paneLayout(sections: number, visible: number, separate: boolean) {
  const titled = sections > 1;
  return { apart: separate && titled && visible > 0, titled };
}

export function verifiedNames(paths?: number[][]): Set<string> {
  const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  return new Set(paths?.map((bytes) => decoder.decode(new Uint8Array(bytes))));
}
