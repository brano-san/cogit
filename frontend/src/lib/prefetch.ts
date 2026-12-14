interface Entry<T> {
  promise: Promise<T>;
  value?: T;
  done: boolean;
}

/** Answers kept per `scope` object: a new scope (a refreshed summary) drops them all.
    `peek` gives a settled answer synchronously, so a menu can open without an IPC wait. */
export function prefetcher<T>() {
  const scopes = new WeakMap<object, ReturnType<typeof prefetchMap<T>>>();
  return {
    get(scope: object, key: string, load: () => Promise<T>) {
      let held = scopes.get(scope);
      if (!held) scopes.set(scope, (held = prefetchMap<T>(new Map())));
      return held.get(key, load);
    },
    peek(scope: object, key: string) {
      return scopes.get(scope)?.peek(key);
    },
  };
}

export function prefetchMap<T>(held: Map<string, Entry<T>>) {
  function get(key: string, load: () => Promise<T>): Promise<T> {
    const found = held.get(key);
    if (found) return found.promise;
    const entry: Entry<T> = { promise: load(), done: false };
    if (held.size >= 128) held.delete(held.keys().next().value!);
    held.set(key, entry);
    entry.promise.then(
      (value) => {
        if (held.get(key) === entry) held.set(key, { promise: entry.promise, value, done: true });
      },
      () => {
        if (held.get(key) === entry) held.delete(key);
      },
    );
    return entry.promise;
  }

  function peek(key: string): T | undefined {
    const found = held.get(key);
    return found?.done ? found.value : undefined;
  }

  return { get, peek };
}
