import {
  bypassLog,
  exportPreset,
  installPreset,
  listPresets,
  removePreset,
  type CogitError,
  listHooks,
  readHook,
  runHook,
  setHookEnabled,
  useHooksPath,
  writeHook,
  type Bypass,
  type PresetStatus,
  type HookOverview,
  type HookRun,
  type RepoId,
  toCogitError,
} from "$lib/ipc";
import { PRESET_NAME_PROBLEM, presetId } from "$lib/names";

class HooksStore {
  overview = $state.raw<HookOverview | null>(null);
  open = $state(false);
  editing = $state<string | null>(null);
  body = $state("");
  /** What was on disk when the editor opened, so "changed" is a comparison, not a guess. */
  saved = $state("");
  error = $state<CogitError | null>(null);
  /** What the failed action was, for the notice's title. */
  failure = $state<string | null>(null);
  lastRun = $state.raw<HookRun | null>(null);
  running = $state(false);
  bypasses = $state.raw<Bypass[]>([]);
  presets = $state.raw<PresetStatus[]>([]);
  showPresets = $state(false);

  /** The dialog as opened: an answer to an earlier one belongs to the repository left. */
  #session = 0;
  #refreshes = 0;

  async refresh(repo: RepoId): Promise<void> {
    const asked = ++this.#refreshes;
    const stale = () => asked !== this.#refreshes;
    try {
      const overview = await listHooks(repo);
      if (stale()) return;
      this.overview = overview;
      const bypasses = await bypassLog(repo);
      if (stale()) return;
      this.bypasses = bypasses;
      const presets = await listPresets(repo);
      if (!stale()) this.presets = presets;
    } catch (err) {
      if (!stale()) this.report(err, "Could not read the hooks");
    }
  }

  async show(repo: RepoId): Promise<void> {
    this.open = true;
    await this.refresh(repo);
  }

  #edits = 0;
  /** What the file says as far as the editor knows, empty for a hook that is not there: Save
      refuses to replace anything else. */
  #opened = "";
  /** The script is still on its way; Save waits for it. */
  #reading = false;

  async edit(repo: RepoId, name: string): Promise<void> {
    this.#clear();
    const asked = ++this.#edits;
    this.editing = name;
    this.#reading = true;
    this.body = "";
    this.saved = "";
    let body: string | null = null;
    let opened = "";
    let failure: unknown;
    try {
      body = opened = await readHook(repo, name);
    } catch (err) {
      failure = err;
      if (await this.#missing(repo, name)) body = "#!/bin/sh\nset -e\n\n";
    }
    // Another hook opened meanwhile; Save would write this body into that one.
    if (asked !== this.#edits || this.editing !== name) return;
    this.#reading = false;
    if (body === null) {
      // Opened empty, Save would replace the real hook with whatever was typed.
      this.editing = null;
      this.report(failure, "Could not read the hook");
      return;
    }
    this.body = body;
    this.saved = body;
    this.#opened = opened;
  }

  /** Asked of the disk: the list on screen may be older than the hook. */
  async #missing(repo: RepoId, name: string): Promise<boolean> {
    try {
      const { hooks } = await listHooks(repo);
      return hooks.find((hook) => hook.name === name)?.state === "missing";
    } catch {
      return false;
    }
  }

  get dirty(): boolean {
    return this.editing !== null && this.body !== this.saved;
  }

  /** One change and the list read again, unless the dialog has left that repository. */
  async #change(repo: RepoId, failure: string, work: () => Promise<unknown>, done?: () => void): Promise<void> {
    this.#clear();
    const session = this.#session;
    try {
      await work();
      if (session !== this.#session) return;
      done?.();
      await this.refresh(repo);
    } catch (err) {
      this.report(err, failure);
    }
  }

  async save(repo: RepoId): Promise<void> {
    const { editing, body } = this;
    if (editing === null || this.#reading) return;
    const edit = this.#edits;
    await this.#change(repo, "Could not save the hook", () => writeHook(repo, editing, body, this.#opened), () => {
      if (edit !== this.#edits || this.editing !== editing) return;
      this.saved = body;
      this.#opened = body;
      if (this.body === body) this.editing = null;
    });
  }

  toggle(repo: RepoId, name: string, enabled: boolean): Promise<void> {
    return this.#change(repo, "Could not switch the hook", () => setHookEnabled(repo, name, enabled));
  }

  adopt(repo: RepoId, path: string): Promise<void> {
    return this.#change(repo, "Could not use that hooks folder", () => useHooksPath(repo, path));
  }

  /** Runs the hook alone, with no commit behind it. */
  async dryRun(repo: RepoId, name: string): Promise<void> {
    this.#clear();
    const session = this.#session;
    this.running = true;
    this.lastRun = null;
    try {
      const run = await runHook(repo, name);
      if (session === this.#session) this.lastRun = run;
    } catch (err) {
      this.report(err, "Could not run the hook");
    } finally {
      if (session === this.#session) this.running = false;
    }
  }

  /** The hook as it stands becomes a preset; the id is derived from the name given. */
  async export(repo: RepoId, hook: string, name: string): Promise<void> {
    const id = presetId(name);
    if (id === "") {
      this.report(PRESET_NAME_PROBLEM, "Could not save the preset");
      return;
    }
    await this.#change(repo, "Could not save the preset", () =>
      exportPreset(repo, hook, id, name.trim(), `Saved from ${hook} in this repository`),
    );
  }

  removeOwn(repo: RepoId, id: string): Promise<void> {
    return this.#change(repo, "Could not remove the preset", () => removePreset(id));
  }

  install(repo: RepoId, id: string): Promise<void> {
    return this.#change(repo, "Could not install the preset", () => installPreset(repo, id), () => {
      this.showPresets = false;
    });
  }

  close(): void {
    this.#session += 1;
    this.#refreshes += 1;
    this.#edits += 1;
    this.overview = null;
    this.bypasses = [];
    this.presets = [];
    this.lastRun = null;
    this.running = false;
    this.showPresets = false;
    this.open = false;
    this.editing = null;
    this.body = "";
  }

  private report(err: unknown, title: string): void {
    this.error = toCogitError(err);
    this.failure = title;
  }

  #clear(): void {
    this.error = null;
    this.failure = null;
  }
}

export const hooks = new HooksStore();
