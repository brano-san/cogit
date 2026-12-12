import { SvelteMap } from "svelte/reactivity";
import type { RepoId } from "$lib/ipc";
import { commitNotes, notedCommits } from "$lib/ipc/ref-ops";
import { noteTip } from "$lib/notes";

/** Which commits carry a git note, read once per graph load; the text of one is asked for
    when the pointer reaches its icon. A repository without notes costs the one call. */
export class NotedCommits {
  oids = $state.raw<ReadonlySet<string>>(new Set());
  readonly texts = new SvelteMap<string, string>();
  #pending = new Map<string, Promise<void>>();
  #repo: RepoId | null = null;
  #serial = 0;

  has(oid: string): boolean {
    return this.oids.size > 0 && this.oids.has(oid);
  }

  async refresh(repo: RepoId): Promise<void> {
    const serial = ++this.#serial;
    this.#pending.clear();
    if (repo !== this.#repo) {
      this.oids = new Set();
      this.texts.clear();
    }
    this.#repo = repo;
    const list = await notedCommits(repo).catch(() => null);
    if (serial !== this.#serial || list === null) return;
    this.oids = new Set(list);
    this.texts.clear();
  }

  clear(): void {
    this.#serial++;
    this.#repo = null;
    this.#pending.clear();
    this.texts.clear();
    if (this.oids.size > 0) this.oids = new Set();
  }

  async load(oid: string): Promise<void> {
    const repo = this.#repo;
    if (repo === null || this.texts.has(oid)) return;
    const pending = this.#pending.get(oid);
    if (pending) return pending;
    const request = this.#read(repo, oid, this.#serial);
    this.#pending.set(oid, request);
    try {
      await request;
    } finally {
      if (this.#pending.get(oid) === request) this.#pending.delete(oid);
    }
  }

  async #read(repo: RepoId, oid: string, serial: number): Promise<void> {
    const text = noteTip(await commitNotes(repo, oid).catch(() => []));
    if (serial !== this.#serial) return;
    this.texts.set(oid, text);
  }
}

export const notedCommitsStore = new NotedCommits();
