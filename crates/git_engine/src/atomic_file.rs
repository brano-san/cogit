use crate::{GitError, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[cfg(windows)]
#[allow(unsafe_code)]
fn unique(file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
    Ok(info.nNumberOfLinks == 1)
}

#[cfg(unix)]
fn unique(file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() == 1)
}

pub(crate) fn destination(path: &Path) -> Result<PathBuf> {
    let meta = match path.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(path.to_owned()),
        result => result?,
    };
    if meta.is_symlink() {
        return Err(GitError::InvalidState(
            "Open the original file to edit it. Cogit cannot save through a symbolic link.".into(),
        ));
    }
    Ok(path.to_owned())
}

pub(crate) fn editor_path(root: &Path, path: &str) -> Result<PathBuf> {
    let mut file = root.to_owned();
    for component in Path::new(path).components() {
        let std::path::Component::Normal(name) = component else {
            return Err(GitError::InvalidState(
                "Choose a file inside the working tree.".into(),
            ));
        };
        file.push(name);
        destination(&file)?;
    }
    Ok(file)
}

fn permissions(path: &Path) -> Result<Option<std::fs::Permissions>> {
    let meta = match path.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !meta.is_file() || meta.permissions().readonly() || !unique(&std::fs::File::open(path)?)? {
        return Err(GitError::InvalidState(format!(
            "Cannot safely replace {}. Check for hard links and read-only files.",
            path.display()
        )));
    }
    std::fs::OpenOptions::new().write(true).open(path)?;
    Ok(Some(meta.permissions()))
}

#[cfg(windows)]
fn compatible(path: &Path, _file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_NORMAL};
    Ok(path.symlink_metadata()?.file_attributes()
        & !(FILE_ATTRIBUTE_ARCHIVE.0 | FILE_ATTRIBUTE_NORMAL.0)
        == 0)
}

#[cfg(unix)]
fn compatible(path: &Path, file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    use xattr::FileExt;
    let original = std::fs::File::open(path)?;
    let before = original.metadata()?;
    let after = file.metadata()?;
    if before.uid() != after.uid() || before.gid() != after.gid() || before.mode() != after.mode() {
        return Ok(false);
    }
    let mut keys = original.list_xattr()?.collect::<Vec<_>>();
    keys.extend(file.list_xattr()?);
    for key in keys {
        if original.get_xattr(&key)? != file.get_xattr(&key)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) struct Prepared {
    file: NamedTempFile,
    target: PathBuf,
    permissions: Option<std::fs::Permissions>,
}

pub(crate) fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    stage_with(path, |file| file.write_all(bytes))
}

fn stage_with(
    path: &Path,
    write: impl FnOnce(&mut NamedTempFile) -> std::io::Result<()>,
) -> Result<NamedTempFile> {
    let parent = path
        .parent()
        .ok_or_else(|| GitError::InvalidState("Missing destination folder".into()))?;
    let mut file = NamedTempFile::new_in(parent)?;
    write(&mut file)?;
    file.flush()?;
    file.as_file().sync_all()?;
    Ok(file)
}

impl Prepared {
    pub(crate) fn new(path: &Path, bytes: &[u8]) -> Result<Self> {
        let target = destination(path)?;
        let permissions = permissions(&target)?;
        let file = stage(&target, bytes)?;
        if let Some(mode) = &permissions {
            file.as_file().set_permissions(mode.clone())?;
        }
        Ok(Self {
            file,
            target,
            permissions,
        })
    }

    pub(crate) fn publish(
        mut self,
        path: &Path,
        verify: impl Fn() -> Result<bool>,
    ) -> Result<bool> {
        let mut waits = [10, 20, 50, 100, 200].into_iter();
        loop {
            if self.permissions != permissions(&self.target)?
                || !verify()?
                || destination(path)? != self.target
            {
                return Ok(false);
            }
            if self.permissions.is_some() && !compatible(&self.target, self.file.as_file())? {
                return Err(GitError::InvalidState(format!(
                    "Cannot preserve the owner, permissions, or attributes of {}. Save to a different file.",
                    path.display()
                )));
            }
            let error = if self.permissions.is_some() {
                self.file.persist(&self.target)
            } else {
                self.file.persist_noclobber(&self.target)
            };
            let Err(error) = error else {
                return Ok(true);
            };
            let busy = error.error.kind() == std::io::ErrorKind::PermissionDenied
                || (cfg!(windows) && error.error.raw_os_error() == Some(32));
            if busy && let Some(ms) = waits.next() {
                self.file = error.file;
                std::thread::sleep(std::time::Duration::from_millis(ms));
            } else {
                return Err(error.error.into());
            }
        }
    }
}

pub(crate) fn not_utf8(path: &Path) -> String {
    format!(
        "{} is not UTF-8 text; edit it in your editor.",
        crate::slash_path(path)
    )
}

/// Text for an editing dialog, with `\n` line breaks; `None` when there is no file.
pub(crate) fn read_text(path: &Path) -> Result<Option<String>> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(|text| Some(text.replace("\r\n", "\n")))
            .map_err(|_| GitError::InvalidState(not_utf8(path))),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Writes all of `text` or nothing. `opened`: the file the dialog read and what it said then,
/// empty for one that was not there; when it says something else now, nothing is written.
/// Follows a symbolic link, so a caller that must not refuses it first.
pub(crate) fn save_text(path: &Path, text: &str, opened: Option<(&Path, &str)>) -> Result<()> {
    let unchanged = || match opened {
        None => Ok(true),
        Some((source, before)) => {
            Ok(read_text(source)?.unwrap_or_default() == before.replace("\r\n", "\n"))
        }
    };
    let saved = unchanged()?
        && if path.try_exists()? {
            let target = if path.is_symlink() {
                path.canonicalize()?
            } else {
                path.to_owned()
            };
            Prepared::new(&target, text.as_bytes())?.publish(&target, unchanged)?
        } else {
            create_text(path, text)?
        };
    if saved {
        return Ok(());
    }
    Err(GitError::InvalidState(format!(
        "{} changed on disk after it was opened, so it was not saved. Copy your text and open it again.",
        crate::slash_path(path)
    )))
}

/// Not through a temporary file: that one is private to the user, which a new file must not be.
fn create_text(path: &Path, text: &str) -> Result<bool> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::File::create_new(path) {
        Ok(mut file) => {
            file.write_all(text.as_bytes())?;
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(err.into()),
    }
}

#[test]
fn refused_publication_leaves_the_newer_file_and_no_temp() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("draft");
    std::fs::write(&file, "original").unwrap();
    let prepared = Prepared::new(&file, b"editor").unwrap();
    std::fs::write(&file, "external").unwrap();
    assert!(
        !prepared
            .publish(&file, || Ok(std::fs::read(&file)? == b"original"))
            .unwrap()
    );
    assert_eq!(std::fs::read(&file).unwrap(), b"external");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[test]
fn short_write_then_full_disk_preserves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("draft");
    std::fs::write(&file, "original").unwrap();
    let result = stage_with(&file, |staged| {
        staged.write_all(b"prefix")?;
        Err(std::io::ErrorKind::StorageFull.into())
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn sharing_refusal_leaves_the_original_intact() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("draft");
    std::fs::write(&file, "original").unwrap();
    let prepared = Prepared::new(&file, b"editor").unwrap();
    let _reader = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&file)
        .unwrap();
    assert!(prepared.publish(&file, || Ok(true)).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn replacing_an_executable_preserves_the_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("draft");
    std::fs::write(&file, "original").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o751)).unwrap();
    use std::os::unix::fs::MetadataExt;
    let group = file.metadata().unwrap().gid();
    let prepared = Prepared::new(&file, b"editor").unwrap();
    assert!(prepared.publish(&file, || Ok(true)).unwrap());
    assert_eq!(file.metadata().unwrap().gid(), group);
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o751);
}

#[test]
fn a_prepared_save_cannot_be_redirected_to_another_destination() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    std::fs::write(&first, "same").unwrap();
    std::fs::write(&second, "same").unwrap();
    let prepared = Prepared::new(&first, b"draft").unwrap();
    assert!(!prepared.publish(&second, || Ok(true)).unwrap());
    assert_eq!(std::fs::read(&second).unwrap(), b"same");
    assert_eq!(dir.path().read_dir().unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn symlink_saves_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("link");
    let file = dir.path().join("file");
    std::fs::write(&file, "original").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(Prepared::new(&link, b"edit").is_err());
    assert_eq!(std::fs::read(file).unwrap(), b"original");
}

#[cfg(target_os = "linux")]
#[test]
fn saves_refuse_to_drop_extended_attributes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("draft");
    std::fs::write(&path, "original").unwrap();
    xattr::set(&path, "user.cogit", b"keep").unwrap();
    let prepared = Prepared::new(&path, b"edit").unwrap();
    assert!(prepared.publish(&path, || Ok(true)).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"original");
}
