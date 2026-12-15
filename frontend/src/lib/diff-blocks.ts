import { blockInline, type InlineOptions, type Range } from "./diff-inline";
import type { FoldEntry, Gap } from "./diff-fold";
import type { DiffRow } from "./ipc";

/**
 * The block model of a split diff: a file is a list of blocks, each a range of
 * lines on the left and one on the right. Adjacent deletes and inserts with no equal line
 * between are ONE `changed` block. Compact layout: a pane renders only its own lines, one after
 * another — there is no filler to even the sides out; the gutter between them draws the
 * connection (diff-band.ts) and scrolling lines the panes up by block anchors (diff-sync.ts).
 * Aligned layout (diff-aligned.ts) is another arrangement of the same blocks, with filler.
 *
 * Built once per diff (one pass, O(rows)); everything the view needs per frame is an index
 * into the lists below, never a rebuild.
 */

export type BlockKind = "equal" | "added" | "removed" | "changed" | "moved";

export interface Block {
  id: number;
  kind: BlockKind;
  /** 1-based first line; for an empty side, the line the block would sit before. */
  leftStart: number;
  leftLen: number;
  rightStart: number;
  rightLen: number;
  /** Where the block starts in each pane's row list, and how many rows it takes there.
      A fold takes one row on both sides whatever it hides. */
  leftRow: number;
  leftRows: number;
  rightRow: number;
  rightRows: number;
  unifiedRow: number;
  unifiedRows: number;
  /** A moved block: both halves share it. */
  moveId: number | null;
  /** The fold-block the rows came from (`FoldEntry.block`): what hunk actions are keyed by. */
  hunk: number;
  /** The change keys (`d:<old>` / `i:<new>`) the block's Stage, Unstage and Discard act on. */
  keys: { deletes: string[]; inserts: string[] };
  /** Set on the equal block that stands for a collapsed zone. */
  gap: Gap | null;
}

export interface PaneLine {
  kind: "line";
  line: number;
  text: string;
  block: number;
  blockKind: BlockKind;
  moveId: number | null;
  noNewline: boolean;
  key: string | null;
  /** Word ranges (UTF-16) painted over the line. */
  inline: Range[];
}

export interface PaneGap {
  kind: "gap";
  gap: Gap;
  block: number;
}

/** Aligned layout only: a row with no line of this side's, opposite a line of the other. It
    has no number, no sign, no text, and is never selected, searched or copied. */
export interface PaneFiller {
  kind: "filler";
  block: number;
  blockKind: BlockKind;
}

export type PaneRow = PaneLine | PaneGap | PaneFiller;

export interface UnifiedLine {
  kind: "line";
  type: "context" | "delete" | "insert";
  old: number | null;
  new: number | null;
  text: string;
  block: number;
  blockKind: BlockKind;
  moveId: number | null;
  noNewline: boolean;
  key: string | null;
  inline: Range[];
}

export type UnifiedRow = UnifiedLine | PaneGap;

export interface MovePair {
  moveId: number;
  left: number | null;
  right: number | null;
}

export interface BlockModel {
  blocks: Block[];
  left: PaneRow[];
  right: PaneRow[];
  unified: UnifiedRow[];
  moves: MovePair[];
}

type Del = Extract<DiffRow, { kind: "delete" }>;
type Ins = Extract<DiffRow, { kind: "insert" }>;
interface Segment {
  key: string;
  dels: Del[];
  inss: Ins[];
}

const NO_WORDS: Range[] = [];
Object.freeze(NO_WORDS);

function unifiedRows(blocks: Block[], left: PaneRow[], right: PaneRow[], count: number): UnifiedRow[] {
  const rows = new Array<UnifiedRow>(count);
  let at = 0;
  for (const b of blocks) {
    if (b.gap) {
      rows[at++] = left[b.leftRow] as PaneGap;
      continue;
    }
    if (b.kind === "equal") {
      for (let k = 0; k < b.unifiedRows; k++) {
        const old = left[b.leftRow + k] as PaneLine;
        const next = right[b.rightRow + k] as PaneLine;
        rows[at++] = {
          kind: "line", type: "context", old: old.line, new: next.line, text: old.text,
          block: b.id, blockKind: b.kind, moveId: null, noNewline: old.noNewline, key: null, inline: old.inline,
        };
      }
      continue;
    }
    for (let k = 0; k < b.unifiedRows; k++) {
      const old = k < b.leftRows ? left[b.leftRow + k] as PaneLine : null;
      const next = old ? null : right[b.rightRow + k - b.leftRows] as PaneLine;
      const line = old ?? next!;
      rows[at++] = {
        kind: "line", text: line.text, block: b.id, blockKind: b.kind, moveId: line.moveId,
        noNewline: line.noNewline, inline: line.inline, type: old ? "delete" : "insert",
        old: old?.line ?? null, new: next?.line ?? null, key: line.key,
      };
    }
  }
  return rows;
}

export function buildBlocks(entries: readonly FoldEntry[], opts: InlineOptions = {}): BlockModel {
  const blocks: Block[] = [];
  const left: PaneRow[] = [];
  const right: PaneRow[] = [];
  let unifiedCount = 0;
  const moves = new Map<number, MovePair>();
  let leftNext = 1;
  let rightNext = 1;

  const open = (kind: BlockKind, hunk: number, moveId: number | null = null): Block => {
    const b: Block = {
      id: blocks.length,
      kind,
      leftStart: leftNext,
      leftLen: 0,
      rightStart: rightNext,
      rightLen: 0,
      leftRow: left.length,
      leftRows: 0,
      rightRow: right.length,
      rightRows: 0,
      unifiedRow: unifiedCount,
      unifiedRows: 0,
      moveId,
      hunk,
      keys: { deletes: [], inserts: [] },
      gap: null,
    };
    blocks.push(b);
    return b;
  };
  const close = (b: Block) => {
    b.leftRows = left.length - b.leftRow;
    b.rightRows = right.length - b.rightRow;
    b.unifiedRows = b.kind === "equal" ? b.leftRows : b.leftRows + b.rightRows;
    unifiedCount += b.unifiedRows;
  };

  let equal: Block | null = null;
  let run: Segment[] = [];
  let runHunk = 0;

  const append = (b: Block, row: Del | Ins) => {
    const kind = b.kind;
    const deleting = row.kind === "delete";
    const line = deleting ? row.old : row.new;
    const key = deleting ? `d:${line}` : `i:${line}`;
    const text = row.text;
    const block = b.id;
    const moveId = row.moveId ?? null;
    const noNewline = row.noNewline ?? false;
    // Moved lines keep the engine's own ranges; the block-level pass is for `changed`.
    const inline = kind === "moved" ? ([...(row.inline ?? [])] as Range[]) : NO_WORDS;
    (deleting ? b.keys.deletes : b.keys.inserts).push(key);
    (deleting ? left : right).push({
      kind: "line", text, block, blockKind: kind, moveId, noNewline, inline, line, key,
    });
  };

  const flushRun = () => {
    if (!run.length) return;
    for (const seg of run) {
      const moved = seg.key !== "plain";
      const moveId = moved ? (seg.dels[0]?.moveId ?? seg.inss[0]?.moveId ?? null) : null;
      const kind: BlockKind = moved
        ? "moved"
        : seg.dels.length > 0 && seg.inss.length > 0
          ? "changed"
          : seg.dels.length > 0
            ? "removed"
            : "added";
      const b = open(kind, runHunk, moveId);
      if (seg.dels[0]) b.leftStart = seg.dels[0].old;
      if (seg.inss[0]) b.rightStart = seg.inss[0].new;
      for (const row of seg.dels) append(b, row);
      for (const row of seg.inss) append(b, row);
      b.leftLen = seg.dels.length;
      b.rightLen = seg.inss.length;
      leftNext = b.leftStart + b.leftLen;
      rightNext = b.rightStart + b.rightLen;
      close(b);

      if (kind === "changed") {
        const out = blockInline(
          seg.dels.map(row => row.text),
          seg.inss.map(row => row.text),
          opts,
        );
        if (out) {
          // Unified lists the block's deletes, then its inserts: the same ranges.
          for (let i = 0; i < b.leftRows; i++) {
            const ranges = out.left[i]!;
            (left[b.leftRow + i] as PaneLine).inline = ranges;
          }
          for (let i = 0; i < b.rightRows; i++) {
            const ranges = out.right[i]!;
            (right[b.rightRow + i] as PaneLine).inline = ranges;
          }
        }
      }
      if (moved && moveId !== null) {
        const pair = moves.get(moveId) ?? { moveId, left: null, right: null };
        if (seg.dels.length > 0) pair.left = b.id;
        else pair.right = b.id;
        moves.set(moveId, pair);
      }
    }
    run = [];
  };

  const closeEqual = () => {
    if (equal) close(equal);
    equal = null;
  };

  for (const entry of entries) {
    if (entry.kind === "gap") {
      flushRun();
      closeEqual();
      const g = entry.gap;
      leftNext = g.oldFrom;
      rightNext = g.newFrom;
      const b = open("equal", runHunk);
      b.gap = g;
      b.leftLen = b.rightLen = g.hidden;
      const gap: PaneGap = { kind: "gap", gap: g, block: b.id };
      left.push(gap);
      right.push(gap);
      close(b);
      leftNext = g.oldFrom + g.hidden;
      rightNext = g.newFrom + g.hidden;
      continue;
    }
    const row = entry.row;
    if (row.kind === "context") {
      flushRun();
      if (!equal) {
        leftNext = row.old;
        rightNext = row.new;
        equal = open("equal", entry.block);
      }
      const line: PaneLine = {
        kind: "line",
        line: row.old,
        text: row.text,
        block: equal.id,
        blockKind: "equal",
        moveId: null,
        noNewline: row.noNewline ?? false,
        key: null,
        inline: NO_WORDS,
      };
      left.push(line);
      right.push(row.old === row.new ? line : { ...line, line: row.new });
      equal.leftLen++;
      equal.rightLen++;
      leftNext = row.old + 1;
      rightNext = row.new + 1;
      continue;
    }
    closeEqual();
    if (run.length === 0) runHunk = entry.block;
    const key = row.moved === true ? `m:${row.kind}:${row.moveId ?? -1}` : "plain";
    let seg = run[run.length - 1];
    if (!seg || seg.key !== key) run.push((seg = { key, dels: [], inss: [] }));
    if (row.kind === "delete") seg.dels.push(row);
    else seg.inss.push(row);
  }
  flushRun();
  closeEqual();
  let unified: UnifiedRow[] | undefined;
  return {
    blocks, left, right,
    get unified() {
      return unified ??= unifiedRows(blocks, left, right, unifiedCount);
    },
    moves: [...moves.values()],
  };
}

/** The change keys of every block cut from one fold-block (`Block.hunk`): what a hunk
    strip's Stage, Unstage and Discard act on. */
export function hunkKeys(model: BlockModel, hunk: number): Set<string> {
  const keys = new Set<string>();
  for (const b of model.blocks) {
    if (b.hunk !== hunk || b.kind === "equal") continue;
    for (const k of b.keys.deletes) keys.add(k);
    for (const k of b.keys.inserts) keys.add(k);
  }
  return keys;
}

/** What F6 steps between: a run of non-equal blocks with nothing equal between them,
    as block ids (both ends included). */
export interface Change {
  from: number;
  to: number;
}

export function changes(model: BlockModel): Change[] {
  const out: Change[] = [];
  for (const b of model.blocks) {
    if (b.kind === "equal") continue;
    const last = out[out.length - 1];
    if (last && last.to === b.id - 1) last.to = b.id;
    else out.push({ from: b.id, to: b.id });
  }
  return out;
}

/** Where a change starts in each list: side by side each pane has its own row (compact, an
    insertion is one point on the left and its lines on the right; aligned, the same row).
    Rows count every display row above it: filler, fold and strip rows included. */
export function changeRows(model: BlockModel, change: Change): { left: number; right: number; unified: number } {
  const b = model.blocks[change.from]!;
  return { left: b.leftRow, right: b.rightRow, unified: b.unifiedRow };
}

/** Where a change starts in the list a jump scrolls: the left pane's rows side by side (an
    empty left side is the point the change sits at), the unified rows otherwise. */
export function changeRow(model: BlockModel, change: Change, unified: boolean): number {
  const b = model.blocks[change.from]!;
  return unified ? b.unifiedRow : b.leftRow;
}
