import { beforeEach, describe, expect, it, vi } from "vitest";

const preferences = vi.hoisted(() => ({ autoStash: false }));
vi.mock("$stores/settings.svelte", () => ({ settings: { current: preferences } }));

const saved = vi.hoisted(() => ({ value: undefined as unknown, writes: [] as unknown[] }));
vi.mock("$lib/settings-file", () => ({
  readKey: vi.fn(async () => saved.value),
  writeKey: vi.fn(async (_key: string, value: unknown) => {
    saved.writes.push(value);
  }),
}));

const seen = vi.hoisted(() => ({ labels: [] as string[] }));
vi.mock("$stores/network.svelte", () => ({
  network: {
    run: async (_repo: unknown, label: string, work: (onLine: (line: string) => void) => Promise<unknown>) => {
      seen.labels.push(label);
      return work(() => {});
    },
  },
}));
vi.mock("$lib/ipc/network-dialogs", () => ({
  pullWith: vi.fn(async () => ({ remote: "o", diverged: [] })),
  fetchWith: vi.fn(async () => ({ remote: "o", diverged: [] })),
  pushWith: vi.fn(async () => ({ notesRejected: null })),
  pushNotes: vi.fn(async () => ({ notesRejected: null })),
  mergeNotes: vi.fn(async () => {}),
}));

const { networkDialog, networkApi } = await import("./network-dialog.svelte");

beforeEach(() => {
  preferences.autoStash = false;
  saved.value = undefined;
  saved.writes.length = 0;
  seen.labels.length = 0;
  networkDialog.moreOpen = false;
  networkDialog.advancedOpen = false;
  networkDialog.close();
});

describe("More Options", () => {
  it("opens as the user left it", async () => {
    saved.value = { moreOpen: true };
    await networkDialog.load();
    expect(networkDialog.moreOpen).toBe(true);
  });

  it("is closed when nothing was saved", async () => {
    await networkDialog.load();
    expect(networkDialog.moreOpen).toBe(false);
  });

  it("is saved when toggled", async () => {
    await networkDialog.setMoreOpen(true);
    expect(networkDialog.moreOpen).toBe(true);
    expect(saved.writes).toEqual([{ moreOpen: true, advancedOpen: false }]);
  });
});

describe("Push's Advanced", () => {
  it("opens as the user left it, beside More Options", async () => {
    saved.value = { moreOpen: true, advancedOpen: true };
    await networkDialog.load();
    expect(networkDialog.advancedOpen).toBe(true);
    expect(networkDialog.moreOpen).toBe(true);
  });

  it("is saved when toggled, More Options kept", async () => {
    networkDialog.moreOpen = true;
    await networkDialog.setAdvancedOpen(true);
    expect(networkDialog.advancedOpen).toBe(true);
    expect(saved.writes).toEqual([{ moreOpen: true, advancedOpen: true }]);
  });
});

describe("the dialogs' commands", () => {
  it.each([[true, false], [false, true], [false, false]])("combines the preference %s and request %s", async (saved, requested) => {
    const { pullWith } = await import("$lib/ipc/network-dialogs");
    preferences.autoStash = saved;
    const options = { method: "merge" as const, fetch: { tags: false, notes: false }, autostash: requested };
    await networkApi.pullWith(1, "o", options);
    expect(pullWith).toHaveBeenLastCalledWith(1, "o", { ...options, autostash: saved || requested }, expect.any(Function), undefined);
    expect(options.autostash).toBe(requested);
  });

  it("run as network operations the footer can name", async () => {
    await networkApi.pullWith(1, "o", { method: "merge", fetch: { tags: false, notes: false }, autostash: false });
    await networkApi.fetchWith(1, "o", { tags: false, notes: false });
    await networkApi.pushWith(1, {
      remote: "o",
      local: "a",
      branch: "a",
      setUpstream: false,
      tags: "none",
      notes: false,
      forceWithLease: false,
      forceIfIncludes: true,
      leaseExpect: null,
      noVerify: false,
      atomic: false,
    });
    await networkApi.pushNotes(1, "o");
    expect(seen.labels).toEqual(["Pulling", "Fetching", "Pushing", "Pushing notes"]);
  });
});
