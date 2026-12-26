<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "$components/common/Icon.svelte";
  import { meantToCopy } from "$lib/copy-click";
  import { CopyFeedback } from "$lib/copy-feedback.svelte";

  /** A value that copies itself on a click, and says so next to it. Its text can still be
      selected, and a link inside still opens. `what` names it: "Copy author". */
  let {
    text,
    what,
    title = `Click to copy the ${what}`,
    children,
  }: { text: string; what: string; title?: string; children: Snippet } = $props();

  const feedback = new CopyFeedback();

  function onclick(event: MouseEvent) {
    if (meantToCopy(event.target, getSelection()?.toString() ?? "")) void feedback.copy(text);
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.target !== event.currentTarget || (event.key !== "Enter" && event.key !== " ")) return;
    event.preventDefault();
    if (!event.repeat) void feedback.copy(text);
  }
</script>

<span class="copy-value" role="button" tabindex="0" {title} {onclick} {onkeydown}
  >{@render children()}<span class={["mark", feedback.state]} role="status"
    >{#if feedback.state === "failed"}Copy failed{:else if feedback.state === "copied"}<Icon name="check" /> Copied{/if}</span
  ></span
>

<style>
  .copy-value {
    padding: 1px var(--sp-1);
    margin: -1px calc(-1 * var(--sp-1));
    border-radius: var(--r-sm);
    cursor: pointer;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-box-decoration-break: clone;
    box-decoration-break: clone;
  }

  .copy-value:hover {
    background: var(--state-hover);
  }

  .mark {
    font-family: var(--font-ui);
    color: var(--status-add);
    user-select: none;
    white-space: nowrap;
  }

  .mark.failed {
    color: var(--status-delete);
  }

  .mark:not(:empty) {
    margin-left: var(--sp-2);
  }
</style>
