import type { CommitRow, GraphRow, Segment } from "$lib/ipc";

/** A commit as the list shows it; parents stay in Rust, the list never draws from them. */
export type GraphCommit = Omit<CommitRow, "parents">;

export interface GraphEntry {
  commit: GraphCommit;
  layout: GraphRow;
}

/** A window of the graph as it came over: columns over one buffer, decoded row by row. */
export interface GraphBlock {
  start: number;
  total: number;
  complete: boolean;
  length: number;
  oid(row: number): string;
  /** The row of `oid` in this block, or -1. */
  find(oid: string): number;
  entry(row: number): GraphEntry;
}

const VERSION = 3;
const KINDS: readonly GraphRow["kind"][] = ["normal", "merge", "root", "workingTree"];
const SPANS: readonly Segment["span"][] = ["top", "bottom", "through"];
const THROUGH = SPANS.indexOf("through");
const utf8 = new TextDecoder();
const MAX_COLUMN_BYTES = 32 * 1024;
const TEXT_PAGE_ROWS = 24;
const NO_LINKS: GraphRow["links"] = [];
Object.freeze(NO_LINKS);

type View<T> = new (buffer: ArrayBuffer, offset: number, length: number) => T;

function decodeTextPage(bytes: Uint8Array, starts: Uint32Array, first: number, last: number) {
  const offset = starts[first]!;
  const end = starts[last]!;
  if (bytes.length > MAX_COLUMN_BYTES || end > bytes.length) return null;
  const text = utf8.decode(bytes.subarray(offset, end));
  if (text.length === end - offset) return { text, offsets: starts, first: 0, offset };
  if (text.includes("\uFEFF") || text.includes("\uFFFD")) return null;

  const offsets = new Array<number>(last - first + 1);
  offsets[0] = 0;
  let byte = offset;
  let extraBytes = 0;
  for (let i = first + 1; i <= last; i++) {
    const stop = starts[i]!;
    if (stop > end) return null;
    while (byte < stop) {
      const lead = bytes[byte++]!;
      if (lead < 0x80) continue;
      byte += lead < 0xe0 ? 1 : lead < 0xf0 ? 2 : 3;
      extraBytes += lead < 0xe0 ? 1 : 2;
    }
    if (byte !== stop) return null;
    offsets[i - first] = stop - offset - extraBytes;
  }
  return end - offset - extraBytes === text.length ? { text, offsets, first, offset: 0 } : null;
}

/** The window as it crosses `postMessage`: base64 of the columns (R-194). */
export function decodeBase64Window(text: string): GraphBlock | null {
  const native = (Uint8Array as unknown as { fromBase64?: (s: string) => Uint8Array }).fromBase64;
  if (native) return decodeWindow(native(text).buffer as ArrayBuffer);
  const raw = atob(text);
  const bytes = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return decodeWindow(bytes.buffer);
}

/** The layout is in `crates/app_state/src/graph_wire.rs`. An empty buffer is a window
    of a graph that was replaced before it was asked for. */
export function decodeWindow(buffer: ArrayBuffer): GraphBlock | null {
  if (buffer.byteLength === 0) return null;
  const [version, start, rows, total, windowFlags, segments, textBytes, oidBytes] = new Uint32Array(buffer, 0, 8);
  if (version !== VERSION) throw new Error(`graph window format ${version}, expected ${VERSION}`);
  const hasCommitter = (windowFlags! & 2) !== 0;
  const fields = hasCommitter ? 4 : 3;

  let at = 32;
  function take<T>(Kind: View<T> & { BYTES_PER_ELEMENT: number }, length: number): T {
    const view = new Kind(buffer, at, length);
    at += length * Kind.BYTES_PER_ELEMENT;
    return view;
  }
  const time = take(Float64Array, rows!);
  const firstSegment = take(Uint32Array, rows! + 1);
  const firstLink = take(Uint32Array, rows! + 1);
  const links = firstLink[rows!]!;
  const textAt = take(Uint32Array, rows! * fields + 1);
  const zone = take(Int32Array, rows!);
  const lane = take(Uint16Array, rows!);
  const width = take(Uint16Array, rows!);
  const from = take(Uint16Array, segments!);
  const to = take(Uint16Array, segments!);
  const linkSegment = take(Uint16Array, links);
  const colour = take(Uint8Array, rows!);
  const flags = take(Uint8Array, rows!);
  const segmentColour = take(Uint8Array, segments!);
  const segmentFlags = take(Uint8Array, segments!);
  const oids = take(Uint8Array, rows! * oidBytes!);
  const linkOids = take(Uint8Array, links * oidBytes!);
  const text = take(Uint8Array, textBytes!);

  type TextPage = ReturnType<typeof decodeTextPage>;
  const pages = new Array<TextPage>(Math.ceil(rows! / TEXT_PAGE_ROWS));
  const field = (page: TextPage, i: number) => {
    if (!page) return utf8.decode(text.subarray(textAt[i], textAt[i + 1]));
    const index = i - page.first;
    return page.text.slice(page.offsets[index]! - page.offset, page.offsets[index + 1]! - page.offset);
  };
  const decoded: GraphEntry[] = [];
  const through: Segment[] = [];
  // Hex ids are ASCII: one decode of the whole column, sliced at fixed width.
  let column: string | null = null;
  const oid = (row: number) => {
    const start = row * oidBytes!;
    column ??= utf8.decode(oids);
    return column.slice(start, start + oidBytes!);
  };

  return {
    start: start!,
    total: total!,
    complete: (windowFlags! & 1) !== 0,
    length: rows!,
    oid,
    find(wanted) {
      if (wanted.length !== oidBytes) return -1;
      column ??= utf8.decode(oids);
      for (let at = column.indexOf(wanted); at >= 0; at = column.indexOf(wanted, at + 1)) {
        if (at % oidBytes === 0) return at / oidBytes;
      }
      return -1;
    },
    entry(row) {
      const known = decoded[row];
      if (known) return known;
      const first = firstSegment[row]!;
      const end = firstSegment[row + 1]!;
      const drawn = new Array<Segment>(end - first);
      for (let s = first; s < end; s++) {
        const bits = segmentFlags[s]!;
        const source = from[s]!;
        const color = segmentColour[s]!;
        const primary = (bits & 4) !== 0;
        if ((bits & 3) === THROUGH && !(bits & 8) && source === to[s]) {
          let straight = through[source];
          if (!straight || straight.color !== color || straight.primary !== primary) {
            straight = Object.freeze({ from: source, to: source, span: "through", primary, color, arrow: false });
            through[source] = straight;
          }
          drawn[s - first] = straight;
          continue;
        }
        drawn[s - first] = {
          from: source,
          to: to[s]!,
          span: SPANS[bits & 3]!,
          primary,
          color,
          arrow: (bits & 8) !== 0,
        };
      }
      const far: GraphRow["links"] = firstLink[row] === firstLink[row + 1] ? NO_LINKS : [];
      for (let l = firstLink[row]!; l < firstLink[row + 1]!; l++) {
        far.push({ segment: linkSegment[l]!, oid: utf8.decode(linkOids.subarray(l * oidBytes!, (l + 1) * oidBytes!)) });
      }
      const index = Math.floor(row / TEXT_PAGE_ROWS);
      let page = pages[index];
      if (page === undefined) {
        const top = index * TEXT_PAGE_ROWS;
        const bottom = Math.min(top + TEXT_PAGE_ROWS, rows!);
        page = pages[index] = decodeTextPage(text, textAt, top * fields, bottom * fields);
      }
      const fieldStart = row * fields;
      const entry: GraphEntry = {
        commit: {
          oid: oid(row),
          summary: field(page, fieldStart),
          authorName: field(page, fieldStart + 1),
          authorEmail: field(page, fieldStart + 2),
          committerIdentity: hasCommitter ? field(page, fieldStart + 3) || undefined : undefined,
          timestamp: time[row]!,
          tzOffsetMinutes: zone[row]!,
        },
        layout: {
          row: start! + row,
          lane: lane[row]!,
          color: colour[row]!,
          kind: KINDS[flags[row]! & 3]!,
          primary: (flags[row]! & 4) !== 0,
          width: width[row]!,
          segments: drawn,
          links: far,
        },
      };
      decoded[row] = entry;
      return entry;
    },
  };
}
