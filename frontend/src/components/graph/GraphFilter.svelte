<script lang="ts">
  import FilterField from "$components/common/FilterField.svelte";
  import { untrack } from "svelte";
  import { formatQuery, parseQuery, sameQuery } from "$lib/query";
  import type { CommitQuery } from "$lib/ipc";
  import FilterPatterns from "$components/graph/FilterPatterns.svelte";
  import { graphFilter } from "$stores/graph-filter.svelte";

  interface Props {
    onchange: (query: CommitQuery) => void;
    matches?: number;
    /** The filter the graph is loaded with, wherever it was set: here or by File ▸ Log. */
    query: CommitQuery;
  }

  let { onchange, matches, query }: Props = $props();

  // svelte-ignore state_referenced_locally
  graphFilter.text = formatQuery(query);

  const active = $derived(!sameQuery(query, parseQuery("")));
  const fieldsKey = $derived(graphFilter.fields.join());
  const fields = $derived.by(() => {
    void fieldsKey;
    return untrack(() => graphFilter.fields);
  });

  // One source for the field and the graph: a filter set elsewhere shows here, with its
  // count and ✕, instead of an empty field over a filtered graph.
  $effect(() => {
    const now = query;
    untrack(() => {
      if (!sameQuery(parseQuery(graphFilter.text, graphFilter.fields), now)) graphFilter.text = formatQuery(now);
    });
  });

  // A switch changes where the text is looked for: the graph follows at once.
  $effect(() => {
    const on = fields;
    untrack(() => {
      if (query.text == null) return;
      const next = parseQuery(graphFilter.text, on);
      if (!sameQuery(next, query)) onchange(next);
    });
  });

  let typing: ReturnType<typeof setTimeout> | undefined;

  function apply() {
    clearTimeout(typing);
    const next = parseQuery(graphFilter.text, fields);
    if (!sameQuery(next, query)) onchange(next);
  }

  function usePattern(pattern: string) {
    graphFilter.text = pattern;
    apply();
  }

  function reset() {
    clearTimeout(typing);
    graphFilter.text = "";
    if (active) onchange(parseQuery(""));
  }

  function oninput() {
    clearTimeout(typing);
    if (graphFilter.text === "" && active) reset();
    else typing = setTimeout(apply, 150);
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Enter") apply();
    if (event.key === "Escape" && (graphFilter.text !== "" || active)) reset();
  }
</script>

<div class="filter">
  {#if active}
    <span class="count tabular">{matches ?? 0}</span>
  {/if}
  <div class="box">
    <FilterField
      {active}
      bind:value={graphFilter.text}
      {onkeydown}
      {oninput}
      onblur={apply}
      placeholder="Filter commits"
      label="Filter commits"
      title="Looks for the text in the fields switched on under the field. author:, path:, oid:, since: and until: take a value of their own."
    >
      <FilterPatterns onpick={usePattern} />
    </FilterField>
  </div>
</div>

<style>
  .filter {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .box {
    display: flex;
    width: var(--w-panel-filter-max);
  }

  .count {
    color: var(--status-ref);
    font-size: var(--fs-header);
  }
</style>
