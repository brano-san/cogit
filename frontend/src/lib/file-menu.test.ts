import { describe, expect, it } from "vitest";
import type { ContextItem } from "./ipc";
import { withKeys } from "./context-menu";
import {
  commitFileMenu,
  shownRow,
  menuRows,
  modeSelection,
  worktreeFileMenu,
  type WorktreeFileTarget,
} from "./file-menu";

const MODIFIED: WorktreeFileTarget = {
  section: "worktree",
  statuses: ["modified"],
  staged: false,
  unstaged: true,
  fileManager: "Explorer",
};

const shape = (items: ContextItem[]) => items.map((item) => (item.separator ? "—" : item.label));
const find = (items: ContextItem[], id: string) => items.find((item) => item.id === id);
const on = (items: ContextItem[], id: string) => find(items, id)?.enabled;

describe("worktreeFileMenu", () => {
  it("explains desktop-only actions while keeping SSH file operations available", () => {
    const desktopBlock = "requires a file on this computer";
    const working = worktreeFileMenu({ ...MODIFIED, desktopBlock });
    for (const id of ["file-open", "file-reveal", "file-diff-tool", "file-external-editor"]) {
      expect(find(working, id)).toMatchObject({ enabled: false, label: expect.stringContaining(desktopBlock) });
    }
    for (const id of ["file-stage", "file-changes", "file-save-patch"]) expect(on(working, id)).toBe(true);
    const historical = commitFileMenu({ count: 1, onDisk: true, status: "modified", fileManager: "Explorer", desktopBlock });
    for (const id of ["file-open-version", "file-save-as", "file-diff-tool", "file-reveal", "file-external-editor"]) {
      expect(on(historical, id)).toBe(false);
    }
    expect(on(historical, "file-changes")).toBe(true);
  });

  // F-948: a patch of Staged is the index against HEAD, of Unstaged the tree against the index.
  it("offers a patch of the list the files are in", () => {
    const stagedOnly = { ...MODIFIED, staged: true, unstaged: false };
    expect(on(worktreeFileMenu(MODIFIED), "file-save-patch")).toBe(true);
    expect(on(worktreeFileMenu({ ...stagedOnly, section: "index" }), "file-copy-patch")).toBe(true);
    expect(on(worktreeFileMenu(stagedOnly), "file-save-patch")).toBe(false);
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["untracked"] }), "file-save-patch")).toBe(true);
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["conflicted"] }), "file-save-patch")).toBe(false);
  });

  it("is the list from the task, in its order, with its separators", () => {
    expect(shape(worktreeFileMenu(MODIFIED))).toEqual([
      "Open File",
      "Reveal in Explorer",
      "Show Changes",
      "Edit",
      "Open in External Diff Tool",
      "Open in External Editor",
      "Log",
      "Blame",
      "Investigate",
      "—",
      "Commit…",
      "Stash Selection…",
      "Save as Patch…",
      "Copy as Patch",
      "—",
      "Stage",
      "Stage Mode Change Only",
      "Unstage",
      "Index Editor…",
      "Move or Rename…",
      "—",
      "Resolve",
      "—",
      "Ignore",
      "Ignore Locally",
      "Why Ignored?",
      "Edit .gitignore…",
      "Discard…",
      "Remove…",
      "Delete…",
      "—",
      "Copy Name",
      "Copy Path",
      "Copy Relative Path",
      "—",
      "Toggle 'Assume Unchanged'",
      "Toggle 'Skip Worktree'",
    ]);
  });

  it("shows the chords the keyboard uses for the same things", () => {
    const menu = withKeys(worktreeFileMenu(MODIFIED), { stage: "CmdOrCtrl+T", unstage: "CmdOrCtrl+Shift+T", blame: "CmdOrCtrl+Shift+L" });
    expect(find(menu, "file-stage")?.accelerator).toBe("CmdOrCtrl+T");
    expect(find(menu, "file-unstage")?.accelerator).toBe("CmdOrCtrl+Shift+T");
    expect(find(menu, "file-discard")?.accelerator).toBe("CmdOrCtrl+Z");
    expect(find(menu, "file-blame")?.accelerator).toBe("CmdOrCtrl+Shift+L");
    // No key reveals a file: the menu must not show one it does not have (R-453).
    expect(find(menu, "file-reveal")?.accelerator ?? null).toBeNull();
  });

  it("stages what is unstaged and unstages what is staged", () => {
    expect(on(worktreeFileMenu(MODIFIED), "file-stage")).toBe(true);
    expect(on(worktreeFileMenu(MODIFIED), "file-unstage")).toBe(false);
    const staged = worktreeFileMenu({ ...MODIFIED, section: "index", staged: true, unstaged: false });
    expect(on(staged, "file-unstage")).toBe(true);
    expect(on(staged, "file-stage")).toBe(false);
  });

  it("offers Resolve with both sides only for a conflicted file", () => {
    const conflicted = worktreeFileMenu({ ...MODIFIED, statuses: ["conflicted"] });
    const resolve = find(conflicted, "file-resolve");
    expect(resolve?.enabled).toBe(true);
    expect(resolve?.children?.filter((child) => !child.separator).map((child) => child.label)).toEqual([
      "Resolve…",
      "Take Theirs",
      "Take Ours",
      "Open in External Tool",
    ]);
    expect(on(worktreeFileMenu(MODIFIED), "file-resolve")).toBe(false);
  });

  it("opens the Conflict Solver and the external tool for one conflicted file, and only that", () => {
    const inside = (menu: ContextItem[], id: string) =>
      find(menu, "file-resolve")?.children?.find((child) => child.id === id);
    const one = worktreeFileMenu({ ...MODIFIED, statuses: ["conflicted"] });
    expect(inside(one, "file-resolve-solver")?.label).toBe("Resolve…");
    expect(inside(one, "file-resolve-solver")?.enabled).toBe(true);
    expect(inside(one, "file-resolve-external")?.enabled).toBe(true);
    const many = worktreeFileMenu({ ...MODIFIED, statuses: ["conflicted", "conflicted"] });
    expect(inside(many, "file-resolve-solver")?.enabled).toBe(false);
    expect(inside(many, "file-resolve-solver")?.label).toBe("Resolve… (one file only)");
    expect(inside(many, "file-resolve-external")?.enabled).toBe(false);
    expect(find(worktreeFileMenu(MODIFIED), "file-resolve")?.enabled).toBe(false);
  });

  it("ignores only untracked files and removes only tracked ones", () => {
    const untracked = worktreeFileMenu({ ...MODIFIED, statuses: ["untracked"] });
    expect(on(untracked, "file-ignore")).toBe(true);
    expect(on(untracked, "file-remove")).toBe(false);
    expect(on(untracked, "file-discard")).toBe(false);
    expect(on(worktreeFileMenu(MODIFIED), "file-ignore")).toBe(false);
    expect(on(worktreeFileMenu(MODIFIED), "file-remove")).toBe(true);
  });

  it("can stage, discard and export an unstaged rename", () => {
    const menu = worktreeFileMenu({ ...MODIFIED, statuses: ["renamed"] });
    for (const id of ["file-stage", "file-discard", "file-save-patch", "file-changes"]) {
      expect(on(menu, id)).toBe(true);
    }
    for (const id of ["file-remove", "file-diff-tool", "file-assume-unchanged", "file-skip-worktree"]) {
      expect(on(menu, id)).toBe(false);
    }
  });

  it("cannot open, reveal or delete a file that is no longer on disk", () => {
    const gone = worktreeFileMenu({ ...MODIFIED, statuses: ["deleted"] });
    expect(on(gone, "file-open")).toBe(false);
    expect(find(gone, "file-reveal")?.label).toBe("Reveal in Explorer (not on disk)");
    expect(on(gone, "file-delete")).toBe(false);
    expect(on(gone, "file-blame")).toBe(true);
  });

  it("has no history to show for a file Git has not recorded yet", () => {
    for (const status of ["untracked", "added"]) {
      const menu = worktreeFileMenu({ ...MODIFIED, statuses: [status] });
      expect(on(menu, "file-log"), status).toBe(false);
      expect(on(menu, "file-blame"), status).toBe(false);
      expect(on(menu, "file-investigate"), status).toBe(false);
    }
  });

  it("turns off what works on one file once several are ticked, and says so", () => {
    const many = worktreeFileMenu({ ...MODIFIED, statuses: ["modified", "modified", "added"] });
    expect(find(many, "file-open")?.label).toBe("Open File (one file only)");
    expect(on(many, "file-index-editor")).toBe(false);
    expect(on(many, "file-move")).toBe(false);
    expect(on(many, "file-stage")).toBe(true);
    expect(on(many, "file-copy-path")).toBe(true);
  });

  it("offers the two index flags on the working tree list and explains them away on the index", () => {
    expect(on(worktreeFileMenu(MODIFIED), "file-assume-unchanged")).toBe(true);
    const index = worktreeFileMenu({ ...MODIFIED, section: "index", staged: true });
    expect(find(index, "file-skip-worktree")?.label).toBe("Toggle 'Skip Worktree' (working tree only)");
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["untracked"] }), "file-assume-unchanged")).toBe(false);
  });

  it("opens the diff tool only on a change Git can show, and the editor only on a file on disk", () => {
    expect(on(worktreeFileMenu(MODIFIED), "file-diff-tool")).toBe(true);
    expect(on(worktreeFileMenu({ ...MODIFIED, section: "index", staged: true }), "file-diff-tool")).toBe(true);
    expect(find(worktreeFileMenu({ ...MODIFIED, statuses: ["untracked"] }), "file-diff-tool")?.label).toBe(
      "Open in External Diff Tool (untracked: Git has no other version)",
    );
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["conflicted"] }), "file-diff-tool")).toBe(false);
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["unchanged"] }), "file-diff-tool")).toBe(false);
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["deleted"] }), "file-diff-tool")).toBe(true);
    expect(find(worktreeFileMenu({ ...MODIFIED, statuses: ["deleted"] }), "file-external-editor")?.label).toBe(
      "Open in External Editor (not on disk)",
    );
    expect(on(worktreeFileMenu({ ...MODIFIED, statuses: ["untracked"] }), "file-external-editor")).toBe(true);
    const many = worktreeFileMenu({ ...MODIFIED, statuses: ["modified", "modified"] });
    expect(on(many, "file-diff-tool")).toBe(false);
    expect(on(many, "file-external-editor")).toBe(false);
  });

  it("names the file manager of the platform", () => {
    expect(find(worktreeFileMenu({ ...MODIFIED, fileManager: "File Manager" }), "file-reveal")?.label).toBe(
      "Reveal in File Manager",
    );
  });
});

describe("commitFileMenu", () => {
  const base = { status: "modified", count: 1, onDisk: true, fileManager: "Explorer" };

  it("is the list from the task, in its order, with its separators", () => {
    expect(shape(commitFileMenu(base))).toEqual([
      "Show Changes",
      "Compare with Working Tree",
      "Open File",
      "Open in External Diff Tool",
      "Open in External Editor",
      "Reveal in Explorer",
      "—",
      "Save As…",
      "Log",
      "Blame",
      "Investigate",
      "—",
      "Cherry-Pick",
      "Revert",
      "—",
      "Copy Path",
      "Copy Relative Path",
      "Copy Name",
    ]);
  });

  it("opens a commit's change in the diff tool, and its file in the editor while it is on disk", () => {
    expect(on(commitFileMenu(base), "file-diff-tool")).toBe(true);
    expect(on(commitFileMenu({ ...base, status: "deleted" }), "file-diff-tool")).toBe(true);
    expect(on(commitFileMenu(base), "file-external-editor")).toBe(true);
    expect(find(commitFileMenu({ ...base, status: "deleted" }), "file-external-editor")?.label).toBe(
      "Open in External Editor (deleted in this commit)",
    );
    expect(on(commitFileMenu({ ...base, onDisk: false }), "file-external-editor")).toBe(false);
  });

  it("does not reveal a file that is gone from the working tree", () => {
    const item = find(commitFileMenu({ ...base, onDisk: false }), "file-reveal");
    expect(item).toMatchObject({ enabled: false, label: "Reveal in Explorer (not in the working tree)" });
  });

  it("has no version to open, save or blame when the commit deleted the file", () => {
    const menu = commitFileMenu({ ...base, status: "deleted" });
    for (const id of ["file-open-version", "file-save-as", "file-blame", "file-investigate"]) {
      expect(on(menu, id), id).toBe(false);
    }
    expect(on(menu, "file-changes")).toBe(true);
    expect(on(menu, "file-revert")).toBe(true);
  });

  // The Missing switch lists a rename's source as a deleted row. Its status was looked up
  // among the commit's files, which have only the new name, and came back "modified": Open
  // File, Save As and Blame were on, and failed with "a.txt is not in <commit>".
  it("reads a row's status from the list, where a rename's source is deleted", () => {
    const renamed = { path: "b.txt", status: "renamed" };
    const rows = [renamed, { path: "a.txt", status: "deleted" }];
    const status = shownRow("a.txt", rows, [renamed])?.status ?? "modified";
    expect(on(commitFileMenu({ ...base, status }), "file-open-version")).toBe(false);
    expect(shownRow("b.txt", [], [renamed])).toBe(renamed);
  });

  it("works on one file at a time, except for copying", () => {
    const many = commitFileMenu({ ...base, count: 2 });
    expect(on(many, "file-cherry-pick")).toBe(false);
    expect(on(many, "file-compare-worktree")).toBe(false);
    expect(on(many, "file-copy-name")).toBe(true);
  });
});

// The buttons on an Unstaged row did whatever the file was: Ignore on a tracked file wrote
// a useless line into .gitignore, Discard deleted an untracked one the menu keeps, and +x
// on a file whose mode had not changed did nothing without a word.
describe("staging only the mode change", () => {
  it("is offered for a file whose executable bit changed", () => {
    expect(on(worktreeFileMenu({ ...MODIFIED, modeChanged: true }), "file-stage-mode")).toBe(true);
    expect(on(worktreeFileMenu(MODIFIED), "file-stage-mode")).toBe(false);
  });
});

it("visits rows linearly for a selection", () => {
  let visits = 0;
  const paths = Array.from({ length: 1000 }, (_, i) => String(i));
  const rows = paths.map((path) => ({ get path() { visits++; return path; } }));
  const { hits } = menuRows(paths, rows, []);
  const selected = paths.map((path) => hits.get(path));
  expect(selected).toEqual(rows);
  expect(visits).toBeLessThan(4000);
});

it("keeps section precedence independent of mode and membership", () => {
  const other = [{ path: "a", modeChange: true }];
  const first = [{ path: "a", modeChange: false }];
  const selected = menuRows(["a", "b"], first, other);
  expect(selected.hits.get("a")).toBe(first[0]);
  expect(selected.inSecond && selected.hasModeChange(other)).toBe(true);
});

it("snapshots only regular mode changes in selection order", () => {
  const files = [{ path: "a", modeChange: "plain" }, { path: "b", modeChange: "executable" }, { path: "c", modeChange: "symlink" }];
  const modes = modeSelection(["b", "c", "a"], files);
  files[0]!.modeChange = "executable";
  expect(modes).toEqual([["b", true], ["a", false]]);
});
