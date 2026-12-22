import { validProxy } from "./network-settings";
import { savedColors } from "./theme";
import { knownRules, type FileTool } from "./file-tools";
import { SUBJECT_HARD, SUBJECT_SOFT, validGuideColumn } from "$lib/commit-message";
import { DEFAULT_DATE_PATTERN, validDatePattern, type DateMode } from "$lib/format";
import type { FileDoubleClickMode } from "$lib/file-edit";
import type { FilterCase } from "$lib/filter-case";
import type { AiConfig, Algorithm, Whitespace } from "$lib/ipc";
import { knownAiConfig } from "$lib/ai-config";
import { LANE_WIDTH, LONG_LINK_ROWS } from "$lib/graph-geometry";
import { DEFAULT_FILTER_FIELDS, knownFields, type FilterField } from "$lib/filter-fields";
import { knownPatterns } from "$lib/filter-patterns";
import { knownWords } from "$lib/spelling";
import { knownUserCommands, type UserCommand } from "$lib/user-commands";
import { WINDOW_LAYOUT_CHOICES, type WindowLayout } from "$lib/window-layout";
import type { PerspectiveId } from "$lib/perspectives";
import { GRAPH_COLORINGS, migratedColoring, type GraphColoring } from "$lib/graph-coloring";

/** Fixed themes run from lightest to darkest by panel background (#24). */
export const THEMES = [
  ["system", "System"],
  ["light", "Light"],
  ["lightGrey", "Light gray"],
  ["darkGrey", "Dark gray"],
  ["graphite", "Graphite"],
  ["dark", "Dark"],
] as const;

export type DiffLayout = "aligned" | "compact";

export type Theme = (typeof THEMES)[number][0];
export type FixedTheme = Exclude<Theme, "system">;
export type ThemeAccents = Partial<Record<FixedTheme, string>>;

/** The commit list's optional columns; the subject and the ref capsules always show. */
export const GRAPH_COLUMNS = ["hash", "author", "avatar", "time"] as const;
export type GraphColumn = (typeof GRAPH_COLUMNS)[number];
export type GraphTimeFormat = "relative" | "date" | "dateTime" | "custom";
export type GraphDensity = "compact" | "normal" | "comfortable";
/** Smart (R-980), `--topo-order` (R-766) or `--date-order`. */
export type GraphSort = "smart" | "topological" | "date";

export interface Settings {
  theme: Theme;
  themeAccents: ThemeAccents;
  /** The family of the whole app, the diff and code included; empty is the desktop's (R-778). */
  fontFamily: string;
  /** The UI font in CSS px; 0 follows the desktop's (`gtk-font-name`, Segoe UI 9pt). Rows scale with it. */
  uiFontSize: number;
  /** The diff and editor font in CSS px; its rows stay 18 px, so at most 14. */
  diffFontSize: number;
  /** The webview's zoom: Ctrl+= / Ctrl+- / Ctrl+0. */
  uiZoom: number;
  dateFormat: DateMode;
  datePattern: string;
  fileDoubleClick: FileDoubleClickMode;
  filterCase: FilterCase;
  algorithm: Algorithm;
  contextLines: number;
  ignoreWhitespace: Whitespace;
  wordDiff: boolean;
  detectMoves: boolean;
  /** Side by side: the left code column's share of the width both get (R-535). */
  diffSplit: number;
  /** Side by side: `aligned` keeps both sides on the same rows (filler where one has no lines),
      `compact` is each side's own rows per side with curved connectors (08 §12.2). */
  diffLayout: DiffLayout;
  /** The diff and the 3-way merge show the whole file, not unchanged lines folded to the
      context lines into "N lines hidden" rows. */
  diffWholeFile: boolean;
  /** Long lines of the diff wrap at the width of their pane instead of scrolling sideways (F-950). */
  diffWrap: boolean;
  laneWidth: number;
  gitPath: string;
  terminal: string;
  /** The external merge tool the Conflict Solver opens: a program, and its arguments with
      {base} {ours} {theirs} {result}. Empty: git's `merge.tool`. */
  mergeExternalTool: string;
  mergeExternalToolArgs: string;
  /** Open in External Diff Tool: a program and its arguments with {local} {remote}, run by
      `git difftool`. Empty: git's `diff.tool` (F-944). */
  diffExternalTool: string;
  diffExternalToolArgs: string;
  /** Open in External Editor: a program and its arguments with ${file} ${line}. Empty: the
      program the desktop opens the file with. */
  externalEditor: string;
  externalEditorArgs: string;
  /** Preferences ▸ Tools: the user's own commands in the Tools submenus and the palette (F-954). */
  userCommands: UserCommand[];
  /** A commit message prefix from the branch name: a regular expression and a template with
      $1…$9 (F-943). Repository ▸ Settings can override both. Empty pattern: no prefix. */
  commitPrefixPattern: string;
  commitPrefixTemplate: string;
  emptyIndex: "all" | "tracked" | "ask";
  autoStash: boolean;
  rebaseAutoStash: boolean;
  warnModules: boolean;
  diffLimit: number;
  pollClosed: boolean;
  idleGc: boolean;
  diffRules: FileTool[];
  mergeRules: FileTool[];
  compareWorking: boolean;
  grammarRules: string;
  dictionaries: string[];
  askMaster: boolean;
  appProxy: "default" | "none" | "system" | "custom" | "git";
  proxyUrl: string;
  autoInstall: boolean;
  themeColors: Record<string, string>;
  highlightCurrent: boolean;
  messageGuides: boolean;
  messageSubjectColumn: number;
  messageBodyColumn: number;
  commitComments: "keep" | "strip";
  ai: AiConfig | null;
  logLevel: "error" | "warn" | "info" | "debug" | "trace";
  /** On by default: a face per row is what the commit list is read by, and the request
      carries a hash rather than the address (doc/12-risks.md, R-145). `ask` is what a
      settings file written before that default said. */
  avatars: "ask" | "gravatar" | "off";
  /** Off until ticked: nothing reaches the network unasked. Help ▸ Check for Updates…
      works either way. */
  autoUpdate: boolean;
  /** The Welcome dialog at startup when no repository is open; nothing else opens it. */
  startupShowWelcome: boolean;
  /** Off through the Exit dialog's "Don't show again"; back on through Preferences → Behavior →
      Don't show again (R-151). */
  confirmExit: boolean;
  /** The Checkout dialog for a local branch; its "Don't show again" turns it off (item 40). */
  confirmLocalCheckout: boolean;
  /** Taskbar button: progress of long operations, the overlay badge for errors, warnings and unviewed events. */
  notificationsTaskbar: boolean;
  /** Blinking the taskbar button while the window is in the background; needs `notificationsTaskbar`. */
  notificationsTaskbarFlash: boolean;
  /** A system notification when an operation of more than a few seconds ends in the background. */
  notificationsSystem: boolean;
  /** Needs `notificationsSystem`. */
  notificationsSystemSuccess: boolean;
  /** Failures and conflicts; needs `notificationsSystem`. */
  notificationsSystemFailure: boolean;
  /** Branches ▸ Other Refs also lists ORIG_HEAD, MERGE_HEAD and the other pseudo-refs. */
  refsShowPseudoRefs: boolean;
  /** The visible columns, left to right; a hidden one is simply absent. */
  graphColumns: GraphColumn[];
  /** The graph's time column only; `dateFormat` stays for Blame and commit details (R-370). */
  graphTimeFormat: GraphTimeFormat;
  /** Which one-time migrations the file has been through (`SETTINGS_VERSION`); not a preference. */
  settingsVersion: number;
  graphDensity: GraphDensity;
  graphStripes: boolean;
  showRepositoryTabs: boolean;
  /** A note icon on commits that have a git note; hover shows the note. */
  graphShowNotes: boolean;
  /** A CI status icon on commits and branches, from the hosting account of the remote (F-959). */
  graphCiStatus: boolean;
  graphAvatarsChangedOnly: boolean;
  /** Author and avatar only on the newest commit of a run by one author; wins over the above. */
  graphAuthorLastOnly: boolean;
  /** The Commit Overlap column (M13): off by default, it costs a tree diff per row on screen. */
  graphOverlap: boolean;
  /** A link longer than this many rows is drawn as two stubs; 0 draws every link whole. */
  graphLongLinkRows: number;
  graphHighlightChecked: boolean;
  /** Graph colorings; `varying` is a color per lane, `branch` brings the selected
      commit's branch forward (R-574). */
  graphColoring: GraphColoring;
  graphFirstParent: boolean;
  graphSort: GraphSort;
  graphAncestry: boolean;
  graphCollapseMerged: boolean;
  /** Show Only Selected Branches and Tags: labels only for refs ticked in Branches (F-561). */
  graphSelectedRefsOnly: boolean;
  /** Include Tracked Remote Branches: a ticked branch walks its upstream too (F-561). */
  graphIncludeTracked: boolean;
  /** Show Graph While Filtering: lines between a filter's matches, not a flat list (F-561). */
  graphWhileFiltering: boolean;
  /** Show Working Tree Permanently: off, no Working Tree row while it is clean (F-561). */
  graphWorkingTreeAlways: boolean;
  /** Where the graph filter looks for its text: the switches under the field (F-560). */
  graphFilterFields: FilterField[];
  /** Filter texts kept by Remember Pattern, newest first (F-563). */
  graphFilterPatterns: string[];
  /** Remote branch names a force push asks about first (Preferences ▸ Push). */
  protectedBranches: string[];
  /** Hours after which the Push dialog says its status is as of an old fetch (Preferences ▸ Push). */
  fetchStaleHours: number;

  /** Minutes between asking the remote of every listed repository what it has (R-354);
      `0` is off, which is the default: nothing reaches the network unasked. */
  backgroundFetchMinutes: number;

  spellEnUs: boolean;
  spellRuRu: boolean;
  spellWords: string[];

  activeLayout: WindowLayout;
  startupPerspective: PerspectiveId;
  firstRunDone: boolean;
}

/** 1: a stored graph `date` became `dateTime` (R-370). */
export const SETTINGS_VERSION = 5;
/** Kept in the file but never shown in Preferences. */
export const INTERNAL_SETTINGS: readonly (keyof Settings)[] = ["settingsVersion", "firstRunDone", "activeLayout"];

export const DEFAULT_SETTINGS: Settings = {
  theme: "system",
  themeAccents: {},
  fontFamily: "",
  uiFontSize: 14,
  diffFontSize: 14,
  uiZoom: 1,
  dateFormat: "smart",
  datePattern: DEFAULT_DATE_PATTERN,
  fileDoubleClick: "open",
  filterCase: "ignore",
  algorithm: "histogram",
  contextLines: 3,
  ignoreWhitespace: "none",
  wordDiff: true,
  detectMoves: true,
  diffSplit: 0.5,
  diffLayout: "aligned",
  diffWholeFile: false,
  diffWrap: false,
  laneWidth: LANE_WIDTH.default,
  gitPath: "git",
  terminal: "system",
  mergeExternalTool: "",
  mergeExternalToolArgs: "",
  diffExternalTool: "",
  diffExternalToolArgs: "",
  externalEditor: "",
  externalEditorArgs: "",
  userCommands: [],
  commitPrefixPattern: "",
  commitPrefixTemplate: "$1: ",
  emptyIndex: "all",
  autoStash: false,
  rebaseAutoStash: true,
  warnModules: false,
  diffLimit: 1000,
  pollClosed: false,
  idleGc: false,
  diffRules: [],
  mergeRules: [],
  compareWorking: false,
  grammarRules: "",
  dictionaries: [],
  askMaster: false,
  appProxy: "default",
  proxyUrl: "",
  autoInstall: false,
  themeColors: {},
  highlightCurrent: false,
  messageGuides: false,
  messageSubjectColumn: SUBJECT_SOFT,
  messageBodyColumn: SUBJECT_HARD,
  commitComments: "keep",
  ai: null,
  logLevel: "info",
  avatars: "gravatar",
  autoUpdate: true,
  startupShowWelcome: true,
  confirmExit: true,
  confirmLocalCheckout: true,
  notificationsTaskbar: true,
  notificationsTaskbarFlash: true,
  notificationsSystem: true,
  notificationsSystemSuccess: true,
  notificationsSystemFailure: true,
  refsShowPseudoRefs: false,
  graphColumns: ["author", "avatar", "time", "hash"],
  graphTimeFormat: "dateTime",
  settingsVersion: SETTINGS_VERSION,
  graphDensity: "normal",
  graphStripes: true,
  showRepositoryTabs: true,
  graphShowNotes: true,
  graphCiStatus: true,
  graphAvatarsChangedOnly: false,
  graphAuthorLastOnly: false,
  graphOverlap: false,
  graphLongLinkRows: LONG_LINK_ROWS,
  graphHighlightChecked: true,
  graphColoring: "default",
  graphFirstParent: false,
  graphSort: "smart",
  graphAncestry: false,
  graphCollapseMerged: false,
  graphSelectedRefsOnly: false,
  graphIncludeTracked: false,
  graphWhileFiltering: true,
  graphWorkingTreeAlways: true,
  graphFilterFields: [...DEFAULT_FILTER_FIELDS],
  graphFilterPatterns: [],
  protectedBranches: ["main", "master", "develop", "release/*"],
  fetchStaleHours: 24,

  backgroundFetchMinutes: 5,

  spellEnUs: true,
  spellRuRu: false,
  spellWords: [],

  activeLayout: "standard",
  startupPerspective: "main",
  firstRunDone: false,
};

/** Read once at startup, so changing them needs a restart to take effect. */
const RESTART_REQUIRED: readonly (keyof Settings)[] = ["logLevel"];

const ENUMS: Partial<Record<keyof Settings, readonly string[]>> = {
  theme: THEMES.map(([id]) => id),
  fileDoubleClick: ["open", "stage"],
  filterCase: ["ignore", "match", "smart"],
  emptyIndex: ["all","tracked","ask"],
  appProxy: ["default","none","system","custom","git"],
  commitComments: ["keep", "strip"],
  dateFormat: ["smart", "relative", "both", "custom"],
  algorithm: ["histogram", "myers"],
  ignoreWhitespace: ["none", "trailing", "all"],
  diffLayout: ["aligned", "compact"],
  logLevel: ["error", "warn", "info", "debug", "trace"],
  avatars: ["ask", "gravatar", "off"],
  graphTimeFormat: ["relative", "date", "dateTime", "custom"],
  graphDensity: ["compact", "normal", "comfortable"],
  graphColoring: GRAPH_COLORINGS,
  graphSort: ["smart", "topological", "date"],
  activeLayout: WINDOW_LAYOUT_CHOICES.map(([id]) => id),
  startupPerspective: ["main", "review"],
};

const RANGES: Partial<Record<keyof Settings, [number, number]>> = {
  uiFontSize: [0, 20],
  diffFontSize: [10, 14],
  uiZoom: [0.5, 2],
  contextLines: [0, 50],
  diffSplit: [0.2, 0.8],
  laneWidth: [LANE_WIDTH.min, LANE_WIDTH.max],
  backgroundFetchMinutes: [0, 1440],
  fetchStaleHours: [1, 8760],
};

export const LONG_LINK_ROWS_MAX = 1000;

export function validDiffLimit(value: unknown): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= 1 && value <= 20000;
}

/** Unlike `RANGES`, a value outside these is not clamped: it falls back to the default. */
const CHECKS: Partial<Record<keyof Settings, (value: unknown) => boolean>> = {
  datePattern: validDatePattern,
  proxyUrl: value => typeof value === "string" && validProxy(value),
  diffLimit: validDiffLimit,
  messageSubjectColumn: validGuideColumn,
  messageBodyColumn: validGuideColumn,
  graphLongLinkRows: (value) =>
    Number.isInteger(value) && (value as number) >= 0 && (value as number) <= LONG_LINK_ROWS_MAX,
};

/** Known columns only, each once: a column a newer version added does not wipe the rest. */
function knownColumns(value: unknown): GraphColumn[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const known = value.filter((entry): entry is GraphColumn =>
    (GRAPH_COLUMNS as readonly unknown[]).includes(entry),
  );
  return [...new Set(known)];
}

function knownThemeAccents(value: unknown): ThemeAccents {
  const accents: ThemeAccents = {};
  if (typeof value !== "object" || value === null || Array.isArray(value)) return accents;
  const entries = value as Record<string, unknown>;
  for (const [id] of THEMES) {
    if (id === "system") continue;
    const color = entries[id];
    if (typeof color === "string" && /^#[\da-f]{6}$/i.test(color)) accents[id] = color.toLowerCase();
  }
  return accents;
}

/** Before the graph had its own time format it followed `dateFormat`: a file written then
    keeps the graph as it looked. */
function storedVersion(stored: Record<string, unknown>): number {
  return typeof stored.settingsVersion === "number" ? stored.settingsVersion : 0;
}

function migratedTimeFormat(stored: Record<string, unknown>): GraphTimeFormat | undefined {
  // The whole file is written on every save, so an old `date` was most likely never chosen:
  // `dateTime` became the default for everyone, once (R-370).
  if (stored.graphTimeFormat === "date" && storedVersion(stored) < 1) return "dateTime";
  if (stored.graphTimeFormat !== undefined) return undefined;
  return stored.dateFormat === "relative" ? "relative" : undefined;
}

export function needsRestart(key: keyof Settings): boolean {
  return RESTART_REQUIRED.includes(key);
}

/** Every stored value is re-checked: one bad key must not leave an unusable window. */
export function merge(stored: Partial<Settings> | null | undefined): Settings {
  const merged = {
    ...DEFAULT_SETTINGS,
    themeAccents: {},
    graphColumns: [...DEFAULT_SETTINGS.graphColumns],
    graphFilterFields: [...DEFAULT_SETTINGS.graphFilterFields],
    graphFilterPatterns: [...DEFAULT_SETTINGS.graphFilterPatterns],
    protectedBranches: [...DEFAULT_SETTINGS.protectedBranches],
    spellWords: [...DEFAULT_SETTINGS.spellWords],
    userCommands: [...DEFAULT_SETTINGS.userCommands],
  };
  if (typeof stored !== "object" || stored === null) return merged;
  const record = stored as Record<string, unknown>;
  if (storedVersion(record) < 4) merged.theme = "dark";

  for (const key of Object.keys(DEFAULT_SETTINGS) as (keyof Settings)[]) {
    const value = record[key];
    const fallback = DEFAULT_SETTINGS[key];
    if (key === "ai") {
      merged.ai = knownAiConfig(value);
      continue;
    }
    if (key === "themeColors") {
      merged.themeColors = savedColors(value);
      continue;
    }
    if (key === "themeAccents") {
      merged.themeAccents = knownThemeAccents(value);
      continue;
    }
    if (key === "graphColumns") {
      merged.graphColumns = knownColumns(value) ?? merged.graphColumns;
      continue;
    }
    if (key === "graphFilterFields") {
      merged.graphFilterFields = knownFields(value) ?? merged.graphFilterFields;
      continue;
    }
    if (key === "graphFilterPatterns") {
      merged.graphFilterPatterns = knownPatterns(value) ?? merged.graphFilterPatterns;
      continue;
    }
    if (key === "dictionaries") {
      if (Array.isArray(value)) merged.dictionaries = value.filter((p): p is string => typeof p === "string" && /\.dic$/i.test(p)).slice(0, 16);
      continue;
    }
    if (key === "spellWords") {
      merged.spellWords = knownWords(value) ?? merged.spellWords;
      continue;
    }
    if (key === "diffRules" || key === "mergeRules") {
      merged[key] = knownRules(value, key === "mergeRules");
      continue;
    }
    if (key === "userCommands") {
      merged.userCommands = knownUserCommands(value) ?? merged.userCommands;
      continue;
    }
    if (key === "protectedBranches") {
      merged.protectedBranches = knownPatterns(value) ?? merged.protectedBranches;
      continue;
    }
    if (value === undefined || typeof value !== typeof fallback) continue;

    const options = ENUMS[key];
    if (options && !options.includes(value as string)) continue;

    const check = CHECKS[key];
    if (check && !check(value)) continue;

    const range = RANGES[key];
    if (range && typeof value === "number") {
      (merged[key] as number) = Math.min(Math.max(value, range[0]), range[1]);
      continue;
    }
    (merged[key] as unknown) = value;
  }
  merged.graphTimeFormat = migratedTimeFormat(record) ?? merged.graphTimeFormat;
  if (storedVersion(record) < 2) merged.autoUpdate = true;
  if (storedVersion(record) < 3) merged.firstRunDone = true;
  if (storedVersion(record) < 5 && merged.graphSort === "topological") merged.graphSort = "smart";
  merged.settingsVersion = SETTINGS_VERSION;
  merged.graphColoring = migratedColoring(record) ?? merged.graphColoring;
  return merged;
}
