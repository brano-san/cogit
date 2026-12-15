import { expect, it, vi } from "vitest";
import { sortRows } from "./file-columns";
import { clickFile, fileGroup, groupKeys, mergeIndex, pathsBySection, selectAllKeys, stagedShown } from "./files-panel";
import { EMPTY_SELECTION, shownMarks } from "./multi-select";
import { changesFirst, hiddenFiles, untrackedCount, groupByDirectory, foldersOf, fileNavigation } from "./file-view";
import { findTypedIndex } from "./list-keys";
import { fileState } from "./file-state";

const files = Array.from({ length: 60000 }, (_, i) => ({
  path: "src/" + Math.floor(i/100) + "/f" + i, mode: "plain" as const,
  status: i%60 ? "unchanged" as const : "modified" as const,
}));

it("navigates flat files without copying paths and indexes only visible rows in folders", () => {
  const flat = fileNavigation(files, false);
  let probes = 0;
  expect(findTypedIndex(flat.length, 0, "s", i => { probes++; return flat.path(i); })).toBe(1);
  expect(probes).toBe(1);
  expect(flat.row(59999)).toBe(59999);
  expect(flat.path(59999)).toBe(files.at(-1)!.path);
  const nested = fileNavigation(groupByDirectory(files, true, new Set(["src/0/"])), true);
  expect(nested.length).toBe(59900);
  expect(nested.path(0)).toBe(files[100]!.path);
  expect(nested.row(0)).toBe(2);
  expect(nested.indexOf(files[0]!.path)).toBe(-1);
  expect(nested.indexOf(files.at(-1)!.path)).toBe(59899);
  expect(nested.row(59899)).toBe(60499);
  expect(nested.path(59900)).toBeUndefined();
  expect(fileNavigation([], true).length).toBe(0);
});

it("partitions once, sorts plain paths directly and shares state labels", () => {
  let reads = 0;
  const input = files.map(file => ({ ...file, get status() { reads++; return file.status; } }));
  const arranged = changesFirst(input);
  const map = vi.spyOn(files, "map");
  const sorted = sortRows(files, { key: "path", descending: true }, false);
  const keyed = map.mock.calls.length;
  map.mockRestore();
  expect(sorted.length).toBe(files.length);
  const labels = new Set(files.map(file => fileState(file, "worktree")));
  expect([reads, keyed, labels.size]).toEqual([60000,0,2]);
  expect(arranged[1000]!.status).toBe("unchanged");
});

it("materializes path lists only when reported or used for selection", () => {
  const map = vi.spyOn(files, "map");
  try {
    const group = fileGroup(files, 1, "index", "Staged");
    expect(group.files).toBe(files);
    expect(map).not.toHaveBeenCalled();
    const paths = group.paths;
    expect(paths[0]).toBe(files[0]!.path);
    expect(group.paths).toBe(paths);
    const keys = group.keys;
    expect(keys[0]).toBe("1:" + paths[0]);
    expect(keys).toBe(group.keys);
  } finally {
    map.mockRestore();
  }
});

it("reports a separate index without mapping unstaged paths, including a hidden index", () => {
  const unstaged = fileGroup(files, 0, "worktree");
  const staged = fileGroup(files.slice(1, 3), 1, "index");
  const map = vi.spyOn(files, "map");
  try {
    expect(stagedShown(pathsBySection([unstaged], 2), true, [])).toEqual([]);
    const shown = pathsBySection([unstaged, staged], 2);
    expect(stagedShown(shown, true, [])).toEqual([files[1]!.path, files[2]!.path]);
    expect(map).not.toHaveBeenCalled();
    expect(shown[0]).toHaveLength(60_000);
    expect(shown[0]).toBe(unstaged.paths);
    expect(map).toHaveBeenCalledTimes(1);
  } finally {
    map.mockRestore();
  }
});

it("defers 60k keys until a range and rechecks direct marks after filtering", () => {
  const group = fileGroup(files, 0, "worktree");
  const map = vi.spyOn(files, "map");
  try {
    const plain = clickFile(EMPTY_SELECTION, group, files[1]!.path, { ctrl: false, shift: false });
    expect([...plain.paths]).toEqual(["0:" + files[1]!.path]);
    expect(plain.group).toBe(group.id);
    const filtered = fileGroup(files.slice(2), 0, "worktree");
    expect(plain.group).not.toBe(filtered.id);
    expect(shownMarks(plain, groupKeys([filtered])).paths.size).toBe(0);
    const ctrl = clickFile(plain, group, files[3]!.path, { ctrl: true, shift: false });
    expect(ctrl.paths.size).toBe(2);
    expect(ctrl.group).toBe(group.id);
    expect(map).not.toHaveBeenCalled();
    const range = clickFile(plain, group, files[3]!.path, { ctrl: false, shift: true });
    expect([...range.paths]).toEqual(group.keys.slice(1, 4));
    expect(map).toHaveBeenCalledTimes(1);
  } finally {
    map.mockRestore();
  }
});

it("builds the index without tuples and avoids extra arrays for untracked counts", () => {
  const staged = files.slice(0,1000);
  const map = vi.spyOn(staged,"map");
  const filter = vi.spyOn(files,"filter");
  expect(mergeIndex([], staged).length).toBe(1000);
  expect(hiddenFiles(60000, untrackedCount([files]), [{ files: staged }], true)).toBe(59000);
  expect([map.mock.calls.length,filter.mock.calls.length]).toEqual([0,0]);
});

it("selects the touched pane without probing every key and extracts folders directly", () => {
  const rows = groupByDirectory(files,true);
  const flat = vi.spyOn(rows, "flatMap");
  expect(foldersOf(rows).length).toBe(600);
  const marks = new Set<string>();
  const has = vi.spyOn(marks,"has");
  expect(selectAllKeys([files.map(f=>f.path),["a"]],1,marks)).toEqual(["a"]);
  expect([has.mock.calls.length,flat.mock.calls.length]).toEqual([0,0]);
});

it("counts a new filter without rescanning the working tree or copying selected file objects", () => {
  let reads = 0;
  let copies = 0;
  const lists = [files.map(file => ({ ...file, get status() { reads++; return file.status; } }))];
  const shown = [{ files: files.slice(0,1000) }];
  const add = Set.prototype.add;
  const spy = vi.spyOn(Set.prototype, "add").mockImplementation(function(this: Set<unknown>, value) {
    if (typeof value === "object" && value !== null && "path" in value) copies++;
    return add.call(this, value);
  });
  let total = 0;
  try {
    const untracked = untrackedCount(lists);
    for (let i = 0; i < 10; i++) {
      total += hiddenFiles(60000, untracked, shown, true);
    }
  } finally { spy.mockRestore(); }
  expect(total).toBe(590000);
  expect([reads, copies]).toEqual([60000,0]);
});
