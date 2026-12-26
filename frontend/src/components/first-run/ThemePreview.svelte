<script lang="ts">
  import { cssVariables, resolveTheme } from "$lib/theme";
  import type { FixedTheme } from "$lib/settings";

  /** Cogit in small, in the colors of `theme`: its own tokens are set on the drawing, so the
      theme of the window around it does not reach inside. */
  let { theme }: { theme: FixedTheme } = $props();

  const style = $derived(
    Object.entries(cssVariables(resolveTheme(theme).tokens))
      .map(([name, value]) => `${name}:${value}`)
      .join(";"),
  );

  const TOOLS = [0, 1, 2, 3, 4];
  const BRANCHES = [22, 30, 16, 26];
  const HISTORY = [58, 44, 66, 38, 52, 47];
  const FILES = [30, 22, 34];
  const DIFF = [
    { width: 74, side: "" },
    { width: 58, side: "del" },
    { width: 82, side: "add" },
    { width: 50, side: "add" },
    { width: 64, side: "" },
  ];
</script>

<svg viewBox="0 0 240 124" preserveAspectRatio="xMidYMid slice" {style}>
  <rect class="app" width="240" height="124" />
  <g class="toolbar">
    {#each TOOLS as at (at)}
      <rect class={at === 0 ? "accent" : "glyph"} x={8 + at * 13 + (at > 2 ? 8 : 0)} y="5" width="7" height="7" rx="1.5" />
    {/each}
    <rect class="input" x="180" y="4" width="52" height="9" rx="2" />
  </g>

  <rect class="panel" y="17" width="56" height="107" />
  <rect class="selected" y="21" width="56" height="10" />
  <rect class="accent" y="21" width="1.5" height="10" />
  <rect class="accent" x="6" y="23.5" width="5" height="5" rx="1" />
  <rect class="ink" x="15" y="24.5" width="30" height="3" rx="1.5" />
  <rect class="muted" x="6" y="35" width="5" height="5" rx="1" />
  <rect class="soft" x="15" y="36" width="24" height="3" rx="1.5" />
  <rect class="line" y="47" width="56" height="1" />
  {#each BRANCHES as width, at (at)}
    <circle class={["lane", `lane-${at}`]} cx="9" cy={56 + at * 11} r="2" />
    <rect class={at === 0 ? "ink" : "soft"} x="15" y={54.5 + at * 11} {width} height="3" rx="1.5" />
  {/each}

  <rect class="panel" x="57" y="17" width="117" height="62" />
  <rect class="selected" x="57" y="30" width="117" height="10" />
  <path class="edge edge-0" d="M66 25V75" />
  <path class="edge edge-1" d="M66 35C66 41 74 39 74 45V55C74 61 66 59 66 65" />
  {#each HISTORY as width, at (at)}
    {const side = $derived(at === 2 || at === 3)}
    <circle class={["lane", side ? "lane-1" : "lane-0"]} cx={side ? 74 : 66} cy={25 + at * 10} r="2.4" />
    <rect class={at < 2 ? "ink" : "soft"} x="82" y={23.5 + at * 10} {width} height="3" rx="1.5" />
  {/each}
  <rect class="badge" x="146" y="31.5" width="22" height="7" rx="1.5" />
  <rect class="badge-ink" x="150" y="34" width="14" height="2" rx="1" />

  <rect class="panel" x="175" y="17" width="65" height="62" />
  {#each FILES as width, at (at)}
    <rect class={["file", `file-${at}`]} x="181" y={23 + at * 11} width="5" height="6" rx="1" />
    <rect class="soft" x="191" y={24.5 + at * 11} {width} height="3" rx="1.5" />
  {/each}
  <rect class="button" x="203" y="65" width="31" height="9" rx="2" />

  <rect class="editor" x="57" y="80" width="183" height="44" />
  {#each DIFF as { width, side }, at (at)}
    {#if side}<rect class={["change", side]} x="57" y={82 + at * 8} width="183" height="8" />{/if}
    <rect class={["number", side]} x="62" y={84.5 + at * 8} width="6" height="3" rx="1" />
    <rect class="code" x={at === 0 || at === 4 ? 76 : 84} y={84.5 + at * 8} {width} height="3" rx="1.5" />
  {/each}

  <path class="border" d="M0 16.5H240M56.5 17V124M174.5 17V79M57 79.5H240" />
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    height: 100%;
  }

  .app { fill: var(--bg-app); }
  .panel { fill: var(--bg-panel); }
  .editor { fill: var(--bg-editor); }
  .input { fill: var(--bg-input); stroke: var(--border-strong); stroke-width: 0.6; }
  .selected { fill: var(--bg-selected); }
  .accent { fill: var(--accent); }
  .button { fill: var(--accent-solid); }
  .ink { fill: var(--fg-primary); }
  .soft { fill: var(--fg-secondary); opacity: 0.75; }
  .muted { fill: var(--fg-muted); }
  .glyph { fill: var(--fg-secondary); }
  .code { fill: var(--fg-primary); opacity: 0.7; }
  .number { fill: var(--diff-line-number); }
  .line { fill: var(--border); }
  .border { stroke: var(--border); fill: none; }

  .edge { fill: none; stroke-width: 1.4; }
  .edge-0 { stroke: var(--graph-lane-0); }
  .edge-1 { stroke: var(--graph-lane-1); }
  .lane-0 { fill: var(--graph-lane-0); }
  .lane-1 { fill: var(--graph-lane-1); }
  .lane-2 { fill: var(--graph-lane-2); }
  .lane-3 { fill: var(--graph-lane-3); }

  .badge { fill: var(--badge-branch-bg); }
  .badge-ink { fill: var(--badge-branch-fg); }
  .file-0 { fill: var(--status-warning); }
  .file-1 { fill: var(--status-success); }
  .file-2 { fill: var(--status-danger); }

  .change.add { fill: var(--diff-add-line); }
  .change.del { fill: var(--diff-del-line); }
  .number.add { fill: var(--status-success); }
  .number.del { fill: var(--status-danger); }
</style>
