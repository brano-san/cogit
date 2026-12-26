<script lang="ts">
  import Icon from "$components/common/Icon.svelte";
  import type { SetupFact } from "$lib/first-run";

  /** What was picked in the steps before, to look over: nothing here can be changed. */
  let { facts }: { facts: SetupFact[] } = $props();
</script>

<section aria-labelledby="first-run-facts">
  <h3 id="first-run-facts">Your setup</h3>
  <dl>
    {#each facts as fact (fact.name)}
      <div>
        <Icon name={fact.icon} />
        <dt>{fact.name}</dt>
        <dd>{fact.value}</dd>
      </div>
    {/each}
  </dl>
</section>

<style>
  section {
    margin-top: var(--sp-7);
  }

  h3 {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--fs-dense);
    font-weight: 600;
  }

  dl {
    display: grid;
    grid-auto-columns: minmax(0, 1fr);
    grid-auto-flow: column;
    gap: var(--sp-6);
    margin: var(--sp-4) 0 0;
    padding-top: var(--sp-5);
    border-top: 1px solid var(--divider);
  }

  div {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    column-gap: var(--sp-4);
  }

  div :global(svg) {
    grid-row: 1 / 3;
    width: 16px;
    height: 16px;
    color: var(--text-secondary);
  }

  dt {
    color: var(--text-secondary);
    font-size: var(--fs-header);
    line-height: 1.4;
  }

  dd {
    margin: 0;
    color: var(--text-primary);
    font-size: var(--fs-dense);
    line-height: 1.4;
  }
</style>
