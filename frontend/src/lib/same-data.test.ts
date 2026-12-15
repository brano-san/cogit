import { describe, expect, it } from "vitest";
import type { Branch, Tag } from "./ipc";
import { keepBranches, keepTags, keptIfSame, keptIfSameFields, sameData } from "./same-data";

it("reuses identical ref snapshots and notices every field of a changed tip", () => {
  function check<T extends object>(keep: (a: T[], b: T[]) => T[], row: T, changes: Required<T>) {
    const before = [row, row];
    expect(keep(before, structuredClone(before))).toBe(before);
    for (const [field, value] of Object.entries(changes)) {
      const next = [row, { ...row, [field]: value }];
      expect(keep(before, next), field).toBe(next);
    }
  }
  check<Tag>(keepTags, {
    name: "v1", fullName: "refs/tags/v1", oid: "a", isAnnotated: false, pointsToCommit: true,
  }, {
    name: "v2", fullName: "refs/tags/v2", oid: "b", isAnnotated: true, pointsToCommit: false, group: "",
  });
  check<Branch>(keepBranches, {
    name: "main", fullName: "refs/heads/main", oid: "a", kind: "local", isHead: true,
    upstream: null, ahead: 0, behind: 0, pushRemote: null, pushTarget: null,
  }, {
    name: "next", fullName: "refs/heads/next", oid: "b", kind: "remote", isHead: false,
    upstream: "origin/main", ahead: 1, behind: 1, pushRemote: "origin", pushTarget: "main", pushAhead: 1, pushBehind: 1,
  });
});

describe("sameData", () => {
  it("compares values, arrays and objects by content", () => {
    expect(sameData(1, 1)).toBe(true);
    expect(sameData("a", "b")).toBe(false);
    expect(sameData(null, null)).toBe(true);
    expect(sameData(null, {})).toBe(false);
    expect(sameData([1, [2, { a: 3 }]], [1, [2, { a: 3 }]])).toBe(true);
    expect(sameData([1, 2], [1, 2, 3])).toBe(false);
    expect(sameData({ a: 1, b: [1] }, { b: [1], a: 1 })).toBe(true);
    expect(sameData({ a: 1 }, { a: 1, b: 2 })).toBe(false);
    expect(sameData({ a: 1, b: 2 }, { a: 1 })).toBe(false);
    expect(sameData({ a: undefined }, { b: undefined })).toBe(false);
    expect(sameData([], {})).toBe(false);
    expect(sameData({}, [])).toBe(false);
    expect(sameData({ a: [1] }, { a: { 0: 1 } })).toBe(false);
    expect(sameData(new Set([1]), new Set([2]))).toBe(false);
    expect(sameData(new Map([[1, 1]]), new Map([[1, 2]]))).toBe(false);
    expect(sameData({ a: new Set() }, { a: new Set() })).toBe(false);
  });

  it("keeps the earlier value while the content is the same", () => {
    const before = { files: [{ path: "a", status: "modified" }] };
    const same = { files: [{ path: "a", status: "modified" }] };
    const other = { files: [{ path: "a", status: "added" }] };
    expect(keptIfSame(before, same)).toBe(before);
    expect(keptIfSame(before, other)).toBe(other);
    expect(keptIfSame(null, same)).toBe(same);
  });
});

describe("keptIfSameFields", () => {
  it("keeps the earlier object while every field is the same or equal by content", () => {
    const tags = [{ name: "v1" }];
    const collapsed = new Set(["a"]);
    const before = { tags, collapsed, branches: [{ name: "main" }] };
    expect(keptIfSameFields(before, { tags, collapsed, branches: [{ name: "main" }] })).toBe(before);
    expect(keptIfSameFields(null, before)).toBe(before);
    const moved = { tags, collapsed, branches: [{ name: "dev" }] };
    expect(keptIfSameFields(before, moved)).toBe(moved);
    const reopened = { tags, collapsed: new Set(["a"]), branches: [{ name: "main" }] };
    expect(keptIfSameFields(before, reopened)).toBe(reopened);
    const wider = { tags, collapsed, branches: before.branches, extra: 1 };
    expect(keptIfSameFields(before, wider)).toBe(wider);
  });
});
