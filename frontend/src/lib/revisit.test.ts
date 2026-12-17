import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { repeatAfter, revisitDelay, REVISIT_WORKTREES_MS } from "./revisit";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

// Logs of 0.15.1: 28 other worktrees were walked every minute for 3.7 hours, 2 s each and
// up to 20 s, whether or not anyone was looking at the window.
describe("repeatAfter", () => {
  it("skips its turns while not wanted", async () => {
    const run = vi.fn(async () => {});
    let wanted = false;
    const stop = repeatAfter(run, () => wanted, () => 1000);
    await vi.advanceTimersByTimeAsync(5000);
    expect(run).not.toHaveBeenCalled();
    wanted = true;
    await vi.advanceTimersByTimeAsync(1000);
    expect(run).toHaveBeenCalledTimes(1);
    stop();
  });

  it("waits for the run to end before counting the next delay from its cost", async () => {
    let clock = 0;
    const run = vi.fn(async () => {
      clock += 4000;
    });
    const delays: number[] = [];
    const stop = repeatAfter(run, () => true, (cost) => (delays.push(cost), 1000), () => clock);
    await vi.advanceTimersByTimeAsync(2000);
    expect(run).toHaveBeenCalledTimes(2);
    expect(delays).toEqual([0, 4000, 4000]);
    stop();
  });

  it("runs no more once stopped, even when a run was in flight", async () => {
    let finish = () => {};
    const run = vi.fn(() => new Promise<void>((resolve) => (finish = resolve)));
    const stop = repeatAfter(run, () => true, () => 1000);
    await vi.advanceTimersByTimeAsync(1000);
    stop();
    finish();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(run).toHaveBeenCalledTimes(1);
  });

  it("keeps going after a run fails", async () => {
    const run = vi.fn(async () => {
      throw new Error("gone");
    });
    const stop = repeatAfter(run, () => true, () => 1000);
    await vi.advanceTimersByTimeAsync(3000);
    expect(run).toHaveBeenCalledTimes(3);
    stop();
  });
});

describe("revisitDelay", () => {
  it("is a minute for a cheap list", () => {
    expect(revisitDelay(0)).toBe(REVISIT_WORKTREES_MS);
    expect(revisitDelay(1900)).toBe(REVISIT_WORKTREES_MS);
  });

  it("keeps an expensive list to a few percent of the time", () => {
    expect(revisitDelay(20_000)).toBe(600_000);
  });
});
