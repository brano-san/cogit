import { beforeEach, describe, expect, it, vi } from "vitest";
import { isAncestor } from "$lib/ipc/ref-ops";
import { commit } from "$stores/commit.svelte";
import { compareView } from "$stores/compare-view.svelte";
import { errors } from "$stores/errors.svelte";
import { graph } from "$stores/graph.svelte";
import { layout, setWindowLayout } from "$stores/layout.svelte";
import { refs } from "$stores/refs.svelte";
import { diffSelectedCommand, showDropDiff } from "./drop-diff";

const state = vi.hoisted(() => ({ epoch: 0, current: { repo: 42 } }));
vi.mock("$stores/repository.svelte", () => ({ repository: state }));
vi.mock("$lib/ipc/ref-ops", () => ({ isAncestor: vi.fn() }));
vi.mock("$stores/commit.svelte", () => ({
  commit: { oid: null, otherOid: null, select: vi.fn(), showDetails: vi.fn() },
}));
vi.mock("$stores/compare-view.svelte", () => ({ compareView: { show: vi.fn() } }));
vi.mock("$stores/graph.svelte", () => ({ graph: { requestReveal: vi.fn() } }));
vi.mock("$stores/layout.svelte", () => ({
  layout: { arrangement: { files: "selection" }, visible: vi.fn(() => true), togglePanel: vi.fn() },
  setWindowLayout: vi.fn(),
}));
vi.mock("$stores/errors.svelte", () => ({ errors: { report: vi.fn() } }));
vi.mock("$stores/refs.svelte", () => ({ refs: { visible: new Set(), set: vi.fn() } }));

const reload = vi.fn(async () => {});

beforeEach(() => {
  vi.clearAllMocks();
  commit.oid = null;
  commit.otherOid = null;
  refs.visible = new Set(["HEAD"]);
  layout.arrangement.files = "selection";
  vi.mocked(isAncestor).mockImplementation(async (repo, ancestor, descendant) => {
    expect(repo).toBe(42);
    return descendant === "merge" && ["root", "secondParent"].includes(ancestor);
  });
});

describe("showDropDiff", () => {
  it.each([
    ["root", "merge", "root", "merge"],
    ["merge", "root", "root", "merge"],
    ["merge", "secondParent", "secondParent", "merge"],
    ["left", "right", "left", "right"],
    ["right", "left", "right", "left"],
  ])("orders %s on %s by ancestry and then drag direction", async (source, target, from, to) => {
    await showDropDiff(source, target, reload);
    expect(isAncestor).toHaveBeenCalledExactlyOnceWith(42, target, source);
    expect(commit.select).toHaveBeenCalledWith(42, to);
    expect(graph.requestReveal).toHaveBeenCalledWith(to);
    expect(compareView.show).toHaveBeenCalledExactlyOnceWith(42, from, to);
    expect(reload).not.toHaveBeenCalled();
    expect(setWindowLayout).not.toHaveBeenCalled();
    expect(layout.togglePanel).not.toHaveBeenCalled();
  });

  it("brings Files into view for a Branches drop in the Working Tree layout", async () => {
    layout.arrangement.files = "worktree";
    vi.mocked(layout.visible).mockReturnValueOnce(false);
    await showDropDiff("root", "merge", reload, [{ kind: "branch", id: "main" }, { kind: "tag", id: "v1" }]);
    expect(setWindowLayout).toHaveBeenCalledWith("log");
    expect(layout.togglePanel).toHaveBeenCalledWith("files");
    expect(compareView.show).toHaveBeenCalledWith(42, "root", "merge");
  });

  it("includes both hidden tips in one graph reload and clears a previous file at the same tip", async () => {
    commit.oid = "merge";
    await showDropDiff("merge", "root", reload, [{ kind: "remote", id: "origin/topic" }, { kind: "tag", id: "v1" }]);
    expect(refs.set).toHaveBeenCalledWith(new Set(["HEAD", "remote:origin/topic", "tag:v1"]));
    expect(reload).toHaveBeenCalledOnce();
    expect(commit.showDetails).toHaveBeenCalledOnce();
    expect(compareView.show).toHaveBeenCalledWith(42, "root", "merge");
  });

  it("leaves a visible Branches tip and graph row in the current walk", async () => {
    refs.visible = new Set(["local:main"]);
    await showDropDiff("root", "merge", reload, [{ kind: "commit", id: "root" }, { kind: "branch", id: "main" }]);
    expect(refs.set).not.toHaveBeenCalled();
    expect(reload).not.toHaveBeenCalled();
    expect(compareView.show).toHaveBeenCalledWith(42, "root", "merge");
  });

  it("reports an ancestry error without guessing the order", async () => {
    const error = new Error("Missing commit");
    vi.mocked(isAncestor).mockRejectedValueOnce(error);
    await showDropDiff("a", "b", reload);
    expect(errors.report).toHaveBeenCalledWith(error, "Could not compare the commits");
    expect(commit.select).not.toHaveBeenCalled();
    expect(compareView.show).not.toHaveBeenCalled();
  });

  it("ignores an answer after switching repositories or picking another commit", async () => {
    const pending = showDropDiff("a", "b", reload);
    state.epoch++;
    await pending;
    const next = showDropDiff("b", "c", reload);
    commit.oid = "another";
    await next;
    expect(commit.select).not.toHaveBeenCalled();
    expect(compareView.show).not.toHaveBeenCalled();
  });

  it("uses only the most recent request", async () => {
    await Promise.all([showDropDiff("a", "b", reload), showDropDiff("c", "d", reload)]);
    expect(compareView.show).toHaveBeenCalledExactlyOnceWith(42, "c", "d");
  });
});

it("offers the same comparison in the palette only for two selected commits", async () => {
  commit.oid = "root";
  expect(diffSelectedCommand(reload).unavailable).toBeTruthy();
  commit.otherOid = "merge";
  const command = diffSelectedCommand(reload);
  expect(command.unavailable).toBeUndefined();
  await command.run();
  expect(compareView.show).toHaveBeenCalledExactlyOnceWith(42, "root", "merge");
});
