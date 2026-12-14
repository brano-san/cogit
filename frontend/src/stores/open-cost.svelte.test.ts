import { expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import type { RepoId } from "$lib/ipc";
import { sameGraphRefs } from "$lib/same-data";

const id = 1 as RepoId;
const root = "repo";
const branches = Array.from({ length: 500 }, (_, i) => ({ name: String(i), kind: i % 2 ? "local" : "remote" }));
const status = { staged: 1, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 };
const refs = { branches, tags: [], state: { kind: "clean" }, head: { kind: "detached", data: "a" }, indexLock: null };
const details = { parents: ["a"], author: { name: "Author" } };
const files = Array.from({ length: 1000 }, (_, i) => ({ path: String(i) }));
const ok = (data: unknown) => ({ status: "ok", data });
const commands = {
  backendLabels: vi.fn(async () => ["local"]),
  openRepository: vi.fn(async () => ok({ repo: id, root, status, ...refs })),
  workingState: vi.fn(async () => ok({ status: { ...status }, conflicted: [], indexLock: null })),
  repoRefs: vi.fn(async () => ok(structuredClone(refs))),
  repositories: vi.fn(async () => ok([{ repo: id, root }])),
  commitDetails: vi.fn(async () => ok(details)),
  commitFiles: vi.fn(async () => ok(files)),
};
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands, events: {} }));
const { repository } = await import("./repository.svelte");
const { commit } = await import("./commit.svelte");
const { commitDetails } = await import("$lib/ipc");

it("shares the selection and menu detail read only for the same repository and commit", async () => {
  const oid = "a".repeat(40);
  commit.clear();
  commands.commitDetails.mockClear();
  let menu: Promise<unknown> | undefined;
  const stop = $effect.root(() => {
    $effect(() => {
      if (commit.oid) menu = commitDetails(id, commit.oid);
    });
  });
  try {
    flushSync();
    const selection = commit.select(id, oid);
    flushSync();
    await Promise.all([selection, menu, commitDetails(2 as RepoId, oid)]);
    expect(commands.commitDetails).toHaveBeenCalledTimes(2);
    await commitDetails(id, oid);
    await Promise.all([commitDetails(id, "HEAD"), commitDetails(id, "HEAD")]);
    expect(commands.commitDetails).toHaveBeenCalledTimes(5);
  } finally {
    stop();
    commit.clear();
  }
});

it("compares restored refs without walking retained arrays or skipping content changes", async () => {
  await repository.open(root);
  const before = repository.current!;
  await repository.refreshRefs();
  const now = repository.current!;
  const visit = vi.spyOn(JSON, "stringify");
  try {
    const same = sameGraphRefs(before, now);
    expect([same, visit.mock.calls.length, now.branches === before.branches]).toEqual([true, 0, true]);
  } finally {
    visit.mockRestore();
  }
  expect(sameGraphRefs(before, structuredClone(now))).toBe(true);
  expect(sameGraphRefs(before, { ...now, branches: now.branches.slice(1) })).toBe(false);
  expect(sameGraphRefs(before, { ...now, branches: [...now.branches].reverse() })).toBe(false);
});

it("keeps unchanged watcher snapshots quiet and partitions branches once", async () => {
  await repository.open(root);
  await repository.refreshList();
  let current = 0;
  let list = 0;
  const stop = $effect.root(() => {
    $effect(() => { void repository.current; current++; });
    $effect(() => { void repository.openRepos; list++; });
  });
  flushSync();
  const groups = new Set();
  for (let i = 0; i < 10; i++) {
    groups.add(repository.localBranches);
    groups.add(repository.remoteBranches);
  }
  expect(repository.localBranches.length).toBe(250);
  await repository.refreshStatus();
  flushSync();
  const statusRuns = current - 1;
  await repository.refreshRefs();
  flushSync();
  await repository.refreshList();
  flushSync();
  stop();
  expect({ groups: groups.size, statusRuns, refsRuns: current - 1 - statusRuns, listRuns: list - 1 })
    .toEqual({ groups: 2, statusRuns: 0, refsRuns: 0, listRuns: 0 });
});

it("passes immutable commit data through without deep wrappers", async () => {
  await commit.select(id, "a");
  expect([Object.is(commit.details, details), commit.details?.parents === details.parents, Object.is(commit.details?.author, details.author)])
    .toEqual([true, true, true]);
  expect(commit.files.length).toBe(1000);
});

it("measures commit switch and status refresh including consumers", async () => {
  await repository.open(root);
  let count = 0;
  const stop = $effect.root(() => {
    $effect(() => { count += repository.localBranches.length + repository.remoteBranches.length; });
  });
  flushSync();
  const samples = async (action: (i: number) => Promise<unknown>) => {
    const times = [];
    for (let i = 0; i < 101; i++) {
      const start = performance.now();
      await action(i);
      flushSync();
      times.push(performance.now() - start);
    }
    return times.sort((a, b) => a - b)[50];
  };
  console.log("watch ms", await samples(() => repository.refreshStatus()));
  console.log("switch ms", await samples(async i => {
    await commit.select(id, String(i));
    count += commit.details!.parents.length + commit.details!.author.name.length + commit.files.length;
  }));
  stop();
  expect(count).toBeGreaterThan(100000);
});
