import { describe, expect, it, vi } from "vitest";
import { TypeAhead, focusListRows, groupKey, findTyped, listKey, moveSelection, moveVirtualFocus, pageRows, pressOf, typedChar } from "./list-keys";

const press = (key: string, mods: { ctrl?: boolean; shift?: boolean; alt?: boolean } = {}) => ({
  key,
  ctrl: mods.ctrl ?? false,
  shift: mods.shift ?? false,
  alt: mods.alt ?? false,
});

// 11 §10: one keyboard for every list panel. Branches had no keys at all and Files only
// Space; a click on a row and then ↓ left the selection where it was.
describe("listKey", () => {
  it("moves one row with the arrows, from nothing to the first", () => {
    expect(listKey(press("ArrowDown"), 2, 10, 5)).toEqual({ kind: "move", to: 3, extend: false });
    expect(listKey(press("ArrowUp"), 2, 10, 5)).toEqual({ kind: "move", to: 1, extend: false });
    expect(listKey(press("ArrowDown"), null, 10, 5)).toEqual({ kind: "move", to: 0, extend: false });
  });

  it("goes to the ends and a page at a time", () => {
    expect(listKey(press("Home"), 4, 10, 5)).toMatchObject({ to: 0 });
    expect(listKey(press("End"), 4, 10, 5)).toMatchObject({ to: 9 });
    expect(listKey(press("PageDown"), 4, 10, 3)).toMatchObject({ to: 7 });
    expect(listKey(press("PageUp"), 4, 10, 3)).toMatchObject({ to: 1 });
  });

  it("extends with Shift", () => {
    expect(listKey(press("ArrowDown", { shift: true }), 2, 10, 5)).toEqual({ kind: "move", to: 3, extend: true });
  });

  it("folds and unfolds with the side arrows, and runs the row with Enter", () => {
    expect(listKey(press("ArrowLeft"), 1, 10, 5)).toEqual({ kind: "fold", open: false });
    expect(listKey(press("ArrowRight"), 1, 10, 5)).toEqual({ kind: "fold", open: true });
    expect(listKey(press("Enter"), 1, 10, 5)).toEqual({ kind: "activate" });
    expect(listKey(press("Enter"), null, 10, 5)).toBeNull();
  });

  it("leaves Ctrl and Alt chords to their owners, and an empty list alone", () => {
    expect(listKey(press("ArrowDown", { ctrl: true }), 1, 10, 5)).toBeNull();
    expect(listKey(press("ArrowDown", { alt: true }), 1, 10, 5)).toBeNull();
    expect(listKey(press("ArrowDown"), null, 0, 5)).toBeNull();
    expect(listKey(press("a"), 1, 10, 5)).toBeNull();
  });
});

describe("pressOf", () => {
  const event = (mods: { ctrlKey?: boolean; metaKey?: boolean }) =>
    ({ key: "ArrowDown", ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods }) as KeyboardEvent;

  it("reads Ctrl as the chord off a Mac and Cmd on one, never the other key", () => {
    expect(pressOf(event({ ctrlKey: true }), false).ctrl).toBe(true);
    expect(pressOf(event({ metaKey: true }), false).ctrl).toBe(false);
    expect(pressOf(event({ metaKey: true }), true).ctrl).toBe(true);
    expect(pressOf(event({ ctrlKey: true }), true).ctrl).toBe(false);
  });
});

describe("typing to find a row", () => {
  const labels = ["main", "master", "feature", "Merge-fix"];

  it("finds the first row starting with what was typed, ignoring case", () => {
    expect(findTyped(labels, null, "fe")).toBe(2);
    expect(findTyped(labels, null, "mer")).toBe(3);
  });

  it("keeps the current row while it still matches a longer prefix", () => {
    expect(findTyped(labels, 1, "ma")).toBe(1);
  });

  it("steps through the rows a repeated first letter matches, round the end", () => {
    expect(findTyped(labels, 0, "m")).toBe(1);
    expect(findTyped(labels, 3, "m")).toBe(0);
  });

  it("finds nothing when nothing matches", () => {
    expect(findTyped(labels, 0, "zz")).toBeNull();
  });

  it("gathers the letters typed in a run and starts again after a pause", () => {
    const typing = new TypeAhead(800);
    expect(typing.type("m", 0)).toBe("m");
    expect(typing.type("a", 300)).toBe("ma");
    expect(typing.type("f", 2000)).toBe("f");
  });

  it("takes a printable character alone, never Space or a chord", () => {
    expect(typedChar(press("m"))).toBe("m");
    expect(typedChar(press("M", { shift: true }))).toBe("M");
    expect(typedChar(press(" "))).toBeNull();
    expect(typedChar(press("m", { ctrl: true }))).toBeNull();
    expect(typedChar(press("ArrowDown"))).toBeNull();
  });
});

it("folds repository groups once in the requested direction", () => {
  expect(groupKey(press("ArrowLeft"), true)).toBe(true);
  expect(groupKey(press("ArrowLeft"), false)).toBe(false);
  expect(groupKey(press("ArrowRight"), false)).toBe(true);
  expect(groupKey(press("ArrowRight"), true)).toBe(false);
  expect(groupKey(press(" "), false)).toBe(true);
  expect(groupKey(press("ArrowRight", { alt: true }), false)).toBe(false);
});

it.each([62, 42])("pages changed files by the scrolling panel height (%i px) and leaves activation to the buttons", (height) => {
  const page = { activeElement: null as object | null };
  vi.stubGlobal("document", page);
  vi.stubGlobal("HTMLInputElement", class {});
  vi.stubGlobal("HTMLTextAreaElement", class {});
  const rows = ["alpha", "beta", "gamma", "delta"].map((label) => ({
    dataset: { keyLabel: label }, offsetHeight: 20,
    contains(element: object) { return element === this; },
    focus() { page.activeElement = this; },
  }));
  const content = { clientHeight: rows.length * 20, querySelectorAll: () => rows };
  const list = Object.assign(new EventTarget(), { clientHeight: height, querySelectorAll: content.querySelectorAll });
  const action = focusListRows(list as unknown as HTMLElement);
  const key = (key: string) => list.dispatchEvent(Object.assign(new Event("keydown", { cancelable: true }), { key }));
  try {
    rows[0]!.focus();
    expect(key("PageDown")).toBe(false);
    expect(page.activeElement).toBe(rows[height === 62 ? 2 : 1]);
    key("PageUp");
    expect(page.activeElement).toBe(rows[0]);
    key("End");
    expect(page.activeElement).toBe(rows[3]);
    key("b");
    expect(page.activeElement).toBe(rows[1]);
    expect(key("Enter")).toBe(true);
    expect(key(" ")).toBe(true);
  } finally {
    action.destroy();
    vi.unstubAllGlobals();
  }
});

it("pages through candidates and activates the chosen origin", () => {
  const page = pageRows({ clientHeight: 125 } as HTMLElement, 25);
  expect(listKey(press("PageDown"), 1, 15, page)).toMatchObject({ kind: "move", to: 5 });
  expect(listKey(press("End"), 5, 15, page)).toMatchObject({ kind: "move", to: 14 });
  expect(listKey(press("Home"), 14, 15, page)).toMatchObject({ kind: "move", to: 0 });
  expect(listKey(press("Enter"), 0, 15, page)).toEqual({ kind: "activate" });
});

it("renders an offscreen virtual row before focusing its matching control", async () => {
  class Row {
    dataset = { keyIndex: "2" };
    closest() { return this; }
    matches() { return true; }
  }
  vi.stubGlobal("HTMLElement", Row);
  const focus = vi.fn();
  let shown = 2;
  const list = { clientHeight: 100, querySelector: (selector: string) => {
    expect(selector).toBe('[data-key-index="499"]');
    expect(shown).toBe(499);
    return { matches: () => false, querySelector: (control: string) => {
      expect(control).toBe('input[type="checkbox"]:enabled');
      return { focus };
    } };
  } };
  try {
    const event = { target: new Row(), key: "End", preventDefault: vi.fn() };
    await moveVirtualFocus(list as unknown as HTMLElement, event as unknown as KeyboardEvent, 500, 20, async at => { shown = at; });
    expect(event.preventDefault).toHaveBeenCalledOnce();
    expect(focus).toHaveBeenCalledWith({ preventScroll: true });
  } finally { vi.unstubAllGlobals(); }
});

it("keeps the active blame search when moving against a list edge", () => {
  const selectLine = vi.fn();
  for (const [key, current] of [["ArrowUp", 0], ["End", 2], ["ArrowDown", 1]] as const) {
    const action = listKey(press(key), current, 3, 2);
    expect(action?.kind).toBe("move");
    if (action?.kind !== "move") throw Error("Expected a row movement");
    const event = new Event("keydown", { cancelable: true });
    moveSelection(event, current, action.to, selectLine);
    expect(event.defaultPrevented).toBe(true);
  }
  expect(selectLine.mock.calls).toEqual([[2]]);
});
