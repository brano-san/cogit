export const STALL_MS = 50;
export const SLOW_MEDIAN_MS = 20;
export const SAMPLE_MS = 1000;
export const QUIET_MS = 2000;
export const WATCHDOG_MS = 500;
export const BLOCKED_MS = 250;

export interface Breakdown {
  delay: number;
  handlers: number;
  firstFrame: number;
  busy: number[];
}

export function stallReport(cause: string, gaps: number[], breakdown?: Breakdown, where = ""): string | null {
  const worst = Math.max(...gaps);
  if (gaps.length === 0) return null;
  const median = [...gaps].sort((a, b) => a - b)[Math.floor(gaps.length / 2)] ?? 0;
  if (worst < STALL_MS && median < SLOW_MEDIAN_MS) return null;
  const slow = gaps.filter((gap) => gap >= 50).length;
  const total = Math.round(gaps.reduce((a, b) => a + b, 0));
  let report = `after ${cause}: ${gaps.length} frames in ${total}ms, median ${Math.round(median)}ms, worst ${Math.round(worst)}ms, ${slow} over 50ms`;
  if (breakdown) {
    report += `; input delay ${Math.round(breakdown.delay)}ms, handlers ${Math.round(breakdown.handlers)}ms, first frame ${Math.round(breakdown.firstFrame)}ms`;
    if (breakdown.busy.length > 0) {
      const busy = [...breakdown.busy].sort((a, b) => a - b);
      report += `, frame work median ${Math.round(busy[Math.floor(busy.length / 2)] ?? 0)}ms worst ${Math.round(Math.max(...busy))}ms`;
    }
  }
  if (where) report += `; on ${where}`;
  return report;
}

/** The fields of a `long-animation-frame` entry the report reads (Chromium, so WebView2). */
export interface LongFrame {
  duration: number;
  blockingDuration: number;
  startTime: number;
  renderStart: number;
  styleAndLayoutStart: number;
  scripts: readonly {
    invoker: string;
    invokerType: string;
    duration: number;
    sourceURL: string;
    sourceFunctionName: string;
    sourceCharPosition: number;
    forcedStyleAndLayoutDuration: number;
  }[];
}

/** What ran in a frame that held the main thread: the watchdog only knows that it was held. */
export function longFrameReport(frame: LongFrame): string {
  const end = frame.startTime + frame.duration;
  const after = (at: number) => (at > 0 ? Math.round(end - at) : 0);
  let report =
    `long frame ${Math.round(frame.duration)}ms (blocking ${Math.round(frame.blockingDuration)}ms, ` +
    `render ${after(frame.renderStart)}ms, style/layout ${after(frame.styleAndLayoutStart)}ms)`;
  if (frame.scripts.length === 0) return `${report}; no script`;
  const scripts = [...frame.scripts].sort((a, b) => b.duration - a.duration).slice(0, 3);
  report += "; scripts: ";
  report += scripts
    .map((script) => {
      const file = script.sourceURL.split("/").pop() ?? "";
      const where = file ? ` at ${file}:${script.sourceCharPosition}` : "";
      const name = script.sourceFunctionName ? ` ${script.sourceFunctionName}` : "";
      const forced = script.forcedStyleAndLayoutDuration >= 1 ? `, forced layout ${Math.round(script.forcedStyleAndLayoutDuration)}ms` : "";
      return `${Math.round(script.duration)}ms ${script.invokerType} ${script.invoker}${name}${where}${forced}`;
    })
    .join("; ");
  return report;
}

export function describeTarget(target: EventTarget | null): string {
  const parts: string[] = [];
  let el = target instanceof Element ? target : null;
  while (el && parts.length < 4 && el !== document.body) {
    const cls = typeof el.className === "string" ? el.className.trim().split(/\s+/).find((name) => !name.startsWith("svelte-")) : "";
    parts.push(el.id ? `${el.localName}#${el.id}` : cls ? `${el.localName}.${cls}` : el.localName);
    el = el.parentElement;
  }
  return parts.reverse().join(" > ");
}

export function watchFrameStalls(target: Window, log: (message: string) => void): () => void {
  let sampling = false;
  let lastLog = -Infinity;
  let lastType = "";
  let lastTarget: EventTarget | null = null;
  const lastInput = () => (lastType ? `${lastType} on ${lastType === "resize" ? "window" : describeTarget(lastTarget)}` : "none");

  let hiddenAt = -Infinity;
  const onvisibility = () => {
    if (document.hidden) hiddenAt = performance.now();
  };
  document.addEventListener("visibilitychange", onvisibility);

  const sample = (event: Event) => {
    lastType = event.type;
    lastTarget = event.target;
    if (sampling || performance.now() - lastLog < QUIET_MS) return;
    if (event.type === "pointermove" && (event as PointerEvent).buttons === 0) return;
    sampling = true;
    const where = event.type === "resize" ? "window" : describeTarget(event.target);
    const started = performance.now();
    const breakdown: Breakdown = { delay: Math.max(0, started - event.timeStamp), handlers: 0, firstFrame: 0, busy: [] };
    const channel = new MessageChannel();
    let frameStart = 0;
    channel.port1.onmessage = () => {
      breakdown.busy.push(performance.now() - frameStart);
    };
    setTimeout(() => {
      breakdown.handlers = performance.now() - started;
    }, 0);
    const gaps: number[] = [];
    let previous = started;
    const frame = (now: number) => {
      if (gaps.length === 0) breakdown.firstFrame = now - started;
      gaps.push(now - previous);
      previous = now;
      frameStart = now;
      channel.port2.postMessage(0);
      if (now - started < SAMPLE_MS) {
        target.requestAnimationFrame(frame);
        return;
      }
      sampling = false;
      channel.port1.close();
      const nodes = document.getElementsByTagName("*").length;
      const report = stallReport(event.type, gaps, breakdown, `${where} (${nodes} DOM nodes)`);
      // Hidden at the end too: a minimize hides the window before the resize it causes.
      if (report && hiddenAt < started && !document.hidden) {
        lastLog = now;
        log(report);
      }
    };
    target.requestAnimationFrame(frame);
  };

  let expected = performance.now() + WATCHDOG_MS;
  let lastBlocked = -Infinity;
  const watchdog = setInterval(() => {
    const now = performance.now();
    const late = now - expected;
    expected = now + WATCHDOG_MS;
    if (document.hidden || late < BLOCKED_MS || now - lastBlocked < QUIET_MS) return;
    lastBlocked = now;
    log(`main thread blocked ${Math.round(late)}ms; last input ${lastInput()}`);
  }, WATCHDOG_MS);

  // Frames that held the thread past the watchdog's limit, with the scripts that ran in them.
  let longFrames: PerformanceObserver | null = null;
  if (typeof PerformanceObserver !== "undefined" && PerformanceObserver.supportedEntryTypes?.includes("long-animation-frame")) {
    let lastLong = -Infinity;
    longFrames = new PerformanceObserver((list) => {
      for (const entry of list.getEntries() as unknown as LongFrame[]) {
        if (entry.duration < BLOCKED_MS || document.hidden || entry.startTime - lastLong < QUIET_MS) continue;
        lastLong = entry.startTime;
        log(`${longFrameReport(entry)}; last input ${lastInput()}`);
      }
    });
    longFrames.observe({ type: "long-animation-frame", buffered: false });
  }

  const kinds = ["pointerdown", "pointermove", "wheel", "keydown", "resize"] as const;
  for (const kind of kinds) target.addEventListener(kind, sample, { capture: true, passive: true });
  return () => {
    longFrames?.disconnect();
    clearInterval(watchdog);
    lastTarget = null;
    document.removeEventListener("visibilitychange", onvisibility);
    for (const kind of kinds) target.removeEventListener(kind, sample, { capture: true });
  };
}
