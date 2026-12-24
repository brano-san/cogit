use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const FILE: &str = "settings.json";

/// Writes are read-modify-write, so two of them at once would otherwise drop a key.
static WRITING: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

fn file_in(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE)
}

#[must_use]
pub fn path(config_dir: &Path) -> PathBuf {
    file_in(config_dir)
}

/// The whole settings document. Anything unreadable reads as empty: a damaged file must
/// not keep the application from starting with defaults.
#[must_use]
pub fn read_document(config_dir: &Path) -> Value {
    try_read_document(config_dir).unwrap_or_else(|err| {
        tracing::error!(error = ?err, context = "reading settings.json; defaults for now");
        Value::Object(Map::new())
    })
}

/// As [`read_document`], but a file that exists and cannot be read now is an error: a page
/// that took it for empty would save its defaults over the user's settings.
pub fn try_read_document(config_dir: &Path) -> std::io::Result<Value> {
    Ok(match stored(config_dir)? {
        Stored::Document(map) => Value::Object(map),
        Stored::Missing | Stored::Damaged(_) => Value::Object(Map::new()),
    })
}

const USER_THEME_FILE: &str = "user-theme.json";

/// `user-theme.json` beside the settings, as JSON text: a JSON object, or `{}` when the
/// file is absent, unreadable or not an object. It is the user's own, written by hand or
/// by a future settings screen, so a damaged one is warned about and ignored, never fatal.
#[must_use]
pub fn read_user_theme(config_dir: &Path) -> String {
    let path = config_dir.join(USER_THEME_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return "{}".into(),
        Err(err) => {
            tracing::warn!(?path, error = ?err, "user-theme.json cannot be read; ignored");
            return "{}".into();
        }
    };
    match decode(&bytes).map(|json| serde_json::from_str::<Value>(&json)) {
        Some(Ok(value @ Value::Object(_))) => value.to_string(),
        Some(Ok(_) | Err(_)) | None => {
            tracing::warn!(?path, "user-theme.json is not a JSON object; ignored");
            "{}".into()
        }
    }
}

/// Preferences ▸ Git executable, read before the first git runs. Empty or plain `git`
/// is the one on PATH.
#[must_use]
pub fn read_git_program(config_dir: &Path) -> Option<PathBuf> {
    let document = read_document(config_dir);
    let program = document.get("settings")?.get("gitPath")?.as_str()?.trim();
    (!program.is_empty() && program != "git").then(|| PathBuf::from(program))
}

enum Stored {
    Document(Map<String, Value>),
    Missing,
    /// The bytes as they were, for the copy kept aside before it is replaced.
    Damaged(Vec<u8>),
}

/// The text of a file a person may have saved from any editor: UTF-8 with or without a
/// byte-order mark, or the UTF-16 that Windows PowerShell 5.1 writes. `None` is no text.
fn decode(bytes: &[u8]) -> Option<String> {
    let utf16 = |pairs: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = pairs.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| unit(*pair)).collect();
        if odd.is_empty() {
            String::from_utf16(&units).ok()
        } else {
            None
        }
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            String::from_utf8(bytes.to_vec()).ok()
        }
    }
}

fn stored(config_dir: &Path) -> std::io::Result<Stored> {
    let bytes = match std::fs::read(file_in(config_dir)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::Missing),
        Err(err) => return Err(err),
    };
    Ok(
        match decode(&bytes).map(|json| serde_json::from_str(&json)) {
            Some(Ok(Value::Object(map))) => Stored::Document(map),
            _ => Stored::Damaged(bytes),
        },
    )
}

/// Replaces one top-level key and leaves the rest of the document as it was.
pub fn write_key(config_dir: &Path, key: &str, value: Value) -> std::io::Result<()> {
    if key == "settings" {
        let custom = value.get("appProxy").and_then(Value::as_str) == Some("custom");
        let url = value
            .get("proxyUrl")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if (custom || !url.is_empty()) && !hosting::valid_custom_proxy(url) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Enter an HTTP or HTTPS proxy URL without credentials, a path, or a query.",
            ));
        }
    }
    let _writing = WRITING.lock();

    std::fs::create_dir_all(config_dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(config_dir.join("settings.lock"))?;
    let started = std::time::Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock)
                if started.elapsed() < std::time::Duration::from_secs(3) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "Another process is writing settings",
                ));
            }
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
        }
    }
    // A file that cannot be read right now (locked by a scanner, say) is not an empty one:
    // writing over it would lose every other setting.
    let mut document = match stored(config_dir)? {
        Stored::Document(map) => map,
        Stored::Missing => Map::new(),
        Stored::Damaged(text) => {
            let aside = config_dir.join(format!("{FILE}.damaged"));
            tracing::warn!(
                ?aside,
                "settings.json does not parse; kept aside and started afresh"
            );
            std::fs::write(&aside, text)?;
            Map::new()
        }
    };
    document.insert(key.to_owned(), value);

    let text = serde_json::to_string_pretty(&document)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;

    // Through a neighbour and a rename: a crash mid-write leaves the old file whole
    // rather than a half-written one the next start cannot parse.
    publish_snapshot(&file_in(config_dir), text.as_bytes())?;
    if key == "settings" {
        set_network_preferences(&document[key]);
    }
    Ok(())
}

pub fn publish_snapshot(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    git_engine::replace_file(file, bytes, git_engine::Readers::Owner)
}

static PROXY: parking_lot::RwLock<Value> = parking_lot::RwLock::new(Value::Null);

pub fn set_network_preferences(settings: &Value) {
    *PROXY.write() = serde_json::json!({"appProxy":settings.get("appProxy"), "proxyUrl": settings.get("proxyUrl")});
}

pub fn network_proxy(hosting: bool) -> Option<String> {
    let settings = PROXY.read().clone();
    proxy_value(&settings, hosting)
}

fn proxy_value(settings: &Value, hosting: bool) -> Option<String> {
    match settings.get("appProxy").and_then(Value::as_str) {
        Some("none") => Some(String::new()),
        Some("system") => None,
        Some("custom") => Some(
            settings
                .get("proxyUrl")
                .and_then(Value::as_str)
                .filter(|url| hosting::valid_custom_proxy(url))
                .unwrap_or("invalid://")
                .to_owned(),
        ),
        Some("git") => crate::hosting_accounts::git_proxy(true),
        _ if hosting => crate::hosting_accounts::git_proxy(false),
        _ => None,
    }
}

#[test]
fn explicit_proxy_modes_are_distinct() {
    use serde_json::json;
    assert_eq!(
        proxy_value(&json!({"appProxy": "none"}), false),
        Some(String::new())
    );
    assert_eq!(proxy_value(&json!({"appProxy": "system"}), true), None);
    assert_eq!(
        proxy_value(
            &json!({"appProxy": "custom", "proxyUrl": "http://host:8123"}),
            false
        )
        .as_deref(),
        Some("http://host:8123")
    );
}

#[test]
fn theme_transfer_only_accepts_color_documents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("colors.theme");
    let input = r##"{"tokens":{"fg.primary":"#123456"}}"##;
    export_colors(&path, input).unwrap();
    assert_eq!(import_colors(&path).unwrap(), input);
    assert!(export_colors(&path, "{}").is_err());
    assert_eq!(import_colors(&path).unwrap(), input);

    // Left by an export that died half way.
    std::fs::write(dir.path().join("colors.theme.writing"), "{").unwrap();
    export_colors(&path, input).unwrap();
}

fn theme_error(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

pub fn import_colors(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("theme") || ext.eq_ignore_ascii_case("json"))
        || !path.is_file()
    {
        return Err(theme_error("Choose a regular theme file."));
    }
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(262_145)
        .read_to_string(&mut text)?;
    if text.len() > 262_144 {
        return Err(theme_error("Theme files must not exceed 256 KiB."));
    }
    validate_colors(&text)?;
    Ok(text)
}

pub fn export_colors(path: &Path, text: &str) -> std::io::Result<()> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("theme"))
        || text.len() > 262_144
    {
        return Err(theme_error("Choose a .theme file up to 256 KiB."));
    }
    validate_colors(text)?;
    git_engine::replace_file(path, text.as_bytes(), git_engine::Readers::Umask)
}

fn validate_colors(text: &str) -> std::io::Result<()> {
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    let tokens = value["tokens"]
        .as_object()
        .ok_or_else(|| theme_error("Missing theme tokens."))?;
    if tokens.values().any(|value| {
        !value.as_str().is_some_and(|s| {
            s.strip_prefix('#').is_some_and(|hex| {
                matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
            })
        })
    }) {
        return Err(theme_error("Invalid theme color."));
    }
    Ok(())
}

#[test]
fn review_theme_import_rejects_unrelated_documents() {
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in [
        ("other.json", "{}"),
        ("other.txt", r#"{"tokens":{}}"#),
        ("bad.theme", r#"{"tokens":{"x":123}}"#),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        assert!(import_colors(&path).is_err());
    }
    let path = dir.path().join("colors.JSON");
    std::fs::write(&path, "\u{feff}{\"tokens\":{}}").unwrap();
    assert!(import_colors(&path).is_ok());
}

#[test]
fn review_proxy_follows_the_last_persisted_settings() {
    let dir = tempfile::tempdir().unwrap();
    let settings = serde_json::json!({"appProxy":"none"});
    write_key(dir.path(), "settings", settings).unwrap();
    assert_eq!(network_proxy(false).as_deref(), Some(""));
    for url in [
        "file:///tmp",
        "https://host/path",
        "http://host?key=value",
        "http://user:pass@host",
    ] {
        let unsafe_settings = serde_json::json!({"appProxy":"custom","proxyUrl":url});
        assert!(write_key(dir.path(), "settings", unsafe_settings).is_err());
        assert_eq!(network_proxy(false).as_deref(), Some(""));
    }
}

#[test]
fn profile_writers_publish_distinct_keys() {
    const DIR: &str = "COGIT_WRITE_TEST_DIR";
    const KEY: &str = "COGIT_WRITE_TEST_KEY";
    if let Some(dir) = std::env::var_os(DIR) {
        let key = std::env::var(KEY).unwrap();
        let dir = Path::new(&dir);
        std::fs::write(dir.join(&key), []).unwrap();
        write_key(dir, &key, Value::Bool(true)).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let lock = std::fs::File::create(path.join("settings.lock")).unwrap();
    lock.lock().unwrap();
    let neighbor = path.join("settings.json.writing");
    std::fs::write(&neighbor, b"other").unwrap();
    let keys = ["first", "second"];
    let mut children = keys.map(|key| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "settings::profile_writers_publish_distinct_keys"])
            .env(DIR, path)
            .env(KEY, key)
            .spawn()
            .unwrap()
    });
    let start = std::time::Instant::now();
    while keys.iter().any(|k| !path.join(k).exists()) && start.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    let published = file_in(path).exists();
    drop(lock);
    for child in &mut children {
        assert!(child.wait().unwrap().success());
    }
    assert!(!published);
    assert_eq!(std::fs::read(neighbor).unwrap(), b"other");
    assert_eq!(
        try_read_document(path).unwrap(),
        serde_json::json!({"first":true,"second":true})
    );
}

#[cfg(windows)]
#[test]
fn settings_are_saved_once_a_scanner_lets_the_file_go() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = file_in(dir.path());
    publish_snapshot(&path, b"old").unwrap();
    let scanner = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let reading = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        drop(scanner);
    });

    publish_snapshot(&path, b"new").unwrap();

    reading.join().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"new");
}

#[cfg(windows)]
#[test]
fn denied_replacement_preserves_settings_and_cleans_the_neighbor() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = file_in(dir.path());
    publish_snapshot(&path, b"old").unwrap();
    let locked = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(publish_snapshot(&path, b"new").is_err());
    drop(locked);
    assert_eq!(std::fs::read(path).unwrap(), b"old");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}
