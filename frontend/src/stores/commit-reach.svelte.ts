import { protectingRefs, type RepoId } from "$lib/ipc";
import { isAncestor } from "$lib/ipc/ref-ops";
import { repository } from "$stores/repository.svelte";

interface Known {
  /** What the answers were given for; see `#refs`. */
  refs: readonly unknown[];
  protecting: ReadonlyMap<string, readonly string[]>;
  onHead: ReadonlyMap<string, boolean>;
}

const same = (a: readonly unknown[], b: readonly unknown[]) =>
  a.length === b.length && a.every((each, index) => each === b[index]);

/** What a commit is reachable from: which shared branches hold it, and whether HEAD does.
    Answering costs a graph walk per remote ref, so it is asked when the user opens a menu
    or the palette, not on every selection. True for the refs on screen: once one of them
    moves, whoever moved it, nothing is known and answers on their way are dropped. */
class CommitReach {
  #known = $state.raw<Known>({ refs: [], protecting: new Map(), onHead: new Map() });
  #forgotten = $state(0);
  readonly #head = $derived(repository.current?.head);
  readonly #branches = $derived(repository.current?.branches);

  /** `repository` keeps both objects while a re-read finds them unchanged. */
  get #refs(): readonly unknown[] {
    return [repository.epoch, this.#head, this.#branches, this.#forgotten];
  }

  get #now(): Known {
    const refs = this.#refs;
    return same(this.#known.refs, refs) ? this.#known : { refs, protecting: new Map(), onHead: new Map() };
  }

  protectedBy(oid: string | null): readonly string[] {
    return this.#now.protecting.get(oid ?? "") ?? [];
  }

  /** Not asked yet counts as yes: the engine refuses. */
  onHead(oid: string | null): boolean {
    return this.#now.onHead.get(oid ?? "") ?? true;
  }

  async learn(repo: RepoId, oid: string): Promise<void> {
    const { refs, onHead, protecting } = this.#now;
    const add = (answer: (now: Known) => Partial<Known>) => {
      const now = this.#now;
      if (same(refs, now.refs)) this.#known = { ...now, ...answer(now) };
    };
    await Promise.all([
      onHead.has(oid)
        ? null
        : isAncestor(repo, oid, "HEAD")
            .catch(() => true)
            .then((on) => add((now) => ({ onHead: new Map(now.onHead).set(oid, on) }))),
      protecting.has(oid)
        ? null
        : protectingRefs(repo, oid)
            .catch(() => [] as string[])
            .then((held) => add((now) => ({ protecting: new Map(now.protecting).set(oid, held) }))),
    ]);
  }

  /** For what no ref shows: which branches are protected is a key of the config. */
  forget(): void {
    this.#forgotten += 1;
  }
}

export const commitReach = new CommitReach();
