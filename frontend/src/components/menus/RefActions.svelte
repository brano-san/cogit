<script lang="ts">
  import ConfirmDialog from "$components/common/ConfirmDialog.svelte";
  import AddTagDialog from "./AddTagDialog.svelte";
  import ApplyStashDialog from "./ApplyStashDialog.svelte";
  import AutostashDialog from "./AutostashDialog.svelte";
  import CheckoutDialog from "./CheckoutDialog.svelte";
  import EditAuthorDialog from "./EditAuthorDialog.svelte";
  import EditMessageDialog from "./EditMessageDialog.svelte";
  import PushToDialog from "./PushToDialog.svelte";
  import ResetDialog from "./ResetDialog.svelte";
  import SetUpstreamDialog from "./SetUpstreamDialog.svelte";
  import BranchReflogDialog from "./BranchReflogDialog.svelte";
  import {
    CogitError,
    cherryPick,
    commitDetails,
    createBranch,
    createTag,
    deleteBranch,
    deleteRemoteBranch,
    deleteRemoteTag,
    deleteTag,
    interactiveRebase,
    isPublished,
    mergeInto,
    fixupInto,
    popupContextMenu,
    protectingRefs,
    splitCommitBlocked,
    rebaseOnto,
    rebaseTodo,
    renameBranch,
    revertCommits,
    setUpstream,
    restoreBranch,
    type ReflogEntry,
    type Branch,
    type CommitDetails,
    type ContextItem,
    type RepoId,
    type Tag,
  } from "$lib/ipc";
  import {
    editAuthor,
    isAncestor,
    pushTo,
    renameStash,
    renameTag,
    resetTo,
    setNote,
    tagMessage,
    tagNameProblem,
    type ResetMode,
  } from "$lib/ipc/ref-ops";
  import { shortOid, type RefLabel } from "$lib/format";
  import type { RefNode } from "$lib/ref-nodes";
  import { choosesRemote, menuPush, pushUpTo, remoteCopy, splitUpstream, type PushSource } from "$lib/push-to";
  import {
    REF_MENU_PREFIX,
    branchesBranchMenu,
    branchesOtherRefMenu,
    branchesStashMenu,
    branchesTagMenu,
    commitFacts,
    graphCommitMenu,
    graphRefMenu,
    labelTarget,
    workingTreeMenu,
    type CommitFacts,
    type RefTarget,
  } from "$lib/ref-menus";
  import { bisectCommitMenu } from "$lib/bisect";
  import { withTools } from "$lib/user-commands";
  import { userTools } from "$stores/user-tools.svelte";
  import {
    checkoutOffer,
    checkoutRequest,
    nodeTarget,
    type CheckoutPick,
    type CheckoutPlace,
    type CheckoutRequest,
    type NodeTarget,
  } from "$lib/ref-checkout";
  import { worktreeMarks } from "$lib/worktree-list";
  import type { AddOrigin } from "$lib/worktree-add";
  import { publishedOrAssume, publishedRewriteWarning } from "$lib/published";
  import { resetChoice } from "$lib/reset-modes";
  import { baseBefore, fullMessage, modifyPlan, rewordPlan, squashPlan } from "$lib/rewrite-plans";
  import { tagNameHint, tagPushRemote, tagRequest } from "$lib/tag-dialog";
  import { signedIn } from "$stores/sign-in.svelte";
  import { successToast } from "$stores/success-toast.svelte";
  import { branchRevision, headPushSource } from "$lib/toolbar";
  import { branchNameProblem, textProblem } from "$lib/names";
  import { notedCommitsStore } from "$stores/noted-commits.svelte";
  import { commit } from "$stores/commit.svelte";
  import { prefetcher } from "$lib/prefetch";
  import { compareView } from "$stores/compare-view.svelte";
  import { confirmation } from "$stores/confirm.svelte";
  import { autostashDialog } from "$stores/autostash-dialog.svelte";
  import { errors } from "$stores/errors.svelte";
  import { patches } from "$stores/patches.svelte";
  import { graph } from "$stores/graph.svelte";
  import { network } from "$stores/network.svelte";
  import { notices } from "$stores/notices.svelte";
  import { prompt } from "$stores/prompt.svelte";
  import { refDialogs } from "$stores/ref-dialogs.svelte";
  import { commitBox } from "$stores/commit-box.svelte";
  import { runWorkingTreeAction } from "$lib/working-tree-actions";
  import { refs } from "$stores/refs.svelte";
  import { repository } from "$stores/repository.svelte";
  import { MenuTarget } from "$lib/menu-target";
  import { stoppedHalfWay } from "$lib/repo-state";
  import { askMerge, squashQuestion } from "$lib/merge-choice";
  import { settings } from "$stores/settings.svelte";
  import { stashView } from "$stores/stash-view.svelte";
  import { stashTarget } from "$lib/stash-target";
  import { openReview } from "$lib/review-open";
  import { stashes } from "$stores/stashes.svelte";
  import { worktree } from "$stores/worktree.svelte";
  import { worktrees } from "$stores/worktrees.svelte";

  /** The graph and Branches context menus (#33–#35, #37–#39) and their dialogs (#6,
      #28, Reset Advanced…). App keeps only the wiring: it hands over the right-click and
      the chosen item id, and lends the flows it already owns. */
  interface Props {
    afterRefChange: (worked: RepoId) => Promise<void>;
    afterMutation: () => Promise<void>;
    /** App's write to the working tree: it names the paths, so the open diff is read again. */
    mutate: (step: (repo: RepoId) => Promise<unknown>, paths: string[], readsBack: boolean, repo?: RepoId) => Promise<boolean>;
    reloadGraph: () => Promise<void>;
    /** App's checkout: it knows about worktrees holding the branch and about autostash. */
    checkOut: (request: CheckoutRequest) => Promise<void>;
    /** Open App's dialogs for the selected commit. */
    openSplit: () => Promise<void>;
    openSplitCommit: (oid: string) => Promise<void>;
    openRebase: () => Promise<void>;
    /** App's Add Worktree dialog, started from this commit or branch. */
    openAddWorktree: (origin: AddOrigin) => void;
    desktopBlock: string | null;
    rollbackTree: () => Promise<void>;
  }

  let {
    afterRefChange,
    afterMutation,
    mutate,
    reloadGraph,
    checkOut,
    openSplit,
    openSplitCommit,
    openRebase,
    openAddWorktree,
    desktopBlock,
    rollbackTree,
  }: Props = $props();

  interface Target {
    oid: string | null;
    details: CommitDetails | null;
    facts: CommitFacts;
    ref: RefTarget | null;
    branch: Branch | null;
    tag: Tag | null;
    stash: { index: number; oid: string; message: string } | null;
    node: RefNode | null;
    /** What the graph had selected when the menu opened. */
    selected: string | null;
  }

  const NO_COMMIT: CommitFacts = {
    isHeadCommit: false,
    detachedHere: false,
    onHead: false,
    published: false,
    parents: 0,
    upstream: null,
    hasRemote: false,
  };

  const menu = new MenuTarget<Target>(() => repository.epoch);

  function repoId(): RepoId | null {
    return repository.current?.repo ?? null;
  }

  type Loaded = { details: CommitDetails; facts: CommitFacts };
  const loadedFacts = prefetcher<Loaded>();

  function factsKey(id: RepoId, oid: string, withPublished: boolean): string {
    return `${id.valueOf()}|${oid}|${withPublished}|${network.remotes.length}`;
  }

  function factsReady(id: RepoId, oid: string, withPublished: boolean): Loaded | undefined {
    const scope = repository.current;
    return scope ? loadedFacts.peek(scope, factsKey(id, oid, withPublished)) : undefined;
  }

  function factsOf(id: RepoId, oid: string, withPublished: boolean): Promise<Loaded> {
    const scope = repository.current;
    const load = () => loadFacts(id, oid, withPublished);
    return scope ? loadedFacts.get(scope, factsKey(id, oid, withPublished), load) : load();
  }

  $effect(() => {
    const id = repoId();
    const oid = commit.oid;
    if (id && oid) void factsOf(id, oid, true).catch(() => {});
  });

  let hovered: ReturnType<typeof setTimeout> | undefined;
  $effect(() => () => clearTimeout(hovered));

  /** `id` is the repository `oid` was read from; asked only while it is still the one open. */
  export function prefetch(id: RepoId, oid: string | null | undefined, ondetails?: (details: CommitDetails) => void) {
    clearTimeout(hovered);
    if (!oid || id !== repoId()) return;
    hovered = setTimeout(() => {
      if (id === repoId()) {
        void factsOf(id, oid, true).then(({ details }) => ondetails?.(details)).catch(() => {});
      }
    }, 80);
  }

  export function prefetchNode(node: RefNode) {
    const summary = repository.current;
    if (!summary || !claims(node) || node.kind === "other") return;
    const found = nodeTarget(node, summary.tags);
    prefetch(summary.repo, found ? found.oid : node.oid);
  }

  async function loadFacts(id: RepoId, oid: string, withPublished: boolean): Promise<Loaded> {
    const [details, onHead, published, protectedBy, splitBlocked] = await Promise.all([
      commitDetails(id, oid),
      isAncestor(id, oid, "HEAD").catch(() => false),
      withPublished ? publishedOrAssume(isPublished(id, oid)) : Promise.resolve(false),
      withPublished ? protectingRefs(id, oid).catch(() => [] as string[]) : Promise.resolve([] as string[]),
      withPublished ? splitCommitBlocked(id, oid).catch(() => "could not check the commit") : null,
    ]);
    const summary = repository.current;
    const facts = commitFacts({
      oid,
      parents: details.parents.length,
      head: summary?.head,
      branches: summary?.branches ?? [],
      onHead,
      published,
      hasRemote: network.remotes.length > 0,
      protectedBy,
    });
    const busy = summary?.state.kind;
    const midOperation = busy !== undefined && !["clean", "detachedHead", "empty", "bare"].includes(busy);
    return { details, facts: { ...facts, staged: worktree.staged.length, midOperation, splitCommitBlocked: splitBlocked } };
  }

  async function show(keep: ReturnType<typeof menu.ask>, next: Target, items: ContextItem[], x: number, y: number) {
    if (keep(next)) await popupContextMenu(items, x, y).catch(() => {});
  }

  function blank(): Omit<Target, "facts"> {
    return {
      oid: null,
      details: null,
      ref: null,
      branch: null,
      tag: null,
      stash: null,
      node: null,
      selected: commit.oid,
    };
  }

  /** What Merge and Rebase hand git: a branch by a name git cannot take for a tag. */
  function revisionOf(at: Target, oid: string): string {
    const summary = repository.current;
    if (at.branch && summary) return branchRevision(at.branch, summary.branches, summary.tags);
    return at.ref?.name ?? oid;
  }

  export async function worktreeContext(x: number, y: number) {
    const status = repository.current?.status;
    if (!status) return;
    await show(menu.ask(), { ...blank(), facts: NO_COMMIT }, workingTreeMenu({
      staged: status.staged,
      modified: status.unstaged,
      untracked: status.untracked,
    }), x, y);
  }

  export async function commitContext(oid: string, x: number, y: number) {
    const id = repoId();
    if (!id) return;
    const keep = menu.ask();
    try {
      const { details, facts } = factsReady(id, oid, true) ?? (await factsOf(id, oid, true));
      const bisect = bisectCommitMenu(repository.current?.state, oid);
      const head = repository.current?.head;
      const tools = await userTools.menus("commit", id, {
        file: null,
        commit: details?.oid ?? oid,
        branch: head?.kind === "branch" ? head.name : null,
      }, desktopBlock);
      await show(keep, { ...blank(), oid, details, facts }, withTools(graphCommitMenu(facts, bisect), ...tools), x, y);
    } catch (err) {
      errors.report(err, "Could not open the commit menu");
    }
  }

  export async function labelContext(label: RefLabel, oid: string, x: number, y: number) {
    const id = repoId();
    const summary = repository.current;
    if (!id || !summary) return;
    if (label.kind === "stash") {
      await stashLabelContext(label.text, oid, x, y);
      return;
    }
    const held = worktreeMarks(worktrees.entries, summary.branches);
    const found = labelTarget(label, summary.branches, summary.tags, held);
    if (!found) return;
    const keep = menu.ask();
    try {
      const { details, facts } = factsReady(id, oid, true) ?? (await factsOf(id, oid, true));
      await show(keep, { ...blank(), ...found, oid, details, facts }, graphRefMenu(found.ref, facts), x, y);
    } catch (err) {
      errors.report(err, "Could not open the ref menu");
    }
  }

  function stashIndexOf(text: string): number {
    return Number(/\{(\d+)\}/.exec(text)?.[1] ?? Number.NaN);
  }

  /** A stash label in the graph gets the stash menu of Branches (#35). */
  async function stashLabelContext(text: string, oid: string, x: number, y: number) {
    const index = stashIndexOf(text);
    if (Number.isNaN(index)) return;
    const node: RefNode = { id: `stash:${index}`, kind: "stash", label: text, depth: 1, rev: text, oid };
    await branchesContext(node, x, y);
  }

  /** The Branches rows this component has a menu for. */
  export function claims(node: RefNode): boolean {
    return node.kind === "local" || node.kind === "remote" || node.kind === "tag" || node.kind === "stash" || node.kind === "other";
  }

  export async function branchesContext(node: RefNode, x: number, y: number) {
    const id = repoId();
    const summary = repository.current;
    if (!id || !summary || !claims(node)) return;
    const keep = menu.ask();
    if (node.kind === "other") {
      const oid = node.oid ?? null;
      const head = summary.head;
      const hasHead = head !== null && head.kind !== "unborn";
      const facts = {
        ...NO_COMMIT,
        isHeadCommit: hasHead && head.oid === oid,
        detachedHere: head?.kind === "detached" && head.oid === oid,
      };
      const at = { selected: commit.oid, oid, untickable: node.disabled ?? null };
      await show(keep, { ...blank(), node, oid, facts }, branchesOtherRefMenu(facts, at, hasHead), x, y);
      return;
    }
    const found = nodeTarget(node, summary.tags);
    const tag = found?.tag ?? undefined;
    const oid = found ? found.oid : (node.oid ?? null);
    try {
      const loaded = oid
        ? (factsReady(id, oid, false) ?? factsReady(id, oid, true) ?? (await factsOf(id, oid, false)))
        : null;
      const facts = loaded?.facts ?? { ...NO_COMMIT, hasRemote: network.remotes.length > 0 };
      const at = { selected: commit.oid, oid, untickable: node.disabled ?? null };
      const base = { ...blank(), oid, details: loaded?.details ?? null, facts, node };

      if (node.kind === "stash") {
        const stash = stashTarget(stashes.entries, Number(node.id.slice("stash:".length)), node.oid);
        if (!stash) return;
        await show(keep, { ...base, stash }, branchesStashMenu(facts, at), x, y);
      } else if (node.kind === "tag") {
        if (!tag || !found?.ref) return;
        await show(keep, { ...base, ref: found.ref, tag }, branchesTagMenu(facts, { ...at, annotated: tag.isAnnotated }), x, y);
      } else if (found?.ref && found.branch) {
        const { ref, branch } = found;
        await show(keep, { ...base, ref, branch }, branchesBranchMenu(ref, facts, at), x, y);
      }
    } catch (err) {
      errors.report(err, "Could not open the menu");
    }
  }

  /** True when the id came from one of these menus and has been taken care of. */
  export function run(id: string): boolean {
    if (!id.startsWith(REF_MENU_PREFIX)) return false;
    void act(id.slice(REF_MENU_PREFIX.length));
    return true;
  }

  /** #6: Add Tag for a commit, or for the selected commit, or for HEAD. */
  export async function addTag(oid: string | null) {
    const id = repoId();
    const head = repository.current?.head;
    const at = oid ?? commit.oid ?? (head && head.kind !== "unborn" ? head.oid : null);
    if (!id || !at) {
      errors.message("There is no commit to tag yet.", "Could not add a tag");
      return;
    }
    const epoch = repository.epoch;
    try {
      const details = await commitDetails(id, at);
      if (repository.epoch !== epoch) return;
      refDialogs.tag = { oid: details.oid, subject: details.summary };
    } catch (err) {
      errors.report(err, "Could not add a tag");
    }
  }

  /** Push in the toolbar: true when Push To has to say where HEAD's branch goes (R-551). */
  export function pushNeedsDialog(): boolean {
    const summary = repository.current;
    const head = summary?.head;
    if (head?.kind !== "branch") return false;
    const branch = summary?.branches.find((entry) => entry.kind === "local" && entry.name === head.name);
    return choosesRemote({ kind: "branch", name: head.name, upstream: branch?.upstream ?? null }, network.remotes);
  }

  /** #28: Push To… for the checked-out branch, from the toolbar. */
  export function pushToCurrent() {
    const summary = repository.current;
    const head = summary?.head;
    // Detached: HEAD itself goes to a ref the user names (F-710).
    if (head?.kind === "detached") {
      refDialogs.push = headPushSource();
      return;
    }
    if (!summary || head?.kind !== "branch") {
      errors.message("HEAD is not on a branch. Check out the branch you want to push.", "Push To");
      return;
    }
    const branch = summary.branches.find((entry) => entry.kind === "local" && entry.name === head.name);
    refDialogs.push = { kind: "branch", name: head.name, upstream: branch?.upstream ?? null };
  }

  async function attempt(
    id: RepoId,
    title: string,
    step: () => Promise<unknown>,
    after: () => Promise<void> = () => afterRefChange(id),
  ): Promise<boolean> {
    let done = true;
    try {
      await step();
    } catch (err) {
      errors.report(err, title);
      done = false;
    }
    await after();
    return done;
  }

  async function copy(text: string) {
    if (text === "") return;
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(text).catch((err: unknown) => errors.report(err, "Could not copy"));
  }

  function notOnBranch(): CogitError {
    return new CogitError({ kind: "invalidState", data: "The commit is not on the checked-out branch." });
  }

  /** "With a warning if pushed": rewriting shared history is asked about first. */
  async function publishedOk(at: Target, action: string): Promise<boolean> {
    if (!at.facts.published || !at.oid) return true;
    return confirmation.ask(publishedRewriteWarning(at.oid, action));
  }

  async function act(name: string) {
    const id = repoId();
    const at = menu.value;
    if (!id || !at) return;
    if (name.startsWith("wt-")) return worktreeAction(id, name);
    const oid = at.oid;

    switch (name) {
      case "checkout":
        // A Branches row brings its node; the graph's menus have none.
        return offerCheckout(at, at.node ? "branches" : "graph");
      case "merge":
        if (oid) {
          const source = revisionOf(at, oid);
          const way = await askMerge(id, source, repository.localBranches.find((branch) => branch.isHead)?.name ?? "HEAD");
          if (way) await attempt(id, "Could not merge", () => mergeInto(id, { source, ...way, squash: false, message: null }, settings.current.autoStash));
        }
        return;
      case "merge-squash":
        if (oid) {
          const source = revisionOf(at, oid);
          const into = repository.localBranches.find((branch) => branch.isHead)?.name ?? "HEAD";
          if (await confirmation.ask(squashQuestion(source, into)))
            await attempt(id, "Could not merge", () =>
              mergeInto(id, { source, noFastForward: false, squash: true, message: null }, settings.current.autoStash),
            );
        }
        return;
      case "cherry-pick":
        if (oid) await attempt(id, "Cherry-pick failed", () => cherryPick(id, [oid], settings.current.autoStash));
        return;
      case "revert":
        if (oid) await attempt(id, "Revert failed", () => revertCommits(id, [oid]));
        return;
      case "rebase":
        if (oid) await attempt(id, "Could not rebase", () => rebaseOnto(id, { onto: revisionOf(at, oid), autostash: settings.current.rebaseAutoStash }));
        return;
      case "modify":
        return modify(id, at);
      case "split":
        if (oid && (await publishedOk(at, "Split"))) {
          stashView.clear();
          await commit.select(id, oid);
          await openSplit();
        }
        return;
      case "split-commit":
        if (oid) await openSplitCommit(oid);
        return;
      case "squash":
        return squash(id, at);
      case "fixup":
        return fixup(id, at);
      case "rebase-range":
        return rebaseRange(id, at);
      case "edit-message":
        if (oid && at.details && (await publishedOk(at, "Edit Message"))) {
          refDialogs.message = { oid, message: fullMessage(at.details), parents: at.details.parents };
        }
        return;
      case "edit-author":
        if (oid && at.details && (await publishedOk(at, "Edit Author"))) {
          refDialogs.author = { oid, name: at.details.author.name, email: at.details.author.email };
        }
        return;
      case "rebase-i":
        if (oid) {
          stashView.clear();
          await commit.select(id, oid);
          await openRebase();
        }
        return;
      case "rollback":
        if (oid) {
          stashView.clear();
          await commit.select(id, oid);
          await rollbackTree();
        }
        return;
      case "add-branch":
        return addBranch(id, at);
      case "add-tag":
        return addTag(oid);
      case "add-worktree":
        return openAddWorktree(
          at.ref && (at.ref.kind === "branch" || at.ref.kind === "remote")
            ? { kind: "branch", name: at.ref.name }
            : oid
              ? { kind: "commit", oid }
              : { kind: "current" },
        );
      case "edit-note":
        if (oid) {
          await attempt(
            id,
            "Could not read the note",
            async () => {
              const details = at.details ?? (await commitDetails(id, oid));
              if (menu.value) editNote(details);
            },
            async () => {},
          );
        }
        return;
      case "reset":
        if (oid) await attempt(id, "Could not reset", () => resetTo(id, oid, "mixed"));
        return;
      case "reset-advanced":
        if (oid) refDialogs.reset = { oid, subject: at.details?.summary ?? "", moving: movingRef() };
        return;
      case "push-up-to":
        return pushUpToTarget(id, at);
      case "push":
        return pushTarget(id, at);
      case "push-to": {
        const source = pushSourceOf(at);
        if (source) refDialogs.push = source;
        return;
      }
      case "set-upstream":
        if (at.ref?.kind === "branch") {
          refDialogs.upstream = { branch: at.ref.name, current: at.ref.upstream ?? null };
        }
        return;
      case "reflog":
        if (at.ref?.kind === "branch") refDialogs.reflog = { branch: at.ref.name };
        return;
      case "stop-tracking":
        if (at.ref?.kind === "branch") {
          const branch = `${at.ref.kind === "branch" ? "refs/heads" : "refs/remotes"}/${at.ref.name}`;
          await attempt(id, "Could not stop tracking", () => setUpstream(id, branch, null));
        }
        return;
      case "delete":
        return deleteTarget(id, at);
      case "rename":
        return renameTarget(id, at);
      case "copy-name":
        return copy(at.node?.kind === "other" ? (at.node.rev ?? at.node.label) : (at.ref?.name ?? ""));
      case "copy-message":
        return copy(at.details ? fullMessage(at.details) : "");
      case "save-patch":
        if (oid) await patches.saveCommits(id, [oid], at.details?.summary ?? null);
        return;
      case "copy-patch":
        if (oid) await patches.copyCommits(id, [oid]);
        return;
      case "copy-id":
        return copy(oid ?? "");
      case "reveal":
        if (oid && at.node) await reveal(id, at.node, oid);
        return;
      case "compare-head": {
        const head = repository.current?.head;
        if (oid && head && head.kind !== "unborn") {
          await compare(id, head.oid, oid, at.node?.kind === "other" ? at.node : null);
        }
        return;
      }
      case "compare-selected":
        if (oid && at.selected) await compare(id, at.selected, oid, at.node);
        return;
      case "review":
        if (at.ref && (at.ref.kind === "branch" || at.ref.kind === "remote")) {
          const branch = at.ref.name;
          await attempt(id, "Could not open Review Branch", () => openReview(id, branch), async () => {});
        }
        return;
      case "toggle":
        if (at.node) await toggle(at.node);
        return;
      case "copy-tag-message":
        if (at.tag) {
          const text = await tagMessage(id, at.tag.name).catch((err) => {
            errors.report(err, "Could not read the tag message");
            return null;
          });
          if (text) await copy(text);
        }
        return;
      case "apply-stash":
        if (at.stash) refDialogs.applyStash = at.stash;
        return;
      case "pop-stash":
        if (at.stash) {
          const oid = at.stash.oid;
          await attempt(id, "Could not pop the stash", () => stashes.apply(id, oid, true));
        }
        return;
      case "rename-stash":
        return renameStashTarget(id, at);
      case "drop-stash":
        return dropStashTarget(id, at);
      case "copy-stash-message":
        return copy(at.stash?.message ?? "");
    }
  }

  function movingRef(): string {
    const head = repository.current?.head;
    return head?.kind === "branch" ? head.name : "HEAD";
  }

  /** The one Checkout dialog (item 40), for the menus' Check Out and a double click alike.
      A local branch whose dialog was turned off is checked out at once. */
  function offerCheckout(at: NodeTarget, place: CheckoutPlace) {
    const summary = repository.current;
    const offer = checkoutOffer(
      at,
      { branches: summary?.branches ?? [], remotes: network.remotes, head: summary?.head },
      place,
    );
    if (!offer) return;
    if (offer.plain && !settings.current.confirmLocalCheckout) {
      const request = checkoutRequest(offer, { choice: "local", name: "", track: false });
      if (request) void checkOut(request);
      return;
    }
    refDialogs.checkout = offer;
  }

  async function checkOutPicked(pick: CheckoutPick, dontShowAgain: boolean) {
    const offer = refDialogs.checkout;
    refDialogs.checkout = null;
    if (!offer) return;
    if (dontShowAgain) await settings.set("confirmLocalCheckout", false);
    const request = checkoutRequest(offer, pick);
    if (request) await checkOut(request);
  }

  /** A double click on a Branches row: the menu's Check Out. */
  export function checkOutNode(node: RefNode) {
    const found = nodeTarget(node, repository.current?.tags ?? []);
    if (found) offerCheckout(found, "branches");
  }

  /** A double click on a graph row (R-561): as a remote branch nobody tracks. */
  export function checkOutCommit(oid: string) {
    offerCheckout({ ref: null, branch: null, oid }, "graph");
  }

  /** A double click on a graph label: its menu's Check Out (R-561), a stash's Apply Stash. */
  export function checkOutLabel(label: RefLabel, oid: string) {
    const summary = repository.current;
    if (!summary) return;
    if (label.kind === "stash") {
      openApplyStash(stashIndexOf(label.text), oid);
      return;
    }
    const found = labelTarget(label, summary.branches, summary.tags, worktreeMarks(worktrees.entries, summary.branches));
    if (found) offerCheckout({ ...found, oid }, "graph");
  }

  /** Apply Stash (item 40): a double click on a stash in Branches or the graph, and the
      menu's Apply Stash. */
  function openApplyStash(index: number, oid: string | null | undefined) {
    const stash = stashTarget(stashes.entries, index, oid);
    if (stash) refDialogs.applyStash = stash;
  }

  export function applyStashNode(node: RefNode) {
    openApplyStash(Number(node.id.slice("stash:".length)), node.oid);
  }

  /** `paths` is `null` with every file ticked: a plain apply or pop. Otherwise only those
      files, and the stash stays (F-945). */
  async function applyPickedStash(drop: boolean, restoreIndex: boolean, paths: string[] | null) {
    const id = repoId();
    const stash = refDialogs.applyStash;
    refDialogs.applyStash = null;
    if (!id || !stash) return;
    if (paths) {
      await attempt(id, "Could not apply the chosen files of the stash", () =>
        stashes.applyPaths(id, stash.oid, paths, restoreIndex),
      );
      return;
    }
    // A conflicted apply still changed the working tree: `attempt` reads back either way.
    await attempt(id, drop ? "Could not apply and drop the stash" : "Could not apply the stash", () =>
      stashes.apply(id, stash.oid, drop, restoreIndex),
    );
  }

  async function modify(id: RepoId, at: Target) {
    const oid = at.oid;
    if (!oid || !at.details || !(await publishedOk(at, "Modify"))) return;
    const base = baseBefore(oid, at.details.parents);
    await attempt(id, "Could not start Modify", async () => {
      const plan = modifyPlan(await rebaseTodo(id, base), oid);
      if (!plan) throw notOnBranch();
      await interactiveRebase(id, base, plan, false);
    });
  }

  /** Into the parent: the plan starts one commit earlier so that it holds both. */
  async function squash(id: RepoId, at: Target) {
    const oid = at.oid;
    const parent = at.details?.parents[0];
    if (!oid || !parent) return;
    const go = await confirmation.ask({
      title: "Squash",
      message: `Squash ${shortOid(oid)} into its parent ${shortOid(parent)}? The two become one commit carrying both messages.`,
      confirm: "Squash",
    });
    if (!go) return;
    await attempt(id, "Could not squash", async () => {
      const base = baseBefore(parent, (await commitDetails(id, parent)).parents);
      const plan = squashPlan(await rebaseTodo(id, base), oid);
      if (!plan) throw notOnBranch();
      await interactiveRebase(id, base, plan, false);
    });
  }

  async function fixup(id: RepoId, at: Target) {
    const oid = at.oid;
    if (!oid || !(await publishedOk(at, "Fix Up"))) return;
    await attempt(id, "Could not fix up the commit", () => fixupInto(id, oid));
  }

  async function rebaseRange(id: RepoId, at: Target) {
    const oid = at.oid;
    if (!oid) return;
    const onto = await prompt.ask({
      title: "Move Commits Above Onto",
      label: `Onto the branch, tag or commit — the commits after ${shortOid(oid)} move, ${shortOid(oid)} and older stay`,
      confirm: "Rebase",
      validate: (value) => (value.trim() === "" ? "Name a branch, tag or commit" : null),
    });
    if (onto === null) return;
    await attempt(id, "Could not rebase", () => rebaseOnto(id, { onto: onto.trim(), upstream: oid, autostash: settings.current.rebaseAutoStash }));
  }

  /** The dialog whose text is on its way to git. */
  let saving = $state.raw<object | null>(null);

  /** What was typed stays in its dialog when git refuses it: with any uncommitted change a
      message cannot be rewritten, and that is an ordinary day. */
  async function saveTyped(
    kind: "message" | "author" | "note",
    dialog: object,
    title: string,
    step: (id: RepoId) => Promise<unknown>,
  ) {
    const id = repoId();
    if (!id || saving === dialog) return;
    const before = repository.current;
    saving = dialog;
    const done = await attempt(id, title, async () => {
      await step(id);
      refDialogs.settle(kind, dialog);
    });
    if (saving === dialog) saving = null;
    if (!done && stoppedHalfWay(before, repository.current)) refDialogs.settle(kind, dialog);
  }

  async function saveMessage(message: string) {
    const dialog = refDialogs.message;
    if (!dialog) return;
    const base = baseBefore(dialog.oid, dialog.parents);
    await saveTyped("message", dialog, "Could not edit the message", async (id) => {
      const plan = rewordPlan(await rebaseTodo(id, base), dialog.oid, message);
      if (!plan) throw notOnBranch();
      await interactiveRebase(id, base, plan, false);
    });
  }

  function editNote(details: CommitDetails) {
    const text = details.notes.find((note) => note.namespace === "commits")?.text ?? "";
    refDialogs.note = { oid: details.oid, text };
  }

  async function saveNote(text: string) {
    const id = repoId();
    const dialog = refDialogs.note;
    if (!id || !dialog) return;
    await saveTyped("note", dialog, "Could not save the note", () => setNote(id, dialog.oid, text));
    await notedCommitsStore.refresh(id);
    if (commit.oid === dialog.oid) await commit.select(id, dialog.oid);
  }

  async function saveAuthor(name: string, email: string) {
    const dialog = refDialogs.author;
    if (!dialog) return;
    await saveTyped("author", dialog, "Could not edit the author", (id) => editAuthor(id, dialog.oid, name, email));
  }

  async function addBranch(id: RepoId, at: Target) {
    const oid = at.oid;
    if (!oid) return;
    const name = await prompt.ask({
      title: `Add Branch at ${shortOid(oid)}`,
      refName: true,
      label: "Name",
      confirm: "Add Branch",
      validate: (value) => branchNameProblem(value, repository.localBranches.map((entry) => entry.name)),
    });
    if (name === null) return;
    await attempt(id, "Could not add the branch", () => createBranch(id, name, oid, false));
  }

  async function createTagFrom(name: string, message: string, remote: string | null) {
    const id = repoId();
    const dialog = refDialogs.tag;
    if (!id || !dialog) return;
    const request = tagRequest(name, message, dialog.oid);
    try {
      await createTag(id, request);
    } catch (err) {
      errors.report(err, "Could not add the tag");
      return;
    }
    refDialogs.tag = null;
    if (remote === null) {
      await afterRefChange(id);
      return;
    }
    // A refused push keeps the local tag: it was made, only publishing it failed.
    const ref = `refs/tags/${request.name}`;
    const pushed = await attempt(id, `Added tag '${request.name}', could not push it to '${remote}'`, () =>
      network.run(id, "Pushing", (onLine, credential) => pushTo(id, remote, `${ref}:${ref}`, false, onLine, credential)),
    );
    if (pushed) successToast.show(`Pushed tag '${request.name}' to ${remote}`);
  }

  /** The upstream of HEAD's branch, which picks the remote a new tag is pushed to. */
  function headUpstream(): string | null {
    const summary = repository.current;
    const head = summary?.head;
    if (head?.kind !== "branch") return null;
    return summary?.branches.find((entry) => entry.kind === "local" && entry.name === head.name)?.upstream ?? null;
  }

  async function checkTagName(name: string): Promise<string | null> {
    const id = repoId();
    if (!id) return "No repository is open.";
    return tagNameProblem(id, name).catch((err) => {
      errors.report(err, "Could not check the tag name");
      return "Git could not check the name.";
    });
  }

  async function resetWith(mode: ResetMode) {
    const id = repoId();
    const dialog = refDialogs.reset;
    refDialogs.reset = null;
    if (!id || !dialog) return;
    if (resetChoice(mode).destructive) {
      const go = await confirmation.ask({
        title: "Reset " + resetChoice(mode).label,
        message: mode === "merge"
          ? `Reset ${dialog.moving} to ${shortOid(dialog.oid)}? Merge can discard staged changes and conflict resolutions.`
          :
          `Reset ${dialog.moving} to ${shortOid(dialog.oid)} and throw away the uncommitted changes to ` +
          "tracked files, and overwrite untracked files the commit has? They are saved first, so Undo can bring them back.",
        confirm: "Reset " + resetChoice(mode).label,
        warning: true,
      });
      if (!go) return;
    }
    await attempt(id, "Could not reset", () => resetTo(id, dialog.oid, mode));
  }

  function pushSourceOf(at: Target): PushSource | null {
    if (at.ref?.kind === "branch" && at.branch) {
      return { kind: "branch", name: at.branch.name, upstream: at.branch.upstream };
    }
    if (at.ref?.kind === "tag") return { kind: "tag", name: at.ref.name, upstream: null };
    return null;
  }

  async function push(id: RepoId, remote: string, refspec: string, track = false) {
    await attempt(id, "Could not push", () =>
      network.run(id, "Pushing", (onLine, credential) => pushTo(id, remote, refspec, track, onLine, credential)),
    );
  }

  async function pushTarget(id: RepoId, at: Target) {
    const source = pushSourceOf(at);
    if (source && choosesRemote(source, network.remotes)) {
      refDialogs.push = source;
      return;
    }
    const plan = source ? menuPush(source, network.remotes, network.primary) : null;
    if (plan) await push(id, plan.remote, plan.refspec, plan.track);
  }

  async function pushUpToTarget(id: RepoId, at: Target) {
    const upstream = at.facts.upstream;
    const plan = at.oid && upstream ? pushUpTo(at.oid, upstream, network.remotes) : null;
    if (!plan) {
      errors.message("The branch's upstream is not on a configured remote.", "Could not push");
      return;
    }
    await push(id, plan.remote, plan.refspec);
  }

  async function sendPushTo(remote: string, refspec: string, track: boolean) {
    const id = repoId();
    refDialogs.push = null;
    if (id) await push(id, remote, refspec, track);
  }

  async function saveUpstream(upstream: string) {
    const id = repoId();
    const dialog = refDialogs.upstream;
    refDialogs.upstream = null;
    if (!id || !dialog) return;
    await attempt(id, "Could not set the upstream", () => setUpstream(id, dialog.branch, upstream));
  }

  async function restoreFromReflog(entry: ReflogEntry) {
    const id = repoId();
    const dialog = refDialogs.reflog;
    if (!id || !dialog) return;
    const ok = await confirmation.ask({
      title: "Restore Branch",
      message:
        `Move ${dialog.branch} to ${shortOid(entry.oid)} (${entry.selector})? ` +
        "A checked-out branch is reset with --keep, which refuses to overwrite local changes. Undo moves it back.",
      confirm: "Restore",
      warning: true,
    });
    if (!ok) return;
    refDialogs.reflog = null;
    await attempt(id, "Could not restore the branch", () => restoreBranch(id, dialog.branch, entry.oid));
  }

  async function deleteTarget(id: RepoId, at: Target) {
    const ref = at.ref;
    if (!ref) return;
    if (ref.kind === "remote") {
      const remote = splitUpstream(ref.name, network.remotes)?.remote ?? ref.name.split("/")[0] ?? "origin";
      const go = await confirmation.ask({
        title: "Delete Remote Branch",
        message: "Delete remote branch?",
        fields: [
          ["Remote", remote],
          ["Branch", ref.name.startsWith(`${remote}/`) ? ref.name.slice(remote.length + 1) : ref.name],
        ],
        note: "This runs on the server, and Undo cannot reach it.",
        confirm: "Delete",
        warning: true,
      });
      if (!go) return;
      await attempt(id, "Could not delete the remote branch", async () => {
        // Someone else deleted it first: what was asked for is done (R-480).
        if ((await signedIn((credential) => deleteRemoteBranch(id, remote, ref.name, credential))) === "alreadyGone") {
          notices.inform("Branch already deleted", `${ref.name} was no longer on ${remote}.`);
        }
      });
      return;
    }
    const what = ref.kind === "tag" ? "tag" : "branch";
    const upstream =
      repository.current?.branches.find((entry) => entry.kind === "local" && entry.name === ref.name)?.upstream ??
      null;
    const copy = remoteCopy(
      { kind: ref.kind === "tag" ? "tag" : "branch", name: ref.name, upstream },
      network.remotes,
      network.primary,
      repository.remoteBranches.map((entry) => entry.name),
    );
    let forceDeclined = false;
    const { yes, checked } = await confirmation.askWithOption({
      title: `Delete ${ref.kind === "tag" ? "Tag" : "Branch"}`,
      message: `Delete ${what} ${ref.name}? Undo can bring it back.`,
      confirm: "Delete",
      warning: true,
      option: copy ? `Delete from remote '${copy.remote}'` : undefined,
    });
    if (!yes) return;
    let done = await attempt(id, `Could not delete the ${what}`, async () => {
      if (ref.kind === "tag") return deleteTag(id, ref.name);
      if ((await deleteBranch(id, ref.name, false)) === "deleted") return;
      // Git kept it: the branch has commits nothing else reaches.
      const force = await confirmation.ask({
        title: "Branch Not Fully Merged",
        message: `Branch '${ref.name}' is not fully merged into the current upstream/HEAD. Do you want to force delete it?`,
        confirm: "Force Delete",
      });
      if (!force) {
        forceDeclined = true;
        return;
      }
      await deleteBranch(id, ref.name, true);
    });
    if (forceDeclined) done = false;
    if (!done || !checked || !copy) return;
    await attempt(id, `Could not delete the ${what} from ${copy.remote}`, () =>
      signedIn((credential) =>
        ref.kind === "tag"
          ? deleteRemoteTag(id, copy.remote, copy.name, credential)
          : deleteRemoteBranch(id, copy.remote, copy.name, credential),
      ),
    );
  }

  async function renameTarget(id: RepoId, at: Target) {
    const ref = at.ref;
    if (!ref || ref.kind === "remote") return;
    // A tag is checked by git on the way in; only a branch has the rule here.
    const to = await prompt.ask({
      title: `Rename ${ref.name}`,
      refName: true,
      label: "New name",
      value: ref.name,
      confirm: "Rename",
      validate:
        ref.kind === "tag"
          ? (value) =>
              value.trim() === ref.name
                ? null
                : tagNameHint(value, (repository.current?.tags ?? []).map((tag) => tag.name))
          : (value) =>
              value.trim() === ref.name
                ? null
                : branchNameProblem(value, repository.localBranches.map((entry) => entry.name)),
    });
    if (to === null || to === ref.name) return;
    await attempt(id, `Could not rename the ${ref.kind === "tag" ? "tag" : "branch"}`, () =>
      ref.kind === "tag" ? renameTag(id, ref.name, to) : renameBranch(id, ref.name, to, false),
    );
  }

  async function renameStashTarget(id: RepoId, at: Target) {
    const stash = at.stash;
    if (!stash) return;
    const message = await prompt.ask({
      title: `Rename stash@{${stash.index}}`,
      label: "Message",
      value: stash.message,
      confirm: "Rename",
      validate: textProblem,
    });
    if (message === null || message === stash.message) return;
    await attempt(id, "Could not rename the stash", () => renameStash(id, stash.oid, message), afterMutation);
  }

  async function dropStashTarget(id: RepoId, at: Target) {
    const stash = at.stash;
    if (!stash) return;
    const go = await confirmation.ask({
      title: "Drop Stash",
      message: `Drop stash@{${stash.index}} (${stash.message})? Undo can bring it back.`,
      confirm: "Drop",
      warning: true,
    });
    if (go) await attempt(id, "Could not drop the stash", () => stashes.drop(id, stash.oid));
  }

  async function tickNode(node: RefNode) {
    if (refs.visible.has(node.id)) return;
    refs.set(new Set([...refs.visible, node.id]));
    await reloadGraph();
  }

  /** Ticks the row, then selects its commit and centres the graph on it. */
  async function reveal(id: RepoId, node: RefNode, oid: string) {
    await tickNode(node);
    stashView.clear();
    await commit.select(id, oid);
    graph.requestReveal(oid);
  }

  /** `to` becomes the selection, `from` stays marked; Files lists what differs. */
  async function compare(id: RepoId, from: string, to: string, node: RefNode | null) {
    if (node) await tickNode(node);
    stashView.clear();
    await commit.select(id, to);
    graph.requestReveal(to);
    await compareView.show(id, from, to);
  }

  async function toggle(node: RefNode) {
    const next = new Set(refs.visible);
    if (!next.delete(node.id)) next.add(node.id);
    refs.set(next);
    await reloadGraph();
  }

  async function worktreeAction(id: RepoId, name: string) {
    const epoch = repository.epoch;
    const current = () => repoId() === id && repository.epoch === epoch;
    if (name === "wt-commit") commit.clear();
    await runWorkingTreeAction(name, worktree, {
      stage: async (repo, paths) => void (await worktree.stage(repo, paths)),
      unstage: async (repo, paths) => void (await worktree.unstage(repo, paths)),
      discard: async (repo, paths) => void (await worktree.discard(repo, paths)),
      mutate: (step, paths, readsBack) => mutate(step, paths, readsBack, id),
      confirmDiscard: (paths) =>
        confirmation.ask({
          title: "Discard",
          message:
            `Discard the changes in ${paths.length === 1 ? paths[0] : `${paths.length} files`}? ` +
            "Staged changes and untracked files are kept. Undo can bring the changes back.",
          confirm: "Discard",
          warning: true,
        }),
      focusCommit: () => commitBox.focus(),
    }, current, async () => Boolean(await worktree.load(id)));
  }
</script>

{#if confirmation.open}
  {#key confirmation.open}
    <ConfirmDialog
      title={confirmation.open.title}
      message={confirmation.open.message}
      confirm={confirmation.open.confirm}
      cancel={confirmation.open.cancel}
      warning={confirmation.open.warning}
      items={confirmation.open.items}
      fields={confirmation.open.fields}
      note={confirmation.open.note}
      option={confirmation.open.option}
      choice={confirmation.open.choice}
      checks={confirmation.open.checks}
      alternative={confirmation.open.alternative}
      onanswer={(yes, checked, choice, alternative, checks) => confirmation.answer(yes, checked, choice, alternative, checks)}
    />
  {/key}
{/if}

{#if refDialogs.tag}
  <AddTagDialog
    oid={refDialogs.tag.oid}
    subject={refDialogs.tag.subject}
    taken={(repository.current?.tags ?? []).map((tag) => tag.name)}
    check={checkTagName}
    onadd={createTagFrom}
    remotes={network.remotes}
    pushRemote={tagPushRemote(network.remotes, headUpstream())}
    onclose={() => (refDialogs.tag = null)}
  />
{/if}

{#if refDialogs.checkout}
  <CheckoutDialog
    offer={refDialogs.checkout}
    branches={repository.current?.branches ?? []}
    oncheckout={(pick, dontShowAgain) => void checkOutPicked(pick, dontShowAgain)}
    onclose={() => (refDialogs.checkout = null)}
  />
{/if}

{#if autostashDialog.open}
  <AutostashDialog
    question={autostashDialog.open.question}
    onanswer={(answer) => autostashDialog.answer(answer)}
  />
{/if}

{#if refDialogs.applyStash}
  {const applyRepo = $derived(repoId())}
  {#if applyRepo}
    <ApplyStashDialog
      repo={applyRepo}
      index={refDialogs.applyStash.index}
      oid={refDialogs.applyStash.oid}
      message={refDialogs.applyStash.message}
      onapply={(drop, restoreIndex, paths) => void applyPickedStash(drop, restoreIndex, paths)}
      onclose={() => (refDialogs.applyStash = null)}
    />
  {/if}
{/if}

{#if refDialogs.push}
  <PushToDialog
    source={refDialogs.push}
    remotes={network.remotes}
    primary={network.primary}
    onpush={(remote, refspec, track) => void sendPushTo(remote, refspec, track)}
    onclose={() => (refDialogs.push = null)}
  />
{/if}

{#if refDialogs.upstream}
  <SetUpstreamDialog
    branch={refDialogs.upstream.branch}
    current={refDialogs.upstream.current}
    choices={(repository.current?.branches ?? []).filter((entry) => entry.kind === "remote").map((entry) => entry.name)}
    primary={network.primary}
    onset={(upstream) => void saveUpstream(upstream)}
    onclose={() => (refDialogs.upstream = null)}
  />
{/if}

{#if refDialogs.reflog}
  {const reflogRepo = $derived(repoId())}
  {#if reflogRepo}
    <BranchReflogDialog
      repo={reflogRepo}
      branch={refDialogs.reflog.branch}
      onrestore={(entry) => void restoreFromReflog(entry)}
      onclose={() => (refDialogs.reflog = null)}
    />
  {/if}
{/if}

{#if refDialogs.reset}
  <ResetDialog
    moving={refDialogs.reset.moving}
    oid={refDialogs.reset.oid}
    subject={refDialogs.reset.subject}
    onreset={(mode) => void resetWith(mode)}
    onclose={() => (refDialogs.reset = null)}
  />
{/if}

{#if refDialogs.message}
  <EditMessageDialog
    oid={refDialogs.message.oid}
    message={refDialogs.message.message}
    busy={saving === refDialogs.message}
    onsave={(message) => void saveMessage(message)}
    onclose={() => (refDialogs.message = null)}
  />
{/if}

{#if refDialogs.author}
  <EditAuthorDialog
    oid={refDialogs.author.oid}
    name={refDialogs.author.name}
    email={refDialogs.author.email}
    busy={saving === refDialogs.author}
    onsave={(name, email) => void saveAuthor(name, email)}
    onclose={() => (refDialogs.author = null)}
  />
{/if}

{#if refDialogs.note}
  <EditMessageDialog
    oid={refDialogs.note.oid}
    message={refDialogs.note.text}
    title="Note on {shortOid(refDialogs.note.oid)}"
    allowEmpty
    busy={saving === refDialogs.note}
    onsave={(text) => void saveNote(text)}
    onclose={() => (refDialogs.note = null)}
  />
{/if}
