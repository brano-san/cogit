import { describe, expect, it, vi } from "vitest";
import { moveSelection } from "$lib/list-keys";
import type { FileRevision } from "$lib/ipc/investigate";
import { flatten, logAuthors, itemFor, makeSection, navigationTarget, neighbour } from "./navigation";

function rev(oid: string, path: string, parents: string[] = []): FileRevision {
  return {
    oid,
    parents,
    summary: oid,
    author: "A",
    email: "a@x",
    timestamp: 0,
    path,
    previousPath: null,
    change: "modified",
  };
}

const sections = [
  makeSection("tale.txt", null, [rev("c3", "tale.txt", ["c2"]), rev("c2", "story.txt", ["c1"])], true),
  makeSection("donor.txt", "d9", [rev("d1", "donor.txt")], false),
];

describe("Navigation log", () => {
  it("heads each file's log with a header node, the working tree first when asked", () => {
    expect(flatten(sections).map((item) => item.kind)).toEqual([
      "header",
      "workingTree",
      "commit",
      "commit",
      "header",
      "commit",
    ]);
  });

  it("finds the row for a file at a version, or the working tree", () => {
    const items = flatten(sections);
    expect(itemFor(items, "tale.txt", null)).toBe(1);
    expect(itemFor(items, "story.txt", "c2")).toBe(3);
    expect(itemFor(items, "donor.txt", "d1")).toBe(5);
    expect(itemFor(items, "donor.txt", "nope")).toBe(-1);
  });

  it("falls back to the commit when the name differs, as after a rename", () => {
    expect(itemFor(flatten(sections), "tale.txt", "c2")).toBe(3);
  });

  it("steps to a newer or older row without leaving the section", () => {
    const items = flatten(sections);
    expect(neighbour(items, 2, 1)).toBe(3);
    expect(neighbour(items, 3, 1)).toBeNull();
    expect(neighbour(items, 2, -1)).toBe(1);
    expect(neighbour(items, 5, -1)).toBeNull();
  });
});

it("moves to the ends and across pages without selecting section headers", () => {
  const items = flatten(sections);
  const target = (key: string, from: number) => navigationTarget(items, from, { key, ctrl: false, alt: false, shift: false }, 2);
  expect(target("Home", 3)).toBe(1);
  expect(target("End", 1)).toBe(5);
  expect(target("PageDown", 2)).toBe(5);
  expect(target("PageUp", 5)).toBe(3);
  expect(target("ArrowUp", 5)).toBe(3);
});

it("keeps the selected line and consumes navigation at either end of the history", () => {
  const items = flatten(sections);
  const selectItem = vi.fn();
  for (const [key, current] of [["ArrowUp", 1], ["Home", 1], ["End", 5], ["ArrowDown", 5]] as const) {
    const target = navigationTarget(items, current, { key, ctrl: false, alt: false, shift: false }, 2);
    expect(target).toBe(current);
    const event = new Event("keydown", { cancelable: true });
    moveSelection(event, current, target!, selectItem);
    expect(event.defaultPrevented).toBe(true);
  }
  expect(selectItem).not.toHaveBeenCalled();
});


it("limits the author window before flattening even across section boundaries", () => {
  const first = Array.from({ length: 100 }, (_, i) => rev(String(i), "a"));
  let reads = 0;
  const more = new Proxy(Array.from({ length: 49900 }, (_, i) => rev(String(i), "b")), {
    get(target, key, receiver) {
      if (/^\d+$/.test(String(key))) reads++;
      return Reflect.get(target, key, receiver);
    },
  });
  const authors = logAuthors([{ rows: first }, { rows: more }]);
  expect(authors).toHaveLength(200);
  expect(reads).toBe(100);
});
