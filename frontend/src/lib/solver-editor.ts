import {
  defaultKeymap,
  history,
  historyKeymap,
  redo,
  undo,
  undoDepth,
} from "@codemirror/commands";
import { syntaxHighlighting } from "@codemirror/language";
import { languageOf, mappedLanguage, languageSupport } from "$lib/highlight";
import {
  Compartment,
  EditorState,
  Facet,
  StateEffect,
  StateField,
  type Extension,
  type Range,
  type Text,
} from "@codemirror/state";
import {
  Decoration,
  EditorView,
  GutterMarker,
  WidgetType,
  BlockType,
  gutter,
  keymap,
  lineNumbers,
  type DecorationSet,
} from "@codemirror/view";
import { fontEstimate, type WrapEstimate } from "./diff-wrap";
import { classHighlighter } from "@lezer/highlight";
import {
  LINE_HEIGHT,
  alignedPads,
  foldedEdges,
  foldedHeight,
  foldsOf,
  mapScroll,
  scrollToBlock,
  type BlockRows,
  type Edge,
  type Fold,
  type PaneRows,
} from "./solver-geometry";
import {
  blockField,
  blockLines,
  blockRows,
  blockTracker,
  decidedField,
  blocksOf,
  gitLines,
  initialBlocks,
  takeTransaction,
} from "./solver-blocks";
import {
  isUnresolved,
  hunkLegend,
  hunkTone,
  sideTone,
  takeChanges,
  visibleActions,
  type Hunk,
  type SolverDocs,
  type Span,
  type TakeAction,
  type Tone,
} from "./solver-model";

export type PaneName = "ours" | "result" | "theirs";

export class Pad extends WidgetType {
  constructor(
    readonly height: number,
    readonly kind: "plain" | "del" | "add",
    readonly unresolved: boolean,
  ) {
    super();
  }

  override eq(other: Pad): boolean {
    return (
      other.height === this.height &&
      other.kind === this.kind &&
      other.unresolved === this.unresolved
    );
  }

  override toDOM(): HTMLElement {
    const pad = document.createElement("div");
    pad.className = `sv-pad sv-pad-${this.kind}`;
    pad.style.height = `${this.height}px`;
    pad.setAttribute("aria-hidden", "true");
    return pad;
  }

  override get estimatedHeight(): number {
    return this.height;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

class Bar extends GutterMarker {
  override elementClass: string;
  constructor(done: boolean) {
    super();
    this.elementClass = done ? "sv-bar-done" : "sv-bar-on";
  }
}
const BAR = new Bar(false);

/** One row in place of unchanged lines folded away, the same gap in every pane. A click
    on it is handled by `SolverEditors` (it opens the gap in all three). */
class FoldRow extends WidgetType {
  constructor(
    readonly hidden: number,
    readonly gap: number,
  ) {
    super();
  }

  override eq(other: FoldRow): boolean {
    return other.hidden === this.hidden && other.gap === this.gap;
  }

  toDOM(): HTMLElement {
    const row = document.createElement("div");
    row.className = "sv-fold";
    row.dataset.gap = String(this.gap);
    row.title = "Show the unchanged lines, in every pane";
    row.textContent = `${this.hidden} unchanged lines hidden · show`;
    return row;
  }

  override get estimatedHeight(): number {
    return LINE_HEIGHT;
  }
}

export const setFolds = StateEffect.define<Fold[]>();
const foldsField = StateField.define<Fold[]>({
  create: () => [],
  update(value, tr) {
    for (const effect of tr.effects)
      if (effect.is(setFolds)) return effect.value as Fold[];
    return value;
  },
});

function foldDecorations(state: EditorState): DecorationSet {
  const doc = state.doc;
  const ranges: Range<Decoration>[] = [];
  for (const fold of state.field(foldsField)) {
    if (fold.to > doc.lines || fold.from >= fold.to) continue;
    const from = doc.line(fold.from + 1).from;
    const to = doc.line(fold.to).to;
    ranges.push(
      Decoration.replace({
        widget: new FoldRow(fold.to - fold.from, fold.gap),
        block: true,
      }).range(from, to),
    );
  }
  return Decoration.set(ranges, true);
}

const folding: Extension = [
  foldsField,
  EditorView.decorations.compute([foldsField, "doc"], foldDecorations),
];
/** A conflict decided in the Result keeps a mark of it, green instead of red. */
const BAR_DONE = new Bar(true);

/** The page sets `user-select: none` on the body; WebKitGTK carries it into the contenteditable
    editors, where the text of all three panes then does not paint (gutters, outside the
    editable, still do). Selecting and copying is wanted here, so the editor opts back in. */
export const themeSpec = {
  "&": {
    height: "100%",
    backgroundColor: "var(--bg-editor)",
    color: "var(--fg-primary)",
    fontSize: "var(--fs-code)",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: `${LINE_HEIGHT}px`,
    overscrollBehavior: "contain",
  },
  ".cm-content": {
    padding: "0",
    caretColor: "var(--fg-primary)",
    userSelect: "text",
    WebkitUserSelect: "text",
  },
  ".cm-line": {
    height: `${LINE_HEIGHT}px`,
    lineHeight: `${LINE_HEIGHT}px`,
    padding: "0 6px",
  },
  ".cm-gutters": {
    backgroundColor: "var(--bg-editor)",
    color: "var(--diff-line-number)",
    border: "none",
    fontSize: "10px",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    minWidth: "40px",
    padding: "0 6px 0 4px",
    textAlign: "right",
  },
  ".cm-activeLine": { backgroundColor: "transparent" },
  ".cm-selectionBackground": { backgroundColor: "var(--bg-selected-inactive)" },
  "&.cm-focused .cm-selectionBackground": {
    backgroundColor: "var(--bg-selected)",
  },
  ".cm-cursor": { borderLeftColor: "var(--fg-primary)" },
  ".sv-changed": { backgroundColor: "var(--diff-changed-line)" },
  ".sv-add": { backgroundColor: "var(--diff-add-line)" },
  ".sv-del": { backgroundColor: "var(--diff-del-line)" },
  ".sv-current": { boxShadow: "inset 2px 0 0 var(--selected-bar)" },
  ".sv-pad": {
    backgroundColor: "var(--diff-filler-bg)",
    backgroundImage:
      "linear-gradient(45deg, transparent calc(50% - 0.5px), var(--diff-filler-hatch) calc(50% - 0.5px), var(--diff-filler-hatch) calc(50% + 0.5px), transparent calc(50% + 0.5px))",
    backgroundSize: "6px 6px",
    userSelect: "none",
  },
  ".sv-pad-del": { backgroundColor: "var(--diff-del-line)" },
  ".sv-pad-add": { backgroundColor: "var(--diff-add-line)" },
  ".sv-bar": { width: "4px" },
  ".sv-bar .cm-gutterElement": { padding: "0", width: "4px" },
  ".sv-bar-on": { backgroundColor: "var(--status-danger)" },
  ".sv-bar-done": { backgroundColor: "var(--status-add)" },
  ".sv-fold": {
    height: `${LINE_HEIGHT}px`,
    lineHeight: `${LINE_HEIGHT}px`,
    padding: "0 6px",
    backgroundColor: "var(--diff-hunk-header-bg)",
    color: "var(--diff-hunk-header-fg)",
    fontFamily: "var(--font-ui)",
    fontSize: "11px",
    cursor: "pointer",
    userSelect: "none",
  },
  ".sv-conflict": { backgroundColor: "var(--merge-conflict-line)" },
  ".sv-resolved": { backgroundColor: "var(--merge-resolved-line)" },
  ".sv-from-ours": { boxShadow: "inset 3px 0 0 var(--status-ref)" },
  ".sv-from-theirs": { boxShadow: "inset 3px 0 0 var(--diff-move-word)" },
  ".sv-from-both": { boxShadow: "inset 3px 0 0 var(--fg-secondary)" },
};

const theme = EditorView.theme(themeSpec);

const BREAK_ANYWHERE = {
  whiteSpace: "break-spaces",
  wordBreak: "break-all",
  overflowWrap: "anywhere",
  lineBreak: "anywhere",
};

const LINE_PADDING = 12;

const wrapping: Extension = [
  EditorView.lineWrapping,
  EditorView.editorAttributes.of({ class: "sv-wrap" }),
  EditorView.theme({
    "&.sv-wrap .cm-content": BREAK_ANYWHERE,
    "&.sv-wrap .cm-line": { height: "auto", minHeight: `${LINE_HEIGHT}px` },
  }),
];

const wrap = new Compartment();

const hunksFacet = Facet.define<readonly Hunk[], readonly Hunk[]>({
  combine: (all) => all[0] ?? [],
});

/** Which hunks of the Result are undecided conflicts, by the text they hold now. */
export const unresolvedFacet = Facet.define<
  ReadonlySet<number>,
  ReadonlySet<number>
>({
  combine: (all) => all[0] ?? new Set(),
});

function unresolvedIds(state: EditorState): ReadonlySet<number> {
  const decided = state.field(decidedField);
  const hunks = new Map(state.facet(hunksFacet).map((hunk) => [hunk.id, hunk]));
  const ids = new Set<number>();
  for (const block of blocksOf(state)) {
    const hunk = hunks.get(block.id);
    if (
      hunk?.kind === "conflict" &&
      isUnresolved(hunk, blockLines(state, block), decided.has(block.id))
    ) {
      ids.add(block.id);
    }
  }
  return ids;
}

/** The hunk the actions apply to, shown in every pane. */
export const setCurrent = StateEffect.define<number | null>();
const currentField = StateField.define<number | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects)
      if (effect.is(setCurrent)) return effect.value as number | null;
    return value;
  },
});

/** How tall the other panes shown are, per hunk, so the Result pads itself to them. */
export interface Others {
  pads: number[];
}
export const setOthers = StateEffect.define<Others>();
const othersField = StateField.define<Others>({
  create: () => ({ pads: [] }),
  update(value, tr) {
    for (const effect of tr.effects)
      if (effect.is(setOthers)) return effect.value as Others;
    return value;
  },
});

function lineStart(state: EditorState, line: number): number {
  return line < state.doc.lines
    ? state.doc.line(line + 1).from
    : state.doc.length;
}

/** A settled block of the Result in the color of how it differs from Ours, else from Theirs:
    the whole file added where Ours lost it is green, not "changed". */
function toneClass(hunk: Hunk | undefined, current: readonly string[]): string {
  const tone = hunk
    ? (sideTone(hunk.ours, current) ?? sideTone(hunk.theirs, current))
    : null;
  return tone === "add" ? "sv-add" : tone === "del" ? "sv-del" : "sv-changed";
}

function resultDecorations(state: EditorState): DecorationSet {
  const blocks = blocksOf(state);
  const hunks = new Map(state.facet(hunksFacet).map((hunk) => [hunk.id, hunk]));
  const unresolved = state.facet(unresolvedFacet);
  const current = state.field(currentField);
  const others = state.field(othersField);
  const rows = blockRows(state);
  const ranges: Range<Decoration>[] = [];
  blocks.forEach((block, at) => {
    if (!hunks.has(block.id)) return;
    const { start, count } = rows[at] ?? { start: 0, count: 0 };
    const open = unresolved.has(block.id);
    const hunk = hunks.get(block.id);
    const kind =
      hunk?.kind === "conflict"
        ? open
          ? "sv-conflict"
          : "sv-resolved"
        : `${toneClass(hunk, blockLines(state, block))} sv-from-${hunk?.kind === "theirs" ? "theirs" : hunk?.kind === "ours" ? "ours" : "both"}`;
    const cls = `${kind}${current === block.id ? " sv-current" : ""}`;
    const title = hunk ? hunkLegend(hunk, open) : "";
    for (let line = start; line < start + count; line++) {
      ranges.push(
        Decoration.line({ class: cls, attributes: { title } }).range(
          lineStart(state, line),
        ),
      );
    }
    const pad = others.pads[at] ?? 0;
    if (pad > 0) {
      const at =
        start + count < state.doc.lines
          ? lineStart(state, start + count)
          : state.doc.length;
      ranges.push(
        Decoration.widget({
          widget: new Pad(pad, "plain", open),
          block: true,
          side: -1,
        }).range(at),
      );
    }
  });
  return Decoration.set(ranges, true);
}

const resultBar = gutter({
  class: "sv-bar",
  lineMarker(view, line) {
    const state = view.state;
    const unresolved = state.facet(unresolvedFacet);
    const conflicts = new Set(
      state
        .facet(hunksFacet)
        .flatMap((hunk) => (hunk.kind === "conflict" ? [hunk.id] : [])),
    );
    // Its own lines only: an empty block is marked by its pad (`widgetMarker`), not by the
    // first line of the equal region after it.
    for (const block of blocksOf(state)) {
      if (
        conflicts.has(block.id) &&
        line.from >= block.from &&
        line.from < block.to
      ) {
        return unresolved.has(block.id) ? BAR : BAR_DONE;
      }
    }
    return null;
  },
  widgetMarker: (_view, widget) =>
    widget instanceof Pad && widget.unresolved ? BAR : null,
  lineMarkerChange: (update) =>
    update.docChanged ||
    update.transactions.some((tr) => tr.effects.length > 0),
  initialSpacer: () => BAR,
});

function resultExtensions(docs: SolverDocs): Extension {
  return [
    hunksFacet.of(docs.hunks),
    blockTracker(initialBlocks(docs.resultText, docs.spans)),
    currentField,
    othersField,
    unresolvedFacet.compute([blockField, decidedField, "doc"], unresolvedIds),
    EditorView.decorations.compute(
      [blockField, "doc", currentField, othersField, unresolvedFacet],
      resultDecorations,
    ),
    resultBar,
    history(),
    keymap.of([...historyKeymap, ...defaultKeymap]),
    EditorView.contentAttributes.of({ "aria-label": "Result" }),
  ];
}

/** What Ours and Theirs show around each hunk: its tone, and the filler that levels it. */
export interface PaneSpec {
  rows: BlockRows[];
  ids: number[];
  tones: (Tone | null)[];
  pads: number[];
  current: number | null;
}

const EMPTY_SPEC: PaneSpec = {
  rows: [],
  ids: [],
  tones: [],
  pads: [],
  current: null,
};
export const setPaneSpec = StateEffect.define<PaneSpec>();
const specField = StateField.define<PaneSpec>({
  create: () => EMPTY_SPEC,
  update(value, tr) {
    for (const effect of tr.effects)
      if (effect.is(setPaneSpec)) return effect.value as PaneSpec;
    return value;
  },
});

function paneDecorations(state: EditorState): DecorationSet {
  const spec = state.field(specField);
  const ranges: Range<Decoration>[] = [];
  spec.rows.forEach((row, at) => {
    const tone = spec.tones[at];
    const cls =
      `${tone ? `sv-${tone}` : ""}${spec.ids[at] === spec.current ? " sv-current" : ""}`.trim();
    if (cls) {
      for (let line = row.start; line < row.start + row.count; line++) {
        ranges.push(
          Decoration.line({ class: cls }).range(lineStart(state, line)),
        );
      }
    }
    const pad = spec.pads[at] ?? 0;
    if (pad > 0) {
      const kind = row.count === 0 && tone === "del" ? "del" : "plain";
      const place =
        row.start + row.count < state.doc.lines
          ? lineStart(state, row.start + row.count)
          : state.doc.length;
      ranges.push(
        Decoration.widget({
          widget: new Pad(pad, kind, false),
          block: true,
          side: -1,
        }).range(place),
      );
    }
  });
  return Decoration.set(ranges, true);
}

function sideExtensions(label: string): Extension {
  return [
    specField,
    EditorView.decorations.compute([specField, "doc"], paneDecorations),
    EditorState.readOnly.of(true),
    keymap.of(defaultKeymap),
    EditorView.contentAttributes.of({ "aria-label": label }),
  ];
}

const language = new Compartment();

/** The grammar for a path, parsed in its own chunk; `null` for a file nobody knows. */
export function languageExtension(path: string): Promise<Extension | null> {
  return import("$stores/settings.svelte").then(({ settings }) =>
    languageSupport(mappedLanguage(path, settings.current.grammarRules) ?? languageOf(path)));
}

/** Tauri puts a nonce on the page's own style tags, and a CSP with a nonce ignores
    'unsafe-inline': CodeMirror's style tag needs the same nonce or none of its rules apply. */
export function styleNonce(): Extension {
  const nonce =
    typeof document === "undefined"
      ? ""
      : (document.querySelector<HTMLStyleElement>("style[nonce]")?.nonce ?? "");
  return nonce ? EditorView.cspNonce.of(nonce) : [];
}

const common: Extension = [
  styleNonce(),
  gitLines,
  theme,
  lineNumbers(),
  syntaxHighlighting(classHighlighter),
];

export interface EditorOptions {
  aligned: boolean;
  baseChanges: boolean;
  /** Panes that are on screen; hidden ones neither pad nor follow. */
  shown: { ours: boolean; theirs: boolean };
  /** Result below: Ours and Theirs line up with each other, the Result is on its own. */
  resultBelow: boolean;
  /** Unchanged lines kept around each hunk; the rest is folded (Preferences ▸ Context lines). */
  context: number;
  wrap?: boolean;
}

export interface Snapshot {
  /** Bumped by every change of anything the bands and the toolbar read. */
  version: number;
  rows: PaneRows[];
  unresolved: number[];
  /** Per hunk: what a Take button would change. */
  actions: { ours: boolean; theirs: boolean }[];
  /** Per hunk: how the bands beside the Result color it. */
  tones: { ours: Tone | null; theirs: Tone | null }[];
  /** Per hunk: which Take actions would change it. */
  takes: Record<TakeAction, boolean>[];
  dirty: boolean;
  currentId: number | null;
}

export interface Geometry {
  ours: Edge[];
  result: Edge[];
  theirs: Edge[];
  content: Record<PaneName, number>;
  scroll: Record<PaneName, number>;
  viewport: Record<PaneName, number>;
}

interface Hosts {
  ours: HTMLElement;
  result: HTMLElement;
  theirs: HTMLElement;
}

/** The three editors of the Conflict Solver and everything that keeps them one view of one
    file: padding, scroll, the hunk that is current. Svelte reads `snapshot` and `geometry`. */
export class SolverEditors {
  readonly views: Record<PaneName, EditorView>;
  readonly #docs: SolverDocs;
  #options: EditorOptions;
  #current: number | null = null;
  #version = 0;
  #snapshot: Snapshot;
  #pending = false;
  #expected: Record<PaneName, number | null> = {
    ours: null,
    result: null,
    theirs: null,
  };
  readonly #onchange: () => void;
  #destroyed = false;
  /** The Result as last written: dirty is a difference from it, not an undo depth. */
  #saved: Text | null = null;
  /** Gaps the user unfolded; the same gap number in every pane. */
  #opened = new Set<number>();
  #seen: Record<PaneName, { width: number; heights: Map<string, number> }> = {
    ours: { width: 0, heights: new Map() },
    result: { width: 0, heights: new Map() },
    theirs: { width: 0, heights: new Map() },
  };
  #estimate: WrapEstimate | null = null;

  constructor(
    hosts: Hosts,
    docs: SolverDocs,
    options: EditorOptions,
    onchange: () => void,
  ) {
    this.#docs = docs;
    this.#options = options;
    this.#onchange = onchange;
    const watch = (name: PaneName) =>
      EditorView.updateListener.of((update) => {
        if (name === "result") {
          if (update.selectionSet && !update.docChanged)
            this.#followSelection(name);
          if (
            update.docChanged ||
            update.transactions.some((tr) => tr.effects.length > 0)
          )
            this.#schedule();
        } else if (update.selectionSet) {
          this.#followSelection(name);
        }
        // A resize, a monitor of another scale, a font that arrived: the bands are measured
        // again, not only when something scrolls.
        if (update.geometryChanged || update.viewportChanged) this.#schedule();
      });
    const make = (
      name: PaneName,
      parent: HTMLElement,
      doc: string,
      extensions: Extension,
    ) =>
      new EditorView({
        parent,
        state: EditorState.create({
          doc,
          extensions: [
            common,
            folding,
            language.of([]),
            wrap.of(options.wrap ? wrapping : []),
            extensions,
            watch(name),
          ],
        }),
      });
    this.views = {
      ours: make("ours", hosts.ours, docs.oursText, sideExtensions("Ours")),
      theirs: make(
        "theirs",
        hosts.theirs,
        docs.theirsText,
        sideExtensions("Theirs"),
      ),
      result: make(
        "result",
        hosts.result,
        docs.resultText,
        resultExtensions(docs),
      ),
    };
    this.#saved = this.views.result.state.doc;
    this.#snapshot = this.#compute();
    for (const name of ["ours", "result", "theirs"] as const) {
      this.views[name].scrollDOM.addEventListener("scroll", () =>
        this.#scrolled(name),
      );
      // A fold row opens its gap in every pane, so they stay alike.
      this.views[name].dom.addEventListener("mousedown", (event) => {
        const row = (event.target as HTMLElement | null)?.closest<HTMLElement>(
          ".sv-fold",
        );
        if (!row) return;
        event.preventDefault();
        this.#opened.add(Number(row.dataset.gap));
        this.#schedule();
      });
    }
    this.#relayout();
  }

  /** The hunk a line of a pane belongs to; a hunk of no lines owns the line it sits before. */
  #hunkAtLine(name: PaneName, line: number): number | null {
    const rows =
      name === "result"
        ? blockRows(this.views.result.state)
        : name === "ours"
          ? this.#docs.oursRows
          : this.#docs.theirsRows;
    const at = rows.findIndex(
      (row) => line >= row.start && line < row.start + Math.max(row.count, 1),
    );
    return at === -1 ? null : (this.#docs.hunks[at]?.id ?? null);
  }

  /** The hunk under the caret becomes the current one. */
  #followSelection(name: PaneName): void {
    const view = this.views[name];
    const id = this.#hunkAtLine(
      name,
      view.state.doc.lineAt(view.state.selection.main.head).number - 1,
    );
    if (id !== null && id !== this.#current)
      queueMicrotask(() => this.setCurrent(id));
  }

  /** The hunk at a point of the screen, for a right click. */
  hunkAt(name: PaneName, x: number, y: number): number | null {
    const view = this.views[name];
    const pos = view.posAtCoords({ x, y }, false);
    return this.#hunkAtLine(name, view.state.doc.lineAt(pos).number - 1);
  }

  #schedule(): void {
    if (this.#pending || this.#destroyed) return;
    this.#pending = true;
    queueMicrotask(() => {
      this.#pending = false;
      if (this.#destroyed) return;
      this.#relayout();
      this.#snapshot = this.#compute();
      this.#onchange();
    });
  }

  #textWidth(name: PaneName): number {
    return Math.max(this.views[name].contentDOM.clientWidth - LINE_PADDING, 0);
  }

  #collect(name: PaneName): void {
    const view = this.views[name];
    const seen = this.#seen[name];
    const width = this.#textWidth(name);
    if (width !== seen.width) {
      seen.width = width;
      seen.heights.clear();
    }
    const doc = view.state.doc;
    for (const block of view.viewportLineBlocks) {
      const parts = typeof block.type === "number" ? [block] : block.type;
      for (const part of parts) {
        if (part.type !== BlockType.Text) continue;
        seen.heights.set(doc.lineAt(part.from).text, part.height);
      }
    }
  }

  #lineHeight(name: PaneName): (text: string) => number {
    const seen = this.#seen[name];
    const width = seen.width;
    if (!this.#estimate) {
      const style = getComputedStyle(this.views[name].contentDOM);
      this.#estimate = fontEstimate(
        `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`,
        this.views[name].defaultCharacterWidth,
      );
    }
    const estimate = this.#estimate;
    return (text) => seen.heights.get(text) ?? estimate.rows(text, width) * LINE_HEIGHT;
  }

  #heights(): PaneRows[] {
    if (!this.#options.wrap) {
      return this.#rows().map((row) => ({
        ours: row.ours * LINE_HEIGHT,
        result: row.result * LINE_HEIGHT,
        theirs: row.theirs * LINE_HEIGHT,
      }));
    }
    const of = (name: PaneName, rows: readonly BlockRows[]) => {
      this.#collect(name);
      const doc = this.views[name].state.doc;
      const height = this.#lineHeight(name);
      return rows.map((row) => {
        let sum = 0;
        for (let line = row.start; line < row.start + row.count; line++) {
          sum += line < doc.lines ? height(doc.line(line + 1).text) : LINE_HEIGHT;
        }
        return sum;
      });
    };
    const ours = of("ours", this.#docs.oursRows);
    const result = of("result", blockRows(this.views.result.state));
    const theirs = of("theirs", this.#docs.theirsRows);
    return this.#docs.hunks.map((_, at) => ({
      ours: ours[at] ?? 0,
      result: result[at] ?? 0,
      theirs: theirs[at] ?? 0,
    }));
  }

  #viewEdges(name: PaneName, rows: readonly BlockRows[], pads: readonly number[]): Edge[] {
    const view = this.views[name];
    const doc = view.state.doc;
    const textTop = (line: number): number => {
      if (line >= doc.lines) return view.contentHeight;
      const pos = doc.line(line + 1).from;
      const block = view.lineBlockAt(pos);
      if (typeof block.type === "number") return block.top;
      for (const part of block.type) {
        if (part.type === BlockType.Text && part.from <= pos && pos <= part.to) return part.top;
      }
      return block.top;
    };
    const edges: Edge[] = new Array<Edge>(rows.length);
    for (let at = rows.length - 1; at >= 0; at--) {
      const row = rows[at]!;
      const end = row.start + row.count;
      const after = rows[at + 1];
      const bottom = after && after.count === 0 && after.start === end ? edges[at + 1]!.top : textTop(end);
      const top = row.count > 0 ? textTop(row.start) : bottom - (pads[at] ?? 0);
      edges[at] = { top, bottom };
    }
    return edges;
  }

  #rows(): PaneRows[] {
    const result = blockRows(this.views.result.state);
    return this.#docs.hunks.map((_, at) => ({
      ours: this.#docs.oursRows[at]?.count ?? 0,
      result: result[at]?.count ?? 0,
      theirs: this.#docs.theirsRows[at]?.count ?? 0,
    }));
  }

  #compute(): Snapshot {
    const state = this.views.result.state;
    const unresolved = unresolvedIds(state);
    const blocks = blocksOf(state);
    this.#version += 1;
    return {
      version: this.#version,
      rows: this.#rows(),
      unresolved: [...unresolved],
      actions: this.#docs.hunks.map((hunk, at) => {
        const block = blocks[at];
        return block
          ? visibleActions(hunk, blockLines(state, block))
          : { ours: false, theirs: false };
      }),
      takes: this.#docs.hunks.map((hunk, at) => {
        const block = blocks[at];
        return takeChanges(
          hunk,
          block ? blockLines(state, block) : hunk.initial,
        );
      }),
      tones: this.#docs.hunks.map((hunk, at) => {
        const block = blocks[at];
        const current = block ? blockLines(state, block) : undefined;
        const { baseChanges } = this.#options;
        return {
          ours: hunkTone(hunk, "ours", baseChanges, unresolved, current),
          theirs: hunkTone(hunk, "theirs", baseChanges, unresolved, current),
        };
      }),
      dirty:
        this.#saved === null
          ? undoDepth(state) > 0
          : !state.doc.eq(this.#saved),
      currentId: this.#current,
    };
  }

  /** Padding and tones, from the Result as it is now. */
  #relayout(): void {
    const { aligned, baseChanges, shown, resultBelow } = this.#options;
    const rows = this.#heights();
    const pads = alignedPads(
      rows,
      aligned
        ? { ours: shown.ours, result: !resultBelow, theirs: shown.theirs }
        : { ours: false, result: false, theirs: false },
    );
    this.#paint("ours", pads.ours, baseChanges);
    this.#paint("theirs", pads.theirs, baseChanges);
    this.#fold();
    const result = this.views.result;
    const wanted: Others = { pads: aligned && !resultBelow ? pads.result : [] };
    const have = result.state.field(othersField);
    if (have.pads.join() !== wanted.pads.join()) {
      result.dispatch({ effects: setOthers.of(wanted), annotations: [] });
    }
  }

  /** The unchanged runs of each pane folded to the context lines, gap by gap alike. */
  #fold(): void {
    const context = this.#options.context;
    const blocks: Record<PaneName, readonly BlockRows[]> = {
      ours: this.#docs.oursRows,
      theirs: this.#docs.theirsRows,
      result: blockRows(this.views.result.state),
    };
    for (const name of ["ours", "result", "theirs"] as const) {
      const view = this.views[name];
      const folds = foldsOf(
        blocks[name],
        view.state.doc.lines,
        context,
        this.#opened,
      );
      if (
        JSON.stringify(view.state.field(foldsField)) !== JSON.stringify(folds)
      ) {
        view.dispatch({ effects: setFolds.of(folds) });
      }
    }
  }

  #paint(name: "ours" | "theirs", pads: number[], baseChanges: boolean): void {
    const view = this.views[name];
    const state = this.views.result.state;
    const unresolved = unresolvedIds(state);
    const blocks = blocksOf(state);
    const rows = name === "ours" ? this.#docs.oursRows : this.#docs.theirsRows;
    const spec: PaneSpec = {
      rows,
      ids: this.#docs.hunks.map((hunk) => hunk.id),
      tones: this.#docs.hunks.map((hunk, at) => {
        const block = blocks[at];
        return hunkTone(
          hunk,
          name,
          baseChanges,
          unresolved,
          block ? blockLines(state, block) : undefined,
        );
      }),
      pads,
      current: this.#current,
    };
    const have = view.state.field(specField);
    if (
      have.current === spec.current &&
      have.pads.join() === spec.pads.join() &&
      have.tones.join() === spec.tones.join() &&
      have.rows === spec.rows
    ) {
      return;
    }
    view.dispatch({ effects: setPaneSpec.of(spec) });
  }

  get snapshot(): Snapshot {
    return this.#snapshot;
  }

  get hunks(): readonly Hunk[] {
    return this.#docs.hunks;
  }

  setOptions(options: EditorOptions): void {
    const rewrap = !!options.wrap !== !!this.#options.wrap;
    this.#options = options;
    if (rewrap) {
      for (const name of ["ours", "result", "theirs"] as const) {
        this.#seen[name].heights.clear();
        this.views[name].dispatch({ effects: wrap.reconfigure(options.wrap ? wrapping : []) });
      }
    }
    this.#relayout();
    this.#snapshot = this.#compute();
    for (const view of Object.values(this.views)) view.requestMeasure();
    this.#onchange();
  }

  setLanguage(extension: Extension | null): void {
    for (const view of Object.values(this.views)) {
      view.dispatch({ effects: language.reconfigure(extension ?? []) });
    }
  }

  get currentId(): number | null {
    return this.#current;
  }

  setCurrent(id: number | null): void {
    if (this.#current === id) return;
    this.#current = id;
    this.views.result.dispatch({ effects: setCurrent.of(id) });
    this.#relayout();
    this.#snapshot = this.#compute();
    this.#onchange();
  }

  take(id: number, action: TakeAction): void {
    const hunk = this.#docs.hunks.find((each) => each.id === id);
    if (!hunk) return;
    const result = this.views.result;
    result.dispatch(takeTransaction(result.state, hunk, action));
    // A gutter arrow or a toolbar button keeps the focus otherwise, and Ctrl+Z went nowhere.
    result.focus();
  }

  /** Brings a hunk into view in every pane, the Result first; the others follow by the sync. */
  goTo(id: number): void {
    const at = this.#docs.hunks.findIndex((hunk) => hunk.id === id);
    if (at === -1) return;
    this.setCurrent(id);
    const geometry = this.geometry();
    const edge = geometry.result[at];
    if (!edge) return;
    const view = this.views.result;
    const top = scrollToBlock(
      edge,
      view.scrollDOM.clientHeight,
      geometry.content.result,
    );
    this.#write("result", top);
    // The write is a scroll the Result swallows as its own echo, so the others are moved here.
    this.#syncOthers("result", top);
    this.#onchange();
  }

  #resultPads(): number[] {
    const others = this.views.result.state.field(othersField);
    return blockRows(this.views.result.state).map((_, at) => others.pads[at] ?? 0);
  }

  geometry(): Geometry {
    const oursPads = this.views.ours.state.field(specField).pads;
    const theirsPads = this.views.theirs.state.field(specField).pads;
    const resultPads = this.#resultPads();
    const resultRows = blockRows(this.views.result.state);
    const scroller = (name: PaneName) => this.views[name].scrollDOM;
    const lines = (name: PaneName) => this.views[name].state.doc.lines;
    const folds = (name: PaneName) => this.views[name].state.field(foldsField);
    const scroll = {
      ours: scroller("ours").scrollTop,
      result: scroller("result").scrollTop,
      theirs: scroller("theirs").scrollTop,
    };
    const viewport = {
      ours: scroller("ours").clientHeight,
      result: scroller("result").clientHeight,
      theirs: scroller("theirs").clientHeight,
    };
    if (this.#options.wrap) {
      return {
        ours: this.#viewEdges("ours", this.#docs.oursRows, oursPads),
        theirs: this.#viewEdges("theirs", this.#docs.theirsRows, theirsPads),
        result: this.#viewEdges("result", resultRows, resultPads),
        content: {
          ours: this.views.ours.contentHeight,
          theirs: this.views.theirs.contentHeight,
          result: this.views.result.contentHeight,
        },
        scroll,
        viewport,
      };
    }
    const rowsOf = (pads: readonly number[]) => pads.map((pad) => pad / LINE_HEIGHT);
    return {
      ours: foldedEdges(this.#docs.oursRows, rowsOf(oursPads), folds("ours")),
      theirs: foldedEdges(this.#docs.theirsRows, rowsOf(theirsPads), folds("theirs")),
      result: foldedEdges(resultRows, rowsOf(resultPads), folds("result")),
      content: {
        ours: foldedHeight(lines("ours"), rowsOf(oursPads), folds("ours")),
        theirs: foldedHeight(lines("theirs"), rowsOf(theirsPads), folds("theirs")),
        result: foldedHeight(lines("result"), rowsOf(resultPads), folds("result")),
      },
      scroll,
      viewport,
    };
  }

  #scrolled(name: PaneName): void {
    const top = this.views[name].scrollDOM.scrollTop;
    const want = this.#expected[name];
    if (want !== null) {
      this.#expected[name] = null;
      if (Math.abs(top - want) <= 1) {
        this.#onchange();
        return;
      }
    }
    this.#syncOthers(name, top);
    this.#onchange();
  }

  /** Puts the other panes where `name` at `top` says they belong. */
  #syncOthers(name: PaneName, top: number): void {
    const geometry = this.geometry();
    for (const other of ["ours", "result", "theirs"] as const) {
      if (other === name || geometry.viewport[other] === 0) continue;
      this.#write(
        other,
        mapScroll(
          geometry[name],
          geometry[other],
          top,
          geometry.content[name],
          geometry.content[other],
          geometry.viewport[other],
        ),
      );
    }
  }

  #write(name: PaneName, top: number): void {
    const scroller = this.views[name].scrollDOM;
    if (Math.abs(scroller.scrollTop - top) < 1) return;
    this.#expected[name] = top;
    scroller.scrollTop = top;
  }

  /** The Result as it will be written, markers or not being the caller's business. */
  get resultText(): string {
    return this.views.result.state.doc.toString();
  }

  /** The conflicts the user decided, among them those left as the base has them. */
  decided(): ReadonlySet<number> {
    return this.views.result.state.field(decidedField);
  }

  /** Where each hunk is in the Result as it stands, for writing the undecided ones as markers. */
  spans(): Span[] {
    const rows = blockRows(this.views.result.state);
    return blocksOf(this.views.result.state).map((block, at) => ({
      id: block.id,
      start: rows[at]?.start ?? 0,
      count: rows[at]?.count ?? 0,
    }));
  }

  /** Save wrote the Result: what is on screen is what the file holds. */
  markSaved(): void {
    this.#saved = this.views.result.state.doc;
    this.#snapshot = this.#compute();
    this.#onchange();
  }

  /** Undo or Redo in the Result, from wherever the focus was; the Result takes it. */
  history(direction: "undo" | "redo", useFocus = false): void {
    const focused = useFocus ? Object.values(this.views).find((view) => view.hasFocus) : undefined;
    const view = focused ?? this.views.result;
    (direction === "undo" ? undo : redo)(view);
    view.focus();
  }

  focusResult(): void {
    this.views.result.focus();
  }

  destroy(): void {
    this.#destroyed = true;
    for (const view of Object.values(this.views)) view.destroy();
  }
}
