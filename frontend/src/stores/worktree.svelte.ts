import { untrack } from "svelte";
import { backendView, keepFileList, searchFiles, verifiedNames } from "$lib/file-view";
import { stagesEverything } from "$lib/stage-all";
import { settings } from "$stores/settings.svelte";
import { filesView } from "$stores/files-view.svelte";
import {
  type CogitError,
  createCommit,
  discardPaths,
  stageAll,
  stageSnapshot,
  unstagePaths,
  worktreeFiles,
  type FileEntry,
  type WorkingState,
  type RepoId,
  toCogitError,
} from "$lib/ipc";

const KEPT_LISTS = 8;
const KEPT_FILES_MAX = 5_000;

class WorktreeStore {
  staged = $state.raw<FileEntry[]>([]);
  unstaged = $state.raw<FileEntry[]>([]);
  loading = $state(false);
  /** An answer came since `clear()`: until then an empty list says nothing about the tree. */
  loaded = $state(false);
  contentEpoch = $state(0);
  #pendingContent: RepoId | null = null;
  error = $state<CogitError | null>(null);
  /** A filter searches a clean working tree: the unchanged files are read as well, into
      `found` — listed, never counted or acted on as changes. */
  everyFile = $state(false);
  found = $state.raw<FileEntry[]>([]);

  #generation = 0;
  /** A stopped search's files: typing again over the same tree lists them at once, without
      reading every file and sorting them again (R-823). */
  #kept: FileEntry[] | null = null;
  /** Bumped by `clear()`: a write that finishes after it reads nothing back, since the
      panels it would read into belong to another repository by now. */
  #cleared = 0;
  #listed: RepoId | null = null;
  #keptByRepo = new Map<RepoId, { staged: FileEntry[]; unstaged: FileEntry[] }>();

  get total(): number {
    return this.staged.length + this.unstaged.length;
  }

  /** The counters and conflicted paths of the same read; `null` when it failed or an
      answer for another read got there first. */
  async load(repo: RepoId, contentsChanged = false): Promise<WorkingState | null> {
    const generation = ++this.#generation;
    if (contentsChanged) this.#pendingContent = repo;
    this.#kept = null;
    this.error = null;
    this.loading = true;

    try {
      // Untracked: an effect that loads would otherwise run again on every Files switch.
      const [view, apart] = untrack(() => [backendView(filesView.current), this.everyFile && !filesView.current.unchanged]);
      const files = await worktreeFiles(repo, apart ? { ...view, unchanged: true } : view);
      if (generation !== this.#generation) return null;
      const verified = verifiedNames(files.state?.exactPaths);
      for (const section of [files.staged, files.unstaged]) {
        for (const file of section) {
          if ((file.path.includes("\ufffd") && !verified.has(file.path)) ||
              (file.oldPath?.includes("\ufffd") && !verified.has(file.oldPath))) {
            throw new Error("The agent cannot verify this file name. Update the agent before changing these files.");
          }
        }
      }
      // The search may have stopped while the read was on its way.
      const { unstaged, found } = apart ? searchFiles(files.unstaged, this.everyFile) : { unstaged: files.unstaged, found: [] };
      this.staged = keepFileList(this.staged, files.staged);
      this.unstaged = keepFileList(this.unstaged, unstaged);
      this.found = keepFileList(this.found, found);
      if (this.found.length) this.#kept = this.found;
      this.loaded = true;
      this.#listed = repo;
      if (this.#pendingContent === repo) {
        this.#pendingContent = null;
        this.contentEpoch++;
      }
      return files.state;
    } catch (err) {
      if (generation !== this.#generation) return null;
      this.staged = [];
      this.unstaged = [];
      this.found = [];
      this.#listed = null;
      this.error = toCogitError(err);
      return null;
    } finally {
      if (generation === this.#generation) this.loading = false;
    }
  }

  /** Starts or stops the search over every file; stopping only drops what it found. */
  async searchEveryFile(on: boolean, repo: RepoId | null): Promise<void> {
    if (this.everyFile === on) return;
    this.everyFile = on;
    if (!on) {
      this.found = [];
    } else if (this.#kept !== null && this.#listed === repo) {
      this.found = this.#kept;
    } else if (repo !== null) {
      await this.load(repo);
    }
  }

  async stage(repo: RepoId, paths: string[], exact = true): Promise<WorkingState | null> {
    const everything = !exact && stagesEverything(paths, this.unstaged);
    if (everything) return this.mutate(repo, () => stageAll(repo, paths.length));
    const selected = new Set(paths);
    for (const row of this.unstaged) {
      if (row.oldPath && selected.has(row.path)) selected.add(row.oldPath);
    }
    const snapshot = [...selected];
    return this.mutate(repo, () => stageSnapshot(repo, snapshot));
  }

  async unstage(repo: RepoId, paths: string[]): Promise<WorkingState | null> {
    return this.mutate(repo, () => unstagePaths(repo, paths));
  }

  async discard(repo: RepoId, paths: string[]): Promise<WorkingState | null> {
    return this.mutate(repo, () => discardPaths(repo, paths));
  }

  /** A mutation is only believed once the working tree has been read back. A refused write
      is thrown to the caller, which reports it as the write it was; `error` is only ever a
      failed read, so a read failing after a good write does not undo the write's success. */
  async mutate(repo: RepoId, run: () => Promise<unknown>): Promise<WorkingState | null> {
    const cleared = this.#cleared;
    const readBack = () => (cleared === this.#cleared ? this.load(repo, true) : Promise.resolve(null));
    try {
      await run();
    } catch (err) {
      // Read back all the same: git can change the index and then exit non-zero (`add`
      // with an ignored path). Thrown even after the panels moved on: the caller must not
      // take a refusal for a commit.
      await readBack();
      throw toCogitError(err);
    }
    return readBack();
  }

  async commit(
    repo: RepoId,
    message: string,
    amend: boolean,
    noVerify: boolean,
    only: string[] = [],
    signoff = false,
  ): Promise<WorkingState | null> {
    return this.mutate(repo, () => createCommit(repo, {
      message, amend, noVerify, only, signoff, stripComments: settings.current.commitComments === "strip",
    }));
  }

  restore(repo: RepoId): boolean {
    const kept = this.#keptByRepo.get(repo);
    this.#keptByRepo.delete(repo);
    if (!kept) return false;
    this.staged = kept.staged;
    this.unstaged = kept.unstaged;
    this.#listed = repo;
    this.loaded = true;
    return true;
  }

  #keep(): void {
    const repo = this.#listed;
    if (repo === null) return;
    this.#keptByRepo.delete(repo);
    if (!this.loaded || this.error !== null || this.total > KEPT_FILES_MAX) return;
    this.#keptByRepo.set(repo, { staged: this.staged, unstaged: this.unstaged });
    for (const oldest of this.#keptByRepo.keys()) {
      if (this.#keptByRepo.size <= KEPT_LISTS) break;
      this.#keptByRepo.delete(oldest);
    }
  }

  clear(): void {
    this.#keep();
    this.#listed = null;
    this.#generation += 1;
    this.#cleared += 1;
    this.#pendingContent = null;
    this.staged = [];
    this.unstaged = [];
    this.found = [];
    this.#kept = null;
    this.everyFile = false;
    this.loading = false;
    this.loaded = false;
    this.error = null;
  }
}

export const worktree = new WorktreeStore();
