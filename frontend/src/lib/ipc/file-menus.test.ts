import { expect, it, vi } from "vitest";
import { commands } from "./bindings";
import { saveIndexEditor, writeIndexEditor } from "./file-menus";

it("keeps the four-argument Index Editor helper on its legacy command", async () => {
  const write = vi.spyOn(commands, "writeIndexEditor").mockResolvedValue({ status: "ok", data: null });
  const save = vi.spyOn(commands, "saveIndexEditor").mockResolvedValue({ status: "ok", data: null });
  await writeIndexEditor(1, "file", "draft", null);
  expect(write).toHaveBeenCalledWith(1, "file", "draft", null);
  expect(save).not.toHaveBeenCalled();
  vi.restoreAllMocks();
});

it("sends the open snapshot with a checked save", async () => {
  const save = vi.spyOn(commands, "saveIndexEditor").mockResolvedValue({ status: "ok", data: null });
  const expected = { head: null, index: null, worktree: null, binary: false, indexIdentity: null };
  await saveIndexEditor(1, "file", "draft", null, expected);
  expect(save).toHaveBeenCalledWith(1, "file", "draft", null, expected);
  vi.restoreAllMocks();
});
