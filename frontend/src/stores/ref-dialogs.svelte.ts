import type { CommitDetails } from "$lib/ipc";
import type { PushSource } from "$lib/push-to";
import type { CheckoutOffer } from "$lib/ref-checkout";

/** The dialogs of the graph and Branches menus (`RefActions`, `BisectActions`). Each names a commit or a
    branch of the repository on screen, so leaving it closes them all (`lib/leaving.ts`). */
class RefDialogs {
  tag = $state.raw<{ oid: string; subject: string } | null>(null);
  push = $state.raw<PushSource | null>(null);
  reset = $state.raw<{ oid: string; subject: string; moving: string } | null>(null);
  message = $state.raw<{ oid: string; message: string; parents: string[] } | null>(null);
  author = $state.raw<{ oid: string; name: string; email: string } | null>(null);
  note = $state.raw<{ oid: string; text: string } | null>(null);
  upstream = $state.raw<{ branch: string; current: string | null } | null>(null);
  checkout = $state.raw<CheckoutOffer | null>(null);
  applyStash = $state.raw<{ index: number; oid: string; message: string } | null>(null);
  reflog = $state.raw<{ branch: string } | null>(null);
  bisectStart = $state.raw<{ bad: string; good: string } | null>(null);
  bisectFinished = $state.raw<{ commit: CommitDetails; term: string } | null>(null);

  /** Closes the dialog the answer is for, not one opened since. */
  settle(kind: "message" | "author" | "note" | "applyStash", dialog: object): void {
    if (this[kind] === dialog) this[kind] = null;
  }

  close(): void {
    this.tag = null;
    this.push = null;
    this.reset = null;
    this.message = null;
    this.author = null;
    this.note = null;
    this.upstream = null;
    this.checkout = null;
    this.applyStash = null;
    this.reflog = null;
    this.bisectStart = null;
    this.bisectFinished = null;
  }
}

export const refDialogs = new RefDialogs();
