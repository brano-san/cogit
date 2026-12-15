import { diffTokens, paneTokens } from "./diff-highlight";
import { expect, it, vi } from "vitest";
import { changeSteps, foldDiff, type FoldEntry } from "./diff-fold";
import { discardsWholeNewFile } from "./diff-selection";
import { blockInline } from "./diff-inline";
import { alignLines } from "./diff-align";
import { alignModel } from "./diff-aligned";
import { buildBlocks } from "./diff-blocks";
import { wrappedRows, fontEstimate } from "./diff-wrap";
import { highlightLines, mergePieces } from "./highlight";
import { splitRows } from "./diff-edit-rows";
import type { DiffRow } from "./ipc";

const n = 20000;
const header = { header: "", oldStart: 1, newStart: 1, oldLines: n, newLines: n };
const rows = Array.from({ length: n }, (_, i) => ({ kind: "insert" as const, new: i+1, inline: [], text: "return " + i }));
const context = rows.map((row, i) => ({ kind: "context" as const, old: i+1, new: i+1, text: row.text }));
const entries = (rows: DiffRow[]): FoldEntry[] => rows.map(row => ({ kind: "row", block: 0, row }));

it("shares unchanged pane rows without losing shifted line numbers", () => {
  const model = buildBlocks(entries(context));
  expect(new Set([...model.left, ...model.right]).size).toBe(n);
  expect(alignModel(model)).toBe(model);
  const shifted = buildBlocks(entries([rows[0]!, { ...context[0]!, new: 2 }]));
  expect(shifted.left[0]).toMatchObject({ line: 1 });
  expect(shifted.right[1]).toMatchObject({ line: 2 });
  expect(alignModel(shifted).left[0]?.kind).toBe("filler");
});

it("aligns a split diff without requesting unified rows and reuses them on demand", () => {
  const model = buildBlocks(entries(rows));
  const read = vi.spyOn(model, "unified", "get");
  const aligned = alignModel(model);
  expect(aligned.left[0]?.kind).toBe("filler");
  expect(read).not.toHaveBeenCalled();
  const unified = aligned.unified;
  expect(unified).toBe(model.unified);
  expect(unified).toHaveLength(n);
  expect(unified[0]).toMatchObject({ type: "insert", old: null, new: 1 });
});

it("reads each added line number once for both panes and its key after opening the block", () => {
  let reads = 0;
  const added = rows.map(row => ({ ...row, get new() { reads++; return row.new; } }));
  const model = buildBlocks(entries(added));
  expect(reads).toBe(n + 1);
  expect(model.right.at(-1)).toMatchObject({ line: n, key: `i:${n}` });
  expect(model.unified.at(-1)).toMatchObject({ old: null, new: n, key: `i:${n}` });
  expect(model.blocks[0]?.keys.inserts.at(-1)).toBe(`i:${n}`);
});

it("navigates ordered starts and rejects a partial file without scanning to the end", () => {
  let reads = 0;
  const starts = new Proxy(Array.from({ length: n }, (_, i) => i*2), {
    get(target, key, receiver) {
      if (/^\d+$/.test(String(key))) reads++;
      return Reflect.get(target, key, receiver);
    },
  });
  expect(changeSteps(starts, 100, 120, 2)).toEqual({ prev: 50, next: 52 });
  let inserts = 0;
  const additions = rows.map(row => ({ ...row, get new() { inserts++; return row.new; } }));
  expect(discardsWholeNewFile({ oldTotal: 0, newTotal: n, hunks: [{ ...header, rows: additions }] }, new Set(["i:2"]))).toBe(false);
  expect([reads, inserts]).toEqual([15,1]);
});

it("finds the last hidden declaration without copying context runs", () => {
  let reads = 0;
  const lines = context.map(row => ({ ...row, get text() { reads++; return row.text; } }));
  const slice = vi.spyOn(lines, "slice");
  const folded = foldDiff({ hunks: [{ ...header, rows: lines }], oldTotal: n, newTotal: n, context: 3, revealed: [] });
  expect(folded[0]).toMatchObject({ kind: "gap", gap: { hidden: n, context: "return 19999" } });
  expect([reads, slice.mock.calls.length]).toEqual([1,0]);
});

it("shares empty word marks, editor marks, plain tokens and aligned fillers", () => {
  const model = buildBlocks(entries(rows));
  const aligned = alignModel(model);
  const inline = new Set(model.right.map(row => row.kind === "line" && row.inline));
  const edit = splitRows(model.right, {
    flash: null, hits: () => [], current: () => false, fold: () => { throw Error("unexpected fold"); },
  });
  const marks = new Set(edit.map(row => row.kind === "code" && row.marks));
  const tokens = highlightLines(rows.map(row => row.text), null);
  expect([inline.size, marks.size, new Set(tokens).size, new Set(aligned.left).size]).toEqual([1,1,1,1]);
  expect(mergePieces("plain", [], [])).toEqual([{ text: "plain", start: 0, cls: "", hit: false, changed: false }]);
});

function doubles(run: () => void) {
  let bytes = 0;
  vi.stubGlobal("Float64Array", new Proxy(Float64Array, {
    construct(target, args) {
      const result = Reflect.construct(target, args);
      bytes += result.byteLength;
      return result;
    },
  }));
  try { run(); } finally { vi.unstubAllGlobals(); }
  return bytes;
}

it("uses a single prefix table for wrapped rows and rolling alignment scores", () => {
  const pixels = doubles(() => expect(wrappedRows(new Uint32Array(n).fill(2), 16).total).toBe(n*32));
  const lines = rows.slice(0,100).map(row => row.text);
  const scores = doubles(() => expect(alignLines(lines, lines).length).toBe(100));
  expect([pixels, scores]).toEqual([160008,1616]);
});

it("stores only reachable diagonals and skips rewrite analysis for ordinary edits", () => {
  const slice = vi.spyOn(Int32Array.prototype, "slice");
  const set = vi.spyOn(Map.prototype, "set");
  const result = blockInline(["const answer = old"], ["const answer = next"]);
  const pairs = set.mock.calls.filter(([key]) => typeof key === "number").length;
  set.mockRestore();
  const bytes = slice.mock.results.reduce((n, r) => n + r.value.byteLength, 0);
  slice.mockRestore();
  expect(result?.left).toEqual([[[15,18]]]);
  expect([bytes, pairs]).toEqual([16,0]);
});

it("bounds fonts while preserving recent measurement tables", () => {
  vi.stubGlobal("document", { createElement: () => ({ getContext: () => null }) });
  try {
    const first = Array.from({ length: 10 }, (_, i) => fontEstimate("font" + i, 8));
    let retained = 0;
    for (let i = 9; i >= 0; i--) if (first[i] === fontEstimate("font" + i, 8)) retained++;
    expect(retained).toBe(4);
  } finally { vi.unstubAllGlobals(); }
});

it("leaves unhighlighted fragments alone until a grammar is ready", () => {
  const shown = vi.fn(() => entries(context));
  const tokens = diffTokens({ hunks: [{ ...header, rows: context }], language: null, oldText: null, newText: null }, shown);
  expect(paneTokens(tokens, "right", 1, context[0]!.text, 1)).toEqual([]);
  expect(shown).not.toHaveBeenCalled();
});

it("avoids copying changed blocks and pairing an over-limit rewrite", () => {
  const deletes = rows.slice(0, 10000).map(row => ({ kind: "delete" as const, old: row.new, inline: [], text: row.text }));
  const input = entries([...deletes, ...rows.slice(0,10000)]);
  const slice = vi.spyOn(Array.prototype, "slice");
  const model = buildBlocks(input);
  const copies = slice.mock.results.filter(r => r.value.length === 10000).length;
  slice.mockRestore();
  const from = vi.spyOn(Array, "from");
  const aligned = alignModel(model);
  const pairs = from.mock.results.reduce((n, r) => n + r.value.length, 0);
  from.mockRestore();
  expect(aligned.right[9999]).toMatchObject({ kind: "line", line: 10000 });
  expect([copies, pairs]).toEqual([0, 0]);
});
