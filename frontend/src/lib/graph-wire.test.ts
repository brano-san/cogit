import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it, vi } from "vitest";
import { decodeBase64Window, decodeWindow } from "./graph-wire";

/** Written by `crates/app_state/tests/graph_wire.rs` from the window described there. */
function golden(): ArrayBuffer {
  const file = readFileSync(fileURLToPath(new URL("./graph-wire.golden.bin", import.meta.url)));
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("graph window format", () => {
  it.each([[1, 40, [24, 24]], [6, 8, [24]], [6, 128, [24, 24, 24, 24, 24, 8]]] as const)(
    "bounds decoding with %i lanes and %i CJK rows read out of 128",
    (lanes, read, pages) => {
      const rows = 128;
      const summary = "修正提交摘要文本内容".repeat(2);
      const text = new TextEncoder().encode((summary + "John Doeuser@example.test").repeat(rows));
      const segments = lanes * rows;
      const first = 32 + 8 * rows;
      const offsets = first + 8 * (rows + 1);
      const layout = offsets + 4 * (3 * rows + 1) + 4 * rows;
      const bytes = new ArrayBuffer(layout + 6 * rows + 6 * segments + 40 * rows + text.length);
      new Uint32Array(bytes, 0, 8).set([3, 0, rows, 50_000, 1, segments, text.length, 40]);
      const starts = new Uint32Array(bytes, first, rows + 1);
      const fields = new Uint32Array(bytes, offsets, 3 * rows + 1);
      new Uint16Array(bytes, layout + rows * 2, rows).fill(lanes);
      const from = new Uint16Array(bytes, layout + rows * 4, segments);
      const to = new Uint16Array(bytes, layout + rows * 4 + segments * 2, segments);
      new Uint8Array(bytes, layout + rows * 6 + segments * 5, segments).fill(2);
      for (let i = 0; i < segments; i++) from[i] = to[i] = i % lanes;
      for (let i = 0; i < rows; i++) {
        starts[i + 1] = (i + 1) * lanes;
        const start = fields[3 * i]!;
        fields.set([start + 60, start + 68, start + 85], 3 * i + 1);
      }
      new Uint8Array(bytes, bytes.byteLength - text.length).set(text);
      const block = decodeWindow(bytes)!;
      const decode = vi.spyOn(TextDecoder.prototype, "decode");
      try {
        block.oid(0);
        expect(decode).toHaveBeenCalledOnce();
        const lanesInOrder = Array.from({ length: lanes }, (_, j) => j);
        for (let i = 0; i < read; i++) {
          const entry = block.entry(i);
          expect(entry.commit).toMatchObject({ summary, authorName: "John Doe", authorEmail: "user@example.test" });
          expect(entry.layout.segments.map((s) => s.from)).toEqual(lanesInOrder);
        }
        expect(decode.mock.calls.map(([input]) => input?.byteLength)).toEqual([rows * 40, ...pages.map((n) => n * 85)]);
      } finally {
        decode.mockRestore();
      }
    },
  );

  it("reuses text pages across jumps between ASCII, UTF-8 and a short last page", () => {
    const rows = 49;
    const fields = Array.from({ length: rows }, (_, i) =>
      [i < 24 ? "fix " + i : "修正 🦀 " + i, "A" + i, i + "@example.test", i === 47 ? "Élodie" : ""],
    );
    const text = new TextEncoder().encode(fields.flat().join(""));
    const start = 32 + 8 * rows + 8 * (rows + 1);
    const bytes = new ArrayBuffer(start + 4 * (rows * 4 + 1) + rows * (10 + 40) + text.length);
    new Uint32Array(bytes, 0, 8).set([3, 0, rows, rows, 3, 0, text.length, 40]);
    const offsets = new Uint32Array(bytes, start, rows * 4 + 1);
    fields.flat().forEach((value, i) => offsets[i + 1] = offsets[i]! + Buffer.byteLength(value));
    new Uint8Array(bytes, bytes.byteLength - text.length).set(text);
    const block = decodeWindow(bytes)!;
    const decode = vi.spyOn(TextDecoder.prototype, "decode");
    try {
      for (const i of [48, 24, 0, 47, 23, 24]) {
        const [summary, authorName, authorEmail, committer] = fields[i]!;
        expect(block.entry(i).commit).toMatchObject({ summary, authorName, authorEmail, committerIdentity: committer || undefined });
      }
      expect(decode).toHaveBeenCalledTimes(4);
    } finally {
      decode.mockRestore();
    }
  });

  it("decodes a text column on first use and maps byte offsets to UTF-16 in either row order", () => {
    const load = (fields: string[]) => {
      const source = new Uint8Array(golden());
      const header = new Uint32Array(source.buffer, 0, 8);
      const count = header[2]!;
      const start = source.length - header[6]!;
      const data = new TextEncoder().encode(fields.join(""));
      const bytes = new Uint8Array(start + data.length);
      bytes.set(source.subarray(0, start));
      bytes.set(data, start);
      new Uint32Array(bytes.buffer, 0, 8)[6] = data.length;
      const offsets = new Uint32Array(bytes.buffer, 32 + count * 8 + (count + 1) * 8, fields.length + 1);
      fields.forEach((field, i) => offsets[i + 1] = offsets[i]! + Buffer.byteLength(field));
      return decodeWindow(bytes.buffer)!;
    };
    for (const summary of ["fix", "修正 🦀", "e\u0301"]) {
      const block = load([summary, "A", "a", "", "next", "B", "b", "C"]);
      const decode = vi.spyOn(TextDecoder.prototype, "decode");
      try {
        expect(block.oid(1)).toBe("b".repeat(40));
        expect(decode).toHaveBeenCalledOnce();
        expect(block.entry(1).commit).toMatchObject({ summary: "next", authorName: "B", committerIdentity: "C" });
        expect(block.entry(0).commit).toMatchObject({ summary, authorEmail: "a", committerIdentity: undefined });
        expect(decode).toHaveBeenCalledTimes(3);
      } finally {
        decode.mockRestore();
      }
    }
    for (const summary of ["\uFEFFfirst", "a".repeat(33000), "a\uFFFDb"]) {
      const block = load([summary, "A", "a", "", "next", "\uFEFFB", "b", "C"]);
      expect(block.entry(0).commit.summary).toBe(summary.replace(/^\uFEFF/, ""));
      expect(block.entry(1).commit.authorName).toBe("B");
    }
  });

  it("shares only identical straight through lines within a block", () => {
    const bytes = golden();
    const header = new Uint32Array(bytes, 0, 8);
    const rows = header[2]!;
    const count = header[5]!;
    const linksAt = 32 + rows * 8 + (rows + 1) * 4;
    const links = new Uint32Array(bytes, linksAt, rows + 1)[rows]!;
    const first = linksAt + 4 * (rows + 1 + 4 * rows + 1 + rows) + 4 * rows;
    const flagsAt = first + 4 * count + 2 * links + 2 * rows + count;
    new Uint16Array(bytes, first, 2 * count).fill(1);
    new Uint8Array(bytes, flagsAt - count, count).fill(3);
    new Uint8Array(bytes, flagsAt, count).fill(2);
    const block = decodeWindow(bytes)!;
    const straight = block.entry(1).layout.segments[0]!;
    expect(block.entry(0).layout.segments[0]).toBe(straight);
    expect(Object.isFrozen(straight)).toBe(true);
    for (const [at, value, field] of [
      [flagsAt + 2, 6, { primary: true }],
      [flagsAt + 2, 10, { arrow: true }],
      [flagsAt + 2, 0, { span: "top" }],
      [flagsAt - 1, 4, { color: 4 }],
      [first + 2 * count + 4, 2, { to: 2 }],
    ] as const) {
      const changed = bytes.slice(0);
      new Uint8Array(changed)[at] = value;
      const variant = decodeWindow(changed)!;
      const previous = variant.entry(0).layout.segments[0];
      const next = variant.entry(1).layout.segments[0];
      expect(next).not.toBe(previous);
      expect(next).toMatchObject(field);
    }
  });

  it("reuses the decoded id column for reads following a lookup", () => {
    const block = decodeWindow(golden())!;
    const decode = vi.spyOn(TextDecoder.prototype, "decode");
    try {
      expect(block.find("b".repeat(40))).toBe(1);
      expect(block.oid(0)).toBe("a".repeat(40));
      expect(block.oid(1)).toBe("b".repeat(40));
      expect(decode).toHaveBeenCalledOnce();
    } finally {
      decode.mockRestore();
    }
  });
  it("reads the window the Rust side wrote", () => {
    const block = decodeWindow(golden())!;

    expect([block.start, block.total, block.complete, block.length]).toEqual([40, 1000, false, 2]);
    expect(block.entry(0)).toEqual({
      commit: {
        oid: "a".repeat(40),
        summary: "Merge branch 'feature'",
        authorName: "Ann",
        authorEmail: "ann@example.com",
        timestamp: 1_700_000_000,
        tzOffsetMinutes: 180,
      },
      layout: {
        row: 40,
        lane: 0,
        color: 0,
        kind: "merge",
        primary: true,
        width: 2,
        segments: [
          { from: 0, to: 0, span: "bottom", primary: true, color: 0, arrow: false },
          { from: 0, to: 1, span: "bottom", primary: false, color: 0, arrow: false },
        ],
        links: [],
      },
    });
  });

  it("keeps text that is not ASCII and time zones west of Greenwich", () => {
    const row = decodeWindow(golden())!.entry(1);

    expect(row.commit.summary).toBe("Übersicht — 修正");
    expect(row.commit.committerIdentity).toBe("Élodie <elodie@example.com>");
    expect(row.commit.tzOffsetMinutes).toBe(-300);
    expect(row.layout).toMatchObject({ row: 41, lane: 1, color: 3, kind: "root", primary: false });
    expect(row.layout.segments).toEqual([{ from: 1, to: 1, span: "top", primary: false, color: 1, arrow: true }]);
    expect(row.layout.links).toEqual([{ segment: 0, oid: "c".repeat(40) }]);
  });

  it("reads a complete header-only window", () => {
    const empty = new Uint32Array([3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);

    expect(decodeWindow(empty.buffer)).toMatchObject({ complete: true, length: 0 });
  });

  it("decodes a row once, however often it is asked for", () => {
    const block = decodeWindow(golden())!;

    expect(block.entry(1)).toBe(block.entry(1));
    expect(block.oid(1)).toBe("b".repeat(40));
  });

  it("finds a row by its whole object id only", () => {
    const block = decodeWindow(golden())!;

    expect(block.find("b".repeat(40))).toBe(1);
    expect(block.find("b".repeat(7))).toBe(-1);
    expect(block.find("a".repeat(20) + "b".repeat(20))).toBe(-1);
    expect(block.find("c".repeat(40)), "the far end of a link is not a row here").toBe(-1);
  });

  it("reads an empty buffer as a window of a replaced graph", () => {
    expect(decodeWindow(new ArrayBuffer(0))).toBeNull();
    expect(decodeBase64Window("")).toBeNull();
  });

  it("reads the window from the base64 text it crosses the bridge as", () => {
    const text = Buffer.from(golden()).toString("base64");

    expect(decodeBase64Window(text)!.entry(1)).toEqual(decodeWindow(golden())!.entry(1));
  });
});
