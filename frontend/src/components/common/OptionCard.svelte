<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "$components/common/Icon.svelte";
  import type { GlyphName } from "$lib/icons";

  /** A choice shown as a card. The radio button underneath is a real one: Tab enters the
      group, the arrows move in it, Space picks. The whole card is its label. */
  interface Props {
    name: string;
    checked: boolean;
    title: string;
    /** A small sign before the title. */
    icon?: GlyphName;
    hint?: string;
    /** Said in a tooltip and to a screen reader, not on the card. */
    tip?: string;
    onchange: () => void;
    /** The picture above the text, or beside it in a `row` card. */
    picture: Snippet;
    row?: boolean;
  }

  let { name, checked, title, icon, hint, tip, onchange, picture, row = false }: Props = $props();
  const id = $props.id();
</script>

<label class={["card", { checked, row }]}>
  <input class="native" type="radio" {name} {checked} {onchange} aria-labelledby="{id}-title" aria-describedby={hint || tip ? `${id}-hint` : undefined} />
  <!-- The tip is not on the card: its radio button has the focus as the page opens, and that would show it. -->
  <span class="picture" aria-hidden="true" data-tip={tip}>{@render picture()}</span>
  <span class="text" data-tip={tip}>
    <span class="title">{#if icon}<Icon name={icon} />{/if}<span id="{id}-title">{title}</span></span>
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
    border: 1px solid color-mix(in srgb, var(--divider) 75%, var(--surface-raised));
    border-radius: var(--r-lg);
    /* The frame of the picked card. It lies over the border, so nothing inside moves. */
    outline: 2px solid transparent;
    outline-offset: -2px;
    overflow: hidden;
    cursor: default;
    transition:
      border-color var(--t-medium) var(--ease-out),
      outline-color var(--t-medium) var(--ease-out),
      background-color var(--t-medium) var(--ease-out);
  }

  .card:hover {
    border-color: var(--text-muted);
    background: var(--state-hover);
  }

  .card:active {
    background: var(--state-selected);
  }

  .card.checked {
    border-color: transparent;
    outline-color: var(--accent);
  }

  /* The keyboard is here: a ring of its own, a gap away from the frame of the picked card. */
  .card:has(.native:focus-visible) {
    box-shadow:
      0 0 0 2px var(--surface-panel),
      0 0 0 4px var(--state-focus-ring);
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

  .title :global(svg) {
    width: 14px;
    height: 14px;
    margin-right: var(--sp-3);
    color: var(--text-secondary);
    vertical-align: -0.15em;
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
    /* The tick spans 4.5 to 12 of its grid of 16: its middle is a quarter of a unit low. */
    translate: 0 calc(-100% / 64);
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
