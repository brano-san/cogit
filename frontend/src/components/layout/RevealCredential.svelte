<script lang="ts">
  import TemplateDialog from "$components/common/template/TemplateDialog.svelte";
  import { revealCredential, type KnownCredential } from "$lib/ipc";
  import { onDestroy } from "svelte";

  let { entry, onclose }: { entry: KnownCredential; onclose: () => void } = $props();
  let password = $state("");
  let secret = $state<string | null>(null);
  let busy = $state(false);
  let status = $state<string | null>(null);
  let closed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  onDestroy(() => {
    closed = true;
    clearTimeout(timer);
    password = "";
    secret = null;
  });

  async function show() {
    if (busy || !password) return;
    busy = true;
    try {
      const reading = revealCredential(entry, password);
      password = "";
      const value = await reading;
      if (closed) return;
      if (value === null) status = "Wrong master password or sign-in no longer available.";
      else {
        status = "Hidden automatically after 20 seconds.";
        secret = value;
        timer = setTimeout(onclose, 20_000);
      }
    } catch (err) {
      status = String(err);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window onblur={onclose} />
<TemplateDialog title="Show Password" {onclose} {status}
  actions={secret === null ? [{ label: "Show", onclick: show, disabled: busy || !password, primary: true }] :
    [{ label: "Hide", onclick: onclose, primary: true }]}>
  <p class="sub">{entry.host}</p>
  {#if secret === null}
    <input class="text" type="password" aria-label="Master password" placeholder="Master password" autocomplete="off"
      data-autofocus="true" bind:value={password} disabled={busy} />
  {:else}
    <input class="text mono" type="text" readonly value={secret} aria-label="Stored secret" spellcheck="false" autocomplete="off" />
  {/if}
</TemplateDialog>
