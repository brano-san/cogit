import { describe, expect, it } from "vitest";
import type { PerspectiveId } from "./perspectives";
import { panelBoxes, type WindowLayout } from "./window-layout";

describe("the schematic of a layout", () => {
  const boxes = (layout: WindowLayout, perspective: PerspectiveId = "main") => panelBoxes(layout, perspective);
  const names = (layout: WindowLayout, perspective?: PerspectiveId) => boxes(layout, perspective).map((box) => box.panel).sort();

  it.each([
    ["standard", "main"],
    ["standard", "review"],
    ["log", "main"],
    ["workingTree", "main"],
  ] as const)("fills the whole window in %s/%s without an overlap", (layout, perspective) => {
    const all = boxes(layout, perspective);
    expect(all.reduce((sum, box) => sum + box.width * box.height, 0)).toBeCloseTo(1);
    for (const a of all)
      for (const b of all) {
        if (a === b) continue;
        const wide = Math.min(a.left + a.width, b.left + b.width) - Math.max(a.left, b.left);
        const tall = Math.min(a.top + a.height, b.top + b.height) - Math.max(a.top, b.top);
        expect(wide > 1e-9 && tall > 1e-9, `${a.panel} over ${b.panel}`).toBe(false);
      }
  });

  it("shows the panels each layout shows", () => {
    expect(names("standard")).toEqual(["commit", "diff", "files", "graph", "refs", "repositories", "worktrees"]);
    expect(names("standard", "review")).toEqual(["diff", "files", "graph", "refs"]);
    expect(names("log")).toEqual(["diff", "files", "graph", "refs", "repositories"]);
    expect(names("workingTree")).toEqual(["commit", "diff", "files", "refs", "repositories"]);
  });

  it("takes the perspective into account in Standard only", () => {
    expect(boxes("log", "review")).toEqual(boxes("log", "main"));
    expect(boxes("workingTree", "review")).toEqual(boxes("workingTree", "main"));
  });
});
