import { tick } from "svelte";
import { repoRule } from "$lib/commit-prefix";
import { EVERYTHING } from "$lib/disk-change";
import { runDiskPass } from "$lib/disk-pass";
import { DiskPasses } from "$lib/disk-refresh";
import {
  commitTemplate,
  listSubmodules,
  openRepository,
  openSubmodule,
  openWorktree,
  rebaseProgress,
  reportTiming,
  updateSubmodule,
  type ChangeKind,
  type GitError,
  type RebaseProgress,
  type RepoChanged,
  type RepoId,
  type RepoOverview,
  type RepoSummary,
  type WorkingState,
  type WorktreeEntry,
} from "$lib/ipc";
import { applyPatch, type PatchMode } from "$lib/ipc/patches";
import { repoSettings } from "$lib/ipc/remote-ops";
import { ModuleInitialiser, moduleClick } from "$lib/module-init";
import { findModuleRow } from "$lib/module-open";
import { moduleRoot, type ModuleRow } from "$lib/module-tree";
import { runMutation, type MutationContext } from "$lib/mutation";
import type { PanelId } from "$lib/perspectives";
import { forgeSetting, type Forge } from "$lib/pull-request";
import { parseQuery } from "$lib/query";
import { buildRefTree, defaultTagOrder, visibleTips, type RefNode, type RefTreeInput } from "$lib/ref-nodes";
import { closeStep, holdsPanels, reopenClick, repoClick, type RepoClickState } from "$lib/repo-click";
import { cycleTab, neighborAfterClose, tabsToClose } from "$lib/repository-tabs";
import { stoppedHalfWay } from "$lib/repo-state";
import { keptIfSameFields, sameGraphRefs } from "$lib/same-data";
import { withTracked } from "$lib/selected-refs";
import { clear as freshen, mark as markStale } from "$lib/staleness";
import { measurer } from "$lib/timing";
import { timed, trace } from "$lib/trace";
import { workingTreeFiles } from "$lib/window-layout";
import { commit } from "$stores/commit.svelte";
import { commitReach } from "$stores/commit-reach.svelte";
import { commitTree } from "$stores/commit-tree.svelte";
import { compareView } from "$stores/compare-view.svelte";
import { confirmation } from "$stores/confirm.svelte";
import { conflicts } from "$stores/conflicts.svelte";
import { diff } from "$stores/diff.svelte";
import { diffEdit } from "$stores/diff-edit.svelte";
import { errors } from "$stores/errors.svelte";
import { flow } from "$stores/flow.svelte";
import { graph } from "$stores/graph.svelte";
import { health } from "$stores/health.svelte";
import { hooks } from "$stores/hooks.svelte";
import { issueLinks } from "$stores/issue-links.svelte";
import { layout } from "$stores/layout.svelte";
import { moduleForest } from "$stores/module-forest.svelte";
import { moduleMemory } from "$stores/module-memory.svelte";
import { network } from "$stores/network.svelte";
import { output } from "$stores/output.svelte";
import { recovery } from "$stores/recovery.svelte";
import { refs } from "$stores/refs.svelte";
import { repoList } from "$stores/repo-list.svelte";
import { repoPulse } from "$stores/repo-pulse.svelte";
import { repository } from "$stores/repository.svelte";
import { safety } from "$stores/safety.svelte";
import { session } from "$stores/session.svelte";
import { settings } from "$stores/settings.svelte";
import { stashView } from "$stores/stash-view.svelte";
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

/** Never changes the repository unasked: the answer is a question (R-149). */
const askInitialize = (key: string) =>
  confirmation.ask({
    title: "Submodule is not initialized",
    message: `Submodule ${key} is not initialized. Initialize and check it out now?`,
    confirm: "Initialize",
  });

/** A row of Repositories, as Close takes it. */
export type ListedTarget =
  | { kind: "repository"; root: string; overview: RepoOverview | null }
  | { kind: "submodule"; root: string };

/** The main window's panels as one: what goes with the repository left, what is read again and in
    which order, on every open and after every change.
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

  /** The tab of the panels: a submodule or worktree on screen stands under its listed repository. */
  readonly activeTabRoot = $derived(
    worktrees.ownerRoot ?? (submodules.open !== null ? submodules.ownerRoot : null) ?? repository.current?.root ?? null,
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

  /** The submodule whose open is under way, by key: the clicks of a double-click. */
  #moduleOpening: string | null = null;
  /** The same for a submodule of a repository the panels do not own, by root and key. */
  #foreignOpening: string | null = null;

  readonly #initialiser = new ModuleInitialiser({
    owner: () => submodules.owner,
    ask: askInitialize,
    update: async (key) => {
      const row = submodules.rows.find((entry) => entry.key === key);
      if (row) await this.refreshSubmodule(row);
    },
  });

  constructor() {
    diff.useMutation(this.#mutation);
    repository.onLeave(() => {
      this.stale = new Set();
      this.progress = null;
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
  async mutateIndex(
    step: (repo: RepoId) => Promise<unknown>,
    paths: string[],
    readsBack = false,
    repo?: RepoId,
  ): Promise<boolean> {
    return runMutation(this.#mutation, step, paths, readsBack, repo, false);
  }

  /** True also when git stopped half way, on conflicts or a paused `am`: the patch is in
      the repository then. */
  async applyPatch(id: RepoId, text: string, mode: PatchMode): Promise<boolean> {
    const before = repository.current;
    const apply = () => applyPatch(id, text, mode);
    const done = mode === "mailbox" ? await this.#commitPatches(id, apply) : await this.mutate(apply, [], false, id);
    return done || stoppedHalfWay(before, repository.current);
  }

  async #commitPatches(id: RepoId, apply: () => Promise<unknown>): Promise<boolean> {
    try {
      await apply();
      return true;
    } catch (err) {
      errors.report(err, "Could not apply the patches");
      return false;
    } finally {
      await this.afterRefChange(id);
    }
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
        .then(() => (repository.epoch === epoch ? recovery.refresh(id) : undefined))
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
    if (kinds.has("config")) commitReach.forget();
    await runDiskPass(
      {
        repo: () => repository.current?.repo ?? null,
        epoch: () => repository.epoch,
        workingFiles: () => this.onWorkingTree,
        refreshRefs: () => repository.refreshRefs(),
        hooksOpen: () => hooks.open,
        refreshHooks: (id) => void hooks.refresh(id),
        loadWorktree: (id) => worktree.load(id, true),
        // Not paced for F5, which asks for everything.
        refreshWorktrees: (id) => void worktrees.refresh(id, kinds.size < EVERYTHING.length),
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

  /** `state` from `worktree.commit`, which read the file list back. Without it the Commit
      window committed, and the list here still holds the staged files. */
  async afterCommit(id: RepoId, state?: WorkingState | null): Promise<void> {
    const epoch = repository.epoch;
    diff.clear();
    // Side by side: after the refs, the counters the commit answered with would replace newer
    // ones, or those of another repository.
    await Promise.all([
      repository.refreshRefs(),
      state === undefined ? this.afterWorkingTreeChange() : this.afterMutation([], state),
    ]);
    if (repository.epoch !== epoch) return;
    void graph.load(id, graph.query);
  }

  /** A fetch moves only remote-tracking refs: the refs and the graph are read again, the
      selected commit and the open diff stay. Which commits are published may have changed. */
  async afterFetch(worked: RepoId): Promise<void> {
    const id = repository.current?.repo;
    if (!id || worked !== id) return;
    const epoch = repository.epoch;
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
    if (repository.epoch !== epoch) return;
    this.prefixOverride = repoRule(read ?? []);
    this.hostingOverride = forgeSetting(read ?? []);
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

  async leaveEditors(): Promise<boolean> {
    const epoch = repository.epoch;
    const id = repository.current?.repo;
    const current = () => epoch === repository.epoch && id === repository.current?.repo;
    if (diffEdit.active && (!(await diffEdit.leave()) || !current())) return false;
    if (conflicts.path && !(await conflicts.leave())) return false;
    return current() && !diffEdit.active && !conflicts.path;
  }

  /** Clearing everything the old repository put on screen — except the submodule tree,
      which belongs to the repository in the list and outlives the panels (R-129). */
  #forgetPanelsKeepingTheTree(keepWorktrees = false) {
    commit.clear();
    commitTree.clear();
    diff.clear();
    worktree.clear();
    stashes.clear();
    network.clear();
    recovery.clear();
    conflicts.clear();
    stashView.clear();
    flow.clear();
    if (!keepWorktrees) worktrees.clear();
    refs.clear();
    compareView.clear();
    // A path or author filter names the last repository's history, not the next one's.
    graph.query = parseQuery("");
  }

  #forgetPanels() {
    this.#forgetPanelsKeepingTheTree();
    submodules.clear();
  }

  /** What every open starts once `opened` has the panels, whichever way it came. Returns its
      first walk, for `afterMutation`: the lost commits wait for it (R-731). */
  #arrive(opened: RepoSummary): Promise<void> {
    // Before the walk, which starts from the branches ticked in this repository.
    refs.adopt(opened.root, this.refNodes());
    const graphShown = this.reloadGraph();
    void refs.loadUrls(opened.repo);
    void worktrees.refresh(opened.repo);
    return graphShown;
  }

  /** The root of the repository now on screen, or null when this open lost to a newer
      one or failed. */
  async activate(root: string): Promise<string | null> {
    const existing = repository.openRepos.find((entry) => entry.root === root);
    if (existing) return this.selectRepository(existing);
    return this.#openInPanels(root);
  }

  async #openInPanels(root: string): Promise<string | null> {
    const story = `open:${root}`;
    trace(story, "activate: panels cleared");
    if (!(await this.leaveEditors())) return null;
    const shownBefore = repository.current?.repo;
    this.#forgetPanels();
    worktrees.ownerRoot = null;
    const watch = measure("open-repository");
    const wasOpen = new Set(repository.openRepos.map((entry) => entry.root));
    if (!(await repository.open(root))) {
      trace(story, "activate: overtaken by a newer open, leaving the panels to it");
      return null;
    }
    const opened = repository.current;
    trace(story, `activate: repository.current is ${opened ? opened.name : "null"}`);
    if (opened) {
      // One opened anew shows its submodules (R-546).
      if (!wasOpen.has(opened.root)) moduleMemory.opened(opened.root);
      const activation = submodules.own(opened.repo, opened.root);
      this.#checkHealth(opened);
      session.setActive(opened.root);
      session.opened(opened.root);
      const graphShown = timed(story, "graph", () => this.#arrive(opened));
      await tick();
      const files = worktree.load(opened.repo);
      await Promise.all([
        timed(story, "repository list", () => repository.refreshList()),
        timed(story, "everything else", async () => this.afterMutation([], await files, true, graphShown, true, activation)),
      ]);
      trace(story, "activate: done");
    } else {
      trace(story, "activate: nothing opened, graph cleared");
      graph.clear();
    }
    watch.stop(`${repository.current?.branches.length ?? 0} refs`);
    const shownNow = repository.current?.repo;
    if (shownNow !== undefined && shownNow === shownBefore && this.onWorkingTree) void worktree.load(shownNow, true);
    // A failed open leaves the previous repository on screen.
    return repository.error ? null : (repository.current?.root ?? null);
  }

  /** What the panels show, as a row of Repositories sees it. */
  #panelsNow(): RepoClickState {
    const phase = repository.phase;
    return {
      shown: repository.current?.repo ?? null,
      opening: phase.kind === "opening" ? phase.root : null,
      moduleOwner: submodules.open !== null ? submodules.owner : null,
      worktreeOwner: worktrees.ownerRoot,
    };
  }

  /** A click in the Repositories list (#50): the one on screen reloads nothing, the owner
      of the submodule or worktree on screen comes back from what was kept, keeping its
      submodule tree, and only another repository goes through a full open. */
  async selectRepository(entry: RepoOverview): Promise<string | null> {
    const step = repoClick(entry, { ...this.#panelsNow(), kept: repository.kept(entry.root) });
    trace(`open:${entry.root}`, `repository click: ${step}`);
    if (step === "open") return this.#openInPanels(entry.root);
    else if (step === "return") await this.#comeBack(entry.root);
    return repository.current?.root === entry.root ? entry.root : null;
  }

  /** A closed row of Repositories: opened once, however many clicks arrive meanwhile. */
  reopen(root: string) {
    const phase = repository.phase;
    if (reopenClick(root, phase.kind === "opening" ? phase.root : null) === "open") void this.activate(root);
  }

  #checkHealth({ repo, root, name }: Pick<RepoSummary, "repo" | "root" | "name">) {
    void health.check(repo, root, name).catch(err => errors.report(err, "Could not check repository health"));
  }

  async #comeBack(root: string) {
    if (!(await this.leaveEditors())) return;
    const story = `open:${root}`;
    const ownTree = submodules.ownerRoot === root;
    if (ownTree) this.#forgetPanelsKeepingTheTree();
    else this.#forgetPanels();
    worktrees.ownerRoot = null;
    submodules.open = null;
    const watch = measure("switch-repository");
    if (!repository.switchTo(root)) {
      trace(story, "switch: nothing kept, opening");
      await this.#openInPanels(root);
      return;
    }
    const opened = repository.current;
    if (!opened) return;
    worktree.restore(opened.repo);
    const epoch = repository.epoch;
    trace(story, "switch: showing what was kept, checking it");
    const activation = ownTree ? undefined : submodules.own(opened.repo, opened.root);
    this.#checkHealth(opened);
    session.setActive(opened.root);
    session.opened(opened.root);
    await repository.check(async () => {
      const graphShown = this.#arrive(opened);
      await tick();
      const files = worktree.load(opened.repo);
      await repository.refreshRefs();
      if (repository.epoch !== epoch) return;
      const now = repository.current;
      if (now && !sameGraphRefs(opened, now)) void this.reloadGraph();
      const state = await files;
      if (repository.epoch !== epoch) return;
      await this.afterMutation([], state, true, graphShown, true, activation);
    });
    watch.stop(`${repository.current?.branches.length ?? 0} refs`);
    trace(story, "switch: done");
  }

  /** Like a submodule: the panels switch to it, the Repositories tree stays (R-184). */
  async openWorktreeRow(entry: WorktreeEntry, owner = worktrees.repo) {
    const listed = repository.current?.root ?? null;
    if (!owner || entry.missing || entry.isCurrent) return;
    const epoch = repository.epoch;
    let opened;
    try {
      opened = await openWorktree(owner, entry.path);
    } catch (err) {
      errors.report(err, "Could not open the worktree");
      return;
    }
    if (repository.epoch !== epoch) return;
    const ownerRoot = worktrees.ownerRoot ?? listed;
    const same = (a: string, b: string | null) =>
      b !== null && a.replaceAll("\\", "/") === b.replaceAll("\\", "/");
    if (!(await this.leaveEditors())) return;
    this.#forgetPanelsKeepingTheTree(true);
    worktrees.ownerRoot = same(opened.root, ownerRoot) ? null : ownerRoot;
    worktrees.selected = entry.path;
    repository.keep();
    repository.adopt(opened);
    this.#checkHealth(opened);
    await this.afterMutation([], null, true, this.#arrive(opened));
  }

  /** Opens a submodule in the panels without listing it as a repository of its own
      (doc/12-risks.md, R-109). The tree keeps showing it where it is, and the tree is
      the one thing not forgotten, because it is what the click came from. */
  async openModule(row: ModuleRow, foreign: RepoSummary | null = null) {
    const epoch = repository.epoch;
    const offer = async () => {
      if (!foreign) return this.#offerInitialise(row.key);
      if (await askInitialize(row.key) && repository.epoch === epoch) await this.updateForeignModule(foreign.root, row, true);
    };
    const step = moduleClick(row.module.state, {
      key: row.key,
      // A worktree of the submodule opened from Worktrees leaves `open` as it was.
      shown: !foreign && worktrees.ownerRoot === null ? submodules.open : null,
      opening: foreign ? null : this.#moduleOpening,
    });
    if (step === "offer") {
      await offer();
      return;
    }
    if (step === "stay") return;
    this.#moduleOpening = row.key;
    try {
      const opened = await this.openedModule(row.key, foreign?.repo ?? submodules.owner, offer);
      // Clicked somewhere else meanwhile: taking the submodule now would overtake that.
      if (!opened || repository.epoch !== epoch) return;
      await submodules.enter(foreign, row.key, () => this.leaveEditors(), async () => {
        if (foreign) repository.keep(foreign);

        // Everything except the tree: it belongs to the repository in the list, and the click
        // came from it (doc/12-risks.md, R-129).
        this.#forgetPanelsKeepingTheTree();
        worktrees.ownerRoot = null;
        if (submodules.ownerRoot !== null) moduleMemory.openModule(moduleRoot(submodules.ownerRoot, row.key));
        repository.keep();
        repository.adopt(opened);
        if (health.checkedRepo !== submodules.owner) {
          const owner = repository.openRepos.find(entry => entry.repo === submodules.owner);
          this.#checkHealth(owner ?? opened);
        }
        await this.afterMutation([], null, true, this.#arrive(opened));
      });
    } finally {
      if (this.#moduleOpening === row.key) this.#moduleOpening = null;
    }
  }

  /** A submodule of a listed repository the panels do not own, open or closed (R-352): the
      repository is opened without taking the panels, its tree becomes the full one, and
      the submodule takes the panels. Clicking the repository afterwards comes back to it. */
  async openForeignModule(root: string, row: ModuleRow) {
    const target = `${root}\n${row.key}`;
    if (this.#foreignOpening === target) return;
    this.#foreignOpening = target;
    try {
      const epoch = repository.epoch;
      let owner: RepoSummary;
      try {
        owner = await openRepository(root);
      } catch (err) {
        errors.report(err, "Could not open the repository");
        return;
      }
      if (repository.epoch !== epoch) return;
      repository.list(owner);
      await this.openModule(row, owner);
      void repository.refreshList();
    } finally {
      if (this.#foreignOpening === target) this.#foreignOpening = null;
    }
  }

  /** The submodule at `path` of the repository the panels show, opened in them. */
  async openModuleAt(path: string) {
    const owner = submodules.owner;
    if (owner === null) return;
    const row = await findModuleRow(submodules.children, submodules.open, path, (parent) =>
      listSubmodules(owner, parent),
    ).catch((err) => {
      errors.report(err, "Could not open the submodule");
      return null;
    });
    if (row) await this.openModule(row);
  }

  /** The repository behind a node of the submodule tree, opened but not listed. The key
      is from the tree's owner, not from whichever submodule the panels show: that mix-up
      is what made every submodule after the first one fail (R-149). */
  async openedModule(key: string, owner = submodules.owner, offer = () => this.#offerInitialise(key)) {
    if (!owner) return null;
    try {
      return await openSubmodule(owner, key);
    } catch (err) {
      const detail = (err as { detail?: GitError }).detail;
      if (detail?.kind === "moduleUnavailable" && detail.data.reason === "notInitialised") {
        await offer();
        return null;
      }
      errors.report(err, "Could not open the submodule");
      return null;
    }
  }

  #offerInitialise(key: string) {
    if (!submodules.rows.some((entry) => entry.key === key)) return Promise.resolve();
    return this.#initialiser.offer(key);
  }

  async refreshSubmodule(row: ModuleRow) {
    const init = row.module.state === "notInitialised";
    // A nested module is updated by the repository that owns it, which is the submodule
    // above it in the tree, not the one at the top.
    const owner =
      row.parent === "" ? submodules.owner : ((await this.openedModule(row.parent))?.repo ?? null);
    if (!owner) return;
    await submodules.update(owner, row.path, init).catch((err) => errors.report(err, "Could not update the submodule"));
    await this.afterWorkingTreeChange();
  }

  /** Update of a submodule in the light tree of a repository the panels do not own: its
      repository opens into the list, the panels and the tree they own stay as they are. */
  async updateForeignModule(top: string, row: ModuleRow, init: boolean) {
    try {
      const owner = await openRepository(top);
      // A nested module is updated by the submodule above it.
      const parent = row.parent === "" ? owner.repo : (await openSubmodule(owner.repo, row.parent)).repo;
      await updateSubmodule(parent, row.path, init);
    } catch (err) {
      errors.report(err, "Could not update the submodule");
    }
    moduleForest.forget(top);
    void repository.refreshList().catch((err) => errors.report(err, "Could not read the repository list"));
  }

  #isActive(overview: RepoOverview | null): boolean {
    return overview !== null && repository.current?.repo.valueOf() === overview.repo.valueOf();
  }

  async #backToModuleOwner() {
    const owner = repository.openRepos.find((entry) => entry.root === submodules.ownerRoot);
    if (owner) await this.selectRepository(owner);
  }

  /** Its submodules close with it: their background reads stop until one is opened again. */
  #closeModulesOf(root: string) {
    for (const each of moduleMemory.openModules) if (each.startsWith(`${root}/`)) repoPulse.forget(each);
    moduleMemory.closeModulesUnder(root);
  }

  /** The row stays in the list, closed; Remove is what takes it out. A submodule closes
      back to the repository it belongs to. */
  async closeListed(target: ListedTarget): Promise<boolean> {
    if (target.kind === "submodule") {
      if (!(await this.leaveEditors())) return false;
      moduleMemory.closeModule(target.root);
      repoPulse.forget(target.root);
      await this.#backToModuleOwner();
      return true;
    }
    const { overview } = target;
    if (!overview) return false;
    const wasActive = holdsPanels(overview, this.#panelsNow());
    if (wasActive && (!(await this.leaveEditors()) || !holdsPanels(overview, this.#panelsNow()))) return false;
    if (!repository.openRepos.some((item) => item.repo === overview.repo && item.root === overview.root)) return false;
    repoList.closed(target.root);
    moduleMemory.setOpen(target.root, false);
    this.#closeModulesOf(target.root);
    const neighbor = neighborAfterClose(session.repositories, target.root);
    if (wasActive && neighbor) return this.#closeFor(neighbor, overview);
    if (wasActive) {
      commit.clear();
      diff.clear();
      health.clear();
    }
    // Its submodule or worktree on screen goes with it: left there, the panels and the
    // submodule tree went on sending commands to the closed repository.
    if (wasActive && !this.#isActive(overview)) {
      this.#forgetPanels();
      worktrees.ownerRoot = null;
      repository.close();
    }
    // In the frame the other panels empty in, not a round trip after them.
    if (wasActive) graph.clear();
    const failure = await repository.closeOne(overview.repo);
    if (failure) {
      errors.report(failure, "Could not close the repository");
      if (wasActive && repository.phase.kind === "closed" && repository.openRepos.some((entry) => entry.root === target.root)) {
        await this.activate(target.root);
      }
      return false;
    }
    return true;
  }

  /** Closes the repository on screen as a switch to the tab beside it: emptied first, the
      toolbar, the graph and the tabs all flashed on the way. */
  async #closeFor(neighbor: string, closed: RepoOverview): Promise<boolean> {
    const shown = repository.current?.repo;
    repository.retire(closed.repo);
    const [failure] = await Promise.all([repository.closeOne(closed.repo, true), this.activate(neighbor)]);
    // The neighbor did not open: nothing of the closed one may stay under the error.
    if (shown !== undefined && repository.current?.repo === shown) {
      this.#forgetPanels();
      health.clear();
      graph.clear();
      repository.release(shown);
    }
    if (!failure) return true;
    errors.report(failure, "Could not close the repository");
    return false;
  }

  selectTab(root: string) {
    const phase = repository.phase;
    if (phase.kind !== "opening" || phase.root !== root) {
      void this.activate(root).catch((err) => errors.report(err, "Could not switch repositories"));
    }
  }

  cycleRepositoryTab(direction: 1 | -1) {
    const phase = repository.phase;
    const current = phase.kind === "opening" ? phase.root : this.activeTabRoot;
    const root = cycleTab(session.repositories, current, direction);
    if (root) this.selectTab(root);
  }

  async closeTabs(root: string, scope: "this" | "others" | "right") {
    const targets = tabsToClose(session.repositories, root, scope);
    const active = this.activeTabRoot;
    const order = targets.filter((item) => item !== active);
    if (active && targets.includes(active)) order.push(active);
    try {
      for (const item of order) {
        if (!session.repositories.includes(item)) continue;
        if (repository.current?.root === item && !repository.openRepos.some((entry) => entry.root === item)) {
          await repository.refreshList();
        }
        const entry = repository.openRepos.find((candidate) => candidate.root === item);
        if (entry) {
          if (!(await this.closeListed({ kind: "repository", root: item, overview: entry }))) return;
        } else if (!(repository.phase.kind === "opening" && repository.phase.root === item)) session.closeTab(item);
      }
    } catch (err) {
      errors.report(err, "Could not close the repository");
    }
  }

  /** Ctrl+W: Close Repository of the row the panels show, which its menu names with the
      same chord (F-361). */
  async closeCurrent() {
    const step = closeStep(this.#panelsNow());
    if (step.kind === "worktree") {
      const owner = repository.openRepos.find((entry) => entry.root === step.owner);
      await (owner ? this.selectRepository(owner) : this.#comeBack(step.owner));
    } else if (step.kind === "module") {
      await this.#backToModuleOwner();
    } else if (step.kind === "repository") {
      const listed = repository.openRepos.find((entry) => entry.repo === step.repo);
      if (listed) {
        await this.closeListed({ kind: "repository", root: listed.root, overview: listed });
        return;
      }
      if (!(await this.leaveEditors()) || repository.current?.repo !== step.repo) return;
      commit.clear();
      diff.clear();
      health.clear();
      const failure = await repository.closeOne(step.repo);
      if (failure) errors.report(failure, "Could not close the repository");
    }
  }
}

export const workbench = new Workbench();
