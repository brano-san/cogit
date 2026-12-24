import { beforeEach, expect, it, vi } from "vitest";
import { answers, called, calls, summary } from "$lib/test-ipc";
import type { RepoId } from "$lib/ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));

const { commitReach } = await import("./commit-reach.svelte");
const { repository } = await import("./repository.svelte");
const REPO = 1 as RepoId;

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  commitReach.forget();
  answers.set("isAncestor", () => false);
  answers.set("protectingRefs", () => ["origin/main"]);
  repository.adopt(summary(REPO, "/repo"));
});

const moved = () => ({ ...summary(REPO, "/repo"), head: { kind: "branch", name: "feature", oid: "b1" } });

// A git-flow step, a user command, a saved config: each reads the repository again, and the
// palette went on offering what was true of the branch left.
it("asks again once the repository read again shows other refs", async () => {
  await commitReach.learn(REPO, "a1");
  answers.set("rereadRepository", moved);
  await repository.refresh();
  expect(commitReach.onHead("a1")).toBe(true);
  expect(commitReach.protectedBy("a1")).toEqual([]);

  answers.set("isAncestor", () => false);
  answers.set("protectingRefs", () => ["origin/develop"]);
  await commitReach.learn(REPO, "a1");
  expect(commitReach.onHead("a1")).toBe(false);
  expect(commitReach.protectedBy("a1")).toEqual(["origin/develop"]);
});

it("keeps the answers when the refs read again are the same", async () => {
  await commitReach.learn(REPO, "a1");
  answers.set("repoRefs", () => summary(REPO, "/repo"));
  await repository.refreshRefs();
  repository.applyState(REPO, { status: { ...summary(REPO, "/repo").status, staged: 1 }, conflicted: [], indexLock: null });
  expect(commitReach.onHead("a1")).toBe(false);
});

it("asks once per commit until a ref moves", async () => {
  await commitReach.learn(REPO, "a1");
  await commitReach.learn(REPO, "a1");
  expect(called("isAncestor")).toHaveLength(1);
  expect(commitReach.onHead("a1")).toBe(false);
  expect(commitReach.protectedBy("a1")).toEqual(["origin/main"]);

  commitReach.forget();
  expect(commitReach.onHead("a1")).toBe(true);
  expect(commitReach.protectedBy("a1")).toEqual([]);
});

// Asked before a checkout, answered after it: "Not on the current branch" of the branch left.
it("drops an answer about the refs as they were", async () => {
  let answer = (_: boolean) => {};
  answers.set("isAncestor", () => new Promise((resolve) => (answer = resolve)));
  answers.set("repoRefs", moved);
  const asked = commitReach.learn(REPO, "a1");
  await repository.refreshRefs();
  answer(false);
  await asked;
  expect(commitReach.onHead("a1")).toBe(true);
  expect(commitReach.protectedBy("a1")).toEqual([]);
});
