import { visibleRange } from "./graph-geometry";

export interface TreeNode {
  id: string;
  depth: number;
  /** Set on a node that owns rows below it; a leaf leaves it out. */
  children?: boolean;
}

export function treeWindow(top: number, height: number, row: number, count: number, focus: number): number[] {
  const clamped = Math.min(top, Math.max(0, count * row - height));
  const { start, end } = visibleRange(clamped, height, row, count, 10);
  const indices = Array.from({ length: end - start }, (_, i) => start + i);
  if (focus >= 0 && focus < count) {
    for (let i = Math.min(focus + 1, start - 1); i >= Math.max(0, focus - 1); i--) indices.unshift(i);
    for (let i = Math.max(end, focus - 1); i <= Math.min(count - 1, focus + 1); i++) indices.push(i);
  }
  if (indices[0] !== 0 && count) indices.unshift(0);
  if (indices.at(-1) !== count - 1 && count) indices.push(count - 1);
  return indices;
}

export type Flattened<T extends TreeNode> = T & { open?: boolean };

export function treeSiblings(rows: readonly TreeNode[]) {
  const parents: { size: number }[] = [];
  const runs: { start: number; level: number; offset: number; parent: { size: number } }[] = [];
  for (let start = 0; start < rows.length; ) {
    const depth = rows[start]!.depth;
    parents.length = depth + 1;
    const parent = (parents[depth] ??= { size: 0 });
    runs.push({ start, level: depth + 1, offset: parent.size - start + 1, parent });
    let end = start + 1;
    while (end < rows.length && rows[end]!.depth === depth) end++;
    parent.size += end - start;
    start = end;
  }
  return (at: number) => {
    let lo = 0;
    let hi = runs.length;
    while (lo + 1 < hi) {
      const mid = (lo + hi) >>> 1;
      if (runs[mid]!.start <= at) lo = mid;
      else hi = mid;
    }
    const run = runs[lo]!;
    return { level: run.level, position: at + run.offset, size: run.parent.size };
  };
}

export function flatten<T extends TreeNode>(
  nodes: readonly T[],
  collapsed: ReadonlySet<string>,
): Flattened<T>[] {
  const rows = new Array<Flattened<T>>(collapsed.size === 0 ? nodes.length : 0);
  let count = 0;
  // The depth below which everything is hidden, or null while nothing is hidden. Only the
  // outermost collapsed node sets it, or reopening an inner one would reveal a branch.
  let hiddenBelow: number | null = null;

  for (const node of nodes) {
    if (hiddenBelow !== null) {
      if (node.depth > hiddenBelow) continue;
      hiddenBelow = null;
    }
    const open = node.children ? !collapsed.has(node.id) : undefined;
    rows[count++] = open === undefined ? node : { ...node, open };
    if (open === false) hiddenBelow = node.depth;
  }
  return rows;
}

export function subtree<T extends TreeNode>(nodes: readonly T[], id: string): T[] {
  const at = nodes.findIndex((node) => node.id === id);
  if (at < 0) return [];
  const root = nodes[at];
  if (!root) return [];

  const under: T[] = [];
  for (let i = at + 1; i < nodes.length; i++) {
    const node = nodes[i]!;
    if (node.depth <= root.depth) break;
    under.push(node);
  }
  return under;
}

export function toggle(collapsed: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(collapsed);
  if (!next.delete(id)) next.add(id);
  return next;
}

/** Folds made while a filter is typed, kept apart from the stored ones (R-485). */
export interface FilterFolds {
  filter: string;
  ids: ReadonlySet<string>;
}

export const NO_FILTER_FOLDS: FilterFolds = { filter: "", ids: new Set() };

/** A filter opens every node with a match: a match folded away is a match not found. A
    fold made under a filter lasts as long as its text, and clearing the filter brings
    back the folds from before, untouched. */
export function shownFolds(
  stored: ReadonlySet<string>,
  filter: string,
  folds: FilterFolds,
): ReadonlySet<string> {
  const text = filter.trim();
  if (text === "") return stored;
  return folds.filter === text ? folds.ids : NO_FILTER_FOLDS.ids;
}

export function toggleFilterFold(folds: FilterFolds, filter: string, id: string): FilterFolds {
  const text = filter.trim();
  return { filter: text, ids: toggle(folds.filter === text ? folds.ids : new Set(), id) };
}

/** What a key does in a tree whose rows take the focus one at a time (11 §Preferences). */
export type TreeKey =
  | { kind: "focus"; id: string }
  | { kind: "toggle"; id: string }
  | { kind: "activate"; id: string };

/** Up/Down move, Home/End jump; Right opens a closed node or steps into an open one; Left
    closes an open node or steps out to its parent; Enter and Space activate. */
export function treeKey<T extends TreeNode>(
  rows: readonly Flattened<T>[],
  focus: string | null,
  key: string,
): TreeKey | null {
  const at = rows.findIndex((row) => row.id === focus);
  const row = rows[at];
  const to = (index: number): TreeKey | null => {
    const target = rows[index];
    return target ? { kind: "focus", id: target.id } : null;
  };
  if (key === "Home") return to(0);
  if (key === "End") return to(rows.length - 1);
  if (!row) return key === "ArrowDown" || key === "ArrowUp" ? to(0) : null;
  switch (key) {
    case "ArrowDown":
      return to(at + 1);
    case "ArrowUp":
      return to(at - 1);
    case "ArrowRight":
      if (row.open === false) return { kind: "toggle", id: row.id };
      return row.open ? to(at + 1) : null;
    case "ArrowLeft":
      if (row.open) return { kind: "toggle", id: row.id };
      for (let index = at - 1; index >= 0; index--) {
        if ((rows[index]?.depth ?? 0) < row.depth) return to(index);
      }
      return null;
    case "Enter":
    case " ":
      return { kind: "activate", id: row.id };
    default:
      return null;
  }
}
