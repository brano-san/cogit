import { beforeEach, describe, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "./test-ipc";
import { exportsOf } from "./test-component";
import type { RefNode } from "./ref-nodes";
import type { RepoId } from "./ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("./test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));
/** The props of the message dialog when it is on the page. */
const shown = vi.hoisted(() => ({ message: null as null | { onsave: (text: string) => void } }));
vi.mock("../components/menus/EditMessageDialog.svelte", () => ({
  default: (_: unknown, props: { onsave: (text: string) => void }) => void (shown.message = props),
}));

const stashShown = vi.hoisted(() => ({ dialog: null as null | { onapply: (drop: boolean, restoreIndex: boolean, paths: string[] | null) => void } }));
vi.mock("../components/menus/ApplyStashDialog.svelte", () => ({
  default: (_: unknown, props: NonNullable<typeof stashShown.dialog>) => void (stashShown.dialog = props),
}));

const { default: RefActions } = await import("../components/menus/RefActions.svelte");
const { repository } = await import("$stores/repository.svelte");
const { confirmation } = await import("$stores/confirm.svelte");
const { refDialogs } = await import("$stores/ref-dialogs.svelte");
const { stashes } = await import("$stores/stashes.svelte");
const { workbench } = await import("$stores/workbench.svelte");
const { worktree } = await import("$stores/worktree.svelte");

const A = 1 as RepoId;
const B = 2 as RepoId;

const branch = { id: "local:main", kind: "local", label: "main", depth: 1, rev: "main", oid: "a1", branch: summary(A, "A").branches[0] } as RefNode;
const stash = { id: "stash:s1", kind: "stash", label: "WIP", depth: 1, rev: "stash@{0}", oid: "s1" } as RefNode;

const afterRefChange = vi.spyOn(workbench, "afterRefChange").mockResolvedValue();

function mounted() {
  return exportsOf(RefActions, ["run", "branchesContext", "worktreeContext", "addTag"], {
    checkOut: vi.fn(async () => {}),
    openSplit: vi.fn(async () => {}),
    openSplitCommit: vi.fn(async () => {}),
    openRebase: vi.fn(async () => {}),
    openAddWorktree: vi.fn(),
    desktopBlock: null,
    rollbackTree: vi.fn(async () => {}),
  });
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 80));

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  refDialogs.close();
  afterRefChange.mockClear();
  answers.set("commitDetails", (_repo: unknown, oid: string) => ({
    oid, summary: "s", body: "", parents: ["p1"], notes: [], author: { name: "Ann", email: "a@x" },
  }));
  repository.adopt(summary(A, "A"));
});

describe("a change that ends after the panels have left its repository", () => {
  // Without a repository to compare, the refresh cleared the selection and the diff of B.
  it("names the repository it was made in", async () => {
    let finish = (_: unknown) => {};
    answers.set("setUpstream", () => new Promise((resolve) => (finish = resolve)));
    const menus = mounted();
    await menus.branchesContext(branch, 0, 0);
    menus.run("ref:stop-tracking");
    await settled();
    repository.adopt(summary(B, "B"));
    finish(null);
    await settled();

    expect(afterRefChange.mock.calls).toEqual([[A]]);
  });
});

describe("what a change made from the menus refreshes", () => {
  // A dropped stash kept its row in the graph: only the panels beside it were read again.
  it("reads the graph again once a stash is dropped", async () => {
    stashes.entries = [{ index: 0, oid: "s1", message: "WIP", timestamp: 0 }] as never;
    const menus = mounted();
    await menus.branchesContext(stash, 0, 0);
    menus.run("ref:drop-stash");
    confirmation.answer(true);
    await settled();

    expect(called("stashDrop")).toHaveLength(1);
    expect(afterRefChange).toHaveBeenCalledWith(A);
  });
});

describe("the menu of the Working Tree row", () => {
  const state = { status: summary(A, "A").status, conflicted: [], indexLock: null };
  const row = (path: string, mode = "plain") => ({ path, status: "modified", mode, oldPath: null });

  async function choose(name: string) {
    const menus = mounted();
    await menus.worktreeContext(0, 0);
    menus.run(`ref:${name}`);
    await settled();
  }

  beforeEach(async () => {
    answers.set("worktreeFiles", () => ({ staged: [row("s.txt")], unstaged: [row("a.txt"), row("lib", "submodule")], state }));
    await worktree.load(A);
    calls.length = 0;
  });

  // The same Stage in Files reads none of these; here it listed every object again.
  it.each(["wt-stage", "wt-unstage"])("reads no refs, stashes or lost commits after %s, nor the status twice", async (name) => {
    await choose(name);

    expect(called(name === "wt-stage" ? "stageSnapshot" : "unstagePaths")).toHaveLength(1);
    for (const read of ["stashes", "remotes", "flowStatus", "lostCommits", "workingState"]) expect(called(read), read).toEqual([]);
  });

  // It promised that Undo brings a submodule back.
  it("asks before Discard what the Files list asks", async () => {
    await choose("wt-discard");

    const asked = confirmation.open;
    confirmation.answer(false);
    expect(asked?.title).toBe("Discard Changes");
    expect(asked?.message).toContain("Submodule lib will be reset to the commit this repository records; Undo cannot move it back.");
  });
});

describe("a menu left open while another repository takes the panels", () => {
  // Stop Tracking on A's `main` changed B's branch of the same name, without a question.
  it("does not run its choice there", async () => {
    const menus = mounted();
    await menus.branchesContext(branch, 0, 0);
    expect(called("popupContextMenu")).toHaveLength(1);
    repository.adopt(summary(B, "B"));
    menus.run("ref:stop-tracking");
    await settled();

    expect(called("setUpstream")).toEqual([]);
  });

  it("does not open once its facts arrive late", async () => {
    let answer = (_: unknown) => {};
    answers.set("commitDetails", () => new Promise((resolve) => (answer = resolve)));
    const menus = mounted();
    const opening = menus.branchesContext({ ...branch, oid: "slow" }, 0, 0);
    repository.adopt(summary(B, "B"));
    answer({ oid: "slow", summary: "s", body: "", parents: [], notes: [], author: { name: "", email: "" } });
    await opening;

    expect(called("popupContextMenu")).toEqual([]);
  });
});

// The dialog named a commit of A and its Add tagged in B.
it("opens Create Tag only over the repository it was asked in", async () => {
  let answer = (_: unknown) => {};
  answers.set("commitDetails", () => new Promise((resolve) => (answer = resolve)));
  const opening = mounted().addTag("a1");
  repository.adopt(summary(B, "B"));
  answer({ oid: "a1", summary: "s" });
  await opening;

  expect(refDialogs.tag).toBeNull();
});

describe("Apply Stash", () => {
  const dialog = { index: 0, oid: "s1", message: "WIP" };
  beforeEach(() => {
    refDialogs.applyStash = dialog;
    mounted();
  });

  // A change in the way of one file is enough for a refusal: the ticks were gone with the dialog.
  it("keeps the ticked files when git refuses them", async () => {
    answers.set("stashApplyPaths", () => {
      throw { kind: "invalidState", data: "a.txt would be overwritten" };
    });
    stashShown.dialog!.onapply(false, false, ["a.txt"]);
    await settled();

    expect(called("stashApplyPaths")).toHaveLength(1);
    expect(refDialogs.applyStash).toBe(dialog);
  });

  it("closes once the stash is applied", async () => {
    stashShown.dialog!.onapply(true, false, null);
    await settled();
    expect(refDialogs.applyStash).toBeNull();
  });

  it("closes when it was applied with conflicts", async () => {
    answers.set("stashApply", () => {
      throw { kind: "invalidState", data: "conflicts" };
    });
    afterRefChange.mockImplementationOnce(async () => {
      const now = summary(A, "A");
      repository.adopt({ ...now, status: { ...now.status, conflicted: 1 } });
    });
    stashShown.dialog!.onapply(true, false, null);
    await settled();
    expect(refDialogs.applyStash).toBeNull();
  });
});

describe("Edit Message", () => {
  const dialog = { oid: "a1", message: "old", parents: ["p1"] };
  beforeEach(() => {
    answers.set("rebaseTodo", () => [{ oid: "a1", action: "pick", message: "old" }]);
    refDialogs.message = dialog;
    mounted();
  });

  // One modified file is enough for git to refuse: the dialog and the message were gone.
  it("keeps the typed message when git refuses it", async () => {
    answers.set("interactiveRebase", () => {
      throw { kind: "invalidState", data: "commit or stash your changes first" };
    });
    shown.message!.onsave("a long new message");
    await settled();

    expect(called("interactiveRebase")).toHaveLength(1);
    expect(refDialogs.message).toBe(dialog);
  });

  it("closes once git has taken it, and only that dialog", async () => {
    shown.message!.onsave("new");
    await settled();
    expect(refDialogs.message).toBeNull();

    refDialogs.message = dialog;
    const later = { ...dialog, oid: "b2" };
    shown.message!.onsave("newer");
    refDialogs.message = later;
    await settled();
    expect(refDialogs.message).toBe(later);
  });

  it("closes when the rewrite stopped half way: the message is in the rebase already", async () => {
    answers.set("interactiveRebase", () => {
      throw { kind: "gitCommand", data: { command: "git rebase", code: 1, stdout: "", stderr: "CONFLICT" } };
    });
    afterRefChange.mockImplementationOnce(async () => {
      repository.adopt({ ...summary(A, "A"), state: { kind: "rebasing" } as never });
    });
    shown.message!.onsave("new");
    await settled();

    expect(refDialogs.message).toBeNull();
  });
});
