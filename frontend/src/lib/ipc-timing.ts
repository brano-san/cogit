/** Past this, an answer is logged as the page saw it: the backend's `slow ipc command` line
    gives its own share, and the difference is the bridge, JSON and the page (R-1016). */
export const SLOW_ANSWER_MS = 500;

/** Writing the log must not time itself: a slow write would log a line, and so on. A context
    menu answers when the user closes it, a probe when the server does. */
const UNTIMED = new Set(["logFromFrontend", "reportTiming", "reportMemory", "popupContextMenu", "pullProbe"]);

const snake = (name: string) => name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);

/** `commands` as the bindings have them, each call timed from the page's side. */
export function timedCommands<T extends object>(raw: T, log: (line: string) => void, now: () => number = () => performance.now()): T {
  const wrapped = new Map<PropertyKey, unknown>();
  return new Proxy(raw, {
    get(target, name, receiver) {
      const value: unknown = Reflect.get(target, name, receiver);
      if (typeof value !== "function" || typeof name !== "string" || UNTIMED.has(name)) return value;
      let timed = wrapped.get(name);
      if (!timed) {
        const call = value as (...args: unknown[]) => unknown;
        timed = (...args: unknown[]) => {
          const started = now();
          const answer = call.apply(target, args);
          if (!(answer instanceof Promise)) return answer;
          const late = (what: string) => {
            const ms = Math.round(now() - started);
            if (ms >= SLOW_ANSWER_MS) log(`${snake(name)} ${what} in ${ms}ms`);
          };
          return answer.then(
            (result: unknown) => {
              late("answered the page");
              return result;
            },
            (err: unknown) => {
              late("failed at the page");
              throw err;
            },
          );
        };
        wrapped.set(name, timed);
      }
      return timed;
    },
  });
}
