import { expect, it, vi } from "vitest";
import { groupByDirectory } from "./file-view";
import { groupKeys } from "./files-panel";
import { rowKey, shownMarks } from "./multi-select";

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
  const panels = $derived(groups.map(group => groupByDirectory(group.files, true, collapsed)));
  const orderSet = $derived(groupKeys(groups));
  const current = () => ({ groups, panels, orderSet });
  const key = rowKey(0, files[0]!.path);
  const marked = { paths: new Set([key]), anchor: key };
  expect(current().panels[0]!.length).toBe(60600);
  const flat = vi.spyOn(current().groups, "flatMap");
  const kept = current().orderSet;
  const copies = flat.mock.results.reduce((n, r) => n + r.value.length, 0);
  flat.mockRestore();
  collapsed = new Set(["src/0/"]);
  expect(current().panels[0]!.length).toBe(60500);
  expect(shownMarks(marked, current().orderSet)).toBe(marked);
  expect([calls, copies, current().orderSet === kept]).toEqual([60000, 0, true]);
  filter = "src/1/";
  expect(current().panels[0]!.length).toBe(101);
  expect(shownMarks(marked, current().orderSet).paths.size).toBe(0);
});
