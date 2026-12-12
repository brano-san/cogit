import { expect, it, vi } from "vitest";
import { flushSync } from "svelte";
const ipc = vi.hoisted(() => ({
  commitNotes: vi.fn(async () => [{ namespace: "commits", text: "note" }]),
  notedCommits: vi.fn(async () => ["a"]),
  commitSignatures: vi.fn(async (_id: number, rows: string[]) => rows.map(oid => ({ oid, status: "G", signer: "A" }))),
  ciStatuses: vi.fn(async () => ({ statuses: [{ sha: "a", state: "pending" }], retryMs: 3000 })),
}));
vi.mock("$lib/ipc/ref-ops", () => ipc);
vi.mock("$lib/ipc", () => ipc);
vi.mock("$lib/ipc/file-menus", () => ({}));
vi.mock("$stores/errors.svelte", () => ({}));
const { signatures } = await import("./signatures.svelte");
const { NotedCommits } = await import("./noted-commits.svelte");
const { ciStatus } = await import("./ci-status.svelte");

it("bounds signature history and rereads evicted signatures", async () => {
  for (let i = 0; i < 50; i++) await signatures.load(1, Array.from({ length: 200 }, (_, j) => String(i*200+j)));
  expect(signatures.statuses.has("9999")).toBe(true);
  expect(signatures.statuses.size).toBe(6144);
  await signatures.load(1, ["0"]);
  expect(ipc.commitSignatures).toHaveBeenCalledTimes(51);
});

it("shares tooltip reads, updates in place and releases notes on close", async () => {
  const notes = new NotedCommits();
  await notes.refresh(1);
  await Promise.all([notes.load("a"), notes.load("a")]);
  const maps = new Set([notes.texts]);
  for (let i = 0; i < 100; i++) {
    await notes.load(String(i));
    maps.add(notes.texts);
  }
  expect(notes.texts.get("a")).toBe("note");
  notes.clear();
  expect([ipc.commitNotes.mock.calls.length, maps.size, notes.texts.size]).toEqual([101, 1, 0]);
});

it("does not invalidate identical check results on a poll", async () => {
  vi.useFakeTimers();
  try {
    ciStatus.setWindow(1, "graph", [{ sha: "a", remote: null }]);
    await vi.advanceTimersByTimeAsync(250);
    let runs = 0;
    const stop = $effect.root(() => {
      $effect(() => { void ciStatus.look("a"); runs++; });
    });
    flushSync();
    await vi.advanceTimersByTimeAsync(3000);
    flushSync();
    stop();
    expect(ipc.ciStatuses).toHaveBeenCalledTimes(2);
    expect(runs).toBe(1);
  } finally {
    ciStatus.clear();
    vi.useRealTimers();
  }
});

it("ignores a signature batch from before the same repository reopened", async () => {
  const pending = signatures.load(1, ["previous"]);
  signatures.clear();
  await signatures.load(1, ["current"]);
  await pending;
  expect([...signatures.statuses.keys()]).toEqual(["current"]);
});
