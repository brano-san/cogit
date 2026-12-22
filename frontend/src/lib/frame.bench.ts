import { afterAll, it, vi } from "vitest";
import { paintGraph, type GraphScene } from "./graph-draw";
import { branchTips } from "./graph-modes";

vi.stubGlobal("Path2D", class {
  moveTo() {}
  lineTo() {}
  bezierCurveTo() {}
});
afterAll(() => vi.unstubAllGlobals());
const noop = () => {};
const context = new Proxy({}, { get: () => noop }) as CanvasRenderingContext2D;
const settings = { time: 500, iterations: 20 };
it("frame", async ({ bench }) => {
  for (const size of [50000, 310000]) {
    const width = size === 50000 ? 6 : 16;
    const scene: GraphScene = {
      rows: Array.from({ length: 200 }, (_, i) => ({
        listRow: size - 200 + i,
        layout: {
          row: size - 200 + i, lane: i % width, color: 0, kind: "normal", primary: false, width, links: [],
          segments: Array.from({ length: width }, (_, lane) => ({
            from: lane, to: lane, span: "through", color: lane, arrow: false, primary: lane === 0,
          })),
        },
      })),
      height: 1000, scrollTop: 0, headRow: null, headLane: null, headerRow: 0, headerLane: null,
      workingTree: null, workingTreeLayout: null, selectedRows: [size-1], hoverRow: null, focusLane: null,
      clipX: Infinity, stripes: true, coloring: "branch",
    };
    let step = 0;
    await bench("paint 200 of " + size, () => {
      scene.scrollTop = (size - 200) * 24 + (++step % 24);
      paintGraph(context, scene, name => name);
    }).run(settings);
  }
  const branches = Array.from({ length: 500 }, (_, i) => ({ kind: "local" as const, oid: String(i), name: "feature/" + i }));
  await bench("color 500", () => { branchTips(branches, ["origin"]); }).run(settings);
});
