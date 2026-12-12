import { expect, it, vi } from "vitest";
import { sortRows } from "./file-columns";
import { mergeIndex, selectAllKeys } from "./files-panel";
import { changesFirst, hiddenFiles, untrackedCount, groupByDirectory, foldersOf } from "./file-view";
import { fileState } from "./file-state";

const files = Array.from({ length: 60000 }, (_, i) => ({
  path: "src/" + Math.floor(i/100) + "/f" + i, mode: "plain" as const,
  status: i%60 ? "unchanged" as const : "modified" as const,
}));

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
