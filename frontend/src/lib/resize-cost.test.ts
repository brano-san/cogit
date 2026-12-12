import { afterEach, expect, it, vi } from "vitest";
import { trackColumnResize } from "./file-columns";

afterEach(() => vi.unstubAllGlobals());

it.each(["close", "pointerup", "pointercancel"])("releases column resize listeners on %s", reason => {
  const target = new EventTarget();
  vi.stubGlobal("window", target);
  const add = vi.spyOn(target, "addEventListener");
  const remove = vi.spyOn(target, "removeEventListener");
  const change = vi.fn();
  const save = vi.fn();
  const finish = trackColumnResize(20, 100, change, save);
  const move = Object.assign(new Event("pointermove"), { clientX: 45 });
  target.dispatchEvent(move);
  expect(change).toHaveBeenCalledWith(125);
  if (reason === "close") finish();
  else target.dispatchEvent(new Event(reason));
  expect(add.mock.calls.length - remove.mock.calls.length).toBe(0);
  target.dispatchEvent(move);
  target.dispatchEvent(new Event("pointerup"));
  expect(change).toHaveBeenCalledTimes(1);
  expect(save).toHaveBeenCalledTimes(1);
});
