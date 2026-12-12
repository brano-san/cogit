<script lang="ts">
  import TemplateDialog from "$components/common/template/TemplateDialog.svelte";
  import { revealCredential, type KnownCredential } from "$lib/ipc";
  import { onDestroy, tick } from "svelte";

  let { entry, onclose }: { entry: KnownCredential; onclose: () => void } = $props();
  let password = $state("");
  let secret = $state<string | null>(null);
  let busy = $state(false);
  let status = $state<string | null>(null);
  let closed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  let field = $state<HTMLInputElement>();

  function clear() {
    closed = true;
    clearTimeout(timer);
    password = "";
    secret = null;
    if (field) field.value = "";
  }

  onDestroy(clear);

  function hide() {
    if (closed) return;
    clear();
    onclose();
  }

  async function show() {
    if (closed || busy || !password || secret !== null) return;
    status = null;
    busy = true;
    try {
      const reading = revealCredential(entry, password);
      password = "";
      const value = await reading;
      if (closed) return;
      if (value === null) status = "Wrong master password or sign-in no longer available.";
      else {
        secret = value;
        timer = setTimeout(hide, 20_000);
      }
    } catch (err) {
      if (!closed) status = String(err);
    } finally {
      busy = false;
      await tick();
      if (!closed) field?.focus();
    }
  }
</script>

<svelte:window onblur={hide} />
<svelte:document onvisibilitychange={() => { if (document.hidden) hide(); }} />
<TemplateDialog title="Show Password" onclose={hide} {status}
  actions={secret === null ? [{ label: "Show", onclick: show, disabled: busy || !password, primary: true }] :
    [{ label: "Hide", onclick: hide, primary: true }]}>
  <p class="sub">{entry.host}</p>
  {#if secret === null}
    <input class="text" type="password" aria-label="Master password" placeholder="Master password" autocomplete="off"
      data-autofocus="true" bind:this={field} bind:value={password} disabled={busy} />
  {:else}
    <p class="sub" role="status">Hidden automatically after 20 seconds.</p>
    <input class="text mono" bind:this={field} type="text" readonly value={secret} aria-label="Stored secret" spellcheck="false" autocomplete="off" />
  {/if}
</TemplateDialog>
