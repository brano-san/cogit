import { beforeEach, expect, it, vi } from "vitest";

const plugin = vi.hoisted(() => ({ writeText: vi.fn(async (_text: string) => {}) }));
const report = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/plugin-clipboard-manager", () => plugin);
vi.mock("$stores/errors.svelte", () => ({ errors: { report } }));

const { copyText } = await import("./clipboard");

beforeEach(() => vi.clearAllMocks());

// A busy clipboard is common on Windows; the copy failed without a word.
it("reports a clipboard that refuses the text", async () => {
  const busy = new Error("OpenClipboard failed");
  plugin.writeText.mockRejectedValueOnce(busy);
  await copyText("abc", "Could not copy the path");
  expect(report).toHaveBeenCalledWith(busy, "Could not copy the path");
});

it("leaves the clipboard alone when there is nothing to copy", async () => {
  await copyText("");
  expect(plugin.writeText).not.toHaveBeenCalled();
});
