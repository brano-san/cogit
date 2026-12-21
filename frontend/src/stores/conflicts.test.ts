import { describe, expect, it, vi, beforeEach } from "vitest";

const calls = vi.hoisted(() => ({
  text: new Map<string, (v: unknown) => void>(),
  preview: new Map<string, (v: unknown) => void>(),
}));

vi.mock("$lib/ipc", () => ({
  workingState: vi.fn(),
  conflictedPaths: vi.fn(async () => []),
  conflictText: vi.fn(
    (_repo: unknown, path: string) =>
      new Promise((resolve) => calls.text.set(path, resolve as (v: unknown) => void)),
  ),
  mergePreview: vi.fn(
    (_repo: unknown, path: string) =>
      new Promise((resolve) => calls.preview.set(path, resolve as (v: unknown) => void)),
  ),
  resolveConflict: vi.fn(async () => {}),
  resolveConflictText: vi.fn(async () => {}),
  rerereStatus: vi.fn(async () => ({ enabled: false, resolved: [], remaining: [] })),
  rerereForget: vi.fn(async () => {}),
}));

const report = vi.hoisted(() => vi.fn());
vi.mock("$stores/notices.svelte", () => ({ notices: { report } }));

const ipc = await import("$lib/ipc");
const { conflicts } = await import("./conflicts.svelte");
const { confirmation } = await import("./confirm.svelte");

it.each([false, true])("forgets a resolution only after confirmation: %s", async (yes) => {
  await conflicts.refresh(1 as never, ["a.txt"]);
  vi.mocked(ipc.rerereForget).mockClear();
  const pending = conflicts.forget("a.txt");
  expect(confirmation.open?.confirm).toBe("Forget");
  expect(ipc.rerereForget).not.toHaveBeenCalled();
  confirmation.answer(yes);
  await pending;
  expect(ipc.rerereForget).toHaveBeenCalledTimes(yes ? 1 : 0);
  if (yes) expect(ipc.rerereForget).toHaveBeenCalledWith(1, ["a.txt"]);
});

const stagesOf = (name: string) => ({ base: `b-${name}`, ours: `o-${name}`, theirs: `t-${name}` });
const sides = (name: string) => ({
  base: name,
  ours: name,
  theirs: name,
  binary: false,
  kind: "regular",
  stages: stagesOf(name),
  tooLarge: false,
  missingOurs: false,
  missingTheirs: false,
});
const region = (name: string) => [{ kind: "clean", lines: [name], origin: "ours" }];

beforeEach(() => {
  calls.text.clear();
  calls.preview.clear();
  conflicts.clear();
});

describe("which repository the list was read for", () => {
  it("is known after a read and forgotten when the panels change repository", async () => {
    await conflicts.refresh(7 as never, []);
    expect(conflicts.listedFor).toBe(7);
    conflicts.clear();
    expect(conflicts.listedFor).toBeNull();
    expect(conflicts.paths).toEqual([]);
  });
});

describe("opening one conflicted file after another", () => {
  it("never shows one file's regions under another file's name", async () => {
    const first = conflicts.open(1 as never, "a.txt");
    calls.text.get("a.txt")?.(sides("a.txt"));
    await Promise.resolve();

    const second = conflicts.open(1 as never, "b.txt");
    calls.text.get("b.txt")?.(sides("b.txt"));
    await Promise.resolve();

    // The slower first request answers last; it must not land on the second file.
    calls.preview.get("b.txt")?.(region("b.txt"));
    calls.preview.get("a.txt")?.(region("a.txt"));
    await Promise.all([first, second]);

    expect(conflicts.path).toBe("b.txt");
    expect(conflicts.regions).toEqual(region("b.txt"));
  });

  it("does not reopen a panel the user closed while it was loading", async () => {
    const opening = conflicts.open(1 as never, "a.txt");
    calls.text.get("a.txt")?.(sides("a.txt"));
    await Promise.resolve();

    conflicts.close();
    calls.preview.get("a.txt")?.(region("a.txt"));
    await opening;

    expect(conflicts.path).toBeNull();
    expect(conflicts.regions).toEqual([]);
  });

  it("does not leave the sides of an abandoned file behind", async () => {
    const first = conflicts.open(1 as never, "a.txt");
    const second = conflicts.open(1 as never, "b.txt");
    calls.text.get("b.txt")?.(sides("b.txt"));
    await Promise.resolve();
    calls.preview.get("b.txt")?.(region("b.txt"));
    calls.text.get("a.txt")?.(sides("a.txt"));
    calls.preview.get("a.txt")?.(region("a.txt"));
    await Promise.all([first, second]);

    expect(conflicts.ours).toBe("b.txt");
  });
});

// Taking a side closed the view once Git answered, whichever file was open by then: open
// b while a's resolution was on its way and b's view went too.
describe("resolving a file and opening the next before Git answers", () => {
  it("leaves the next file open", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.conflictedPaths).mockResolvedValue(["b.txt"]);
    let resolved!: () => void;
    vi.mocked(ipc.resolveConflict).mockReturnValueOnce(new Promise((resolve) => (resolved = () => resolve(null as never))));

    const openA = conflicts.open(1 as never, "a.txt");
    calls.text.get("a.txt")?.(sides("a.txt"));
    await vi.waitFor(() => expect(calls.preview.has("a.txt")).toBe(true));
    calls.preview.get("a.txt")?.(region("a.txt"));
    await openA;
    const taking = conflicts.take(1 as never, "ours");
    const openB = conflicts.open(1 as never, "b.txt");
    calls.text.get("b.txt")?.(sides("b.txt"));
    await vi.waitFor(() => expect(calls.preview.has("b.txt")).toBe(true));
    calls.preview.get("b.txt")?.(region("b.txt"));
    await openB;

    resolved();
    await taking;

    expect(conflicts.path).toBe("b.txt");
    expect(conflicts.ours).toBe("b.txt");
  });
});

describe("the list after a mutation", () => {
  it("takes the paths a status read already brought, asking nothing", async () => {
    const { conflictedPaths } = await import("$lib/ipc");
    vi.mocked(conflictedPaths).mockClear();

    await conflicts.refresh(1 as never, ["b.txt", "c.txt"]);

    expect(conflictedPaths).not.toHaveBeenCalled();
    expect(conflicts.paths).toEqual(["b.txt", "c.txt"]);
  });

  it("still asks when nobody brought the list", async () => {
    const { conflictedPaths } = await import("$lib/ipc");
    vi.mocked(conflictedPaths).mockClear();

    await conflicts.refresh(1 as never);

    expect(conflictedPaths).toHaveBeenCalledTimes(1);
  });
});

describe("a conflict that is not text", () => {
  it("is marked binary and never offered to the merge view", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.mergePreview).mockClear();
    const opening = conflicts.open(1 as never, "pic.png");
    calls.text.get("pic.png")?.({ ...sides("pic.png"), binary: true });
    await opening;

    expect(conflicts.binary).toBe(true);
    expect(conflicts.regions).toEqual([]);
    expect(ipc.mergePreview).not.toHaveBeenCalled();
  });

  it("remembers a submodule or a link as what it is, until the panel closes", async () => {
    const opening = conflicts.open(1 as never, "sub");
    calls.text.get("sub")?.({ ...sides("sub"), binary: true, kind: "submodule" });
    await opening;

    expect(conflicts.kind).toBe("submodule");
    conflicts.close();
    expect(conflicts.kind).toBe("regular");
  });

  it("forgets the mark once the panel closes", async () => {
    const opening = conflicts.open(1 as never, "pic.png");
    calls.text.get("pic.png")?.({ ...sides("pic.png"), binary: true });
    await opening;

    conflicts.close();

    expect(conflicts.binary).toBe(false);
  });
});

async function opened(path: string): Promise<void> {
  const opening = conflicts.open(1 as never, path);
  calls.text.get(path)?.(sides(path));
  await vi.waitFor(() => expect(calls.preview.has(path)).toBe(true));
  calls.preview.get(path)?.(region(path));
  await opening;
}

// a popped out to its window, b open in the main one with sides picked: Save in a's
// window closed b's merge view, and the picks went with it.
describe("a file resolved in the merge window", () => {
  it("closes its own view in the main window", async () => {
    await opened("a.txt");

    conflicts.resolvedElsewhere("a.txt");

    expect(conflicts.path).toBeNull();
  });

  it("leaves another file's view open", async () => {
    await opened("b.txt");

    conflicts.resolvedElsewhere("a.txt");

    expect(conflicts.path).toBe("b.txt");
    expect(conflicts.regions).toEqual(region("b.txt"));
  });
});

// A second click on the open conflicted file — the second click of a double-click too —
// opened it again: the merge view was rebuilt and every side picked was gone.
describe("clicking the conflicted file that is open", () => {
  it("keeps the merge on screen as it is", async () => {
    const ipc = await import("$lib/ipc");
    await opened("a.txt");
    vi.mocked(ipc.conflictText).mockClear();

    await conflicts.open(1 as never, "a.txt");

    expect(ipc.conflictText).not.toHaveBeenCalled();
    expect(conflicts.regions).toEqual(region("a.txt"));
  });
});

// Opening any other file — another conflict, a staged file, a commit's file — replaced
// the merge without a word, or never replaced it at all.
describe("leaving an open merge", () => {
  it("closes it at once when nothing was picked", async () => {
    const { confirmation } = await import("./confirm.svelte");
    await opened("a.txt");

    expect(await conflicts.leave()).toBe(true);

    expect(conflicts.path).toBeNull();
    expect(confirmation.open).toBeNull();
  });

  it("asks first when sides were picked, and stays when told to", async () => {
    const { confirmation } = await import("./confirm.svelte");
    await opened("a.txt");
    conflicts.markUnsaved(true);

    const leaving = conflicts.leave();
    expect(confirmation.open?.title).toBe("Discard the Resolution");
    confirmation.answer(false);

    expect(await leaving).toBe(false);
    expect(conflicts.path).toBe("a.txt");
  });

  it("goes once the user agrees", async () => {
    const { confirmation } = await import("./confirm.svelte");
    await opened("a.txt");
    conflicts.markUnsaved(true);

    const leaving = conflicts.leave();
    confirmation.answer(true);

    expect(await leaving).toBe(true);
    expect(conflicts.path).toBeNull();
    expect(conflicts.unsaved).toBe(false);
  });

  it("is nothing to ask about when no merge is open", async () => {
    expect(await conflicts.leave()).toBe(true);
  });
});

// Staged files, a commit's files, a stash's and a comparison's all loaded their diff
// under the merge, which was checked first and stayed on screen until Cancel.
describe("another commit picked in the graph", () => {
  it("closes a merge with nothing picked, and keeps one with picks", async () => {
    await opened("a.txt");
    conflicts.markUnsaved(true);
    conflicts.closeUnlessUnsaved();
    expect(conflicts.path).toBe("a.txt");

    conflicts.markUnsaved(false);
    conflicts.closeUnlessUnsaved();
    expect(conflicts.path).toBeNull();
  });
});

// Take ours, Save resolution and opening a conflicted file failed without a word: the
// rejected promise reached nobody, and nothing listens for unhandled rejections (INV-05).
describe("a conflict over the size limit", () => {
  it("is not merged in the main window, and no side is shown", async () => {
    vi.mocked(ipc.mergePreview).mockClear();
    const opening = conflicts.open(1 as never, "big.txt");
    calls.text.get("big.txt")?.({
      base: null,
      ours: null,
      theirs: null,
      binary: false,
      tooLarge: true,
      missingOurs: false,
      missingTheirs: true,
      stages: stagesOf("big.txt"),
    });
    await opening;

    expect(ipc.mergePreview).not.toHaveBeenCalled();
    expect(conflicts.tooLarge).toBe(true);
    expect(conflicts.missingTheirs).toBe(true);
    expect(conflicts.regions).toEqual([]);
  });
});

describe("a resolution that fails", () => {
  it("reports a refused take and keeps the file open", async () => {
    await opened("a.txt");
    const refused = new Error("a.txt: Permission denied");
    vi.mocked(ipc.resolveConflict).mockRejectedValueOnce(refused);

    await conflicts.take(1 as never, "ours");

    expect(report).toHaveBeenCalledWith(refused, "Could not resolve the conflict");
    expect(conflicts.path).toBe("a.txt");
  });

  it("reports a refused save", async () => {
    await opened("a.txt");
    const refused = new Error("a.txt is not conflicted");
    vi.mocked(ipc.resolveConflictText).mockRejectedValueOnce(refused);

    await conflicts.write(1 as never, "text");

    expect(report).toHaveBeenCalledWith(refused, "Could not resolve the conflict");
  });

  it("names the stages the view was read from, and drops a view they no longer fit", async () => {
    await opened("a.txt");

    await conflicts.write(1 as never, "text");
    expect(ipc.resolveConflictText).toHaveBeenLastCalledWith(1, "a.txt", "text", stagesOf("a.txt"));

    await opened("b.txt");
    await conflicts.take(1 as never, "ours");
    expect(ipc.resolveConflict).toHaveBeenLastCalledWith(1, "b.txt", "ours", stagesOf("b.txt"));

    await opened("c.txt");
    vi.mocked(ipc.resolveConflict).mockRejectedValueOnce(
      new Error("c.txt changed since it was opened: reload it"),
    );
    await conflicts.take(1 as never, "ours");
    expect(conflicts.path).toBeNull();
  });

  it("reports a file that cannot be read", async () => {
    const refused = new Error("b.txt is not conflicted");
    vi.mocked(ipc.conflictText).mockRejectedValueOnce(refused);

    await conflicts.open(1 as never, "b.txt");

    expect(report).toHaveBeenCalledWith(refused, "Could not open the conflict");
    expect(conflicts.path).toBeNull();
  });
});

// The resolution was written, but the list read after it failed (a moment of index.lock):
// the rejection skipped the caller's reload of Files and the status, and said nothing.
describe("a list read failing after a resolution went through", () => {
  it("still settles, and says why the list is not current", async () => {
    await opened("a.txt");
    vi.mocked(ipc.conflictedPaths).mockRejectedValueOnce(new Error("index.lock exists"));
    report.mockClear();

    await expect(conflicts.take(1 as never, "ours")).resolves.toBeUndefined();
    expect(report).toHaveBeenCalledOnce();
  });
});

it("retains a refused draft and acknowledges a retry despite a list failure", async () => {
  await opened("a");
  conflicts.markUnsaved(true);
  vi.mocked(ipc.resolveConflictText).mockRejectedValueOnce(new Error("locked"));
  expect(await conflicts.write(1 as never, "draft")).toBe(false);
  expect(conflicts.unsaved).toBe(true);
  vi.mocked(ipc.conflictedPaths).mockRejectedValueOnce(new Error("offline"));
  expect(await conflicts.write(1 as never, "draft")).toBe(true);
  expect(conflicts.path).toBeNull();
});

it("keeps stale text available but refuses to resubmit it", async () => {
  await opened("a");
  conflicts.markUnsaved(true);
  vi.mocked(ipc.resolveConflictText).mockRejectedValueOnce(new Error("changed since opening"));
  await conflicts.write(1 as never, "draft");
  expect(conflicts.path).toBe("a");
  expect(conflicts.stale).toBe(true);
  expect(await conflicts.write(1 as never, "draft")).toBe(false);
});

it("does not replace a manual resolution with a late preview", async () => {
  const opening = conflicts.open(1 as never, "a");
  calls.text.get("a")?.(sides("a"));
  await vi.waitFor(() => expect(calls.preview.has("a")).toBe(true));
  conflicts.markUnsaved(true);
  calls.preview.get("a")?.(region("a"));
  await opening;
  expect(conflicts.regions).toEqual([]);
  expect(conflicts.unsaved).toBe(true);
});

it("locks a manual draft while saving and ignores duplicate submissions", async () => {
  await opened("a");
  conflicts.markUnsaved(true);
  const pending = Promise.withResolvers<null>();
  vi.mocked(ipc.resolveConflictText).mockClear().mockReturnValueOnce(pending.promise);
  const saved = conflicts.write(1 as never, "draft");
  expect(await conflicts.leave()).toBe(false);
  expect(await conflicts.write(1 as never, "duplicate")).toBe(false);
  expect(ipc.resolveConflictText).toHaveBeenCalledOnce();
  pending.resolve(null);
  expect(await saved).toBe(true);
  expect(conflicts.path).toBeNull();
});

it("preserves a hand edit when another window resolves the same file", async () => {
  await opened("a");
  conflicts.markUnsaved(true);
  conflicts.resolvedElsewhere("a");
  expect(conflicts.path).toBe("a");
  expect(conflicts.unsaved).toBe(true);
  expect(conflicts.stale).toBe(true);
});

it.each([false, true])("blocks unverified conflict targets on direct and status refresh %s", async (known) => {
  const name = "bad\ufffd";
  const paths = [name, "safe"];
  vi.mocked(ipc.conflictedPaths).mockResolvedValue(paths);
  vi.mocked(ipc.workingState).mockResolvedValue({ conflicted: paths } as never);
  await conflicts.refresh(1, known ? paths : undefined);
  expect(conflicts.paths).toEqual(["safe"]);
  vi.mocked(ipc.workingState).mockResolvedValue({ conflicted: paths, exactPaths: [[...new TextEncoder().encode(name)]] } as never);
  await conflicts.refresh(1, known ? paths : undefined);
  expect(conflicts.paths).toEqual(paths);
});
