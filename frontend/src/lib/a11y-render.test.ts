import { render } from "svelte/server";
import { describe, expect, it, vi } from "vitest";
import CommitList from "../components/graph/CommitList.svelte";
import { repository } from "$stores/repository.svelte";

vi.stubGlobal("document", { activeElement: null, body: null });
vi.stubGlobal("HTMLElement", class {});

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
});
