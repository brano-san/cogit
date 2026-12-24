import { PLACEHOLDERS } from "./user-commands";
import { GIT_FIELDS } from "./repo-settings";
import { prettyKeys } from "$lib/keymap";
import { DEFAULT_SETTINGS, needsRestart, type GraphColumn, type Settings } from "./settings";
import { ON_MAC } from "./platform";

export type FieldKey = keyof Settings | "keymap" | "suppressions" | "toolbar" | "network" | "gitConfig";

/** Rows that show something other than a setting: the keymap, the hidden-dialogs list,
    the toolbar layout (kept with the toolbar's own choices), the global Git config's
    network keys (F-942). */
export function isSetting(key: FieldKey): key is keyof Settings {
  return key !== "keymap" && key !== "suppressions" && key !== "toolbar" && key !== "network" && key !== "gitConfig";
}

export interface Field {
  key: FieldKey;
  label: string;
  hint?: string;
  /** Words the user might search for that the label does not contain. */
  keywords?: string[];
  /** The option this one only makes sense under. Indenting a row in the markup is a
      claim about behaviour, and this is what makes the claim true (R-117). */
  dependsOn?: keyof Settings;
  /** Same, for an option about a graph column: off while that column is hidden. */
  dependsOnColumn?: GraphColumn;
}

export interface Group {
  title: string;
  fields: Field[];
}

export interface Category {
  id: string;
  title: string;
  parent?: string;
  groups: Group[];
  /** Shown in the footer while this category is open. */
  note?: string;
}

/** Headings carry no fields; the tree needs them so a child has a path to show under. */
const heading = (id: string, title: string): Category => ({ id, title, groups: [] });

export const CATEGORIES: Category[] = [
  heading("commands", "Commands"),
  {
    id: "git",
    title: "General",
    parent: "commands",
    groups: [
      {
        title: "Branches",
        fields: [
          {
            key: "refsShowPseudoRefs",
            label: "Show ORIG_HEAD, MERGE_HEAD and other pseudo-refs in Other Refs",
            hint: "Off: Other Refs lists only real refs under refs/. Repository ▸ Compare Before and After Rewrite and Undo Last Merge / Rebase / Reset use ORIG_HEAD either way.",
            keywords: ["orig_head", "merge_head", "fetch_head", "cherry_pick_head", "rebase_head", "pseudo", "other refs", "refs"],
          },
        ],
      },
      {
        title: "Background commands",
        fields: [
          { key: "pollClosed", label: "Check closed repositories for local changes", hint: "Refresh closed repository markers every minute without a watcher." },
          { key: "idleGc", label: "Run git gc --auto when idle", hint: "Check the current repository after five idle minutes, at most once an hour." },
        ],
      },
      {
        title: "Pull",
        fields: [
          {
            key: "backgroundFetchMinutes",
            label: "Fetch from the remotes in the background",
            hint: "Fetches every remote quietly at this interval, so remote branches and the pull arrows in Repositories stay current. Use 0 to turn it off. Never asks for credentials; a remote that cannot be reached shows ? instead.",
            keywords: ["fetch", "background", "interval", "remote", "pull", "arrow"],
          },
        ],
      },
      {
        title: "Push",
        fields: [
          {
            key: "protectedBranches",
            label: "Protected branches",
            hint: "A force push to a remote branch with one of these names asks first. Separate the names with commas; release/* covers release/1.0.",
            keywords: ["force", "push", "protect", "lease", "main", "master", "develop"],
          },
          {
            key: "fetchStaleHours",
            label: "Call the last fetch old after",
            hint: "Past this, the Push dialog says its status is as of the last fetch and offers Fetch first.",
            keywords: ["fetch", "stale", "old", "status", "push", "ahead", "behind", "hours", "days"],
          },
        ],
      },
      {
        title: "Git",
        fields: [
          {
            key: "gitPath",
            label: "Git executable",
            hint: ON_MAC ? "Leave as `git` to search PATH, Homebrew, and the Xcode developer tools." : "Leave as `git` to use the one on PATH.",
            keywords: ["binary", "path", "executable"],
          },
        ],
      },
    ],
  },
  {
    id: "commit",
    title: "Commit",
    parent: "commands",
    groups: [
      {
        title: "Commit Message",
        fields: [
          { key: "emptyIndex", label: "If nothing is staged", hint: "Choose which local changes to select in the Commit window." },
          { key: "autoStash", label: "Automatically stash tracked changes", hint: "For Pull, Merge and Cherry-pick. Conflicting changes stay in the stash." },
          { key: "rebaseAutoStash", label: "Automatically stash before Rebase", hint: "Pass --autostash on Rebase. Otherwise Git uses its own settings." },
          { key: "messageGuides", label: "Message guides", hint: "Show column guides in the commit message field.", keywords: ["subject", "body", "ruler"] },
          { key: "messageSubjectColumn", label: "Subject column", dependsOn: "messageGuides", hint: "Warn when the first line exceeds this column.", keywords: ["length", "ruler"] },
          { key: "messageBodyColumn", label: "Body column", dependsOn: "messageGuides", hint: "Mark the suggested width of the message body.", keywords: ["length", "ruler"] },
          { key: "commitComments", label: "Comment lines", hint: "Strip lines that start with the Git comment prefix. The default prefix is #.", keywords: ["cleanup", "commentChar", "template"] },
        ],
      },
      {
        title: "Message prefix from the branch",
        fields: [
          {
            key: "commitPrefixPattern",
            label: "Branch pattern",
            hint: "A regular expression over the current branch name, for example ^(?:feature|bugfix)/([A-Z]+-\\d+). On a matching branch an empty commit message starts with the prefix. Empty: no prefix. Repository ▸ Settings ▸ Commit can override it.",
            keywords: ["commit", "message", "prefix", "branch", "regex", "regular expression", "ticket", "jira", "issue"],
          },
          {
            key: "commitPrefixTemplate",
            label: "Prefix",
            hint: "$1…$9 are the pattern's groups, $& the whole match. For example $1: turns feature/ABC-123-login into ABC-123: .",
            keywords: ["commit", "message", "prefix", "template", "ticket", "jira", "issue"],
          },
        ],
      },
    ],
  },
  {
    id: "auth",
    title: "Authentication",
    parent: "commands",
    groups: [{ title: "Sign-ins", fields: [{
      key: "askMaster", label: "Ask for the master password on startup", keywords: ["unlock", "show password", "credentials", "token"],
      hint: "Only when the password store is locked. Cancel keeps the store locked.",
    }] }],
  },
  {
    id: "hosting",
    title: "Hosting Providers",
    parent: "commands",
    groups: [{ title: "GitHub, GitLab and Bitbucket accounts", fields: [] }],
  },
  {
    id: "ai",
    title: "AI",
    parent: "commands",
    groups: [{
      title: "Commit Message Generation",
      fields: [{ key: "ai", label: "AI Provider", keywords: ["Anthropic", "OpenAI", "Ollama", "LM Studio", "API key"] }],
    }],
  },
  {
    id: "gitConfig",
    title: "Git Config",
    parent: "commands",
    groups: [{ title: "Global Git defaults", fields: [{
      key: "gitConfig",
      label: "Identity, pull, submodules and signing",
      keywords: GIT_FIELDS.flatMap(field => [field.key, field.label]),
    }] }],
  },
  {
    id: "network",
    title: "Network",
    parent: "commands",
    groups: [
      {
        title: "Cogit requests",
        fields: [
          { key: "appProxy", label: "Proxy for Cogit", hint: "Updates, Gravatar and hosting API requests. Defaults use Git's proxy for hosting and system settings elsewhere. For authentication select Global Git proxy." },
          { key: "proxyUrl", label: "Custom proxy URL", hint: "Enter an HTTP proxy with a host and port, without credentials." },
        ],
      },
      {
        title: "Proxy and TLS",
        fields: [
          {
            key: "network",
            label: "Proxy, TLS certificate check and CA certificates",
            keywords: ["proxy", "http.proxy", "ssl", "tls", "https", "certificate", "sslverify", "sslcainfo", "http.sslcert", "http.sslkey", "client certificate", "private key", "ca", "pem"],
          },
        ],
      },
    ],
  },
  heading("ui", "User Interface"),
  {
    id: "notifications",
    title: "Notifications",
    parent: "ui",
    groups: [
      {
        title: "System notifications",
        fields: [
          {
            key: "notificationsSystem",
            label: "Show system notifications when operations finish",
            hint: "Only while another window has focus, and only for operations that took more than 3 seconds: clone, fetch, pull, push, merge, rebase and the like. A click brings Cogit back with that repository.",
            keywords: ["notification", "toast", "system", "finished", "done", "background", "alert"],
          },
          {
            key: "notificationsSystemSuccess",
            label: "When an operation succeeds",
            hint: "The notification says what happened, \"Pushed 3 commits to origin/main\".",
            keywords: ["notification", "success", "toast"],
            dependsOn: "notificationsSystem",
          },
          {
            key: "notificationsSystemFailure",
            label: "When an operation fails or stops on conflicts",
            hint: "A click opens the Errors window with the full git output.",
            keywords: ["notification", "failure", "error", "conflict", "toast"],
            dependsOn: "notificationsSystem",
          },
        ],
      },
      {
        title: "Taskbar",
        fields: [
          {
            key: "notificationsTaskbar",
            label: "Show progress and alerts on the taskbar button",
            hint: "A progress bar while fetch, push, pull or clone runs; a red or yellow ! for an error or a warning; a number when several results wait unseen. Clears when you come back.",
            keywords: ["taskbar", "dock", "badge", "overlay", "progress", "notification", "windows"],
          },
          {
            key: "notificationsTaskbarFlash",
            label: "Flash the taskbar button when something needs attention",
            hint: "Errors and conflicts only, and only while another window has focus. Stops as soon as you switch back. A success never flashes.",
            keywords: ["flash", "blink", "attention", "taskbar", "notification"],
            dependsOn: "notificationsTaskbar",
          },
        ],
      },
    ],
  },
  {
    id: "theme",
    title: "Theme & Colors",
    parent: "ui",
    groups: [
      {
        title: "Appearance",
        fields: [
          { key: "theme", label: "Theme", hint: "System follows the operating system's light or dark appearance.", keywords: ["system", "dark", "light", "grey", "gray"] },
          { key: "themeAccents", label: "Accent color", hint: "Stored for the current theme. System saves separate accents for Light and Dark.", keywords: ["colour", "highlight", "selection"] },
          { key: "themeColors", label: "Custom colors", keywords: ["editor", "syntax", "background", "foreground", "import", "export", "theme file", "reset"] },
          { key: "highlightCurrent", label: "Highlight current line in Diff", hint: "Outline the line containing the cursor while editing." },
          { key: "showRepositoryTabs", label: "Show repository tabs", keywords: ["tab bar", "repositories", "window"] },
          {
            key: "fontFamily",
            label: "Font",
            hint: "One font for the whole app: lists, dialogs, the diff and the editor.",
            keywords: ["font", "family", "typeface", "text", "monospace", "code"],
          },
          {
            key: "uiFontSize",
            label: "Interface font size",
            hint: "System takes the desktop's font size. Rows in every list grow with it.",
            keywords: ["font", "text", "size", "small", "large", "readability"],
          },
          {
            key: "diffFontSize",
            label: "Diff font size",
            keywords: ["font", "code", "editor", "size", "monospace"],
          },
          {
            key: "uiZoom",
            label: "Zoom",
            hint: `Also View ▸ Zoom In (${prettyKeys("CmdOrCtrl+=")}), Zoom Out (${prettyKeys("CmdOrCtrl+-")}), Actual Size (${prettyKeys("CmdOrCtrl+0")}).`,
            keywords: ["zoom", "scale", "magnify", "size"],
          },
          {
            key: "graphStripes",
            label: "Alternate row background",
            hint: "In every list: Graph, Files, Repositories, Branches, Worktrees.",
            keywords: ["stripes", "zebra", "banded", "lists", "graph", "files", "repositories", "branches", "worktrees"],
          },
        ],
      },
    ],
  },
  {
    id: "graph",
    title: "Graph & History",
    parent: "ui",
    groups: [
      {
        title: "Columns",
        fields: [
          {
            key: "graphColumns",
            label: "Columns",
            hint: `Drag a row by its handle, or focus the handle and press ${prettyKeys("Alt+↑")} / ${prettyKeys("Alt+↓")}, to change the order.`,
            keywords: ["author", "avatar", "time", "date", "hash", "sha", "order", "hide"],
          },
          {
            key: "graphTimeFormat",
            label: "Time",
            keywords: ["relative", "date", "time", "clock"],
            dependsOnColumn: "time",
          },
          {
            key: "graphOverlap",
            label: "Commit Overlap column",
            hint: "How much each commit touches the files of the selected one. Costs a tree diff per row on screen.",
            keywords: ["overlap", "conflict", "risk", "touched", "same files", "rebase", "cherry-pick"],
          },
        ],
      },
      {
        title: "Rows",
        fields: [
          { key: "graphDensity", label: "Row height", keywords: ["density", "compact", "comfortable"] },
          {
            key: "graphShowNotes",
            label: "Show Git Notes",
            hint: "A note icon on commits that have a note; hover it to read the note.",
            keywords: ["notes", "annotation", "comment", "refs/notes", "icon"],
          },
          {
            key: "graphCiStatus",
            label: "Show CI status",
            hint: "A build status icon on pushed commits on screen and on branches in Branches, read with the account in Hosting Providers. Click it for the checks.",
            keywords: ["ci", "build", "checks", "pipeline", "actions", "status", "github", "gitlab", "bitbucket"],
          },
        ],
      },
      {
        title: "Graph",
        fields: [
          { key: "laneWidth", label: "Lane width", keywords: ["column", "spacing"] },
          {
            key: "graphSort",
            label: "Sort commits",
            hint: "Smart follows the newest ready commit and keeps merged branches together. Topological follows Git's graph order. By date interleaves parallel branches.",
            keywords: ["order", "sort", "smart", "topological", "topo-order", "date-order", "date", "chronological"],
          },
          {
            key: "graphColoring",
            label: "Coloring",
            hint: "The same four as in the menu beside the Graph filter.",
            keywords: ["colour", "color", "lanes", "branches", "rainbow", "varying", "mergeable", "branch", "default"],
          },
          {
            key: "graphHighlightChecked",
            label: "Color the branches ticked in Branches",
            keywords: ["highlight", "checked", "ticked", "colour", "color"],
          },
          {
            key: "graphLongLinkRows",
            label: "Cut links longer than",
            hint: "A longer link is drawn as two arrows, at the commit and at its parent. 0 draws every link whole.",
            keywords: ["long", "link", "stub", "arrow", "threshold"],
          },
        ],
      },
      {
        title: "Modes",
        fields: [
          {
            key: "graphFirstParent",
            label: "First parents only",
            hint: "One line of history: what was merged in is not listed.",
            keywords: ["first-parent", "linear", "mainline"],
          },
          {
            key: "graphAncestry",
            label: "Dim everything but the ancestors and descendants of the selection",
            keywords: ["ancestors", "descendants", "ancestry", "dim"],
          },
          {
            key: "graphCollapseMerged",
            label: "Collapse merged branches",
            hint: "A merged branch folds into one row at its merge commit.",
            keywords: ["collapse", "fold", "merged"],
          },
          {
            key: "graphWhileFiltering",
            label: "Show the graph while filtering",
            hint: "Off: a filtered list is flat. On: its matches are joined by lines down their first parents.",
            keywords: ["filter", "search", "graph", "lines", "flat"],
          },
          {
            key: "graphSelectedRefsOnly",
            label: "Show only selected branches and tags",
            hint: "Labels only for the refs ticked in Branches.",
            keywords: ["labels", "refs", "selected", "ticked", "branches", "tags", "hide"],
          },
          {
            key: "graphIncludeTracked",
            label: "Include tracked remote branches",
            hint: "A branch ticked in Branches brings the remote branch it tracks into the graph.",
            keywords: ["tracked", "upstream", "remote", "origin", "branches"],
          },
          {
            key: "graphWorkingTreeAlways",
            label: "Show the Working Tree row permanently",
            hint: "Off: the row is left out while the working tree has no changes.",
            keywords: ["working tree", "index", "row", "clean", "permanently"],
          },
        ],
      },
      {
        title: "Filter",
        fields: [
          {
            key: "graphFilterFields",
            label: "Look for the filter text in",
            hint: "The switches under the Graph filter. Name and Content read the changed files, so they are slower.",
            keywords: ["search", "filter", "author", "committer", "message", "refs", "id", "name", "content", "notes", "find"],
          },
          {
            key: "graphFilterPatterns",
            label: "Remembered filters",
            hint: "Kept by Remember Pattern under the history button in the Graph filter.",
            keywords: ["pattern", "remember", "saved", "search", "filter", "history"],
          },
        ],
      },
      {
        title: "Authors",
        fields: [
          {
            key: "avatars",
            label: "Author avatars",
            hint: "Gravatar is asked for an MD5 of the address, never the address itself.",
            keywords: ["gravatar", "picture", "face", "network", "clear cache"],
          },
          {
            key: "graphAvatarsChangedOnly",
            label: "Only if changed",
            hint: "An avatar only on the topmost of consecutive commits by the same author.",
            keywords: ["avatar", "gravatar", "repeat", "same", "author", "consecutive"],
          },
          {
            key: "graphAuthorLastOnly",
            label: "Author only on the last commit of a run",
            hint: "Consecutive commits by one author show the name and avatar once, on the newest of them. Wins over Only if changed.",
            keywords: ["author", "avatar", "name", "repeat", "same", "consecutive", "series", "run", "hide"],
          },
        ],
      },
      {
        title: "History",
        fields: [
          {
            key: "dateFormat",
            label: "Dates in Blame and commit details",
            hint: "The graph's own time column is set under Columns above.",
            keywords: ["relative", "weekday", "yesterday", "time"],
          },
          {
            key: "datePattern",
            label: "Custom date pattern",
            hint: "Used wherever Custom is selected. Tokens: YYYY, YY, MM, DD, HH, mm, ss, Z (UTC offset). Put words in single quotes.",
            keywords: ["date", "time", "format", "pattern", "preview", "timestamp"],
          },
        ],
      },
    ],
  },
  {
    id: "keymap",
    title: "Keyboard",
    parent: "ui",
    note: "A key taken by another command is marked; the menu still obeys the last one saved.",
    groups: [
      {
        title: "Shortcuts",
        fields: [
          { key: "keymap", label: "Shortcuts", keywords: ["keyboard", "shortcut", "accelerator", "binding"] },
        ],
      },
    ],
  },
  {
    id: "toolbar",
    title: "Toolbar",
    parent: "ui",
    note: "Changes show on the toolbar at once. Undo takes them back one at a time.",
    groups: [
      {
        title: "Buttons",
        fields: [
          {
            key: "toolbar",
            label: "Toolbar buttons",
            keywords: ["toolbar", "buttons", "customise", "customize", "configure", "separator"],
          },
        ],
      },
    ],
  },
  {
    id: "behaviour",
    title: "Behavior",
    parent: "ui",
    groups: [
      {
        title: "Lists",
        fields: [
          { key: "fileDoubleClick", label: "Double-click a working file", hint: "Open the file window, or stage an unstaged change and unstage a staged change. Enter always opens the file.", keywords: ["files", "stage", "unstage", "diff", "mouse"] },
          { key: "filterCase", label: "Name filter case", hint: "Smart Case matches capitalization when the filter contains an uppercase letter.", keywords: ["files", "repositories", "filter", "case", "search"] },
        ],
      },
      {
        title: "Startup",
        fields: [
          {
            key: "startupShowWelcome",
            label: "Show Welcome dialog if no repository was opened",
            hint: "The same switch as at the bottom of the Welcome dialog.",
            keywords: ["welcome", "start", "startup", "launch", "recent", "dialog"],
          },
          {
            key: "startupPerspective",
            label: "Perspective at startup",
            hint: "Main shows every panel. Review hides Repositories, Commit Message and Worktrees and gives the graph and the diff the room.",
            keywords: ["perspective", "layout", "review", "main", "panels", "start", "startup"],
          },
        ],
      },
      {
        // Where the Exit dialog's "Don't show again" hint sends the user (R-169); the only place
        // a hidden confirmation (exit, local Check Out) comes back.
        title: "Don't show again",
        fields: [
          {
            key: "suppressions",
            label: "Dialogs and warnings hidden with \"Don't show again\" or \"Ignore for this repository\"",
            keywords: [
              "reset",
              "reset all",
              "dont show",
              "ignore",
              "warning",
              "suppressed",
              "hidden",
              "confirm",
              "exit",
              "quit",
              "checkout",
              "check out",
            ],
          },
        ],
      },
    ],
  },
  {
    id: "spelling",
    title: "Spelling",
    parent: "ui",
    groups: [
      {
        title: "Dictionaries",
        fields: [
          {
            key: "dictionaries", label: "Custom dictionaries", keywords: ["Hunspell", "MySpell", "dic", "aff"],
            hint: "Choose UTF-8 .dic files. Matching .aff files are loaded from the same folder.",
          },
          {
            key: "spellEnUs",
            label: "English (US)",
            hint: "Misspelled words in the Commit window's message are underlined; right-click one for suggestions.",
            keywords: ["spell", "spelling", "dictionary", "english", "en_us", "typo", "commit message"],
          },
          {
            key: "spellRuRu",
            label: "Russian",
            hint: "Words in Latin letters are checked by English only, words in Cyrillic by Russian only.",
            keywords: ["spell", "spelling", "dictionary", "russian", "ru_ru", "typo", "commit message"],
          },
        ],
      },
      {
        title: "Your words",
        fields: [
          {
            key: "spellWords",
            label: "Words added to the dictionary",
            hint: "Add to Dictionary in the message's right-click menu puts a word here. Separate the words with commas.",
            keywords: ["spell", "spelling", "dictionary", "ignore", "custom", "personal", "words"],
          },
        ],
      },
    ],
  },
  heading("diffmerge", "Diff & Merge"),
  {
    id: "diff",
    title: "Diff View",
    parent: "diffmerge",
    groups: [
      {
        title: "Algorithm",
        fields: [
          { key: "algorithm", label: "Diff algorithm", keywords: ["histogram", "myers"] },
          { key: "ignoreWhitespace", label: "Whitespace", keywords: ["blank", "trailing"] },
          { key: "contextLines", label: "Context lines", keywords: ["surrounding"] },
          {
            key: "diffWholeFile",
            label: "Show the whole file",
            hint: "Off: unchanged lines fold to the context lines into \"N lines hidden\" rows. The Whole file button of the diff and of the 3-way merge switches it too.",
            keywords: ["whole", "full", "entire", "fold", "hidden", "collapse", "expand", "unchanged"],
          },
          {
            key: "diffWrap",
            label: "Wrap long lines",
            hint: `Long lines wrap at the width of their pane instead of scrolling sideways. In the diff, the 3-way preview and the Conflict Solver. The Wrap button of the diff and ${prettyKeys("Alt+Z")} switch it too.`,
            keywords: ["wrap", "word wrap", "soft wrap", "long lines", "sideways", "horizontal"],
          },
        ],
      },
      {
        title: "Side by side",
        fields: [
          {
            key: "diffSplit",
            label: "Width of the old side",
            hint: "The divider between the two columns sets it too.",
            keywords: ["split", "columns", "divider", "left", "right"],
          },
          {
            key: "grammarRules", label: "Syntax highlighting by file name",
            hint: "Enter comma-separated patterns and languages, for example *.inc;*.tpl=html, *.script=python. The first valid match wins.",
          },
          {
            key: "diffLayout",
            label: "Rows",
            hint: "Aligned keeps both sides on the same rows, with filler where one side has no lines. Compact shows each side's own lines, joined by curved connectors.",
            keywords: ["aligned", "compact", "filler", "1:1", "connector", "hatch"],
          },
        ],
      },
    ],
  },
  {
    id: "mergetool",
    title: "Merge Tool",
    parent: "diffmerge",
    groups: [
      {
        title: "External merge tool",
        fields: [
          {
            key: "mergeRules", label: "File patterns", keywords: ["chooser", "built-in", "pattern"],
            hint: "Separate patterns with semicolons. Multiple matches offer a choice. Use {leftTitle}, {rightTitle}, {baseFile}, {encoding}, {leftEncoding} and {rightEncoding}. Use {mergedTitle} for the result.",
          },
          {
            key: "mergeExternalTool",
            label: "Program",
            hint: "Opened by Open in External Tool in the Conflict Solver and in the file menu. Empty: the tool named by merge.tool in the Git config.",
            keywords: ["merge", "tool", "mergetool", "external", "meld", "kdiff3", "beyond compare", "vscode", "conflict", "solver"],
          },
          {
            key: "mergeExternalToolArgs",
            label: "Arguments",
            hint: "{base} {ours} {theirs} are read-only copies of the three sides; the tool writes its answer to {result}, the working file. Quote what holds spaces. Empty: {base} {ours} {theirs} {result}.",
            keywords: ["merge", "tool", "arguments", "placeholders", "base", "ours", "theirs", "result"],
          },
        ],
      },
    ],
  },
  {
    id: "difftool",
    title: "Diff Tool",
    parent: "diffmerge",
    groups: [
      {
        title: "External diff tool",
        fields: [
          {
            key: "diffRules", label: "File patterns", keywords: ["chooser", "built-in", "viewer", "pattern"],
            hint: "Separate patterns with semicolons. Multiple matches offer a choice. Use {leftTitle}, {rightTitle}, {baseFile}, {encoding}, {leftEncoding} and {rightEncoding}. Viewers receive {file} once per side.",
          },
          { key: "compareWorking", label: "Compare staged files with the working tree", hint: "Compare HEAD to the working file when opening a staged comparison." },
          {
            key: "diffExternalTool",
            label: "Program",
            hint: "Opened by Open in External Diff Tool in the Files menu, through git difftool. Empty: the tool named by diff.tool (else merge.tool) in the Git config.",
            keywords: ["diff", "tool", "difftool", "external", "meld", "kdiff3", "beyond compare", "vscode", "winmerge", "compare"],
          },
          {
            key: "diffExternalToolArgs",
            label: "Arguments",
            hint: "{local} is the older side, {remote} the newer one (the working file itself when the working tree is compared). Quote what holds spaces. Empty: {local} {remote}.",
            keywords: ["diff", "tool", "arguments", "placeholders", "local", "remote"],
          },
        ],
      },
    ],
  },
  {
    id: "moves",
    title: "Move Detection",
    parent: "diffmerge",
    groups: [
      {
        title: "Within a diff",
        fields: [
          { key: "detectMoves", label: "Mark moved blocks instead of delete plus insert" },
          {
            key: "wordDiff",
            label: "Highlight changed words inside a line",
            keywords: ["intraline"],
            dependsOn: "detectMoves",
          },
        ],
      },
    ],
  },
  heading("tools", "Tools & Integrations"),
  {
    id: "cli",
    title: "CLI & Terminal",
    parent: "tools",
    groups: [
      {
        title: "Terminal",
        fields: [
          {
            key: "terminal",
            label: "Open in Terminal uses",
            keywords: ["shell", "powershell", "cmd", "bash", "console"],
          },
        ],
      },
      {
        title: "External editor",
        fields: [
          {
            key: "externalEditor",
            label: "Editor",
            hint: ON_MAC ? "Choose an application (.app) or an editor executable. Leave empty to use the default app for the file." : "Opened by Open in External Editor in the Files menu. Empty: on Windows the program that edits such files, elsewhere the one that opens them. A .cmd or .bat needs its full path.",
            keywords: ["editor", "external", "open", "vscode", "code", "notepad", "sublime", "vim", "ide"],
          },
          {
            key: "externalEditorArgs",
            label: "Editor arguments",
            hint: "${file} is the file on disk, ${line} the line (1 when none is known). Quote what holds spaces. Empty: ${file}.",
            keywords: ["editor", "arguments", "placeholders", "file", "line", "goto"],
          },
        ],
      },
      {
        title: "Logging",
        fields: [
          {
            key: "logLevel",
            label: "Log level",
            hint: "Profiling always writes at info, whatever this says.",
            keywords: ["debug", "trace", "diagnostics", "profiling"],
          },
        ],
      },
    ],
  },
  {
    id: "user-tools",
    title: "Tools",
    parent: "tools",
    groups: [
      {
        title: "Your commands",
        fields: [
          {
            key: "userCommands",
            label: "Commands",
            hint: "Each appears in a Tools submenu of the menus you tick, and in the command palette as Tools: <name>. Arguments are split into words first (quote what holds spaces), then ${repo} (the repository root), ${file} (the selected file, absolute), ${relfile} (relative to the root), ${commit}, ${shortcommit} and ${branch} are filled in; a word stays one argument whatever it holds. No shell runs it and environment variables are not expanded. A command whose placeholder a menu cannot fill is left out of that menu. It runs on this computer: for a repository inside WSL ${repo} is its \\\\wsl.localhost\\… path.",
            keywords: ["tools", "user commands", "custom", "external", "program", "script", "run", "placeholder", "arguments", "repo", "file", "commit", "branch", "menu", "applies to", "shortcut", "open", "import", "export", ...PLACEHOLDERS],
          },
        ],
      },
    ],
  },
  heading("advanced", "Advanced"),
  {
    id: "updates",
    title: "Updates",
    parent: "advanced",
    groups: [
      {
        title: "Automatic checks",
        fields: [
          {
            key: "autoInstall", label: "Automatically download and install updates", dependsOn: "autoUpdate",
            hint: "At startup, install an available update and restart after checking for unsaved work and running operations.",
          },
          {
            key: "autoUpdate",
            label: "Check for updates when Cogit starts",
            hint: "Once per start, quietly: Cogit speaks only when there is a new version.",
            keywords: ["update", "upgrade", "version", "network", "release", "download"],
          },
        ],
      },
    ],
  },
  {
    id: "advancedFiles", parent: "advanced", title: "Working Tree",
    groups: [{ title: "Checkout and Diff", fields: [
      { key: "warnModules", label: "Warn about .gitmodules changes", hint: "Ask before recursive checkout changes submodule configuration." },
      { key: "diffLimit", label: "Maximum text diff size (KB)", hint: "Use 1 to 20,000 KB. Larger files show a size summary." },
    ] }],
  },
];

/** Editors that scroll their own list. A page holding one fills the content pane and does
    not scroll itself: one scroll area per page, never one inside another. */
const SELF_SCROLLING: readonly FieldKey[] = ["keymap", "toolbar"];

export function fillsPane(category: Category): boolean {
  return category.groups.some((group) => group.fields.some((field) => SELF_SCROLLING.includes(field.key)));
}

function haystack(category: Category): string {
  const fields = category.groups.flatMap((group) => [
    group.title,
    ...group.fields.flatMap((field) => [field.label, field.hint ?? "", ...(field.keywords ?? [])]),
  ]);
  return [category.title, ...fields].join(" ").toLowerCase();
}

/** Ids of every category to show, parents of matching children included. */
export function matchingCategories(query: string): string[] {
  const needle = query.trim().toLowerCase();
  if (needle === "") return CATEGORIES.map((category) => category.id);

  const hit = new Set<string>();
  for (const category of CATEGORIES) {
    if (!haystack(category).includes(needle)) continue;
    hit.add(category.id);
    if (category.parent) hit.add(category.parent);
  }
  return CATEGORIES.filter((category) => hit.has(category.id)).map((category) => category.id);
}

/** Where the search should land: a page with fields on it, not a heading. */
export function firstMatch(query: string): string | null {
  const found = matchingCategories(query);
  const leaf = CATEGORIES.find(
    (category) => found.includes(category.id) && category.groups.length > 0,
  );
  return leaf?.id ?? null;
}

/** The page a heading opens on: its first child still shown, so a search lands on a match.
    A heading has no page of its own; an overview would only repeat the tree below it. */
export function firstPage(heading: string, shown: readonly string[]): string | null {
  const page = CATEGORIES.find(
    (category) => category.parent === heading && shown.includes(category.id),
  );
  return page?.id ?? null;
}

/** The settings on a page that are read only at startup (`needsRestart`): each gets the
    `*`, and the page gets the footer legend that explains it. */
export function restartFields(id: string): (keyof Settings)[] {
  const category = CATEGORIES.find((entry) => entry.id === id);
  return (category?.groups ?? [])
    .flatMap((group) => group.fields.map((field) => field.key))
    .filter(isSetting)
    .filter(needsRestart);
}

/** Where `query` occurs in `text`, case-insensitive, as [start, end) offsets, for the
    search to mark what it found. */
export function matchRanges(text: string, query: string): [number, number][] {
  const needle = query.trim().toLowerCase();
  if (needle === "") return [];
  const haystack = text.toLowerCase();
  const ranges: [number, number][] = [];
  for (let at = haystack.indexOf(needle); at >= 0; at = haystack.indexOf(needle, at + needle.length)) {
    ranges.push([at, at + needle.length]);
  }
  return ranges;
}

/** Which settings the draft moved. Key by key, not by serialising both sides: the
    dialog asks on every keystroke, and JSON also calls two keymaps different when they
    hold the same bindings in another order. */
export function changedKeys(draft: Settings, saved: Settings): (keyof Settings)[] {
  return (Object.keys(DEFAULT_SETTINGS) as (keyof Settings)[]).filter(
    (key) => !sameValue(draft[key], saved[key]),
  );
}

/** A list setting is a new array after every edit; equal items are an unchanged value. */
function sameValue(a: unknown, b: unknown): boolean {
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((item, index) => sameValue(item, b[index]));
  }
  // A user command is an object, rebuilt on every edit and on every read of the file.
  if (typeof a === "object" && a !== null && typeof b === "object" && b !== null) {
    return JSON.stringify(a) === JSON.stringify(b);
  }
  return a === b;
}

export function sameKeymap(
  draft: Readonly<Record<string, string>>,
  saved: Readonly<Record<string, string>>,
): boolean {
  const keys = Object.keys(draft);
  if (keys.length !== Object.keys(saved).length) return false;
  return keys.every((key) => draft[key] === saved[key]);
}

/** Restore Defaults acts on the page in front of the user, not on everything. */
export function restoreCategory(draft: Settings, id: string): Settings {
  const category = CATEGORIES.find((entry) => entry.id === id);
  if (!category) return draft;

  const restored = { ...draft };
  for (const group of category.groups) {
    for (const field of group.fields) {
      if (!isSetting(field.key)) continue;
      (restored[field.key] as Settings[keyof Settings]) = DEFAULT_SETTINGS[field.key];
    }
  }
  return restored;
}

/** The keymap half of Restore Defaults: the page that edits shortcuts drops every override. */
export function restoreKeys(
  keymap: Readonly<Record<string, string>>,
  id: string,
): Record<string, string> {
  const category = CATEGORIES.find((entry) => entry.id === id);
  const holds = category?.groups.some((group) => group.fields.some((field) => field.key === "keymap"));
  return holds ? {} : { ...keymap };
}

/** Is this field switched off because the option above it is? */
export function disabledBy(current: Settings, parent: keyof Settings | undefined): boolean {
  if (parent === undefined) return false;
  const value = current[parent];
  return typeof value === "boolean" && !value;
}

export function fieldDisabled(current: Settings, field: Field): boolean {
  if (disabledBy(current, field.dependsOn)) return true;
  return field.dependsOnColumn !== undefined && !current.graphColumns.includes(field.dependsOnColumn);
}
