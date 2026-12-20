<script lang="ts">
  import { listKey, pageRows, pressOf } from "$lib/list-keys";
  import { ON_MAC } from "$lib/platform";
  import EmptyState from "$components/common/EmptyState.svelte";
  import { describeCandidate } from "$lib/investigate/origin";
  import type { InvestigateSession } from "$lib/investigate/session.svelte";

  /** DeepGit's Origin Candidates view: every plausible source, the best one chosen. */
  interface Props {
    session: InvestigateSession;
  }

  let { session }: Props = $props();

  const blockPath = $derived(session.query?.previous?.path ?? session.query?.path ?? "");

  function onkeydown(event: KeyboardEvent) {
    const count = session.report?.candidates.length ?? 0;
    const list = event.currentTarget as HTMLElement;
    const rows = list.querySelectorAll<HTMLElement>('[role="option"]');
    const action = listKey(pressOf(event, ON_MAC), count ? session.chosen : null, count, pageRows(list, rows[0]?.offsetHeight ?? 1));
    if (action?.kind === "move") {
      session.choose(action.to);
      rows[action.to]?.scrollIntoView({ block: "nearest" });
    } else if (action?.kind === "activate") {
      void session.goDeeper();
    } else return;
    event.preventDefault();
  }
</script>

<section class="panel">
  <header>
    <span class="title">Origin Candidates</span>
    {#if session.report}<span class="count tabular">{session.report.candidates.length}</span>{/if}
  </header>
  {#if session.search === "searching"}
    <EmptyState title="Searching…" />
  {:else if session.search === "failed"}
    <EmptyState tone="error" title={session.searchError ?? ""} />
  {:else if !session.report}
    <EmptyState title="Pick a line in Blame to search for where it came from." />
  {:else}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <ul class="key-list" role="listbox" aria-label="Origin candidates" tabindex="0" {onkeydown}>
      {#each session.report.candidates as candidate, index (index)}
        {const words = $derived(describeCandidate(candidate, blockPath))}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <li
          role="option"
          aria-selected={index === session.chosen}
          class={{ chosen: index === session.chosen }}
          onclick={() => session.choose(index)}
          ondblclick={() => void session.goDeeper(index)}
          title="Double-click to go deeper"
        >
          <div class="line">
            <span class="kind">{words.title}</span>
            {#if index === session.report.best}<span class="best">best</span>{/if}
            <span class="grow"></span>
            <span class="score tabular">{candidate.score}%</span>
          </div>
          <div class="line muted">
            <span class="where mono truncate"
              >{candidate.path}:{candidate.from}{candidate.to > candidate.from ? `–${candidate.to}` : ""}</span
            >
            <span class="likelihood {candidate.likelihood}">{candidate.likelihood}</span>
          </div>
          <div class="bar"><span style:width="{candidate.score}%"></span></div>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .panel {
    display: flex;
    flex: 0 0 300px;
    flex-direction: column;
    min-height: 0;
    background: var(--surface-base);
    border-left: 1px solid var(--divider);
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    gap: var(--sp-4);
    height: var(--h-panel-hdr);
    padding: 0 var(--sp-5);
    background: var(--surface-panel);
    border-bottom: 1px solid var(--divider);
    font-size: var(--fs-header);
  }

  .title {
    font-weight: 600;
  }

  .count {
    color: var(--text-secondary);
  }

  .note {
    margin: 0;
    padding: var(--sp-6);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
  }

  .error {
    color: var(--status-delete);
  }

  ul {
    flex: 1 1 auto;
    min-height: 0;
    margin: 0;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    padding: var(--sp-3) var(--sp-5);
    border-bottom: 1px solid var(--divider);
    font-size: var(--fs-dense);
    cursor: default;
  }

  li:hover {
    background: var(--state-hover);
  }

  li.chosen {
    background: var(--state-selected);
  }

  .line {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-width: 0;
  }

  .kind {
    font-weight: 600;
  }

  .best {
    padding: 0 var(--sp-2);
    color: var(--text-on-accent);
    background: var(--status-add);
    border-radius: var(--r-sm);
    font-size: var(--fs-small);
    text-transform: uppercase;
  }

  .grow {
    flex: 1 1 auto;
  }

  .where {
    flex: 1 1 auto;
    min-width: 0;
  }

  .likelihood.high {
    color: var(--status-add);
  }

  .likelihood.medium {
    color: var(--status-modify);
  }

  .likelihood.low {
    color: var(--status-delete);
  }

  .bar {
    height: 3px;
    background: var(--divider);
    border-radius: 2px;
  }

  .bar span {
    display: block;
    height: 100%;
    background: var(--status-ref);
    border-radius: 2px;
  }
</style>
