import type { ChangeKind, RepoId, WorkingState } from "$lib/ipc";
import { planFor } from "$lib/disk-change";
import type { PanelId } from "$lib/perspectives";

export interface DiskPassContext {
  repo: () => RepoId | null;
  /** `repository.epoch`: a change of it means the panels show another repository now. */
  epoch: () => number;
  workingFiles: () => boolean;
  /** The refs and the state, read without going through `opening` (R-316). */
  refreshRefs: () => Promise<void>;
  hooksOpen: () => boolean;
  refreshHooks: (repo: RepoId) => void;
  loadWorktree: (repo: RepoId) => Promise<WorkingState | null>;
  refreshWorktrees: (repo: RepoId) => void;
  /** Everything hanging off a mutation; reads the status unless the file list just did. */
  afterMutation: (state: WorkingState | null, refsMoved: boolean) => Promise<void>;
  refreshDiff: () => Promise<void>;
  reselectCommit: (repo: RepoId) => void;
  loadGraph: (repo: RepoId) => Promise<void>;
  freshened: (panels: PanelId[]) => void;
  /** One line per pass: what started it and where its time went (R-1016). */
  report?: (line: string) => void;
  now?: () => number;
}

/** A faster pass answered a change on disk before anyone could notice, and is not written. */
const SLOW_PASS_MS = 200;

/** Steps in the order they ran, each with its milliseconds. */
class Steps {
  readonly #now: () => number;
  readonly #started: number;
  #at: number;
  #done: string[] = [];

  constructor(now: () => number) {
    this.#now = now;
    this.#started = now();
    this.#at = this.#started;
  }

  start(): void {
    this.#at = this.#now();
  }

  end(name: string): void {
    this.#done.push(`${name} ${Math.round(this.#now() - this.#at)}`);
    this.#at = this.#now();
  }

  total(): number {
    return Math.round(this.#now() - this.#started);
  }

  line(kinds: ReadonlySet<ChangeKind>, finished: boolean): string {
    const total = this.total();
    const what = [...kinds].join(",");
    const how = finished ? `in ${total}ms` : `left after ${total}ms`;
    return `disk pass ${what} ${how}: ${this.#done.join(", ")}`;
  }
}

/** One answer to a burst of watcher events. The refs are read without the repository going
    through `opening` (it would show «Opening repository…» and lock the banner buttons for
    somebody else's `git commit`), and the graph starts as soon as they are in, instead of
    waiting for the file list and the status (doc/12-risks.md, R-316). */
export async function runDiskPass(context: DiskPassContext, kinds: ReadonlySet<ChangeKind>): Promise<void> {
  const id = context.repo();
  const plan = planFor(kinds);
  if (!id) return;

  // A hook edited outside Cogit is only interesting while the panel is open.
  if (plan.hooks && context.hooksOpen()) context.refreshHooks(id);
  if (!plan.cascade) return;

  const steps = new Steps(context.now ?? (() => performance.now()));
  const finished = await cascade(context, id, kinds, plan, steps);
  if (!finished || steps.total() >= SLOW_PASS_MS) context.report?.(steps.line(kinds, finished));
}

async function cascade(
  context: DiskPassContext,
  id: RepoId,
  kinds: ReadonlySet<ChangeKind>,
  plan: ReturnType<typeof planFor>,
  steps: Steps,
): Promise<boolean> {
  const epoch = context.epoch();
  const left = () => context.epoch() !== epoch;

  let graphLoad: Promise<void> | undefined;
  if (plan.refs) {
    await context.refreshRefs();
    steps.end("refs");
    if (left()) return false;
    graphLoad = context.loadGraph(id);
  }
  context.freshened(["repositories", "refs"]);

  let state: WorkingState | null = null;
  if (plan.worktree && context.workingFiles()) {
    steps.start();
    const files = context.loadWorktree(id);
    context.refreshWorktrees(id);
    state = await files;
    steps.end("files");
    if (left()) return false;
    context.freshened(["files", "commit"]);
  } else {
    context.refreshWorktrees(id);
  }

  // The file list above carried the counters; without it `afterMutation` reads them.
  // `git stash` in a terminal moves only refs/stash: Stashes and Lost Commits read it too.
  steps.start();
  await context.afterMutation(state, plan.refs || kinds.has("config") || kinds.has("stash"));
  steps.end("after");
  if (left()) return false;
  context.freshened(["files", "commit"]);
  if (plan.worktree || plan.refs) {
    await context.refreshDiff();
    steps.end("diff");
  }
  if (left()) return false;
  context.freshened(["diff"]);

  if (plan.authors) {
    context.reselectCommit(id);
    graphLoad ??= context.loadGraph(id);
  }
  // What the graph still held the pass after everything else was in.
  steps.start();
  await graphLoad;
  steps.end("graph");
  context.freshened(["graph", "refs"]);
  return true;
}
