import { expect, it, vi } from "vitest";
import { rankCommands } from "./palette";
import { nextChange } from "./investigate/blame";
import { itemFor, type NavItem } from "./investigate/navigation";
import { searchRows } from "./diff-rows";

it("normalizes the command query only once", () => {
  const commands = Array.from({ length: 200 }, (_, i) => ({ id: String(i), title: "Command " + i, synonyms: ["action"], run() {} }));
  const trim = vi.spyOn(String.prototype, "trim");
  const results = rankCommands(commands, " act ", []);
  const calls = trim.mock.calls.length;
  trim.mockRestore();
  expect(results.length).toBe(200);
  expect(calls).toBe(1);
});

it("steps back in a long blame without reading every block", () => {
  let reads = 0;
  const blocks = Array.from({ length: 10000 }, (_, i) => ({ start: i*2, get end() { reads++; return i*2+1; } }));
  expect(nextChange(blocks, 19000, -1)).toBe(18998);
  expect(reads).toBeLessThan(15);
});

it("finds the rename fallback in one scan", () => {
  let reads = 0;
  const items = Array.from({ length: 50000 }, (_, i) => ({
    kind: "commit", row: { path: "old", get oid() { reads++; return String(i); } },
  })) as NavItem[];
  expect(itemFor(items, "new", "49999")).toBe(49999);
  expect(reads).toBe(50000);
});

it("reuses a search pattern across both sides and resets the match position", () => {
  const lines = Array.from({ length: 20000 }, () => ["left", "right"] as const);
  const match = vi.spyOn(String.prototype, "matchAll");
  const hits = searchRows(lines, "t");
  const calls = match.mock.calls.length;
  match.mockRestore();
  expect(hits.length).toBe(40000);
  expect(hits.at(-1)).toEqual({ index: 19999, side: "right", from: 4, to: 5 });
  expect(calls).toBe(0);
});
