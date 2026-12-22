import { beforeEach, describe, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "./test-ipc";
import { exportsOf } from "./test-component";
import type { RefNode } from "./ref-nodes";
import type { RepoId } from "./ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("./test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

const { default: RefActions } = await import("../components/menus/RefActions.svelte");
const { repository } = await import("$stores/repository.svelte");
const { confirmation } = await import("$stores/confirm.svelte");
const { refDialogs } = await import("$stores/ref-dialogs.svelte");
const { stashes } = await import("$stores/stashes.svelte");

const A = 1 as RepoId;
const B = 2 as RepoId;

const branch = { id: "local:main", kind: "local", label: "main", depth: 1, rev: "main", oid: "a1", branch: summary(A, "A").branches[0] } as RefNode;
const stash = { id: "stash:0", kind: "stash", label: "WIP", depth: 1, rev: "stash@{0}", oid: "s1" } as RefNode;

const afterRefChange = vi.fn(async (_worked: RepoId) => {});

function mounted() {
  return exportsOf(RefActions, ["run", "branchesContext", "addTag"], {
    afterRefChange,
    afterMutation: vi.fn(async () => {}),
    mutate: vi.fn(async () => true),
    reloadGraph: vi.fn(async () => {}),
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
