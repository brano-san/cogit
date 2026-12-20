<script lang="ts">
  import Icon from "$components/common/Icon.svelte";
  import { tick } from "svelte";
  import Disclosure from "$components/common/Disclosure.svelte";
  import FileStateIcon from "$components/common/FileStateIcon.svelte";
  import VirtualList from "$components/common/VirtualList.svelte";
  import { directoryOf, extensionOf, gridColumns, lfsLabel, type ColumnKey } from "$lib/file-columns";
  import { fileState, sideOfRow, type StateSide } from "$lib/file-state";
  import { fileName, indexNote } from "$lib/files";
  import { copiedText } from "$lib/file-actions";
  import { desktop } from "$stores/desktop.svelte";
  import { remoteOps } from "$stores/remote-ops.svelte";
  import { fileNavigation, type FilePaneRow } from "$lib/file-view";
  import { striped } from "$lib/graph-geometry";
  import { uiMetricsStore } from "$stores/ui-metrics.svelte";
  import { repository } from "$stores/repository.svelte";
  import { filesView } from "$stores/files-view.svelte";
  import { TypeAhead, findTypedIndex, listKey, pageRows, pressOf, typedChar } from "$lib/list-keys";
  import { ON_MAC } from "$lib/platform";
  import { settings } from "$stores/settings.svelte";

  interface Props {
    rows: readonly FilePaneRow[];
    title?: string;
    selected?: string | null;
    marked: ReadonlySet<string>;
    /** The columns of the table (#33), the same for every pane of the list. */
    columns: readonly ColumnKey[];
    /** Grouped by directory: a file is one level in, under its folder row. */
    nested?: boolean;
    /** Which comparison the rows come from; it decides what the State column calls a change. */
    side?: StateSide;
    /** A click, or the arrows (11 §10): Shift extends the ticked range. */
    onclick: (path: string, event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) => void;
    onmark: (path: string) => void;
    onopen?: (path: string, doubleClick: boolean) => void;
    oncontext?: (path: string, event: MouseEvent) => void;
  }

  let {
    rows,
    title,
    selected = null,
    marked,
    columns,
    nested = false,
    side = "worktree",
    onclick,
    onmark,
    onopen,
    oncontext,
  }: Props = $props();

  /** The tooltip shows what Copy Path copies. */
  function absolutePath(relPath: string): string {
    const root = repository.current?.root;
    if (!root) return relPath;
    return copiedText("path", [relPath], { root, separator: desktop.info.separator });
  }

  const template = $derived(gridColumns(columns, filesView.widths));
  const shows = $derived(new Set(columns));
  /** One switch for every list's banding, the graph's (#41). */
  const stripes = $derived(settings.current.graphStripes);

  let pane: HTMLDivElement | undefined = $state();
  let reveal = $state<number | null>(null);
  /** Where the keyboard is: the shown file, or the far end of a Shift+arrow range. */
  let cursor = $state<string | null>(null);
  const typing = new TypeAhead();

  const files = $derived(fileNavigation(rows, nested));

  /** Not state: set once the selected file was scrolled to, so the rows moving later (a
      reload, folders turned on) do not pull the view back to it. */
  let revealedFor: string | null = null;

  // A file selected from elsewhere, such as Find Object, is scrolled into view — also
  // when its row arrives after it was selected.
  $effect(() => {
    const path = selected;
    if (path === null) revealedFor = null;
    if (path === null || path === revealedFor) return;
    const at = files.indexOf(path);
    if (at < 0) return;
    revealedFor = path;
    reveal = files.row(at);
  });

  /** Folded from one of its files: the keyboard stays on the folder row, as in a tree. */
  async function focusFolder(folder: string) {
    await tick();
    pane?.querySelector<HTMLElement>(`[data-folder="${CSS.escape(folder)}"]`)?.focus();
  }

  async function goTo(to: number, extend: boolean) {
    const path = files.path(to);
    if (path === undefined) return;
    cursor = path;
    onclick(path, { ctrlKey: false, metaKey: false, shiftKey: extend });
    reveal = files.row(to);
    await tick();
    pane?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`)?.focus();
  }

  /** Enter is the focused row's double click (its own handler). Left and Right fold the
      folder the keyboard is on: a focused folder row, or the folder of the selected file (the
      tree's rule, R-350). */
  function onkeydown(event: KeyboardEvent) {
    const press = pressOf(event, ON_MAC);
    const folderRow = (event.target as HTMLElement | null)?.closest<HTMLElement>("[data-folder]");
    const current = files.indexOf(cursor);
    const from = current < 0 ? selected : cursor;
    const found = current < 0 ? files.indexOf(selected) : current;
    const at = found === -1 ? null : found;
    const char = typedChar(press);
    if (char !== null) {
      const to = findTypedIndex(files.length, at, typing.type(char, event.timeStamp), i => fileName(files.path(i)!));
      if (to === null) return;
      event.preventDefault();
      void goTo(to, false);
      return;
    }
    const action = listKey(press, at, files.length, pageRows(pane, uiMetricsStore.listRow));
    if (action?.kind === "fold" && nested) {
      const folder = folderRow?.dataset.folder ?? (from === null ? null : directoryOf(from));
      if (folder === null || folder === undefined) return;
      event.preventDefault();
      filesView.toggleFolder(folder, action.open);
      if (!action.open) void focusFolder(folder);
      return;
    }
    if (action?.kind !== "move") return;
    event.preventDefault();
    void goTo(action.to, action.extend);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="pane tree-rows key-list" data-section={title} style:--file-grid={template} bind:this={pane} {onkeydown}>

  <VirtualList items={rows} label={title ?? "Files"} {reveal}>
    {#snippet row(entry, at)}
        {#if "kind" in entry && entry.kind === "dir"}
          {const group = $derived(entry)}
          <div
            class="folder"
            class:striped={striped(at, stripes)}
            style:top="{at * uiMetricsStore.listRow}px"
            role="button"
            aria-expanded={group.open}
            tabindex="0"
            data-folder={group.path}
            ondblclick={() => filesView.toggleFolder(group.path)}
          >
            <Disclosure
              open={group.open}
              label={group.open ? "Collapse folder" : "Expand folder"}
              onclick={(event) => {
                event.stopPropagation();
                filesView.toggleFolder(group.path);
              }}
            />
            <span class="truncate">{group.path === "" ? "(root)" : group.path}</span>
            <span class="count">{group.count}</span>
          </div>
        {:else}
          {const file = $derived("kind" in entry ? entry.file : entry)}
          <button
            type="button"
            class="row {file.status}"
            class:nested
            class:striped={striped(at, stripes)}
            class:selected={selected === file.path}
            class:marked={marked.has(file.path)}
            style:top="{at * uiMetricsStore.listRow}px"
            data-path={file.path}
            onclick={(event) => {
              cursor = file.path;
              onclick(file.path, event);
            }}
            onkeydown={(event) => {
              // Enter opens the file in its own window, a conflict in the Solver.
              if (event.key === "Enter" && onopen) {
                event.preventDefault();
                onopen(file.path, false);
                return;
              }
              if (event.key !== " ") return;
              event.preventDefault();
              onmark(file.path);
            }}
            ondblclick={() => onopen?.(file.path, true)}
            oncontextmenu={(event) => {
              if (!oncontext) return;
              event.preventDefault();
              oncontext(file.path, event);
            }}
          >
            <span class="cell name">
              <FileStateIcon
                mode={file.mode}
                state={fileState(file, sideOfRow(file.indexState, side)).icon}
              />
              <span class="truncate shrink-last" title={absolutePath(file.path)}>{fileName(file.path)}</span>
              {#if file.oldPath}
                {const oldName = $derived(fileName(file.oldPath))}
                {const source = $derived(oldName === fileName(file.path) ? directoryOf(file.oldPath) || "(root)" : oldName)}
                <span class="from truncate shrink-first" title="from {file.oldPath}"
                  >← {source}{file.similarity !== null ? ` ${file.similarity}%` : ""}</span
                >
              {/if}
            </span>
            {#if shows.has("extension")}
              <span class="cell truncate">{extensionOf(file.path)}</span>
            {/if}
            {#if shows.has("change")}
              {const state = $derived(fileState(file, sideOfRow(file.indexState, side)))}
              <span class="cell change">
                <span
                  class="state truncate"
                  class:danger={state.tone === "danger"}
                  title={state.tooltip + indexNote(file.indexState)}>{state.text}</span
                >
                {#if remoteOps.lockOwner(file.path) !== undefined}
                  <span class="mode" title="Locked in Git LFS by {remoteOps.lockOwner(file.path)}: read-only for everyone else"
                    ><Icon name="lock" label="Locked" /></span
                  >
                {/if}
                {#if file.modeChange}
                  <span class="mode" title="Mode changed to {file.modeChange}"
                    >{file.modeChange === "executable" ? "+x" : "−x"}</span
                  >
                {/if}
              </span>
            {/if}
            {#if shows.has("lfs")}
              <span class="cell truncate">{lfsLabel(remoteOps.lfsState(file.path))}</span>
            {/if}
            {#if shows.has("path")}
              <span class="cell dir truncate" title={absolutePath(file.path)}>{directoryOf(file.path)}</span>
            {/if}
          </button>
        {/if}
    {/snippet}
  </VirtualList>
</div>

<style>
  .pane {
    --tree-gap: var(--sp-3);
    --tree-next: var(--disclosure-glyph);
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }

  .row,
  .folder {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: var(--tree-gap);
    /* The step the rows are placed at (`uiMetricsStore.listRow`): shorter left a dead gap between. */
    height: var(--h-row);
    padding: 0 var(--sp-5);
    font-size: var(--fs-dense);
    white-space: nowrap;
  }

  /* The columns of the heading above the list (FileList): the same grid, gap and padding,
     and the scrollbar's room kept whether it shows or not, so they line up (#33). */
  .row {
    display: grid;
    grid-template-columns: var(--file-grid);
    column-gap: var(--file-column-gap);
  }

  .pane :global(.scroll) {
    scrollbar-gutter: stable;
  }

  /* As wide as the table, not the pane: the list scrolls sideways exactly when the columns do
     not fit (FileList keeps the lists and the headings at one position). */
  .pane :global(.rows) {
    min-width: var(--file-table-width, 100%);
  }

  .cell {
    min-width: 0;
  }

  .cell.name,
  .cell.change {
    display: flex;
    align-items: center;
    gap: var(--tree-gap);
  }

  /* Grouped by directory, a file is one level in: its icon where a child's triangle goes. */
  .folder {
    padding-left: var(--tree-base);
  }

  .row.nested .cell.name {
    padding-left: calc(
      var(--tree-base) + var(--tree-step) + (var(--disclosure-glyph) - var(--file-icon)) / 2 - var(--sp-5)
    );
  }

  .row {
    background: none;
    border: 0;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: default;
  }

  /* By the row's place in the list (#41), before hover and selection, which cover it. */
  .row.striped,
  .folder.striped {
    background: var(--row-stripe);
  }

  .row:hover {
    background: var(--state-hover);
  }

  .row.marked {
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  /* A bar as well as a tint: two greys apart is not something everyone can see. */
  .row.selected {
    background: var(--state-selected);
    box-shadow: inset 2px 0 0 var(--selected-bar);
  }

  .folder {
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  .folder .count {
    margin-left: auto;
  }

  .state {
    flex: 0 1 auto;
    min-width: 0;
    color: var(--fg-secondary);
    font-size: var(--fs-header);
  }

  .state.danger {
    color: var(--status-danger);
  }

  .row.unchanged,
  .row.ignored,
  .row.assumeUnchanged,
  .row.skipped {
    color: var(--text-secondary);
  }

  /* Not `.renamed`: that is also the status class of the row, which then took this style. */
  .from {
    color: var(--status-ref);
    font-size: var(--fs-small);
  }

  .mode {
    flex: 0 0 auto;
    color: var(--status-modify);
    font-family: var(--font-mono);
    font-size: var(--fs-small);
  }

  .dir {
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }
</style>
