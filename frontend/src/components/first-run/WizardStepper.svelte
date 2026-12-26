<script lang="ts">
  import Icon from "$components/common/Icon.svelte";

  /** Where the setup is. A step already done can be opened again; one ahead cannot. */
  interface Props {
    steps: readonly { id: string; title: string }[];
    at: number;
    onpick: (at: number) => void;
  }

  let { steps, at, onpick }: Props = $props();
</script>

<ol aria-label="Setup steps">
  {#each steps as step, index (step.id)}
    <li class={{ done: index < at, current: index === at }}>
      <button
        type="button"
        disabled={index > at}
        aria-current={index === at ? "step" : undefined}
        aria-label="Step {index + 1} of {steps.length}: {step.title}{index < at ? ', done' : ''}"
        onclick={() => { if (index < at) onpick(index); }}
      >
        <span class="dot" aria-hidden="true">{#if index < at}<Icon name="check" />{:else}<span class="digit">{index + 1}</span>{/if}</span>
        <span class="name" data-text={step.title}><span class="label">{step.title}</span></span>
      </button>
    </li>
  {/each}
</ol>

<style>
  /* A layer starts on a whole device pixel. The steps share one, or a dialog half a pixel off
     would round a circle one way and its digit the other; each circle has one more, for the
     titles before it end anywhere. The background keeps the text as sharp as around it. */
  ol,
  .dot {
    will-change: transform;
  }

  ol {
    background: var(--chrome-bg);
    display: flex;
    align-items: center;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
  }

  li + li::before {
    content: "";
    width: var(--sp-6);
    height: 1px;
    margin: 0 var(--sp-1);
    background: var(--field-border);
  }

  button {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--r-sm);
    color: color-mix(in srgb, var(--text-primary) 35%, var(--text-secondary));
    font-size: var(--fs-dense);
    line-height: 1;
    cursor: default;
  }

  .done button {
    color: var(--text-primary);
  }

  .done button:hover {
    background: var(--state-hover);
  }

  .done button:active {
    background: var(--state-selected);
  }

  .current button {
    color: var(--text-primary);
    font-weight: 600;
  }

  /* As wide as when it is the current one, so the steps do not shift. */
  .name {
    display: inline-grid;
  }

  /* The box of the text is its capitals, whatever room the font keeps above and below them:
     what is centered is the middle of the glyphs. */
  .digit,
  .label {
    display: block;
    text-box: trim-both cap alphabetic;
  }

  .name::after {
    content: attr(data-text) / "";
    height: 0;
    font-weight: 600;
    visibility: hidden;
  }

  /* 20px, and the 4px above it, are whole numbers of device pixels at 125, 150 and 200 % too:
     all circles come out alike. */
  .dot {
    display: grid;
    flex: 0 0 auto;
    place-items: center;
    width: 20px;
    height: 20px;
    box-sizing: border-box;
    border: 1px solid var(--text-secondary);
    border-radius: 50%;
    font-size: var(--fs-header);
    font-weight: 600;
    line-height: 1;
  }

  .current .dot {
    background: var(--accent-solid);
    border-color: var(--accent-solid);
    color: var(--fg-on-accent-solid);
  }

  .done .dot {
    border-color: var(--accent);
    color: var(--accent);
  }

  .dot :global(svg) {
    width: 10px;
    height: 10px;
    stroke-width: 2.2;
    /* The tick spans 4.5 to 12 of its grid of 16: its middle is a quarter of a unit low. */
    translate: 0 calc(-100% / 64);
  }
</style>
