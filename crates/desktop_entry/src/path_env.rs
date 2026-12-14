//! `--add-to-path` for the per-user NSIS install: NSIS strings stop at 1024 characters, so the
//! PATH is edited here, whole, as the registry holds it (REG_EXPAND_SZ kept unexpanded).

fn same_entry(entry: &str, dir: &str) -> bool {
    let clean = |text: &str| {
        text.trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    clean(entry) == clean(dir)
}

pub fn with_entry(value: &str, dir: &str) -> Option<String> {
    if dir.contains(';') || value.split(';').any(|entry| same_entry(entry, dir)) {
        return None;
    }
    Some(if value.is_empty() || value.ends_with(';') {
        format!("{value}{dir}")
    } else {
        format!("{value};{dir}")
    })
}

pub fn without_entry(value: &str, dir: &str) -> Option<String> {
    let kept: Vec<&str> = value
        .split(';')
        .filter(|entry| !same_entry(entry, dir))
        .collect();
    (kept.len() != value.split(';').count()).then(|| kept.join(";"))
}

/// `Ok(false)`: nothing to change.
#[cfg(windows)]
pub fn change_user_path(dir: &str, add: bool) -> std::io::Result<bool> {
    use windows_registry::{CURRENT_USER, Type};
    if dir.contains(';') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "A folder containing a semicolon cannot be a single PATH entry.",
        ));
    }
    let key = CURRENT_USER
        .create("Environment")
        .map_err(std::io::Error::other)?;
    let (value, ty) = match key.get_value("Path") {
        Ok(value) => {
            let ty = value.ty();
            (String::try_from(value).map_err(std::io::Error::other)?, ty)
        }
        // Only ERROR_FILE_NOT_FOUND is an empty PATH; else the write would replace the PATH.
        Err(err) if err.code().0 == 0x8007_0002_u32.cast_signed() => {
            if !add {
                return Ok(false);
            }
            (String::new(), Type::ExpandString)
        }
        Err(err) => return Err(std::io::Error::other(err)),
    };
    let changed = if add {
        with_entry(&value, dir)
    } else {
        without_entry(&value, dir)
    };
    let Some(changed) = changed else {
        return Ok(false);
    };
    let written = if ty == Type::String {
        key.set_string("Path", &changed)
    } else {
        key.set_expand_string("Path", &changed)
    };
    written.map_err(std::io::Error::other)?;
    announce_environment_change();
    Ok(true)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn announce_environment_change() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::w;
    let area = w!("Environment");
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
}

#[cfg(test)]
#[path = "path_env_tests.rs"]
mod tests;
