import { describe, expect, it } from "vitest";
import { focusPanel, panelOf, settle, step } from "./panel-focus";
import { PANELS, type PanelId } from "./perspectives";

const all = () => true;
const only = (...shown: PanelId[]) => (panel: PanelId) => shown.includes(panel);

describe("step", () => {
  it("walks the panels in their laid-out order", () => {
    expect(step("repositories", all, 1)).toBe(PANELS[1]);
  });

  it("wraps round at the end", () => {
    const last = PANELS[PANELS.length - 1] as PanelId;
    expect(step(last, all, 1)).toBe(PANELS[0]);
  });

  it("wraps round backwards", () => {
    expect(step(PANELS[0] as PanelId, all, -1)).toBe(PANELS[PANELS.length - 1]);
  });

  it("skips hidden panels rather than focusing nothing", () => {
    expect(step("repositories", only("repositories", "diff"), 1)).toBe("diff");
    expect(step("diff", only("repositories", "diff"), 1)).toBe("repositories");
  });

  it("stays put when it is the only panel left", () => {
    expect(step("graph", only("graph"), 1)).toBe("graph");
    expect(step("graph", only("graph"), -1)).toBe("graph");
  });

  it("lands on the first visible panel when the current one is hidden", () => {
    expect(step("commit", only("files", "diff"), 1)).toBe("files");
  });

  it("does not move when every panel is hidden", () => {
    expect(step("graph", () => false, 1)).toBe("graph");
  });
});

describe("settle", () => {
  it("leaves a visible panel alone", () => {
    expect(settle("files", all)).toBe("files");
  });

  it("moves off a panel that has just been hidden", () => {
    expect(settle("commit", only("graph", "diff"))).toBe("graph");
  });

  it("keeps the current panel when there is nowhere to go", () => {
    expect(settle("commit", () => false)).toBe("commit");
  });
});

describe("panelOf", () => {
  const inside = (dataset: Record<string, string>) => ({ closest: () => ({ dataset }) }) as unknown as EventTarget;

  it("names the panel around an element", () => {
    expect(panelOf(inside({ panel: "files" }))).toBe("files");
  });

  it("is nothing for a toolbar button, a dialog or the window", () => {
    expect(panelOf({ closest: () => null } as unknown as EventTarget)).toBeNull();
    expect(panelOf(inside({}))).toBeNull();
    expect(panelOf({} as EventTarget)).toBeNull();
    expect(panelOf(null)).toBeNull();
  });
});

describe("focusPanel", () => {
  /** A region that answers each selector containing a key of `parts`. */
  function region(parts: Record<string, { shown?: boolean }>) {
    const focused: string[] = [];
    const element = (name: string, shown = true) => ({ checkVisibility: () => shown, focus: () => focused.push(name) });
    return {
      focused,
      element: {
        tabIndex: 0,
        focus: () => focused.push("region"),
        querySelectorAll: (selector: string) =>
          Object.entries(parts).filter(([part]) => selector.includes(part)).map(([part, { shown }]) => element(part, shown)),
      } as unknown as HTMLElement,
    };
  }

  it("prefers the selected row to the first one", () => {
    const files = region({ "aria-selected": {}, '.key-list [tabindex="0"]': {} });
    focusPanel(files.element);
    expect(files.focused).toEqual(["aria-selected"]);
  });

  it("passes over a row that is folded away", () => {
    const refs = region({ "aria-selected": { shown: false }, '.key-list [tabindex="0"]': {} });
    focusPanel(refs.element);
    expect(refs.focused).toEqual(['.key-list [tabindex="0"]']);
  });

  it("takes the keyboard itself when nothing inside does", () => {
    const empty = region({});
    focusPanel(empty.element);
    expect(empty.focused).toEqual(["region"]);
    expect(empty.element.tabIndex).toBe(-1);
  });
});
