import { afterEach, expect, it, vi } from "vitest";
import { avatarTooltip, initialsOf, mergeRows } from "$lib/avatars";
import type { Author } from "$lib/ipc";

const row = (email: string) => ({ email, initials: "A", color: "red", image: "image" });
const commands = {
  setAvatars: vi.fn(async () => ({ status: "ok" })),
  avatarWindow: vi.fn(async () => ({ status: "ok" })),
  avatars: vi.fn(async (authors: Author[]) => ({ status: "ok", data: authors.map(a => row(a.email)) })),
};
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands }));
const { avatars } = await import("./avatars.svelte");
const authors = (start: number) => Array.from({ length: 500 }, (_, i) => ({ authorEmail: String(start+i), authorName: "A" }));

afterEach(async () => {
  await avatars.apply(false);
  vi.useRealTimers();
});

it("only normalizes the settled window and the refresh key once", async () => {
  vi.useFakeTimers();
  await avatars.apply(true);
  const rows = authors(0);
  const spy = vi.spyOn(String.prototype, "trim");
  for (let i = 0; i < 10; i++) await avatars.load(rows);
  const immediate = spy.mock.calls.length;
  spy.mockRestore();
  await vi.advanceTimersByTimeAsync(200);
  expect(avatars.rows.size).toBe(500);
  const trims = vi.spyOn(String.prototype, "trim");
  await avatars.refresh(" 499 ");
  const count = trims.mock.calls.length;
  trims.mockRestore();
  expect({ immediate, count }).toEqual({ immediate: 0, count: 502 });
});

it("keeps current pictures within a bounded scroll cache", async () => {
  vi.useFakeTimers();
  await avatars.apply(true);
  for (let i = 0; i < 6; i++) {
    await avatars.load(authors(i * 500));
    await vi.advanceTimersByTimeAsync(200);
  }
  expect(avatars.look("2999")?.image).toBe("image");
  expect(avatars.rows.size).toBe(2000);
});

it("does not reissue picture updates when the fallback loses", () => {
  const rows = new Map([["a", row("a")]]);
  const set = vi.spyOn(rows, "set");
  mergeRows(rows, [row("a"), { ...row("a"), image: null }]);
  expect(set).toHaveBeenCalledTimes(0);
});

it("uses no word or tooltip arrays on ordinary graph rows", () => {
  const split = vi.spyOn(String.prototype, "split");
  const join = vi.spyOn(Array.prototype, "join");
  const initials = initialsOf("  🦀 Lee ", "a");
  const splits = split.mock.calls.length;
  join.mockClear();
  const tip = avatarTooltip("A", "B");
  const joins = join.mock.calls.length;
  join.mockRestore();
  split.mockRestore();
  expect({ initials, tip, splits, joins }).toEqual({ initials: "🦀L", tip: "A <B>", splits: 0, joins: 0 });
});

it("cancels the queued download on disable", async () => {
  vi.useFakeTimers();
  await avatars.apply(true);
  await avatars.load(authors(0));
  await avatars.apply(false);
  expect(vi.getTimerCount()).toBe(0);
});

it("does not read old authors after clearing during a window update", async () => {
  vi.useFakeTimers();
  const first = Promise.withResolvers<{ status: string }>();
  commands.avatarWindow.mockReturnValueOnce(first.promise);
  commands.avatars.mockClear();
  await avatars.apply(true);
  await avatars.load(authors(0));
  await vi.advanceTimersByTimeAsync(200);
  avatars.clear();
  first.resolve({ status: "ok" });
  await vi.advanceTimersByTimeAsync(1);
  expect(commands.avatars).not.toHaveBeenCalled();
});
