import { render } from "svelte/server";
import type { ComponentProps } from "svelte";
import { describe, expect, it, vi } from "vitest";
import CommitList from "../components/graph/CommitList.svelte";
import RebaseEditor from "../components/graph/RebaseEditor.svelte";
import CommandPalette from "../components/layout/CommandPalette.svelte";
import FindObject from "../components/layout/FindObject.svelte";
import StateBanner from "../components/layout/StateBanner.svelte";
import StatusBar from "../components/layout/StatusBar.svelte";
import { repository } from "$stores/repository.svelte";

vi.stubGlobal("document", { activeElement: null, body: null });
vi.stubGlobal("HTMLElement", class {});

const noop = () => {};
const tags = (body: string, role: string) => body.match(new RegExp(`<[a-z]+[^>]* role="${role}"[^>]*>`, "g")) ?? [];
const attribute = (tag: string | undefined, name: string) => new RegExp(` ${name}="([^"]*)"`).exec(tag ?? "")?.[1];

/** The field or list names the row its arrows are on, and that row says it is selected. */
function named(body: string, owner: "combobox" | "listbox") {
  const id = attribute(tags(body, owner)[0], "aria-activedescendant");
  const row = tags(body, "option").find((tag) => attribute(tag, "id") === id);
  return id === undefined ? undefined : attribute(row, "aria-selected");
}

describe("lists whose focus stays on one element", () => {
  it("the graph says its Working Tree row is the selected one", () => {
    repository.adopt({
      repo: 1, root: "/r", name: "r", branches: [], tags: [], state: { kind: "clean" }, indexLock: null,
      head: { kind: "branch", name: "main", oid: "a1" },
      status: { staged: 0, unstaged: 1, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
    } as never);
    const { body } = render(CommitList, { props: {} });
    expect(named(body, "listbox")).toBe("true");
    expect(attribute(tags(body, "listbox")[0], "aria-multiselectable")).toBe("true");
    expect(tags(body, "listitem")).toEqual([]);
  });

  it("the command palette is a modal list with its first command announced", () => {
    const { body } = render(CommandPalette, {
      props: {
        commands: [
          { id: "a", title: "Fetch", run: noop },
          { id: "b", title: "Pull", run: noop, unavailable: "No remote", checked: true },
        ],
        recent: [], onrun: noop, onclose: noop,
      },
    });
    expect(attribute(tags(body, "dialog")[0], "aria-modal")).toBe("true");
    expect(named(body, "combobox")).toBe("true");
    const [first, second] = tags(body, "option");
    expect(attribute(first, "aria-disabled")).toBe("false");
    expect(attribute(second, "aria-disabled")).toBe("true");
    expect(attribute(second, "aria-checked")).toBe("true");
    expect(tags(body, "button")).toEqual([]);
    // The live region "No matching command" appears in.
    expect(body).toMatch(/<p[^>]* role="status"[^>]*><\/p>/);
  });

  it("Find Object is a modal field with no list before a search", () => {
    const { body } = render(FindObject, { props: { results: [], onquery: noop, onpick: noop, onclose: noop } });
    expect(attribute(tags(body, "dialog")[0], "aria-modal")).toBe("true");
    expect(attribute(tags(body, "combobox")[0], "aria-expanded")).toBe("false");
    expect(named(body, "combobox")).toBeUndefined();
  });
});

describe("what the window says of its state", () => {
  it("keeps the banner's live region while there is no banner", () => {
    const { body } = render(StateBanner, { props: { banner: null, onaction: noop } });
    expect(tags(body, "status")).toHaveLength(1);
    expect(body).not.toContain("<button");
  });

  it("names the number of problems on the output button", () => {
    const label = (problems: number) =>
      /aria-label="(Show Output[^"]*)"/.exec(render(StatusBar, { props: { activity: { label: "", tone: "idle", busy: false } as never, problems } }).body)?.[1];
    expect([0, 1, 3].map(label)).toEqual(["Show Output", "Show Output, 1 problem", "Show Output, 3 problems"]);
  });

  it("counts one commit as one", () => {
    const props = {
      base: "abc", plan: [{ oid: "a1", action: "pick", message: "fix" }], published: false, busy: false, paused: false,
      onplan: noop, onpaused: noop, onrun: noop, onclose: noop,
    } as unknown as ComponentProps<typeof RebaseEditor>;
    const { body } = render(RebaseEditor, { props });
    expect(body).toContain("Rebase 1 commit onto");
    expect(body).toContain("1 commit will remain");
  });
});
