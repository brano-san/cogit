import { isChange } from "./stage-all";
import type { RepoId, WorkingState } from "$lib/ipc";

export interface WorkingTreeFiles {
  loaded?: boolean;
  staged: readonly { path: string }[];
  unstaged: readonly { path: string; status: string; oldPath?: string | null }[];
}

/** What the Working Tree row's menu (`RefActions`) borrows from App and the stores. */
export interface WorkingTreeHost {
  /** The counters read back after the write go on to the refresh, which else reads them again. */
  stage(repo: RepoId, paths: string[]): Promise<WorkingState | null>;
  unstage(repo: RepoId, paths: string[]): Promise<WorkingState | null>;
  discard(repo: RepoId, paths: string[]): Promise<WorkingState | null>;
  /** `workbench.mutate`: runs the write and refreshes what depends on `paths`, the open diff
      among them. */
  mutate(step: (repo: RepoId) => Promise<unknown>, paths: string[], readsBack: boolean): Promise<boolean>;
  mutateIndex: WorkingTreeHost["mutate"];
  confirmDiscard(paths: string[]): Promise<boolean>;
  /** Shows the Commit Message panel if it is hidden, then puts the cursor in it. */
  focusCommit(): Promise<unknown>;
}

/** Stage, Unstage, Discard and Commit of the Working Tree row in the graph. */
export async function runWorkingTreeAction(
  name: string,
  files: WorkingTreeFiles,
  host: WorkingTreeHost,
  current = () => true,
  refresh?: () => Promise<boolean>,
): Promise<void> {
  if (name === "wt-commit") {
    await host.focusCommit();
    return;
  }
  const targets = () => name === "wt-unstage" ? files.staged.map((file) => file.path)
    : files.unstaged.filter((file) => isChange(file) && (name !== "wt-discard" || file.status !== "untracked")).map((file) => file.path);
  const picked = refresh && files.loaded !== false ? new Set(targets()) : null;
  const sources = name === "wt-stage" && picked ? new Map(files.unstaged.map((file) => [file.path, file.oldPath])) : null;
  if (refresh && !(await refresh())) return;
  if (!current()) return;
  if (sources && files.unstaged.some((file) => picked?.has(file.path) && sources.get(file.path) !== file.oldPath)) return;
  const paths = picked ? targets().filter((path) => picked.has(path)) : targets();
  if (!paths.length) return;
  if (name === "wt-stage") {
    await host.mutateIndex((repo) => host.stage(repo, paths), paths, true);
  } else if (name === "wt-unstage") {
    await host.mutateIndex((repo) => host.unstage(repo, paths), paths, true);
  } else if (name === "wt-discard") {
    if (!(await host.confirmDiscard(paths)) || !current()) return;
    await host.mutate((repo) => host.discard(repo, paths), paths, true);
  }
}
