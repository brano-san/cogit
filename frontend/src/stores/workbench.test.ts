import { beforeEach, describe, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "$lib/test-ipc";
import type { RepoId, RepoOverview, WorktreeEntry } from "$lib/ipc";
import type { ModuleRow } from "$lib/module-tree";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

const { workbench } = await import("./workbench.svelte");
const { repository } = await import("./repository.svelte");
const { commit } = await import("./commit.svelte");
const { commitReach } = await import("./commit-reach.svelte");
const { diff } = await import("./diff.svelte");
const { diffEdit } = await import("./diff-edit.svelte");
const { errors } = await import("./errors.svelte");
const { issueLinks } = await import("./issue-links.svelte");
const { recovery } = await import("./recovery.svelte");
const { repoList } = await import("./repo-list.svelte");
const { session } = await import("./session.svelte");
const { stashes } = await import("./stashes.svelte");
const { submodules } = await import("./submodules.svelte");
const { worktree } = await import("./worktree.svelte");
const { worktrees } = await import("./worktrees.svelte");

const A = 1 as RepoId;
const B = 2 as RepoId;
/** A worktree and a submodule of A. */
const TREE = 3 as RepoId;
const MODULE = 4 as RepoId;
const roots = new Map([[A, "/A"], [B, "/B"], [TREE, "/A-tree"], [MODULE, "/A/lib"]]);
const root = (repo: RepoId) => roots.get(repo)!;

const state = { status: summary(A, "/A").status, conflicted: [], indexLock: null };
const settled = () => new Promise((resolve) => setTimeout(resolve, 5));

/** The answer to `command` for `repo` waits until the returned function is called. */
function hold(command: string, repo: RepoId): () => void {
  const answer = answers.get(command);
  let release = () => {};
  const until = new Promise<void>((resolve) => (release = resolve));
  answers.set(command, async (...args) => {
    if (args[0] === repo) await until;
    return answer?.(...args);
  });
  return release;
}

const report = vi.spyOn(errors, "report").mockImplementation(() => {});

beforeEach(async () => {
  await settled();
  calls.length = 0;
  answers.clear();
  report.mockClear();
  // Every row names its repository, so a row left behind shows.
  answers.set("repoRefs", (repo) => summary(repo, root(repo)));
  answers.set("workingState", () => state);
  answers.set("worktreeFiles", (repo) => ({ staged: [], unstaged: [{ path: `file of ${repo}` }], state }));
  answers.set("stashes", (repo) => [{ index: 0, oid: `stash of ${repo}`, message: "", timestamp: 0 }]);
  answers.set("remotes", () => []);
  answers.set("listSubmodules", () => []);
  answers.set("unpushedCommits", () => []);
  answers.set("loadCommits", (_repo, _query, channel) => {
    channel.onmessage({ generation: 1, total: 0, isLast: true, base: null, kept: 0, workingTree: null });
    return [];
  });
  commit.clear();
  diff.clear();
  repository.adopt(summary(A, "/A"));
});

describe("a change made in a repository the panels have left", () => {
  it("leaves the selection and the diff of the one on screen alone", async () => {
    repository.adopt(summary(B, "/B"));
    await commit.select(B, "b1");
    diff.path = "b.txt";
    calls.length = 0;

    await workbench.afterRefChange(A);
    await workbench.afterFetch(A);

    expect([commit.oid, diff.path]).toEqual(["b1", "b.txt"]);
    expect(calls).toEqual([]);
  });

  it("reads nothing more once they leave during its status read", async () => {
    const release = hold("workingState", A);
    const refresh = workbench.afterMutation();
    repository.adopt(summary(B, "/B"));
    release();
    await refresh;

    for (const read of ["stashes", "remotes", "flowStatus", "lostCommits"]) expect(called(read)).toEqual([]);
  });

  it.each([
    ["the refs of a ref change", "repoRefs", () => workbench.afterRefChange(A)],
    ["the file list of a ref change", "worktreeFiles", () => workbench.afterRefChange(A)],
    ["the refs of a fetch", "repoRefs", () => workbench.afterFetch(A)],
    ["the status of a fetch", "workingState", () => workbench.afterFetch(A)],
  ])("reads nothing of the next one once they leave during %s", async (_during, command, refresh) => {
    const release = hold(command, A);
    const refreshed = refresh();
    await vi.waitFor(() => expect(called(command)).toHaveLength(1));
    repository.adopt(summary(B, "/B"));
    calls.length = 0;
    release();
    await refreshed;
    await settled();

    expect(calls).toEqual([]);
  });
});

describe("after a ref changed", () => {
  it("lets go of the selected commit and walks the history once, before the file list", async () => {
    await commit.select(A, "a1");
    calls.length = 0;
    await workbench.afterRefChange(A);

    expect(commit.oid).toBeNull();
    const order = calls.map(([name]) => name as string);
    expect(order.filter((name) => name === "loadCommits")).toHaveLength(1);
    expect(order.indexOf("repoRefs")).toBeLessThan(order.indexOf("loadCommits"));
    expect(order.indexOf("loadCommits")).toBeLessThan(order.indexOf("worktreeFiles"));
    // The file list carried the counters.
    expect(order).not.toContain("workingState");
  });

  it("keeps the selected commit when it was a fetch", async () => {
    await commit.select(A, "a1");
    await workbench.afterFetch(A);

    expect(commit.oid).toBe("a1");
    expect(called("loadCommits")).toHaveLength(1);
  });
});

describe("after a commit", () => {
  const order = () => calls.map(([name]) => name).filter((name) => ["repoRefs", "worktreeFiles", "stashes", "loadCommits"].includes(name as string));

  it("made here, does not read the file list a second time", async () => {
    await workbench.afterCommit(A, state as never);
    expect(order()).toEqual(["repoRefs", "stashes", "loadCommits"]);
  });

  it("made in the Commit window, reads the list that still holds the staged files", async () => {
    await workbench.afterCommit(A);
    expect(order()).toEqual(["repoRefs", "worktreeFiles", "stashes", "loadCommits"]);
  });
});

describe("the counters a commit answered with", () => {
  const counted = (staged: number) => ({ ...state, status: { ...state.status, staged } });

  it("do not go to the repository opened while the refs are read", async () => {
    const release = hold("repoRefs", A);
    const refreshed = workbench.afterCommit(A, counted(0) as never);
    const next = summary(B, "/B");
    repository.adopt({ ...next, status: { ...next.status, staged: 7 } });
    calls.length = 0;
    release();
    await refreshed;
    await settled();

    expect(repository.current?.status.staged).toBe(7);
    expect(calls).toEqual([]);
  });

  it("do not undo those of a file staged while the refs are read", async () => {
    const release = hold("repoRefs", A);
    const refreshed = workbench.afterCommit(A, counted(0) as never);
    repository.applyState(A, counted(3) as never);
    release();
    await refreshed;

    expect(repository.current?.status.staged).toBe(3);
  });
});

it("does not draw the rebase steps of one repository over the next", () => {
  workbench.progress = { done: [], todo: [] } as never;
  repository.adopt(summary(B, "/B"));
  expect(workbench.progress).toBeNull();
});

// The menu of the Working Tree row names the repository it was opened over.
it.each(["mutate", "mutateIndex"] as const)("%s works in the repository it is given, not the one on screen", async (name) => {
  repository.adopt(summary(B, "/B"));
  calls.length = 0;
  const step = vi.fn(async () => null);
  await workbench[name](step, ["a.txt"], true, A);

  expect(step.mock.calls).toEqual([[A]]);
  expect(calls).toEqual([]);
});

describe("Apply Patch", () => {
  const paused = () => answers.set("repoRefs", () => ({ ...summary(A, "/A"), state: { kind: "applyingPatches" } }));

  // The watcher is quiet right after Cogit's own writes: Branches and the graph kept the old tip.
  it("reads the refs and the graph again when it commits", async () => {
    expect(await workbench.applyPatch(A, "From a1", "mailbox")).toBe(true);

    expect(called("applyPatch")).toEqual([[A, "From a1", "mailbox"]]);
    for (const read of ["repoRefs", "loadCommits", "worktreeFiles"]) expect(called(read), read).toHaveLength(1);
  });

  // No conflict is counted when `am` stops, so neither the banner nor the dialog knew.
  it("knows the patches that stopped half way are in the repository", async () => {
    answers.set("applyPatch", () => Promise.reject({ kind: "internal", data: "patch does not apply" }));
    paused();
    expect(await workbench.applyPatch(A, "From a1", "mailbox")).toBe(true);

    expect(repository.current?.state.kind).toBe("applyingPatches");
    expect(report).toHaveBeenCalledTimes(1);
  });

  it("answers false when git refused it", async () => {
    answers.set("applyPatch", () => Promise.reject({ kind: "internal", data: "patch does not apply" }));
    for (const mode of ["mailbox", "index", "workTree"] as const) expect(await workbench.applyPatch(A, "x", mode), mode).toBe(false);
  });

  it("knows a patch that left conflicts is in the working tree", async () => {
    answers.set("applyPatch", () => Promise.reject({ kind: "internal", data: "with conflicts" }));
    answers.set("worktreeFiles", () => ({ staged: [], unstaged: [], state: { ...state, status: { ...state.status, conflicted: 1 } } }));
    expect(await workbench.applyPatch(A, "diff", "index")).toBe(true);
  });

  it("moves no ref in the other modes", async () => {
    expect(await workbench.applyPatch(A, "diff", "index")).toBe(true);
    expect(called("worktreeFiles")).toHaveLength(1);
    expect(called("loadCommits")).toEqual([]);
  });
});

it("reports a panel that cannot be read once and still reads the others", async () => {
  answers.set("remotes", () => Promise.reject({ kind: "internal", data: "no remotes" }));
  await workbench.afterMutation();

  expect(report).toHaveBeenCalledTimes(1);
  expect(stashes.entries.map((entry) => entry.oid)).toEqual(["stash of 1"]);
  expect(called("commitTemplate")).toHaveLength(1);
});

describe("what the palette knows of the selected commit", () => {
  const refsNow = (change: object) => answers.set("repoRefs", () => ({ ...summary(A, "/A"), ...change }));

  beforeEach(async () => {
    answers.set("isAncestor", () => false);
    answers.set("protectingRefs", () => ["origin/main"]);
    await commitReach.learn(A, "a1");
    expect([commitReach.onHead("a1"), commitReach.protectedBy("a1")]).toEqual([false, ["origin/main"]]);
  });

  it.each([
    ["a checkout", () => workbench.afterRefChange(A)],
    ["a commit in the Commit window", () => workbench.afterCommit(A)],
    ["a checkout in a terminal", async () => {
      workbench.onDiskChange({ repo: A, kind: "head" });
      await vi.waitFor(() => expect(workbench.stale.size).toBe(0), 2_000);
    }],
  ])("is asked again after %s", async (_what, change) => {
    refsNow({ head: { kind: "branch", name: "feature", oid: "b1" } });
    await change();
    expect([commitReach.onHead("a1"), commitReach.protectedBy("a1")]).toEqual([true, []]);
  });

  it("is asked again after a fetch moved a remote branch", async () => {
    refsNow({ branches: [{ ...summary(A, "/A").branches[0], name: "origin/main", kind: "remote", oid: "b1" }] });
    await workbench.afterFetch(A);
    expect(commitReach.protectedBy("a1")).toEqual([]);
  });

  // `cogit.protectedBranches` is a key of it.
  it("is asked again after the config changed on disk", async () => {
    workbench.onDiskChange({ repo: A, kind: "config" });
    await vi.waitFor(() => expect(commitReach.protectedBy("a1")).toEqual([]), 2_000);
  });

  it("does not go to the next repository, nor come back with this one", () => {
    repository.keep();
    repository.adopt(summary(B, "/B"));
    expect(commitReach.protectedBy("a1")).toEqual([]);
    repository.switchTo("/A");
    expect(commitReach.protectedBy("a1")).toEqual([]);
  });
});

describe("a change on disk", () => {
  it("marks the panels behind it until they are read again", async () => {
    workbench.onDiskChange({ repo: A, kind: "refs" });
    expect([...workbench.stale]).toEqual(["refs", "graph"]);
    await vi.waitFor(() => expect(workbench.stale.size).toBe(0), 2_000);
    expect(called("loadCommits")).toHaveLength(1);
  });

  it("lets costly counts of other worktrees be reused, but not when the user asked", async () => {
    calls.length = 0;
    workbench.onDiskChange({ repo: A, kind: "refs" });
    await vi.waitFor(() => expect(called("worktrees")).toEqual([[A, true]]), 2_000);
    await settled();

    calls.length = 0;
    workbench.refreshAll();
    await vi.waitFor(() => expect(called("worktrees")).toEqual([[A, false]]), 2_000);
  });

  it("left half way, it does not clear the marks of the next repository", async () => {
    const release = hold("repoRefs", A);
    workbench.onDiskChange({ repo: A, kind: "refs" });
    await vi.waitFor(() => expect(called("repoRefs")).toHaveLength(1), 2_000);

    repository.adopt(summary(B, "/B"));
    expect(workbench.stale.size).toBe(0);
    workbench.onDiskChange({ repo: B, kind: "stash" });
    release();
    await settled();

    expect([...workbench.stale]).toEqual(["refs"]);
    await vi.waitFor(() => expect(workbench.stale.size).toBe(0), 2_000);
  });

  it("in a repository that is not on screen marks nothing", () => {
    workbench.onDiskChange({ repo: B, kind: "refs" });
    expect(workbench.stale.size).toBe(0);
  });
});

describe("a repository's own settings", () => {
  const tracker = (repo: RepoId) => ({
    origin: "config", url: `https://tracker-of-${repo}/%BUGID%`, logRegex: "#(\\d+)", message: null,
  });

  it("do not stay for the next one", async () => {
    answers.set("commitTemplate", () => "Template of A");
    answers.set("issueTrackers", (repo) => [tracker(repo)]);
    await workbench.afterMutation();
    await workbench.loadPrefixRule();
    expect(workbench.template).toBe("Template of A");
    expect(issueLinks.rule?.url).toBe("https://tracker-of-1/%BUGID%");

    repository.adopt(summary(B, "/B"));
    expect(workbench.template).toBeNull();
    expect(issueLinks.rule).toBeNull();
  });

  it("read too late do not turn the next one's issue links into its own", async () => {
    answers.set("issueTrackers", (repo) => [tracker(repo)]);
    const release = hold("repoSettings", A);
    const late = workbench.loadPrefixRule();
    repository.adopt(summary(B, "/B"));
    await workbench.loadPrefixRule();
    release();
    await late;

    expect(issueLinks.rule?.url).toBe("https://tracker-of-2/%BUGID%");
  });
});

describe("going to another repository", () => {
  const listed = (repo: RepoId) => ({ repo, root: root(repo), name: root(repo) }) as RepoOverview;
  const row = { key: "lib", path: "lib", parent: "", depth: 0, expanded: false, module: { path: "lib", state: "clean" } } as unknown as ModuleRow;
  const tree = { path: "/A-tree", missing: false, isCurrent: false } as WorktreeEntry;
  const rows = () => [...worktree.unstaged.map((file) => file.path), ...stashes.entries.map((entry) => entry.oid), ...worktrees.entries.map((entry) => entry.path)];

  beforeEach(async () => {
    repository.close();
    submodules.clear();
    worktrees.clear();
    worktrees.ownerRoot = null;
    for (const each of roots.values()) repository.forget(each);
    let open = [listed(A), listed(B)];
    answers.set("repositories", () => open);
    answers.set("closeRepository", (repo) => (open = open.filter((entry) => entry.repo !== repo)));
    answers.set("openRepository", (path) => summary([...roots].find(([, at]) => at === path)![0], path));
    answers.set("openWorktree", () => summary(TREE, "/A-tree"));
    answers.set("openSubmodule", () => summary(MODULE, "/A/lib"));
    answers.set("worktrees", (repo) => [{ path: `worktree of ${repo}` }]);
    answers.set("listSubmodules", (repo) => (repo === A ? [row.module] : []));
    await workbench.activate("/A");
    await commit.select(A, "a1");
    diff.path = "a.txt";
    await settled();
    calls.length = 0;
  });

  it("leaves none of the last one's rows", async () => {
    expect(rows()).toEqual(["file of 1", "stash of 1", "worktree of 1"]);
    // B's own rows are still on their way: whatever shows now is left over.
    const releases = ["worktreeFiles", "stashes", "worktrees"].map((command) => hold(command, B));
    const opening = workbench.activate("/B");
    await vi.waitFor(() => expect(called("worktrees")).toEqual([[B, false]]));
    expect(rows()).toEqual([]);
    expect([commit.oid, diff.path]).toEqual([null, null]);

    for (const release of releases) release();
    expect(await opening).toBe("/B");
    await settled();
    expect(rows()).toEqual(["file of 2", "stash of 2", "worktree of 2"]);
  });

  it("reads nothing when it is the one on screen", async () => {
    expect(await workbench.selectRepository(listed(A))).toBe("/A");
    expect(calls).toEqual([]);
    expect(commit.oid).toBe("a1");
  });

  it("changes nothing when the edit in the diff keeps the user there", async () => {
    const edit = [vi.spyOn(diffEdit, "active", "get").mockReturnValue(true), vi.spyOn(diffEdit, "leave").mockResolvedValue(false)];
    try {
      expect(await workbench.activate("/B")).toBeNull();
      await workbench.openWorktreeRow(tree);
      await workbench.openModule(row);
      expect(await workbench.closeListed({ kind: "repository", root: "/A", overview: listed(A) })).toBe(false);
    } finally {
      for (const spy of edit) spy.mockRestore();
    }
    expect(repository.current?.root).toBe("/A");
    expect([commit.oid, diff.path, submodules.open]).toEqual(["a1", "a.txt", null]);
    expect(rows()).toEqual(["file of 1", "stash of 1", "worktree of 1"]);
  });

  it("wins over a submodule or a worktree asked for before it", async () => {
    const releases = [hold("openSubmodule", A), hold("openWorktree", A)];
    const module = workbench.openModule(row);
    const other = workbench.openWorktreeRow(tree);
    await workbench.activate("/B");
    for (const release of releases) release();
    await Promise.all([module, other]);

    expect(repository.current?.root).toBe("/B");
    expect([submodules.open, submodules.ownerRoot, worktrees.ownerRoot]).toEqual([null, "/B", null]);
  });

  it.each([
    ["a repository", B, () => workbench.activate("/B")],
    ["a submodule", MODULE, () => workbench.openModule(row)],
    ["a worktree", TREE, () => workbench.openWorktreeRow(tree)],
  ])("looks for the lost commits of %s only once its history is walked", async (_what, repo, open) => {
    const release = hold("loadCommits", repo);
    await open();
    await settled();
    expect(called("loadCommits").at(-1)?.[0]).toBe(repo);
    expect(called("lostCommits")).toEqual([]);

    release();
    await vi.waitFor(() => expect(called("lostCommits").map(([asked]) => asked)).toEqual([repo]));
  });

  it("waits for the history of one it comes back to as well", async () => {
    await workbench.activate("/B");
    await settled();
    calls.length = 0;
    const release = hold("loadCommits", A);
    await workbench.activate("/A");
    await settled();
    expect(called("openRepository")).toEqual([]);
    expect(called("lostCommits")).toEqual([]);

    release();
    await vi.waitFor(() => expect(called("lostCommits").map(([asked]) => asked)).toEqual([A]));
  });

  it("does not look for the lost commits of one left before its history was walked", async () => {
    answers.set("lostCommits", (repo, channel) => channel.onmessage([{ oid: `lost in ${repo}` }]));
    await workbench.activate("/B");
    const release = hold("loadCommits", A);
    // Its open ends without waiting for the walk.
    await workbench.activate("/A");
    await workbench.activate("/B");
    await settled();
    release();
    await settled();

    expect(repository.current?.root).toBe("/B");
    expect(recovery.lost.map((row) => row.oid)).toEqual(["lost in 2"]);
  });

  it("shows a submodule without giving up the tree it was clicked in, and comes back", async () => {
    await workbench.openModule(row);
    expect(repository.current?.root).toBe("/A/lib");
    expect([submodules.open, submodules.ownerRoot]).toEqual(["lib", "/A"]);
    expect(workbench.activeTabRoot).toBe("/A");

    calls.length = 0;
    await workbench.closeCurrent();
    expect(repository.current?.root).toBe("/A");
    expect(submodules.open).toBeNull();
    // Kept when it was left, so it is checked, not opened again.
    expect(called("openRepository")).toEqual([]);
  });

  it("goes straight to the next tab when the one on screen closes", async () => {
    await workbench.activate("/B");
    await workbench.activate("/A");
    await settled();
    const release = hold("closeRepository", A);
    const seen: string[] = [];
    const leave = repository.onLeave(() => seen.push(repository.phase.kind));

    const closing = workbench.closeTabs("/A", "this");
    await vi.waitFor(() => expect(repository.current?.root).toBe("/B"));
    // The backend still holds A: neither a list read now nor the tabs may show it.
    await repository.refreshList();
    expect(session.repositories).toEqual(["/B"]);
    expect(repository.openRepos.map((entry) => entry.root)).toEqual(["/B"]);
    release();
    await closing;
    leave();

    expect(seen).toEqual(["open"]);
    expect(called("closeRepository")).toEqual([[A]]);
    expect(repository.current?.root).toBe("/B");
  });

  it("leaves nothing of a closed repository when the next one cannot open", async () => {
    repoList.closed("/B");
    session.remember(["/A"], ["/B"]);
    session.opened("/B");
    answers.set("openRepository", () => Promise.reject({ kind: "internal", data: "gone" }));

    await workbench.closeTabs("/A", "this");

    expect(called("closeRepository")).toEqual([[A]]);
    expect(repository.current).toBeNull();
    expect(repository.phase.kind).toBe("failed");
    expect(rows()).toEqual([]);
  });

  it("empties the panels when the repository of the worktree on screen is closed", async () => {
    await workbench.openWorktreeRow(tree);
    expect([repository.current?.root, worktrees.ownerRoot]).toEqual(["/A-tree", "/A"]);
    answers.set("openRepository", () => Promise.reject({ kind: "internal", data: "gone" }));

    expect(await workbench.closeListed({ kind: "repository", root: "/A", overview: listed(A) })).toBe(true);
    expect(called("closeRepository")).toEqual([[A]]);
    expect(repository.current).toBeNull();
    expect([submodules.owner, worktrees.ownerRoot]).toEqual([null, null]);
    expect(rows()).toEqual([]);
  });
});
