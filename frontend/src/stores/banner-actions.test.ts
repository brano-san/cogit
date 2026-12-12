import { expect, it, vi } from "vitest";
import { BannerActionGuard } from "./banner-actions.svelte";
import { diffEdit } from "./diff-edit.svelte";

const { read, save } = vi.hoisted(() => ({ read: vi.fn(), save: vi.fn() }));
vi.mock("$lib/ipc/editable", () => ({ readEditable: read, saveEditable: save }));

it("guards banner actions until refresh completes and allows retry after failure", async () => {
  const guard = new BannerActionGuard();
  const work = vi.fn(async () => { throw new Error("failed"); });
  const first = guard.run(work);
  expect(guard.busy).toBe(true);
  await guard.run(work);
  await expect(first).rejects.toThrow("failed");
  expect(work).toHaveBeenCalledOnce();
  expect(guard.busy).toBe(false);
  await guard.run(async () => {});
});

it("shows a failed Reload and preserves the edited file through a retry", async () => {
  const file = { kind: "text", base: "", text: "original", stamp: "1" };
  read.mockResolvedValueOnce(file).mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({ ...file, text: "disk" });
  await diffEdit.start(5, { kind: "workTreeVsIndex" }, "README.md");
  diffEdit.changedOnDisk = true;
  diffEdit.dirty = true;
  await Promise.all([diffEdit.reload(), diffEdit.reload()]);
  expect(diffEdit.error).toBe("offline");
  expect(diffEdit.dirty).toBe(true);
  expect(diffEdit.opened?.text).toBe("original");
  await diffEdit.reload();
  expect(diffEdit.error).toBeNull();
  expect(diffEdit.opened?.text).toBe("disk");
  expect(diffEdit.changedOnDisk).toBe(false);
});

it("ignores an earlier read of the same relative path in a different repository", async () => {
  const file = { kind: "text", base: "", text: "new", stamp: "1" };
  let finish!: (value: object) => void;
  read.mockReturnValueOnce(new Promise(resolve => (finish = resolve))).mockResolvedValueOnce(file);
  const old = diffEdit.start(6, { kind: "workTreeVsIndex" }, "README.md");
  await diffEdit.start(7, { kind: "workTreeVsIndex" }, "README.md");
  finish({ ...file, text: "old" });
  await old;
  expect(diffEdit.opened).toMatchObject({ repo: 7, text: "new" });
});

it("does not restore the previous repository after a late Keep Mine", async () => {
  let finish!: (value: object) => void;
  save.mockReturnValueOnce(new Promise(resolve => (finish = resolve)));
  read.mockResolvedValue({ kind: "text", base: "", text: "new", stamp: "1" });
  await diffEdit.start(8, { kind: "workTreeVsIndex" }, "README.md");
  const old = diffEdit.save("mine", true);
  await diffEdit.start(9, { kind: "workTreeVsIndex" }, "README.md");
  diffEdit.dirty = true;
  finish({ kind: "saved", stamp: "2" });
  await old;
  expect(diffEdit.opened).toMatchObject({ repo: 9, text: "new" });
  expect(diffEdit.dirty).toBe(true);
});
