import { describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";

const commands = {
  backendLabels: vi.fn().mockResolvedValue(["local"]),
  openRepository: vi.fn(),
  rereadRepository: vi.fn(),
  closeRepository: vi.fn(),
  repositories: vi.fn(),
  workingState: vi.fn(),
  repoRefs: vi.fn(),
};

vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands, events: {} }));

const { repository } = await import("./repository.svelte");
const { repoPulse } = await import("./repo-pulse.svelte");

const summary = (root: string) => ({
  repo: root.length,
  root,
  name: root,
  isBare: false,
  head: { kind: "branch", name: "master", oid: "a".repeat(40) },
  branches: [],
  tags: [],
  status: { staged: 0, unstaged: 0, untracked: 0, conflicted: 0, dirtySubmodules: 0 },
  state: { kind: "clean" },
  indexLock: null,
});

describe("repository.error", () => {
  // A failed open of another folder keeps A on screen; every status re-read replaced the
  // phase with a new object holding the same error, and the effect reporting it ran again.
  it("does not notify again when only the status was re-read", async () => {
    commands.repositories.mockResolvedValue({ status: "ok", data: [] });
    commands.openRepository.mockResolvedValueOnce({ status: "ok", data: summary("A") });
    await repository.open("A");
    commands.openRepository.mockResolvedValueOnce({
      status: "error",
      error: { kind: "invalidState", data: "Not a Git repository" },
    });
    commands.workingState.mockResolvedValue({
      status: "ok",
      data: { status: summary("A").status, conflicted: [], indexLock: null },
    });

    let runs = 0;
    const stop = $effect.root(() => {
      $effect(() => {
        void repository.error;
        runs += 1;
      });
    });
    await repository.open("B");
    flushSync();
    const error = repository.error;
    expect(error).not.toBeNull();
    const before = runs;

    await repository.refreshStatus();
    flushSync();

    expect(runs).toBe(before);
    expect(repository.error).toBe(error);
    stop();
  });
});

describe("re-reading the repository on screen", () => {
  const deferred = <T,>() => {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((settle) => (resolve = settle));
    return { promise, resolve };
  };

  it("reads once more when the counters changed while it was reading", async () => {
    commands.openRepository.mockResolvedValueOnce({ status: "ok", data: summary("C") });
    await repository.open("C");
    const slow = deferred<unknown>();
    commands.openRepository.mockReturnValueOnce(slow.promise);
    const staged = { ...summary("C").status, staged: 1 };
    commands.rereadRepository.mockResolvedValueOnce({ status: "ok", data: { ...summary("C"), status: staged } });

    const reopened = repository.open("C");
    repository.applyState(summary("C").repo as never, { status: staged, conflicted: [], indexLock: null });
    slow.resolve({ status: "ok", data: summary("C") });
    await reopened;

    expect(commands.rereadRepository).toHaveBeenCalledTimes(1);
    expect(repository.current?.status.staged).toBe(1);
  });

  it("does the refresh asked for while an open of the same folder ran", async () => {
    commands.rereadRepository.mockReset();
    commands.openRepository.mockResolvedValueOnce({ status: "ok", data: summary("D") });
    await repository.open("D");
    const slow = deferred<unknown>();
    commands.openRepository.mockReturnValueOnce(slow.promise);
    commands.rereadRepository.mockResolvedValueOnce({ status: "ok", data: summary("D") });

    const reopened = repository.open("D");
    await repository.refresh();
    slow.resolve({ status: "ok", data: summary("D") });
    await reopened;

    expect(commands.rereadRepository).toHaveBeenCalledTimes(1);
  });
});

describe("the row of a repository being opened", () => {
  const pending = () => {
    let answer!: (value: unknown) => void;
    return { promise: new Promise<unknown>((resolve) => (answer = resolve)), answer: (data: unknown) => answer({ status: "ok", data }) };
  };

  // It went blank between the answer and the list read after it: the open list did not carry
  // it yet, and the pulse its branch came from goes once the panels own the row.
  it("is listed in the same step as the panels take it, with the marks it had", async () => {
    const root = "C:/repos/blink";
    repository.close();
    repository.openRepos = [];
    repoPulse.pulses = new Map([
      [root, { missing: false, branch: "master", branchAt: null, tracked: false, ahead: 0, behind: 0, dirty: true, conflicted: false, sparse: 3 }],
    ]);
    const before = pending();
    commands.repositories.mockReturnValueOnce(before.promise);
    const older = repository.refreshList();
    commands.openRepository.mockResolvedValueOnce({ status: "ok", data: summary(root) });

    const listedWhenShown: boolean[] = [];
    const stop = $effect.root(() => {
      $effect(() => {
        if (repository.current?.root === root) listedWhenShown.push(repository.openRepos.some((each) => each.root === root));
      });
    });
    await repository.open(root);
    flushSync();
    stop();
    expect(listedWhenShown).toEqual([true]);
    expect(repository.openRepos).toMatchObject([{ root, branch: "master", dirty: true, sparse: 3, missing: false }]);

    before.answer([]);
    await older;
    expect(repository.openRepos.map((each) => each.root)).toEqual([root]);
  });

  it("is not made for a submodule read again on screen", async () => {
    repository.adopt(summary("C:/repos/app/lib") as never);
    repository.openRepos = [];
    commands.rereadRepository.mockResolvedValueOnce({ status: "ok", data: summary("C:/repos/app/lib") });
    await repository.refresh();
    expect(repository.openRepos).toEqual([]);
  });

  it("is the one highlighted from the click on, but a re-read moves nothing", async () => {
    repository.adopt(summary("C:/repos/left") as never);
    const open = pending();
    commands.openRepository.mockReturnValueOnce(open.promise);
    const opening = repository.open("C:/repos/next");
    expect(repository.openingRoot).toBe("C:/repos/next");
    open.answer(summary("C:/repos/next"));
    await opening;
    expect(repository.openingRoot).toBeNull();

    const again = pending();
    commands.rereadRepository.mockReturnValueOnce(again.promise);
    const refresh = repository.refresh();
    expect(repository.openingRoot).toBeNull();
    again.answer(summary("C:/repos/next"));
    await refresh;
  });
});
