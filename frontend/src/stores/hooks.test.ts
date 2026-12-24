import { describe, expect, it, vi } from "vitest";

const reads = vi.hoisted(() => new Map<string, (body: string) => void>());

vi.mock("$lib/ipc", () => ({
  CogitError: class extends Error {},
  toCogitError: (err: unknown) => err,
  readHook: vi.fn(
    (_repo: unknown, name: string) => new Promise((resolve) => reads.set(name, resolve)),
  ),
  bypassLog: vi.fn(),
  exportPreset: vi.fn(),
  installPreset: vi.fn(),
  listPresets: vi.fn(),
  removePreset: vi.fn(),
  listHooks: vi.fn(),
  runHook: vi.fn(),
  setHookEnabled: vi.fn(),
  useHooksPath: vi.fn(),
  writeHook: vi.fn(),
}));

const { hooks } = await import("./hooks.svelte");

describe("opening one hook after another", () => {
  // Save writes `body` into `editing`: the first hook's script, arriving late, used to be
  // saved into the second.
  it("never puts one hook's script in another hook's editor", async () => {
    hooks.overview = {
      hooks: [
        { name: "pre-commit", state: "enabled" },
        { name: "pre-push", state: "enabled" },
      ],
    } as never;

    const first = hooks.edit(1 as never, "pre-commit");
    const second = hooks.edit(1 as never, "pre-push");
    reads.get("pre-push")?.("push script");
    await second;
    reads.get("pre-commit")?.("commit script");
    await first;

    expect(hooks.editing).toBe("pre-push");
    expect(hooks.body).toBe("push script");
    expect(hooks.dirty).toBe(false);
  });
});

// One failed write left `error` set for the rest of the session; with every change to the
// notification queue it was offered again, under "Could not read the hooks" although it
// was a write that failed.
describe("an action after one that failed", () => {
  it("clears the old error and names what failed", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.listHooks).mockResolvedValue({ hooks: [] } as never);
    vi.mocked(ipc.bypassLog).mockResolvedValue([]);
    vi.mocked(ipc.listPresets).mockResolvedValue([]);
    vi.mocked(ipc.writeHook).mockRejectedValueOnce(new Error("locked"));
    hooks.editing = "pre-commit";
    hooks.body = "#!/bin/sh\n";

    await hooks.save(1 as never);
    expect(hooks.error).not.toBeNull();
    expect(hooks.failure).toBe("Could not save the hook");

    vi.mocked(ipc.writeHook).mockResolvedValueOnce(undefined as never);
    await hooks.save(1 as never);
    expect(hooks.error).toBeNull();
  });
});

// A hook the antivirus held opened as an empty editor, and Save then replaced the real
// hook with whatever was typed there.
describe("a hook that cannot be read", () => {
  it("is reported and never opened as an empty script", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.readHook).mockRejectedValueOnce(new Error("sharing violation"));
    vi.mocked(ipc.writeHook).mockClear();
    hooks.overview = { hooks: [{ name: "pre-commit", state: "enabled" }] } as never;

    await hooks.edit(1 as never, "pre-commit");

    expect(hooks.editing).toBeNull();
    expect(hooks.failure).toBe("Could not read the hook");
    await hooks.save(1 as never);
    expect(ipc.writeHook).not.toHaveBeenCalled();
  });
});

// Until the second hook's script arrived, the editor showed the first one's under the
// second one's name, and Save wrote it there.
describe("a hook still being read", () => {
  it("shows no other hook's script and cannot be saved yet", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.writeHook).mockClear();
    hooks.overview = {
      hooks: [
        { name: "pre-commit", state: "enabled" },
        { name: "commit-msg", state: "enabled" },
      ],
    } as never;
    const first = hooks.edit(1 as never, "pre-commit");
    reads.get("pre-commit")?.("commit script");
    await first;

    const second = hooks.edit(1 as never, "commit-msg");
    expect(hooks.body).toBe("");
    await hooks.save(1 as never);
    expect(ipc.writeHook).not.toHaveBeenCalled();

    reads.get("commit-msg")?.("message script");
    await second;
    expect(hooks.body).toBe("message script");
  });
});

// Save as preset with a name of no Latin letter or digit ("Проверка") made an empty id and
// returned without a word: no preset, no notice.
describe("a preset name that makes no id", () => {
  it("says so instead of saving nothing", async () => {
    const ipc = await import("$lib/ipc");

    await hooks.export(1 as never, "pre-commit", "Проверка");

    expect(ipc.exportPreset).not.toHaveBeenCalled();
    expect(hooks.failure).toBe("Could not save the preset");
    expect(String(hooks.error)).toContain("Latin letters or digits");
  });
});

// The list of the repository left behind stayed under the next one's Hooks: "Create" on a
// hook only the first one lacked opened the template, and Save wrote it over the real script.
describe("Hooks opened in another repository", () => {
  const listed = (state: string) => ({ hooks: [{ name: "pre-commit", state }] }) as never;
  const pending = <T>() => {
    let resolve!: (value: T) => void;
    return { promise: new Promise<T>((done) => (resolve = done)), resolve };
  };

  it("shows nothing of the one before while its own list is read", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed("missing"));
    vi.mocked(ipc.bypassLog).mockResolvedValueOnce([{ oid: "a1" }] as never);
    vi.mocked(ipc.listPresets).mockResolvedValueOnce([{ id: "a" }] as never);
    await hooks.show(1 as never);
    hooks.close();

    const second = pending<never>();
    vi.mocked(ipc.listHooks).mockReturnValueOnce(second.promise);
    const shown = hooks.show(2 as never);
    expect(hooks.overview).toBeNull();
    expect(hooks.bypasses).toEqual([]);
    expect(hooks.presets).toEqual([]);
    second.resolve(listed("enabled"));
    await shown;
    expect(hooks.overview?.hooks[0]?.state).toBe("enabled");
  });

  it("drops a list that answers after the dialog moved on", async () => {
    const ipc = await import("$lib/ipc");
    const slow = pending<never>();
    vi.mocked(ipc.listHooks).mockReturnValueOnce(slow.promise);
    const first = hooks.show(1 as never);
    hooks.close();
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed("enabled"));
    await hooks.show(2 as never);
    slow.resolve(listed("missing"));
    await first;
    expect(hooks.overview?.hooks[0]?.state).toBe("enabled");
  });

  it("does not re-read the repository left when an action there ends", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed("enabled"));
    await hooks.show(1 as never);
    const switched = pending<never>();
    vi.mocked(ipc.setHookEnabled).mockReturnValueOnce(switched.promise);
    const toggled = hooks.toggle(1 as never, "pre-commit", false);
    hooks.close();
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed("enabled"));
    await hooks.show(2 as never);
    vi.mocked(ipc.listHooks).mockClear();
    switched.resolve(undefined as never);
    await toggled;
    expect(ipc.listHooks).not.toHaveBeenCalled();
  });

  it("opens the script on disk whatever the list says, and the template only without one", async () => {
    const ipc = await import("$lib/ipc");
    hooks.overview = listed("missing");
    vi.mocked(ipc.readHook).mockResolvedValueOnce("real script");
    await hooks.edit(2 as never, "pre-commit");
    expect(hooks.body).toBe("real script");

    vi.mocked(ipc.readHook).mockRejectedValueOnce(new Error("no such file"));
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed("missing"));
    await hooks.edit(2 as never, "pre-commit");
    expect(hooks.body).toBe("#!/bin/sh\nset -e\n\n");
  });

  it("never puts the same hook of the repository left into the editor", async () => {
    const ipc = await import("$lib/ipc");
    const slow = pending<string>();
    vi.mocked(ipc.readHook).mockReturnValueOnce(slow.promise);
    const first = hooks.edit(1 as never, "pre-commit");
    hooks.close();
    vi.mocked(ipc.readHook).mockResolvedValueOnce("second script");
    await hooks.edit(2 as never, "pre-commit");
    slow.resolve("first script");
    await first;
    expect(hooks.body).toBe("second script");
  });
});

describe("a save that ends after the editor moved on", () => {
  const saving = async () => {
    const ipc = await import("$lib/ipc");
    let written!: () => void;
    vi.mocked(ipc.writeHook).mockReturnValueOnce(new Promise((done) => (written = () => done(undefined as never))));
    vi.mocked(ipc.readHook).mockResolvedValueOnce("old");
    await hooks.edit(1 as never, "pre-commit");
    hooks.body = "new";
    return { ipc, saved: hooks.save(1 as never), written };
  };

  it("leaves another hook's editor open", async () => {
    const { ipc, saved, written } = await saving();
    vi.mocked(ipc.readHook).mockResolvedValueOnce("push script");
    await hooks.edit(1 as never, "pre-push");
    hooks.body = "typed";
    written();
    await saved;
    expect(hooks.editing).toBe("pre-push");
    expect(hooks.body).toBe("typed");
  });

  it("keeps what was typed meanwhile, as unsaved", async () => {
    const { ipc, saved, written } = await saving();
    hooks.body = "new and more";
    written();
    await saved;
    expect(hooks.editing).toBe("pre-commit");
    expect(hooks.body).toBe("new and more");
    expect(hooks.dirty).toBe(true);

    // The file holds the first save by now, not what the editor opened.
    vi.mocked(ipc.writeHook).mockResolvedValueOnce(undefined as never);
    await hooks.save(1 as never);
    expect(ipc.writeHook).toHaveBeenLastCalledWith(1, "pre-commit", "new and more", "new");
  });
});

// A script changed in a terminal while the editor was open was overwritten without a word.
describe("saving a hook", () => {
  it("sends what the editor opened, and nothing for a new hook", async () => {
    const ipc = await import("$lib/ipc");
    vi.mocked(ipc.writeHook).mockReset().mockResolvedValue(undefined as never);
    vi.mocked(ipc.listHooks).mockResolvedValue({ hooks: [] } as never);
    const listed = {
      hooks: [
        { name: "pre-commit", state: "enabled" },
        { name: "pre-push", state: "missing" },
      ],
    } as never;

    hooks.overview = listed;
    const opening = hooks.edit(1 as never, "pre-commit");
    reads.get("pre-commit")?.("old script");
    await opening;
    hooks.body = "new script";
    await hooks.save(1 as never);
    expect(ipc.writeHook).toHaveBeenLastCalledWith(1, "pre-commit", "new script", "old script");

    vi.mocked(ipc.readHook).mockRejectedValueOnce(new Error("no such file"));
    vi.mocked(ipc.listHooks).mockResolvedValueOnce(listed);
    await hooks.edit(1 as never, "pre-push");
    hooks.body = "push script";
    await hooks.save(1 as never);
    expect(ipc.writeHook).toHaveBeenLastCalledWith(1, "pre-push", "push script", "");
  });
});
