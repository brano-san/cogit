import { expect, it, vi } from "vitest";
import { requestDiffView } from "./DeferredDiff.svelte";

it("retries a failed stylesheet before resolving a shared editor import", async () => {
  const href = "https://cogit.test/assets/DiffView-123.css";
  const replacement = { href, onload: () => {} };
  const replaceWith = vi.fn(() => queueMicrotask(() => replacement.onload()));
  const link = { href, sheet: { cssRules: [] }, cloneNode: () => replacement, replaceWith };
  vi.stubGlobal("document", { querySelectorAll: () => [link] });
  const view = () => {};
  try {
    vi.doMock("./DiffView.svelte", () => ({
      get default() { throw new Error(`Unable to preload CSS for ${href}`); },
    }));
    await expect(requestDiffView()).rejects.toThrow(href);
    vi.doMock("./DiffView.svelte", () => ({ default: view }));
    const retry = requestDiffView();
    expect(requestDiffView()).toBe(retry);
    await expect(retry).resolves.toBe(view);
    expect(replaceWith).toHaveBeenCalledExactlyOnceWith(replacement);
    expect(requestDiffView()).toBe(view);
  } finally {
    vi.doUnmock("./DiffView.svelte");
    vi.unstubAllGlobals();
  }
});
