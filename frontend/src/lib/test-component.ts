import type { Component } from "svelte";
import { render } from "svelte/server";

/** What a component exports, run without a page: its functions work, `$effect` does not run. */
export function exportsOf<P extends Record<string, any>, E extends Record<string, any>>(
  component: Component<P, E, any>,
  names: readonly (keyof E & string)[],
  props: P,
): E {
  const held = new Map<string, unknown>();
  const given = { ...props };
  for (const name of names) {
    Object.defineProperty(given, name, { get: () => held.get(name), set: (value) => void held.set(name, value) });
  }
  void render(component, { props: given }).body;
  return Object.fromEntries(held) as E;
}
