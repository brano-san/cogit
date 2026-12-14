import { expect, it } from "vitest";
import { flatten } from "./tree";
import { buildBlocks } from "./diff-blocks";
import { alignModel } from "./diff-aligned";
import { WrapEstimate } from "./diff-wrap";
import type { FoldEntry } from "./diff-fold";

function retained<T>(make: () => T): T {
  globalThis.gc?.();
  const before = process.memoryUsage().heapUsed;
  const result = make();
  globalThis.gc?.();
  console.log("heap delta (bytes)", process.memoryUsage().heapUsed - before);
  return result;
}

it.runIf(typeof globalThis.gc === "function")("retained tree", () => {
  const nodes = Array.from({ length: 60000 }, (_, i) => ({ id: String(i), depth: i % 100 ? 1 : 0, children: i % 100 === 0 }));
  const shown = retained(() => flatten(nodes, new Set()));
  expect(shown.length).toBe(60000);
});

it.runIf(typeof globalThis.gc === "function")("bounds cached text across large wrapped files", () => {
  let probes = 0;
  const first = "100000" + " x".repeat(447);
  const estimate = retained(() => {
    const est = new WrapEstimate(() => { probes++; return 8; });
    for (let i = 0; i < 20_000; i++) est.rows(String(100000 + i) + " x".repeat(447), 500);
    return est;
  });
  const before = probes;
  expect(estimate.rows(first, 500)).toBe(15);
  expect(probes).toBeGreaterThan(before);
  const again = probes;
  expect(estimate.rows(first, 500)).toBe(15);
  expect(probes).toBe(again);
});

it.runIf(typeof globalThis.gc === "function")("retained added file", () => {
  const entries = Array.from({ length: 20000 }, (_, i): FoldEntry => ({
    kind: "row", block: 0, row: { kind: "insert", text: "let value = " + i, new: i + 1, inline: [] },
  }));
  const aligned = retained(() => alignModel(buildBlocks(entries)));
  expect(aligned.left.length).toBe(20000);
});
