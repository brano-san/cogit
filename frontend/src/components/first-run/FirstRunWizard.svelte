<script lang="ts">
  import { onMount, tick } from "svelte";
  import Dialog from "$components/common/Dialog.svelte";
  import { PANEL_TITLES } from "$lib/app-commands";
  import { FIRST_RUN_STEPS, firstRunChoices, type FirstRunChoices } from "$lib/first-run";
  import { PANELS, PERSPECTIVE_CHOICES, type PerspectiveId } from "$lib/perspectives";
  import { THEMES, type FixedTheme, type Settings, type Theme } from "$lib/settings";
  import { SYSTEM_THEME_QUERY } from "$lib/theme-cache";
  import { panelBoxes, WINDOW_LAYOUT_CHOICES, type WindowLayout } from "$lib/window-layout";
  import { themeStore } from "$stores/theme.svelte";
  import icon from "../../../../src-tauri/icons/64x64.png";
  import OptionCard from "$components/common/OptionCard.svelte";
  import Segmented from "$components/common/Segmented.svelte";
  import SwitchRow from "$components/common/SwitchRow.svelte";
  import ThemePreview from "./ThemePreview.svelte";
  import WizardStepper from "./WizardStepper.svelte";
  import WorkspacePreview from "./WorkspacePreview.svelte";

  interface Props {
    settings: Settings;
    /** `null`: skipped, whichever way it was closed. */
    onfinish: (choices: FirstRunChoices | null) => void;
  }

  let { settings, onfinish }: Props = $props();

  // svelte-ignore state_referenced_locally
  let choices = $state<FirstRunChoices>(firstRunChoices(settings));
  let at = $state(0);
  const step = $derived(FIRST_RUN_STEPS[at]!);
  const last = $derived(at === FIRST_RUN_STEPS.length - 1);
  let page = $state<HTMLElement>();

  const absent = $derived.by(() => {
    const shown = panelBoxes(choices.activeLayout, choices.startupPerspective).map((box) => box.panel);
    return PANELS.filter((panel) => !shown.includes(panel)).map((panel) => PANEL_TITLES[panel]);
  });

  const LAYOUT_HINTS: Record<WindowLayout, string> = {
    standard: "History, working files, and diff.",
    log: "Commit history, changed files, and diff.",
    workingTree: "Files, diff, and commit message.",
  };

  const PERSPECTIVE_HINTS: Record<PerspectiveId, string> = {
    main: "Full workspace with all panels.",
    review: "More space for commit history and diff.",
  };

  /** The palette System stands for. The web view reports the theme of the window, so once a
      fixed theme is previewed its answer says nothing about the system. */
  let systemTheme = $state<FixedTheme>("light");

  onMount(() => {
    void show(0, false);
    const media = matchMedia(SYSTEM_THEME_QUERY);
    const read = () => {
      if (choices.theme === "system") systemTheme = media.matches ? "dark" : "light";
    };
    systemTheme = media.matches ? "dark" : "light";
    media.addEventListener("change", read);
    return () => media.removeEventListener("change", read);
  });

  function preview(theme: Theme) {
    themeStore.apply(theme, settings.themeAccents, settings.themeColors, settings.highlightCurrent);
  }

  function pickTheme(theme: Theme) {
    choices.theme = theme;
    preview(theme);
  }

  /** What is chosen in the step takes the focus: the arrows pick at once, Enter goes on. On a
      step of independent switches the heading does, or the first would look chosen. The ring
      around it waits for the first key: a setup that has just opened was not reached by one. */
  async function show(next: number, focusVisible?: boolean) {
    at = next;
    await tick();
    page?.scrollTo({ top: 0 });
    page?.querySelector<HTMLElement>("input[type=radio]:checked, h2[tabindex]")?.focus({ preventScroll: true, focusVisible });
  }

  function next() {
    if (last) onfinish($state.snapshot(choices));
    else void show(at + 1);
  }

  function skip() {
    preview(settings.theme);
    onfinish(null);
  }
</script>

<Dialog
  title="Welcome to Cogit"
  onclose={skip}
  onconfirm={next}
  width="min(760px, 94vw)"
  height="min(560px, 92vh)"
  inset="var(--sp-7)"
  keepOnScrim
  flush
>
  {#snippet heading()}
    <img class="logo" src={icon} alt="" width="28" height="28" />
    <h1>Welcome to Cogit</h1>
    <WizardStepper steps={FIRST_RUN_STEPS} {at} onpick={(index) => void show(index)} />
  {/snippet}

  <div class="page" bind:this={page}>
    {#key step.id}
      <section class="step" aria-labelledby="first-run-title">
        {#if step.id === "appearance"}
          <h2 id="first-run-title">Choose your theme</h2>
          <p class="lead">Pick a theme that feels right for your workspace.</p>
          <div class="themes" role="radiogroup" aria-labelledby="first-run-title">
            {#each THEMES as [id, title] (id)}
              <OptionCard
                name="first-run-theme"
                {title}
                icon={id === "system" ? "monitor" : undefined}
                tip={id === "system" ? "Matches your system" : undefined}
                checked={choices.theme === id}
                onchange={() => pickTheme(id)}
              >
                {#snippet picture()}<ThemePreview theme={id === "system" ? systemTheme : id} />{/snippet}
              </OptionCard>
            {/each}
          </div>
        {:else if step.id === "workspace"}
          <h2 id="first-run-title">Set up your workspace</h2>
          <p class="lead">Choose how you want to work with your repositories.</p>
          <div class="workspace">
            <div class="choices">
              <div class="layouts" role="radiogroup" aria-label="Layout">
                {#each WINDOW_LAYOUT_CHOICES as [id, title] (id)}
                  <OptionCard
                    row
                    name="first-run-layout"
                    {title}
                    hint={LAYOUT_HINTS[id]}
                    checked={choices.activeLayout === id}
                    onchange={() => (choices.activeLayout = id)}
                  >
                    {#snippet picture()}
                      <span class="sign"><WorkspacePreview small layout={id} perspective="main" /></span>
                    {/snippet}
                  </OptionCard>
                {/each}
              </div>
              {#if choices.activeLayout === "standard"}
                <div class="perspective">
                  <span class="caption" id="first-run-perspective">Perspective</span>
                  <Segmented
                    name="first-run-perspective"
                    options={PERSPECTIVE_CHOICES}
                    value={choices.startupPerspective}
                    labelledby="first-run-perspective"
                    describedby="first-run-perspective-hint"
                    onchange={(id) => (choices.startupPerspective = id)}
                  />
                  <p class="note" id="first-run-perspective-hint">{PERSPECTIVE_HINTS[choices.startupPerspective]}</p>
                </div>
              {/if}
            </div>
            <div class="stage">
              <div class="window" aria-hidden="true">
                <WorkspacePreview layout={choices.activeLayout} perspective={choices.startupPerspective} />
              </div>
              <p class="note" aria-live="polite">
                {absent.length === 0 ? "Every panel is shown." : `Not shown: ${absent.join(", ")}.`}
                Show or hide any panel in the View menu.
              </p>
            </div>
          </div>
        {:else}
          <h2 id="first-run-title" tabindex="-1">A few final preferences</h2>
          <p class="lead">You can change these settings anytime in Preferences.</p>
          <div class="preferences">
            <SwitchRow
              icon="sync"
              title="Check for updates on startup"
              checked={choices.autoUpdate}
              onchange={(checked) => (choices.autoUpdate = checked)}
            >
              Cogit checks for new versions when it starts and notifies you when an update is available.
            </SwitchRow>
            <SwitchRow
              icon="person"
              title="Show author avatars"
              checked={choices.avatars === "gravatar"}
              onchange={(checked) => (choices.avatars = checked ? "gravatar" : "off")}
            >
              Load avatars from Gravatar using an MD5 hash of each author’s email address. The email address itself is not sent.
            </SwitchRow>
          </div>
        {/if}
      </section>
    {/key}
  </div>

  {#snippet footer()}
    <button type="button" class="skip" onclick={skip}>Skip setup</button>
    <button type="button" class={["btn lg", { gone: at === 0 }]} disabled={at === 0} onclick={() => void show(at - 1)}>Back</button>
    <button type="button" class="btn lg primary" onclick={next}>{last ? "Get started" : "Continue"}</button>
  {/snippet}
</Dialog>

<style>
  .logo {
    flex: 0 0 auto;
  }

  h1 {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0;
    font-size: var(--fs-ui);
    font-weight: 600;
    white-space: nowrap;
  }

  .page {
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden auto;
  }

  .step {
    display: flex;
    flex-direction: column;
    min-height: 100%;
    box-sizing: border-box;
    padding: var(--sp-7);
    animation: step-in var(--t-dialog) var(--ease-out);
  }

  @keyframes step-in {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
  }

  h2 {
    margin: 0;
    color: var(--text-primary);
    font-size: calc(var(--fs-ui) + 5px);
    font-weight: 600;
    line-height: 1.3;
  }

  h2:focus {
    outline: none;
  }

  .lead {
    margin: var(--sp-2) 0 var(--sp-5);
    color: var(--text-secondary);
  }

  .themes {
    display: grid;
    flex: 1 1 auto;
    grid-template: repeat(2, minmax(130px, 1fr)) / repeat(3, minmax(0, 1fr));
    gap: var(--sp-5);
  }

  .workspace {
    display: grid;
    flex: 1 1 auto;
    grid-template-columns: 350px minmax(0, 1fr);
    gap: var(--sp-6);
    min-height: 0;
  }

  .choices {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }

  .layouts {
    display: grid;
    gap: var(--sp-3);
  }

  .sign {
    display: block;
    width: 72px;
    height: 44px;
  }

  .stage .note {
    margin-top: var(--sp-4);
  }

  .window {
    aspect-ratio: 5 / 4;
  }

  .perspective {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: center;
    gap: var(--sp-3) var(--sp-5);
    margin-top: var(--sp-3);
  }

  .perspective .note {
    grid-column: 1 / -1;
  }

  .caption {
    color: var(--text-primary);
    font-weight: 600;
  }

  .note {
    margin: 0;
    color: var(--text-secondary);
    font-size: var(--fs-dense);
  }

  .preferences {
    display: grid;
    gap: var(--sp-5);
  }

  .skip {
    margin-right: auto;
    height: var(--h-button-lg);
    padding: 0 var(--sp-4);
    margin-left: calc(-1 * var(--sp-4));
    border-radius: var(--r-sm);
    color: var(--text-secondary);
    font-size: var(--fs-dense);
    cursor: default;
  }

  .skip:hover {
    background: var(--state-hover);
    color: var(--text-primary);
  }

  .skip:active {
    background: var(--state-selected);
  }

  .gone {
    visibility: hidden;
  }
</style>
