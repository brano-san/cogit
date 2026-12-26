<script lang="ts">
  import { cssVariables, resolveTheme } from "$lib/theme";
  import type { FixedTheme } from "$lib/settings";
  import PanelSketch from "./PanelSketch.svelte";

  /** Cogit in small, in the colors of `theme`: its own tokens are set on the drawing, so the
      theme of the window around it does not reach inside. */
  let { theme }: { theme: FixedTheme } = $props();

  const style = $derived(
    Object.entries(cssVariables(resolveTheme(theme).tokens))
      .map(([name, value]) => `${name}:${value}`)
      .join(";"),
  );
</script>

<div class="app" {style}>
  <div class="toolbar"><i class="on"></i><i></i><i></i></div>
  <div class="panels">
    <div class="repositories"><PanelSketch panel="repositories" /></div>
    <div class="refs"><PanelSketch panel="refs" /></div>
    <div class="graph"><PanelSketch panel="graph" /></div>
    <div class="files"><PanelSketch panel="files" /></div>
    <div class="diff"><PanelSketch panel="diff" /></div>
  </div>
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    /* The card decides the height, not the drawings inside. */
    contain: size;
    background: var(--bg-app);
    border: 1px solid var(--border-strong);
    border-radius: var(--r-md);
    overflow: hidden;
  }

  .toolbar {
    display: flex;
    flex: 0 0 13px;
    align-items: center;
    gap: 5px;
    padding: 0 6px;
  }

  i {
    width: 5px;
    height: 5px;
    border-radius: 1px;
    background: var(--fg-secondary);
    opacity: 0.6;
  }

  i.on {
    background: var(--accent);
    opacity: 1;
  }

  .panels {
    display: grid;
    flex: 1 1 auto;
    grid-template: "repositories graph files" 34px "refs graph files" 19px "refs diff diff" minmax(0, 1fr) / 24% minmax(0, 1fr) 27%;
    gap: 1px;
    min-height: 0;
    padding-top: 1px;
    background: var(--border);
  }

  .panels > div {
    min-width: 0;
    min-height: 0;
    padding-top: 2px;
    background: var(--bg-panel);
    overflow: hidden;
  }

  .repositories { grid-area: repositories; }
  .refs { grid-area: refs; }
  .files { grid-area: files; }

  .panels > .graph,
  .panels > .diff {
    background: var(--bg-editor);
  }

  .graph { grid-area: graph; }
  .diff { grid-area: diff; }
</style>
