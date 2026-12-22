import { describe, expect, it } from "vitest";
import { THEME_FILES } from "./theme";
import { DEFAULT_SETTINGS, SETTINGS_VERSION, THEMES, merge, needsRestart } from "./settings";
import { GRAPH, LANE_WIDTH, setLaneWidth } from "./graph-geometry";

describe("merge", () => {
  it("returns the defaults for nothing stored", () => {
    expect(merge(null)).toEqual(DEFAULT_SETTINGS);
  });

  it("keeps a stored value", () => {
    expect(merge({ contextLines: 8 }).contextLines).toBe(8);
  });

  it("fills in a key the stored settings do not have", () => {
    expect(merge({ contextLines: 8 }).dateFormat).toBe(DEFAULT_SETTINGS.dateFormat);
  });

  it("drops a key that is no longer a setting", () => {
    expect(merge({ removedLongAgo: 1 } as never)).not.toHaveProperty("removedLongAgo");
  });

  it("falls back for a value of the wrong type", () => {
    expect(merge({ contextLines: "lots" } as never).contextLines).toBe(
      DEFAULT_SETTINGS.contextLines,
    );
  });

  it("clamps a context size that would make the diff unreadable", () => {
    expect(merge({ contextLines: -5 }).contextLines).toBe(0);
    expect(merge({ contextLines: 9999 }).contextLines).toBe(50);
  });

  it("keeps the diff columns side by side at an even split, and neither one squeezed out", () => {
    expect(merge({}).diffSplit).toBe(0.5);
    expect(merge({ diffSplit: 0.35 }).diffSplit).toBe(0.35);
    expect(merge({ diffSplit: 0 }).diffSplit).toBe(0.2);
    expect(merge({ diffSplit: 3 }).diffSplit).toBe(0.8);
  });

  it("folds the diff to its context lines until asked for the whole file", () => {
    expect(merge({}).diffWholeFile).toBe(false);
    expect(merge({ diffWholeFile: true }).diffWholeFile).toBe(true);
    expect(merge({ diffWholeFile: "yes" } as never).diffWholeFile).toBe(false);
  });

  it("scrolls long diff lines sideways until asked to wrap them", () => {
    expect(merge({}).diffWrap).toBe(false);
    expect(merge({ diffWrap: true }).diffWrap).toBe(true);
    expect(merge({ diffWrap: 1 } as never).diffWrap).toBe(false);
  });

  it("lays side by side out aligned unless asked for compact", () => {
    expect(merge({}).diffLayout).toBe("aligned");
    expect(merge({ diffLayout: "compact" }).diffLayout).toBe("compact");
    expect(merge({ diffLayout: "sideways" } as never).diffLayout).toBe("aligned");
  });

  it("calls a fetch stale after a day unless told otherwise, within an hour and a year", () => {
    expect(merge({}).fetchStaleHours).toBe(24);
    expect(merge({ fetchStaleHours: 0 }).fetchStaleHours).toBe(1);
    expect(merge({ fetchStaleHours: 99_999 }).fetchStaleHours).toBe(8760);
  });

  it("clamps the lane width to something drawable", () => {
    expect(merge({ laneWidth: 1 }).laneWidth).toBeGreaterThanOrEqual(8);
    expect(merge({ laneWidth: 500 }).laneWidth).toBeLessThanOrEqual(48);
  });

  // The slider said 8px while the graph drew 12, and 41–48 could not be reached.
  it("keeps the lane width within what the graph draws, end to end", () => {
    try {
      for (const stored of [1, 8, 11, 12, 40, 41, 48, 500]) {
        const kept = merge({ laneWidth: stored }).laneWidth;
        setLaneWidth(kept);
        expect(GRAPH.laneWidth, `stored ${stored}`).toBe(kept);
      }
      expect(merge({ laneWidth: 1 }).laneWidth).toBe(LANE_WIDTH.min);
      expect(merge({ laneWidth: 500 }).laneWidth).toBe(LANE_WIDTH.max);
    } finally {
      setLaneWidth(DEFAULT_SETTINGS.laneWidth);
    }
  });

  it("keeps the protected branch names, each once", () => {
    expect(merge({}).protectedBranches).toEqual(["main", "master", "develop", "release/*"]);
    expect(merge({ protectedBranches: ["trunk", " trunk ", 3, ""] } as never).protectedBranches).toEqual(["trunk"]);
    expect(merge({ protectedBranches: [] }).protectedBranches).toEqual([]);
  });

  it("rejects an unknown enum value", () => {
    expect(merge({ diffLayout: "rebase-and-pray" } as never).diffLayout).toBe(
      DEFAULT_SETTINGS.diffLayout,
    );
  });

  it("survives stored settings that are not an object at all", () => {
    expect(merge("nonsense" as never)).toEqual(DEFAULT_SETTINGS);
  });
});

describe("needsRestart", () => {
  it("is false for settings that apply immediately", () => {
    expect(needsRestart("contextLines")).toBe(false);
    expect(needsRestart("laneWidth")).toBe(false);
  });

  it("is true for the log level, which is read once at startup", () => {
    expect(needsRestart("logLevel")).toBe(true);
  });

  // Switched while Cogit runs, through `use_git`, once the probe accepts it.
  it("is false for the git executable path", () => {
    expect(needsRestart("gitPath")).toBe(false);
  });
});

describe("themes", () => {
  it("offers System and keeps the fixed themes in order", () => {
    expect(THEMES.map(([id]) => id)).toEqual(["system", "light", "lightGrey", "darkGrey", "graphite", "dark"]);
  });

  it("defaults to System on a new install and preserves the Dark fallback of older files", () => {
    expect(merge(undefined).theme).toBe("system");
    expect(merge({ settingsVersion: 3 }).theme).toBe("dark");
  });

  it("keeps every one of them from a stored file", () => {
    for (const [id] of THEMES) expect(merge({ theme: id }).theme).toBe(id);
  });

  it("stores valid accents only for known fixed themes", () => {
    const themeAccents = { dark: "#0088CC", lightGrey: "#208060", light: "red", system: "#112233" };
    expect(merge({ themeAccents } as never).themeAccents).toEqual({ lightGrey: "#208060", dark: "#0088cc" });
    expect(merge({ theme: "light" }).themeAccents).toEqual({});
    expect(merge({ themeAccents: null } as never).themeAccents).toEqual({});
  });

  it("gives every theme its own file in themes/", () => {
    expect(Object.keys(THEME_FILES)).toEqual(THEMES.map(([id]) => id).filter((id) => id !== "system"));
  });
});

describe("graph display settings (#23)", () => {
  it("draws the graph as before they existed, with the clock time beside the date", () => {
    expect(DEFAULT_SETTINGS.graphColumns).toEqual(["author", "avatar", "time", "hash"]);
    expect(DEFAULT_SETTINGS.graphTimeFormat).toBe("dateTime");
    expect(DEFAULT_SETTINGS.graphDensity).toBe("normal");
    expect(DEFAULT_SETTINGS.graphStripes).toBe(true);
    expect(DEFAULT_SETTINGS.graphShowNotes).toBe(true);
    expect(DEFAULT_SETTINGS.graphHighlightChecked).toBe(true);
    expect(DEFAULT_SETTINGS.graphLongLinkRows).toBe(100);
  });

  it("starts every graph mode off", () => {
    expect(DEFAULT_SETTINGS.graphFirstParent).toBe(false);
    expect(DEFAULT_SETTINGS.graphColoring).toBe("default");
    expect(DEFAULT_SETTINGS.graphAncestry).toBe(false);
    expect(DEFAULT_SETTINGS.graphCollapseMerged).toBe(false);
  });

  it("fills in the defaults for a file written before the graph keys", () => {
    const merged = merge({ theme: "light", laneWidth: 20, dateFormat: "smart" });
    const graphKeys = Object.keys(DEFAULT_SETTINGS).filter((key) => key.startsWith("graph"));
    for (const key of graphKeys as (keyof typeof DEFAULT_SETTINGS)[]) {
      expect(merged[key]).toEqual(DEFAULT_SETTINGS[key]);
    }
    expect(merged.theme).toBe("light");
  });

  it("keeps a relative graph for a file whose only date setting said relative", () => {
    expect(merge({ dateFormat: "relative" }).graphTimeFormat).toBe("relative");
    expect(merge({ dateFormat: "both" }).graphTimeFormat).toBe("dateTime");
  });

  it("moves an older file's date to dateTime once, then keeps a date chosen after", () => {
    const old = merge({ graphTimeFormat: "date" });
    expect(old.graphTimeFormat).toBe("dateTime");
    expect(old.settingsVersion).toBe(SETTINGS_VERSION);
    expect(merge({ graphTimeFormat: "date", settingsVersion: 1 }).graphTimeFormat).toBe("date");
    expect(merge({ ...old, graphTimeFormat: "date" }).graphTimeFormat).toBe("date");
    expect(merge({ graphTimeFormat: "relative" }).graphTimeFormat).toBe("relative");
    expect(merge({ theme: "light" }).graphTimeFormat).toBe("dateTime");
  });

  it("uses Smart for fresh profiles and migrates the old graph default once", () => {
    expect(merge(null).graphSort).toBe("smart");
    expect(merge({ graphSort: "topological", settingsVersion: 4 }).graphSort).toBe("smart");
    expect(merge({ graphSort: "date", settingsVersion: 4 }).graphSort).toBe("date");
    expect(merge({ graphSort: "topological", settingsVersion: SETTINGS_VERSION }).graphSort).toBe("topological");
  });

  it("turns the start-up update check on once, then keeps it off when unticked after", () => {
    expect(DEFAULT_SETTINGS.autoUpdate).toBe(true);
    expect(merge({ autoUpdate: false, settingsVersion: 1 }).autoUpdate).toBe(true);
    expect(merge({ autoUpdate: false, settingsVersion: SETTINGS_VERSION }).autoUpdate).toBe(false);
  });

  it("shows the first-run wizard to a fresh install only", () => {
    expect(merge(null).firstRunDone).toBe(false);
    expect(merge({ theme: "light", settingsVersion: 2 }).firstRunDone).toBe(true);
    expect(merge({ firstRunDone: false, settingsVersion: SETTINGS_VERSION }).firstRunDone).toBe(false);
    expect(merge({ firstRunDone: true, settingsVersion: SETTINGS_VERSION }).firstRunDone).toBe(true);
  });

  it("starts in the Main perspective unless Review was chosen", () => {
    expect(merge(null).startupPerspective).toBe("main");
    expect(merge({ startupPerspective: "review" }).startupPerspective).toBe("review");
    expect(merge({ startupPerspective: "other" as never }).startupPerspective).toBe("main");
  });

  it("lets a stored graph time format win over the old date setting", () => {
    expect(merge({ dateFormat: "relative", graphTimeFormat: "dateTime" }).graphTimeFormat).toBe(
      "dateTime",
    );
  });

  it("falls back to the default for a value outside the allowed ones", () => {
    const merged = merge({
      graphTimeFormat: "iso",
      graphDensity: "huge",
      graphStripes: "yes",
      graphShowNotes: 0,
      graphFirstParent: 1,
      graphColumns: "author",
    } as never);
    expect(merged.graphTimeFormat).toBe(DEFAULT_SETTINGS.graphTimeFormat);
    expect(merged.graphDensity).toBe(DEFAULT_SETTINGS.graphDensity);
    expect(merged.graphStripes).toBe(DEFAULT_SETTINGS.graphStripes);
    expect(merged.graphShowNotes).toBe(DEFAULT_SETTINGS.graphShowNotes);
    expect(merged.graphFirstParent).toBe(DEFAULT_SETTINGS.graphFirstParent);
    expect(merged.graphColumns).toEqual(DEFAULT_SETTINGS.graphColumns);
  });

  it("does not clamp a link threshold out of range: it goes back to the default", () => {
    for (const bad of [-1, 1001, 12.5]) {
      expect(merge({ graphLongLinkRows: bad }).graphLongLinkRows).toBe(100);
    }
    expect(merge({ graphLongLinkRows: 0 }).graphLongLinkRows).toBe(0);
    expect(merge({ graphLongLinkRows: 120 }).graphLongLinkRows).toBe(120);
  });

  it("keeps the stored column order and what is hidden", () => {
    expect(merge({ graphColumns: ["hash", "time"] }).graphColumns).toEqual(["hash", "time"]);
    expect(merge({ graphColumns: [] }).graphColumns).toEqual([]);
  });

  it("drops unknown and repeated columns without losing the rest", () => {
    expect(
      merge({ graphColumns: ["time", "committer", "time", "author"] } as never).graphColumns,
    ).toEqual(["time", "author"]);
  });

  it("never hands out the default column list itself", () => {
    const merged = merge(null);
    merged.graphColumns.push("hash");
    expect(DEFAULT_SETTINGS.graphColumns).toEqual(["author", "avatar", "time", "hash"]);
  });
});

describe("graphFilterFields", () => {
  it("defaults to every switch but Name and Content", () => {
    expect(DEFAULT_SETTINGS.graphFilterFields).toEqual(["author", "committer", "message", "refs", "id", "notes"]);
  });

  it("keeps the switches a file saved, known ones only", () => {
    expect(merge({ graphFilterFields: ["content", "nonsense", "id"] } as never).graphFilterFields).toEqual([
      "id",
      "content",
    ]);
    expect(merge({ graphFilterFields: ["notes", "id"] } as never).graphFilterFields).toEqual(["id", "notes"]);
    expect(merge({ graphFilterFields: "id" } as never).graphFilterFields).toEqual(DEFAULT_SETTINGS.graphFilterFields);
  });

  it("never lends the defaults' own list to a merged copy", () => {
    merge({}).graphFilterFields.push("content");
    expect(DEFAULT_SETTINGS.graphFilterFields).not.toContain("content");
  });
});

describe("graphFilterPatterns", () => {
  it("starts empty and keeps the text a file saved, once each", () => {
    expect(DEFAULT_SETTINGS.graphFilterPatterns).toEqual([]);
    expect(merge({ graphFilterPatterns: ["fix", 7, "fix", " feat "] } as never).graphFilterPatterns).toEqual([
      "fix",
      "feat",
    ]);
  });
});

describe("graphColoring", () => {
  it("reads a coloring a file saved and drops one it does not know", () => {
    expect(merge({ graphColoring: "mergeable" }).graphColoring).toBe("mergeable");
    expect(merge({ graphColoring: "rainbow" } as never).graphColoring).toBe("default");
  });

  it("turns the two switches of an older file into the coloring they were", () => {
    expect(merge({ coloredLanes: true } as never).graphColoring).toBe("varying");
    expect(merge({ graphBranchOfCommit: true } as never).graphColoring).toBe("branch");
    expect("coloredLanes" in merge({ coloredLanes: true } as never)).toBe(false);
  });
});

describe("refsShowPseudoRefs", () => {
  it("is off by default and kept when stored", () => {
    expect(DEFAULT_SETTINGS.refsShowPseudoRefs).toBe(false);
    expect(merge({}).refsShowPseudoRefs).toBe(false);
    expect(merge({ refsShowPseudoRefs: true }).refsShowPseudoRefs).toBe(true);
    expect(merge({ refsShowPseudoRefs: "yes" } as never).refsShowPseudoRefs).toBe(false);
  });
});

// Menus are the platform's again: a settings file from a build that drew them in the page
// loses the key on the next save.
describe("a retired setting", () => {
  it("is dropped, not carried over", () => {
    expect("uiWebMenus" in merge({ uiWebMenus: "on" } as never)).toBe(false);
  });
});

it("rejects fractional and invalid text diff limits", () => {
  for (const diffLimit of [1.5, NaN, Infinity, 0, 20001]) {
    expect(merge({ diffLimit }).diffLimit).toBe(DEFAULT_SETTINGS.diffLimit);
  }
  expect(merge({ diffLimit: 20000 }).diffLimit).toBe(20000);
});

it("does not echo invalid saved proxy credentials or silently bypass a custom proxy", () => {
  const loaded = merge({ appProxy: "custom", proxyUrl: "https://name:password@proxy" });
  expect(loaded.proxyUrl).toBe("");
  expect(loaded.appProxy).toBe("custom");
});
