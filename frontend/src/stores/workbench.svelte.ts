import { forgeSetting, type Forge } from "$lib/pull-request";
import { repoRule } from "$lib/commit-prefix";
import { EVERYTHING } from "$lib/disk-change";
import { runDiskPass } from "$lib/disk-pass";
import { DiskPasses } from "$lib/disk-refresh";
import {
  commitTemplate,
  rebaseProgress,
  reportTiming,
  type ChangeKind,
  type RebaseProgress,
  type RepoChanged,
  type RepoId,
  type WorkingState,
} from "$lib/ipc";
import { repoSettings } from "$lib/ipc/remote-ops";
import { runMutation, type MutationContext } from "$lib/mutation";
import type { PanelId } from "$lib/perspectives";
import { buildRefTree, defaultTagOrder, visibleTips, type RefNode, type RefTreeInput } from "$lib/ref-nodes";
import { keptIfSameFields } from "$lib/same-data";
import { withTracked } from "$lib/selected-refs";
import { clear as freshen, mark as markStale } from "$lib/staleness";
import { measurer } from "$lib/timing";
import { trace } from "$lib/trace";
import { workingTreeFiles } from "$lib/window-layout";
import { commit } from "$stores/commit.svelte";
import { commitReach } from "$stores/commit-reach.svelte";
import { conflicts } from "$stores/conflicts.svelte";
import { diff } from "$stores/diff.svelte";
import { errors } from "$stores/errors.svelte";
import { flow } from "$stores/flow.svelte";
import { graph } from "$stores/graph.svelte";
import { hooks } from "$stores/hooks.svelte";
import { issueLinks } from "$stores/issue-links.svelte";
import { layout } from "$stores/layout.svelte";
import { network } from "$stores/network.svelte";
import { output } from "$stores/output.svelte";
import { recovery } from "$stores/recovery.svelte";
import { refs } from "$stores/refs.svelte";
import { repoPulse } from "$stores/repo-pulse.svelte";
import { repository } from "$stores/repository.svelte";
import { safety } from "$stores/safety.svelte";
import { settings } from "$stores/settings.svelte";
import { stashes } from "$stores/stashes.svelte";
import { submodules } from "$stores/submodules.svelte";
import { worktree } from "$stores/worktree.svelte";
import { worktrees } from "$stores/worktrees.svelte";

// The watcher is the only way Cogit learns about work done in a terminal alongside it.
// One `git commit` arrives as four events, so they are collected and answered once, and
// never while the answer to the last burst is still reading.
const SETTLE_MS = 120;
// A stream that never pauses for SETTLE_MS is still answered this often.
const MAX_WAIT_MS = 1_000;

const NO_RULE: ReturnType<typeof repoRule> = { pattern: null, template: null };

const measure = measurer((label, ms, detail) => void reportTiming(label, ms, detail));

/** The main window's panels as one: what is read again, and in which order, after a change.
    It drives the stores; no store may import it. */
class Workbench {
  /** Panels a disk event has outdated; cleared as each reload lands. */
  stale = $state.raw<ReadonlySet<PanelId>>(new Set());
  progress = $state.raw<RebaseProgress | null>(null);
  template = $state<string | null>(null);
  /** Repository ▸ Settings' own commit prefix rule, over Preferences' (F-943). */
  prefixOverride = $state.raw(NO_RULE);
  hostingOverride = $state<Forge | null>(null);

  readonly onWorkingTree = $derived(
    repository.current != null && workingTreeFiles(layout.activeLayout, commit.oid),
  );

  #refTreeBefore: Omit<RefTreeInput, "collapsed" | "filter"> | null = null;
  readonly #refTreeData = $derived.by(() => {
    const repo = repository.current;
    return (this.#refTreeBefore = keptIfSameFields(this.#refTreeBefore, {
      head: repo?.head,
      branches: repo?.branches ?? [],
      tags: repo?.tags ?? [],
      stashes: stashes.entries,
      lost: recovery.lost,
      others: refs.others,
      showPseudoRefs: settings.current.refsShowPseudoRefs,
      remoteUrls: refs.urls,
      remotes: network.remotes,
      tagSeparator: repo?.tagGroupSeparator,
    }));
  });
  readonly #treeTags = $derived(this.#refTreeData.tags);
  readonly #tagSeparator = $derived(this.#refTreeData.tagSeparator);
  readonly #defaultTags = $derived(defaultTagOrder(this.#treeTags, this.#tagSeparator));
  readonly refTreeBase = $derived({ ...this.#refTreeData, defaultTags: this.#defaultTags });

  readonly #mutation: MutationContext = {
    repo: () => repository.current?.repo ?? null,
    epoch: () => repository.epoch,
    report: (err) => errors.report(err, "Could not change the working tree"),
    loadWorktree: (id) => worktree.load(id, true),
    after: (paths, state, refsMoved) => this.afterMutation(paths, state, true, undefined, refsMoved),
  };

  readonly #diskPasses = new DiskPasses(
    SETTLE_MS,
    MAX_WAIT_MS,
    (kinds, arrived) => this.#applyDiskChanges(kinds, arrived),
    (err) => errors.report(err, "Could not refresh after a change on disk"),
  );

  constructor() {
    diff.useMutation(this.#mutation);
    repository.onLeave(() => {
      this.stale = new Set();
      // The Commit box seeds an empty draft from it, under the next repository's key.
      this.template = null;
      this.prefixOverride = NO_RULE;
      this.hostingOverride = null;
      issueLinks.clear();
    });
  }

  /** Refreshed with the rest of the state after every mutation, so the stack follows
      Continue and Abort; a reactive version fired on each loading toggle. */
  async refreshProgress(): Promise<void> {
    const id = repository.current?.repo;
    const epoch = repository.epoch;
    const found = id ? await rebaseProgress(id).catch(() => null) : null;
    if (repository.epoch === epoch) this.progress = found;
  }

  /** See `runMutation`; `readsBack` for a worktree-store write that reads the list itself. */
  async mutate(
    step: (repo: RepoId) => Promise<unknown>,
    paths: string[] = [],
    readsBack = false,
    repo?: RepoId,
  ): Promise<boolean> {
    return runMutation(this.#mutation, step, paths, readsBack, repo);
  }

  /** `mutate` for a change of the index or of an ignore file alone. Not Discard: its backup
      commit is one of the Lost Commits. */
  async mutateIndex(step: (repo: RepoId) => Promise<unknown>, paths: string[], readsBack = false): Promise<boolean> {
    return runMutation(this.#mutation, step, paths, readsBack, undefined, false);
  }

  /** For a change `mutate` did not make: resolving a conflict, an Undo from the journal,
      a submodule update. `afterMutation` leaves the working tree to its callers, and the
      watcher is quiet right after our own writes, so the file list would stay as it was. */
  async afterWorkingTreeChange(paths: string[] = []): Promise<void> {
    const id = repository.current?.repo;
    const state = id ? await worktree.load(id, true) : null;
    await this.afterMutation(paths, state);
  }

  /** `state`: the counters from a file-list read made just before, so one walk serves both.
      `before`: what the lost commits wait for besides this refresh — the graph, on open. */
  async afterMutation(
    paths: string[] = [],
    state: WorkingState | null = null,
    rereadDiff = true,
    before: Promise<unknown> = Promise.resolve(),
    refsMoved = true,
    activation?: ReturnType<typeof submodules.own>,
  ): Promise<void> {
    void diff.afterWrite(paths, rereadDiff);
    const id = repository.current?.repo;
    const epoch = repository.epoch;
    const conflicted = state && id ? repository.applyState(id, state) : await repository.refreshStatus();
    // Another repository took the panels during a slow status read: the reads below would
    // start after its own and, being newer, put this one's stashes and remotes in its place.
    if (repository.epoch !== epoch) return;
    // One store that cannot read must not cancel the others, nor the diff and the graph
    // after them.
    const settled = await Promise.allSettled([
      id && refsMoved ? stashes.refresh(id) : Promise.resolve(),
      id && refsMoved ? network.refresh(id) : Promise.resolve(),
      // A checkout anywhere, in Branches or a terminal, moves which flow branch HEAD is on.
      id && refsMoved ? flow.refresh(id) : Promise.resolve(),
      submodules.refresh(activation),
      id ? conflicts.refresh(id, conflicted ?? undefined) : Promise.resolve(),
      output.refreshProblems(),
      safety.refresh(),
      this.refreshProgress(),
      this.#loadTemplate(),
      output.open ? output.refresh() : Promise.resolve(),
    ]);
    const failed = settled.find((result) => result.status === "rejected");
    if (failed) errors.report(failed.reason, "Could not refresh after a change");
    // Last and not waited for: the first scan of a repository's objects can take seconds
    // on a cold disk and competes for the same cores, while nothing an open or a mutation
    // finishes needs the lost commits (R-731).
    if (id && refsMoved) {
      void before
        .catch(() => undefined)
        .then(() => recovery.refresh(id))
        .catch((err) => errors.report(err, "Could not read the lost commits"));
    }
  }

  onDiskChange(change: RepoChanged): void {
    if (change.kind === "refs") {
      const moved = repository.openRepos.find((entry) => entry.repo.valueOf() === change.repo.valueOf());
      if (moved) repoPulse.refsMoved(moved.root);
    }
    const id = repository.current?.repo;
    if (!id || id.valueOf() !== change.repo.valueOf()) {
      const left = repository.openRepos.find((entry) => entry.repo.valueOf() === change.repo.valueOf());
      if (left) repoPulse.changed(left.root);
      return;
    }
    if (change.kind !== "hooks") this.stale = markStale(this.stale, change.kind);
    this.#diskPasses.add(change.kind);
  }

  /** F5, or an agent that was away: as if everything on disk had changed. */
  refreshAll(): void {
    for (const kind of EVERYTHING) this.#diskPasses.add(kind);
  }

  async #applyDiskChanges(kinds: ReadonlySet<ChangeKind>, arrived: () => ReadonlySet<ChangeKind>): Promise<void> {
    await runDiskPass(
      {
        repo: () => repository.current?.repo ?? null,
        epoch: () => repository.epoch,
        workingFiles: () => this.onWorkingTree,
        refreshRefs: () => repository.refreshRefs(),
        resetProtection: () => commitReach.forget(),
        hooksOpen: () => hooks.open,
        refreshHooks: (id) => void hooks.refresh(id),
        loadWorktree: (id) => worktree.load(id, true),
        refreshWorktrees: (id) => void worktrees.refresh(id),
        // `refreshDiff` follows and reads the diff itself.
        afterMutation: (state, refsMoved) => this.afterMutation([], state, false, Promise.resolve(), refsMoved),
        refreshDiff: () => diff.refreshFromDisk(),
        reselectCommit: (id) => {
          if (commit.oid) void commit.select(id, commit.oid);
        },
        loadGraph: (id) => graph.load(id, graph.query),
        // What changed again while the pass read stays marked for the pass after it.
        freshened: (panels) => (this.stale = freshen(this.stale, panels, arrived())),
        report: (line) => trace("disk", line),
      },
      kinds,
    );
  }

  /** The Commit window committed: what this window's own commit reloads, but the message.
      The file list too: here no `worktree.commit` read it back, so it kept the staged files. */
  async afterCommitElsewhere(id: RepoId): Promise<void> {
    commitReach.forget();
    diff.clear();
    await repository.refreshRefs();
    await this.afterWorkingTreeChange();
    void graph.load(id, graph.query);
  }

  /** A fetch moves only remote-tracking refs: the refs and the graph are read again, the
      selected commit and the open diff stay. Which commits are published may have changed. */
  async afterFetch(worked: RepoId): Promise<void> {
    const id = repository.current?.repo;
    if (!id || worked !== id) return;
    const epoch = repository.epoch;
    commitReach.forget();
    await repository.refreshRefs();
    if (repository.epoch !== epoch) return;
    await this.afterMutation();
    if (repository.epoch !== epoch) return;
    void graph.load(id, graph.query);
  }

  /** `worked` is the repository the change was made in; once the panels show another,
      reloading them would clear that one's selection and diff for nothing. */
  async afterRefChange(worked: RepoId): Promise<void> {
    const id = repository.current?.repo;
    if (!id || worked !== id) return;
    const epoch = repository.epoch;
    commitReach.forget();
    commit.clear();
    diff.clear();
    await repository.refreshRefs();
    if (repository.epoch !== epoch) return;
    void graph.load(id, graph.query);
    const state = await worktree.load(id, true);
    if (repository.epoch !== epoch) return;
    await this.afterMutation([], state);
  }

  /** The whole Branches tree, neither filtered nor folded. */
  refNodes(): RefNode[] {
    return buildRefTree({ ...this.refTreeBase, collapsed: new Set(), filter: "" });
  }

  tickedTips(): string[] {
    const ticked = settings.current.graphIncludeTracked
      ? withTracked(refs.visible, repository.current?.branches ?? [])
      : refs.visible;
    return visibleTips(this.refNodes(), ticked);
  }

  /** Ticking a box changes which tips the walk starts from, so the graph is rebuilt.
      The ticks live on the graph store, so a later search keeps them. */
  async reloadGraph(): Promise<void> {
    const id = repository.current?.repo;
    if (!id) return;
    const watch = measure("reload-graph");
    graph.visibleRefs = this.tickedTips();
    await graph.load(id, graph.query);
    watch.stop(`${graph.walkedTotal} commits`);
  }

  /** Read on opening a repository and after its settings are saved, not on every refresh:
      it runs `git config` twice. */
  async loadPrefixRule(): Promise<void> {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    const read = await repoSettings(id).catch(() => null);
    if (repository.epoch === epoch) {
      this.prefixOverride = repoRule(read ?? []);
      this.hostingOverride = forgeSetting(read ?? []);
    }
    await issueLinks.load(id);
  }

  /** Seeds an empty draft from `commit.template`, the way `git commit` would. */
  async #loadTemplate(): Promise<void> {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    const found = (await commitTemplate(id).catch(() => null)) ?? null;
    if (repository.epoch === epoch) this.template = found;
  }
}

export const workbench = new Workbench();
