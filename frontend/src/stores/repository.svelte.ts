import { keepBranches, keepTags, keptIfSame, sameData } from "$lib/same-data";
import { headLabel, splitBranches } from "$lib/format";
import {
  closeRepository,
  CogitError,
  listRepositories,
  openRepository,
  repoRefs,
  rereadRepository,
  type RepoId,
  type RepoOverview,
  type RepoSummary,
  toCogitError,
  workingState,
  type WorkingState,
} from "$lib/ipc";
import { openedOverview } from "$lib/repo-sync";
import { trace } from "$lib/trace";
import { repoList } from "$stores/repo-list.svelte";
import { repoPulse } from "$stores/repo-pulse.svelte";
import { session } from "$stores/session.svelte";

/** Opening a repository is one transition, and every panel reads the result of it from
    here rather than catching an event as it goes past. A panel mounted late sees the
    same thing as one mounted early, which is what the Graph panel did not (R-98).

    `repo` rides along on `opening` and `failed` so that re-reading an open repository —
    which F5 and a few commands do; the file watcher reads the refs with `refreshRefs`, with
    no `opening` at all — cannot blank the panels while it is in flight or if it goes
    wrong. */
export type RepoPhase =
  | { kind: "closed" }
  | { kind: "opening"; root: string; repo: RepoSummary | null }
  | { kind: "open"; repo: RepoSummary }
  | { kind: "failed"; root: string; error: CogitError; repo: RepoSummary | null };

/** Long enough that a cold repository with submodules is not called a failure, short
    enough that nobody watches a spinner wondering whether it is still alive. */
const OPEN_TIMEOUT_MS = 30_000;
const SSH_OPEN_TIMEOUT_MS = 180_000;
const KEPT_REPOSITORIES = 8;

function asCogitError(err: unknown): CogitError {
  return toCogitError(err);
}

class RepositoryStore {
  phase = $state.raw<RepoPhase>({ kind: "closed" });
  /** The session has been restored: before it, a closed phase is a start-up frame, not an
      empty window, and the empty state stays down (emptyStateVisible). */
  ready = $state(false);

  markReady(): void {
    this.ready = true;
  }
  openRepos = $state.raw<RepoOverview[]>([]);

  readonly openTimeoutMs = OPEN_TIMEOUT_MS;

  /** Only the newest open may write the phase; an older one that finishes late is
      dropped, whichever way it ends. */
  #ticket = 0;
  /** The error the open timer put in the phase, until the open ends or another begins. */
  #timedOut: CogitError | null = null;
  /** The timeout error of an open that then succeeded after all. */
  recovered = $state.raw<CogitError | null>(null);
  #timer: ReturnType<typeof setTimeout> | null = null;
  /** What a listed repository looked like when the panels left it, so clicking it again
      shows that at once and checks it with one read instead of reopening it (#50, R-930). */
  #kept = new Map<string, RepoSummary>();
  #checks = $state(0);
  #epoch = 0;
  /** A change arrived while a re-read was on its way; that re-read may predate it. */
  #again = false;

  /** Changes whenever the panels are about to show another repository, never on a
      re-read of the same one. Work begun under an older value belongs to a repository
      the user has left and must not write its answer. */
  get epoch(): number {
    return this.#epoch;
  }

  #leaves = new Set<() => void>();

  /** Called, synchronously, whenever `epoch` changes. Returns the unsubscribe. */
  onLeave(listener: () => void): () => void {
    this.#leaves.add(listener);
    return () => this.#leaves.delete(listener);
  }

  #leaving(root: string): void {
    const left = this.current;
    if (left?.root === root) return;
    if (left && this.openRepos.some((entry) => entry.repo === left.repo)) this.keep(left);
    this.#left();
  }

  #left(): void {
    this.#epoch += 1;
    for (const listener of [...this.#leaves]) listener();
  }

  get current(): RepoSummary | null {
    return this.phase.kind === "closed" ? null : this.phase.repo;
  }

  get busy(): boolean {
    return this.phase.kind === "opening";
  }

  /** The row a click is opening; `null` during a re-read of the repository on screen. */
  get openingRoot(): string | null {
    const phase = this.phase;
    return phase.kind === "opening" && phase.root !== phase.repo?.root ? phase.root : null;
  }

  /** A `$derived`, not a getter: `#replace` carries the same error into a new `failed`
      phase, and a getter made every status re-read look like a new failure to the effect
      that reports it. */
  readonly error = $derived(this.phase.kind === "failed" ? this.phase.error : null);

  #branches = $derived(this.current?.branches);
  #groups = $derived(splitBranches(this.#branches ?? []));

  get localBranches() {
    return this.#groups.local;
  }

  get remoteBranches() {
    return this.#groups.remote;
  }

  get headLabel(): string {
    return headLabel(this.current?.head);
  }

  /** `false` when a newer open overtook this one and its answer was dropped. */
  async open(path: string): Promise<boolean> {
    this.#again = false;
    let shown = await this.#read(path, () => {
      const ticket = this.#ticket;
      return openRepository(path, () => {
        if (ticket === this.#ticket) this.#arm(path, ticket, SSH_OPEN_TIMEOUT_MS);
      });
    }, (opened) => this.list(opened));
    while (shown && this.#again && this.current?.root === path) {
      this.#again = false;
      const repo = this.current.repo;
      shown = await this.#read(path, () => rereadRepository(repo));
    }
    return shown;
  }

  #rereadAgain(): void {
    const phase = this.phase;
    if (phase.kind === "opening" && phase.repo?.root === phase.root) this.#again = true;
  }

  /** An open of `path`, whichever command reads it: the phase goes through `opening`. */
  async #read(
    path: string,
    read: () => Promise<RepoSummary>,
    onShown?: (repo: RepoSummary) => void,
  ): Promise<boolean> {
    const ticket = this.#begin(path);
    try {
      const repo = await read();
      trace(`open:${path}`, `backend answered, ticket ${ticket}, ${repo.branches.length} refs`);
      const settled = this.#settle(ticket, { kind: "open", repo });
      if (settled) {
        this.statusKnown = false;
        onShown?.(repo);
      }
      return settled;
    } catch (err) {
      trace(`open:${path}`, `backend refused, ticket ${ticket}: ${String(err)}`);
      return this.#settle(ticket, {
        kind: "failed",
        root: path,
        error: asCogitError(err),
        repo: this.current,
      });
    }
  }

  #begin(root: string): number {
    const ticket = ++this.#ticket;
    this.#timedOut = null;
    this.#leaving(root);
    this.phase = { kind: "opening", root, repo: this.current };
    trace(`open:${root}`, `phase → opening, ticket ${ticket}`);
    this.#arm(root, ticket, OPEN_TIMEOUT_MS);
    return ticket;
  }

  #arm(root: string, ticket: number, timeout: number): void {
    this.#disarm();
    // A backend that never answers is a bug of its own, but it must not read as
    // "still working" for ever. A real answer arriving later still wins.
    this.#timer = setTimeout(() => {
      if (this.#ticket !== ticket || this.phase.kind !== "opening") return;
      trace(`open:${root}`, `phase → failed, timed out after ${timeout}ms`);
      // `invalidState`, not `internal`: a slow open is a normal state, not a bug of Cogit.
      this.#timedOut = new CogitError({
        kind: "invalidState",
        data: `Opening ${root} is taking longer than ${Math.round(timeout / 1000)}s. It may still be running; the log says how far it got.`,
      });
      this.phase = { kind: "failed", root, error: this.#timedOut, repo: this.current };
    }, timeout);
  }

  #settle(ticket: number, phase: RepoPhase): boolean {
    if (this.#ticket !== ticket) {
      trace("open", `ticket ${ticket} is stale, ${this.#ticket} is current; answer dropped`);
      return false;
    }
    this.#disarm();
    // The timeout was a preliminary outcome: its notice is withdrawn by whoever reported it.
    if (phase.kind === "open" && this.#timedOut) this.recovered = this.#timedOut;
    this.#timedOut = null;
    this.phase = phase;
    trace("open", `phase → ${phase.kind}, ticket ${ticket}`);
    return true;
  }

  #disarm(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
  }

  #statusRead = 0;
  statusKnown = $state(false);

  /** Staging changes only the counters; re-reading every ref for that is waste (R-24).
      The same read lists the conflicted paths, returned for the conflicts store; `null`
      when the answer was dropped or never came (R-316). */
  async refreshStatus(): Promise<string[] | null> {
    const repo = this.current?.repo;
    if (!repo) return null;
    const ticket = this.#ticket;
    const asked = ++this.#statusRead;
    try {
      const { status, conflicted, indexLock } = await workingState(repo);
      // Reads run side by side: an older answer arriving last holds older counters.
      if (this.#ticket !== ticket || asked !== this.#statusRead) return null;
      const open = this.current;
      if (!open || open.repo !== repo) return null;
      this.#rereadAgain();
      this.statusKnown = true;
      this.#status(open, status, indexLock);
      return conflicted;
    } catch {
      // Nothing actionable; the next full refresh reports it with its own error.
      return null;
    }
  }

  /** The counters of a read somebody else made — the file list carries them, one walk for
      both (R-316). Returns the conflicted paths like `refreshStatus`; `null` when the
      repository shown is another one by now. */
  applyState(repo: RepoId, state: WorkingState): string[] | null {
    const open = this.current;
    if (!open || open.repo !== repo) return null;
    // A read begun earlier would answer with older counters.
    this.#statusRead += 1;
    this.#rereadAgain();
    this.statusKnown = true;
    this.#status(open, state.status, state.indexLock);
    return state.conflicted;
  }

  /** Takes a repository somebody else opened — a submodule reached from the tree —
      without asking the backend to open it again. */
  adopt(repo: RepoSummary): void {
    this.#ticket += 1;
    this.#leaving(repo.root);
    this.#disarm();
    this.statusKnown = true;
    this.phase = { kind: "open", repo };
  }

  /** Called before a submodule or worktree takes the panels. `repo` is for an owner that
      was opened without ever being shown: a submodule reached from its light tree. */
  keep(repo: RepoSummary | null = this.current): void {
    if (!repo) return;
    this.#kept.delete(repo.root);
    this.#kept.set(repo.root, repo);
    for (const oldest of this.#kept.keys()) {
      if (this.#kept.size <= KEPT_REPOSITORIES) break;
      this.#kept.delete(oldest);
    }
  }

  kept(root: string): boolean {
    return this.#kept.has(root);
  }

  forget(root: string): void {
    this.#kept.delete(root);
  }

  switchTo(root: string): boolean {
    const kept = this.#kept.get(root);
    this.#kept.delete(root);
    if (!kept) return false;
    this.adopt(kept);
    return true;
  }

  get checking(): boolean {
    return this.#checks > 0;
  }

  async check<T>(work: () => Promise<T>): Promise<T> {
    this.#checks += 1;
    try {
      return await work();
    } finally {
      this.#checks -= 1;
    }
  }

  /** The repository is the same one; only its contents were re-read. */
  #status(open: RepoSummary, status: WorkingState["status"], indexLock: string | null): void {
    if (open.indexLock !== indexLock || !sameData(open.status, status)) this.#replace({ ...open, status, indexLock });
  }

  #replace(repo: RepoSummary): void {
    if (this.phase.kind === "closed") return;
    this.phase = this.phase.kind === "open" ? { kind: "open", repo } : { ...this.phase, repo };
  }

  /** An open in flight already brings fresh contents, and `current` during it is the
      repository being left: re-reading that one would cancel the open. */
  async refresh(): Promise<void> {
    // An open past its timeout is still on its way: its `failed` phase carries the
    // repository being left, and re-reading that one took the ticket from the open.
    const phase = this.phase;
    if (phase.kind === "opening" || (phase.kind === "failed" && this.#timedOut !== null)) {
      // A re-read of the repository on screen, begun before this change: one more after it.
      if (phase.repo?.root === phase.root) this.#again = true;
      return;
    }
    const current = this.current;
    if (!current) return;
    const { root, repo } = current;
    do {
      this.#again = false;
      // By id: opening the folder again would list a submodule or worktree (R-543).
      const shown = await this.#read(root, () => rereadRepository(repo));
      if (!shown || this.current?.root !== root) return;
    } while (this.#again);
  }

  #refsRead = 0;

  /** After a commit: the refs and the state are what moved besides the counters, which
      `refreshStatus` reads. Reopening read the status as well, went through `opening`,
      and re-registered the repository (R-316). Anything but a settled open takes the
      ordinary `refresh`, which knows how to wait for an open in flight. */
  async refreshRefs(): Promise<void> {
    if (this.phase.kind !== "open") return this.refresh();
    const repo = this.phase.repo.repo;
    const ticket = this.#ticket;
    const asked = ++this.#refsRead;
    try {
      const refs = await repoRefs(repo);
      // An open begun since brings newer contents; a later re-read of the refs, newer refs.
      if (this.#ticket !== ticket || asked !== this.#refsRead) return;
      const open = this.current;
      if (open && open.repo === repo) {
        const branches = keepBranches(open.branches, refs.branches);
        const tags = keepTags(open.tags, refs.tags);
        const head = keptIfSame(open.head, refs.head);
        const state = keptIfSame(open.state, refs.state);
        if (branches !== open.branches || tags !== open.tags || head !== open.head || state !== open.state || refs.indexLock !== open.indexLock) {
          this.#replace({ ...open, branches, tags, head, state, indexLock: refs.indexLock });
        }
      }
    } catch (err) {
      trace("refs", `re-reading the refs failed, reopening: ${String(err)}`);
      if (this.#ticket === ticket) await this.refresh();
    }
  }

  /** Closing one repository while another opens asks twice; the older answer must not
      bring back what was closed, nor drop what was opened, from the next session too. */
  #listed = 0;

  /** The row of a repository just opened, before the list is read again: without it the row
      lost its highlight and its branch until that answer came. */
  list(opened: RepoSummary): void {
    if (this.openRepos.some((entry) => entry.repo === opened.repo)) return;
    // A list asked for before the open does not carry it.
    this.#listed += 1;
    const others = this.openRepos.filter((entry) => entry.root !== opened.root);
    this.openRepos = [...others, openedOverview(opened, repoPulse.pulses.get(opened.root))];
  }

  async refreshList(): Promise<void> {
    const asked = ++this.#listed;
    this.#takeList(asked, await listRepositories());
  }

  #takeList(asked: number, answer: RepoOverview[]): void {
    if (asked !== this.#listed) return;
    const list = answer.filter((entry) => asked > (this.#closing.get(entry.repo) ?? 0));
    this.openRepos = keptIfSame(this.openRepos, list);
    for (const entry of list) repoList.opened(entry.root);
    session.remember(list.map((entry) => entry.root), repoList.list.closed);
  }

  /** Closed here before the backend says so: a list asked for meanwhile still names it, and
      brought its row and its tab back for a frame. Kept with the last list asked for by the
      time the close was done. */
  #closing = new Map<RepoId, number>();

  /** Takes the row and the tab away at once. The panels keep the repository until another one
      takes them, or `release` empties them. */
  retire(repo: RepoId): void {
    this.#closing.set(repo, Infinity);
    for (const [root, kept] of this.#kept) if (kept.repo === repo) this.#kept.delete(root);
    const root = this.openRepos.find((entry) => entry.repo === repo)?.root;
    this.openRepos = this.openRepos.filter((entry) => entry.repo !== repo);
    if (root) session.closeTab(root);
  }

  /** The panels let `repo` go; the open that was to replace it keeps its outcome. */
  release(repo: RepoId): void {
    if (this.current?.repo !== repo) return;
    this.#left();
    this.phase = this.phase.kind === "failed" ? { ...this.phase, repo: null } : { kind: "closed" };
  }

  async closeOne(repo: RepoId, replaced = false): Promise<CogitError | null> {
    trace("close", `asked to close repository ${repo}`);
    if (!replaced && this.current?.repo === repo) this.close();
    this.retire(repo);
    // The close answers with the list that is left: a second call for it was one more
    // round trip, and one more frame, after the panels had already settled.
    const asked = ++this.#listed;
    try {
      const left = await closeRepository(repo);
      trace("close", `backend released repository ${repo}, ${left.length} left open`);
      this.#closing.set(repo, this.#listed);
      this.#takeList(asked, left);
      return null;
    } catch (err) {
      this.#closing.delete(repo);
      trace("close", `backend refused to close ${repo}: ${String(err)}`);
      await this.refreshList();
      return toCogitError(err);
    }
  }

  close(): void {
    this.#ticket += 1;
    this.#left();
    this.#disarm();
    this.phase = { kind: "closed" };
  }
}

export const repository = new RepositoryStore();
