<script lang="ts" generics="T extends string">
  /** One of a few short choices, all in view. Real radio buttons underneath: Tab enters the
      group, the arrows move in it. */
  interface Props {
    name: string;
    options: readonly (readonly [T, string])[];
    value: T;
    onchange: (value: T) => void;
    /** Ids of the texts that name the group and explain what is picked. */
    labelledby: string;
    describedby?: string;
  }

  let { name, options, value, onchange, labelledby, describedby }: Props = $props();
</script>

<div class="segmented" role="radiogroup" aria-labelledby={labelledby} aria-describedby={describedby}>
  {#each options as [id, title] (id)}
    <label>
      <input class="native" type="radio" {name} checked={value === id} onchange={() => onchange(id)} aria-describedby={describedby} />
      <span class="segment">{title}</span>
    </label>
  {/each}
</div>

<style>
  .segmented {
    display: inline-grid;
    grid-auto-columns: 1fr;
    grid-auto-flow: column;
    box-sizing: border-box;
    height: var(--h-button);
    padding: 1px;
    background: var(--surface-input);
    border: 1px solid var(--field-border);
    border-radius: var(--r-md);
  }

  label {
    position: relative;
    display: flex;
    cursor: default;
  }

  .native {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }

  .segment {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    justify-content: center;
    padding: 0 var(--sp-5);
    border-radius: var(--r-sm);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
    line-height: 1;
    white-space: nowrap;
    transition:
      background-color var(--t-fast) var(--ease-out),
      color var(--t-fast) var(--ease-out);
  }

  label:hover .segment {
    color: var(--text-primary);
  }

  label:active .segment {
    background: var(--state-selected);
  }

  .native:checked + .segment {
    background: var(--state-pressed);
    color: var(--state-pressed-text);
  }

  .segmented:has(.native:focus-visible) {
    outline: 2px solid var(--state-focus-ring);
    outline-offset: 2px;
  }
</style>
