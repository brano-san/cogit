import type { BackendChanged } from "./ipc";

export const SSH_DESKTOP_REASON = "requires a file on this computer";
export const WSL_RETRY_MS = 60_000;

export function sshHost(label: string | undefined): string | null {
  return label?.startsWith("SSH: ") ? label.slice(5) : null;
}

export function backendKey(label: string): string {
  return label.startsWith("WSL: ") ? label.replace(/[A-Z]/g, c => c.toLowerCase()) : label;
}

function offlineLabel(labels: ReadonlySet<string>, host: string): string | undefined {
  if (labels.has(host)) return host;
  if (!host.startsWith("WSL: ")) return undefined;
  const key = backendKey(host);
  for (const label of labels) if (backendKey(label) === key) return label;
  return undefined;
}

export function trackDisconnected(current: ReadonlySet<string>, { host, state }: BackendChanged) {
  const offline = state.state === "lost" && sshHost(host) !== null
    || host.startsWith("WSL: ") && (state.state === "failed" || state.state === "lost");
  const previous = offlineLabel(current, host);
  if (offline && previous === undefined) return new Set(current).add(host);
  if (state.state === "started" && previous !== undefined) {
    const next = new Set(current);
    next.delete(previous);
    return next;
  }
  return current;
}

export function rowAvailability(label: string | undefined, open: boolean, disconnected: ReadonlySet<string>, missing: boolean) {
  if (offlineLabel(disconnected, label ?? "") !== undefined || (!open && sshHost(label) !== null)) return "not connected";
  return missing ? "missing" : null;
}

export function probeRoots(
  roots: readonly string[],
  labels: ReadonlyMap<string, string>,
  open: readonly string[],
  disconnected: ReadonlySet<string>,
) {
  const connected = new Set(open);
  return roots.filter((root) => {
    const label = labels.get(root);
    return label !== undefined && label !== "invalid SSH address" && offlineLabel(disconnected, label) === undefined
      && (sshHost(label) === null || connected.has(root));
  });
}

export async function retryHost(
  reconnect: () => Promise<void>,
  firstDelay = 1000,
  wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)),
) {
  for (let attempt = 0; ; attempt++) {
    await wait(firstDelay * 2 ** attempt);
    try {
      await reconnect();
      return;
    } catch (err) {
      if (attempt === 4) throw err;
    }
  }
}
