import { beforeEach, expect, it, vi } from "vitest";
import { answers, calls, summary } from "./test-ipc";
import { exportsOf } from "./test-component";
import type { RepoId } from "./ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("./test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

const { default: NetworkActions } = await import("../components/menus/NetworkActions.svelte");
const { repository } = await import("$stores/repository.svelte");
const { network } = await import("$stores/network.svelte");
const { networkDialog } = await import("$stores/network-dialog.svelte");
const { workbench } = await import("$stores/workbench.svelte");

for (const refresh of ["afterMutation", "afterFetch", "afterRefChange"] as const) {
  vi.spyOn(workbench, refresh).mockResolvedValue();
}

const A = 1 as RepoId;
const B = 2 as RepoId;

function mounted(needsDialog = false) {
  return exportsOf(NetworkActions, ["run", "openPull", "openPush"], {
    tracked: repository.localBranches[0],
    pushNeedsDialog: () => needsDialog,
    pushHeadTo: vi.fn(),
    openedModule: vi.fn(async () => null),
    announceHooks: vi.fn(async () => {}),
    hooksDone: vi.fn(),
  });
}

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  networkDialog.close();
  repository.adopt(summary(A, "A"));
  network.remotes = ["origin"];
});

// The request named A and offered the remotes and branches of B.
it.each(["openPull", "openPush"] as const)("%s does not open once the panels show another repository", async (open) => {
  let answer = (_: unknown) => {};
  answers.set("networkDefaults", () => new Promise((resolve) => (answer = resolve)));
  const opening = mounted()[open]();
  repository.adopt(summary(B, "B"));
  answer({ pull: null, push: null, pushRemote: null });
  await opening;

  expect(networkDialog.open).toBeNull();
});

// "Push and Open" opened the pull request's form after a push that failed or never ran.
it.each([
  ["sent", false, () => ({ notesRejected: null }), true],
  ["refused", false, () => Promise.reject({ kind: "internal", data: "rejected" }), false],
  ["left to the Push dialog", true, () => ({ notesRejected: null }), false],
] as const)("tells whether the branch was pushed: %s", async (_, needsDialog, answer, pushed) => {
  answers.set("pushWith", answer);
  answers.set("networkDefaults", () => ({ pull: null, push: null, pushRemote: null }));

  expect(await mounted(needsDialog).run("push")).toBe(pushed);
});

it("tells that nothing was pushed without a remote", async () => {
  network.remotes = [];
  expect(await mounted().run("push")).toBe(false);
});
