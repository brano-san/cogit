import { expect, it } from "vitest";
import { meantToCopy } from "./copy-click";

const inside = (tag: string | null) =>
  ({ closest: (wanted: string) => (tag && wanted.split(", ").includes(tag) ? {} : null) }) as unknown as EventTarget;

it("copies on a plain click, not after selecting text and not on a link inside", () => {
  expect(meantToCopy(inside(null), "")).toBe(true);
  expect(meantToCopy(null, "")).toBe(true);
  expect(meantToCopy(inside(null), "4f0c")).toBe(false);
  expect(meantToCopy(inside("a"), "")).toBe(false);
});
