import { forgetSettings, readKey, wasUnread, writeKey } from "$lib/settings-file";
import { announceSettings } from "$lib/settings-sync";
import { displayDate } from "$lib/format";
import { setLaneWidth } from "$lib/graph-geometry";
import { DEFAULT_DIFF_OPTIONS, type DiffOptions } from "$lib/ipc";
import { mergeKeymap, type Keymap } from "$lib/keymap";
import { defaultKeymap, setKeymap } from "$lib/ipc";
import { DEFAULT_SETTINGS, merge, type Settings } from "$lib/settings";
import { errors } from "$stores/errors.svelte";
import { themeStore } from "$stores/theme.svelte";
import { uiMetricsStore } from "$stores/ui-metrics.svelte";

const KEY = "settings";
const KEYMAP_KEY = "keymap";

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

class SettingsStore {
  current = $state<Settings>({ ...DEFAULT_SETTINGS });
  /** Only the commands the user changed; the defaults live in Rust with the menu. */
  keymap = $state.raw<Keymap>({});
  bindings = $state.raw<import("$lib/ipc").KeyBinding[]>([]);

  get diffOptions(): DiffOptions {
    return {
      ...DEFAULT_DIFF_OPTIONS,
      textLimit: Math.round(this.current.diffLimit * 1000),
      algorithm: this.current.algorithm,
      contextLines: this.current.contextLines,
      wordDiff: this.current.wordDiff,
      detectMoves: this.current.detectMoves,
    };
  }

  formatDate(timestamp: number, offsetMinutes: number): string {
    return displayDate(timestamp, offsetMinutes, Date.now() / 1000, this.current.dateFormat, this.current.datePattern);
  }

  /** The graph's time column, which has its own format (R-370). */
  /** Every window reads this on start, some from inside an effect that also reads the
      settings: a new object for an unchanged file would run that effect again, and the
      load with it, for ever. So what did not change keeps its object. */
  async load(): Promise<void> {
    const read = await readKey<Partial<Settings>>(KEY);
    // A file that cannot be read (a scanner holding it, a locked profile) says nothing about
    // the settings: what is in use stays, and it is not a first run (R-937).
    const current = wasUnread(KEY) ? { ...$state.snapshot(this.current), firstRunDone: true } : merge(read);
    if (!same(current, $state.snapshot(this.current))) this.current = current;
    const keys = await readKey<unknown>(KEYMAP_KEY);
    const keymap = wasUnread(KEYMAP_KEY) ? this.keymap : mergeKeymap(keys);
    if (!same(keymap, this.keymap)) this.keymap = keymap;
    this.#apply();
    await themeStore.loadUser();
  }

  /** Another window wrote the file (`followSettings`): read it from disk, not the copy. */
  async reload(): Promise<void> {
    forgetSettings();
    this.#first = this.load();
    await this.#first;
  }

  #first: Promise<void> | null = null;
  #writing = Promise.resolve();

  /** The first load, started once and shared: a spare window starts it while it waits to
      become one, and the window it becomes takes the answer instead of asking again. A
      change in another window replaces it (`reload`). */
  ready(): Promise<void> {
    this.#first ??= this.load();
    return this.#first;
  }

  async set<K extends keyof Settings>(key: K, value: Settings[K]): Promise<void> {
    this.current = merge({ ...this.current, [key]: value });
    this.#apply();
    await this.#save(KEY, this.current);
  }

  async setActiveLayout(value: Settings["activeLayout"]): Promise<void> {
    this.current.activeLayout = value;
    await this.#save(KEY, this.current);
  }

  /** The defaults are Rust's, beside the menu they belong to; read once. */
  async loadBindings(): Promise<void> {
    try {
      this.bindings = await defaultKeymap();
    } catch {
      this.bindings = [];
    }
  }

  /** The menu bar is rebuilt from the new keys straight away; no restart needed. */
  async setKeymap(next: Keymap): Promise<void> {
    this.keymap = next;
    try {
      await setKeymap(next);
    } catch (err) {
      // The stored map still wins on the next start, so the change is not lost.
      errors.report(err, "Could not apply the keyboard shortcuts");
    }
    await this.#save(KEYMAP_KEY, next);
  }

  /** Writes a whole draft at once, so OK in the Preferences dialog is one save. */
  async apply(draft: Settings): Promise<void> {
    this.current = merge(draft);
    this.#apply();
    await this.#save(KEY, this.current);
  }

  /** Unsaved is still applied: the change lasts for this session, not past a restart; the
      user is told, since a disk that refuses now will lose it silently at the next one. */
  async #save(key: string, value: unknown): Promise<void> {
    this.#writing = this.#writing.then(async () => {
      await writeKey(key, value);
      announceSettings();
    }).catch((err) => errors.report(err, "Could not save the settings"));
    await this.#writing;
  }

  saved(): Promise<void> {
    return this.#writing;
  }

  /** The two settings that live outside the reactive graph: CSS and canvas geometry. */
  #apply(): void {
    setLaneWidth(this.current.laneWidth);
    themeStore.apply(this.current.theme, this.current.themeAccents, this.current.themeColors, this.current.highlightCurrent);
    uiMetricsStore.apply(this.current);
  }
}

export const settings = new SettingsStore();
