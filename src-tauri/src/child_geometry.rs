//! The size each kind of child window was left at. The next window of the kind opens at it,
//! maximized if the last one was, still in the middle of the main window's monitor.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{LogicalSize, WebviewWindow, WindowEvent};

use crate::child_window::Shape;

pub const FILE: &str = "child-windows.json";

/// Logical pixels of the client area: the next window may open on a monitor of another scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Left {
    width: f64,
    height: f64,
    maximized: bool,
}

type Kinds = BTreeMap<String, Left>;

struct Store {
    file: PathBuf,
    kinds: Kinds,
}

static STORE: parking_lot::Mutex<Option<Store>> = parking_lot::Mutex::new(None);

fn read(file: &Path) -> Kinds {
    let Ok(bytes) = std::fs::read(file) else {
        return Kinds::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|err| {
        tracing::warn!(error = %err, file = %file.display(), "unreadable sizes of child windows; using the defaults");
        Kinds::new()
    })
}

fn write(store: &Store) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(&store.kinds).map_err(std::io::Error::other)?;
    app_state::settings::publish_snapshot(&store.file, &text)
}

/// Called once at startup; until then nothing is remembered.
pub fn load(config_dir: &Path) {
    let file = config_dir.join(FILE);
    let kinds = read(&file);
    *STORE.lock() = Some(Store { file, kinds });
}

/// The client size to open at: the one left behind, within the kind's minimum and `screen`,
/// or the kind's own when nothing usable was kept.
#[must_use]
fn size_for(left: Option<Left>, shape: &Shape, screen: Option<(f64, f64)>) -> (f64, f64) {
    let (width, height) = match left {
        Some(left) if left.width >= 1.0 && left.height >= 1.0 => (left.width, left.height),
        _ => (shape.width, shape.height),
    };
    let (most_wide, most_tall) = screen.unwrap_or((f64::INFINITY, f64::INFINITY));
    (
        width.min(most_wide).max(shape.min_width),
        height.min(most_tall).max(shape.min_height),
    )
}

impl Left {
    /// A maximized window keeps the size it had before, which is what Restore gives back.
    fn resized(&mut self, size: (f64, f64), maximized: bool) {
        self.maximized = maximized;
        if !maximized && size.0 >= 1.0 && size.1 >= 1.0 {
            (self.width, self.height) = size;
        }
    }
}

/// Sizes a window not shown yet the way the last one of its `kind` was left. It is centered
/// once it has its size; maximizing comes last, as any later resize would undo it.
pub fn apply<R: tauri::Runtime>(
    window: &WebviewWindow<R>,
    main: &WebviewWindow<R>,
    kind: &str,
    shape: &Shape,
) -> tauri::Result<()> {
    let left = STORE
        .lock()
        .as_ref()
        .and_then(|store| store.kinds.get(kind).copied());
    let screen = main.current_monitor().ok().flatten().map(|monitor| {
        let area = monitor
            .work_area()
            .size
            .to_logical::<f64>(monitor.scale_factor());
        (area.width, area.height)
    });
    let (width, height) = size_for(left, shape, screen);
    window.set_size(LogicalSize::new(width, height))?;
    crate::window_place::centre_on_monitor_of(window, main);
    if left.is_some_and(|left| left.maximized) {
        window.maximize()?;
    }
    track(
        window,
        kind.to_owned(),
        Left {
            width,
            height,
            maximized: false,
        },
    );
    Ok(())
}

fn track<R: tauri::Runtime>(window: &WebviewWindow<R>, kind: String, opened: Left) {
    let tracked = window.clone();
    let now = parking_lot::Mutex::new(opened);
    window.on_window_event(move |event| match event {
        WindowEvent::Resized(size) => {
            // Hidden, the window is still being set up; minimized, it has no size of its own.
            if !tracked.is_visible().unwrap_or_default()
                || tracked.is_minimized().unwrap_or_default()
            {
                return;
            }
            let logical = size.to_logical::<f64>(tracked.scale_factor().unwrap_or(1.0));
            now.lock().resized(
                (logical.width, logical.height),
                tracked.is_maximized().unwrap_or_default(),
            );
        }
        WindowEvent::Destroyed => keep(&kind, *now.lock()),
        _ => {}
    });
}

fn keep(kind: &str, left: Left) {
    let mut store = STORE.lock();
    let Some(store) = store.as_mut() else { return };
    if store.kinds.get(kind) == Some(&left) {
        return;
    }
    store.kinds.insert(kind.to_owned(), left);
    if let Err(err) = write(store) {
        tracing::warn!(error = %err, file = %store.file.display(), "cannot save the sizes of child windows");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SHAPE: Shape = Shape {
        width: 1000.0,
        height: 720.0,
        min_width: 600.0,
        min_height: 400.0,
    };

    fn left(width: f64, height: f64) -> Option<Left> {
        Some(Left {
            width,
            height,
            maximized: false,
        })
    }

    #[test]
    fn a_kind_opens_at_the_size_it_was_left_at() {
        assert_eq!(size_for(None, &SHAPE, None), (1000.0, 720.0));
        assert_eq!(size_for(left(1500.0, 900.0), &SHAPE, None), (1500.0, 900.0));
        assert_eq!(size_for(left(0.0, 0.0), &SHAPE, None), (1000.0, 720.0));
    }

    #[test]
    fn a_size_from_a_larger_monitor_is_cut_down_but_never_below_the_minimum() {
        let laptop = Some((1280.0, 700.0));
        assert_eq!(
            size_for(left(2400.0, 1300.0), &SHAPE, laptop),
            (1280.0, 700.0)
        );
        assert_eq!(size_for(left(100.0, 100.0), &SHAPE, laptop), (600.0, 400.0));
    }

    #[test]
    fn maximizing_keeps_the_size_to_restore_to() {
        let mut now = left(1100.0, 800.0).unwrap();
        now.resized((2560.0, 1400.0), true);
        assert_eq!(
            now,
            Left {
                width: 1100.0,
                height: 800.0,
                maximized: true
            }
        );
        now.resized((1200.0, 810.0), false);
        assert_eq!(
            now,
            Left {
                width: 1200.0,
                height: 810.0,
                maximized: false
            }
        );
        now.resized((0.0, 0.0), false);
        assert_eq!((now.width, now.height), (1200.0, 810.0));
    }

    #[test]
    fn each_kind_reads_back_on_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        assert!(read(&file).is_empty());
        let mut kinds = Kinds::new();
        kinds.insert(
            "compare".to_owned(),
            Left {
                width: 1300.0,
                height: 900.0,
                maximized: true,
            },
        );
        kinds.insert("commit".to_owned(), left(800.0, 700.0).unwrap());
        write(&Store {
            file: file.clone(),
            kinds: kinds.clone(),
        })
        .unwrap();
        assert_eq!(read(&file), kinds);

        std::fs::write(&file, "not json").unwrap();
        assert!(read(&file).is_empty());
    }
}
