import type { Settings } from "./settings";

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

/** `null`: the setup was skipped. Nothing was chosen then, so nothing but the mark changes. */
export function finishFirstRun(settings: Settings, choices: FirstRunChoices | null): Settings {
  return { ...settings, ...choices, firstRunDone: true };
}
