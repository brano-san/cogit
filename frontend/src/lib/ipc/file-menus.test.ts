import { expect, it, vi } from "vitest";
import { commands } from "./bindings";
import { saveIndexEditor } from "./file-menus";

it("sends the open snapshot with a checked save", async () => {
  const save = vi.spyOn(commands, "saveIndexEditor").mockResolvedValue({ status: "ok", data: null });
  const expected = { head: null, index: null, worktree: null, binary: false, indexIdentity: null };
  await saveIndexEditor(1, "file", "draft", null, expected);
  expect(save).toHaveBeenCalledWith(1, "file", "draft", null, expected);
  vi.restoreAllMocks();
});
