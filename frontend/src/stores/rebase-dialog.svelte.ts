import { interactiveRebase, isPublished, type RepoId, type TodoEntry } from "$lib/ipc";
import { publishedOrAssume } from "$lib/published";
import { planPublished } from "$lib/rebase-plan";
import { errors } from "./errors.svelte";
import { repository } from "./repository.svelte";

interface PlannedRebase {
  repo: RepoId;
  base: string;
  plan: TodoEntry[];
  /** A commit the plan rewrites is on a remote: the editor warns about the force-push. */
  published: boolean;
  paused: boolean;
  busy: boolean;
}

/** The interactive rebase being planned, with the repository its commits were read from.
    Leaving that repository closes it (`lib/leaving.ts`). */
class RebaseDialog {
  open = $state.raw<PlannedRebase | null>(null);
  /** Which opening is on screen: `change` replaces `open`, so its identity does not tell. */
  #opening = 0;

  /** Opens nothing once the panels show another repository than the plan was read from. */
  async show(repo: RepoId, base: string, plan: TodoEntry[]): Promise<void> {
    const published = await planPublished(plan, (oid) => publishedOrAssume(isPublished(repo, oid)));
    if (repository.current?.repo === repo) {
      this.#opening += 1;
      this.open = { repo, base, plan, published, paused: false, busy: false };
    }
  }

  change(part: Partial<PlannedRebase>): void {
    if (this.open) this.open = { ...this.open, ...part };
  }

  /** The repository rebased, or null when nothing was started. */
  async run(): Promise<RepoId | null> {
    const request = this.open;
    if (!request || request.busy) return null;
    const opening = this.#opening;
    this.change({ busy: true });
    let done = true;
    try {
      await interactiveRebase(request.repo, request.base, request.plan, request.paused);
    } catch (err) {
      errors.report(err, "Could not rebase");
      done = false;
    }
    if (this.#opening === opening) {
      if (done) this.close();
      else this.change({ busy: false });
    }
    return request.repo;
  }

  close(): void {
    this.open = null;
  }
}

export const rebaseDialog = new RebaseDialog();
