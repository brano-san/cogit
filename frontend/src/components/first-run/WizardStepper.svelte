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
        <span class="dot" aria-hidden="true">{#if index < at}<Icon name="check" />{:else}{index + 1}{/if}</span>
        {step.title}
      </button>
    </li>
  {/each}
</ol>

<style>
  ol {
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
    height: var(--h-button);
    padding: 0 var(--sp-3);
    border-radius: var(--r-sm);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
    cursor: default;
  }

  .done button {
    cursor: default;
  }

  .done button:hover {
    background: var(--state-hover);
    color: var(--text-primary);
  }

  .current button {
    color: var(--text-primary);
    font-weight: 600;
  }

  .dot {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border: 1px solid var(--field-border);
    border-radius: 50%;
    font-size: var(--fs-tiny);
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
  }
</style>
