import { beforeEach, expect, it, vi } from "vitest";
import { WINDOW_LAYOUTS, workingTreeFiles } from "$lib/window-layout";
import { DEFAULT_LAYOUT } from "$lib/perspectives";
import { DEFAULT_SETTINGS, merge } from "$lib/settings";
import { LayoutStore, resizeLeftColumn } from "./layout.svelte";

const file = vi.hoisted(() => new Map<string, unknown>());
vi.mock("$lib/settings-file", () => ({
  readKey: async (key: string) => file.get(key),
  writeKey: async (key: string, value: unknown) => file.set(key, JSON.parse(JSON.stringify(value))),
}));
beforeEach(() => file.clear());

it("restores independent layout sizes, visibility and the active choice", async () => {
  let choice = DEFAULT_SETTINGS.activeLayout;
  const store = new LayoutStore(() => choice);
  await store.load();
  expect(store.fractions).toEqual(DEFAULT_LAYOUT);
  store.set("graph", 0.58);
  choice = "log";
  expect(store.visible("commit")).toBe(false);
  expect(store.visible("graph")).toBe(true);
  expect(store.visible("repositories")).toBe(true);
  store.set("graph", 0.77);
  choice = "workingTree";
  expect(store.visible("graph")).toBe(false);
  expect(store.visible("files")).toBe(true);
  expect(store.visible("commit")).toBe(true);
  store.set("topRow", 0.48);
  choice = "standard";
  expect(store.fractions.graph).toBe(0.58);
  await store.saved();
  const restored = new LayoutStore(() => choice);
  await restored.load();
  choice = "log";
  expect(restored.fractions.graph).toBe(0.77);
  restored.resetSizes();
  expect(restored.fractions.graph).not.toBe(0.77);
  choice = "workingTree";
  expect(restored.fractions.topRow).toBe(0.48);
  expect(merge({ ...DEFAULT_SETTINGS, activeLayout: choice }).activeLayout).toBe(choice);
  expect(merge({ activeLayout: "unknown" as typeof choice }).activeLayout).toBe("standard");
});

it("keeps legacy Standard perspective sizes during migration", async () => {
  const store = new LayoutStore(() => "standard", { main: { fractions: { graph: 0.73 }, hidden: ["worktrees"] } });
  await store.load();
  expect(store.fractions.graph).toBe(0.73);
  expect(store.visible("worktrees")).toBe(false);
  store.switch("review");
  expect(store.visible("commit")).toBe(false);
});

it("selects the files for the layout without changing the graph selection", () => {
  for (const oid of [null, "123"]) {
    expect(workingTreeFiles("workingTree", oid)).toBe(true);
    expect(workingTreeFiles("log", oid)).toBe(false);
    expect(workingTreeFiles("standard", oid)).toBe(oid === null);
  }
  expect(WINDOW_LAYOUTS.workingTree.diff).toBe("beside");
  expect(WINDOW_LAYOUTS.log.diff).toBe("below");
  expect(WINDOW_LAYOUTS.standard.diff).toBe("below");
});

it("retains panel state across layout switches and resets only splitter sizes", async () => {
  let id: typeof DEFAULT_SETTINGS.activeLayout = "standard";
  const store = new LayoutStore(() => id);
  await store.load();
  store.togglePanel("worktrees");
  store.toggleMaximized("diff");
  id = "log";
  expect(store.maximized).toBeNull();
  store.togglePanel("refs");
  store.set("topRow", 0.8);
  store.resetSizes();
  expect(store.visible("refs")).toBe(false);
  id = "standard";
  expect(store.maximized).toBe("diff");
  store.toggleMaximized("diff");
  expect(store.visible("worktrees")).toBe(false);
  await store.saved();
});

it("persists the clamped left column width and restores it in a fresh store", async () => {
  const store = new LayoutStore(() => "standard");
  await store.load();
  resizeLeftColumn(store, 0.1, 1000, 300);
  expect(store.fractions.leftColumn).toBeCloseTo(DEFAULT_LAYOUT.leftColumn + 0.1);
  resizeLeftColumn(store, -1, 1000, 300);
  expect(store.fractions.leftColumn).toBe(0.12);
  resizeLeftColumn(store, 1, 1000, 300);
  expect(store.fractions.leftColumn).toBe(0.7);
  await store.saved();
  const restored = new LayoutStore(() => "standard");
  await restored.load();
  expect(restored.fractions.leftColumn).toBe(0.7);
});

// Log of 17.12: a splitter drag wrote settings.json 43 times in one second (R-1015).
it("writes a splitter drag once, after it stops, and at once when asked to", async () => {
  vi.useFakeTimers();
  try {
    const store = new LayoutStore(() => DEFAULT_SETTINGS.activeLayout);
    await store.load();
    let writes = 0;
    const set = file.set.bind(file);
    file.set = (key, value) => {
      writes += 1;
      return set(key, value);
    };
    for (let step = 0; step < 60; step += 1) {
      store.set("graph", 0.4 + step / 1000);
      await vi.advanceTimersByTimeAsync(16);
    }
    expect(writes).toBe(0);
    await vi.advanceTimersByTimeAsync(1000);
    expect(writes).toBe(1);

    store.set("graph", 0.6);
    await store.saved();
    expect(writes).toBe(2);
    await vi.advanceTimersByTimeAsync(1000);
    expect(writes).toBe(2);
  } finally {
    vi.useRealTimers();
  }
});
