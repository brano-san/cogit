import type { FileEntry, FileStatus } from "$lib/ipc";
import { fileName } from "$lib/files";
import type { FileView } from "./file-view";

/** The columns of the Files table (#33), in their order on screen. */
export type ColumnKey = "name" | "extension" | "change" | "lfs" | "path";
export const COLUMN_KEYS: readonly ColumnKey[] = ["name", "extension", "change", "lfs", "path"];
export const COLUMN_LABELS: Record<ColumnKey, string> = {
  name: "Name",
  extension: "Extension",
  change: "State",
  lfs: "LFS",
  path: "Path",
};

/** Every column but the name can be turned off in Customise View (#34). */
export type FileColumns = Record<Exclude<ColumnKey, "name">, boolean>;
export const DEFAULT_COLUMNS: FileColumns = { extension: false, change: true, lfs: false, path: true };

export interface FileSort {
  key: ColumnKey;
  descending: boolean;
}
export const DEFAULT_SORT: FileSort = { key: "name", descending: false };

/** What needs looking at first: conflicts, then changes, then what only the switches show. */
const STATE_ORDER: readonly FileStatus[] = [
  "conflicted",
  "modified",
  "added",
  "renamed",
  "copied",
  "deleted",
  "untracked",
  "ignored",
  "assumeUnchanged",
  "skipped",
  "sparse",
  "unchanged",
];

/** Without the dot; `""` for a dotfile or a name with none. */
export function extensionOf(path: string): string {
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot + 1);
}

export interface LfsState {
  lockable: boolean;
  lock: string | null;
}

/** The LFS cell: blank for a file outside Git LFS. */
export function lfsLabel(state: LfsState | undefined): string {
  if (!state) return "";
  if (state.lock !== null) return state.lock === "" ? "locked" : `locked by ${state.lock}`;
  return state.lockable ? "lockable" : "LFS";
}

const collator = new Intl.Collator(undefined);

/** The folder a row sits in, `""` at the root. */
export function directoryOf(path: string): string {
  return path.slice(0, path.lastIndexOf("/") + 1);
}

function repeatedNames<F extends FileEntry>(files: readonly F[], key: ColumnKey, sign: number): F[] | null {
  const groups = new Map<string, F[]>();
  for (const file of files) {
    const name = fileName(file.path);
    const group = groups.get(name);
    if (group) group.push(file);
    else if (groups.size === 256) return null;
    else groups.set(name, [file]);
  }
  const compare = collator.compare;
  const names = [...groups.keys()].sort((a, b) => {
    const extension = key === "extension" ? compare(extensionOf(a), extensionOf(b)) : 0;
    return sign * (extension || compare(a, b));
  });
  const batches: F[][] = [];
  const byPath = (a: F, b: F) => sign * compare(a.path, b.path);
  for (let i = 0; i < names.length; i++) {
    const name = names[i]!;
    if (i && compare(names[i - 1]!, name) === 0) return null;
    batches.push(groups.get(name)!.sort(byPath));
  }
  const ordered = ([] as F[]).concat(...batches);
  if (key === "change") {
    ordered.sort((a, b) => sign * (STATE_ORDER.indexOf(a.status) - STATE_ORDER.indexOf(b.status)));
  }
  return ordered;
}

function namesMostlyOrdered(files: readonly FileEntry[]): boolean {
  const compare = collator.compare;
  const samples = 64;
  let ascending = 0;
  let descending = 0;
  let last = fileName(files[0]!.path);
  for (let i = 1; i < samples; i++) {
    const name = fileName(files[Math.floor(i * files.length / samples)]!.path);
    const order = compare(last, name);
    if (order < 0) ascending++;
    if (order > 0) descending++;
    if (ascending >= 8 && descending >= 8) return false;
    last = name;
  }
  return true;
}

function sortNames<F extends FileEntry>(files: readonly F[], sign: number): F[] {
  const compare = collator.compare;
  if (namesMostlyOrdered(files)) {
    const keyed = files.map(file => ({ file, name: fileName(file.path) }));
    keyed.sort((a, b) => sign * (compare(a.name, b.name) || compare(a.file.path, b.file.path)));
    return keyed.map(entry => entry.file);
  }
  const byName = files.map((file, index) => {
    const name = fileName(file.path);
    return { file, index, name, folded: name.toLowerCase() };
  });
  byName.sort((a, b) => a.folded < b.folded ? -sign : a.folded > b.folded ? sign : 0);
  byName.sort((a, b) => sign * (compare(a.name, b.name) || compare(a.file.path, b.file.path)) || a.index - b.index);
  return byName.map(entry => entry.file);
}

/** The order of the list. In the tree the folders stay in path order and the sort works
    inside each of them, so the rows are grouped the way they are listed. */
export function sortRows<F extends FileEntry>(
  files: readonly F[],
  sort: FileSort,
  directories: boolean,
  lfs: (path: string) => LfsState | undefined = () => undefined,
): F[] {
  if (!directories && files.length >= 4096 && (sort.key === "name" || sort.key === "change" || sort.key === "extension")) {
    const sign = sort.descending ? -1 : 1;
    const ordered = repeatedNames(files, sort.key, sign);
    if (ordered) return ordered;
    if (sort.key === "name") return sortNames(files, sign);
  }
  return sortColumns(files, sort, directories, lfs);
}

function sortColumns<F extends FileEntry>(
  files: readonly F[],
  sort: FileSort,
  directories: boolean,
  lfs: (path: string) => LfsState | undefined,
): F[] {
  if (sort.key === "path" && !directories) {
    const compare = collator.compare;
    return [...files].sort((a, b) => sort.descending ? compare(b.path, a.path) : compare(a.path, b.path));
  }
  const keyed = files.map((file) => {
    const name = sort.key === "path" ? "" : fileName(file.path);
    let rank = 0;
    let text = "";
    if (sort.key === "extension") text = extensionOf(file.path);
    else if (sort.key === "lfs") text = lfsLabel(lfs(file.path));
    if (sort.key === "change") rank = STATE_ORDER.indexOf(file.status);
    // The folder groupByDirectory puts the row under, so the order is the order of the rows.
    const folder = directories ? file.path.slice(0, file.path.lastIndexOf("/") + 1) : "";
    return { file, name, rank, text, folder };
  });
  const sign = sort.descending ? -1 : 1;
  const compare = collator.compare;
  const key = sort.key;
  keyed.sort((a, b) => {
    if (directories && a.folder !== b.folder) {
      const folder = compare(a.folder, b.folder);
      if (folder !== 0) return folder;
    }
    let order = a.rank - b.rank;
    if (order === 0 && (key === "extension" || key === "lfs")) order = compare(a.text, b.text);
    if (order === 0 && key !== "path") order = compare(a.name, b.name);
    if (order === 0) order = compare(a.file.path, b.file.path);
    return sign * order;
  });
  return keyed.map((entry) => entry.file);
}

/** Another column sorts ascending; the same one again turns the order round. */
export function nextSort(current: FileSort, key: ColumnKey): FileSort {
  return current.key === key ? { key, descending: !current.descending } : { key, descending: false };
}

/** Why a column cannot be turned on or off here; `null` when it can. */
export function columnReason(key: ColumnKey, directories: boolean): string | null {
  if (key === "name") return "The name is always shown";
  if (key === "path" && directories) return "The folder rows show the paths while the list has directories";
  return null;
}

export function shownColumns(columns: FileColumns, directories: boolean): ColumnKey[] {
  return COLUMN_KEYS.filter((key) => key === "name" || (columns[key] && columnReason(key, directories) === null));
}

/** The Columns group of Customise View (#34): a column that cannot change here is off, with why. */
export function columnItems(
  columns: FileColumns,
  directories: boolean,
): { key: ColumnKey; label: string; checked: boolean; reason: string | null }[] {
  const shown = new Set(shownColumns(columns, directories));
  return COLUMN_KEYS.map((key) => ({
    key,
    label: COLUMN_LABELS[key],
    checked: shown.has(key),
    reason: columnReason(key, directories),
  }));
}

export function toggleColumn(columns: FileColumns, key: ColumnKey): FileColumns {
  return key === "name" ? columns : { ...columns, [key]: !columns[key] };
}

export type ColumnWidths = Record<ColumnKey, number>;

export const DEFAULT_COLUMN_WIDTHS: ColumnWidths = {
  name: 180,
  extension: 70,
  change: 96,
  lfs: 110,
  path: 60,
};

export const MIN_COLUMN_WIDTH: Record<ColumnKey, number> = {
  name: 70,
  extension: 45,
  change: 45,
  lfs: 45,
  path: 80,
};

/** The table's own width as a CSS length: the columns, the gaps between them and the side
    padding. Every list scrolls sideways only past it, never because of its headings. */
export function tableWidth(shown: readonly ColumnKey[], widths?: Partial<ColumnWidths>): string {
  const sum = shown.reduce((total, key) => total + (widths?.[key] ?? DEFAULT_COLUMN_WIDTHS[key]), 0);
  return `calc(${sum}px + ${Math.max(0, shown.length - 1)} * var(--file-column-gap) + 2 * var(--sp-5))`;
}

/** Fixed pixel column widths so table content can be resized and overflow gracefully. */
export function gridColumns(shown: readonly ColumnKey[], widths?: Partial<ColumnWidths>): string {
  return shown
    .map((key, at) => {
      const width = widths?.[key] ?? DEFAULT_COLUMN_WIDTHS[key];
      return at === shown.length - 1 ? `minmax(${width}px, 1fr)` : `${width}px`;
    })
    .join(" ");
}

export function mergeTable(stored: unknown): { columns: FileColumns; sort: FileSort; widths: ColumnWidths } {
  const source = typeof stored === "object" && stored !== null ? (stored as Record<string, unknown>) : {};
  const columns = { ...DEFAULT_COLUMNS };
  const keptColumns = source.columns;
  if (typeof keptColumns === "object" && keptColumns !== null) {
    for (const key of Object.keys(DEFAULT_COLUMNS) as (keyof FileColumns)[]) {
      const value = (keptColumns as Record<string, unknown>)[key];
      if (typeof value === "boolean") columns[key] = value;
    }
  }
  let sort = DEFAULT_SORT;
  const keptSort = source.sort as Record<string, unknown> | undefined;
  if (
    typeof keptSort === "object" &&
    keptSort !== null &&
    COLUMN_KEYS.includes(keptSort.key as ColumnKey) &&
    typeof keptSort.descending === "boolean"
  ) {
    sort = { key: keptSort.key as ColumnKey, descending: keptSort.descending };
  }
  const widths = { ...DEFAULT_COLUMN_WIDTHS };
  const keptWidths = source.widths as Record<string, unknown> | undefined;
  if (typeof keptWidths === "object" && keptWidths !== null) {
    for (const key of COLUMN_KEYS) {
      const val = keptWidths[key];
      if (typeof val === "number" && Number.isFinite(val) && val >= (MIN_COLUMN_WIDTH[key] ?? 30)) {
        widths[key] = Math.round(val);
      }
    }
  }
  return { columns, sort, widths };
}

const listMemo = new WeakMap<object, Map<string, unknown>>();

export function fileOrderKey(view: FileView, sort: FileSort, changesFirst: boolean): string | null {
  return sort.key === "lfs" ? null : JSON.stringify([view, sort, changesFirst]);
}

/** Keys kept per list: a search switching the unchanged files on and off flips between two. */
const KEYS_PER_LIST = 4;

/** What `make` built for this very list under this key, built again for another list or
    key; a null key always builds. Held weakly: a list nobody shows any more takes it along. */
export function onceForList<T>(list: object, key: string | null, make: () => T): T {
  if (key === null) return make();
  let byKey = listMemo.get(list);
  if (byKey?.has(key)) return byKey.get(key) as T;
  const value = make();
  if (!byKey) listMemo.set(list, (byKey = new Map()));
  if (byKey.size >= KEYS_PER_LIST) byKey.delete(byKey.keys().next().value as string);
  byKey.set(key, value);
  return value;
}

export function trackColumnResize(startX: number, width: number, change: (width: number) => void, save: () => void) {
  function move(event: PointerEvent) {
    change(width + (event.clientX - startX));
  }

  function finish() {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", finish);
    save();
  }

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", finish);
  return finish;
}
