/**
 * The button toolbar: what each button is, and whether it can run right now.
 * Kept out of the component so the rules can be tested; the component only draws them.
 */

import { GLYPHS } from "$lib/icons";
import type { PullOutcome, Pushed } from "$lib/ipc";
import type { Pulled } from "$lib/ipc/network-dialogs";
import { prettyKeys, shortcutOf, type Keymap } from "$lib/keymap";
import type { PushSource } from "$lib/push-to";
import {
  DEFAULT_PREFS,
  remotesInOrder,
  type SyncOrder,
  type ToolbarPrefs,
} from "$lib/toolbar-prefs";

/** Inapplicable actions are disabled, not hidden, so buttons never move under the cursor. */
export interface ToolbarAction {
  id: string;
  label: string;
  /** Lucide path data, drawn at one size and weight. */
  icon: string;
  hint: string;
  /** The keymap command it runs, whose keys its tip shows (`shortcutOf`). */
  command?: string;
  /** A key the page keeps for itself, with no menu item to be remapped in. */
  keys?: string;
  /** A caret beside the label opens more choices; the icon runs the action itself. */
  split?: boolean;
}

export const ACTIONS: readonly ToolbarAction[] = [
  {
    id: "pull",
    label: "Pull",
    icon: GLYPHS.pull.d,
    hint: "Bring the remote's commits down",
    command: "pull",
    split: true,
  },
  {
    id: "push",
    label: "Push",
    icon: GLYPHS.push.d,
    hint: "Send your commits to the remote",
    command: "push",
    split: true,
  },
  {
    id: "sync",
    label: "Sync",
    icon: GLYPHS.sync.d,
    hint: "Pull, then push",
    command: "synchronize",
    split: true,
  },
  {
    id: "stage",
    label: "Stage",
    icon: GLYPHS.stage.d,
    hint: "Stage the selected files, or every change when none is selected",
    command: "stage",
  },
  {
    id: "unstage",
    label: "Unstage",
    icon: GLYPHS.unstage.d,
    hint: "Unstage the selected files, or the whole index when none is selected",
    command: "unstage",
  },
  {
    id: "discard",
    label: "Discard",
    icon: GLYPHS.discard.d,
    hint: "Throw away the changes in the selected files",
    keys: "CmdOrCtrl+Z",
  },
  {
    id: "stash",
    label: "Stash",
    icon: GLYPHS.stash.d,
    hint: "Put the working tree aside",
    command: "stash",
    split: true,
  },
  {
    id: "apply-stash",
    label: "Apply Stash",
    icon: GLYPHS.applyStash.d,
    hint: "Apply the newest stash (stash@{0}) and keep it in the list",
  },
  {
    id: "merge",
    label: "Merge",
    icon: GLYPHS.merge.d,
    hint: "Merge the selected commit into HEAD",
  },
  {
    id: "rebase",
    label: "Rebase",
    icon: GLYPHS.rebase.d,
    hint: "Replay HEAD on the selected commit",
    split: true,
  },
  { id: "tag", label: "Tag", icon: GLYPHS.tag.d, hint: "Tag the current commit", command: "tag" },
  { id: "undo", label: "Undo", icon: GLYPHS.undo.d, hint: "Reverse the last operation" },
];

export const SEPARATOR = "|";

export const DEFAULT_LAYOUT: readonly string[] = [
  "pull",
  "push",
  "sync",
  SEPARATOR,
  "stage",
  "unstage",
  "discard",
  SEPARATOR,
  "stash",
  "apply-stash",
  "merge",
  "rebase",
  "tag",
  SEPARATOR,
  "undo",
];

export function actionOf(id: string): ToolbarAction | undefined {
  return ACTIONS.find((action) => action.id === id);
}

/** The buttons in their groups. Unknown ids and empty groups drop out. */
export function groupsOf(layout: readonly string[]): ToolbarAction[][] {
  const groups: ToolbarAction[][] = [[]];
  for (const id of layout) {
    if (id === SEPARATOR) {
      groups.push([]);
      continue;
    }
    const action = actionOf(id);
    if (action) groups[groups.length - 1]?.push(action);
  }
  return groups.filter((group) => group.length > 0);
}

export type MenuEntry =
  | { kind: "item"; id: string; label: string; hint: string }
  | { kind: "radio" | "check"; id: string; label: string; hint: string; checked: boolean }
  | { kind: "separator" };

export interface MenuContext {
  remotes: readonly string[];
  /** The remote Pull uses; see `currentRemote`. */
  current: string | null;
  prefs: ToolbarPrefs;
  /** HEAD is detached: the network items say what they do instead (`DETACHED_HINTS`). */
  detached?: boolean;
}

export const NO_MENU_CONTEXT: MenuContext = { remotes: [], current: null, prefs: DEFAULT_PREFS };

/** What Pull, Push and Sync do on a detached HEAD, where there is no branch to pull into
    or push (F-710). The one answer: tooltips and menu items read it, `remotePlan` and the
    backend's `pull`/`push` do it, and `pullDoneText`/`pushDoneText` report it. */
export const DETACHED_HINTS: Readonly<Record<string, string>> = {
  pull: "Detached HEAD: Pull will only fetch",
  "pull-defaults": "Detached HEAD: only fetch, no dialog",
  push: "Detached HEAD: Push sends every branch ahead of its upstream; with none, it asks where to push HEAD",
  "push-defaults": "Detached HEAD: send every branch ahead of its upstream",
  "push-to": "Detached HEAD: choose the ref on the remote to push HEAD to",
  sync: "Detached HEAD: Sync will only fetch, then push what can be pushed",
};

const DETACHED_NOTE = "HEAD is detached";

export const FETCHED_DETACHED = `Fetched only — ${DETACHED_NOTE}`;

/** Push on a detached HEAD where nothing qualified, for a repository not on screen. */
export const NOTHING_PUSHABLE =
  "HEAD is detached and no branch is ahead of its upstream. Open the repository and use Push To to push HEAD.";

/** Push To for a detached HEAD: only a Custom Ref, `HEAD:refs/heads/<name>`. `remote`: the
    one it opens on, when asked from a remote's heading in Branches. */
export function headPushSource(remote?: string): PushSource {
  return { kind: "head", name: "HEAD", upstream: null, remote };
}

/** A detached push that found nothing to send: the caller opens Push To for HEAD
    (`headPushSource`) or, with no window to open it in, says `NOTHING_PUSHABLE`. */
export function nothingPushed(pushed: Pushed | null): boolean {
  return pushed !== null && pushed.branches.length === 0;
}

/** The notification after a pull; `null` when it pulled nothing, and a gone upstream is the
    Errors window's warning (R-840). */
export function pullDoneText(outcome: PullOutcome): string | null {
  switch (outcome) {
    case "fetchedDetached":
      return FETCHED_DETACHED;
    case "rebased":
      return "Pull (Rebase) succeeded.";
    case "merged":
      return "Pull (Merge) succeeded.";
    case "stashNeeded":
    case "upstreamGone":
      return null;
    case "pulled":
      return "Pull succeeded";
  }
}

/** The Pull dialog's answer as the toolbar's `pull` words it (`PullOutcome::from`). */
export function pulledOutcome(pulled: Pulled): PullOutcome {
  if (pulled.stashNeeded) return "stashNeeded";
  if (pulled.upstreamGone) return "upstreamGone";
  if (pulled.integrated === "rebase") return "rebased";
  if (pulled.integrated === "merge") return "merged";
  return "pulled";
}

/** The notification after a push: `null` from the backend is an ordinary push. An empty
    `Pushed` sent nothing, and gets `null` back: Push then asks where HEAD goes. */
export function pushDoneText(pushed: Pushed | null): string | null {
  if (!pushed) return "Push succeeded";
  return pushed.branches.length === 0 ? null : `Pushed ${pushed.branches.join(", ")} — ${DETACHED_NOTE}`;
}

/** The notification after Sync on a detached HEAD: it fetched, and pushed what could go. */
export function syncDoneText(pushed: Pushed | null): string {
  const push = pushed === null ? null : pushDoneText(pushed);
  return push === null
    ? `Fetched only, nothing to push — ${DETACHED_NOTE}`
    : `Fetched only; ${push.charAt(0).toLowerCase()}${push.slice(1)}`;
}

const item = (id: string, label: string, hint: string): MenuEntry => ({
  kind: "item",
  id,
  label,
  hint,
});

function pullMenu(context: MenuContext): MenuEntry[] {
  const { prefs } = context;
  const fetches = remotesInOrder(context.remotes, context.current).map((remote) =>
    item(
      `fetch-remote:${remote}`,
      remote === context.current ? `Fetch '${remote}' (current)` : `Fetch '${remote}'`,
      `Update the refs of ${remote}; change nothing here`,
    ),
  );
  return [
    item(
      "pull-defaults",
      "Pull with Defaults",
      prefs.pullScope === "all"
        ? "No dialog: fetch every remote, then integrate from the current one as remembered"
        : "No dialog: fetch the current remote, then integrate as remembered",
    ),
    { kind: "separator" },
    ...fetches,
    item("fetch-remotes", "Fetch All", "Update the refs of every remote of this repository"),
    { kind: "separator" },
    {
      kind: "radio",
      id: "pull-scope:current",
      label: "Pull Uses the Current Remote",
      hint: "The Pull button fetches only the remote the branch tracks",
      checked: prefs.pullScope === "current",
    },
    {
      kind: "radio",
      id: "pull-scope:all",
      label: "Pull Uses All Remotes",
      hint: "The Pull button fetches every remote before it merges",
      checked: prefs.pullScope === "all",
    },
    { kind: "separator" },
    {
      kind: "check",
      id: "delete-merged",
      label: "Delete Merged Branches after Pull",
      hint: "Delete local branches merged into HEAD whose upstream the remote deleted",
      checked: prefs.deleteMergedAfterPull,
    },
  ];
}

const SYNC_ORDERS: readonly [SyncOrder, string, string][] = [
  ["pushThenPull", "Push, then Pull", "Push first; pull only if the push worked"],
  ["pullThenPush", "Pull, then Push", "Pull first; push only if the pull worked"],
];

/** Picking an order runs it and makes it what the Sync button does from then on. */
function syncMenu(context: MenuContext): MenuEntry[] {
  return SYNC_ORDERS.map(([order, label, hint]) => ({
    kind: "radio",
    id: `sync-order:${order}`,
    label,
    hint,
    checked: context.prefs.syncOrder === order,
  }));
}

/** The keys a button's tip shows: its command's as the keymap has them, or the page's own. */
export function shortcutOfAction(action: ToolbarAction, keys: Keymap, onMac: boolean): string | undefined {
  if (action.command) return shortcutOf(action.command, keys, onMac);
  return action.keys ? prettyKeys(action.keys, onMac) : undefined;
}

/** The tooltip of a button whose action depends on a remembered choice. */
export function hintOf(action: ToolbarAction, context: MenuContext = NO_MENU_CONTEXT): string {
  const detached = context.detached ? DETACHED_HINTS[action.id] : undefined;
  if (detached) return detached;
  if (action.id === "sync") {
    return context.prefs.syncOrder === "pushThenPull" ? "Push, then pull" : "Pull, then push";
  }
  if (action.id === "pull" && context.prefs.pullScope === "all") {
    return "Fetch every remote, then bring the current remote's commits down";
  }
  return action.hint;
}

export function menuOf(id: string, context: MenuContext = NO_MENU_CONTEXT): MenuEntry[] {
  if (!context.detached) return plainMenuOf(id, context);
  return plainMenuOf(id, context).map((entry) =>
    entry.kind !== "separator" && DETACHED_HINTS[entry.id] ? { ...entry, hint: DETACHED_HINTS[entry.id] ?? entry.hint } : entry,
  );
}

function plainMenuOf(id: string, context: MenuContext): MenuEntry[] {
  switch (id) {
    case "pull":
      return pullMenu(context);
    case "push":
      return [
        item("push-defaults", "Push with Defaults", "No dialog: the current branch, with the options remembered for this repository"),
        item("push-to", "Push To…", "Choose the remote and the ref"),
      ];
    case "sync":
      return syncMenu(context);
    case "stash":
      return [
        item("stash-selection", "Stash Selection", "Stash the files selected in Files, after a look at the list"),
        item("quick-stash-all", "Quick Stash All", "Stash every change now, with Git's own message"),
        item("quick-stash-selection", "Quick Stash Selection", "Stash the selected files now, without asking"),
      ];
    case "rebase":
      return [
        item("rebase", "Rebase", "Replay HEAD on the selected commit"),
        item("rebase-i", "Interactive Rebase…", "Edit the list of commits first"),
      ];
    default:
      return [];
  }
}

/** Everything the rules read, recomputed whenever the selection in Graph, Files or
    Branches changes. */
export interface ToolbarFacts {
  repository: boolean;
  remote: boolean;
  /** The Working Tree row is selected in the graph, so Files shows the working tree. */
  onWorkingTree: boolean;
  /** Paths selected in Files that have unstaged changes. */
  markedUnstaged: readonly string[];
  /** Paths selected in Files that have staged changes. */
  markedStaged: readonly string[];
  /** Paths selected in Files with no change at all: listed by a filter over a clean tree. */
  markedUnchanged: readonly string[];
  unstaged: readonly string[];
  staged: readonly string[];
  /** The commit selected in Graph or through a ref in Branches. */
  commit: string | null;
  head: string | null;
  branch: boolean;
  /** HEAD is detached: Pull, Push and Sync adapt rather than turn off (`DETACHED_HINTS`). */
  detached: boolean;
  /** HEAD's branch tracks a remote branch, which Pull and Sync bring down. */
  upstream: boolean;
  /** Whether HEAD already contains `commit`; `undefined` while that is being asked. */
  merged: boolean | undefined;
  stashes: number;
  undo: boolean;
}

export const NO_FACTS: ToolbarFacts = {
  repository: false,
  remote: false,
  onWorkingTree: false,
  markedUnstaged: [],
  markedStaged: [],
  markedUnchanged: [],
  unstaged: [],
  staged: [],
  commit: null,
  head: null,
  branch: false,
  detached: false,
  upstream: false,
  merged: undefined,
  stashes: 0,
  undo: false,
};

export interface SelectionInput {
  marked: readonly string[];
  unstaged: readonly { path: string }[];
  staged: readonly { path: string }[];
  unchanged?: readonly { path: string }[];
  /** The ticks of each list by its title, when the Files list said: a partly staged file
      is a row of both, ticked in one. */
  bySection?: Readonly<Record<string, readonly string[]>> | null;
}

/** The selection split by list. A path left over from before a refresh matches neither. */
export function splitMarked(input: SelectionInput): {
  markedUnstaged: string[];
  markedStaged: string[];
  markedUnchanged: string[];
} {
  const unstaged = new Set(input.unstaged.map((file) => file.path));
  const staged = new Set(input.staged.map((file) => file.path));
  const unchanged = new Set((input.unchanged ?? []).map((file) => file.path));
  // One list without titles says `{}`: its ticks are the selection itself.
  const section = input.bySection && Object.keys(input.bySection).length > 0 ? input.bySection : null;
  const ticked = (title: string) => (section ? (section[title] ?? []) : input.marked);
  return {
    markedUnstaged: ticked("Unstaged").filter((path) => unstaged.has(path)),
    markedStaged: ticked("Staged").filter((path) => staged.has(path)),
    markedUnchanged: ticked("Unstaged").filter((path) => unchanged.has(path)),
  };
}

type Rule = (facts: ToolbarFacts) => string | undefined;

const needRepository: Rule = (f) => (f.repository ? undefined : "No repository is open");

const needRemote: Rule = (f) =>
  needRepository(f) ?? (f.remote ? undefined : "This repository has no remote");

/** A detached HEAD passes: Pull, Push and Sync adapt to it (`DETACHED_HINTS`, F-710). An
    unborn one does not. */
const needBranch: Rule = (f) =>
  needRemote(f) ?? (f.branch || f.detached ? undefined : "HEAD is not on a branch");

/** Sync without an upstream would push a branch Pull has nothing to merge into. Detached,
    it fetches and pushes what can go, and needs neither. */
const needUpstream: Rule = (f) =>
  needBranch(f) ?? (f.upstream || f.detached ? undefined : "The branch tracks no remote branch");

const needWorkingTree: Rule = (f) =>
  needRepository(f) ??
  (f.onWorkingTree ? undefined : "Select the Working Tree in the graph first");

const anyMarked = (f: ToolbarFacts) => f.markedUnstaged.length + f.markedStaged.length > 0;
/** Something is ticked, if only unchanged files: no action falls back to every file. */
const anyTicked = (f: ToolbarFacts) => anyMarked(f) || f.markedUnchanged.length > 0;

const needChanges: Rule = (f) =>
  needRepository(f) ??
  (f.unstaged.length + f.staged.length > 0 ? undefined : "The working tree is clean");

const needSelection: Rule = (f) =>
  needWorkingTree(f) ??
  (anyMarked(f)
    ? undefined
    : f.markedUnchanged.length > 0
      ? "The selected files have no changes"
      : "No file is selected in Files");

/** git stash needs a commit to stash against: before the first one it only says "You do
    not have the initial commit yet". */
const bornFirst =
  (rule: Rule): Rule =>
  (f) =>
    rule(f) ?? (f.head === null ? "Nothing is committed yet" : undefined);

const needCommit: Rule = (f) =>
  needRepository(f) ??
  (f.commit === null ? "Select a commit or a branch first" : undefined) ??
  (f.commit === f.head ? "HEAD itself is selected" : undefined);

const RULES: Record<string, Rule> = {
  // On a branch that tracks nothing Pull fetches every remote (R-552).
  pull: needBranch,
  // A branch without an upstream is pushed with --set-upstream (R-414).
  push: needBranch,
  "pull-defaults": needBranch,
  "push-defaults": needBranch,
  "push-to": needBranch,
  sync: needUpstream,
  "fetch-remote": needRemote,
  "fetch-remotes": needRemote,
  "pull-scope": needRemote,
  "delete-merged": needRemote,
  "sync-order": needRemote,
  stage: (f) =>
    needWorkingTree(f) ??
    (anyTicked(f)
      ? f.markedUnstaged.length > 0
        ? undefined
        : "The selected files have nothing to stage"
      : f.unstaged.length > 0
        ? undefined
        : "Nothing to stage"),
  unstage: (f) =>
    needWorkingTree(f) ??
    (anyTicked(f)
      ? f.markedStaged.length > 0
        ? undefined
        : "None of the selected files is staged"
      : f.staged.length > 0
        ? undefined
        : "Nothing is staged"),
  discard: (f) =>
    needWorkingTree(f) ??
    (f.markedUnstaged.length > 0 ? undefined : "Select the changes to discard in Files"),
  stash: bornFirst(needChanges),
  "quick-stash-all": bornFirst(needChanges),
  "stash-selection": bornFirst(needSelection),
  "quick-stash-selection": bornFirst(needSelection),
  "apply-stash": (f) => needRepository(f) ?? (f.stashes > 0 ? undefined : "There are no stashes"),
  merge: (f) =>
    needCommit(f) ??
    (f.merged === undefined
      ? "Checking whether HEAD already contains it…"
      : f.merged
        ? "HEAD already contains the selected commit"
        : undefined),
  rebase: needCommit,
  "rebase-i": needCommit,
  // The selected commit, or HEAD's: an orphan branch can still tag one it selects.
  tag: (f) => needRepository(f) ?? ((f.commit ?? f.head) === null ? "There is no commit to tag yet" : undefined),
  undo: (f) => needRepository(f) ?? (f.undo ? undefined : "Nothing to undo"),
};

/** Why the action cannot run, or `undefined` when it can. An unknown id is never offered;
    `fetch-remote:origin` follows the rule of `fetch-remote`. */
export function reasonOf(id: string, facts: ToolbarFacts): string | undefined {
  const rule = RULES[id] ?? RULES[id.split(":")[0] ?? ""];
  return rule ? rule(facts) : "Not built yet";
}

/** What the panels have not read yet since they came to this repository. */
export interface Unread {
  remotes: boolean;
  files: boolean;
  stashes: boolean;
  merged: boolean;
}

export const ALL_READ: Unread = { remotes: false, files: false, stashes: false, merged: false };

const NEEDS: Readonly<Record<string, keyof Unread>> = {
  pull: "remotes",
  push: "remotes",
  sync: "remotes",
  stage: "files",
  unstage: "files",
  discard: "files",
  stash: "files",
  "apply-stash": "stashes",
  merge: "merged",
};

/** The buttons drawn off. One whose answer is still being read keeps the look it had: going
    from one repository to another turned Pull, Push and Stage off and on again. */
export function buttonsOff(
  ids: readonly string[],
  facts: ToolbarFacts,
  unread: Unread,
  before: ReadonlySet<string>,
): Set<string> {
  return new Set(ids.filter((id) => {
    const needs = NEEDS[id];
    if (facts.repository && needs && unread[needs]) return before.has(id);
    return reasonOf(id, facts) !== undefined;
  }));
}

/** The files an action on the working tree applies to: the selection, or every file of
    the list when nothing is selected. */
export function targetsOf(
  action: "stage" | "unstage" | "discard" | "stash-selection",
  facts: ToolbarFacts,
): string[] {
  if (action === "stash-selection") {
    return [...new Set([...facts.markedUnstaged, ...facts.markedStaged])];
  }
  const all = action === "unstage" ? facts.staged : facts.unstaged;
  const marked = action === "unstage" ? facts.markedStaged : facts.markedUnstaged;
  if (action === "discard") return [...marked];
  return anyTicked(facts) ? [...marked] : [...all];
}

export function commitWindowPaths(facts: ToolbarFacts): string[] {
  return facts.onWorkingTree && facts.staged.length === 0 ? [...facts.markedUnstaged] : [];
}

export interface BranchLike {
  name: string;
  fullName: string;
  kind: "local" | "remote";
  oid: string;
  isHead: boolean;
}

/** What Merge and Rebase hand git for a branch. Its short name, which git writes into the
    merge message as it is — unless git would read another ref first: `refs/tags/<name>`
    comes before `refs/heads/<name>`, and both before `refs/remotes/<name>`, so "Merge topic"
    merged a tag `topic` with only a warning. Then the full ref. */
export function branchRevision(
  branch: Pick<BranchLike, "name" | "fullName" | "kind">,
  branches: readonly Pick<BranchLike, "name" | "kind">[],
  tags: readonly { name: string }[],
): string {
  const shadowed =
    tags.some((tag) => tag.name === branch.name) ||
    (branch.kind === "remote" && branches.some((other) => other.kind === "local" && other.name === branch.name));
  return shadowed ? branch.fullName : branch.name;
}

/** A local branch dragged onto another in Branches, as Merge and Rebase hand it to git. */
export function localRevision(name: string, branches: readonly BranchLike[], tags: readonly { name: string }[]): string {
  const branch = branches.find((entry) => entry.kind === "local" && entry.name === name);
  return branch ? branchRevision(branch, branches, tags) : name;
}

/** What Merge and Rebase name: a branch at the selected commit reads better in the merge
    message than a hash. A local branch wins over a remote one; HEAD's own is skipped. */
export function refAt(oid: string, branches: readonly BranchLike[], tags: readonly { name: string }[]): string {
  const at = branches.filter((branch) => branch.oid === oid && !branch.isHead);
  const branch = at.find((entry) => entry.kind === "local") ?? at.find((entry) => entry.kind === "remote");
  return branch ? branchRevision(branch, branches, tags) : oid;
}
