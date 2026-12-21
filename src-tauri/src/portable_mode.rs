//! The portable build: every file the app writes lives in `Cogit-data` beside the binary
//! (doc/13-distribution.md). In a normal build nothing here runs: `activate` returns `None`
//! and `portable::layout()` stays empty.
//!
//! A binary is portable when the last byte of [`MARKER`] is `1`. The release builds the
//! program once and `scripts/ci/mark-portable.mjs` flips that byte in the copy that becomes
//! the portable zip or AppImage, before it is signed: a second build only for this flag cost
//! a whole fat-LTO link per platform. The cargo feature `portable` ships the byte already set,
//! for local runs and tests.

use portable::Layout;

/// The script finds it by this text, which must occur once in the binary.
pub const MARKER_PREFIX: &[u8] = b"COGIT-PORTABLE-BUILD-FLAG:";

/// Not `const`: a static is one place in the file, which the script can patch.
#[used]
static MARKER: [u8; MARKER_PREFIX.len() + 1] = if cfg!(feature = "portable") {
    *b"COGIT-PORTABLE-BUILD-FLAG:1"
} else {
    *b"COGIT-PORTABLE-BUILD-FLAG:0"
};

/// Whether this binary is the portable build.
#[allow(unsafe_code)]
pub fn enabled() -> bool {
    let flag = &MARKER[MARKER_PREFIX.len()];
    // SAFETY: a read of an initialized `u8` through a valid reference. Volatile, so the
    // optimizer cannot fold in the value it compiled: the byte may be patched in the file.
    unsafe { std::ptr::read_volatile(flag) == b'1' }
}

/// First thing in `run()`: single-threaded, before GTK, Tauri and the logger read the
/// environment. A data folder that cannot be written stops the start (exit code 1,
/// message on stderr); the app never falls back to the system's folders.
#[allow(unsafe_code, clippy::missing_safety_doc)]
pub unsafe fn activate() -> anyhow::Result<Option<&'static Layout>> {
    if !enabled() {
        return Ok(None);
    }
    let folder = portable::locate()?;
    Ok(Some(unsafe {
        portable::activate(Layout::in_folder(&folder))
    }?))
}

/// The windows the config declares are created here, because Tauri places the webview
/// profile of a config window in the system's local data folder and accepts no absolute
/// path for it. Every window, children included, shares this one profile.
pub fn create_config_windows(app: &tauri::App, layout: &Layout) -> tauri::Result<()> {
    for config in &app.config().app.windows {
        tauri::WebviewWindowBuilder::from_config(app, config)?
            .data_directory(layout.local())
            .build()?;
    }
    Ok(())
}

pub fn hold_config_windows(context: &mut tauri::Context) {
    for window in &mut context.config_mut().app.windows {
        window.create = false;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_marker_starts_with_the_prefix_the_script_looks_for() {
        assert!(MARKER.starts_with(MARKER_PREFIX));
        assert_eq!(enabled(), cfg!(feature = "portable"));
    }

    #[cfg(not(feature = "portable"))]
    #[test]
    fn a_normal_build_redirects_and_creates_nothing() {
        assert!(!enabled());
        assert!(portable::layout().is_none());
    }

    #[cfg(feature = "portable")]
    #[test]
    fn the_portable_build_creates_the_config_windows_itself() {
        let mut context = tauri::generate_context!();
        assert!(!context.config().app.windows.is_empty());
        hold_config_windows(&mut context);
        assert!(context.config().app.windows.iter().all(|w| !w.create));
    }
}
