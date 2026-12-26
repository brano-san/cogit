import {
  DEFAULT_LAYOUT, DEFAULT_PERSPECTIVES, mergePerspective, mergePerspectives, type PanelId, type Perspective, type PerspectiveId,
} from "./perspectives";

export const WINDOW_LAYOUT_CHOICES = [
  ["standard", "Standard"],
  ["log", "Log"],
  ["workingTree", "Working Tree"],
] as const;
export type WindowLayout = (typeof WINDOW_LAYOUT_CHOICES)[number][0];
export type LayoutProfile = PerspectiveId | Exclude<WindowLayout, "standard">;

interface WindowArrangement {
  defaults: Perspective;
  diff: "below" | "beside";
  files: "selection" | "history" | "worktree";
}

export const WINDOW_LAYOUTS: Record<WindowLayout, WindowArrangement> = {
  standard: { defaults: DEFAULT_PERSPECTIVES.main, diff: "below", files: "selection" },
  log: {
    defaults: {
      fractions: { ...DEFAULT_LAYOUT, leftColumn: 0.2, topRow: 0.62, graph: 0.72 },
      hidden: ["worktrees", "commit"],
    },
    diff: "below",
    files: "history",
  },
  workingTree: {
    defaults: {
      fractions: { ...DEFAULT_LAYOUT, leftColumn: 0.2, topRow: 0.46, commitHeight: 0.21 },
      hidden: ["worktrees", "graph"],
    },
    diff: "beside",
    files: "worktree",
  },
};

export interface PanelBox {
  panel: PanelId;
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Where the panels stand in a layout nobody has dragged yet, as shares of the window: what
    App.svelte makes of the same fractions. The perspective counts in Standard only. */
export function panelBoxes(layout: WindowLayout, perspective: PerspectiveId): PanelBox[] {
  const { diff } = WINDOW_LAYOUTS[layout];
  const { fractions: at, hidden } = layout === "standard" ? DEFAULT_PERSPECTIVES[perspective] : WINDOW_LAYOUTS[layout].defaults;
  const shown = (panel: PanelId) => !hidden.includes(panel);
  const boxes: PanelBox[] = [];
  const add = (panel: PanelId, left: number, top: number, width: number, height: number) => {
    if (shown(panel)) boxes.push({ panel, left, top, width, height });
  };

  const side = shown("repositories") || shown("worktrees") || shown("refs") ? at.leftColumn : 0;
  const upper = !shown("repositories") && !shown("worktrees") ? 0 : shown("refs") ? at.repositories : 1;
  const worktrees = shown("worktrees") ? (shown("repositories") ? at.worktreesHeight : upper) : 0;
  add("repositories", 0, 0, side, upper - worktrees);
  add("worktrees", 0, upper - worktrees, side, worktrees);
  add("refs", 0, upper, side, 1 - upper);

  const area = 1 - side;
  const topWidth = diff === "beside" ? area * at.topRow : area;
  const topHeight = diff === "beside" ? 1 : at.topRow;
  const graph = shown("graph") ? topWidth * at.graph : 0;
  const message = shown("commit") ? at.commitHeight : 0;
  add("graph", side, 0, graph, topHeight);
  add("files", side + graph, 0, topWidth - graph, topHeight - message);
  add("commit", side + graph, topHeight - message, topWidth - graph, message);
  if (diff === "beside") add("diff", side + topWidth, 0, area - topWidth, 1);
  else add("diff", side, topHeight, area, 1 - topHeight);
  return boxes;
}

export function windowProfiles(stored: unknown, legacy: unknown): Record<LayoutProfile, Perspective> {
  const source = stored && typeof stored === "object" ? stored as Partial<Record<LayoutProfile, unknown>> : {};
  return {
    ...mergePerspectives(source.main || source.review ? source : legacy),
    log: mergePerspective(source.log, WINDOW_LAYOUTS.log.defaults),
    workingTree: mergePerspective(source.workingTree, WINDOW_LAYOUTS.workingTree.defaults),
  };
}

export function workingTreeFiles(layout: WindowLayout, selectedCommit: string | null): boolean {
  const { files } = WINDOW_LAYOUTS[layout];
  return files === "worktree" || (files === "selection" && selectedCommit === null);
}
