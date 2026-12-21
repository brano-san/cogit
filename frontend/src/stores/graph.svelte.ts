import { shortOid } from "$lib/format";
import { untrack } from "svelte";
import { sameData } from "$lib/same-data";
import {
  type CogitError,
  EMPTY_QUERY,
  graphRowOf,
  graphRows,
  graphWindow,
  graphWorkingTree,
  loadGraph,
  type GraphRow,
  type CommitQuery,
  type GraphView,
  type RepoId,
  toCogitError,
} from "$lib/ipc";
import type { GraphBlock, GraphEntry } from "$lib/graph-wire";
import { repository } from "$stores/repository.svelte";
import { unpushed } from "$stores/unpushed.svelte";
import { GRAPH_MODE_DEFAULTS, graphView, viewReloads, walkedView } from "$lib/graph-modes";
import { LONG_LINK_ROWS } from "$lib/graph-geometry";
import { isEmptyQuery, sameQuery } from "$lib/query";
import { DEFAULT_SETTINGS } from "$lib/settings";

export type { GraphEntry };

/** Rows per request. A screen is about forty; the next blocks are asked for early, two ahead of a fast scroll. */
const BLOCK = 128;
const AHEAD = 256;
/** Blocks kept per graph; the ones farthest from the screen go first. */
const KEEP = 48;

/** One walk of the history. Its rows stay in Rust and come over by block (R-193). */
interface Walk {
  repo: RepoId;
  query: CommitQuery;
  /** Rust's number for this walk, known from its first progress message. */
  generation: number | null;
  /** The walk this one replaces in Rust, and how many of its first rows it repeats (R-301). */
  base: number | null;
  kept: number;
  total: number;
  complete: boolean;
  blocks: Map<number, GraphBlock>;
  selected?: Map<string, number>;
  /** Blocks on their way, so a second caller waits for the same answer. */
  asking: Map<number, Promise<GraphBlock | undefined>>;
  /** The commit the list opens at instead of its top; `row` once the walk has reached it. */
  reveal: { oid: string; row: number | null; looking: boolean } | null;
  /** A merge in progress: the Working Tree row the walk laid out; asked for until found. */
  tree: GraphRow | null;
  treeDone: boolean;
  treePending: Promise<GraphRow | null> | null;
  locating?: Map<string, { total: number; request: Promise<number | null> }>;
}

const walk = (repo: RepoId, query: CommitQuery = EMPTY_QUERY, reveal?: string): Walk => ({
  repo,
  query,
  reveal: reveal ? { oid: reveal, row: null, looking: false } : null,
  generation: null,
  base: null,
  kept: 0,
  total: 0,
  complete: false,
  blocks: new Map(),
  asking: new Map(),
  tree: null,
  treeDone: false,
  treePending: null,
});

const asError = (err: unknown) =>
  toCogitError(err);

class GraphStore {
  /** Rows laid out so far: the list is this long while the rest is walked. */
  total = $state(0);
  loading = $state(false);
  complete = $state(false);
  error = $state<CogitError | null>(null);
  skipped = $state.raw<import("$lib/ipc").SkippedRef[]>([]);

  query = $state.raw<CommitQuery>(EMPTY_QUERY);

  /** `null` is every ref. Owned by the References panel, folded into every load. */
  visibleRefs = $state.raw<string[] | null>(null);

  /** Graph modes that decide which commits are shown (#26), folded into every load. */
  view = $state.raw<GraphView>(graphView(GRAPH_MODE_DEFAULTS, undefined, DEFAULT_SETTINGS.graphSort));
  /** Links longer than this many rows are drawn as two stubs (R-330); 0 draws them whole.
      Folded into every load, like the refs. */
  longLinkRows = $state(LONG_LINK_ROWS);

  /** Asking twice for the same commit has to scroll twice, hence the counter. */
  reveal = $state.raw<{ oid: string; request: number } | null>(null);

  /** Bumped when rows arrive, so that whatever read `rowAt` reads again. */
  #arrived = $state(0);

  /** Bumped when another repository's history takes the list: it starts at its top. */
  home = $state(0);

  #shown: Walk | null = null;
  /** A reload catching up; the old rows stay on screen until it covers them (R-186). */
  #next: Walk | null = null;
  #range = { start: 0, end: 0 };
  #loads = 0;
  #selections = 0;

  constructor() {
    // No load of the repository being left may take the screen or report after it, its
    // first one included: that one walks as the history on screen (R-300).
    repository.onLeave(() => {
      this.#loads += 1;
      this.#next = null;
      this.loading = false;
    });
  }

  /** The repository whose rows are on screen; it lags the one open while its graph loads. */
  get shownRepo(): RepoId | null {
    return this.#shown?.repo ?? null;
  }

  /** The rows on screen are the last repository's: nothing done to them may reach the one
      open, which does not have their commits (R-300). */
  get stale(): boolean {
    return this.#shown !== null && this.#shown.repo !== repository.current?.repo;
  }

  /** Rows of the newest walk, shown or still waiting behind the last repository's (R-300):
      what a load reports, where `total` is what the screen counts. */
  get walkedTotal(): number {
    return (this.#next ?? this.#shown)?.total ?? 0;
  }

  /** Where a question about a row on screen goes: null while those rows are the last
      repository's, whose commits the one open does not have (R-300). */
  get rowsRepo(): RepoId | null {
    return this.stale ? null : this.shownRepo;
  }

  /** The Working Tree row of a merge in progress, laid out by the walk on screen (07 §4). */
  get workingTreeRow(): GraphRow | null {
    void this.#arrived;
    return this.#shown?.tree ?? null;
  }

  async #askTree(of: Walk): Promise<void> {
    if (of.treeDone || of.treePending || of.generation === null) return;
    const total = of.total;
    const last = of.complete;
    const request = of.treePending = graphWorkingTree(of.repo, of.generation).catch(() => null);
    const row = await request;
    if (of.treePending !== request) return;
    of.treePending = null;
    of.tree = row;
    of.treeDone = row !== null || last;
    if (row !== null && of === this.#shown) this.#publish();
    if (!of.treeDone && (of.complete || total !== of.total) && (of === this.#shown || of === this.#next)) {
      void this.#askTree(of);
    }
  }

  /** The walk on screen, for what is fetched beside its rows (paint, #11). */
  #published = $state.raw<Pick<Walk, "repo" | "generation" | "base" | "kept"> | null>(null);

  get walk() {
    return this.#published;
  }

  /** The repository whose graph is loading, else the one on screen: while another
      repository's graph catches up, the rows on screen are still the last one's (R-300). */
  get #loadingRepo(): RepoId | undefined {
    return this.#next?.repo ?? this.#shown?.repo;
  }

  /** Another view walks the graph again. A filtered list is flat (R-51) and the view
      changes nothing in it: the load that clears the filter takes the view. */
  setView(next: GraphView): void {
    if (sameData(next, this.view)) return;
    const reloads = viewReloads(this.view, next, !isEmptyQuery(this.query));
    this.view = next;
    if (!reloads) return;
    const repo = this.#loadingRepo;
    if (repo !== undefined) void this.load(repo, this.query);
  }

  requestReveal(oid: string): void {
    this.reveal = { oid, request: (this.reveal?.request ?? 0) + 1 };
  }

  rowAt(index: number): GraphEntry | undefined {
    void this.#arrived;
    const block = this.#shown?.blocks.get(Math.floor(index / BLOCK));
    const at = index % BLOCK;
    return block && at < block.length ? block.entry(at) : undefined;
  }

  /** How many rows are held here rather than in Rust. */
  loadedRows(): number {
    let rows = 0;
    for (const block of this.#shown?.blocks.values() ?? []) rows += block.length;
    return rows;
  }

  /** The list says which rows are on screen; the missing ones are asked for. */
  show(start: number, end: number): void {
    this.#range = { start, end };
    this.#ask(this.#shown);
    this.#ask(this.#next);
  }

  /** The row of `oid`, when it is among the rows at hand. */
  loadedIndexOf(oid: string | null): number | null {
    void this.#arrived;
    if (!oid || !this.#shown) return null;
    for (const [index, block] of this.#shown.blocks) {
      const at = block.find(oid);
      if (at >= 0) return index * BLOCK + at;
    }
    return null;
  }

  replayItems(ordered: readonly string[], rows: ReadonlyMap<string, number>): string[] {
    return ordered.map((oid) => {
      const at = rows.get(oid);
      const summary = at === undefined ? undefined : this.rowAt(at)?.commit.summary;
      return summary ? `${shortOid(oid)} ${summary}` : shortOid(oid);
    });
  }

  async indexOf(oid: string): Promise<number | null> {
    const near = this.loadedIndexOf(oid);
    if (near !== null) return near;
    const shown = this.#shown;
    if (shown?.generation == null) return null;
    const locating = shown.locating ??= new Map();
    const pending = locating.get(oid);
    if (pending?.total === shown.total) return pending.request;
    const request = graphRowOf(shown.repo, shown.generation, oid);
    locating.set(oid, { total: shown.total, request });
    try {
      return await request;
    } finally {
      if (locating.get(oid)?.request === request) locating.delete(oid);
    }
  }

  /** Row and column of `oid` without keeping its block: the dashed line to HEAD reaches
      rows far below the screen, and a block kept for it would be the first evicted. */
  async locate(oid: string): Promise<{ row: number; lane: number } | null> {
    const shown = this.#shown;
    const row = await this.indexOf(oid);
    if (row === null || !shown || shown !== this.#shown) return null;
    const near = this.rowAt(row);
    if (near) return { row, lane: near.layout.lane };
    if (shown.generation === null) return null;
    const block = await graphWindow(shown.repo, shown.generation, row, 1).catch(() => null);
    return block && block.length > 0 ? { row, lane: block.entry(0).layout.lane } : null;
  }

  /** A row a key press moves to may be off the loaded blocks. */
  async entry(index: number): Promise<GraphEntry | undefined> {
    const shown = this.#shown;
    if (!shown) return;
    const row = this.rowAt(index);
    if (row) return row;
    const block = await this.#fetch(shown, Math.floor(index / BLOCK));
    if (shown === this.#shown && block && index % BLOCK < block.length) return block.entry(index % BLOCK);
  }

  beginSelection() {
    this.#selections++;
    return this.selectionVersion;
  }

  get selectionVersion() {
    return this.#loads + this.#selections;
  }

  async rangeOids(from: number, to: number): Promise<string[]> {
    const shown = this.#shown;
    const version = this.selectionVersion;
    if (!shown) return [];
    const result: string[] = [];
    const start = from;
    while (from <= to) {
      const index = Math.floor(from / BLOCK);
      const end = Math.min(BLOCK, to - index * BLOCK + 1);
      let block = shown.blocks.get(index);
      if (!block || block.length < end) block = await this.#fetch(shown, index);
      if (!block || block.length < end || shown !== this.#shown || version !== this.selectionVersion) return [];
      for (let at = from % BLOCK; at < end; at++) result.push(block.oid(at));
      from = index * BLOCK + end;
    }
    shown.selected = new Map(result.map((oid, i) => [oid, start + i]));
    return result;
  }

  async selectionRows(oids: readonly string[]): Promise<Map<string, number>> {
    const shown = this.#shown;
    const version = this.#loads;
    const stale = () => version !== this.#loads || shown !== this.#shown || shown?.repo !== repository.current?.repo;
    const changed = () => new Error("The graph changed. Select the commits again.");
    if (!shown || shown.generation === null || stale()) throw changed();
    const rows = new Map<string, number>();
    const wanted = new Set(oids);
    for (const oid of wanted) {
      const row = shown.selected?.get(oid);
      if (row === undefined) continue;
      rows.set(oid, row);
      wanted.delete(oid);
    }
    for (const [index, block] of shown.blocks) {
      if (!wanted.size) break;
      for (let i = 0; i < block.length; i++) {
        const oid = block.oid(i);
        if (wanted.delete(oid)) rows.set(oid, index * BLOCK + i);
      }
    }
    const missing = [...wanted];
    for (let at = 0; at < missing.length; at += 500) {
      const batch = missing.slice(at, at + 500);
      const positions = await graphRows(shown.repo, shown.generation, batch);
      if (stale()) throw changed();
      for (const [i, oid] of batch.entries()) {
        const row = positions === null ? await graphRowOf(shown.repo, shown.generation, oid) : positions[i];
        if (row == null || stale()) throw changed();
        rows.set(oid, row);
      }
    }
    return rows;
  }

  /** `reveal`: the list opens at that commit, its rows already there, when the history has it. */
  async load(repo: RepoId, query: CommitQuery = EMPTY_QUERY, reveal?: string): Promise<void> {
    await this.#load(repo, query, true, reveal);
  }

  async #load(repo: RepoId, query: CommitQuery, retry: boolean, reveal?: string): Promise<void> {
    // Asked for by work begun before the panels moved on to another repository, or closed it.
    if (repository.current?.repo !== repo) return;
    if (retry) void unpushed.refresh(repo);
    const load = ++this.#loads;
    this.query = query;
    const fresh = walk(repo, query, reveal);
    // Any history on screen stays until the new one covers it, another repository's too:
    // an empty list between them is the blink R-300 removes.
    if (this.#shown && this.#shown.total > 0) {
      this.#next = fresh;
    } else {
      this.#next = null;
      this.#show(fresh);
    }
    this.error = null;
    this.skipped = [];
    this.loading = true;

    try {
      const skipped = await loadGraph(
        repo,
        (progress) => {
          if (load !== this.#loads) return;
          this.#inherit(fresh, progress.base ?? null, progress.kept ?? 0);
          fresh.base = progress.base ?? null;
          fresh.kept = progress.kept ?? 0;
          fresh.generation = progress.generation;
          fresh.total = progress.total;
          fresh.complete = progress.isLast;
          const { workingTree } = progress;
          if (workingTree !== undefined) {
            fresh.treePending = null;
            fresh.tree = workingTree;
            fresh.treeDone = workingTree !== null || progress.isLast;
          }
          if (fresh === this.#shown) this.#publish();
          this.#find(fresh);
          this.#ask(fresh);
          if (workingTree === undefined) void this.#askTree(fresh);
        },
        { ...query, visibleRefs: this.visibleRefs, view: walkedView(this.view, query), longLinkRows: this.longLinkRows },
      );
      if (load === this.#loads) this.skipped = skipped ?? [];
      if (load === this.#loads && !fresh.complete && !(await this.#settle(fresh, load)) && retry) {
        return await this.#load(repo, query, false, reveal);
      }
      if (load === this.#loads && fresh.complete) {
        this.#find(fresh);
        void this.#askTree(fresh);
      }
    } catch (err) {
      if (load === this.#loads) {
        this.#next = null;
        this.#show(walk(repo, query));
        this.error = asError(err);
      }
    } finally {
      if (load === this.#loads) this.loading = false;
    }
  }

  /** A new threshold lays the shown history out again. */
  setLongLinkRows(rows: number): void {
    const next = Math.max(Math.round(rows), 0);
    if (next === this.longLinkRows) return;
    this.longLinkRows = next;
    const repo = this.#loadingRepo;
    if (repo !== undefined) void this.load(repo, this.query);
  }

  clear(): void {
    this.#loads += 1;
    this.skipped = [];
    this.query = EMPTY_QUERY;
    this.visibleRefs = null;
    this.reveal = null;
    unpushed.clear();
    this.#shown = null;
    this.#next = null;
    this.loading = false;
    this.error = null;
    this.#publish();
  }

  #show(next: Walk): void {
    if (next.reveal?.row != null) this.requestReveal(next.reveal.oid);
    if (this.#opensAtTop(next)) {
      this.#range = this.#rangeOf(next);
      this.home += 1;
    }
    this.#shown = next;
    if (this.#next === next) {
      this.#next = null;
      this.error = null;
    }
    this.#publish();
  }

  #publish(): void {
    const shown = this.#shown;
    const previous = untrack(() => this.#published);
    if (!shown) this.#published = null;
    else if (previous?.repo !== shown.repo || previous.generation !== shown.generation ||
        previous.base !== shown.base || previous.kept !== shown.kept) {
      const { repo, generation, base, kept } = shown;
      this.#published = { repo, generation, base, kept };
    }
    this.total = this.#shown?.total ?? 0;
    this.complete = this.#shown?.complete ?? false;
    this.#arrived += 1;
  }

  /** Blocks of the history on screen that the new walk repeats row for row (R-301). */
  #inherit(of: Walk, base: number | null, kept: number): void {
    const shown = this.#shown;
    if (base === null || !shown || shown === of || shown.repo !== of.repo || shown.generation !== base) return;
    for (const [index, block] of shown.blocks) {
      if (!of.blocks.has(index) && index * BLOCK + block.length <= kept) of.blocks.set(index, block);
    }
  }

  /** Another repository's history, and another filter's matches, open at their top: a row
      number of the list on screen means nothing in them. */
  #opensAtTop(of: Walk): boolean {
    const shown = this.#shown;
    return shown !== null && shown !== of && (shown.repo !== of.repo || !sameQuery(shown.query, of.query));
  }

  /** Where `of` will be on screen. */
  #rangeOf(of: Walk): { start: number; end: number } {
    const height = this.#range.end - this.#range.start;
    if (of.reveal) {
      const start = Math.max(0, (of.reveal.row ?? 0) - Math.floor(height / 2));
      return { start, end: start + height };
    }
    if (!this.#opensAtTop(of)) return this.#range;
    return { start: 0, end: height };
  }

  /** The row of the commit `of` opens at, asked again as the walk goes on; a history that
      ends without it opens at the top. */
  #find(of: Walk): void {
    const reveal = of.reveal;
    if (!reveal || reveal.row !== null || reveal.looking || of.generation === null) return;
    reveal.looking = true;
    const total = of.total;
    graphRowOf(of.repo, of.generation, reveal.oid).then(
      (row) => {
        reveal.looking = false;
        if (of !== this.#shown && of !== this.#next) return;
        if (row !== null) reveal.row = row;
        else if (of.total > total) return this.#find(of);
        else if (of.complete) of.reveal = null;
        this.#ask(of);
      },
      () => {
        if (of !== this.#shown && of !== this.#next) return;
        of.reveal = null;
        this.#ask(of);
      },
    );
  }

  /** Blocks around the screen that are missing, or were cut short by the walk. */
  #wanted(of: Walk): number[] {
    const range = this.#rangeOf(of);
    const end = Math.min(range.end + AHEAD, of.total);
    const wanted: number[] = [];
    for (let index = Math.floor(Math.max(range.start - AHEAD, 0) / BLOCK); index * BLOCK < end; index++) {
      const expected = Math.min(BLOCK, of.total - index * BLOCK);
      if ((of.blocks.get(index)?.length ?? 0) < expected) wanted.push(index);
    }
    return wanted;
  }

  #ask(of: Walk | null): void {
    if (!of || of.generation === null) return;
    for (const index of this.#wanted(of)) void this.#fetch(of, index);
    this.#promote(of);
  }

  async #fetch(of: Walk, index: number): Promise<GraphBlock | undefined> {
    if (of.generation === null) return;
    const pending = of.asking.get(index);
    if (pending) return await pending;
    const request = this.#window(of, index);
    of.asking.set(index, request);
    return request;
  }

  async #window(of: Walk, index: number): Promise<GraphBlock | undefined> {
    if (of.generation === null) return;
    let served: number;
    let received: GraphBlock;
    try {
      const block = await graphWindow(of.repo, of.generation, index * BLOCK, BLOCK);
      if (!block) return;
      of.blocks.set(index, block);
      received = block;
      served = block.total;
      this.#adopt(of, block);
      this.#evict(of);
    } catch (err) {
      if (of === (this.#next ?? this.#shown) && of.repo === repository.current?.repo) this.error = asError(err);
      if (of === this.#next) this.#next = null;
      return;
    } finally {
      of.asking.delete(index);
    }
    if (of === this.#shown) this.#arrived += 1;
    // The walk went on while this block was on its way; a reload catching up needs it too.
    const live = of === this.#shown || of === this.#next;
    if (live && served < of.total && this.#wanted(of).includes(index)) void this.#fetch(of, index);
    this.#promote(of);
    return received;
  }

  /** A window counts the rows Rust had when it cut them: the count never lags the rows. */
  #adopt(of: Walk, block: GraphBlock): void {
    if (block.total <= of.total && (of.complete || !block.complete)) return;
    of.total = Math.max(of.total, block.total);
    of.complete ||= block.complete;
    if (of === this.#shown) this.#publish();
  }

  /** The walk ended without its last count. Rust's own figure, or false once it is gone. */
  async #settle(of: Walk, load: number): Promise<boolean> {
    if (of.generation === null) return false;
    const block = await graphWindow(of.repo, of.generation, 0, 0);
    if (load !== this.#loads) return true;
    if (!block) return false;
    this.#adopt(of, block);
    this.#ask(of);
    return true;
  }

  /** A reload takes over once it has every row on screen, or has no more to give. */
  #promote(of: Walk): void {
    if (of !== this.#next || (of.reveal && of.reveal.row === null)) return;
    const { end } = this.#rangeOf(of);
    const shown = this.#shown;
    const streams = shown !== null && shown.repo === of.repo && !sameQuery(shown.query, of.query) && of.total > 0;
    const long = of.complete || of.total >= end || streams;
    if (long && this.#wanted(of).every((index) => index * BLOCK >= end)) this.#show(of);
  }

  #evict(of: Walk): void {
    if (of.blocks.size <= KEEP) return;
    const middle = (this.#range.start + this.#range.end) / 2 / BLOCK;
    const farthest = [...of.blocks.keys()].sort((a, b) => Math.abs(b - middle) - Math.abs(a - middle));
    for (const index of farthest.slice(0, of.blocks.size - KEEP)) of.blocks.delete(index);
  }
}

export const graph = new GraphStore();
