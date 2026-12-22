import { beforeEach, expect, it, vi } from "vitest";
import { answers, called, calls } from "$lib/test-ipc";
import type { RepoId } from "$lib/ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("$lib/test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));

const { commitReach } = await import("./commit-reach.svelte");
const REPO = 1 as RepoId;

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  commitReach.forget();
  answers.set("isAncestor", () => false);
  answers.set("protectingRefs", () => ["origin/main"]);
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
  const asked = commitReach.learn(REPO, "a1");
  commitReach.forget();
  answer(false);
  await asked;
  expect(commitReach.onHead("a1")).toBe(true);
  expect(commitReach.protectedBy("a1")).toEqual([]);
});
