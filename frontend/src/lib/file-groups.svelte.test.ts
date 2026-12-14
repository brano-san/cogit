import { expect, it, vi } from "vitest";
import { directoryRows, indexDirectories } from "./file-view";
import { groupKeys } from "./files-panel";
import { rowKey, shownMarks } from "./multi-select";
import { filesView } from "$stores/files-view.svelte";
import { sortRows } from "./file-columns";

it("replaces file sort and view settings without proxying the hot loop", () => {
  const sort = { key: "path" as const, descending: true };
  const view = { ...filesView.current, directories: true };
  const previous = filesView.sort;
  const current = filesView.current;
  const files = ["a", "z"].map(path => ({ path, mode: "plain" as const, status: "added" as const }));
  const first = $derived(sortRows(files, filesView.sort, filesView.current.directories)[0]!.path);
  const read = () => first;
  try {
    expect(read()).toBe("a");
    filesView.setSort(sort);
    filesView.set(view);
    expect(read()).toBe("z");
    expect(filesView.sort).toBe(sort);
    expect(filesView.current).toBe(view);
    expect(structuredClone(filesView.commit)).toEqual(filesView.commit);
  } finally {
    filesView.setSort(previous);
    filesView.set(current);
  }
});

it("keeps the filtered paths and marks when a folder closes", () => {
  const files = Array.from({ length: 60000 }, (_, i) => ({
    path: "src/" + Math.floor(i / 100) + "/f" + i,
    mode: "plain" as const, status: "modified" as const, oldPath: null, modeChange: null, similarity: null,
  }));
  let collapsed = $state.raw(new Set<string>());
  let filter = $state("");
  let calls = 0;
  const groups = $derived.by(() => {
    const filtered = files.filter(file => { calls++; return file.path.startsWith(filter); });
    const paths = filtered.map(file => file.path);
    return [{ files: filtered, keys: paths.map(path => rowKey(0, path)) }];
  });
  const directories = $derived(groups.map(group => indexDirectories(group.files)));
  const panels = $derived(directories.map(index => directoryRows(index, collapsed)));
  const orderSet = $derived(groupKeys(groups));
  const current = () => ({ groups, panels, orderSet, directories });
  const key = rowKey(0, files[0]!.path);
  const marked = { paths: new Set([key]), anchor: key };
  expect(current().panels[0]!.length).toBe(60600);
  const flat = vi.spyOn(current().groups, "flatMap");
  const kept = current().orderSet;
  const indexed = current().directories;
  const copies = flat.mock.results.reduce((n, r) => n + r.value.length, 0);
  flat.mockRestore();
  collapsed = new Set(["src/0/"]);
  expect(current().panels[0]!.length).toBe(60500);
  expect(current().directories).toBe(indexed);
  expect(shownMarks(marked, current().orderSet)).toBe(marked);
  expect([calls, copies, current().orderSet === kept]).toEqual([60000, 0, true]);
  filter = "src/1/";
  expect(current().panels[0]!.length).toBe(101);
  expect(shownMarks(marked, current().orderSet).paths.size).toBe(0);
});
