<script lang="ts">
  import { prettyKeys } from "$lib/keymap";
  import Icon from "$components/common/Icon.svelte";
  import EmptyState from "$components/common/EmptyState.svelte";
  import FileContentView from "$components/diff/FileContentView.svelte";
  import { errors } from "$stores/errors.svelte";
  import { diffKey } from "$lib/diff-keys";
  import { modals } from "$lib/modal-stack";
  import { foreign, ON_MAC, primary } from "$lib/platform";
  import { mount, unmount, untrack } from "svelte";
  import DiffFold from "./DiffFold.svelte";
  import EditBanners from "./EditBanners.svelte";
  import { DiffPaneEditor, type RowExtents } from "$lib/diff-pane-editor";
  import { splitRows, toneOf, unifiedRows, type RowLook } from "$lib/diff-edit-rows";
  import { diffEdit } from "$stores/diff-edit.svelte";
  import type { SearchRow } from "$lib/diff-rows";
  import { diffTokens, paneTokens, unifiedTokens } from "$lib/diff-highlight";
  import { FLASH_MS, changeSteps, foldDiff, missingLines, navState, revealLead, revealRange, stepsAround, type ChangeSteps, type Gap, type LineRange } from "$lib/diff-fold";
  import {
    buildBlocks,
    changeRow,
    changeRows,
    changes,
    hunkKeys,
    type Block,
    type BlockKind,
    type PaneLine,
    type PaneRow,
    type UnifiedLine,
  } from "$lib/diff-blocks";
  import { alignModel } from "$lib/diff-aligned";
  import { DiffSearch } from "$lib/diff-search.svelte";
  import {
    ACTION_CENTER_X,
    ACTION_LEFT_X,
    ACTION_RIGHT_X,
    BAND_WIDTH,
    NUM_WIDTH,
    SPLIT_EVEN,
    SPLIT_MAX,
    SPLIT_MIN,
    SPLIT_STEP,
    bandLeft,
    blockConnectors,
    clampShare,
    draggedShare,
    type PaneView,
  } from "$lib/diff-band";
  import { mapLeftScrollToRight, mapRightScrollToLeft, wheelScroll } from "$lib/diff-sync";
  import {
    anchoredTop,
    fontEstimate,
    pairCounts,
    rowCounts,
    uniformRows,
    visibleRows,
    wrappedRows,
    pixelRows,
    type PaneGeometry,
    type RowGeometry,
  } from "$lib/diff-wrap";
  import { ScrollGuard, type PaneSide } from "$lib/diff-scroll-guard";
  import { sideCaptions, type SideCaptions } from "$lib/compare-params";
  import { mappedLanguage, followGrammar } from "$lib/highlight";
  import { settings } from "$stores/settings.svelte";
  import DiffFindBar from "./DiffFindBar.svelte";
  import FileSummary from "./FileSummary.svelte";
  import { binaryReason, tooLargeReason } from "$lib/diff-summary";
  import SidewaysScrollbar from "$components/common/SidewaysScrollbar.svelte";
  import ScrollMarks from "$components/common/ScrollMarks.svelte";
  import { rowMarks } from "$lib/scroll-marks";
  import {
    NO_NEWLINE_COLUMNS,
    REVEAL_MARGIN_COLUMNS,
    TRAILING_COLUMNS,
    clampOffset,
    maxOffset,
    revealOffset,
    textColumns,
    wheelSideways,
  } from "$lib/code-scroll";
  import ConfirmDialog from "$components/common/ConfirmDialog.svelte";
  import {
    alignedButton,
    bandAction,
    eolChangeText,
    eolLabel,
    layoutTip,
    modeChangeText,
    whitespaceButton,
    wrapButton,
    WHITESPACE_SHOWN_LABEL,
  } from "$lib/diff-toolbar";
  import { languageSupport, loadLanguage, mergePieces } from "$lib/highlight";
  import { discardsWholeNewFile } from "$lib/diff-selection";
  import { investigateRev, openInvestigate } from "$lib/investigate/open";
  import type { FileDiff, Hunk } from "$lib/ipc";
  // The panel above belongs to `master` and cannot grow props for the branch's own view
  // preferences, so the view reads them from the branch's own store.
  import { diff as diffStore } from "$stores/diff.svelte";

  interface Props {
    diff: FileDiff;
    path: string;
    /** Only the working tree can be staged; a commit's diff is read-only. */
    stageable?: boolean;
    hunkButtons?: boolean;
    /** Stages (or, `reverse`, unstages) the lines of a block, by line key. */
    onstage?: (keys: ReadonlySet<string>, reverse: boolean) => void;
    onblame?: () => void;
    onlinecontext?: (line: number, side: PaneSide, event: MouseEvent) => void;
    onlinepick?: (line: number | null) => void;
    whitespace?: import("$lib/ipc").Whitespace;
    onwhitespace?: (mode: import("$lib/ipc").Whitespace) => void;
    /** Show more of the file around the hunks; `whole` opens all of it (T7.3). */
    onexpand?: (whole: boolean) => void;
    /** Whether the window's keys are the diff's (11 §7): in the main window only while the
        Diff panel has the focus; a window of its own has nothing else to give them to. */
    active?: boolean;
    /** The working tree file (F-722): `null` or absent, the diff is read-only; `blocked` says
        why it cannot be edited. Otherwise its right side is the file, editable in place. */
    edit?: { blocked: string | null } | null;
    /** Off where the file is named already: the compare window's title and header. */
    showPath?: boolean;
    /** What the panes hold, above each; from the diff's spec when the host knows no better
        (the compare window knows the parent commit's id). */
    captions?: SideCaptions;
    /** The file itself, not a diff: an unchanged or ignored file has nothing to compare. */
    whole?: boolean;
  }

  let {
    diff,
    path,
    stageable: stageableFile = false,
    hunkButtons = true,
    onstage,
    onblame,
    onlinecontext,
    onlinepick,
    whitespace = "none",
    onwhitespace,
    onexpand,
    active = true,
    showPath = true,
    captions,
    edit = null,
    whole = false,
  }: Props = $props();

  /** Converted lines are not the file's bytes: a patch built from them would not apply. */
  const stageable = $derived(stageableFile && !(diff.kind === "text" && diff.converted));

  const wsButton = $derived(whitespaceButton(whitespace));

  /** The working file, open for this very diff: the right side (Unified: every line but the
      deleted ones) is then the file, typed into where it is shown. */
  const opened = $derived(diffEdit.openFor(diffStore.repo, diffStore.shownSpec, path));
  let editor = $state.raw<DiffPaneEditor | null>(null);
  /** Where the editor goes: the right pane side by side, the one pane in Unified. */
  let editorHost: HTMLDivElement | undefined = $state();
  /** How far the editor's text runs past its column: the sideways scroll reaches that far. */
  let editorOverflow = $state(0);
  /** Edits not saved yet: Stage, Unstage and Discard wait, their patch is cut from the disk. */
  const dirty = $derived(editor !== null && diffEdit.dirty);
  const SAVE_FIRST = `Save the file first (${prettyKeys("CmdOrCtrl+S")}): staging takes the lines on disk`;
  const wrap = $derived(settings.current.diffWrap && diff.kind === "text");
  const wrapTool = $derived(wrapButton(settings.current.diffWrap));
  /** One editor per file: it lives on through new diffs of it, a layout switch and a save. */
  const editorFor = $derived(
    opened && diff.kind === "text" ? `${opened.repo}:${opened.spec.kind}:${opened.path}` : null,
  );

  function toggleWrap() {
    void settings.set("diffWrap", !settings.current.diffWrap);
  }

  const ROW_HEIGHT = 18;
  const BUFFER_ROWS = 12;
  /** Rows of context a jump leaves above the change it lands on. */
  const LEAD = 3;
  /** The height of a button in the gutter: its anchor keeps half of it clear of the edges. */
  const ACT_HEIGHT = 18;

  const mode = $derived(diffStore.layout);
  /** Side by side only: both sides on the same rows, or each side's own (08 §12.2). */
  const sideLayout = $derived(settings.current.diffLayout);
  const alignedTool = $derived(alignedButton(sideLayout));
  let findBar: ReturnType<typeof DiffFindBar> | undefined = $state();
  let unifiedEl: HTMLDivElement | undefined = $state();
  let leftEl: HTMLDivElement | undefined = $state();
  let rightEl: HTMLDivElement | undefined = $state();
  /** Each scroller's own position. Side by side the panes differ: the lines of a change
      are fewer on one side, and `diff-sync` maps one onto the other. */
  let uTop = $state(0);
  let lTop = $state(0);
  let rTop = $state(0);
  let viewportHeight = $state(0);
  /** Where the arrows and F6 step to (#13): above the first change, Next goes to it. */
  let steps = $state<ChangeSteps>({ prev: -1, next: 0 });
  /** The change a jump or an opening put on screen, held in rows and put back every frame
      until the layout settles: an editor that measures its lines a frame late, a whole file
      that loads after the hunks, or a pane that ends before the change moved it (R-773).
      Cleared by the user's own wheel, pointer or key, or after `REVEAL_MS`. */
  let revealing: { index: number; until: number } | null = null;
  const REVEAL_MS = 1000;
  const lead = $derived(revealLead(viewportHeight, ROW_HEIGHT, LEAD));
  /** Lines the user opened out of the folds, by old line number (#16). */
  let revealed = $state<LineRange[]>([]);
  /** Every line open: Ctrl+click on a fold, and the whole file, which keeps the strips (R-748). */
  const EVERY_LINE: LineRange = { from: 1, to: Number.MAX_SAFE_INTEGER };

  const hunks = $derived<Hunk[]>(diff.kind === "text" ? diff.hunks : []);
  const language = $derived(diff.kind === "text" ? mappedLanguage(path, settings.current.grammarRules) ?? diff.language : null);
  let grammar = $state<string | null>(null);
  $effect(() => {
    const wanted = language;
    return followGrammar(loadLanguage(wanted), loaded => grammar = loaded ? wanted : null);
  });

  const entries = $derived(
    diff.kind === "text"
      ? foldDiff({
          hunks,
          oldTotal: diff.oldTotal,
          newTotal: diff.newTotal,
          context: diffStore.foldContext,
          revealed: settings.current.diffWholeFile ? [EVERY_LINE] : revealed,
          strips: stageable && hunkButtons,
        })
      : [],
  );

  /** Whether a change of indentation alone is marked: only while it is not ignored. */
  const indent = $derived(wsButton.indent);
  /** The blocks of the file (08 §12): each pane's own rows, the unified rows. */
  const base = $derived(buildBlocks(entries, { indent }));
  /** What is drawn: side by side aligned it is the same blocks on shared rows, with filler. */
  const model = $derived(mode === "split" && sideLayout === "aligned" ? alignModel(base) : base);

  /** Parsed once per diff, per side: a block comment must survive the line it opened on. */
  const tokens = $derived(
    diffTokens(
      {
        hunks,
        language: grammar === language ? language : null,
        oldText: diff.kind === "text" ? diff.oldText : null,
        newText: diff.kind === "text" ? diff.newText : null,
      },
      () => entries,
    ),
  );


  const changeList = $derived(changes(model));
  /** Where each change starts in the list a jump scrolls: the left pane, or the unified one. */
  const starts = $derived(changeList.map((change) => changeRow(model, change, mode === "unified")));
  const nav = $derived(navState(starts.length, steps));
  const navTop = $derived(mode === "unified" ? uTop : lTop);

  /** The blocks of the change a jump landed on, lit briefly so the eye finds them (F-541). */
  let flash = $state<{ from: number; to: number } | null>(null);
  let flashTimer: ReturnType<typeof setTimeout> | undefined;

  function flashChange(index: number) {
    const change = changeList[index];
    if (!change) return;
    clearTimeout(flashTimer);
    flash = null;
    // A frame without the class, so the same rows lit again start their fade over.
    requestAnimationFrame(() => {
      flash = { ...change };
      flashTimer = setTimeout(() => (flash = null), FLASH_MS);
    });
  }

  function flashed(row: { block: number; blockKind: BlockKind }): boolean {
    return flash !== null && row.blockKind !== "equal" && row.block >= flash.from && row.block <= flash.to;
  }

  let rowsWidth = $state(0);
  /** The sign column, measured: it is sized in `ch` of the code font. */
  let signWidth = $state(0);
  /** Side by side, while the divider is dragged; the settings hold it once let go (R-535). */
  let dragShare = $state<number | null>(null);
  let dragFrom: { x: number; share: number } | null = null;
  const share = $derived(dragShare ?? settings.current.diffSplit);
  const sideWidth = $derived(NUM_WIDTH + signWidth);

  const left = $derived(bandLeft(rowsWidth, share, sideWidth));

  function saveShare(next: number) {
    void settings.set("diffSplit", clampShare(next));
  }

  function ondividerdown(event: PointerEvent) {
    if (event.button !== 0) return;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    dragFrom = { x: event.clientX, share };
    dragShare = share;
    event.preventDefault();
  }

  function ondividermove(event: PointerEvent) {
    if (!dragFrom) return;
    dragShare = draggedShare(dragFrom.share, event.clientX - dragFrom.x, rowsWidth, sideWidth);
  }

  function ondividerup(event: PointerEvent) {
    const dropped = dragShare;
    if (!dragFrom) return;
    dragFrom = null;
    if (dropped !== null) saveShare(dropped);
    dragShare = null;
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
  }

  function ondividerkey(event: KeyboardEvent) {
    if (event.key === "ArrowLeft") saveShare(share - SPLIT_STEP);
    else if (event.key === "ArrowRight") saveShare(share + SPLIT_STEP);
    else if (event.key === "Home") saveShare(SPLIT_EVEN);
    else return;
    event.preventDefault();
  }

  /** What the band's » and × do: throw away in the working tree. The staged diff has none
      (Unstage is on its hunks and in the toolbar). With unsaved edits they take the block
      back in the editor instead: the file on disk is not what the diff shows (R-743). */
  const bandActions = $derived(bandAction(stageable, diffStore.lineActions));
  const IN_EDITOR = ` in the editor (${prettyKeys("CmdOrCtrl+Z")} undoes; save to write the file)`;

  function bandAct(block: Block, keys: readonly string[], label: string) {
    if (!editor || !dirty) return askDiscard(new Set(keys), label);
    const lines = (rows: PaneRow[], from: number, count: number) =>
      rows.slice(from, from + count).flatMap((row) => (row.kind === "line" ? [row.text] : []));
    editor.revert(
      block.rightStart,
      lines(model.right, block.rightRow, block.rightRows),
      lines(model.left, block.leftRow, block.leftRows),
    );
  }


  /** Only code is searchable: a hit on a fold would scroll to nothing useful. Side by side
      a row index is a row of that side's own pane. */
  const searchTexts = $derived.by<SearchRow[]>(() => {
    if (mode === "unified") {
      return model.unified.map((row) => [row.kind === "line" ? row.text : null, null]);
    }
    const text = (row: PaneRow | undefined) => (row?.kind === "line" ? row.text : null);
    return Array.from({ length: Math.max(model.left.length, model.right.length) }, (_, i) => [
      text(model.left[i]),
      text(model.right[i]),
    ]);
  });

  const find = new DiffSearch(() => searchTexts);

  /** Twenty is not enough: `offsetWidth` is whole pixels, and the error adds up per character. */
  const PROBE = "0".repeat(100);
  /** Measured in the hidden ruler row, which has the layout of every other row. */
  let codeWidth = $state(0);
  /** Side by side, the right code column: no longer as wide as the left one (R-535). */
  let rightWidth = $state(0);
  let probeWidth = $state(0);
  const charWidth = $derived(probeWidth / PROBE.length);
  let probeEl: HTMLSpanElement | undefined = $state();
  /** Pixels the code of every column is moved left by; the numbers stay put. */
  let sideways = $state(0);

  // --- wrapped rows (F-950): where each row is, from estimates and the rows drawn ---

  /** The advances of the code font, read again when the probe says the font changed. */
  const estimate = $derived.by(() => {
    void probeWidth;
    if (!wrap || !probeEl) return null;
    const style = getComputedStyle(probeEl);
    return fontEstimate(`${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`, charWidth);
  });
  /** Visual rows of the rows drawn, by index; they win over the estimate. Kept for one model,
      one width per pane and one font. */
  const measured = { unified: new Map<number, number>(), left: new Map<number, number>(), right: new Map<number, number>() };
  let measuredFor: readonly unknown[] = [];
  /** Each side's own visual rows the geometry was built from, to tell a measurement that differs. */
  let counted: { unified: Uint32Array | null; left: Uint32Array | null; right: Uint32Array | null } = {
    unified: null,
    left: null,
    right: null,
  };
  let measuredVersion = $state(0);
  let editorExtents = $state.raw<RowExtents | null>(null);
  let extentsPending = false;

  const sameExtents = (a: Float64Array, b: Float64Array) => a.length === b.length && a.every((value, i) => Math.abs(value - b[i]!) < 0.5);

  function readEditorExtents() {
    if (extentsPending) return;
    extentsPending = true;
    queueMicrotask(() => {
      extentsPending = false;
      const made = editor;
      if (!made || !wrap) {
        if (editorExtents) editorExtents = null;
        return;
      }
      const next = made.rowExtents(mode === "unified" ? model.unified.length : model.right.length);
      if (mode === "split") {
        const seen = measured.right;
        let changed = false;
        next.shown.forEach((on, i) => {
          if (!on || model.right[i]?.kind !== "line") return;
          const rows = Math.max(1, Math.round(next.natural[i]! / ROW_HEIGHT));
          if (seen.get(i) !== rows) {
            seen.set(i, rows);
            changed = true;
          }
        });
        if (changed) measuredVersion += 1;
      }
      const have = editorExtents;
      if (have && sameExtents(have.extent, next.extent) && sameExtents(have.natural, next.natural)) return;
      editorExtents = next;
    });
  }

  /** Where every row of each list is. Unwrapped, `index · ROW_HEIGHT`; wrapped, a line is as
      many rows as its text takes, and Aligned a pair is as tall as its taller side. */
  const geo = $derived.by(() => {
    void measuredVersion;
    const plain = {
      key: [model, mode, sideLayout] as readonly unknown[],
      unified: uniformRows(model.unified.length, ROW_HEIGHT),
      left: uniformRows(model.left.length, ROW_HEIGHT),
      right: uniformRows(model.right.length, ROW_HEIGHT),
      leftCounts: null as Uint32Array | null,
      rightCounts: null as Uint32Array | null,
    };
    // Unwrapped, nothing else is read: a resize or a divider drag does not rebuild the marks.
    counted = { unified: null, left: null, right: null };
    if (!wrap) return plain;
    const drawn = editor !== null ? editorExtents : null;
    const typed =
      drawn && drawn.extent.length === (mode === "unified" ? model.unified.length : model.right.length) ? drawn : null;
    if (mode === "unified" && typed) return { ...plain, unified: pixelRows(typed.extent, ROW_HEIGHT) };
    const est = estimate;
    const rightCode = mode === "split" ? rightWidth : codeWidth;
    if (!est || codeWidth <= 0 || rightCode <= 0) return plain;
    const key = [model, codeWidth, rightCode, est];
    if (key.some((part, i) => part !== measuredFor[i])) {
      measuredFor = key;
      for (const map of Object.values(measured)) map.clear();
    }
    if (mode === "unified") {
      const unified = rowCounts(model.unified, codeWidth, est, measured.unified);
      counted = { unified: editor ? null : unified, left: null, right: null };
      return { ...plain, unified: wrappedRows(unified, ROW_HEIGHT) };
    }
    const left = rowCounts(model.left, codeWidth, est, measured.left);
    const right = rowCounts(model.right, rightCode, est, measured.right);
    if (typed) {
      counted = { unified: null, left, right: null };
      const drawnRows = pixelRows(typed.extent, ROW_HEIGHT);
      return {
        ...plain,
        left: sideLayout === "aligned" ? drawnRows : wrappedRows(left, ROW_HEIGHT),
        right: drawnRows,
        leftCounts: left,
        rightCounts: right,
      };
    }
    counted = { unified: null, left, right: editor ? null : right };
    if (sideLayout === "aligned") {
      const both = wrappedRows(pairCounts(left, right), ROW_HEIGHT);
      return { ...plain, left: both, right: both, leftCounts: left, rightCounts: right };
    }
    return { ...plain, left: wrappedRows(left, ROW_HEIGHT), right: wrappedRows(right, ROW_HEIGHT) };
  });
  const panes = $derived<PaneGeometry>({ left: geo.left, right: geo.right });

  const unifiedRange = $derived(visibleRows(geo.unified, uTop, viewportHeight, BUFFER_ROWS));
  const leftRange = $derived(visibleRows(geo.left, lTop, viewportHeight, BUFFER_ROWS));
  const rightRange = $derived(visibleRows(geo.right, rTop, viewportHeight, BUFFER_ROWS));

  /** The connectors of the blocks near the viewport, from both panes' live scroll (08 §12).
      The scroll events that move `lTop` and `rTop` are once a frame and the state is read by
      the same flush that moves the rows, so the band and the rows share a frame. */
  const links = $derived(
    mode === "split"
      ? blockConnectors(
          model,
          { scrollTop: lTop, viewport: viewportHeight },
          { scrollTop: rTop, viewport: viewportHeight },
          panes,
          ACT_HEIGHT / 2,
        )
      : [],
  );

  /** Reads the height of the wrapped rows drawn and not read yet; one that differs from what
      the geometry assumed moves the rows below it. */
  function measureRows() {
    const used = counted;
    let changed = false;
    for (const [side, el] of [
      ["unified", unifiedEl],
      ["left", leftEl],
      ["right", rightEl],
    ] as const) {
      const counts = used[side];
      if (!el || !counts) continue;
      const seen = measured[side];
      for (const cell of el.querySelectorAll<HTMLElement>("[data-wrap]")) {
        const index = Number(cell.dataset.wrap);
        if (seen.has(index)) continue;
        const rows = Math.max(1, Math.round(cell.offsetHeight / ROW_HEIGHT));
        seen.set(index, rows);
        if (counts[index] !== rows) changed = true;
      }
    }
    if (changed) measuredVersion += 1;
  }

  $effect(() => {
    if (!wrap) return;
    void geo;
    void unifiedRange;
    void leftRange;
    void rightRange;
    untrack(measureRows);
  });

  /** Rows above the view that changed height (measured, rewrapped at another width, wrapping
      switched) would move what is on screen: each scroller keeps its top row where it was. */
  let shownGeo: typeof geo | null = null;
  $effect(() => {
    const now = geo;
    untrack(() => {
      const before = shownGeo;
      shownGeo = now;
      if (!before || revealing || before.key.some((part, i) => part !== now.key[i])) return;
      if (mode === "unified") {
        if (unifiedEl) keepTop(unifiedEl, before.unified, now.unified);
        return;
      }
      for (const [side, el] of [
        ["left", leftEl],
        ["right", rightEl],
      ] as const) {
        if (!el) continue;
        const top = anchoredTop(before[side], now[side], el.scrollTop);
        if (top !== el.scrollTop && guard.write(side, el.scrollTop, top)) el.scrollTop = top;
      }
    });
  });

  function keepTop(el: HTMLElement, before: RowGeometry, now: RowGeometry) {
    const top = anchoredTop(before, now, el.scrollTop);
    if (top !== el.scrollTop) el.scrollTop = top;
  }

  /** The widest line of each side: side by side, each column scrolls within its own width. */
  const widest = $derived.by(() => {
    const columns = (rows: PaneRow[]) => {
      let most = 0;
      for (const row of rows) {
        if (row.kind === "line") most = Math.max(most, textColumns(row.text) + (row.noNewline ? NO_NEWLINE_COLUMNS : 0));
      }
      return most + TRAILING_COLUMNS;
    };
    return { old: columns(model.left), new: columns(model.right) };
  });
  /** How far the lines of the diff move sideways. The editor's text is made at least this
      wide, so it follows the other column; typed past it, the editor reaches further. */
  const linesMax = $derived(
    wrap
      ? 0
      : mode === "split"
      ? Math.max(maxOffset(widest.old, charWidth, codeWidth), maxOffset(widest.new, charWidth, rightWidth))
      : maxOffset(Math.max(widest.old, widest.new), charWidth, codeWidth),
  );
  const sidewaysMax = $derived(wrap ? 0 : Math.max(linesMax, editor ? editorOverflow : 0));
  const shift = $derived(clampOffset(sideways, sidewaysMax));

  const paneEl = (side: PaneSide) => (side === "left" ? leftEl : rightEl);

  // --- synchronized scrolling: either pane drives the other through `diff-sync` ---

  const guard = new ScrollGuard();

  function viewOf(el: HTMLElement): PaneView {
    return { scrollTop: el.scrollTop, viewport: el.clientHeight };
  }

  /** Brings the other pane to where `from` is. The write is remembered, so the scroll event
      it raises is not mapped back. */
  function sync(from: PaneSide) {
    if (!leftEl || !rightEl) return;
    const l = viewOf(leftEl);
    const r = viewOf(rightEl);
    const target = from === "left" ? mapLeftScrollToRight(model, l, r, panes) : mapRightScrollToLeft(model, l, r, panes);
    const other: PaneSide = from === "left" ? "right" : "left";
    const el = paneEl(other)!;
    if (guard.write(other, el.scrollTop, target)) el.scrollTop = target;
    lTop = leftEl.scrollTop;
    rTop = rightEl.scrollTop;
  }

  function onpane(side: PaneSide) {
    const el = paneEl(side);
    if (!el) return;
    if (side === "left") lTop = el.scrollTop;
    else rTop = el.scrollTop;
    if (guard.echo(side, el.scrollTop)) return;
    // A pane clamped by a layout still settling must not drag the other one off the change.
    if (revealing) return;
    sync(side);
    settle();
  }

  /** The wheel over the gutter: one delta, both panes (each stops at its own end). */
  function onbandwheel(event: WheelEvent) {
    if (!leftEl || !rightEl) return;
    event.preventDefault();
    const side = wheelSideways(event, ROW_HEIGHT, viewportHeight);
    if (side !== 0) {
      if (sidewaysMax > 0) sideways = clampOffset(shift + side, sidewaysMax);
      return;
    }
    const scale = event.deltaMode === 1 ? ROW_HEIGHT : event.deltaMode === 2 ? viewportHeight : 1;
    const next = wheelScroll(model, viewOf(leftEl), viewOf(rightEl), event.deltaY * scale, panes);
    for (const [side, el, top] of [
      ["left", leftEl, next.left],
      ["right", rightEl, next.right],
    ] as const) {
      if (guard.write(side, el.scrollTop, top)) el.scrollTop = top;
    }
    lTop = leftEl.scrollTop;
    rTop = rightEl.scrollTop;
  }

  /** The row index to centre in the pane that holds it; the other pane follows. */
  function scrollToRow(index: number, side: PaneSide = "left") {
    const el = mode === "unified" ? unifiedEl : paneEl(side);
    if (!el) return;
    const rows = mode === "unified" ? geo.unified : geo[side];
    el.scrollTop = Math.max(rows.top(index) - Math.floor(viewportHeight / 2), 0);
  }

  /** Down to the hit the counter points at, and sideways when it is past an edge. */
  function revealHit() {
    const hit = find.current;
    if (!hit) return;
    scrollToRow(hit.index, hit.side);
    const text = searchTexts[hit.index]?.[hit.side === "left" ? 0 : 1];
    if (wrap || text === null || text === undefined || charWidth === 0) return;
    const from = textColumns(text.slice(0, hit.from)) * charWidth;
    const to = textColumns(text.slice(0, hit.to)) * charWidth;
    const view = hit.side === "right" ? rightWidth : codeWidth;
    sideways = revealOffset(shift, view, from, to, sidewaysMax, REVEAL_MARGIN_COLUMNS * charWidth);
  }

  function onwheel(event: WheelEvent) {
    const delta = wheelSideways(event, ROW_HEIGHT);
    if (delta === 0 || sidewaysMax === 0) return;
    event.preventDefault();
    sideways = clampOffset(shift + delta, sidewaysMax);
  }

  function openFind() {
    find.open();
    queueMicrotask(() => findBar?.focus());
  }

  /** The hunk a fold row opens onto, for the Stage, Unstage and Discard it carries. */
  function hunkBelow(rows: readonly { kind: string; block: number }[], index: number): number | null {
    const next = rows[index + 1];
    return next && next.kind !== "gap" ? model.blocks[next.block]!.hunk : null;
  }

  /** Ctrl+click opens every fold at once; a fold whose lines are not here asks for them. */
  function openGap(gap: Gap, how: "up" | "down" | "all", event: MouseEvent) {
    const whole = primary(event, ON_MAC);
    revealed = [...revealed, whole ? EVERY_LINE : revealRange(gap, how)];
    if (!gap.loaded) loadWholeFile();
  }

  function loadWholeFile() {
    if (onexpand) onexpand(true);
    else if (diffStore.repo !== null) void diffStore.expand(diffStore.repo, true);
  }

  /** Whole file switched on over a diff of hunks: its other lines are asked for once per file,
      so one too long to come whole is not asked for again and again. */
  let wholeAskedFor: string | null = null;
  $effect(() => {
    if (!settings.current.diffWholeFile) {
      wholeAskedFor = null;
      return;
    }
    if (!missingLines(entries) || wholeAskedFor === path) return;
    wholeAskedFor = path;
    untrack(loadWholeFile);
  });

  /** Stage and Unstage act on one block, every changed line of it. */
  function applyHunk(hunk: number, reverse: boolean) {
    onstage?.(hunkKeys(model, hunk), reverse);
  }

  /** Opens the Investigate window (#15) on the file. */
  function startInvestigate() {
    const repo = diffStore.repo;
    const spec = diffStore.spec;
    if (repo === null || !spec) return;
    void openInvestigate(repo, path, investigateRev(spec), null);
  }

  /** Which lines a Discard is about to throw away; `null` while nothing is pending. */
  let pendingDiscard = $state.raw<{ keys: Set<string>; label: string; of: FileDiff; wholeFile: boolean } | null>(null);

  function askDiscard(keys: Set<string>, label: string) {
    if (keys.size === 0) return;
    const wholeFile = diff.kind === "text" && discardsWholeNewFile(diff, keys);
    pendingDiscard = { keys, label, of: diff, wholeFile };
  }

  async function confirmDiscard() {
    const pending = pendingDiscard;
    if (!pending) return;
    pendingDiscard = null;
    try {
      await diffStore.discardLines(pending.keys, pending.of);
    } catch (err) {
      errors.report(err, "Could not discard the lines", path);
    }
  }

  async function stashBlock(hunk: number) {
    const keys = hunkKeys(model, hunk);
    if (keys.size === 0) return;
    try {
      await diffStore.stashLines(keys, diff);
    } catch (err) {
      errors.report(err, "Could not stash the lines", path);
    }
  }

  function settle() {
    const rows = mode === "unified" ? geo.unified : geo.left;
    const top = rows.rowAt(navTop);
    const bottom = rows.rowAt(navTop + viewportHeight) - 1;
    steps = changeSteps(starts, top, bottom, lead);
  }

  const paneTone = (row: PaneRow | undefined, left: boolean) =>
    row?.kind === "line" ? toneOf(row.blockKind, left, true) : "";
  // The marks stand where their rows are: wrapped, a tall line moves every mark below it.
  const marks = $derived(
    mode === "unified"
      ? rowMarks(
          model.unified.map((row) => (row.kind === "line" ? toneOf(row.blockKind, row.type === "delete") : "")),
          geo.unified,
          viewportHeight,
        )
      : rowMarks(
          model.right.map((row, at) => paneTone(row, false) || paneTone(model.left[at], true)),
          geo.right,
          viewportHeight,
        ),
  );

  /** The scroll offset that puts `row` `lead` base rows below the top of the view: in pixels,
      so a tall wrapped line above it does not push it off the screen. */
  const revealAt = (rows: RowGeometry, row: number) => Math.max(rows.top(row) - lead * ROW_HEIGHT, 0);

  function placeRow(row: number) {
    if (mode === "unified") {
      if (unifiedEl) unifiedEl.scrollTop = revealAt(geo.unified, row);
      return;
    }
    for (const [side, el] of [
      ["left", leftEl],
      ["right", rightEl],
    ] as const) {
      const top = revealAt(geo[side], row);
      if (el && guard.write(side, el.scrollTop, top)) el.scrollTop = top;
    }
  }

  /** Change `index` `lead` rows below the top of every pane, each at its own row. */
  function placeChange(index: number) {
    const change = changeList[index];
    if (!change) return;
    const rows = changeRows(model, change);
    if (mode === "unified") {
      if (unifiedEl) unifiedEl.scrollTop = revealAt(geo.unified, rows.unified);
      return;
    }
    for (const [side, el, row] of [
      ["left", leftEl, rows.left],
      ["right", rightEl, rows.right],
    ] as const) {
      if (!el) continue;
      const top = revealAt(geo[side], row);
      if (guard.write(side, el.scrollTop, top)) el.scrollTop = top;
    }
  }

  function reveal(index: number) {
    const held = { index, until: performance.now() + REVEAL_MS };
    revealing = held;
    steps = stepsAround(index);
    placeChange(index);
    const again = () => {
      if (revealing !== held) return;
      if (performance.now() > held.until) {
        revealing = null;
        return;
      }
      placeChange(index);
      requestAnimationFrame(again);
    };
    requestAnimationFrame(again);
  }

  /** The user's own scroll ends a reveal still being held; a key the diff took (a jump, in
      the window's capture phase) does not. */
  function release(event: Event) {
    if (!event.defaultPrevented) revealing = null;
  }

  function jump(delta: number) {
    const target = delta < 0 ? steps.prev : steps.next;
    if (target < 0 || target >= starts.length) return;
    reveal(target);
    flashChange(target);
  }

  function onunified() {
    if (!unifiedEl) return;
    uTop = unifiedEl.scrollTop;
    if (!revealing) settle();
  }

  /** Listens in the capture phase, ahead of the main window's own F6: a key the diff takes
      is marked handled before the panel walk looks at it. */
  function onkeydown(event: KeyboardEvent) {
    // A dialog above the panel has the keys (11 §1).
    if (modals.any || foreign(event, ON_MAC)) return;
    const press = {
      key: event.key,
      code: event.code,
      ctrl: primary(event, ON_MAC),
      shift: event.shiftKey,
      alt: event.altKey,
    };
    const action = diffKey(press, { active, findShowing: find.showing, prev: nav.prev, next: nav.next });
    if (action === null) return;
    event.preventDefault();
    if (action.kind === "jump") jump(action.by);
    else if (action.kind === "layout") void diffStore.setLayout(mode === "split" ? "unified" : "split");
    else if (action.kind === "find") {
      if (find.showing) find.close();
      else openFind();
    }
    else if (action.kind === "investigate") startInvestigate();
    else if (action.kind === "wrap") toggleWrap();
    else find.close();
  }

  $effect(() => {
    void diffStore.loadPreferences();
  });

  // The geometry of the band is read from the panes' scroll and size, so both are re-read
  // whenever either pane is resized: a window or a divider drag clamps scrollTop without the
  // band hearing of it otherwise (R-628 c).
  $effect(() => {
    const els = [unifiedEl, leftEl, rightEl].filter((el): el is HTMLDivElement => !!el);
    if (els.length === 0) return;
    const observer = new ResizeObserver(() => {
      viewportHeight = (unifiedEl ?? leftEl)?.clientHeight ?? 0;
      if (leftEl) lTop = leftEl.scrollTop;
      if (rightEl) rTop = rightEl.scrollTop;
      if (unifiedEl) uTop = unifiedEl.scrollTop;
    });
    for (const el of els) observer.observe(el);
    return () => observer.disconnect();
  });

  // Another layout is another set of scrollers, each starting at the top.
  $effect(() => {
    void mode;
    void sideLayout;
    untrack(() => {
      uTop = lTop = rTop = 0;
      steps = { prev: -1, next: 0 };
    });
  });

  // A new model (a fold opened, another whitespace mode) moves every anchor after it: the
  // right pane is put back where the left one is. Being typed into, the right pane stays and
  // the left one follows it.
  $effect(() => {
    void model;
    void leftEl;
    void rightEl;
    untrack(() => {
      if (revealing) placeChange(revealing.index);
      else if (mode === "split") sync(editor ? "right" : "left");
    });
  });

  // Another file, or the same file on the other side of the index: the view starts over.
  $effect(() => {
    void path;
    void diffStore.spec?.kind;
    find.rewind();
    revealed = [];
    pendingDiscard = null;
    sideways = 0;
    flash = null;
    revealing = null;
    for (const el of [unifiedEl, leftEl, rightEl]) if (el) el.scrollTop = 0;
    opening = true;
  });

  /** Another file opens at its first change, as if Next Change had been pressed; a reload
      of the same one (after staging) stays where it is. */
  let opening = false;
  $effect(() => {
    void starts;
    const el = mode === "unified" ? unifiedEl : leftEl;
    if (!opening || !el) return;
    opening = false;
    if (starts.length > 0) untrack(() => reveal(0));
  });

  $effect(() => () => clearTimeout(flashTimer));

  /** A new diff, a new layout or a resized view: the arrows follow what is on screen. */
  $effect(() => {
    void starts;
    void viewportHeight;
    untrack(settle);
  });

  /** Typing lands on the first hit. `untrack` keeps a resize from re-scrolling the view. */
  $effect(() => {
    void find.applied;
    untrack(() => {
      find.rewind();
      revealHit();
    });
  });

  // --- the right side as the working file itself (F-722) ---

  // An editable diff opens its file; the right side becomes the file once it is read.
  $effect(() => {
    const repo = diffStore.repo;
    const spec = diffStore.shownSpec;
    if (repo === null || !spec || diff.kind !== "text" || edit?.blocked !== null) return;
    untrack(() => {
      if (!diffEdit.isFor(path)) void diffEdit.start(repo, spec, path);
    });
  });

  $effect(() => {
    if (editorFor === null) return;
    const made = untrack(() => {
      const created: DiffPaneEditor = new DiffPaneEditor(
        diffEdit.currentText(),
        mode,
        {
          changed: () => {
            diffEdit.dirty = created.dirty;
            diffStore.edited();
          },
          save: () => void saveFile(),
          sideways: (left, overflow) => {
            editorOverflow = overflow;
            if (left !== shift) sideways = left;
          },
          heights: readEditorExtents,
        },
        diffEdit.opened?.text,
      );
      return created;
    });
    editor = made;
    diffEdit.attach({ text: () => made.text(), focused: () => made.focused, save: () => void saveFile() });
    return () => {
      diffEdit.detach();
      made.destroy();
      editor = null;
    };
  });

  $effect(() => {
    const made = editor;
    if (made) return followGrammar(languageSupport(language), grammar => made.setLanguage(grammar));
  });

  /** The editor had the focus when the layout switched: its old pane goes, and the focus with it. */
  let refocus = false;
  $effect.pre(() => {
    void mode;
    refocus = untrack(() => editor?.focused ?? false);
  });

  // Into the pane of the layout on screen, at the sideways offset of the other columns.
  $effect(() => {
    const host = editorHost;
    const made = editor;
    if (!host || !made) return;
    made.mount(host, mode);
    made.scrollSideways(untrack(() => shift));
    if (refocus) made.view.focus();
    refocus = false;
  });

  $effect(() => {
    const left = shift;
    editor?.scrollSideways(left);
  });

  /** Reload, or the file changed on disk while clean: the editor takes the text on disk, and
      Undo brings the edits back. */
  let taken = diffEdit.generation;
  $effect(() => {
    const generation = diffEdit.generation;
    untrack(() => {
      if (generation === taken) return;
      taken = generation;
      const file = diffEdit.opened;
      if (editor && file) editor.replace(file.text);
    });
  });

  /** The rows the editor draws, from the same model and state as the HTML rows. */
  const editorRows = $derived.by(() => {
    if (editor === null) return null;
    const side = mode === "unified" ? "left" : "right";
    const look: RowLook = {
      flash,
      hits: (index) => find.spansFor(index, side),
      current: (index, start) => find.isCurrent(index, side, start),
      fold: foldStrip,
    };
    return mode === "unified"
      ? unifiedRows(model.unified, look, (row) => unifiedTokens(tokens, row))
      : splitRows(model.right, look);
  });

  $effect(() => {
    const rows = editorRows;
    if (editor && rows) editor.setRows({ rows });
  });

  $effect(() => {
    const made = editor;
    const on = wrap;
    void editorRows;
    if (!made) return;
    made.setWrap(on);
    untrack(readEditorExtents);
  });

  $effect(() => {
    const made = editor;
    if (!made) return;
    const left = geo.leftCounts;
    const right = geo.rightCounts;
    const aligned = wrap && mode === "split" && sideLayout === "aligned";
    untrack(() => {
      const rows = model.right;
      if (!aligned || !left || !right || right.length !== rows.length) {
        made.setPads(null);
        return;
      }
      const pads = new Float64Array(rows.length);
      rows.forEach((row, i) => {
        if (row.kind === "gap") return;
        pads[i] = Math.max((left[i] ?? 0) - right[i]!, row.kind === "filler" ? 1 : 0) * ROW_HEIGHT;
      });
      made.setPads(pads);
    });
  });

  type FoldRole = "both" | "left" | "right";

  function foldProps(gap: Gap, hunk: number | null, role: FoldRole) {
    return {
      gap,
      hunk,
      role,
      stageable: stageable && hunkButtons,
      actions: diffStore.lineActions,
      frozen: dirty ? SAVE_FIRST : null,
      onopen: (how: "up" | "down" | "all", event: MouseEvent) => openGap(gap, how, event),
      onstage: (reverse: boolean) => hunk !== null && applyHunk(hunk, reverse),
      ondiscard: () => hunk !== null && askDiscard(hunkKeys(model, hunk), "this block"),
      onstash: () => hunk !== null && void stashBlock(hunk),
    };
  }

  /** A fold of the editor: the strip the HTML rows draw, mounted into the editor's row. */
  function foldStrip(gap: Gap, index: number): { id: string; render: (host: HTMLElement) => () => void } {
    const unified = mode === "unified";
    const props = foldProps(gap, hunkBelow(unified ? model.unified : model.right, index), unified ? "both" : "right");
    return {
      id: JSON.stringify([gap, props.hunk, props.role, props.stageable, props.actions, props.frozen]),
      render: (host) => {
        const strip = mount(DiffFold, { target: host, props });
        return () => void unmount(strip);
      },
    };
  }

  /** `force`: Keep Mine, over a file that changed on disk. */
  async function saveFile(force = false) {
    const made = editor;
    if (!made) return;
    const doc = made.doc;
    if (await diffEdit.save(doc.toString(), force)) made.markSaved(doc);
    // Typed while the save was on its way: still dirty.
    diffEdit.dirty = made.dirty;
  }

  // --- what a row looks like ---

  function paneLine(side: PaneSide, row: PaneLine) {
    const block = model.blocks[row.block]!;
    // An unchanged line quotes the old text on both sides; its twin has the other number.
    const twin =
      row.blockKind === "equal"
        ? side === "left"
          ? block.rightStart + row.line - block.leftStart
          : block.leftStart + row.line - block.rightStart
        : null;
    return paneTokens(tokens, side, row.line, row.text, twin);
  }

  const captionsShown = $derived(captions ?? (diffStore.spec ? sideCaptions(diffStore.spec) : null));

  function lineAt(event: MouseEvent): { line: number; side: PaneSide } | null {
    if (!(event.target instanceof Element)) return null;
    const hit = event.target.closest<HTMLElement>("[data-tool-line]");
    const line = Number(hit?.dataset.toolLine);
    if (line > 0) return { line, side: hit?.dataset.toolSide === "left" ? "left" : "right" };
    if (!editor || !event.target.closest(".cm-line")) return null;
    const pos = editor.view.posAtCoords({ x: event.clientX, y: event.clientY });
    return pos === null ? null : { line: editor.doc.lineAt(pos).number, side: "right" };
  }

  function lineContext(event: MouseEvent) {
    if (!onlinecontext) return;
    const hit = lineAt(event);
    if (hit) onlinecontext(hit.line, hit.side, event);
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

{#snippet paneCells(side: PaneSide, row: PaneLine, index: number, tone: string)}
  <span class="num {tone}">{row.line}</span>
  <span class="sign {tone}">{tone === "" ? "" : side === "left" ? "−" : "+"}</span>
  <span class="code mono {tone}"
    ><span class="text"
      >{#each mergePieces(row.text, paneLine(side, row), row.inline, find.spansFor(index, side)) as piece, i (i)}<span
          class={piece.cls}
          class:word={piece.changed}
          class:hit={piece.hit}
          class:current={find.isCurrent(index, side, piece.start)}>{piece.text}</span
        >{/each}</span
    ></span
  >
{/snippet}

<!-- Wrapped (F-950), a row is as tall as its geometry says: the cells take their text's height
     (the number on its first visual row), and Aligned the filler under them makes up the
     taller line opposite. `data-wrap` is what `measureRows` reads. -->
{#snippet pane(side: PaneSide, rows: PaneRow[], range: { start: number; end: number }, at: RowGeometry)}
  {#each rows.slice(range.start, range.end) as row, k (range.start + k)}
    {@const index = range.start + k}
    {#if row.kind === "gap"}
      <div class="line" style:top="{at.top(index)}px">
        <DiffFold {...foldProps(row.gap, hunkBelow(rows, index), side)} />
      </div>
    {:else if row.kind === "filler"}
      <div class="line" style:top="{at.top(index)}px" style:height={wrap ? `${at.height(index)}px` : undefined} aria-hidden="true">
        <span class="filler"></span>
      </div>
    {:else}
      {@const tone = toneOf(row.blockKind, side === "left", true)}
      <div
        class="line"
        class:wrapped={wrap}
        class:flash={flashed(row)}
        style:top="{at.top(index)}px"
        style:height={wrap ? `${at.height(index)}px` : undefined}
        data-line={side === "right" ? row.line : undefined}
        data-tool-line={row.line}
        data-tool-side={side}
      >
        {#if wrap}
          <div class="cells" data-wrap={index}>{@render paneCells(side, row, index, tone)}</div>
          {#if sideLayout === "aligned"}<span class="filler under"></span>{/if}
        {:else}
          {@render paneCells(side, row, index, tone)}
        {/if}
      </div>
    {/if}
  {/each}
{/snippet}

{#snippet unifiedCells(row: UnifiedLine, index: number, tone: string)}
  <span class="num {tone}" data-tool-line={row.old ?? undefined} data-tool-side="left">{row.old ?? ""}</span>
  <span class="num {tone}" data-tool-line={row.new ?? undefined} data-tool-side="right">{row.new ?? ""}</span>
  <span class="sign {tone}">{row.type === "delete" ? "−" : row.type === "insert" ? "+" : ""}</span>
  <span class="code mono {tone}"
    ><span class="text"
      >{#each mergePieces(row.text, unifiedTokens(tokens, row), row.inline, find.spansFor(index, "left")) as piece, i (i)}<span
          class={piece.cls}
          class:word={piece.changed}
          class:hit={piece.hit}
          class:current={find.isCurrent(index, "left", piece.start)}>{piece.text}</span
        >{/each}</span
    ></span
  >
{/snippet}

{#snippet unifiedRow(row: UnifiedLine, index: number)}
  {@const tone = toneOf(row.blockKind, row.type === "delete")}
  <div
    class="line"
    class:wrapped={wrap}
    class:flash={flashed(row)}
    style:top="{geo.unified.top(index)}px"
    style:height={wrap ? `${geo.unified.height(index)}px` : undefined}
    data-line={row.type === "delete" ? undefined : (row.new ?? undefined)}
    data-tool-line={row.new ?? row.old ?? undefined}
    data-tool-side={row.new == null ? "left" : "right"}
  >
    {#if wrap}
      <div class="cells" data-wrap={index}>{@render unifiedCells(row, index, tone)}</div>
    {:else}
      {@render unifiedCells(row, index, tone)}
    {/if}
  </div>
{/snippet}

<div class="diff" role="group" aria-label="File diff" onwheelcapture={release} onpointerdowncapture={(event) => {
  release(event);
  if (onlinepick) onlinepick(lineAt(event)?.line ?? null);
}} onkeydowncapture={release} oncontextmenu={lineContext}>
  <div class="bar">
    {#if showPath}<span class="path mono truncate">{path}{dirty ? " *" : ""}</span>{:else}<span class="grow"></span>{/if}
    {#if diff.kind === "text"}
      {@const eol = eolLabel(diff.eol, diff.oldTotal, diff.newTotal)}
      {#if eol.warn}
        <span class="badge-warning" title={eol.title}>{eol.text}</span>
      {:else}
        <span class="eol" title={eol.title}>{eol.text}</span>
      {/if}
      {#if diff.lossyEncoding}<span class="warn">not valid UTF-8</span>{/if}
      {#if diff.converted}<span class="warn" title="Shown converted; stage or discard the file whole">{diff.converted}</span>{/if}
      <button type="button" class="btn sm" disabled={!nav.prev} onclick={() => jump(-1)} title="Previous change ({prettyKeys('Shift+F6')})"
        ><Icon name="prev" /></button
      >
      <button type="button" class="btn sm" disabled={!nav.next} onclick={() => jump(1)} title="Next change (F6)"><Icon name="next" /></button>
      <button
        type="button"
        class="btn sm"
        aria-pressed={settings.current.diffWholeFile}
        title="Show the whole file; off: unchanged lines fold into “N lines hidden” rows"
        onclick={() => void settings.set("diffWholeFile", !settings.current.diffWholeFile)}>Whole file</button
      >
      <button
        type="button"
        class="btn sm"
        aria-pressed={wrapTool.pressed}
        disabled={wrapTool.disabled}
        title={wrapTool.title}
        onclick={toggleWrap}>Wrap</button
      >
      <button
        type="button"
        class="btn sm"
        aria-pressed={find.showing}
        title="Search the lines shown in this diff ({prettyKeys('CmdOrCtrl+F')}); open the folds to search the whole file"
        onclick={() => (find.showing ? find.close() : openFind())}>Find</button
      >
    {/if}
    <!-- A file the mode hides entirely still needs the button that shows it (F-067). -->
    {#if onwhitespace && (diff.kind === "text" || diff.kind === "whitespaceOnly")}
      <button
        type="button"
        class="btn sm"
        aria-pressed={wsButton.pressed}
        title={wsButton.title}
        onclick={() => onwhitespace(wsButton.next)}
        >{wsButton.label}</button
      >
    {/if}
    <!-- The right side is the file itself, so nothing opens it elsewhere. Where it cannot be
         edited, Save is off and says why. -->
    {#if edit && diff.kind === "text"}
      {@const refused = diffEdit.isFor(path) ? diffEdit.refused : null}
      <button
        type="button"
        class="btn sm"
        disabled={edit.blocked !== null || !dirty || diffEdit.saving}
        title={edit.blocked ?? refused ?? `Write the file in its own encoding and line endings (${prettyKeys("CmdOrCtrl+S")})`}
        onclick={() => void saveFile()}>Save</button
      >
    {/if}
    {#if diff.kind === "text"}
      {#if onblame}
        <button type="button" class="btn sm" title="Annotate every line with its commit" onclick={() => onblame()}
          >Blame</button
        >
      {/if}
      <button
        type="button"
        class="btn sm"
        disabled={diffStore.repo === null}
        title="Trace where the lines of this file came from ({prettyKeys('CmdOrCtrl+Alt+Shift+L')})"
        onclick={startInvestigate}>Investigate</button
      >
      <button
        type="button"
        class="btn sm"
        aria-pressed={diffStore.showMoves}
        title="Show a moved block as one move; off: as an ordinary deletion plus addition"
        onclick={() => diffStore.setShowMoves(!diffStore.showMoves)}
      >
        Moves
      </button>
      <button
        type="button"
        class="btn sm"
        aria-pressed={alignedTool.pressed}
        title={alignedTool.title}
        onclick={() => settings.set("diffLayout", alignedTool.next)}
      >
        {alignedTool.label}
      </button>
      <button
        type="button"
        class="btn sm"
        aria-pressed={mode === "unified"}
        title={layoutTip(mode)}
        onclick={() => diffStore.setLayout(mode === "split" ? "unified" : "split")}
      >
        Unified
      </button>
    {/if}
  </div>

  {#if editor}
    <EditBanners onkeep={() => void saveFile(true)} />
  {/if}

  {#if pendingDiscard}
    <ConfirmDialog
      title="Discard Changes"
      message={pendingDiscard.wholeFile
        ? `Throw away every line of ${path}? The file will be deleted from disk. Undo can put it back.`
        : `Throw away ${pendingDiscard.label} in ${path}? Undo can put them back.`}
      confirm="Discard"
      warning
      onanswer={(yes) => (yes ? void confirmDiscard() : (pendingDiscard = null))}
    />
  {/if}

  {#if find.showing && diff.kind === "text"}
    <DiffFindBar bind:this={findBar} {find} reveal={revealHit} />
  {/if}

  {#if (whole || diff.kind === "unchanged") && diffStore.repo !== null && diffStore.shownSpec}
    <FileContentView repo={diffStore.repo} spec={diffStore.shownSpec} {path} />
  {:else if diff.kind === "unchanged"}
    <EmptyState title="No change in this file." />
  {:else if diff.kind === "modeOnly"}
    <EmptyState
      title="Only the file mode changed: {modeChangeText(diff.oldMode, diff.newMode)}. The content is identical."
    />
  {:else if diff.kind === "emptyFile"}
    <EmptyState title="{diff.added ? 'An empty file was added' : 'An empty file was deleted'}: there are no lines to show." />
  {:else if diff.kind === "whitespaceOnly"}
    <EmptyState
      tone="warn"
      title="Only whitespace changed, and {wsButton.label} hides it."
      hint={onwhitespace
        ? `Click ${wsButton.label} in the bar above until it reads ${WHITESPACE_SHOWN_LABEL} to see the diff.`
        : "Choose Show every change in Preferences ▸ Diff View ▸ Whitespace to see the diff."}
    />
  {:else if diff.kind === "eolOnly"}
    <EmptyState title="Only the line endings changed: {eolChangeText(diff.from, diff.to)}. The content is identical." />
  {:else if diff.kind === "binary"}
    <FileSummary reason={binaryReason(diff.cause)} old={diff.old} next={diff.new} />
  {:else if diff.kind === "image"}
    <EmptyState title="Image ({diff.mime}) — {diff.oldSize} bytes → {diff.newSize} bytes." />
  {:else if diff.kind === "tooLarge"}
    <FileSummary reason={tooLargeReason(diff.limit)} old={diff.old} next={diff.new} />
  {:else if mode === "unified"}
    <div class="frame">
    <ScrollMarks {marks} onpick={placeRow} />
    <div class="scroll" data-select-text="diff" bind:this={unifiedEl} onscroll={onunified} {onwheel}>
      <div
        class="rows"
        style:height={editor ? undefined : `${geo.unified.total}px`}
        style:--shift="{shift}px"
      >
        <div class="line ruler" aria-hidden="true">
          <span class="num"></span>
          <span class="num"></span>
          <span class="sign" bind:offsetWidth={signWidth}></span>
          <span class="code mono" bind:clientWidth={codeWidth}
            ><span class="probe" bind:this={probeEl} bind:offsetWidth={probeWidth}>{PROBE}</span></span
          >
        </div>
        {#if editor}
          <div
            class="cm-host"
            style:--fold-left="{2 * NUM_WIDTH + signWidth}px"
            style:--fold-width="{codeWidth}px"
            style:--room="{linesMax}px"
            bind:this={editorHost}
          ></div>
        {:else}
          {#each model.unified.slice(unifiedRange.start, unifiedRange.end) as row, k (unifiedRange.start + k)}
            {@const index = unifiedRange.start + k}
            {#if row.kind === "gap"}
              <div class="line" style:top="{geo.unified.top(index)}px">
                <DiffFold {...foldProps(row.gap, hunkBelow(model.unified, index), "both")} />
              </div>
            {:else}
              {@render unifiedRow(row, index)}
            {/if}
          {/each}
        {/if}
      </div>
    </div>
    </div>
    <SidewaysScrollbar offset={shift} max={sidewaysMax} onscroll={(offset) => (sideways = offset)} />
  {:else}
    {#if captionsShown}
      <div class="captions">
        <span class="caption" style:flex-basis="{Math.round(left)}px" title={captionsShown.left}
          >{captionsShown.left}</span
        >
        <span class="caption-gap"></span>
        <span class="caption grow" title={captionsShown.right}>{captionsShown.right}</span>
      </div>
    {/if}
    <div class="panes" style:--shift="{shift}px" bind:clientWidth={rowsWidth}>
      <ScrollMarks {marks} onpick={placeRow} />
      <div
        class="pane left"
        data-select-text="diff"
        style:flex-basis="{Math.round(left)}px"
        bind:this={leftEl}
        onscroll={() => onpane("left")}
        {onwheel}
      >
        <div class="rows" style:height="{geo.left.total}px">
          <div class="line ruler" aria-hidden="true">
            <span class="num"></span>
            <span class="sign" bind:offsetWidth={signWidth}></span>
            <span class="code mono" bind:clientWidth={codeWidth}
              ><span class="probe" bind:this={probeEl} bind:offsetWidth={probeWidth}>{PROBE}</span></span
            >
          </div>
          {@render pane("left", model.left, leftRange, geo.left)}
        </div>
      </div>
      <!-- The band between the panes is the divider (drag it, or arrows while focused), the
           connectors of the blocks are drawn over it, and one action set per block over those. -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="band" onwheel={onbandwheel}>
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <div
          class="divider"
          class:dragging={dragShare !== null}
          role="separator"
          tabindex="0"
          aria-label="Width of the old and the new side"
          aria-orientation="vertical"
          aria-valuenow={Math.round(share * 100)}
          aria-valuemin={Math.round(SPLIT_MIN * 100)}
          aria-valuemax={Math.round(SPLIT_MAX * 100)}
          title="Drag to change the width of the two sides; double-click for an even split"
          onpointerdown={ondividerdown}
          onpointermove={ondividermove}
          onpointerup={ondividerup}
          onlostpointercapture={() => {
            dragFrom = null;
            dragShare = null;
          }}
          onkeydown={ondividerkey}
          ondblclick={() => saveShare(SPLIT_EVEN)}
        ></div>
        <svg class="connectors" width={BAND_WIDTH} height={viewportHeight} aria-hidden="true">
          {#each links as link (link.block + ":" + link.kind + ":" + link.moveId)}
            <path class="fill {link.kind}" d={link.path} />
          {/each}
          <!-- Outlines after every fill, so a neighbor's fill never covers them. -->
          {#each links as link (link.block + ":" + link.kind + ":" + link.moveId)}
            <path class="edge {link.kind}" d={link.edges} />
          {/each}
        </svg>
        <div class="band-ui">
          {#each links as link (link.block + ":" + link.kind + ":" + link.moveId)}
            {@const block = model.blocks[link.block]!}
            {#if link.kind !== "moved" && bandActions}
              {#if link.kind === "changed"}
                {#if link.anchor.center !== null}
                  <button
                    type="button"
                    class="bandact"
                    style:left="{ACTION_CENTER_X}px"
                    style:top="{link.anchor.center}px"
                    title={dirty
                      ? `Revert the whole block${IN_EDITOR}`
                      : bandActions === "discard"
                        ? "Revert the whole block: restore its deleted lines and remove its added lines (asks first)"
                        : "Unstage the whole block: its deleted and its added lines"}
                    onclick={() => bandAct(block, [...block.keys.deletes, ...block.keys.inserts], "the whole changed block (its deleted and its added lines)")}>»</button
                  >
                {/if}
              {:else}
                {#if block.keys.deletes.length > 0 && link.anchor.left !== null}
                  <button
                    type="button"
                    class="bandact"
                    style:left="{ACTION_LEFT_X}px"
                    style:top="{link.anchor.left}px"
                    title={dirty
                      ? `Restore these deleted lines${IN_EDITOR}`
                      : bandActions === "discard"
                        ? "Restore these deleted lines in the working tree (asks first)"
                        : "Unstage the deletion of these lines"}
                    onclick={() => bandAct(block, block.keys.deletes, "the deletion of these lines")}>»</button
                  >
                {/if}
                {#if block.keys.inserts.length > 0 && link.anchor.right !== null}
                  <button
                    type="button"
                    class="bandact"
                    style:left="{ACTION_RIGHT_X}px"
                    style:top="{link.anchor.right}px"
                    title={dirty
                      ? `Remove these added lines${IN_EDITOR}`
                      : bandActions === "discard"
                        ? "Remove these added lines from the working tree (asks first)"
                        : "Unstage these added lines"}
                    onclick={() => bandAct(block, block.keys.inserts, "these added lines")}>×</button
                  >
                {/if}
              {/if}
            {/if}
          {/each}
        </div>
      </div>
      <div class="pane right" data-select-text="diff" bind:this={rightEl} onscroll={() => onpane("right")} {onwheel}>
        <div class="rows" style:height={editor ? undefined : `${geo.right.total}px`}>
          <div class="line ruler" aria-hidden="true">
            <span class="num"></span>
            <span class="sign"></span>
            <span class="code mono" bind:clientWidth={rightWidth}></span>
          </div>
          {#if editor}
            <div
              class="cm-host"
              style:--fold-left="{NUM_WIDTH + signWidth}px"
              style:--fold-width="{rightWidth}px"
              style:--room="{linesMax}px"
              bind:this={editorHost}
            ></div>
          {:else}
            {@render pane("right", model.right, rightRange, geo.right)}
          {/if}
        </div>
      </div>
    </div>
    <SidewaysScrollbar offset={shift} max={sidewaysMax} onscroll={(offset) => (sideways = offset)} />
  {/if}
</div>

<style>
  .diff {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  /* Chrome, not content: the raised surface and a rule set it apart from the diff (#18). */
  .bar {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    flex: 0 0 auto;
    min-height: 32px;
    padding: var(--sp-2) var(--sp-4);
    background: var(--bg-elevated);
    border-bottom: 1px solid var(--border);
    font-size: var(--fs-dense);
  }

  .path {
    flex: 1 1 auto;
    min-width: 0;
  }

  .eol {
    color: var(--fg-secondary);
    font-size: var(--fs-header);
  }

  /* A change that needs a word of explanation, not a control: the tooltip says what it is. */
  .badge-warning {
    padding: 0 var(--sp-3);
    background: var(--badge-warning-bg);
    color: var(--badge-warning-fg);
    border-radius: var(--r-sm);
    font-size: var(--fs-header);
    line-height: 16px;
    cursor: default;
  }

  .warn {
    color: var(--status-warning);
    font-size: var(--fs-header);
  }

  /* Unified: one scroller. Sideways the code moves by `--shift`, under the scrollbar below
     the rows (R-470). */
  .scroll {
    position: relative;
    flex: 1 1 auto;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    background: var(--bg-editor);
  }

  .rows {
    position: relative;
  }

  /* The name of what each pane holds, above it: the panes' own widths, so each sits over its pane. */
  .captions {
    display: flex;
    flex: 0 0 auto;
    height: 22px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    color: var(--fg-secondary);
    font-size: var(--fs-header);
    line-height: 21px;
  }

  .caption {
    flex: 0 0 auto;
    min-width: 0;
    padding: 0 var(--sp-4);
    box-sizing: border-box;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }

  .caption.grow {
    flex: 1 1 0;
  }

  .caption-gap {
    flex: 0 0 42px;
    border-inline: 1px solid var(--border);
  }

  /* Side by side: two scrollers, kept level by `diff-sync`. Only the right one shows its bar. */
  .frame {
    position: relative;
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-height: 0;
  }

  .panes {
    position: relative;
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
    background: var(--bg-editor);
  }

  .pane {
    min-width: 0;
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .pane.left {
    flex: 0 0 auto;
    scrollbar-width: none;
  }

  .pane.left::-webkit-scrollbar {
    display: none;
  }

  .pane.right {
    flex: 1 1 0;
  }

  .line {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: stretch;
    height: 18px;
    line-height: 18px;
    font-size: var(--fs-code);
    white-space: pre;
  }

  /* Wrapped (F-950): the row's height is set inline from its geometry. The cells are as tall
     as their text, the filler under them (Aligned) as tall as the line opposite is taller.
     Any character may end a visual row, spaces included, as `diff-wrap` counts them. */
  .line.wrapped {
    flex-direction: column;
  }

  .cells {
    display: flex;
    flex: 0 0 auto;
    align-items: stretch;
    min-height: 18px;
  }

  .line.wrapped .code {
    white-space: break-spaces;
    word-break: break-all;
    overflow-wrap: anywhere;
    line-break: anywhere;
  }

  .line.wrapped .text {
    display: block;
    transform: none;
  }

  /* Over the row's own fills, fading out in `FLASH_MS`; with reduced motion it just stays
     lit that long. Feedback, not a transition: nothing waits for it. A tint, never opaque:
     the text and the add/remove colors stay readable through it. */
  .line.flash::after,
  .cm-host :global(.flash::after) {
    content: "";
    position: absolute;
    inset: 0;
    background: var(--diff-jump-flash);
    pointer-events: none;
    opacity: 0;
    animation: jump-flash 600ms ease-out;
  }

  @keyframes jump-flash {
    from {
      opacity: 0.4;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .line.flash::after,
    .cm-host :global(.flash::after) {
      animation: none;
      opacity: 0.4;
    }
  }

  .grow {
    flex: 1 1 auto;
  }

  .num,
  .cm-host :global(.num) {
    flex: 0 0 auto;
    width: 44px;
    padding-right: var(--sp-3);
    color: var(--diff-line-number);
    font-family: var(--font-mono);
    font-size: var(--fs-small);
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .code {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    user-select: text;
    color: var(--fg-primary);
  }

  /* One offset for every column: side by side, both halves move together. */
  .text {
    display: inline-block;
    vertical-align: top;
    transform: translateX(calc(-1 * var(--shift, 0px)));
  }

  /* The layout of a row, never seen: it measures a code column and one character. */
  .ruler {
    top: 0;
    visibility: hidden;
    pointer-events: none;
  }

  .probe {
    display: inline-block;
  }

  /* The +/− column: its own, two spaces clear of the code, never copied with it (#9). */
  .sign,
  .cm-host :global(.sign) {
    flex: 0 0 auto;
    width: 3.5ch;
    padding-left: 0.5ch;
    box-sizing: border-box;
    color: var(--fg-secondary);
    font-family: var(--font-mono);
    font-size: var(--fs-code);
    user-select: none;
  }

  /* Red is what is gone, green what is new, violet what moved: by the block's meaning, the
     same on both layouts. Numbers and signs sit on the gutter shade of their line. */
  .num.del,
  .sign.del,
  .cm-host :global(.num.del),
  .cm-host :global(.sign.del) {
    background: var(--diff-del-gutter);
  }

  .num.add,
  .sign.add,
  .cm-host :global(.num.add),
  .cm-host :global(.sign.add) {
    background: var(--diff-add-gutter);
  }

  .num.changed,
  .sign.changed,
  .cm-host :global(.num.changed),
  .cm-host :global(.sign.changed) {
    background: var(--diff-changed-gutter);
  }

  .num.move,
  .sign.move,
  .cm-host :global(.num.move),
  .cm-host :global(.sign.move) {
    background: var(--diff-move-line);
  }

  .code.del,
  .cm-host :global(.cm-line.del),
  .cm-host :global(.dv-del-line.del) {
    background: var(--diff-del-line);
  }

  .code.add,
  .cm-host :global(.cm-line.add) {
    background: var(--diff-add-line);
  }

  .code.changed,
  .cm-host :global(.cm-line.changed) {
    background: var(--diff-changed-line);
  }

  .code.move,
  .cm-host :global(.cm-line.move),
  .cm-host :global(.dv-del-line.move) {
    background: var(--diff-move-line);
  }

  /* Aligned: the row opposite a side with no line there. Thin diagonal hatching on a calm
     ground; the tile is 6 px and a row 18, so the lines run on across rows without a seam.
     Not text: never selected, copied or searched. */
  .filler,
  .cm-host :global(.sv-pad),
  .cm-host :global(.dv-gutter-filler) {
    flex: 1 1 auto;
    background-color: var(--diff-filler-bg);
    background-image: linear-gradient(
      45deg,
      transparent calc(50% - 0.5px),
      var(--diff-filler-hatch) calc(50% - 0.5px),
      var(--diff-filler-hatch) calc(50% + 0.5px),
      transparent calc(50% + 0.5px)
    );
    background-size: 6px 6px;
    user-select: none;
    pointer-events: none;
  }

  /* The band: the divider, the connectors over it, the buttons over those. Its width must
     match `BAND_WIDTH`. */
  .band {
    position: relative;
    flex: 0 0 42px;
    background: var(--diff-center-gutter-bg);
  }

  /* The panel divider's look (R-500): a hairline that lights under the pointer. The whole
     band is the grab zone. */
  .divider {
    position: absolute;
    inset: 0;
    z-index: 1;
    cursor: col-resize;
    outline: none;
  }

  .divider::before {
    content: "";
    position: absolute;
    inset-block: 0;
    left: calc(50% - var(--w-splitter) / 2);
    width: var(--w-splitter);
    background: var(--splitter-track);
    transition: background var(--t-fast) var(--ease-out);
  }

  .divider:hover::before,
  .divider.dragging::before,
  .divider:focus-visible::before {
    background: var(--splitter-active);
  }

  .connectors {
    position: absolute;
    top: 0;
    left: 0;
    z-index: 2;
    pointer-events: none;
  }

  .fill {
    fill: var(--diff-connector-fill);
    stroke: none;
  }

  /* The outline: one pixel, the two curves only; the sides sit on the panes' own edges. */
  .edge {
    fill: none;
    stroke: var(--diff-connector-stroke);
    stroke-width: 1;
    stroke-linecap: butt;
    shape-rendering: geometricPrecision;
  }

  /* A changed block is orange like its lines (R-629): the fill is the line tone, the outline the word tone. */
  .fill.changed {
    fill: var(--diff-changed-line);
  }

  .edge.changed {
    stroke: var(--diff-changed-word);
  }

  /* A move goes somewhere else in the file: it keeps the violet of its lines. */
  .fill.moved {
    fill: var(--diff-move-line);
  }

  .edge.moved {
    stroke: var(--diff-move-word);
  }

  .band-ui {
    position: absolute;
    inset: 0;
    z-index: 3;
    pointer-events: none;
  }

  /* » in the left half of the gutter, × in the right (a changed block: one » in the middle): each centred on its x and on the part of
     its block's connector that is on screen there (blockConnectors, R-628). */
  .bandact {
    position: absolute;
    transform: translate(-50%, -50%);
    width: 14px;
    height: 18px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--diff-center-gutter-action);
    font-size: 13px;
    font-weight: 700;
    line-height: 18px;
    text-align: center;
    pointer-events: auto;
    cursor: pointer;
  }

  .bandact:hover {
    color: var(--diff-center-gutter-action-hover);
  }

  /* The marked word is plain primary text on its own background: the syntax colour (.tok-*)
     is off inside a highlighted fragment, so the word reads at 4.5:1 in every theme. */
  .word,
  .cm-host :global(.word) {
    border-radius: 2px;
    font-weight: 600;
    color: var(--fg-primary);
  }

  .code.del .word,
  .cm-host :global(.del .word) {
    background: var(--diff-del-word);
  }

  .code.add .word,
  .cm-host :global(.add .word) {
    background: var(--diff-add-word);
  }

  .code.changed .word,
  .cm-host :global(.changed .word) {
    background: var(--diff-changed-word);
  }

  .code.move .word,
  .cm-host :global(.move .word) {
    background: var(--diff-move-word);
  }

  /* Every match is marked; the one the counter points at is the bright one. */
  .hit,
  .cm-host :global(.hit) {
    border-radius: 2px;
    background: var(--search-hit);
  }

  .hit.current,
  .cm-host :global(.hit.current) {
    background: var(--search-current);
    color: var(--search-ink);
  }

  /* The working file (F-722): CodeMirror draws the rows above on the same grid, with the
     same classes, so only what is its own is set here. */
  .cm-host :global(.cm-editor) {
    background: transparent;
    color: var(--fg-primary);
    font-size: var(--fs-code);
  }

  .cm-host :global(.cm-scroller) {
    font-family: var(--font-mono);
    scrollbar-width: none;
  }

  .cm-host :global(.cm-scroller::-webkit-scrollbar) {
    display: none;
  }

  /* The page is `user-select: none`; WebKitGTK carries that into the editable text. As wide
     as the other column moves sideways: shorter lines than the old side's would stop the
     editor early and part the two columns (the editor sets `flex-basis`, not `min-width`). */
  .cm-host :global(.cm-content) {
    min-width: calc(var(--fold-width) + var(--room));
    caret-color: var(--fg-primary);
    user-select: text;
    -webkit-user-select: text;
  }

  .cm-host :global(.cm-gutters) {
    background: var(--bg-editor);
    border: none;
  }

  .cm-host :global(.dv-cells) {
    font-size: var(--fs-code);
  }

  .cm-host :global(.flash) {
    position: relative;
  }

  /* Text not in the file, never typed into: copied with the mouse like any line. */
  .cm-host :global(.dv-del-line) {
    user-select: text;
  }

  /* A token inside a marked word or the current hit takes the mark's colour. */
  .cm-host :global(.word *),
  .cm-host :global(.hit.current *) {
    color: inherit;
  }

  .cm-host :global(.hit .word) {
    background: transparent;
  }

  /* A fold stays across the code column as the text scrolls sideways under it: its buttons
     are at the column's right edge, not at the end of the longest line. */
  .cm-host :global(.dv-fold-row) {
    position: sticky;
    left: var(--fold-left);
    width: var(--fold-width);
  }

  .cm-host :global(.dv-gutter-fold) {
    height: 100%;
    background: var(--diff-hunk-header-bg);
    box-shadow:
      inset 0 1px 0 var(--border),
      inset 0 -1px 0 var(--border);
  }

  .cm-host :global(.dv-gutter-filler) {
    height: 100%;
  }
</style>
