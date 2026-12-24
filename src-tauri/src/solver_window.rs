//! The Conflict Solver window: one conflicted file, three panes, in a window of its own.

use git_engine::GitError;

use crate::child_window::{self, Shape, encode};

pub const TITLE_PREFIX: &str = "Cogit — Conflict Solver — ";

pub const SHAPE: Shape = Shape {
    width: 1360.0,
    height: 800.0,
    min_width: 900.0,
    min_height: 520.0,
};

#[must_use]
pub fn title(path: &str) -> String {
    format!("{TITLE_PREFIX}{path}")
}

/// In the URL rather than in shared state: the window rebuilds itself after a webview
/// reload (T2.5), and it is also how an open window for the same file is recognized.
#[must_use]
pub fn url(repo: u32, path: &str, external_tool: bool) -> String {
    let tool = if external_tool { "&tool=1" } else { "" };
    format!("solver.html?repo={repo}&path={}{tool}", encode(path))
}

/// Brings forward the window already open for this file, or opens one. `external_tool`
/// has it start the merge tool as soon as it is up.
/// Blocks while the window is built, so never call it on the main thread (R-201).
pub fn reveal_or_open(
    app: &tauri::AppHandle,
    repo: u32,
    path: &str,
    external_tool: bool,
    ssh: bool,
) -> Result<(), GitError> {
    let external_tool = external_tool && !ssh;
    let mut address = url(repo, path, external_tool);
    if ssh {
        address.push_str("&ssh=true");
    }
    let found = child_window::existing_or_open(
        app,
        "solver",
        (repo, path),
        |open| child_window::shows(open, "solver", repo, path),
        || child_window::open(app, "solver", address, title(path), SHAPE),
    )
    .map_err(|err| GitError::Internal(format!("cannot open the Conflict Solver: {err}")))?;
    let Some(window) = found else {
        return Ok(());
    };
    let focused = window.unminimize().and_then(|()| window.set_focus());
    let asked = if external_tool {
        window.eval(child_window::menu_script("external-tool"))
    } else {
        Ok(())
    };
    focused
        .and(asked)
        .map_err(|err| GitError::Internal(format!("cannot focus the solver: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_names_the_window_and_the_file() {
        assert_eq!(
            title("src/device/plate_navboard2.cpp"),
            "Cogit — Conflict Solver — src/device/plate_navboard2.cpp"
        );
    }

    #[test]
    fn the_url_asks_for_the_external_tool_only_when_told_to() {
        assert!(url(1, "a", true).ends_with("&tool=1"));
        assert!(!url(1, "a", false).contains("tool"));
    }

    #[test]
    fn the_url_survives_any_character_a_path_can_hold() {
        assert_eq!(
            url(3, "папка/a b&c#d+e.rs", false),
            "solver.html?repo=3&path=%D0%BF%D0%B0%D0%BF%D0%BA%D0%B0/a%20b%26c%23d%2Be.rs"
        );
    }

    #[test]
    fn an_open_window_is_recognized_by_its_repository_and_file_whatever_its_origin() {
        let open = |address: &str| tauri::Url::parse(address).unwrap();
        let here = "src/a b.rs";
        for origin in ["http://localhost:1420", "http://tauri.localhost"] {
            let address = format!("{origin}/{}", url(1, here, true));
            assert!(child_window::shows(&open(&address), "solver", 1, here));
        }
        let page = "http://tauri.localhost/solver.html";
        assert!(!child_window::shows(
            &open(&format!("{page}?repo=1&path=src/other.rs")),
            "solver",
            1,
            here
        ));
        assert!(!child_window::shows(
            &open(&format!("{page}?repo=2&path=src/a%20b.rs")),
            "solver",
            1,
            here
        ));
        assert!(!child_window::shows(
            &open("http://tauri.localhost/blame.html?repo=1&path=src/a%20b.rs"),
            "solver",
            1,
            here
        ));
    }
}
