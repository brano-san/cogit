import { render } from "svelte/server";
import { expect, it, vi } from "vitest";
import ConflictView from "../components/diff/ConflictView.svelte";

it.each([false, true])("renders the modify/delete fallback while saving is %s", (saving) => {
  const page = render(ConflictView, {
    props: {
      path: "notes.txt",
      base: "initial",
      ours: "edited",
      theirs: null,
      saving,
      stale: false,
      onclose: vi.fn(),
      onresolve: vi.fn(),
      onresolveText: async () => false,
      onsolver: vi.fn(),
    },
  });
  expect(page.body).toContain("Edit by hand");
  expect(page.body).toContain("Take Theirs (delete)");
  expect(page.body).toContain("edited");
  const buttons = page.body.match(/<button[^>]*>/g) ?? [];
  expect(buttons).toHaveLength(4);
  expect(buttons.every((button) => button.includes("disabled") === saving)).toBe(true);
});
