import { confirmation } from "$stores/confirm.svelte";
import { hooks } from "$stores/hooks.svelte";
import { networkDialog } from "$stores/network-dialog.svelte";
import { prompt } from "$stores/prompt.svelte";
import { rebaseDialog } from "$stores/rebase-dialog.svelte";
import { refDialogs } from "$stores/ref-dialogs.svelte";
import { remoteDialogs } from "$stores/remote-dialogs.svelte";
import { remoteOps } from "$stores/remote-ops.svelte";
import { patches } from "$stores/patches.svelte";
import { stashDialog } from "$stores/stash-dialog.svelte";

/** What is asked or edited about the repository on screen, closed when the panels leave
    it: answered afterwards, it would act on the repository shown by then. */
export function leaveRepositoryDialogs(): void {
  confirmation.answer(false);
  prompt.cancel();
  stashDialog.cancel();
  hooks.close();
  refDialogs.close();
  remoteOps.close();
  remoteDialogs.close();
  patches.close();
  networkDialog.close();
  rebaseDialog.close();
}
