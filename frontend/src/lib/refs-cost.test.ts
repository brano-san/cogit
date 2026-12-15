import { expect, it, vi } from "vitest";
import { buildRefTree, defaultTagOrder, rowTick, tickStates, toggleNode, type RefTreeInput } from "./ref-nodes";
import { worktreeMarks } from "./worktree-list";
import { flatten, subtree } from "./tree";

const branches = Array.from({ length: 500 }, (_, i) => ({
  kind: "local" as const, name: "feature/" + (i*71%500), oid: String(i), fullName: "refs/heads/" + i,
  upstream: "origin/topic/" + i, ahead: 1, behind: 0, pushRemote: null, pushTarget: null, isHead: false,
}));
const input: RefTreeInput = { head: null, branches, tags: [], stashes: [], lost: [], remoteUrls: {}, filter: "", collapsed: new Set() };

it("shares flat tag order only across compatible tree consumers", () => {
  const tags = ["v10", "v2", "old-v1"].map(name => ({
    name, fullName: "refs/tags/" + name, oid: name, pointsToCommit: true, isAnnotated: false,
  }));
  const defaultTags = defaultTagOrder(tags)!;
  expect(defaultTags.ordered.map(tag => tag.name)).toEqual(["old-v1", "v2", "v10"]);
  expect(defaultTagOrder(defaultTags.ordered)?.ordered).toBe(defaultTags.ordered);
  expect(defaultTagOrder(tags, "-")).toBeUndefined();
  expect(defaultTagOrder([{ ...tags[0]!, group: "old" }])).toBeUndefined();
  const base = { ...input, branches: [], tags, defaultTags };
  const adopted = buildRefTree(base);
  const panel = buildRefTree({ ...base, branches: branches.slice(0, 1), worktrees: [], merges: [] });
  expect(panel.at(-1)).toEqual(adopted.at(-1));
  for (const change of [
    { filter: "v2" },
    { tagSeparator: "-" },
    { tags: tags.slice(1) },
    { sort: { names: "plain", dates: "off" } },
    { sort: { names: "natural", dates: "oldest" }, dates: new Map([["refs/tags/v10", 1]]) },
  ] satisfies Partial<RefTreeInput>[]) {
    const changed = buildRefTree({ ...base, ...change });
    expect(changed).toEqual(buildRefTree({ ...base, ...change, defaultTags: undefined }));
  }
});

it("keeps flat tag names whole and never rewrites the source tags", () => {
  const tags = Array.from({ length: 20000 }, (_, i) => Object.freeze({
    name: "v" + i, fullName: "refs/tags/v" + i, oid: String(i), pointsToCommit: true, isAnnotated: false,
  }));
  const split = vi.spyOn(String.prototype, "split");
  const nodes = buildRefTree({ ...input, branches: [], tags });
  const calls = split.mock.calls.length;
  split.mockRestore();
  expect(calls).toBe(0);
  expect(nodes.at(-1)).toMatchObject({ label: "v19999", depth: 1, tag: tags.at(-1) });
});

it("looks up each tip date once, skips absent marks and avoids splitting upstream paths", () => {
  const dates = new Map(branches.map((b, i) => [b.fullName, (i*53)%500]));
  const get = vi.spyOn(dates, "get");
  const filter = vi.spyOn(branches, "filter");
  worktreeMarks([], branches);
  const work = filter.mock.calls.length;
  filter.mockClear();
  const split = vi.spyOn(String.prototype, "split");
  const rows = buildRefTree({ ...input, dates, sort: { names: "plain", dates: "newest" } });
  const splits = split.mock.calls.length;
  split.mockRestore();
  const filters = filter.mock.calls.length;
  filter.mockRestore();
  expect(dates.get(rows[3]!.rev!)).toBe(499);
  expect({ dateReads: get.mock.calls.length - 1, work, filters, splits }).toEqual({ dateReads: 500, work: 0, filters: 1, splits: 500 });
});

it("shares check states and locates a toggled folder once", () => {
  const nodes = buildRefTree(input);
  const states = tickStates(nodes, new Set());
  const find = vi.spyOn(nodes, "findIndex");
  expect(toggleNode(nodes, "group:local", new Set()).size).toBe(500);
  expect([new Set(states.values()).size, find.mock.calls.length]).toEqual([1, 1]);
});

it("keeps all descendant counts with only heading states in the windowed tree", () => {
  const nodes = buildRefTree(input);
  const visible = new Set(["HEAD", "local:feature/1"]);
  const full = tickStates(nodes, visible);
  const headings = tickStates(nodes, visible, false);
  expect(headings.size).toBe(2);
  expect(headings.get("group:local")?.state).toBe("mixed");
  expect(nodes.map(node => rowTick(node, visible, headings))).toEqual(nodes.map(node => full.get(node.id)));
});

it("flattens without copying leaves or slicing the tail to visit one group", () => {
  const nodes = Array.from({ length: 60000 }, (_, i) => ({ id: String(i), depth: i % 100 ? 1 : 0, children: i % 100 === 0 }));
  const rows = flatten(nodes, new Set());
  const slice = vi.spyOn(nodes, "slice");
  expect(subtree(nodes, "0").length).toBe(99);
  expect([rows.filter((row,i) => row !== nodes[i]).length, slice.mock.calls.length]).toEqual([600,0]);
});
