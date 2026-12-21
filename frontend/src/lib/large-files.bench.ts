import { it } from "vitest";
import { menuRows } from "./file-menu";
import { sortRows } from "./file-columns";
import { keepFileList, searchFiles } from "./file-view";
import type { FileEntry } from "./ipc";

const files = Array.from({ length: 60_000 }, (_, i): FileEntry => ({
  path: `src/${Math.floor(i / 100)}/file${i % 100}.${i % 2 ? "ts" : "css"}`,
  mode: "plain",
  status: i % 50 ? "unchanged" : "modified",
}));
const distinct = files.map((file, i) => ({ ...file, path: `src/${i}/component${i * 571 % files.length}.ts` }));
const ordered = files.map((_, i): FileEntry => ({
  path: i ? `src/component${String(i).padStart(5, "0")}.ts` : "README.md",
  status: "added",
  mode: "plain",
}));
const fresh = structuredClone(files);
const before = searchFiles(files, true);
const options = { time: 400, iterations: 5 };

it("60k file lists", { timeout: 30000 }, async ({ bench }) => {
  for (const key of ["name", "extension", "change"] as const) {
    await bench("sort by " + key, () => {
      sortRows(key === "name" ? distinct : files, { key, descending: false }, false);
    }).run(options);
  }
  await bench("sort a root file and an ordered directory by name", () => {
    sortRows(ordered, { key: "name", descending: false }, false);
  }).run(options);
  await bench("repeat a worktree search", () => {
    const next = searchFiles(fresh, true);
    keepFileList(before.unstaged, next.unstaged);
    keepFileList(before.found, next.found);
  }).run(options);
});

it("builds menu selections", { timeout: 30000 }, async ({ bench }) => {
  for (const n of [10000, 60000]) {
    const rows = files.slice(0, n);
    for (const count of [1, 1000, n]) {
      const paths = rows.slice(-count).map((row) => row.path);
      await bench(`select ${count} of ${n}`, () => {
        menuRows(paths, rows, []).hasModeChange(rows);
      }).run(options);
    }
  }
});
