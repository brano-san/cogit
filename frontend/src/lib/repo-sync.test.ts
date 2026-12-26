import { describe, expect, it } from "vitest";
import {
  canPull,
  freshOverview,
  moduleSync,
  REMOTE_AHEAD,
  rowSync,
  summaryPulse,
  syncTooltip,
  UNKNOWN_PULL,
} from "./repo-sync";
import { CONFLICTED_REPOSITORY } from "./repo-labels";
import type { Branch, RepoOverview, RepoSummary } from "$lib/ipc";
import type { RepoPulse } from "$lib/ipc/bindings";

const overview = (over: Partial<RepoOverview> = {}): RepoOverview => ({
  repo: 1 as never,
  name: "a",
  root: "/a",
  branch: "main",
  branchAt: null,
  ahead: 1,
  behind: 0,
  dirty: true,
  missing: false,
  state: { kind: "clean" } as never,
  sparse: null,
  ...over,
});

const pulse = (over: Partial<RepoPulse> = {}): RepoPulse => ({
  missing: false,
  branch: "main",
  branchAt: null,
  tracked: true,
  ahead: 0,
  behind: 3,
  dirty: false,
  conflicted: false,
  sparse: null,
  ...over,
});

describe("the marks of a repository row", () => {
  it("reads the repository on screen from its full status", () => {
    const sync = rowSync({ overview: overview(), owned: true, pulse: pulse(), fetchFailure: undefined });
    expect(sync).toMatchObject({ dirty: true, ahead: 1, behind: 0 });
  });

  it("carries the size of a sparse checkout's set, from the list or the pulse", () => {
    expect(rowSync({ overview: overview({ sparse: 2 }), owned: true, pulse: pulse(), fetchFailure: undefined }).sparse).toBe(2);
    expect(rowSync({ overview: null, owned: false, pulse: pulse({ sparse: 0 }), fetchFailure: undefined }).sparse).toBe(0);
    expect(rowSync({ overview: null, owned: false, pulse: pulse(), fetchFailure: undefined }).sparse).toBeNull();
  });

  it("reads any other from its pulse, which is fresher than the list", () => {
    const sync = rowSync({ overview: overview(), owned: false, pulse: pulse(), fetchFailure: undefined });
    expect(sync).toMatchObject({ dirty: false, ahead: 0, behind: 3 });
  });

  it("claims nothing about a closed row not read yet", () => {
    expect(rowSync({ overview: null, owned: false, pulse: undefined, fetchFailure: undefined })).toEqual({
      dirty: null,
      ahead: 0,
      behind: 0,
      unknown: null,
      remoteAhead: false,
      missing: false,
      branch: null,
      branchAt: null,
      conflicted: false,
      sparse: null,
    });
  });

  // After `git switch other` in a repository the panels do not show, the row kept the old
  // branch beside the new branch's arrows; a closed row named none at all.
  it("names the branch its pulse read, closed rows included", () => {
    const other = pulse({ branch: "other" });
    expect(rowSync({ overview: overview(), owned: false, pulse: other, fetchFailure: undefined }).branch).toBe("other");
    expect(rowSync({ overview: null, owned: false, pulse: other, fetchFailure: undefined }).branch).toBe("other");
    expect(rowSync({ overview: overview(), owned: true, pulse: other, fetchFailure: undefined }).branch).toBe("main");
  });

  it("offers a pull when the server moved on though the tracking ref is level", () => {
    const sync = rowSync({
      overview: null,
      owned: false,
      pulse: pulse({ behind: 0 }),
      fetchFailure: undefined,
      remoteAhead: true,
    });
    expect(canPull(sync)).toBe(true);
    expect(syncTooltip(sync)).toContain(REMOTE_AHEAD);
  });

  it("claims no pull from a probe that failed", () => {
    const sync = rowSync({
      overview: null,
      owned: false,
      pulse: pulse({ behind: 0 }),
      fetchFailure: "The server did not answer.",
      remoteAhead: true,
    });
    expect(canPull(sync)).toBe(false);
    expect(sync.unknown).toBe("The server did not answer.");
  });

  it("says a closed row's folder is gone", () => {
    const sync = rowSync({
      overview: null,
      owned: false,
      pulse: pulse({ missing: true }),
      fetchFailure: undefined,
    });
    expect(sync.missing).toBe(true);
    expect(sync.dirty).toBeNull();
  });

  it("marks pull as unknown after a failed fetch, and says so in the tooltip", () => {
    const sync = rowSync({ overview: null, owned: false, pulse: pulse(), fetchFailure: "The server did not answer." });
    expect(sync.unknown).toBe("The server did not answer.");
    expect(syncTooltip(sync)).toContain(`${UNKNOWN_PULL} The server did not answer.`);
  });

  it("has no tooltip for a clean row in step with its upstream", () => {
    const sync = rowSync({ overview: null, owned: false, pulse: pulse({ behind: 0 }), fetchFailure: undefined });
    expect(syncTooltip(sync)).toBe("");
  });
});

describe("conflicts on a row", () => {
  it("reads one off screen from its pulse", () => {
    const sync = rowSync({ overview: null, owned: false, pulse: pulse({ dirty: true, conflicted: true }), fetchFailure: undefined });
    expect(sync.conflicted).toBe(true);
  });

  it("claims none for a row not read yet", () => {
    expect(rowSync({ overview: null, owned: false, pulse: undefined, fetchFailure: undefined }).conflicted).toBe(false);
  });

  it("takes one from a submodule below, even when the row itself has none", () => {
    const sync = rowSync({ overview: null, owned: false, pulse: pulse(), fetchFailure: undefined, conflictedBelow: true });
    expect(sync.conflicted).toBe(true);
  });

  it("reads the row on screen from the status the panels keep fresh, and clears it on resolving", () => {
    const status = (conflicted: number) =>
      ({
        repo: 1,
        head: { kind: "branch", name: "main", oid: "a".repeat(40) },
        branches: [],
        status: { staged: 0, unstaged: 0, untracked: 0, conflicted },
        state: { kind: "clean" },
      }) as unknown as RepoSummary;
    const base = overview({ repo: 1 as never });
    const conflicted = freshOverview(base, status(2));
    expect(rowSync({ overview: conflicted, owned: true, pulse: undefined, fetchFailure: undefined }).conflicted).toBe(true);
    const resolved = freshOverview(base, status(0));
    expect(rowSync({ overview: resolved, owned: true, pulse: undefined, fetchFailure: undefined }).conflicted).toBe(false);
  });

  it("outranks Modified: no changes tooltip, only the conflict", () => {
    const sync = rowSync({ overview: null, owned: false, pulse: pulse({ behind: 0, dirty: true, conflicted: true }), fetchFailure: undefined });
    expect(syncTooltip(sync)).toBe(CONFLICTED_REPOSITORY);
  });
});

describe("the row of the repository on screen", () => {
  const local = (name: string, over: Partial<Branch> = {}): Branch => ({
    name,
    fullName: `refs/heads/${name}`,
    kind: "local",
    oid: "a".repeat(40),
    isHead: false,
    upstream: `origin/${name}`, pushRemote: null, pushTarget: null,
    ahead: 0,
    behind: 0,
    ...over,
  });
  const summary = (over: Partial<RepoSummary> = {}): RepoSummary =>
    ({
      repo: 1,
      root: "/a",
      name: "a",
      isBare: false,
      head: { kind: "branch", name: "main", oid: "a".repeat(40) },
      branches: [local("main")],
      tags: [],
      status: { staged: 0, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
      state: { kind: "clean" },
      indexLock: null,
      tagGroupSeparator: "/",
      ...over,
    }) as RepoSummary;
  const opened = overview({ dirty: false, ahead: 0, behind: 0, branch: "main" });

  // The list is read again on open, fetch and the like, not after a commit, a checkout or
  // an edit on disk: the marks of the active row froze at the moment it was opened.
  it("takes the changes, the branch and its ahead and behind from the panels' status", () => {
    const now = summary({
      head: { kind: "branch", name: "feature", oid: "b".repeat(40) },
      branches: [local("main"), local("feature", { isHead: true, ahead: 2, behind: 1 })],
      status: { staged: 0, unstaged: 1, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
      state: { kind: "merging" },
    });
    expect(freshOverview(opened, now)).toMatchObject({
      branch: "feature",
      ahead: 2,
      behind: 1,
      dirty: true,
      state: { kind: "merging" },
    });
  });

  it("says a detached HEAD has no branch and nothing to push", () => {
    const now = summary({ head: { kind: "detached", oid: "c".repeat(40) } });
    expect(freshOverview(overview({ branch: "main", ahead: 3 }), now)).toMatchObject({
      branch: null,
      ahead: 0,
      behind: 0,
    });
  });

  it("keeps the changes it had while the opened repository's status is still being read", () => {
    const unread = summary();
    const kept = freshOverview(opened, unread, { dirty: true, conflicted: false });
    expect(rowSync({ overview: kept, owned: true, pulse: undefined, fetchFailure: undefined }).dirty).toBe(true);
  });

  it("leaves another repository's row as the list read it", () => {
    const other = overview({ repo: 7 as never });
    expect(freshOverview(other, summary())).toBe(other);
    expect(freshOverview(other, null)).toBe(other);
  });
});

// Submodule rows had no dot and no arrows at all (item 10 of 25.09).
describe("the marks of a submodule node", () => {
  const shown = {
    repo: 9,
    root: "/a/vendor/lib",
    name: "lib",
    isBare: false,
    head: { kind: "branch", name: "dev", oid: "a".repeat(40) },
    branches: [
      {
        name: "dev",
        fullName: "refs/heads/dev",
        kind: "local",
        oid: "a".repeat(40),
        isHead: true,
        upstream: "origin/dev",
        ahead: 2,
        behind: 0,
      },
    ],
    tags: [],
    status: { staged: 0, unstaged: 0, untracked: 1, conflicted: 0, dirtySubmodules: 0 },
    state: { kind: "clean" },
    indexLock: null,
    tagGroupSeparator: "/",
  } as unknown as RepoSummary;

  it("reads one off screen from its pulse", () => {
    const sync = moduleSync({ shown: null, pulse: pulse({ dirty: true, ahead: 1 }), fetchFailure: undefined });
    expect(sync).toMatchObject({ dirty: true, ahead: 1, behind: 3 });
  });

  it("reads the one the panels show from what they keep fresh, not from a stale pulse", () => {
    const sync = moduleSync({ shown, pulse: pulse({ dirty: false }), fetchFailure: undefined });
    expect(sync).toMatchObject({ dirty: true, ahead: 2, behind: 0, branch: "dev" });
  });

  it("claims nothing before its first pulse", () => {
    expect(moduleSync({ shown: null, pulse: undefined, fetchFailure: undefined }).dirty).toBeNull();
  });

  it("keeps what the background check said of it", () => {
    const sync = moduleSync({ shown: null, pulse: pulse({ behind: 0 }), fetchFailure: undefined, remoteAhead: true });
    expect(canPull(sync)).toBe(true);
    expect(moduleSync({ shown: null, pulse: pulse(), fetchFailure: "The server did not answer." }).unknown).toBe("The server did not answer.");
  });
});

describe("the marks the panels hand to a row they let go of", () => {
  it("are those of the summary they showed, upstream included", () => {
    const now = {
      repo: 3,
      root: "/a",
      name: "a",
      isBare: false,
      head: { kind: "branch", name: "dev", oid: "a".repeat(40) },
      branches: [
        { name: "dev", fullName: "refs/heads/dev", kind: "local", oid: "a".repeat(40), isHead: true, upstream: "origin/dev", pushRemote: null, pushTarget: null, ahead: 0, behind: 2 },
      ],
      tags: [],
      status: { staged: 1, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
      state: { kind: "clean" },
      indexLock: null,
      tagGroupSeparator: "/",
    } as unknown as RepoSummary;
    expect(summaryPulse(now, "https://example.org/a.git")).toEqual({ missing: false, branch: "dev", branchAt: null, tracked: true, ahead: 0, behind: 2, dirty: true, conflicted: false, sparse: null, url: "https://example.org/a.git" });
  });
});

describe("a detached HEAD off every branch", () => {
  const oid = "abcdef1234567890abcdef1234567890abcdef12";
  const detached = {
    repo: 1,
    head: { kind: "detached", oid },
    branches: [],
    status: { staged: 0, unstaged: 0, untracked: 0, conflicted: 0 },
    state: { kind: "clean" },
  } as unknown as RepoSummary;

  it("keeps the commit the list read for the row on screen: hash and subject", () => {
    const base = overview({ repo: 1 as never, branchAt: "abcdef1: Step 3" });
    expect(freshOverview(base, detached).branchAt).toBe("abcdef1: Step 3");
  });

  it("falls back to the bare hash when the list read another commit", () => {
    const base = overview({ repo: 1 as never, branchAt: "1111111: older" });
    expect(freshOverview(base, detached).branchAt).toBe("abcdef1");
  });
});
