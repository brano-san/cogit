import { describe, expect, it, vi } from "vitest";
import { prefetcher } from "./prefetch";

describe("prefetcher", () => {
  it("limits the answers held by a long-lived scope and ignores evicted responses", async () => {
    const cache = prefetcher<number>();
    const scope = {};
    let reject!: () => void;
    const pending = cache.get(scope, "a", () => new Promise<number>((_, fail) => reject = fail));
    const keys = Array.from({ length: 2000 }, (_, i) => String(i));
    for (const key of keys) await cache.get(scope, key, () => Promise.resolve(7));
    expect(keys.filter(key => cache.peek(scope, key) !== undefined)).toHaveLength(128);
    await cache.get(scope, "a", () => Promise.resolve(8));
    reject();
    await pending.catch(() => {});
    expect(cache.peek(scope, "a")).toBe(8);
  });

  it("serves a prefetched answer synchronously, loading once", async () => {
    const cache = prefetcher<number>();
    const scope = {};
    const load = vi.fn(() => Promise.resolve(7));
    expect(cache.peek(scope, "a")).toBeUndefined();
    await cache.get(scope, "a", load);
    expect(cache.peek(scope, "a")).toBe(7);
    await cache.get(scope, "a", load);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("forgets answers of an old scope and failed loads", async () => {
    const cache = prefetcher<number>();
    const scope = {};
    await cache.get(scope, "a", () => Promise.resolve(1));
    expect(cache.peek({}, "a")).toBeUndefined();
    await cache.get(scope, "b", () => Promise.reject(new Error("x"))).catch(() => {});
    const again = vi.fn(() => Promise.resolve(2));
    await cache.get(scope, "b", again);
    expect(again).toHaveBeenCalledOnce();
  });
});
