import { describe, expect, it, vi } from "vitest";
import { runMutation, type MutationContext } from "./mutation";

const REPO = 7 as never;
const STATE = { status: { staged: 1, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 }, conflicted: [], indexLock: null };

function context(overrides: Partial<MutationContext> = {}) {
  const calls: string[] = [];
  let epoch = 0;
  const base: MutationContext = {
    repo: () => REPO,
    epoch: () => epoch,
    report: vi.fn(() => calls.push("report")),
    loadWorktree: vi.fn(async () => {
      calls.push("worktree_files");
      return STATE;
    }),
    after: vi.fn(async () => void calls.push("after")),
  };
  return { calls, leave: () => (epoch += 1), context: { ...base, ...overrides } };
}

describe("runMutation", () => {
  it("reads the working tree back, then refreshes the rest", async () => {
    const { calls, context: c } = context();

    expect(await runMutation(c, async () => void calls.push("write"), ["a"], false)).toBe(true);

    expect(calls).toEqual(["write", "worktree_files", "after"]);
    // The counters ride along with the list: no second walk of the status for them.
    expect(c.after).toHaveBeenCalledWith(["a"], STATE, true);
  });

  it("hands on the counters a step that read the list back returned", async () => {
    const { context: c } = context();

    await runMutation(c, async () => STATE, ["a"], true);

    expect(c.after).toHaveBeenCalledWith(["a"], STATE, true);
  });

  // Staging read the list twice: once in the worktree store, once here.
  it("does not read the list a second time after a step that read it back", async () => {
    const { calls, context: c } = context();

    await runMutation(c, async () => void calls.push("write + worktree_files"), ["a"], true);

    expect(calls).toEqual(["write + worktree_files", "after"]);
  });

  it("reports a failed step and still reads back what it may have changed", async () => {
    const { calls, context: c } = context();
    const failure = new Error("git said no");

    const done = await runMutation(c, () => Promise.reject(failure), [], false);

    expect(done).toBe(false);
    expect(c.report).toHaveBeenCalledWith(failure);
    expect(calls).toEqual(["report", "worktree_files", "after"]);
  });

  it("does not read the list again after a failed step that read it back", async () => {
    const { calls, context: c } = context();

    await runMutation(c, () => Promise.reject(new Error("no")), ["a"], true);

    expect(calls).toEqual(["report", "after"]);
  });

  it("reads nothing into panels that moved to another repository meanwhile", async () => {
    const { calls, leave, context: c } = context();

    await runMutation(c, async () => void leave(), [], false);

    expect(calls).toEqual([]);
  });

  // An editor opened on A saves after B became current: the write goes to A and B's panels
  // are not refreshed for it.
  it("writes to the repository it was given and refreshes nothing once another is shown", async () => {
    const step = vi.fn(async () => {});
    const other = 8 as never;
    const { context: c } = context({ repo: () => other });

    expect(await runMutation(c, step, ["a"], false, REPO)).toBe(true);

    expect(step).toHaveBeenCalledWith(REPO);
    expect(c.loadWorktree).not.toHaveBeenCalled();
    expect(c.after).not.toHaveBeenCalled();
  });

  // Every Stage read the stashes, the remotes and Lost Commits again, and those list every
  // object id of the repository once a blob was written.
  it("says when no ref can have moved, on success and on failure", async () => {
    const { context: c } = context();

    await runMutation(c, async () => STATE, ["a"], true, undefined, false);
    await runMutation(c, () => Promise.reject(new Error("no")), ["b"], true, undefined, false);

    expect(c.after).toHaveBeenNthCalledWith(1, ["a"], STATE, false);
    expect(c.after).toHaveBeenNthCalledWith(2, ["b"], null, false);
  });

  it("does nothing without a repository", async () => {
    const step = vi.fn(async () => {});
    const { context: c } = context({ repo: () => null });

    expect(await runMutation(c, step, [], false)).toBe(false);
    expect(step).not.toHaveBeenCalled();
  });
});
