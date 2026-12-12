import { expect, it, vi } from "vitest";
import { workingTreeLane } from "./graph-geometry";
import { rowPaint } from "./graph-style";
import type { GraphOverlay, RepoId } from "./ipc";

vi.mock("$lib/ipc", () => ({ graphOverlay: vi.fn() }));
const { GraphOverlayStore } = await import("$stores/graph-overlay.svelte");
const block = (start: number): GraphOverlay => ({
  start, total: 310000, nodeLanes: [0, 0], nodeStyles: [0, 0], segmentFirst: [0, 0, 0],
  segmentLanes: [], segmentStyles: [], folds: [],
});

it("does not copy empty segment columns or materialize filtered lane lists", () => {
  const segments = [{ from: 0, span: "top" }];
  const filter = vi.spyOn(segments, "filter");
  expect(workingTreeLane(0, segments)).toBe(1);
  const overlay = block(0);
  const lanes = vi.spyOn(overlay.segmentLanes, "slice");
  const styles = vi.spyOn(overlay.segmentStyles, "slice");
  rowPaint(overlay, 0);
  rowPaint(overlay, 1);
  expect([filter.mock.calls.length, lanes.mock.calls.length + styles.mock.calls.length]).toEqual([0, 0]);
});

it("evicts throttle entries with the overlay and avoids per-row fold searches", async () => {
  const timestamps = new Set<number>();
  const folds = Array.from({ length: 64 }, (_, row) => ({ row, hidden: row + 1 }));
  const find = vi.spyOn(folds, "find");
  const store = new GraphOverlayStore(async (_, __, start) => ({ ...block(start), folds }), () => -123);
  const request = { tips: [] };
  const set = Map.prototype.set;
  const remove = Map.prototype.delete;
  const watched = new WeakSet<Map<unknown, unknown>>();
  const s = vi.spyOn(Map.prototype, "set").mockImplementation(function(this: Map<number, number>, k, v) {
    if (v === -123) {
      timestamps.add(k);
      watched.add(this);
    }
    return set.call(this, k, v);
  });
  const d = vi.spyOn(Map.prototype, "delete").mockImplementation(function(this: Map<number, number>, k) {
    if (watched.has(this)) timestamps.delete(k);
    return remove.call(this, k);
  });
  let sum = 0;
  try {
    for (let i = 0; i < 100; i++) {
      store.show({ repo: 1 as RepoId, generation: 1, start: i*128, end: i*128 + 128, total: 310000,
        complete: true, request, base: null, kept: 0 });
      await Promise.resolve();
      if (i === 0) for (let j = 0; j < 128; j++) sum += store.foldAt(j);
    }
  } finally {
    s.mockRestore();
    d.mockRestore();
  }
  expect(sum).toBe(2080);
  expect([timestamps.size, find.mock.calls.length]).toEqual([48, 0]);
});

it("does not let a previous instance of the same view replace fresh overlay data", async () => {
  const first = Promise.withResolvers<GraphOverlay>();
  const fresh = { ...block(0), folds: [{ row: 0, hidden: 7 }] };
  const store = new GraphOverlayStore(vi.fn().mockReturnValueOnce(first.promise).mockResolvedValue(fresh));
  const view = { repo: 1, generation: 1, start: 0, end: 1, total: 1,
    complete: true, request: { tips: [] }, base: null, kept: 0 };
  store.show(view);
  store.clear();
  store.show(view);
  await Promise.resolve();
  first.resolve(block(0));
  await first.promise;
  expect(store.foldAt(0)).toBe(7);
});
