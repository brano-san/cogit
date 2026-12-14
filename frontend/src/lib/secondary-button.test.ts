import { expect, it, vi } from "vitest";

it("releases all secondary menu waits on cancellation without waiting for blur", async () => {
  const page = new EventTarget();
  vi.stubGlobal("window", page);
  try {
    const { secondaryReleased } = await import("./secondary-button");
    const pointer = (kind: string, pointerId: number) =>
      page.dispatchEvent(Object.assign(new Event(kind), { button: 2, pointerId }));
    pointer("pointerdown", 7);
    const ready = vi.fn();
    void secondaryReleased().then(ready);
    void secondaryReleased().then(ready);
    pointer("pointercancel", 8);
    await Promise.resolve();
    expect(ready).not.toHaveBeenCalled();
    pointer("pointercancel", 7);
    void secondaryReleased().then(ready);
    await Promise.resolve();
    expect(ready).toHaveBeenCalledTimes(3);
    pointer("pointerdown", 9);
    void secondaryReleased().then(ready);
    pointer("pointerup", 9);
    await Promise.resolve();
    expect(ready).toHaveBeenCalledTimes(4);
  } finally {
    vi.unstubAllGlobals();
  }
});
