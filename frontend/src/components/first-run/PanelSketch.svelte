<script lang="ts">
  import type { PanelId } from "$lib/perspectives";

  /** What a panel holds, drawn in rows of 10 px. Theme tokens only, no aliases: an alias is
      resolved on the root, so the palette a theme card sets on itself would not reach it. */
  let { panel }: { panel: PanelId } = $props();

  const PITCH = 10;
  const LIST = { repositories: [58, 42, 52], worktrees: [54, 38], refs: [44, 58, 36, 50], files: [58, 42, 52] };
  const list = $derived(panel in LIST ? LIST[panel as keyof typeof LIST] : []);

  /** Width of the subject, and whether the commit is on the side branch. */
  const COMMITS: [number, boolean][] = [
    [58, false], [44, false], [62, true], [40, true], [54, false], [48, false], [60, false], [42, true],
    [52, false], [64, false], [46, false], [56, true], [40, true], [60, true], [50, false], [44, false],
    [58, false], [48, false], [62, false], [42, false], [54, false], [46, false], [60, false], [50, false],
  ];
  /** The rows a side branch joins and leaves the main line at. */
  const BRANCHES = [[1, 4], [6, 8], [10, 14]] as const;
  const MAIN = 9;
  const SIDE = 18;
  const y = (row: number) => row * PITCH + PITCH / 2;
  const branch = BRANCHES.map(
    ([top, bottom]) =>
      `M${MAIN} ${y(top)}C${MAIN} ${y(top) + 5} ${SIDE} ${y(top) + 5} ${SIDE} ${y(top + 1)}V${y(bottom - 1)}` +
      `C${SIDE} ${y(bottom) - 5} ${MAIN} ${y(bottom) - 5} ${MAIN} ${y(bottom)}`,
  ).join("");

  const CODE: [number, "" | "add" | "del"][] = [
    [46, ""], [38, "del"], [52, "add"], [66, "add"], [60, ""], [42, ""], [56, ""], [34, ""], [62, ""], [48, ""],
    [40, "del"], [58, "add"], [44, ""], [64, ""], [36, ""], [54, ""], [50, ""], [42, ""], [60, ""], [38, ""],
    [56, ""], [46, ""], [62, ""], [40, ""], [52, ""], [48, ""],
  ];
</script>

<svg width="100%" height="100%">
  {#if panel === "graph"}
    <rect class="selected" y={PITCH} width="100%" height={PITCH} />
    <path class="edge side" d={branch} />
    <path class="edge" d="M{MAIN} {y(0)}V{y(COMMITS.length)}" />
    {#each COMMITS as [width, side], row (row)}
      <circle class={{ side }} cx={side ? SIDE : MAIN} cy={y(row)} r="2.5" />
      <rect class={["text", { strong: row === 1 }]} x="28" y={y(row) - 1.5} width="{width}%" height="3" rx="1.5" />
    {/each}
  {:else if panel === "diff"}
    {#each CODE as [width, change], row (row)}
      {#if change}<rect class={change} y={row * PITCH} width="100%" height={PITCH} />{/if}
      <rect class="number" x="6" y={y(row) - 1.5} width="6" height="3" rx="1.5" />
      <rect class="text" x="20" y={y(row) - 1.5} width="{width}%" height="3" rx="1.5" />
    {/each}
  {:else if panel === "commit"}
    <rect class="text" x="6" y={y(0) - 1.5} width="68%" height="3" rx="1.5" />
    <rect class="text" x="6" y={y(1) - 1.5} width="44%" height="3" rx="1.5" />
  {:else}
    {#if panel === "repositories"}<rect class="selected" width="100%" height={PITCH} />{/if}
    {#each list as width, row (row)}
      {#if panel === "refs"}
        <circle class={`lane-${row}`} cx="8.5" cy={y(row)} r="2" />
      {:else}
        <rect
          class={panel === "files" ? `file-${row}` : ["mark", { accent: row === 0 && panel === "repositories" }]}
          x="6"
          y={y(row) - 2.5}
          width="5"
          height="5"
          rx="1"
        />
      {/if}
      <rect class={["text", { strong: row === 0 && panel === "repositories" }]} x="16" y={y(row) - 1.5} width="{width}%" height="3" rx="1.5" />
    {/each}
  {/if}
</svg>

<style>
  /* Whole rows only: a row cut in half at the bottom reads as a defect. */
  svg {
    display: block;
    height: round(down, 100%, 10px);
  }

  .text { fill: var(--fg-secondary); opacity: 0.6; }
  .text.strong { fill: var(--fg-primary); opacity: 0.9; }
  .mark { fill: var(--fg-secondary); opacity: 0.6; }
  .mark.accent { fill: var(--accent); opacity: 1; }
  .selected { fill: var(--bg-selected); }

  .edge { fill: none; stroke: var(--graph-lane-0); stroke-width: 1.5; }
  .edge.side { stroke: var(--graph-lane-1); }
  circle { fill: var(--graph-lane-0); }
  circle.side, .lane-1 { fill: var(--graph-lane-1); }
  .lane-2 { fill: var(--graph-lane-2); }
  .lane-3 { fill: var(--graph-lane-3); }

  .file-0 { fill: var(--status-warning); }
  .file-1 { fill: var(--status-success); }
  .file-2 { fill: var(--status-danger); }

  .number { fill: var(--diff-line-number); opacity: 0.6; }
  .add { fill: var(--diff-add-line); }
  .del { fill: var(--diff-del-line); }
</style>
