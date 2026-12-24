import {
  addWorktree,
  listWorktrees,
  lockWorktree,
  moveWorktree,
  pruneWorktree,
  pruneWorktrees,
  removeWorktree,
  repairWorktree,
  unlockWorktree,
  scanWorktreeRemoval,
  cancelOperation,
  toCogitError,
  worktreeLeftover,
  deleteWorktreeLeftover,
  worktreeHolding,
  type RepoId,
  type WorktreeBranch,
  type WorktreeEntry,
  type WorktreeScanChunk,
} from "$lib/ipc";
import { folderName } from "$lib/repo-list";
import { notices } from "$stores/notices.svelte";

class WorktreesStore {
  entries = $state.raw<WorktreeEntry[]>([]);
  /** The repository the list was read from; every command goes to it. */
  repo = $state<RepoId | null>(null);
  /** The row clicked last, which Repository ▸ Remove Worktree… acts on. */
  selected = $state<string | null>(null);
  /** The listed repository a worktree was opened from, marked in Repositories (R-184). */
  ownerRoot = $state<string | null>(null);

  get current(): WorktreeEntry | undefined {
    return this.entries.find((entry) => entry.path === this.selected);
  }

  /** Only the newest read writes; `clear()` drops the ones in flight, which belong to the
      repository the panels are leaving. */
  #generation = 0;
  /** Bumped by `clear()`: a write that finishes after it reads nothing back, since the
      panels it would read into belong to another repository by now. */
  #cleared = 0;

  /** The read in flight: asks for the same repository meanwhile become one read after it,
      since each read is a status of every worktree (doc/12-risks.md, R-788). */
  #reading: { repo: RepoId; again: boolean; paced: boolean; done: Promise<void> } | null = null;

  /** `paced`: after every save on disk, when counts of the other worktrees may be reused
      for longer the more they cost (doc/12-risks.md, R-1008). */
  refresh(repo: RepoId, paced = false): Promise<void> {
    const reading = this.#reading;
    if (reading?.repo === repo) {
      reading.paced = paced && (reading.paced || !reading.again);
      reading.again = true;
      return reading.done;
    }
    const next = { repo, again: false, paced, done: Promise.resolve() };
    this.#reading = next;
    next.done = (async () => {
      try {
        do {
          next.again = false;
          await this.#read(repo, next.paced);
        } while (next.again && this.#reading === next);
      } finally {
        if (this.#reading === next) this.#reading = null;
      }
    })();
    return next.done;
  }

  async #read(repo: RepoId, paced = false): Promise<void> {
    const generation = ++this.#generation;
    this.repo = repo;
    const entries = await listWorktrees(repo, paced).catch(() => []);
    if (generation !== this.#generation) return;
    this.entries = entries;
    if (this.selected && !this.entries.some((entry) => entry.path === this.selected)) {
      this.selected = null;
    }
  }

  /** Which worktree already holds a branch, so a checkout can offer to go there (T3.8). */
  async holding(repo: RepoId, branch: string): Promise<WorktreeEntry | null> {
    try {
      return await worktreeHolding(repo, branch);
    } catch {
      return null;
    }
  }

  async add(path: string, branch: WorktreeBranch): Promise<void> {
    await this.#act((repo) => addWorktree(repo, path, branch));
  }

  async remove(path: string, force: boolean): Promise<void> {
    await this.#act((repo) => removeWorktree(repo, path, force));
  }

  async prune(): Promise<void> {
    await this.#act((repo) => pruneWorktrees(repo));
  }

  async pruneOne(path: string): Promise<void> {
    await this.#act((repo) => pruneWorktree(repo, path));
  }

  /** Queued like every write, so the footer says so; how it ended is a notification. */
  async repair(path: string): Promise<void> {
    await this.#act((repo) => repairWorktree(repo, path));
    notices.inform("Worktree repaired", `Git knows ${folderName(path)} is at ${path} again.`);
  }

  async lock(path: string, reason: string | null): Promise<void> {
    await this.#act((repo) => lockWorktree(repo, path, reason));
  }

  async unlock(path: string): Promise<void> {
    await this.#act((repo) => unlockWorktree(repo, path));
  }

  async move(path: string, to: string): Promise<void> {
    await this.#act((repo) => moveWorktree(repo, path, to));
  }

  /** A folder git could not finish deleting after it dropped the registration. */
  async leftover(path: string): Promise<boolean> {
    if (this.repo === null) return false;
    try {
      return await worktreeLeftover(this.repo, path);
    } catch (error) {
      if (toCogitError(error).detail.kind === "unavailable") {
        notices.report(error, "Could not check the leftover folder");
      }
      return false;
    }
  }

  async deleteLeftover(path: string): Promise<void> {
    await this.#act((repo) => deleteWorktreeLeftover(repo, path));
  }

  /** Reads what removing the worktree would lose; the stages arrive on `onChunk`. Returns the
      function that stops the scan (the dialog closed): its answers are not wanted any more. */
  scanRemoval(path: string, onChunk: (chunk: WorktreeScanChunk) => void): () => void {
    const repo = this.repo;
    if (repo === null) return () => {};
    let id: number | null = null;
    let stopped = false;
    void scanWorktreeRemoval(repo, path, (chunk) => {
      if (chunk.kind === "started") {
        id = chunk.id;
        if (stopped) void cancelOperation(chunk.id);
      } else if (!stopped) onChunk(chunk);
    }).catch((err) => {
      if (stopped) return;
      const error = toCogitError(err).detail;
      for (const stage of ["changes", "submodules", "unpushed"] as const) {
        onChunk({ kind: "failed", stage, error });
      }
    });
    return () => {
      stopped = true;
      if (id !== null) void cancelOperation(id);
    };
  }

  clear(): void {
    this.#generation += 1;
    this.#reading = null;
    this.entries = [];
    this.repo = null;
    this.selected = null;
    this.#cleared += 1;
  }

  async #act(run: (repo: RepoId) => Promise<unknown>): Promise<void> {
    const repo = this.repo;
    if (repo === null) return;
    const cleared = this.#cleared;
    try {
      await run(repo);
    } finally {
      if (cleared === this.#cleared) await this.refresh(repo);
    }
  }
}

export const worktrees = new WorktreesStore();
