import { describe, expect, it } from "vitest";
import {
  ACTIONS,
  ALL_READ,
  buttonsOff,
  DEFAULT_LAYOUT,
  DETACHED_HINTS,
  actionOf,
  pullDoneText,
  pulledOutcome,
  pushDoneText,
  syncDoneText,
  hintOf,
  NO_FACTS,
  SEPARATOR,
  groupsOf,
  menuOf,
  NO_MENU_CONTEXT,
  type MenuContext,
  type MenuEntry,
  reasonOf,
  refAt,
  shortcutOfAction,
  branchRevision,
  localRevision,
  splitMarked,
  targetsOf,
  commitWindowPaths,
  type ToolbarFacts,
} from "./toolbar";

const HEAD = "a".repeat(40);
const OTHER = "b".repeat(40);

function facts(over: Partial<ToolbarFacts> = {}): ToolbarFacts {
  return { ...NO_FACTS, repository: true, head: HEAD, ...over };
}

function tree(over: Partial<ToolbarFacts> = {}): ToolbarFacts {
  return facts({ onWorkingTree: true, ...over });
}

describe("splitMarked", () => {
  it("sorts the selection into the list each path is in", () => {
    const split = splitMarked({
      marked: ["a.txt", "b.txt", "both.txt"],
      unstaged: [{ path: "a.txt" }, { path: "both.txt" }],
      staged: [{ path: "b.txt" }, { path: "both.txt" }],
    });
    expect(split.markedUnstaged).toEqual(["a.txt", "both.txt"]);
    expect(split.markedStaged).toEqual(["b.txt", "both.txt"]);
  });

  it("keeps an unchanged file a filter lists apart from the changes", () => {
    const split = splitMarked({
      marked: ["a.txt", "b.txt"],
      unstaged: [{ path: "b.txt" }],
      staged: [],
      unchanged: [{ path: "a.txt" }],
    });
    expect(split).toEqual({ markedUnstaged: ["b.txt"], markedStaged: [], markedUnchanged: ["a.txt"] });
  });

  it("drops a path that has left both lists since it was selected", () => {
    const split = splitMarked({ marked: ["gone.txt"], unstaged: [], staged: [] });
    expect(split).toEqual({ markedUnstaged: [], markedStaged: [], markedUnchanged: [] });
  });

  // A file partly staged, ticked in Unstaged only, was ticked for Unstage too: the list
  // said which paths were ticked, not in which of its lists.
  it("keeps a tick to the list it was made in, when the list says", () => {
    const split = splitMarked({
      marked: ["both.txt"],
      unstaged: [{ path: "both.txt" }],
      staged: [{ path: "both.txt" }],
      bySection: { Unstaged: ["both.txt"] },
    });
    expect(split).toEqual({ markedUnstaged: ["both.txt"], markedStaged: [], markedUnchanged: [] });
  });

  // With staged files shown in the one list it has no titled lists, so it says `{}`: two
  // ticked files of ten read as none ticked, and Stage staged all ten.
  it("takes the selection as it is when the list has no titled lists", () => {
    const split = splitMarked({
      marked: ["a.txt"],
      unstaged: [{ path: "a.txt" }, { path: "b.txt" }],
      staged: [],
      bySection: {},
    });
    expect(split).toEqual({ markedUnstaged: ["a.txt"], markedStaged: [], markedUnchanged: [] });
  });
});

describe("Stage", () => {
  it("needs the Working Tree, not a commit from history", () => {
    expect(reasonOf("stage", facts({ unstaged: ["a"], commit: OTHER }))).toMatch(/Working Tree/);
  });

  it("runs on selected unstaged files", () => {
    expect(reasonOf("stage", tree({ unstaged: ["a"], markedUnstaged: ["a"] }))).toBeUndefined();
  });

  it("runs on everything when nothing is selected and there is a change", () => {
    expect(reasonOf("stage", tree({ unstaged: ["a"] }))).toBeUndefined();
  });

  // A filter over a clean tree lists unchanged files: ticking only those left no selection,
  // and Stage fell back to every listed row.
  it("stays off, and stages nothing else, when only unchanged files are ticked", () => {
    const only = tree({ unstaged: ["ignored.log"], markedUnchanged: ["a.txt"] });
    expect(reasonOf("stage", only)).toBe("The selected files have nothing to stage");
    expect(targetsOf("stage", only)).toEqual([]);
    expect(reasonOf("stash-selection", only)).toBe("The selected files have no changes");
  });

  it("stays off when the selection holds only staged files", () => {
    expect(reasonOf("stage", tree({ unstaged: ["a"], staged: ["b"], markedStaged: ["b"] }))).toBe(
      "The selected files have nothing to stage",
    );
  });

  it("stays off on a clean tree", () => {
    expect(reasonOf("stage", tree())).toBe("Nothing to stage");
  });
});

describe("Unstage", () => {
  it("runs on selected staged files", () => {
    expect(reasonOf("unstage", tree({ staged: ["a"], markedStaged: ["a"] }))).toBeUndefined();
  });

  it("runs on the whole index when nothing is selected", () => {
    expect(reasonOf("unstage", tree({ staged: ["a"] }))).toBeUndefined();
  });

  it("stays off when the selected files are not staged", () => {
    expect(
      reasonOf("unstage", tree({ staged: ["b"], unstaged: ["a"], markedUnstaged: ["a"] })),
    ).toBe("None of the selected files is staged");
  });

  it("stays off with an empty index", () => {
    expect(reasonOf("unstage", tree({ unstaged: ["a"] }))).toBe("Nothing is staged");
  });
});

describe("Discard", () => {
  it("needs selected working-tree changes", () => {
    expect(reasonOf("discard", tree({ unstaged: ["a"], markedUnstaged: ["a"] }))).toBeUndefined();
  });

  it("does not throw away everything when nothing is selected", () => {
    expect(reasonOf("discard", tree({ unstaged: ["a"] }))).toMatch(/Select the changes/);
  });

  it("has nothing to discard in a file that is only staged", () => {
    expect(reasonOf("discard", tree({ staged: ["a"], markedStaged: ["a"] }))).toMatch(
      /Select the changes/,
    );
  });
});

describe("Merge", () => {
  it("needs a selected commit", () => {
    expect(reasonOf("merge", facts())).toBe("Select a commit or a branch first");
  });

  it("is off for HEAD itself", () => {
    expect(reasonOf("merge", facts({ commit: HEAD, merged: true }))).toBe("HEAD itself is selected");
  });

  it("is off for an ancestor of HEAD", () => {
    expect(reasonOf("merge", facts({ commit: OTHER, merged: true }))).toBe(
      "HEAD already contains the selected commit",
    );
  });

  it("waits while the ancestry is being asked", () => {
    expect(reasonOf("merge", facts({ commit: OTHER }))).toMatch(/Checking/);
  });

  it("runs for a commit HEAD does not contain", () => {
    expect(reasonOf("merge", facts({ commit: OTHER, merged: false }))).toBeUndefined();
  });
});

describe("Rebase", () => {
  it("runs for any commit other than HEAD", () => {
    expect(reasonOf("rebase", facts({ commit: OTHER, merged: true }))).toBeUndefined();
    expect(reasonOf("rebase-i", facts({ commit: OTHER }))).toBeUndefined();
  });

  it("is off for HEAD and without a selection", () => {
    expect(reasonOf("rebase", facts({ commit: HEAD }))).toBe("HEAD itself is selected");
    expect(reasonOf("rebase", facts())).toBe("Select a commit or a branch first");
  });
});

describe("the rest", () => {
  it("blames the missing repository before anything else", () => {
    for (const id of ["pull", "stage", "unstage", "discard", "merge", "rebase", "stash", "undo"]) {
      expect(reasonOf(id, NO_FACTS), id).toBe("No repository is open");
    }
  });

  it("needs a remote for the network actions", () => {
    expect(reasonOf("pull", facts())).toBe("This repository has no remote");
    expect(reasonOf("push", facts({ remote: true, branch: true }))).toBeUndefined();
  });

  // Unborn HEAD: nothing to pull into and nothing to push.
  it("pulls and syncs only on a branch or a detached HEAD", () => {
    for (const id of ["pull", "sync"]) {
      expect(reasonOf(id, facts({ remote: true })), id).toBe("HEAD is not on a branch");
      expect(reasonOf(id, facts({ remote: true, branch: true, upstream: true })), id).toBeUndefined();
    }
  });

  // F-710: detached, Pull fetches, Push sends what can go, Sync does both;
  // none of them is off. The rest never needed a branch.
  it("keeps every network action on for a detached HEAD", () => {
    const detached = facts({ remote: true, detached: true });
    for (const id of ["pull", "push", "sync", "pull-defaults", "push-defaults", "push-to", "fetch-remotes", "sync-order"]) {
      expect(reasonOf(id, detached), id).toBeUndefined();
    }
    expect(reasonOf("push", facts({ detached: true }))).toBe("This repository has no remote");
  });

  it("keeps the other buttons as they are on a branch", () => {
    const at = (over: Partial<ToolbarFacts>) => ({ ...over, detached: true, branch: false });
    expect(reasonOf("stage", tree(at({ unstaged: ["a"] })))).toBeUndefined();
    expect(reasonOf("stash", facts(at({ unstaged: ["a"] })))).toBeUndefined();
    expect(reasonOf("merge", facts(at({ commit: OTHER, merged: false })))).toBeUndefined();
    expect(reasonOf("rebase", facts(at({ commit: OTHER })))).toBeUndefined();
    expect(reasonOf("tag", facts(at({})))).toBeUndefined();
  });

  // Was off on a branch that tracks nothing (FS-030). Pull there fetches every remote
  // instead of failing (R-552); Sync would push as well, so it still wants an upstream.
  it("pulls a branch that tracks nothing, and syncs only one that tracks", () => {
    expect(reasonOf("pull", facts({ remote: true, branch: true }))).toBeUndefined();
    expect(reasonOf("sync", facts({ remote: true, branch: true }))).toBe("The branch tracks no remote branch");
  });

  // A branch without upstream is pushed with --set-upstream (R-414); only a detached HEAD
  // has nothing to push.
  it("pushes a branch whether or not it tracks one yet", () => {
    expect(reasonOf("push", facts({ remote: true }))).toBe("HEAD is not on a branch");
    expect(reasonOf("push", facts({ remote: true, branch: true }))).toBeUndefined();
  });

  it("never offers an action it does not know", () => {
    expect(reasonOf("teleport", facts())).toBe("Not built yet");
  });
});

describe("targetsOf", () => {
  it("stages the selection when there is one", () => {
    expect(targetsOf("stage", tree({ unstaged: ["a", "b"], markedUnstaged: ["b"] }))).toEqual([
      "b",
    ]);
  });

  it("stages everything unstaged when nothing is selected", () => {
    expect(targetsOf("stage", tree({ unstaged: ["a", "b"] }))).toEqual(["a", "b"]);
  });

  it("unstages the whole index when nothing is selected", () => {
    expect(targetsOf("unstage", tree({ staged: ["c"] }))).toEqual(["c"]);
  });

  it("discards only what is selected", () => {
    expect(targetsOf("discard", tree({ unstaged: ["a", "b"], markedUnstaged: ["a"] }))).toEqual([
      "a",
    ]);
  });
});

describe("refAt", () => {
  const branch = (name: string, kind: "local" | "remote", oid: string, isHead = false) => ({
    name,
    fullName: kind === "local" ? `refs/heads/${name}` : `refs/remotes/${name}`,
    kind,
    oid,
    isHead,
  });
  const branches = [branch("main", "local", HEAD, true), branch("origin/topic", "remote", OTHER), branch("topic", "local", OTHER)];

  it("names the local branch at the commit", () => {
    expect(refAt(OTHER, branches, [])).toBe("topic");
  });

  it("falls back to the hash when no branch points there", () => {
    expect(refAt("c".repeat(40), branches, [])).toBe("c".repeat(40));
  });

  it("skips HEAD's own branch", () => {
    expect(refAt(HEAD, branches, [])).toBe(HEAD);
  });

  // Git reads refs/tags/<name> before refs/heads/<name>: with a tag `topic` on an older
  // commit, Merge "topic" merged the tag and said only "Already up to date".
  it("names the branch in full when a tag of that name would be read first", () => {
    expect(refAt(OTHER, branches, [{ name: "topic" }])).toBe("refs/heads/topic");
  });

  it("names a remote branch in full when a local branch or tag shares its name", () => {
    const remoteOnly = [branch("origin/topic", "remote", OTHER), branch("origin/topic", "local", "c".repeat(40))];
    expect(refAt(OTHER, remoteOnly, [])).toBe("refs/remotes/origin/topic");
    expect(refAt(OTHER, [branch("origin/topic", "remote", OTHER)], [{ name: "origin/topic" }])).toBe(
      "refs/remotes/origin/topic",
    );
    expect(refAt(OTHER, [branch("origin/topic", "remote", OTHER)], [])).toBe("origin/topic");
  });
});

describe("localRevision", () => {
  // Dragging topic onto main in Branches merged a tag topic just the same.
  it("names a dragged local branch in full when a tag of that name would be read first", () => {
    const topic = { name: "topic", fullName: "refs/heads/topic", kind: "local" as const, oid: OTHER, isHead: false };
    expect(localRevision("topic", [topic], [{ name: "topic" }])).toBe("refs/heads/topic");
    expect(localRevision("topic", [topic], [])).toBe("topic");
    expect(localRevision("gone", [topic], [])).toBe("gone");
  });
});

describe("branchRevision", () => {
  it("keeps the short name git writes into the merge message while it is unambiguous", () => {
    const topic = { name: "topic", fullName: "refs/heads/topic", kind: "local" as const };
    expect(branchRevision(topic, [], [])).toBe("topic");
    expect(branchRevision(topic, [], [{ name: "topic" }])).toBe("refs/heads/topic");
  });
});

describe("groupsOf", () => {
  it("splits the default layout into its four groups", () => {
    const groups = groupsOf(DEFAULT_LAYOUT).map((group) => group.map((action) => action.id));
    expect(groups).toEqual([
      ["pull", "push", "sync"],
      ["stage", "unstage", "discard"],
      ["stash", "apply-stash", "merge", "rebase", "tag"],
      ["undo"],
    ]);
  });

  it("drops unknown ids and the groups they leave empty", () => {
    const groups = groupsOf(["teleport", SEPARATOR, SEPARATOR, "pull", SEPARATOR]);
    expect(groups.map((group) => group.map((action) => action.id))).toEqual([["pull"]]);
  });
});

describe("every button", () => {
  it("has a rule, so none of them can be on while its state says off", () => {
    for (const action of ACTIONS) {
      expect(reasonOf(action.id, NO_FACTS), action.id).not.toBe("Not built yet");
    }
  });

  it("has a menu exactly when it is a split button", () => {
    for (const action of ACTIONS) {
      expect(menuOf(action.id).length > 0, action.id).toBe(Boolean(action.split));
    }
  });
});

describe("the Pull menu", () => {
  const menu = (over: Partial<MenuContext> = {}) =>
    menuOf("pull", { ...NO_MENU_CONTEXT, remotes: ["origin", "custom-controls", "beta"], current: "origin", ...over });
  const labels = (entries: MenuEntry[]) =>
    entries.map((entry) => (entry.kind === "separator" ? "—" : entry.label));

  it("lists Pull, the fetches with the current remote first, Fetch All, then the options", () => {
    expect(labels(menu())).toEqual([
      "Pull with Defaults",
      "—",
      "Fetch 'origin' (current)",
      "Fetch 'beta'",
      "Fetch 'custom-controls'",
      "Fetch All",
      "—",
      "Pull Uses the Current Remote",
      "Pull Uses All Remotes",
      "—",
      "Delete Merged Branches after Pull",
    ]);
  });

  it("builds one fetch per remote of the repository", () => {
    const ids = menu({ remotes: ["upstream"], current: "upstream" })
      .filter((entry) => entry.kind === "item")
      .map((entry) => entry.id);
    expect(ids).toEqual(["pull-defaults", "fetch-remote:upstream", "fetch-remotes"]);
  });

  it("ticks the remembered choices", () => {
    const checked = menu({
      prefs: { ...NO_MENU_CONTEXT.prefs, pullScope: "all", deleteMergedAfterPull: true },
    })
      .flatMap((entry) => (entry.kind === "radio" || entry.kind === "check" ? [entry] : []))
      .filter((entry) => entry.checked)
      .map((entry) => entry.id);
    expect(checked).toEqual(["pull-scope:all", "delete-merged"]);
  });

  it("offers a per-remote fetch under the fetch rule", () => {
    expect(reasonOf("fetch-remote:origin", facts({ remote: true }))).toBeUndefined();
    expect(reasonOf("fetch-remote:origin", facts())).toBe("This repository has no remote");
  });
});

describe("the Sync menu", () => {
  const sync = actionOf("sync")!;
  const withOrder = (syncOrder: "pullThenPush" | "pushThenPull"): MenuContext => ({
    ...NO_MENU_CONTEXT,
    prefs: { ...NO_MENU_CONTEXT.prefs, syncOrder },
  });

  it("offers both orders, the remembered one ticked", () => {
    expect(menuOf("sync", withOrder("pullThenPush"))).toEqual([
      expect.objectContaining({ id: "sync-order:pushThenPull", label: "Push, then Pull", checked: false }),
      expect.objectContaining({ id: "sync-order:pullThenPush", label: "Pull, then Push", checked: true }),
    ]);
  });

  it("says in the tooltip what the button will do", () => {
    expect(hintOf(sync, withOrder("pullThenPush"))).toBe("Pull, then push");
    expect(hintOf(sync, withOrder("pushThenPull"))).toBe("Push, then pull");
  });

  it("needs a remote like the rest of Sync", () => {
    expect(reasonOf("sync-order:pushThenPull", facts())).toBe("This repository has no remote");
  });
});

describe("the Stash menu", () => {
  it("offers Stash Selection and the two quick stashes; the button itself is Stash All", () => {
    expect(menuOf("stash").map((entry) => (entry.kind === "separator" ? "—" : entry.label))).toEqual([
      "Stash Selection",
      "Quick Stash All",
      "Quick Stash Selection",
    ]);
  });

  it("turns the selection entries off without a file selected in Files", () => {
    const none = tree({ unstaged: ["a"] });
    expect(reasonOf("stash-selection", none)).toBe("No file is selected in Files");
    expect(reasonOf("quick-stash-selection", none)).toBe("No file is selected in Files");
    expect(reasonOf("quick-stash-all", none)).toBeUndefined();
  });

  it("stashes a selected file once even when it is in both lists", () => {
    const both = tree({ unstaged: ["a", "b"], staged: ["a"], markedUnstaged: ["a"], markedStaged: ["a"] });
    expect(targetsOf("stash-selection", both)).toEqual(["a"]);
    expect(reasonOf("stash-selection", both)).toBeUndefined();
  });

  it("has nothing to stash on a clean tree", () => {
    expect(reasonOf("stash", tree())).toBe("The working tree is clean");
    expect(reasonOf("quick-stash-all", tree())).toBe("The working tree is clean");
  });
});

describe("the Push menu", () => {
  it("offers Push with Defaults and Push To…", () => {
    expect(menuOf("push").map((entry) => (entry.kind === "separator" ? "—" : entry.id))).toEqual([
      "push-defaults",
      "push-to",
    ]);
  });

  it("needs HEAD on a branch for Push To…", () => {
    expect(reasonOf("push-to", facts({ remote: true }))).toBe("HEAD is not on a branch");
    expect(reasonOf("push-to", facts({ remote: true, branch: true }))).toBeUndefined();
  });
});

describe("Apply Stash", () => {
  it("sits beside Stash", () => {
    const at = DEFAULT_LAYOUT.indexOf("stash");
    expect(DEFAULT_LAYOUT[at + 1]).toBe("apply-stash");
  });

  it("is off without a stash and on with one", () => {
    expect(reasonOf("apply-stash", facts())).toBe("There are no stashes");
    expect(reasonOf("apply-stash", facts({ stashes: 2 }))).toBeUndefined();
  });
});

// The Stash button said Ctrl+S after Stash All moved to another key.
describe("shortcutOfAction", () => {
  const keys = { stash: "CmdOrCtrl+Shift+H", pull: "CmdOrCtrl+Shift+U", synchronize: "" };
  const action = (id: string) => ACTIONS.find((entry) => entry.id === id)!;

  it("shows the key of the button's command as the keymap has it", () => {
    expect(shortcutOfAction(action("stash"), keys, false)).toBe("Ctrl+Shift+H");
    expect(shortcutOfAction(action("pull"), keys, true)).toBe("⇧⌘U");
  });

  it("shows no key for a command whose key was removed", () => {
    expect(shortcutOfAction(action("sync"), keys, false)).toBeUndefined();
  });

  it("shows the page's own key for Discard, which no menu item has", () => {
    expect(shortcutOfAction(action("discard"), keys, false)).toBe("Ctrl+Z");
    expect(shortcutOfAction(action("discard"), keys, true)).toBe("⌘Z");
  });

  it("shows nothing for a button without a key", () => {
    expect(shortcutOfAction(action("merge"), keys, false)).toBeUndefined();
  });
});

// Right after git init, Tag answered with an error notification ("There is no commit to tag
// yet") and Stash with git's "You do not have the initial commit yet"; Ctrl+S on a clean tree
// opened Stash All only for git to say there was nothing to stash.
describe("before the first commit and on a clean tree", () => {
  const unborn = (over: Partial<ToolbarFacts> = {}) => facts({ head: null, unstaged: ["a.txt"], ...over });

  it("has nothing to tag until there is a commit, selected or at HEAD", () => {
    expect(reasonOf("tag", unborn())).toBe("There is no commit to tag yet");
    expect(reasonOf("tag", unborn({ commit: OTHER }))).toBeUndefined();
    expect(reasonOf("tag", facts())).toBeUndefined();
  });

  it("stashes nothing before the first commit", () => {
    for (const id of ["stash", "quick-stash-all"]) {
      expect(reasonOf(id, unborn()), id).toBe("Nothing is committed yet");
    }
    const ticked = unborn({ onWorkingTree: true, markedUnstaged: ["a.txt"] });
    for (const id of ["stash-selection", "quick-stash-selection"]) {
      expect(reasonOf(id, ticked), id).toBe("Nothing is committed yet");
    }
  });

  it("stashes nothing from a clean tree, wherever Stash All is asked for", () => {
    expect(reasonOf("stash", facts())).toBe("The working tree is clean");
    expect(reasonOf("stash", facts({ unstaged: ["a.txt"] }))).toBeUndefined();
  });
});

describe("Pull and Push with defaults", () => {
  it("run without a dialog and need a branch like the buttons", () => {
    for (const id of ["pull-defaults", "push-defaults"]) {
      expect(reasonOf(id, facts({ remote: true })), id).toBe("HEAD is not on a branch");
      expect(reasonOf(id, facts({ remote: true, branch: true })), id).toBeUndefined();
    }
  });
});

// F-710: on a detached HEAD the tooltips and the notification say what Pull, Push and
// Sync actually do.
describe("detached HEAD", () => {
  const detached: MenuContext = { ...NO_MENU_CONTEXT, detached: true };
  const hint = (id: string, context = detached) => hintOf(actionOf(id)!, context);

  it("states the adapted behavior in the tooltips", () => {
    expect(hint("pull")).toBe("Detached HEAD: Pull will only fetch");
    expect(hint("push")).toBe(
      "Detached HEAD: Push sends every branch ahead of its upstream; with none, it asks where to push HEAD",
    );
    expect(hint("sync")).toMatch(/^Detached HEAD: Sync will only fetch/);
    expect(hint("stage")).toBe(actionOf("stage")!.hint);
    expect(hint("pull", NO_MENU_CONTEXT)).toBe(actionOf("pull")!.hint);
  });

  it("states it in the dropdown items too", () => {
    const hintIn = (menu: string, id: string) =>
      menuOf(menu, detached).find((entry): entry is Extract<MenuEntry, { id: string }> => "id" in entry && entry.id === id)
        ?.hint;
    expect(hintIn("pull", "pull-defaults")).toBe(DETACHED_HINTS["pull-defaults"]);
    expect(hintIn("push", "push-defaults")).toBe(DETACHED_HINTS["push-defaults"]);
    expect(hintIn("push", "push-to")).toBe(DETACHED_HINTS["push-to"]);
    expect(hintIn("pull", "fetch-remotes")).toBe("Update the refs of every remote of this repository");
  });

  it("reports what was done", () => {
    expect(pullDoneText("fetchedDetached")).toBe("Fetched only — HEAD is detached");
    expect(pullDoneText("pulled")).toBe("Pull succeeded");
    expect(pullDoneText("rebased")).toBe("Pull (Rebase) succeeded.");
    expect(pullDoneText("upstreamGone")).toBeNull();
    const pulled = { notes: { remote: "o", diverged: [] }, stashNeeded: false, integrated: null, upstreamGone: false };
    expect(pulledOutcome({ ...pulled, integrated: "rebase" })).toBe("rebased");
    expect(pulledOutcome({ ...pulled, integrated: "merge" })).toBe("merged");
    expect(pulledOutcome({ ...pulled, upstreamGone: true })).toBe("upstreamGone");
    expect(pulledOutcome(pulled)).toBe("pulled");
    expect(pushDoneText(null)).toBe("Push succeeded");
    expect(pushDoneText({ branches: ["topic"] })).toBe("Pushed topic — HEAD is detached");
    expect(pushDoneText({ branches: [] })).toBeNull();
    expect(syncDoneText({ branches: ["topic"] })).toBe("Fetched only; pushed topic — HEAD is detached");
    expect(syncDoneText({ branches: [] })).toBe("Fetched only, nothing to push — HEAD is detached");
  });
});

describe("buttonsOff", () => {
  const ids = ["pull", "stage", "apply-stash", "merge", "tag"];
  const leaving = { ...NO_FACTS, repository: true, onWorkingTree: true, branch: true, head: HEAD };
  const waiting = { remotes: true, files: true, stashes: true, merged: false };

  it("keeps the look of a button until the next repository's answer for it is in", () => {
    const before = new Set(["apply-stash", "merge"]);
    expect(buttonsOff(ids, leaving, waiting, before)).toEqual(before);

    const read = { ...leaving, remote: true };
    expect(buttonsOff(ids, read, { ...waiting, remotes: false }, before).has("pull")).toBe(false);
    expect(buttonsOff(ids, read, ALL_READ, before)).toEqual(new Set(["stage", "apply-stash", "merge"]));
  });

  it("turns everything off when no repository is left", () => {
    expect(buttonsOff(ids, NO_FACTS, waiting, new Set())).toEqual(new Set(ids));
  });
});

describe("commitWindowPaths", () => {
  it("ticks the selected working-tree files when the index is empty", () => {
    expect(commitWindowPaths(tree({ unstaged: ["a", "b"], markedUnstaged: ["b"] }))).toEqual(["b"]);
  });

  it("leaves the window to the index once something is staged", () => {
    expect(commitWindowPaths(tree({ unstaged: ["a"], staged: ["c"], markedUnstaged: ["a"] }))).toEqual([]);
  });

  it("ticks nothing without a selection", () => {
    expect(commitWindowPaths(tree({ unstaged: ["a"] }))).toEqual([]);
  });
});
