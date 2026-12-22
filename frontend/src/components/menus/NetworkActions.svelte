<script lang="ts">
  import PullDialog from "./PullDialog.svelte";
  import PushDialog from "./PushDialog.svelte";
  import { eachAtMost, FETCH_ALL_LANES } from "$lib/fetch-all";
  import { deleteMergedBranches, fetchRemote, listRemotes, reportTiming, type Branch, type BranchMerge, type RepoId } from "$lib/ipc";
  import { deletedMergedText } from "$lib/merged-branches";
  import { networkDefaults, pushDryRun, saveNetworkDefaults, type PushOptions } from "$lib/ipc/network-dialogs";
  import {
    EMPTY_DEFAULTS,
    fetchOptionsOf,
    mergeDefaults,
    pullChoiceOf,
    pullOptionsOf,
    pushChoiceOf,
    pushOptionsOf,
    pushBranchesOf,
    pushTargetOf,
    type PullChoice,
    type PushChoice,
  } from "$lib/network-dialogs";
  import { pullFlow, pushFlow, runRemotePlan, type FlowUi } from "$lib/network-flow";
  import { noRemote, runGuarded, trackedRemote, type RunHost } from "$lib/network-runs";
  import type { BulkProgress } from "$lib/operations";
  import { fetchAllTargets } from "$lib/repo-list";
  import { measurer } from "$lib/timing";
  import { currentRemote, remotePlan, syncSteps, type SyncOrder } from "$lib/toolbar-prefs";
  import { FETCHED_DETACHED, NOTHING_PUSHABLE, nothingPushed, pullDoneText, pulledOutcome, syncDoneText } from "$lib/toolbar";
  import type { Pushed } from "$lib/ipc";
  import type { Pulled } from "$lib/ipc/network-dialogs";
  import { notices } from "$stores/notices.svelte";
  import { confirmation } from "$stores/confirm.svelte";
  import { errors } from "$stores/errors.svelte";
  import { network } from "$stores/network.svelte";
  import { networkApi, networkDialog } from "$stores/network-dialog.svelte";
  import { output } from "$stores/output.svelte";
  import { repoPulse } from "$stores/repo-pulse.svelte";
  import { repository } from "$stores/repository.svelte";
  import { successToast } from "$stores/success-toast.svelte";
  import { toolbar } from "$stores/toolbar.svelte";

  /** Fetch, Pull, Push and Sync from the toolbar, the palette, Repositories and Output, with
      the Pull and Push dialogs. App lends its refreshes and the footer's hooks note. */
  interface Props {
    /** The local branch HEAD is on. */
    tracked: Branch | undefined;
    afterMutation: () => Promise<void>;
    afterFetch: (worked: RepoId) => Promise<void>;
    afterRefChange: (worked: RepoId) => Promise<void>;
    pushNeedsDialog: () => boolean;
    /** Push To for HEAD: a detached HEAD with nothing else to push asks where it goes. */
    pushHeadTo: () => void;
    openedModule: (key: string) => Promise<{ repo: RepoId } | null>;
    announceHooks: (id: RepoId, stage: "push") => Promise<void>;
    hooksDone: () => void;
  }

  let {
    tracked,
    afterMutation,
    afterFetch,
    afterRefChange,
    pushNeedsDialog,
    pushHeadTo,
    openedModule,
    announceHooks,
    hooksDone,
  }: Props = $props();

  const measure = measurer((label, ms, detail) => void reportTiming(label, ms, detail));

  let bulk = $state.raw<BulkProgress | undefined>(undefined);
  /** Fetch All's progress, for the footer. */
  export function bulkProgress(): BulkProgress | undefined {
    return bulk;
  }

  const pullRemote = $derived(currentRemote(tracked?.upstream, network.remotes));
  /** Pull only fetches, Push sends what can go (F-710, `DETACHED_HINTS`). */
  const detached = $derived(repository.current?.head.kind === "detached");
  /** branch.<name>.pushRemote, else remote.pushDefault, as git itself pushes (D2). */
  const pushRemote = $derived(
    tracked?.pushRemote && network.remotes.includes(tracked.pushRemote) ? tracked.pushRemote : network.primary,
  );
  /** The remote Pull and Fetch use, for the toolbar's menus. */
  export function currentPullRemote(): string | null {
    return pullRemote;
  }

  const host: RunHost = {
    epoch: () => repository.epoch,
    report: (err, title) => errors.report(err, title),
    afterMutation: () => afterMutation(),
  };

  /** False when nothing was done: it failed, or only the Push dialog opened. */
  export async function run(kind: "fetch" | "pull" | "push"): Promise<boolean> {
    // One Pull everywhere: the remote HEAD tracks and the fast-forward setting (#26).
    if (kind === "pull") return pullNow();
    if (kind === "push" && !detached && pushNeedsDialog()) {
      await openPush();
      return false;
    }
    const id = repository.current?.repo;
    const root = repository.current?.root;
    const remote = kind === "fetch" ? pullRemote : pushRemote;
    if (!id || !root) return false;
    if (!remote) {
      errors.message(...noRemote(kind));
      return false;
    }
    let epoch: number | null;
    try {
      epoch = await runGuarded(host, `Could not ${kind}`, async () => {
        if (kind === "fetch") await network.fetch(id, remote);
        else {
          await announceHooks(id, "push");
          await pushWithDefaults(id, remote);
        }
      });
    } finally {
      hooksDone();
    }
    if (epoch === null) return false;
    if (kind === "fetch") repoPulse.fetched(root);
    if (repository.epoch === epoch) await (kind === "fetch" ? afterFetch(id) : afterRefChange(id));
    return true;
  }

  /** Pull as the toolbar's own choices say: which remotes to fetch first, whether to delete
      merged branches afterwards, and the fast-forward setting from Preferences (#26). Each
      step waits for the one before; the first failure stops the rest. */
  async function runRemoteSteps(steps: readonly ("pull" | "push")[], failure: string): Promise<boolean> {
    const id = repository.current?.repo;
    const root = repository.current?.root;
    if (!id || !root) return false;
    const headless = detached;
    let pushed: Pushed | null = null;
    const ran = await runGuarded(host, failure, async () => {
      const plan = remotePlan(steps, {
        remotes: network.remotes,
        pullRemote,
        pushRemote,
        scope: toolbar.prefs.pullScope,
        deleteMerged: toolbar.prefs.deleteMergedAfterPull,
        branch: tracked,
        detached: headless,
      });
      // Local changes kept where they are: the branch did not move, so neither does the rest.
      pushed = await runRemotePlan(id, plan, network, pullWithDefaults, async () => {
        deletedToast(await deleteMergedBranches(id));
      });
    });
    if (ran === null) return false;
    if (headless) successToast.show(steps.includes("push") ? syncDoneText(pushed) : FETCHED_DETACHED);
    if (steps.includes("pull")) repoPulse.fetched(root);
    await afterRefChange(id);
    return true;
  }

  const flowUi: FlowUi = {
    ask: (request) => confirmation.ask(request),
    report: (message, title) => typeof message === "string" ? errors.message(message, title) : errors.report(message, title),
  };

  /** What this repository remembers; a failed read means the plain defaults. */
  async function defaultsOf(id: RepoId) {
    return networkDefaults(id).catch((err) => {
      errors.report(err, "Could not read the remembered Pull and Push options");
      return EMPTY_DEFAULTS;
    });
  }

  /** `false`: nothing was pulled, so neither do the steps after it run. */
  async function pullWithDefaults(id: RepoId, remote: string): Promise<boolean> {
    const options = pullOptionsOf(pullChoiceOf(await defaultsOf(id)));
    return pulledToast(await pullFlow(networkApi, flowUi, id, remote, options));
  }

  /** Added to what the pull said: which branches went, and which only by force (F-949). */
  function deletedToast(deleted: BranchMerge[]) {
    const text = deletedMergedText(deleted);
    if (text !== null) successToast.show(successToast.text ? `${successToast.text}. ${text}` : text);
  }

  /** A gone upstream is the Errors window's warning, not a success (R-840). */
  function pulledToast(pulled: Pulled | null): boolean {
    const text = pulled === null ? null : pullDoneText(pulledOutcome(pulled));
    if (text !== null) successToast.show(text);
    return text !== null;
  }

  async function pushAndNotify(id: RepoId, options: PushOptions) {
    const result = await pushFlow(networkApi, flowUi, id, options);
    if (result === "complete") successToast.show("Push succeeded");
    if (result === "notesDeclined") successToast.show("Branch pushed. Notes were skipped.");
  }

  async function pushWithDefaults(id: RepoId, remote: string) {
    const head = tracked;
    if (!head) {
      // Detached: the backend sends what can go; with nothing, Push To asks for HEAD (F-710).
      const pushed = await network.push(id, remote, false);
      if (nothingPushed(pushed)) pushHeadTo();
      return;
    }
    const target = pushTargetOf(head, network.remotes, network.primary);
    const choice = pushChoiceOf(await defaultsOf(id), {
      remote,
      local: head.name,
      branch: target.remote === remote ? target.branch : head.name,
      hasUpstream: head.upstream !== null,
    });
    await pushAndNotify(id, pushOptionsOf(choice));
  }

  export async function openPull() {
    const id = repository.current?.repo;
    if (!id) return;
    if (!pullRemote) {
      errors.message(...noRemote("pull"));
      return;
    }
    const epoch = repository.epoch;
    const defaults = await defaultsOf(id);
    if (repository.epoch !== epoch) return;
    networkDialog.open = {
      kind: "pull",
      repo: id,
      remote: pullRemote,
      remotes: network.remotes,
      fastForward: tracked?.ahead === 0,
      defaults,
      detached,
    };
  }

  export async function openPush(): Promise<void> {
    const id = repository.current?.repo;
    const head = tracked;
    if (!id) return;
    // The Push dialog is about one branch; detached, Push sends what can go (F-710).
    if (detached) return void (await run("push"));
    if (!head) {
      errors.message("HEAD is not on a branch. Check out the branch you want to push.", "Could not push");
      return;
    }
    const epoch = repository.epoch;
    const defaults = await defaultsOf(id);
    if (repository.epoch !== epoch) return;
    const target = pushTargetOf(head, network.remotes, network.primary, defaults.pushRemote);
    if (!target.remote) {
      errors.message(...noRemote("push"));
      return;
    }
    networkDialog.open = {
      kind: "push",
      repo: id,
      remotes: network.remotes,
      remote: target.remote,
      branch: target.branch,
      local: head.name,
      ...pushBranchesOf(repository.current?.branches ?? []),
      defaults,
    };
  }

  /** The dialog is gone first, so the footer shows the run. */
  async function runPullDialog(action: "pull" | "fetch", remote: string, choice: PullChoice, remember: boolean) {
    const request = networkDialog.open;
    const root = repository.current?.root;
    if (request?.kind !== "pull" || !root) return;
    networkDialog.close();
    const id = request.repo;
    const epoch = await runGuarded(host, action === "pull" ? "Could not pull" : "Could not fetch", async () => {
      if (remember) await saveNetworkDefaults(id, mergeDefaults(request.defaults, { pull: choice }));
      if (action === "fetch") {
        await pullFlow(networkApi, flowUi, id, remote, { fetchOnly: fetchOptionsOf(choice) });
        successToast.show(request.detached ? FETCHED_DETACHED : "Fetch succeeded");
      } else {
        pulledToast(await pullFlow(networkApi, flowUi, id, remote, pullOptionsOf(choice)));
      }
    });
    if (epoch === null) return;
    repoPulse.fetched(root);
    if (repository.epoch !== epoch) return;
    await (action === "fetch" ? afterFetch(id) : afterRefChange(id));
  }

  /** The Push dialog's run: `options` is what goes, `choice` what Remember keeps. A dry run
      leaves the dialog open and shows git's answer in the output window. */
  async function runPushDialog(choice: PushChoice, options: PushOptions, remember: boolean) {
    const request = networkDialog.open;
    if (request?.kind !== "push") return;
    const id = request.repo;
    if (!choice.dryRun) networkDialog.close();
    let epoch: number | null;
    try {
      epoch = await runGuarded(host, choice.dryRun ? "Could not run the dry run" : "Could not push", async () => {
        if (!choice.dryRun && remember) await saveNetworkDefaults(id, mergeDefaults(request.defaults, { push: choice }));
        if (!choice.noVerify) await announceHooks(id, "push");
        if (choice.dryRun) {
          output.show(await network.run(id, "Pushing (dry run)", (onLine, credential) => pushDryRun(id, options, onLine, credential)));
          return;
        }
        await pushAndNotify(id, options);
      });
    } finally {
      hooksDone();
    }
    if (choice.dryRun || epoch === null || repository.epoch !== epoch) return;
    await afterRefChange(id);
  }

  /** Fetch from the Push dialog: the dialog stays and reads the branches afresh. */
  async function fetchForPush(remote: string): Promise<boolean> {
    const request = networkDialog.open;
    const root = repository.current?.root;
    if (request?.kind !== "push" || !root) return false;
    const epoch = await runGuarded(host, "Could not fetch", () => network.fetch(request.repo, remote));
    if (epoch === null) return false;
    repoPulse.fetched(root);
    if (repository.epoch === epoch) await afterFetch(request.repo);
    if (networkDialog.open === request) {
      networkDialog.open = { ...request, ...pushBranchesOf(repository.current?.branches ?? []) };
    }
    return true;
  }

  export function pullNow() {
    return runRemoteSteps(["pull"], "Could not pull");
  }

  /** Sync ▸ an order: runs it, and the Sync button runs it from then on (#27). */
  export function syncNow(order: SyncOrder = toolbar.prefs.syncOrder) {
    if (order !== toolbar.prefs.syncOrder) void toolbar.set("syncOrder", order);
    return runRemoteSteps(syncSteps(order), "Could not sync");
  }

  /** One failure does not stop the other remotes. */
  export async function fetchRemotes(names: readonly string[]) {
    const id = repository.current?.repo;
    const root = repository.current?.root;
    if (!id || !root) return;
    const upstream = pullRemote;
    for (const remote of names) {
      try {
        await network.fetch(id, remote);
        if (remote === upstream) repoPulse.fetched(root);
      } catch (err) {
        errors.report(err, `Could not fetch ${remote}`);
      }
    }
    await afterFetch(id);
  }

  /** One failure must not stop the rest: the point of Fetch All is not doing it by hand. */
  export async function fetchAll(marked: readonly string[]) {
    const targets = fetchAllTargets(marked, repository.openRepos);
    if (targets.length === 0) return;

    const watch = measure("fetch-all");
    let failed = 0;
    let done = 0;
    bulk = { label: "Fetching", done: 0, total: targets.length };

    await eachAtMost(targets, FETCH_ALL_LANES, async (entry) => {
      try {
        const remote = await trackedRemote(entry.repo);
        if (remote) {
          await fetchRemote(entry.repo, remote, () => {});
          repoPulse.fetched(entry.root);
        }
      } catch (err) {
        failed += 1;
        errors.report(err, "Could not fetch");
      }
      done += 1;
      bulk = { label: "Fetching", done, total: targets.length, failed };
    });

    bulk = undefined;
    watch.stop(`${targets.length} repositories, ${failed} failed`);
    await repository.refreshList();
    // The panels reload only when they show one of those fetched, and keep their selection.
    const shown = repository.current?.repo;
    if (shown && targets.some((entry) => entry.repo === shown)) await afterFetch(shown);
  }

  /** Pull or push the row's repository without bringing it to the front. */
  export async function syncListed(
    target:
      | { kind: "repository"; root: string; overview: { repo: RepoId } | null }
      | { kind: "submodule"; row: { key: string } },
    kind: "pull" | "push",
  ) {
    const overview = target.kind === "repository" ? target.overview : null;
    if (overview !== null && repository.current?.repo.valueOf() === overview.repo.valueOf()) {
      await run(kind);
      return;
    }
    const id =
      target.kind === "repository"
        ? (target.overview?.repo ?? null)
        : ((await openedModule(target.row.key))?.repo ?? null);
    if (id === null) return;
    // As the toolbar does for the one on screen: pull from the tracked remote, push to
    // origin (a fork's upstream is rarely writable).
    const remote =
      kind === "pull"
        ? await trackedRemote(id)
        : currentRemote(null, await listRemotes(id).catch(() => [] as string[]));
    if (!remote) {
      errors.message(...noRemote(kind));
      return;
    }
    try {
      if (kind === "pull") {
        await network.pull(id, remote);
        if (target.kind === "repository") repoPulse.fetched(target.root);
      } else {
        // A submodule is detached by design: Push sent what could go, or nothing (F-710).
        const pushed = await network.push(id, remote, false);
        if (nothingPushed(pushed)) notices.inform("Nothing to push", NOTHING_PUSHABLE);
      }
    } catch (err) {
      errors.report(err, `Could not ${kind}`);
    }
    await repository.refreshList();
    if (target.kind === "repository") repoPulse.changed(target.root);
  }
</script>

{#if networkDialog.open?.kind === "pull"}
  <PullDialog request={networkDialog.open} onrun={runPullDialog} onclose={() => networkDialog.close()} />
{:else if networkDialog.open?.kind === "push"}
  <PushDialog
    request={networkDialog.open}
    onpush={runPushDialog}
    onfetch={fetchForPush}
    onclose={() => networkDialog.close()}
  />
{/if}
