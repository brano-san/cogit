//! Desktop actions (#36, #40); `app_state::desktop` chooses the program and arguments.

use app_state::RepoId;
use app_state::desktop::{self, DesktopInfo, Launch, Platform};
use git_engine::GitError;

use super::{blocking, mutating};

fn start(label: &'static str, launch: Launch, cwd: Option<String>) -> Result<(), GitError> {
    tracing::info!(program = %launch.program, args = ?launch.args, label, "starting a desktop program");
    desktop::spawn(&launch, cwd.as_deref().map(std::path::Path::new))
        .map_err(|err| GitError::Io(format!("cannot start {}: {err}", launch.program)))
}

/// Looks for Git Bash on disk and in the registry, so it stays off the main thread.
#[tauri::command]
#[specta::specta]
pub async fn desktop_info() -> Result<DesktopInfo, GitError> {
    blocking("desktop_info", || Ok(desktop::info(Platform::current()))).await
}

#[tauri::command]
#[specta::specta]
pub async fn install_command_line_tool() -> Result<(), GitError> {
    blocking("install_command_line_tool", || {
        desktop_entry::mac_cli::install().map_err(|err| GitError::Io(err.to_string()))
    })
    .await
}

/// The frontend's theme is dark, light or System, on its `bg.app` background: the menus, dialogs
/// and window backgrounds follow it.
#[tauri::command]
#[specta::specta]
pub async fn set_native_theme(app: tauri::AppHandle, dark: Option<bool>, background: String) {
    crate::native_theme::apply(&app, dark, &background);
}

/// Every installed font family, sorted, for Preferences ▸ Font; empty on macOS.
#[tauri::command]
#[specta::specta]
pub async fn font_families() -> Result<Vec<String>, GitError> {
    blocking("font_families", || Ok(crate::system_font::families())).await
}

/// The desktop's UI font and which of `families` are installed (`fc-list` on Linux).
#[tauri::command]
#[specta::specta]
pub async fn system_font(
    families: Vec<String>,
) -> Result<crate::system_font::SystemFont, GitError> {
    blocking("system_font", move || {
        Ok(crate::system_font::read(&families))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn open_path(path: String) -> Result<(), GitError> {
    blocking("open_path", move || {
        app_state::external::require_desktop_path(path.as_ref())?;
        crate::shell_open::open(&path)
            .map_err(|err| GitError::Io(format!("cannot open {path}: {err}")))
    })
    .await
}

/// A link in the browser. Not the opener plugin's `openUrl` from the page: it starts the
/// browser with a portable build's redirected `XDG_*` (a second, empty profile).
#[tauri::command]
#[specta::specta]
pub async fn open_url(app: tauri::AppHandle, url: String) -> Result<(), GitError> {
    match desktop::url_command(Platform::current(), &url).map_err(GitError::InvalidState)? {
        Some(launch) => blocking("open_url", move || start("url", launch, None)).await,
        None => tauri_plugin_opener::OpenerExt::opener(&app)
            .open_url(&url, None::<&str>)
            .map_err(|err| GitError::Io(format!("cannot open {url}: {err}"))),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_path(path: String) -> Result<(), GitError> {
    blocking("reveal_path", move || {
        app_state::external::require_desktop_path(path.as_ref())?;
        crate::shell_open::reveal(&path)
            .map_err(|err| GitError::Io(format!("cannot show {path} in the file manager: {err}")))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn open_power_shell(path: String) -> Result<(), GitError> {
    blocking("open_power_shell", move || {
        app_state::external::require_desktop_path(path.as_ref())?;
        let launch = desktop::power_shell_command(Platform::current())
            .ok_or_else(|| GitError::InvalidState("PowerShell is a Windows program".to_owned()))?;
        start("powershell", launch, Some(path))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn open_git_shell(path: String) -> Result<(), GitError> {
    blocking("open_git_shell", move || {
        app_state::external::require_desktop_path(path.as_ref())?;
        let bash = desktop::find_git_bash().ok_or_else(|| {
            GitError::InvalidState("Git Bash from Git for Windows was not found".to_owned())
        })?;
        let launch = desktop::git_shell_command(&bash, Platform::current(), &path);
        start("git-shell", launch, Some(path))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn move_to_trash(
    state: tauri::State<'_, crate::AppContext>,
    repo: RepoId,
    paths: Vec<String>,
) -> Result<(), GitError> {
    let app_state = state.state.clone();
    mutating(
        &state.state,
        repo,
        app_state::OperationKind::Discard,
        "move_to_trash",
        move || app_state.move_to_trash(repo, &paths, crate::recycle_bin::move_to_trash),
    )
    .await
}

fn no_editor(path: &str, err: &std::io::Error) -> GitError {
    if err.kind() == std::io::ErrorKind::Unsupported {
        return GitError::Unavailable(format!(
            "Windows has no program set to edit {path}. Choose an editor in Preferences ▸ Tools & Integrations ▸ External Editor."
        ));
    }
    GitError::Io(format!("cannot open {path}: {err}"))
}

/// Open in External Editor: the editor from Preferences on `path` (absolute, `/`). When
/// `program` is empty, the one Windows edits such files with, elsewhere the program the
/// desktop pairs with the file.
#[tauri::command]
#[specta::specta]
pub async fn open_in_editor(
    path: String,
    line: Option<u32>,
    program: String,
    args: String,
) -> Result<(), GitError> {
    blocking("open_in_editor", move || {
        app_state::external::require_desktop_path(path.as_ref())?;
        let platform = Platform::current();
        if !std::path::Path::new(&desktop::native_path(platform, &path)).is_file() {
            return Err(GitError::InvalidState(format!(
                "{path} is not a file on disk"
            )));
        }
        if program.trim().is_empty() {
            return crate::shell_open::edit(&path).map_err(|err| no_editor(&path, &err));
        }
        let launch = app_state::external::editor_command(platform, &program, &args, &path, line)
            .map_err(|err| GitError::InvalidState(err.to_string()))?;
        if platform == Platform::MacOs && launch.program == "open" {
            return desktop::run(&launch).map_err(|err| GitError::Io(err.to_string()));
        }
        let program = launch.program.clone();
        start("editor", launch, None).map_err(|err| {
            let hint = if platform == Platform::Windows { "; a .cmd or .bat needs its full path." } else { "." };
            GitError::Io(format!(
                "{err}. Check {program} in Preferences ▸ Tools & Integrations ▸ External Editor{hint}"
            ))
        })
    })
    .await
}
