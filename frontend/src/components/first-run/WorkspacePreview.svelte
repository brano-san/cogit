<script lang="ts">
  import { fade } from "svelte/transition";
  import { PANEL_TITLES } from "$lib/app-commands";
  import type { PanelId, PerspectiveId } from "$lib/perspectives";
  import { reducedMotion } from "$lib/tab-slide";
  import { panelBoxes, type WindowLayout } from "$lib/window-layout";

  /** The panels of a layout in the proportions it opens with. The large one names them and
      moves them from one arrangement to the next; `small` is the sign on a card. */
  let { layout, perspective, small = false }: { layout: WindowLayout; perspective: PerspectiveId; small?: boolean } = $props();

  const boxes = $derived(panelBoxes(layout, perspective));

  const ROWS: Record<PanelId, number[]> = {
    repositories: [62, 48, 70],
    worktrees: [54],
    refs: [44, 66, 52, 60, 40],
    graph: [58, 72, 46, 64, 52, 68, 44, 60],
    files: [66, 50, 74, 58],
    commit: [80, 56],
    diff: [52, 70, 44, 62, 56, 48, 66, 40, 58, 50, 64, 46],
  };
  /** Which lines of the diff read as removed and added. */
  const CHANGED: Record<number, string> = { 1: "del", 2: "add", 3: "add", 7: "del", 8: "add" };
  const drawn = $derived(small ? 0 : 140);
</script>

<div class={["window", { small }]}>
  {#each boxes as box (box.panel)}
    <div
      class={["panel", box.panel]}
      style:left="{box.left * 100}%"
      style:top="{box.top * 100}%"
      style:width="{box.width * 100}%"
      style:height="{box.height * 100}%"
      transition:fade={{ duration: reducedMotion() ? 0 : drawn }}
    >
      <div class="inside">
        {#if !small}
          <span class="name">{box.panel === "commit" ? "Commit" : PANEL_TITLES[box.panel]}</span>
          <span class="rows">
            {#each ROWS[box.panel] as width, at (at)}
              <span class={["line", box.panel === "diff" && CHANGED[at]]}><i style:width="{width}%"></i></span>
            {/each}
          </span>
        {/if}
      </div>
    </div>
  {/each}
</div>

<style>
  .window {
    position: relative;
    width: 100%;
    height: 100%;
    background: var(--border-strong);
    border: 1px solid var(--border-strong);
    border-radius: var(--r-md);
    overflow: hidden;
  }

  .panel {
    position: absolute;
    padding: 0.5px;
    transition:
      left var(--t-dialog) var(--ease-out),
      top var(--t-dialog) var(--ease-out),
      width var(--t-dialog) var(--ease-out),
      height var(--t-dialog) var(--ease-out);
  }

  .inside {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--surface-panel);
    overflow: hidden;
  }

  .graph .inside,
  .diff .inside {
    background: var(--surface-editor);
  }

  .small .graph .inside {
    background: color-mix(in srgb, var(--accent) 45%, var(--surface-panel));
  }

  .small .diff .inside {
    background: color-mix(in srgb, var(--accent) 22%, var(--surface-panel));
  }

  .name {
    flex: 0 0 auto;
    padding: var(--sp-1) var(--sp-2);
    border-bottom: 1px solid var(--divider);
    background: var(--surface-raised);
    color: var(--text-secondary);
    font-size: var(--fs-tiny);
    line-height: 1.4;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rows {
    flex: 1 1 auto;
    min-height: 0;
    padding: var(--sp-2) 0;
    overflow: hidden;
  }

  .line {
    display: flex;
    align-items: center;
    height: 9px;
    padding: 0 var(--sp-2);
  }

  .line i {
    height: 3px;
    border-radius: 2px;
    background: var(--text-muted);
    opacity: 0.45;
  }

  .graph .line::before {
    content: "";
    flex: 0 0 auto;
    width: 5px;
    height: 5px;
    margin-right: var(--sp-3);
    border-radius: 50%;
    background: var(--accent);
  }

  .line.add { background: var(--diff-add-line); }
  .line.del { background: var(--diff-del-line); }
</style>
