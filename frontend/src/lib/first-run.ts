import type { GlyphName } from "./icons";
import { PERSPECTIVE_CHOICES } from "./perspectives";
import { THEMES, type Settings } from "./settings";
import { WINDOW_LAYOUT_CHOICES, type WindowLayout } from "./window-layout";

export const FIRST_RUN_STEPS = [
  { id: "appearance", title: "Appearance" },
  { id: "workspace", title: "Workspace" },
  { id: "preferences", title: "Preferences" },
] as const;

export type FirstRunChoices = Pick<Settings, "theme" | "autoUpdate" | "startupPerspective" | "activeLayout"> & {
  avatars: "gravatar" | "off";
};

export function firstRunChoices(settings: Settings): FirstRunChoices {
  return {
    theme: settings.theme,
    avatars: settings.avatars === "off" ? "off" : "gravatar",
    autoUpdate: settings.autoUpdate,
    startupPerspective: settings.startupPerspective,
    activeLayout: settings.activeLayout,
  };
}

/** Only Standard has perspectives; Log and Working Tree are one arrangement each. */
export function hasPerspectives(layout: WindowLayout): boolean {
  return layout === "standard";
}

export interface SetupFact {
  name: string;
  value: string;
  icon: GlyphName;
}

function titleOf<T>(choices: readonly (readonly [T, string])[], id: T): string {
  return choices.find(([choice]) => choice === id)![1];
}

/** What the last step repeats of the steps before it. */
export function setupFacts({ theme, activeLayout, startupPerspective }: FirstRunChoices): SetupFact[] {
  const facts: SetupFact[] = [
    { name: "Theme", value: titleOf(THEMES, theme), icon: theme === "system" ? "monitor" : "palette" },
    { name: "Layout", value: titleOf(WINDOW_LAYOUT_CHOICES, activeLayout), icon: "layoutResultBelow" },
  ];
  if (hasPerspectives(activeLayout)) {
    facts.push({ name: "Perspective", value: titleOf(PERSPECTIVE_CHOICES, startupPerspective), icon: "columns" });
  }
  return facts;
}

/** `null`: the setup was skipped. Nothing was chosen then, so nothing but the mark changes. */
export function finishFirstRun(settings: Settings, choices: FirstRunChoices | null): Settings {
  return { ...settings, ...choices, firstRunDone: true };
}
