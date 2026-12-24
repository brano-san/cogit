//! The Edit window: one working-tree file in the built-in editor, in a window of its own.
//! One window per file: Edit on a file already open brings its window forward.

use git_engine::GitError;

use crate::child_window::{self, Shape, encode};

pub const SHAPE: Shape = Shape {
    width: 1100.0,
    height: 800.0,
    min_width: 600.0,
    min_height: 400.0,
};

/// `<file> — Edit — Cogit`; the page adds ` *` while there are unsaved edits.
#[must_use]
pub fn title(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    format!("{name} — Edit — Cogit")
}

/// In the URL rather than in shared state: the window rebuilds itself after a webview
/// reload (T2.5), and it is also how an open window for the same file is recognized.
#[must_use]
pub fn url(repo: u32, path: &str) -> String {
    format!("editor.html?repo={repo}&path={}", encode(path))
}

/// Brings forward the window already editing this file, or opens one on the main
/// window's monitor. Blocks while the window is built, so never call it on the main thread.
pub fn reveal_or_open(app: &tauri::AppHandle, repo: u32, path: &str) -> Result<(), GitError> {
    let found = child_window::existing_or_open(
        app,
        "editor",
        (repo, path),
        |open| child_window::shows(open, "editor", repo, path),
        || child_window::open(app, "editor", url(repo, path), title(path), SHAPE),
    )
    .map_err(|err| GitError::Internal(format!("cannot open the editor: {err}")))?;
    let Some(window) = found else {
        return Ok(());
    };
    window
        .unminimize()
        .and_then(|()| window.set_focus())
        .map_err(|err| GitError::Internal(format!("cannot focus the editor: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_names_the_file() {
        assert_eq!(title("src/lib/a b.rs"), "a b.rs — Edit — Cogit");
    }

    #[test]
    fn an_open_window_is_recognized_by_its_repository_and_file() {
        let open = |address: &str| tauri::Url::parse(address).unwrap();
        let here = "src/a b.rs";
        let address = format!("http://tauri.localhost/{}", url(1, here));
        assert!(child_window::shows(&open(&address), "editor", 1, here));
        assert!(!child_window::shows(&open(&address), "editor", 2, here));
        assert!(!child_window::shows(
            &open("http://tauri.localhost/solver.html?repo=1&path=src/a%20b.rs"),
            "editor",
            1,
            here
        ));
    }
}
