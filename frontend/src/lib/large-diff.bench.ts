import { it } from "vitest";
import { foldDiff } from "./diff-fold";
import { buildBlocks } from "./diff-blocks";
import { alignModel } from "./diff-aligned";
import { searchablePanes, searchRows } from "./diff-rows";
import { blockInline } from "./diff-inline";
import { mergePieces } from "./highlight";
import type { DiffRow } from "./ipc";

const rows: DiffRow[] = [];
for (let i = 1; i <= 20000; i++) {
  if (i % 40) rows.push({ kind: "context", old: i, new: i, text: "const item = " + i });
  else {
    rows.push({ kind: "delete", old: i, text: "return oldValue " + i, inline: [] });
    rows.push({ kind: "insert", new: i, text: "return newValue " + i, inline: [] });
  }
}
const input = {
  oldTotal: 20000, newTotal: 20000, context: Infinity, revealed: [],
  hunks: [{ oldStart: 1, newStart: 1, oldLines: 20000, newLines: 20000, header: "", rows }],
};
const model = buildBlocks(foldDiff(input));
const rewrite = Array.from({ length: 10000 }, (_, i) => "let item = value + " + i);
const options = { time: 400, iterations: 8 };

it("diff preparation", { timeout: 30000 }, async ({ bench }) => {
  await bench("20k split aligned", () => {
    alignModel(buildBlocks(foldDiff(input)));
  }).run(options);
  await bench("20k alignment only", () => { alignModel(model); }).run(options);
  await bench("20k unified", () => { void buildBlocks(foldDiff(input)).unified; }).run(options);
  await bench("20k dense search", () => { searchRows(searchablePanes(model, false), "e"); }).run(options);
  await bench("20k plain pieces", () => {
    for (const row of rows) if (row.kind === "context") mergePieces(row.text, [], []);
  }).run(options);
  await bench("20k over-budget inline", () => { blockInline(rewrite, rewrite); }).run(options);
  await bench("20k folded", () => { foldDiff({ ...input, context: 3 }); }).run(options);
});
