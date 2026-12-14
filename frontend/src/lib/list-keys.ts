import { nextRow } from "$lib/graph-geometry";
import { ON_MAC, primary } from "$lib/platform";

/** The keyboard of every list panel (11 §10), the graph's `nextRow` included. */
export type ListKey =
  | { kind: "move"; to: number; extend: boolean }
  | { kind: "fold"; open: boolean }
  | { kind: "activate" };

export interface ListPress {
  key: string;
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
}

export function pressOf(event: KeyboardEvent, onMac: boolean): ListPress {
  return { key: event.key, ctrl: primary(event, onMac), shift: event.shiftKey, alt: event.altKey };
}

export function listKey(press: ListPress, at: number | null, count: number, page: number): ListKey | null {
  if (press.ctrl || press.alt) return null;
  if (press.key === "ArrowLeft" || press.key === "ArrowRight") {
    return { kind: "fold", open: press.key === "ArrowRight" };
  }
  if (press.key === "Enter") return at === null ? null : { kind: "activate" };
  const to = nextRow(at, press.key, count, page);
  return to === null ? null : { kind: "move", to, extend: press.shift };
}

/** A key that types into the list's search: one printable character. Space is left to the
    row (Files ticks with it). */
export function typedChar(press: ListPress): string | null {
  if (press.ctrl || press.alt || press.key.length !== 1 || press.key === " ") return null;
  return press.key;
}

/** Letters typed in a run make one prefix; a pause starts a new one. */
export class TypeAhead {
  #text = "";
  #last = -Infinity;

  constructor(private readonly pause = 800) {}

  type(char: string, now: number): string {
    this.#text = now - this.#last > this.pause ? char : this.#text + char;
    this.#last = now;
    return this.#text;
  }
}

/** The row a typed prefix lands on. A longer prefix keeps the current row while it still
    matches; a single letter moves on to the next match, round the end. */
export function findTyped(labels: readonly string[], at: number | null, text: string): number | null {
  return findTypedIndex(labels.length, at, text, i => labels[i]);
}

export function findTypedIndex(count: number, at: number | null, text: string, label: (i: number) => string | undefined): number | null {
  const wanted = text.toLowerCase();
  const first = at === null ? 0 : at + (text.length === 1 ? 1 : 0);
  for (let step = 0; step < count; step++) {
    const index = (((first + step) % count) + count) % count;
    if (label(index)?.toLowerCase().startsWith(wanted)) return index;
  }
  return null;
}

/** Rows that fit in `element` less one, so a page keeps one row of context. */
export function pageRows(element: Element | null | undefined, rowHeight: number): number {
  const height = element?.clientHeight ?? 0;
  return Math.max(Math.floor(height / Math.max(rowHeight, 1)) - 1, 1);
}

export function revealInList(list: Pick<HTMLElement, "scrollTop" | "clientHeight">, top: number, height: number, variable: boolean): number {
  const shown = list.scrollTop;
  const viewport = list.clientHeight;
  if (top < shown || (variable && height > viewport)) list.scrollTop = top;
  else if (top + height > shown + viewport) list.scrollTop = top + height - viewport;
  return list.scrollTop;
}

/** For a list whose rows are focusable elements marked `data-key-row`, their text in
    `data-key-label`: the arrows and typing move the focus, each row keeps its own Enter.
    Returns the row it moved to. */
export function moveFocus(container: HTMLElement, event: KeyboardEvent, typing: TypeAhead): HTMLElement | null {
  const target = event.target;
  if (target instanceof HTMLTextAreaElement || (target instanceof HTMLInputElement && target.type !== "checkbox")) {
    return null;
  }
  const rows = [...container.querySelectorAll<HTMLElement>("[data-key-row]")];
  const found = rows.findIndex((row) => row.contains(document.activeElement));
  const at = found === -1 ? null : found;
  const press = pressOf(event, ON_MAC);
  const char = typedChar(press);
  let to: number | null = null;
  if (char !== null) {
    const labels = rows.map((row) => row.dataset.keyLabel ?? row.textContent ?? "");
    to = findTyped(labels, at, typing.type(char, event.timeStamp));
  } else {
    const action = listKey(press, at, rows.length, pageRows(container, rows[0]?.offsetHeight ?? 22));
    if (action?.kind === "move") to = action.to;
  }
  const row = to === null ? undefined : rows[to];
  if (!row) return null;
  event.preventDefault();
  row.focus();
  return row;
}

export function moveSelection(event: Event, current: number | null, target: number, select: (row: number) => void) {
  event.preventDefault();
  if (target !== current) select(target);
}

export function focusListRows(element: HTMLElement) {
  const typing = new TypeAhead();
  const move = (event: KeyboardEvent) => moveFocus(element, event, typing);
  element.addEventListener("keydown", move);
  return { destroy: () => element.removeEventListener("keydown", move) };
}

export function groupKey(press: ListPress, open: boolean): boolean {
  const action = listKey(press, 0, 1, 1);
  return action?.kind === "activate" || (action?.kind === "fold" && action.open !== open)
    || (!press.ctrl && !press.alt && press.key === " ");
}

export async function moveVirtualFocus(
  container: HTMLElement, event: KeyboardEvent, count: number, rowHeight: number,
  reveal: (row: number) => Promise<void>,
): Promise<void> {
  const target = event.target;
  if (event.defaultPrevented || !(target instanceof HTMLElement)) return;
  const row = target.closest<HTMLElement>("[data-key-index]");
  if (!row) return;
  const action = listKey(pressOf(event, ON_MAC), Number(row.dataset.keyIndex), count, pageRows(container, rowHeight));
  if (action?.kind !== "move") return;
  event.preventDefault();
  const control = target.matches('input[type="checkbox"]') ? 'input[type="checkbox"]:enabled' : 'button:enabled';
  await reveal(action.to);
  const next = container.querySelector<HTMLElement>(`[data-key-index="${action.to}"]`);
  const focus = next?.matches(control) ? next : next?.querySelector<HTMLElement>(control);
  focus?.focus({ preventScroll: true });
}
