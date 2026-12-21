<script lang="ts">
  import { untrack } from "svelte";
  import FileList from "$components/file-list/FileList.svelte";
  import { ContentSearch } from "$lib/content-search.svelte";
  import { withUnchanged } from "$lib/file-switches";
  import { emptyText, filesPanelList, mergedSide, mergeIndex, pairMemo, stagedShown } from "$lib/files-panel";
  import type { FileView } from "$lib/file-view";
  import type { FileEntry } from "$lib/ipc";
  import { commit } from "$stores/commit.svelte";
  import { commitTree } from "$stores/commit-tree.svelte";
  import { compareView } from "$stores/compare-view.svelte";
  import { diff } from "$stores/diff.svelte";
  import { errors } from "$stores/errors.svelte";
  import { FileTotalStore } from "$stores/file-total.svelte";
  import { filesView } from "$stores/files-view.svelte";
  import { layout } from "$stores/layout.svelte";
  import { repository } from "$stores/repository.svelte";
  import { stashView } from "$stores/stash-view.svelte";
  import { worktree } from "$stores/worktree.svelte";

  /** Two lists in one place: the working tree while nothing is selected, and the files a
      selected commit changed. They share the panel but almost nothing else. */
  interface Props {
    /** False while no repository is open: the list has nothing behind it at all. */
    view: import("$lib/repo-phase").PanelView;
    /** This panel holds the keyboard (issue 15). */
    activePanel: boolean;
    onWorkingTree: boolean;
    onviewchange: (next: FileView) => void;
    onopenworktree: (path: string) => void;
    onopenstaged: (path: string) => void;
    onopencommit: (path: string) => void;
    /** A stash file names which of the three parts it came from. */
    onopenstash: (part: "worktree" | "index" | "untracked", path: string) => void;
    /** A file of the comparison (Compare with HEAD / with Selected Commit). */
    onopencompare: (path: string) => void;
    onopenwindow: (path: string) => void;
    /** Double-click or Enter on a Working Tree row: Unstaged or Staged, whatever Diff shows. */
    onopenrow: (path: string, side: "worktree" | "index", doubleClick: boolean) => void;
    /** Double-click or Enter on a row of a past commit. */
    onopenpast: (path: string) => void;
    onmask: (mask: string) => void;
    /** The staged files the working-tree list shows once filtered. */
    onshownstaged?: (paths: string[] | null) => void;
    onmarked: (paths: string[], bySection: Record<string, string[]>) => void;
    oncontext: (path: string, event: MouseEvent, section?: string, rows?: readonly FileEntry[]) => void;
    /** The rows of the list on screen, for the panel header. */
    oncount?: (count: number | undefined) => void;
  }

  let {
    view,
    activePanel,
    onWorkingTree,
    onviewchange,
    onopenworktree,
    onopenstaged,
    onopencommit,
    onopenstash,
    onopencompare,
    onopenwindow,
    onopenrow,
    onopenpast,
    onmask,
    onshownstaged,
    onmarked,
    oncontext,
    oncount,
  }: Props = $props();


  const fractions = $derived(layout.fractions);
  const historyTotal = new FileTotalStore();
  const indexTotal = new FileTotalStore();
  const contents = new ContentSearch(() => repository.current?.repo ?? null);
  $effect(() => {
    void worktree.contentEpoch;
    untrack(() => contents.refresh());
  });

  let commitMask = $state("");
  const commitSearch = $derived(!filesView.commit.unchanged && commitMask.trim() !== "");
  const wholeTree = $derived(filesView.commit.unchanged || commitSearch);

  /** A commit's whole tree is read only while its Unchanged switch or a filter asks for it. */
  $effect(() => {
    const id = repository.current?.repo;
    const oid = commit.oid;
    if (wholeTree && id && oid) void commitTree.load(id, oid);
  });

  $effect(() => errors.report(commitTree.error, "Could not list the unchanged files of the commit"));

  const commitList = $derived(
    withUnchanged(
      commit.files,
      wholeTree && commitTree.oid === commit.oid ? commitTree.paths : null,
    ),
  );

  const history = $derived(
    filesPanelList({
      content: view === "content",
      stash: stashView.contents,
      compare: compareView.showing(commit.oid) ? compareView.files : null,
      onWorkingTree: false,
      worktree: worktree.total,
      commit: commitSearch ? commit.files.length : commitList.length,
    }),
  );

  const showTree = $derived(onWorkingTree && (layout.arrangement.files === "worktree" || history.kind === "commit"));
  $effect(() => oncount?.(showTree ? worktree.total : history.count));

  $effect(() => {
    const repo = repository.current?.repo;
    void [worktree.staged, worktree.unstaged];
    if (repo && worktree.loaded) untrack(() => void indexTotal.read(repo, null));
  });

  /** The revision the list is of, for "N files hidden"; the index is read again whenever the
      working tree's lists are. */
  $effect(() => {
    const repo = repository.current?.repo;
    const kind = history.kind;
    const rev =
      kind === "commit"
        ? commit.oid
        : kind === "stash"
          ? (stashView.contents?.worktreeRev ?? null)
          : kind === "compare"
            ? compareView.to
            : null;
    untrack(() => {
      if (repo === undefined || kind === "none" || rev === null) historyTotal.clear();
      else void historyTotal.read(repo, rev);
    });
  });

  let mask = $state("");
  $effect(() => {
    if (history.kind !== "commit") commitMask = "";
  });
  const everyFile = $derived(
    !filesView.current.unchanged && mask.trim() !== "",
  );
  $effect(() => {
    const on = everyFile;
    const id = repository.current?.repo ?? null;
    untrack(() => void worktree.searchEveryFile(on, id));
  });
  $effect(() => () => void worktree.searchEveryFile(false, null));
  /** What the search found is listed with the changes, never counted or staged as one. */
  const withFound = pairMemo((found: FileEntry[], unstaged: FileEntry[]) => [...unstaged, ...found]);
  const unstagedRows = $derived(
    worktree.found.length > 0 ? withFound(worktree.found, worktree.unstaged) : worktree.unstaged,
  );
  const mergedRows = pairMemo(mergeIndex);

  /** Unstaged and Staged, or one list of both while the index is not shown apart (#32). */
  const separate = $derived(filesView.current.separateIndex);
  const merged = $derived(separate ? [] : mergedRows(unstagedRows, worktree.staged));


  /** Three different nothings, and the panel used to say the same thing for all of them. */
  const nothing = $derived(
    view !== "content"
      ? ""
      : commit.oid === null
        ? "Select a commit to see the files it changed."
        : emptyText({ settled: !commit.loading, failed: commit.error !== null }, "This commit changed no files."),
  );
</script>

<div class="files" hidden={showTree}>
  {#if history.kind === "none"}
    <FileList sections={[{ files: [] }]} empty={nothing} disabled visible={!showTree} activePanel={activePanel && !showTree} />
  {:else if history.kind === "stash" && stashView.contents}
    {const parts = $derived(stashView.contents)}
    <FileList
      visible={!showTree}
      activePanel={activePanel && !showTree}
      revisionFiles={historyTotal.value}
      context="stash"
      view={filesView.commit}
      onview={(next) => filesView.setCommit(next)}
      sections={[
        {
          title: "Working tree",
          files: parts.worktree,
          selected: diff.pathFor(stashView.spec("worktree")),
          onselect: (path) => onopenstash("worktree", path),
        },
        {
          title: "Index",
          side: "index",
          files: parts.index,
          selected: diff.pathFor(stashView.spec("index")),
          onselect: (path) => onopenstash("index", path),
        },
        {
          title: "Untracked",
          files: parts.untracked,
          selected: diff.pathFor(stashView.spec("untracked")),
          onselect: (path) => onopenstash("untracked", path),
        },
      ]}
      empty="This stash is empty."
      selected={diff.path}
      onopen={onopenwindow}
      {onmarked}
    />
  {:else if history.kind === "compare"}
    <FileList
      visible={!showTree}
      activePanel={activePanel && !showTree}
      revisionFiles={historyTotal.value}
      context="compare"
      view={filesView.commit}
      onview={(next) => filesView.setCommit(next)}
      sections={[
        {
          title: `From ${compareView.from?.slice(0, 7)} to ${compareView.to?.slice(0, 7)}`,
          files: compareView.files,
          onselect: onopencompare,
        },
      ]}
      empty={emptyText(
        { settled: !compareView.loading, failed: compareView.error !== null },
        "Both commits have the same files.",
      )}
      selected={diff.path}
      onopen={onopenwindow}
      {onmarked}
    />
  {:else}
    <FileList
      visible={!showTree}
      activePanel={activePanel && !showTree}
      revisionFiles={historyTotal.value}
      context="commit"
      view={filesView.commit}
      onview={(next) => filesView.setCommit(next)}
      sections={[{ files: commitList }]}
      empty={nothing}
      selected={diff.path}
      onselect={onopencommit}
      onopen={(path) => onopenpast(path)}
      unchanged={commitSearch}
      onmask={(text) => {
        commitMask = text;
        onmask(text);
      }}
      {onmarked}
      {oncontext}
    />
  {/if}
</div>
<div class="files" hidden={!showTree}>
    <FileList
      visible={showTree}
      activePanel={activePanel && showTree}
      revisionFiles={indexTotal.value}
      view={filesView.current}
      onview={onviewchange}
      {contents}
      split={fractions.filesSplit}
      onsplit={(delta) => layout.nudge("filesSplit", delta)}
      onsplitreset={() => layout.resetOne("filesSplit")}
      sections={separate
        ? [
            {
              title: "Unstaged",
              files: unstagedRows,
              selected: diff.pathFor({ kind: "workTreeVsIndex" }),
              onselect: onopenworktree,
            },
            {
              title: "Staged",
              side: "index",
              files: worktree.staged,
              hideWhenEmpty: true,
              selected: diff.pathFor({ kind: "indexVsHead" }),
              onselect: onopenstaged,
            },
          ]
        : [
            {
              files: merged,
              selected: diff.pathFor({ kind: "workTreeVsIndex" }) ?? diff.pathFor({ kind: "indexVsHead" }),
              onselect: (path: string) =>
                mergedSide(path, unstagedRows) === "worktree" ? onopenworktree(path) : onopenstaged(path),
            },
          ]}
      empty={emptyText(
        { settled: worktree.loaded, failed: worktree.error !== null },
        "The working tree is clean.",
      )}
      selected={diff.path}
      onopen={(path, side, doubleClick) =>
        onopenrow(path, separate ? (side === "index" ? "index" : "worktree") : mergedSide(path, unstagedRows), doubleClick)}
      unchanged={everyFile}
      onmask={(text) => {
        mask = text;
        onmask(text);
      }}
      onshown={(shown) => onshownstaged?.(shown && stagedShown(shown, separate, worktree.staged))}
      {onmarked}
      {oncontext}
    />
</div>

<style>
  .files[hidden] {
    display: none;
  }
  .files {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
</style>
