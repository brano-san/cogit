import { describe as group, expect, it, vi } from "vitest";
import {
  checkForUpdates,
  describe,
  message,
  NO_SELF_UPDATE_NOTE,
  noSelfUpdateNote,
  oneCheckAtATime,
  PORTABLE_UPDATE_NOTE,
  type UpdateHandle,
  type Updates,
} from "./updates";

function handle(over: Partial<UpdateHandle> = {}): UpdateHandle {
  return {
    version: "0.2.0",
    body: "Faster graph.",
    install: vi.fn().mockResolvedValue(undefined),
    close: vi.fn().mockResolvedValue(undefined),
    download: vi.fn().mockResolvedValue(undefined),
    ...over,
  };
}

function io(over: Partial<Updates> = {}): Updates {
  return {
    check: vi.fn().mockResolvedValue(null),
    relaunch: vi.fn().mockResolvedValue(undefined),
    confirm: vi.fn().mockReturnValue(true),
    report: vi.fn(),
    mayInstall: vi.fn().mockResolvedValue(true),
    ...over,
  };
}

group("describe", () => {
  it("calls nothing found being up to date", () => {
    expect(describe(null)).toEqual({ kind: "none" });
  });

  it("carries the version and trims the notes", () => {
    expect(describe(handle({ body: "  notes  " }))).toEqual({
      kind: "available",
      version: "0.2.0",
      notes: "notes",
    });
  });

  it("copes with a release that has no notes", () => {
    expect(describe(handle({ body: null }))).toEqual({
      kind: "available",
      version: "0.2.0",
      notes: "",
    });
  });
});

group("message", () => {
  it("leaves out the empty notes rather than showing a blank gap", () => {
    expect(message({ kind: "available", version: "0.2.0", notes: "" })).toBe(
      "Cogit 0.2.0 is available. Install it and restart?",
    );
  });

  it("shows the notes when there are some", () => {
    expect(message({ kind: "available", version: "0.2.0", notes: "Faster." })).toContain("Faster.");
  });

  it("says why a check failed", () => {
    expect(message({ kind: "failed", reason: "offline" })).toContain("offline");
  });
});

group("checkForUpdates", () => {
  it("releases the fetch gate after install failure only if preparing to restart", async () => {
    const resume = vi.fn(async () => {});
    const found = handle({ install: vi.fn().mockRejectedValue(new Error("disk full")) });
    const side = io({ check: async () => found, resume });
    await checkForUpdates({ ...side, confirm: () => false });
    expect(resume).not.toHaveBeenCalled();
    await checkForUpdates(side);
    expect(resume).toHaveBeenCalledOnce();
  });

  it("reports being up to date and installs nothing", async () => {
    const side = io();

    const outcome = await checkForUpdates(side);

    expect(outcome).toEqual({ kind: "none" });
    expect(side.report).toHaveBeenCalledWith({ kind: "none" });
    expect(side.relaunch).not.toHaveBeenCalled();
  });

  it("installs and relaunches once the user agrees", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found) });

    await checkForUpdates(side);

    expect(found.install).toHaveBeenCalledOnce();
    expect(side.relaunch).toHaveBeenCalledOnce();
  });

  it("installs nothing when the user declines", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found), confirm: vi.fn(() => false) });

    await checkForUpdates(side);

    expect(found.install).not.toHaveBeenCalled();
    expect(side.relaunch).not.toHaveBeenCalled();
  });

  // The question has to be the app's own dialog, which answers later; a pending answer
  // is a truthy promise, and the update installed before the user said no.
  it("waits for a no that comes later", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found), confirm: vi.fn(async () => false) });

    await checkForUpdates(side);

    expect(found.install).not.toHaveBeenCalled();
  });

  it("a failed check is told to the user, not swallowed", async () => {
    const side = io({ check: vi.fn().mockRejectedValue(new Error("no network")) });

    const outcome = await checkForUpdates(side);

    expect(outcome.kind).toBe("failed");
    expect(side.report).toHaveBeenCalledWith({ kind: "failed", reason: expect.stringContaining("no network") });
  });

  it("a failed install does not relaunch into a half-written app", async () => {
    const found = handle({ install: vi.fn().mockRejectedValue(new Error("disk full")) });
    const side = io({ check: vi.fn().mockResolvedValue(found) });

    const outcome = await checkForUpdates(side);

    expect(outcome.kind).toBe("failed");
    expect(message(outcome)).toContain("install");
    expect(side.relaunch).not.toHaveBeenCalled();
    expect(side.report).toHaveBeenCalledWith({ kind: "failed", reason: expect.stringContaining("disk full") });
  });
});

group("the start-up check", () => {
  it("says nothing when there is nothing to install", async () => {
    const side = io();

    const outcome = await checkForUpdates(side, { quiet: true });

    expect(outcome).toEqual({ kind: "none" });
    expect(side.report).not.toHaveBeenCalled();
  });

  it("says nothing when the network is down", async () => {
    const side = io({ check: vi.fn().mockRejectedValue(new Error("offline")) });

    const outcome = await checkForUpdates(side, { quiet: true });

    expect(outcome.kind).toBe("failed");
    expect(side.report).not.toHaveBeenCalled();
  });

  it("still asks before installing anything", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found), confirm: vi.fn(() => false) });

    await checkForUpdates(side, { quiet: true });

    expect(side.confirm).toHaveBeenCalledOnce();
    expect(found.install).not.toHaveBeenCalled();
  });

  it("a failed install is still reported, quiet or not", async () => {
    const found = handle({ install: vi.fn().mockRejectedValue(new Error("disk full")) });
    const side = io({ check: vi.fn().mockResolvedValue(found) });

    await checkForUpdates(side, { quiet: true });

    expect(side.report).toHaveBeenCalledWith({ kind: "failed", reason: expect.stringContaining("disk full") });
  });
});

// Install restarted the app past everything Exit asks about: an unsaved hook or merge was
// lost, and a push running at the time was cut off.
group("noSelfUpdateNote", () => {
  it("says nothing for a build that updates itself", () => {
    expect(noSelfUpdateNote({ portableDir: null, selfUpdate: true })).toBeNull();
  });

  it("explains the portable build, which keeps its data beside it", () => {
    expect(noSelfUpdateNote({ portableDir: "D:\\Cogit-data", selfUpdate: false })).toBe(PORTABLE_UPDATE_NOTE);
  });

  it("points a build without an updater to the releases page", () => {
    expect(noSelfUpdateNote({ portableDir: null, selfUpdate: false })).toBe(NO_SELF_UPDATE_NOTE);
  });
});

group("installing while there is something to lose", () => {
  it("installs nothing when the exit question says to stay", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found), mayInstall: vi.fn(async () => false) });

    await checkForUpdates(side);

    expect(found.install).not.toHaveBeenCalled();
    expect(side.relaunch).not.toHaveBeenCalled();
  });

  it("asks only once the user wants the update", async () => {
    const found = handle();
    const side = io({ check: vi.fn().mockResolvedValue(found), confirm: vi.fn(() => false) });

    await checkForUpdates(side);

    expect(side.mayInstall).not.toHaveBeenCalled();
  });
});

group("install progress", () => {
  it("names the download with its percent, then the install, then clears", async () => {
    const said: (string | null)[] = [];
    const found = handle({
      download: vi.fn(async (onEvent) => {
        onEvent?.({ event: "Started", data: { contentLength: 200 } });
        onEvent?.({ event: "Progress", data: { chunkLength: 50 } });
        onEvent?.({ event: "Progress", data: { chunkLength: 150 } });
        onEvent?.({ event: "Finished" });
      }),
    });

    await checkForUpdates(io({ check: vi.fn().mockResolvedValue(found), progress: (label) => said.push(label) }));

    expect(said).toEqual([
      "Downloading Cogit 0.2.0…",
      "Downloading Cogit 0.2.0… 0%",
      "Downloading Cogit 0.2.0… 25%",
      "Downloading Cogit 0.2.0… 100%",
      "Installing Cogit 0.2.0…",
    ]);
  });

  it("says no percent when the size is unknown, and clears on a failure", async () => {
    const said: (string | null)[] = [];
    const found = handle({
      download: vi.fn(async (onEvent) => {
        onEvent?.({ event: "Started", data: {} });
        onEvent?.({ event: "Progress", data: { chunkLength: 50 } });
        throw new Error("network");
      }),
    });

    await checkForUpdates(io({ check: vi.fn().mockResolvedValue(found), progress: (label) => said.push(label) }));

    expect(said).toEqual(["Downloading Cogit 0.2.0…", "Downloading Cogit 0.2.0…", "Downloading Cogit 0.2.0…", null]);
  });
});

group("oneCheckAtATime", () => {
  it("joins a check that is already running instead of starting another", async () => {
    let finish!: () => void;
    const run = vi.fn(() => new Promise<void>((done) => (finish = done)));
    const check = oneCheckAtATime(run);

    const first = check(false);
    const second = check(true);
    finish();
    await Promise.all([first, second]);

    expect(run).toHaveBeenCalledOnce();
  });

  it("makes the start-up check speak when the user asks during it", async () => {
    let finish!: () => void;
    let quiet!: () => boolean;
    const check = oneCheckAtATime((q) => {
      quiet = q;
      return new Promise<void>((done) => (finish = done));
    });

    const running = check(true);
    expect(quiet()).toBe(true);
    void check(false);
    expect(quiet()).toBe(false);
    finish();
    await running;
  });

  it("runs again once the previous check is over", async () => {
    const run = vi.fn(async () => {});
    const check = oneCheckAtATime(run);

    await check(true);
    await check(false);

    expect(run).toHaveBeenCalledTimes(2);
  });
});

it("automatic startup installation still respects unsaved work", async () => {
  const update = handle();
  const side = io({ check: async () => update, mayInstall: async () => false });
  await checkForUpdates(side, { quiet: true, automatic: true });
  expect(side.confirm).not.toHaveBeenCalled();
  expect(update.install).not.toHaveBeenCalled();
  side.mayInstall = async () => true;
  await checkForUpdates(side, { quiet: true, automatic: true });
  expect(update.install).toHaveBeenCalledTimes(1);
  expect(side.relaunch).toHaveBeenCalledTimes(1);
});

it("checks for new edits after the download and releases a declined package", async () => {
  let edited = false;
  const download = vi.fn(async () => { edited = true; });
  const update = handle({ download });
  const side = io({ check: async () => update, mayInstall: async () => !edited });
  await checkForUpdates(side, { quiet: true, automatic: true });
  expect(side.relaunch).not.toHaveBeenCalled();
  expect(download).toHaveBeenCalledOnce();
  expect(update.install).not.toHaveBeenCalled();
  expect(update.close).toHaveBeenCalledOnce();
});

it("honors revoked startup consent while a request is pending", async () => {
  let enabled = true;
  const update = handle();
  const side = io({ check: async () => { enabled = false; return update; } });
  await checkForUpdates(side, { quiet: true, automatic: () => enabled });
  expect(side.relaunch).not.toHaveBeenCalled();
  expect(update.close).toHaveBeenCalledOnce();
});

it("releases a declined manual update", async () => {
  const update = handle();
  await checkForUpdates(io({ check: async () => update, confirm: () => false }));
  expect(update.close).toHaveBeenCalledOnce();
});

it("distinguishes hidden spare windows from live editors using spare labels", async () => {
  const { hasOpenChild } = await import("./updates");
  const spare = { label: "spare-2", isVisible: async () => false };
  expect(await hasOpenChild([spare])).toBe(false);
  expect(await hasOpenChild([{ ...spare, isVisible: async () => true }])).toBe(true);
});

it("asks before installing if Help joins a silent download", async () => {
  let quiet = true;
  const update = handle({ download: async () => { quiet = false; } });
  const side = io({ check: async () => update, confirm: vi.fn(() => false) });
  await checkForUpdates(side, { quiet: () => quiet, automatic: true });
  expect(side.confirm).toHaveBeenCalledOnce();
  expect(update.install).not.toHaveBeenCalled();
});

it("does not bypass manual confirmation while awaiting the exit check", async () => {
  let quiet = true;
  const update = handle();
  const side = io({
    check: async () => update,
    confirm: vi.fn(() => false),
    mayInstall: async () => { quiet = false; return true; },
  });
  await checkForUpdates(side, { quiet: () => quiet, automatic: true });
  expect(side.confirm).toHaveBeenCalledOnce();
  expect(update.install).not.toHaveBeenCalled();
});
