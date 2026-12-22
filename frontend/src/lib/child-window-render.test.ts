import { render } from "svelte/server";
import { expect, it, vi } from "vitest";
import BlameWindow from "../BlameWindow.svelte";
import { notices } from "$stores/notices.svelte";

vi.stubGlobal("window", { location: { search: "?repo=1&path=a.txt&rev=HEAD" } });

// A line menu that could not read the repository's commands lost them without a word: the
// Blame and Solver windows had no notification queue on screen.
it("a child window shows its notices", () => {
  notices.report(new Error("unreadable"), "Could not read the repository commands");
  expect(render(BlameWindow).body).toContain("Could not read the repository commands");
  notices.dismissAll();
});
