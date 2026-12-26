import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS } from "./settings";
import { FIRST_RUN_STEPS, finishFirstRun, firstRunChoices } from "./first-run";

describe("the first-run wizard", () => {
  it("takes three steps", () => {
    expect(FIRST_RUN_STEPS.map((step) => step.title)).toEqual(["Appearance", "Workspace", "Preferences"]);
  });

  it("starts from the current settings, an undecided avatar choice as Gravatar", () => {
    expect(firstRunChoices({ ...DEFAULT_SETTINGS, theme: "light", avatars: "ask" })).toEqual({
      theme: "light",
      avatars: "gravatar",
      autoUpdate: true,
      startupPerspective: "main",
      activeLayout: "standard",
    });
  });

  it.each(["standard", "log", "workingTree"] as const)("saves the %s layout on Finish", (activeLayout) => {
    const done = finishFirstRun(DEFAULT_SETTINGS, {
      theme: "graphite",
      avatars: "off",
      autoUpdate: false,
      startupPerspective: "review",
      activeLayout,
    });
    expect(done).toMatchObject({
      theme: "graphite",
      avatars: "off",
      autoUpdate: false,
      startupPerspective: "review",
      activeLayout,
      firstRunDone: true,
    });
  });

  it("changes nothing on Skip but the mark that it was shown", () => {
    const undecided = { ...DEFAULT_SETTINGS, avatars: "ask" as const };
    expect(finishFirstRun(undecided, null)).toEqual({ ...undecided, firstRunDone: true });
  });
});
