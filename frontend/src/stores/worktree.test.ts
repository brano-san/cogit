import { beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({
  stageAll: vi.fn(async () => {}),
  stageSnapshot: vi.fn(async () => {}),
  worktreeFiles: vi.fn(async () => ({
    staged: [],
    unstaged: [
      { path: "a.txt", oldPath: null, status: "modified", mode: "plain", modeChange: null, similarity: null },
      { path: "b.txt", oldPath: null, status: "untracked", mode: "plain", modeChange: null, similarity: null },
    ],
  })),
}));

vi.mock("$lib/ipc", () => ({
  ...ipc,
  createCommit: vi.fn(async () => ""),
  discardPaths: vi.fn(async () => {}),
  unstagePaths: vi.fn(async () => {}),
  toCogitError: (err: unknown) => err,
}));

const { worktree } = await import("./worktree.svelte");
const REPO = 1 as never;

beforeEach(async () => {
  worktree.clear();
  await worktree.load(REPO);
  vi.clearAllMocks();
});

describe("staging from the Unstaged list", () => {
  it("stages every row with one git add --all, no path list", async () => {
    await worktree.stage(REPO, ["b.txt", "a.txt"], false);

    expect(ipc.stageAll).toHaveBeenCalledWith(REPO, 2);
    expect(ipc.stageSnapshot).not.toHaveBeenCalled();
  });

  it("stages a part by its paths", async () => {
    await worktree.stage(REPO, ["a.txt"]);

    expect(ipc.stageSnapshot).toHaveBeenCalledWith(REPO, ["a.txt"]);
    expect(ipc.stageAll).not.toHaveBeenCalled();
  });

  it("reads the list back either way", async () => {
    await worktree.stage(REPO, ["a.txt", "b.txt"]);

    expect(ipc.worktreeFiles).toHaveBeenCalledTimes(1);
  });
});

// A pre-commit hook's refusal, or a failed stage, came out as "Could not read the working
// tree", and the step counted as done; a failed read after a real commit counted as a
// failed commit, so the box kept the message and a retry committed twice.
describe("a write and the read after it", () => {
  it("hands a refused write to the caller and keeps the read error clear", async () => {
    ipc.stageSnapshot.mockRejectedValueOnce(new Error("index.lock exists"));

    await expect(worktree.stage(REPO, ["a.txt"])).rejects.toThrow("index.lock exists");

    expect(worktree.error).toBeNull();
  });

  // `git add` with an ignored path among them stages the rest and exits 1; the watcher is
  // quiet for our own write, so the list kept showing them unstaged.
  it("reads the list back after a refused write too", async () => {
    ipc.stageSnapshot.mockRejectedValueOnce(new Error("The following paths are ignored"));

    await expect(worktree.stage(REPO, ["a.txt"])).rejects.toThrow("ignored");

    expect(ipc.worktreeFiles).toHaveBeenCalledTimes(1);
  });

  it("does not call a commit failed when only the read after it failed", async () => {
    ipc.worktreeFiles.mockRejectedValueOnce(new Error("cannot read"));

    await expect(worktree.commit(REPO, "message", false, false)).resolves.toBeNull();

    expect(worktree.error).not.toBeNull();
  });
});

// The commit read the list back and dropped the counters that came with it, so the status
// was walked a second time (R-316).
it("hands on the counters read after a commit", async () => {
  const state = { conflicted: [] };
  ipc.worktreeFiles.mockResolvedValueOnce({ staged: [], unstaged: [], state } as never);

  await expect(worktree.commit(REPO, "message", false, false)).resolves.toBe(state);
  expect(ipc.worktreeFiles).toHaveBeenCalledTimes(1);
});

describe("the file list of a repository left", () => {
  const OTHER = 2 as never;
  const entry = (path: string) => ({ path, oldPath: null, status: "modified", mode: "plain", modeChange: null, similarity: null });

  it("comes back at once when the panels show it again", () => {
    worktree.clear();
    expect(worktree.restore(REPO)).toBe(true);
    expect(worktree.unstaged.map((file) => file.path)).toEqual(["a.txt", "b.txt"]);
    expect(worktree.loaded).toBe(true);
  });

  it("is nothing for a repository never read", () => {
    worktree.clear();
    expect(worktree.restore(OTHER)).toBe(false);
    expect(worktree.loaded).toBe(false);
  });

  it("is not kept past 5000 files", async () => {
    ipc.worktreeFiles.mockResolvedValueOnce({
      staged: [],
      unstaged: Array.from({ length: 5_001 }, (_, at) => entry(`f${at}`)),
    } as never);
    await worktree.load(REPO);
    worktree.clear();
    expect(worktree.restore(REPO)).toBe(false);
  });

  it("does not take an answer for the repository left", async () => {
    let answer: (files: unknown) => void = () => {};
    ipc.worktreeFiles.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)) as never);
    void worktree.load(OTHER);
    worktree.clear();
    worktree.restore(REPO);
    answer({ staged: [], unstaged: [entry("late.txt")] });
    await Promise.resolve();
    await Promise.resolve();
    expect(worktree.unstaged.map((file) => file.path)).toEqual(["a.txt", "b.txt"]);
  });
});

it("keeps a single selected row explicit even when it is the entire list", async () => {
  worktree.unstaged = worktree.unstaged.slice(0, 1);
  await worktree.stage(REPO, ["a.txt"]);
  expect(ipc.stageSnapshot).toHaveBeenCalledWith(REPO, ["a.txt"]);
  expect(ipc.stageAll).not.toHaveBeenCalled();
});

it("rejects an unverified legacy rename source", async () => {
  const files = await ipc.worktreeFiles();
  const oldPath = "old\ufffd";
  const staged = [{ ...files.unstaged[0], oldPath }];
  ipc.worktreeFiles.mockResolvedValueOnce({ staged, unstaged: [], state: {} } as never);
  await worktree.load(REPO);
  expect(worktree.staged).toEqual([]);
  ipc.worktreeFiles.mockResolvedValueOnce({ staged, unstaged: [], state: { exactPaths: [Array.from(new TextEncoder().encode(oldPath))] } } as never);
  await worktree.load(REPO);
  expect(worktree.staged).toEqual(staged);
});

it("invalidates content after a same-status save without replacing rows", async () => {
  const rows = worktree.unstaged;
  const before = worktree.contentEpoch;
  await worktree.load(REPO, true);
  expect(worktree.unstaged).toBe(rows);
  expect(worktree.contentEpoch).not.toBe(before);
  const saved = worktree.contentEpoch;
  await worktree.load(REPO);
  expect(worktree.contentEpoch).toBe(saved);
});

it("carries a pending disk invalidation through a superseding plain read", async () => {
  const pending = Promise.withResolvers<Awaited<ReturnType<typeof ipc.worktreeFiles>>>();
  const files = await ipc.worktreeFiles();
  const before = worktree.contentEpoch;
  const rows = worktree.unstaged;
  ipc.worktreeFiles.mockReturnValueOnce(pending.promise);
  const old = worktree.load(REPO, true);
  await worktree.load(REPO);
  pending.resolve(files);
  expect(await old).toBeNull();
  expect(worktree.unstaged).toBe(rows);
  expect(worktree.contentEpoch).toBe(before + 1);
  await worktree.load(REPO);
  expect(worktree.contentEpoch).toBe(before + 1);
});

it("stages the exact source of a rename visible at dispatch", async () => {
  worktree.unstaged = [{ ...worktree.unstaged[0]!, status: "renamed", oldPath: "old.txt" }];
  await worktree.stage(REPO, ["a.txt"]);
  expect(ipc.stageSnapshot).toHaveBeenCalledWith(REPO, ["a.txt", "old.txt"]);
});
