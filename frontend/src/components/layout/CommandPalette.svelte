<script lang="ts">
  import { rankCommands, type PaletteCommand } from "$lib/palette";
  import MenuMark from "$components/common/MenuMark.svelte";
  import QuickPick from "$components/common/QuickPick.svelte";

  interface Props {
    commands: readonly PaletteCommand[];
    recent: readonly string[];
    onrun: (command: PaletteCommand) => void;
    onclose: () => void;
  }

  let { commands, recent, onrun, onclose }: Props = $props();

  let query = $state("");
  let cursor = $state(0);

  const shown = $derived(rankCommands(commands, query, recent));

  $effect(() => {
    void query;
    cursor = 0;
  });
</script>

<QuickPick
  title="Find command"
  label="Find a command"
  placeholder="Find a command…"
  width="min(560px, 80vw)"
  bind:query
  bind:cursor
  rows={shown}
  key={(command) => command.id}
  blocked={(command) => Boolean(command.unavailable)}
  checked={(command) => command.checked}
  note="Nothing matches “{query}”."
  onpick={onrun}
  {onclose}
>
  {#snippet row(command)}
    <span class={["title truncate", { blocked: command.unavailable }]}>{command.title}</span>
    {#if command.checked !== undefined}<MenuMark kind="radio" checked={command.checked} />{/if}
    {#if command.unavailable}
      <span class="why truncate">{command.unavailable}</span>
    {:else if command.shortcut}
      <span class="shortcut mono">{command.shortcut}</span>
    {/if}
  {/snippet}
</QuickPick>

<style>
  .title {
    flex: 1 1 auto;
    min-width: 0;
  }

  .title.blocked {
    color: var(--text-secondary);
  }

  .shortcut,
  .why {
    flex: 0 0 auto;
    color: var(--text-secondary);
    font-size: var(--fs-small);
  }

  .why {
    font-style: italic;
  }
</style>
