import { expect, it, vi } from "vitest";
import type { RepoId } from "$lib/ipc";
import { flushSync } from "svelte";

const id = 1 as RepoId;
let total = 50000;
const ok = (data: unknown) => ({ status: "ok", data });
const commands = {
  backendLabels: vi.fn(async () => ["local"]),
  openRepository: vi.fn(async () => ok({ repo: id, root: "repo", branches: [] })),
  loadCommits: vi.fn(async (_id, _query, channel) => {
    for (let i = 1; i <= 10; i++) channel.onmessage({ generation: 1, total: total * i / 10, isLast: i === 10 });
    return ok([]);
  }),
  graphWindow: vi.fn(async (_repo, _gen, start: number, length: number) => ok({
    total, length, complete: true, find: () => -1,
    entry: (i: number) => ({ commit: { oid: String(start + i) } }),
  })),
  graphWorkingTree: vi.fn(async () => ok(null)),
  graphRowOf: vi.fn(async () => ok(900)),
  unpushedCommits: vi.fn(async () => ok(["a", "b"])),
};
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands }));
vi.mock("$lib/graph-wire", () => ({ decodeBase64Window: (block: unknown) => block }));
const { repository } = await import("./repository.svelte");
const { graph } = await import("./graph.svelte");
const { unpushed } = await import("./unpushed.svelte");

it.each([50000, 310000])("opens a 200-row screen in %i rows", async size => {
  total = size;
  const times = [];
  for (let i = 0; i < 51; i++) {
    graph.clear();
    graph.show(0, 200);
    vi.clearAllMocks();
    const start = performance.now();
    await repository.open("repo");
    await graph.load(id);
    for (let j = 0; j < 200; j++) void graph.rowAt(j)?.commit.oid;
    times.push(performance.now() - start);
  }
  console.log("first ms", times.sort((a,b) => a-b)[25], "IPC", Object.values(commands).reduce((n,c) => n+c.mock.calls.length, 0));
  expect(graph.rowAt(199)?.commit.oid).toBe("199");
  expect(commands.graphWindow).toHaveBeenCalledTimes(4);
  expect(commands.graphWorkingTree).toHaveBeenCalledTimes(2);
});

it("shares simultaneous lookups only until they settle", async () => {
  await repository.open("repo");
  await graph.load(id);
  commands.graphRowOf.mockClear();
  expect(await Promise.all([graph.indexOf("far"), graph.indexOf("far")])).toEqual([900,900]);
  await graph.indexOf("far");
  expect(commands.graphRowOf).toHaveBeenCalledTimes(2);
});

it.each([null, { lane: 2, row: 0 }])("uses a streamed Working Tree result %j without polling", async tree => {
  graph.clear();
  graph.show(0, 200);
  vi.clearAllMocks();
  commands.loadCommits.mockImplementationOnce(async (_repo, _query, channel) => {
    for (let i = 1; i <= 10; i++) {
      channel.onmessage({ generation: 1, total: total * i / 10, isLast: i === 10, workingTree: i === 10 ? tree : null });
    }
    return ok([]);
  });
  await repository.open("repo");
  await graph.load(id);
  expect(graph.workingTreeRow).toEqual(tree);
  expect(commands.graphWorkingTree).not.toHaveBeenCalled();
  expect(Object.values(commands).reduce((n, c) => n + c.mock.calls.length, 0)).toBe(8);
});

it("ignores an older Working Tree reply after a streamed row takes over", async () => {
  graph.clear();
  const tree = { lane: 3, row: 0 };
  const pending = Promise.withResolvers<ReturnType<typeof ok>>();
  commands.graphWorkingTree.mockReturnValueOnce(pending.promise);
  commands.loadCommits.mockImplementationOnce(async (_repo, _query, channel) => {
    channel.onmessage({ generation: 2, total: 128, isLast: false });
    channel.onmessage({ generation: 2, total, isLast: true, workingTree: tree });
    return ok([]);
  });
  await repository.open("repo");
  await graph.load(id);
  pending.resolve(ok({ lane: 1, row: 0 }));
  await new Promise(resolve => setTimeout(resolve, 0));
  expect(graph.workingTreeRow).toEqual(tree);
});

it("keeps unchanged unpushed markers stable", async () => {
  await unpushed.refresh(id);
  let runs = 0;
  const stop = $effect.root(() => {
    $effect(() => { void unpushed.has("a"); runs++; });
  });
  flushSync();
  await unpushed.refresh(id);
  flushSync();
  stop();
  expect(runs).toBe(1);
});

it("avoids serializing equal views", () => {
  const view = structuredClone(graph.view);
  const spy = vi.spyOn(JSON, "stringify");
  graph.setView(view);
  const calls = spy.mock.calls.length;
  spy.mockRestore();
  expect(calls).toBe(0);
});

it("does not refresh note membership for unloaded windows arriving on the same walk", async () => {
  await repository.open("repo");
  graph.clear();
  graph.show(0, 200);
  await graph.load(id);
  const refresh = vi.fn();
  const stop = $effect.root(() => {
    $effect(() => {
      const repo = graph.walk?.generation == null ? undefined : graph.walk.repo;
      if (repo !== undefined) refresh(repo);
    });
  });
  flushSync();
  for (let i = 1; i <= 10; i++) {
    graph.show(i*200, i*200 + 200);
    await new Promise(resolve => setTimeout(resolve, 0));
    flushSync();
  }
  expect(graph.rowAt(2000)?.commit.oid).toBe("2000");
  graph.clear();
  flushSync();
  await graph.load(id);
  flushSync();
  stop();
  expect(refresh).toHaveBeenCalledTimes(2);
});

it("keeps paint independent of selection except in ancestry mode", async () => {
  const { GRAPH_MODE_DEFAULTS, paintRequest } = await import("$lib/graph-modes");
  const tips = Array.from({ length: 500 }, (_, i) => ({ name: String(i), oid: String(i), slot: i % 8 }));
  const selection = $state({ oid: "0" });
  let ancestry = $state(false);
  let updates = 0;
  let last: string | null = null;
  const stop = $effect.root(() => {
    $effect(() => {
      const paint = paintRequest({ ...GRAPH_MODE_DEFAULTS, ancestry }, tips, selection);
      last = paint?.ancestryOf ?? null;
      updates++;
    });
  });
  flushSync();
  for (let i = 1; i <= 20; i++) {
    selection.oid = String(i);
    flushSync();
  }
  const ordinary = updates;
  ancestry = true;
  flushSync();
  selection.oid = "21";
  flushSync();
  stop();
  expect(last).toBe("21");
  expect(ordinary).toBe(1);
});

it.each([
  ["wsl:Ubuntu", "//wsl.localhost/Ubuntu/home/user/repo"],
  ["local", "repo/modules/child"],
])("keeps the last merge layout on a burst opening %s %s", async (label, root) => {
  graph.clear();
  graph.show(0, 200);
  vi.clearAllMocks();
  const tree = { lane: 2, row: 0 };
  commands.backendLabels.mockResolvedValueOnce([label]);
  commands.openRepository.mockResolvedValueOnce(ok({ repo: id, root, branches: [] }));
  commands.graphWorkingTree.mockResolvedValueOnce(ok(null)).mockResolvedValueOnce(ok(tree));
  expect(await repository.open(root)).toBe(true);
  await graph.load(id);
  await vi.waitFor(() => expect(graph.workingTreeRow).toEqual(tree));
  expect(commands.openRepository).toHaveBeenCalledWith(root, null);
  expect(Object.values(commands).reduce((n, c) => n + c.mock.calls.length, 0)).toBe(10);
});
