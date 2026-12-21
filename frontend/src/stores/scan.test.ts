import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const commands = {
  repositoryKeys: async (roots: string[]) => {
    const { pathKey } = await import("$lib/welcome");
    return { status: "ok", data: roots.map(pathKey) };
  },
  scanForRepositories: vi.fn(), cancelOperation: vi.fn() };

vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands }));

const { scan } = await import("./scan.svelte");

type Hit = { root: string; name: string; bare: boolean; alreadyOpen: boolean };

const hit = (root: string, alreadyOpen = false): Hit => ({
  root,
  name: root.slice(root.lastIndexOf("/") + 1),
  bare: false,
  alreadyOpen,
});

/** Stands in for the backend: pushes hits through the channel, then resolves. */
function findsBackend(hits: Hit[]) {
  commands.scanForRepositories.mockImplementation((_path, _depth, channel) => {
    channel.onmessage({ kind: "started", id: 1 });
    for (const found of hits) channel.onmessage({ kind: "found", hit: found });
    return Promise.resolve({ status: "ok", data: hits.length });
  });
}

/** A walk that has started, as scan `id`, and is still going. */
function walksOn(id: number) {
  commands.scanForRepositories.mockImplementation((_path, _depth, channel) => {
    channel.onmessage({ kind: "started", id });
    return new Promise(() => {});
  });
}

describe("scan store", () => {
  afterEach(() => { scan.clear(); vi.useRealTimers(); });
  beforeEach(() => {
    commands.scanForRepositories.mockReset();
    scan.clear();
    commands.cancelOperation.mockReset();
    commands.cancelOperation.mockResolvedValue(true);
  });

  it("collects the hits the walk reports", async () => {
    findsBackend([hit("/w/alpha"), hit("/w/beta")]);
    await scan.run("/w", 6);
    expect(scan.hits.map((found) => found.name)).toEqual(["alpha", "beta"]);
  });

  it("publishes a live batch within 16ms without mutating an earlier snapshot", () => {
    vi.useFakeTimers();
    walksOn(7);
    void scan.run("/w", 6);
    const channel = commands.scanForRepositories.mock.calls[0]![2];
    const empty = scan.hits;
    channel.onmessage({ kind: "found", hit: hit("/w/first") });
    vi.advanceTimersByTime(16);
    const first = scan.hits;
    expect(first.map((hit) => hit.root)).toEqual(["/w/first"]);
    channel.onmessage({ kind: "found", hit: hit("/w/second") });
    vi.advanceTimersByTime(16);
    expect(scan.hits.map((hit) => hit.root)).toEqual(["/w/first", "/w/second"]);
    expect(first).toHaveLength(1);
    expect(empty).toHaveLength(0);
  });

  it("discards pending hits and their timer when a scan is superseded or cleared", () => {
    vi.useFakeTimers();
    walksOn(7);
    void scan.run("/w", 6);
    const old = commands.scanForRepositories.mock.calls[0]![2];
    old.onmessage({ kind: "found", hit: hit("/w/stale") });
    walksOn(8);
    void scan.run("/other", 6);
    old.onmessage({ kind: "found", hit: hit("/w/late") });
    vi.advanceTimersByTime(32);
    expect(scan.hits).toEqual([]);
    const current = commands.scanForRepositories.mock.calls[1]![2];
    current.onmessage({ kind: "found", hit: hit("/other/pending") });
    scan.clear();
    vi.advanceTimersByTime(32);
    expect(scan.hits).toEqual([]);
  });

  it("flushes the last partial batch on failure and bounds burst publications", async () => {
    vi.useFakeTimers();
    let publications = 0;
    commands.scanForRepositories.mockImplementation((_path, _depth, channel) => {
      let before = scan.hits;
      for (let i = 0; i < 1000; i++) {
        channel.onmessage({ kind: "found", hit: hit(`/w/${i}`) });
        if (scan.hits !== before) publications++;
        before = scan.hits;
      }
      return Promise.resolve({ status: "error", error: { kind: "internal", data: "walk failed" } });
    });
    await scan.run("/w", 6);
    expect(publications).toBe(7);
    expect(scan.hits).toHaveLength(1000);
    expect(scan.error?.message).toContain("walk failed");
    expect(scan.busy).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("walks every drive when no folder is given, and says so", async () => {
    findsBackend([hit("C:/w/alpha"), hit("E:/Work/beta")]);
    await scan.run(null, 6);
    expect(commands.scanForRepositories.mock.calls[0]?.[0]).toBeNull();
    expect(scan.folder).toBe("All drives");
    expect(scan.hits).toHaveLength(2);
  });

  it("marks a repository already in the Repositories list, open or closed, in any spelling", async () => {
    findsBackend([hit("//wsl.localhost/Ubuntu/home/u/app"), hit("//wsl.localhost/Ubuntu/srv/lib.git"), hit("/w/new")]);
    await scan.run("/w", 6, [String.raw`\\wsl.localhost\ubuntu\home\u\app`,"//wsl.localhost/Ubuntu/srv/lib.git/"]);
    expect(scan.hits.map((each) => each.alreadyOpen)).toEqual([true, true, false]);
  });

  it("ticks nothing until the user does", async () => {
    findsBackend([hit("/w/alpha"), hit("/w/open-one", true)]);
    await scan.run("/w", 6);
    expect(scan.chosen.size).toBe(0);
  });

  it("toggles one repository without touching the rest", async () => {
    findsBackend([hit("/w/alpha"), hit("/w/beta")]);
    await scan.run("/w", 6);
    scan.toggle("/w/alpha");
    expect([...scan.chosen]).toEqual(["/w/alpha"]);
    scan.toggle("/w/alpha");
    expect(scan.chosen.size).toBe(0);
  });

  it("never selects one that is already open", async () => {
    findsBackend([hit("/w/open-one", true)]);
    await scan.run("/w", 6);
    scan.toggle("/w/open-one");
    expect(scan.chosen.size).toBe(0);
  });

  it("selects all, then clears the selection when everything is selected", async () => {
    findsBackend([hit("/w/alpha"), hit("/w/beta")]);
    await scan.run("/w", 6);
    scan.toggleAll();
    expect(scan.chosen.size).toBe(2);
    scan.toggleAll();
    expect(scan.chosen.size).toBe(0);
  });

  it("is done and idle once the walk finishes", async () => {
    findsBackend([]);
    await scan.run("/w", 6);
    expect(scan.busy).toBe(false);
    expect(scan.done).toBe(true);
  });

  it("reports a failed walk without leaving the dialog busy", async () => {
    commands.scanForRepositories.mockResolvedValue({
      status: "error",
      error: { kind: "internal", data: "gone" },
    });
    await scan.run("/w", 6);
    expect(scan.busy).toBe(false);
    expect(scan.error?.message).toContain("gone");
  });

  // Cancel only muted the results: the walk went on to the end on the rayon pool.
  it("stops the walk when the dialog is cancelled", () => {
    walksOn(7);
    void scan.run("/w", 6);
    scan.clear();
    expect(commands.cancelOperation).toHaveBeenCalledWith(7);
  });

  it("stops the earlier walk when a new one starts", () => {
    walksOn(7);
    void scan.run("/w", 6);
    walksOn(8);
    void scan.run("/other", 6);
    expect(commands.cancelOperation).toHaveBeenCalledWith(7);
    expect(commands.cancelOperation).not.toHaveBeenCalledWith(8);
  });

  it("has nothing to stop once the walk is over", async () => {
    findsBackend([hit("/w/alpha")]);
    await scan.run("/w", 6);
    scan.clear();
    expect(commands.cancelOperation).not.toHaveBeenCalled();
  });

  it("forgets an earlier walk when a new one starts", async () => {
    findsBackend([hit("/w/alpha")]);
    await scan.run("/w", 6);
    findsBackend([hit("/other/gamma")]);
    await scan.run("/other", 6);
    expect(scan.hits.map((found) => found.name)).toEqual(["gamma"]);
  });
});

// With a filter on, Select All took every hit, the ones the filter hid among them: fifty
// found, two shown, and the button said "Open 50 Repositories".
describe("selecting everything with a filter on", () => {
  beforeEach(() => {
    commands.scanForRepositories.mockReset();
    scan.clear();
  });

  it("acts on the rows shown only", async () => {
    findsBackend([hit("/w/alpha"), hit("/w/beta"), hit("/w/gamma")]);
    await scan.run("/w", 6);

    scan.toggleAll(["/w/alpha"]);
    expect([...scan.chosen]).toEqual(["/w/alpha"]);

    scan.toggleAll(["/w/alpha", "/w/beta"]);
    expect([...scan.chosen].sort()).toEqual(["/w/alpha", "/w/beta"]);

    scan.toggleAll(["/w/alpha", "/w/beta"]);
    expect(scan.chosen.size).toBe(0);
  });
});
describe("stopping and updating a selection", () => {
  afterEach(() => { scan.clear(); vi.useRealTimers(); });

  it("retains results, selection and the pending batch when discovery is stopped", async () => {
    vi.useFakeTimers();
    walksOn(7);
    void scan.run("/w", 6);
    const channel = commands.scanForRepositories.mock.calls.at(-1)![2];
    channel.onmessage({ kind: "found", hit: hit("/w/first") });
    vi.advanceTimersByTime(16);
    scan.toggle("/w/first");
    channel.onmessage({ kind: "found", hit: hit("/w/pending") });
    scan.stop();
    channel.onmessage({ kind: "found", hit: hit("/w/late") });
    expect(commands.cancelOperation).toHaveBeenCalledWith(7);
    expect(scan.hits.map((found) => found.root)).toEqual(["/w/first", "/w/pending"]);
    expect(scan.selected).toEqual(["/w/first"]);
    expect(scan.folder).toBe("/w");
    expect(scan.stopped).toBe(true);
    expect(scan.busy).toBe(false);
    findsBackend([hit("/w/first")]);
    await scan.run("/w", 6);
    expect(scan.stopped).toBe(false);
    expect(scan.selected).toEqual([]);
  });

  it("sets a range without changing filtered-out choices or selecting already open hits", async () => {
    findsBackend([hit("/w/hidden"), hit("/w/shown"), hit("/w/open", true)]);
    await scan.run("/w", 6);
    scan.toggle("/w/hidden");
    scan.setSelection(["/w/shown", "/w/open"], true);
    scan.setSelection(["/w/shown"], true);
    expect(scan.selected).toEqual(["/w/hidden", "/w/shown"]);
    scan.setSelection(["/w/shown"], false);
    expect(scan.selected).toEqual(["/w/hidden"]);
    scan.clearSelection();
    expect(scan.selected).toEqual([]);
    expect(scan.hits).toHaveLength(3);
  });
});
