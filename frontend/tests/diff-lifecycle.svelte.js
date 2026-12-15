import { flushSync, mount, unmount } from "svelte";
import DiffView from "$components/diff/DiffView.svelte";
import { SETTLE_MS } from "$lib/diff-search.svelte";
import { WrapEstimate } from "$lib/diff-wrap";
import { diff } from "$stores/diff.svelte";
import { settings } from "$stores/settings.svelte";
import "../src/app.css";

function patch(rows) {
  const n = rows.at(-1).new;
  return {
    kind: "text", oldTotal: n, newTotal: n, language: null, eol: { old: "lf", new: "lf" },
    hunks: [{ oldStart: 1, newStart: 1, oldLines: n, newLines: n, header: "", rows }],
  };
}

const oldPanes = [];
const counts = WrapEstimate.prototype.counts;
WrapEstimate.prototype.counts = function (rows, width) {
  if (rows.length === 20_000) oldPanes.push(new WeakRef(rows));
  return counts.call(this, rows, width);
};

const target = document.querySelector("main");
diff.layout = "split";
settings.current.diffWholeFile = true;
settings.current.diffWrap = true;
let path = $state("original.txt");
let data = $state.raw(patch(Array.from({ length: 20_000 }, (_, i) => ({
  kind: "context", old: i + 1, new: i + 1, text: "line number " + i,
}))));
const panel = mount(DiffView, { target, props: { get path() { return path; }, get diff() { return data; } } });
flushSync();

window.retained = () => oldPanes.some(ref => ref.deref()) ? 20_000 : 0;
window.replace = () => {
  flushSync(() => settings.current.diffWrap = false);
  flushSync(() => {
    path = "other.txt";
    data = patch([{ kind: "context", old: 1, new: 1, text: "replacement" }]);
  });
};

window.closeDuringFind = async () => {
  const frames = new Set();
  const timers = new Set();
  const { requestAnimationFrame, cancelAnimationFrame, setTimeout, clearTimeout } = window;
  window.requestAnimationFrame = fn => {
    const id = requestAnimationFrame(fn);
    frames.add(id);
    return id;
  };
  window.cancelAnimationFrame = id => {
    frames.delete(id);
    cancelAnimationFrame(id);
  };
  window.setTimeout = (fn, delay, ...args) => {
    const id = setTimeout(fn, delay, ...args);
    if (delay === SETTLE_MS) timers.add(id);
    return id;
  };
  window.clearTimeout = id => {
    timers.delete(id);
    clearTimeout(id);
  };
  flushSync(() => {
    path = "changed.txt";
    data = patch([{ kind: "delete", old: 1, text: "old" }, { kind: "insert", new: 1, text: "new" }]);
  });
  const pending = frames.size;
  flushSync(() => [...target.querySelectorAll("button")].find(b => b.textContent.trim() === "Find").click());
  const box = target.querySelector('input[type="search"]');
  box.value = "new";
  box.dispatchEvent(new Event("input", { bubbles: true }));
  const searches = timers.size;
  await unmount(panel);
  return { pending, searches, frames: frames.size, timers: timers.size };
};
