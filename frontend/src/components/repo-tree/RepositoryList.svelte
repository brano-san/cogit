<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import RepositoryMarks from "$components/repo-tree/RepositoryMarks.svelte";
  import Disclosure from "$components/common/Disclosure.svelte";
  import KindIcon, { type Kind } from "$components/common/KindIcon.svelte";
  import { EMPTY_SELECTION, markRow, type FileSelection } from "$lib/multi-select";
  import { registerSelectAll } from "$lib/select-all";
  import { MISSING_REPOSITORY } from "$lib/repo-labels";
  import { freshOverview, moduleSync, rowSync, type RowSync } from "$lib/repo-sync";
  import { repoPulse } from "$stores/repo-pulse.svelte";
  import { sparseTooltip } from "$lib/sparse";
  import { repoMenuRow } from "$stores/menu-row.svelte";
  import {
    conflictedTree,
    mayExpand,
    moduleHint,
    moduleRoot,
    moduleTooltip,
    pulsedRoots,
    splitModulePath,
    type ModuleRow,
  } from "$lib/module-tree";
  import { STATE_TAG_HINT, repoStateTag } from "$lib/repo-state";
  import { submodules } from "$stores/submodules.svelte";
  import { moduleForest } from "$stores/module-forest.svelte";
  import { moduleMemory } from "$stores/module-memory.svelte";
  import { BACKEND, UNGROUPED, backendRows, rowKey } from "$lib/repo-groups";
  import { NO_FILTER_FOLDS, shownFolds, toggleFilterFold } from "$lib/tree";
  import type { RepoOverview } from "$lib/ipc";
  import { folderName, listedRepos, type ListedRepo } from "$lib/repo-list";
  import { cloneWizard } from "$stores/clone.svelte";
  import { repoList } from "$stores/repo-list.svelte";
  import { repoGroups } from "$stores/repo-groups.svelte";
  import { repository } from "$stores/repository.svelte";
  import { worktrees } from "$stores/worktrees.svelte";
  import { pointerDrag } from "$lib/pointer-drag";
  import { rowStarts, striped } from "$lib/graph-geometry";
  import { containsFilter } from "$lib/filter-case";
  import { settings } from "$stores/settings.svelte";
  import { TypeAhead, groupKey, moveFocus, pressOf } from "$lib/list-keys";
  import { tick, untrack } from "svelte";
  import { probeRoots, rowAvailability } from "$lib/ssh-repositories";
  import { backendLabels } from "$lib/ipc/repo-rows";
  import { moduleTitle } from "$lib/module-tree";
  import { ON_MAC, primary } from "$lib/platform";

  interface Props {
    /** Typed in the panel's header (R-792). */
    filter: string;
    disconnected: ReadonlySet<string>;
    onopenmodule: (row: ModuleRow) => void;
    /** A submodule of a repository the panels do not own: open both in one click. */
    onopenforeignmodule: (root: string, row: ModuleRow) => void;
    /** `root` names the owner when it is not the repository the panels own. */
    onmodulecontext: (row: ModuleRow, x: number, y: number, root?: string) => void;
    onselect: (entry: RepoOverview) => void;
    oncontext: (row: ListedRepo, x: number, y: number) => void;
    /** A closed row was clicked: open it again. */
    onreopen: (root: string) => void;
    /** Ticked rows, for actions that work on several repositories at once (T3.3). */
    onmarked: (roots: string[]) => void;
    /** Renaming and deleting a group live in the caller's dialogs, not here. */
    ongroupcontext: (id: string, x: number, y: number) => void;
  }

  let {
    filter,
    disconnected,
    onselect,
    oncontext,
    onreopen,
    onmarked,
    ongroupcontext,
    onopenmodule,
    onopenforeignmodule,
    onmodulecontext,
  }: Props = $props();

  /** The group a drag is hovering, so the drop target is visible before the drop. */
  let over = $state<string | null>(null);

  /** Headings folded while a filter is typed; the stored folds are left alone (R-485). */
  let filterFolds = $state.raw(NO_FILTER_FOLDS);
  let marked = $state.raw<FileSelection>(EMPTY_SELECTION);

  $effect(() => {
    onmarked([...marked.paths]);
  });

  const active = $derived(repository.current?.repo);
  const matchesFilter = $derived(containsFilter(filter, settings.current.filterCase));
  const entries = $derived(
    listedRepos(repository.openRepos, repoList.list).filter((entry) => matchesFilter(`${entry.name} ${entry.root}`)),
  );
  const order = $derived(entries.map((entry) => entry.root));
  const byRoot = $derived(new Map(entries.map((entry) => [entry.root, entry])));
  const filtering = $derived(filter.trim() !== "");
  const everyListed = $derived(listedRepos(repository.openRepos, repoList.list));
  const everyRoot = $derived(everyListed.map((each) => each.root));
  let backends = $state.raw(new Map<string, string>());
  $effect(() => {
    const roots = everyRoot;
    let active = true;
    void backendLabels(roots).then((labels) => {
      if (active) backends = new Map(roots.map((root, at) => [root, labels[at]!]));
    });
    return () => { active = false; };
  });
  const rows = $derived(
    backendRows(repoGroups.groups, order, backends, shownFolds(repoGroups.collapsed, filter, filterFolds), filtering),
  );

  function fold(group: string) {
    if (filtering) filterFolds = toggleFilterFold(filterFolds, filter, group);
    else repoGroups.collapse(group);
  }

  const ownsTree = (entry: RepoOverview | null) =>
    entry !== null && submodules.owner?.valueOf() === entry.repo.valueOf();
  /** The submodule rows drawn under a repository: its full tree if the panels own it. */
  const moduleRowsOf = (root: string, owned: boolean) =>
    owned ? submodules.rows : moduleForest.rows(root);

  /** One switch for every list's banding, the graph's (#41). */
  const stripes = $derived(settings.current.graphStripes);
  /** The row each entry of `rows` starts on as drawn, submodules included: the stripes go by
      it. What a row draws is decided as in the markup below: nothing for one not listed. */
  const starts = $derived(
    rowStarts(
      rows.map((row) => {
        if (row.kind !== "repo") return 1;
        const listed = byRoot.get(row.root);
        if (!listed) return 0;
        return 1 + moduleRowsOf(row.root, ownsTree(listed.overview)).length;
      }),
    ),
  );
  /** Every node showing in any tree has marks of its own, read by its folder (R-542). */
  const openRoots = $derived(repository.openRepos.map((each) => each.root));
  const readableRoots = $derived(probeRoots(everyRoot, backends, openRoots, disconnected));
  const readable = $derived(new Set(readableRoots));
  const moduleRoots = $derived(
    everyListed.filter((each) => readable.has(each.root)).flatMap((each) =>
      pulsedRoots(
        each.root,
        ownsTree(each.overview) ? submodules.rows : moduleForest.rows(each.root),
        moduleMemory.openModules,
        ownsTree(each.overview) || openRoots.includes(each.root),
      ),
    ),
  );

  /** A submodule node read like a list row: from the panels while they show it, else from its pulse. */
  const nodeSync = (root: string, owned: boolean, key: string, below = false) => {
    const nodeRoot = moduleRoot(root, key);
    return moduleSync({
      shown: owned && submodules.open === key && worktrees.ownerRoot === null ? repository.current : null,
      pulse: repoPulse.pulses.get(nodeRoot),
      fetchFailed: repoPulse.unknown.has(nodeRoot),
      remoteAhead: repoPulse.remoteAhead.has(nodeRoot),
      conflictedBelow: below,
    });
  };

  /** Conflicts inside the submodules showing under a repository reach it and every node on the
      way: only nodes whose rows are read have a pulse, so a folded tree says nothing. */
  const conflictsIn = (root: string, owned: boolean) =>
    conflictedTree(moduleRowsOf(root, owned), (key) => nodeSync(root, owned, key).conflicted);

  $effect(() => repoPulse.watch(readableRoots, moduleRoots, openRoots.filter((root) => readable.has(root))));

  let pulsedTop: string | null = null;
  const pulsedModules = new Set<string>();
  $effect(() => {
    void submodules.children;
    const top = submodules.ownerRoot;
    if (top === null) return;
    untrack(() => {
      if (top !== pulsedTop) {
        pulsedTop = top;
        pulsedModules.clear();
      }
      const roots = [top, ...pulsedRoots(top, submodules.rows, moduleMemory.openModules, true)];
      const fresh = roots.filter((root) => !pulsedModules.has(root));
      for (const root of fresh) pulsedModules.add(root);
      repoPulse.again(fresh.length > 0 ? fresh : roots);
    });
  });

  $effect(() => {
    void moduleForest.trees;
    void moduleForest.probe(order.filter((root) => readable.has(root)));
  });

  /** Dropping a repository that is part of a marked set moves the whole set. */
  function dropped(group: string, root: string) {
    over = null;
    const moving = marked.paths.has(root) && marked.paths.size > 1 ? [...marked.paths] : [root];
    for (const each of moving) repoGroups.assign(each, group);
  }

  // Ctrl+A marks every repository the list shows: the filter and folded groups count.
  $effect(() =>
    registerSelectAll("repositories", () => {
      const shown = rows.flatMap((row) => (row.kind === "repo" ? [row.root] : []));
      marked = { paths: new Set(shown), anchor: shown[0] ?? null };
    }),
  );

  let wrapper: HTMLDivElement | undefined = $state();
  export async function reveal(root: string) {
    for (let at: string | undefined = repoGroups.groups.of[root]; at !== undefined; at = repoGroups.groups.under[at]) {
      if (repoGroups.collapsed.has(at)) repoGroups.collapse(at);
    }
    const backend = BACKEND + backends.get(root);
    if (repoGroups.collapsed.has(backend)) repoGroups.collapse(backend);
    await tick();
    const row = wrapper?.querySelector<HTMLElement>(`[data-key-row="${CSS.escape(root)}"]`);
    row?.focus();
    row?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  const typing = new TypeAhead();

  /** 11 §10: the arrows and typing move the focus; Enter on a row opens it. Selecting on
      every arrow would open every repository on the way. */
  function onkeydown(event: KeyboardEvent) {
    if (wrapper) moveFocus(wrapper, event, typing);
  }

  function groupKeydown(event: KeyboardEvent, row: { id: string; open: boolean }) {
    if (!groupKey(pressOf(event, ON_MAC), row.open)) return;
    event.preventDefault();
    fold(row.id);
  }

  const GROUP_DRAG = "group:";
  const REPO_DRAG = "repo:";

  /** A group or a repository dropped on a group row (R-450). */
  const rowDrag = {
    onover: (group: string | null) => (over = group),
    ondrop: (source: string, group: string) => {
      if (source.startsWith(GROUP_DRAG)) {
        repoGroups.nest(source.slice(GROUP_DRAG.length), group === UNGROUPED ? null : group);
      } else if (source.startsWith(REPO_DRAG)) {
        dropped(group, source.slice(REPO_DRAG.length));
      }
    },
  };
</script>

{#snippet nodeIcon(kind: Kind, sync?: RowSync)}
  <span class="node-icon">
    {#if sync && (kind === "repository" || kind === "submodule")}
      <RepositoryMarks {sync} {kind} gutter={false} />
    {:else}
      <KindIcon {kind} />
    {/if}
  </span>
{/snippet}

<!-- Push and pull sit on the corners of the icon; uncommitted changes fill it red (R-353). -->
{#snippet topDisclosure(root: string, owned: boolean, closed = false)}
  {const open = $derived(owned ? !submodules.folded : moduleMemory.isOpen(root))}
  <Disclosure
    empty={owned ? submodules.top.length === 0 : !moduleForest.hasModules(root)}
    {open}
    label={open ? "Hide submodules" : "Show submodules"}
    onclick={(event) => {
      event.stopPropagation();
      if (owned) submodules.foldTop();
      else if (closed && !open) onreopen(root);
      else void moduleForest.toggleTop(root);
    }}
  />
{/snippet}

<!-- The tree of the repository the panels own is read in full; every other one is the light
     outline, and a click there opens the submodule in one go (R-352). -->
<!-- `opened`: the repository is open; a submodule of it reads bold like its name once it was
     opened itself, closed until then like a repository at launch (R-791). -->
{#snippet moduleTree(root: string, owned: boolean, depth: number, start: number, opened = true)}
  {const children = $derived(owned ? submodules.children : (moduleForest.trees.get(root) ?? new Map()))}
  {const toggle = $derived((node: ModuleRow) =>
    void (owned ? submodules.toggle(node) : moduleForest.toggle(root, node)))}
  {const open = $derived((node: ModuleRow) => (owned ? onopenmodule(node) : onopenforeignmodule(root, node)))}
  {const inside = $derived(conflictsIn(root, owned))}
  {#each moduleRowsOf(root, owned) as node, index (node.key)}
    {const parts = $derived(splitModulePath(node.path))}
    {const folder = $derived(parts.dir.replace(/[/\\]$/, ""))}
    {const hint = $derived(moduleHint(node.module))}
    {const nodeRoot = $derived(moduleRoot(root, node.key))}
    {const sync = $derived(nodeSync(root, owned, node.key, inside.above.has(node.key)))}
    <div
      class="row module {node.module.state}"
      class:opened={opened && moduleMemory.moduleOpen(nodeRoot)}
      class:striped={striped(start + index, stripes)}
      class:selected={owned && submodules.open === node.key}
      class:menu={repoMenuRow.key === nodeRoot}
      role="button"
      tabindex="0"
      data-key-row={node.key}
      data-key-label={parts.name}
      title={moduleTitle(node.path, node.module)}
      style:padding-left="calc(var(--tree-base) + {depth + 1 + node.depth} * var(--tree-step))"
      onclick={() => open(node)}
      ondblclick={() => {
        // The first click has opened it already.
        if (owned) toggle(node);
      }}
      onkeydown={(event) => {
        if (event.key === "Enter") open(node);
        if (event.key === "ArrowRight" && !node.expanded) toggle(node);
        if (event.key === "ArrowLeft" && node.expanded) toggle(node);
      }}
      oncontextmenu={(event) => {
        event.preventDefault();
        onmodulecontext(node, event.clientX, event.clientY, owned ? undefined : root);
      }}
    >
      <Disclosure
        empty={!mayExpand(children, node.key, node.module)}
        open={node.expanded}
        label={node.expanded ? "Collapse" : "Expand"}
        onclick={(event) => {
          event.stopPropagation();
          toggle(node);
        }}
      />
      {@render nodeIcon("submodule", sync)}
      <span class="modpath truncate shrink-last"
        >{#if folder}<span class="dir">{folder}/</span>{/if}<span class="modname">{parts.name}</span></span
      >
      {#if repoStateTag(node.module.repoState, true)}
        <span class="op" title={STATE_TAG_HINT}>{repoStateTag(node.module.repoState, true)}</span>
      {/if}
      {#if hint.label}
        <span class="hint" title={moduleTooltip(node.module) || undefined}>{hint.label}</span>
      {/if}
      {#if hint.where}
        <span class="where truncate shrink-first" title={hint.where}>({hint.where})</span>
      {/if}
    </div>
  {/each}
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="wrapper tree-rows key-list" bind:this={wrapper} {@attach fromAction(pointerDrag, () => rowDrag)} {onkeydown}>


    {#each rows as row, at (rowKey(row))}
      {#if row.kind === "backend"}
        <!-- A section like Local Branches; dropping on it takes a group or a repository
             out of every folder, to the top level. -->
        <div
          class="group heading"
          class:striped={striped(starts[at] ?? 0, stripes)}
          class:over={over === UNGROUPED}
          role="button"
          tabindex="0"
          data-drop={UNGROUPED}
          data-key-row={row.id}
          data-key-label={row.name}
          onclick={() => fold(row.id)}
          aria-expanded={row.open}
          onkeydown={(event) => groupKeydown(event, row)}
        >
          <Disclosure open={row.open} />
          <span class="truncate">{row.name} ({row.count})</span>
        </div>
      {:else if row.kind === "group"}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="group"
          class:striped={striped(starts[at] ?? 0, stripes)}
          class:over={over === row.id}
          role="button"
          tabindex="0"
          data-drag={GROUP_DRAG + row.id}
          data-drop={row.id}
          data-key-row={GROUP_DRAG + (row.backend ?? "") + ":" + row.id}
          data-key-label={row.name}
          style:padding-left="calc(var(--tree-base) + {row.depth} * var(--tree-step))"
          onclick={() => fold(row.id)}
          aria-expanded={row.open}
          onkeydown={(event) => groupKeydown(event, row)}
          oncontextmenu={(event) => {
            event.preventDefault();
            ongroupcontext(row.id, event.clientX, event.clientY);
          }}
        >
          <Disclosure open={row.open} />
          {@render nodeIcon("group")}
          <span class="truncate">{row.name} ({row.count})</span>
        </div>
      {:else}
        {const listed = $derived(byRoot.get(row.root))}
        {const entry = $derived(
          listed?.overview &&
          freshOverview(
            listed.overview,
            repository.current,
            // Opening has not yet read the panels' working-tree status.  The list's
            // overview is newer than a background pulse from before the open, so keep
            // its dirty mark instead of briefly clearing the icon until that read ends.
            repository.statusKnown ? null : listed.overview,
          )
        )}
        {const sync = $derived(rowSync({
          overview: entry ?? null,
          owned: entry !== undefined && entry !== null && active?.valueOf() === entry.repo.valueOf(),
          pulse: repoPulse.pulses.get(row.root),
          fetchFailed: repoPulse.unknown.has(row.root),
          remoteAhead: repoPulse.remoteAhead.has(row.root),
          conflictedBelow: conflictsIn(row.root, ownsTree(listed?.overview ?? null)).any,
        }))}
        {const availability = $derived(rowAvailability(backends.get(row.root), !!entry, disconnected, sync.missing))}
        {#if listed && entry}
      <div
        class="row"
        data-drag={REPO_DRAG + entry.root}
        data-drop={row.group}
        data-key-row={entry.root}
        data-key-label={listed.name}
        style:padding-left="calc(var(--tree-base) + {row.depth} * var(--tree-step))"
        class:striped={striped(starts[at] ?? 0, stripes)}
        class:selected={active?.valueOf() === entry.repo.valueOf()}
        class:menu={repoMenuRow.key === entry.root}
        class:holds-worktree={worktrees.ownerRoot === entry.root}
        class:marked={marked.paths.has(entry.root)}
        class:missing={entry.missing && availability !== "not connected"}
        role="button"
        tabindex="0"
        title={entry.root}
        onclick={(event) => {
          const ctrl = primary(event, ON_MAC);
          marked = markRow(marked, entry.root, order, { ctrl, shift: event.shiftKey });
          if (!ctrl && !event.shiftKey) {
            if (availability === "not connected") onreopen(entry.root);
            else onselect(entry);
          }
        }}
        onkeydown={(event) => event.key === "Enter" && (availability === "not connected" ? onreopen(entry.root) : onselect(entry))}
        oncontextmenu={(event) => {
          event.preventDefault();
          oncontext(listed, event.clientX, event.clientY);
        }}
      >
        {@render topDisclosure(entry.root, submodules.owner?.valueOf() === entry.repo.valueOf())}
        {@render nodeIcon("repository", sync)}
        <span class="name truncate shrink-last">{listed.name}</span>
        {#if listed.pinned}<span class="pin" title="Pinned to the top of its group">⊤</span>{/if}
        {#if worktrees.ownerRoot === entry.root && repository.current}
          <KindIcon kind="worktree" title="The panels show its worktree {repository.current.root}" />
        {/if}
        {#if repoStateTag(entry.state)}
          <span class="op" title={STATE_TAG_HINT}>{repoStateTag(entry.state)}</span>
        {/if}
        {#if availability === "not connected"}<span class="branch truncate shrink-first">{availability}</span>{/if}
        {#if availability === "missing"}
          <span class="gone" title={MISSING_REPOSITORY}>missing</span>
        {/if}
        {#if sync.sparse !== null}<span class="sparse" title={sparseTooltip(sync.sparse)}>sparse</span>{/if}
        {#if sync.branch ?? sync.branchAt}<span class="branch truncate shrink-first">({sync.branch ?? sync.branchAt})</span>{/if}
      </div>

      {@render moduleTree(entry.root, ownsTree(entry), row.depth, (starts[at] ?? 0) + 1)}
        {:else if listed}
          <div
            class="row closed"
            class:striped={striped(starts[at] ?? 0, stripes)}
            class:menu={repoMenuRow.key === listed.root}
            data-drag={REPO_DRAG + listed.root}
            data-drop={row.group}
            data-key-row={listed.root}
            data-key-label={listed.name}
            role="button"
            tabindex="0"
            title="{listed.root} — {availability === 'not connected' ? 'not connected; click to connect' : 'closed; click to open'}"
            style:padding-left="calc(var(--tree-base) + {row.depth} * var(--tree-step))"
            onclick={() => onreopen(listed.root)}
            onkeydown={(event) => event.key === "Enter" && onreopen(listed.root)}
            oncontextmenu={(event) => {
              event.preventDefault();
              oncontext(listed, event.clientX, event.clientY);
            }}
          >
            {@render topDisclosure(listed.root, false, true)}
            {@render nodeIcon("repository", sync)}
            <span class="name truncate shrink-last">{listed.name}</span>
            {#if availability === "not connected"}<span class="branch truncate shrink-first">{availability}</span>{/if}
            {#if listed.pinned}<span class="pin" title="Pinned to the top of its group">⊤</span>{/if}
            {#if availability === "missing"}<span class="gone" title={MISSING_REPOSITORY}>missing</span>{/if}
            {#if sync.sparse !== null}<span class="sparse" title={sparseTooltip(sync.sparse)}>sparse</span>{/if}
            {#if sync.branch ?? sync.branchAt}<span class="branch truncate shrink-first">({sync.branch ?? sync.branchAt})</span>{/if}
          </div>
          {@render moduleTree(listed.root, false, row.depth, (starts[at] ?? 0) + 1, false)}
        {/if}
      {/if}
    {/each}
    {#each cloneWizard.underway as target (target)}
      <div class="row closed" title="{target} — cloning" style:padding-left="var(--tree-base)">
        <Disclosure empty open={false} label="Cloning" />
        {@render nodeIcon("repository")}
        <span class="name truncate shrink-last">{folderName(target)}</span>
        <span class="op">cloning…</span>
      </div>
    {/each}
</div>

<style>
  .wrapper {
    --tree-gap: var(--sp-3);
    --node-icon-gutter: calc(var(--tree-gap) / 2);
    --tree-next: calc(var(--panel-icon) + 2 * var(--node-icon-gutter));
    padding: var(--sp-2) 0;
  }

  .node-icon {
    --kind-icon: var(--panel-icon);
    display: inline-flex;
    flex: none;
    padding-inline: var(--node-icon-gutter);
  }

  /* One path, cut on the right like every list (R-243): `import/SignalGenerator200` is read
     as a whole, so the folder is never shortened ahead of the name. */
  .modpath {
    min-width: 0;
  }

  .dir {
    color: var(--text-secondary);
  }

  .row.module .where {
    flex-grow: 1;
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  /* Open: the name and its folder bold, the branch in the text color. Closed: the name in
     the text color, the folder, branch and icon gray. */
  .row:not(.closed):not(.module) .name,
  .row.module.opened .modpath,
  .row.module.opened .dir {
    font-weight: 600;
  }

  .row:not(.closed):not(.module) .branch,
  .row.module.opened .where {
    color: var(--text-primary);
  }

  /* Whole and before the text that gives way: a long branch or subject cut it off (R-544). */
  .row.module .hint {
    flex: none;
    color: var(--text-secondary);
    font-size: var(--fs-small);
  }

  /* Closed reads as dimmed, the icon and the branch, with no word for it (R-351). */
  .row.closed :global(.kind),
  .row.module:not(.opened) :global(.kind) {
    opacity: 0.5;
  }

  .pin {
    flex: none;
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  .row.holds-worktree {
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  .row.module.diverged .hint,
  .row.module.behind .hint,
  .row.module.notInitialised .hint {
    color: var(--status-modify);
  }

  /* Ahead is work the user did and has only to record; not a warning colour. */
  .row.module.ahead .hint {
    color: var(--status-add);
  }








  .row,
  .group {
    display: flex;
    align-items: center;
    gap: var(--tree-gap);
    height: var(--h-row-dense);
    padding: 0 var(--sp-5);
    font-size: var(--fs-dense);
    white-space: nowrap;
  }

  /* By the row's place in the list as drawn (#41), before hover, selection and the menu
     ring, which cover it. Headings and folders are rows like any other, as in Branches. */
  .row.striped,
  .group.striped {
    background: var(--row-stripe);
  }

  .row:hover {
    background: var(--state-hover);
  }

  /* A bar as well as a tint: two greys apart is not something everyone can see. */
  .row.selected {
    background: var(--state-selected);
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  /* The row a context menu is open on: a ring inside the row, over any selection bar and
     tint, so the menu reads as that row's without the selection moving (R-545). */
  .row.menu {
    background: var(--state-hover);
    outline: 1px solid var(--state-focus-ring);
    outline-offset: -1px;
  }

  .group:hover {
    background: var(--state-hover);
  }

  /* Local and a WSL distribution, set as Branches sets Local Branches: no fill of its own. */
  .group.heading {
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.03em;
  }

  .group.over {
    box-shadow: inset 0 0 0 1px var(--status-ref);
  }

  .row.marked {
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  .row.missing .name {
    color: var(--text-secondary);
    text-decoration: line-through;
  }

  .gone {
    flex: 0 0 auto;
    color: var(--status-delete);
    font-size: var(--fs-small);
    letter-spacing: 0.04em;
  }


  .op {
    flex: 0 0 auto;
    color: var(--status-modify);
    font-size: var(--fs-small);
  }

  .sparse {
    flex: 0 0 auto;
    color: var(--text-secondary);
    font-size: var(--fs-small);
  }

  /* A corner each, so any two show at once: pull (or `?`) top left, push top right, the
     conflict badge bottom right. The arrows reach past the icon's edges; the margins keep
     them off the disclosure triangle and the name. */
    /* Larger than the 14 px of other kinds: the state badge is a quarter of its box and
       at 8 px a conflict's circle and exclamation mark ran together. 20 px of badge box
       gives a 10 px badge; the row (--h-row-dense) holds the 16 px icon, as SmartGit's (R-792). */
  /* The badge is scaled by 1.375, off the pixel grid its crisp edges were drawn for. */
  /* On the corners, with a halo of whatever is behind the row, so they sit on the icon's
     edge without covering it, on a striped, hovered or selected row as on a plain one. */
  .row {
    --mark-halo: var(--surface-panel);
  }

  .row.striped {
    --mark-halo: var(--row-stripe);
  }

  .row:hover,
  .row.menu {
    --mark-halo: var(--state-hover);
  }

  .row.selected:not(.menu) {
    --mark-halo: var(--state-selected);
  }

  .branch {
    flex-grow: 1;
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

</style>
