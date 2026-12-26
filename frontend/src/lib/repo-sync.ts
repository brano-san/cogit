import type { RepoOverview, RepoSummary } from "$lib/ipc";
import type { RepoPulse } from "$lib/ipc/bindings";
import { shortOid } from "$lib/format";
import { CONFLICTED_REPOSITORY, DIRTY_REPOSITORY, trackTooltip } from "$lib/repo-labels";

/** The marks of one row of the Repositories list (R-353). */
export interface RowSync {
  /** `null` until known: the slot stays empty rather than claiming "clean". */
  dirty: boolean | null;
  ahead: number;
  behind: number;
  /** Why the last background fetch failed: whether there is anything to pull is unknown. */
  unknown: string | null;
  /** The server has commits HEAD lacks that are not fetched yet (R-354). */
  remoteAhead: boolean;
  missing: boolean;
  /** HEAD's branch; `null` while detached or not read yet. */
  branch: string | null;
  /** On a detached HEAD, a branch whose tip it is: the row names it instead of nothing. */
  branchAt: string | null;
  /** An unmerged file in it or in a submodule below it; outranks `dirty` (item 3 of 14). */
  conflicted: boolean;
  /** Sparse checkout is on: the size of its set (F-955). */
  sparse: number | null;
}

/** What a row's marks are read from: a list row, a pulse or what the panels show. */
type Marks = Pick<RepoOverview, "dirty" | "ahead" | "behind" | "missing" | "branch"> & {
  conflicted?: boolean;
  branchAt?: string | null;
  sparse?: number | null;
};

export interface RowSyncInput {
  overview: Marks | null;
  /** The panels show it: its row reads the full status they keep fresh. */
  owned: boolean;
  pulse: RepoPulse | undefined;
  fetchFailure: string | undefined;
  remoteAhead?: boolean;
  /** A submodule below this row has a conflict (`conflictedTree`). */
  conflictedBelow?: boolean;
}

/** The repository on screen from its full status; any other from its latest pulse, which
    the watcher and the queue keep fresher than the list's last read. */
export function rowSync(input: RowSyncInput): RowSync {
  const { overview, owned, pulse } = input;
  const unknown = input.fetchFailure ?? null;
  const remoteAhead = input.remoteAhead === true && unknown === null;
  const source = owned && overview ? overview : (pulse ?? overview);
  const below = input.conflictedBelow === true;
  const none = {
    dirty: null,
    ahead: 0,
    behind: 0,
    unknown: null,
    remoteAhead,
    missing: false,
    branch: null,
    branchAt: null,
    conflicted: below,
    sparse: null,
  };
  if (!source) return { ...none, unknown };
  if (source.missing) return { ...none, remoteAhead: false, missing: true };
  return {
    dirty: source.dirty,
    ahead: source.ahead,
    behind: source.behind,
    unknown,
    remoteAhead,
    missing: false,
    branch: source.branch,
    branchAt: source.branchAt ?? null,
    conflicted: source.conflicted === true || below,
    sparse: source.sparse ?? null,
  };
}

function summaryMarks(current: RepoSummary): Marks & { conflicted: boolean; branchAt: string | null } {
  const head = current.head.kind === "branch" ? current.head.name : null;
  const tracked = head === null ? undefined : current.branches.find((b) => b.kind === "local" && b.name === head);
  const { staged, unstaged, untracked, conflicted } = current.status;
  // Detached: a local branch at HEAD first, else a remote-tracking one, as the backend picks;
  // off every branch, the short hash (the backend adds the subject).
  const at = current.head.kind === "detached" ? current.head.oid : null;
  const branchAt =
    at === null
      ? null
      : (current.branches.find((b) => b.kind === "local" && b.oid === at) ??
          current.branches.find((b) => b.kind !== "local" && b.oid === at && !b.name.endsWith("/HEAD")))?.name ??
        shortOid(at);
  return {
    branch: head,
    branchAt,
    ahead: tracked?.ahead ?? 0,
    behind: tracked?.behind ?? 0,
    dirty: staged + unstaged + untracked + conflicted > 0,
    conflicted: conflicted > 0,
    missing: false,
  };
}

/** The list is read again on open, fetch and the like; what the panels show is read after
    every write and every change on disk, so the row on screen takes its marks from that. */
export function freshOverview(
  overview: RepoOverview,
  current: RepoSummary | null,
  statusUnread: { dirty: boolean; conflicted?: boolean } | null = null,
): RepoOverview & { conflicted?: boolean } {
  if (!current || current.repo !== overview.repo) return overview;
  const marks = summaryMarks(current);
  if (statusUnread) {
    marks.dirty = statusUnread.dirty;
    marks.conflicted = statusUnread.conflicted === true;
  }
  // Off every branch the panels know no subject: the list's `abc1234: subject` stands while
  // it names the same commit.
  if (current.head.kind === "detached" && overview.branchAt?.startsWith(`${marks.branchAt}:`)) {
    marks.branchAt = overview.branchAt;
  }
  return { ...overview, ...marks, state: current.state };
}

/** The list row of a repository just opened, until the list is read with it: the changes and
    the sparse set, not read yet, stay as its closed row had them. */
export function openedOverview(opened: RepoSummary, pulse: RepoPulse | undefined): RepoOverview {
  const { repo, name, root, state } = opened;
  const dirty = pulse?.dirty ?? false;
  const known = { branchAt: pulse?.branchAt ?? null, sparse: pulse?.sparse ?? null };
  return freshOverview(
    { repo, name, root, state, branch: null, ahead: 0, behind: 0, dirty, missing: false, ...known },
    opened,
    { dirty, conflicted: pulse?.conflicted },
  );
}

/** What the panels show of their repository, as a pulse: handed to its row when they let
    go of it, until the row's own pulse is read (R-542). */
export function summaryPulse(current: RepoSummary, url: string | undefined): RepoPulse {
  const head = current.head.kind === "branch" ? current.head.name : null;
  const upstream = current.branches.find((b) => b.kind === "local" && b.name === head)?.upstream;
  return { ...summaryMarks(current), tracked: upstream !== null && upstream !== undefined, sparse: null, url };
}

export interface ModuleSyncInput {
  /** What the panels show, when they show this very submodule. */
  shown: RepoSummary | null;
  pulse: RepoPulse | undefined;
  fetchFailure: string | undefined;
  remoteAhead?: boolean;
  conflictedBelow?: boolean;
}

/** A submodule node, read like a list row: from the panels while they show it, from its
    pulse otherwise (R-542). */
export function moduleSync({ shown, ...rest }: ModuleSyncInput): RowSync {
  return rowSync({ ...rest, overview: shown ? summaryMarks(shown) : null, owned: shown !== null });
}

/** The pull arrow: behind the tracking ref, or a server that moved on since the last fetch. */
export function canPull(sync: RowSync): boolean {
  return sync.behind > 0 || sync.remoteAhead;
}

export const UNKNOWN_PULL = "Could not check the remote for new commits.";

export const REMOTE_AHEAD = "The remote has commits not fetched yet. Pull to get them.";

export function syncTooltip(sync: RowSync): string {
  const parts: string[] = [];
  if (sync.conflicted) parts.push(CONFLICTED_REPOSITORY);
  else if (sync.dirty) parts.push(DIRTY_REPOSITORY);
  const track = trackTooltip(sync.ahead, sync.behind);
  if (track) parts.push(track);
  if (sync.remoteAhead && sync.behind === 0) parts.push(REMOTE_AHEAD);
  if (sync.unknown !== null) parts.push(`${UNKNOWN_PULL} ${sync.unknown}`);
  return parts.join("\n");
}
