import { untrack } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { authorsOf, initialsOf, keyOf, mergeRows, type Commitish } from "$lib/avatars";
import { avatarWindow, avatarsFor, setAvatars, type Author, type AvatarRow } from "$lib/ipc";

class AvatarStore {
  /** Off until asked for: turning it on is what creates the cache directory (M14 T14.3). */
  enabled = $state(false);
  /** By author: an avatar reads only its own key, so an answer redraws only its authors. */
  readonly rows = new SvelteMap<string, AvatarRow>();

  #window: readonly Commitish[] = [];
  #epoch = 0;
  #generation = 0;

  clear(): void {
    this.#generation++;
    clearTimeout(this.#queued);
    this.rows.clear();
  }
  #queued: ReturnType<typeof setTimeout> | undefined;

  /** The window changes on every frame of a scroll. The queue only cares where the
      user stopped, so telling it that often is a round trip per frame for nothing. */
  static readonly #SETTLE_MS = 150;

  /** Follows the setting, which is the only thing that turns the cache directory on. */
  async apply(wanted: boolean): Promise<void> {
    // Untracked: called from an effect, a failure turning it back off re-ran the effect,
    // which asked again, for ever.
    if (wanted === untrack(() => this.enabled)) return;
    const epoch = ++this.#epoch;
    clearTimeout(this.#queued);
    this.enabled = wanted;
    try {
      await setAvatars(wanted);
    } catch {
      if (epoch === this.#epoch) this.enabled = false;
      return;
    }
    if (epoch !== this.#epoch) return;
    if (wanted) await this.load(this.#window);
    else this.clear();
  }

  /** The rows on screen. The whole window goes to the queue every time — that is what
      lets it drop the rows that scrolled away — but only the authors this store has
      never seen are read back, because each one costs a file read and a base64 encode. */
  async load(window: readonly Commitish[]): Promise<void> {
    this.#window = window;
    if (!this.enabled) return;

    clearTimeout(this.#queued);
    if (!window.length) return;
    this.#queued = setTimeout(() => {
      const authors = authorsOf(this.#window);
      if (authors.length) void this.#settled(authors);
    }, AvatarStore.#SETTLE_MS);
  }

  async #settled(authors: readonly Author[]): Promise<void> {
    const generation = this.#generation;
    try {
      const epoch = this.#epoch;
      await avatarWindow(authors.map((author) => author.email));
      if (epoch !== this.#epoch || generation !== this.#generation) return;
      const missing = authors.filter((author) => !this.rows.has(keyOf(author.email)));
      if (missing.length === 0) return;
      const rows = await avatarsFor(missing);
      if (epoch === this.#epoch && generation === this.#generation && this.enabled) this.#merge(rows);
    } catch {
      // A missing avatar is a fallback, not a dialog.
    }
  }

  /** One picture landed; only that author is asked for again. */
  async refresh(email: string): Promise<void> {
    if (!this.enabled) return;
    const key = keyOf(email);
    const author = this.#window.find((row) => keyOf(row.authorEmail) === key);
    if (!author) return;
    const generation = this.#generation;
    try {
      const epoch = this.#epoch;
      const rows = await avatarsFor([{ name: author.authorName, email: author.authorEmail }]);
      if (epoch === this.#epoch && generation === this.#generation && this.enabled) this.#merge(rows);
    } catch {
      // Same: the row keeps its initials.
    }
  }

  #merge(rows: AvatarRow[]): void {
    mergeRows(this.rows, rows);
    if (this.rows.size <= 2000) return;
    const visible = new Set(this.#window.map(row => keyOf(row.authorEmail)));
    for (const key of this.rows.keys()) {
      if (this.rows.size <= 2000) break;
      if (!visible.has(key)) this.rows.delete(key);
    }
  }

  face(name: string, email: string) {
    const cached = this.look(email);
    return { image: cached?.image, color: cached?.color, initials: cached?.initials || initialsOf(name, email) };
  }

  look(email: string): AvatarRow | undefined {
    return this.rows.get(keyOf(email));
  }
}

export const avatars = new AvatarStore();
