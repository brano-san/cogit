<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import UnsavedDialog from "$components/common/UnsavedDialog.svelte";
  import { closeGuard } from "$lib/child-window";
  import { diffEdit } from "$stores/diff-edit.svelte";
  import { unsavedPrompt } from "$stores/unsaved-prompt.svelte";

  /** For a child window with the diff editor in it: the ✕, Esc, Ctrl+W and Close all end
      here, so unsaved edits are saved or dropped on purpose before the window goes. */
  $effect(() => {
    const guard = closeGuard(
      () => diffEdit.dirty,
      async () => {
        const opened = diffEdit.opened;
        if (!opened) return true;
        const choice = await unsavedPrompt.ask("Unsaved Edits", opened.path);
        if (choice === "cancel") return false;
        if (choice === "save") return diffEdit.save(diffEdit.currentText());
        return true;
      },
    );
    const pending = getCurrentWindow().onCloseRequested(guard);
    return () => void pending.then((stop) => stop()).catch(() => {});
  });
</script>

{#if unsavedPrompt.open}
  <UnsavedDialog
    title={unsavedPrompt.open.title}
    path={unsavedPrompt.open.path}
    cancellable={unsavedPrompt.open.cancellable}
    onanswer={(choice) => unsavedPrompt.answer(choice)}
  />
{/if}
