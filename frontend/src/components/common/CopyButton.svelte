<script lang="ts">
  import Icon from "$components/common/Icon.svelte";
  import { CopyFeedback } from "$lib/copy-feedback.svelte";

  /** The one copy button: its label turns into "Copied" with a check mark, or "Copy failed",
      for a moment (`CopyFeedback`), and nothing floats outside it. `text` is read on click, so a
      function sees the selection of that moment. `icon`: two sheets instead of the label, which
      becomes the tooltip; the sheets turn into the check mark. */
  let {
    text,
    label = "Copy",
    icon = false,
    class: cls = "",
  }: {
    text: string | (() => string | Promise<string>);
    label?: string;
    icon?: boolean;
    class?: string;
  } = $props();

  const feedback = new CopyFeedback();
  const shown = $derived(feedback.label(label));

  /** Also for a shortcut, so the button answers it the same way. */
  export function copy() {
    void feedback.copy(typeof text === "function" ? Promise.resolve().then(text) : text);
  }
</script>

<button
  type="button"
  class={cls}
  class:failed={feedback.state === "failed"}
  aria-label={shown}
  title={icon ? shown : undefined}
  onclick={copy}
>
  {#if icon}
    {#if feedback.state === "copied"}
      <Icon name="check" />
    {:else}
      <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.3"
        ><rect x="5.5" y="5.5" width="8" height="8" rx="1.5" /><path d="M10.5 3.5V3A1.5 1.5 0 0 0 9 1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" /></svg
      >
    {/if}
  {:else}
    {shown}{#if feedback.state === "copied"} <Icon name="check" />{/if}
  {/if}
</button>

<style>
  button {
    --icon-size: 14px;
  }

  .failed {
    color: var(--status-delete);
  }
</style>
