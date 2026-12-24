import { beforeEach, describe, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "$lib/test-ipc";
import type { RepoId } from "$lib/ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

const { workbench } = await import("./workbench.svelte");
const { repository } = await import("./repository.svelte");
const { commit } = await import("./commit.svelte");
const { diff } = await import("./diff.svelte");
const { errors } = await import("./errors.svelte");
const { issueLinks } = await import("./issue-links.svelte");
const { stashes } = await import("./stashes.svelte");

const A = 1 as RepoId;
const B = 2 as RepoId;
const root = (repo: RepoId) => (repo === A ? "/A" : "/B");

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

it("reports a panel that cannot be read once and still reads the others", async () => {
  answers.set("remotes", () => Promise.reject({ kind: "internal", data: "no remotes" }));
  await workbench.afterMutation();

  expect(report).toHaveBeenCalledTimes(1);
  expect(stashes.entries.map((entry) => entry.oid)).toEqual(["stash of 1"]);
  expect(called("commitTemplate")).toHaveLength(1);
});

describe("a change on disk", () => {
  it("marks the panels behind it until they are read again", async () => {
    workbench.onDiskChange({ repo: A, kind: "refs" });
    expect([...workbench.stale]).toEqual(["refs", "graph"]);
    await vi.waitFor(() => expect(workbench.stale.size).toBe(0), 2_000);
    expect(called("loadCommits")).toHaveLength(1);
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
