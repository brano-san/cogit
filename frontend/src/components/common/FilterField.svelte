<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLInputAttributes } from "svelte/elements";
  import Icon from "$components/common/Icon.svelte";

  /** The one field text is looked for with: a magnifier, the text, a ✕ once there is any.
      `panel` fits a panel's header or bar, `dialog` a form. Its width is its container's. */
  interface Props extends Omit<HTMLInputAttributes, "value" | "size" | "type" | "class" | "children"> {
    value: string;
    /** The field's own name; the placeholder unless told otherwise. */
    label?: string;
    size?: "panel" | "dialog";
    /** What was typed cannot be used or finds nothing. */
    broken?: boolean;
    /** The list below is narrowed by it. */
    active?: boolean;
    /** Switches and menus of the field, inside it on the right. */
    children?: Snippet;
  }

  let {
    value = $bindable(),
    placeholder,
    label = placeholder ?? undefined,
    size = "panel",
    broken = false,
    active = false,
    children,
    ...rest
  }: Props = $props();

  let input: HTMLInputElement | undefined = $state();

  export function focus() {
    input?.focus();
  }

  export function select() {
    input?.select();
  }
</script>

<div class={["field", size, { broken, active }]}>
  <label>
    <Icon name="search" />
    <input bind:this={input} bind:value type="search" {placeholder} aria-label={label} spellcheck="false" {...rest} />
  </label>
  {#if children}{@render children()}{/if}
</div>

<style>
  .field {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--sp-1);
    box-sizing: border-box;
    min-width: 0;
    height: var(--h-panel-field);
    padding: 0 var(--sp-2);
    background: var(--surface-input);
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    color: var(--text-secondary);
  }

  .dialog {
    height: var(--h-input);
    padding: 0 var(--sp-3);
  }

  .active {
    border-color: var(--status-ref);
  }

  /* A half-typed expression is normal; the field says so without an error anywhere. */
  .broken {
    border-color: var(--status-delete);
  }

  .field:has(input:focus-visible) {
    outline: 1px solid var(--state-focus-ring);
    outline-offset: -1px;
  }

  .broken:has(input:focus-visible) {
    outline-color: var(--status-delete);
  }

  label {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
    height: 100%;
  }

  .dialog label {
    gap: var(--sp-3);
  }

  .panel label > :global(svg) {
    width: 12px;
    height: 12px;
    stroke-width: 1.6;
  }

  .dialog label > :global(svg) {
    width: 14px;
    height: 14px;
    stroke-width: 1.4;
  }

  input {
    flex: 1 1 auto;
    min-width: 0;
    height: 100%;
    padding: 0;
    background: none;
    border: 0;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--fs-dense);
    text-overflow: ellipsis;
  }

  input:focus-visible {
    outline: none;
  }

  .field:has(input:disabled) {
    color: var(--fg-disabled);
  }
</style>
