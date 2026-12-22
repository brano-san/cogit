<script lang="ts">
  import { untrack } from "svelte";
  import QuickPick from "$components/common/QuickPick.svelte";
  import type { Found, FoundKind } from "$lib/ipc";

  interface Props {
    results: readonly Found[];
    busy?: boolean;
    onquery: (text: string) => void;
    onpick: (item: Found) => void;
    onclose: () => void;
  }

  let { results, busy = false, onquery, onpick, onclose }: Props = $props();

  const TITLES: Record<FoundKind, string> = { branch: "Branches", tag: "Tags", commit: "Commits", file: "Files" };

  let query = $state("");
  let cursor = $state(0);

  const kinds = Object.keys(TITLES) as FoundKind[];
  const rows = $derived(
    busy || query.trim() === "" ? [] : kinds.flatMap((kind) => results.filter((item) => item.kind === kind)),
  );
  const note = $derived(
    busy
      ? "Searching…"
      : query.trim() === ""
        ? "Type a name, a hash, a commit message or part of a path."
        : `Nothing matches “${query}”.`,
  );

  $effect(() => {
    void results;
    cursor = 0;
  });

  // Only the query: whatever `onquery` happens to read must not start another search.
  $effect(() => {
    const text = query;
    untrack(() => onquery(text));
  });
</script>

<QuickPick
  title="Find object"
  label="Find an object"
  placeholder="Find a branch, tag, commit or file…"
  width="min(620px, 82vw)"
  bind:query
  bind:cursor
  {rows}
  key={(item) => item.kind + item.label + item.oid}
  group={(item) => TITLES[item.kind]}
  {note}
  {onpick}
  {onclose}
>
  {#snippet row(item)}
    <span class="label truncate">{item.label}</span>
    <span class="detail truncate">{item.detail}</span>
  {/snippet}
</QuickPick>

<style>
  .label {
    flex: 1 1 auto;
    min-width: 0;
  }

  .detail {
    flex: 0 1 auto;
    min-width: 0;
    color: var(--text-secondary);
    font-size: var(--fs-small);
  }
</style>
