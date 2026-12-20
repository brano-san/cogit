<script lang="ts">
  import { tick } from "svelte";
  import Checkbox from "$components/common/Checkbox.svelte";
  import Dialog from "$components/common/Dialog.svelte";
  import Select from "$components/common/Select.svelte";
  import { CLONE_PAGES, LIMIT_UNITS, PAGE_TITLES, joinPath, limitPreview, limitProblem } from "$lib/clone";
  import type { CloneRequest } from "$lib/ipc/clone";
  import type { CloneWizard } from "$stores/clone.svelte";

  /** Repository ▸ Clone…: Repository, Selection, Directory (F-575). */
  interface Props {
    wizard: CloneWizard;
    onbrowse: (title: string) => Promise<string | null>;
    onfinish: (request: CloneRequest) => void;
    onclose: () => void;
  }

  let { wizard, onbrowse, onfinish, onclose }: Props = $props();
  const id = $props.id();
  const depthHint = id + "-depth-note";

  let form: HTMLDivElement | undefined = $state();
  const last = $derived(wizard.page === "directory");
  const sizeProblem = $derived(limitProblem(true, wizard.limitValue));

  // The field that had the focus is gone with its page; the next page's first one takes it.
  $effect(() => {
    void wizard.page;
    void tick().then(() => form?.querySelector<HTMLElement>("input:not(:disabled)")?.focus());
  });
  /** Git's own words: the output in full, never a summary instead of it. */
  const failure = $derived.by(() => {
    const error = wizard.failed;
    if (error === null) return null;
    if (error.detail.kind !== "command") return error.message;
    const { stderr, stdout } = error.detail.data;
    return stderr.trim() || stdout.trim() || error.message;
  });

  function confirm() {
    if (!last) {
      void wizard.next();
      return;
    }
    const request = wizard.finish();
    if (request) onfinish(request);
  }

  async function browseSource() {
    const picked = await onbrowse("Repository to Clone");
    if (picked) wizard.setSource(picked);
  }

  async function browseParent() {
    const picked = await onbrowse("Folder to Clone Into");
    if (picked) wizard.setParent(picked);
  }
</script>

<Dialog title="Clone" {onclose} onconfirm={confirm} dirty={wizard.dirty} width="min(560px, 92vw)">
  <div class="form" bind:this={form}>
    <ol class="steps">
      {#each CLONE_PAGES as page, index (page)}
        <li class={{ current: wizard.page === page }}>{index + 1}. {PAGE_TITLES[page]}</li>
      {/each}
    </ol>

    {#if wizard.page === "repository"}
      <label class="field">
        <span>Repository URL or local folder</span>
        <span class="with-button">
          <input
            type="text"
            class="mono"
            spellcheck="false"
            value={wizard.source}
            placeholder="https://host/owner/name.git, git@host:owner/name.git or D:\repos\name"
            data-autofocus
            oninput={(event) => wizard.setSource(event.currentTarget.value)}
          />
          <button type="button" class="btn" onclick={() => void browseSource()}>Browse…</button>
        </span>
        <span class="hint">Next checks that the repository can be reached, and asks you to sign in if it wants that.</span>
      </label>
      {#if failure !== null}
        <div class="failure" role="alert">
          <strong>The repository could not be reached.</strong>
          Change the URL, or continue without the check to sign in during the clone.
          <pre class="mono">{failure}</pre>
        </div>
      {/if}
    {:else if wizard.page === "selection"}
      <Checkbox checked={wizard.submodules} label="Include submodules" onchange={(on) => (wizard.submodules = on)} />
      <div class="nested">
        <Checkbox checked={wizard.shallow} label="Limit history (shallow clone)" onchange={(on) => (wizard.shallow = on)} />
        {#if wizard.shallow}
          <label class="limit">
            <span class="limit-label">Commits per branch</span>
            <input
              type="text"
              class="size"
              inputmode="numeric"
              aria-describedby={depthHint}
              aria-invalid={wizard.depthProblem !== null}
              bind:value={wizard.depthValue}
            />
          </label>
          {#if wizard.depthProblem}
            <span class="limit-note problem-text" id={depthHint} role="alert">{wizard.depthProblem}</span>
          {:else}
            <span class="limit-note mono" id={depthHint}>--depth={wizard.depth}</span>
          {/if}
        {/if}
      </div>
      <Checkbox
        checked={wizard.allBranches}
        label={wizard.shallow ? "Fetch all branches" : "Fetch all heads and tags"}
        onchange={(on) => (wizard.allBranches = on)}
      />
      <div class="nested">
        <Checkbox
          checked={wizard.skipLarge}
          label="Skip large files (partial clone)"
          onchange={(on) => (wizard.skipLarge = on)}
        />
        <!-- Out of the layout while the box is clear, like More Options in the Pull
             dialog: the centered dialog grows when it is ticked. -->
        {#if wizard.skipLarge}
          <div class="partial">
            <div class="limit">
              <label class="limit-line">
                <span class="limit-label">Omit files larger than</span>
                <input
                  type="text"
                  class="size"
                  inputmode="numeric"
                  maxlength="6"
                  aria-label="Size limit"
                  aria-invalid={sizeProblem !== null}
                  value={wizard.limitValue}
                  oninput={(event) => (wizard.limitValue = event.currentTarget.value)}
                />
              </label>
              <span class="unit">
                <Select
                  value={wizard.limitUnit}
                  label="Size unit"
                  options={LIMIT_UNITS}
                  onchange={(next) => (wizard.limitUnit = next)}
                />
              </span>
              <span
                class="info"
                role="img"
                aria-label="About omitted files"
                title="The files being checked out are always downloaded; larger ones elsewhere in the history stay on the server until a command needs them."
                >i</span
              >
            </div>
            {#if sizeProblem !== null}
              <span class="limit-note problem-text" role="alert">{sizeProblem}</span>
            {:else}
              <span class="limit-note mono">{limitPreview(wizard.limitValue, wizard.limitUnit)}</span>
            {/if}
          </div>
        {/if}
      </div>
      <div class="field">
        <span>Check out branch</span>
        <Select
          value={wizard.branch ?? ""}
          label="Check out branch"
          options={wizard.branches.length > 0 ? wizard.branches : [["", "The server's default branch"]]}
          disabled={wizard.branchReason !== null}
          onchange={(next) => (wizard.branch = next)}
        />
        {#if wizard.branchReason}
          <span class="hint">{wizard.branchReason}</span>
        {:else if !wizard.allBranches}
          <span class="hint">Only this branch is fetched.</span>
        {/if}
      </div>
    {:else}
      <label class="field">
        <span>Parent folder</span>
        <span class="with-button">
          <input
            type="text"
            class="mono"
            spellcheck="false"
            value={wizard.parent}
            data-autofocus
            oninput={(event) => wizard.setParent(event.currentTarget.value)}
          />
          <button type="button" class="btn" onclick={() => void browseParent()}>Browse…</button>
        </span>
      </label>
      <label class="field">
        <span>Folder name</span>
        <input
          type="text"
          class="mono"
          spellcheck="false"
          value={wizard.name}
          oninput={(event) => wizard.setName(event.currentTarget.value)}
        />
      </label>
      <p class="target">
        Clone into <span class="mono">{joinPath(wizard.parent, wizard.name.trim())}</span>
      </p>
    {/if}
  </div>

  {#snippet footer()}
    {#if wizard.problem}<span class="problem">{wizard.problem}</span>{/if}
    <span class="grow"></span>
    <button type="button" class="btn" onclick={onclose}>Cancel</button>
    <button
      type="button"
      class="btn"
      disabled={wizard.page === "repository"}
      title={wizard.page === "repository" ? "This is the first page" : undefined}
      onclick={() => wizard.back()}>Back</button
    >
    {#if wizard.failed !== null}
      <button type="button" class="btn" onclick={() => wizard.continueUnchecked()}>Continue Without Check</button>
    {/if}
    <button
      type="button"
      class="btn primary"
      disabled={wizard.problem !== null}
      title={wizard.problem ?? undefined}
      onclick={confirm}>{last ? "Finish" : "Next"}</button
    >
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-5);
    font-size: var(--fs-dense);
  }

  .steps {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2) var(--sp-6);
    margin: 0;
    padding: 0;
    list-style: none;
    color: var(--text-secondary);
  }

  .steps .current {
    color: var(--text-primary);
    font-weight: 600;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .with-button {
    display: flex;
    gap: var(--sp-3);
  }

  .with-button input {
    flex: 1 1 auto;
    min-width: 0;
  }

  .nested {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }

  .limit {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
    min-width: 0;
    padding-left: var(--sp-7);
  }

  .partial {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }

  /* The label, the field, the unit and the info mark are one wrapping row: a wider font
     (WSLg) moves the controls under the words instead of pushing them past the edge. */
  .limit-line {
    display: contents;
  }

  .limit-label {
    flex: 0 1 auto;
    min-width: 0;
  }

  .unit {
    display: inline-flex;
    flex: 0 1 76px;
    min-width: 56px;
  }

  .unit :global(.select) {
    width: 100%;
  }

  .limit-note {
    margin-left: var(--sp-7);
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }

  .limit-note.problem-text {
    color: var(--status-modify);
  }

  .info {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 14px;
    border: 1px solid var(--text-secondary);
    border-radius: 50%;
    color: var(--text-secondary);
    font-size: var(--fs-small);
    font-style: italic;
    font-weight: 700;
    cursor: help;
  }

  .limit .size {
    flex: 0 1 100px;
    width: 100px;
    min-width: 6ch;
    text-align: right;
  }

  .hint {
    color: var(--text-secondary);
    line-height: 1.45;
  }

  .failure {
    padding: var(--sp-3) var(--sp-4);
    border-left: 3px solid var(--status-delete);
    background: var(--surface-raised);
    border-radius: var(--r-sm);
    line-height: 1.45;
  }

  .failure pre {
    max-height: 160px;
    margin: var(--sp-2) 0 0;
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .target {
    margin: 0;
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }

  .target .mono {
    color: var(--text-primary);
  }

  .problem {
    color: var(--status-modify);
    font-size: var(--fs-dense);
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .grow {
    flex: 1 1 auto;
  }
</style>
