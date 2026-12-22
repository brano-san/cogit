import { listedMessage } from "$lib/file-dialogs";
import type { FilterCase } from "$lib/filter-case";
import { compileMask } from "$lib/files";
import type { FileEntry } from "$lib/ipc";

/** The paths to commit once the user has agreed: `[]` commits every staged file, `null`
    nothing. `scope` is taken by value — a disk refresh behind the question changes what the
    list shows, and only the files it named may go in. */
export async function confirmScope(
  scope: CommitScope,
  ask: (request: { title: string; message: string; confirm: string; warning: boolean }) => Promise<boolean>,
): Promise<string[] | null> {
  if (scope.empty) return null;
  if (!scope.paths) return [];
  const only =
    scope.paths.length === 1
      ? `Commit only ${scope.paths[0]}?`
      : listedMessage(`Commit only these ${scope.paths.length} files?`, scope.paths);
  const go = await ask({
    title: "Commit What You See",
    message: `${only}\n\n${scope.warning}.`,
    confirm: "Commit",
    warning: true,
  });
  return go ? scope.paths : null;
}

export interface CommitScope {
  label: string;
  hidden: number;
  paths: string[] | null;
  warning: string | null;
  /** Every staged file is filtered out: an empty path list would commit them all. */
  empty: boolean;
}

/** `visible` is the staged rows the list shows, when it said; the glob of `mask` is only
    a guess at them, and the list filters by far more (regex, content, status, switches). */
export function commitScope(
  staged: readonly FileEntry[],
  mask: string,
  visible: readonly string[] | null = null,
  filterCase: FilterCase = "ignore",
): CommitScope {
  // A set, not `includes`: staging two thousand files made this 4 million comparisons,
  // run on every read-back of the list (doc/12-risks.md, R-310).
  const seen = visible === null ? null : new Set(visible);
  const matches = seen === null ? compileMask(mask, filterCase) : (path: string) => seen.has(path);
  const shown = staged.filter((file) => matches(file.path));
  const hidden = staged.length - shown.length;

  if (hidden === 0) {
    return { label: `Commit ${staged.length}`, hidden: 0, paths: null, warning: null, empty: false };
  }
  return {
    label: `Commit ${shown.length} shown`,
    hidden,
    empty: shown.length === 0,
    paths: shown.map((file) => file.path),
    warning:
      hidden === 1
        ? "1 more changed file is hidden by the filter"
        : `${hidden} more changed files are hidden by the filter`,
  };
}
