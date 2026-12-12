import { render } from "svelte/server";
import { afterEach, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS } from "./settings";
import Panel from "../components/layout/SettingsPanel.svelte";

afterEach(() => {
  vi.unstubAllGlobals();
});

it.each([
  ["theme", "Highlight current line in Diff"],
  ["gitConfig", "Global Git defaults"],
  ["network", "Proxy for Cogit"],
  ["auth", "Ask for the master password on startup"],
  ["advancedFiles", "Maximum text diff size"],
  ["commit", "Automatically stash before Rebase"],
  ["git", "Run git gc --auto when idle"],
  ["spelling", "Add Dictionary"],
  ["diff", "Syntax highlighting by file name"],
  ["mergetool", "{mergedTitle}"],
  ["difftool", "Compare staged files with the working tree"],
  ["user-tools", "Import"],
  ["updates", "Automatically download and install updates"],
])("renders the %s preference controls", (start, label) => {
  vi.stubGlobal("document", { activeElement: null });
  vi.stubGlobal("HTMLElement", class {});
  const noop = () => {};
  const page = render(Panel, {
    props: {
      value: DEFAULT_SETTINGS,
      terminals: [],
      keymap: {},
      bindings: [],
      onapply: noop,
      onrevert: noop,
      onusegit: noop,
      onclose: noop,
      ignored: {},
      onunignore: noop,
      start,
      toolbarLayout: [],
      ontoolbar: noop,
    },
  });
  expect(page.body).toContain(label);
});
