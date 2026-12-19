import { beforeEach, expect, it, vi } from "vitest";
import { confirmation } from "./confirm.svelte";
import { gcOptions, RUN_GC } from "$lib/health";

const ipc = vi.hoisted(() => ({
  repositoryHealth: vi.fn(),
  openSubmodule: vi.fn(),
  trustDirectory: vi.fn(),
  runMaintenance: vi.fn(),
  fetchRemote: vi.fn(),
  listRemotes: vi.fn(),
  repoRefs: vi.fn(),
  pruneWorktrees: vi.fn(),
}));
vi.mock("$lib/ipc", () => ipc);
vi.mock("$lib/settings-file", () => ({}));
vi.mock("$stores/sign-in.svelte", () => ({ signedIn: (run: () => Promise<void>) => run() }));

const { health } = await import("./health.svelte");
const { HealthActions } = await import("./health-actions.svelte");
const host = {
  current: () => ({ repo: 99, root: "/shown", name: "shown" }),
  refresh: vi.fn(),
  report: vi.fn(),
  inform: vi.fn(),
  success: vi.fn(),
};
const actions = new HealthActions(host);
const unsafe = (module: string) => ({
  module,
  issue: { kind: "unsafeDirectory", path: `/home/user/work/dtv_device/${module}` },
});
const first = unsafe("import/can_framework");
const second = unsafe("import/jammer_framework");

async function checked(...findings: object[]) {
  ipc.repositoryHealth.mockResolvedValueOnce(findings);
  await health.check(11, "//wsl.localhost/Linux/home/user/work/dtv_device", "dtv_device");
  return health.all[0]!.action!;
}

beforeEach(() => {
  vi.resetAllMocks();
  health.clear();
  ipc.repositoryHealth.mockResolvedValue([]);
  ipc.openSubmodule.mockImplementation(async (_, key) => ({ repo: key === first.module ? 21 : 22 }));
});

it("trusts both agent children once and rechecks the owner, never the displayed repo", async () => {
  const action = await checked(first, second, { module: "", issue: { kind: "noCommitGraph" } });
  ipc.repositoryHealth.mockResolvedValue([{ module: "", issue: { kind: "noCommitGraph" } }]);
  const run = actions.run(action);
  expect(actions.progress).toBeTruthy();
  await actions.run(action);
  await run;
  expect(ipc.openSubmodule.mock.calls).toEqual([[11, first.module], [11, second.module]]);
  expect(ipc.trustDirectory.mock.calls).toEqual([[21], [22]]);
  expect(ipc.repositoryHealth.mock.calls).toEqual([[11], [11]]);
  expect(health.warnings.map(w => w.id)).toEqual(["noCommitGraph"]);
  expect(host.success).toHaveBeenCalledOnce();
  expect(actions.progress).toBeNull();
});

it("continues after raw errors and identifies the failed path without hiding it", async () => {
  const action = await checked(first, second);
  const failure = { kind: "command", data: { stderr: "lock failed\nfull details" } };
  ipc.trustDirectory.mockRejectedValueOnce(failure);
  ipc.repositoryHealth.mockResolvedValue([first]);
  await actions.run(action);
  expect(host.report).toHaveBeenCalledWith(failure, expect.stringContaining(first.module));
  expect(host.inform).toHaveBeenCalledWith(expect.stringContaining("1 of 2"), expect.stringContaining(first.module));
  expect(host.success).not.toHaveBeenCalled();
  expect(health.warnings[0]?.action?.targets).toEqual([first.module]);
});

it("does not claim success if checking after a root write fails", async () => {
  const action = await checked(unsafe(""));
  const err = new Error("agent disconnected");
  ipc.repositoryHealth.mockRejectedValueOnce(err);
  await actions.run(action);
  expect(ipc.trustDirectory).toHaveBeenCalledWith(11);
  expect(host.report).toHaveBeenCalledWith(err, expect.any(String));
  expect(host.success).not.toHaveBeenCalled();
  expect(health.warnings).toHaveLength(1);
});

it.each([
  ["housekeepingDue", "gc"],
  ["staleGcLock", "clearGcLock"],
  ["noCommitGraph", "commitGraph"],
  ["staleCommitGraphLock", "clearCommitGraphLock"],
])("runs %s for the listed targets only", async (kind, task) => {
  const action = await checked(...["", first.module].map(module => ({
    module, issue: { kind, loose: 42, packs: 2, packBytes: 123 },
  })));
  const run = actions.run(action);
  expect(confirmation.open?.items).toEqual(["dtv_device", `dtv_device [${first.module}]`]);
  confirmation.answer(true);
  await run;
  expect(ipc.runMaintenance.mock.calls.map(args => args.slice(0, 3))).toEqual([
    [11, task, gcOptions(null, [])], [21, task, gcOptions(null, [])],
  ]);
});

it("keeps palette GC on the displayed repo despite a different owner's stale lock", async () => {
  await checked({ module: "", issue: { kind: "staleCommitGraphLock", minutes: 32 } });
  const run = actions.run({ id: RUN_GC, targets: [], label: "Run gc…" });
  confirmation.answer(true);
  await run;
  expect(ipc.runMaintenance).toHaveBeenCalledWith(99, "gc", expect.anything(), expect.anything());
  expect(health.warnings).toHaveLength(1);
});

it("reports missing remotes and lookup errors and does not fetch in a different repo", async () => {
  const action = await checked(...[first, second].map(({ module }) => ({
    module, issue: { kind: "missingModuleCommit", commit: "abc" },
  })));
  const err = new Error("could not read refs");
  ipc.repoRefs.mockResolvedValue({ branches: [], head: { kind: "detached" } });
  ipc.listRemotes.mockResolvedValueOnce([]).mockRejectedValueOnce(err);
  await actions.run(action);
  expect(host.report).toHaveBeenCalledWith(expect.objectContaining({ message: expect.stringContaining("no remote") }), expect.stringContaining(first.module));
  expect(host.report).toHaveBeenCalledWith(err, expect.stringContaining(second.module));
  expect(ipc.fetchRemote).not.toHaveBeenCalled();
});

it("never sends a pending confirmation to a newly selected owner", async () => {
  const action = await checked({ module: "", issue: { kind: "noCommitGraph" } });
  const run = actions.run(action);
  await health.check(12, "/other", "other");
  confirmation.answer(true);
  await run;
  expect(ipc.runMaintenance).not.toHaveBeenCalled();
});

it("never substitutes the active repo for missing trust targets", async () => {
  const action = await checked(first);
  await actions.run({ ...action, targets: [] });
  expect(ipc.trustDirectory).not.toHaveBeenCalled();
});

it("fetches each missing module on its own remote and rechecks the owner", async () => {
  const action = await checked(...[first, second].map(({ module }) => ({
    module, issue: { kind: "missingModuleCommit", commit: "abc" },
  })));
  ipc.repoRefs.mockResolvedValue({ branches: [], head: { kind: "detached" } });
  ipc.listRemotes.mockResolvedValueOnce(["origin"]).mockResolvedValueOnce(["upstream"]);
  const progress: string[] = [];
  ipc.fetchRemote.mockImplementation(async () => progress.push(actions.progress!));
  await actions.run(action);
  expect(progress[0]).toContain("git fetch --progress --prune origin");
  expect(progress[1]).toContain("git fetch --progress --prune upstream");
  expect(ipc.fetchRemote.mock.calls.map(args => args.slice(0, 2))).toEqual([[21, "origin"], [22, "upstream"]]);
  expect(host.refresh).toHaveBeenCalledWith(11, [21, 22], "fetch-modules");
  expect(health.warnings).toHaveLength(0);
});

it("asks about only overlapping locks before GC and does not start GC on approval", async () => {
  await checked(
    { module: first.module, issue: { kind: "housekeepingDue", loose: 120, packs: 1, packBytes: 123 } },
    ...[first, second].map(({ module }) => ({ module, issue: { kind: "staleCommitGraphLock", minutes: 32 } })),
  );
  const run = actions.run(health.all.find(w => w.action?.id === RUN_GC)!.action!);
  expect(confirmation.open?.items).toEqual([`dtv_device [${first.module}]`]);
  expect(confirmation.open?.title).toBe("Remove lock");
  confirmation.answer(true);
  await run;
  expect(ipc.runMaintenance.mock.calls.map(args => args.slice(0, 2))).toEqual([[21, "clearCommitGraphLock"]]);
});

it("asks before pruning, lists every missing worktree, and prunes once per location", async () => {
  const gone = (module: string, target: string) => ({
    module, issue: { kind: "danglingWorktree", name: "wt", target, foreign: false },
  });
  const action = await checked(gone(first.module, "/a/.git"), gone(first.module, "/b/.git"), gone("", "/c/.git"));
  expect(action.targets).toEqual([first.module, ""]);
  const run = actions.run(action);
  await vi.waitFor(() => expect(confirmation.open).toBeTruthy());
  expect(confirmation.open?.message).toContain("git worktree prune in each of the 2 locations");
  expect(confirmation.open?.items).toEqual([
    `dtv_device [${first.module}] — /a/.git`, `dtv_device [${first.module}] — /b/.git`, "dtv_device — /c/.git",
  ]);
  expect(ipc.pruneWorktrees).not.toHaveBeenCalled();
  confirmation.answer(true);
  await run;
  expect(ipc.pruneWorktrees.mock.calls).toEqual([[21], [11]]);
  expect(host.refresh).toHaveBeenCalledWith(11, [21, 11], "prune-worktrees");
  expect(host.success).toHaveBeenCalledWith("Missing worktrees pruned");
});

it("prunes nothing when the confirmation is canceled", async () => {
  const action = await checked({ module: "", issue: { kind: "danglingWorktree", name: "wt", target: "/c/.git", foreign: false } });
  const run = actions.run(action);
  await vi.waitFor(() => expect(confirmation.open).toBeTruthy());
  confirmation.answer(false);
  await run;
  expect(ipc.pruneWorktrees).not.toHaveBeenCalled();
});
