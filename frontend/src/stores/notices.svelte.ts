import {
  asCogitError,
  errorNotice,
  pushError,
  queueOf,
  warningNotice,
  readingMs,
  type Notice,
} from "$lib/notices";
import type { CommandNotice } from "$lib/ipc";
import { errorWindow } from "$stores/error-window.svelte";
import { health } from "$stores/health.svelte";
import { untrack } from "svelte";

/** The one notification window: failures and repository warnings in one queue, errors
    first (doc/12-risks.md, R-178). */
class NoticeStore {
  #errors = $state.raw<Notice[]>([]);
  #results = $state.raw<Notice[]>([]);
  #key = $state<string | null>(null);
  #index = $state(0);
  #seq = 0;
  saving = $state(false);

  get all(): Notice[] {
    return queueOf(this.#errors, health.warnings.map(warningNotice), this.#results);
  }

  get at(): number {
    const all = this.all;
    const found = all.findIndex((notice) => notice.key === this.#key);
    return found >= 0 ? found : Math.max(0, Math.min(this.#index, all.length - 1));
  }

  get current(): Notice | undefined {
    return this.all[this.at];
  }

  get errorCount(): number {
    return this.#errors.length;
  }

  /** Called from effects (App reports each store's error that way). Untracked, or the
      effect would depend on the queue it writes: every report ran it again as a new
      notice, and a dismissed one came straight back. */
  report(error: unknown, title: string): void {
    untrack(() => {
      const cogit = asCogitError(error);
      // The user stopped it; the journal's warning already says so.
      if (!cogit || cogit.detail.kind === "cancelled") return;
      // A failed git command is the Errors window's, with its whole output (R-639).
      if (cogit.detail.kind === "command") {
        void errorWindow.command(cogit.detail.data);
        return;
      }
      this.#seq += 1;
      this.#queueError(errorNotice(cogit, title, this.#seq));
    });
  }

  /** Set once: the Errors window hands a canceled sign-in back as a neutral notice. */
  constructor() {
    errorWindow.onSignInCanceled = (operation) =>
      this.hint(`${operation || "The operation"} canceled`, "Sign-in was canceled; nothing was sent or fetched.");
  }

  /** Something to read or act on, behind every error and warning; stays until it is closed. */
  inform(title: string, body: string): void {
    this.#queueResult(title, body);
  }

  /** A line that is only worth a glance — why a command did nothing, that it is done. It
      leaves by itself. */
  hint(title: string, body: string): void {
    this.#queueResult(title, body, readingMs(`${title} ${body}`));
  }

  #queueResult(title: string, body: string, fadesAfterMs?: number): void {
    untrack(() => {
      // A key held down asks again on every repeat: one notice is enough.
      if (this.#results.some((held) => held.title === title && held.body === body)) return;
      this.#seq += 1;
      const notice: Notice = {
        key: `info:${this.#seq}`,
        severity: "info",
        title,
        body,
        report: `${title}\n${body}`,
        repeats: 1,
        fadesAfterMs,
      };
      const shown = this.current;
      this.#results = [...this.#results, notice];
      if (!shown) this.#key = notice.key;
    });
  }

  message(text: string, title: string): void {
    this.report(new Error(text), title);
  }

  /** A failed git command goes to the Errors window, not to a toast. */
  async command(event: CommandNotice): Promise<void> {
    await errorWindow.command(event);
  }

  step(delta: -1 | 1): void {
    const wanted = this.at + delta;
    const next = this.all[wanted];
    if (!next) return;
    this.#key = next.key;
    this.#index = wanted;
  }

  /** Takes back an error that turned out not to be one (an open that was only slow). */
  withdraw(title: string, body: string): void {
    untrack(() => {
      const at = this.at;
      const kept = this.#errors.filter((held) => !(held.title === title && held.body === body));
      if (kept.length === this.#errors.length) return;
      this.#errors = kept;
      this.#follow(at);
    });
  }

  /** Closes the entry on screen and shows the one after it; the last one closes the window.
      A repository warning closed this way comes back on the next open (Remind me later). */
  dismiss(): void {
    const current = this.current;
    if (!current) return;
    const at = this.at;
    if (current.severity === "error") {
      this.#errors = this.#errors.filter((held) => held.key !== current.key);
    } else if (current.severity === "info") {
      this.#results = this.#results.filter((held) => held.key !== current.key);
    } else if (current.warning) {
      health.remindLater(current.warning);
    }
    this.#follow(at);
  }

  /** The time of a hint is up. Another entry may be on screen by then; it keeps its place. */
  expire(key: string): void {
    if (this.current?.key === key) this.dismiss();
    else this.#results = this.#results.filter((held) => held.key !== key);
  }

  async ignore(): Promise<void> {
    const current = this.current;
    if (!current?.warning || this.saving) return;
    const at = this.at;
    this.saving = true;
    try {
      await health.ignore(current.warning);
      if (this.#key === current.key && this.at === at) this.#follow(at);
    } catch (err) {
      this.report(err, "Could not save ignored warning");
    } finally {
      this.saving = false;
    }
  }

  dismissAll(): void {
    this.#errors = [];
    this.#results = [];
    this.#key = null;
    this.#index = 0;
  }

  /** Ahead of everything, whatever was on screen: an error is never behind a warning. */
  #queueError(notice: Notice): void {
    if (this.#errors.some((held) => held.key === notice.key)) return;
    this.#errors = pushError(this.#errors, notice);
    this.#key = this.#errors[0]?.key ?? null;
    this.#index = 0;
  }

  #follow(at: number): void {
    const all = this.all;
    const index = Math.max(0, Math.min(at, all.length - 1));
    this.#key = all[index]?.key ?? null;
    this.#index = index;
  }
}

export const notices = new NoticeStore();
