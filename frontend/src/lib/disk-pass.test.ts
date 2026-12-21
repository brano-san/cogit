import { describe, expect, it } from "vitest";
import type { ChangeKind, RepoId } from "./ipc";
import { runDiskPass, type DiskPassContext } from "./disk-pass";

const STATE = { status: { staged: 0, unstaged: 1, untracked: 0, conflicted: 0, dirtySubmodules: 0 }, conflicted: [], indexLock: null };

function context(over: Partial<DiskPassContext> = {}) {
  const log: string[] = [];
  const states: unknown[] = [];
  const refsMoved: boolean[] = [];
  const note = (name: string) => () => {
    log.push(name);
    return Promise.resolve();
  };
  const base: DiskPassContext = {
    repo: () => "repo" as unknown as RepoId,
    epoch: () => 1,
    workingFiles: () => true,
    refreshRefs: note("refreshRefs"),
    resetProtection: () => log.push("resetProtection"),
    hooksOpen: () => false,
    refreshHooks: () => log.push("refreshHooks"),
    loadWorktree: () => {
      log.push("loadWorktree");
      return Promise.resolve(STATE);
    },
    refreshWorktrees: () => log.push("refreshWorktrees"),
    afterMutation: (state, moved) => {
      log.push("afterMutation");
      states.push(state);
      refsMoved.push(moved);
      return Promise.resolve();
    },
    refreshDiff: note("refreshDiff"),
    reselectCommit: () => log.push("reselectCommit"),
    loadGraph: note("loadGraph"),
    freshened: () => {},
  };
  return { log, states, refsMoved, context: { ...base, ...over } };
}

const kinds = (...list: ChangeKind[]) => new Set(list);

describe("answering watcher events", () => {
  it("starts Worktrees while Files can still share its walk", async () => {
    let finish!: () => void;
    const pending = new Promise<typeof STATE>((resolve) => (finish = () => resolve(STATE)));
    const t = context({ loadWorktree: () => pending });
    const pass = runDiskPass(t.context, kinds("workingTree"));
    const starts = t.log.filter((step) => step === "refreshWorktrees").length;
    finish();
    await pass;
    expect(starts).toBe(1);
    expect(t.log.filter((step) => step === "refreshWorktrees")).toHaveLength(1);
  });

  it("reads the refs once, without reopening, and the status once, for a commit made elsewhere", async () => {
    const t = context();

    await runDiskPass(t.context, kinds("refs", "head", "index", "workingTree"));

    expect(t.log.filter((name) => name === "refreshRefs")).toHaveLength(1);
    expect(t.log.filter((name) => name === "afterMutation")).toHaveLength(1);
    expect(t.log.filter((name) => name === "loadWorktree")).toHaveLength(1);
  });

  // The status was walked twice per pass: once for the list, once for the counters.
  it("hands the counters of the file list to the after-step instead of walking the status again", async () => {
    const t = context();

    await runDiskPass(t.context, kinds("workingTree"));

    expect(t.states).toEqual([STATE]);
  });

  // An edit in an editor cannot move a ref: stashes, remotes and lost commits stay as read.
  it("says whether the refs moved, so a file edit leaves the ref-bound stores alone", async () => {
    const edit = context();
    await runDiskPass(edit.context, kinds("workingTree"));
    const commit = context();
    await runDiskPass(commit.context, kinds("refs", "workingTree"));

    expect([edit.refsMoved, commit.refsMoved]).toEqual([[false], [true]]);
  });

  // `git stash` in a terminal left Stashes showing the old list.
  it("counts a stash made elsewhere as moved refs", async () => {
    const t = context();

    await runDiskPass(t.context, kinds("stash"));

    expect(t.refsMoved).toEqual([true]);
  });

  it("leaves the counters to be read when no file list was", async () => {
    const t = context({ workingFiles: () => false });

    await runDiskPass(t.context, kinds("workingTree"));

    expect(t.states).toEqual([null]);
  });

  it("starts the graph as soon as the refs are in, before the file list is read", async () => {
    let release: () => void = () => {};
    const files = new Promise<typeof STATE>((resolve) => (release = () => resolve(STATE)));
    const t = context();
    const loadWorktree = () => {
      t.log.push("loadWorktree");
      return files;
    };

    const pass = runDiskPass({ ...t.context, loadWorktree }, kinds("refs", "workingTree"));
    await new Promise((resolve) => setTimeout(resolve, 0));

    expect(t.log).toContain("loadGraph");
    expect(t.log).not.toContain("afterMutation");
    release();
    await pass;
  });

  it("does not touch the refs or the graph for a plain edit", async () => {
    const t = context();

    await runDiskPass(t.context, kinds("workingTree"));

    expect(t.log).not.toContain("refreshRefs");
    expect(t.log).not.toContain("loadGraph");
    expect(t.log).toContain("afterMutation");
  });
});

// 0.14.0: a pass every 0.3 s until exit, and the log said neither what started each one nor
// where its time went (R-1016).
describe("timing a pass", () => {
  it("writes one line with what changed and the time of each step", async () => {
    const lines: string[] = [];
    let now = 0;
    const slow = (ms: number) => () => {
      now += ms;
      return Promise.resolve();
    };
    const { context: ctx } = context({
      refreshRefs: slow(40),
      loadWorktree: () => {
        now += 300;
        return Promise.resolve(STATE);
      },
      afterMutation: slow(20),
      refreshDiff: slow(5),
      report: (line) => lines.push(line),
      now: () => now,
    });
    await runDiskPass(ctx, kinds("refs", "workingTree"));
    expect(lines).toEqual(["disk pass refs,workingTree in 365ms: refs 40, files 300, after 20, diff 5, graph 0"]);
  });

  it("names a pass that ended early because another repository came up", async () => {
    const lines: string[] = [];
    let epoch = 1;
    const { context: ctx } = context({
      epoch: () => epoch,
      refreshRefs: () => {
        epoch = 2;
        return Promise.resolve();
      },
      report: (line) => lines.push(line),
      now: () => 0,
    });
    await runDiskPass(ctx, kinds("refs"));
    expect(lines).toEqual(["disk pass refs left after 0ms: refs 0"]);
  });
});

it("reloads working files for a watcher and F5 with a selected commit in Working Tree layout", async () => {
  const { EVERYTHING } = await import("./disk-change");
  const { workingTreeFiles } = await import("./window-layout");
  const oid = "selected";
  const t = context({ workingFiles: () => workingTreeFiles("workingTree", oid) });
  await runDiskPass(t.context, kinds("workingTree"));
  await runDiskPass(t.context, new Set(EVERYTHING));
  expect(t.states).toEqual([STATE, STATE]);
});
