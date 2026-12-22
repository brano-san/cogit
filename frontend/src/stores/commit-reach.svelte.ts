import { protectingRefs, type RepoId } from "$lib/ipc";
import { isAncestor } from "$lib/ipc/ref-ops";

/** What a commit is reachable from: which shared branches hold it, and whether HEAD does.
    Answering costs a graph walk per remote ref, so it is asked when the user opens a menu
    or the palette, not on every selection. True until a ref moves: then `forget`. */
class CommitReach {
  #protecting = $state.raw<ReadonlyMap<string, readonly string[]>>(new Map());
  #onHead = $state.raw<ReadonlyMap<string, boolean>>(new Map());
  #refs = 0;

  protectedBy(oid: string | null): readonly string[] {
    return this.#protecting.get(oid ?? "") ?? [];
  }

  /** Not asked yet counts as yes: the engine refuses. */
  onHead(oid: string | null): boolean {
    return this.#onHead.get(oid ?? "") ?? true;
  }

  async learn(repo: RepoId, oid: string): Promise<void> {
    const refs = this.#refs;
    await Promise.all([
      this.#onHead.has(oid)
        ? null
        : isAncestor(repo, oid, "HEAD")
            .catch(() => true)
            .then((on) => {
              if (refs === this.#refs) this.#onHead = new Map(this.#onHead).set(oid, on);
            }),
      this.#protecting.has(oid)
        ? null
        : protectingRefs(repo, oid)
            .catch(() => [] as string[])
            .then((held) => {
              if (refs === this.#refs) this.#protecting = new Map(this.#protecting).set(oid, held);
            }),
    ]);
  }

  /** A ref moved, or the panels show another repository; answers on their way are old. */
  forget(): void {
    this.#refs += 1;
    this.#protecting = new Map();
    this.#onHead = new Map();
  }
}

export const commitReach = new CommitReach();
