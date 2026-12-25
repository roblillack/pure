//! Not losing anything: files are replaced as a whole, and unsaved changes are
//! kept in a recovery file until they are saved or discarded.
//!
//! Recovery files are kept in `~/.local/state/pure/recovery`. As long as a
//! session is running, it holds a lock, so what is left without one belongs to a
//! session that ended unexpectedly.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, process};

use serde::{Deserialize, Serialize};

/// How long changes may be missing in the recovery file.
const INTERVAL: Duration = Duration::from_secs(5);

/// Replaces the content of a file, so that it is never incomplete: either all of
/// it is written or, if something goes wrong, nothing. Links and permissions are
/// kept.
pub fn write_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let Ok(target) = fs::canonicalize(path) else {
        // A new file, or a link to one.
        if fs::symlink_metadata(path).is_ok() {
            return fs::write(path, content);
        }
        return replace(path, content, None);
    };
    let metadata = fs::metadata(&target)?;
    if !metadata.is_file() {
        return fs::write(path, content);
    }
    // Replacing a file doesn't need the permission to write to it.
    OpenOptions::new().write(true).open(&target)?;
    if has_other_names(&metadata) {
        return fs::write(&target, content);
    }
    match replace(&target, content, Some(&metadata)) {
        // If it is not possible to create the same file again, write to it.
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => fs::write(&target, content),
        result => result,
    }
}

/// Whether replacing the file would break hard links.
#[cfg(unix)]
fn has_other_names(metadata: &fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(metadata) > 1
}

#[cfg(not(unix))]
fn has_other_names(_: &fs::Metadata) -> bool {
    false
}

/// Whether a new file belongs to someone else than the one it replaces.
#[cfg(unix)]
fn owner_differs(file: &File, old: &fs::Metadata) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let new = file.metadata()?;
    Ok((new.uid(), new.gid()) != (old.uid(), old.gid()))
}

#[cfg(not(unix))]
fn owner_differs(_: &File, _: &fs::Metadata) -> io::Result<bool> {
    Ok(false)
}

fn replace(path: &Path, content: &[u8], old: Option<&fs::Metadata>) -> io::Result<()> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", process::id()));
    let temporary = path.with_file_name(name);
    let written = write_new(&temporary, content, old).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_new(path: &Path, content: &[u8], old: Option<&fs::Metadata>) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Some(old) = old {
        if owner_differs(&file, old)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.set_permissions(old.permissions())?;
    }
    file.write_all(content)?;
    file.sync_all()
}

/// A short fingerprint, to notice that a file has changed.
fn fingerprint(content: &[u8]) -> String {
    let hash = content
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

/// What is in a recovery file.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    /// The file they belong to, if it has a name already.
    pub path: Option<PathBuf>,
    /// Fingerprint of the file without them, if it exists.
    base: Option<String>,
    /// The whole document.
    pub content: String,
}

impl Changes {
    pub fn new(path: Option<&Path>, base: Option<&[u8]>, content: String) -> Self {
        Self {
            path: path.map(identity),
            base: base.map(fingerprint),
            content,
        }
    }

    /// Whether they were made to a file with this content.
    pub fn based_on(&self, content: Option<&[u8]>) -> bool {
        self.base == content.map(fingerprint)
    }
}

/// `~/.local/state/pure`, honoring `XDG_STATE_HOME`.
pub fn state_directory() -> Option<PathBuf> {
    let base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".local").join("state")))?;
    Some(base.join("pure"))
}

/// The same for all the ways to refer to a file.
pub(crate) fn identity(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// A pair of files: the changes, and a lock that shows that they are in use.
struct Slot {
    path: PathBuf,
    /// Locked as long as it is open.
    _lock: File,
}

impl Slot {
    fn lock_path(path: &Path) -> PathBuf {
        path.with_extension("lock")
    }

    /// `None` if another session uses it.
    fn open(path: PathBuf) -> io::Result<Option<Self>> {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(Self::lock_path(&path))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self { path, _lock: lock })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(err)) => Err(err),
        }
    }

    fn remove(self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(Self::lock_path(&self.path));
    }
}

/// Changes that a previous session left behind.
pub struct Leftover {
    slot: Slot,
    pub changes: Changes,
}

impl Leftover {
    pub fn discard(self) {
        self.slot.remove();
    }
}

/// The recovery file of this session.
pub struct Recovery {
    directory: PathBuf,
    /// Exists as long as there are unsaved changes.
    slot: Option<Slot>,
    /// Revision of the editor when it was last written.
    revision: Option<u64>,
    last_written: Instant,
}

impl Recovery {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            slot: None,
            revision: None,
            last_written: Instant::now(),
        }
    }

    /// `~/.local/state/pure/recovery`, honoring `XDG_STATE_HOME`.
    pub fn default_directory() -> Option<PathBuf> {
        Some(state_directory()?.join("recovery"))
    }

    /// Whether it is time to write the recovery file again.
    pub fn is_due(&self, revision: u64) -> bool {
        self.revision != Some(revision) && self.last_written.elapsed() >= INTERVAL
    }

    pub fn write(&mut self, revision: u64, changes: &Changes) -> io::Result<()> {
        // Even if this fails, don't try again right away.
        self.last_written = Instant::now();
        let slot = match &self.slot {
            Some(slot) => slot,
            None => {
                create_private_directory(&self.directory)?;
                let time = SystemTime::now().duration_since(UNIX_EPOCH);
                let time = time.unwrap_or_default().as_millis();
                let name = format!("{time}-{}.toml", process::id());
                let slot = Slot::open(self.directory.join(name))?;
                self.slot
                    .insert(slot.ok_or(io::Error::from(io::ErrorKind::WouldBlock))?)
            }
        };
        let content = toml::to_string(changes).map_err(io::Error::other)?;
        replace(&slot.path, content.as_bytes(), None)?;
        self.revision = Some(revision);
        Ok(())
    }

    /// Call when there is nothing to recover anymore.
    pub fn clear(&mut self) {
        if let Some(slot) = self.slot.take() {
            slot.remove();
        }
        self.revision = None;
    }

    /// The latest changes to this file (or to an untitled document) that were
    /// left behind.
    pub fn find(&self, path: Option<&Path>) -> Option<Leftover> {
        let path = path.map(identity);
        let mut files: Vec<PathBuf> = fs::read_dir(&self.directory)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|file| {
                file.extension()
                    .is_some_and(|extension| extension == "toml")
            })
            .collect();
        // The names start with the time.
        files.sort();
        files.into_iter().rev().find_map(|file| {
            let changes: Changes = toml::from_str(&fs::read_to_string(&file).ok()?).ok()?;
            if changes.path != path {
                return None;
            }
            let slot = Slot::open(file).ok()??;
            Some(Leftover { slot, changes })
        })
    }

    /// Continue with changes that were left behind. They are only removed once
    /// they are saved or discarded.
    pub fn adopt(&mut self, leftover: Leftover) -> Changes {
        self.clear();
        self.slot = Some(leftover.slot);
        leftover.changes
    }
}

/// Others must not read what may not have been meant for them.
fn create_private_directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("pure-recovery-{}-{count}", process::id());
            let path = env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn files(&self) -> usize {
            fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn files_are_created_and_replaced() {
        let directory = Directory::new();
        let path = directory.0.join("a.md");
        write_file(&path, b"one").unwrap();
        write_file(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(directory.files(), 1);
        assert!(write_file(&directory.0.join("missing/a.md"), b"x").is_err());
    }

    #[test]
    fn read_only_files_are_not_replaced() {
        let directory = Directory::new();
        let path = directory.0.join("a.md");
        fs::write(&path, "original").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        // Doesn't apply to root.
        if OpenOptions::new().write(true).open(&path).is_err() {
            assert!(write_file(&path, b"new").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"original");
        }
        #[cfg(windows)]
        {
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&path, permissions).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_and_permissions_are_kept() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = Directory::new();
        let path = directory.0.join("a.md");
        let link = directory.0.join("link.md");
        fs::write(&path, "original").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("a.md", &link).unwrap();
        write_file(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);

        // Also a link to a file that doesn't exist yet.
        let dangling = directory.0.join("dangling.md");
        symlink("b.md", &dangling).unwrap();
        write_file(&dangling, b"b").unwrap();
        assert_eq!(fs::read(directory.0.join("b.md")).unwrap(), b"b");

        let other = directory.0.join("hard.md");
        fs::hard_link(&path, &other).unwrap();
        write_file(&path, b"both").unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"both");
    }

    #[test]
    fn only_changes_without_a_session_are_found() {
        let directory = Directory::new();
        let file = directory.0.join("a.md");
        let recovery_directory = directory.0.join("recovery");
        let changes = |content: &str| Changes::new(Some(&file), Some(b"x"), content.to_string());

        let mut running = Recovery::new(recovery_directory.clone());
        running.write(1, &changes("text\n")).unwrap();
        let mut other = Recovery::new(recovery_directory.clone());
        assert!(other.find(Some(&file)).is_none(), "still in use");

        // This is what a crash leaves behind.
        drop(running);
        assert!(other.find(None).is_none(), "of another file");
        let leftover = other.find(Some(&file)).expect("changes");
        assert_eq!(leftover.changes, changes("text\n"));
        assert!(leftover.changes.based_on(Some(b"x")));
        assert!(!leftover.changes.based_on(Some(b"y")));
        assert!(!leftover.changes.based_on(None));
        other.adopt(leftover);
        other.clear();
        assert_eq!(fs::read_dir(&recovery_directory).unwrap().count(), 0);
    }
}
