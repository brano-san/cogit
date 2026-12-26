<script lang="ts">
  import Avatar from "$components/common/Avatar.svelte";
  import CopyValue from "$components/common/CopyValue.svelte";
  import Button from "$components/common/Button.svelte";
  import { dateTooltip, shortOid } from "$lib/format";
  import { commit } from "$stores/commit.svelte";
  import { repository } from "$stores/repository.svelte";
  import { settings } from "$stores/settings.svelte";
  import { commitSignature, type SignatureCheck } from "$lib/ipc";
  import { signatureLabel } from "$lib/signature";
  import { refDialogs } from "$stores/ref-dialogs.svelte";
  import { issueLinks as issueParts } from "$lib/issue-links";
  import { openExternal } from "$lib/ipc/file-menus";
  import { errors } from "$stores/errors.svelte";
  import { issueLinks } from "$stores/issue-links.svelte";

  /** What the Diff panel shows when there is no file to diff: the selected commit, or
      what to do next. Why a repository would not open is told once, in the notification
      (doc/12-risks.md, R-99) — not here as well. What to do with the commit is the graph's
      context menu, not buttons here. */

  const repo = $derived(repository.current);
  const details = $derived(commit.details);
  const fullDate = $derived(details ? dateTooltip(details.author.timestamp, details.author.tzOffsetMinutes) : "");
  const commitNote = $derived(details?.notes.find((note) => note.namespace === "commits")?.text.trim() ?? "");

  async function openIssue(event: MouseEvent, href: string) {
    event.preventDefault();
    await openExternal(href).catch((err) => errors.report(err, "Could not open the issue"));
  }

  /** Checked on request: gpg or ssh-keygen may be slow, or ask for nothing but still spawn. */
  let signature = $state<{ oid: string; check: SignatureCheck } | null>(null);
  let checking = $state(false);
  async function verify(oid: string) {
    if (!repo) return;
    checking = true;
    try {
      signature = { oid, check: await commitSignature(repo.repo, oid) };
    } catch (err) {
      signature = { oid, check: { status: "E", signer: "", key: "", raw: String(err) } };
    } finally {
      checking = false;
    }
  }
</script>

<!-- Issue ids as links (F-953); plain text without a rule. -->
{#snippet linked(text: string)}{#each issueParts(text, issueLinks.rule) as part, index (index)}{#if part.href}<a class="issue" href={part.href} title={part.href} onclick={(event) => void openIssue(event, part.href ?? "")}>{part.text}</a>{:else}{part.text}{/if}{/each}{/snippet}

<div class="detail" data-select-text="diff">
  {#if commit.error}
    <p class="error">{commit.error.message}</p>
  {:else if details}
    <p class="subject"><CopyValue what="commit message" text={[details.summary, details.body].filter(Boolean).join("\n\n")}>{@render linked(details.summary)}</CopyValue></p>
    {#if details.body}<pre class="body">{@render linked(details.body)}</pre>{/if}
    {#each details.notes as note (note.namespace)}
      <p class="note-head">Notes ({note.namespace})</p>
      <pre class="body">{note.text}</pre>
    {/each}
    <dl>
      <dt>Note</dt>
      <dd class="note-row">
        <Button
          onclick={() => (refDialogs.note = { oid: details.oid, text: commitNote })}
          >{commitNote ? "Edit Note…" : "Add Note…"}</Button
        >
        {#if commitNote}<span class="note-text" title={commitNote}>{commitNote}</span>{/if}
      </dd>
      <dt>Commit</dt>
      <dd class="mono"><CopyValue what="commit hash" text={details.oid}>{details.oid}</CopyValue></dd>
      <dt>Author</dt>
      <dd class="author">
        <Avatar name={details.author.name} email={details.author.email} size={20} />
        <span>
          <CopyValue what="author" text={`${details.author.name} <${details.author.email}>`}>{details.author.name} &lt;{details.author.email}&gt;</CopyValue> ·
          <CopyValue what="date" text={fullDate} title={`${fullDate}\nClick to copy`}>{settings.formatDate(details.author.timestamp, details.author.tzOffsetMinutes)}</CopyValue>
        </span>
      </dd>
      {#each details.trailers as trailer, at (at)}
        <dt>{trailer.key}</dt>
        <dd><CopyValue what={trailer.key} text={trailer.value}>{@render linked(trailer.value)}</CopyValue></dd>
      {/each}
      {#if details.signed}
        <dt>Signature</dt>
        <dd>
          {#if signature?.oid === details.oid}
            <span title={signature.check.raw}>{signatureLabel(signature.check)}</span>
          {:else}
            <Button disabled={checking} onclick={() => verify(details.oid)}>Verify</Button>
          {/if}
        </dd>
      {/if}
      {#if details.encoding}
        <dt>Encoding</dt>
        <dd title="The message is not UTF-8 and was decoded from this encoding">{details.encoding}</dd>
      {/if}
      <dt>Parents</dt>
      <dd class="mono tabular">
        {#each details.parents as parent, at (at)}
          {#if at > 0}, {/if}<CopyValue what="parent's full hash" text={parent}>{shortOid(parent)}</CopyValue>
        {:else}
          none (root commit)
        {/each}
      </dd>
    </dl>
  {:else if repo && commit.oid === null}
    <dl>
      <dt>Repository</dt>
      <dd class="mono"><CopyValue what="path" text={repo.root}>{repo.root}</CopyValue></dd>
      <dt>HEAD</dt>
      <dd class="mono"><CopyValue what="name" text={repository.headLabel}>{repository.headLabel}</CopyValue></dd>
      <dt>Branches</dt>
      <dd class="mono tabular">
        {repository.localBranches.length} local, {repository.remoteBranches.length} remote
      </dd>
    </dl>
    <p class="muted">Select a commit to see what it changed.</p>
  {/if}
</div>

<style>
  /* Underlined at rest: an id in running text does not look like a link otherwise. */
  .issue {
    text-decoration: underline;
  }

  .note-row {
    display: flex;
    align-items: center;
    min-width: 0;
  }

  .note-text {
    margin-left: var(--sp-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .author {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .detail {
    padding: var(--sp-5);
    font-size: var(--fs-dense);
    overflow: auto;
  }

  .subject {
    margin: 0 0 var(--sp-4);
    font-weight: 600;
    user-select: text;
  }

  .body {
    margin: 0 0 var(--sp-5);
    padding: var(--sp-4);
    background: var(--surface-input);
    border-radius: var(--r-sm);
    font-family: var(--font-mono);
    font-size: var(--fs-code);
    white-space: pre-wrap;
    user-select: text;
  }

  .note-head {
    margin: 0 0 var(--sp-2);
    color: var(--text-secondary);
  }

  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--sp-3) var(--sp-5);
    margin: 0;
  }

  dt {
    color: var(--text-secondary);
  }

  dd {
    margin: 0;
    user-select: text;
  }

  .error {
    margin: 0 0 var(--sp-4);
    color: var(--status-delete);
    user-select: text;
  }

  .muted {
    margin: var(--sp-5) 0 0;
    color: var(--text-secondary);
  }

  /* The one that stands alone gets the placeholder shape the panels share. */
  .detail > .muted:only-child {
    margin: 0;
    padding: var(--sp-7) var(--sp-5);
    text-align: center;
    font-size: var(--fs-dense);
  }
</style>
