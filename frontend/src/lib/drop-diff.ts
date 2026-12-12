import type { DragPayload } from "$lib/drop-target";
import { isAncestor } from "$lib/ipc/ref-ops";
import type { PaletteCommand } from "$lib/palette";
import { commit } from "$stores/commit.svelte";
import { compareView } from "$stores/compare-view.svelte";
import { errors } from "$stores/errors.svelte";
import { graph } from "$stores/graph.svelte";
import { layout, setWindowLayout } from "$stores/layout.svelte";
import { refs } from "$stores/refs.svelte";
import { repository } from "$stores/repository.svelte";

let requested = 0;

export async function showDropDiff(
  source: string,
  target: string,
  reloadGraph: () => Promise<void>,
  ends: readonly DragPayload[] = [],
): Promise<void> {
  const repo = repository.current?.repo;
  if (!repo || source === target) return;
  const request = ++requested;
  const epoch = repository.epoch;
  const selected = commit.oid;
  const stale = () => request !== requested || epoch !== repository.epoch || selected !== commit.oid;
  try {
    const reverse = await isAncestor(repo, target, source);
    if (stale()) return;
    const [from, to] = reverse ? [target, source] : [source, target];
    const hidden = ends.flatMap(({ kind, id }) => {
      if (kind === "commit" || kind === "step") return [];
      const key = `${kind === "branch" ? "local" : kind}:${id}`;
      return refs.visible.has(key) ? [] : [key];
    });
    if (hidden.length) {
      refs.set(new Set([...refs.visible, ...hidden]));
      await reloadGraph();
      if (stale()) return;
    }
    if (layout.arrangement.files === "worktree") setWindowLayout("log");
    if (!layout.visible("files")) layout.togglePanel("files");
    if (commit.oid === to) commit.showDetails();
    else void commit.select(repo, to);
    graph.requestReveal(to);
    await compareView.show(repo, from, to);
  } catch (err) {
    errors.report(err, "Could not compare the commits");
  }
}

export function diffSelectedCommand(reloadGraph: () => Promise<void>): PaletteCommand {
  const source = commit.otherOid;
  const target = commit.oid;
  return {
    id: "diff-selected-commits",
    title: "Diff Selected Commits",
    synonyms: ["Compare Selected Commits"],
    unavailable: source && target ? undefined : "Select two commits in the graph",
    run: () => {
      if (source && target) return showDropDiff(source, target, reloadGraph);
    },
  };
}
