import { describe, expect, it, vi } from "vitest";

const commands = {
  overlapWindow: vi.fn(async (_repo: number, base: string, window: string[]) => ({
    status: "ok",
    data: window.map((oid) => ({ oid, overlap: "heavy", isBase: oid === base, shared: [], sharedTotal: 0 })),
  })),
};
vi.mock("$lib/ipc/bindings", () => ({ commands }));

const { overlap } = await import("./overlap.svelte");
const REPO = 1 as import("$lib/ipc").RepoId;

// Back on Working Tree, the column still showed the last commit's overlaps and its "base".
describe("the Overlap column", () => {
  it("shows the rows of the commit selected, and none on the Working Tree", async () => {
    overlap.toggle();
    await overlap.load(REPO, "a", ["a", "b"]);

    expect(overlap.rowOf("b", "a")?.overlap).toBe("heavy");
    expect(overlap.rowOf("b", null)).toBeUndefined();
    expect(overlap.rowOf("b", "c"), "another commit, its rows not in yet").toBeUndefined();
    overlap.toggle();
  });
});

it("bounds the selected base cache across long scrolls", async () => {
  overlap.clear();
  if (!overlap.enabled) overlap.toggle();
  try {
    for (let i = 0; i < 50; i++) {
      await overlap.load(REPO, "a", Array.from({ length: 200 }, (_, j) => String(i * 200 + j)));
    }
    expect(overlap.rowOf("9999", "a")).toBeDefined();
    expect(overlap.rows.size).toBe(6144);
  } finally {
    overlap.clear();
    overlap.toggle();
  }
});

it("does not reuse overlap rows across repositories sharing a base", async () => {
  overlap.clear();
  if (!overlap.enabled) overlap.toggle();
  try {
    await overlap.load(REPO, "a", ["b"]);
    await overlap.load(2, "a", ["b"]);
    expect(commands.overlapWindow).toHaveBeenLastCalledWith(2, "a", ["b"]);
  } finally {
    overlap.clear();
    overlap.toggle();
  }
});

it("discards a pending base change when the user returns to cached rows", async () => {
  if (!overlap.enabled) overlap.toggle();
  try {
    await overlap.load(REPO, "a", ["b"]);
    const pending = overlap.load(REPO, "b", ["b"]);
    await overlap.load(REPO, "a", ["b"]);
    await pending;
    expect(overlap.rowOf("b", "a")).toBeDefined();
  } finally {
    overlap.clear();
    overlap.toggle();
  }
});
