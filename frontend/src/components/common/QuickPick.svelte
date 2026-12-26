<script lang="ts" generics="T">
  import { onMount, type Snippet } from "svelte";
  import Icon from "$components/common/Icon.svelte";
  import { modalLayer, modals } from "$lib/modal-stack";

  /** One field over a list picked from with the arrows: Find Command and Find Object. The
      focus never leaves the field; the row the arrows are on is announced from it. */
  interface Props {
    title: string;
    /** The field's own name. */
    label: string;
    placeholder: string;
    width: string;
    query: string;
    cursor: number;
    rows: readonly T[];
    row: Snippet<[T]>;
    key: (row: T) => string;
    /** A heading above the first row of each group. */
    group?: (row: T) => string;
    /** Shown, but Enter and a click do nothing. */
    blocked?: (row: T) => boolean;
    checked?: (row: T) => boolean | undefined;
    /** Said in place of an empty list. */
    note: string;
    onpick: (row: T) => void;
    onclose: () => void;
  }

  let {
    title, label, placeholder, width, query = $bindable(), cursor = $bindable(), rows, row, key, group, blocked, checked,
    note, onpick, onclose,
  }: Props = $props();

  const id = $props.id();
  let field: HTMLInputElement | undefined = $state();
  let list: HTMLDivElement | undefined = $state();

  /** A modal layer (11 §1): Esc closes it wherever the focus went inside it. */
  const layer = modalLayer();
  const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;

  function onwindowkey(event: KeyboardEvent) {
    if (!modals.isTop(layer) || event.defaultPrevented) return;
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
    } else if (event.key === "Tab") {
      // The field is all there is to focus here; Tab would leave for the panels behind.
      event.preventDefault();
      field?.focus();
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "ArrowDown") cursor = Math.max(Math.min(cursor + 1, rows.length - 1), 0);
    else if (event.key === "ArrowUp") cursor = Math.max(cursor - 1, 0);
    else if (event.key === "Enter") pick(rows[cursor]);
    else return;
    event.preventDefault();
  }

  function pick(picked: T | undefined) {
    if (picked !== undefined && !blocked?.(picked)) onpick(picked);
  }

  // Twenty rows fit and there are ninety: Enter ran a command scrolled out of sight.
  $effect(() => {
    void cursor;
    list?.querySelector(".row.active")?.scrollIntoView({ block: "nearest" });
  });

  onMount(() => {
    field?.focus();
    return () => {
      // The command may have put the focus somewhere of its own; only a lost one goes back.
      if (document.activeElement === document.body && before?.isConnected) before.focus();
    };
  });
</script>

<svelte:window onkeydown={onwindowkey} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onclose}></div>

<div class="picker" role="dialog" aria-modal="true" aria-label={title} style:width>
  <label class="field">
    <Icon name="search" />
    <input
      bind:this={field}
      bind:value={query}
      {onkeydown}
      type="text"
      role="combobox"
      aria-label={label}
      aria-expanded={rows.length > 0}
      aria-controls="{id}-list"
      aria-activedescendant={cursor < rows.length ? `${id}-${cursor}` : undefined}
      aria-autocomplete="list"
      autocomplete="off"
      {placeholder}
    />
  </label>

  <!-- Always there: a live region added together with its text is not read out. -->
  <p class="note" role="status">{rows.length === 0 ? note : ""}</p>
  {#if rows.length > 0}
    <!-- svelte-ignore a11y_interactive_supports_focus -->
    <div class="list" id="{id}-list" role="listbox" aria-label={title} bind:this={list} onmousedown={(event) => event.preventDefault()}>
      {#each rows as item, index (key(item))}
        {const heading = $derived(group?.(item))}
        {#if heading !== undefined && (index === 0 || heading !== group?.(rows[index - 1]!))}
          <div class="group" role="presentation">{heading}</div>
        {/if}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          id="{id}-{index}"
          class={["row", { active: index === cursor }]}
          role="option"
          tabindex="-1"
          aria-selected={index === cursor}
          aria-disabled={blocked?.(item) ?? false}
          aria-checked={checked?.(item)}
          onmouseenter={() => (cursor = index)}
          onclick={() => pick(item)}
        >
          {@render row(item)}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .backdrop {
    position: absolute;
    inset: 0;
    z-index: 20;
    background: var(--scrim);
    opacity: var(--scrim-opacity);
  }

  .picker {
    position: absolute;
    top: 12%;
    inset-inline: 0;
    margin-inline: auto;
    z-index: 21;
    display: flex;
    flex-direction: column;
    max-height: 60vh;
    background: var(--surface-panel);
    border: 1px solid var(--field-border);
    border-radius: var(--r-md);
    box-shadow: var(--shadow-dialog);
    overflow: hidden;
    animation: pop-in var(--t-dialog) var(--ease-out);
  }

  .field {
    display: flex;
    flex: 0 0 auto;
    align-items: center;
    gap: var(--sp-4);
    height: 32px;
    padding: 0 var(--sp-5);
    background: var(--surface-input);
    border-bottom: 1px solid var(--divider);
    color: var(--text-secondary);
  }

  .field :global(svg) {
    width: 14px;
    height: 14px;
    stroke-width: 1.4;
  }

  input {
    flex: 1 1 auto;
    min-width: 0;
    height: 100%;
    padding: 0;
    background: none;
    color: var(--text-primary);
    border: 0;
    font-size: var(--fs-ui);
  }

  /* The palette's one focus never leaves it; the caret says so. */
  input:focus-visible {
    outline: none;
  }

  .list {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
  }

  .group {
    padding: var(--sp-3) var(--sp-5) var(--sp-2);
    background: var(--surface-raised);
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    height: 26px;
    padding: 0 var(--sp-5);
    font-size: var(--fs-dense);
    cursor: default;
  }

  .row.active {
    background: var(--state-selected);
  }

  .note {
    margin: 0;
    padding: var(--sp-5);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
  }

  .note:empty {
    padding: 0;
  }
</style>
