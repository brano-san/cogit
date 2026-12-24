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

/// Who may read a file that was not there before; Windows takes that from the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readers {
    Owner,
    /// Whoever the umask lets, as for any new file.
    Umask,
}

/// Replaces `path` with `bytes`: a crash leaves the old file or the new one, never a part.
pub fn replace_file(path: &Path, bytes: &[u8], readers: Readers) -> std::io::Result<()> {
    let mut file = stage_with(path, readers, |file| file.write_all(bytes))?;
    let mut waits = WAITS_MS.into_iter();
    loop {
        let Err(error) = file.persist(path) else {
            return Ok(());
        };
        match waits.next() {
            Some(ms) if is_held(&error.error) => {
                file = error.file;
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            _ => return Err(error.error),
        }
    }
}

const WAITS_MS: [u64; 5] = [10, 20, 50, 100, 200];

/// Another program has the file open without `FILE_SHARE_DELETE`, as a `git.exe` or a virus
/// scanner reading it: Windows lets nobody replace it until it is closed.
pub(crate) fn is_held(err: &std::io::Error) -> bool {
    // 32: ERROR_SHARING_VIOLATION, which has no `ErrorKind` of its own.
    err.kind() == std::io::ErrorKind::PermissionDenied
        || (cfg!(windows) && err.raw_os_error() == Some(32))
}

pub(crate) fn stage(path: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    Ok(stage_with(path, Readers::Owner, |file| {
        file.write_all(bytes)
    })?)
}

fn stage_with(
    path: &Path,
    readers: Readers,
    write: impl FnOnce(&mut NamedTempFile) -> std::io::Result<()>,
) -> std::io::Result<NamedTempFile> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing destination folder"))?;
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = match readers {
            Readers::Owner => 0o600,
            Readers::Umask => 0o666,
        };
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(mode))
            .tempfile_in(parent)?
    };
    #[cfg(not(unix))]
    let (mut file, _) = (NamedTempFile::new_in(parent)?, readers);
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
        let mut waits = WAITS_MS.into_iter();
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
            if is_held(&error.error)
                && let Some(ms) = waits.next()
            {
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

/// What git locks and replaces: the end of a chain of links (it follows five), there or not.
/// Not `canonicalize`, whose `\\?\` path on Windows would go on into `git config --file`.
pub(crate) fn link_target(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    for _ in 0..5 {
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_symlink());
        let Some(target) = is_link.then(|| std::fs::read_link(&path).ok()).flatten() else {
            break;
        };
        path = match path.parent() {
            Some(parent) => parent.join(target),
            None => target,
        };
    }
    path
}

/// Writes all of `text` or nothing, but see `write_in_place`. `opened`: the file the dialog
/// read and what it said then, empty for one that was not there; when it says something else
/// now, nothing is written.
/// Follows a symbolic link, so a caller that must not refuses it first.
pub(crate) fn save_text(path: &Path, text: &str, opened: Option<(&Path, &str)>) -> Result<()> {
    let unchanged = || match opened {
        None => Ok(true),
        Some((source, before)) => {
            Ok(read_text(source)?.unwrap_or_default() == before.replace("\r\n", "\n"))
        }
    };
    let target = link_target(path);
    let saved = unchanged()?
        && if target.try_exists()? {
            overwrite_text(&target, text, unchanged)?
        } else {
            create_text(&target, text)?
        };
    if saved {
        return Ok(());
    }
    Err(changed_on_disk(path))
}

pub(crate) fn changed_on_disk(path: &Path) -> GitError {
    GitError::InvalidState(format!(
        "{} changed on disk after it was opened, so it was not saved. Copy your text and open it again.",
        crate::slash_path(path)
    ))
}

fn overwrite_text(path: &Path, text: &str, unchanged: impl Fn() -> Result<bool>) -> Result<bool> {
    let meta = path.metadata()?;
    if !meta.is_file() || meta.permissions().readonly() {
        let what = if meta.is_file() {
            "is read-only, so it was not saved. Copy your text, make the file writable and open it again."
        } else {
            "is not a regular file, so it was not saved."
        };
        return Err(GitError::InvalidState(format!(
            "{} {what}",
            crate::slash_path(path)
        )));
    }
    if unique(&std::fs::File::open(path)?)? {
        let prepared = Prepared::new(path, text.as_bytes())?;
        if compatible(path, prepared.file.as_file())? {
            return prepared.publish(path, unchanged);
        }
    }
    write_in_place(path, text, unchanged)
}

/// For a file a new one cannot stand in for: hidden, compressed, hard-linked, another's. Here
/// a crash in the middle leaves a part of the text.
fn write_in_place(path: &Path, text: &str, unchanged: impl Fn() -> Result<bool>) -> Result<bool> {
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    if !unchanged()? {
        return Ok(false);
    }
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)?;
    file.sync_all()?;
    Ok(true)
}

fn create_text(path: &Path, text: &str) -> Result<bool> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let staged = stage_with(path, Readers::Umask, |file| file.write_all(text.as_bytes()))?;
    match staged.persist_noclobber(path) {
        Ok(_) => return Ok(true),
        Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        // A file system without hard links, exFAT on macOS: only a plain create is left.
        Err(err) => tracing::warn!(error = ?err.error, "creating the file in place"),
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
    let result = stage_with(&file, Readers::Owner, |staged| {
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

#[test]
fn a_new_file_appears_with_all_of_its_text() {
    let dir = test_fixtures::tempdir().unwrap();
    let file = dir.path().join("new.txt");
    let text = "x".repeat(16 << 20);
    std::thread::scope(|scope| {
        let saving = scope.spawn(|| save_text(&file, &text, None));
        while !saving.is_finished() {
            if let Ok(meta) = file.metadata() {
                assert_eq!(meta.len(), text.len() as u64);
            }
        }
        saving.join().unwrap().unwrap();
    });

    assert!(!create_text(&file, "other").unwrap());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
