<script lang="ts">
  import EmptyState from "$components/common/EmptyState.svelte";
  import type { ConflictSide, EntryKind } from "$lib/ipc";
  import { sideTitle, wholeReason } from "$lib/conflict-kind";

  interface Props {
    path: string;
    saving: boolean;
    stale: boolean;
    onclose: () => void;
    base: string | null;
    ours: string | null;
    theirs: string | null;
    /** Binary or not UTF-8: the text above is a rendering, and writing it back corrupts. */
    binary?: boolean;
    /** A link or a submodule, named as such instead of "binary". */
    kind?: EntryKind;
    /** Over the size limit: the sides are not sent, so only taking one whole is offered. */
    tooLarge?: boolean;
    /** A side that deleted the file; read from the text unless the text was not sent. */
    missingOurs?: boolean;
    missingTheirs?: boolean;
    onresolve: (side: ConflictSide) => void;
    onresolveText: (text: string) => Promise<boolean>;
    /** Opens the Conflict Solver for this file. */
    onsolver?: () => void;
    /** Whether a hand edit is open and not saved, whenever that changes. */
    onunsaved?: (unsaved: boolean) => void;
  }

  let { path, saving, stale, onclose, base, ours, theirs, binary = false, kind = "regular", tooLarge = false, missingOurs, missingTheirs, onresolve, onresolveText, onsolver, onunsaved }: Props = $props();

  let editing = $state(false);
  let draft = $state("");

  $effect(() => onunsaved?.(editing));

  const oursGone = $derived(missingOurs ?? ours === null);
  const theirsGone = $derived(missingTheirs ?? theirs === null);

  const sides: { id: ConflictSide; label: string; text: string | null }[] = $derived([
    { id: "base", label: sideTitle(kind, "base"), text: base },
    { id: "ours", label: sideTitle(kind, "ours"), text: ours },
    { id: "theirs", label: sideTitle(kind, "theirs"), text: theirs },
  ]);

  function startEditing(from: string | null) {
    draft = from ?? "";
    editing = true;
  }

  async function save() {
    if (await onresolveText(draft)) editing = false;
  }
</script>

<div class="conflict">
  <div class="bar">
    <span class="path mono truncate">{path}</span>
    <span class="warn">conflicted</span>
    <span class="grow"></span>
    {#if editing}
      <button type="button" class="btn sm" disabled={saving} onclick={() => stale ? onclose() : (editing = false)}>Cancel</button>
      <button type="button" class="btn sm" disabled={saving || stale} onclick={save}>Save resolution</button>
    {:else}
      {#if onsolver}
        <button type="button" class="btn sm" disabled={saving} onclick={onsolver} title="Open the Conflict Solver for this file">Resolve…</button>
      {/if}
      <button
        type="button"
        class="btn sm"
        disabled={saving || binary || tooLarge}
        title={tooLarge
          ? "Too large to edit here: take one side whole"
          : binary
            ? wholeReason(kind, true)
            : undefined}
        onclick={() => startEditing(ours)}>Edit by hand</button
      >
      <button
        type="button"
        class="btn sm"
        disabled={saving}
        title={oursGone ? "Ours deleted the file: taking it deletes the file" : undefined}
        onclick={() => onresolve("ours")}>{oursGone ? "Take ours (delete)" : "Take ours"}</button
      >
      <button
        type="button"
        class="btn sm"
        disabled={saving}
        title={theirsGone ? "Theirs deleted the file: taking it deletes the file" : undefined}
        onclick={() => onresolve("theirs")}>{theirsGone ? "Take theirs (delete)" : "Take theirs"}</button
      >
    {/if}
  </div>

  {#if editing}
    {#if stale}<p role="status">Copy your edits, then cancel and reopen the conflict.</p>{/if}
    <textarea readonly={saving || stale} bind:value={draft} spellcheck="false" aria-label="Resolved content"></textarea>
  {:else}
    <div class="columns">
      {#each sides as side (side.id)}
        <div class="column" data-select-text="diff">
          <div class="head">{side.label}</div>
          {#if tooLarge}
            <EmptyState title="Too large to show here — take one side whole or use Resolve…." />
          {:else if side.text === null}
            <EmptyState title="Absent on this side." />
          {:else if binary}
            <EmptyState title={wholeReason(kind, true)} />
          {:else}
            <pre class="body mono">{side.text}</pre>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .conflict {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    flex: 0 0 auto;
    padding: var(--sp-3) var(--sp-4);
    border-bottom: 1px solid var(--divider);
    font-size: var(--fs-dense);
  }

  .path {
    flex: 0 1 auto;
    min-width: 0;
  }

  .warn {
    color: var(--status-delete);
    font-size: var(--fs-small);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }

  .grow {
    flex: 1 1 auto;
  }

  .columns {
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
  }

  .column {
    display: flex;
    flex-direction: column;
    flex: 1 1 33%;
    min-width: 0;
    border-right: 1px solid var(--divider);
  }

  .column:last-child {
    border-right: 0;
  }

  .head {
    flex: 0 0 auto;
    padding: var(--sp-3) var(--sp-4);
    background: var(--surface-raised);
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .body {
    flex: 1 1 auto;
    min-height: 0;
    margin: 0;
    padding: var(--sp-4);
    overflow: auto;
    font-size: var(--fs-code);
    white-space: pre;
    user-select: text;
  }

  textarea {
    flex: 1 1 auto;
    min-height: 0;
    margin: var(--sp-4);
    padding: var(--sp-4);
    background: var(--surface-input);
    color: var(--text-primary);
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    font-family: var(--font-mono);
    font-size: var(--fs-code);
    resize: none;
  }
</style>
