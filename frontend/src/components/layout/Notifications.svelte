<script lang="ts">
  import Icon from "$components/common/Icon.svelte";
  import QueueNav from "$components/common/QueueNav.svelte";
  import { FETCH_MODULES, RUN_GC, TRUST_DIRECTORY, type HealthAction } from "$lib/health";
  import { openExternal } from "$lib/ipc/file-menus";
  import CopyButton from "$components/common/CopyButton.svelte";
  import { splitLinks } from "$lib/links";
  import { noticeBlocker, placesShown } from "$lib/notices";
  import { foreign, ON_MAC, primary } from "$lib/platform";
  import { notices } from "$stores/notices.svelte";

  /** The one notification window: errors and repository warnings, errors first. The warning
      window was the model — icon, `N of M`, arrows, close — and each entry brings its own
      buttons (doc/12-risks.md, R-178). */
  interface Props {
    onopenurl?: (url: string) => void;
    onshowoutput?: (record: number) => void;
    onaction?: (action: HealthAction) => void;
    progress?: string | null;
  }

  let {
    onopenurl = (url) => void openExternal(url).catch(err => notices.report(err, "Could not open the link")),
    onshowoutput, onaction, progress = null,
  }: Props = $props();

  const notice = $derived(notices.current);
  const key = $derived(notice?.key);
  let panel = $state<HTMLElement>();
  let body = $state<HTMLDivElement>();
  let hovered = $state(false);
  let focused = $state(false);

  $effect(() => {
    if (notice?.fadesAfterMs === undefined || hovered || focused) return;
    const { key, fadesAfterMs } = notice;
    const timer = setTimeout(() => notices.expire(key), fadesAfterMs);
    return () => clearTimeout(timer);
  });

  $effect.pre(() => {
    if (!key) return;
    if (body) body.scrollTop = 0;
    retainFocus();
  });

  function retainFocus() {
    if (panel?.contains(document.activeElement)) panel.focus({ preventScroll: true });
  }

  function step(delta: -1 | 1) {
    if (!notices.all[notices.at + delta]) return;
    retainFocus();
    notices.step(delta);
  }

  function navigate(node: HTMLElement) {
    function keydown(event: KeyboardEvent) {
      if (event.altKey || primary(event, ON_MAC) || foreign(event, ON_MAC) || event.shiftKey) return;
      if (event.key === "Escape" || event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        if (event.key === "Escape") {
          if (!event.repeat) notices.dismiss();
        } else step(event.key === "ArrowUp" ? -1 : 1);
      } else if (event.key === "Enter" && event.repeat) event.preventDefault();
    }
    node.addEventListener("keydown", keydown);
    return () => node.removeEventListener("keydown", keydown);
  }

  /** The entry whose list of places was opened past the first few. */
  let expandedFor = $state.raw<import("$lib/health").HealthPlace[]>();
</script>

{#if notice}
  {const expanded = $derived(expandedFor === notice.places)}
  {const places = $derived(placesShown(notice.places ?? [], expanded))}
  {const blocked = $derived(noticeBlocker(notice, !!onaction, progress, places.more))}
  <section
    {@attach navigate}
    bind:this={panel}
    class="notice {notice.severity}"
    role={notice.fadesAfterMs === undefined ? "alert" : "status"}
    onpointerenter={() => (hovered = true)}
    onpointerleave={() => (hovered = false)}
    onfocusin={() => (focused = true)}
    onfocusout={() => (focused = false)}
    tabindex="-1"
    aria-keyshortcuts="ArrowUp ArrowDown Escape"
    aria-label={notice.title}
  >
    <header>
      <span class="icon" aria-hidden="true">
        <Icon name={notice.severity === "error" ? "error" : notice.severity === "info" ? "info" : "warning"} />
      </span>
      <span class="title">
        {notice.title}
        {#if notice.repeats > 1}
          <span class="repeats" title="The same failure, this many times">{notice.repeats} times</span>
        {/if}
      </span>
      <span class="side">
        <QueueNav
          at={notices.at}
          total={notices.all.length}
          noun="notification"
          onstep={step}
        />
        <button
          type="button"
          class="close"
          title={notice.warning ? "Remind me when I reopen this repository" : "Close"}
          aria-label="Close"
          onclick={() => notices.dismiss()}><Icon name="close" /></button
        >
      </span>
    </header>

    <div class="body" bind:this={body}>
      <p class="text">{notice.body}</p>

      {#if notice.output}
        <!-- On one line: a <pre> keeps every space between the tags. -->
        <pre class="output mono">{#each splitLinks(notice.output) as part, index (index)}{#if part.href}<a class="url" href={part.href} title={part.href} onclick={(event) => { event.preventDefault(); onopenurl(part.href ?? ""); }}>{part.text}</a>{:else}{part.text}{/if}{/each}</pre>
      {:else if notice.outputLines}
        <p class="hint">{notice.outputLines} lines of output — Show Output reads them all.</p>
      {/if}

      {#if places.shown.length > 0}
        <ul class={["places", { scroll: expanded }]}>
          {#each places.shown as place, index (index)}
            <li>
              <span class="place">{#if place.scope}<span class="hint">{place.scope} · </span>{/if}<bdi>{place.label}</bdi></span>
              {#if place.detail}<span class="mono detail">{place.detail}</span>{/if}
            </li>
          {/each}
        </ul>
        {#if places.more > 0}
          <button type="button" class="link" onclick={() => { retainFocus(); expandedFor = notice.places; }}>
            Show all {notice.places?.length} entries
          </button>
        {/if}
      {/if}

      {#if notice.fixes && notice.fixes.length > 0}
        <p class="hint">
          {notice.action?.id === TRUST_DIRECTORY
            ? "Git commands on the repository’s host"
            : notice.action?.id === FETCH_MODULES ? "Manual command for each submodule’s default remote"
            : notice.action?.id === RUN_GC ? "Default maintenance commands in each listed location"
            : (notice.places?.length ?? 0) > 1 ? "Git commands for each listed location" : "Git commands"}
        </p>
        <div class="fix">
          <code class="mono">{notice.fixes.join("\n")}</code>
          <CopyButton class="btn sm" text={notice.fixes.join("\n")} label={notice.fixes.length > 1 ? "Copy all" : "Copy"} />
        </div>
      {/if}

      {#if notice.docs}
        <button type="button" class="link" onclick={() => onopenurl(notice.docs ?? "")}>
          {notice.docs.includes("git-lfs.com") ? "Git LFS documentation" : "Git documentation"}
        </button>
      {/if}
      {#if notice.warning}
        <p class="hint">“Remind me later” hides this warning until you reopen the repository. Reset ignored warnings in Preferences ▸ Behavior ▸ Don’t show again.</p>
      {/if}
    </div>

    {#if blocked}<div class="blocked" role="status">{blocked}</div>{/if}
    {#if notice.fadesAfterMs === undefined}
    <footer>
      {#if notice.record !== undefined}
        {const record = $derived(notice.record)}
        <button type="button" class="btn sm" disabled={!onshowoutput} onclick={() => onshowoutput?.(record)}>
          {onshowoutput ? "Show Output" : "Output in main window"}
        </button>
      {/if}
      {#if notice.warning}
        <button type="button" class="btn sm" disabled={notices.saving} onclick={() => { retainFocus(); void notices.ignore(); }}>
          {notices.saving ? "Saving…" : "Ignore for this repository"}
        </button>
        <button type="button" class="btn sm" onclick={() => notices.dismiss()}>Remind me later</button>
      {:else}
        <CopyButton class="btn sm" text={notice.report} />
        <button type="button" class="btn sm" onclick={() => notices.dismiss()}>Close</button>
      {/if}
      {#if notice.action}
        {const action = $derived(notice.action)}
        <button type="button" class="btn sm primary" disabled={!!blocked} onclick={() => { retainFocus(); onaction?.(action); }}>{action.label}</button>
      {/if}
    </footer>
    {/if}
  </section>
{/if}

<style>
  .notice {
    position: fixed;
    right: var(--sp-5);
    bottom: calc(var(--h-statusbar) + var(--sp-5));
    z-index: 25;
    display: flex;
    flex-direction: column;
    width: min(480px, calc(100vw - 2 * var(--sp-5)));
    max-height: min(60vh, 520px);
    background: var(--surface-panel);
    border: 1px solid var(--divider);
    border-left: 3px solid var(--notice-accent);
    border-radius: var(--r-md);
    box-shadow: var(--shadow-popover);
    animation: rise-in var(--t-dialog) var(--ease-out);
  }

  .notice.warning {
    --notice-accent: var(--status-modify);
  }

  .notice.error {
    --notice-accent: var(--status-delete);
  }

  .notice.info {
    --notice-accent: var(--status-add);
  }

  /* Three zones: the icon, a title that wraps inside its own column, and a side that keeps
     its width — the title can never run under the counter or the close button. */
  header {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: start;
    gap: var(--sp-3);
    flex: none;
    padding: var(--sp-3) var(--sp-4);
    background: var(--surface-raised);
    border-bottom: 1px solid var(--divider);
    border-radius: var(--r-md) var(--r-md) 0 0;
  }

  .icon {
    display: flex;
    align-items: center;
    height: var(--h-button-sm);
    color: var(--notice-accent);
  }

  .icon :global(svg) {
    width: 16px;
    height: 16px;
  }

  .title {
    align-self: center;
    font-weight: 600;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  .repeats {
    margin-left: var(--sp-2);
    color: var(--notice-accent);
    font-size: var(--fs-header);
    font-weight: 400;
  }

  .side {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    white-space: nowrap;
  }

  .close {
    height: var(--h-button-sm);
    padding: 0 var(--sp-2);
    background: none;
    border: 0;
    color: var(--text-secondary);
    font: inherit;
    cursor: default;
  }

  .close:hover {
    color: var(--text-primary);
  }

  .body {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    padding: var(--sp-4);
    font-size: var(--fs-dense);
    line-height: 1.45;
  }

  .body p {
    margin: 0 0 var(--sp-3);
  }

  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .url {
    color: var(--link);
  }

  .output {
    max-height: 12em;
    margin: 0 0 var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    overflow: auto;
    background: var(--surface-input);
    border: 1px solid var(--divider);
    border-radius: var(--r-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .places {
    margin: 0 0 var(--sp-2);
    padding: 0;
    list-style: none;
  }

  .places.scroll {
    max-height: 9em;
    overflow-y: auto;
  }

  .places li {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    margin-bottom: var(--sp-3);
    overflow-wrap: anywhere;
    user-select: text;
  }

  .place {
    font-weight: 600;
  }

  .place .hint {
    margin-right: var(--sp-2);
  }

  .detail {
    color: var(--text-secondary);
    white-space: pre-wrap;
  }

  .hint {
    font-weight: 400;
    color: var(--text-secondary);
  }

  .fix {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    margin-bottom: var(--sp-2);
  }

  .fix code {
    min-width: 0;
    white-space: pre-wrap;
    user-select: text;
    flex: 1 1 auto;
    padding: var(--sp-1) var(--sp-3);
    background: var(--surface-input);
    border: 1px solid var(--divider);
    border-radius: var(--r-sm);
    overflow-wrap: anywhere;
  }

  .link {
    display: block;
    margin: 0 0 var(--sp-3);
    padding: 0;
    background: none;
    border: 0;
    color: var(--link);
    font: inherit;
    cursor: pointer;
  }

  .link:hover {
    text-decoration: underline;
  }

  .blocked {
    flex: none;
    padding: var(--sp-2) var(--sp-4);
    font-size: var(--fs-dense);
    overflow-wrap: anywhere;
    max-height: 4em;
    overflow: auto;
  }

  footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    flex: none;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-3) var(--sp-4);
    border-top: 1px solid var(--divider);
  }

  footer .btn {
    max-width: 100%;
    height: auto;
    min-height: var(--h-button-sm);
    white-space: normal;
    overflow-wrap: anywhere;
  }
</style>
