import { beforeEach, describe, expect, it, vi } from "vitest";

const stored = vi.hoisted(() => new Map<string, unknown>());
const announced = vi.hoisted(() => [] as number[]);
const forgets = vi.hoisted(() => ({ count: 0 }));
const disk = vi.hoisted(() => ({ refuses: false, locked: false }));
const report = vi.hoisted(() => vi.fn());
const forgotten = () => forgets.count;

vi.mock("$lib/settings-file", () => ({
  readKey: async (key: string) => (disk.locked ? undefined : stored.get(key)),
  wasUnread: () => disk.locked,
  writeKey: async (key: string, value: unknown) => {
    if (disk.refuses) throw new Error("access is denied");
    stored.set(key, value);
  },
  forgetSettings: () => void (forgets.count += 1),
}));
vi.mock("$stores/errors.svelte", () => ({ errors: { report } }));
vi.mock("$lib/settings-sync", () => ({ announceSettings: () => void announced.push(1) }));
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands: {}, events: {} }));

const { settings } = await import("./settings.svelte");

beforeEach(() => {
  disk.refuses = false;
  disk.locked = false;
  report.mockClear();
  stored.clear();
  stored.set("settings", { dateFormat: "iso", contextLines: 5 });
  stored.set("keymap", { fetch: "CmdOrCtrl+Alt+F" });
});

// The Compare and Blame windows read the settings inside an effect that also read them:
// every load put a new object in `current`, the effect ran again, loaded again, and the
// window spun on `diff_file` for as long as it was open.
describe("reading the settings again", () => {
  it("keeps the same objects when the file has not changed", async () => {
    await settings.load();
    const current = settings.current;
    const keymap = settings.keymap;

    await settings.load();

    expect(settings.current).toBe(current);
    expect(settings.keymap).toBe(keymap);
  });

  it("still takes a change made to the file", async () => {
    await settings.load();
    stored.set("settings", { dateFormat: "relative", contextLines: 5 });

    await settings.load();

    expect(settings.current.dateFormat).toBe("relative");
  });
});

// The child windows read the settings once, on opening; a theme chosen in the main window
// after that never reached them (F-335).
describe("following another window", () => {
  it("tells the other windows each time it writes the settings", async () => {
    announced.length = 0;
    await settings.set("dateFormat", "relative");
    await settings.apply({ ...settings.current, contextLines: 7 });
    await settings.setKeymap({});
    expect(announced).toHaveLength(3);
  });

  it("reads the file afresh and recolours the window", async () => {
    const vars = new Map<string, string>();
    const root = { dataset: {} as Record<string, string>, style: { setProperty: vars.set.bind(vars) } };
    vi.stubGlobal("document", { documentElement: root });
    await settings.load();
    stored.set("settings", { theme: "light", themeAccents: { light: "#74432e" } });

    await settings.reload();

    expect(forgotten()).toBeGreaterThan(0);
    expect(settings.current.theme).toBe("light");
    expect(root.dataset.theme).toBe("light");
    expect(vars.get("--accent")).toBe("#74432e");
    vi.unstubAllGlobals();
  });
});

// A write that failed was swallowed by an empty catch: the dialog said OK and the choice was
// gone at the next start, with nothing to say why.
describe("a disk that refuses the settings", () => {
  beforeEach(() => {
    disk.refuses = true;
    announced.length = 0;
  });

  it("is reported by set, apply and setKeymap, and the change still holds for the session", async () => {
    await settings.set("dateFormat", "relative");
    expect(settings.current.dateFormat).toBe("relative");
    await settings.apply({ ...settings.current, contextLines: 9 });
    expect(settings.current.contextLines).toBe(9);
    await settings.setKeymap({ fetch: "F9" });
    expect(settings.keymap).toEqual({ fetch: "F9" });

    const saves = report.mock.calls.filter(([, title]) => title === "Could not save the settings");
    expect(saves).toHaveLength(3);
    expect(saves[0]?.[0]).toBeInstanceOf(Error);
    expect(announced).toHaveLength(0);
  });
});

// `readKey` answers `undefined` for a file it could not read, as for a key never set: a
// scanner holding the file at start opened the first-run wizard, and a child window that
// read it again fell back to the default theme.
describe("a settings file that cannot be read", () => {
  it("is not a first run", async () => {
    settings.current = { ...settings.current, firstRunDone: false };
    disk.locked = true;
    await settings.load();
    expect(settings.current.firstRunDone).toBe(true);
  });

  it("leaves the settings and the keys in use as they are", async () => {
    stored.set("settings", { theme: "light", contextLines: 5 });
    await settings.load();
    disk.locked = true;
    await settings.reload();
    expect(settings.current).toMatchObject({ theme: "light", contextLines: 5 });
    expect(settings.keymap).toEqual({ fetch: "CmdOrCtrl+Alt+F" });
  });
});

// A spare window reads the settings while it waits; the window it becomes must take that
// read, not start another, and a change elsewhere must still reach it.
describe("ready", () => {
  it("shares the first read and takes a reload's", async () => {
    const load = vi.spyOn(settings, "load");
    await settings.reload();
    load.mockClear();
    await Promise.all([settings.ready(), settings.ready()]);
    expect(load).not.toHaveBeenCalled();

    stored.set("settings", { dateFormat: "relative", contextLines: 9 });
    await settings.reload();
    await settings.ready();
    expect(load).toHaveBeenCalledTimes(1);
    expect(settings.current.contextLines).toBe(9);
    load.mockRestore();
  });
});

it("changes the window layout without replacing repository display settings", async () => {
  await settings.load();
  const columns = settings.current.graphColumns;
  const filters = settings.current.graphFilterFields;
  await settings.setActiveLayout("log");
  expect(settings.current.graphColumns).toBe(columns);
  expect(settings.current.graphFilterFields).toBe(filters);
  await settings.reload();
  expect(settings.current.activeLayout).toBe("log");
});
