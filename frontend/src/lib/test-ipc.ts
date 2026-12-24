import type { RepoId, RepoSummary } from "./ipc";

/** `$lib/ipc/bindings` for a test: every command is recorded and answers `null` unless
    `answers` says otherwise; an answer that throws is the backend's refusal. */
export const calls: unknown[][] = [];
export const answers = new Map<string, (...args: any[]) => unknown>();

export const called = (name: string) => calls.filter(([command]) => command === name).map(([, ...args]) => args);

/** Commands that cannot refuse answer bare, with no result around it. */
const BARE = new Set(["backendLabels", "commandLog", "commandProblems", "safetyLog"]);

const commands = new Proxy({} as Record<string, unknown>, {
  get: (_, name: string) => async (...args: unknown[]) => {
    calls.push([name, ...args]);
    if (BARE.has(name)) return (await answers.get(name)?.(...args)) ?? [];
    try {
      return { status: "ok", data: (await answers.get(name)?.(...args)) ?? null };
    } catch (error) {
      return { status: "error", error };
    }
  },
});
const events = new Proxy({}, { get: () => ({ listen: async () => () => {}, emit: async () => {} }) });

export const bindings = { commands, events };

/** An open repository on `main`, tracking origin/main, with nothing changed. */
export function summary(repo: RepoId, root: string): RepoSummary {
  return {
    repo,
    root,
    name: root,
    isBare: false,
    head: { kind: "branch", name: "main", oid: "a1" },
    branches: [{ name: "main", fullName: "refs/heads/main", kind: "local", oid: "a1", isHead: true, upstream: "origin/main" }],
    tags: [],
    status: { staged: 0, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
    state: { kind: "clean" },
    indexLock: null,
    tagGroupSeparator: "/",
  } as unknown as RepoSummary;
}
