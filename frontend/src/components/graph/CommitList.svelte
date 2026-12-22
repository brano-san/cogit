<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { scaled } from "$lib/ui-metrics";
  import { uiMetricsStore } from "$stores/ui-metrics.svelte";
  import { untrack } from "svelte";
  import EmptyState from "$components/common/EmptyState.svelte";
  import SkeletonRows from "$components/common/SkeletonRows.svelte";
  import CommitRow from "$components/graph/CommitRow.svelte";
  import GraphCanvas from "$components/graph/GraphCanvas.svelte";
  import { refLabels, shortOid, type RefLabel } from "$lib/format";
  import { graphDropTarget, serialiseDrag } from "$lib/drop-target";
  import { NO_ITEMS, clickItem, rightClickItem, selectEvery, single, type ItemSelection } from "$lib/item-selection";
  import { firstOids, oidsBetween } from "$lib/graph-selection";
  import { registerSelectAll } from "$lib/select-all";
  import { pointerDrag, refAt, refElement } from "$lib/pointer-drag";
  import { dragOver } from "$stores/drag-over.svelte";
  import { ON_MAC, primary } from "$lib/platform";
  import { overlap } from "$stores/overlap.svelte";
  import { signatures } from "$stores/signatures.svelte";
  import {
    GRAPH,
    HEADER_ROWS,
    LONG_LINK_ROWS,
    centreRow,
    MAX_SCROLL_PX,
    scrollScale,
    rescaledScrollTop,
    wheelStep,
    toVirtual,
    fromVirtual,
    clickedCommit,
    listRowAt,
    headNode,
    hitTest,
    keyTarget,
    nextRow,
    scrollRowIntoView,
    setGraphRowHeight,
    striped,
    textX,
    toCommitRow,
    toListRow,
    visibleRange,
    workingTreeLane,
  } from "$lib/graph-geometry";
  import {
    COLUMN_WIDTH,
    DENSITY_ROW_HEIGHT,
    GRAPH_COLUMNS,
    GRAPH_DENSITY,
    GRAPH_STRIPES,
    GRAPH_TIME_FORMAT,
    rightCells,
    rowTextX,
    type GraphColumn,
    type GraphDensity,
    type GraphTimeFormat,
    authorShown,
    avatarShown,
  } from "$lib/graph-row";
  import { measurer } from "$lib/timing";
  import { anchoredScrollTop } from "$lib/graph-anchor";
  import { emptyHistory, showsWorkingTree } from "$lib/graph-panel";
  import { workingTreeChanged, workingTreeLabel } from "$lib/repo-state";
  import { bisectOf } from "$lib/bisect";
  import { bisectLooks, dotToken, rowToken } from "$lib/bisect-looks";
  import { reportTiming, type CommitDetails, type RebaseProgress, type RepoId } from "$lib/ipc";
  import { avatars } from "$stores/avatars.svelte";
  import { otherCommit } from "$lib/user-commands";
  import { commit as selection } from "$stores/commit.svelte";
  import { compareView } from "$stores/compare-view.svelte";
  import { graph } from "$stores/graph.svelte";
  import { unpushed } from "$stores/unpushed.svelte";
  import { ciStatus } from "$stores/ci-status.svelte";
  import { graphTargets } from "$lib/ci-status";
  import { network } from "$stores/network.svelte";
  import {
    GRAPH_MODE_DEFAULTS,
    branchTips,
    checkedTips,
    effectiveModes,
    focusLane,
    graphView,
    paintRequest,
    type LanePick,
  } from "$lib/graph-modes";
  import type { GraphColoring } from "$lib/graph-coloring";
  import { graphFolds } from "$stores/graph-folds.svelte";
  import { notedCommitsStore } from "$stores/noted-commits.svelte";
  import { settings } from "$stores/settings.svelte";
  import { graphNav } from "$stores/graph-nav.svelte";
  import { laneAt, rowFaded } from "$lib/graph-style";
  import { selectedLabels, withTracked } from "$lib/selected-refs";
  import { isEmptyQuery } from "$lib/query";
  import { graphOverlays } from "$stores/graph-overlay.svelte";
  import { refs as refTicks } from "$stores/refs.svelte";
  import { repository } from "$stores/repository.svelte";
  import { stashes } from "$stores/stashes.svelte";
  import { stashView } from "$stores/stash-view.svelte";
  import { worktrees } from "$stores/worktrees.svelte";

  interface Props {
    /** Rows of this list, not a block above it: a rebase in flight is part of the history
        the user is reading, and the graph has to draw lines into it. */
    rebase?: RebaseProgress | null;
    ondrop?: (source: string, target: string, x: number, y: number) => void;
    oncontext?: (oid: string, x: number, y: number) => void;
    /** Right-click on one of several selected commits: the menu of the group. */
    ongroupcontext?: (oids: string[], x: number, y: number) => void;
    /** With the repository the row was read from: never a commit of the last one (R-300). */
    onhover?: (repo: RepoId, oid: string, ondetails: (details: CommitDetails) => void) => void;
    onworktreecontext?: (x: number, y: number) => void;
    /** A step a running rebase has left, by its place in `rebase.todo`. */
    ontodocontext?: (step: number, x: number, y: number) => void;
    onrefcontext?: (label: RefLabel, oid: string, x: number, y: number) => void;
    /** Double click on a commit and on a label of it: their Check Out (item 40). */
    onactivate?: (oid: string) => void;
    onrefactivate?: (label: RefLabel, oid: string) => void;
    /** A filter left the list empty; its button clears the filter. */
    onclearfilter?: () => void;
    /** Branches ticked in Branches in their own colours (setting `graphHighlightChecked`). */
    highlightChecked?: boolean;
    /** First parents only (`graphFirstParent`). */
    firstParent?: boolean;
    /** The graph colorings (`graphColoring`): `branch` brings the clicked commit's branch
        forward, `mergeable` dims all a merge of the selected commit would not bring. */
    coloring?: GraphColoring;
    /** The chosen commit's ancestors and descendants stand out (`graphAncestry`). */
    ancestry?: boolean;
    /** A merged branch folds into its merge row (`graphCollapseMerged`). */
    collapseMerged?: boolean;
    /** A filtered list keeps lines between its matches (`graphWhileFiltering`). */
    filteredGraph?: boolean;
    /** Commit order chosen in Graph & History (`graphSort`). */
    sort?: import("$lib/settings").GraphSort;
    /** Labels only for refs ticked in Branches (`graphSelectedRefsOnly`). */
    selectedRefsOnly?: boolean;
    /** A ticked branch brings its upstream along (`graphIncludeTracked`). */
    includeTracked?: boolean;
    /** Off: no Working Tree row while it has nothing in it (`graphWorkingTreeAlways`). */
    workingTreeAlways?: boolean;
    /** The right columns shown, in order (#12). The defaults are the list as it always was. */
    columns?: readonly GraphColumn[];
    timeFormat?: GraphTimeFormat;
    density?: GraphDensity;
    stripes?: boolean;
    avatarsChangedOnly?: boolean;
    /** Author and avatar only on the newest row of a run by one author (`graphAuthorLastOnly`). */
    authorLastOnly?: boolean;
    /** Links longer than this many rows are two stubs (R-330); 0 draws every link whole. */
    longLinkRows?: number;
  }

  let {
    rebase = null,
    ondrop,
    oncontext,
    ongroupcontext,
    onhover,
    onworktreecontext,
    ontodocontext,
    onrefcontext,
    onactivate,
    onrefactivate,
    onclearfilter,
    highlightChecked = GRAPH_MODE_DEFAULTS.highlightChecked,
    firstParent = GRAPH_MODE_DEFAULTS.firstParent,
    coloring = GRAPH_MODE_DEFAULTS.coloring,
    ancestry = GRAPH_MODE_DEFAULTS.ancestry,
    collapseMerged = GRAPH_MODE_DEFAULTS.collapseMerged,
    filteredGraph = GRAPH_MODE_DEFAULTS.filteredGraph,
    sort = "smart",
    selectedRefsOnly = false,
    includeTracked = false,
    workingTreeAlways = true,
    columns = GRAPH_COLUMNS,
    timeFormat = GRAPH_TIME_FORMAT,
    density = GRAPH_DENSITY,
    stripes = GRAPH_STRIPES,
    avatarsChangedOnly = false,
    authorLastOnly = false,
    longLinkRows = LONG_LINK_ROWS,
  }: Props = $props();

  const rowHeight = $derived(scaled(DENSITY_ROW_HEIGHT[density], uiMetricsStore.fontPx));
  const cells = $derived(rightCells(columns, overlap.enabled));

  $effect(() => {
    const rows = longLinkRows;
    untrack(() => graph.setLongLinkRows(rows));
  });

  const modes = $derived(
    effectiveModes({ highlightChecked, firstParent, coloring, ancestry, collapseMerged, filteredGraph }),
  );
  $effect(() => graphFolds.forRepo(repository.current?.repo ?? null));

  /** One call per graph load (also after a note is saved: the graph reloads), none while off. */
  $effect(() => {
    const repo = graph.walk?.generation == null ? undefined : graph.walk.repo;
    if (repo === undefined || !settings.current.graphShowNotes) return notedCommitsStore.clear();
    untrack(() => void notedCommitsStore.refresh(repo));
  });
  $effect(() => {
    const view = graphView(modes, graphFolds.expanded, sort);
    untrack(() => graph.setView(view));
  });

  /** The other end of a comparison stays marked while the graph shows it (#33). */
  const comparedFrom = $derived(compareView.showing(selection.oid) ? compareView.from : null);

  /** The commits picked with Ctrl and Shift. `selection.oid` is the one Files and Diff
      show: the one clicked last, or the one an arrow key reached. */
  let picks = $state.raw<ItemSelection>(NO_ITEMS);

  $effect(() => {
    selection.otherOid = otherCommit(selection.oid, picks.ids);
    return () => { selection.otherOid = null; };
  });

  // Anything that moves the shown commit by other means (a jump, a search, Reveal in Graph)
  // starts a selection of its own.
  $effect(() => {
    const oid = selection.oid;
    untrack(() => {
      if (oid !== picks.cursor) {
        graph.beginSelection();
        picks = oid === null ? NO_ITEMS : single(oid);
      }
    });
  });

  $effect(() => registerSelectAll("graph", () => void selectEveryCommit()));

  async function selectEveryCommit() {
    const walk = graph.walk;
    const version = graph.beginSelection();
    const all = await firstOids(graph, graph.total);
    if (walk !== graph.walk || version !== graph.selectionVersion || walk?.repo !== repository.current?.repo) return;
    if (all.length > 0) picks = selectEvery(picks, all);
  }

  /** Ctrl-click, Shift-click and Shift+arrow: the range is read off the rows between. */
  async function pickWith(repo: RepoId, oid: string, modifiers: { ctrl: boolean; shift: boolean }) {
    const walk = graph.walk;
    const version = graph.beginSelection();
    const from = picks.anchor ?? selection.oid;
    const span = modifiers.shift && !modifiers.ctrl && from !== null ? await oidsBetween(graph, from, oid) : null;
    if (walk !== graph.walk || version !== graph.selectionVersion || repo !== repository.current?.repo || span?.length === 0) return;
    picks = clickItem(
      picks.ids.size === 0 && from !== null ? single(from) : picks,
      oid,
      span ?? [oid],
      modifiers,
    );
    if (picks.ids.has(oid)) void pick(repo, oid);
  }

  /** Answers "why did the panel below take so long?" in the log the user sends back. */
  const measure = measurer((label, ms, detail) => void reportTiming(label, ms, detail));

  let hoverDetails = $state.raw<{ repo: RepoId; oid: string; trailers: CommitDetails["trailers"] } | null>(null);
  let hoverRequest = 0;

  function hover(oid: string) {
    const repo = graph.rowsRepo;
    const request = ++hoverRequest;
    if (repo) onhover?.(repo, oid, (details) => {
      if (request === hoverRequest && graph.rowsRepo === repo) {
        hoverDetails = { repo, oid: details.oid, trailers: details.trailers };
      }
    });
  }

  async function pick(repo: RepoId, oid: string | null) {
    // The last repository's rows stay on screen until the new ones arrive (R-300).
    if (graph.stale) return;
    const watch = measure("select-commit");
    await selection.select(repo, oid);
    watch.stop(`${selection.files.length} files`);
  }


  /** Rows rendered beyond the viewport so a fast scroll does not show blanks. */
  const BUFFER_ROWS = 10;

  let scroller: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let viewportHeight = $state(0);

  /** Geometry reads the row height outside Svelte; a new density keeps the top row (#13). */
  let drawnRowHeight = GRAPH.rowHeight;
  $effect.pre(() => setGraphRowHeight(rowHeight));
  $effect(() => {
    const next = rowHeight;
    if (next === drawnRowHeight) return;
    const before = { scrollTop: untrack(() => scrollTop), rowHeight: drawnRowHeight };
    drawnRowHeight = next;
    if (!scroller) return;
    const after = { rowHeight: next, viewportHeight: untrack(() => viewportHeight), totalRows: untrack(() => listRows) };
    writeScroll(anchoredScrollTop(before, after));
  });

  /** The step being applied and every pending one, between Working Tree and the first
      commit. What is staged is the Working Tree row's to say. */
  const virtualRows = $derived.by(() => {
    if (!rebase) return [];
    const rows = [
      ...(rebase.applying ? [{ kind: "applying", label: rebase.applying, detail: "applying", step: -1 }] : []),
      ...rebase.todo.map((step, at) => ({
        kind: "todo",
        label: step.summary || shortOid(step.oid),
        detail: step.action,
        step: at,
      })),
      {
        kind: "onto",
        label: `Replaying onto ${rebase.onto ? shortOid(rebase.onto) : "the new base"}`,
        detail: `${rebase.done} of ${rebase.total} done`,
        step: -1,
      },
    ];
    return rows;
  });

  const workingTreeRow = $derived(
    showsWorkingTree(workingTreeAlways, repository.current?.status, repository.current?.state),
  );
  const headerRows = $derived((workingTreeRow ? HEADER_ROWS : 0) + virtualRows.length);
  /** The Working Tree row coming or going moves every row by one; the one at the top stays. */
  let headerRowsSeen = untrack(() => headerRows);
  $effect(() => {
    const now = headerRows;
    const moved = now - headerRowsSeen;
    headerRowsSeen = now;
    const above = untrack(() => wtAt * rowHeight < readScroll());
    if (moved !== 0 && scroller && above) writeScroll(readScroll() + moved * rowHeight);
  });
  const commitCount = $derived(graph.total);
  const listRows = $derived(commitCount + headerRows);
  /** `scrollTop` and every offset here are the list's own pixels; the element is capped (R-721). */
  const scale = $derived(scrollScale(listRows * rowHeight, viewportHeight));
  const readScroll = () => (scroller ? toVirtual(scroller.scrollTop, scale) : 0);
  function writeScroll(offset: number) {
    if (scroller) scroller.scrollTop = fromVirtual(offset, scale);
  }
  /** The history grows while it is walked, and so does `scale`: the element keeps its own
      offset, which would now stand for a place further on (GH-09). */
  let drawnScale = 1;
  $effect(() => {
    const next = scale;
    const before = drawnScale;
    drawnScale = next;
    if (next === before || !scroller) return;
    scroller.scrollTop = rescaledScrollTop(scroller.scrollTop, before, next);
  });

  /** Past the cap the element would move `scale` times as far per notch; the wheel is ours. */
  function onwheel(event: WheelEvent) {
    if (!scroller || scale === 1 || event.ctrlKey || event.shiftKey || event.metaKey) return;
    if (Math.abs(event.deltaY) < Math.abs(event.deltaX)) return;
    event.preventDefault();
    writeScroll(readScroll() + wheelStep(event.deltaY, event.deltaMode, rowHeight, viewportHeight));
  }

  /** The same object while the window stays put: a scroll inside one row moves only the
      transform, and nothing that reads the range runs again. */
  let lastRange = { start: 0, end: 0 };
  const range = $derived.by(() => {
    const next = visibleRange(scrollTop, viewportHeight, rowHeight, listRows, BUFFER_ROWS);
    if (next.start === lastRange.start && next.end === lastRange.end) return lastRange;
    return (lastRange = next);
  });

  const clipX = Number.POSITIVE_INFINITY;

  const headOid = $derived.by(() => {
    const head = repository.current?.head;
    return head && head.kind !== "unborn" ? head.oid : null;
  });
  const headKey = $derived(`${graph.walk?.generation ?? ""}:${graph.complete}:${headOid ?? ""}`);
  const headNear = $derived(graph.loadedIndexOf(headOid));
  /** HEAD far below the loaded rows, asked for once per walk and once more when it ends. */
  let headFar = $state.raw<{ key: string; row: number; lane: number } | null>(null);
  $effect(() => {
    const oid = headOid;
    const key = headKey;
    if (oid === null || headNear !== null) return;
    void graph.locate(oid).then((place) => {
      headFar = place && { key, ...place };
    });
  });
  const far = $derived(headFar?.key === headKey ? headFar : null);
  const headIndex = $derived(headNear ?? far?.row ?? null);
  /** A merge in progress: the layout placed the Working Tree row itself (07 §4). */
  const treeLayout = $derived(workingTreeRow && virtualRows.length === 0 ? graph.workingTreeRow : null);
  /** The Working Tree goes above HEAD, or above both parents while a merge is in progress. */
  const wtAt = $derived(workingTreeRow ? (treeLayout?.row ?? headIndex ?? 0) : 0);
  const head = $derived(
    headNode(
      headIndex,
      (row) => graph.rowAt(row)?.layout.lane ?? (row === far?.row ? far.lane : undefined),
      headerRows,
      wtAt,
    ),
  );
  /** The Working Tree row and the rebase rows start where HEAD's line is, or beside the
      lines passing HEAD's row on their way down. */
  const headLane = $derived(head?.lane ?? null);
  const headerLane = $derived(
    treeLayout
      ? treeLayout.lane
      : wtAt > 0 && headLane !== null
        ? workingTreeLane(headLane, graph.rowAt(wtAt)?.layout.segments ?? [])
        : headLane,
  );
  /** Right of every line drawn through the header rows: those of HEAD's row run up to them. */
  const headerX = $derived(
    rowTextX(
      Math.max((headerLane ?? 0) + 1, treeLayout?.width ?? 0, wtAt > 0 ? (graph.rowAt(wtAt)?.layout.width ?? 0) : 0),
      clipX,
    ),
  );
  const commitEdge = (listRow: number) => (listRow <= wtAt ? listRow : Math.max(listRow - headerRows, wtAt));

  $effect(() => () => {
    graphOverlays.clear();
    signatures.clear();
    notedCommitsStore.clear();
    overlap.clear();
    ciStatus.dropWindow("graph");
    void avatars.load([]);
  });

  /** The window drives the queue: rows that scroll away stop being asked for. */
  $effect(() => {
    if (!avatars.enabled) return;
    void avatars.load(visible.map((item) => item.entry.commit));
  });

  $effect(() => {
    const id = repository.current?.repo;
    if (!id) return;
    void signatures.load(id, visibleOids);
  });

  $effect(() => {
    const id = repository.current?.repo;
    if (!id || !settings.current.graphCiStatus) return untrack(() => ciStatus.clear());
    const targets = graphTargets(visibleOids, (oid) => unpushed.has(oid));
    untrack(() => ciStatus.setWindow(id, "graph", targets));
  });

  $effect(() => {
    const id = repository.current?.repo;
    const base = selection.oid;
    if (!id || !base || !overlap.enabled) return untrack(() => overlap.clear());
    const rows = visibleOids;
    untrack(() => void overlap.load(id, base, rows));
  });

  const labels = $derived(
    refLabels(
      repository.current?.branches ?? [],
      repository.current?.tags ?? [],
      repository.current?.head,
      {
        stashes: stashes.entries,
        worktrees: worktrees.entries,
        // Not read yet: the first `/` until they are, rather than `origin/main=main`.
        remotes: network.remotes.length > 0 ? network.remotes : undefined,
      },
    ),
  );
  const stashOids = $derived(new Set(stashes.entries.map((entry) => entry.oid)));
  /** What the graph counts as ticked: the Branches ticks, and their upstreams if asked. */
  const ticks = $derived(
    includeTracked ? withTracked(refTicks.visible, repository.current?.branches ?? []) : refTicks.visible,
  );
  const NO_LABELS: RefLabel[] = [];
  function labelsOf(oid: string): RefLabel[] {
    const all = labels.get(oid) ?? NO_LABELS;
    return selectedRefsOnly ? selectedLabels(all, ticks) : all;
  }

  const headerLabel = $derived(workingTreeLabel(repository.current?.status));
  const workingTreeLook = $derived.by(() => {
    const changed = workingTreeRow ? workingTreeChanged(repository.current?.status) : null;
    return changed === null ? null : changed ? "changed" : "clean";
  });
  /** Good, bad, skipped and the commit under test (F-566): a layer of its own over the rows.
      Two steps, so a status refresh, which keeps the state object, redraws nothing. */
  const bisect = $derived(bisectOf(repository.current?.state));
  const looks = $derived(bisectLooks(bisect));

  /** What relative times and "today" count from; a minute is their finest step. Read in the
      markup, `Date.now()` changed nothing until a row scrolled away and back. */
  let now = $state(Date.now() / 1000);
  $effect(() => {
    const clock = setInterval(() => (now = Date.now() / 1000), 60_000);
    return () => clearInterval(clock);
  });
  const empty = $derived(emptyHistory(!isEmptyQuery(graph.query), graph.visibleRefs));

  type VisibleRow = { listRow: number; entry: NonNullable<ReturnType<typeof graph.rowAt>>; author: boolean; avatar: boolean };
  /** Last window's rows by oid: a row whose fields are unchanged keeps its object, so a
      one-row shift updates only the row that came in, not every row on screen. */
  let lastRows = new Map<string, VisibleRow>();
  const visible = $derived.by(() => {
    const rows: VisibleRow[] = [];
    const kept = new Map<string, VisibleRow>();
    for (let listRow = range.start; listRow < range.end; listRow++) {
      const commitRow = toCommitRow(listRow, headerRows, wtAt);
      const entry = commitRow === null ? undefined : graph.rowAt(commitRow);
      if (!entry) continue;
      const aboveRow = toCommitRow(listRow - 1, headerRows, wtAt);
      const above = aboveRow === null ? undefined : graph.rowAt(aboveRow)?.commit;
      // The row above may sit in a block not loaded yet: the author stays until it arrives.
      const author = authorShown(authorLastOnly, entry.commit, above);
      const avatar = authorLastOnly ? author : avatarShown(avatarsChangedOnly, entry.commit.authorEmail, above?.authorEmail);
      const before = lastRows.get(entry.commit.oid);
      const row =
        before && before.listRow === listRow && before.entry === entry && before.author === author && before.avatar === avatar
          ? before
          : { listRow, entry, author, avatar };
      kept.set(entry.commit.oid, row);
      rows.push(row);
    }
    lastRows = kept;
    return rows;
  });

  const visibleOids = $derived(visible.map(item => item.entry.commit.oid));

  /** The Working Tree row sits at the top, or right above HEAD when HEAD is further down. */
  function showWorkingTreeRow() {
    if (!scroller) return;
    writeScroll(workingTreeRow ? centreRow(wtAt, viewportHeight, rowHeight, listRows) : 0);
  }

  /** Another repository's history opens on its Working Tree row, else at its top (R-300). The
      row waits for HEAD to be located: until then it is taken to be at the top. */
  let homing = $state(true);
  let homeSeen = untrack(() => graph.home);
  $effect(() => {
    if (graph.home !== homeSeen) {
      homeSeen = graph.home;
      homing = true;
    }
    if (!homing || !scroller || viewportHeight <= 0) return;
    if (graph.reveal) {
      homing = false;
      return;
    }
    if (workingTreeRow && headOid !== null && headIndex === null && !graph.complete) return;
    showWorkingTreeRow();
    homing = false;
  });

  /** Home and Back to the Working Tree bring its row on screen (F-562). */
  let topSeen = untrack(() => graphNav.top);
  $effect(() => {
    const asked = graphNav.top;
    if (asked === topSeen || !scroller) return;
    topSeen = asked;
    showWorkingTreeRow();
  });

  /** Only the rows on screen come over from Rust (R-193). */
  $effect(() => {
    graph.show(commitEdge(range.start), commitEdge(range.end));
  });

  /** A filtered list is flat, not a graph (R-51): nothing to colour or fold along it. */
  const filterless = $derived(isEmptyQuery(graph.query));
  const paintTips = $derived(
    modes.coloring === "branch"
      ? branchTips(repository.current?.branches ?? [], network.remotes)
      : modes.highlightChecked ? checkedTips(repository.current?.branches ?? [], ticks, network.remotes) : [],
  );
  const paint = $derived(filterless ? paintRequest(modes, paintTips, selection) : null);
  $effect(() => {
    const walk = graph.walk;
    graphOverlays.show({
      repo: walk?.repo ?? null,
      generation: walk?.generation ?? null,
      start: commitEdge(range.start),
      end: commitEdge(range.end),
      total: graph.total,
      complete: graph.complete,
      request: paint,
      base: walk?.base ?? null,
      kept: walk?.kept ?? 0,
    });
  });

  let lanePick = $state<LanePick | null>(null);
  const walkKey = $derived(`${graph.walk?.repo ?? ""}:${graph.walk?.generation ?? ""}`);
  const selectedLane = $derived.by(() => {
    void graph.walk;
    const at = graph.loadedIndexOf(selection.oid);
    return at === null ? null : (graphOverlays.paintAt(at)?.nodeLane ?? null);
  });
  const focus = $derived(focusLane(modes, selection.oid, selectedLane, lanePick, walkKey));

  const strokeOptions = $derived({
    branchOnly: modes.coloring === "branch",
    focusLane: focus,
  });
  const faded = $derived(
    new Set(
      visible
        .filter(({ entry }) => rowFaded(entry.layout, graphOverlays.paintAt(entry.layout.row), strokeOptions))
        .map(({ entry }) => entry.commit.oid),
    ),
  );

  const drawn = $derived(
    visible.map(({ listRow, entry }) => ({
      listRow,
      layout: entry.layout,
      stash: stashOids.has(entry.commit.oid),
      unpushed: unpushed.has(entry.commit.oid),
      paint: graphOverlays.paintAt(entry.layout.row),
      bisect: bisectPaint(entry.commit.oid),
    })),
  );
  /** The canvas only has to reach the widest row on screen. */
  const canvasWidth = $derived(
    Math.min(Math.max(headerX, ...drawn.map(({ layout }) => textX(layout.width))), clipX),
  );
  function bisectPaint(oid: string) {
    const look = looks.get(oid);
    return look && { dot: dotToken(look), tint: rowToken(look) };
  }
  /** Rows drawn selected: the selection and the other end of a comparison (#33). */
  const selectedRows = $derived(
    visible
      .filter(({ entry }) => picks.ids.has(entry.commit.oid) || entry.commit.oid === comparedFrom)
      .map(({ listRow }) => listRow),
  );

  const uid = $props.id();
  /** The row the arrows move from: the list keeps the focus and names it. */
  const cursorOid = $derived(picks.cursor ?? selection.oid);
  const onWorkingTree = $derived(workingTreeRow && selection.oid === null && stashView.contents === null);
  const treeDrawn = $derived(workingTreeRow && range.start <= wtAt && wtAt < range.end);
  const activeRow = $derived(
    cursorOid === null
      ? onWorkingTree && treeDrawn ? `${uid}-tree` : undefined
      : visibleOids.includes(cursorOid) ? `${uid}-${cursorOid}` : undefined,
  );

  /** Selection and scroll move together: an arrow key that selects off-screen is useless. */
  function onkeydown(event: KeyboardEvent) {
    menuKey = event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey);
    const id = repository.current?.repo;
    if (!id) return;

    const page = Math.max(Math.floor(viewportHeight / rowHeight) - 1, 1);
    if (nextRow(0, event.key, graph.total, page) === null) return;

    event.preventDefault();
    const version = graph.beginSelection();
    const walk = graph.walk;
    const stale = () => version !== graph.selectionVersion || walk !== graph.walk || id !== repository.current?.repo;
    void keyTarget(graph, cursorOid, event.key, graph.total, page).then((target) => {
      if (target === null || stale()) return;
      void graph.entry(target).then((row) => {
        if (!row || stale()) return;
        if (event.shiftKey) return pickWith(id, row.commit.oid, { ctrl: false, shift: true });
        picks = single(row.commit.oid);
        return pick(id, row.commit.oid);
      });
      const offset = scrollRowIntoView(toListRow(target, headerRows, wtAt), scrollTop, viewportHeight, rowHeight);
      if (offset !== null) writeScroll(offset);
    });
  }

  function onscroll() {
    // Whole pixels: a fractional translateY blurs the rows' text; the canvas reads the same value.
    if (scroller?.clientHeight) scrollTop = Math.round(readScroll());
  }

  /** The request already acted on. Without it every arriving chunk would re-centre and
      fight the user's own scrolling; a commit not on screen yet keeps the request open. */
  let revealed = $state(-1);

  /** A commit reached from the References panel is centred, not merely brought on screen:
      arriving from elsewhere, the user needs the rows around it to know where they are. */
  $effect(() => {
    const wanted = graph.reveal;
    if (!wanted) {
      revealed = -1;
      return;
    }
    if (!scroller || wanted.request === revealed) return;

    // Read so that a commit the walk has not reached yet is looked for again.
    void graph.total;
    void graph.indexOf(wanted.oid).then((at) => {
      if (at === null || !scroller || graph.reveal !== wanted || revealed === wanted.request) return;
      writeScroll(centreRow(toListRow(at, headerRows, wtAt), viewportHeight, rowHeight, listRows));
      revealed = wanted.request;
    });
  });

  function commitAt(clientY: number): string | null {
    if (!scroller || graph.stale) return null;
    const y = clientY - scroller.getBoundingClientRect().top;
    return graphDropTarget(y, readScroll(), rowHeight, listRows, headerRows, (row) => graph.rowAt(row)?.commit.oid, wtAt);
  }

  function inside(x: number, y: number): boolean {
    const box = scroller?.getBoundingClientRect();
    return !!box && x >= box.left && x < box.right && y >= box.top && y < box.bottom;
  }

  const commitDrag = $derived(
    ondrop
      ? {
          sourceAt: (event: PointerEvent) =>
            graph.stale || !refElement(event)?.closest(".row:not(.header)") ? null : (refElement(event)?.getAttribute("data-ref") ?? null),
          rowAt: refElement,
          targetAt: (x: number, y: number) => {
            const ref = refAt(x, y);
            if (ref !== null) return ref;
            const oid = inside(x, y) ? commitAt(y) : null;
            return oid === null ? null : serialiseDrag({ kind: "commit", id: oid });
          },
          anywhere: true,
          onover: (target: string | null) => (dragOver.target = target),
          ondrop,
        }
      : null,
  );

  /** The canvas fills a node with what is behind it, and hover is behind it too. */
  let hoverRow = $state<number | null>(null);
  function onpointermove(event: PointerEvent) {
    if (!scroller) return;
    const box = scroller.getBoundingClientRect();
    hoverRow = hitTest(event.clientX - box.left, event.clientY - box.top, scrollTop, listRows)?.row ?? null;
  }

  function onclick(event: MouseEvent) {
    if (!scroller) return;
    const box = scroller.getBoundingClientRect();
    const hit = hitTest(event.clientX - box.left, event.clientY - box.top, scrollTop, listRows);
    if (!hit) return;
    const repo = repository.current?.repo;
    if (!repo) return;
    const commitRow = toCommitRow(hit.row, headerRows, wtAt);
    const oid = clickedCommit(hit.row, headerRows, (row) => graph.rowAt(row)?.commit.oid, wtAt);
    if (oid === undefined) return;
    const layout = commitRow === null ? undefined : graph.rowAt(commitRow)?.layout;
    if (modes.coloring === "branch" && oid !== null && layout && commitRow !== null) {
      const upper = (event.clientY - box.top + scrollTop) % rowHeight < rowHeight / 2;
      const lane = laneAt(layout, graphOverlays.paintAt(commitRow), hit.lane, upper);
      lanePick = lane === null ? null : { oid, lane, walk: walkKey };
    }
    const ctrl = primary(event, ON_MAC);
    if (oid !== null && (ctrl || event.shiftKey)) {
      void pickWith(repo, oid, { ctrl, shift: event.shiftKey });
      return;
    }
    graph.beginSelection();
    if (oid !== null) picks = single(oid);
    // Clicking the selected commit again brings its details back into Diff (#7).
    if (oid !== null && oid === selection.oid) selection.showDetails();
    else void pick(repo, oid);
  }

  /** The menu being asked for comes from the Menu key or Shift+F10. By the key, not by the
      event: WebKit gives a keyboard's `contextmenu` the right button too. */
  let menuKey = false;

  /** The row under the pointer by geometry, like click: the rows trail a fast scroll, so the
      element under the pointer can be a few rows off the one the scroll offset points at. */
  function oncontextmenu(event: MouseEvent) {
    if (!scroller) return;
    event.preventDefault();
    if (graph.stale) return;
    // The list has the focus, not a row, so a keyboard's coordinates name no row.
    if (menuKey && document.activeElement === scroller) return void openCursorMenu();
    const y = event.clientY - scroller.getBoundingClientRect().top;
    const row = listRowAt(y, readScroll(), rowHeight, listRows);
    if (row !== null) openRowMenu(row, event.clientX, event.clientY);
  }

  async function openCursorMenu() {
    const walk = graph.walk;
    const oid = cursorOid;
    if (oid === null && !onWorkingTree) return;
    const at = oid === null ? null : await graph.indexOf(oid);
    if (oid !== null && (at === null || !(await graph.entry(at)))) return;
    if (!scroller || walk !== graph.walk || graph.stale || oid !== cursorOid) return;
    const row = at === null ? wtAt : toListRow(at, headerRows, wtAt);
    const offset = scrollRowIntoView(row, scrollTop, viewportHeight, rowHeight);
    if (offset !== null) writeScroll(offset);
    const box = scroller.getBoundingClientRect();
    openRowMenu(row, box.left + Math.min(canvasWidth, box.width / 2), box.top + (row + 1) * rowHeight - (offset ?? scrollTop));
  }

  function openRowMenu(row: number, x: number, y: number) {
    // The rebase rows sit under the Working Tree row: the step applied, the steps left, Onto.
    const virtual = virtualRows[row - wtAt - HEADER_ROWS];
    if (virtual?.kind === "todo") {
      ontodocontext?.(virtual.step, x, y);
      return;
    }
    const oid = clickedCommit(row, headerRows, (at) => graph.rowAt(at)?.commit.oid, wtAt);
    if (oid === undefined) return;
    graph.beginSelection();
    if (oid === null) {
      if (!onworktreecontext) return;
      selection.showWorkingTree();
      onworktreecontext(x, y);
      return;
    }
    if (!oncontext) return;
    // On one of several selected commits the menu is the group's; on any other, the
    // selection becomes that commit.
    const next = rightClickItem(picks, oid);
    picks = next;
    if (next.ids.size > 1 && ongroupcontext) {
      ongroupcontext([...next.ids], x, y);
      return;
    }
    const repo = repository.current?.repo;
    if (repo !== undefined) void pick(repo, oid);
    oncontext(oid, x, y);
  }

  /** Anywhere on the commit's row, its lines included; a button in it answers for itself. */
  function ondblclick(event: MouseEvent) {
    if (!onactivate || !scroller || graph.stale) return;
    if (event.target instanceof Element && event.target.closest("button")) return;
    const box = scroller.getBoundingClientRect();
    const hit = hitTest(event.clientX - box.left, event.clientY - box.top, scrollTop, listRows);
    const oid = hit ? clickedCommit(hit.row, headerRows, (row) => graph.rowAt(row)?.commit.oid, wtAt) : undefined;
    if (oid) onactivate(oid);
  }

  $effect(() => {
    if (!scroller) return;
    const observer = new ResizeObserver(([entry]) => {
      if (!entry || !scroller || entry.contentRect.height <= 0) return;
      viewportHeight = entry.contentRect.height;
      // The row at the top stays there when the panel changes height (#13).
      const kept = anchoredScrollTop({ scrollTop, rowHeight }, { rowHeight, viewportHeight, totalRows: listRows });
      if (Math.abs(readScroll() - kept) >= scale) writeScroll(kept);
    });
    observer.observe(scroller);
    return () => observer.disconnect();
  });

  /** A stub of a cut link takes the list to the commit at its other end (R-330). */
  function jump(oid: string | undefined) {
    const repo = repository.current?.repo;
    if (!oid || repo === undefined) return;
    graph.beginSelection();
    graph.requestReveal(oid);
    void pick(repo, oid);
  }

  function describeEnd(oid: string) {
    const at = graph.loadedIndexOf(oid);
    return { short: shortOid(oid), summary: (at === null ? undefined : graph.rowAt(at))?.commit.summary ?? null };
  }

  /** The far ends are rarely on screen; their rows are fetched while the tooltip waits. */
  function prefetch(oids: readonly string[]) {
    for (const oid of oids.slice(0, 6)) {
      if (graph.loadedIndexOf(oid) !== null) continue;
      void graph.indexOf(oid).then((at) => (at === null ? undefined : graph.entry(at)));
    }
  }

  /** A label's own menu, not the row's (#39). */
  function refActivate(label: RefLabel, oid: string) {
    if (!graph.stale) onrefactivate?.(label, oid);
  }

  function refMenu(label: RefLabel, oid: string, event: MouseEvent) {
    if (!onrefcontext) return;
    event.preventDefault();
    event.stopPropagation();
    if (graph.stale) return;
    const repo = repository.current?.repo;
    if (repo !== undefined) void pick(repo, oid);
    graph.beginSelection();
    onrefcontext(label, oid, event.clientX, event.clientY);
  }
</script>

{#if graph.error}
  <EmptyState tone="error" title={graph.error.message} />
{:else if commitCount === 0 && graph.loading}
  <SkeletonRows rows={14} />
{:else}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
  <div
    class="scroll key-list"
    bind:this={scroller}
    {@attach fromAction(pointerDrag, () => commitDrag)}
    {onscroll}
    {onwheel}
    {onclick}
    {ondblclick}
    {oncontextmenu}
    {onpointermove}
    onpointerleave={() => (hoverRow = null)}
    {onkeydown}
    onpointerdown={() => (menuKey = false)}
    role="listbox"
    aria-label="Commits"
    aria-multiselectable="true"
    aria-activedescendant={activeRow}
    tabindex="0"
  >
    <div class="viewport">
      <div class="canvas-layer">
        <GraphCanvas
          rows={drawn}
          {scrollTop}
          width={canvasWidth}
          height={viewportHeight}
          headRow={workingTreeRow ? (head?.listRow ?? null) : null}
          {headLane}
          headerRow={wtAt}
          {headerLane}
          workingTree={workingTreeLook}
          workingTreeLayout={treeLayout}
          {selectedRows}
          {hoverRow}
          focusLane={focus}
          {clipX}
          {stripes}
          {rowHeight}
        />
      </div>

      <div
        class="rows"
        style:transform="translateY({range.start * rowHeight - scrollTop}px)"
        style:--row-h="{rowHeight}px"
        style:--overlap-w="{COLUMN_WIDTH.overlap}px"
      >
        {#if treeDrawn}
          <button
            type="button"
            id="{uid}-tree"
            role="option"
            aria-selected={onWorkingTree}
            class={["row header", { selected: onWorkingTree }]}
            style:top="{(wtAt - range.start) * rowHeight}px"
            style:padding-left="{headerX}px"
            title="Show the working tree in Files and Diff"
            onclick={(event) => {
              event.stopPropagation();
              selection.showWorkingTree();
            }}
          >
            <span class="summary truncate">{headerLabel}</span>
          </button>
        {/if}

        {#each virtualRows as row, index (index)}
          <div
            class={["row virtual", row.kind, {
              over: row.kind === "todo" && dragOver.target === `step:${row.step}`,
              striped: stripes && striped(wtAt + HEADER_ROWS + index),
            }]}
            data-ref={row.kind === "todo" && ondrop ? `step:${row.step}` : undefined}
            style:top="{(wtAt + HEADER_ROWS + index - range.start) * rowHeight}px"
            style:padding-left="{headerX}px"
          >
            <span class="node" aria-hidden="true"><span class="ring"></span></span>
            <span class="summary truncate">{row.label}</span>
            <span class="date">{row.detail}</span>
          </div>
        {/each}

        {#each visible as item (item.entry.commit.oid)}
          {const look = $derived(looks.get(item.entry.commit.oid))}
          {const trailers = $derived(hoverDetails && hoverDetails.repo === graph.rowsRepo && hoverDetails.oid === item.entry.commit.oid
            ? hoverDetails.trailers
            : undefined)}
          <!-- Not focusable on purpose: the list keeps the focus, and with it the arrow keys. -->
          <!-- svelte-ignore a11y_interactive_supports_focus -->
          <div
            id="{uid}-{item.entry.commit.oid}"
            role="option"
            aria-selected={picks.ids.has(item.entry.commit.oid)}
            class={["row", {
              striped: stripes && striped(item.listRow),
              "bisect-current": look?.row === "current",
              "bisect-found": look?.row === "found",
              selected: picks.ids.has(item.entry.commit.oid) || comparedFrom === item.entry.commit.oid,
              over: dragOver.target === `commit:${item.entry.commit.oid}`,
              faded: faded.has(item.entry.commit.oid),
            }]}
            data-ref={ondrop ? `commit:${item.entry.commit.oid}` : undefined}
            style:top="{(item.listRow - range.start) * rowHeight}px"
            style:padding-left="{rowTextX(item.entry.layout.width, clipX)}px"
            onpointerenter={() => hover(item.entry.commit.oid)}
          >
            {#if look?.tag}
              <span class="bisect-tag {look.dot ?? "testing"}">{look.tag}</span>
            {/if}
            <CommitRow
              entry={item.entry}
              labels={labelsOf(item.entry.commit.oid)}
              head={item.entry.commit.oid === headOid}
              folds={modes.collapseMerged && filterless}
              {cells}
              {timeFormat}
              author={item.author}
              avatar={item.avatar}
              {trailers}
              {now}
              {clipX}
              onrefmenu={onrefcontext && ((label, event) => refMenu(label, item.entry.commit.oid, event))}
              onrefactivate={onrefactivate && ((label) => refActivate(label, item.entry.commit.oid))}
              {describeEnd}
              onprefetch={prefetch}
              onjump={jump}
            />
          </div>
        {/each}
      </div>
      <!-- The Working Tree row stays above an empty list: it is always the first (doc/05 §3.4). -->
      {#if commitCount === 0}
        <div class="empty" style:top="{headerRows * rowHeight}px">
          <EmptyState
            title={empty.title}
            hint={empty.hint}
            action={empty.clears ? "Clear Filter" : undefined}
            onaction={onclearfilter}
          />
        </div>
      {/if}
    </div>
    <div
      class="spacer"
      style:height="{Math.max(Math.min(listRows * rowHeight, MAX_SCROLL_PX) - viewportHeight, 0)}px"
    ></div>
  </div>
{/if}

<style>
  .scroll {
    position: relative;
    height: 100%;
    overflow: auto;
    /* The sticky viewport is as tall as the panel, so resizing moved everything after it and
       the browser scrolled to follow; the component keeps the top row itself (#13). */
    overflow-anchor: none;
  }

  /* Text and graph move together, in the frame that draws the graph. Rows scrolled by the
     browser itself ran ahead of the canvas and showed rings with no text beside them. */
  .viewport {
    position: sticky;
    top: 0;
    height: 100%;
    overflow: clip;
  }

  .canvas-layer {
    position: absolute;
    top: 0;
    left: 0;
    z-index: 2;
  }

  .rows {
    position: absolute;
    inset: 0;
    z-index: 1;
    font-size: var(--fs-dense);
    will-change: transform;
  }

  .row {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    height: var(--row-h);
    padding-right: var(--sp-5);
    font-size: var(--fs-dense);
    white-space: nowrap;
  }

  /* Before hover and selection, which cover it. */
  .row.striped {
    background: var(--row-stripe);
  }

  /* A bisect mark tints the row in place of its stripe; hover and selection cover it. */
  .row.bisect-current {
    background: var(--graph-bisect-current);
    box-shadow: inset 2px 0 0 var(--status-modify);
  }

  .row.bisect-found {
    background: var(--graph-bisect-found);
    box-shadow: inset 2px 0 0 var(--graph-bisect-bad);
  }

  .row:hover {
    background: var(--state-hover);
  }

  .row.faded:not(.selected) {
    filter: grayscale(1);
    opacity: 0.45;
  }

  .row.over {
    box-shadow: inset 0 0 0 1px var(--status-ref);
  }

  /* A bar as well as a tint: two greys apart is not something everyone can see. */
  .row.selected {
    background: var(--state-selected);
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  .row.selected.over {
    box-shadow:
      inset 2px 0 0 var(--selected-bar),
      inset 0 0 0 1px var(--status-ref);
  }

  /* A button, so it needs the row geometry rather than the browser default. */
  button.row {
    width: 100%;
    background: none;
    color: inherit;
    border: 0;
    font: inherit;
    text-align: left;
  }

  .bisect-tag {
    flex: 0 0 auto;
    height: 16px;
    padding: 0 var(--sp-3);
    border: 1px solid;
    border-radius: var(--r-md);
    font-family: var(--font-mono);
    font-size: var(--fs-small);
    line-height: 14px;
  }

  .bisect-tag.good {
    color: var(--graph-bisect-good);
  }

  .bisect-tag.bad {
    color: var(--graph-bisect-bad);
  }

  .bisect-tag.skip {
    color: var(--graph-bisect-skip);
  }

  .bisect-tag.testing {
    color: var(--status-modify);
  }

  .row.virtual {
    color: var(--text-secondary);
  }

  .row.virtual .node {
    flex: 0 0 12px;
    color: var(--status-modify);
    font-size: var(--fs-tiny);
    text-align: center;
  }

  /* A ring drawn, not a glyph: a font draws ◌ out of round. Even sizes keep it on the pixel grid. */
  .row.virtual .ring {
    display: block;
    box-sizing: border-box;
    width: 8px;
    height: 8px;
    margin: 0 auto;
    border: 1px solid currentColor;
    border-radius: 50%;
  }

  .row.virtual.onto .node {
    color: var(--status-ref);
  }

  .row.virtual.onto .ring {
    background: currentColor;
  }

  .row.virtual.todo:hover {
    background: var(--state-hover);
  }

  .row.virtual.todo .node {
    color: var(--text-secondary);
  }

  .row.header .summary {
    font-weight: 600;
  }

  /* The Working Tree and rebase rows; a commit's row styles its own (CommitRow). */
  .summary {
    flex: 1 1 auto;
    min-width: 0;
  }

  .date {
    flex: 0 0 var(--overlap-w);
    color: var(--text-secondary);
    font-size: var(--fs-header);
    text-align: right;
  }

  .empty {
    position: absolute;
    left: 0;
    right: 0;
    z-index: 1;
  }

  .message {
    margin: 0;
    padding: var(--sp-5);
    font-size: var(--fs-dense);
    color: var(--text-secondary);
  }

  .error {
    color: var(--status-delete);
    user-select: text;
  }
</style>
