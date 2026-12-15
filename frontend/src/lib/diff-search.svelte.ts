import { searchRows, stepHit, type SearchHit, type SearchRows } from "$lib/diff-rows";

/** The scan walks every row of the file. At typing speed that is a frame lost per letter
    on a large diff, so the search runs on what was typed a moment ago. */
export const SETTLE_MS = 120;

/** One empty answer, so no search reads the same as the last one: what depends on the hits
    (every drawn row's spans) does not run again for another file. */
const NO_HITS: readonly SearchHit[] = Object.freeze([]);
const NO_SPANS: readonly [number, number][] = Object.freeze([]);

/**
 * The Find bar of the diff panel: what was typed, what has been searched for, and which
 * hit the counter points at. Lives beside the component rather than inside it so the
 * stepping and the span bookkeeping can be tested without rendering a diff.
 */
export class DiffSearch {
  showing = $state(false);
  /** What the user sees in the box, updated on every keystroke. */
  query = $state("");

  #applied = $state("");
  #at = $state(0);
  #timer: ReturnType<typeof setTimeout> | undefined;
  /** Replaced by the constructor; the derived fields below are declared after it and
      TypeScript wants it to hold something by then. */
  #rows: () => SearchRows = () => [];

  /** The search table is not asked for, nor built, while nothing is searched for. */
  readonly hits: readonly SearchHit[] = $derived.by(() => {
    if (this.#applied.trim() === "") return NO_HITS;
    const hits = searchRows(this.#rows(), this.#applied);
    return hits.length === 0 ? NO_HITS : hits;
  });
  readonly current: SearchHit | null = $derived(this.hits[this.#at] ?? null);

  constructor(rows: () => SearchRows) {
    this.#rows = rows;
  }

  /** What the hits were computed from; empty while the pause has not elapsed. */
  get applied(): string {
    return this.#applied;
  }

  get at(): number {
    return this.#at;
  }

  /** A search ran and found nothing. Emptying the field clears it at once, not after the pause. */
  get missing(): boolean {
    return this.query.trim() !== "" && this.#applied.trim() !== "" && this.hits.length === 0;
  }

  setQuery(text: string): void {
    this.query = text;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => (this.#applied = text), SETTLE_MS);
  }

  open(): void {
    this.showing = true;
  }

  close(): void {
    clearTimeout(this.#timer);
    this.showing = false;
    this.query = "";
    this.#applied = "";
    this.#at = 0;
  }

  /** A new file, or a new search: the counter goes back to the first hit. */
  rewind(): void {
    this.#at = 0;
  }

  go(delta: number, reveal: (index: number) => void): void {
    if (this.hits.length === 0) return;
    this.#at = stepHit(this.hits, this.#at, delta);
    const hit = this.hits[this.#at];
    if (hit) reveal(hit.index);
  }

  spansFor(index: number, side: "left" | "right"): readonly [number, number][] {
    const hits = this.hits;
    let low = 0;
    let high = hits.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      const hit = hits[mid]!;
      if (hit.index < index || (hit.index === index && hit.side === "left" && side === "right")) low = mid + 1;
      else high = mid;
    }
    let spans: [number, number][] | undefined;
    for (let i = low; i < hits.length; i++) {
      const hit = hits[i]!;
      if (hit.index !== index || hit.side !== side) break;
      (spans ??= []).push([hit.from, hit.to]);
    }
    return spans ?? NO_SPANS;
  }

  /** The one hit the counter is pointing at, told apart from the rest it looks like. */
  isCurrent(index: number, side: "left" | "right", start: number): boolean {
    const hit = this.current;
    if (!hit || hit.index !== index || hit.side !== side) return false;
    return start >= hit.from && start < hit.to;
  }
}
