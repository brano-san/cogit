<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "$components/common/Icon.svelte";
  import type { GlyphName } from "$lib/icons";

  /** One yes-or-no preference with room to explain itself. The whole row is the label of its
      switch, which is a real checkbox underneath. */
  interface Props {
    icon: GlyphName;
    title: string;
    checked: boolean;
    onchange: (checked: boolean) => void;
    children: Snippet;
  }

  let { icon, title, checked, onchange, children }: Props = $props();
  const id = $props.id();
</script>

<label class="row">
  <span class="icon" aria-hidden="true"><Icon name={icon} /></span>
  <span class="text">
    <span class="title" id="{id}-title">{title}</span>
    <span class="hint" id="{id}-hint">{@render children()}</span>
  </span>
  <input
    class="native"
    type="checkbox"
    role="switch"
    {checked}
    aria-labelledby="{id}-title"
    aria-describedby="{id}-hint"
    onchange={(event) => onchange(event.currentTarget.checked)}
  />
  <span class="switch" aria-hidden="true"></span>
</label>

<style>
  .row {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--sp-6);
    padding: calc(var(--sp-6) + var(--sp-2)) var(--sp-6);
    background: var(--surface-raised);
    border: 1px solid var(--divider);
    border-radius: var(--r-lg);
    cursor: default;
    transition:
      border-color var(--t-medium) var(--ease-out),
      background-color var(--t-medium) var(--ease-out);
  }

  .row:hover {
    border-color: var(--text-muted);
    background: var(--state-hover);
  }

  .row:active {
    background: var(--state-selected);
  }

  .row:has(.native:focus-visible) {
    outline: 2px solid var(--state-focus-ring);
    outline-offset: 2px;
  }

  .icon {
    display: grid;
    flex: 0 0 auto;
    place-items: center;
    width: var(--sp-8);
    height: var(--sp-8);
    background: color-mix(in srgb, var(--accent) 14%, var(--surface-raised));
    border-radius: var(--r-lg);
    color: color-mix(in srgb, var(--accent) 65%, var(--text-primary));
  }

  .icon :global(svg) {
    width: 18px;
    height: 18px;
  }

  .text {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-width: 0;
  }

  .title {
    color: var(--text-primary);
    font-weight: 600;
  }

  .hint {
    margin-top: var(--sp-1);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
    line-height: 1.5;
    text-wrap: pretty;
  }

  .native {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }

  .switch {
    position: relative;
    flex: 0 0 auto;
    width: 36px;
    height: 20px;
    background: var(--surface-input);
    border: 1px solid var(--field-border);
    border-radius: 10px;
    transition:
      background-color var(--t-medium) var(--ease-out),
      border-color var(--t-medium) var(--ease-out);
  }

  .switch::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    background: var(--text-secondary);
    border-radius: 50%;
    transition:
      transform var(--t-medium) var(--ease-out),
      background-color var(--t-medium) var(--ease-out);
  }

  .native:checked + .switch {
    background: var(--accent-solid);
    border-color: var(--accent-solid);
  }

  .native:checked + .switch::after {
    background: var(--fg-on-accent-solid);
    transform: translateX(16px);
  }
</style>
