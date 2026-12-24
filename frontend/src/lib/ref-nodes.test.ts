import { describe, expect, it } from "vitest";
import type { Branch, CommitRow, Head, StashEntry, Tag, WorktreeEntry } from "$lib/ipc";
import {
  buildRefTree,
  checkState,
  defaultVisible,
  foldedWhileFiltering,
  foldsWhileFiltering,
  leavesUnder,
  tickStates,
  toggleNode,
  visibleTips,
  type RefNode,
  type RefTreeInput,
} from "./ref-nodes";
import { NO_FILTER_FOLDS, flatten, toggleFilterFold } from "./tree";

const OID = "a".repeat(40);

/** The remote-tracking branch an upstream names; without it the upstream is gone. */
function tracking(name: string): Branch {
  return branch(name, { kind: "remote", fullName: `refs/remotes/${name}` });
}

function branch(name: string, over: Partial<Branch> = {}): Branch {
  return {
    name,
    fullName: `refs/heads/${name}`,
    kind: "local",
    oid: OID,
    isHead: false,
    upstream: null, pushRemote: null, pushTarget: null,
    ahead: 0,
    behind: 0,
    ...over,
  };
}

function tag(name: string, over: Partial<Tag> = {}): Tag {
  return {
    name,
    fullName: `refs/tags/${name}`,
    oid: OID,
    isAnnotated: false,
    pointsToCommit: true,
    ...over,
  };
}

function stash(index: number): StashEntry {
  return { index, oid: OID, message: `WIP ${index}`, timestamp: 0 };
}

function lost(oid: string): CommitRow {
  return {
    oid,
    parents: [],
    summary: "orphan",
    authorName: "a",
    authorEmail: "a@b",
    timestamp: 0,
    tzOffsetMinutes: 0,
  };
}

const head: Head = { kind: "branch", name: "master", oid: OID };

function input(over: Partial<RefTreeInput> = {}): RefTreeInput {
  return {
    head,
    branches: [],
    tags: [],
    stashes: [],
    lost: [],
    remoteUrls: {},
    collapsed: new Set(),
    filter: "",
    ...over,
  };
}

const ids = (nodes: RefNode[]) => nodes.map((node) => node.id);

describe("buildRefTree", () => {
  it("puts HEAD on the first row with its short oid", () => {
    const [first] = buildRefTree(input());
    expect(first?.id).toBe("HEAD");
    expect(first?.label).toContain(OID.slice(0, 7));
  });

  it("groups local branches under one heading with a count", () => {
    const nodes = buildRefTree(input({ branches: [branch("master"), branch("topic")] }));
    const group = nodes.find((node) => node.id === "group:local");
    expect(group?.label).toBe("Local Branches (2)");
  });

  it("flags the checked-out branch as current", () => {
    const nodes = buildRefTree(input({ branches: [branch("master", { isHead: true })] }));
    expect(nodes.find((node) => node.id === "local:master")?.current).toBe(true);
  });

  // #11: the blue triangles in front of branches are gone; folders carry an icon instead.
  it("puts no marker in front of a remote or an idle branch", () => {
    const remote = branch("origin/master", { kind: "remote", fullName: "refs/remotes/origin/master" });
    const nodes = buildRefTree(input({ branches: [remote, branch("topic")] }));
    expect(nodes.find((node) => node.id === "remote:origin/master")?.current).toBeUndefined();
    expect(nodes.find((node) => node.id === "local:topic")?.current).toBeUndefined();
  });

  it("says nothing of a branch level with its upstream", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("master", { upstream: "origin/master" }), tracking("origin/master")] }),
    );
    const node = nodes.find((n) => n.id === "local:master");
    expect(node?.detail).toBeUndefined();
    expect(node?.status).toBeUndefined();
    expect(node?.branch?.ahead).toBe(0);
  });

  // Fetch prunes the remote-tracking branch, the config still names it: `[origin/x: gone]`.
  it("says an upstream deleted on the server is gone, not level", () => {
    const nodes = buildRefTree(input({ branches: [branch("feature", { upstream: "origin/feature" })] }));
    expect(nodes.find((node) => node.id === "local:feature")?.detail).toBe("origin: gone");
  });

  it("names a lost local upstream whole: the start of its name is no remote", () => {
    const branches = [branch("topic", { upstream: "feature/x" }), branch("other", { upstream: "origin/other" })];
    const nodes = buildRefTree(input({ branches, remotes: ["origin"] }));
    expect(nodes.find((node) => node.id === "local:topic")?.detail).toBe("feature/x: gone");
    expect(nodes.find((node) => node.id === "local:other")?.detail).toBe("origin: gone");
  });

  it("keeps the counts and the gray status for divergence", () => {
    const diverged = branch("master", { upstream: "origin/master", ahead: 2, behind: 1 });
    const nodes = buildRefTree(input({ branches: [diverged, tracking("origin/master")] }));
    const node = nodes.find((n) => n.id === "local:master");
    expect(node?.detail).toBeUndefined();
    expect(node?.status).toBe("><origin");
  });

  // F-949: a squash or rebase merge leaves no ancestry; the mark says which it was.
  it("marks a local branch HEAD took in by squash, and drops the mark once the tip moves", () => {
    const merges = [
      { name: "topic", oid: OID, kind: "squash" as const },
      { name: "moved", oid: "b".repeat(40), kind: "rebase" as const },
    ];
    const nodes = buildRefTree(input({ branches: [branch("topic"), branch("moved"), branch("plain")], merges }));
    const topic = nodes.find((n) => n.id === "local:topic");
    expect(topic?.merged).toBe("merged by squash");
    expect(topic?.mergedHint).toContain("force");
    expect(nodes.find((n) => n.id === "local:moved")?.merged).toBeUndefined();
    expect(nodes.find((n) => n.id === "local:plain")?.merged).toBeUndefined();
  });

  // F-040: the message and the date, as the stash list had them before the one tree (R-47).
  it("leads a stash with its date and time in gray, then its message, nothing on the right", () => {
    const made = new Date(2026, 8, 20, 17, 5).getTime() / 1000;
    const morning = new Date(2026, 8, 21, 0, 30).getTime() / 1000;
    const nodes = buildRefTree(
      input({
        stashes: [
          { index: 0, oid: OID, message: "On main: wip", timestamp: made },
          { index: 1, oid: "b".repeat(40), message: "early", timestamp: morning },
        ],
      }),
    );
    const stash = nodes.find((node) => node.id === `stash:${OID}`);
    expect(stash?.label).toBe("On main: wip");
    expect(stash?.lead).toBe("20/09/26 05:05 PM:");
    expect(stash?.detail).toBeUndefined();
    expect(nodes.find((node) => node.id === `stash:${"b".repeat(40)}`)?.lead).toBe("21/09/26 12:30 AM:");
  });

  it("lays a lost commit out as a stash: its date and time, then its subject", () => {
    const oid = "d".repeat(40);
    const row = { ...lost(oid), summary: "dropped work", timestamp: new Date(2026, 8, 20, 17, 5).getTime() / 1000 };
    const node = buildRefTree(input({ lost: [row] })).find((each) => each.id === `lost:${oid}`);
    expect([node?.lead, node?.label, node?.detail]).toEqual(["20/09/26 05:05 PM:", "dropped work", undefined]);
  });

  // F-042: the tag list marked annotated tags; the one tree dropped the marker (R-47).
  it("tells an annotated tag from a lightweight one", () => {
    const nodes = buildRefTree(input({ tags: [tag("v1", { isAnnotated: true }), tag("v2")] }));
    const detail = (name: string) => nodes.find((node) => node.id === `tag:${name}`)?.detail;
    expect(detail("v1")).toBe("annotated");
    expect(detail("v2")).toBeUndefined();
  });

  it("shows the remote url beside its name", () => {
    const remote = branch("origin/master", { kind: "remote", fullName: "refs/remotes/origin/master" });
    const nodes = buildRefTree(
      input({ branches: [remote], remoteUrls: { origin: "git@github.com:x/y.git" } }),
    );
    const group = nodes.find((node) => node.id === "remote-group:origin");
    expect(group?.label).toBe("origin (1)");
    expect(group?.detail).toBe("git@github.com:x/y.git");
  });

  it("gives tags, stashes and lost commits their own groups", () => {
    const nodes = buildRefTree(
      input({ tags: [tag("v1")], stashes: [stash(0)], lost: [lost("b".repeat(40))] }),
    );
    expect(ids(nodes)).toContain("group:tags");
    expect(ids(nodes)).toContain("group:stashes");
    expect(ids(nodes)).toContain("group:lost");
  });

  it("leaves out a group that has nothing in it", () => {
    expect(ids(buildRefTree(input()))).not.toContain("group:tags");
  });

  it("builds the whole tree; hiding is the folding step's job", () => {
    const collapsed = new Set(["group:local"]);
    const nodes = buildRefTree(input({ branches: [branch("master")], collapsed }));
    expect(ids(nodes)).toContain("group:local");
    expect(ids(nodes)).toContain("local:master");
  });

  // The reported case: folding Tags took its ticks with it, because the rows were not
  // built at all and the heading counted nothing under it (R-158).
  it("builds the rows of a folded Tags, Stashes and Lost group too", () => {
    const collapsed = new Set(["group:tags", "group:stashes", "group:lost"]);
    const nodes = buildRefTree(
      input({ tags: [tag("v1")], stashes: [stash(0)], lost: [lost("c".repeat(40))], collapsed }),
    );
    expect(ids(nodes)).toEqual(
      expect.arrayContaining(["tag:v1", `stash:${OID}`, `lost:${"c".repeat(40)}`]),
    );
  });

  it("hides the children of a collapsed group but keeps the group", () => {
    const collapsed = new Set(["group:local"]);
    const rows = flatten(buildRefTree(input({ branches: [branch("master")] })), collapsed);
    expect(ids(rows)).toContain("group:local");
    expect(ids(rows)).not.toContain("local:master");
  });

  /** The reported symptom: a folder's caret changed its glyph and nothing else. */
  it("folds a folder inside a group, not only the group", () => {
    const nodes = buildRefTree(input({ branches: [branch("feature/auth/login")] }));
    const folder = nodes.find((node) => node.kind === "folder");
    const rows = flatten(nodes, new Set([folder?.id ?? ""]));

    expect(ids(rows)).toContain(folder?.id);
    expect(ids(rows)).not.toContain("local:feature/auth/login");
    expect(ids(rows)).toContain("group:local");
  });

  it("splits a slashed branch name into folders", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("feature/auth/login"), branch("feature/ui")] }),
    );
    const labels = nodes.filter((node) => node.kind === "folder").map((node) => node.label);
    expect(labels).toEqual(["feature", "auth"]);
  });

  it("keeps a branch whose name matches the filter and drops the rest", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("master"), branch("topic")], filter: "top" }),
    );
    expect(ids(nodes)).toContain("local:topic");
    expect(ids(nodes)).not.toContain("local:master");
  });

  it("matches a filter against the oid too", () => {
    const nodes = buildRefTree(input({ branches: [branch("master")], filter: OID.slice(0, 6) }));
    expect(ids(nodes)).toContain("local:master");
  });
});

describe("leavesUnder", () => {
  it("does not let a folder claim the branches of the folder next to it", () => {
    const nodes = buildRefTree(input({ branches: [branch("fix/a"), branch("feat/b")] }));
    expect(leavesUnder(nodes, "folder:local/fix")).toEqual(["local:fix/a"]);
    expect(leavesUnder(nodes, "folder:local/feat")).toEqual(["local:feat/b"]);
  });

  it("leaves out a tag that points at no commit", () => {
    const nodes = buildRefTree(
      input({ tags: [tag("v1"), tag("v-tree", { pointsToCommit: false })] }),
    );
    expect(leavesUnder(nodes, "group:tags")).toEqual(["tag:v1"]);
  });

  it("lists every tickable row inside a group", () => {
    const nodes = buildRefTree(input({ branches: [branch("a"), branch("b")] }));
    expect(leavesUnder(nodes, "group:local")).toEqual(["local:a", "local:b"]);
  });

  it("treats a leaf as containing itself", () => {
    const nodes = buildRefTree(input({ branches: [branch("a")] }));
    expect(leavesUnder(nodes, "local:a")).toEqual(["local:a"]);
  });
});

describe("checkState", () => {
  const nodes = buildRefTree(input({ branches: [branch("a"), branch("b")] }));

  it("is off when nothing under it is ticked", () => {
    expect(checkState(nodes, "group:local", new Set())).toBe("off");
  });

  it("is on when everything under it is ticked", () => {
    expect(checkState(nodes, "group:local", new Set(["local:a", "local:b"]))).toBe("on");
  });

  it("is mixed when only some are", () => {
    expect(checkState(nodes, "group:local", new Set(["local:a"]))).toBe("mixed");
  });
});

describe("toggleNode", () => {
  const nodes = buildRefTree(input({ branches: [branch("a"), branch("b")] }));

  it("ticks a single row", () => {
    expect([...toggleNode(nodes, "local:a", new Set())]).toEqual(["local:a"]);
  });

  it("unticks a row that was ticked", () => {
    expect(toggleNode(nodes, "local:a", new Set(["local:a"])).size).toBe(0);
  });

  it("ticks the whole group when the group was empty", () => {
    const next = toggleNode(nodes, "group:local", new Set());
    expect([...next].sort()).toEqual(["local:a", "local:b"]);
  });

  // The standard three-state box: empty → all, mixed → all, all → none. The heading is
  // never stored; each step is read back from the children (R-158).
  it("fills a mixed group, and empties a full one", () => {
    let ticked: ReadonlySet<string> = new Set(["local:a"]);
    expect(checkState(nodes, "group:local", ticked)).toBe("mixed");

    ticked = toggleNode(nodes, "group:local", ticked);
    expect([...ticked].sort()).toEqual(["local:a", "local:b"]);
    expect(checkState(nodes, "group:local", ticked)).toBe("on");

    ticked = toggleNode(nodes, "group:local", ticked);
    expect(ticked.size).toBe(0);
    expect(checkState(nodes, "group:local", ticked)).toBe("off");

    ticked = toggleNode(nodes, "group:local", ticked);
    expect(checkState(nodes, "group:local", ticked)).toBe("on");
  });

  it("reads a folded group's state from its children, not from the rows on screen", () => {
    const folded = buildRefTree(
      input({ tags: [tag("v1"), tag("v2")], collapsed: new Set(["group:tags"]) }),
    );
    expect(checkState(folded, "group:tags", new Set(["tag:v1"]))).toBe("mixed");
  });

  it("makes a group mixed when one branch in a nested folder is ticked", () => {
    const nested = buildRefTree(input({ branches: [branch("fix/a"), branch("main")] }));
    const ticked = toggleNode(nested, "local:fix/a", new Set());
    expect(checkState(nested, "folder:local/fix", ticked)).toBe("on");
    expect(checkState(nested, "group:local", ticked)).toBe("mixed");
  });

  it("never ticks a tag that points at no commit, alone or with its group", () => {
    const withTree = buildRefTree(
      input({ tags: [tag("v1"), tag("v-tree", { pointsToCommit: false })] }),
    );
    expect(toggleNode(withTree, "tag:v-tree", new Set()).size).toBe(0);
    const all = toggleNode(withTree, "group:tags", new Set());
    expect([...all]).toEqual(["tag:v1"]);
    expect(checkState(withTree, "group:tags", all)).toBe("on");
  });

  it("leaves rows outside the group alone", () => {
    const withTag = buildRefTree(input({ branches: [branch("a")], tags: [tag("v1")] }));
    const next = toggleNode(withTag, "group:local", new Set(["tag:v1"]));
    expect(next.has("tag:v1")).toBe(true);
  });
});

describe("visibleTips", () => {
  it("turns ticked ids into revisions the backend can resolve", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("master")], tags: [tag("v1")], stashes: [stash(2)] }),
    );
    const ticked = new Set(["HEAD", "local:master", "tag:v1", `stash:${OID}`]);
    expect(visibleTips(nodes, ticked).sort()).toEqual([
      "HEAD",
      "refs/heads/master",
      "refs/tags/v1",
      OID,
    ].sort());
  });

  // `stash@{0}` ticked, then a new stash: the box and the commits drawn went to the new one.
  it("keeps a tick on the stash it was made on when the numbers move", () => {
    const wip = { index: 0, oid: "1".repeat(40), message: "wip", timestamp: 0 };
    const ticked = new Set(
      buildRefTree(input({ stashes: [wip] })).filter((node) => node.kind === "stash").map((node) => node.id),
    );
    const next = { index: 0, oid: "2".repeat(40), message: "next", timestamp: 1 };
    const pushed = buildRefTree(input({ stashes: [next, { ...wip, index: 1 }] }));
    expect(visibleTips(pushed, ticked)).toEqual([wip.oid]);
    expect(visibleTips(buildRefTree(input({ stashes: [next] })), ticked)).toEqual([]);
  });

  it("tells apart one stash commit stored twice", () => {
    const nodes = buildRefTree(input({ stashes: [stash(0), stash(1), stash(2)] }));
    const rows = ids(nodes).filter((id) => id.startsWith("stash:"));
    expect(new Set(rows).size).toBe(3);
  });

  it("sends a lost commit as its raw oid", () => {
    const oid = "c".repeat(40);
    const nodes = buildRefTree(input({ lost: [lost(oid)] }));
    expect(visibleTips(nodes, new Set([`lost:${oid}`]))).toEqual([oid]);
  });

  it("never sends a tag that points at no commit", () => {
    const nodes = buildRefTree(input({ tags: [tag("v-tree", { pointsToCommit: false })] }));
    expect(visibleTips(nodes, new Set(["tag:v-tree"]))).toEqual([]);
  });

  it("is empty when nothing is ticked, which means show nothing", () => {
    const nodes = buildRefTree(input({ branches: [branch("master")] }));
    expect(visibleTips(nodes, new Set())).toEqual([]);
  });
});

describe("defaultVisible", () => {
  // The graph is the union of what the ticked refs reach; out of the box that is HEAD
  // alone. Labels of every other ref still show on the commits it reaches (R-158).
  it("starts with HEAD alone ticked", () => {
    const remote = branch("origin/master", { kind: "remote", fullName: "refs/remotes/origin/master" });
    const nodes = buildRefTree(input({ branches: [branch("master"), remote], tags: [tag("v1")] }));
    expect([...defaultVisible(nodes)]).toEqual(["HEAD"]);
  });

  it("ticks HEAD on a detached checkout too", () => {
    const nodes = buildRefTree(input({ head: { kind: "detached", oid: OID } }));
    expect([...defaultVisible(nodes)]).toEqual(["HEAD"]);
  });
});

describe("node ids are unique", () => {
  // `fix/14340` existing both locally and on origin gave two nodes called `folder:fix`.
  // A keyed `{#each}` with a duplicate key renders unpredictably: rows go missing, a
  // heading expands every other click, and collapsing one folder collapses another.
  it("gives two folders of the same name in different groups different ids", () => {
    const nodes = buildRefTree(
      input({
        branches: [
          branch("fix/14340"),
          branch("origin/fix/14340", { kind: "remote" }),
        ],
      }),
    );

    expect(new Set(ids(nodes)).size).toBe(ids(nodes).length);
  });

  it("keeps every id unique across locals, remotes and tags at once", () => {
    const nodes = buildRefTree(
      input({
        branches: [
          branch("feature/a"),
          branch("feature/b"),
          branch("origin/feature/a", { kind: "remote" }),
          branch("upstream/feature/a", { kind: "remote" }),
        ],
        tags: [tag("feature/a")],
      }),
    );

    expect(new Set(ids(nodes)).size).toBe(ids(nodes).length);
  });

  it("still folds the two folders independently", () => {
    const branches = [branch("fix/one"), branch("origin/fix/one", { kind: "remote" })];
    const all = buildRefTree(input({ branches }));
    const localFolder = all.find((node) => node.kind === "folder" && node.depth === 1);
    expect(localFolder).toBeDefined();

    const folded = flatten(all, new Set([localFolder?.id ?? ""]));

    expect(folded.length).toBeLessThan(all.length);
    expect(folded.some((node) => node.id.startsWith("remote:"))).toBe(true);
  });
});

describe("what is ticked when a repository is opened", () => {
  const tree = () =>
    buildRefTree(
      input({
        branches: [
          branch("master", { isHead: true }),
          branch("feature/a"),
          branch("origin/master", {
            kind: "remote",
            fullName: "refs/remotes/origin/master",
          }),
          branch("origin/feature/a", {
            kind: "remote",
            fullName: "refs/remotes/origin/feature/a",
          }),
        ],
        tags: [tag("v1.0")],
      }),
    );

  // The graph showed master and the current branch while every box looked cleared: the
  // ticks and the walk were reading different defaults.
  it("ticks HEAD and nothing else; other branches are labels until ticked", () => {
    expect([...defaultVisible(tree())]).toEqual(["HEAD"]);
  });

  it("leaves tags alone: a tag is a label, not a line of history to draw", () => {
    expect(defaultVisible(tree()).has("tag:v1.0")).toBe(false);
  });

  it("ticks nothing structural, so a group box stays a summary of its children", () => {
    const ticked = defaultVisible(tree());
    expect([...ticked].some((id) => id.startsWith("group:"))).toBe(false);
    expect([...ticked].some((id) => id.startsWith("folder:"))).toBe(false);
  });

  it("walks from exactly what is ticked", () => {
    const nodes = tree();
    expect(visibleTips(nodes, defaultVisible(nodes))).toEqual(["HEAD"]);
  });
});

/** Labels and depths of a group's rows, the shape the panel draws. */
function outline(nodes: RefNode[], from: string): string[] {
  const at = nodes.findIndex((node) => node.id === from);
  const rows: string[] = [];
  for (const node of nodes.slice(at + 1)) {
    if (node.depth === 0) break;
    const mark = node.kind === "folder" ? "/" : "";
    rows.push(`${"  ".repeat(node.depth - 1)}${node.label}${mark}`);
  }
  return rows;
}

describe("folders (#11)", () => {
  it("puts folders before branches on every level", () => {
    const nodes = buildRefTree(
      input({
        branches: [
          branch("alpha"),
          branch("testing/zeta"),
          branch("testing/a/one"),
          branch("testing/a/two"),
          branch("zulu/x"),
        ],
      }),
    );
    expect(outline(nodes, "group:local")).toEqual([
      "testing/",
      "  a/",
      "    one",
      "    two",
      "  zeta",
      "zulu/",
      "  x",
      "alpha",
    ]);
  });

  it("draws a folder that holds only one folder as one row", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("testing/network/a"), branch("testing/network/b")] }),
    );
    expect(outline(nodes, "group:local")).toEqual(["testing/network/", "  a", "  b"]);
    expect(ids(nodes)).toContain("folder:local/testing/network");
  });

  it("nests normally once a folder holds a branch beside its subfolder", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("testing/network/a"), branch("testing/b")] }),
    );
    expect(outline(nodes, "group:local")).toEqual(["testing/", "  network/", "    a", "  b"]);
  });

  it("collapses a chain inside a folder too", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("team/x"), branch("team/deep/er/y")] }),
    );
    expect(outline(nodes, "group:local")).toEqual(["team/", "  deep/er/", "    y", "  x"]);
  });

  it("groups tags into folders", () => {
    const nodes = buildRefTree(
      input({ tags: [tag("release/1.0"), tag("release/1.1"), tag("v0")] }),
    );
    expect(outline(nodes, "group:tags")).toEqual(["release/", "  1.0", "  1.1", "v0"]);
  });

  it("groups tags by the repository's own separator", () => {
    const nodes = buildRefTree(
      input({ tags: [tag("release-1.0"), tag("release-1.1"), tag("v/0")], tagSeparator: "-" }),
    );
    expect(outline(nodes, "group:tags")).toEqual(["release/", "  1.0", "  1.1", "v/0"]);
  });

  it("respects regex groups and single exceptions", () => {
    const tags = [{ ...tag("v1.0"), group: "v1" }, { ...tag("x/y"), group: "" }];
    expect(outline(buildRefTree(input({ tags })), "group:tags")).toEqual(["v1/", "  v1.0", "x/y"]);
  });

  it("keeps tags flat when the separator is empty", () => {
    const nodes = buildRefTree(input({ tags: [tag("release/1.0")], tagSeparator: "" }));
    expect(outline(nodes, "group:tags")).toEqual(["release/1.0"]);
  });

  it("keeps the tag itself on the leaf, whose label is only the last part", () => {
    const nodes = buildRefTree(input({ tags: [tag("release/1.0")] }));
    const leaf = nodes.find((node) => node.id === "tag:release/1.0");
    expect(leaf?.label).toBe("1.0");
    expect(leaf?.tag?.name).toBe("release/1.0");
  });

  it("never gives a tag folder the id of a remote's folder", () => {
    const nodes = buildRefTree(
      input({
        branches: [branch("tags/fix/a", { kind: "remote" })],
        tags: [tag("fix/a")],
      }),
    );
    expect(new Set(ids(nodes)).size).toBe(ids(nodes).length);
  });

  it("opens every folder while a filter is typed, and only folders", () => {
    const collapsed = new Set(["folder:local/fix", "group:tags"]);
    expect([...foldedWhileFiltering(collapsed, "")]).toEqual([...collapsed]);
    expect([...foldedWhileFiltering(collapsed, "fix")]).toEqual(["group:tags"]);
  });

  // FR-021: the triangle read the stored fold, so a folder opened by the filter showed ▶.
  it("draws a folder the filter opened as open", () => {
    const nodes = buildRefTree(input({ branches: [branch("fix/a")], filter: "fix" }));
    const rows = flatten(nodes, foldedWhileFiltering(new Set(["folder:local/fix"]), "fix"));
    expect(rows.find((row) => row.id === "folder:local/fix")?.open).toBe(true);
  });

  it("folds a folder under a filter for that text only, and leaves the stored fold alone", () => {
    const stored = new Set(["folder:local/fix"]);
    expect(foldsWhileFiltering("folder:local/feat", "fix")).toBe(true);
    expect(foldsWhileFiltering("group:local", "fix")).toBe(false);
    expect(foldsWhileFiltering("folder:local/feat", "")).toBe(false);

    const folds = toggleFilterFold(NO_FILTER_FOLDS, "fix", "folder:local/feat");
    expect([...foldedWhileFiltering(stored, "fix", folds)]).toEqual(["folder:local/feat"]);
    expect([...foldedWhileFiltering(stored, "", folds)]).toEqual(["folder:local/fix"]);
  });
});

describe("sorting (#20)", () => {
  const names = (nodes: RefNode[]) =>
    nodes.filter((node) => node.kind === "tag").map((node) => node.label);
  const versions = [tag("v1.0.10"), tag("v1.0.2"), tag("v1.0.1")];

  it("sorts names naturally by default", () => {
    expect(names(buildRefTree(input({ tags: versions })))).toEqual([
      "v1.0.1",
      "v1.0.2",
      "v1.0.10",
    ]);
  });

  it("sorts by code unit when natural sorting is off", () => {
    const sort = { names: "plain", dates: "off" } as const;
    expect(names(buildRefTree(input({ tags: versions, sort })))).toEqual([
      "v1.0.1",
      "v1.0.10",
      "v1.0.2",
    ]);
  });

  it("sorts folders naturally too", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("f10/a"), branch("f9/a"), branch("f9/b")] }),
    );
    expect(outline(nodes, "group:local")).toEqual(["f9/", "  a", "  b", "f10/", "  a"]);
  });

  it("sorts refs by the date of their tip, newest or oldest first", () => {
    const dates = new Map([
      ["refs/tags/v1.0.10", 100],
      ["refs/tags/v1.0.2", 300],
      ["refs/tags/v1.0.1", 200],
    ]);
    const newest = { names: "natural", dates: "newest" } as const;
    const oldest = { names: "natural", dates: "oldest" } as const;
    expect(names(buildRefTree(input({ tags: versions, dates, sort: newest })))).toEqual([
      "v1.0.2",
      "v1.0.1",
      "v1.0.10",
    ]);
    expect(names(buildRefTree(input({ tags: versions, dates, sort: oldest })))).toEqual([
      "v1.0.10",
      "v1.0.1",
      "v1.0.2",
    ]);
  });

  it("ignores dates while the date sort is off", () => {
    const dates = new Map([["refs/tags/v1.0.10", 999]]);
    expect(names(buildRefTree(input({ tags: versions, dates })))).toEqual([
      "v1.0.1",
      "v1.0.2",
      "v1.0.10",
    ]);
  });

  it("sorts the remotes by name the same way", () => {
    const nodes = buildRefTree(
      input({
        branches: [
          branch("r10/main", { kind: "remote" }),
          branch("r9/main", { kind: "remote" }),
        ],
      }),
    );
    expect(nodes.filter((node) => node.kind === "group").map((node) => node.id)).toEqual([
      "remote-group:r9",
      "remote-group:r10",
    ]);
  });
});

describe("branches held by a worktree (#25)", () => {
  const held = (over: Partial<WorktreeEntry>): WorktreeEntry => ({
    path: "E:/w/feature",
    name: "feature",
    branch: "feature",
    head: OID,
    isMain: false,
    isCurrent: false,
    locked: null,
    missing: false,
    dirty: false,
    changed: 0,
    untracked: 0,
    bare: false,
    hasSubmodules: false,
    ...over,
  });

  it("marks a branch another worktree has checked out", () => {
    const nodes = buildRefTree(
      input({ branches: [branch("feature"), branch("main")], worktrees: [held({ dirty: true })] }),
    );
    expect(nodes.find((node) => node.id === "local:feature")?.worktree).toEqual({
      path: "E:/w/feature",
      state: "changes",
    });
    expect(nodes.find((node) => node.id === "local:main")?.worktree).toBeUndefined();
  });

  it("reads whether the held branch is pushed from the branch list", () => {
    const nodes = buildRefTree(
      input({
        branches: [branch("feature", { upstream: "origin/feature" }), tracking("origin/feature")],
        worktrees: [held({})],
      }),
    );
    expect(nodes.find((node) => node.id === "local:feature")?.worktree?.state).toBe("synced");
  });

  it("does not mark a remote branch of the same name", () => {
    const nodes = buildRefTree(
      input({
        branches: [branch("origin/feature", { kind: "remote" })],
        worktrees: [held({})],
      }),
    );
    expect(nodes.find((node) => node.id === "remote:origin/feature")?.worktree).toBeUndefined();
  });
});

describe("tickStates", () => {
  const nodes = buildRefTree(
    input({
      branches: [
        branch("fix/a"),
        branch("fix/deep/b"),
        branch("main"),
        tracking("origin/fix/a"),
        tracking("origin/main"),
      ],
      tags: [tag("v1"), tag("v-tree", { pointsToCommit: false }), tag("rel/v2")],
      stashes: [stash(0)],
      lost: [lost("b".repeat(40))],
    }),
  );

  it("gives every row the box checkState and leavesUnder give it", () => {
    const ticks = [
      new Set<string>(),
      new Set(["local:fix/a"]),
      new Set(["local:fix/a", "local:fix/deep/b", "local:main", "tag:v1", "tag:rel/v2"]),
      new Set(nodes.map((node) => node.id)),
    ];
    for (const visible of ticks) {
      const states = tickStates(nodes, visible);
      for (const node of nodes) {
        expect(states.get(node.id), node.id).toEqual({
          state: checkState(nodes, node.id, visible),
          tickable: leavesUnder(nodes, node.id).length > 0,
        });
      }
    }
  });

  // Row by row, each box searched the whole tree: 5 000 rows were 25 million comparisons
  // on every click.
  it("reads each row of the tree once", () => {
    const many = buildRefTree(
      input({ branches: Array.from({ length: 5000 }, (_, i) => tracking(`origin/f${i % 50}/b${i}`)) }),
    );
    let reads = 0;
    const counted = new Proxy(many, {
      get(target, key, receiver) {
        if (typeof key === "string" && /^\d+$/.test(key)) reads++;
        return Reflect.get(target, key, receiver);
      },
    });
    tickStates(counted, new Set());
    expect(reads).toBeLessThanOrEqual(many.length);
  });
});

// A remote added and not fetched yet had no node: its heading came from its remote-tracking
// branches, so `upstream` and its menu were nowhere in Branches.
describe("a node for every remote", () => {
  const origin = (name: string) => branch(`origin/${name}`, { kind: "remote", fullName: `refs/remotes/origin/${name}` });

  it("lists a remote with no branches fetched yet, and names each heading's remote", () => {
    const nodes = buildRefTree(input({ branches: [origin("main")], remotes: ["origin", "upstream"] }));
    const groups = nodes.filter((node) => node.id.startsWith("remote-group:"));
    expect(groups.map((node) => [node.label, node.remote])).toEqual([
      ["origin (1)", "origin"],
      ["upstream (0)", "upstream"],
    ]);
    expect(groups[1]?.children).toBeUndefined();
  });

  it("puts two remotes' branches of one name under their own headings", () => {
    const upstream = branch("upstream/main", { kind: "remote", fullName: "refs/remotes/upstream/main" });
    const nodes = buildRefTree(input({ branches: [origin("main"), upstream], remotes: ["origin", "upstream"] }));
    const under = (remote: string) => {
      const at = nodes.findIndex((node) => node.id === `remote-group:${remote}`);
      return nodes[at + 1]?.id;
    };
    expect(under("origin")).toBe("remote:origin/main");
    expect(under("upstream")).toBe("remote:upstream/main");
  });

  it("splits a branch at the longest remote name, which may hold a slash", () => {
    const mirror = branch("team/mirror/main", { kind: "remote", fullName: "refs/remotes/team/mirror/main" });
    const nodes = buildRefTree(input({ branches: [mirror], remotes: ["team", "team/mirror"] }));
    const group = nodes.find((node) => node.id === "remote-group:team/mirror");
    expect(group?.label).toBe("team/mirror (1)");
    expect(nodes.find((node) => node.id === "remote:team/mirror/main")?.label).toBe("main");
  });

  it("keeps a filter from listing a remote with nothing that matches", () => {
    const nodes = buildRefTree(
      input({ branches: [origin("main")], remotes: ["origin", "upstream"], filter: "main" }),
    );
    expect(nodes.some((node) => node.id === "remote-group:upstream")).toBe(false);
  });
});

describe("Other Refs (B1)", () => {
  const others = [
    { fullName: "refs/pull/1/head", oid: "a".repeat(40) },
    { fullName: "refs/pull/2/head", oid: "b".repeat(40) },
  ];

  it("nests refs outside branches and tags under their own group", () => {
    const rows = buildRefTree(input({ others }));
    const at = rows.findIndex((row) => row.id === "group:other");
    expect(rows[at]?.label).toBe("Other Refs (2)");
    expect(rows.find((row) => row.id === "other:refs/pull/1/head")?.rev).toBe("refs/pull/1/head");
    expect(rows.some((row) => row.id === "folder:other/pull")).toBe(true);
  });

  it("hides the pseudo-refs and the whole group when only they are left", () => {
    const pseudo = ["ORIG_HEAD", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REBASE_HEAD"].map((fullName) => ({
      fullName,
      oid: "c".repeat(40),
    }));
    const rows = buildRefTree(input({ others: pseudo }));
    expect(rows.some((row) => row.id === "group:other")).toBe(false);

    const mixed = buildRefTree(input({ others: [...others, ...pseudo] }));
    expect(mixed.find((row) => row.id === "group:other")?.label).toBe("Other Refs (2)");
    expect(mixed.some((row) => row.id === "other:ORIG_HEAD")).toBe(false);
  });

  it("lists notes and replace refs as real refs", () => {
    const real = [
      { fullName: "refs/notes/commits", oid: "a".repeat(40) },
      { fullName: "refs/replace/abc", oid: "b".repeat(40) },
    ];
    const rows = buildRefTree(input({ others: real }));
    expect(rows.find((row) => row.id === "group:other")?.label).toBe("Other Refs (2)");
  });

  it("brings the pseudo-refs back when the setting is on", () => {
    const pseudo = [{ fullName: "ORIG_HEAD", oid: "c".repeat(40) }];
    const rows = buildRefTree(input({ others: pseudo, showPseudoRefs: true }));
    expect(rows.find((row) => row.id === "other:ORIG_HEAD")?.rev).toBe("ORIG_HEAD");
  });

  it("leaves them unticked by default", () => {
    const visible = defaultVisible(buildRefTree(input({ others })));
    expect([...visible].some((id) => id.startsWith("other:"))).toBe(false);
  });
});

describe("the word for an upstream", () => {
  const word = (upstream: string, others: Branch[], remotes: string[]) =>
    buildRefTree(input({ branches: [branch("topic", { upstream, ahead: 1 }), ...others], remotes })).find((node) => node.id === "local:topic");

  it("is the whole name of a remote with a slash in it", () => {
    const there = branch("team/eu/main", { kind: "remote" });
    expect(word("team/eu/main", [there], ["team", "team/eu"])?.status).toBe(">team/eu");
  });

  it("is the branch itself when that one is local", () => {
    expect(word("feature/base", [branch("feature/base")], ["origin"])?.status).toBe(">feature/base");
  });
});
