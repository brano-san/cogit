import { afterEach, expect, it, vi } from "vitest";
import { flushSync } from "svelte";

const check = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));
vi.mock("$lib/ipc", () => ({ spellingMisspelled: check, onMenuCommand: async () => () => {} }));
vi.mock("$lib/child-window", () => ({}));
vi.mock("$stores/notices.svelte", () => ({ notices: { report: vi.fn() } }));
vi.mock("$stores/settings.svelte", () => ({ settings: { current: {
  spellEnUs: false, spellRuRu: false, dictionaries: ["old.dic"], spellWords: [],
} } }));
const { spellField } = await import("./spell-field.svelte");
const { settings } = await import("$stores/settings.svelte");

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("does not let a detached field populate a different dictionary cache", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("HTMLInputElement", class {});
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  vi.stubGlobal("getComputedStyle", () => ({}));
  const mirrors: { innerHTML: string }[] = [];
  vi.stubGlobal("document", { createElement: () => {
    const mirror = { innerHTML: "", style: {}, setAttribute() {}, remove() {} };
    mirrors.push(mirror);
    return mirror;
  } });
  function mount() {
    const field = Object.assign(new EventTarget(), { parentElement: { insertBefore() {} } });
    const stop = $effect.root(() => spellField(() => "sample")(field as unknown as HTMLTextAreaElement));
    flushSync();
    return stop;
  }
  const old = Promise.withResolvers<string[]>();
  check.mockReturnValueOnce(old.promise).mockResolvedValue([]);
  const first = mount();
  await vi.advanceTimersByTimeAsync(300);
  first();
  settings.current.dictionaries = ["new.dic"];
  const second = mount();
  await vi.advanceTimersByTimeAsync(300);
  old.resolve(["sample"]);
  await vi.advanceTimersByTimeAsync(1);
  const third = mount();
  await vi.advanceTimersByTimeAsync(300);
  third();
  expect(mirrors.at(-1)?.innerHTML).not.toContain("miss");
  expect(check).toHaveBeenCalledTimes(2);
  second();
});
