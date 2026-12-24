//! The application rather than a repository: About, licences, settings, the webview's reports.

use super::{blocking, blocking_or_default};
use git_engine::GitError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::utils::config::BundleType;

/// specta follows serde, so a DTO without `camelCase` reads `undefined` in the UI.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub debug_build: bool,
    /// What a bug report needs to identify the build (doc/12-risks.md, R-146).
    pub commit: String,
    /// Built from a tree with uncommitted code, so the commit alone does not describe it.
    pub dirty: bool,
    #[specta(type = specta_typescript::Number)]
    pub built_at: i64,
    pub repository: String,
    pub os: app_state::environment::OsInfo,
    /// The engine actually rendering this window — the one the user has to update when a
    /// CSS feature is missing, and the one Cogit cannot ship itself.
    pub renderer: String,
    pub git: String,
    pub rustc: String,
    pub tauri: String,
    /// The `gix` version the reads go through.
    pub git_library: String,
    pub log_path: String,
    pub log_dir: String,
    pub settings_path: String,
    /// The `Cogit-data` folder of the portable build; `None` in a normal one.
    pub portable_dir: Option<String>,
    /// Whether this build can replace itself (the updater plugin is registered).
    pub self_update: bool,
    /// Entries of the pre-rename app folder that stayed behind, for the main window to tell.
    pub legacy_note: Option<String>,
    pub displays: Vec<app_state::environment::DisplayInfo>,
}

/// The Rust half of the third-party licence list, written by `build.rs`.
const THIRD_PARTY_CRATES: &str = include_str!(concat!(env!("OUT_DIR"), "/third-party-crates.txt"));

/// Async: it spawns `git --version` and reads the registry, neither of which belongs on
/// the main thread that a plain command runs on.
#[tauri::command]
#[specta::specta]
pub async fn app_info(
    window: tauri::Window,
    state: tauri::State<'_, crate::AppContext>,
) -> Result<AppInfo, GitError> {
    let log_path = state.log_path.clone();
    let settings_path = app_state::settings::path(&state.config_dir);
    let legacy_note = state.legacy_note.clone();
    let displays = displays(&window);

    blocking("app_info", move || {
        let webview = tauri::webview_version().ok();
        Ok(AppInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            debug_build: cfg!(debug_assertions),
            commit: env!("COGIT_COMMIT").to_owned(),
            dirty: env!("COGIT_DIRTY") == "true",
            built_at: env!("COGIT_BUILT_AT").parse().unwrap_or_default(),
            repository: env!("CARGO_PKG_REPOSITORY").to_owned(),
            os: app_state::environment::os_info(),
            renderer: app_state::environment::renderer_label(
                std::env::consts::OS,
                webview.as_deref(),
            ),
            git: git_engine::git_version().unwrap_or_else(|_| "not found".to_owned()),
            rustc: env!("COGIT_RUSTC").to_owned(),
            tauri: tauri::VERSION.to_owned(),
            git_library: git_engine::gix_version().to_owned(),
            log_dir: log_path
                .parent()
                .map(|dir| dir.display().to_string())
                .unwrap_or_default(),
            log_path: log_path.display().to_string(),
            settings_path: settings_path.display().to_string(),
            portable_dir: portable::layout().map(|layout| layout.root().display().to_string()),
            self_update: self_updates(portable::layout().is_some()),
            legacy_note,
            displays,
        })
    })
    .await
}

/// What the updater plugin's `Update` is built from in the page.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FoundUpdate {
    /// The update's entry in the webview's resource table.
    pub rid: u32,
    pub version: String,
    pub current_version: String,
    pub body: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub async fn check_update(webview: tauri::Webview) -> Result<Option<FoundUpdate>, GitError> {
    if !self_updates(portable::layout().is_some()) {
        return Ok(None);
    }
    let proxy = blocking("check_update", || {
        Ok(app_state::settings::network_proxy(false))
    })
    .await?;
    check_with_proxy(webview, proxy.as_deref()).await
}

async fn check_with_proxy(
    webview: tauri::Webview,
    proxy: Option<&str>,
) -> Result<Option<FoundUpdate>, GitError> {
    use tauri::Manager as _;
    use tauri_plugin_updater::UpdaterExt as _;
    let builder = webview.updater_builder();
    let builder = match proxy {
        None => builder,
        Some("") => builder.no_proxy(),
        Some("invalid://") => {
            return Err(GitError::InvalidState("Check your proxy settings.".into()));
        }
        Some(url) => builder.proxy(
            url.parse()
                .map_err(|_| GitError::InvalidState("Invalid updater proxy URL.".into()))?,
        ),
    };
    let failed = |err: tauri_plugin_updater::Error| GitError::Io(err.to_string());
    let Some(update) = builder
        .build()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)?
    else {
        return Ok(None);
    };
    Ok(Some(FoundUpdate {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        body: update.body.clone(),
        rid: webview.resources_table().add(update),
    }))
}

pub(crate) fn self_updates(portable: bool) -> bool {
    let signed_app_exe = if option_env!("COGIT_MACOS_UPDATER") == Some("true") {
        tauri::utils::platform::current_exe()
            .inspect_err(
                |err| tracing::warn!(error = ?err, context = "cannot locate the app for updates"),
            )
            .ok()
    } else {
        None
    };
    self_updates_for_build(
        portable,
        tauri::utils::platform::bundle_type(),
        signed_app_exe.as_deref(),
    )
}

fn self_updates_for_build(
    portable: bool,
    bundle: Option<BundleType>,
    signed_app_exe: Option<&Path>,
) -> bool {
    !portable
        && match bundle {
            Some(BundleType::App) => signed_app_exe.and_then(Path::parent).is_some_and(|dir| {
                dir.ends_with("Contents/MacOS")
                    && dir
                        .ancestors()
                        .nth(2)
                        .and_then(Path::extension)
                        .is_some_and(|ext| ext == "app")
            }),
            Some(_) => true,
            None => false,
        }
}

#[cfg(test)]
mod tests {
    use super::{BundleType, Path, self_updates_for_build};

    #[test]
    fn mac_requires_a_signed_install_with_an_updater_archive() {
        let can_update =
            |portable, exe| self_updates_for_build(portable, Some(BundleType::App), exe);
        let app = Some(Path::new("/Applications/Cogit.app/Contents/MacOS/cogit"));
        assert!(can_update(false, app));
        assert!(!can_update(false, None));
        assert!(!can_update(false, Some(Path::new("/tmp/cogit"))));
        assert!(!can_update(true, app));
    }

    #[test]
    fn other_platforms_update_installed_nonportable_builds() {
        assert!(self_updates_for_build(false, Some(BundleType::Deb), None));
        assert!(self_updates_for_build(false, Some(BundleType::Msi), None));
        assert!(!self_updates_for_build(true, Some(BundleType::Deb), None));
        assert!(!self_updates_for_build(false, None, None));
    }
}

/// The same monitor list `window_place` reads at start-up; read-only.
fn displays(window: &tauri::Window) -> Vec<app_state::environment::DisplayInfo> {
    let monitors = window.available_monitors().unwrap_or_else(|err| {
        tracing::warn!(error = ?err, context = "cannot list the monitors for About");
        Vec::new()
    });
    let primary = window.primary_monitor().ok().flatten();
    monitors
        .iter()
        .map(|monitor| app_state::environment::DisplayInfo {
            name: monitor.name().cloned(),
            width: monitor.size().width,
            height: monitor.size().height,
            scale: monitor.scale_factor(),
            primary: primary
                .as_ref()
                .is_some_and(|main| main.position() == monitor.position()),
        })
        .collect()
}

/// Help ▸ About ▸ Third-party licences. `frontend` is the list the Vite build shipped
/// beside the page; the dev server has none.
#[tauri::command]
#[specta::specta]
pub async fn open_third_party_licences(frontend: Option<String>) -> Result<(), GitError> {
    let text = app_state::licences::document(
        env!("CARGO_PKG_VERSION"),
        THIRD_PARTY_CRATES,
        spellcheck::NOTICES,
        frontend.as_deref(),
    );
    let path = blocking("open_third_party_licences", move || {
        app_state::licences::write(&std::env::temp_dir(), &text)
            .map_err(|err| GitError::Io(format!("cannot write the license list: {err}")))
    })
    .await?;
    // The plugin would start the editor with a portable build's redirected `XDG_*`.
    blocking("open_third_party_licences", move || {
        let shown = path.display().to_string();
        crate::shell_open::open(&shown)
            .map_err(|err| GitError::Io(format!("cannot open {shown}: {err}")))
    })
    .await
}

/// The settings document as JSON text. Rust owns the file because the menu and the
/// logger read it before there is a window to ask. An error when it exists and cannot be
/// read: the page must not save its defaults over it.
#[tauri::command]
#[specta::specta]
pub async fn read_settings(app: tauri::AppHandle) -> Result<String, GitError> {
    let dir = tauri::Manager::state::<crate::AppContext>(&app)
        .config_dir
        .clone();
    blocking("read_settings", move || {
        app_state::settings::try_read_document(&dir)
            .map(|document| document.to_string())
            .map_err(|err| GitError::Io(format!("cannot read the settings: {err}")))
    })
    .await
}

/// `user-theme.json` from the config directory: a partial theme laid over the chosen one.
/// `{}` when there is none or it is damaged; the frontend validates the tokens.
#[tauri::command]
#[specta::specta]
pub async fn read_user_theme(app: tauri::AppHandle) -> String {
    let dir = tauri::Manager::state::<crate::AppContext>(&app)
        .config_dir
        .clone();
    blocking_or_default("read_user_theme", move || {
        app_state::settings::read_user_theme(&dir)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn write_setting(
    state: tauri::State<'_, crate::AppContext>,
    key: String,
    value: String,
) -> Result<(), GitError> {
    // Parsed here rather than stored raw: the same file is read back by the logger and
    // the menu, and a malformed value would take both down with it.
    let parsed: serde_json::Value = serde_json::from_str(&value)
        .map_err(|err| GitError::Internal(format!("settings value is not JSON: {err}")))?;
    let dir = state.config_dir.clone();
    blocking("write_setting", move || {
        app_state::settings::write_key(&dir, &key, parsed)
            .map_err(|err| GitError::Io(format!("cannot write the settings: {err}")))
    })
    .await
}

/// The webview's own clock: how long the user waited between an action and the screen
/// showing its result. Only the backend half is visible from Rust.
#[tauri::command]
#[specta::specta]
pub fn report_timing(label: String, ms: u32, detail: String) {
    crate::profile::ui(&label, u64::from(ms), &detail);
}

/// One line of the webview's log. `message` starts with the webview's own `+Nms`: a
/// batch lands at once, so the file's timestamp is when it arrived, not when it was said.
#[derive(Debug, Deserialize, specta::Type)]
pub struct WebviewLogLine {
    pub level: String,
    pub message: String,
    pub context: String,
}

/// The webview's own log lines, into the same file, in batches.
///
/// A JS error that only reaches the devtools console dies with the renderer — which is
/// exactly the moment it was worth keeping.
#[tauri::command]
#[specta::specta]
pub fn log_from_frontend(lines: Vec<WebviewLogLine>) {
    for WebviewLogLine {
        level,
        message,
        context,
    } in lines
    {
        match level.as_str() {
            "error" => tracing::error!(target: "cogit::webview", context, "{message}"),
            "warn" => tracing::warn!(target: "cogit::webview", context, "{message}"),
            "debug" => tracing::debug!(target: "cogit::webview", context, "{message}"),
            _ => tracing::info!(target: "cogit::webview", context, "{message}"),
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn report_memory(sample: crate::profile::RendererMemory) {
    crate::profile::renderer(&sample);
}

/// Answered by the page to show it is still running while a close is pending.
///
/// Injected by `shutdown::watch`, not called from `frontend/`: the whole point is that
/// it works without the page knowing about it (problem 13).
#[tauri::command]
#[specta::specta]
pub fn closing_ping() {
    crate::shutdown::answered();
}

/// Preferences ▸ Git executable: runs `<path> --version` with a timeout, off the main thread.
#[tauri::command]
#[specta::specta]
pub async fn probe_git(path: String) -> Result<git_engine::GitProbe, GitError> {
    blocking("probe_git", move || {
        Ok(git_engine::probe_git(
            &path,
            std::time::Duration::from_secs(5),
        ))
    })
    .await
}

/// The usual places git lives that are not on PATH, each one that runs.
#[tauri::command]
#[specta::specta]
pub async fn find_git_candidates() -> Result<Vec<git_engine::GitCandidate>, GitError> {
    blocking("find_git_candidates", || {
        Ok(git_engine::find_git_candidates())
    })
    .await
}

/// Runs git from `path` (empty: the one on PATH) from the next command on, so a git chosen
/// in the missing-git dialog or in Preferences needs no restart. Probed first, like the
/// startup check; one that does not work is refused and the git in use stays.
#[tauri::command]
#[specta::specta]
pub async fn use_git(path: String) -> Result<(), GitError> {
    blocking("use_git", move || {
        git_engine::switch_git(&path, std::time::Duration::from_secs(5)).map(drop)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn import_colors(path: String) -> Result<String, GitError> {
    blocking("import_colors", move || {
        app_state::settings::import_colors(Path::new(&path)).map_err(Into::into)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn export_colors(path: String, text: String) -> Result<(), GitError> {
    blocking("export_colors", move || {
        app_state::settings::export_colors(Path::new(&path), &text).map_err(Into::into)
    })
    .await
}
