import { SvelteMap } from "svelte/reactivity";
import { expect, it, vi } from "vitest";
import { prefetchMap } from "./prefetch";

it("updates a mounted tip from its first load and isolates late replies by scope", async () => {
  let scope = $state.raw({});
  const tips = $derived({ scope, cache: prefetchMap<number>(new SvelteMap()) });
  const title = $derived(tips.cache.peek("a"));
  const read = () => title;
  const load = vi.fn(async () => 1);
  const get = () => tips.cache.get("a", load);
  expect(read()).toBeUndefined();
  await Promise.all([get(), get()]);
  expect([load.mock.calls.length, read()]).toEqual([1, 1]);
  scope = {};
  const late = get();
  scope = {};
  expect(read()).toBeUndefined();
  await late;
  expect(read()).toBeUndefined();
});
