import { expect, it } from "vitest";
import { knownRules, matches, comparison } from "./file-tools";

it("keeps overlapping rules in order and rejects unknown tool types", () => {
  const rules = knownRules(["builtin", "viewer", "bad"].map(kind => ({ kind, patterns: "*.txt;*.md", program: "read", args: "" })), false);
  expect(matches(rules, "docs/file.md").map(r => r.kind)).toEqual(["builtin", "viewer"]);
  expect(matches(rules, "file.bin")).toEqual([]);
  expect(knownRules(rules, true)).toHaveLength(1);
});

it("only substitutes the working tree for staged comparisons", () => {
  expect(comparison({ kind: "indexVsHead" }, true)).toEqual({ kind: "commitVsWorkTree", oid: "HEAD" });
  expect(comparison({ kind: "indexVsHead" }, true, false)).toEqual({ kind: "indexVsHead" });
  expect(comparison({ kind: "workTreeVsIndex" }, true)).toEqual({ kind: "workTreeVsIndex" });
});
