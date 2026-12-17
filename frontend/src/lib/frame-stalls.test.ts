import { describe, expect, it } from "vitest";
import { longFrameReport, stallReport } from "./frame-stalls";

describe("stallReport", () => {
  it("stays quiet while frames keep pace and none waits 50ms", () => {
    expect(stallReport("wheel", [8, 8, 9, 33, 49])).toBeNull();
    expect(stallReport("wheel", [])).toBeNull();
  });

  it("reports a steady rate below 50 frames a second", () => {
    expect(stallReport("wheel", [25, 25, 25])).toBe("after wheel: 3 frames in 75ms, median 25ms, worst 25ms, 0 over 50ms");
  });

  it("names the input, the median, the worst gap and the slow frames", () => {
    expect(stallReport("pointerdown", [16, 16, 60, 250, 16])).toBe(
      "after pointerdown: 5 frames in 358ms, median 16ms, worst 250ms, 2 over 50ms",
    );
  });

  it("splits the wait into input delay, handlers, the first frame and the work of each frame, and says where", () => {
    expect(stallReport("wheel", [300], { delay: 4.2, handlers: 180.6, firstFrame: 300, busy: [3, 9, 4] }, "div.graph")).toBe(
      "after wheel: 1 frames in 300ms, median 300ms, worst 300ms, 1 over 50ms; input delay 4ms, handlers 181ms, first frame 300ms, frame work median 4ms worst 9ms; on div.graph",
    );
  });
});

// 0.15.1: «main thread blocked 600ms; last input none» — and no word of what ran (R-1016).
describe("long animation frames", () => {
  it("names the scripts that took the frame, the longest first", () => {
    const report = longFrameReport({
      duration: 420,
      blockingDuration: 370,
      startTime: 1000,
      renderStart: 1380,
      styleAndLayoutStart: 1395,
      scripts: [
        { invoker: "TimerHandler:setTimeout", invokerType: "user-callback", duration: 60, sourceURL: "http://tauri.localhost/assets/index-a1.js", sourceFunctionName: "", sourceCharPosition: 77, forcedStyleAndLayoutDuration: 0 },
        { invoker: "DIV.onpointermove", invokerType: "event-listener", duration: 300, sourceURL: "http://tauri.localhost/assets/index-a1.js", sourceFunctionName: "q", sourceCharPosition: 12345, forcedStyleAndLayoutDuration: 40 },
      ],
    });
    expect(report).toBe(
      "long frame 420ms (blocking 370ms, render 40ms, style/layout 25ms); scripts: " +
        "300ms event-listener DIV.onpointermove q at index-a1.js:12345, forced layout 40ms; " +
        "60ms user-callback TimerHandler:setTimeout at index-a1.js:77",
    );
  });

  it("says when no script ran: the frame went to style, layout and paint", () => {
    expect(longFrameReport({ duration: 300, blockingDuration: 250, startTime: 0, renderStart: 10, styleAndLayoutStart: 20, scripts: [] })).toBe(
      "long frame 300ms (blocking 250ms, render 290ms, style/layout 280ms); no script",
    );
  });
});
