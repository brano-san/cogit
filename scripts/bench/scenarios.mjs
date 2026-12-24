// The scenarios, in the order a cold run meets them. The clock runs only inside `measure`;
// `prep` and `reset` put the state back so every run sees the same thing (page.mjs has the
// definition of done).
//
// A target is { sel, text?, exact?, index?, child?, section? }: the element matching `sel`
// (whose text contains `text`, or the `index`-th), inside a Files pane headed `section`,
// and optionally its descendant `child`.

import { PORT } from "./app.mjs";
import { connect } from "./cdp.mjs";
import { PAGE } from "./page.mjs";

const COMMITS = `.scroll[aria-label="Commits"] [data-ref^="commit:"]`;
const GRAPH_ROWS = `document.querySelectorAll('${COMMITS}').length > 0`;
const REF_ROWS = `document.querySelectorAll('[role="treeitem"]').length > 0`;
const FILE_ROWS = `document.querySelectorAll('.pane button.row').length > 0`;
const ALL = ["small", "medium", "large", "submodules", "dirty"];
/** medium and large with a commit-graph file: graph scenarios only, asked for with --sets. */
const GRAPH_CG = ["medium-cg", "large-cg"];

const COMMIT_ROW = (index) => ({ sel: COMMITS, index });
const REPO_ROW = (name) => ({ sel: `.wrapper .row`, text: name, exact: ".name" });
// A closed repository keeps its row, dimmed; the row has no close button, only the menu.
const OPEN_REPO_ROW = (name) => ({ sel: `.wrapper .row:not(.closed)`, text: name, exact: ".name" });
const REF_GROUP = (label, child) => ({ sel: `[role="treeitem"].group`, text: label, child });
// The name, not the row centre: the row's Stage and Discard buttons sit there on hover.
const FILE_ROW = (name, section) => ({ sel: `.pane button.row`, text: name, section, child: ".name" });
const FILTER_FILES = `input[placeholder="File Filter"]`;
const FILTER_REFS = `input[aria-label="Filter references"]`;
const WORKTREE_ROW = (index) => ({ sel: `[aria-label="Worktrees"] [role="option"]`, index });
const HEAVY = { quiet: 400, timeout: 180_000 };

/** The Working Tree row exists only while the list is scrolled to its top. */
/** Space on the focused row marks it, and Local ▸ Stage and Unstage act on the marked rows
    alone: the one way to act on a single file every build of the A/B has (row buttons went, #28). */
async function markFile(ctx, name, section) {
  await ctx.prep.click(FILE_ROW(name, section), { quiet: 150 });
  await ctx.prep.key("Space", { quiet: 150 });
}

/** Clicks a file of the dirty set brought up by the filter first: sorted by name (#33), the
    list puts small.txt and image.bin below 1 500 others, past what the virtual list draws. */
async function openFile(ctx, name, opts) {
  await ctx.prep.input(FILTER_FILES, name);
  return ctx.prep.click(FILE_ROW(name), opts);
}

async function workingTree(ctx) {
  await ctx.prep.run(`(() => { document.querySelector('.scroll[aria-label="Commits"]').scrollTop = 0; })()`);
  await ctx.prep.click({ sel: "button.row.header" });
}

async function setGroup(ctx, label, open, kind = "group") {
  const row = { sel: `[role="treeitem"].${kind}`, text: label };
  const expanded = await ctx.attr(row, "aria-expanded");
  if (expanded !== String(open)) await ctx.prep.click({ ...row, child: "button.disclosure" });
}

/** How the Repositories row learns whether there is anything to pull: `pull_probe`
    (`ls-remote`, no write) where the build has it, else `background_fetch` + `repo_pulse`,
    which is what came before it (R-354). The same scenario measures both sides of the A/B. */
const PULL_CHECK = (root) => `(async () => {
  const I = window.__TAURI_INTERNALS__;
  try {
    await I.invoke("pull_probe", { root: ${JSON.stringify(root)} });
  } catch (err) {
    if (!String(err).includes("not found")) throw err;
    await I.invoke("background_fetch", { root: ${JSON.stringify(root)} });
    await I.invoke("repo_pulse", { root: ${JSON.stringify(root)} });
  }
})()`;

/** The tick box of a Branches row: `input.tick-box` since the light box, `input.box` before. */
const TICK_BOX = "input.tick-box, input.box";
/** A branch leaf: `feature/003` sits under the folder `feature`, labelled `003`. */
const BRANCH_BOX = { sel: `[role="treeitem"].local`, text: "003", exact: ".label", child: TICK_BOX };

const pause = (ms) => new Promise((ok) => setTimeout(ok, ms));

/** `steps` wheel notches of `delta` px over the list `selector`, a frame apart. The samples:
    the whole scroll until the page settles (`longest`: the longest frame), how many frames
    took longer than two, how many KB the JS heap grew (no collection in between), and how
    many layout and style passes it cost. */
async function wheel(ctx, selector, steps, delta) {
  const cdp = ctx.cdp;
  const at = await cdp.eval(`(() => { const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await cdp.send("Performance.enable");
  const metrics = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
  await cdp.send("HeapProfiler.collectGarbage").catch(() => {});
  const before = await metrics();
  await cdp.eval(`(() => { const gaps = (window.__wheelGaps = []); let last = performance.now(); window.__wheelOn = true; const tick = (t) => { gaps.push(t - last); last = t; if (window.__wheelOn) requestAnimationFrame(tick); }; requestAnimationFrame(tick); })()`);
  const started = Date.now();
  for (let i = 0; i < steps; i += 1) {
    await cdp.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: delta });
    await pause(16);
  }
  await cdp.eval("window.__bench.idle(150, 15000)");
  const total = Date.now() - started - 150;
  const gaps = await cdp.eval("(() => { window.__wheelOn = false; return window.__wheelGaps.slice(1); })()");
  const after = await metrics();
  const grown = (key) => (after[key] ?? 0) - (before[key] ?? 0);
  const longest = Math.max(0, ...gaps);
  return {
    "graph.wheel": { total, longest },
    "graph.wheel.slow-frames": { total: gaps.filter((gap) => gap > 33.4).length, longest },
    "graph.wheel.heap-kb": { total: Math.round(grown("JSHeapUsedSize") / 1024) },
    // Every layout and style pass of the scroll, forced ones included.
    "graph.wheel.layouts": { total: grown("LayoutCount") },
    "graph.wheel.style-recalcs": { total: grown("RecalcStyleCount") },
  };
}

export const SCENARIOS = [
  {
    id: "commit.sort-files",
    group: "Commit window",
    title: "сортировка 2 003 изменённых файлов по имени",
    sets: ["dirty"],
    async prep(ctx) {
      await ctx.prep.run(`(async () => {
        const I = window.__TAURI_INTERNALS__;
        const norm = p => p.replaceAll('\\\\', '/').toLowerCase();
        const root = ${JSON.stringify(ctx.repo)};
        const repo = (await I.invoke('repositories')).find(r => norm(r.root) === norm(root))?.repo;
        if (repo === undefined) throw new Error('benchmark repository not open');
        await I.invoke('open_commit_window', {repo, root, paths: []});
      })()`);
      const deadline = Date.now() + 30000;
      while (Date.now() < deadline) {
        const targets = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json());
        const target = targets.find((t) => t.type === "page" && t.url.includes("commit.html"));
        if (target) {
          ctx.commitPage = await connect(target.webSocketDebuggerUrl);
          await ctx.commitPage.eval(PAGE);
          await ctx.commitPage.eval(`window.__bench.run(async () => {
            const deadline = performance.now() + 20000;
            while (!document.querySelector('.table .row')) {
              if (performance.now() > deadline) throw new Error('commit rows not loaded');
              await new Promise(ok => setTimeout(ok, 50));
            }
            [...document.querySelectorAll('label.radio')].find(el => el.textContent.includes('Local Changes')).click();
          })`);
          const count = await ctx.commitPage.eval("document.querySelector('.count')?.textContent");
          if (!count?.startsWith("2003 files")) throw new Error(`unexpected commit workload: ${count}`);
          return;
        }
        await pause(50);
      }
      throw new Error("commit window did not appear");
    },
    async measure(ctx) {
      const cdp = ctx.commitPage;
      const before = await cdp.eval(`document.querySelector('.table .row')?.textContent`);
      // WebView2 may not deliver CDP mouse input on a hidden desktop.
      // Time the actual button handler and rendering; OS input dispatch is excluded.
      const sample = await cdp.eval(`window.__bench.run(() => {
        const button = window.__bench.locate({sel: '.thead button.head-button', text: 'Name'});
        if (!button) throw new Error('commit sort header missing');
        button.click();
      }, 150, 30000)`);
      const after = await cdp.eval(`document.querySelector('.table .row')?.textContent`);
      if (!before || !after || before === after) throw new Error("commit sort did not change the first rendered row");
      return sample;
    },
    async reset(ctx) {
      if (ctx.commitPage) {
        await ctx.commitPage.eval(`window.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape'}))`).catch(() => {});
        ctx.commitPage.close();
        ctx.commitPage = null;
      }
    },
  },
  {
    id: "repo.open",
    group: "Репозиторий",
    title: "открытие",
    sets: [...ALL, ...GRAPH_CG],
    async prep(ctx) {
      if (!(await ctx.exists(OPEN_REPO_ROW(ctx.set)))) return;
      await ctx.prep.click(OPEN_REPO_ROW(ctx.set), { quiet: 300 });
      await ctx.prep.menu("close", { quiet: 300 });
    },
    async measure(ctx) {
      const r = await ctx.measure.run(ctx.dropScript(ctx.repo), { quiet: 300, probes: { graph: GRAPH_ROWS, refs: REF_ROWS } });
      return {
        "repo.open": r,
        "graph.first-screen": { total: r.marks.graph ?? r.total },
        "graph.full-layout": { total: r.byCommand.load_commits?.lastEnd ?? r.total, ipc: r.byCommand.load_commits?.ms ?? 0 },
        "branches.load": { total: r.marks.refs ?? r.total },
      };
    },
  },
  {
    id: "commit.select",
    group: "Коммит",
    title: "выбор коммита",
    sets: ALL,
    measure: (ctx) => ctx.measure.click(COMMIT_ROW(3 + (ctx.iteration % 10))),
  },
  {
    id: "commit.next",
    group: "Коммит",
    title: "соседний коммит (↓)",
    sets: ALL,
    prep: (ctx) => ctx.prep.click(COMMIT_ROW(2 + (ctx.iteration % 10))),
    measure: (ctx) => ctx.measure.key("ArrowDown"),
  },
  {
    id: "graph.scroll",
    group: "Граф",
    title: "прокрутка на 1 000 строк",
    sets: ["medium", "large", ...GRAPH_CG],
    measure: (ctx) =>
      ctx.measure.run(`(() => { document.querySelector('.scroll[aria-label="Commits"]').scrollTop = ${((ctx.iteration % 4) + 1) * 24000}; })()`),
    reset: (ctx) => ctx.prep.run(`(() => { document.querySelector('.scroll[aria-label="Commits"]').scrollTop = 0; })()`),
  },
  {
    // The wheel, not a jump: about 120 notches as a hand gives them, a frame apart. What a
    // jump hides shows here: frames the page missed while rows came and went, and the heap
    // the scroll left behind (doc/15-benchmark.md).
    id: "graph.wheel",
    group: "Граф",
    title: "прокрутка колесом, 120 шагов по 40 px",
    sets: ["medium", "large", ...GRAPH_CG],
    measure: (ctx) => wheel(ctx, ".scroll[aria-label=\"Commits\"]", 120, 40),
    reset: (ctx) => ctx.prep.run(`(() => { document.querySelector('.scroll[aria-label="Commits"]').scrollTop = 0; })()`),
  },
  {
    id: "branches.expand",
    group: "Branches",
    title: "раскрытие группы",
    sets: ["medium", "large"],
    prep: (ctx) => setGroup(ctx, "Local", false),
    measure: (ctx) => ctx.measure.click(REF_GROUP("Local", "button.disclosure")),
  },
  {
    id: "branches.filter",
    group: "Branches",
    title: "фильтр",
    sets: ["medium", "large"],
    measure: (ctx) => ctx.measure.input(FILTER_REFS, "feature/01"),
    reset: (ctx) => ctx.prep.input(FILTER_REFS, ""),
  },
  {
    id: "graph.tick-branch",
    group: "Граф",
    title: "отметка ветки в Branches",
    sets: ["medium", "large", ...GRAPH_CG],
    async prep(ctx) {
      await setGroup(ctx, "Local", true);
      await setGroup(ctx, "feature", true, "folder");
    },
    measure: (ctx) => ctx.measure.click(BRANCH_BOX, HEAVY),
    reset: (ctx) => ctx.prep.click(BRANCH_BOX, HEAVY),
  },
  {
    id: "graph.tick-tags",
    group: "Граф",
    title: "отметка группы тегов",
    sets: ["medium", "large", ...GRAPH_CG],
    measure: (ctx) => ctx.measure.click(REF_GROUP("Tags", TICK_BOX), HEAVY),
    reset: (ctx) => ctx.prep.click(REF_GROUP("Tags", TICK_BOX), HEAVY),
  },
  {
    id: "files.status",
    group: "Files",
    title: "статус рабочей копии (Refresh)",
    sets: ALL,
    prep: workingTree,
    measure: (ctx) => ctx.measure.menu("refresh", HEAVY),
  },
  {
    id: "files.filter",
    group: "Files",
    title: "фильтр по имени",
    sets: ["dirty", "medium"],
    prep: workingTree,
    measure: (ctx) => ctx.measure.input(FILTER_FILES, "file001"),
    reset: (ctx) => ctx.prep.input(FILTER_FILES, ""),
  },
  {
    id: "files.toggle-tree",
    group: "Files",
    title: "дерево ↔ плоский список",
    sets: ["dirty"],
    async prep(ctx) {
      await workingTree(ctx);
      if ((await ctx.attr({ sel: `button[aria-label="Show Directories"]` }, "aria-pressed")) === "true") {
        await ctx.prep.click({ sel: `button[aria-label="Show Flat List"]` });
      }
    },
    measure: (ctx) => ctx.measure.click({ sel: `button[aria-label="Show Directories"]` }),
    reset: (ctx) => ctx.prep.click({ sel: `button[aria-label="Show Flat List"]` }),
  },
  {
    id: "files.content-search",
    group: "Files",
    title: "поиск по содержимому (только IPC — в интерфейсе нет)",
    sets: ["medium", "dirty"],
    measure: (ctx) => ctx.measure.run(ctx.searchScript("revision 42"), HEAVY),
  },
  {
    id: "diff.small",
    group: "Diff",
    title: "маленький файл",
    sets: ["dirty"],
    async prep(ctx) {
      await workingTree(ctx);
      await openFile(ctx, "file0000.txt");
      await ctx.prep.input(FILTER_FILES, "small.txt");
    },
    measure: (ctx) => ctx.measure.click(FILE_ROW("small.txt")),
    reset: (ctx) => ctx.prep.input(FILTER_FILES, ""),
  },
  {
    id: "diff.big",
    group: "Diff",
    title: "файл на 10 000 строк",
    sets: ["dirty"],
    async prep(ctx) {
      await workingTree(ctx);
      await openFile(ctx, "small.txt");
      await ctx.prep.input(FILTER_FILES, "big.txt");
    },
    measure: (ctx) => ctx.measure.click(FILE_ROW("big.txt"), HEAVY),
    reset: (ctx) => ctx.prep.input(FILTER_FILES, ""),
  },
  {
    id: "diff.binary",
    group: "Diff",
    title: "бинарный файл",
    sets: ["dirty"],
    async prep(ctx) {
      await workingTree(ctx);
      await openFile(ctx, "small.txt");
      await ctx.prep.input(FILTER_FILES, "image.bin");
    },
    measure: (ctx) => ctx.measure.click(FILE_ROW("image.bin")),
    reset: (ctx) => ctx.prep.input(FILTER_FILES, ""),
  },
  {
    id: "diff.submodule",
    group: "Diff",
    title: "submodule",
    sets: ["submodules"],
    async prep(ctx) {
      await ctx.prep.click(COMMIT_ROW(0));
      await workingTree(ctx);
    },
    measure: (ctx) => ctx.measure.click(FILE_ROW("leaf0")),
  },
  {
    id: "changes.stage-one",
    group: "Изменения",
    title: "stage 1 файла",
    sets: ["dirty", "small"],
    async prep(ctx) {
      if (ctx.set === "small") await ctx.git.modify("src/d00/file0000.txt");
      await workingTree(ctx);
      await markFile(ctx, "file0000.txt", "Unstaged");
    },
    measure: (ctx) => ctx.measure.menu("stage"),
    async reset(ctx) {
      await markFile(ctx, "file0000.txt", "Staged");
      await ctx.prep.menu("unstage", { quiet: 300 });
      if (ctx.set === "small") await ctx.git.restore("src/d00/file0000.txt");
    },
  },
  {
    id: "changes.unstage-one",
    group: "Изменения",
    title: "unstage 1 файла",
    sets: ["dirty"],
    async prep(ctx) {
      await workingTree(ctx);
      await markFile(ctx, "file0000.txt", "Unstaged");
      await ctx.prep.menu("stage", { quiet: 300 });
      await markFile(ctx, "file0000.txt", "Staged");
    },
    measure: (ctx) => ctx.measure.menu("unstage"),
  },
  {
    id: "changes.stage-all",
    group: "Изменения",
    title: "stage всех (2 003 файла)",
    sets: ["dirty"],
    runs: 6,
    prep: workingTree,
    measure: (ctx) => ctx.measure.click({ sel: `.pane .heading button.act`, text: "Stage all" }, HEAVY),
    reset: (ctx) => ctx.prep.click({ sel: `.pane .heading button.act`, text: "Unstage all" }, HEAVY),
  },
  {
    id: "changes.unstage-all",
    group: "Изменения",
    title: "unstage всех (2 003 файла)",
    sets: ["dirty"],
    runs: 6,
    async prep(ctx) {
      await workingTree(ctx);
      await ctx.prep.click({ sel: `.pane .heading button.act`, text: "Stage all" }, HEAVY);
    },
    measure: (ctx) => ctx.measure.click({ sel: `.pane .heading button.act`, text: "Unstage all" }, HEAVY),
  },
  {
    id: "changes.commit",
    group: "Изменения",
    title: "commit (1 файл, Ctrl+Enter)",
    sets: ["small", "medium"],
    async prep(ctx) {
      await ctx.git.stage("src/d01/file0001.txt");
      await workingTree(ctx);
      await ctx.prep.input(`textarea[aria-label="Commit message"]`, `bench commit ${ctx.iteration}`);
      await ctx.prep.focus(`textarea[aria-label="Commit message"]`);
    },
    measure: (ctx) => ctx.measure.key("Enter", { modifiers: 2 }),
    reset: (ctx) => ctx.git.undoCommit("src/d01/file0001.txt"),
  },
  {
    id: "changes.stash",
    group: "Изменения",
    title: "stash (1 файл)",
    sets: ["small"],
    async prep(ctx) {
      await ctx.git.modify("src/d02/file0002.txt");
      await ctx.prep.menu("stash");
      await ctx.prep.type("bench");
    },
    measure: (ctx) => ctx.measure.key("Enter"),
    reset: (ctx) => ctx.git.stashPop("src/d02/file0002.txt"),
  },
  {
    id: "net.fetch",
    group: "Сеть (локальный remote)",
    title: "fetch",
    sets: ["network"],
    prep: (ctx) => ctx.git.remoteCommit(),
    measure: (ctx) => ctx.measure.menu("fetch", HEAVY),
    mustSucceed: ["fetch"],
  },
  {
    id: "net.pull",
    group: "Сеть (локальный remote)",
    title: "pull",
    sets: ["network"],
    prep: (ctx) => ctx.git.remoteCommit(),
    measure: (ctx) => ctx.measure.menu("pull", HEAVY),
    mustSucceed: ["pull"],
  },
  {
    id: "net.pull-check",
    group: "Сеть (локальный remote)",
    title: "есть ли что забрать (строка Repositories)",
    sets: ["network"],
    prep: (ctx) => ctx.git.remoteCommit(),
    measure: (ctx) => ctx.measure.run(PULL_CHECK(ctx.repo), HEAVY),
  },
  {
    id: "net.push",
    group: "Сеть (локальный remote)",
    title: "push",
    sets: ["network"],
    prep: (ctx) => ctx.git.localCommit(),
    measure: (ctx) => ctx.measure.menu("push", HEAVY),
    mustSucceed: ["push"],
    verify: (ctx) => ctx.git.pushed(),
  },
  {
    id: "ui.context-menu",
    group: "Интерфейс",
    title: "контекстное меню коммита (до показа меню)",
    sets: ["medium", "large", "published", "published-nograph"],
    measure: (ctx) => ctx.measure.rightClick(COMMIT_ROW(4 + (ctx.iteration % 5)), { until: "popup_context_menu" }),
    reset: (ctx) => ctx.dismissNativeMenu(),
  },
  {
    id: "ui.preferences",
    group: "Интерфейс",
    title: "открытие Preferences",
    sets: ["medium"],
    measure: (ctx) => ctx.measure.menu("settings"),
    reset: (ctx) => ctx.prep.key("Escape"),
  },
  {
    id: "ui.theme",
    group: "Интерфейс",
    title: "смена темы",
    sets: ["medium"],
    async prep(ctx) {
      await ctx.prep.menu("settings");
      // "Theme & Colours" before the American spelling (#17), "Theme & Colors" after it.
      await ctx.prep.click({ sel: `button.nav-row`, text: "Theme & Colo" });
    },
    measure: (ctx) => ctx.measure.select(`.dialog select, select`, ctx.iteration % 2 === 0 ? "light" : "dark"),
    reset: (ctx) => ctx.prep.key("Escape"),
  },
  {
    id: "repo.switch",
    group: "Репозиторий",
    title: "переключение между репозиториями",
    sets: ["medium", "large", "dirty", ...GRAPH_CG],
    async prep(ctx) {
      await ctx.ensureOpen("small");
      await ctx.prep.click(REPO_ROW("small"), { quiet: 300 });
    },
    measure: (ctx) => ctx.measure.click(REPO_ROW(ctx.set), { quiet: 300, probes: { files: FILE_ROWS, refs: REF_ROWS } }),
  },
  {
    id: "repo.open-submodule",
    group: "Репозиторий",
    title: "открытие submodule",
    sets: ["submodules"],
    async prep(ctx) {
      // Every row with submodules has a triangle now; only this one's tree is the one to open.
      const toggle = { ...REPO_ROW("submodules"), child: `button.disclosure[aria-label="Show submodules"]` };
      if (await ctx.exists(toggle)) await ctx.prep.click(toggle);
    },
    measure: (ctx) => ctx.measure.click({ sel: `.row.module`, text: "libjam" }, { quiet: 300 }),
    reset: (ctx) => ctx.prep.click(REPO_ROW("submodules"), { quiet: 300 }),
  },
  {
    id: "repo.open-worktree",
    group: "Репозиторий",
    title: "переключение на worktree",
    sets: ["medium"],
    measure: (ctx) => ctx.measure.doubleClick({ sel: `[aria-label="Worktrees"] [role="option"]`, text: "medium-worktree" }, { quiet: 300 }),
    reset: (ctx) => ctx.prep.doubleClick(WORKTREE_ROW(0), { quiet: 300 }),
  },
  {
    id: "repo.close",
    group: "Репозиторий",
    title: "закрытие",
    sets: ALL,
    measure: (ctx) => ctx.measure.menu("close", { quiet: 300 }),
    reset: (ctx) => ctx.prep.run(ctx.dropScript(ctx.repo), { quiet: 300 }),
  },
];
