<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "$components/common/Icon.svelte";

  /** A choice shown as a card. The radio button underneath is a real one: Tab enters the
      group, the arrows move in it, Space picks. The whole card is its label. */
  interface Props {
    name: string;
    checked: boolean;
    title: string;
    hint?: string;
    /** Said in a tooltip and to a screen reader, not on the card. */
    tip?: string;
    onchange: () => void;
    /** The picture above the text, or beside it in a `row` card. */
    picture: Snippet;
    row?: boolean;
  }

  let { name, checked, title, hint, tip, onchange, picture, row = false }: Props = $props();
  const id = $props.id();
</script>

<label class={["card", { checked, row }]}>
  <input class="native" type="radio" {name} {checked} {onchange} aria-labelledby="{id}-title" aria-describedby={hint || tip ? `${id}-hint` : undefined} />
  <!-- The tip is not on the card: its radio button has the focus as the page opens, and that would show it. -->
  <span class="picture" aria-hidden="true" data-tip={tip}>{@render picture()}</span>
  <span class="text" data-tip={tip}>
    <span class="title" id="{id}-title">{title}</span>
    {#if hint}<span class="hint" id="{id}-hint">{hint}</span>{/if}
  </span>
  {#if tip}<span id="{id}-hint" hidden>{tip}</span>{/if}
  <span class="mark" aria-hidden="true"><Icon name="check" /></span>
</label>

<style>
  .card {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--surface-raised);
    border: 1px solid var(--divider);
    border-radius: var(--r-lg);
    overflow: hidden;
    cursor: default;
    transition:
      border-color var(--t-medium) var(--ease-out),
      box-shadow var(--t-medium) var(--ease-out),
      background-color var(--t-medium) var(--ease-out);
  }

  .card:hover {
    border-color: var(--text-muted);
    background: var(--state-hover);
  }

  /* A second pixel by shadow: a thicker border would move what is inside. */
  .card.checked {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }

  /* Right around the border of the picked card, so the two read as one ring. */
  .card:has(.native:focus-visible) {
    outline: 3px solid var(--focus-ring);
    outline-offset: 1px;
  }

  .native {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }

  .picture {
    display: block;
    flex: 1 1 auto;
    min-height: 0;
    padding: var(--sp-4) var(--sp-4) 0;
  }

  .text {
    display: flex;
    flex: 0 0 auto;
    align-items: baseline;
    gap: var(--sp-4);
    min-width: 0;
    padding: var(--sp-3) calc(var(--sp-7) + var(--sp-4)) var(--sp-3) var(--sp-4);
  }

  .title {
    color: var(--text-primary);
    font-weight: 600;
  }

  .hint {
    min-width: 0;
    color: var(--text-secondary);
    font-size: var(--fs-dense);
  }

  .mark {
    position: absolute;
    right: var(--sp-4);
    bottom: calc(var(--sp-3) + (var(--lh-ui) - 16px) / 2);
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--accent-solid);
    color: var(--fg-on-accent-solid);
    opacity: 0;
    transform: scale(0.7);
    transition:
      opacity var(--t-medium) var(--ease-out),
      transform var(--t-medium) var(--ease-out);
  }

  .mark :global(svg) {
    width: 10px;
    height: 10px;
    stroke-width: 2.4;
  }

  .checked .mark {
    opacity: 1;
    transform: none;
  }

  .row {
    flex-direction: row;
    align-items: center;
  }

  .row .picture {
    flex: 0 0 auto;
    padding: var(--sp-4) 0 var(--sp-4) var(--sp-4);
  }

  .row .text {
    flex: 1 1 auto;
    flex-direction: column;
    gap: var(--sp-1);
    padding: var(--sp-3) calc(var(--sp-7) + var(--sp-4)) var(--sp-3) var(--sp-5);
  }

  .row .mark {
    bottom: calc(50% - 8px);
  }
</style>
