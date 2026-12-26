<script lang="ts">
  import { errors } from "$stores/errors.svelte";
  import { avatars } from "$stores/avatars.svelte";
  import { resolveTheme, colorFile, parseColors } from "$lib/theme";
  import { importColors, exportColors, clearAvatarCache } from "$lib/ipc";
  import { validProxy } from "$lib/network-settings";
  import FilterField from "$components/common/FilterField.svelte";
  import Icon from "$components/common/Icon.svelte";
  import EmptyState from "$components/common/EmptyState.svelte";
  import { onDestroy, tick, untrack } from "svelte";
  import { preferenceFileRequest } from "$lib/preferences-apply";
  import Dialog from "$components/common/Dialog.svelte";
  import Checkbox from "$components/common/Checkbox.svelte";
  import Radio from "$components/common/Radio.svelte";
  import Select from "$components/common/Select.svelte";
  import { PERSPECTIVE_CHOICES, type PerspectiveId } from "$lib/perspectives";
  import Tree from "$components/common/Tree.svelte";
  import {
    CATEGORIES,
    firstMatch,
    firstPage,
    fillsPane,
    matchRanges,
    matchingCategories,
    disabledBy,
    restoreCategory,
    restoreKeys,
    restartFields,
  } from "$lib/preferences";
  import { NO_FILTER_FOLDS, shownFolds, toggle, toggleFilterFold, type TreeNode } from "$lib/tree";
  import { protectedNames, staleChoices } from "$lib/push-dialog";
  import { patternProblem } from "$lib/commit-prefix";
  import { formatDatePattern, MAX_DATE_PATTERN_LENGTH } from "$lib/format";
  import { MAX_GUIDE_COLUMN, validGuideColumn } from "$lib/commit-message";
  import { validDiffLimit, needsRestart, THEMES, type FixedTheme, type Settings } from "$lib/settings";
  import { themeStore } from "$stores/theme.svelte";
  import { diffFontChoices, fontChoices, uiFontChoices, zoomChoices } from "$lib/ui-metrics";
  import { uiMetricsStore } from "$stores/ui-metrics.svelte";
  import { isSetting, type Field } from "$lib/preferences";
  import { createGitChecker, describeCheck, type GitCheck } from "$lib/git-check";
  import { ON_MAC, ON_WINDOWS } from "$lib/platform";
  import { fontFamilies, installCommandLineTool, probeGit } from "$lib/ipc";
  import RevealCredential from "./RevealCredential.svelte";
  let reveal = $state<import("$lib/ipc").KnownCredential | null>(null);
  import { credentials } from "$stores/credentials.svelte";
  import { hosting } from "$stores/hosting.svelte";
  import { providerLabel, serverOf } from "$lib/hosting";
  import { effective, type Keymap } from "$lib/keymap";
  import type { KeyBinding } from "$lib/ipc";
  import KeymapEditor from "$components/layout/KeymapEditor.svelte";
  import GraphField from "$components/layout/GraphField.svelte";
  import SettingsSlider from "$components/layout/SettingsSlider.svelte";
  import AccentColorDialog from "$components/layout/AccentColorDialog.svelte";
  import NetworkSettings from "$components/layout/NetworkSettings.svelte";
  import AiSettings from "$components/layout/AiSettings.svelte";
  import ToolbarEditor from "$components/layout/ToolbarEditor.svelte";
  import UserCommandsEditor from "$components/layout/UserCommandsEditor.svelte";
  import { DEFAULT_LAYOUT } from "$lib/toolbar";
  import { LANE_WIDTH } from "$lib/graph-geometry";
  import { recordEdit } from "$lib/toolbar-layout";
  import { canUndo, emptyStack, undo, type UndoStack } from "$lib/undo-stack";
  import { resetPlan, suppressedChoices, type SuppressedChoice } from "$lib/suppressions";

  interface Props {
    value: Settings;
    /** What this platform can actually offer; a choice nobody can run is not a choice. */
    terminals: readonly { id: string; label: string }[];
    keymap: Keymap;
    bindings: readonly KeyBinding[];
    /** Applies and saves the whole draft, keymap included, each time a field changes (R-122). */
    onapply: (next: Settings, keymap: Keymap) => void;
    /** Puts everything back to how it was when the dialog opened, and closes. */
    onrevert: () => void;
    /** Runs this git from now on: called once the field holds a git the probe accepted. */
    onusegit: (path: string) => void;
    /** Closes and keeps: everything was applied as it was chosen. */
    onclose: () => void;
    /** Warnings ignored per repository; the exit question comes from the draft itself. */
    ignored: import("$lib/suppressions").IgnoredWarnings;
    /** Brings an ignored warning back at once, outside the draft. */
    onunignore: (root: string, warning: string) => void;
    /** The page to open on; the General page when absent. */
    start?: string;
    toolbarLayout: readonly string[];
    /** Applies a toolbar layout at once, outside the draft. */
    ontoolbar: (next: string[]) => void;
  }

  let {
    value,
    terminals,
    keymap,
    bindings,
    onapply,
    onrevert,
    onusegit,
    onclose,
    ignored,
    onunignore,
    start,
    toolbarLayout,
    ontoolbar,
  }: Props = $props();

  // Labelled by example: the setting is about what the row will read, not about a term.
  const DATE_FORMATS = [
    ["smart", "Yesterday · Tuesday · 09-09-26"],
    ["relative", "3 days ago"],
    ["both", "Yesterday · 1 day ago"],
    ["custom", "Custom"],
  ] as const;

  const ALGORITHMS = [
    ["histogram", "Histogram"],
    ["myers", "Myers"],
  ] as const;

  const WHITESPACE = [
    ["none", "Show every change"],
    ["trailing", "Ignore trailing whitespace"],
    ["all", "Ignore all whitespace"],
  ] as const;

  const DIFF_LAYOUTS = [
    ["aligned", "Aligned (1:1, filler where a side has no lines)"],
    ["compact", "Compact (each side its own lines)"],
  ] as const;

  const LOG_LEVELS = ["error", "warn", "info", "debug", "trace"] as const;

  const AVATARS = [
    ["gravatar", "Show them, from Gravatar"],
    ["off", "Do not show them"],
  ] as const;

  /** Everything here is applied and saved the moment it is changed, because it is also
      shown the moment it is changed and a visible change that is not kept is a trap.
      `Cancel` is the one control that undoes; `OK`, `Esc` and the ✕ all just close
      (doc/12-risks.md, R-122). The snapshot is what `Cancel` goes back to. */
  // svelte-ignore state_referenced_locally
  let draft = $state<Settings>({ ...value });
  let sliderReset = $state(0);
  const accentTheme = $derived(draft.theme === "system" ? themeStore.resolved : draft.theme);
  const accentColor = $derived(draft.themeAccents[accentTheme] ?? themeStore.defaultAccent);
  let accentEditor = $state<{ theme: FixedTheme; color: string } | null>(null);
  /** Installed font families for Font, asked once per opening; until then only System. */
  let families = $state.raw<string[]>([]);
  fontFamilies().then(
    (listed) => (families = listed),
    () => {},
  );
  // svelte-ignore state_referenced_locally
  let draftKeys = $state<Keymap>({ ...keymap });
  let search = $state("");
  // svelte-ignore state_referenced_locally
  let active = $state(start ?? "git");
  /** The toolbar edits made since this window opened, for the Toolbar page's Undo. */
  let toolbarHistory = $state.raw<UndoStack<readonly string[]>>(emptyStack());
  let collapsed = $state.raw<ReadonlySet<string>>(new Set());
  /** A search opens every heading with a match; folds made while it is typed are kept
      apart, and clearing it brings back `collapsed` untouched. */
  let filterFolds = $state.raw(NO_FILTER_FOLDS);
  const shown = $derived(shownFolds(collapsed, search, filterFolds));

  const visible = $derived(matchingCategories(search));
  const nodes = $derived(
    CATEGORIES.filter((category) => visible.includes(category.id)).map<
      TreeNode & { title: string; leaf: boolean }
    >((category) => ({
      id: category.id,
      depth: category.parent === undefined ? 0 : 1,
      children: category.parent === undefined ? true : undefined,
      title: category.title,
      leaf: category.parent !== undefined,
    })),
  );
  const current = $derived(CATEGORIES.find((category) => category.id === active));

  // Read when the page is shown: a sign-in remembered from a refusal lands while Cogit runs.
  $effect(() => {
    if (current?.id === "auth") void untrack(() => credentials.refresh());
    if (current?.id === "hosting") void untrack(() => hosting.refresh());
  });
  /** A page with a `*` setting explains the mark here; no page has both a note and one. */
  const note = $derived(current?.note ?? (restartFields(active).length > 0 ? "* Requires restart" : ""));

  let gitCheck = $state.raw<GitCheck>({ state: "idle" });
  let installingCli = $state(false);
  let cliResult = $state("");

  async function installCli() {
    if (installingCli) return;
    installingCli = true;
    cliResult = "";
    try {
      await installCommandLineTool();
      cliResult = "Installed at /usr/local/bin/cogit.";
    } catch (error) {
      cliResult = error instanceof Error ? error.message : String(error);
    } finally {
      installingCli = false;
    }
  }
  // svelte-ignore state_referenced_locally
  let gitInUse = value.gitPath;
  /** The checker drops overtaken answers, so an `ok` is about the path in the field now.
      A bad one only shows its reason: the git in use stays. */
  const gitChecker = createGitChecker(probeGit, (next) => {
    gitCheck = next;
    if (next.state !== "ok" || draft.gitPath === gitInUse) return;
    gitInUse = draft.gitPath;
    onusegit(gitInUse);
  });
  $effect(() => {
    gitChecker.check(untrack(() => draft.gitPath));
    return () => gitChecker.dispose();
  });

  async function browseGit() {
    const { open } = await import("@tauri-apps/plugin-dialog");
    // An extension filter cannot match the extensionless `git` of Unix, so only Windows gets one.
    const picked = await open({
      title: "Select Git Executable",
      multiple: false,
      directory: false,
      filters: ON_WINDOWS ? [{ name: "Git (git.exe)", extensions: ["exe"] }] : undefined,
    });
    if (typeof picked !== "string") return;
    set("gitPath", picked);
    gitChecker.check(picked);
  }

  const editableColors = [
    ["fg.primary", "Text"], ["bg.editor", "Editor background"], ["bg.panel", "Panel background"],
    ["diff.add.line", "Added lines"], ["diff.del.line", "Deleted lines"], ["diff.changed.line", "Changed lines"],
    ["diff.add.word", "Added words"], ["diff.del.word", "Deleted words"], ["diff.changed.word", "Changed words"],
    ["diff.move.line", "Moved lines"], ["diff.lineNumber", "Line numbers"],
    ["syntax.keyword", "Keywords"], ["syntax.string", "Strings"], ["syntax.comment", "Comments"],
    ["syntax.number", "Numbers"], ["syntax.type", "Types"], ["syntax.macro", "Macros"], ["syntax.property", "Properties"],
  ] as const;
  let token = $state<string>("fg.primary");
  let editingColor = $state(false);
  const selectedColor = $derived(draft.themeColors[token] ?? themeStore.colors[token] ?? resolveTheme(accentTheme).tokens[token] ?? accentColor);

  function changeColor(value?: string) {
    const colors = { ...draft.themeColors };
    if (value) colors[token] = value;
    else delete colors[token];
    set("themeColors", colors);
    editingColor = false;
  }

  const files = preferenceFileRequest();
  onDestroy(files.cancel);

  async function transferColors(saveFile: boolean) {
    const current = files.start();
    try {
      const { open, save } = await import("@tauri-apps/plugin-dialog");
      if (!current()) return;
      if (saveFile) {
        const path = await save({ title: "Export Theme", defaultPath: "cogit.theme", filters: [{ name: "Cogit theme", extensions: ["theme"] }] });
        if (!path || !current()) return;
        await exportColors(path, colorFile(themeStore.colors));
      } else {
        const path = await open({ title: "Import Theme", multiple: false, filters: [{ name: "Cogit theme", extensions: ["theme", "json"] }] });
        if (typeof path !== "string" || !current()) return;
        const text = await importColors(path);
        if (!current()) return;
        const colors = parseColors(text);
        if (colors.accent) {
          const accents = { ...draft.themeAccents };
          delete accents[accentTheme];
          draft = { ...draft, themeAccents: accents };
        }
        set("themeColors", colors);
      }
    } catch (err) {
      errors.report(err, saveFile ? "Could not export the theme" : "Could not import the theme");
    }
  }

  let clearing = $state(false);
  let cleared = $state(false);

  async function clearCache() {
    clearing = true;
    cleared = false;
    try {
      await clearAvatarCache();
      avatars.clear();
      cleared = true;
    } catch (err) {
      errors.report(err, "Could not clear the avatar cache");
    } finally {
      clearing = false;
    }
  }

  async function dictionary(index: number) {
    const current = files.start();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({ title: "Choose Dictionary", multiple: false, filters: [{ name: "Dictionary", extensions: ["dic"] }] });
    if (!current() || typeof path !== "string") return;
    const paths = [...draft.dictionaries];
    paths[index] = path;
    set("dictionaries", [...new Set(paths)]);
  }

  async function browseProgram(key: "mergeExternalTool" | "diffExternalTool" | "externalEditor" | ((path: string) => void), title: string) {
    const current = files.start();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({
      title,
      multiple: false,
      directory: false,
      filters: ON_WINDOWS ? [{ name: "Programs", extensions: ["exe", "cmd", "bat"] }] : undefined,
    });
    if (!current() || typeof picked !== "string") return;
    if (typeof key === "function") key(picked);
    else set(key, picked);
  }

  const prefixProblem = $derived(patternProblem(draft.commitPrefixPattern));
  const PROGRAMS = {
    diffExternalTool: ["Select Diff Tool", "Browse for the diff tool"],
    externalEditor: ["Select Editor", "Browse for the editor"],
  } as const;
  const ARGUMENTS = {
    diffExternalToolArgs: '"{local}" "{remote}"',
    externalEditorArgs: '"${file}"',
    commitPrefixTemplate: "$1: ",
  } as const;

  let invalidDatePattern = $state<string | null>(null);
  const datePreview = $derived(formatDatePattern(Date.UTC(2026, 8, 9, 12, 35, 8) / 1000, 90, invalidDatePattern ?? draft.datePattern));

  function updateDatePattern(pattern: string) {
    if (formatDatePattern(0, 0, pattern) === null) invalidDatePattern = pattern;
    else {
      invalidDatePattern = null;
      set("datePattern", pattern);
    }
  }

  function set<K extends keyof Settings>(key: K, next: Settings[K]) {
    files.cancel();
    draft = { ...draft, [key]: next };
    onapply(draft, draftKeys);
  }

  function setAccent(theme: FixedTheme, color?: string) {
    const accents = { ...draft.themeAccents };
    if (color === undefined) delete accents[theme];
    else accents[theme] = color;
    set("themeAccents", accents);
  }

  async function accept() {
    const activeField = document.activeElement;
    if (activeField instanceof HTMLInputElement && activeField.hasAttribute("data-settings-number")) {
      activeField.blur();
      await tick();
    }
    const invalid = panes?.querySelector<HTMLInputElement>('input[data-settings-number][aria-invalid="true"]');
    if (invalid) invalid.focus();
    else onclose();
  }

  /** Reset or Reset All on the "Don't show again" list: settings in one draft change. */
  function resetChoices(choices: readonly SuppressedChoice[]) {
    const plan = resetPlan(choices);
    if (Object.keys(plan.settings).length > 0) {
      draft = { ...draft, ...plan.settings };
      onapply(draft, draftKeys);
    }
    for (const { root, warning } of plan.warnings) onunignore(root, warning);
  }

  function changeToolbar(next: readonly string[]) {
    const edit = recordEdit(toolbarHistory, toolbarLayout, next);
    toolbarHistory = edit.history;
    ontoolbar(edit.layout);
  }

  function undoToolbar() {
    const step = undo(toolbarHistory);
    if (!step) return;
    toolbarHistory = step.stack;
    ontoolbar([...step.state]);
  }

  function onsearch(text: string) {
    search = text;
    const landing = firstMatch(text);
    if (landing) active = landing;
  }

  function toggleNode(id: string) {
    if (search.trim() === "") collapsed = toggle(collapsed, id);
    else filterFolds = toggleFilterFold(filterFolds, search, id);
  }

  /** A page opens; a heading opens or closes, and opening it also opens its first page,
      so the content always belongs to a row the tree shows as selected. */
  function activate(id: string) {
    if (nodes.find((node) => node.id === id)?.leaf) {
      active = id;
      return;
    }
    const opening = shown.has(id);
    toggleNode(id);
    const page = opening ? firstPage(id, visible) : null;
    if (page) active = page;
  }

  /** Marks what the search found in the tree and on the page, without touching the markup:
      the CSS Custom Highlight API paints ranges of the text nodes already there. */
  let panes = $state<HTMLElement>();
  $effect(() => {
    const query = search;
    void [active, nodes];
    if (!panes || typeof CSS === "undefined" || !("highlights" in CSS)) return;
    const found = new Highlight();
    const walker = document.createTreeWalker(panes, NodeFilter.SHOW_TEXT);
    for (let text = walker.nextNode(); text; text = walker.nextNode()) {
      for (const [start, end] of matchRanges(text.textContent ?? "", query)) {
        const range = new Range();
        range.setStart(text, start);
        range.setEnd(text, end);
        found.add(range);
      }
    }
    CSS.highlights.set("settings-match", found);
    return () => CSS.highlights.delete("settings-match");
  });

</script>

<Dialog
  title="Preferences"
  width="min(860px, 94vw)"
  height="min(640px, 88vh)"
  flush
  {onclose}
>
  <div class="panes" bind:this={panes}>
    <nav aria-label="Settings categories">
      <div class="search">
        <FilterField
          size="dialog"
          value={search}
          oninput={(e) => onsearch(e.currentTarget.value)}
          placeholder="Search settings"
        />
      </div>
      <div class="tree">
        <Tree
          {nodes}
          collapsed={shown}
          ontoggle={toggleNode}
          onactivate={activate}
          selected={active}
          label="Settings categories"
        >
          {#snippet row(node)}
            <!-- `holds`: the heading of the page shown, so a closed one still says where it is. -->
            <span
              class={["title truncate", { heading: !node.leaf, holds: current?.parent === node.id }]}>{node.title}</span
            >
          {/snippet}
        </Tree>
        {#if nodes.length === 0}
          <EmptyState title="No setting matches that." />
        {/if}
      </div>
    </nav>

    <section class={["content", { fill: current !== undefined && fillsPane(current) }]}>
      <h3>{current?.title ?? "Preferences"}</h3>

      {#if current}
        {#each current.groups as group (group.title)}
          <div class="group">
            <span class="group-title">{group.title}</span>
            <span class="rule" aria-hidden="true"></span>
          </div>

          {#each group.fields as field (field.key)}
            {#if field.key === "ai"}
              <AiSettings config={draft.ai} onchange={(value) => set("ai", value)} />
            {:else if field.key === "avatars"}
              <div class="row choice" role="radiogroup" aria-label={field.label}>
                <span>{field.label}</span>
                <div class="options">
                  {#if draft.avatars === "ask"}
                    <p class="ask">Not decided yet — nothing is fetched until you choose.</p>
                  {/if}
                  {#each AVATARS as [id, title] (id)}
                    <Radio name="avatars" checked={draft.avatars === id} onchange={() => set("avatars", id)} label={title} />
                  {/each}
                </div>
              </div>
              <button type="button" class="btn" disabled={clearing} onclick={clearCache}>Clear Avatar Cache</button>
              {#if cleared}<p class="hint" role="status">Avatar cache cleared.</p>{/if}
            {:else if field.key === "theme"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={draft.theme}
                  options={THEMES}
                  label={field.label}
                  onchange={(next) => set("theme", next)}
                />
              </div>
            {:else if field.key === "themeColors"}
              <div class="row">
                {@render caption(field)}
                <div class="accent-option">
                  <Select value={token} options={editableColors} label="Color to change" onchange={key => token = key} />
                  <button type="button" class="btn accent-choice" title="Choose color" onclick={() => editingColor = true}>
                    <span class="accent-swatch" style:background={selectedColor}></span>
                    <span class="mono">{selectedColor}</span>
                  </button>
                  <button type="button" class="btn" disabled={!draft.themeColors[token]} onclick={() => changeColor()}>Reset</button>
                </div>
                <div class="accent-option">
                  <button type="button" class="btn" onclick={() => set("themeColors", { ...draft.themeColors,
                    "fg.primary": themeStore.colors["bg.editor"]!, "bg.editor": themeStore.colors["fg.primary"]! })}>Swap Text and Background</button>
                  <button type="button" class="btn" onclick={() => transferColors(false)}>Import…</button>
                  <button type="button" class="btn" onclick={() => transferColors(true)}>Export…</button>
                  <button type="button" class="btn" disabled={!Object.keys(draft.themeColors).length} onclick={() => set("themeColors", {})}>Reset All</button>
                </div>
              </div>
            {:else if field.key === "themeAccents"}
              <div class="row">
                {@render caption(field)}
                <div class="accent-option">
                  <button type="button" class="btn accent-choice" aria-label="Choose accent color, {accentColor}"
                    onclick={() => (accentEditor = { theme: accentTheme, color: accentColor })}>
                    <span class="accent-swatch" style:background={accentColor}></span>
                    <span class="mono">{accentColor}</span>
                  </button>
                  <button type="button" class="btn" disabled={draft.themeAccents[accentTheme] === undefined} onclick={() => setAccent(accentTheme)}>
                    Use Theme Default
                  </button>
                </div>
              </div>
            {:else if field.key === "fontFamily"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={draft.fontFamily}
                  options={fontChoices(families, draft.fontFamily)}
                  label={field.label}
                  onchange={(next) => set("fontFamily", next)}
                />
              </div>
            {:else if field.key === "uiFontSize" || field.key === "diffFontSize" || field.key === "uiZoom"}
              {const key = $derived(field.key)}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={String(draft[key])}
                  options={key === "uiFontSize" ? uiFontChoices(uiMetricsStore.desktopPx) : key === "diffFontSize" ? diffFontChoices() : zoomChoices()}
                  label={field.label}
                  onchange={(next) => set(key, Number(next))}
                />
              </div>
            {:else if field.key === "dateFormat"}
              <div class="row choice" role="radiogroup" aria-label={field.label}>
                <span>{field.label}</span>
                <div class="options">
                  {#each DATE_FORMATS as [id, example] (id)}
                    <Radio name="dateFormat" checked={draft.dateFormat === id} onchange={() => set("dateFormat", id)}>
                      <span class="mono">{example}</span>
                    </Radio>
                  {/each}
                </div>
              </div>
            {:else if field.key === "datePattern"}
              <div class="row">
                {@render caption(field)}
                <div class="options">
                  <input
                    type="text"
                    class="text mono"
                    aria-label={field.label}
                    aria-invalid={datePreview === null}
                    maxlength={MAX_DATE_PATTERN_LENGTH}
                    value={invalidDatePattern ?? draft.datePattern}
                    oninput={(e) => updateDatePattern(e.currentTarget.value)}
                  />
                  {#if datePreview === null}
                    <span class="verdict bad" role="alert"><Icon name="error" /> Enter a valid date pattern.</span>
                  {:else}
                    <span class="mono" aria-live="polite">{datePreview}</span>
                  {/if}
                </div>
              </div>
            {:else if field.key === "backgroundFetchMinutes"}
              <div class="row">
                {@render caption(field)}
                <SettingsSlider label={field.label} min={0} max={60} unit="min" reset={sliderReset}
                  value={draft.backgroundFetchMinutes} onchange={(next) => set("backgroundFetchMinutes", next)} />
              </div>
            {:else if field.key === "protectedBranches"}
              <div class="row">
                {@render caption(field)}
                <input
                  type="text"
                  class="text"
                  aria-label={field.label}
                  value={draft.protectedBranches.join(", ")}
                  onchange={(e) => set("protectedBranches", protectedNames(e.currentTarget.value))}
                />
              </div>
            {:else if field.key === "autoStash" || field.key === "rebaseAutoStash" || field.key === "warnModules" || field.key === "pollClosed" || field.key === "idleGc" || field.key === "compareWorking" || field.key === "askMaster" || field.key === "highlightCurrent" || field.key === "spellEnUs" || field.key === "spellRuRu"}
              {const key = $derived(field.key)}
              <div class="row check">
                <Checkbox checked={draft[key]} onchange={(checked) => set(key, checked)} label={field.label} />
              </div>
            {:else if field.key === "grammarRules"}
              <div class="row">
                {@render caption(field)}
                <input class="text mono" aria-label={field.label} value={draft.grammarRules} onchange={e => set("grammarRules", e.currentTarget.value)} />
              </div>
            {:else if field.key === "dictionaries"}
              <div class="row">
                {@render caption(field)}
                {#each draft.dictionaries as path, i}
                  <div class="path">
                    <input class="text mono" readonly value={path} aria-label="Dictionary path" title={path} />
                    <button class="btn" type="button" onclick={() => dictionary(i)}>Change…</button>
                    <button class="btn" type="button" onclick={() => set("dictionaries", draft.dictionaries.filter(p => p !== path))}>Remove</button>
                  </div>
                {/each}
                <button class="btn" type="button" disabled={draft.dictionaries.length >= 16} onclick={() => dictionary(draft.dictionaries.length)}>Add Dictionary…</button>
              </div>
            {:else if field.key === "spellWords"}
              <div class="row">
                {@render caption(field)}
                <input
                  type="text"
                  class="text"
                  aria-label={field.label}
                  value={draft.spellWords.join(", ")}
                  onchange={(e) => set("spellWords", protectedNames(e.currentTarget.value))}
                />
              </div>
            {:else if field.key === "fetchStaleHours"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={String(draft.fetchStaleHours)}
                  label={field.label}
                  options={staleChoices(draft.fetchStaleHours)}
                  onchange={(next) => set("fetchStaleHours", Number(next))}
                />
              </div>
            {:else if field.key === "gitPath"}
              <div class="row">
                {@render caption(field)}
                <div class="path">
                  <input
                    type="text"
                    class="text"
                    aria-label={field.label}
                    value={draft.gitPath}
                    oninput={(e) => {
                      set("gitPath", e.currentTarget.value);
                      gitChecker.check(e.currentTarget.value);
                    }}
                  />
                  <button type="button" class="btn browse" title="Browse…" aria-label="Browse for the Git executable" onclick={browseGit}>...</button>
                </div>
                {#if gitCheck.state === "ok"}
                  <span class="verdict ok"><Icon name="check" /> {describeCheck(gitCheck)}</span>
                {:else if gitCheck.state === "bad"}
                  <!-- The probe's own words; the git in use stays until one works. -->
                  <span class="verdict bad" role="alert"><Icon name="error" /> {gitCheck.reason}</span>
                {:else if gitCheck.state === "checking"}
                  <span class="verdict">{describeCheck(gitCheck)}</span>
                {/if}
              </div>
            {:else if field.key === "mergeRules" || field.key === "diffRules"}
              {const key = $derived(field.key)}
              {const rules = $derived(draft[key])}
              <div class="row">
                {@render caption(field)}
                {#each rules as rule, i}
                  {const patch = $derived((change: Partial<typeof rule>) => set(key, rules.map((r, j) => i === j ? { ...r, ...change } : r)))}
                  <div class="path">
                    <input class="text" aria-label="File patterns" placeholder="*.txt;*.md" value={rule.patterns} oninput={e => patch({ patterns: e.currentTarget.value })} />
                    <Select value={rule.kind} label="Tool type"
                      options={key === "mergeRules" ? [["builtin","Built-in"],["external","External"]] as const : [["builtin","Built-in"],["external","External"],["viewer","Viewer"]] as const}
                      onchange={kind => patch({ kind })} />
                    <button class="btn" type="button" onclick={() => set(key, rules.filter((_, j) => j !== i))}>Remove</button>
                  </div>
                  {#if rule.kind !== "builtin"}
                    <div class="path">
                      <input class="text" aria-label="Program" placeholder="Program" value={rule.program} oninput={e => patch({ program: e.currentTarget.value })} />
                      <button class="btn browse" type="button" title="Browse…" aria-label="Browse for a program"
                        onclick={() => browseProgram(program => patch({ program }), "Select Program")}>...</button>
                    </div>
                    <input class="text" aria-label="Arguments" placeholder="Arguments" value={rule.args} oninput={e => patch({ args: e.currentTarget.value })} />
                  {/if}
                {/each}
                <button class="btn" type="button" onclick={() => set(key, [...rules, { patterns: "", kind: "builtin", program: "", args: "" }])}>Add File Pattern</button>
              </div>
            {:else if field.key === "mergeExternalTool"}
              <div class="row">
                {@render caption(field)}
                <div class="path">
                  <input
                    type="text"
                    class="text"
                    aria-label={field.label}
                    value={draft.mergeExternalTool}
                    oninput={(e) => set("mergeExternalTool", e.currentTarget.value)}
                  />
                  <button type="button" class="btn browse" title="Browse…" aria-label="Browse for the merge tool" onclick={() => browseProgram("mergeExternalTool", "Select Merge Tool")}>...</button>
                </div>
              </div>
            {:else if field.key === "mergeExternalToolArgs"}
              <div class="row">
                {@render caption(field)}
                <input
                  type="text"
                  class="text"
                  aria-label={field.label}
                  placeholder={'"{base}" "{ours}" "{theirs}" "{result}"'}
                  value={draft.mergeExternalToolArgs}
                  oninput={(e) => set("mergeExternalToolArgs", e.currentTarget.value)}
                />
              </div>
            {:else if field.key === "diffExternalTool" || field.key === "externalEditor"}
              {const key = $derived(field.key)}
              <div class="row">
                {@render caption(field)}
                <div class="path">
                  <input
                    type="text"
                    class="text"
                    aria-label={field.label}
                    value={draft[key]}
                    oninput={(e) => set(key, e.currentTarget.value)}
                  />
                  <button type="button" class="btn browse" title="Browse…" aria-label={PROGRAMS[key][1]} onclick={() => browseProgram(key, PROGRAMS[key][0])}>...</button>
                </div>
              </div>
            {:else if field.key === "diffExternalToolArgs" || field.key === "externalEditorArgs" || field.key === "commitPrefixTemplate"}
              {const key = $derived(field.key)}
              <div class="row">
                {@render caption(field)}
                <input
                  type="text"
                  class="text mono"
                  aria-label={field.label}
                  placeholder={ARGUMENTS[key]}
                  value={draft[key]}
                  oninput={(e) => set(key, e.currentTarget.value)}
                />
              </div>
            {:else if field.key === "fileDoubleClick"}
              <div class="row">
                {@render caption(field)}
                <Select value={draft.fileDoubleClick} options={[["open", "Open File"], ["stage", "Stage / Unstage"]] as const} label={field.label} onchange={(next) => set("fileDoubleClick", next)} />
              </div>
            {:else if field.key === "filterCase"}
              <div class="row">
                {@render caption(field)}
                <Select value={draft.filterCase} options={[["ignore", "Ignore Case"], ["match", "Match Case"], ["smart", "Smart Case"]] as const} label={field.label} onchange={(next) => set("filterCase", next)} />
              </div>
            {:else if field.key === "messageGuides"}
              <div class="row check">
                <Checkbox checked={draft.messageGuides} onchange={(checked) => set("messageGuides", checked)} label={field.label} title={field.hint} />
              </div>
            {:else if field.key === "messageSubjectColumn" || field.key === "messageBodyColumn"}
              {const key = $derived(field.key)}
              <label class="row">
                {@render caption(field)}
                <input
                  type="number"
                  class="text"
                  aria-label={field.label}
                  min="1"
                  max={MAX_GUIDE_COLUMN}
                  disabled={!draft.messageGuides}
                  value={draft[key]}
                  onchange={(e) => {
                    const next = e.currentTarget.valueAsNumber;
                    if (validGuideColumn(next)) set(key, next);
                    else e.currentTarget.value = String(draft[key]);
                  }}
                />
              </label>
            {:else if field.key === "emptyIndex"}
              <div class="row">
                {@render caption(field)}
                <Select value={draft.emptyIndex} options={[["all","All including untracked"],["tracked","All tracked"],["ask","Ask"]] as const} label={field.label} onchange={(next) => set("emptyIndex", next)} />
              </div>
            {:else if field.key === "appProxy"}
              <div class="row">
                {@render caption(field)}
                <Select value={draft.appProxy} options={[["default","Application defaults"],["none","No proxy"],["system","System"],["custom","Custom"],["git","Global Git proxy"]] as const} label={field.label} onchange={(next) => set("appProxy", next)} />
              </div>
            {:else if field.key === "commitComments"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={draft.commitComments}
                  options={[["keep", "Keep"], ["strip", "Strip on Commit"]] as const}
                  label={field.label}
                  onchange={(next) => set("commitComments", next)}
                />
              </div>
            {:else if field.key === "commitPrefixPattern"}
              <div class="row">
                {@render caption(field)}
                <input
                  type="text"
                  class="text mono"
                  aria-label={field.label}
                  aria-invalid={prefixProblem !== null}
                  placeholder={"^(?:feature|bugfix)/([A-Z]+-\\d+)"}
                  value={draft.commitPrefixPattern}
                  oninput={(e) => set("commitPrefixPattern", e.currentTarget.value)}
                />
                {#if prefixProblem}
                  <span class="verdict bad" role="alert"><Icon name="error" /> {prefixProblem}</span>
                {/if}
              </div>
            {:else if field.key === "algorithm"}
              <div class="row choice" role="radiogroup" aria-label={field.label}>
                <span>{field.label}</span>
                <div class="options">
                  {#each ALGORITHMS as [id, title] (id)}
                    <Radio name="algorithm" checked={draft.algorithm === id} onchange={() => set("algorithm", id)} label={title} />
                  {/each}
                </div>
              </div>
            {:else if field.key === "ignoreWhitespace"}
              <div class="row choice" role="radiogroup" aria-label={field.label}>
                <span>{field.label}</span>
                <div class="options">
                  {#each WHITESPACE as [id, title] (id)}
                    <Radio name="ignoreWhitespace" checked={draft.ignoreWhitespace === id} onchange={() => set("ignoreWhitespace", id)} label={title} />
                  {/each}
                </div>
              </div>
            {:else if field.key === "diffLayout"}
              <div class="row choice" role="radiogroup" aria-label={field.label}>
                <span>{field.label}</span>
                <div class="options">
                  {#each DIFF_LAYOUTS as [id, title] (id)}
                    <Radio name="diffLayout" checked={draft.diffLayout === id} onchange={() => set("diffLayout", id)} label={title} />
                  {/each}
                </div>
              </div>
            {:else if field.key === "contextLines"}
              <div class="row">
                {@render caption(field)}
                <SettingsSlider label={field.label} min={0} max={25} reset={sliderReset}
                  value={draft.contextLines} onchange={(next) => set("contextLines", next)} />
              </div>
            {:else if field.key === "diffSplit"}
              <div class="row">
                {@render caption(field)}
                <SettingsSlider label={field.label} min={20} max={80} unit="%" reset={sliderReset}
                  value={Math.round(draft.diffSplit * 100)} onchange={(next) => set("diffSplit", next / 100)} />
              </div>
            {:else if field.key === "laneWidth"}
              <div class="row">
                {@render caption(field)}
                <SettingsSlider label={field.label} min={LANE_WIDTH.min} max={LANE_WIDTH.max} unit="px" reset={sliderReset}
                  value={draft.laneWidth} onchange={(next) => set("laneWidth", next)} />
              </div>
            {:else if field.key === "detectMoves"}
              <div class="row check">
                <Checkbox checked={draft.detectMoves} onchange={(checked) => set("detectMoves", checked)} label={field.label} />
              </div>
            {:else if field.key === "diffWholeFile"}
              <div class="row check">
                <Checkbox checked={draft.diffWholeFile} onchange={(checked) => set("diffWholeFile", checked)} label={field.label} />
              </div>
            {:else if field.key === "diffWrap"}
              <div class="row check">
                <Checkbox checked={draft.diffWrap} onchange={(checked) => set("diffWrap", checked)} label={field.label} />
              </div>
            {:else if field.key === "startupShowWelcome"}
              <div class="row check">
                <Checkbox
                  checked={draft.startupShowWelcome}
                  onchange={(checked) => set("startupShowWelcome", checked)}
                  label={field.label}
                />
              </div>
            {:else if field.key === "startupPerspective"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={draft.startupPerspective}
                  options={PERSPECTIVE_CHOICES}
                  label={field.label}
                  onchange={(next) => set("startupPerspective", next as PerspectiveId)}
                />
              </div>
            {:else if field.key === "refsShowPseudoRefs"}
              <div class="row check">
                <Checkbox
                  checked={draft.refsShowPseudoRefs}
                  onchange={(checked) => set("refsShowPseudoRefs", checked)}
                  label={field.label}
                />
              </div>
            {:else if field.key === "suppressions"}
              {const choices = $derived(suppressedChoices(draft.confirmExit, ignored, draft.confirmLocalCheckout))}
              <!-- A description above the list, full width: in the label column it wrapped mid-quote. -->
              <p class="lead" id="suppressed-title">{field.label}.</p>
              {#if choices.length === 0}
                <p class="hint wide">Nothing is hidden: every dialog and warning still shows.</p>
              {:else}
                <ul class="suppressed" aria-labelledby="suppressed-title">
                  {#each choices as choice (choice.id)}
                    <li>
                      <span class="grow truncate" title={choice.scope ? `${choice.label} — ${choice.scope}` : choice.label}>
                        {choice.label}{#if choice.scope}<span class="scope"> — {choice.scope}</span>{:else}<span class="scope"> — everywhere</span>{/if}
                      </span>
                      <button
                        type="button"
                        class="btn"
                        aria-label={`Reset ${choice.label}`}
                        onclick={() => resetChoices([choice])}>Reset</button
                      >
                    </li>
                  {/each}
                </ul>
                <div class="reset-all">
                  <button type="button" class="btn" onclick={() => resetChoices(choices)}>Reset All</button>
                </div>
              {/if}
            {:else if field.key === "notificationsTaskbar"}
              <div class="row check">
                <Checkbox checked={draft.notificationsTaskbar} onchange={(checked) => set("notificationsTaskbar", checked)} label={field.label} />
              </div>
            {:else if field.key === "notificationsTaskbarFlash"}
              <div class="row check nested">
                <Checkbox checked={draft.notificationsTaskbarFlash} disabled={disabledBy(draft, field.dependsOn)} onchange={(checked) => set("notificationsTaskbarFlash", checked)} label={field.label} />
              </div>
            {:else if field.key === "notificationsSystem"}
              <div class="row check">
                <Checkbox checked={draft.notificationsSystem} onchange={(checked) => set("notificationsSystem", checked)} label={field.label} />
              </div>
            {:else if field.key === "notificationsSystemSuccess"}
              <div class="row check nested">
                <Checkbox checked={draft.notificationsSystemSuccess} disabled={disabledBy(draft, field.dependsOn)} onchange={(checked) => set("notificationsSystemSuccess", checked)} label={field.label} />
              </div>
            {:else if field.key === "notificationsSystemFailure"}
              <div class="row check nested">
                <Checkbox checked={draft.notificationsSystemFailure} disabled={disabledBy(draft, field.dependsOn)} onchange={(checked) => set("notificationsSystemFailure", checked)} label={field.label} />
              </div>
            {:else if field.key === "autoInstall"}
              <div class="row check">
                <Checkbox checked={draft.autoInstall} disabled={!draft.autoUpdate} onchange={checked => set("autoInstall", checked)} label={field.label} />
              </div>
            {:else if field.key === "autoUpdate"}
              <div class="row check">
                <Checkbox checked={draft.autoUpdate} onchange={(checked) => set("autoUpdate", checked)} label={field.label} />
              </div>
            {:else if field.key === "wordDiff"}
              <div class="row check nested">
                <Checkbox checked={draft.wordDiff} disabled={disabledBy(draft, field.dependsOn)} onchange={(checked) => set("wordDiff", checked)} label={field.label} />
              </div>
            {:else if field.key === "terminal"}
              <div class="row">
                <span>{field.label}</span>
                <Select
                  value={draft.terminal}
                  options={terminals.map((choice) => [choice.id, choice.label] as const)}
                  label={field.label}
                  onchange={(next) => set("terminal", next)}
                />
              </div>
              {#if ON_MAC}
                <div class="row">
                  <button class="btn" type="button" disabled={installingCli} onclick={installCli}>Install Command Line Tool</button>
                  <span class="verdict" role="status">{cliResult}</span>
                </div>
              {/if}
            {:else if field.key === "diffLimit"}
              <div class="row">
                {@render caption(field)}
                <input class="text" inputmode="numeric" aria-label={field.label} value={draft.diffLimit}
                  onchange={(event) => {
                    const value = Number(event.currentTarget.value);
                    if (validDiffLimit(value)) set("diffLimit", value);
                    else event.currentTarget.value = String(draft.diffLimit);
                  }} />
              </div>
            {:else if field.key === "logLevel"}
              <div class="row">
                {@render caption(field)}
                <Select
                  value={draft.logLevel}
                  options={LOG_LEVELS.map((level) => [level, level] as const)}
                  label={field.label}
                  onchange={(next) => set("logLevel", next)}
                />
              </div>
            {:else if field.key.startsWith("graph")}
              <GraphField {field} value={draft} onset={set} {sliderReset} />
            {:else if field.key === "gitConfig"}
              <NetworkSettings gitConfig />
            {:else if field.key === "proxyUrl"}
              <div class="row">
                {@render caption(field)}
                <input class="text mono" aria-label={field.label} placeholder="http://proxy.example.org:8080" spellcheck="false"
                  disabled={draft.appProxy !== "custom"} value={draft.proxyUrl}
                  onchange={event => {
                    const value = event.currentTarget.value.trim();
                    if (validProxy(value) || !value) set("proxyUrl", value);
                    else {
                      event.currentTarget.value = draft.proxyUrl;
                      errors.message("Use an HTTP proxy URL without credentials.", "Invalid proxy");
                    }
                  }} />
                {#if draft.appProxy === "custom" && !validProxy(draft.proxyUrl)}
                  <p role="alert">Set a valid URL to use the custom proxy.</p>
                {/if}
              </div>
            {:else if field.key === "network"}
              <NetworkSettings />
            {:else if field.key === "userCommands"}
              <UserCommandsEditor
                commands={draft.userCommands}
                builtins={effective(bindings, draftKeys)}
                bindingLabels={Object.fromEntries(bindings.map((binding) => [binding.id, binding.label]))}
                onchange={(next) => set("userCommands", next)}
              />
            {:else if field.key === "toolbar"}
              <ToolbarEditor
                layout={toolbarLayout}
                onchange={changeToolbar}
                canUndo={canUndo(toolbarHistory)}
                onundo={undoToolbar}
              />
            {:else if field.key === "keymap"}
              <KeymapEditor
                {bindings}
                toolCommands={draft.userCommands}
                overrides={draftKeys}
                onchange={(next) => {
                  // Applied as it is chosen, like every other field here (R-122).
                  draftKeys = next;
                  onapply(draft, draftKeys);
                }}
              />
            {/if}

            {#if field.hint}<p class="hint">{field.hint}</p>{/if}
          {/each}
        {/each}

        {#if current.id === "auth"}
          <p class="lead" id="sign-ins-title">
            Logins for https:// remotes and ssh keys for ssh remotes, each used only for its own host. Cogit keeps them in
            its own encrypted password store, protected by a master password if you set one.
          </p>
          {#if credentials.state === "locked"}
            <p class="hint wide">The password store is locked: unlock it to see what it holds.</p>
          {:else if credentials.known.length === 0}
            <p class="hint wide">Nothing stored yet. Cogit asks when a remote wants a sign-in, or add one here.</p>
          {:else}
            <ul class="suppressed" aria-labelledby="sign-ins-title">
              <li class="head"><span class="grow">Host</span><span class="user">User or key</span><span class="action"></span></li>
              {#each credentials.known as known (known.host + (known.keyPath ?? ""))}
                {const who = $derived(known.keyPath ?? known.username ?? "(token)")}
                <li>
                  <span class="grow truncate mono" title={known.host}>{known.host}</span>
                  <span class={["user truncate", { mono: known.keyPath !== null }]} title={known.keyPath ?? known.username ?? "Access token"}
                    >{who}</span
                  >
                  <button
                    type="button"
                    class="btn action"
                    disabled={!credentials.hasMasterPassword}
                    title={credentials.hasMasterPassword ? "Verify your master password to view this sign-in" : "Set a master password first"}
                    onclick={() => reveal = known}>Show Password…</button>
                  <button type="button" class="btn action"
                    aria-label={`Remove the sign-in for ${known.host}`}
                    onclick={() => void credentials.remove(known)}>Remove</button
                  >
                </li>
              {/each}
            </ul>
          {/if}
          <div class="reset-all">
            {#if credentials.state === "locked"}
              <button type="button" class="btn" onclick={() => void credentials.unlock()}>Unlock…</button>
            {:else}
              <button type="button" class="btn" onclick={() => void credentials.add()}>Add…</button>
              <button
                type="button"
                class="btn"
                disabled={credentials.known.length === 0}
                onclick={() => void credentials.removeAll()}>Remove All</button
              >
            {/if}
            <button type="button" class="btn" onclick={() => void credentials.changeMasterPassword()}
              >{credentials.state === "missing" ? "Set Master Password…" : "Change Master Password…"}</button
            >
          </div>
        {/if}

        {#if current.id === "hosting"}
          <p class="lead" id="hosting-title">
            Accounts on GitHub, GitLab (also self-hosted, and GitHub Enterprise) and Bitbucket, several per server if you
            like. Their access tokens stay in Cogit's encrypted password store.
          </p>
          {#if hosting.state === "locked"}
            <p class="hint wide">The password store is locked: unlock it to see the accounts.</p>
          {:else if hosting.accounts.length === 0}
            <p class="hint wide">No accounts yet.</p>
          {:else}
            <ul class="suppressed" aria-labelledby="hosting-title">
              <li class="head">
                <span class="provider">Provider</span><span class="grow">Server</span><span class="user">Login</span><span
                  class="action"
                ></span><span class="action"></span>
              </li>
              {#each hosting.accounts as account (account.id)}
                {const checked = $derived(hosting.checked[account.id])}
                <li>
                  <span class="provider">{providerLabel(account.provider)}</span>
                  <span class="grow truncate mono" title={serverOf(account)}>{serverOf(account)}</span>
                  <span
                    class="user truncate"
                    title={account.useForGit ? "The token also signs in Git over HTTPS" : "Not used for Git"}
                    >{account.login}{account.useForGit ? "" : " (API only)"}</span
                  >
                  <button
                    type="button"
                    class="btn action"
                    disabled={checked?.state === "checking"}
                    aria-label={`Check the token of ${account.login}`}
                    onclick={() => void hosting.check(account)}>Check</button
                  >
                  <button
                    type="button"
                    class="btn action"
                    aria-label={`Remove the account ${account.login}`}
                    onclick={() => void hosting.remove(account)}>Remove</button
                  >
                </li>
                {#if checked && checked.state !== "checking"}
                  <li class={["checked", { failed: checked.state === "failed" }]} role="status">
                    {checked.state === "ok" ? `Token works: signed in as ${checked.login}` : checked.error}
                  </li>
                {/if}
              {/each}
            </ul>
          {/if}
          <div class="reset-all">
            {#if hosting.state === "locked"}
              <button type="button" class="btn" onclick={() => void hosting.unlock()}>Unlock…</button>
            {:else}
              <button type="button" class="btn" onclick={() => void hosting.openAdd()}>Add…</button>
            {/if}
          </div>
          {#if hosting.state === "unlocked" && hosting.accounts.length > 0}
            <label class="lookup">
              <span>Account for a remote URL</span>
              <input
                type="text"
                class="mono"
                spellcheck="false"
                placeholder="git@github.com:owner/repo.git"
                onchange={(event) => void hosting.find(event.currentTarget.value)}
              />
            </label>
            {#if hosting.lookup}
              <p class="hint wide" role="status">
                {#if hosting.lookup.error}
                  {hosting.lookup.error}
                {:else if hosting.lookup.found}
                  {providerLabel(hosting.lookup.found.account.provider)} · {hosting.lookup.found.account.login} · {hosting
                    .lookup.found.repository}
                {:else}
                  No account serves this URL.
                {/if}
              </p>
            {/if}
            <p class="hint wide">
              Of several accounts on one server, a remote uses the one whose login is the user name in its URL, else
              the one whose login owns the repository, else the first listed.
            </p>
          {/if}
        {/if}

        {#if current.id === "advanced"}
          <p class="hint wide">
            Nothing here yet. Cache limits and the filesystem debouncer land with the
            performance work.
          </p>
        {/if}
      {/if}
    </section>
  </div>

  {#snippet footer()}
    <span class="note">{note}</span>
    <button class="btn"
      type="button"
      onclick={() => {
        if (active === "toolbar") {
          changeToolbar(DEFAULT_LAYOUT);
          return;
        }
        if (active === "graph") invalidDatePattern = null;
        sliderReset += 1;
        files.cancel();
        draft = restoreCategory(draft, active);
        draftKeys = restoreKeys(draftKeys, active);
        onapply(draft, draftKeys);
      }}
    >
      Restore Defaults
    </button>
    <button class="btn" type="button" title="Put everything back to how it was when this opened" onclick={onrevert}>
      Cancel
    </button>
    <button type="button" class="btn primary" onclick={accept}>OK</button>
  {/snippet}
</Dialog>
{#if reveal}
  <RevealCredential entry={reveal} onclose={() => reveal = null} />
{/if}

{#if editingColor}
  <AccentColorDialog title="Custom Color" value={selectedColor.slice(0, 7)} onclose={() => editingColor = false} onselect={changeColor} />
{/if}
{#if accentEditor}
  {const { theme, color } = $derived(accentEditor)}
  <AccentColorDialog value={color} onclose={() => (accentEditor = null)} onselect={(next) => {
    setAccent(theme, next);
    accentEditor = null;
  }} />
{/if}

{#snippet caption(field: Field)}
  <span
    >{field.label}{#if isSetting(field.key) && needsRestart(field.key)}<button
        type="button"
        class="star"
        aria-label="Requires restart: read only when Cogit starts."
        data-tip="Requires restart: read only when Cogit starts.">*</button
      >{/if}</span
  >
{/snippet}

<style>
  .lead {
    margin: 0 0 var(--sp-4);
    font-size: var(--fs-dense);
    color: var(--text-secondary);
  }

  .suppressed {
    display: flex;
    flex-direction: column;
    margin: 0 0 var(--sp-4);
    padding: 0;
    list-style: none;
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    background: var(--surface-input);
  }

  .suppressed li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: var(--h-row);
    padding: var(--sp-1) var(--sp-2) var(--sp-1) var(--sp-4);
    font-size: var(--fs-dense);
  }

  .suppressed li + li {
    border-top: 1px solid var(--divider);
  }

  .suppressed .grow {
    flex: 1 1 auto;
    min-width: 0;
  }

  .reset-all {
    display: flex;
    justify-content: flex-end;
  }

  .suppressed .head {
    color: var(--text-secondary);
  }

  .suppressed .user {
    flex: 0 0 160px;
    min-width: 0;
  }

  .suppressed .action {
    flex: 0 0 auto;
    min-width: 72px;
  }

  .reset-all {
    gap: var(--sp-3);
  }

  .suppressed .provider {
    flex: 0 0 80px;
  }

  .suppressed .checked {
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }

  .suppressed .checked.failed {
    color: var(--status-danger);
  }

  .lookup {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: var(--sp-6) 0 var(--sp-3);
    font-size: var(--fs-dense);
    color: var(--text-secondary);
  }

  .suppressed .scope {
    color: var(--text-secondary);
  }

  .panes {
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
  }

  nav {
    display: flex;
    flex-direction: column;
    flex: 0 0 clamp(172px, 36%, 248px);
    min-height: 0;
    overflow: hidden;
    border-right: 1px solid var(--divider);
  }

  /* The dialog's shared field is 100% wide and border-box (Dialog.svelte), and its rule
     outranks a scoped one here; the gutter is this wrapper's padding, since a margin on
     the field itself would push it past the sidebar into the content pane. */
  .search {
    flex: 0 0 auto;
    min-width: 0;
    padding: var(--sp-4);
  }

  .tree {
    flex: 1 1 auto;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
  }

  .title {
    min-width: 0;
    color: var(--text-primary);
  }

  .title.heading {
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .title.heading.holds {
    color: var(--text-primary);
  }

  :global(::highlight(settings-match)) {
    background-color: var(--search-hit);
  }

  .content {
    flex: 1 1 auto;
    min-width: 0;
    padding: var(--sp-5) var(--sp-6);
    overflow-x: hidden;
    overflow-y: auto;
    container-type: inline-size;
  }

  /* A page whose editor scrolls its own list: title, group and the editor's head stay put,
     the list takes the rest of the height. Never a second scrollbar around the first. */
  .content.fill {
    display: flex;
    flex-direction: column;
    overflow-y: hidden;
  }

  .content.fill > :global(*) {
    flex: 0 0 auto;
  }

  .content.fill > :global(:last-child) {
    flex: 1 1 auto;
    min-height: 0;
  }

  h3 {
    margin: 0 0 var(--sp-5);
    font-size: var(--fs-ui);
    font-weight: 600;
  }

  .group {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    margin: var(--sp-6) 0 var(--sp-4);
  }

  .group:first-of-type {
    margin-top: 0;
  }

  .group-title {
    flex: 0 0 auto;
    color: var(--text-secondary);
    font-size: var(--fs-header);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .rule {
    flex: 1 1 auto;
    height: 1px;
    background: var(--divider);
  }

  .row {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr);
    align-items: center;
    justify-items: start;
    gap: var(--sp-4);
    min-height: var(--h-row);
    margin-bottom: var(--sp-3);
    font-size: var(--fs-dense);
  }

  .row.choice {
    align-items: start;
  }

  /* Controls fill their column; only the labels stay at its left edge. */
  .row > :global(:not(span)) {
    justify-self: stretch;
    width: 100%;
  }

  .row.check {
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--sp-3);
    justify-items: start;
  }

  .row.check > span {
    justify-self: start;
    text-align: left;
  }

  /* A dependent switch sits under the one it depends on. */
  .row.check.nested {
    padding-left: var(--sp-7);
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .accent-option {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--sp-3);
  }

  .accent-choice {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .accent-swatch {
    width: 16px;
    height: 16px;
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
  }

  .text {
    flex: 1 1 auto;
    min-width: 0;
    height: var(--h-input);
    padding: 0 var(--sp-3);
    background: var(--surface-input);
    color: var(--text-primary);
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    font-size: var(--fs-dense);
  }

  .hint {
    margin: 0 0 var(--sp-4) var(--sp-7);
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  .hint.wide {
    margin-left: 0;
  }

  .path {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .path .text {
    flex: 1 1 0;
  }

  .browse {
    flex: 0 0 auto;
  }

  /* Second grid row of the settings row, under the input, never beside the label. */
  .row > .verdict {
    grid-column: 2;
    justify-self: start;
    width: auto;
  }

  .verdict {
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  .verdict.ok {
    color: var(--status-add);
  }

  .verdict.bad {
    color: var(--status-delete);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .star {
    padding: 0;
    background: none;
    border: 0;
    font: inherit;
    text-align: left;
  }

  .star {
    margin-left: var(--sp-2);
    color: var(--text-secondary);
    cursor: help;
  }

  .ask {
    margin: 0 0 var(--sp-2);
    color: var(--status-modify);
    font-size: var(--fs-header);
  }

  .note {
    flex: 1 1 auto;
    color: var(--text-secondary);
    font-size: var(--fs-header);
  }

  /* A nested option that its parent has switched off says so rather than looking live. */
  label:has(input:disabled),
  .row:has(:global(input:disabled)) {
    color: var(--text-secondary);
    opacity: 0.6;
  }

  /* A narrow window: label above its control instead of a second column that cannot fit. */
  @container (max-width: 440px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      align-items: start;
    }

    .row > .verdict {
      grid-column: 1;
    }
  }
</style>
