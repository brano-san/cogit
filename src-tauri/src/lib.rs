mod accelerators;
mod blame_window;
#[cfg(windows)]
mod callback;
mod child_geometry;
mod child_window;
mod commands;
mod commit_window;
mod diagnostics;
mod editor_window;
mod errors_window;
mod events;
mod fatal;
mod investigate_window;
mod key_capture;
mod launch;
#[cfg(target_os = "linux")]
mod linux_report;
mod logging;
mod menu;
mod native_theme;
mod notify;
mod portable_mode;
#[cfg_attr(not(feature = "portable"), allow(dead_code))]
mod portable_window_state;
mod profile;
#[cfg(windows)]
mod recovery;
mod recycle_bin;
#[cfg(windows)]
mod renderer_failure;
#[cfg(windows)]
mod session_end;
mod shell_open;
mod shutdown;
mod solver_window;
mod spare_window;
mod system_font;
mod taskbar;
#[cfg(windows)]
mod webview2;
mod webview2_check;
mod webview_memory;
mod window_place;

use app_state::AppState;
pub use events::{
    AvatarReady, BackendChanged, CommandRecorded, ErrorQueue, ErrorReported, ErrorsAction,
    HostKeyAsked, HostKeyWithdrawn, MenuCommand, MergeResolved, MergeToolFinished, OpenModule,
    OperationChanged, PushHead, RepoChanged, RepoWritten, RevealCommit, SessionEnding,
    SettingsChanged, TreeChanged, WatchLimited,
};
use specta_typescript::Typescript;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Manager as _;
use tauri_specta::{Builder, Event as _, collect_commands, collect_events};

/// Manifest-relative: `cargo run` starts in the workspace root, not here.
const BINDINGS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../frontend/src/lib/ipc/bindings.ts"
);

#[derive(Debug)]
pub struct AppContext {
    pub state: Arc<AppState>,
    pub log_path: PathBuf,
    pub config_dir: PathBuf,
    pub legacy_note: Option<String>,
}

/// Before the first git runs: Preferences ▸ Git executable is read once, at startup.
fn use_git_from_settings(config_dir: &std::path::Path) {
    let Some(program) = app_state::settings::read_git_program(config_dir) else {
        return;
    };
    git_engine::use_git_program(program.clone());
    // Off the start path: a program on a sleeping network share can hang `CreateProcess` for
    // tens of seconds, and the window waits for `setup`. The probe has its own timeout.
    let spawned = check_git_in_background(program, |program| {
        git_engine::probe_git(
            &program.to_string_lossy(),
            std::time::Duration::from_secs(5),
        )
    });
    if let Err(err) = spawned {
        tracing::warn!(error = ?err, context = "cannot start the git check");
    }
}

/// Returns at once; `probe` runs on its own thread and only logs what it finds.
fn check_git_in_background(
    program: PathBuf,
    probe: impl FnOnce(&std::path::Path) -> git_engine::GitProbe + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("git-check".into())
        .spawn(move || {
            let probe = probe(&program);
            match (probe.valid, probe.version, probe.error) {
                (true, version, _) => {
                    tracing::info!(program = %program.display(), ?version, "git from Preferences");
                }
                (false, _, error) => {
                    tracing::error!(?error, context = "the git set in Preferences does not run");
                }
            }
        })
}

/// Temp copies of an earlier run's merge tool sides: a crash left them behind.
fn sweep_merge_temp() {
    const STALE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let removed =
        app_state::merge_tool::sweep(&std::env::temp_dir(), STALE, std::time::SystemTime::now());
    if removed > 0 {
        tracing::info!(removed, "stale merge tool temp folders removed");
    }
}

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // What `graph_window` bytes decode to (R-194): no command returns it as JSON any more.
        .typ::<graph_engine::GraphRow>()
        .events(collect_events![
            RepoChanged,
            WatchLimited,
            BackendChanged,
            MenuCommand,
            OperationChanged,
            AvatarReady,
            MergeResolved,
            RepoWritten,
            MergeToolFinished,
            CommandRecorded,
            SessionEnding,
            RevealCommit,
            ErrorReported,
            ErrorQueue,
            ErrorsAction,
            SettingsChanged,
            OpenModule,
            TreeChanged,
            PushHead,
            HostKeyAsked,
            HostKeyWithdrawn,
            notify::NotificationClicked,
            launch::LaunchRequested
        ])
        .commands(collect_commands![
            launch::take_launch_requests,
            commands::app_info,
            commands::check_update,
            commands::probe_git,
            commands::find_git_candidates,
            commands::use_git,
            commands::open_third_party_licences,
            commands::open_repository,
            commands::reread_repository,
            commands::load_commits,
            commands::graph_window,
            commands::graph_row_of,
            commands::graph_rows,
            commands::graph_working_tree,
            commands::graph_overlay,
            commands::investigate::investigate_log,
            commands::investigate::investigate_blame,
            commands::investigate::origin_candidates,
            commands::investigate::open_investigate_window,
            commands::commit_details,
            commands::commit_messages,
            commands::commit_files,
            commands::diff_file,
            commands::diff_preview,
            commands::file_content,
            commands::diff_edited,
            commands::worktree_files,
            commands::working_state,
            commands::fetch_target,
            commands::repo_refs,
            commands::stage_snapshot,
            commands::unstage_paths,
            commands::discard_paths,
            commands::commit,
            commands::branches::checkout,
            commands::branches::switch_with_autostash,
            commands::branches::create_branch,
            commands::branches::delete_branch,
            commands::command_log,
            commands::command_log_text,
            commands::command_outcome,
            commands::close_this_window,
            commands::open_errors_window,
            commands::focus_main_window,
            commands::show_notification,
            commands::command_problems,
            commands::clear_command_log,
            commands::safety_log,
            commands::abort_operation,
            commands::continue_operation,
            commands::remove_index_lock,
            commands::bisect::bisect_start,
            commands::bisect::bisect_mark,
            commands::bisect::bisect_reset,
            commands::stash::stashes,
            commands::stash::stash_push,
            commands::toolbar::stash_keeping_worktree,
            commands::stash::stash_apply,
            commands::stash::stash_apply_paths,
            commands::stash::stash_hunks,
            commands::patches::save_commit_patches,
            commands::patches::commit_patch_text,
            commands::patches::save_worktree_patch,
            commands::patches::worktree_patch_text,
            commands::patches::read_patch_file,
            commands::patches::clipboard_patch,
            commands::patches::patch_preview,
            commands::patches::apply_patch,
            commands::stash::stash_drop,
            commands::branches::create_tag,
            commands::branches::delete_tag,
            commands::branches::delete_remote_tag,
            commands::ref_ops::reset_to,
            commands::ref_ops::undo_rewrite,
            commands::ref_ops::undo_rewrite_info,
            commands::ref_ops::is_ancestor,
            commands::ref_ops::compare_files,
            commands::review::review_base,
            commands::review::branch_review,
            commands::review::review_files,
            commands::review::review_commit_files,
            commands::review::review_line_counts,
            commands::review::open_review_window,
            commands::ref_ops::tag_name_problem,
            commands::ref_ops::tag_message,
            commands::ref_ops::rename_tag,
            commands::ref_ops::rename_stash,
            commands::ref_ops::noted_commits,
            commands::ref_ops::commit_notes,
            commands::ref_ops::set_note,
            commands::ref_ops::edit_author,
            commands::ref_ops::push_to,
            commands::network::remotes,
            commands::network::fetch,
            commands::network::pull,
            commands::network::push,
            commands::network::fetch_with,
            commands::network::pull_with,
            commands::network::push_with,
            commands::network::push_notes,
            commands::network::merge_notes,
            commands::network::push_preview,
            commands::network::push_tags_preview,
            commands::network::push_atomic_support,
            commands::network::push_dry_run,
            commands::network::network_defaults,
            commands::network::save_network_defaults,
            commands::network::cancel_network,
            commands::network::answer_host_key,
            commands::network::host_key_questions,
            commands::remotes::remote_info,
            commands::remotes::add_remote,
            commands::remotes::rename_remote,
            commands::remotes::remove_remote,
            commands::remotes::set_remote_properties,
            commands::remotes::fetch_more,
            commands::remotes::fetch_depth,
            commands::merge,
            commands::merge_octopus,
            commands::rebase,
            commands::skip_operation,
            commands::cherry_pick,
            commands::revert,
            commands::lost_commits,
            commands::repositories,
            commands::close_repository,
            commands::show_repository,
            commands::update_submodule,
            commands::remote_ops::submodule_op,
            commands::remote_ops::add_submodule,
            commands::remote_ops::subtree_op,
            commands::remote_ops::subtree_prefixes,
            commands::remote_ops::lfs_version,
            commands::remote_ops::lfs_op,
            commands::sparse::sparse_state,
            commands::sparse::sparse_folders,
            commands::sparse::sparse_preview,
            commands::sparse::sparse_apply,
            commands::remote_ops::repo_settings,
            commands::remote_ops::issue_trackers,
            commands::remote_ops::write_repo_settings,
            commands::stage_selection,
            commands::blame,
            commands::open_blame_window,
            commands::line_history,
            commands::file_revisions,
            commands::network::remote_url,
            commands::ref_dates,
            commands::other_refs,
            commands::add_to_gitignore,
            commands::image_sides,
            commands::conflicts::conflicted_paths,
            commands::conflicts::conflict_text,
            commands::conflicts::resolve_conflict,
            commands::conflicts::resolve_conflict_text,
            commands::conflicts::save_conflict_text,
            commands::conflicts::open_editor_window,
            commands::find_object,
            commands::branches::rename_branch,
            commands::branches::branch_reflog,
            commands::branches::restore_branch,
            commands::branches::move_branch,
            commands::branches::set_upstream,
            commands::branches::delete_remote_branch,
            commands::undo_entry,
            commands::stash::stash_contents,
            commands::stash::stash_selection,
            commands::checkup::run_maintenance,
            commands::checkup::add_to_exclude,
            commands::checkup::ignore_rules,
            commands::checkup::ignore_files,
            commands::checkup::ignore_preview,
            commands::checkup::save_ignore_file,
            commands::checkup::lfs_locks,
            commands::checkup::lfs_file_states,
            commands::checkup::commit_signature,
            commands::checkup::commit_signatures,
            commands::checkup::checkout_changes_modules,
            commands::checkup::unportable_paths,
            commands::checkup::rerere_status,
            commands::checkup::rerere_forget,
            commands::checkup::range_diff,
            commands::worktrees::worktrees,
            commands::worktrees::worktree_holding,
            commands::worktrees::add_worktree,
            commands::worktrees::check_revision,
            commands::worktrees::check_branch_name,
            commands::worktrees::worktree_folder_problem,
            commands::worktrees::remove_worktree,
            commands::worktrees::prune_worktrees,
            commands::branches::delete_refs,
            commands::worktrees::worktree_leftover,
            commands::worktrees::delete_worktree_leftover,
            commands::worktrees::open_worktree,
            commands::worktrees::scan_worktree_removal,
            commands::worktrees::prune_worktree,
            commands::worktrees::repair_worktree,
            commands::worktrees::lock_worktree,
            commands::worktrees::unlock_worktree,
            commands::worktrees::move_worktree,
            commands::flow::flow_status,
            commands::flow::flow_init,
            commands::flow::flow_start,
            commands::flow::flow_finish,
            commands::conflicts::merge_preview,
            commands::conflicts::open_solver_window,
            commands::conflicts::solver_data,
            commands::conflicts::mark_conflict_resolved,
            commands::conflicts::launch_merge_tool,
            commands::conflicts::cancel_merge_tool,
            commands::conflicts::merge_tools_running,
            commands::protecting_refs,
            commands::presets::export_preset,
            commands::presets::remove_preset,
            commands::avatars::avatars,
            commands::avatars::avatar_window,
            commands::avatars::set_avatars,
            commands::avatars::clear_avatar_cache,
            commands::terminal_choices,
            commands::open_in_terminal,
            commands::desktop::desktop_info,
            commands::desktop::install_command_line_tool,
            commands::desktop::set_native_theme,
            commands::desktop::system_font,
            commands::desktop::font_families,
            commands::desktop::open_path,
            commands::desktop::open_url,
            commands::desktop::reveal_path,
            commands::desktop::open_power_shell,
            commands::desktop::open_git_shell,
            commands::desktop::move_to_trash,
            commands::desktop::open_in_editor,
            commands::file_ops::remove_from_repository,
            commands::file_ops::move_path,
            commands::file_ops::set_index_flag,
            commands::file_ops::index_editor_sides,
            commands::file_ops::save_index_editor,
            commands::file_ops::read_editable,
            commands::file_ops::save_editable,
            commands::file_ops::save_blob,
            commands::file_ops::open_read_only,
            commands::file_ops::apply_commit_file,
            commands::file_ops::launch_diff_tool,
            commands::set_menu_state,
            commands::set_taskbar_state,
            commands::report_timing,
            commands::report_memory,
            commands::log_from_frontend,
            commands::closing_ping,
            commands::commit_tree_files,
            commands::file_count,
            commands::search_file_contents,
            commands::list_submodules,
            commands::repo_rows::submodule_outline,
            commands::repo_rows::repo_pulse,
            commands::repo_rows::pull_probe,
            commands::repo_rows::backend_labels,
            commands::repo_rows::repository_keys,
            commands::open_submodule,
            commands::repository_health,
            commands::trust_directory,
            commands::read_git_config,
            commands::write_git_config,
            commands::global_network_settings,
            commands::set_global_network_setting,
            commands::cancel_operation,
            commands::exit_operations,
            commands::read_settings,
            commands::import_colors,
            commands::export_colors,
            commands::read_user_theme,
            commands::write_setting,
            commands::default_keymap,
            commands::set_keymap,
            commands::capture_keys,
            commands::modal_open,
            commands::scan_for_repositories,
            commands::clone::remote_branches,
            commands::clone::clone_destination,
            commands::clone::folder_kind,
            commands::clone::init_repository,
            commands::clone::clipboard_repository_url,
            commands::clone::clone_repository,
            commands::network::credential_store,
            commands::network::reveal_credential,
            commands::network::unlock_credentials,
            commands::network::create_credential_store,
            commands::network::change_master_password,
            commands::network::reset_credential_store,
            commands::network::ssh_keys,
            commands::network::store_credential,
            commands::network::forget_credential,
            commands::network::forget_all_credentials,
            commands::hosting::hosting_accounts,
            commands::hosting::add_hosting_account,
            commands::hosting::check_hosting_account,
            commands::hosting::remove_hosting_account,
            commands::hosting::hosting_account_for,
            commands::hosting::ci_statuses,
            commands::ai::ai_key_state,
            commands::ai::set_ai_key,
            commands::ai::remove_ai_key,
            commands::ai::test_ai_provider,
            commands::ai::generate_commit_message,
            commands::hooks::list_hooks,
            commands::hooks::read_hook,
            commands::hooks::write_hook,
            commands::hooks::set_hook_enabled,
            commands::hooks::use_hooks_path,
            commands::hooks::run_hook,
            commands::tools::run_user_command,
            commands::tools::preview_user_command,
            commands::tools::repository_tools,
            commands::tools::trust_repository_tools,
            commands::tools::import_tool_commands,
            commands::tools::export_tool_commands,
            commands::rollback_to,
            commands::is_published,
            commands::unpushed_commits,
            commands::toolbar::is_merged_into_head,
            commands::toolbar::delete_merged_branches,
            commands::toolbar::branch_merges,
            commands::split_off,
            commands::split_preview,
            commands::split_commit_blocked,
            commands::split_commit,
            commands::rebase_todo,
            commands::interactive_rebase,
            commands::fixup_into,
            commands::rebase_progress,
            commands::edit_rebase_todo,
            commands::overlap_window,
            commands::hooks::bypass_log,
            commands::popup_context_menu,
            commands::menu_command,
            commands::open_compare_window,
            commands::commit_window::open_commit_window,
            commands::windows::spare_wait,
            commands::windows::reveal_this_window,
            commands::commit_window::recent_commits,
            commands::spelling::spelling_misspelled,
            commands::spelling::spelling_suggestions,
            commands::hooks::commit_template,
            commands::stage_mode,
            commands::stage_modes,
            commands::presets::list_presets,
            commands::presets::install_preset,
            commands::diff_files,
            commands::investigate,
            commands::discard_selection
        ])
}

/// A binary rather than a `#[test]`: linking tauri needs the ComCtl32 v6 manifest
/// that `tauri-build` embeds only into binary targets.
pub fn export_bindings() -> anyhow::Result<()> {
    specta_builder()
        .export(Typescript::default(), BINDINGS_PATH)
        .map_err(|err| anyhow::anyhow!("failed to export IPC bindings: {err}"))
}

/// What `main` does with an error `run` returns; see `fatal`.
pub fn report_fatal(err: &anyhow::Error) {
    fatal::report(err.as_ref());
}

#[allow(unsafe_code, clippy::missing_safety_doc)]
pub unsafe fn run() -> anyhow::Result<()> {
    // First: the environment is read once by everything that follows (portable build only).
    let portable = unsafe { portable_mode::activate() }?;
    // Also before GTK: no session bus (WSLg) means dconf warns on every settings write.
    #[cfg(target_os = "linux")]
    unsafe {
        portable::quiet_gsettings_without_a_bus()
    };
    #[cfg(target_os = "linux")]
    let gtk_theme = unsafe { native_theme::take_gtk_theme() };

    // Before the builder: without the runtime no window can exist, so the user is told here.
    #[cfg(windows)]
    webview2_check::require();

    // Before GTK starts: the Wayland app_id follows the program name.
    #[cfg(target_os = "linux")]
    gtk::glib::set_prgname(Some(desktop_entry::APP_NAME));

    // Before the webview exists: its profile lives in the folder being renamed. A portable
    // build has no earlier install to carry over and touches no system folder.
    let migrated = if portable.is_some() {
        Vec::new()
    } else {
        app_state::legacy_dirs::migrate_legacy_dirs(&app_state::legacy_dirs::app_folder_pairs(
            app_state::legacy_dirs::LEGACY_IDENTIFIER,
            app_state::legacy_dirs::IDENTIFIER,
        ))
    };

    let specta_builder = specta_builder();
    let cwd = std::env::current_dir().unwrap_or_default();
    let first_request = launch::request(std::env::args_os().skip(1), &cwd);

    let mut builder = tauri::Builder::default().manage(launch::Pending::new(first_request));
    // First, before any window: a second `cogit` hands its command line over and exits. The
    // plugin knows the app by `identifier` alone, so the portable build (its own data, never
    // another copy's window) and a debug build (an installed Cogit would swallow `tauri dev`)
    // stay out of it (doc/12-risks.md).
    if portable.is_none() && !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(launch::second_instance));
    }
    builder = builder
        // Links go through `open_url`: the page has no permission for the plugin's own.
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init());
    // The X11 WM_CLASS follows the program class, which GTK's start sets to the program name
    // capitalized ("Cogit"). WSLg looks for `<class>.desktop` case-sensitively, and found
    // none (a penguin). A plugin's setup is the one step after GTK starts and before the
    // config's windows exist: in the app's own setup they already have their class.
    #[cfg(target_os = "linux")]
    {
        builder = builder.plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("program-class")
                .setup(|_, _| {
                    gtk::gdk::set_program_class(desktop_entry::APP_NAME);
                    Ok(())
                })
                .build(),
        );
    }
    // Both write to the system's folders (the plugin creates the config folder when it
    // saves; an update replaces the installed binary): a portable build has its own.
    if portable.is_none() {
        builder = builder.plugin(
            // Without VISIBLE: the plugin would show the window as it is created, before
            // `setup` settles its geometry and subscribes to its failures (R-113, R-118).
            tauri_plugin_window_state::Builder::new()
                .with_filter(child_window::is_main)
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE,
                )
                .build(),
        );
    }
    if commands::app::self_updates(portable.is_some()) {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    let mut context = tauri::generate_context!();
    #[cfg(not(windows))]
    for window in &mut context.config_mut().app.windows {
        window.additional_browser_args = None;
    }
    notify::register_app_id(&context.config().identifier);
    if portable.is_some() {
        portable_mode::hold_config_windows(&mut context);
    }
    builder
        .plugin(tauri_plugin_process::init())
        .on_window_event(|window, event| {
            #[cfg(target_os = "macos")]
            menu::macos_window::event(window, event);
            #[cfg(windows)]
            if matches!(event, tauri::WindowEvent::Resized(_)) {
                webview2::match_memory_to_minimized(window);
            }
            // A child window closing is not the app closing (R-201).
            if matches!(event, tauri::WindowEvent::CloseRequested { .. })
                && child_window::is_main(window.label())
            {
                shutdown::watch(window.app_handle());
            }
            // The main window gone, the app goes: a Blame window left open kept the process
            // alive without it. Each child is asked, so Merge still asks about its choices.
            if matches!(event, tauri::WindowEvent::Destroyed) && child_window::is_main(window.label()) {
                for (label, child) in window.app_handle().webview_windows() {
                    if !child_window::is_main(&label)
                        && let Err(err) = child.close()
                    {
                        tracing::warn!(error = %err, window = %label, "cannot close a child window after the main one");
                    }
                }
            }
        })
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app| {
            // Tauri turns an `Err` from here into a panic with no window and, before the log
            // exists, no trace; the reason is shown instead (SP-2).
            let started = (|| -> Result<(), Box<dyn std::error::Error>> {
            #[cfg(target_os = "linux")]
            gtk::Window::set_default_icon_name(desktop_entry::APP_NAME);
            let (log_dir, config_dir) = match portable {
                Some(layout) => (layout.logs(), layout.config()),
                None => (app.path().app_log_dir()?, app.path().app_config_dir()?),
            };
            let (guard, log_path) = logging::init(&log_dir, &config_dir)?;
            notify::register_identity(&config_dir);
            child_geometry::load(&config_dir);
            logging::install_panic_hook(&log_dir);
            // After the log exists: it records what GTK had before (R-777).
            #[cfg(target_os = "linux")]
            native_theme::initialize_gtk(gtk_theme.as_deref());
            app_state::legacy_dirs::log_outcomes(&migrated);
            webview_memory::spawn(std::process::id());
            use_git_from_settings(&config_dir);
            app_state::settings::set_network_preferences(&app_state::settings::read_document(&config_dir)["settings"]);
            sweep_merge_temp();

            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                portable = portable.map(|layout| layout.root().display().to_string()),
                webview2 = webview2_version().as_deref().unwrap_or("unknown"),
                build = if cfg!(debug_assertions) { "debug" } else { "release" },
                log_dir = %log_dir.display(),
                "cogit starting"
            );
            git_engine::warm_up();

            app_state::provide_agent_binary(include_bytes!(env!("COGIT_AGENT_EMBED")));
            let state = Arc::new(AppState::new());
            match commands::avatars::cache_dir(app.handle()) {
                Ok(dir) => {
                    state.use_merge_cache(dir.clone());
                    state.use_topology_cache(dir);
                }
                Err(err) => tracing::warn!(?err, context = "topology cache directory"),
            }
            state.ask_host_keys_here();
            state.use_preset_dir(config_dir.join("presets"));
            state.use_password_store(config_dir.join("passwords.json"));
            {
                // The keychain may be slow to answer (Secret Service over D-Bus): not on
                // the thread that opens the window.
                let state = Arc::clone(&state);
                let list = config_dir.join("credentials.json");
                std::thread::spawn(move || state.move_keychain_sign_ins(&list));
            }
            {
                let state = Arc::clone(&state);
                let file = config_dir.join("wsl-used.json");
                std::thread::spawn(move || state.start_agents_of_last_run(file));
            }
            app.manage(AppContext {
                state: Arc::clone(&state),
                log_path,
                config_dir: config_dir.clone(),
                legacy_note: app_state::legacy_dirs::leftovers_note(&migrated),
            });
            app.manage(logging::LogGuard::new(guard));

            specta_builder.mount_events(app);
            events::forward_repo_changes(app.handle().clone(), &state);

            app.manage(menu::ContextMenu::<tauri::Wry>::default());
            let (stored, active_layout) = menu::stored_menu(&config_dir);
            let (menu, collected) = menu::build(app.handle(), &stored, active_layout)?;
            #[cfg(target_os = "macos")]
            {
                app.manage(menu::macos_window::WindowMenus::new(menu.clone()));
                menu::macos_window::listen(app.handle());
            }
            app.set_menu(menu)?;
            app.manage(menu::MenuItems::from(collected));
            let keymap = menu::Keymap::default();
            keymap.set(stored);
            app.manage(keymap);
            app.manage(key_capture::KeyCapture::default());
            app.on_menu_event(|app, event| dispatch_menu_command(app, &event.id().0));

            if let Some(layout) = portable {
                portable_mode::create_config_windows(app, layout)?;
                if let Some(window) = app.get_webview_window(child_window::MAIN) {
                    portable_window_state::install(
                        &window,
                        layout.config().join(portable_window_state::FILE),
                    );
                }
            }

            if let Some(window) = app.get_webview_window("main") {
                // Subscribed before the window is shown: a renderer that dies during the first
                // paint must not be the one failure nobody catches.
                #[cfg(windows)]
                renderer_failure::install(&window);
                #[cfg(windows)]
                session_end::install(&window);
                #[cfg(windows)]
                webview2::install_accelerators(&window);
                #[cfg(windows)]
                webview2::harden(&window);

                // Once, after the state plugin restored the saved geometry and before the
                // window is shown. Never again: Windows moves and resizes the window
                // itself for maximize, snap and minimize, and correcting it afterwards is
                // a fight the window loses (doc/12-risks.md, R-118).
                window_place::settle(&window);
                window.show()?;
                system_font::init(&window);
            }
            spare_window::prepare_later(app.handle(), spare_window::FIRST_AFTER);
            Ok(())
            })();
            if let Err(err) = started {
                fatal::report(err.as_ref());
                if let Some(guard) = app.try_state::<logging::LogGuard>() {
                    guard.finish();
                }
                std::process::exit(1);
            }
            Ok(())
        })
        .build(context)?
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
                shutdown::exiting(app);
            }
            if matches!(event, tauri::RunEvent::Exit) {
                git_engine::children::stop_all();
                tracing::info!(version = env!("CARGO_PKG_VERSION"), "cogit stopped");
                if let Some(guard) = app.try_state::<logging::LogGuard>() {
                    guard.finish();
                }
            }
        });

    Ok(())
}

/// What a menu id does, wherever it came from: the bar, the command palette, or a key
/// the window took back from the webview (problem 3).
pub fn dispatch_menu_command(app: &tauri::AppHandle, id: &str) {
    if child_window::on_menu(app, id) {
        return;
    }
    #[cfg(target_os = "macos")]
    if menu::macos_window::app_command(app, id) {
        return;
    }
    #[cfg(target_os = "linux")]
    if menu::native_command(app, id) {
        return;
    }
    if id == "copy-diagnostics" {
        copy_diagnostics(app);
        return;
    }
    if id.starts_with("window-size-") {
        if let Some(window) = app.get_webview_window(child_window::MAIN) {
            window_place::apply_preset(&window, id);
        }
        return;
    }
    if id == "reset-window-position" {
        if let Some(window) = app.get_webview_window("main") {
            window_place::recentre(&window);
        }
        return;
    }
    let _ = MenuCommand(id.to_owned()).emit(app);
}

/// `None` off Windows, where there is no WebView2 to ask about.
fn webview2_version() -> Option<String> {
    #[cfg(windows)]
    {
        tauri::webview_version().ok().filter(|v| !v.is_empty())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `Help ▸ Copy Diagnostics`. Answered in Rust so that it still works when the webview is
/// the part that stopped responding.
fn copy_diagnostics(app: &tauri::AppHandle) {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;

    let Some(context) = app.try_state::<AppContext>() else {
        return;
    };
    let (log_path, config_dir) = (context.log_path.clone(), context.config_dir.clone());
    let webview2 = webview2_version();
    let app = app.clone();
    // The menu handler runs on the window's thread: reading the log must not hold it.
    tauri::async_runtime::spawn_blocking(move || {
        let text = diagnostics::report(&log_path, &config_dir, webview2.as_deref());
        match app.clipboard().write_text(text) {
            Ok(()) => tracing::info!("diagnostics copied to the clipboard"),
            Err(err) => tracing::error!(error = %err, "cannot copy diagnostics"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    // A debug build wrote the bindings at every start, to the checkout it was built in: an old
    // one, run from anywhere, put its stale commands back into the repository (R-749).
    #[test]
    fn only_export_bindings_writes_the_bindings() {
        let path = ["BINDINGS", "_PATH"].concat();
        // The constant itself and `export_bindings`.
        assert_eq!(include_str!("lib.rs").matches(path.as_str()).count(), 2);
    }

    // A git on a sleeping share hung `setup` before the window was shown. If the check ran on
    // the calling thread, the probe would wait out its timeout for a release that comes only
    // after the call returns.
    #[test]
    fn startup_does_not_wait_for_the_git_probe() {
        let (release, wait) = mpsc::channel::<()>();
        let released = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&released);
        let handle = check_git_in_background(PathBuf::from("git"), move |_| {
            seen.store(
                wait.recv_timeout(Duration::from_secs(5)).is_ok(),
                Ordering::SeqCst,
            );
            git_engine::GitProbe {
                valid: true,
                version: None,
                error: None,
                older_than: None,
            }
        })
        .unwrap();

        release.send(()).unwrap();
        handle.join().unwrap();
        assert!(
            released.load(Ordering::SeqCst),
            "the probe ran before the call returned"
        );
    }
}
