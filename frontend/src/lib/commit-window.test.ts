import { describe, expect, it } from "vitest";
import type { FileEntry } from "$lib/ipc";
import {
  amendMessage,
  counter,
  listedFiles,
  menuLabel,
  opening,
  leftOut,
  parseCommitWindow,
  partialQuestion,
  planCommit,
  ready,
  readyBlocker,
  recentMessages,
  sortedFiles,
  splitPath,
  parseColumnWidths,
  DEFAULT_COLUMN_WIDTHS,
  stateSide,
} from "./commit-window";

const file = (path: string, status: FileEntry["status"] = "modified"): FileEntry => ({
  path,
  oldPath: null,
  status,
  mode: "plain",
  modeChange: null,
  similarity: null,
});

describe("parseCommitWindow", () => {
  it("reads the repository and the root", () => {
    expect(parseCommitWindow("?repo=3&root=D%3A%5Cmy%20repo")).toEqual({ repo: 3, root: "D:\\my repo", paths: [] });
  });
  it("reads the files it was opened for", () => {
    expect(parseCommitWindow("?repo=3&root=r&path=a%20b.txt&path=dir/c%2Bd%26e")?.paths).toEqual([
      "a b.txt",
      "dir/c+d&e",
    ]);
  });
  it("refuses a window without either", () => {
    expect(parseCommitWindow("?repo=0&root=x")).toBeNull();
    expect(parseCommitWindow("?repo=3")).toBeNull();
  });
});

describe("opening", () => {
  const staged = [file("a.txt"), file("b.txt")];
  const unstaged = [file("b.txt"), file("c.txt", "untracked")];
  it("ticks everything staged, or every local change when nothing is", () => {
    expect(opening([], staged, unstaged)).toEqual({ mode: "staged", ticked: ["a.txt", "b.txt"] });
    expect(opening([], [], unstaged)).toEqual({ mode: "local", ticked: ["b.txt", "c.txt"] });
  });
  it("ticks only the chosen files, in Local Changes when one has unstaged changes", () => {
    expect(opening(["a.txt"], staged, unstaged)).toEqual({ mode: "staged", ticked: ["a.txt"] });
    expect(opening(["c.txt", "a.txt"], staged, unstaged)).toEqual({ mode: "local", ticked: ["a.txt", "c.txt"] });
    expect(opening(["gone.txt", "b.txt"], staged, unstaged)).toEqual({ mode: "local", ticked: ["b.txt"] });
  });
});

describe("listedFiles", () => {
  const staged = [file("a.txt"), file("b.txt")];
  const unstaged = [file("b.txt"), file("c.txt", "untracked")];
  it("lists only staged files in staged mode", () => {
    expect(listedFiles("staged", staged, unstaged).map((f) => f.path)).toEqual(["a.txt", "b.txt"]);
  });
  it("lists a partly staged file once in local mode", () => {
    expect(listedFiles("local", staged, unstaged).map((f) => f.path)).toEqual(["a.txt", "b.txt", "c.txt"]);
  });
});

describe("stateSide", () => {
  const staged = [file("a.txt"), file("b.txt")];
  const unstaged = [file("b.txt"), file("c.txt", "untracked")];
  it("reads the index side of everything in staged mode", () => {
    expect(stateSide("staged", "a.txt", staged, unstaged)).toBe("index");
  });
  it("reads a file only in the index as staged in local mode", () => {
    expect(stateSide("local", "a.txt", staged, unstaged)).toBe("index");
  });
  it("reads a partly staged file by what is left to stage", () => {
    expect(stateSide("local", "b.txt", staged, unstaged)).toBe("worktree");
  });
  it("reads an unstaged file by the working tree", () => {
    expect(stateSide("local", "c.txt", staged, unstaged)).toBe("worktree");
  });
});

describe("sortedFiles", () => {
  const files = [file("z/b.txt"), file("a/c.txt"), file("m.txt")];
  it("sorts by name, then reverses", () => {
    expect(sortedFiles(files, "name", false).map((f) => splitPath(f.path).name)).toEqual(["b.txt", "c.txt", "m.txt"]);
    expect(sortedFiles(files, "name", true)[0]?.path).toBe("m.txt");
  });
  it("sorts by directory, the root first", () => {
    expect(sortedFiles(files, "directory", false).map((f) => f.path)).toEqual(["m.txt", "a/c.txt", "z/b.txt"]);
  });
});

describe("counter", () => {
  it("counts a single modified file with its status sign", () => {
    expect(counter([file("a")])).toBe("1 file (~1)");
  });
  it("breaks several files down by kind", () => {
    expect(counter([file("a", "added"), file("b", "untracked"), file("c"), file("d", "deleted")])).toBe(
      "4 files (+2 ~1 -1)",
    );
  });
  it("says so when nothing is selected", () => {
    expect(counter([])).toBe("0 files");
  });
});

describe("planCommit", () => {
  const staged = [file("a"), file("b")];
  it("commits everything staged when every staged file is ticked", () => {
    expect(planCommit("staged", ["a", "b"], staged, [])).toEqual({ stage: [], only: [] });
  });
  it("narrows a staged commit to the ticked files", () => {
    expect(planCommit("staged", ["a"], staged, [])).toEqual({ stage: [], only: ["a"] });
  });
  it("stages the ticked local files with working tree changes and commits exactly the ticked ones", () => {
    expect(planCommit("local", ["a", "c"], staged, [file("c")])).toEqual({ stage: ["c"], only: ["a", "c"] });
  });
  it("stages a partly staged file whole", () => {
    expect(planCommit("local", ["a"], staged, [file("a")])).toEqual({ stage: ["a"], only: ["a"] });
  });
});

describe("ready", () => {
  const base = {
    message: "fix",
    template: null,
    ticked: 1,
    stagedTotal: 1,
    amend: false,
    unborn: false,
    busy: false,
    committing: false,
    conflicted: 0,
  };
  it("needs a message and a ticked file", () => {
    expect(ready(base)).toBe(true);
    expect(ready({ ...base, message: " " })).toBe(false);
    expect(ready({ ...base, ticked: 0 })).toBe(false);
  });
  it("holds while a ticked file is conflicted", () => {
    expect(ready({ ...base, conflicted: 1 })).toBe(false);
  });
  it("lets Amend reword when nothing is staged at all", () => {
    expect(ready({ ...base, ticked: 0, stagedTotal: 0, amend: true })).toBe(true);
  });
  it("does not let Amend with no ticked file commit the staged ones", () => {
    expect(ready({ ...base, ticked: 0, stagedTotal: 2, amend: true })).toBe(false);
  });
  it("says why it holds", () => {
    expect(readyBlocker(base)).toBeNull();
    expect(readyBlocker({ ...base, message: " " })).toBe("Write a commit message first");
    expect(readyBlocker({ ...base, ticked: 0 })).toBe("Tick the files to commit");
    expect(readyBlocker({ ...base, ticked: 0, stagedTotal: 2, amend: true })).toMatch(/^Tick the files to amend with/);
  });
});

describe("leftOut", () => {
  const staged = [file("a"), file("b")];
  const unstaged = [file("b"), file("c", "untracked")];
  it("is nothing when every local change is ticked", () => {
    expect(leftOut("local", new Set(["a", "b", "c"]), staged, unstaged)).toEqual([]);
  });
  it("lists the unticked files", () => {
    expect(leftOut("local", new Set(["a", "c"]), staged, unstaged)).toEqual(["b"]);
  });
  it("in staged mode also lists every file with changes not staged, ticked or not", () => {
    expect(leftOut("staged", new Set(["a", "b"]), staged, unstaged)).toEqual(["b", "c"]);
    expect(leftOut("staged", new Set(["a"]), staged, unstaged)).toEqual(["b", "c"]);
  });
  it("asks with the files named and the button the commit was started with", () => {
    const question = partialQuestion(["b", "c"], true);
    expect(question.message).toContain("2 files");
    expect(question.items).toEqual(["b", "c"]);
    expect(question.confirm).toBe("Commit & Push");
  });
});

describe("messages", () => {
  const log = [
    { summary: "b", body: "more" },
    { summary: "a", body: "" },
    { summary: "a", body: "" },
  ];
  it("offers each message once, whole, newest first", () => {
    expect(recentMessages(log)).toEqual(["b\n\nmore", "a"]);
  });
  it("cuts a long subject for the row", () => {
    expect(menuLabel("x".repeat(70) + "\nbody").endsWith("…")).toBe(true);
    expect(menuLabel("short\nbody")).toBe("short");
  });
});

describe("amendMessage", () => {
  it("takes the last message and remembers what was typed", () => {
    expect(amendMessage(true, "draft", "last", null)).toEqual({ message: "last", before: "draft" });
  });
  it("gives the draft back when the message was not touched", () => {
    expect(amendMessage(false, "last", "last", "draft")).toEqual({ message: "draft", before: null });
  });
  it("keeps an edited message", () => {
    expect(amendMessage(false, "last, edited", "last", "draft")).toEqual({
      message: "last, edited",
      before: null,
    });
  });
});

describe("parseColumnWidths", () => {
  it("falls back to the defaults for nothing stored or junk", () => {
    expect(parseColumnWidths(null)).toEqual(DEFAULT_COLUMN_WIDTHS);
    expect(parseColumnWidths("not json")).toEqual(DEFAULT_COLUMN_WIDTHS);
  });
  it("keeps stored widths and holds the minimum", () => {
    expect(parseColumnWidths(JSON.stringify({ name: 300, state: 10 }))).toEqual({ name: 300, state: 60 });
  });
});

it("only filters untracked files for an implicit empty-index selection", () => {
  const local = [file("a"), file("b", "untracked")];
  expect(opening([], [], local, "tracked").ticked).toEqual(["a"]);
  expect(opening(["b"], [], local, "tracked").ticked).toEqual(["b"]);
  expect(opening([], [file("c")], local, "tracked").ticked).toEqual(["c"]);
});
