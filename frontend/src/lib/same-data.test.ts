import { describe, expect, it } from "vitest";
import { keptIfSame, keptIfSameFields, sameData } from "./same-data";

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
