<script lang="ts">
  import { open as openFolderDialog } from "@tauri-apps/plugin-dialog";
  import AddWorktreeDialog from "$components/repo-tree/AddWorktreeDialog.svelte";
  import RemoveWorktreeDialog from "$components/repo-tree/RemoveWorktreeDialog.svelte";
  import { openInTerminal, popupContextMenu, type WorktreeBranch, type WorktreeEntry } from "$lib/ipc";
  import { desktopBlock } from "$lib/ipc/repo-rows";
  import { openOnDesktop } from "$lib/ipc/file-menus";
  import { copyText } from "$lib/clipboard";
  import { MenuTarget } from "$lib/menu-target";
  import { optional } from "$lib/names";
  import type { AddOrigin } from "$lib/worktree-add";
  import {
    moveTarget,
    moveTargetProblem,
    parseWorktreeCommand,
    worktreeHeaderMenu,
    worktreeMenu,
  } from "$lib/worktree-menu";
  import { prunable } from "$lib/worktree-list";
  import { removeWorktree, type RemovalHost } from "$lib/worktree-removal";
  import { commit } from "$stores/commit.svelte";
  import { confirmation } from "$stores/confirm.svelte";
  import { desktop } from "$stores/desktop.svelte";
  import { errors } from "$stores/errors.svelte";
  import { network } from "$stores/network.svelte";
  import { prompt } from "$stores/prompt.svelte";
  import { repository } from "$stores/repository.svelte";
  import { safety } from "$stores/safety.svelte";
  import { settings } from "$stores/settings.svelte";
  import { worktrees } from "$stores/worktrees.svelte";

  /** The Worktrees panel's menu, header buttons and palette entries, with the Add and Remove
      dialogs (R-184). App lends opening a row in the panels and the clipboard. */
  interface Props {
    openRow: (entry: WorktreeEntry) => Promise<void>;
    /** Whether the graph has the focus: Add then starts at its selected commit. */
    graphFocused: boolean;
  }

  let { openRow, graphFocused }: Props = $props();

  let addOpen = $state(false);
  let addRemote = $state(false);
  let addOrigin = $state<AddOrigin>({ kind: "current" });
  let removal = $state.raw<{ entry: WorktreeEntry } | null>(null);
  const menu = new MenuTarget<WorktreeEntry>(() => repository.epoch);

  $effect(() =>
    repository.onLeave(() => {
      removal = null;
      addOpen = false;
    }),
  );

  const host: RemovalHost = {
    remove: (path, force) => worktrees.remove(path, force),
    fail: (error, title) => errors.report(error, title),
    refreshSafety: () => safety.refresh(),
    listed: (path) => worktrees.entries.some((entry) => entry.path === path),
    leftover: (path) => worktrees.leftover(path),
    deleteLeftover: (path) => worktrees.deleteLeftover(path),
    ask: (request) => confirmation.ask(request),
  };

  /** The dialog reads what is uncommitted itself and asks separately for --force (R-184). */
  export function remove(entry: WorktreeEntry) {
    removal = { entry };
  }

  async function confirmRemoval(force: boolean) {
    const entry = removal?.entry;
    removal = null;
    if (entry) await removeWorktree(entry, force, host);
  }

  export async function pruneAll() {
    const stale = prunable(worktrees.entries);
    if (stale.length === 0) return;
    const confirmed = await confirmation.ask({
      title: "Prune Obsolete Worktrees",
      message:
        `Forget ${stale.length === 1 ? "this missing worktree" : `these ${stale.length} missing worktrees`}? ` +
        "Only Git's registration is removed; nothing on disk is touched. Locked ones are kept.",
      confirm: "Prune",
      items: stale.map((entry) => `${entry.name} — ${entry.path}`),
    });
    if (!confirmed) return;
    await worktrees.prune().catch((err) => errors.report(err, "Could not prune worktrees"));
  }

  export async function prune(entry: WorktreeEntry) {
    const confirmed = await confirmation.ask({
      title: "Prune Worktree",
      message:
        `Forget the worktree ${entry.name} at ${entry.path}? ` +
        "Only Git's registration of it is removed; nothing on disk is touched.",
      confirm: "Prune",
    });
    if (!confirmed) return;
    await worktrees.pruneOne(entry.path).catch((err) => errors.report(err, "Could not prune the worktree"));
  }

  /** Repair cannot guess where a folder went: the new place is asked for first. */
  export async function repair(entry: WorktreeEntry) {
    const owner = repository.current;
    if (!owner) return;
    const blocked = await desktopBlock(owner.root);
    const title = `Locate the folder of worktree ${entry.name}`;
    const picked = blocked
      ? await prompt.ask({ title, label: "Absolute folder on the SSH host", value: entry.path, confirm: "Repair",
          validate: (path) => path.trim().startsWith("/") ? null : "Enter an absolute path on the SSH host" })
      : await openFolderDialog({ directory: true, title });
    if (repository.current?.repo !== owner.repo) return;
    if (typeof picked !== "string") return;
    await worktrees
      .repair(picked.replace(/\\/g, "/"))
      .catch((err) => errors.report(err, "Could not repair the worktree"));
  }

  /** A commit selected in the graph is the start; a menu on a branch or commit says its own. */
  export async function openAdd(origin?: AddOrigin) {
    const owner = repository.current;
    if (!owner) return;
    const blocked = await desktopBlock(owner.root);
    if (repository.current?.repo !== owner.repo) return;
    addRemote = blocked !== null;
    addOrigin = origin ?? (graphFocused && commit.oid ? { kind: "commit", oid: commit.oid } : { kind: "current" });
    addOpen = true;
  }

  async function addFrom(request: { path: string; branch: WorktreeBranch; open: boolean }) {
    addOpen = false;
    try {
      await worktrees.add(request.path, request.branch);
    } catch (err) {
      errors.report(err, "Could not add the worktree");
      return;
    }
    if (!request.open) return;
    const added = worktrees.entries.find((entry) => addRemote
      ? entry.path === request.path
      : entry.path.toLowerCase() === request.path.toLowerCase());
    if (added) await openRow(added);
  }

  export async function context(entry: WorktreeEntry, x: number, y: number) {
    const keep = menu.ask();
    const blocked = await desktopBlock(repository.current?.root ?? entry.path);
    if (keep(entry)) await popupContextMenu(worktreeMenu(entry, desktop.info.fileManager, blocked), x, y).catch(() => {});
  }

  /** Git keeps the reason; an empty one locks without it. */
  async function lock(entry: WorktreeEntry) {
    const reason = await prompt.ask({
      title: "Lock Worktree",
      label: "Reason (optional)",
      confirm: "Lock",
      validate: optional,
    });
    if (reason === null) return;
    await worktrees
      .lock(entry.path, reason === "" ? null : reason)
      .catch((err) => errors.report(err, "Could not lock the worktree"));
  }

  async function move(entry: WorktreeEntry) {
    const typed = await prompt.ask({
      title: "Move Worktree",
      label: "New folder",
      value: entry.path,
      confirm: "Move",
      validate: (value) => moveTargetProblem(value, entry.path),
    });
    if (typed === null) return;
    await worktrees
      .move(entry.path, moveTarget(typed))
      .catch((err) => errors.report(err, "Could not move the worktree"));
  }

  /** Under the "⋯" button of a narrow header; the choice comes back as a palette command. */
  export async function headerMenu(button: HTMLElement) {
    const at = button.getBoundingClientRect();
    await popupContextMenu(worktreeHeaderMenu(worktrees.entries), at.left, at.bottom).catch(() => {});
  }

  /** Returns true when the id belonged to a Worktrees row's menu and was handled here. */
  export function run(id: string): boolean {
    const entry = menu.value;
    const command = parseWorktreeCommand(id);
    if (!entry || !command) return false;
    const failed = (what: string) => (err: unknown) => errors.report(err, `Could not ${what} the worktree`);
    switch (command) {
      case "open":
        void openRow(entry);
        break;
      case "copy":
        void copyText(entry.path);
        break;
      case "remove":
        remove(entry);
        break;
      case "prune":
        void prune(entry);
        break;
      case "repair":
        void repair(entry);
        break;
      case "lock":
        void lock(entry);
        break;
      case "unlock":
        void worktrees.unlock(entry.path).catch(failed("unlock"));
        break;
      case "move":
        void move(entry);
        break;
      case "folder":
        void openOnDesktop(entry.path).catch((err) => errors.report(err, "Could not open the folder"));
        break;
      case "terminal":
        void openInTerminal(entry.path, settings.current.terminal).catch((err) =>
          errors.report(err, "Could not open a terminal"),
        );
        break;
    }
    return true;
  }
</script>

{#if addOpen && repository.current}
  {const repo = $derived(repository.current)}
  <AddWorktreeDialog
    repo={repo.repo}
    root={addRemote ? worktrees.entries.find((entry) => entry.isCurrent)?.path ?? "" : repo.root}
    ssh={addRemote}
    branches={repo.branches}
    remotes={network.remotes}
    tags={repo.tags}
    worktrees={worktrees.entries}
    origin={addOrigin}
    onbrowse={async () => {
      const picked = await openFolderDialog({ directory: true, title: "Folder for the new worktree" });
      return typeof picked === "string" ? picked : null;
    }}
    onadd={(request) => void addFrom(request)}
    onclose={() => (addOpen = false)}
  />
{/if}

{#if removal}
  <RemoveWorktreeDialog
    entry={removal.entry}
    onremove={(force) => void confirmRemoval(force)}
    onclose={() => (removal = null)}
  />
{/if}
