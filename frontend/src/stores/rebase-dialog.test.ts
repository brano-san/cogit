import { beforeEach, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "$lib/test-ipc";
import type { RepoId, TodoEntry } from "$lib/ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));

const { repository } = await import("./repository.svelte");
const { rebaseDialog } = await import("./rebase-dialog.svelte");

const A = 1 as RepoId;
const B = 2 as RepoId;
const plan: TodoEntry[] = [{ oid: "a1", action: "pick", message: null, summary: "one" } as unknown as TodoEntry];

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  answers.set("isPublished", () => false);
  rebaseDialog.close();
  repository.adopt(summary(A, "A"));
});

// Two worktrees of one repository share their commits: A's plan rebased B's branch.
it("does not open over another repository than the plan was read from", async () => {
  let answer = (_: boolean) => {};
  answers.set("isPublished", () => new Promise((resolve) => (answer = resolve)));
  const showing = rebaseDialog.show(A, "base", plan);
  repository.adopt(summary(B, "B"));
  answer(false);
  await showing;

  expect(rebaseDialog.open).toBeNull();
});

it("runs in the repository the plan was read from and closes once it is done", async () => {
  await rebaseDialog.show(A, "base", plan);
  expect(await rebaseDialog.run()).toBe(A);

  expect(called("interactiveRebase")[0]?.slice(0, 3)).toEqual([A, "base", plan]);
  expect(rebaseDialog.open).toBeNull();
});

it("keeps the plan when git refuses it", async () => {
  answers.set("interactiveRebase", () => {
    throw { kind: "invalidState", data: "commit or stash your changes first" };
  });
  await rebaseDialog.show(A, "base", plan);
  await rebaseDialog.run();

  expect(rebaseDialog.open).toMatchObject({ plan, busy: false });
});

// Left and come back to while the rebase ran, then another one planned.
it.each([true, false])("leaves a newer plan alone when the older rebase ends (succeeded: %s)", async (succeeds) => {
  const ends: (() => void)[] = [];
  answers.set("interactiveRebase", () =>
    new Promise<null>((resolve, reject) =>
      ends.push(() => (succeeds ? resolve(null) : reject({ kind: "invalidState", data: "" }))),
    ),
  );
  await rebaseDialog.show(A, "base", plan);
  const older = rebaseDialog.run();
  rebaseDialog.close();
  await rebaseDialog.show(A, "newer", plan);
  const newer = rebaseDialog.run();
  await vi.waitFor(() => expect(ends).toHaveLength(2));
  ends[0]!();
  await older;

  expect(rebaseDialog.open).toMatchObject({ base: "newer", busy: true });
  ends[1]!();
  await newer;
});
