import type { DiffSpec, RepoId } from "$lib/ipc";
import { readEditable, saveEditable, type Shape } from "$lib/ipc/editable";
import { unsavedPrompt } from "$stores/unsaved-prompt.svelte";

export interface Opened {
  repo: RepoId;
  spec: DiffSpec;
  path: string;
  /** The diff's left side as text: what the file reads as once the edits undo the change. */
  base: string;
  /** What the editor starts from, and what Reload brings back. */
  text: string;
  shape: Shape;
  stamp: string;
}

interface Pane {
  text: () => string;
  focused: () => boolean;
  save: () => void;
}

/** The working file open in the diff's right pane (or the Edit window). The editor holds the
    text; this holds where it came from, whether it is dirty, and whether the file moved on
    under it. */
class DiffEditStore {
  opened = $state.raw<Opened | null>(null);
  /** `Edit` was pressed but the file cannot round-trip: why, in the panel. */
  refused = $state<string | null>(null);
  loading = $state(false);
  dirty = $state(false);
  /** Someone else wrote the file while it was edited: Reload or Keep Mine. */
  changedOnDisk = $state(false);
  saving = $state(false);
  reloading = $state(false);
  error = $state<string | null>(null);
  /** Bumped when the editor must take `opened.text` again (a reload). */
  generation = $state(0);
  /** The file Edit was asked for, from then until `stop`. */
  target = $state<string | null>(null);
  /** After a save: the repository status and the Files list are read again (App sets it). */
  onSaved: ((path: string) => void) | null = null;
  /** Bumped by every edit: a diff of an older text is dropped when it arrives. */
  revision = 0;

  #pane: Pane | null = null;
  #last: string | null = null;
  #session = 0;

  get active(): boolean {
    return this.opened !== null || this.refused !== null || this.loading;
  }

  isFor(path: string | null): boolean {
    return path !== null && this.target === path;
  }

  /** The file, if it is open for this diff: the diff then reads the editor's text, not the disk. */
  openFor(repo: RepoId | null, spec: DiffSpec | null, path: string | null): Opened | null {
    const opened = this.opened;
    return opened && opened.repo === repo && opened.path === path && opened.spec.kind === spec?.kind ? opened : null;
  }

  async start(repo: RepoId, spec: DiffSpec, path: string): Promise<void> {
    this.stop();
    const session = this.#session;
    this.target = path;
    this.loading = true;
    try {
      const file = await readEditable(repo, spec, path);
      if (this.#session !== session) return;
      if (file.kind === "refused") this.refused = file.reason;
      else this.opened = { repo, spec, path, base: file.base, text: file.text, shape: file.shape, stamp: file.stamp };
    } catch (err) {
      if (this.#session === session) this.refused = String(err instanceof Error ? err.message : err);
    } finally {
      if (this.#session === session) this.loading = false;
    }
  }

  /** The editor's text, read from the pane while it is mounted and kept when it goes. */
  attach(pane: Pane): void {
    this.#pane = pane;
  }

  detach(): void {
    this.#last = this.#pane?.text() ?? this.#last;
    this.#pane = null;
  }

  currentText(): string {
    return this.#pane?.text() ?? this.#last ?? this.opened?.text ?? "";
  }

  /** The menu took Ctrl+S (Stash All) before the page: while the editor has the focus, it
      is Save. True when it was taken here. */
  saveShortcut(): boolean {
    if (!this.#pane?.focused()) return false;
    this.#pane.save();
    return true;
  }

  /** Before the editor goes: unsaved edits are saved or dropped on purpose, never silently.
      False when the user stays (Cancel) or the save failed; the editor is still open then.
      Not \`cancellable\` when it goes whatever the answer (the repository changed). */
  async leave(cancellable = true): Promise<boolean> {
    if (this.saving || this.reloading) return false;
    const opened = this.opened;
    if (this.dirty && opened) {
      const choice = await unsavedPrompt.ask("Unsaved Edits", opened.path, cancellable);
      if (choice === "cancel" || this.opened !== opened || this.saving || this.reloading) return false;
      const session = this.#session;
      if (choice === "save" && !(await this.saveAll())) return false;
      if (this.#session !== session) return false;
    }
    this.stop();
    return true;
  }

  /** The Diff panel is about to show `path` under `spec`: the editor of another file goes
      first, or the switch does not happen (Cancel). */
  async leaveFor(path: string, spec: DiffSpec): Promise<boolean> {
    const opened = this.opened;
    if (this.target === null) return true;
    if (opened && opened.path === path && opened.spec.kind === spec.kind) return true;
    return this.leave();
  }

  stop(): void {
    this.#session++;
    this.saving = false;
    this.reloading = false;
    this.target = null;
    this.opened = null;
    this.refused = null;
    this.loading = false;
    this.dirty = false;
    this.changedOnDisk = false;
    this.error = null;
    this.#last = null;
    this.#pane = null;
  }

  /** Before the editor goes: false also when something was typed during the write. */
  async saveAll(): Promise<boolean> {
    return (await this.save(this.currentText())) && !this.dirty;
  }

  /** `force`: Keep Mine, over whatever is on disk now. True when the file is written. */
  async save(text: string, force = false): Promise<boolean> {
    const opened = this.opened;
    if (!opened || this.saving || this.reloading) return false;
    const session = this.#session;
    const revision = this.revision;
    this.saving = true;
    this.error = null;
    try {
      const outcome = await saveEditable(opened.repo, opened.path, text, opened.shape, opened.stamp, force);
      if (this.opened !== opened) return false;
      if (outcome.kind === "changedOnDisk") {
        this.changedOnDisk = true;
        return false;
      }
      this.opened = { ...opened, text, stamp: outcome.stamp };
      this.dirty = this.revision !== revision;
      this.changedOnDisk = false;
      this.onSaved?.(opened.path);
      return true;
    } catch (err) {
      if (this.#session === session) this.error = String(err instanceof Error ? err.message : err);
      return false;
    } finally {
      if (this.#session === session) this.saving = false;
    }
  }

  /** The watcher saw the file change: our own save leaves the stamp as it is. A clean
      editor follows the disk; a dirty one asks. */
  async diskChanged(): Promise<void> {
    const opened = this.opened;
    if (!opened || this.saving || this.reloading) return;
    const file = await readEditable(opened.repo, opened.spec, opened.path).catch(() => null);
    if (!file || file.kind !== "text" || this.saving || this.reloading || this.opened !== opened || file.stamp === opened.stamp) return;
    if (this.dirty) {
      this.changedOnDisk = true;
      return;
    }
    this.#take(file.base, file.text, file.shape, file.stamp);
  }

  /** Reload: the disk wins, the edits go (undo brings them back). */
  async reload(): Promise<void> {
    const opened = this.opened;
    if (!opened || this.saving || this.reloading) return;
    const session = this.#session;
    this.reloading = true;
    this.error = null;
    try {
      const file = await readEditable(opened.repo, opened.spec, opened.path);
      if (this.opened !== opened) return;
      if (file.kind === "refused") this.error = file.reason;
      else this.#take(file.base, file.text, file.shape, file.stamp);
    } catch (err) {
      if (this.opened === opened) this.error = err instanceof Error ? err.message : String(err);
    } finally {
      if (this.#session === session) this.reloading = false;
    }
  }

  #take(base: string, text: string, shape: Shape, stamp: string): void {
    const opened = this.opened;
    if (!opened) return;
    this.opened = { ...opened, base, text, shape, stamp };
    this.#last = null;
    this.dirty = false;
    this.changedOnDisk = false;
    this.generation += 1;
  }
}

export const diffEdit = new DiffEditStore();
