<script lang="ts">
  import EmptyState from "$components/common/EmptyState.svelte";
  import { untrack } from "svelte";
  import DiffEditPane from "$components/diff/DiffEditPane.svelte";
  import UnsavedEdits from "$components/diff/UnsavedEdits.svelte";
  import ChildWindow from "$components/layout/ChildWindow.svelte";
  import { onDiskChange } from "$lib/child-window";
  import { closeThisWindow } from "$lib/ipc";
  import { diffEdit } from "$stores/diff-edit.svelte";

  /** Edit (F-722): one working-tree file in the built-in editor, alone, in its own window.
      Saving writes the file in its own shape; the main window reads its lists again from
      the watcher, which sees the write. */
  const params = new URLSearchParams(window.location.search);
  const repo = Number(params.get("repo"));
  const path = params.get("path") ?? "";
  const valid = Number.isInteger(repo) && repo > 0 && path !== "";

  $effect(() => {
    if (valid) untrack(() => void diffEdit.start(repo as never, { kind: "workTreeVsIndex" }, path));
  });

  // Changed on disk: a clean editor follows, a dirty one offers Reload / Keep Mine.
  $effect(() => (valid ? onDiskChange(repo, () => void diffEdit.diskChanged()) : undefined));

  const name = path.slice(path.lastIndexOf("/") + 1);
  const title = $derived(`${name}${diffEdit.dirty ? " *" : ""} — Edit — Cogit`);
</script>

<ChildWindow {title} />
<UnsavedEdits />

<div class="window">
  {#if valid}
    <DiffEditPane doneLabel="Close" ondone={() => void closeThisWindow()} />
  {:else}
    <EmptyState title="This window needs a file to edit. Open it with Edit on a file in the Files panel." />
  {/if}
</div>

<style>
  .window {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg-editor);
  }
</style>
