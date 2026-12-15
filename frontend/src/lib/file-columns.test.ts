import { describe, expect, it, vi } from "vitest";
import type { FileEntry } from "$lib/ipc";
import { changesFirst, DEFAULT_VIEW, groupByDirectory } from "./file-view";
import {
  onceForList,
  fileOrderKey,
  DEFAULT_COLUMNS,
  DEFAULT_SORT,
  columnItems,
  columnReason,
  directoryOf,
  extensionOf,
  lfsLabel,
  gridColumns,
  mergeTable,
  nextSort,
  shownColumns,
  sortRows,
  toggleColumn,
} from "./file-columns";

function entry(path: string, status: FileEntry["status"] = "modified", mode: FileEntry["mode"] = "plain"): FileEntry {
  return { path, oldPath: null, status, mode, modeChange: null, similarity: null };
}

const paths = (files: readonly FileEntry[]) => files.map((file) => file.path);

describe("sorting the rows", () => {
  it("distinguishes all-file search from the Unchanged switch for the same tree", () => {
    const list = [entry("a", "unchanged"), entry("z")];
    const view = { ...DEFAULT_VIEW, unchanged: true };
    const order = (search: boolean) => onceForList(list, fileOrderKey(view, DEFAULT_SORT, search),
      () => search ? changesFirst(list) : list);
    expect(paths(order(true))).toEqual(["z", "a"]);
    expect(paths(order(false))).toEqual(["a", "z"]);
    expect(fileOrderKey(view, { key: "lfs", descending: false }, false)).toBeNull();
  });

  const files = [
    entry("src/zeta.rs", "added"),
    entry("docs/alpha.md", "deleted"),
    entry("beta.txt", "conflicted"),
    entry("src/lib/alpha.rs", "untracked"),
  ];

  it("goes by name by default, then by path for the same name", () => {
    expect(DEFAULT_SORT).toEqual({ key: "name", descending: false });
    expect(paths(sortRows(files, DEFAULT_SORT, false))).toEqual([
      "docs/alpha.md",
      "src/lib/alpha.rs",
      "beta.txt",
      "src/zeta.rs",
    ]);
  });

  it("sorts by path, and turns round when asked", () => {
    const byPath = paths(sortRows(files, { key: "path", descending: false }, false));
    expect(byPath).toEqual(["beta.txt", "docs/alpha.md", "src/lib/alpha.rs", "src/zeta.rs"]);
    expect(paths(sortRows(files, { key: "path", descending: true }, false))).toEqual([...byPath].reverse());
  });

  it("puts conflicts first when sorted by state", () => {
    expect(paths(sortRows(files, { key: "change", descending: false }, false))).toEqual([
      "beta.txt",
      "src/zeta.rs",
      "docs/alpha.md",
      "src/lib/alpha.rs",
    ]);
  });

  it("uses the default locale for names and full path ties in either direction", () => {
    const mixed = ["b/É", "a/E\u0301", "α", "d/z2", "d/z10", "中", "a/É", "А", "src/a", "A", "🪴"];
    const collator = new Intl.Collator();
    const name = (path: string) => path.slice(path.lastIndexOf("/") + 1);
    for (const descending of [false, true]) {
      const expected = mixed.toSorted((a, b) => (descending ? -1 : 1) *
        (collator.compare(name(a), name(b)) || collator.compare(a, b)));
      expect(paths(sortRows(mixed.map(path => entry(path)), { key: "name", descending }, false))).toEqual(expected);
    }
  });

  it("keeps repeated names in path order, even with equivalent Unicode spellings", () => {
    const compare = new Intl.Collator().compare;
    for (const names of [["a", "z", "中"], ["É", "E\u0301", "α"]]) {
      const input = Array.from({ length: 6000 }, (_, i) => entry(`d${i % 101}/${names[i % names.length]}`));
      for (const descending of [false, true]) {
        const name = (file: FileEntry) => file.path.split("/")[1]!;
        const expected = input.toSorted((a, b) => (descending ? -1 : 1) *
          (compare(name(a), name(b)) || compare(a.path, b.path)));
        const actual = sortRows(input, { key: "name", descending }, false);
        expect(actual.every((file, i) => file === expected[i])).toBe(true);
      }
    }
  });

  it("skips the lowercase presort for a root file followed by an ordered directory", () => {
    const files = Array.from({ length: 60_000 }, (_, i) =>
      entry(i ? `src/component${String(i).padStart(5, "0")}.ts` : "README.md", "added"));
    const fold = vi.spyOn(String.prototype, "toLowerCase");
    try {
      const sorted = sortRows(files, DEFAULT_SORT, false);
      expect(fold.mock.calls.length).toBe(0);
      expect(sorted.at(-1)).toBe(files[0]);
      expect(files.slice(1).every((file, i) => sorted[i] === file)).toBe(true);
    } finally {
      fold.mockRestore();
    }
  });

  it("checks distinct names against the locale and preserves late ties", () => {
    const compare = new Intl.Collator().compare;
    for (const tail of [["X1.ts"], ["z/É", "a/E\u0301", "é", "x-1.ts", "_x", "z/É"]]) {
      const input = Array.from({ length: 5000 }, (_, i) =>
        entry(`d${i}/${i % 3 ? "Build" : "build"}${i * 571 % 5000}.ts`)).concat(tail.map(p => entry(p)));
      const name = (f: FileEntry) => f.path.slice(f.path.indexOf("/") + 1);
      for (const descending of [false, true]) {
        const expected = input.toSorted((a, b) => (descending ? -1 : 1) *
          (compare(name(a), name(b)) || compare(a.path, b.path)));
        const actual = sortRows(input, { key: "name", descending }, false);
        expect(actual.every((file, i) => file === expected[i])).toBe(true);
      }
    }
  });

  it("orders large State and Extension groups like a stable column sort", () => {
    const compare = new Intl.Collator().compare;
    for (const names of [["a.md", "b.ts", "c.md", "x", ".gitignore"], ["É", "E\u0301", "α", "d.c"]]) {
      const input = Array.from({ length: 6000 }, (_, i) =>
        entry(`d${i % 101}/${names[i % names.length]}`, i % 7 ? "added" : "modified"));
      for (const key of ["change", "extension"] as const) {
        for (const descending of [false, true]) {
          const value = (f: FileEntry) => key === "extension" ? extensionOf(f.path) : f.status === "added" ? "1" : "0";
          const name = (f: FileEntry) => f.path.slice(f.path.indexOf("/") + 1);
          const expected = input.toSorted((a, b) => (descending ? -1 : 1) *
            (compare(value(a), value(b)) || compare(name(a), name(b)) || compare(a.path, b.path)));
          const actual = sortRows(input, { key, descending }, false);
          expect(actual.every((file, i) => file === expected[i])).toBe(true);
        }
      }
    }
  });

  it("keeps folders in path order in the tree and sorts inside each", () => {
    const sorted = sortRows(files, { key: "name", descending: true }, true);
    expect(paths(sorted)).toEqual(["beta.txt", "docs/alpha.md", "src/zeta.rs", "src/lib/alpha.rs"]);
  });

  // Shift+click ticks a range in the order of the list; the tree has to draw that order.
  it("lists the rows in the order the tree draws them", () => {
    const tree = [entry("b.txt"), entry("gen/a.txt", "untracked"), entry("a.txt"), entry("src/x.rs")];
    const sorted = sortRows(tree, DEFAULT_SORT, true);
    const drawn = groupByDirectory(sorted, true).flatMap((row) => (row.kind === "file" ? [row.file.path] : []));
    expect(paths(sorted)).toEqual(drawn);
  });

  it("does not touch the list it was given", () => {
    const before = paths(files);
    sortRows(files, { key: "path", descending: true }, false);
    expect(paths(files)).toEqual(before);
  });
});

describe("a click on a column heading", () => {
  it("sorts by that column, and a second click turns the order round", () => {
    expect(nextSort(DEFAULT_SORT, "path")).toEqual({ key: "path", descending: false });
    expect(nextSort({ key: "path", descending: false }, "path")).toEqual({ key: "path", descending: true });
    expect(nextSort({ key: "path", descending: true }, "path")).toEqual({ key: "path", descending: false });
  });
});

describe("the path column", () => {
  it("shows the folder a row is in", () => {
    expect(directoryOf("src/lib/a.ts")).toBe("src/lib/");
    expect(directoryOf("README.md")).toBe("");
  });
});

describe("the columns shown", () => {
  it("shows three by default, the name always", () => {
    expect(shownColumns(DEFAULT_COLUMNS, false)).toEqual(["name", "change", "path"]);
    expect(shownColumns({ extension: false, change: false, lfs: false, path: false }, false)).toEqual(["name"]);
  });

  it("leaves the path to the folder rows of the tree", () => {
    expect(shownColumns(DEFAULT_COLUMNS, true)).toEqual(["name", "change"]);
    expect(columnReason("path", true)).toMatch(/folder/);
    expect(columnReason("path", false)).toBeNull();
    expect(columnReason("name", false)).toMatch(/always/);
  });

  // Fixed widths wider than the panel scrolled it sideways, cut names short and left the
  // path far off; the last column takes what is left instead, as in SmartGit.
  it("formats pixel widths for grid columns, the last one filling the rest", () => {
    expect(gridColumns(["name", "change", "path"])).toBe("180px 96px minmax(60px, 1fr)");
    expect(gridColumns(["name", "change"], { name: 200, change: 80 })).toBe("200px minmax(80px, 1fr)");
  });
});

describe("the stored table settings", () => {
  it("falls back to the defaults for anything missing or malformed", () => {
    expect(mergeTable(null)).toEqual({ columns: DEFAULT_COLUMNS, sort: DEFAULT_SORT, widths: expect.any(Object) });
    expect(mergeTable({ columns: { change: false, path: "no" }, sort: { key: "size", descending: true } })).toEqual({
      columns: { ...DEFAULT_COLUMNS, change: false },
      sort: DEFAULT_SORT,
      widths: expect.any(Object),
    });
    expect(mergeTable({ sort: { key: "path", descending: true } }).sort).toEqual({ key: "path", descending: true });
    expect(mergeTable({ widths: { name: 300 } }).widths.name).toBe(300);
  });
});

// Customise View opened on nothing to customise: a switch under a column's name and a
// Size that was always off (#34).
describe("the columns in Customise View", () => {
  it("lists the columns, the name always on and not to be turned off", () => {
    expect(columnItems({ extension: false, change: true, lfs: true, path: true }, false)).toEqual([
      { key: "name", label: "Name", checked: true, reason: "The name is always shown" },
      { key: "extension", label: "Extension", checked: false, reason: null },
      { key: "change", label: "State", checked: true, reason: null },
      { key: "lfs", label: "LFS", checked: true, reason: null },
      { key: "path", label: "Path", checked: true, reason: null },
    ]);
  });

  it("says why the path cannot be shown in the tree, and shows it unticked there", () => {
    const path = columnItems(DEFAULT_COLUMNS, true).find((item) => item.key === "path");
    expect(path).toMatchObject({ checked: false, reason: expect.stringMatching(/folder/) });
  });

  it("turns one column over and leaves the others", () => {
    expect(toggleColumn(DEFAULT_COLUMNS, "change")).toEqual({ ...DEFAULT_COLUMNS, change: false });
    expect(toggleColumn(DEFAULT_COLUMNS, "name")).toEqual(DEFAULT_COLUMNS);
  });
});

describe("the extension and LFS columns", () => {
  it("shows the extension without its dot", () => {
    expect(extensionOf("src/app.Test.ts")).toBe("ts");
    expect(extensionOf(".gitignore")).toBe("");
    expect(extensionOf("Makefile")).toBe("");
  });

  it("sorts by extension, then by name", () => {
    const files = [entry("b.rs"), entry("a.ts"), entry("c.md"), entry("a.rs")];
    expect(paths(sortRows(files, { key: "extension", descending: false }, false))).toEqual([
      "c.md",
      "a.rs",
      "b.rs",
      "a.ts",
    ]);
  });

  it("names the lock, else whether the file can be locked", () => {
    expect(lfsLabel(undefined)).toBe("");
    expect(lfsLabel({ lockable: false, lock: null })).toBe("LFS");
    expect(lfsLabel({ lockable: true, lock: null })).toBe("lockable");
    expect(lfsLabel({ lockable: true, lock: "ann" })).toBe("locked by ann");
    expect(lfsLabel({ lockable: true, lock: "" })).toBe("locked");
  });

  it("sorts by the LFS cell", () => {
    const states = new Map([
      ["a.psd", { lockable: true, lock: null }],
      ["b.psd", { lockable: true, lock: "ann" }],
    ]);
    const sorted = sortRows([entry("b.psd"), entry("a.psd"), entry("c.txt")], { key: "lfs", descending: false }, false, (path) =>
      states.get(path),
    );
    expect(paths(sorted)).toEqual(["c.txt", "a.psd", "b.psd"]);
  });

  it("are hidden by default", () => {
    expect(DEFAULT_COLUMNS.extension).toBe(false);
    expect(DEFAULT_COLUMNS.lfs).toBe(false);
  });
});

describe("onceForList", () => {
  it("builds once per list and key, again for another key, always without one", () => {
    const list: string[] = [];
    let built = 0;
    const make = () => ++built;
    expect(onceForList(list, "a", make)).toBe(1);
    expect(onceForList(list, "a", make)).toBe(1);
    expect(onceForList([], "a", make)).toBe(2);
    expect(onceForList(list, "b", make)).toBe(3);
    expect(onceForList(list, "a", make)).toBe(1);
    expect(onceForList(list, null, make)).toBe(4);
    expect(onceForList(list, "b", make)).toBe(3);
  });
});
