export const REVISIT_WORKTREES_MS = 60_000;
/** A revisit costing more than this share of the wait between them waits longer (R-1008). */
const REVISIT_SHARE = 30;

/** A minute, or long enough that the revisit keeps to about 3 % of the time. */
export function revisitDelay(costMs: number): number {
  return Math.max(REVISIT_WORKTREES_MS, Math.round(costMs * REVISIT_SHARE));
}

/** Runs `run` `delay(cost of the last run)` after it ended, never two at once; a turn
    `wanted` refuses is skipped and the next one counted from it. Returns the stop. */
export function repeatAfter(
  run: () => Promise<unknown>,
  wanted: () => boolean,
  delay: (costMs: number) => number,
  now: () => number = () => performance.now(),
): () => void {
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const schedule = (cost: number) => {
    if (!stopped) timer = setTimeout(turn, delay(cost));
  };
  const turn = () => {
    if (!wanted()) return schedule(0);
    const started = now();
    run().then(
      () => schedule(now() - started),
      () => schedule(now() - started),
    );
  };
  schedule(0);
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}
