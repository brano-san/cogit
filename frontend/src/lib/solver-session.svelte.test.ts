import { expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { createSolverSession } from "./solver-session.svelte";

it("keeps the edited solver instance through option changes", () => {
  let wrap = $state(false);
  const setOptions = vi.fn();
  const make = vi.fn(() => ({ setOptions, result: "" }));
  const options = () => ({
    wrap, aligned: true, baseChanges: false, shown: { ours: true, theirs: true }, resultBelow: false, context: 3,
  });
  let active: ReturnType<typeof make> | undefined;
  const stop = $effect.root(() => {
    $effect(() => {
      active = createSolverSession(make, options);
    });
  });
  try {
    flushSync();
    active!.result = "manual resolution";
    wrap = true;
    flushSync();
    expect(make).toHaveBeenCalledOnce();
    expect(active!.result).toBe("manual resolution");
    expect(setOptions).toHaveBeenLastCalledWith(options());
  } finally {
    stop();
  }
});
