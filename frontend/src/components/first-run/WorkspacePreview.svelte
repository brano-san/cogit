<script lang="ts">
  import { fade } from "svelte/transition";
  import { PANEL_TITLES } from "$lib/app-commands";
  import type { PerspectiveId } from "$lib/perspectives";
  import { reducedMotion } from "$lib/tab-slide";
  import { panelBoxes, type WindowLayout } from "$lib/window-layout";
  import PanelSketch from "./PanelSketch.svelte";

  /** The panels of a layout in the proportions it opens with. The large one names them and
      moves them from one arrangement to the next; `small` is the sign on a card. */
  let { layout, perspective, small = false }: { layout: WindowLayout; perspective: PerspectiveId; small?: boolean } = $props();

  const boxes = $derived(panelBoxes(layout, perspective));
  const drawn = $derived(small || reducedMotion() ? 0 : 140);
</script>

<div class={["window", { small }]}>
  {#each boxes as box (box.panel)}
    <div
      class={["panel", box.panel]}
      style:left="{box.left * 100}%"
      style:top="{box.top * 100}%"
      style:width="{box.width * 100}%"
      style:height="{box.height * 100}%"
      transition:fade={{ duration: drawn }}
    >
      <div class="inside">
        {#if !small}
          <span class="name">{box.panel === "commit" ? "Commit" : PANEL_TITLES[box.panel]}</span>
          <div class="rows"><PanelSketch panel={box.panel} /></div>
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
    background: var(--splitter-track);
    border: 1px solid var(--field-border);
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
    padding: var(--sp-1) 0 var(--sp-1) var(--sp-3);
    background: var(--surface-panel);
    color: var(--text-primary);
    font-size: var(--fs-small);
    line-height: 1.5;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .rows {
    flex: 1 1 auto;
    min-height: 0;
    padding-top: var(--sp-1);
    overflow: hidden;
  }
</style>
