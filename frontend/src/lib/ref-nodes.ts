import type { Branch, BranchMerge, CommitRow, Head, MergeKind, OtherRef, StashEntry, Tag, WorktreeEntry } from "$lib/ipc";
import { marksByName, mergeHint, mergeMark } from "$lib/merged-branches";
import { shortOid } from "$lib/format";
import { compareDated, compareNames, DEFAULT_REF_SORT, type RefSort } from "$lib/ref-sort";
import { upstreamStatus } from "$lib/upstream-status";
import { worktreeMarks, type WorktreeMark } from "$lib/worktree-list";
import { remoteOf, splitUpstream } from "$lib/push-to";
import { NO_FILTER_FOLDS, shownFolds, type FilterFolds } from "$lib/tree";

export type RefKind =
  | "head"
  | "group"
  | "folder"
  | "local"
  | "remote-group"
  | "remote"
  | "tag"
  | "stash"
  | "other"
  | "lost";

export interface RefNode {
  id: string;
  kind: RefKind;
  /** Set on a node with rows under it, which is what `flatten` folds. */
  children?: boolean;
  /** Inside a folder, only the part after it: `login` under `feature/auth`. */
  label: string;
  depth: number;
  /** The checked-out branch. */
  current?: boolean;
  detail?: string;
  /** Gray, before the name: a stash's date and time. */
  lead?: string;
  /** Gray, next to the name: how a local branch stands against its upstream. */
  status?: string;
  /** Gray, next to the name: how HEAD took the branch in (F-949). */
  merged?: string;
  mergedHint?: string;
  /** What the backend should walk from; absent on groups and folders. */
  rev?: string;
  oid?: string;
  branch?: Branch;
  tag?: Tag;
  /** Another worktree has this branch checked out (#25). */
  worktree?: WorktreeMark;
  /** Why this row cannot be ticked; it then counts for nothing in its group (R-158). */
  disabled?: string;
  /** On a remote's heading: the remote it stands for, which its menu acts on. */
  remote?: string;
}

export interface RefTreeInput {
  head: Head | null | undefined;
  branches: readonly Branch[];
  tags: readonly Tag[];
  stashes: readonly StashEntry[];
  lost: readonly CommitRow[];
  /** `refs/pull/*` and the like; none are ticked until the user ticks them. */
  others?: readonly OtherRef[];
  /** ORIG_HEAD, MERGE_HEAD…: off by default (`refs.showPseudoRefs`). */
  showPseudoRefs?: boolean;
  remoteUrls: Readonly<Record<string, string>>;
  /** The configured remotes: each has a heading, whether anything is fetched from it or not. */
  remotes?: readonly string[];
  collapsed: ReadonlySet<string>;
  filter: string;
  /** `cogit.tagGroupSeparator`: `/` when absent, `""` for tags without folders (#11). */
  tagSeparator?: string;
  defaultTags?: ReturnType<typeof defaultTagOrder>;
  sort?: RefSort;
  /** Tip dates by full ref name; only read while the sort goes by date (#20). */
  dates?: ReadonlyMap<string, number>;
  worktrees?: readonly WorktreeEntry[];
  /** Local branches HEAD already has, as `branch_merges` last judged them. */
  merges?: readonly BranchMerge[];
}

export type CheckState = "on" | "off" | "mixed";

/** The mark and its tooltip, or nothing to spread. */
function mergedOf(kind: MergeKind | undefined): Pick<RefNode, "merged" | "mergedHint"> {
  if (kind === undefined) return {};
  const merged = mergeMark(kind);
  return merged === undefined ? {} : { merged, mergedHint: mergeHint(kind) };
}

/** Tag folders get an owner no remote can be called: a ref name cannot hold a colon. */
const TAG_OWNER = ":tags";

function flatName(name: string, group: string | null | undefined, separator: string) {
  return group === "" || (group == null && (!separator || !name.includes(separator)));
}

export function defaultTagOrder(tags: readonly Tag[], separator = "/") {
  if (!tags.length || !tags.every(tag => flatName(tag.name, tag.group, separator))) return;
  const compare = (a: Tag, b: Tag) => compareNames(a.name, b.name, DEFAULT_REF_SORT.names);
  const sorted = tags.every((tag, i) => !i || compare(tags[i - 1]!, tag) <= 0);
  return { tags, separator, ordered: sorted ? tags : [...tags].sort(compare) };
}

function tagNode(tag: Tag): RefNode {
  return {
    id: `tag:${tag.name}`,
    kind: "tag",
    label: tag.name,
    depth: 1,
    rev: tag.fullName,
    oid: tag.oid,
    tag,
    detail: tag.isAnnotated ? "annotated" : undefined,
    disabled: tag.pointsToCommit ? undefined : "Tag does not point to a commit",
  };
}

function matches(label: string, oid: string | undefined, needle: string): boolean {
  if (needle === "") return true;
  return (
    label.toLowerCase().includes(needle) ||
    (oid ?? "").toLowerCase().startsWith(needle)
  );
}

/** `20/09/26 05:05 PM:`, before a stash's message or a lost commit's subject. A stash keeps no
    timezone, so both are this machine's. */
function leadDate(timestamp: number): string {
  const at = new Date(timestamp * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  const hour = at.getHours() % 12 || 12;
  const half = at.getHours() < 12 ? "AM" : "PM";
  return `${pad(at.getDate())}/${pad(at.getMonth() + 1)}/${pad(at.getFullYear() % 100)} ${pad(hour)}:${pad(at.getMinutes())} ${half}:`;
}

/** What the gray word names: the remote of the upstream, or all of a local one. */
function upstreamOwner(branch: Branch, kinds: ReadonlyMap<string, Branch["kind"]>, remotes: readonly string[]): string | null {
  const { upstream } = branch;
  if (upstream === null) return null;
  const kind = kinds.get(upstream);
  // A lost one under no remote's name was a local branch; before the remotes are read, unknown.
  const local = (kind === "local" || (kind === undefined && remotes.length > 0)) && splitUpstream(upstream, remotes) === null;
  return local ? upstream : remoteOf(upstream, remotes);
}

/** Only a lost upstream is written out; the counts and status come from the branch. */
function upstreamDetail(branch: Branch, owner: string | null, kinds: ReadonlyMap<string, Branch["kind"]>): string | undefined {
  return branch.upstream !== null && !kinds.has(branch.upstream) ? `${owner}: gone` : undefined;
}

interface Level {
  folders: Map<string, Level>;
  leaves: RefNode[];
}

interface Nesting {
  /** The group the folders hang under, so `fix/…` under Local Branches and under origin
      are two folders with two ids (doc/12-risks.md, R-128). */
  owner: string;
  separator: string;
  sort: RefSort;
  dates: ReadonlyMap<string, number> | undefined;
}

function segments(name: string, separator: string): string[] {
  if (separator === "") return [name];
  const parts = name.split(separator).filter((part) => part !== "");
  return parts.length > 0 ? parts : [name];
}

/** `feature/auth/login` becomes a folder and a leaf, so a long prefix is written once. */
function nest(rows: RefNode[], leaves: readonly RefNode[], depth: number, how: Nesting): void {
  const root: Level = { folders: new Map(), leaves: [] };
  for (const leaf of leaves) {
    const group = leaf.tag?.group;
    if (flatName(leaf.label, group, how.separator)) {
      root.leaves.push(leaf);
      continue;
    }
    const parts = group == null ? segments(leaf.label, how.separator) : [group, leaf.label];
    let level = root;
    for (let i = 0; i < parts.length - 1; i++) {
      const part = parts[i]!;
      let next = level.folders.get(part);
      if (!next) {
        next = { folders: new Map(), leaves: [] };
        level.folders.set(part, next);
      }
      level = next;
    }
    leaf.label = parts.at(-1) ?? leaf.label;
    level.leaves.push(leaf);
  }
  emit(rows, root, [], depth, how);
}

/** Folders first on every level, then the refs. */
function emit(rows: RefNode[], level: Level, prefix: string[], depth: number, how: Nesting) {
  const folders = [...level.folders].sort(([a], [b]) => compareNames(a, b, how.sort.names));
  for (const [name, first] of folders) {
    const path = [...prefix, name];
    const label = [name];
    let folder = first;
    // A folder holding nothing but one folder is one row: `testing/network`.
    for (let only = soleFolder(folder); only; only = soleFolder(folder)) {
      path.push(only[0]);
      label.push(only[0]);
      folder = only[1];
    }
    rows.push({
      id: `folder:${how.owner}/${path.join(how.separator || "/")}`,
      kind: "folder",
      label: label.join(how.separator || "/"),
      depth,
      children: true,
    });
    emit(rows, folder, path, depth + 1, how);
  }

  if (how.dates && level.leaves.length > 1) {
    const dated = level.leaves.map(node => ({
      node, name: node.label, date: node.rev === undefined ? undefined : how.dates?.get(node.rev),
    }));
    dated.sort((a, b) => compareDated(a, b, how.sort));
    for (const { node } of dated) {
      node.depth = depth;
      rows.push(node);
    }
  } else {
    level.leaves.sort((a, b) => compareNames(a.label, b.label, how.sort.names));
    for (const leaf of level.leaves) {
      leaf.depth = depth;
      rows.push(leaf);
    }
  }
}

function soleFolder(level: Level): [string, Level] | undefined {
  if (level.leaves.length > 0 || level.folders.size !== 1) return undefined;
  return level.folders.entries().next().value;
}

/** A name outside `refs/`: ORIG_HEAD, MERGE_HEAD, CHERRY_PICK_HEAD, REVERT_HEAD, REBASE_HEAD. */
export function isPseudoRef(fullName: string): boolean {
  return !fullName.startsWith("refs/");
}

function group(rows: RefNode[], id: string, label: string, detail?: string): void {
  rows.push({ id, kind: "group", label, depth: 0, detail, children: true });
}

/** Every row, folded or not: a heading's box is read from its children, and a child that
    is not built cannot be counted (R-158). Hiding is `flatten`'s job alone. */
export function buildRefTree(input: RefTreeInput): RefNode[] {
  const rows: RefNode[] = [];
  const needle = input.filter.trim().toLowerCase();
  const sort = input.sort ?? DEFAULT_REF_SORT;
  const dates = sort.dates === "off" ? undefined : input.dates;
  const nesting = (owner: string, separator = "/"): Nesting => ({ owner, separator, sort, dates });

  const headOid = input.head?.kind === "unborn" ? undefined : input.head?.oid;
  rows.push({
    id: "HEAD",
    kind: "head",
    label: headOid ? `HEAD (${shortOid(headOid)})` : "HEAD",
    depth: 0,
    rev: "HEAD",
    oid: headOid,
  });

  const held = worktreeMarks(input.worktrees ?? [], input.branches);
  const localTips = new Map<string, string>();
  if (input.merges?.length) {
    for (const branch of input.branches) if (branch.kind === "local") localTips.set(branch.name, branch.oid);
  }
  const marks = marksByName(input.merges ?? [], localTips);
  const localBranches = input.branches.filter((branch) => branch.kind === "local" && matches(branch.name, branch.oid, needle));
  const configured = input.remotes ?? [];
  const tracked = localBranches.some((branch) => branch.upstream !== null) ? input.branches : [];
  const kinds = new Map(tracked.map((branch) => [branch.name, branch.kind]));
  const locals = localBranches.map<RefNode>((branch) => {
    const owner = upstreamOwner(branch, kinds, configured);
    return {
      id: `local:${branch.name}`,
      kind: "local",
      label: branch.name,
      depth: 1,
      current: branch.isHead || undefined,
      detail: upstreamDetail(branch, owner, kinds),
      status: upstreamStatus(owner, branch.ahead, branch.behind),
      ...mergedOf(marks.get(branch.name)),
      rev: branch.fullName,
      oid: branch.oid,
      branch,
      worktree: held.get(branch.name),
    };
  });

  if (locals.length > 0) {
    group(rows, "group:local", `Local Branches (${locals.length})`);
    nest(rows, locals, 1, nesting("local"));
  }

  const remotes = new Map<string, RefNode[]>();
  for (const branch of input.branches) {
    if (branch.kind !== "remote" || !matches(branch.name, branch.oid, needle)) continue;
    const remote = remoteOf(branch.name, configured);
    const node: RefNode = {
      id: `remote:${branch.name}`,
      kind: "remote",
      label: branch.name.slice(remote.length + 1) || branch.name,
      depth: 1,
      rev: branch.fullName,
      oid: branch.oid,
      branch,
    };
    const bucket = remotes.get(remote);
    if (bucket) bucket.push(node);
    else remotes.set(remote, [node]);
  }

  // A remote nothing is fetched from yet still has its menu: Fetch, Properties, Delete.
  if (input.filter.trim() === "") {
    for (const remote of configured) if (!remotes.has(remote)) remotes.set(remote, []);
  }
  const byRemote = [...remotes].sort(([a], [b]) => compareNames(a, b, sort.names));
  for (const [remote, branches] of byRemote) {
    rows.push({
      id: `remote-group:${remote}`,
      kind: "group",
      label: `${remote} (${branches.length})`,
      depth: 0,
      detail: input.remoteUrls[remote],
      children: branches.length > 0 || undefined,
      remote,
    });
    nest(rows, branches, 1, nesting(remote));
  }

  const section = input.defaultTags;
  const separator = input.tagSeparator ?? "/";
  const ordered = section && section.tags === input.tags && section.separator === separator
    && !dates && sort.names === DEFAULT_REF_SORT.names ? section.ordered : undefined;
  const source = ordered ?? input.tags;
  const tags = needle ? source.filter(tag => matches(tag.name, tag.oid, needle)) : source;
  if (tags.length > 0) {
    group(rows, "group:tags", `Tags (${tags.length})`);
    if (ordered) {
      for (const tag of tags) rows.push(tagNode(tag));
    } else {
      nest(rows, tags.map(tagNode), 1, nesting(TAG_OWNER, separator));
    }
  }

  const others = (input.others ?? [])
    .filter((ref) => input.showPseudoRefs === true || !isPseudoRef(ref.fullName))
    .filter((ref) => matches(ref.fullName.replace(/^refs\//, ""), ref.oid, needle))
    .map<RefNode>((ref) => ({
      id: `other:${ref.fullName}`,
      kind: "other",
      label: ref.fullName.replace(/^refs\//, ""),
      depth: 1,
      rev: ref.fullName,
      oid: ref.oid,
    }));
  if (others.length > 0) {
    group(rows, "group:other", `Other Refs (${others.length})`);
    nest(rows, others, 1, nesting("other"));
  }

  const stashes = input.stashes
    .filter((entry) => matches(entry.message, entry.oid, needle))
    .map<RefNode>((entry) => ({
      id: stashNodeId(entry, input.stashes),
      kind: "stash",
      // Date, then message, both beside the box: `stash@{n}` said nothing a user needs.
      label: entry.message,
      depth: 1,
      lead: leadDate(entry.timestamp),
      rev: `stash@{${entry.index}}`,
      oid: entry.oid,
    }));
  if (stashes.length > 0) {
    group(rows, "group:stashes", `Stashes (${stashes.length})`);
    rows.push(...stashes);
  }

  const lost = input.lost
    .filter((row) => matches(row.summary, row.oid, needle))
    .map<RefNode>((row) => ({
      id: `lost:${row.oid}`,
      kind: "lost",
      // Laid out as a stash row (R-822): date, then the subject; the id is in the tooltip.
      label: row.summary,
      depth: 1,
      lead: leadDate(row.timestamp),
      rev: row.oid,
      oid: row.oid,
    }));
  if (lost.length > 0) {
    group(rows, "group:lost", `Lost Commits (${lost.length})`);
    rows.push(...lost);
  }

  return rows;
}

/** While a filter is typed every folder is open: a match folded away is a match not found.
    A folder folded meanwhile is folded in `folds`, for that text only (R-240, R-485). */
export function foldedWhileFiltering(
  collapsed: ReadonlySet<string>,
  filter: string,
  folds: FilterFolds = NO_FILTER_FOLDS,
): ReadonlySet<string> {
  if (filter.trim() === "") return collapsed;
  const kept = [...collapsed].filter((id) => !id.startsWith("folder:"));
  return new Set([...kept, ...shownFolds(collapsed, filter, folds)]);
}

/** Whether a fold goes to the filter's own folds rather than the stored ones: headings of
    groups are not opened by a filter, so theirs stays stored. */
export function foldsWhileFiltering(id: string, filter: string): boolean {
  return filter.trim() !== "" && id.startsWith("folder:");
}

/** Every tickable row a heading owns; a leaf owns only itself. */
/** The tickable rows of a subtree: everything deeper than the node, up to the next row
    that is not. `nodes` is the whole tree, never the rows on screen. */
export function leavesUnder(nodes: readonly RefNode[], id: string): string[] {
  const at = nodes.findIndex((node) => node.id === id);
  return at < 0 ? [] : leavesAt(nodes, at);
}

/** `leavesUnder` for a row already located, so a caller holding an index skips the search. */
export function leavesAt(nodes: readonly RefNode[], at: number): string[] {
  const node = nodes[at]!;
  const id = node.id;
  if (node.kind !== "group" && node.kind !== "folder") return node.disabled ? [] : [id];

  const leaves: string[] = [];
  for (let index = at + 1; index < nodes.length; index++) {
    const next = nodes[index]!;
    if (next.depth <= node.depth) break;
    if (next.rev !== undefined && !next.disabled) leaves.push(next.id);
  }
  return leaves;
}

export function checkState(
  nodes: readonly RefNode[],
  id: string,
  visible: ReadonlySet<string>,
): CheckState {
  const leaves = leavesUnder(nodes, id);
  let ticked = 0;
  for (const leaf of leaves) if (visible.has(leaf)) ticked += 1;
  if (ticked === 0) return "off";
  return ticked === leaves.length ? "on" : "mixed";
}

export interface TickState {
  state: CheckState;
  tickable: boolean;
}

const CHECKED: TickState = Object.freeze({ state: "on", tickable: true });
const UNCHECKED: TickState = Object.freeze({ state: "off", tickable: true });
const DISABLED: TickState = Object.freeze({ state: "off", tickable: false });
const MIXED: TickState = Object.freeze({ state: "mixed", tickable: true });

export function rowTick(node: RefNode, visible: ReadonlySet<string>, headings: ReadonlyMap<string, TickState>): TickState {
  if (node.kind === "group" || node.kind === "folder") return headings.get(node.id) ?? DISABLED;
  return node.disabled ? DISABLED : visible.has(node.id) ? CHECKED : UNCHECKED;
}

/** Every row's box, as `checkState` and `leavesUnder` give it, in one pass: asked row by
    row, each box searched the whole tree again. */
export function tickStates(
  nodes: readonly RefNode[],
  visible: ReadonlySet<string>,
  includeLeaves = true,
): Map<string, TickState> {
  const states = new Map<string, TickState>();
  const open: { id: string; depth: number; leaves: number; ticked: number }[] = [];
  const close = (depth: number) => {
    for (let top = open.at(-1); top && top.depth >= depth; top = open.at(-1)) {
      open.pop();
      const state = top.ticked === 0 ? "off" : top.ticked === top.leaves ? "on" : "mixed";
      states.set(top.id, !top.leaves ? DISABLED : state === "on" ? CHECKED : state === "mixed" ? MIXED : UNCHECKED);
    }
  };

  for (const node of nodes) {
    close(node.depth);
    if (node.kind === "group" || node.kind === "folder") {
      open.push({ id: node.id, depth: node.depth, leaves: 0, ticked: 0 });
      continue;
    }
    const state = rowTick(node, visible, states);
    if (includeLeaves) states.set(node.id, state);
    if (node.rev === undefined || node.disabled) continue;
    for (const heading of open) {
      heading.leaves += 1;
      if (state === CHECKED) heading.ticked += 1;
    }
  }
  close(-1);
  return states;
}

/** Empty or half-ticked fills, full empties: the usual three-state box. One new set for
    the whole group, so a hundred tags are one graph reload, not a hundred. */
export function toggleNode(
  nodes: readonly RefNode[],
  id: string,
  visible: ReadonlySet<string>,
): Set<string> {
  const leaves = leavesUnder(nodes, id);
  const next = new Set(visible);
  if (leaves.every(leaf => visible.has(leaf))) {
    for (const leaf of leaves) next.delete(leaf);
  } else {
    for (const leaf of leaves) next.add(leaf);
  }
  return next;
}

export function visibleTips(nodes: readonly RefNode[], visible: ReadonlySet<string>): string[] {
  return nodes
    .filter((node) => node.rev !== undefined && !node.disabled && visible.has(node.id))
    .map((node) => (node.kind === "stash" && node.oid ? node.oid : (node.rev as string)));
}

/** By commit, not by number: `stash@{0}` is another stash after the next push or drop, and
    its box would be ticked. The same commit stored twice keeps two rows apart. */
export function stashNodeId(entry: { index: number; oid: string }, all: readonly { index: number; oid: string }[]): string {
  const first = all.find((each) => each.oid === entry.oid);
  return first && first.index !== entry.index ? `stash:${entry.oid}:${entry.index}` : `stash:${entry.oid}`;
}

/** HEAD alone: a box says whether a ref's history is drawn, not whether its label is —
    labels show on every drawn commit regardless (doc/12-risks.md, R-158). */
export function defaultVisible(nodes: readonly RefNode[]): Set<string> {
  return new Set(nodes.filter((node) => node.kind === "head").map((node) => node.id));
}
