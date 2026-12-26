import { beforeEach, expect, it, vi } from "vitest";
import { answers, called, calls } from "./test-ipc";

vi.mock("$lib/ipc/bindings", async () => (await import("./test-ipc")).bindings);
vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

const { confirmation } = await import("$stores/confirm.svelte");
const { notices } = await import("$stores/notices.svelte");
const { repositoryAt } = await import("./open-folder");

const ask = vi.spyOn(confirmation, "ask");

beforeEach(() => {
  calls.length = 0;
  answers.clear();
  answers.set("initRepository", (path) => `${path}/`);
  ask.mockReset().mockResolvedValue(true);
});

it("opens a repository without a question", async () => {
  answers.set("folderKind", () => "repository");
  expect(await repositoryAt("C:/repo", "Open Repository")).toBe("C:/repo");
  expect(ask).not.toHaveBeenCalled();
});

it("offers to initialize a plain folder, and opens the root git made", async () => {
  answers.set("folderKind", () => "plain");
  expect(await repositoryAt("C:/new", "Open Repository")).toBe("C:/new/");
  expect(ask.mock.calls[0]![0].title).toBe("Initialize Repository");
});

it("leaves a plain folder alone when the question is canceled", async () => {
  answers.set("folderKind", () => "plain");
  ask.mockResolvedValue(false);
  expect(await repositoryAt("C:/new", "Open Repository")).toBeNull();
  expect(called("initRepository")).toEqual([]);
});

it("says when the path is no folder", async () => {
  const inform = vi.spyOn(notices, "inform");
  answers.set("folderKind", () => "file");
  expect(await repositoryAt("C:/a.txt", "Open Repository")).toBeNull();
  expect(inform).toHaveBeenCalledWith("Open Repository", "C:/a.txt is not a folder.");
});
