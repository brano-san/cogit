import { beforeEach, describe, expect, it, vi } from "vitest";

const commands = {
  commandOutcome: vi.fn(),
  repositoryHealth: vi.fn(),
  readSettings: vi.fn(),
  writeSetting: vi.fn(),
};

vi.mock("@tauri-apps/api/core", () => ({ Channel: class {} }));
vi.mock("$lib/ipc/bindings", () => ({ commands, events: {} }));

const { CogitError } = await import("$lib/ipc");
const { notices } = await import("./notices.svelte");
const { errors } = await import("./errors.svelte");
const { health } = await import("./health.svelte");
const { noticeBlocker } = await import("$lib/notices");

const HOUR = 3_600_000;

const refusal = (text: string) => new CogitError({ kind: "invalidState", data: text });

const run = (id: number, summary = "error: failed to push some refs") => ({
  id,
  repo: "C:/repos/cogit",
  command: "git push origin master",
  exitCode: 1,
  stdout: "",
  stderr: `${summary}\nhint: Updates were rejected`,
  durationMs: 12,
  operation: "Push",
  severity: "failure" as const,
  summary,
  startedAtMs: 1,
});

const failed = (id: number, summary?: string) => ({
  id,
  repo: "C:/repos/cogit",
  operation: "Push",
  severity: "failure" as const,
  summary: summary ?? "error: failed to push some refs",
  stoppedOnConflicts: false,
  answered: false,
});

const ignoreCase = { kind: "ignoreCaseMismatch", configured: false, actual: true } as const;
const goneWorktree = {
  kind: "danglingWorktree",
  name: "old",
  target: "E:/gone",
  foreign: false,
} as const;

/** Each call is a new open, and a reopened repository has a new id: a switch back to the
    same id keeps what was put off (health.test.ts). */
let opens = 0;

async function warn(...issues: object[]) {
  commands.repositoryHealth.mockResolvedValue({
    status: "ok",
    data: issues.map((issue) => ({ module: "", issue })),
  });
  opens += 1;
  await health.check(opens as never, "C:/repos/cogit", "cogit");
}

describe("the notification window", () => {
  beforeEach(async () => {
    notices.dismissAll();
    commands.commandOutcome.mockReset();
    commands.commandOutcome.mockImplementation((id: number) => Promise.resolve(run(id)));
    commands.writeSetting.mockResolvedValue({ status: "ok", data: null });
    commands.readSettings.mockResolvedValue("{}");
    await warn();
  });

  it("has nothing to say until something goes wrong", () => {
    expect(notices.current).toBeUndefined();
    expect(notices.errorCount).toBe(0);
  });

  it("counts warning groups, copies all trust commands and advances after the recheck", async () => {
    const data = ["one", "two"].map(module => ({
      module, issue: { kind: "unsafeDirectory", path: `/work/${module}` },
    }));
    commands.repositoryHealth.mockResolvedValueOnce({ status: "ok", data: [...data, { module: "", issue: ignoreCase }] });
    await health.check(404, "/work", "work");
    expect(notices.all).toHaveLength(2);
    expect(notices.current?.fixes?.join("\n")).toBe(
      "git config --global --add safe.directory /work/one\ngit config --global --add safe.directory /work/two",
    );
    notices.step(1);
    notices.step(-1);
    commands.repositoryHealth.mockResolvedValueOnce({ status: "ok", data: [{ module: "", issue: ignoreCase }] });
    await health.recheck();
    expect(notices.at).toBe(0);
    expect(notices.all).toHaveLength(1);
    expect(notices.current?.warning).toBe("ignoreCaseMismatch:false");
  });

  it("keeps a warning available if saving Ignore failed", async () => {
    await warn(ignoreCase);
    commands.writeSetting.mockRejectedValueOnce(new Error("read-only settings"));
    await notices.ignore();
    expect(notices.current?.body).toContain("read-only settings");
    notices.dismiss();
    expect(notices.current?.warning).toBe("ignoreCaseMismatch:false");
  });

  it("explains unavailable child actions, concealed folders, empty targets and pending work", async () => {
    await warn({ kind: "unsafeDirectory", path: "/work" });
    const notice = notices.current!;
    expect(noticeBlocker(notice, false, null, 0)).toContain("main window");
    expect(noticeBlocker(notice, true, null, 3)).toContain("Show all");
    expect(noticeBlocker(notice, true, "Working…", 0)).toBe("Working…");
    expect(noticeBlocker(notice, true, null, 0)).toBeNull();
    expect(noticeBlocker({ ...notice, action: { ...notice.action!, targets: [] } }, true, null, 0)).toContain("No folders");
  });

  it("names what did not work, not that Cogit stopped", () => {
    errors.report(refusal("Not a Git repository"), "Could not open the repository");

    expect(notices.current?.title).toBe("Could not open the repository");
    expect(notices.current?.body).toContain("Not a Git repository");
    expect(notices.current?.severity).toBe("error");
  });

  it("does not repeat itself when the same failure is reported again", () => {
    errors.report(refusal("Not a Git repository"), "Could not open the repository");
    errors.report(refusal("Not a Git repository"), "Could not open the repository");

    expect(notices.all).toHaveLength(1);
  });

  it("says nothing about a network command the user cancelled: the journal has it", () => {
    errors.report(new CogitError({ kind: "cancelled", data: "git fetch --progress origin" }), "Could not fetch");
    expect(notices.all).toHaveLength(0);
  });

  it("ignores a null, which is what a store with no error hands over", () => {
    errors.report(null, "Could not show the diff");
    expect(notices.all).toHaveLength(0);
  });

  it("takes whatever a catch hands over, not only a CogitError", () => {
    errors.report({ kind: "internal", data: "C:/x.log" }, "Could not reveal the log");
    errors.report(new Error("window blocked"), "Could not open the window");
    errors.report({ message: "This repository has no remote." }, "Could not fetch");

    expect(notices.all.map((notice) => notice.body)).toEqual([
      "This repository has no remote.",
      "window blocked",
      "Internal error: C:/x.log",
    ]);
  });

  // "Invalid repository state:" stood before every refusal, "Git Bash was not found" and a
  // keyring failure among them (BE-013).
  it("says a refusal in its own words, without calling it a repository state", () => {
    errors.report(refusal("Git Bash was not found"), "Could not open Git Shell");
    expect(notices.current?.body).toBe("Git Bash was not found");
    errors.report(refusal("index.lock exists"), "Could not stage");
    expect(notices.current?.body).toBe("index.lock exists");
  });

  it("puts the newest error in front and moves to the next when one is closed", () => {
    errors.report(refusal("First"), "Could not merge");
    errors.report(refusal("Second"), "Could not rebase");
    expect(notices.current?.body).toContain("Second");

    notices.dismiss();
    expect(notices.current?.body).toContain("First");
  });

  it("closes after the last entry and clears the footer's error", () => {
    errors.report(refusal("First"), "Could not merge");
    errors.report(refusal("Second"), "Could not rebase");

    notices.dismiss();
    notices.dismiss();

    expect(notices.current).toBeUndefined();
    expect(notices.errorCount).toBe(0);
  });

  it("puts every error ahead of every warning", async () => {
    await warn(goneWorktree, ignoreCase);
    errors.report(refusal("First"), "Could not merge");
    errors.report(refusal("Second"), "Could not rebase");

    expect(notices.all.map((notice) => notice.severity)).toEqual([
      "error",
      "error",
      "warning",
      "warning",
    ]);
    expect(notices.all[0]?.body).toContain("Second");
  });

  it("switches to an error that arrives while a warning is open, and keeps the warning", async () => {
    await warn(goneWorktree, ignoreCase);
    notices.step(1);
    expect(notices.current?.title).toContain("core.ignoreCase");

    errors.report(refusal("broken"), "Could not show the diff");
    expect(notices.current?.title).toBe("Could not show the diff");
    expect(notices.errorCount).toBe(1);

    notices.dismiss();
    expect(notices.all.map((notice) => notice.severity)).toEqual(["warning", "warning"]);
    expect(notices.errorCount).toBe(0);
  });

  it("walks through the queue without walking off either end", async () => {
    await warn(goneWorktree);
    errors.report(refusal("broken"), "Could not merge");

    notices.step(-1);
    expect(notices.at).toBe(0);
    notices.step(1);
    expect(notices.current?.severity).toBe("warning");
    notices.step(1);
    expect(notices.at).toBe(1);
  });

  it("reminds later about a warning closed with the cross, until the next open", async () => {
    await warn(goneWorktree, ignoreCase);

    notices.dismiss();
    expect(notices.all).toHaveLength(1);
    expect(notices.current?.title).toContain("core.ignoreCase");

    await warn(goneWorktree, ignoreCase);
    expect(notices.all).toHaveLength(2);
  });

  it("forgets an ignored warning for good", async () => {
    await warn(ignoreCase);
    await notices.ignore();

    expect(notices.all).toHaveLength(0);
    await warn(ignoreCase);
    expect(notices.all).toHaveLength(0);
    await health.unignore("C:/repos/cogit", "ignoreCaseMismatch:false");
  });
});

describe("withdrawing an error", () => {
  it("removes that one and leaves the next current", () => {
    notices.dismissAll();
    errors.report(refusal("first"), "Could not load the repository");
    errors.report(refusal("second"), "Could not load the repository");

    notices.withdraw("Could not load the repository", "first");

    expect(notices.all.filter((n) => n.severity === "error").map((notice) => notice.body)).toEqual(["second"]);
    expect(notices.current?.body).toBe("second");
    notices.dismissAll();
  });
});

describe("a git command and the notification window", () => {
  beforeEach(async () => {
    notices.dismissAll();
    commands.commandOutcome.mockReset();
    commands.commandOutcome.mockImplementation((id: number) => Promise.resolve(run(id)));
    await warn();
  });

  it("sends a failed command to the Errors window and queues no toast", async () => {
    await notices.command(failed(7));

    expect(notices.all).toHaveLength(0);
    expect(notices.errorCount).toBe(0);
  });

  it("tells how an operation ended without counting it as an error", () => {
    notices.inform("Worktree repaired", "Git knows linked is at E:/w/linked again.");

    expect(notices.current).toMatchObject({ severity: "info", title: "Worktree repaired" });
    expect(notices.errorCount).toBe(0);
    notices.dismiss();
    expect(notices.current).toBeUndefined();
  });

  // Ctrl+K held with no repository open asked once per key repeat (R-772).
  it("shows one notice for the same result told twice", () => {
    notices.inform("Commit…", "No repository is open");
    notices.inform("Commit…", "No repository is open");

    expect(notices.all).toHaveLength(1);
    notices.dismiss();
    notices.inform("Commit…", "No repository is open");
    expect(notices.all).toHaveLength(1);
    notices.dismissAll();
  });

  it("keeps a result behind every error and warning", async () => {
    await warn(goneWorktree);
    notices.inform("Worktree repaired", "done");
    errors.report(refusal("First"), "Could not merge");

    expect(notices.all.map((notice) => notice.severity)).toEqual(["error", "warning", "info"]);
    notices.dismissAll();
    expect(notices.all.map((notice) => notice.severity)).toEqual(["warning"]);
  });
});

describe("a hint", () => {
  beforeEach(() => {
    health.clear();
    notices.dismissAll();
  });

  it("says how long it stays, longer for a longer text; a result stays until it is closed", () => {
    notices.hint("Stage", "Select a file first.");
    const short = notices.current?.fadesAfterMs ?? HOUR;
    notices.dismissAll();
    notices.hint("Stage", "Select the Working Tree to stage. ".repeat(4));
    const long = notices.current?.fadesAfterMs ?? HOUR;
    expect(short).toBeGreaterThanOrEqual(4_000);
    expect(long).toBeGreaterThan(short);
    expect(long).toBeLessThan(HOUR);

    notices.dismissAll();
    notices.inform("Why Ignored", "a.log: .gitignore:1: *.log");
    expect(notices.current?.fadesAfterMs).toBeUndefined();
  });

  it("leaves alone what else is on screen when its time is up", () => {
    notices.hint("Stage", "Select a file first.");
    const key = notices.current?.key ?? "";
    notices.inform("Why Ignored", "not ignored");
    notices.step(1);
    notices.expire(key);
    expect(notices.all.map((each) => each.title)).toEqual(["Why Ignored"]);
    expect(notices.current?.title).toBe("Why Ignored");

    notices.hint("Stage", "Select a file first.");
    notices.step(1);
    notices.expire(notices.current?.key ?? "");
    expect(notices.current?.title).toBe("Why Ignored");
  });
});
