<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import Icon from "$components/common/Icon.svelte";
  import Disclosure from "$components/common/Disclosure.svelte";
  import KindIcon from "$components/common/KindIcon.svelte";
  import {
    buildRefTree,
    checkState,
    foldedWhileFiltering,
    foldsWhileFiltering,
    tickStates,
    rowTick,
    toggleNode,
    type RefNode,
    type RefTreeInput,
  } from "$lib/ref-nodes";
  import { scrollRowIntoView, striped } from "$lib/graph-geometry";
  import { uiMetricsStore } from "$stores/ui-metrics.svelte";
  import { pointerDrag, refAt, refElement } from "$lib/pointer-drag";
  import { nodeDrag } from "$lib/drop-target";
  import { dragOver } from "$stores/drag-over.svelte";
  import { refActivation } from "$lib/ref-checkout";
  import { TypeAhead, findTypedIndex, listKey, pageRows, pressOf, typedChar } from "$lib/list-keys";
  import { ON_MAC, primary } from "$lib/platform";
  import { NO_FILTER_FOLDS, flatten, toggleFilterFold, treeSiblings, treeWindow } from "$lib/tree";
  import { NO_ITEMS, clickItem, extendItems, keepShown, rightClickItem, selectEvery, single } from "$lib/item-selection";
  import { selectedNodes, toggleSelected } from "$lib/ref-selection";
  import { registerSelectAll } from "$lib/select-all";
  import { tick, untrack } from "svelte";
  import { triState } from "$lib/tri-state-box";
  import { worktreeMarkTooltip } from "$lib/worktree-list";
  import { settings } from "$stores/settings.svelte";
  import { commitDetails, type CommitDetails } from "$lib/ipc";
  import { refTip } from "$lib/ref-tip";
  import { prefetchMap } from "$lib/prefetch";
  import { SvelteMap } from "svelte/reactivity";
  import { repository } from "$stores/repository.svelte";
  import CiBadge from "$components/common/CiBadge.svelte";
  import { branchTargets, shown } from "$lib/ci-status";
  import { ciStatus } from "$stores/ci-status.svelte";
  import { network } from "$stores/network.svelte";

  interface Props {
    input: RefTreeInput;
    visible: ReadonlySet<string>;
    onvisible: (next: Set<string>) => void;
    oncollapse: (id: string) => void;
    /** Clicking the text, not the box: select the ref and centre the graph on its tip. */
    onselect?: (node: RefNode) => void;
    /** A double click or Enter on a row that is not a folder. */
    onactivate?: (node: RefNode) => void;
    oncontext?: (node: RefNode, x: number, y: number) => void;
    /** Right-click on one of several selected rows: the menu of the whole selection, in tree order. */
    ongroupcontext?: (nodes: RefNode[], x: number, y: number) => void;
    onhover?: (node: RefNode) => void;
    /** `x` and `y`: where the pointer was released, for the menu of what to do. */
    ondrop?: (source: string, target: string, x: number, y: number) => void;
  }

  let {
    input,
    visible,
    onvisible,
    oncollapse,
    onselect,
    onactivate,
    oncontext,
    ongroupcontext,
    onhover,
    ondrop,
  }: Props = $props();

  /** Click, Ctrl+click, Shift+click, Shift+arrows, Ctrl+A: the model Graph shares. */
  let sel = $state.raw(NO_ITEMS);
  /** The row the keys move from: the cursor of the selection. */
  const active = $derived(sel.cursor);
  /** Folders folded while a filter is typed; the stored folds are left alone (R-485). */
  let filterFolds = $state.raw(NO_FILTER_FOLDS);

  /** Every row, folded or not: a heading's box is counted from this, never from the rows
      on screen, so folding a group cannot take its ticks away (R-158). */
  const tree = $derived(buildRefTree(input));
  const nodes = $derived(flatten(tree, foldedWhileFiltering(input.collapsed, input.filter, filterFolds)));
  const siblingAt = $derived(treeSiblings(nodes));
  const ticks = $derived(tickStates(tree, visible, false));
  /** One switch for every list's banding, the graph's (#41). */
  const stripes = $derived(settings.current.graphStripes);

  function toggle(id: string) {
    const next = toggleNode(tree, id, visible);
    onvisible(next);
    return checkState(tree, id, next);
  }

  function foldable(node: RefNode): boolean {
    return node.children === true;
  }

  function collapse(id: string) {
    if (foldsWhileFiltering(id, input.filter)) filterFolds = toggleFilterFold(filterFolds, input.filter, id);
    else oncollapse(id);
  }

  const order = $derived(nodes.map((node) => node.id));

  // A filter, a fold or a reload takes rows away; they leave the selection with them.
  $effect(() => {
    void nodes;
    untrack(() => {
      if (!sel.ids.size) return;
      const kept = keepShown(sel, order);
      if (kept !== sel) sel = kept;
    });
  });

  $effect(() => registerSelectAll("refs", () => (sel = selectEvery(sel, order))));

  /** A plain pick selects the ref and centres the graph on its tip. */
  function pick(node: RefNode) {
    sel = single(node.id);
    if (node.branch) onselect?.(node);
    else if (node.rev) onselect?.(node);
  }

  function rowClick(node: RefNode, event: MouseEvent) {
    if ((event.target as Element).closest("input, .disclosure")) return;
    const ctrl = primary(event, ON_MAC);
    if (ctrl || event.shiftKey) sel = clickItem(sel, node.id, order, { ctrl, shift: event.shiftKey });
    else pick(node);
  }

  function rowContext(node: RefNode, event: MouseEvent) {
    event.preventDefault();
    sel = rightClickItem(sel, node.id);
    const group = sel.ids.size > 1 ? selectedNodes(nodes, sel.ids) : [];
    if (node.kind !== "other" && group.length > 1 && ongroupcontext) ongroupcontext(group, event.clientX, event.clientY);
    else oncontext?.(node, event.clientX, event.clientY);
  }

  /** Space: the boxes of every selected row, as one. */
  function toggleSelection() {
    const rows = selectedNodes(nodes, sel.ids);
    if (rows.length > 0) onvisible(toggleSelected(tree, rows.map((row) => row.id), visible));
  }

  const branchDrag = $derived(
    ondrop
      ? {
          sourceAt: (event: PointerEvent) => refElement(event)?.getAttribute("data-ref") ?? null,
          rowAt: refElement,
          targetAt: refAt,
          anywhere: true,
          onover: (target: string | null) => (dragOver.target = target),
          ondrop,
        }
      : null,
  );

  let treeEl: HTMLDivElement | undefined = $state();
  const typing = new TypeAhead();
  const rowHeight = $derived(uiMetricsStore.current.denseRow);
  let scrollTop = $state(0);
  let height = $state(0);
  let focused = $state<string | null>(null);
  const focusIndex = $derived(focused === null ? -1 : order.indexOf(focused));
  const drawn = $derived(treeWindow(scrollTop, height, rowHeight, nodes.length, focusIndex));

  $effect(() => {
    const panel = treeEl?.parentElement;
    if (!panel) return;
    const scroll = () => { scrollTop = panel.scrollTop; };
    const resize = new ResizeObserver(() => { height = panel.clientHeight; });
    resize.observe(panel);
    panel.addEventListener("scroll", scroll);
    scroll();
    return () => {
      resize.disconnect();
      panel.removeEventListener("scroll", scroll);
    };
  });

  /** A double click (item 40): a folder or a group folds, every other row has its action. */
  function activate(node: RefNode) {
    if (refActivation(node) === "fold") collapse(node.id);
    else onactivate?.(node);
  }

  async function goTo(index: number, extend = false) {
    const node = nodes[index];
    if (!node) return;
    if (extend) sel = extendItems(sel, order, index - (active === null ? index : order.indexOf(active)));
    else pick(node);
    const panel = treeEl?.parentElement;
    if (panel) {
      const top = scrollRowIntoView(index, panel.scrollTop, panel.clientHeight, rowHeight);
      if (top !== null) {
        panel.scrollTop = top;
        scrollTop = panel.scrollTop;
        await tick();
      }
    }
    treeEl?.querySelector<HTMLElement>(`[data-node="${CSS.escape(node.id)}"]`)?.focus();
  }

  function fold(at: number, open: boolean) {
    const node = nodes[at];
    if (!node) return;
    if (foldable(node) && (node.open === true) !== open) {
      collapse(node.id);
      return;
    }
    // ← on a leaf, or on a folded heading, goes up to the heading it is under.
    if (open) return;
    for (let i = at - 1; i >= 0; i--) {
      if (nodes[i]!.depth < node.depth) {
        goTo(i);
        return;
      }
    }
  }

  /** 11 §10. The fold triangle and the tick box keep their own Enter and Space. */
  function onkeydown(event: KeyboardEvent) {
    const onControl = event.target instanceof HTMLElement && event.target.closest("button:not(.label), input");
    const press = pressOf(event, ON_MAC);
    const found = nodes.findIndex((node) => node.id === active);
    const at = found === -1 ? null : found;
    const char = typedChar(press);
    if (char !== null) {
      const to = findTypedIndex(nodes.length, at, typing.type(char, event.timeStamp), i => nodes[i]?.label);
      if (to === null) return;
      event.preventDefault();
      goTo(to);
      return;
    }
    if (event.key === " " && !onControl && !press.ctrl && !press.alt) {
      event.preventDefault();
      toggleSelection();
      return;
    }
    const row = treeEl?.querySelector<HTMLElement>(".row");
    const action = listKey(press, at, nodes.length, pageRows(treeEl?.parentElement, row?.offsetHeight ?? 22));
    if (action === null || (action.kind === "activate" && onControl)) return;
    event.preventDefault();
    if (action.kind === "move") goTo(action.to, action.extend);
    else if (at === null) return;
    else if (action.kind === "fold") fold(at, action.open);
    else if (nodes[at]) activate(nodes[at]);
  }

  const ciShown = $derived(settings.current.graphCiStatus);

  $effect(() => {
    const id = repository.current?.repo;
    if (!id || !ciShown) return;
    const branches = nodes.flatMap((node) => (node.branch ? [node.branch] : []));
    const targets = branchTargets(branches, network.remotes);
    untrack(() => ciStatus.setWindow(id, "branches", targets));
    return () => untrack(() => ciStatus.dropWindow("branches"));
  });

  const tipRepo = $derived(repository.current?.repo);
  const tips = $derived({ repo: tipRepo, cache: prefetchMap<CommitDetails>(new SvelteMap()) });

  function readTip(node: RefNode) {
    const { repo, cache } = tips;
    const { oid } = node;
    if (!repo || !oid || refTip(node, null) === null) return;
    void cache.get(oid, () => commitDetails(repo, oid)).catch(() => {});
  }

  function titleOf(node: RefNode): string | undefined {
    if (node.kind === "folder") return undefined;
    return (
      refTip(node, node.oid ? (tips.cache.peek(node.oid) ?? null) : null) ??
      node.branch?.name ??
      node.tag?.name ??
      node.detail ??
      (node.kind === "lost" ? `${node.oid} ${node.label}` : node.label)
    );
  }
</script>

<!-- Roving focus: the rows take it one at a time, the tree itself never does. -->
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  class="tree tree-rows key-list"
  role="tree"
  aria-multiselectable="true"
  aria-label="References"
  bind:this={treeEl}
  {@attach fromAction(pointerDrag, () => branchDrag)}
  onfocusin={(event) => focused = (event.target as Element).closest<HTMLElement>("[data-node]")?.dataset.node ?? null}
  onfocusout={() => focused = null}
  {onkeydown}
>
  {#each drawn as at, i (nodes[at]!.id)}
    {const node = $derived(nodes[at]!)}
    {const sibling = $derived(siblingAt(at))}
    {const skipped = $derived(at - (drawn[i - 1] ?? -1) - 1)}
    {#if skipped > 0}<div aria-hidden="true" style:height="{skipped * rowHeight}px"></div>{/if}
    {const tick = $derived(rowTick(node, visible, ticks))}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div
      class="row {node.kind}"
      class:striped={striped(at, stripes)}
      class:selected={sel.ids.has(node.id)}
      class:over={dragOver.target !== null && dragOver.target === nodeDrag(node)}
      style:padding-left="calc(var(--tree-base) + {node.depth} * var(--tree-step))"
      role="treeitem"
      aria-level={sibling.level}
      aria-posinset={sibling.position}
      aria-setsize={sibling.size}
      aria-selected={sel.ids.has(node.id)}
      aria-expanded={foldable(node) ? node.open === true : undefined}
      tabindex="-1"
      data-node={node.id}
      title={titleOf(node)}
      data-ref={ondrop ? nodeDrag(node) : undefined}
      onclick={(event) => rowClick(node, event)}
      ondblclick={(event) => {
        if (!(event.target as Element).closest("input, .disclosure")) activate(node);
      }}
      onpointerenter={() => {
        onhover?.(node);
        void readTip(node);
      }}
      oncontextmenu={(event) => {
        if (!oncontext) return;
        rowContext(node, event);
      }}
    >
      <Disclosure
        empty={!foldable(node)}
        open={node.open === true}
        label="{node.open ? 'Collapse' : 'Expand'} {node.label}"
        onclick={() => collapse(node.id)}
      />

      <input
        type="checkbox"
        class="tick-box"
        {@attach fromAction(triState, () => ({ state: tick.state, toggle: () => toggle(node.id) }))}
        disabled={!tick.tickable}
        title={node.disabled}
        aria-label="Show {node.label} in the graph"
      />

      {#if node.kind === "folder"}<KindIcon kind="directory" title="" />{/if}
      {#if node.lead}<span class="lead">{node.lead}</span>{/if}

      <button
        type="button"
        class="label truncate shrink-last"
        class:current={node.current}>{node.label}</button
      >

      {#if ciShown && node.branch && shown(ciStatus.statuses.get(node.branch.oid))}
        <CiBadge status={ciStatus.statuses.get(node.branch.oid)!} />
      {/if}

      {#if node.worktree}
        <span class="wt-mark {node.worktree.state}" title={worktreeMarkTooltip(node.worktree)}
          >(<span class="wt-dot" aria-hidden="true"></span>worktree)</span
        >
      {/if}

      {#if node.status}<span class="status">{node.status}</span>{/if}
      {#if node.merged}<span class="status merged" title={node.mergedHint}>{node.merged}</span>{/if}

      {#if node.branch && node.kind === "local" && (node.branch.ahead > 0 || node.branch.behind > 0) && !node.detail}
        <span class="track">
          {#if node.branch.ahead > 0}<span class="up"><Icon name="ahead" />{node.branch.ahead}</span>{/if}
          {#if node.branch.behind > 0}<span class="down"><Icon name="behind" />{node.branch.behind}</span>{/if}
        </span>
      {/if}

      {#if node.detail}<span class="detail truncate shrink-first">{node.detail}</span>{/if}
    </div>
  {/each}
</div>

<style>
  .tree {
    --ref-box: 12px;
    --tick-box-size: var(--ref-box);
    --tree-next: var(--ref-box);
    padding: var(--sp-3) 0;
    overflow-anchor: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--tree-gap);
    height: var(--h-row-dense);
    padding-right: var(--sp-4);
    font-size: var(--fs-dense);
    white-space: nowrap;
  }

  /* By the row's place in the tree as drawn (#41), before hover and selection. */
  .row.striped {
    background: var(--row-stripe);
  }

  .row:hover {
    background: var(--state-hover);
  }

  .row.selected {
    background: var(--state-selected);
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  .row.over {
    box-shadow: inset 0 0 0 1px var(--status-ref);
  }

  .row.group,
  .row.remote-group {
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.03em;
  }

  .label.current {
    color: var(--status-ref);
    font-weight: 600;
  }

  .wt-mark {
    flex: 0 0 auto;
    display: inline-flex;
    align-self: stretch;
    align-items: center;
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  .wt-dot {
    flex: none;
    width: 6px;
    height: 6px;
    margin-right: var(--sp-2);
    border-radius: 50%;
    background: currentColor;
  }

  .wt-mark.changes .wt-dot {
    background: var(--indicator-changes);
  }

  .wt-mark.synced .wt-dot {
    background: var(--indicator-synced);
  }

  .wt-mark.missing {
    color: var(--status-delete);
  }

  .label {
    background: none;
    border: 0;
    padding: 0;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: default;
  }

  .row.head .label {
    color: var(--status-ref);
    font-weight: 600;
  }

  .lead {
    flex: none;
    color: var(--text-secondary);
  }

  .status {
    flex: none;
    color: var(--text-secondary);
    font-size: var(--fs-small);
  }

  .track {
    display: flex;
    gap: var(--sp-3);
    flex: none;
    margin-left: auto;
    font-size: 13px;
    font-weight: 600;
  }

  .up {
    color: var(--c-added);
  }

  .down {
    color: var(--c-deleted);
  }

  .detail {
    flex-grow: 1;
    text-align: right;
    color: var(--text-secondary);
    font-size: var(--fs-small);
    text-transform: none;
    letter-spacing: 0;
  }
</style>
