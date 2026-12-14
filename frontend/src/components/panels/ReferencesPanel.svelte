<script lang="ts">
  import RefTree from "$components/branch-tree/RefTree.svelte";
  import type { RefNode, RefTreeInput } from "$lib/ref-nodes";
  import { refs } from "$stores/refs.svelte";
  import { repository } from "$stores/repository.svelte";
  import { worktrees } from "$stores/worktrees.svelte";

  interface Props {
    input: Omit<RefTreeInput, "filter" | "collapsed">;
    filter: string;
    /** Ticking a box changes which tips the graph walks, so the caller rebuilds it. */
    onvisible: () => void;
    onselect: (node: RefNode) => void;
    onactivate: (node: RefNode) => void;
    oncontext: (node: RefNode, x: number, y: number) => void;
    ongroupcontext: (nodes: RefNode[], x: number, y: number) => void;
    onhover?: (node: RefNode) => void;
    ondrop: (source: string, target: string, x: number, y: number) => void;
  }

  let { input, filter, onvisible, onselect, onactivate, oncontext, ongroupcontext, onhover, ondrop }: Props =
    $props();

  const sorted = $derived({
    ...input,
    filter,
    get collapsed() { return refs.collapsed; },
    sort: refs.sort,
    dates: refs.dates,
    worktrees: worktrees.entries,
    merges: refs.merges,
  });

  // A re-read of the repository hands over new ref arrays, so a moved tip is re-dated; a
  // status refresh keeps them, and costs no read.
  const repo = $derived(repository.current?.repo);
  const branches = $derived(repository.current?.branches);
  const tags = $derived(repository.current?.tags);
  $effect(() => {
    void [branches, tags];
    if (repo === undefined || refs.sort.dates === "off") return;
    void refs.loadDates(repo);
  });
  $effect(() => {
    void [branches, tags];
    if (repo !== undefined) void refs.loadOthers(repo);
  });
  // A string, not the object: a status refresh that hands over a new one moved nothing.
  const headOid = $derived.by(() => {
    const head = repository.current?.head;
    return head?.kind === "unborn" ? undefined : head?.oid;
  });
  $effect(() => {
    void [branches, headOid];
    if (repo !== undefined) void refs.loadMerges(repo);
  });
</script>

{#if repository.current}
  <RefTree
    input={sorted}
    visible={refs.visible}
    onvisible={(next) => {
      refs.set(next);
      onvisible();
    }}
    oncollapse={(id) => refs.collapse(id)}
    {onselect}
    {onactivate}
    {oncontext}
    {ongroupcontext}
    {onhover}
    {ondrop}
  />
{/if}
