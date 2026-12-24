import { describe, expect, it } from "vitest";
import type { HealthFinding } from "$lib/ipc";
import {
  CLEAR_COMMIT_GRAPH_LOCK,
  GC_LOST,
  GC_PRUNE,
  MAINTENANCE,
  PRUNE_WORKTREES,
  RUN_GC,
  WRITE_COMMIT_GRAPH,
  gcOptions,
  gcPruneWarning,
  gcWarning,
  groupFindings,
  maintenanceBlocker,
  placeOf,
  visibleWarnings,
} from "./health";

const ignoreCase = (module: string): HealthFinding => ({
  module,
  issue: { kind: "ignoreCaseMismatch", configured: false, actual: true },
});

const worktree = (target: string, foreign: boolean): HealthFinding => ({
  module: "",
  issue: { kind: "danglingWorktree", name: "linked", target, foreign },
});

describe("placeOf", () => {
  it("names the repository alone, and a submodule in brackets after it", () => {
    expect(placeOf("dtv_device", "")).toBe("dtv_device");
    expect(placeOf("dtv_device", "import/libjam")).toBe("dtv_device [import/libjam]");
  });
});

describe("groupFindings", () => {
  it("shows both default GC commands, including the stash protection and graph write", () => {
    const [warning] = groupFindings([{
      module: "nested/lib", issue: { kind: "housekeepingDue", loose: 7000, packs: 1, packBytes: 300 },
    }], "dtv");
    expect(warning?.fixes[0]).toContain("gc.refs/stash.reflogExpireUnreachable=never");
    expect(warning?.fixes[0]).toContain("gc --no-quiet --prune=2.weeks.ago");
    expect(warning?.fixes[1]).toBe("git commit-graph write --reachable --changed-paths --progress");
    expect(warning?.places[0]?.detail).toBe("7000 loose object(s), 1 pack(s), 300 B");
  });

  it("never offers a wildcard as a single safe folder", () => {
    const [warning] = groupFindings([{
      module: "vendor/*", issue: { kind: "unsafeDirectory", path: "/home/user/repo/vendor/*" },
    }], "dtv");
    expect(warning?.fixes).toEqual([]);
    expect(warning?.action?.unavailable).toContain("wildcard");
  });

  it("lists one safe command per distinct agent folder, including the root", () => {
    const unsafe = (module: string, path: string): HealthFinding => ({
      module, issue: { kind: "unsafeDirectory", path },
    });
    const child = unsafe("import/lib", "/home/user/dtv/import/lib");
    const [warning] = groupFindings([
      unsafe("", "/home/user/dtv"), child, child,
      unsafe("other", "/home/user/dtv/it's $(other)"),
    ], "dtv");
    expect(warning?.action?.targets).toEqual(["", "import/lib", "other"]);
    expect(warning?.action?.label).toBe("Trust all 3 folders");
    expect(warning?.fixes).toEqual([
      "git config --global --add safe.directory /home/user/dtv",
      "git config --global --add safe.directory /home/user/dtv/import/lib",
      "git config --global --add safe.directory '/home/user/dtv/it'\\''s $(other)'",
    ]);
  });

  it("has nothing to say about a healthy repository", () => {
    expect(groupFindings([], "dtv_device")).toEqual([]);
  });

  // The second machine: twenty-one repositories, one problem, not twenty-one warnings.
  it("turns the same problem in many submodules into one warning listing them", () => {
    const warnings = groupFindings(
      [ignoreCase(""), ignoreCase("import/libjam"), ignoreCase("import/kors")],
      "dtv_device",
    );
    expect(warnings).toHaveLength(1);
    expect(warnings[0]!.places.map((place) => place.label)).toEqual([
      "dtv_device",
      "dtv_device [import/libjam]",
      "dtv_device [import/kors]",
    ]);
  });

  it("keeps the two directions of a case mismatch apart, because the fix is opposite", () => {
    const warnings = groupFindings(
      [
        ignoreCase(""),
        { module: "x", issue: { kind: "ignoreCaseMismatch", configured: true, actual: false } },
      ],
      "repo",
    );
    expect(warnings).toHaveLength(2);
    expect(warnings.map((warning) => warning.fixes[0])).toEqual([
      "git config core.ignoreCase true",
      "git config core.ignoreCase false",
    ]);
  });

  it("offers repair for a worktree path from another system and prune for a folder that is gone", () => {
    const foreign = groupFindings([worktree("/home/user/work/wt/.git", true)], "repo")[0]!;
    const gone = groupFindings([worktree("E:/Work/wt/.git", false)], "repo")[0]!;
    expect(foreign.fixes.join(" ")).toContain("git worktree repair");
    expect(gone.fixes.join(" ")).toContain("git worktree prune");
    expect(gone.action?.id).toBe(PRUNE_WORKTREES);
    expect(foreign.action).toBeUndefined();
  });

  it("lists every missing worktree but prunes each location once", () => {
    const at = (module: string, target: string): HealthFinding => ({
      module, issue: { kind: "danglingWorktree", name: "wt", target, foreign: false },
    });
    const [warning] = groupFindings([at("sub", "/a/.git"), at("sub", "/b/.git"), at("", "/c/.git")], "repo");
    expect(warning!.places.map((place) => place.detail)).toEqual(["/a/.git", "/b/.git", "/c/.git"]);
    expect(warning!.action?.targets).toEqual(["sub", ""]);
    expect(warning!.action?.label).toBe("Prune (2)…");
  });

  it("shows where each broken path points, next to the place it belongs to", () => {
    const [warning] = groupFindings([worktree("E:/Work/wt/.git", false)], "repo");
    expect(warning!.places[0]!.detail).toBe("E:/Work/wt/.git");
  });

  it("puts broken paths before a setting that is merely wrong", () => {
    const warnings = groupFindings(
      [ignoreCase(""), worktree("E:/Work/wt/.git", false)],
      "repo",
    );
    expect(warnings[0]!.id).toMatch(/^danglingWorktree/);
  });

  it("gives a warning the same id however many places it covers, so Ignore sticks", () => {
    const one = groupFindings([ignoreCase("")], "repo")[0]!;
    const many = groupFindings([ignoreCase(""), ignoreCase("a"), ignoreCase("b")], "repo")[0]!;
    expect(one.id).toBe(many.id);
  });

  it("links to the documentation of the problem", () => {
    const [warning] = groupFindings([ignoreCase("")], "repo");
    expect(warning!.docs).toMatch(/^https:\/\/git-scm\.com\//);
  });

  // import/kors: a recorded commit that was never fetched is a state, not an internal error.
  it("offers to fetch in every submodule whose recorded commit is missing", () => {
    const missing = (module: string): HealthFinding => ({
      module,
      issue: { kind: "missingModuleCommit", commit: "20483bd723e2be25a60f7b2bf74016a444a16df0" },
    });
    const [warning] = groupFindings([missing("import/kors"), missing("import/libjam")], "dtv");

    expect(warning!.title).toBe("Submodule commit is not available locally");
    expect(warning!.fixes).toEqual(["git fetch --progress --prune"]);
    expect(warning!.body).toContain("tracked remote");
    expect(warning!.places[0]).toEqual({ scope: "Submodule", label: "dtv [import/kors]", detail: "20483bd723" });
    expect(warning!.action).toEqual({
      id: "fetch-modules",
      label: "Fetch in 2 submodules",
      targets: ["import/kors", "import/libjam"],
    });
  });
});

describe("visibleWarnings", () => {
  const warnings = groupFindings(
    [ignoreCase(""), worktree("E:/Work/wt/.git", false)],
    "repo",
  );

  it("leaves out what was ignored for this repository", () => {
    const ignored = new Set([warnings[0]!.id]);
    expect(visibleWarnings(warnings, ignored, new Set()).map((w) => w.id)).toEqual([
      warnings[1]!.id,
    ]);
  });

  it("leaves out what was put off until the repository is opened again", () => {
    const later = new Set([warnings[1]!.id]);
    expect(visibleWarnings(warnings, new Set(), later).map((w) => w.id)).toEqual([
      warnings[0]!.id,
    ]);
  });
});

describe("the gc expiry", () => {
  it("offers two weeks first, as git does, and nothing shorter is silent", () => {
    expect(GC_PRUNE[0]?.[0]).toBe("twoWeeks");
    expect(gcPruneWarning("twoWeeks")).toBeNull();
    for (const [prune] of GC_PRUNE.slice(1)) expect(gcPruneWarning(prune)).toContain("cannot be undone");
  });

  it("names how short the expiry is", () => {
    expect(gcPruneWarning("now")).toContain("every unreachable object");
    expect(gcPruneWarning("oneDay")).toContain("older than 1 day");
    expect(gcPruneWarning("now")).toContain("reflog");
  });

  it("keeps the destructive selections independent and warns about immediate pruning", () => {
    expect(gcWarning(gcOptions("twoWeeks", []))).toBeNull();
    const options = gcOptions("twoWeeks", [GC_LOST]);
    expect(options).toMatchObject({ clearLostCommits: true, clearStashes: false, clearRecoveryStashes: false });
    expect(gcWarning(options)).toContain("other unreachable objects");
    expect(gcWarning(options)).toContain("Cogit recovery stashes will be kept");
  });
});

describe("the stale commit-graph lock", () => {
  const locked: HealthFinding = { module: "", issue: { kind: "staleCommitGraphLock", minutes: 42 } };

  it("is a warning with a button that removes it", () => {
    const [warning] = groupFindings([locked], "cogit");
    expect(warning?.title).toBe("A stale commit-graph lock blocks commit-graph writes");
    expect(warning?.fixes).toEqual([]);
    expect(warning?.action?.id).toBe(CLEAR_COMMIT_GRAPH_LOCK);
    expect(MAINTENANCE[CLEAR_COMMIT_GRAPH_LOCK]?.question).toMatch(/git gc or git commit-graph/);
  });

  it("is what gc and commit-graph writing ask about first", () => {
    const warnings = groupFindings([locked], "cogit");
    expect(maintenanceBlocker(RUN_GC, warnings)?.id).toBe(CLEAR_COMMIT_GRAPH_LOCK);
    expect(maintenanceBlocker(WRITE_COMMIT_GRAPH, warnings)?.id).toBe(CLEAR_COMMIT_GRAPH_LOCK);
    expect(maintenanceBlocker(CLEAR_COMMIT_GRAPH_LOCK, warnings)).toBeNull();
    expect(maintenanceBlocker(RUN_GC, [])).toBeNull();
  });

  it("only sends commit-graph writers to locks in the repositories they will write", () => {
    const warnings = groupFindings([locked, { ...locked, module: "vendor/locked" }], "cogit");
    expect(maintenanceBlocker(WRITE_COMMIT_GRAPH, warnings, ["vendor/ready"])).toBeNull();
    expect(maintenanceBlocker(WRITE_COMMIT_GRAPH, warnings, ["vendor/locked", "vendor/ready"])?.targets)
      .toEqual(["vendor/locked"]);
  });
});
