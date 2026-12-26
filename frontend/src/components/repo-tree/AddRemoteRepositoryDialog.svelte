<script lang="ts">
  import TemplateDialog from "$components/common/template/TemplateDialog.svelte";
  import { backendLabels } from "$lib/ipc/repo-rows";
  import { sshHost } from "$lib/ssh-repositories";

  let { onpick }: { onpick: (path: string | null) => void } = $props();

  let address = $state("");
  let checked = $state("");
  let host = $state<string | null>(null);
  let problem = $state<string | null>(null);
  const path = $derived(address.trim());
  const ready = $derived(path !== "" && path === checked && host !== null && problem === null);

  $effect(() => {
    const value = path;
    let active = true;
    checked = "";
    host = null;
    problem = null;
    if (!value) return;
    void backendLabels([value]).then(([label]) => {
      if (!active) return;
      if (label === "invalid SSH address") problem = "Enter a valid SSH address without a password.";
      host = sshHost(label);
      checked = value;
    }).catch((err) => {
      if (active) problem = String(err);
    });
    return () => { active = false; };
  });
</script>

<TemplateDialog
  title="Add Remote Repository"
  onclose={() => onpick(null)}
  status={problem ?? (checked !== "" && checked === path && !host ? "Enter an SSH repository address." : null)}
  actions={[
    { label: host ? `Open on ${host} through SSH` : "Open", primary: true, disabled: !ready, onclick: () => onpick(path) },
  ]}
>
  <label for="repository-address">SSH repository address</label>
  <input class="mono" id="repository-address" type="text" bind:value={address} spellcheck="false" data-autofocus
    placeholder="ssh://user@host/path or user@host:path" />
</TemplateDialog>
