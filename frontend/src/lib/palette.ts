import type { PanelId, PerspectiveId } from "./perspectives";
import type { WindowLayout } from "./window-layout";

export interface PaletteCommand {
  id: string;
  title: string;
  shortcut?: string;
  checked?: boolean;
  synonyms?: string[];
  /** Why the command cannot run now. Shown, not hidden: hiding it teaches nothing. */
  unavailable?: string;
  run: () => void;
}

const WORD_BOUNDARY_BONUS = 8;
const CONSECUTIVE_BONUS = 4;
const BASE = 1;

/** Subsequence match; a higher score means a better one, `0` means no match. */
export function fuzzyScore(title: string, query: string): number {
  return scoreOf(title, query.trim().toLowerCase());
}

function scoreOf(title: string, needle: string): number {
  if (needle === "") return BASE;

  const haystack = title.toLowerCase();
  let score = 0;
  let at = 0;
  let previous = -2;

  for (const letter of needle) {
    const found = haystack.indexOf(letter, at);
    if (found === -1) return 0;
    score += BASE;
    if (found === 0 || haystack[found - 1] === " ") score += WORD_BOUNDARY_BONUS;
    if (found === previous + 1) score += CONSECUTIVE_BONUS;
    previous = found;
    at = found + 1;
  }
  return score;
}

export function rankCommands(
  commands: readonly PaletteCommand[],
  query: string,
  recent: readonly string[],
): PaletteCommand[] {
  const needle = query.trim().toLowerCase();
  const scored: { command: PaletteCommand; score: number }[] = [];
  for (const command of commands) {
    let score = scoreOf(command.title, needle);
    if (needle && command.synonyms) {
      for (const synonym of command.synonyms) score = Math.max(score, scoreOf(synonym, needle));
    }
    if (score > 0) scored.push({ command, score });
  }

  scored.sort((a, b) => {
    const blocked = Number(Boolean(a.command.unavailable)) - Number(Boolean(b.command.unavailable));
    if (blocked !== 0) return blocked;
    if (needle === "") {
      const recency = recent.indexOf(a.command.id) - recent.indexOf(b.command.id);
      const seen = (id: string) => (recent.includes(id) ? 0 : 1);
      const bySeen = seen(a.command.id) - seen(b.command.id);
      if (bySeen !== 0) return bySeen;
      if (recency !== 0) return recency;
    }
    return b.score - a.score;
  });

  return scored.map((entry) => entry.command);
}

/** The palette's recent commands after one ran from it. Opening the palette is not one: it
    would stand first on every empty query, and Enter would only open it again. */
export function rememberCommand(recent: readonly string[], id: string): string[] {
  if (id === "palette") return [...recent];
  return [id, ...recent.filter((each) => each !== id)].slice(0, 8);
}

/** Sorted so the native menu only updates when the set really changed. */
export function disabledIds(commands: readonly PaletteCommand[]): string[] {
  return commands
    .filter((command) => command.unavailable !== undefined)
    .map((command) => command.id)
    .sort();
}

export interface ToggleState {
  panels: readonly PanelId[];
  output: boolean;
  maximized: boolean;
  perspective: PerspectiveId;
  windowLayout: WindowLayout;
}

/** Sorted, like `disabledIds`: the native menu only needs writing when the set changed. */
export function checkedIds(state: ToggleState): string[] {
  const ids = state.panels.map((panel) => `panel-${panel}`);
  if (state.output) ids.push("output");
  if (state.maximized) ids.push("maximize-panel");
  if (state.windowLayout === "standard") ids.push(`perspective-${state.perspective}`);
  ids.push(`window-layout-${state.windowLayout}`);
  return ids.sort();
}
