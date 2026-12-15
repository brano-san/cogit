use super::*;

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn flags_are_recognized_anywhere() {
    assert_eq!(parse_args(os(&["cogit"])), Action::Run);
    assert_eq!(parse_args(os(&["cogit", "/repo"])), Action::Run);
    assert_eq!(parse_args(os(&["cogit", "--version"])), Action::Version);
    assert_eq!(parse_args(os(&["cogit", "-h"])), Action::Help);
    assert_eq!(
        parse_args(os(&["cogit", "x", "--install-desktop-entry"])),
        Action::Install
    );
    assert_eq!(
        parse_args(os(&["cogit", "--uninstall-desktop-entry"])),
        Action::Uninstall
    );
}

#[test]
fn paths_after_the_separator_cannot_trigger_maintenance() {
    for path in ["--add-to-path", "--uninstall-desktop-entry", "--help"] {
        assert_eq!(parse_args(os(&["--", path])), Action::Run);
    }
}

#[test]
fn installation_rejects_line_breaks_before_writing_any_files() {
    let dir = tempfile::tempdir().unwrap();
    for (exe, comment) in [
        ("/opt/line\nbreak", "Cogit"),
        ("/opt/cogit", "first\rsecond"),
    ] {
        let err = install(dir.path(), Path::new(exe), comment).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(dir.path().read_dir().unwrap().next().is_none());
    }
}

#[cfg(unix)]
#[test]
fn installation_rejects_a_lossy_executable_path() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = tempfile::tempdir().unwrap();
    let exe = Path::new(std::ffi::OsStr::from_bytes(b"/opt/invalid-\xff"));
    let err = install(dir.path(), exe, "Cogit").unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn exec_quoting_follows_the_spec() {
    assert_eq!(exec_arg("/opt/cogit/cogit"), "/opt/cogit/cogit");
    assert_eq!(exec_arg("/my apps/cogit"), "\"/my apps/cogit\"");
    assert_eq!(exec_arg("/100%/cogit"), "/100%%/cogit");
    assert_eq!(exec_arg("/a$b/cogit"), "\"/a\\\\$b/cogit\"");
    assert_eq!(exec_arg("/a\"b"), "\"/a\\\\\"b\"");
}

#[test]
fn desktop_text_is_exact() {
    let text = desktop_file(Path::new("/opt/my apps/cogit"), "Git GUI");
    assert_eq!(
        text,
        "[Desktop Entry]\nType=Application\nName=Cogit\nComment=Git GUI\n\
         Exec=\"/opt/my apps/cogit\" %F\nIcon=cogit\nTerminal=false\nStartupWMClass=cogit\n\
         Categories=Development;RevisionControl;\n\
         StartupNotify=true\n"
    );
}

#[test]
fn data_home_honors_xdg_only_when_absolute() {
    let abs = std::env::temp_dir();
    let abs_os = Some(abs.clone().into_os_string());
    let rel = Some(OsString::from("rel/x"));
    assert_eq!(data_home(abs_os.clone(), rel.clone()), Some(abs.clone()));
    assert_eq!(
        data_home(rel.clone(), abs_os.clone()),
        Some(abs.join(".local/share"))
    );
    assert_eq!(data_home(None, abs_os), Some(abs.join(".local/share")));
    assert_eq!(data_home(None, rel), None);
    assert_eq!(data_home(None, None), None);
}

#[test]
fn root_installs_into_the_system_folder_wslg_reads() {
    // Absolute on every platform: the suite runs on Windows too.
    let abs = std::env::temp_dir();
    let home = Some(abs.clone().into_os_string());
    assert_eq!(
        target_dir(true, None, home.clone()),
        Some(PathBuf::from("/usr/local/share"))
    );
    assert_eq!(
        target_dir(false, None, home),
        Some(abs.join(".local/share"))
    );
}

#[test]
fn reinstalling_replaces_linked_files_without_writing_through_them() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let marker = home.join("unrelated");
    std::fs::write(&marker, "keep").unwrap();
    let launcher = home.join("applications/cogit.desktop");
    std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    std::fs::hard_link(&marker, &launcher).unwrap();
    install(home, Path::new("/opt/cogit"), "Cogit").unwrap();
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "keep");
    assert!(
        std::fs::read_to_string(launcher)
            .unwrap()
            .contains("Exec=/opt/cogit %F")
    );
}

#[test]
fn install_is_idempotent_and_uninstall_removes_exactly_ours() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let foreign = home.join("icons/hicolor/48x48/apps/other.png");
    std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    std::fs::write(&foreign, b"x").unwrap();

    let exe = Path::new("/opt/cogit");
    let first = install(home, exe, "c").unwrap();
    assert_eq!(first.len(), 9);
    assert_eq!(install(home, exe, "c").unwrap(), first);
    let desktop = std::fs::read_to_string(home.join("applications/cogit.desktop")).unwrap();
    assert!(desktop.contains("Exec=/opt/cogit %F"));
    let svg = std::fs::read_to_string(home.join("icons/hicolor/scalable/apps/cogit.svg")).unwrap();
    assert!(svg.starts_with("<svg"));
    let png = std::fs::read(home.join("icons/hicolor/256x256/apps/cogit.png")).unwrap();
    assert!(png.starts_with(b"\x89PNG"));

    let mut removed = uninstall(home).unwrap();
    removed.sort();
    let mut expected = first.clone();
    expected.sort();
    assert_eq!(removed, expected);
    assert!(uninstall(home).unwrap().is_empty());
    assert!(first.iter().all(|p| !p.exists()));
    assert!(foreign.exists());
}

#[test]
fn version_and_help_print_and_run_returns_none() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        handle(os(&["cogit"]), "1.2.3", "c", &mut out, &mut err),
        None
    );
    assert_eq!(
        handle(
            os(&["cogit", "--version"]),
            "1.2.3",
            "c",
            &mut out,
            &mut err
        ),
        Some(0)
    );
    assert_eq!(String::from_utf8(out.clone()).unwrap(), "cogit 1.2.3\n");
    assert_eq!(
        handle(os(&["cogit", "--help"]), "1.2.3", "c", &mut out, &mut err),
        Some(0)
    );
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("--install-desktop-entry")
    );
    assert!(err.is_empty());
}

// F-946: a launcher's paths reach Cogit. No `MimeType=inode/directory`: where folders have
// no default handler, xdg-open would open every folder in Cogit, its own Reveal included.
#[test]
fn the_packaged_entry_is_the_one_install_writes() {
    let packaged = include_str!("../../../src-tauri/linux/cogit.desktop").replace("\r\n", "\n");
    let comment = "Blazing-fast Git GUI client for power users";
    assert_eq!(packaged, desktop_file(Path::new("cogit"), comment));
    assert!(!packaged.contains("MimeType"));
    assert!(packaged.contains("\nExec=cogit %F\n"));
}

#[test]
fn a_command_line_the_window_cannot_take_is_refused_before_it_opens() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        handle(os(&["blame"]), "1", "c", &mut out, &mut err),
        Some(2)
    );
    let message = String::from_utf8(err).unwrap();
    assert!(message.starts_with("cogit blame: "));
    assert!(message.contains("Usage: cogit"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    for ok in [
        &["log"][..],
        &["log", "a.rs"],
        &["blame", "a.rs"],
        &["a", "b"],
    ] {
        assert_eq!(handle(os(ok), "1", "c", &mut out, &mut err), None);
    }
    assert!(out.is_empty() && err.is_empty());
}

#[test]
fn path_flags_are_recognized() {
    assert_eq!(parse_args(os(&["--add-to-path"])), Action::AddToPath);
    assert_eq!(
        parse_args(os(&["--remove-from-path"])),
        Action::RemoveFromPath
    );
}
