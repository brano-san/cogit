import { beforeEach, expect, it, vi } from "vitest";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));

const { patches } = await import("./patches.svelte");

beforeEach(() => {
  patches.close();
  patches.applying = true;
});

// A patch pasted from the clipboard was gone with the dialog when it did not apply.
it("stays open with the patch when git refuses it", async () => {
  await patches.apply(async () => false);
  expect(patches).toMatchObject({ applying: true, busy: false });
});

it("closes once git has taken the patch", async () => {
  const applying = patches.apply(async () => true);
  expect(patches).toMatchObject({ applying: true, busy: true });
  await applying;
  expect(patches).toMatchObject({ applying: false, busy: false });
});

it("leaves the dialog of the next repository alone", async () => {
  let finish = (_: boolean) => {};
  const applying = patches.apply(() => new Promise((resolve) => (finish = resolve)));
  patches.close();
  patches.applying = true;
  finish(true);
  await applying;
  expect(patches.applying).toBe(true);
});
