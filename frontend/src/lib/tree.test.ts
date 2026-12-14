import { describe, expect, it } from "vitest";
import {
  NO_FILTER_FOLDS,
  flatten,
  shownFolds,
  toggle,
  toggleFilterFold,
  treeKey,
  treeWindow,
  type TreeNode,
} from "./tree";

describe("treeWindow", () => {
  it("keeps a bounded slice and the focused row with both tab neighbors", () => {
    const indices = treeWindow(180000, 360, 18, 23005, 2);
    expect(indices.length).toBe(45);
    expect(indices.slice(0, 5)).toEqual([0, 1, 2, 3, 9990]);
    expect(indices.slice(-2)).toEqual([10029, 23004]);
    expect(treeWindow(0, 360, 18, 23005, 23004).slice(-2)).toEqual([23003, 23004]);
  });

  it("clamps to the new end after filtering and avoids duplicate focus rows", () => {
    expect(treeWindow(180000, 360, 18, 3, 2)).toEqual([0, 1, 2]);
    expect(treeWindow(100, 360, 18, 0, -1)).toEqual([]);
    expect(treeWindow(0, 360, 18, 200, 30)).toEqual([...Array.from({ length: 32 }, (_, i) => i), 199]);
  });
});

interface Row extends TreeNode {
  label: string;
}

const tree: Row[] = [
  { id: "a", depth: 0, label: "a", children: true },
  { id: "a/1", depth: 1, label: "a/1", children: true },
  { id: "a/1/x", depth: 2, label: "a/1/x" },
  { id: "a/2", depth: 1, label: "a/2" },
  { id: "b", depth: 0, label: "b", children: true },
  { id: "b/1", depth: 1, label: "b/1" },
];

describe("flatten", () => {
  it("shows everything when nothing is collapsed", () => {
    expect(flatten(tree, new Set()).map((row) => row.id)).toEqual([
      "a",
      "a/1",
      "a/1/x",
      "a/2",
      "b",
      "b/1",
    ]);
  });

  it("hides the children of a collapsed node but keeps the node", () => {
    expect(flatten(tree, new Set(["a/1"])).map((row) => row.id)).toEqual([
      "a",
      "a/1",
      "a/2",
      "b",
      "b/1",
    ]);
  });

  it("hides a whole branch when its root is collapsed", () => {
    expect(flatten(tree, new Set(["a"])).map((row) => row.id)).toEqual(["a", "b", "b/1"]);
  });

  it("does not let a collapsed node inside a hidden branch swallow its siblings", () => {
    // Collapsing both 'a' and 'a/1' must not walk past 'a' and eat 'b'.
    expect(flatten(tree, new Set(["a", "a/1"])).map((row) => row.id)).toEqual([
      "a",
      "b",
      "b/1",
    ]);
  });

  it("marks each row with whether it is open", () => {
    const rows = flatten(tree, new Set(["a"]));
    expect(rows[0]?.open).toBe(false);
    expect(rows.find((row) => row.id === "b")?.open).toBe(true);
  });

  it("gives a leaf no open state at all", () => {
    const rows = flatten(tree, new Set());
    expect(rows.find((row) => row.id === "a/2")?.open).toBeUndefined();
  });

  it("returns nothing for an empty tree", () => {
    expect(flatten([], new Set())).toEqual([]);
  });
});

describe("toggle", () => {
  it("collapses an open node", () => {
    expect(toggle(new Set(), "a").has("a")).toBe(true);
  });

  it("opens a collapsed one", () => {
    expect(toggle(new Set(["a"]), "a").has("a")).toBe(false);
  });

  it("leaves the original set alone", () => {
    const before = new Set(["a"]);
    toggle(before, "b");
    expect([...before]).toEqual(["a"]);
  });
});

describe("folds while filtering", () => {
  const stored = new Set(["a", "b"]);

  it("are the stored folds while nothing is typed", () => {
    expect(shownFolds(stored, "", NO_FILTER_FOLDS)).toBe(stored);
    expect(shownFolds(stored, "  ", toggleFilterFold(NO_FILTER_FOLDS, "x", "a"))).toBe(stored);
  });

  it("start with everything open once a filter is typed", () => {
    expect([...shownFolds(stored, "x", NO_FILTER_FOLDS)]).toEqual([]);
  });

  it("keep a fold made under the text it was made under", () => {
    const folds = toggleFilterFold(NO_FILTER_FOLDS, "x", "a");
    expect([...shownFolds(stored, "x ", folds)]).toEqual(["a"]);
    expect([...shownFolds(stored, "xy", folds)]).toEqual([]);
  });

  it("open again on a second click", () => {
    const twice = toggleFilterFold(toggleFilterFold(NO_FILTER_FOLDS, "x", "a"), "x", "a");
    expect([...shownFolds(stored, "x", twice)]).toEqual([]);
  });
});

describe("treeKey", () => {
  const rows = flatten(
    [
      { id: "a", depth: 0, children: true },
      { id: "a1", depth: 1 },
      { id: "a2", depth: 1 },
      { id: "b", depth: 0, children: true },
      { id: "b1", depth: 1 },
    ],
    new Set(["b"]),
  );

  it("moves up and down the visible rows and stops at the ends", () => {
    expect(treeKey(rows, "a1", "ArrowDown")).toEqual({ kind: "focus", id: "a2" });
    expect(treeKey(rows, "a1", "ArrowUp")).toEqual({ kind: "focus", id: "a" });
    expect(treeKey(rows, "a", "ArrowUp")).toBeNull();
    expect(treeKey(rows, "b", "ArrowDown")).toBeNull();
    expect(treeKey(rows, "a", "End")).toEqual({ kind: "focus", id: "b" });
    expect(treeKey(rows, "b", "Home")).toEqual({ kind: "focus", id: "a" });
  });

  it("starts at the top when nothing has the focus", () => {
    expect(treeKey(rows, null, "ArrowDown")).toEqual({ kind: "focus", id: "a" });
    expect(treeKey(rows, null, "Enter")).toBeNull();
  });

  it("opens a closed node with Right and steps into an open one", () => {
    expect(treeKey(rows, "b", "ArrowRight")).toEqual({ kind: "toggle", id: "b" });
    expect(treeKey(rows, "a", "ArrowRight")).toEqual({ kind: "focus", id: "a1" });
    expect(treeKey(rows, "a1", "ArrowRight")).toBeNull();
  });

  it("closes an open node with Left and steps out of a child to its parent", () => {
    expect(treeKey(rows, "a", "ArrowLeft")).toEqual({ kind: "toggle", id: "a" });
    expect(treeKey(rows, "a2", "ArrowLeft")).toEqual({ kind: "focus", id: "a" });
    expect(treeKey(rows, "b", "ArrowLeft")).toBeNull();
  });

  it("activates the focused row with Enter or Space", () => {
    expect(treeKey(rows, "a2", "Enter")).toEqual({ kind: "activate", id: "a2" });
    expect(treeKey(rows, "b", " ")).toEqual({ kind: "activate", id: "b" });
  });
});
