import { describe, expect, it, vi } from "vitest";
import { applyPreferences, type ApplyHost } from "./preferences-apply";
import { DEFAULT_SETTINGS, type Settings } from "./settings";

function host(open: boolean, start: Settings = DEFAULT_SETTINGS) {
  let current = { ...start };
  const diff = {
    whitespace: start.ignoreWhitespace,
    spec: open ? ({ kind: "workTreeVsIndex" } as const) : null,
    path: open ? "a.txt" : null,
    setWhitespace: vi.fn(async (_repo: unknown, mode: Settings["ignoreWhitespace"]) => {
      diff.whitespace = mode;
    }),
    load: vi.fn(async () => {}),
  };
  let keymap: Record<string, string> = {};
  const fake: ApplyHost = {
    current: () => current,
    apply: vi.fn(async (next: Settings) => {
      current = { ...next };
    }),
    keymap: () => keymap,
    setKeymap: vi.fn(async (next: Record<string, string>) => {
      keymap = { ...next };
    }),
    rebuiltMenu: vi.fn(),
    repo: () => 1 as never,
    diff,
  };
  return { fake, diff };
}

const all: Settings = { ...DEFAULT_SETTINGS, ignoreWhitespace: "all" };

// Dragging Lane width from 8 to 40 rebuilt the menu bar 32 times on the main thread, and
// Git executable once per letter typed: every change wrote the keymap back as well.
describe("the keymap on a change in Preferences", () => {
  it("is left alone, menu bar and all, when it did not change", async () => {
    const { fake } = host(false);

    await applyPreferences({ ...DEFAULT_SETTINGS, laneWidth: 30 }, {}, fake);

    expect(fake.setKeymap).not.toHaveBeenCalled();
    expect(fake.rebuiltMenu).not.toHaveBeenCalled();
  });

  it("is saved and the menu bar rebuilt when it did", async () => {
    const { fake } = host(false);

    await applyPreferences(DEFAULT_SETTINGS, { fetch: "CmdOrCtrl+Alt+F" }, fake);

    expect(fake.setKeymap).toHaveBeenCalledWith({ fetch: "CmdOrCtrl+Alt+F" });
    expect(fake.rebuiltMenu).toHaveBeenCalledOnce();
  });
});

// A typed Git executable that did not work was written to settings.json letter by letter,
// and closing Preferences with it kept it for the next start.
describe("the Git executable on a change in Preferences", () => {
  it("is never saved from the field: only use_git's switch saves it", async () => {
    const { fake } = host(false, { ...DEFAULT_SETTINGS, gitPath: "C:/Git/bin/git.exe" });

    await applyPreferences({ ...DEFAULT_SETTINGS, gitPath: "C:/nope/git.exe", laneWidth: 30 }, {}, fake);

    expect(fake.current().gitPath).toBe("C:/Git/bin/git.exe");
    expect(fake.current().laneWidth).toBe(30);
  });
});

// Ignore all whitespace with no file in Diff never reached the diff store, and Cancel put
// the setting back but left the diff computed with the draft's options.
describe("applying Preferences", () => {
  it("hands a whitespace choice to the diff even when no file is open", async () => {
    const { fake, diff } = host(false);

    await applyPreferences(all, {}, fake);

    expect(diff.whitespace).toBe("all");
    expect(diff.setWhitespace).not.toHaveBeenCalled();
  });

  it("re-runs the open diff with the whitespace chosen", async () => {
    const { fake, diff } = host(true);

    await applyPreferences(all, {}, fake);

    expect(diff.setWhitespace).toHaveBeenCalledWith(1, "all");
  });

  it("goes back, diff included, when Cancel applies the settings of the opening", async () => {
    const { fake, diff } = host(true, all);
    const atOpen = { ...DEFAULT_SETTINGS };
    await applyPreferences({ ...all, contextLines: 9 }, {}, fake);
    diff.load.mockClear();

    await applyPreferences(atOpen, {}, fake);

    expect(diff.setWhitespace).toHaveBeenLastCalledWith(1, DEFAULT_SETTINGS.ignoreWhitespace);
    expect(fake.current().contextLines).toBe(DEFAULT_SETTINGS.contextLines);
  });

  it("re-runs the diff for a setting it was computed with", async () => {
    const { fake, diff } = host(true);

    await applyPreferences({ ...DEFAULT_SETTINGS, contextLines: 9 }, {}, fake);

    expect(diff.load).toHaveBeenCalledOnce();
    expect(diff.setWhitespace).not.toHaveBeenCalled();
  });

  it("leaves the diff's own whitespace mode alone for any other setting", async () => {
    const { fake, diff } = host(false);
    diff.whitespace = "trailing";

    await applyPreferences({ ...DEFAULT_SETTINGS, theme: "light" }, { fetch: "F9" }, fake);

    expect(diff.whitespace).toBe("trailing");
    expect(fake.setKeymap).toHaveBeenCalledWith({ fetch: "F9" });
    expect(fake.rebuiltMenu).toHaveBeenCalledOnce();
  });
});

it("refreshes the open diff on size limit edits and Cancel", async () => {
  const { fake, diff } = host(true);
  await applyPreferences({ ...DEFAULT_SETTINGS, diffLimit: 80 }, {}, fake);
  await applyPreferences(DEFAULT_SETTINGS, {}, fake);
  expect(diff.load).toHaveBeenCalledTimes(2);
});

it("coalesces a cold open and respects a modal even when Preferences is cached", async () => {
  const { preferencesOpener } = await import("./preferences-apply");
  const pending = Promise.withResolvers<string>();
  const load = vi.fn(() => pending.promise);
  const show = vi.fn();
  let blocked = false;
  const open = preferencesOpener(load, () => blocked, show, vi.fn());
  const first = open("graph");
  void open("toolbar");
  pending.resolve("panel");
  await first;
  expect(load).toHaveBeenCalledOnce();
  expect(show).toHaveBeenCalledExactlyOnceWith("panel", "graph");
  blocked = true;
  await open();
  expect(show).toHaveBeenCalledOnce();
});

it("reports one load failure and allows another request, checking the modal after load", async () => {
  const { preferencesOpener } = await import("./preferences-apply");
  const load = vi.fn().mockRejectedValueOnce(new Error("offline")).mockResolvedValue("panel");
  const report = vi.fn();
  const show = vi.fn();
  let blocked = false;
  const open = preferencesOpener(load, () => blocked, show, report);
  await Promise.all([open(), open()]);
  expect(report).toHaveBeenCalledOnce();
  const pending = open();
  blocked = true;
  await pending;
  expect(show).not.toHaveBeenCalled();
  blocked = false;
  await open("graph");
  expect(show).toHaveBeenCalledOnce();
});

it("drops a file result after a newer pick, draft change or Cancel", async () => {
  const { preferenceFileRequest } = await import("./preferences-apply");
  const requests = preferenceFileRequest();
  const first = requests.start();
  const second = requests.start();
  expect(first()).toBe(false);
  expect(second()).toBe(true);
  requests.cancel();
  expect(second()).toBe(false);
});
