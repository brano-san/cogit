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

const A = 1 as RepoId;
const B = 2 as RepoId;

function mounted(needsDialog = false) {
  return exportsOf(NetworkActions, ["run", "openPull", "openPush"], {
    tracked: repository.localBranches[0],
    afterMutation: vi.fn(async () => {}),
    afterFetch: vi.fn(async () => {}),
    afterRefChange: vi.fn(async () => {}),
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
