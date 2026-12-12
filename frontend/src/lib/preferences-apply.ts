import { tick } from "svelte";
import type { DiffSpec, RepoId, Whitespace } from "./ipc";
import type { Keymap } from "./keymap";
import { sameKeymap } from "./preferences";
import type { Settings } from "./settings";

/** Settings the open diff was computed with: changing one has to re-run it. */
const REDIFF: readonly (keyof Settings)[] = ["algorithm", "contextLines", "wordDiff", "detectMoves", "diffLimit"];

export interface ApplyHost {
  current: () => Settings;
  apply: (next: Settings) => Promise<void>;
  /** The keymap in force now. */
  keymap: () => Keymap;
  setKeymap: (keymap: Keymap) => Promise<void>;
  /** A rebuilt menu bar starts with every tick cleared. */
  rebuiltMenu: () => void;
  repo: () => RepoId | null;
  diff: {
    whitespace: Whitespace;
    spec: DiffSpec | null;
    path: string | null;
    setWhitespace: (repo: RepoId, mode: Whitespace) => Promise<void>;
    load: (repo: RepoId, spec: DiffSpec, path: string) => Promise<void>;
  };
}

/** Every change in Preferences, and Cancel, which applies the settings of the opening
    the same way: what the open diff was computed with is computed again. The keymap is
    written, and the menu bar rebuilt on the main thread, only when it changed: a slider
    sends a change per step. */
export async function applyPreferences(next: Settings, keymap: Keymap, host: ApplyHost): Promise<void> {
  const before = host.current();
  const touched = (Object.keys(next) as (keyof Settings)[]).filter((key) => next[key] !== before[key]);
  // The Git executable is saved only once `use_git` has switched to it (App's `switchGit`),
  // so a typed path that does not work never reaches settings.json.
  await host.apply({ ...next, gitPath: before.gitPath });
  if (!sameKeymap(keymap, host.keymap())) {
    await host.setKeymap(keymap);
    host.rebuiltMenu();
  }

  const { diff } = host;
  const id = host.repo();
  const { spec, path } = diff;
  const open = id !== null && spec !== null && path !== null ? { id, spec, path } : null;
  if (touched.includes("ignoreWhitespace")) {
    const mode = host.current().ignoreWhitespace;
    // The next file opened reads the mode from the store, open file or not.
    if (open) await diff.setWhitespace(open.id, mode);
    else diff.whitespace = mode;
  } else if (open && touched.some((key) => REDIFF.includes(key))) {
    await diff.load(open.id, open.spec, open.path);
  }
}

export function preferencesOpener<T>(
  load: () => Promise<T>,
  blocked: () => boolean,
  show: (panel: T, page?: string) => void,
  report: (error: unknown) => void,
) {
  let opening = false;
  return async (page?: string) => {
    if (opening) return;
    opening = true;
    try {
      await tick();
      if (blocked()) return;
      const panel = await load();
      if (!blocked()) show(panel, page);
    } catch (error) {
      report(error);
    } finally {
      opening = false;
    }
  };
}

export function preferenceFileRequest() {
  let generation = 0;
  return {
    start() {
      const current = ++generation;
      return () => current === generation;
    },
    cancel() { generation++; },
  };
}
