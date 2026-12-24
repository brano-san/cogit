import { beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({
  readEditable: vi.fn(),
  saveEditable: vi.fn(),
}));
const ask = vi.hoisted(() => vi.fn());

vi.mock("$lib/ipc", () => ({ listSubmodules: async () => [] }));
vi.mock("$lib/ipc/repo-rows", () => ({}));
vi.mock("$lib/ipc/editable", () => ipc);
vi.mock("$stores/unsaved-prompt.svelte", () => ({ unsavedPrompt: { ask } }));

const { diffEdit } = await import("./diff-edit.svelte");

const shape = { encoding: "utf8", bom: false, eol: "crlf", finalNewline: true } as const;
const file = (text: string, stamp: string) => ({ kind: "text", base: "old", text, shape, stamp });
const spec = { kind: "workTreeVsIndex" } as const;
const repo = 1 as never;

beforeEach(async () => {
  vi.clearAllMocks();
  diffEdit.stop();
  ipc.readEditable.mockResolvedValue(file("a", "s1"));
  await diffEdit.start(repo, spec, "a.txt");
  diffEdit.attach({ text: () => "edited", focused: () => true, save: () => {} });
});

describe("diffEdit", () => {
  it("saves with the shape and stamp it read, and takes the new stamp", async () => {
    ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s2" });
    diffEdit.dirty = true;

    expect(await diffEdit.save("edited")).toBe(true);

    expect(ipc.saveEditable).toHaveBeenCalledWith(repo, "a.txt", "edited", shape, "s1", false);
    expect(diffEdit.opened?.stamp).toBe("s2");
    expect(diffEdit.dirty).toBe(false);
  });

  it("is not done saving while something typed during the write is unsaved", async () => {
    let written = (_: unknown) => {};
    ipc.saveEditable.mockReturnValueOnce(new Promise((resolve) => (written = resolve)));
    const saving = diffEdit.saveAll();
    diffEdit.revision++;
    written({ kind: "saved", stamp: "s2" });
    expect(await saving).toBe(false);

    ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s3" });
    expect(await diffEdit.saveAll()).toBe(true);
  });

  it("asks Reload or Keep Mine when the file moved on, and writes nothing", async () => {
    ipc.saveEditable.mockResolvedValue({ kind: "changedOnDisk" });
    expect(await diffEdit.save("edited")).toBe(false);
    expect(diffEdit.changedOnDisk).toBe(true);
  });

  it("follows the disk while clean, asks while dirty, ignores its own save", async () => {
    ipc.readEditable.mockResolvedValue(file("a", "s1"));
    await diffEdit.diskChanged();
    expect(diffEdit.generation).toBe(0);

    ipc.readEditable.mockResolvedValue(file("theirs", "s9"));
    await diffEdit.diskChanged();
    expect(diffEdit.opened?.text).toBe("theirs");
    expect(diffEdit.generation).toBe(1);

    diffEdit.dirty = true;
    ipc.readEditable.mockResolvedValue(file("again", "s10"));
    await diffEdit.diskChanged();
    expect(diffEdit.changedOnDisk).toBe(true);
    expect(diffEdit.opened?.text).toBe("theirs");
  });

  it("never leaves unsaved edits behind without asking", async () => {
    diffEdit.dirty = true;
    ask.mockResolvedValue("save");
    ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s2" });

    expect(await diffEdit.leave()).toBe(true);

    expect(ask).toHaveBeenCalledOnce();
    expect(ipc.saveEditable).toHaveBeenCalledWith(repo, "a.txt", "edited", shape, "s1", false);
    expect(diffEdit.active).toBe(false);
  });

  it("stays on the file when the question is answered Cancel", async () => {
    diffEdit.dirty = true;
    ask.mockResolvedValue("cancel");

    expect(await diffEdit.leaveFor("other.txt", spec)).toBe(false);

    expect(ipc.saveEditable).not.toHaveBeenCalled();
    expect(diffEdit.opened?.path).toBe("a.txt");
  });

  it("lets the same file through without a question", async () => {
    diffEdit.dirty = true;
    expect(await diffEdit.leaveFor("a.txt", spec)).toBe(true);
    expect(ask).not.toHaveBeenCalled();
  });
});

it.each(["", "new"])("preserves detached text %j only for this session", async (text) => {
  diffEdit.attach({ text: () => text, focused: () => true, save: () => {} });
  diffEdit.detach();
  diffEdit.dirty = true;
  ask.mockResolvedValue("save");
  ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s2" });
  expect(await diffEdit.leave()).toBe(true);
  expect(ipc.saveEditable).toHaveBeenCalledWith(repo, "a.txt", text, shape, "s1", false);
  await diffEdit.start(repo, spec, "b.txt");
  expect(diffEdit.currentText()).toBe("a");
});


it("cancels a pending tab close when another editor takes over", async () => {
  diffEdit.dirty = true;
  ask.mockResolvedValue("discard");
  const close = diffEdit.leave();
  await diffEdit.start(repo, spec, "next.txt");
  expect(await close).toBe(false);
  expect(diffEdit.target).toBe("next.txt");
  expect(ipc.saveEditable).not.toHaveBeenCalled();
});

it("keeps the active editor while a tab close waits for Save and a stamp refusal", async () => {
  diffEdit.dirty = true;
  ask.mockResolvedValue("save");
  const saved = Promise.withResolvers<{ kind: "changedOnDisk" }>();
  ipc.saveEditable.mockReturnValueOnce(saved.promise);
  const close = diffEdit.leave();
  await Promise.resolve();
  expect(diffEdit.saving).toBe(true);
  expect(diffEdit.currentText()).toBe("edited");
  saved.resolve({ kind: "changedOnDisk" });
  expect(await close).toBe(false);
  expect(diffEdit.dirty && diffEdit.active && diffEdit.changedOnDisk).toBe(true);
});

it("does not close a tab or discard its draft during an in-flight save", async () => {
  const write = Promise.withResolvers<{ kind: "saved"; stamp: string }>();
  ipc.saveEditable.mockReturnValueOnce(write.promise);
  diffEdit.dirty = true;
  ask.mockResolvedValueOnce("discard");
  const pending = diffEdit.save("edited");
  const close = await diffEdit.leave();
  write.resolve({ kind: "saved", stamp: "s2" });
  expect(await pending).toBe(true);
  expect(close).toBe(false);
  expect(ask).not.toHaveBeenCalled();
  expect(diffEdit.active).toBe(true);
});

it.each(["", "new draft"])("saves live edits %j after an in-place reload", async (text) => {
  ipc.readEditable.mockResolvedValue(file("disk", "s2"));
  ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s3" });
  ask.mockReset().mockResolvedValue("save");
  let value = "disk";
  diffEdit.attach({ text: () => value, focused: () => true, save: () => {} });
  await diffEdit.reload();
  value = text;
  diffEdit.dirty = true;
  expect(await diffEdit.leave()).toBe(true);
  expect(ipc.saveEditable).toHaveBeenCalledWith(repo, "a.txt", text, shape, "s2", false);
});

it("keeps the original module owner through a canceled foreign switch and saves on close", async () => {
  const { submodules } = await import("./submodules.svelte");
  const { holdsPanels } = await import("$lib/repo-click");
  const a = { repo: 10, root: "/a" };
  const b = { repo: 20, root: "/b" };
  await submodules.own(a.repo, a.root);
  submodules.open = "sub";
  diffEdit.dirty = true;
  ask.mockReset().mockResolvedValueOnce("cancel").mockResolvedValueOnce("save");
  ipc.saveEditable.mockResolvedValue({ kind: "saved", stamp: "s2" });
  const adopt = vi.fn();
  await submodules.enter(b, "lib", async () => diffEdit.leave(), adopt);
  expect(adopt).not.toHaveBeenCalled();
  expect(holdsPanels(a, { shown: repo, opening: null, moduleOwner: submodules.open ? submodules.owner : null, worktreeOwner: null })).toBe(true);
  expect(await diffEdit.leave()).toBe(true);
  expect(ipc.saveEditable).toHaveBeenCalledWith(repo, "a.txt", "edited", shape, "s1", false);
});
