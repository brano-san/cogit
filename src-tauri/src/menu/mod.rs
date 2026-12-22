use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{
    CheckMenuItem, CheckMenuItemBuilder, Menu, MenuItem, MenuItemBuilder, Submenu, SubmenuBuilder,
};
use tauri::{AppHandle, Manager as _, Runtime};

mod context;
mod macos;
#[cfg(any(test, target_os = "macos"))]
#[cfg_attr(all(test, not(target_os = "macos")), allow(dead_code))]
pub(crate) mod macos_window;
pub use context::{ContextItem, ContextMenu, popup};

/// Item ids are the palette command ids: one place decides what an action is called and
/// when it is available, and both the menu and the palette read it.
/// Split in two: this repository's `.git/config`, and the user's own file.
const EDIT_CONFIG: &[Entry] = &[
    Entry::Item("edit-config-repository", "Repository…", None),
    Entry::Item("edit-config-user", "User…", None),
];

const REPOSITORY: &[Entry] = &[
    Entry::Item("open", "Open Repository…", Some("CmdOrCtrl+O")),
    Entry::Item("clone", "Clone…", None),
    Entry::Item("open-ssh", "Add Remote Repository…", None),
    Entry::Item("scan", "Search for Repositories…", None),
    Entry::Item("close", "Close Repository", Some("CmdOrCtrl+W")),
    Entry::Separator,
    Entry::Item("worktree-add", "Add Worktree…", None),
    Entry::Item("worktree-remove", "Remove Worktree…", None),
    Entry::Item("worktree-prune", "Prune Obsolete Worktrees…", None),
    Entry::Item("sparse-checkout", "Sparse Checkout…", None),
    Entry::Separator,
    Entry::Item("apply-patch", "Apply Patch…", None),
    Entry::Separator,
    Entry::Item("undo-rewrite", "Undo Last Merge / Rebase / Reset…", None),
    Entry::Item("range-diff", "Compare Before and After Rewrite", None),
    Entry::Item("maintenance-gc", "Run Maintenance (gc)…", None),
    Entry::Separator,
    Entry::Item("repo-settings", "Settings…", None),
    Entry::Nested("Edit Git Config", EDIT_CONFIG),
    Entry::Item("edit-ignore", "Edit .gitignore…", None),
    Entry::Separator,
    Entry::Item("exit", "Exit", Some("Alt+X")),
];

/// After the platform's own clipboard items, which `build` puts first.
const EDIT: &[Entry] = &[Entry::Item("settings", "Preferences…", Some("CmdOrCtrl+,"))];

const VIEW: &[Entry] = &[
    Entry::Check("output", "Output", Some("CmdOrCtrl+Shift+8")),
    Entry::Check("maximize-panel", "Maximize Panel", Some("Shift+F11")),
    Entry::Separator,
    Entry::Check(
        "panel-repositories",
        "Repositories Panel",
        Some("CmdOrCtrl+Shift+1"),
    ),
    Entry::Check("panel-refs", "References Panel", Some("CmdOrCtrl+Shift+2")),
    Entry::Check("panel-graph", "Graph Panel", Some("CmdOrCtrl+Shift+3")),
    Entry::Check("panel-files", "Files Panel", Some("CmdOrCtrl+Shift+4")),
    Entry::Check(
        "panel-commit",
        "Commit Message Panel",
        Some("CmdOrCtrl+Shift+5"),
    ),
    Entry::Check("panel-diff", "Diff Panel", Some("CmdOrCtrl+Shift+6")),
    Entry::Check(
        "panel-worktrees",
        "Worktrees Panel",
        Some("CmdOrCtrl+Shift+7"),
    ),
    Entry::Separator,
    Entry::Item("zoom-in", "Zoom In", Some("CmdOrCtrl+=")),
    Entry::Item("zoom-out", "Zoom Out", Some("CmdOrCtrl+-")),
    Entry::Item("zoom-reset", "Actual Size", Some("CmdOrCtrl+0")),
    Entry::Separator,
    Entry::Check("perspective-main", "Perspective: Main", None),
    Entry::Check("perspective-review", "Perspective: Review", None),
    Entry::Item("reset-layout", "Reset Perspective", None),
];

const SUBMODULE: &[Entry] = &[
    Entry::Item("submodule-init", "Initialize", None),
    Entry::Item("submodule-sync", "Synchronize", None),
    Entry::Item("submodule-reset", "Reset…", None),
    Entry::Separator,
    Entry::Item("submodule-add", "Add…", None),
    Entry::Separator,
    Entry::Item("submodule-deactivate", "Deactivate…", None),
    Entry::Item("submodule-deinit", "Deinit…", None),
    Entry::Item("submodule-unregister", "Unregister…", None),
];

const SUBTREE: &[Entry] = &[
    Entry::Item("subtree-add", "Add…", None),
    Entry::Separator,
    Entry::Item("subtree-merge", "Merge…", None),
    Entry::Item("subtree-split", "Split…", None),
    Entry::Item("subtree-reset", "Reset…", None),
    Entry::Separator,
    Entry::Item("subtree-push", "Push…", None),
];

const LFS: &[Entry] = &[
    Entry::Item("lfs-install", "Install", None),
    Entry::Item("lfs-track", "Track…", None),
    Entry::Separator,
    Entry::Item("lfs-lock", "Lock", None),
    Entry::Item("lfs-unlock", "Unlock", None),
    Entry::Item("lfs-locks", "Show Locks", None),
    Entry::Separator,
    Entry::Item("lfs-prune", "Prune…", None),
];

const REMOTE: &[Entry] = &[
    Entry::Item("fetch", "Fetch", Some("CmdOrCtrl+Shift+F")),
    Entry::Item("fetch-all", "Fetch All", Some("CmdOrCtrl+Alt+Shift+F")),
    Entry::Item("pull", "Pull…", Some("CmdOrCtrl+Shift+U")),
    Entry::Item("push", "Push…", Some("CmdOrCtrl+Shift+O")),
    Entry::Item("synchronize", "Synchronize", Some("CmdOrCtrl+Shift+S")),
    Entry::Separator,
    Entry::Item("add-remote", "Add Remote…", None),
    Entry::Separator,
    Entry::Nested("Submodule", SUBMODULE),
    Entry::Nested("Subtree", SUBTREE),
    Entry::Nested("LFS", LFS),
    Entry::Separator,
    Entry::Item("pr", "Create Pull Request", None),
];

const LOCAL: &[Entry] = &[
    Entry::Item("commit", "Commit Staged", Some("CmdOrCtrl+Enter")),
    Entry::Item("stage", "Stage", Some("CmdOrCtrl+T")),
    Entry::Item("unstage", "Unstage", Some("CmdOrCtrl+Shift+T")),
    Entry::Item("stash", "Stash All", Some("CmdOrCtrl+S")),
    Entry::Item(
        "stash-selection",
        "Stash Selection",
        Some("CmdOrCtrl+Alt+S"),
    ),
    Entry::Separator,
    Entry::Item("undo", "Undo Last Operation", None),
    Entry::Item("journal", "Safety Journal…", None),
    Entry::Item("abort", "Abort Operation In Progress", None),
    Entry::Separator,
    Entry::Item("resolve-conflicts", "Resolve Conflicts…", None),
    Entry::Separator,
    Entry::Item("flow-init", "Git-Flow: Set Up", None),
    Entry::Item("flow-feature", "Git-Flow: Start Feature…", None),
    Entry::Item("flow-release", "Git-Flow: Start Release…", None),
    Entry::Item("flow-hotfix", "Git-Flow: Start Hotfix…", None),
    Entry::Item("flow-finish", "Git-Flow: Finish This Branch…", None),
    Entry::Separator,
    Entry::Item(
        "rebase-i",
        "Rebase Commits After This One…",
        Some("CmdOrCtrl+Shift+R"),
    ),
    Entry::Item("split-off", "Split Off Files…", None),
    Entry::Item("rollback", "Roll Back Tree To This Commit", None),
];

/// Branch ▸ Bisect: the marks act on HEAD, the commit git checked out to test.
const BISECT: &[Entry] = &[
    Entry::Item("bisect-start", "Start…", None),
    Entry::Separator,
    Entry::Item("bisect-good", "Mark HEAD as Good", None),
    Entry::Item("bisect-bad", "Mark HEAD as Bad", None),
    Entry::Item("bisect-skip", "Skip HEAD", None),
    Entry::Separator,
    Entry::Item("bisect-reset", "Reset", None),
];

const BRANCH: &[Entry] = &[
    Entry::Item("branch", "New Branch…", Some("F7")),
    Entry::Item("tag", "Create Tag…", Some("Shift+F7")),
    Entry::Separator,
    Entry::Nested("Bisect", BISECT),
];

const QUERY: &[Entry] = &[
    Entry::Item("find", "Find Object…", Some("CmdOrCtrl+P")),
    Entry::Item("palette", "Find Command…", Some("CmdOrCtrl+Shift+P")),
    Entry::Separator,
    Entry::Item("blame", "Blame This File", Some("CmdOrCtrl+Shift+L")),
];

const TOOLS: &[Entry] = &[
    Entry::Item("hooks", "Manage Hooks…", None),
    Entry::Separator,
    Entry::Item("copy-pr", "Copy Pull Request Link", None),
];

const WINDOW: &[Entry] = &[
    Entry::Nested(
        "Layout",
        &[
            Entry::Check(
                "window-layout-standard",
                "Standard",
                Some("CmdOrCtrl+Alt+1"),
            ),
            Entry::Check("window-layout-log", "Log", Some("CmdOrCtrl+Alt+2")),
            Entry::Check(
                "window-layout-workingTree",
                "Working Tree",
                Some("CmdOrCtrl+Alt+3"),
            ),
            Entry::Separator,
            Entry::Item("window-layout-reset", "Reset Layout", None),
        ],
    ),
    Entry::Separator,
    Entry::Item("tab-next", "Next Repository Tab", Some("Ctrl+Tab")),
    Entry::Item(
        "tab-previous",
        "Previous Repository Tab",
        Some("Ctrl+Shift+Tab"),
    ),
    Entry::Nested(
        "Select Repository Tab",
        &[
            Entry::Item("tab-select-1", "Tab 1", Some("CmdOrCtrl+1")),
            Entry::Item("tab-select-2", "Tab 2", Some("CmdOrCtrl+2")),
            Entry::Item("tab-select-3", "Tab 3", Some("CmdOrCtrl+3")),
            Entry::Item("tab-select-4", "Tab 4", Some("CmdOrCtrl+4")),
            Entry::Item("tab-select-5", "Tab 5", Some("CmdOrCtrl+5")),
            Entry::Item("tab-select-6", "Tab 6", Some("CmdOrCtrl+6")),
            Entry::Item("tab-select-7", "Tab 7", Some("CmdOrCtrl+7")),
            Entry::Item("tab-select-8", "Tab 8", Some("CmdOrCtrl+8")),
            Entry::Item("tab-select-9", "Tab 9", Some("CmdOrCtrl+9")),
        ],
    ),
];

const HELP: &[Entry] = &[
    // Moved here from Tools: this is where someone looks when asked to send a log.
    Entry::Item("reveal-log", "Open Log Folder", None),
    Entry::Item("copy-diagnostics", "Copy Diagnostics", None),
    Entry::Separator,
    Entry::Item("check-updates", "Check for Updates…", None),
    Entry::Separator,
    Entry::Item("about", "About Cogit", None),
];

/// The menu bar in order. One list, so the keymap editor and the menu cannot disagree.
const SECTIONS: &[(&str, &[Entry])] = &[
    ("Repository", REPOSITORY),
    ("Edit", EDIT),
    ("View", VIEW),
    ("Remote", REMOTE),
    ("Local", LOCAL),
    ("Branch", BRANCH),
    ("Query", QUERY),
    ("Tools", TOOLS),
    ("Window", WINDOW),
    ("Help", HELP),
];

/// Keyed commands with no place on the bar (#43): the window still claims the key, or
/// WebView2 would take F5 as "reload the page", and the keymap editor still lists them.
const OFF_THE_BAR: &[(&str, &[Entry])] = &[
    (
        "Window",
        &[
            Entry::Item(
                "tab-next-alternate",
                "Next Repository Tab (Alternate)",
                Some("Ctrl+PageDown"),
            ),
            Entry::Item(
                "tab-previous-alternate",
                "Previous Repository Tab (Alternate)",
                Some("Ctrl+PageUp"),
            ),
        ],
    ),
    (
        "Repository",
        &[Entry::Item("refresh", "Refresh", Some("F5"))],
    ),
    (
        "Edit",
        &[Entry::Item(
            "copy-sha",
            "Copy the Commit SHA",
            Some("CmdOrCtrl+Shift+Y"),
        )],
    ),
    (
        "Local",
        &[
            Entry::Item(
                "commit-amend",
                "Commit with Amend",
                Some("CmdOrCtrl+Shift+Enter"),
            ),
            Entry::Item("commit-window", "Commit Window…", Some("CmdOrCtrl+K")),
            Entry::Item("commit-message", "Commit Message", None),
        ],
    ),
];

/// The section's items, each with whether the bar shows it: one off the bar has no native
/// accelerator outside Windows, so the page claims its key there (`pageAccelerator`).
fn keyed(section: &str, entries: &'static [Entry]) -> Vec<(&'static Entry, bool)> {
    let mut all: Vec<_> = leaves(entries)
        .into_iter()
        .map(|entry| (entry, true))
        .collect();
    for (owner, extra) in OFF_THE_BAR {
        if *owner == section {
            all.extend(leaves(extra).into_iter().map(|entry| (entry, false)));
        }
    }
    all
}

/// One row of the keymap editor.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyBinding {
    pub id: String,
    pub label: String,
    pub section: String,
    /// What the menu ships with; the user's override lives in settings, not here.
    pub default_accelerator: Option<String>,
    /// On the menu bar, so the native menu takes its key; false for an `OFF_THE_BAR` command.
    pub on_bar: bool,
}

#[must_use]
pub fn default_keymap() -> Vec<KeyBinding> {
    keymap_for(cfg!(target_os = "macos"))
}

fn keymap_for(mac: bool) -> Vec<KeyBinding> {
    let mut rows = Vec::new();
    for (section, entries) in SECTIONS {
        for (entry, on_bar) in keyed(section, entries) {
            let (id, label, accelerator) = match entry {
                Entry::Item(id, label, keys) | Entry::Check(id, label, keys) => (id, label, keys),
                Entry::Separator | Entry::Nested(..) => continue,
            };
            let (section, label, accelerator) =
                macos::command_location(mac, section, id, label, *accelerator);
            rows.push(KeyBinding {
                id: (*id).to_owned(),
                label: label.to_owned(),
                section: section.to_owned(),
                default_accelerator: accelerator.map(str::to_owned),
                on_bar,
            });
        }
    }
    rows
}

/// `(id, default accelerator)` for every entry, in menu order.
///
/// Feeds the window-level accelerator table: one list decides what the bar shows and what
/// the window claims, so the two cannot drift apart (problem 3).
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn default_keymap_pairs() -> Vec<(&'static str, Option<&'static str>)> {
    let mut rows = Vec::new();
    for (section, entries) in SECTIONS {
        for (entry, _) in keyed(section, entries) {
            if let Entry::Item(id, _, keys) | Entry::Check(id, _, keys) = entry {
                let (_, _, keys) =
                    macos::command_location(cfg!(target_os = "macos"), section, id, "", *keys);
                rows.push((*id, keys));
            }
        }
    }
    rows
}

/// The user's overrides, held so a menu rebuild keeps them.
#[derive(Default)]
pub struct Keymap {
    overrides: Mutex<HashMap<String, String>>,
}

impl Keymap {
    pub fn set(&self, overrides: HashMap<String, String>) {
        if let Ok(mut held) = self.overrides.lock() {
            *held = overrides;
        }
    }

    #[must_use]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn current(&self) -> HashMap<String, String> {
        self.snapshot()
    }

    fn snapshot(&self) -> HashMap<String, String> {
        self.overrides
            .lock()
            .map(|held| held.clone())
            .unwrap_or_default()
    }
}

/// Read straight from the settings file: the bar is built before the webview exists, so
/// a restart must already show the user's own keys.
#[must_use]
pub fn stored_menu(config_dir: &std::path::Path) -> (HashMap<String, String>, &'static str) {
    let document = app_state::settings::read_document(config_dir);
    let keys = document
        .get("keymap")
        .and_then(serde_json::Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(id, keys)| Some((id.clone(), keys.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let layout = document
        .pointer("/settings/activeLayout")
        .and_then(serde_json::Value::as_str);
    let selected = leaves(WINDOW)
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Check(id, _, _) if id.strip_prefix("window-layout-") == layout => Some(*id),
            _ => None,
        })
        .unwrap_or("window-layout-standard");
    (keys, selected)
}

/// An empty override means "no accelerator at all", which is how a user removes one.
fn accelerator<'a>(
    overrides: &'a HashMap<String, String>,
    id: &str,
    fallback: Option<&'a &'static str>,
) -> Option<&'a str> {
    let mac = cfg!(target_os = "macos");
    let (_, _, fallback) = macos::command_location(mac, "", id, "", fallback.copied());
    if mac && matches!(id, "settings" | "exit") {
        return fallback;
    }
    match overrides.get(id) {
        Some(keys) if keys.is_empty() => None,
        Some(keys) if mac && macos::reserved(keys) => fallback,
        Some(keys) => Some(keys.as_str()),
        None => fallback,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Entry {
    Item(&'static str, &'static str, Option<&'static str>),
    /// A toggle. muda flips the tick itself on click, so the frontend always writes the
    /// authoritative state back through `set_menu_state` afterwards.
    Check(&'static str, &'static str, Option<&'static str>),
    Separator,
    /// A submenu inside a menu; its items are commands like any other.
    Nested(&'static str, &'static [Entry]),
}

/// Items and checks in menu order, submenus opened up: what the keymap lists.
fn leaves(entries: &'static [Entry]) -> Vec<&'static Entry> {
    entries
        .iter()
        .flat_map(|entry| match entry {
            Entry::Nested(_, inner) => leaves(inner),
            Entry::Separator => Vec::new(),
            item => vec![item],
        })
        .collect()
}

/// The items by id, so a state change can enable or disable one without walking the tree:
/// `Menu::get` only looks at the top level.
pub struct MenuItems<R: Runtime> {
    items: Mutex<HashMap<String, MenuItem<R>>>,
    checks: Mutex<HashMap<String, CheckMenuItem<R>>>,
    /// Set while a context menu is open: the bar's state waits in `held` until it closes.
    popup_open: AtomicBool,
    held: Mutex<Option<(Vec<String>, Vec<String>)>>,
}

impl<R: Runtime> MenuItems<R> {
    fn checked_layout(&self) -> tauri::Result<String> {
        if let Ok(checks) = self.checks.lock() {
            for (id, item) in checks.iter() {
                if id.starts_with("window-layout-") && item.is_checked()? {
                    return Ok(id.clone());
                }
            }
        }
        Ok("window-layout-standard".to_owned())
    }

    /// A rebuilt bar has new items; the old handles point at nothing the user can see.
    fn replace(&self, collected: Collected<R>) {
        if let Ok(mut items) = self.items.lock() {
            *items = collected.items;
        }
        if let Ok(mut checks) = self.checks.lock() {
            *checks = collected.checks;
        }
    }

    /// Every item redraws the bar on Windows (`DrawMenuBar`), and a right-click selects
    /// its commit, which pushes the state while the context menu tracks the pointer: a bar
    /// redrawn under an open popup left its highlight rows off the pointer (R-776).
    pub fn apply(&self, disabled: &[String], checked: &[String]) {
        if self.popup_open.load(Ordering::SeqCst) {
            if let Ok(mut held) = self.held.lock() {
                *held = Some((disabled.to_vec(), checked.to_vec()));
            }
            return;
        }
        self.apply_now(disabled, checked);
    }

    /// Around a popup, which blocks until it closes on Windows: `false` applies the state
    /// that arrived while it was open.
    pub fn set_popup_open(&self, open: bool) {
        self.popup_open.store(open, Ordering::SeqCst);
        if open {
            return;
        }
        let held = self.held.lock().ok().and_then(|mut held| held.take());
        if let Some((disabled, checked)) = held {
            self.apply_now(&disabled, &checked);
        }
    }

    fn apply_now(&self, disabled: &[String], checked: &[String]) {
        if let Ok(items) = self.items.lock() {
            for (id, item) in items.iter() {
                report(id, item.set_enabled(!disabled.contains(id)));
            }
        }
        if let Ok(checks) = self.checks.lock() {
            for (id, item) in checks.iter() {
                report(id, item.set_enabled(!disabled.contains(id)));
                report(id, item.set_checked(checked.contains(id)));
            }
        }
    }
}

fn report(id: &str, result: tauri::Result<()>) {
    if let Err(err) = result {
        tracing::error!(error = ?err, id, context = "failed to update a menu item");
    }
}

pub struct Collected<R: Runtime> {
    items: HashMap<String, MenuItem<R>>,
    checks: HashMap<String, CheckMenuItem<R>>,
}

fn submenu<R: Runtime>(
    app: &AppHandle<R>,
    title: &str,
    entries: &[Entry],
    overrides: &HashMap<String, String>,
    collected: &mut Collected<R>,
) -> tauri::Result<Submenu<R>> {
    fill(
        app,
        SubmenuBuilder::new(app, title),
        entries,
        overrides,
        collected,
    )?
    .build()
}

/// Appends `entries` to a menu that may already hold the platform's own items.
fn fill<'m, R: Runtime>(
    app: &'m AppHandle<R>,
    mut builder: SubmenuBuilder<'m, R, AppHandle<R>>,
    entries: &[Entry],
    overrides: &HashMap<String, String>,
    collected: &mut Collected<R>,
) -> tauri::Result<SubmenuBuilder<'m, R, AppHandle<R>>> {
    for entry in tidy(entries) {
        match entry {
            Entry::Separator => builder = builder.separator(),
            Entry::Item(id, label, fallback) => {
                let mut item = MenuItemBuilder::with_id(*id, *label);
                if let Some(keys) = accelerator(overrides, id, fallback.as_ref()) {
                    item = item.accelerator(keys);
                }
                let item = item.build(app)?;
                builder = builder.item(&item);
                collected.items.insert((*id).to_owned(), item);
            }
            Entry::Check(id, label, fallback) => {
                let mut item = CheckMenuItemBuilder::with_id(*id, *label);
                if let Some(keys) = accelerator(overrides, id, fallback.as_ref()) {
                    item = item.accelerator(keys);
                }
                let item = item.build(app)?;
                builder = builder.item(&item);
                collected.checks.insert((*id).to_owned(), item);
            }
            Entry::Nested(title, inner) => {
                let nested = submenu(app, title, inner, overrides, collected)?;
                builder = builder.item(&nested);
            }
        }
    }
    Ok(builder)
}

pub fn build<R: Runtime>(
    app: &AppHandle<R>,
    overrides: &HashMap<String, String>,
    active_layout: &str,
) -> tauri::Result<(Menu<R>, Collected<R>)> {
    let mut collected = Collected {
        items: HashMap::new(),
        checks: HashMap::new(),
    };
    let mut section = |title: &str, entries: &[Entry]| {
        let entries = macos::section_entries(cfg!(target_os = "macos"), entries);
        if cfg!(target_os = "macos") && title == "Help" {
            fill(
                app,
                SubmenuBuilder::with_id(app, tauri::menu::HELP_SUBMENU_ID, title),
                &entries,
                overrides,
                &mut collected,
            )?
            .build()
        } else {
            submenu(app, title, &entries, overrides, &mut collected)
        }
    };

    let repository = section("Repository", REPOSITORY)?;
    let view = section("View", VIEW)?;
    let remote = section("Remote", REMOTE)?;
    let local = section("Local", LOCAL)?;
    let branch = section("Branch", BRANCH)?;
    let query = section("Query", QUERY)?;
    let tools = section("Tools", TOOLS)?;
    let help = section("Help", HELP)?;

    // Edit and Window are the OS's own items: the webview needs real clipboard entries
    // for Ctrl+C to work inside an input, and muda gives them native behaviour. GTK has no
    // Undo, Redo, Minimize, Maximize or Close of its own: muda drew them disabled, so Linux
    // gets plain items that `native_command` answers.
    let clipboard = if cfg!(target_os = "macos") {
        SubmenuBuilder::with_id(app, macos::EDIT_ID, "Edit")
    } else {
        SubmenuBuilder::new(app, "Edit")
    };
    #[cfg(target_os = "linux")]
    let clipboard = clipboard
        .item(&MenuItem::with_id(
            app,
            EDIT_UNDO,
            "Undo",
            true,
            None::<&str>,
        )?)
        .item(&MenuItem::with_id(
            app,
            EDIT_REDO,
            "Redo",
            true,
            None::<&str>,
        )?);
    #[cfg(not(target_os = "linux"))]
    let clipboard = clipboard.undo().redo();
    let clipboard = clipboard.separator().cut().copy().paste();
    let edit = if cfg!(target_os = "macos") {
        clipboard.select_all().build()?
    } else {
        // Not the predefined item: its Ctrl+A accelerator is taken by the menu and selects the
        // whole document before the page can answer. This one has no key; the page owns Ctrl+A.
        let clipboard = clipboard
            .item(&MenuItem::with_id(
                app,
                "select-all",
                "Select All",
                true,
                None::<&str>,
            )?)
            .separator();
        fill(app, clipboard, EDIT, overrides, &mut collected)?.build()?
    };
    let window = if cfg!(target_os = "macos") {
        SubmenuBuilder::with_id(app, tauri::menu::WINDOW_SUBMENU_ID, "Window")
    } else {
        SubmenuBuilder::new(app, "Window")
    };
    #[cfg(target_os = "linux")]
    let window = window
        .item(&MenuItem::with_id(
            app,
            WINDOW_MINIMIZE,
            "Minimize",
            true,
            Some("Ctrl+M"),
        )?)
        .item(&MenuItem::with_id(
            app,
            WINDOW_MAXIMIZE,
            "Maximize",
            true,
            None::<&str>,
        )?);
    #[cfg(not(target_os = "linux"))]
    let window = if cfg!(target_os = "macos") {
        window
            .minimize()
            .maximize_with_text("Zoom")
            .bring_all_to_front()
    } else {
        window.minimize().maximize()
    };
    let mut sizes = SubmenuBuilder::new(app, "Size");
    for (id, label, preset) in crate::window_place::SIZE_PRESETS {
        if preset.is_none() {
            sizes = sizes.separator();
        }
        sizes = sizes.item(&MenuItem::with_id(app, *id, *label, true, None::<&str>)?);
    }
    let window = fill(app, window.separator(), WINDOW, overrides, &mut collected)?;
    let window = window
        .separator()
        .item(&sizes.build()?)
        .item(&MenuItem::with_id(
            app,
            "reset-window-position",
            "Reset Window Position",
            true,
            None::<&str>,
        )?)
        .separator();
    #[cfg(target_os = "linux")]
    let window = window.item(&MenuItem::with_id(
        app,
        WINDOW_CLOSE,
        "Close",
        true,
        Some("Alt+F4"),
    )?);
    #[cfg(not(target_os = "linux"))]
    let window = window.item(&tauri::menu::PredefinedMenuItem::close_window(
        app,
        Some("Close"),
    )?);
    let window = window.build()?;

    let menu = Menu::with_items(
        app,
        &[
            &repository,
            &edit,
            &view,
            &remote,
            &local,
            &branch,
            &query,
            &tools,
            &window,
            &help,
        ],
    )?;

    for (id, item) in &collected.checks {
        if id.starts_with("window-layout-") {
            item.set_checked(id == active_layout)?;
        }
    }
    if cfg!(target_os = "macos") {
        menu.prepend(&macos::app_menu(app, overrides, &mut collected)?)?;
    }
    Ok((menu, collected))
}

#[cfg(target_os = "linux")]
const EDIT_UNDO: &str = "edit-undo";
#[cfg(target_os = "linux")]
const EDIT_REDO: &str = "edit-redo";
#[cfg(target_os = "linux")]
const WINDOW_MINIMIZE: &str = "window-minimize";
#[cfg(target_os = "linux")]
const WINDOW_MAXIMIZE: &str = "window-maximize";
#[cfg(target_os = "linux")]
const WINDOW_CLOSE: &str = "window-close";

/// The Linux stand-ins for muda's predefined items, on the main window (the one with this
/// bar). `false`: not one of them.
#[cfg(target_os = "linux")]
pub fn native_command<R: Runtime>(app: &AppHandle<R>, id: &str) -> bool {
    if ![
        EDIT_UNDO,
        EDIT_REDO,
        WINDOW_MINIMIZE,
        WINDOW_MAXIMIZE,
        WINDOW_CLOSE,
    ]
    .contains(&id)
    {
        return false;
    }
    let Some(window) = app.get_webview_window(crate::child_window::MAIN) else {
        return true;
    };
    let done = match id {
        EDIT_UNDO => window.eval("document.execCommand('undo')"),
        EDIT_REDO => window.eval("document.execCommand('redo')"),
        WINDOW_MINIMIZE => window.minimize(),
        WINDOW_MAXIMIZE if window.is_maximized().unwrap_or(false) => window.unmaximize(),
        WINDOW_MAXIMIZE => window.maximize(),
        _ => window.close(),
    };
    if let Err(err) = done {
        tracing::error!(error = ?err, id, context = "menu item on the main window");
    }
    true
}

impl<R: Runtime> From<Collected<R>> for MenuItems<R> {
    fn from(collected: Collected<R>) -> Self {
        Self {
            items: Mutex::new(collected.items),
            checks: Mutex::new(collected.checks),
            popup_open: AtomicBool::new(false),
            held: Mutex::new(None),
        }
    }
}

/// Rebuilds the whole bar: muda cannot change an accelerator after an item is built, so the
/// held item handles are replaced along with it.
///
/// The main window gets it, not the app: `App::set_menu` also hands it to every window
/// without a menu, and Compare and Merge dropped theirs (`child_window::open`).
pub fn rebuild<R: Runtime>(
    app: &AppHandle<R>,
    keymap: &Keymap,
    items: &MenuItems<R>,
    overrides: HashMap<String, String>,
) -> tauri::Result<()> {
    keymap.set(overrides);
    let (menu, collected) = build(app, &keymap.snapshot(), &items.checked_layout()?)?;
    #[cfg(target_os = "macos")]
    {
        app.state::<macos_window::WindowMenus<R>>()
            .rebuild_main(app, menu)?;
    }
    #[cfg(not(target_os = "macos"))]
    match app.get_webview_window(crate::child_window::MAIN) {
        // macOS has one bar for the whole app.
        Some(main) => {
            main.set_menu(menu)?;
        }
        _ => {
            app.set_menu(menu)?;
        }
    }
    items.replace(collected);
    Ok(())
}

/// Drops separators that separate nothing: repeated ones, and one at either end. A menu
/// grows an entry at a time and the rule has to live with the builder, not be applied by
/// hand each time a line is added (doc/12-risks.md, R-133).
#[must_use]
pub fn tidy(entries: &[Entry]) -> Vec<&Entry> {
    let mut kept: Vec<&Entry> = Vec::with_capacity(entries.len());
    for entry in entries {
        if matches!(entry, Entry::Separator)
            && kept
                .last()
                .is_none_or(|last| matches!(last, Entry::Separator))
        {
            continue;
        }
        kept.push(entry);
    }
    while kept
        .last()
        .is_some_and(|last| matches!(last, Entry::Separator))
    {
        kept.pop();
    }
    kept
}

#[cfg(test)]
mod separator_tests {
    use super::*;

    const ITEM: Entry = Entry::Item("a", "A", None);
    const OTHER: Entry = Entry::Item("b", "B", None);

    fn kinds(entries: &[Entry]) -> Vec<bool> {
        tidy(entries)
            .into_iter()
            .map(|entry| matches!(entry, Entry::Separator))
            .collect()
    }

    #[test]
    fn two_separators_in_a_row_become_one() {
        assert_eq!(
            kinds(&[ITEM, Entry::Separator, Entry::Separator, OTHER]),
            [false, true, false]
        );
    }

    #[test]
    fn a_separator_at_the_top_is_dropped() {
        assert_eq!(kinds(&[Entry::Separator, ITEM]), [false]);
    }

    #[test]
    fn a_separator_at_the_bottom_is_dropped() {
        assert_eq!(kinds(&[ITEM, Entry::Separator]), [false]);
    }

    #[test]
    fn a_menu_of_nothing_but_separators_comes_out_empty() {
        assert!(tidy(&[Entry::Separator, Entry::Separator]).is_empty());
    }

    #[test]
    fn a_separator_that_separates_two_things_stays() {
        assert_eq!(
            kinds(&[ITEM, Entry::Separator, OTHER]),
            [false, true, false]
        );
    }

    /// The reported case, straight from the Local menu.
    #[test]
    fn the_local_menu_has_no_double_separator() {
        let kinds = kinds(LOCAL);
        assert!(
            !kinds.windows(2).any(|pair| pair[0] && pair[1]),
            "two separators in a row survived"
        );
    }

    #[test]
    fn no_menu_of_the_application_starts_or_ends_with_a_separator() {
        for entries in [
            REPOSITORY, EDIT, VIEW, LOCAL, REMOTE, BRANCH, QUERY, TOOLS, HELP, SUBMODULE, SUBTREE,
            LFS,
        ] {
            let kinds = kinds(entries);
            assert_eq!(kinds.first(), Some(&false), "a menu began with a separator");
            assert_eq!(kinds.last(), Some(&false), "a menu ended with a separator");
        }
    }
}

#[cfg(test)]
mod nested_tests {
    use super::*;

    #[test]
    fn the_number_row_switches_tabs_and_shift_selects_view_panels() {
        let claimed = crate::accelerators::table(default_keymap_pairs(), &HashMap::new());
        let command = |keys: &str| {
            let chord = crate::accelerators::parse(keys).expect("valid shortcut");
            claimed.get(&chord).map(String::as_str)
        };
        for slot in 1..=9 {
            let id = format!("tab-select-{slot}");
            assert_eq!(command(&format!("CmdOrCtrl+{slot}")), Some(id.as_str()));
        }
        for (slot, panel) in [
            "repositories",
            "refs",
            "graph",
            "files",
            "commit",
            "diff",
            "worktrees",
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("panel-{panel}");
            assert_eq!(
                command(&format!("CmdOrCtrl+Shift+{}", slot + 1)),
                Some(id.as_str())
            );
        }
        assert_eq!(command("CmdOrCtrl+Shift+8"), Some("output"));
    }

    #[test]
    fn saved_layout_and_shortcuts_round_trip_to_the_startup_menu() {
        let dir = tempfile::tempdir().expect("temporary settings");
        let folder = dir.path();
        assert_eq!(stored_menu(folder).1, "window-layout-standard");
        app_state::settings::write_key(
            folder,
            "keymap",
            serde_json::json!({"window-layout-log": "F8"}),
        )
        .expect("write keymap");
        for (layout, expected) in [
            ("log", "window-layout-log"),
            ("workingTree", "window-layout-workingTree"),
            ("unrecognized", "window-layout-standard"),
        ] {
            app_state::settings::write_key(
                folder,
                "settings",
                serde_json::json!({"activeLayout": layout}),
            )
            .expect("write layout");
            let (keys, checked) = stored_menu(folder);
            assert_eq!(checked, expected);
            assert_eq!(
                keys.get("window-layout-log").map(String::as_str),
                Some("F8")
            );
        }
    }

    #[test]
    fn window_layout_has_three_checkable_choices_and_a_size_reset() {
        let [Entry::Nested("Layout", choices), ..] = WINDOW else {
            panic!("Window must contain Layout");
        };
        let patterns = [
            ("window-layout-standard", "Standard", "CmdOrCtrl+Alt+1"),
            ("window-layout-log", "Log", "CmdOrCtrl+Alt+2"),
            (
                "window-layout-workingTree",
                "Working Tree",
                "CmdOrCtrl+Alt+3",
            ),
        ];
        let checks: Vec<_> = choices
            .iter()
            .filter_map(|entry| match entry {
                Entry::Check(id, label, Some(keys)) => Some((*id, *label, *keys)),
                _ => None,
            })
            .collect();
        assert_eq!(checks, patterns);
        assert!(matches!(
            choices.last(),
            Some(Entry::Item("window-layout-reset", "Reset Layout", None))
        ));
        let defaults = default_keymap_pairs();
        for (id, _, keys) in checks {
            assert!(defaults.contains(&(id, Some(keys))));
        }
    }

    #[test]
    fn mac_application_commands_move_together_and_window_close_owns_command_w() {
        let mac = keymap_for(true);
        let desktop = keymap_for(false);
        for (id, key, desktop_section) in [
            ("about", None, "Help"),
            ("check-updates", None, "Help"),
            ("settings", Some("CmdOrCtrl+,"), "Edit"),
            ("exit", Some("CmdOrCtrl+Q"), "Repository"),
        ] {
            let moved = mac.iter().filter(|row| row.id == id).collect::<Vec<_>>();
            assert_eq!(moved.len(), 1);
            assert_eq!(moved[0].section, "Cogit");
            assert_eq!(moved[0].default_accelerator.as_deref(), key);
            assert!(
                desktop
                    .iter()
                    .any(|row| row.id == id && row.section == desktop_section)
            );
        }
        let close = |rows: &[KeyBinding]| {
            rows.iter()
                .find(|row| row.id == "close")
                .unwrap()
                .default_accelerator
                .clone()
        };
        assert_eq!(close(&mac), None);
        assert_eq!(close(&desktop).as_deref(), Some("CmdOrCtrl+W"));
    }

    /// Repository ▸ Edit Git Config ▸ Repository / User: a submenu's items are commands
    /// like any other, so the keymap and the window accelerators must see them.
    #[test]
    fn items_inside_a_nested_menu_are_in_the_keymap() {
        let ids: Vec<&str> = default_keymap_pairs()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert!(ids.contains(&"edit-config-repository"), "{ids:?}");
        assert!(ids.contains(&"edit-config-user"), "{ids:?}");
    }

    /// #43: Refresh left the bar, F5 stayed the window's.
    #[test]
    fn refresh_is_off_the_bar_but_f5_still_belongs_to_the_window() {
        let listed = leaves(REPOSITORY)
            .into_iter()
            .any(|entry| matches!(entry, Entry::Item("refresh", ..)));
        assert!(!listed, "Repository ▸ Refresh is still in the menu");
        assert!(default_keymap_pairs().contains(&("refresh", Some("F5"))));
        let row = default_keymap()
            .into_iter()
            .find(|row| row.id == "refresh")
            .expect("listed in the keymap editor");
        assert_eq!(row.section, "Repository");
    }

    /// 11 §4: Commit, Commit with Amend and the message field answer anywhere in the window.
    #[test]
    fn the_commit_keys_belong_to_the_window() {
        let pairs = default_keymap_pairs();
        assert!(pairs.contains(&("commit", Some("CmdOrCtrl+Enter"))));
        assert!(pairs.contains(&("commit-amend", Some("CmdOrCtrl+Shift+Enter"))));
        assert!(pairs.contains(&("commit-window", Some("CmdOrCtrl+K"))));
        let claimed = crate::accelerators::table(pairs, &HashMap::new());
        for keys in ["CmdOrCtrl+Enter", "CmdOrCtrl+Shift+Enter", "CmdOrCtrl+K"] {
            let chord = crate::accelerators::parse(keys).expect("parses");
            assert!(claimed.contains_key(&chord), "{keys}");
        }
        let row = default_keymap()
            .into_iter()
            .find(|row| row.id == "commit-amend")
            .expect("listed");
        assert_eq!(row.section, "Local");
    }

    /// 11 promised these and the toolbar and file menus showed them, but no item had them.
    #[test]
    fn the_registry_keys_are_the_window_s() {
        let pairs = default_keymap_pairs();
        for pair in [
            ("stage", Some("CmdOrCtrl+T")),
            ("unstage", Some("CmdOrCtrl+Shift+T")),
            ("fetch-all", Some("CmdOrCtrl+Alt+Shift+F")),
            ("blame", Some("CmdOrCtrl+Shift+L")),
            ("copy-sha", Some("CmdOrCtrl+Shift+Y")),
            ("branch", Some("F7")),
            ("tag", Some("Shift+F7")),
            ("rebase-i", Some("CmdOrCtrl+Shift+R")),
        ] {
            assert!(pairs.contains(&pair), "{pair:?}");
        }
    }

    #[test]
    fn the_keymap_editor_lists_them_under_their_menu() {
        let row = default_keymap()
            .into_iter()
            .find(|row| row.id == "edit-config-user")
            .expect("listed");
        assert_eq!(row.section, "Repository");
    }

    /// Repository ▸ Clone…, beside Open.
    #[test]
    fn clone_follows_open_in_the_repository_menu() {
        let ids: Vec<&str> = leaves(REPOSITORY)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item(id, ..) => Some(*id),
                _ => None,
            })
            .collect();
        let open = ids.iter().position(|id| *id == "open").expect("Open");
        assert_eq!(ids.get(open + 1), Some(&"clone"), "{ids:?}");
    }
}

#[cfg(test)]
mod spelling_tests {
    use super::*;

    fn titles(entries: &[Entry], out: &mut Vec<String>) {
        for entry in entries {
            if let Entry::Nested(title, inner) = entry {
                out.push((*title).to_owned());
                titles(inner, out);
            }
        }
    }

    /// Item 17 of 25.09 (R-615): the menu bar reads like the rest of the window.
    #[test]
    fn every_menu_label_is_spelled_the_american_way() {
        const BRITISH: &[&str] = &[
            "initialis",
            "synchronis",
            "maximis",
            "minimis",
            "customis",
            "organis",
            "recognis",
            "colour",
            "behaviour",
            "centre",
            "grey",
            "licence",
            "cancelled",
        ];
        let mut labels: Vec<String> = default_keymap().into_iter().map(|row| row.label).collect();
        for (section, entries) in SECTIONS {
            labels.push((*section).to_owned());
            titles(entries, &mut labels);
        }
        let british: Vec<&String> = labels
            .iter()
            .filter(|label| {
                let lower = label.to_lowercase();
                BRITISH.iter().any(|stem| lower.contains(stem))
            })
            .collect();
        assert!(british.is_empty(), "{british:?}");
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;

    fn outline(entries: &[Entry]) -> Vec<String> {
        tidy(entries)
            .into_iter()
            .map(|entry| match entry {
                Entry::Item(_, label, _) | Entry::Check(_, label, _) => (*label).to_owned(),
                Entry::Separator => "-".to_owned(),
                Entry::Nested(title, inner) => format!("{title} ▸ {:?}", outline(inner)),
            })
            .collect()
    }

    fn nested(title: &str) -> &'static [Entry] {
        REMOTE
            .iter()
            .find_map(|entry| match entry {
                Entry::Nested(name, inner) if *name == title => Some(*inner),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Remote has no {title} submenu"))
    }

    #[test]
    fn the_submodule_menu_is_in_the_asked_order() {
        assert_eq!(
            outline(nested("Submodule")),
            [
                "Initialize",
                "Synchronize",
                "Reset…",
                "-",
                "Add…",
                "-",
                "Deactivate…",
                "Deinit…",
                "Unregister…"
            ]
        );
    }

    #[test]
    fn the_subtree_menu_is_in_the_asked_order() {
        assert_eq!(
            outline(nested("Subtree")),
            ["Add…", "-", "Merge…", "Split…", "Reset…", "-", "Push…"]
        );
    }

    /// #46: next to Submodule and Subtree, where the other extensions of a remote live.
    #[test]
    fn lfs_sits_beside_submodule_and_subtree() {
        assert_eq!(
            outline(nested("LFS")),
            [
                "Install",
                "Track…",
                "-",
                "Lock",
                "Unlock",
                "Show Locks",
                "-",
                "Prune…"
            ]
        );
        let titles: Vec<&str> = REMOTE
            .iter()
            .filter_map(|entry| match entry {
                Entry::Nested(title, _) => Some(*title),
                _ => None,
            })
            .collect();
        assert_eq!(titles, ["Submodule", "Subtree", "LFS"]);
    }

    #[test]
    fn bisect_is_under_branch() {
        let bisect = BRANCH
            .iter()
            .find_map(|entry| match entry {
                Entry::Nested("Bisect", inner) => Some(*inner),
                _ => None,
            })
            .expect("Branch has a Bisect submenu");
        assert_eq!(
            outline(bisect),
            [
                "Start…",
                "-",
                "Mark HEAD as Good",
                "Mark HEAD as Bad",
                "Skip HEAD",
                "-",
                "Reset"
            ]
        );
    }

    #[test]
    fn synchronize_is_a_remote_command_with_the_sync_key() {
        assert!(default_keymap_pairs().contains(&("synchronize", Some("CmdOrCtrl+Shift+S"))));
        let row = default_keymap()
            .into_iter()
            .find(|row| row.id == "synchronize")
            .expect("listed");
        assert_eq!(row.section, "Remote");
    }

    /// Enabled by id: two items sharing one would be enabled and disabled together.
    #[test]
    fn no_two_items_share_an_id() {
        let mut ids: Vec<&str> = default_keymap_pairs()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }

    /// #42: Cogit's own settings moved to `Edit ▸ Preferences…`.
    #[test]
    fn settings_in_the_repository_menu_are_the_repository_s() {
        let repository = leaves(REPOSITORY);
        assert!(
            repository
                .iter()
                .any(|entry| matches!(entry, Entry::Item("repo-settings", "Settings…", _)))
        );
        assert!(
            !repository
                .iter()
                .any(|entry| matches!(entry, Entry::Item("settings", ..)))
        );
        assert!(default_keymap_pairs().contains(&("settings", Some("CmdOrCtrl+,"))));
        let row = default_keymap()
            .into_iter()
            .find(|row| row.id == "settings")
            .expect("listed");
        assert_eq!(
            (row.section.as_str(), row.label.as_str()),
            (
                if cfg!(target_os = "macos") {
                    "Cogit"
                } else {
                    "Edit"
                },
                "Preferences…"
            )
        );
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    /// The toolbar is set up in Preferences ▸ Toolbar only; Edit keeps Preferences….
    #[test]
    fn configure_toolbar_is_gone_from_the_edit_menu() {
        assert!(
            !default_keymap()
                .iter()
                .any(|row| row.id == "configure-toolbar")
        );
        assert!(
            !EDIT
                .iter()
                .any(|entry| matches!(entry, Entry::Item("configure-toolbar", ..)))
        );
        assert!(
            EDIT.iter()
                .any(|entry| matches!(entry, Entry::Item("settings", "Preferences…", _)))
        );
    }
}

#[cfg(test)]
mod accelerator_tests {
    use super::*;

    /// Every `.ts` and `.svelte` file of the page but tests and the generated bindings.
    fn page_sources() -> String {
        fn walk(dir: &std::path::Path, out: &mut String) {
            for entry in std::fs::read_dir(dir)
                .expect("frontend/src is readable")
                .flatten()
            {
                let path = entry.path();
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                if path.is_dir() {
                    walk(&path, out);
                } else if (name.ends_with(".ts") || name.ends_with(".svelte"))
                    && !name.contains(".test.")
                    && name != "bindings.ts"
                {
                    out.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
                }
            }
        }
        let mut out = String::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../frontend/src"),
            &mut out,
        );
        out
    }

    // Ctrl+K ran nothing under Linux: it lived only in the WebView2 hook. Each key of the
    // keymap has to reach a command on every platform and the page has to answer the id.
    #[test]
    fn every_accelerator_reaches_a_command_the_page_runs() {
        let page = page_sources();
        let table = crate::accelerators::table(default_keymap_pairs(), &HashMap::new());
        let native = ["copy-diagnostics", "reset-window-position"];
        let mut unhandled = Vec::new();
        for row in default_keymap() {
            let Some(keys) = row.default_accelerator.as_deref() else {
                continue;
            };
            // Windows: the hook claims the key and dispatches its id.
            let chord = crate::accelerators::parse(keys)
                .unwrap_or_else(|| panic!("{}: {keys} does not parse", row.id));
            assert_eq!(
                table.get(&chord),
                Some(&row.id),
                "{keys} claims another command"
            );
            // Elsewhere: the bar's native item, or the page (`pageCommand`) for one off it.
            let off_the_bar = OFF_THE_BAR
                .iter()
                .flat_map(|(_, entries)| leaves(entries))
                .any(|entry| matches!(entry, Entry::Item(id, ..) if *id == row.id));
            assert_eq!(row.on_bar, !off_the_bar, "{}", row.id);
            if native.contains(&row.id.as_str()) {
                continue;
            }
            let quoted = [
                format!("\"{}\"", row.id),
                format!("'{}'", row.id),
                format!("`{}`", row.id),
            ];
            // `panel-${panel}`: a family of ids built from one template.
            let templated = row
                .id
                .match_indices('-')
                .any(|(at, _)| page.contains(&format!("`{}-${{", &row.id[..at])));
            if !templated && !quoted.iter().any(|literal| page.contains(literal.as_str())) {
                unhandled.push(row.id);
            }
        }
        assert!(
            unhandled.is_empty(),
            "the page has no handler for {unhandled:?}"
        );
    }
}
