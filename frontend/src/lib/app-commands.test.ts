import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import { appCommands, PANEL_TITLES, type AppCommandActions, type AppCommandFacts } from "./app-commands";
import { NOTHING } from "./availability";
import { PANELS } from "./perspectives";
import type { Banner } from "./repo-state";
import { NO_FACTS } from "./toolbar";

/** One spy per key, the same one on every read. */
function spies(): AppCommandActions & Record<string, ReturnType<typeof vi.fn>> {
  const made = new Map<string, ReturnType<typeof vi.fn>>();
  return new Proxy({} as AppCommandActions & Record<string, ReturnType<typeof vi.fn>>, {
    get: (_, key: string) => {
      if (!made.has(key)) made.set(key, vi.fn());
      return made.get(key);
    },
  });
}

const OPEN: AppCommandFacts = {
  context: { ...NOTHING, repository: true, remote: true, commit: true, branch: true },
  toolbar: {
    ...NO_FACTS,
    repository: true,
    remote: true,
    onWorkingTree: true,
    markedUnstaged: ["a.txt"],
    markedStaged: ["b.txt"],
    unstaged: ["a.txt"],
    staged: ["b.txt"],
    commit: "abc",
    head: "abc",
    branch: true,
    upstream: true,
  },
  lastUndo: true,
  aiMessageReason: undefined,
  diffPath: "a.txt",
  branch: true,
  commitOid: "abc",
  flow: { initialised: true, current: true },
  protectedBy: [],
  onHead: true,
  splitCommitBlocked: null,
  worktrees: { removable: true, stale: true },
  conflicts: 1,
  prReason: undefined,
  logPath: true,
  banner: null,
  openCount: 1,
  repositoryTabCount: 2,
  canCycleTabs: true,
  windowLayout: "standard",
};

const CLOSED: AppCommandFacts = {
  ...OPEN,
  context: NOTHING,
  toolbar: NO_FACTS,
  commitOid: null,
  openCount: 0,
  repositoryTabCount: 0,
  canCycleTabs: false,
};

/** The menu's own titles, built in Rust. */
function menuTitles(): Map<string, string> {
  const source = readFileSync(new URL("../../../src-tauri/src/menu/mod.rs", import.meta.url), "utf8");
  return new Map(
    [...source.matchAll(/Entry::(?:Item|Check)\(\s*"([^"]+)",\s*"([^"]+)"/g)].map((match) => [match[1]!, match[2]!]),
  );
}

/** Under a submenu, or a state with a tick there; the palette has to spell the title out. */
const SAID_OTHERWISE = /^(output|panel-|window-layout-|tab-select-|edit-config-|clone$|reveal-log$|commit-message$)/;

const reason = (facts: AppCommandFacts, id: string) =>
  appCommands(facts, spies()).find((command) => command.id === id)?.unavailable;

describe("app commands", () => {
  it("switches to the numbered repository tab and disables unoccupied slots", () => {
    const actions = spies();
    const commands = appCommands(OPEN, actions);
    const second = commands.find(({ id }) => id === "tab-select-2");
    expect(second?.unavailable).toBeUndefined();
    second?.run();
    expect(actions.selectRepositoryTab).toHaveBeenCalledWith(1);
    expect(commands.find(({ id }) => id === "tab-select-3")?.unavailable).toBe("No repository tab at this position");
    expect(commands.find(({ id }) => id === "tab-select-9")?.unavailable).toBe("No repository tab at this position");
  });

  it("marks the active layout and offers Reset Perspective only in Standard", () => {
    for (const windowLayout of ["standard", "log", "workingTree"] as const) {
      const commands = appCommands({ ...OPEN, windowLayout }, spies());
      expect(commands.filter((command) => command.checked).map((command) => command.id)).toEqual([`window-layout-${windowLayout}`]);
      expect(Boolean(commands.find((command) => command.id === "reset-layout")?.unavailable)).toBe(windowLayout !== "standard");
    }
  });

  // The Welcome dialog shows itself at startup only: no command, menu item or key opens it.
  it("has no Welcome command", () => {
    expect(appCommands(OPEN, spies()).map((command) => command.id)).not.toContain("welcome");
  });

  it("has unique ids", () => {
    const ids = appCommands(OPEN, spies()).map((command) => command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  // Copied from the palette literal App.svelte held before it moved here.
  it("keeps the palette's order and titles", () => {
    expect(appCommands(OPEN, spies()).map((command) => [command.id, command.title])).toEqual([
      ["open", "Open Repository…"],
      ["open-ssh", "Add Remote Repository…"],
      ["clone", "Clone Repository…"],
      ["fetch", "Fetch"],
      ["pull", "Pull…"],
      ["pull-defaults", "Pull with Defaults"],
      ["push", "Push…"],
      ["push-defaults", "Push with Defaults"],
      ["stash", "Stash All"],
      ["stash-selection", "Stash Selection"],
      ["tag", "Create Tag…"],
      ["stage", "Stage"],
      ["unstage", "Unstage"],
      ["commit", "Commit Staged"],
      ["commit-amend", "Commit with Amend"],
      ["commit-window", "Commit Window…"],
      ["commit-message", "Go to the Commit Message"],
      ["generate-commit-message", "Generate Commit Message"],
      ["undo", "Undo Last Operation"],
      ["output", "Toggle Output Panel"],
      ["zoom-in", "Zoom In"],
      ["zoom-out", "Zoom Out"],
      ["zoom-reset", "Actual Size"],
      ["copy-path", "Copy the File Path"],
      ["copy-branch", "Copy the Branch Name"],
      ["review-branch", "Review Current Branch…"],
      ["copy-sha", "Copy the Commit SHA"],
      ["rebase-i", "Rebase Commits After This One…"],
      ["flow-init", "Git-Flow: Set Up"],
      ["flow-feature", "Git-Flow: Start Feature…"],
      ["flow-release", "Git-Flow: Start Release…"],
      ["flow-hotfix", "Git-Flow: Start Hotfix…"],
      ["flow-finish", "Git-Flow: Finish This Branch…"],
      ["split-off", "Split Off Files…"],
      ["split-commit", "Split Commit…"],
      ["rollback", "Roll Back Tree To This Commit"],
      ["close", "Close Repository"],
      ["refresh", "Refresh"],
      ["branch", "New Branch…"],
      ["reset-layout", "Reset Perspective"],
      ["overlap", "Toggle Commit Overlap Column"],
      ["avatars", "Toggle Author Avatars"],
      ["hooks", "Manage Hooks…"],
      ["perspective-main", "Perspective: Main"],
      ["perspective-review", "Perspective: Review"],
      ["maximize-panel", "Maximize Panel"],
      ["worktree-add", "Add Worktree…"],
      ["worktree-remove", "Remove Worktree…"],
      ["worktree-prune", "Prune Obsolete Worktrees…"],
      ["sparse-checkout", "Sparse Checkout…"],
      ["apply-patch", "Apply Patch…"],
      ["resolve-conflicts", "Resolve Conflicts…"],
      ["undo-rewrite", "Undo Last Merge / Rebase / Reset…"],
      ["range-diff", "Compare Before and After Rewrite"],
      ["maintenance-gc", "Run Maintenance (gc)…"],
      ["panel-repositories", "Toggle Repositories Panel"],
      ["panel-refs", "Toggle Branches Panel"],
      ["panel-graph", "Toggle Graph Panel"],
      ["panel-files", "Toggle Files Panel"],
      ["panel-commit", "Toggle Commit Message Panel"],
      ["panel-diff", "Toggle Diff Panel"],
      ["panel-worktrees", "Toggle Worktrees Panel"],
      ["window-layout-standard", "Switch to Standard Layout"],
      ["window-layout-log", "Switch to Log Layout"],
      ["window-layout-workingTree", "Switch to Working Tree Layout"],
      ["window-layout-reset", "Reset Layout"],
      ["tab-next", "Next Repository Tab"],
      ["tab-previous", "Previous Repository Tab"],
      ...Array.from({ length: 9 }, (_, index) => [
        `tab-select-${index + 1}`, `Select Repository Tab ${index + 1}`,
      ]),
      ["window-size-1280x800", "Window Size: 1280 × 800"],
      ["window-size-1440x900", "Window Size: 1440 × 900"],
      ["window-size-1600x1000", "Window Size: 1600 × 1000"],
      ["window-size-1920x1080", "Window Size: 1920 × 1080"],
      ["window-size-fit", "Window Size: Fit to Screen"],
      ["palette", "Find Command…"],
      ["check-updates", "Check for Updates…"],
      ["edit-config-repository", "Edit Git Config: Repository"],
      ["edit-config-user", "Edit Git Config: User"],
      ["edit-ignore", "Edit .gitignore…"],
      ["exit", "Exit"],
      ["about", "About Cogit"],
      ["settings", "Preferences…"],
      ["find", "Find Object…"],
      ["pr", "Create Pull Request"],
      ["scan", "Search for Repositories…"],
      ["journal", "Safety Journal…"],
      ["fetch-all", "Fetch All"],
      ["reveal-log", "Reveal Log File"],
      ["copy-pr", "Copy Pull Request Link"],
      ["blame", "Blame This File"],
      ["diff-wrap", "Toggle Wrapped Lines in Diff"],
      ["continue", "Continue Operation In Progress"],
      ["skip", "Skip Commit of Operation In Progress"],
      ["abort", "Abort Operation In Progress"],
    ]);
  });

  // "Commit…" was the Commit window here and an immediate commit in the menu.
  it("calls a command what the native menu calls it", () => {
    const menu = menuTitles();
    expect(menu.size).toBeGreaterThan(50);
    const differ = appCommands(OPEN, spies())
      .filter(({ id, title }) => menu.has(id) && menu.get(id) !== title && !SAID_OTHERWISE.test(id))
      .map(({ id, title }) => [id, title, menu.get(id)]);
    expect(differ).toEqual([]);
    for (const panel of PANELS) expect(menu.get(`panel-${panel}`)).toBe(`${PANEL_TITLES[panel]} Panel`);
  });

  it("runs the action of its own id", () => {
    const actions = spies();
    for (const command of appCommands(OPEN, actions)) {
      command.run();
      if (command.id.startsWith("panel-")) {
        expect(actions.togglePanel).toHaveBeenLastCalledWith(command.id.slice("panel-".length));
      } else if (command.id.startsWith("window-size-")) {
        expect(actions.windowSize).toHaveBeenLastCalledWith(command.id);
      } else if (command.id.startsWith("window-layout-") && command.id !== "window-layout-reset") {
        expect(actions.windowLayout).toHaveBeenLastCalledWith(command.id.slice("window-layout-".length));
      } else if (command.id.startsWith("tab-select-")) {
        expect(actions.selectRepositoryTab).toHaveBeenLastCalledWith(Number(command.id.slice("tab-select-".length)) - 1);
      } else if (["flow-feature", "flow-release", "flow-hotfix"].includes(command.id)) {
        expect(actions.flowStart).toHaveBeenLastCalledWith(command.id.slice("flow-".length));
      } else {
        expect(command.run).toBe(actions[command.id]);
      }
    }
  });

  it("says no repository is open for what needs one", () => {
    for (const id of ["tab-next", "tab-previous"]) {
      expect(reason(CLOSED, id)).toBe("No other repository tab");
    }
    for (const id of ["fetch", "stash-selection", "commit", "close", "refresh", "find", "journal", "fetch-all"]) {
      expect(reason(CLOSED, id), id).toBe("No repository is open");
    }
    for (const id of ["open", "clone", "output", "palette", "settings", "exit"]) {
      expect(reason(CLOSED, id), id).toBeUndefined();
    }
  });

  it("offers everything with a repository, a commit and a remote", () => {
    const blocked = appCommands({ ...OPEN, repositoryTabCount: 9 }, spies()).filter((command) => command.unavailable);
    // Set Up wants Git-Flow not set up yet; the last three want an operation in progress.
    expect(blocked.map((command) => command.id)).toEqual(["flow-init", "continue", "skip", "abort"]);
  });

  it("splits off only a commit no branch holds yet", () => {
    expect(reason({ ...OPEN, commitOid: null }, "split-off")).toBe("Select a commit first");
    expect(reason({ ...OPEN, protectedBy: ["main", "dev"] }, "split-off")).toBe("Already on main, dev");
    expect(reason(OPEN, "split-off")).toBeUndefined();
    expect(reason({ ...OPEN, splitCommitBlocked: "Already on main" }, "split-commit")).toBe("Already on main");
    expect(reason(OPEN, "split-commit")).toBeUndefined();
  });

  it("rewrites history only at a commit of the checked-out branch", () => {
    const elsewhere = { ...OPEN, onHead: false };
    expect(reason(elsewhere, "split-off")).toBe("Not on the current branch");
    expect(reason({ ...elsewhere, splitCommitBlocked: "Not on the first-parent history" }, "split-commit")).toBe(
      "Not on the first-parent history",
    );
    expect(reason(elsewhere, "rebase-i")).toBe("Not on the current branch");
  });

  it("starts Git-Flow branches only once it is set up", () => {
    const fresh = { ...OPEN, flow: { initialised: false, current: false } };
    expect(reason(fresh, "flow-init")).toBeUndefined();
    expect(reason(fresh, "flow-feature")).toBe("Set up Git-Flow first");
    expect(reason(fresh, "flow-finish")).toBe("Not on a Git-Flow branch");
    expect(reason(OPEN, "flow-init")).toBe("Already set up");
    expect(reason(OPEN, "flow-hotfix")).toBeUndefined();
  });

  const banner = (actions: Banner["actions"]): Banner => ({ title: "", detail: "", severity: "info", actions });

  it("continues and skips only where the banner does", () => {
    const rebasing = { ...OPEN, banner: banner(["continue", "skip", "abort"]) };
    const merging = { ...OPEN, banner: banner(["abort"]) };
    for (const id of ["continue", "skip"]) {
      expect(reason(OPEN, id)).toBe("Nothing is in progress");
      expect(reason(rebasing, id)).toBeUndefined();
      expect(reason(merging, id)).toBe(`The operation in progress has no ${id}`);
    }
  });

  it("aborts only what the banner can abort", () => {
    expect(reason(OPEN, "abort")).toBe("Nothing is in progress");
    expect(reason({ ...OPEN, banner: banner(["continue"]) }, "abort")).toBe("Nothing is in progress");
    expect(reason({ ...OPEN, banner: banner(["abort"]) }, "abort")).toBeUndefined();
    expect(reason({ ...OPEN, banner: banner(["resetBisect"]) }, "abort")).toBeUndefined();
  });
});
