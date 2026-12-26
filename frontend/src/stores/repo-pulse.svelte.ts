import {
  pullProbe,
  repoPulse as readPulse,
  type RepoPulse,
} from "$lib/ipc/repo-rows";
import { NO_ANSWER, probeFailure } from "$lib/probe-failure";
import { PulseQueue } from "$lib/pulse-queue";
import { within } from "$lib/within";
import { sameData } from "$lib/same-data";

/** A server that has not answered in this long stops holding the queue; the process runs
    on, its answer is not listened to, and its root is not asked again until it ends. */
const PROBE_TIMEOUT_MS = 120_000;
/** Past the 150 ms of quiet that ends a switch or a close, so the read is not part of it. */
const LEFT_READ_DELAY_MS = 500;
const REVISIT_MS = 60_000;
const FOCUS_SETTLE_MS = 300;
const CLOSED = 3;
export const OPEN_EVERY_MS = 15_000;
/** Every this many ticks while another window has the focus: a row in view stays a minute old
    at most, and the focus reads it at once. */
const UNFOCUSED_TICKS = 4;
const READ_COST_FACTOR = 20;
const FIRST_FETCH_MS = 30_000;
const CLOSED_FETCH_EVERY = 3;
/** Submodule nodes are read once the tree has not been read again for this long: an open, a
    write or a click reads it, and a status of every node inside that action held the next
    one up (R-617). */
export const MODULE_QUIET_MS = 1_500;

const hidden = () => typeof document !== "undefined" && document.hidden;
const unfocused = () => typeof document !== "undefined" && !document.hasFocus();

/** Indicators of the rows of the Repositories list that the panels do not show, open or
    closed, kept fresh in the background (R-353). */
class RepoPulseStore {
  pulses = $state.raw<ReadonlyMap<string, RepoPulse>>(new Map());
  /** Roots whose last probe of the server failed, with the reason: whether there is anything
      to pull is unknown. */
  unknown = $state.raw<ReadonlyMap<string, string>>(new Map());
  /** The server has commits HEAD lacks, whatever the local tracking ref says (R-354). */
  remoteAhead = $state.raw<ReadonlySet<string>>(new Set());

  #busy: () => boolean = () => false;
  #owned: string | null = null;
  #ownedMarks: RepoPulse | null = null;
  #seen = new Set<string>();
  #roots: readonly string[] = [];
  #open: ReadonlySet<string> = new Set();
  #timer: ReturnType<typeof setInterval> | null = null;
  #every = 0;
  #firstFetch: ReturnType<typeof setTimeout> | null = null;
  #revisited = -Infinity;
  /** Roots whose probe has not ended, answered in time or not (R-482). */
  #probing = new Set<string>();
  #revisitLater: ReturnType<typeof setTimeout> | null = null;
  #openLater: ReturnType<typeof setTimeout> | null = null;
  #openTimer: ReturnType<typeof setInterval> | null = null;
  #unfocusedTicks = 0;
  #lastRead = new Map<string, { end: number; took: number }>();
  #probesAnswered = new Map<string, number>();
  #probesBeforeRead = new Map<string, number>();
  #modulesLater: ReturnType<typeof setTimeout> | null = null;
  #modulesDue = new Set<string>();

  readonly #queue = new PulseQueue({
    pulse: async (root) => {
      const start = Date.now();
      this.#probesBeforeRead.set(root, this.#probesAnswered.get(root) ?? 0);
      try {
        return await readPulse(root);
      } finally {
        if (this.#seen.has(root))
          this.#lastRead.set(root, {
            end: Date.now(),
            took: Date.now() - start,
          });
      }
    },
    fetch: (root) => this.#probe(root),
    busy: () => this.#busy(),
    owned: (root) => root === this.#owned,
    rank: (root) => this.#rank(root),
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    onPulse: (root, pulse) => {
      // Read before the panels took it over; they keep it current now.
      if (root === this.#owned) return;
      if (!sameData(this.pulses.get(root), pulse)) this.pulses = new Map(this.pulses).set(root, pulse);
      const fetchedSince =
        (this.#probesAnswered.get(root) ?? 0) !==
        this.#probesBeforeRead.get(root);
      if (
        pulse.tracked &&
        pulse.behind === 0 &&
        !fetchedSince &&
        !this.#probing.has(root)
      )
        this.#setAhead(root, false);
    },
    onFetch: (root, failure) => {
      if (failure === (this.unknown.get(root) ?? null)) return;
      const next = new Map(this.unknown);
      if (failure === null) next.delete(root);
      else next.set(root, failure);
      this.unknown = next;
    },
  });

  /** What counts as the repository on screen being busy: nothing starts while it is. */
  setBusy(busy: () => boolean): void {
    this.#busy = busy;
  }

  /** The row the panels show reads its full status itself; `marks` is what they show of it
      now. The one they leave has had no pulse while it was on screen, so it gets one — once
      the switch or close that left it has settled, not inside it: the read cost
      `repo.close` 3–7 ms. Until then it keeps the marks the panels last showed (R-542). */
  setOwned(root: string | null, marks: RepoPulse | null = null): void {
    const left = this.#owned;
    const leftMarks = this.#ownedMarks;
    this.#owned = root;
    this.#ownedMarks = marks;
    // Kept, it would outlive what the panels do there and show once the row is let go.
    if (root !== null && this.pulses.has(root)) {
      const next = new Map(this.pulses);
      next.delete(root);
      this.pulses = next;
    }
    if (left === null || left === root || !this.#roots.includes(left)) return;
    if (leftMarks) this.pulses = new Map(this.pulses).set(left, leftMarks);
    setTimeout(() => {
      if (left !== this.#owned && this.#roots.includes(left))
        this.changed(left);
    }, LEFT_READ_DELAY_MS);
  }

  /** Every row of the list; a row never read is read once. */
  watch(
    roots: readonly string[],
    modules: readonly string[] = [],
    open: readonly string[] = [],
  ): void {
    this.#roots = [...roots, ...modules];
    this.#open = new Set(open);
    this.#openTimer ??= setInterval(() => {
      if (hidden()) return;
      this.#unfocusedTicks = unfocused() ? this.#unfocusedTicks + 1 : 0;
      if (this.#unfocusedTicks % UNFOCUSED_TICKS === 0) this.#readOpen();
    }, OPEN_EVERY_MS);
    for (const root of this.#roots) {
      if (this.#seen.has(root)) continue;
      this.#seen.add(root);
      if (modules.includes(root)) this.#later(root);
      else this.#queue.request(root);
    }
  }

  #rank(root: string): number {
    if (this.#open.has(root)) return 1;
    for (const top of this.#open) if (root.startsWith(`${top}/`)) return 2;
    return CLOSED;
  }

  /** A node's read waits for the reads of the tree to stop for a while; each one starts the
      wait over, and what was asked meanwhile goes in one go. */
  #later(root: string): void {
    this.#modulesDue.add(root);
    if (this.#modulesLater !== null) clearTimeout(this.#modulesLater);
    this.#modulesLater = setTimeout(() => {
      this.#modulesLater = null;
      const due = [...this.#modulesDue];
      this.#modulesDue.clear();
      for (const each of due) {
        if (each !== this.#owned && this.#seen.has(each))
          this.#queue.request(each);
      }
    }, MODULE_QUIET_MS);
  }

  /** The window came back into focus. Whatever was done meanwhile in a repository the
      panels do not show has no watcher to report it (R-351), so every such row is read
      again through the same queue: open ones and their submodules on every focus, closed
      ones at most once a minute (F-451). A focus change inside the minute is answered when
      it is over: dropped, a commit made in a terminal waited for the next focus change. */
  revisit(): void {
    this.#openLater ??= setTimeout(() => {
      this.#openLater = null;
      this.#readOpen();
    }, FOCUS_SETTLE_MS);
    const wait = Math.max(
      FOCUS_SETTLE_MS,
      this.#revisited + REVISIT_MS - Date.now(),
    );
    this.#revisitLater ??= setTimeout(() => {
      this.#revisitLater = null;
      this.#revisited = Date.now();
      for (const root of this.#roots) {
        if (root !== this.#owned && this.#rank(root) === CLOSED)
          this.#queue.request(root);
      }
    }, wait);
  }

  checkClosed(): void {
    if (this.#busy() || hidden()) return;
    for (const root of this.#roots) {
      const last = this.#lastRead.get(root);
      if (root !== this.#owned && this.#rank(root) === CLOSED &&
          (!last || Date.now() - last.end >= READ_COST_FACTOR * last.took)) this.#queue.request(root);
    }
  }

  get busy() { return this.#busy(); }

  #readOpen(): void {
    const now = Date.now();
    for (const root of this.#roots) {
      if (root === this.#owned || this.#rank(root) === CLOSED) continue;
      const last = this.#lastRead.get(root);
      if (!last || now - last.end >= READ_COST_FACTOR * last.took)
        this.#queue.request(root);
    }
  }

  /** Something happened in it just now. */
  changed(root: string): void {
    this.#queue.request(root, { first: true });
  }

  /** The tree of the repository on screen was read again: its nodes have no watcher of their
      own, so theirs and its top's pulses follow (R-542). */
  again(roots: readonly string[]): void {
    for (const root of roots) {
      if (root !== this.#owned) this.#later(root);
    }
  }

  /** Cogit fetched or pulled there: the tracking ref speaks for the server again. Its own
      network commands run quiet, so no watcher event says so. */
  fetched(root: string): void {
    this.#setAhead(root, false);
  }

  /** Its refs moved outside Cogit: a fetch in a terminal, or only a commit. The server is
      asked again rather than taken to have nothing more (R-354). */
  refsMoved(root: string): void {
    if (this.remoteAhead.has(root))
      this.#queue.request(root, { fetch: true, first: true });
  }

  /** A quiet fetch of the remotes the background check may ask (R-922). A failure too
      while the one before is still out: whether there is anything to pull is still unknown. */
  #probe(root: string): Promise<string | null> {
    if (this.#probing.has(root)) return Promise.resolve(NO_ANSWER);
    this.#probing.add(root);
    let waiting = true;
    const asked = pullProbe(root)
      .then((ahead) => {
        // Given up on, removed, or the check turned off while the server took its time.
        this.#probesAnswered.set(
          root,
          (this.#probesAnswered.get(root) ?? 0) + 1,
        );
        if (waiting && this.#seen.has(root) && this.#every > 0)
          this.#setAhead(root, ahead === true);
        return null;
      }, probeFailure)
      .finally(() => this.#probing.delete(root));
    return within<string | null>(asked, PROBE_TIMEOUT_MS, NO_ANSWER).then((failure) => {
      waiting = false;
      return failure;
    });
  }

  #setAhead(root: string, ahead: boolean): void {
    if (this.remoteAhead.has(root) === ahead) return;
    const next = new Set(this.remoteAhead);
    if (ahead) next.add(root);
    else next.delete(root);
    this.remoteAhead = next;
  }

  /** The row and the nodes of its submodule tree, whose folders lie below it (R-542). */
  forget(root: string): void {
    const gone = (each: string) => each === root || each.startsWith(`${root}/`);
    for (const each of new Set([
      ...this.#seen,
      ...this.pulses.keys(),
      ...this.unknown.keys(),
      ...this.remoteAhead,
    ])) {
      if (!gone(each)) continue;
      this.#queue.cancel(each);
      this.#seen.delete(each);
      this.#lastRead.delete(each);
      this.#probesAnswered.delete(each);
      this.#probesBeforeRead.delete(each);
      this.#setAhead(each, false);
    }
    if ([...this.unknown.keys()].some(gone))
      this.unknown = new Map([...this.unknown].filter(([each]) => !gone(each)));
    if ([...this.pulses.keys()].some(gone)) {
      this.pulses = new Map([...this.pulses].filter(([each]) => !gone(each)));
    }
  }

  /** `0` stops the background check. Open repositories and their submodules are asked soon
      after start and on every tick, closed rows on every third tick from the first (R-928). */
  fetchEvery(minutes: number): void {
    if (minutes === this.#every) return;
    this.#every = minutes;
    if (this.#timer !== null) clearInterval(this.#timer);
    if (this.#firstFetch !== null) clearTimeout(this.#firstFetch);
    this.#timer = null;
    this.#firstFetch = null;
    if (minutes <= 0) {
      // What the servers said is no longer being kept current.
      this.unknown = new Map();
      this.remoteAhead = new Set();
      return;
    }
    this.#firstFetch = setTimeout(() => {
      this.#firstFetch = null;
      this.#fetchRoots(false);
    }, FIRST_FETCH_MS);
    let tick = 0;
    this.#timer = setInterval(() => {
      this.#fetchRoots(tick % CLOSED_FETCH_EVERY === 0);
      tick += 1;
    }, minutes * 60_000);
  }

  #fetchRoots(closedToo: boolean): void {
    for (const root of this.#roots) {
      if (closedToo || this.#rank(root) !== CLOSED)
        this.#queue.request(root, { fetch: true });
    }
  }
}

export const repoPulse = new RepoPulseStore();
