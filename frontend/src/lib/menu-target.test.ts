import { describe, expect, it } from "vitest";
import { MenuTarget } from "./menu-target";

describe("the row a native menu was opened on", () => {
  it("is there when the choice comes back", () => {
    const menu = new MenuTarget<string>();
    expect(menu.ask()("a")).toBe(true);
    expect(menu.value).toBe("a");
  });

  // Right-click A on a slow host, then B: A's menu opened last and Close closed B.
  it("stays the newer row when the older menu is ready last", () => {
    const menu = new MenuTarget<string>();
    const older = menu.ask();
    const newer = menu.ask();
    expect(newer("b")).toBe(true);
    expect(older("a")).toBe(false);
    expect(menu.value).toBe("b");
  });

  it("gives way to a menu asked for in another panel", () => {
    const older = new MenuTarget<string>().ask();
    new MenuTarget<string>().ask();
    expect(older("a")).toBe(false);
  });

  it("is forgotten once the panels show another repository", () => {
    let epoch = 1;
    const menu = new MenuTarget<string>(() => epoch);
    menu.ask()("a");
    const pending = menu.ask();
    epoch = 2;
    expect(menu.value).toBeNull();
    expect(pending("b")).toBe(false);
  });
});
