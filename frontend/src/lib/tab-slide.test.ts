import { expect, it } from "vitest";
import { TAB_SLIDE_MS, tabSlide } from "./tab-slide";

const css = (t: number) => tabSlide(180, false).css(t);

it("grows from nothing to the tab's own width, so the tabs beside it slide", () => {
  expect(css(0)).toContain("width: 0px");
  expect(css(0.5)).toContain("width: 90px");
  expect(css(1)).toContain("width: 180px");
  expect(tabSlide(180, false).duration).toBe(TAB_SLIDE_MS);
});

it("takes no time when the system asks for reduced motion", () => {
  expect(tabSlide(180, true).duration).toBe(0);
});
