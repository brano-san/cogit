<script lang="ts">
  import { focusListRows } from "$lib/list-keys";
  import EmptyState from "$components/common/EmptyState.svelte";
  import FileStateIcon from "$components/common/FileStateIcon.svelte";
  import { fileState } from "$lib/file-state";
  import { shortOid } from "$lib/format";
  import {
    commitDetails,
    commitFiles,
    type CommitDetails,
    type FileEntry,
    type RepoId,
  } from "$lib/ipc";
  import { dateOf } from "$lib/investigate/blame";
  import type { InvestigateSession } from "$lib/investigate/session.svelte";

  /** The Log perspective: the selected commit and every file it changed. */
  interface Props {
    repo: RepoId;
    session: InvestigateSession;
  }

  let { repo, session }: Props = $props();

  let details = $state.raw<CommitDetails | null>(null);
  let files = $state.raw<FileEntry[]>([]);
  let error = $state<string | null>(null);

  $effect(() => {
    const rev = session.location.rev;
    details = null;
    files = [];
    error = null;
    if (!rev) return;
    let live = true;
    Promise.all([commitDetails(repo, rev), commitFiles(repo, rev)])
      .then(([found, changed]) => {
        if (!live) return;
        details = found;
        files = changed;
      })
      .catch((err: unknown) => {
        if (live) error = err instanceof Error ? err.message : String(err);
      });
    return () => {
      live = false;
    };
  });
</script>

<section class="panel" {@attach focusListRows}>
  {#if session.location.rev === null}
    <EmptyState title="The working tree has no commit yet. Pick a commit in Navigation." />
  {:else if error}
    <EmptyState tone="error" title={error} />
  {:else if !details}
    <EmptyState title="Loading…" />
  {:else}
    <div class="commit">
      <div class="summary">{details.summary}</div>
      {#if details.body}<pre class="body">{details.body}</pre>{/if}
      <dl>
        <dt>Commit</dt>
        <dd class="mono">{details.oid}</dd>
        <dt>Author</dt>
        <dd>{details.author.name} &lt;{details.author.email}&gt;, {dateOf(details.author.timestamp)}</dd>
        {#if details.parents.length > 0}
          <dt>{details.parents.length > 1 ? "Parents" : "Parent"}</dt>
          <dd class="mono">{details.parents.map((parent) => shortOid(parent)).join(", ")}</dd>
        {/if}
      </dl>
    </div>
    <header>Changed files <span class="muted tabular">{files.length}</span></header>
    <ul class="key-list">
      {#each files as file (file.path)}
        {const state = $derived(fileState(file, "commit"))}
        <li><button
          type="button"
          data-key-row={file.path}
          data-key-label={file.path}
          onclick={(event) => { if (event.detail === 0) void session.navigate({ path: file.path, rev: session.location.rev, line: null }); }}
          class={{ investigated: file.path === session.location.path }}
          title="Double-click to investigate this file at this commit"
          ondblclick={() =>
            void session.navigate({ path: file.path, rev: session.location.rev, line: null })}
        >
          <FileStateIcon mode={file.mode} state={state.icon} />
          <span class="mono truncate">{file.path}</span>
          {#if file.oldPath}<span class="muted truncate">from {file.oldPath}</span>{/if}
          <span class="muted state truncate" title={state.tooltip}>{state.text}</span>
        </button></li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .panel {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    min-height: 0;
    overflow: auto;
    background: var(--surface-base);
    font-size: var(--fs-dense);
  }


  .commit {
    padding: var(--sp-5) var(--sp-6);
    border-bottom: 1px solid var(--divider);
  }

  .summary {
    font-weight: 600;
  }

  .body {
    margin: var(--sp-3) 0 0;
    font-family: var(--font-ui);
    white-space: pre-wrap;
  }

  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--sp-1) var(--sp-5);
    margin: var(--sp-4) 0 0;
  }

  dt {
    color: var(--text-secondary);
  }

  dd {
    margin: 0;
  }

  header {
    padding: var(--sp-3) var(--sp-6);
    background: var(--surface-panel);
    border-bottom: 1px solid var(--divider);
    font-weight: 600;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li button {
    width: 100%;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    height: var(--h-row);
    padding: 0 var(--sp-6);
    cursor: default;
  }

  li button:hover {
    background: var(--state-hover);
  }

  li button.investigated {
    background: var(--state-selected);
  }

  .state {
    margin-left: auto;
    padding-left: var(--sp-4);
  }
</style>
