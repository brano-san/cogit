import { beforeEach, describe, expect, it, vi } from "vitest";

const diffFile = vi.fn();
const commands = {
  diffFile,
  diffPreview: vi.fn(async (...args: unknown[]) => {
    const reply = await diffFile(...args);
    return reply.status === "ok" ? { ...reply, data: [reply.data, null] } : reply;
  }),
  diffEdited: vi.fn(),
  readEditable: vi.fn(),
  imageSides: vi.fn(),
  discardSelection: vi.fn(),
  stageSelection: vi.fn(),
  stashHunks: vi.fn(),
};

/** Stands in for the on-disk store: the branch keeps its view preferences there. */
const stored = new Map<string, unknown>();
let storeFails = false;

vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands }));
vi.mock("$lib/settings-file", () => ({
  readKey: async (key: string) => {
    if (storeFails) throw new Error("store unavailable");
    return stored.get(key);
  },
  writeKey: async (key: string, value: unknown) => {
    if (storeFails) throw new Error("store unavailable");
    stored.set(key, value);
  },
}));

const { diff, EDIT_SETTLE_MS } = await import("./diff.svelte");
const { diffEdit } = await import("./diff-edit.svelte");

const REPO = { 0: 1 } as unknown as import("$lib/ipc").RepoId;
const SPEC = { kind: "workTreeVsIndex" } as const;

function textDiff() {
  return {
    status: "ok" as const,
    data: {
      kind: "text" as const,
      hunks: [],
      eol: { old: "lf" as const, new: "lf" as const, normalized: false },
      lossyEncoding: false,
      language: null,
      oldTotal: 0,
      newTotal: 0,
      oldText: null,
      newText: null,
    },
  };
}

describe("diff store", () => {
  beforeEach(() => {
    commands.diffFile.mockReset();
    commands.diffFile.mockResolvedValue(textDiff());
    diff.clear();
  });

  it("leaves a file that was not touched alone", async () => {
    await diff.load(REPO, SPEC, "untouched.txt");
    commands.diffFile.mockClear();

    await diff.dropIfAffected(["other.txt"]);

    expect(diff.path).toBe("untouched.txt");
    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  // The watcher is quiet right after our own writes: an edit by somebody else made during
  // the mutation reaches an open diff of another file only through this (W-06).
  it("re-reads the diff of a file the mutation did not touch", async () => {
    await diff.load(REPO, SPEC, "untouched.txt");
    commands.diffFile.mockClear();

    await diff.afterWrite(["other.txt"]);

    expect(diff.path).toBe("untouched.txt");
    expect(commands.diffFile).toHaveBeenCalledOnce();
  });

  it("re-reads once when the file was one of the paths, and not at all when the pass does it", async () => {
    await diff.load(REPO, SPEC, "staged.txt");
    commands.diffFile.mockClear();

    await diff.afterWrite(["staged.txt"]);
    expect(commands.diffFile).toHaveBeenCalledOnce();

    commands.diffFile.mockClear();
    await diff.afterWrite(["other.txt"], false);
    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  it("re-diffs the shown file instead of blanking the panel", async () => {
    await diff.load(REPO, SPEC, "staged.txt");
    commands.diffFile.mockClear();

    await diff.dropIfAffected(["staged.txt"]);

    expect(diff.path).toBe("staged.txt");
    expect(commands.diffFile).toHaveBeenCalledOnce();
  });

  it("re-diffs it when the file is one of several touched at once", async () => {
    await diff.load(REPO, SPEC, "b.txt");

    await diff.dropIfAffected(["a.txt", "b.txt", "c.txt"]);

    expect(diff.path).toBe("b.txt");
  });

  // A watcher pass re-read the file whose first diff was still on its way; another file
  // clicked meanwhile won, and the stale pass, finding no diff, cleared the panel under it.
  it("leaves alone a file clicked while it re-read the one before", async () => {
    const later = () => {
      let settle!: (value: unknown) => void;
      const promise = new Promise((resolve) => (settle = resolve));
      return { promise, settle };
    };
    const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
    const first = later();
    const again = later();
    const other = later();
    commands.diffFile.mockReturnValueOnce(first.promise).mockReturnValueOnce(again.promise).mockReturnValueOnce(other.promise);

    void diff.load(REPO, SPEC, "a.txt");
    await tick();
    const pass = diff.refreshFromDisk();
    await tick();
    const click = diff.load(REPO, SPEC, "b.txt");
    await tick();
    again.settle(textDiff());
    await pass;
    other.settle(textDiff());
    await click;
    first.settle(textDiff());

    expect(diff.path).toBe("b.txt");
    expect(diff.diff).not.toBeNull();
  });

  it("clears the panel once the file no longer differs", async () => {
    await diff.load(REPO, SPEC, "gone.txt");
    commands.diffFile.mockResolvedValue({ status: "ok", data: { kind: "unchanged" } });

    await diff.dropIfAffected(["gone.txt"]);

    expect(diff.path).toBeNull();
    expect(diff.diff).toBeNull();
  });

  it("clears the panel when the file can no longer be diffed at all", async () => {
    await diff.load(REPO, SPEC, "deleted.txt");
    commands.diffFile.mockResolvedValue({
      status: "error",
      error: { kind: "invalidState", data: "no such path" },
    });

    await diff.dropIfAffected(["deleted.txt"]);

    expect(diff.path).toBeNull();
  });

  describe("a file deleted from both sides (item 1)", () => {
    const absent = {
      status: "error" as const,
      error: { kind: "invalidState", data: "doc/a.md is absent from both sides of the diff" },
    };

    it("is a calm state, not an error, and the diff is not asked for again", async () => {
      await diff.load(REPO, SPEC, "doc/a.md");
      commands.diffFile.mockResolvedValue(absent);

      await diff.dropIfAffected(["doc/a.md"]);
      commands.diffFile.mockClear();
      await diff.refreshFromDisk();
      await diff.reload();

      expect(diff.gone).toBe(true);
      expect(diff.error).toBeNull();
      expect(diff.path).toBe("doc/a.md");
      expect(commands.diffFile).not.toHaveBeenCalled();
    });

    it("reads the file again when the user opens it anew", async () => {
      commands.diffFile.mockResolvedValue(absent);
      await diff.load(REPO, SPEC, "doc/a.md");
      expect(diff.shows(SPEC, "doc/a.md")).toBe(false);

      commands.diffFile.mockResolvedValue(textDiff());
      await diff.load(REPO, SPEC, "doc/a.md");

      expect(diff.gone).toBe(false);
    });

    it("stays an error for a commit, where nothing was deleted from disk", async () => {
      commands.diffFile.mockResolvedValue(absent);
      await diff.load(REPO, { kind: "commitVsParent", oid: "abc" }, "doc/a.md");

      expect(diff.gone).toBe(false);
      expect(diff.error).not.toBeNull();
    });
  });

  it("does nothing when no diff is shown", async () => {
    await expect(diff.dropIfAffected(["a.txt"])).resolves.toBeUndefined();
    expect(diff.path).toBeNull();
  });

  it("does nothing for an empty path list", async () => {
    await diff.load(REPO, SPEC, "kept.txt");
    commands.diffFile.mockClear();

    await diff.dropIfAffected([]);

    expect(diff.path).toBe("kept.txt");
    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  it("knows it already shows a file, so a second click is not a toggle (#7)", async () => {
    await diff.load(REPO, SPEC, "a.txt");

    expect(diff.shows(SPEC, "a.txt")).toBe(true);
    expect(diff.shows({ kind: "indexVsHead" }, "a.txt")).toBe(false);
    expect(diff.shows(SPEC, "b.txt")).toBe(false);
  });

  it("tells commits apart by their id", async () => {
    await diff.load(REPO, { kind: "commitVsParent", oid: "c1" }, "a.txt");

    expect(diff.shows({ kind: "commitVsParent", oid: "c1" }, "a.txt")).toBe(true);
    expect(diff.shows({ kind: "commitVsParent", oid: "c2" }, "a.txt")).toBe(false);
  });

  it("lets a failed diff be asked for again", async () => {
    commands.diffFile.mockResolvedValue({ status: "error", error: { kind: "internal", data: "x" } });
    await diff.load(REPO, SPEC, "a.txt");

    expect(diff.shows(SPEC, "a.txt")).toBe(false);
  });
});

describe("diff view preferences", () => {
  beforeEach(async () => {
    commands.diffFile.mockReset();
    commands.diffFile.mockResolvedValue(textDiff());
    stored.clear();
    storeFails = false;
    diff.clear();
    diff.resetPreferences();
  });

  it("starts side by side, which is what the panel is for", () => {
    expect(diff.layout).toBe("split");
    expect(diff.showMoves).toBe(true);
  });

  it("remembers the layout for the next run", async () => {
    await diff.setLayout("unified");

    expect(stored.get("diffView")).toEqual({ layout: "unified", showMoves: true });
  });

  it("reads the remembered layout back", async () => {
    stored.set("diffView", { layout: "unified", showMoves: false });

    await diff.loadPreferences();

    expect(diff.layout).toBe("unified");
    expect(diff.showMoves).toBe(false);
  });

  it("reads the store only once, however many views ask", async () => {
    stored.set("diffView", { layout: "unified", showMoves: true });

    await diff.loadPreferences();
    stored.set("diffView", { layout: "split", showMoves: true });
    await diff.loadPreferences();

    expect(diff.layout).toBe("unified");
  });

  it("ignores a stored layout that is not a mode it knows", async () => {
    stored.set("diffView", { layout: "three-way", showMoves: true });

    await diff.loadPreferences();

    expect(diff.layout).toBe("split");
  });

  it("ignores stored junk instead of failing to open", async () => {
    stored.set("diffView", "unified");

    await diff.loadPreferences();

    expect(diff.layout).toBe("split");
  });

  it("keeps the default when the store cannot be read", async () => {
    storeFails = true;

    await diff.loadPreferences();

    expect(diff.layout).toBe("split");
  });

  it("still applies the choice when it cannot be written down", async () => {
    storeFails = true;

    await diff.setLayout("unified");

    expect(diff.layout).toBe("unified");
  });

  it("re-runs the diff with move detection off", async () => {
    await diff.load(REPO, SPEC, "moved.rs");
    commands.diffFile.mockClear();

    await diff.setShowMoves(false);

    expect(diff.showMoves).toBe(false);
    const options = commands.diffFile.mock.calls[0]?.[3];
    expect(options.detectMoves).toBe(false);
  });

  it("does not ask the backend again when no file is open", async () => {
    await diff.setShowMoves(false);

    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  it("remembers that moves are shown as ordinary edits", async () => {
    await diff.setShowMoves(false);

    expect(stored.get("diffView")).toEqual({ layout: "split", showMoves: false });
  });
});

describe("clicking from one image to another", () => {
  beforeEach(() => diff.clear());

  it("uses images returned with the classified diff", async () => {
    commands.diffPreview.mockResolvedValueOnce({ status: "ok", data: [{ kind: "image" }, ["old", "new"]] });
    await diff.load(REPO, SPEC, "preview.png");
    expect(diff.images).toEqual(["old", "new"]);
    expect(commands.imageSides).not.toHaveBeenCalled();
  });

  // The pictures take a second round trip; the first file's used to land under the second.
  it("never shows the first image's pictures under the second", async () => {
    commands.diffFile.mockResolvedValue({ status: "ok", data: { kind: "image" } });
    let first!: (value: unknown) => void;
    commands.imageSides.mockReturnValueOnce(new Promise((resolve) => (first = resolve)));
    commands.imageSides.mockResolvedValueOnce({ status: "ok", data: ["b-old", "b-new"] });

    const loadingA = diff.load(REPO, SPEC, "a.png");
    await vi.waitFor(() => expect(commands.imageSides).toHaveBeenCalledOnce());
    await diff.load(REPO, SPEC, "b.png");
    first({ status: "ok", data: ["a-old", "a-new"] });
    await loadingA;

    expect(diff.path).toBe("b.png");
    expect(diff.images).toEqual(["b-old", "b-new"]);
  });
});

// Discard names the lines of the diff on screen. The store used to send them with the path
// of whatever was asked for last: click b while a is still shown, confirm a's Discard, and
// a's line numbers were thrown away in b.
describe("discarding lines while the diff changes", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.discardSelection.mockReset();
    commands.discardSelection.mockResolvedValue({ status: "ok", data: null });
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("throws away the lines in the file they were chosen in", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    const chosen = diff.diff!;
    commands.diffFile.mockReturnValueOnce(new Promise(() => {}));
    void diff.load(REPO, SPEC, "b.txt");

    await diff.discardLines(new Set(["d:1"]), chosen);

    expect(commands.discardSelection).toHaveBeenCalledOnce();
    expect(commands.discardSelection.mock.calls[0]?.[1].path).toBe("a.txt");
  });

  it("does nothing once another diff has replaced the one they were chosen in", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    const chosen = diff.diff!;
    await diff.load(REPO, SPEC, "b.txt");

    await diff.discardLines(new Set(["d:1"]), chosen);

    expect(commands.discardSelection).not.toHaveBeenCalled();
  });

  it("keeps the diff of the same file read again unchanged, and the lines chosen in it", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    const chosen = diff.diff!;
    await diff.reload();

    expect(diff.diff).toBe(chosen);
    await diff.discardLines(new Set(["d:1"]), chosen);
    expect(commands.discardSelection).toHaveBeenCalledOnce();
  });
});

// Stage, Unstage and Discard were offered alike on both sides of the index. On the
// staged diff, Discard reversed the index-against-HEAD patch in the working tree: the
// working tree went back to HEAD and the change stayed staged, ready to be committed.
describe("line actions and the side of the index a diff shows", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.discardSelection.mockReset();
    commands.discardSelection.mockResolvedValue({ status: "ok", data: null });
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("offers Stage and Discard on unstaged changes, Unstage on staged ones", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    expect(diff.lineActions).toEqual({ stage: true, unstage: false, discard: true });

    await diff.load(REPO, { kind: "indexVsHead" }, "a.txt");
    expect(diff.lineActions).toEqual({ stage: false, unstage: true, discard: false });
  });

  it("throws nothing away from a staged diff", async () => {
    await diff.load(REPO, { kind: "indexVsHead" }, "a.txt");

    await diff.discardLines(new Set(["d:1"]), diff.diff!);

    expect(commands.discardSelection).not.toHaveBeenCalled();
  });
});

// Staging lines built its request in App from the path asked for last and the hunks on
// screen, the discard's old mix-up: click b while a is shown and a's lines went to b.
describe("staging lines", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.stageSelection.mockReset();
    commands.stageSelection.mockResolvedValue({ status: "ok", data: null });
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("stages them in the file they were chosen in", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    commands.diffFile.mockReturnValueOnce(new Promise(() => {}));
    void diff.load(REPO, SPEC, "b.txt");

    await diff.stageLines(new Set(["i:1"]), false);

    expect(commands.stageSelection.mock.calls[0]?.[1].path).toBe("a.txt");
  });

  it("stages only from unstaged changes and unstages only from staged ones", async () => {
    await diff.load(REPO, { kind: "indexVsHead" }, "a.txt");
    await diff.stageLines(new Set(["i:1"]), false);
    expect(commands.stageSelection).not.toHaveBeenCalled();

    await diff.stageLines(new Set(["i:1"]), true);
    expect(commands.stageSelection).toHaveBeenCalledOnce();
  });
});

// Discarding lines went straight to the backend from the view. The file list stayed as it was
// (the watcher is quiet after our own writes) and the journal behind Undo was not read
// again, so Undo said "Nothing to undo" while undo_last would have put the lines back.
describe("discarding lines ends like any other change to the working tree", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.discardSelection.mockReset();
    commands.discardSelection.mockResolvedValue({ status: "ok", data: null });
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("reads the file list and the journal again afterwards", async () => {
    const loadWorktree = vi.fn(async () => null);
    const after = vi.fn(async () => {});
    diff.useMutation({ repo: () => REPO, epoch: () => 0, report: vi.fn(), loadWorktree, after });
    await diff.load(REPO, SPEC, "a.txt");

    await diff.discardLines(new Set(["d:1"]), diff.diff!);
    diff.useMutation(null);

    expect(commands.discardSelection).toHaveBeenCalledOnce();
    expect(loadWorktree).toHaveBeenCalledWith(REPO);
    expect(after).toHaveBeenCalledWith(["a.txt"], null, true);
  });

  it("reports a refusal where every other failed change goes", async () => {
    const report = vi.fn();
    commands.discardSelection.mockResolvedValue({ status: "error", error: { kind: "invalidState", message: "stale" } });
    diff.useMutation({ repo: () => REPO, epoch: () => 0, report, loadWorktree: vi.fn(), after: vi.fn() });
    await diff.load(REPO, SPEC, "a.txt");

    await diff.discardLines(new Set(["d:1"]), diff.diff!);
    diff.useMutation(null);

    expect(report).toHaveBeenCalledOnce();
  });
});

// The buttons followed the diff asked for last while the lines on screen still belonged to
// the one before: Unstage was live on a working-tree diff and sent its hunks to the index.
describe("line actions while the next diff loads", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("stay those of the diff on screen", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    commands.diffFile.mockReturnValueOnce(new Promise(() => {}));
    void diff.load(REPO, { kind: "indexVsHead" }, "a.txt");

    expect(diff.lineActions).toEqual({ stage: true, unstage: false, discard: true });
    expect(diff.stageable).toBe(true);
  });
});

// An edit in the editor or `git add` in a terminal left the Unstaged diff on its old
// hunks, and Stage built its patch from them: the old line went into the index.
describe("a change on disk", () => {
  beforeEach(() => {
    commands.diffFile.mockReset();
    commands.diffFile.mockResolvedValue(textDiff());
    diff.clear();
  });

  it("re-reads a diff of the working tree or the index", async () => {
    for (const spec of [SPEC, { kind: "indexVsHead" }, { kind: "commitVsWorkTree", oid: "c1" }] as const) {
      await diff.load(REPO, spec, "a.txt");
      commands.diffFile.mockClear();

      await diff.refreshFromDisk();

      expect(commands.diffFile).toHaveBeenCalledOnce();
      expect(diff.path).toBe("a.txt");
    }
  });

  it("leaves a diff between two commits alone", async () => {
    await diff.load(REPO, { kind: "commitVsParent", oid: "c1" }, "a.txt");
    commands.diffFile.mockClear();

    await diff.refreshFromDisk();

    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  it("clears the panel once the file no longer differs", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    commands.diffFile.mockResolvedValue({ status: "ok", data: { kind: "unchanged" } });

    await diff.refreshFromDisk();

    expect(diff.path).toBeNull();
  });
});

// F-722: the right side of the diff is the working file, typed into.
describe("the working file open in the diff", () => {
  const shape = { encoding: "utf8", bom: false, eol: "crlf", finalNewline: true } as const;
  let typed = "typed";

  function editable(text: string, stamp = "s1") {
    return { status: "ok" as const, data: { kind: "text" as const, base: "one\ntwo", text, shape, stamp } };
  }

  beforeEach(async () => {
    commands.diffFile.mockReset();
    commands.diffFile.mockResolvedValue(textDiff());
    commands.diffEdited.mockReset();
    commands.diffEdited.mockResolvedValue(textDiff());
    commands.readEditable.mockReset();
    commands.readEditable.mockResolvedValue(editable("on disk"));
    diff.clear();
    diffEdit.stop();
    await diff.load(REPO, SPEC, "a.txt");
    await diffEdit.start(REPO, SPEC, "a.txt");
    typed = "typed";
    diffEdit.attach({ text: () => typed, focused: () => true, save: () => {} });
    commands.diffFile.mockClear();
  });

  it("is diffed as the editor holds it, never from the disk", async () => {
    await diff.reload();

    expect(commands.diffEdited).toHaveBeenCalledWith(REPO, SPEC, "a.txt", "typed", shape, expect.anything());
    expect(commands.diffFile).not.toHaveBeenCalled();
  });

  it("drops the diff of a text typed over since", async () => {
    const shown = diff.diff;
    let answer!: (value: unknown) => void;
    commands.diffEdited.mockReturnValue(new Promise((resolve) => (answer = resolve)));

    const loading = diff.reload();
    await vi.waitFor(() => expect(commands.diffEdited).toHaveBeenCalled());
    diffEdit.revision += 1;
    answer({ status: "ok", data: { ...textDiff().data, newTotal: 9 } });
    await loading;

    expect(diff.diff).toBe(shown);
  });

  it("diffs the edits once the typing pauses", async () => {
    vi.useFakeTimers();
    try {
      diff.edited();
      diff.edited();
      diff.edited();
      expect(commands.diffEdited).not.toHaveBeenCalled();

      await vi.advanceTimersByTimeAsync(EDIT_SETTLE_MS);

      expect(commands.diffEdited).toHaveBeenCalledOnce();
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the lines on screen, unchanged, when the edits type the base back", async () => {
    diffEdit.dirty = true;
    commands.diffEdited.mockResolvedValue({ status: "ok", data: { kind: "unchanged" } });

    await diff.reload();

    expect(diff.diff).toMatchObject({ kind: "text", oldTotal: 2, newTotal: 2 });
    expect(diff.hunks[0]?.rows).toEqual([
      { kind: "context", old: 1, new: 1, text: "one", noNewline: false },
      { kind: "context", old: 2, new: 2, text: "two", noNewline: false },
    ]);
  });

  it("is read again from disk before a change to the working tree re-diffs it", async () => {
    commands.readEditable.mockResolvedValue(editable("discarded", "s2"));

    await diff.afterWrite(["a.txt"]);

    expect(diffEdit.opened?.text).toBe("discarded");
    expect(commands.diffEdited).toHaveBeenCalled();
  });
});

describe("stashing lines", () => {
  beforeEach(() => {
    diff.clear();
    commands.diffFile.mockReset();
    commands.stashHunks.mockReset();
    commands.stashHunks.mockResolvedValue({ status: "ok", data: null });
    commands.diffFile.mockImplementation(async () => textDiff());
  });

  it("stashes the lines of the file they were chosen in", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    const chosen = diff.diff!;
    commands.diffFile.mockReturnValueOnce(new Promise(() => {}));
    void diff.load(REPO, SPEC, "b.txt");

    await diff.stashLines(new Set(["d:1"]), chosen);

    expect(commands.stashHunks).toHaveBeenCalledOnce();
    expect(commands.stashHunks.mock.calls[0]?.[1].map((request: { path: string }) => request.path)).toEqual(["a.txt"]);
  });

  it("does nothing once another diff has replaced the one they were chosen in", async () => {
    await diff.load(REPO, SPEC, "a.txt");
    const chosen = diff.diff!;
    await diff.load(REPO, SPEC, "b.txt");

    await diff.stashLines(new Set(["d:1"]), chosen);

    expect(commands.stashHunks).not.toHaveBeenCalled();
  });

  it("stashes nothing from a staged diff", async () => {
    await diff.load(REPO, { kind: "indexVsHead" }, "a.txt");

    await diff.stashLines(new Set(["d:1"]), diff.diff!);

    expect(commands.stashHunks).not.toHaveBeenCalled();
  });
});
