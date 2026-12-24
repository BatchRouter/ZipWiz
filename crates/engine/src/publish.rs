use anyhow::{Context, Result, ensure};
use same_file::Handle;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, FileTimes, Metadata};
use std::io::{self, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tempfile::TempPath;
use zipwiz_model::{
    Source,
    mark::{Mark, Note},
};

use crate::paths::{DirectoryAttrs, check_sibling, checked_path, inspect, nearest_directory};

pub(crate) fn store_new(staged: &Path, target: &Path) -> Result<()> {
    checked_path(target)?;
    TempPath::try_from_path(staged)?
        .persist_noclobber(target)
        .with_context(|| {
            format!(
                "publishing {} without overwriting an existing file",
                target.display()
            )
        })
}

pub(crate) struct Original {
    file: File,
    identity: Handle,
    metadata: Metadata,
    mark: Mark,
}

impl Original {
    pub(crate) fn lock(path: &Path) -> Result<Self> {
        let file = File::options()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("opening {} for an update", path.display()))?;
        file.try_lock()
            .with_context(|| format!("locking {} for an update", path.display()))?;
        let identity = Handle::from_file(file.try_clone()?)?;
        let metadata = file.metadata()?;
        let original = Self {
            file,
            identity,
            metadata,
            mark: Mark::read([path]),
        };
        original.verify(path)?;
        Ok(original)
    }

    fn verify(&self, path: &Path) -> Result<()> {
        checked_path(path)?;
        let same_identity = Handle::from_path(path)? == self.identity;
        let current = self.file.metadata()?;
        ensure!(
            same_identity
                && current.len() == self.metadata.len()
                && current.modified()? == self.metadata.modified()?,
            "the archive changed during the operation: {}",
            path.display()
        );
        Ok(())
    }

    pub(crate) fn backup(&mut self, path: &Path) -> Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        let mut backup = File::create_new(path)?;
        let copied = io::copy(&mut self.file, &mut backup)?;
        ensure!(
            copied == self.metadata.len(),
            "the original changed while backing it up"
        );
        backup.sync_all()?;
        Ok(())
    }

    pub(crate) fn publish(self, staged: &Path, target: &Path) -> Result<Note> {
        self.mark.apply(staged)?;
        let replacement = File::options().write(true).open(staged)?;
        #[cfg(unix)]
        replacement.set_permissions(self.metadata.permissions())?;
        replacement.sync_all()?;
        drop(replacement);
        self.verify(target)?;
        // Use the standard same-volume replacement, including Windows support
        // for renaming over an open file that permits deletion.
        fs::rename(staged, target)
            .with_context(|| format!("replacing {} with the verified archive", target.display()))?;
        Ok(self.mark.note())
    }
}

pub(crate) fn preflight_restore(root: &Path, files: &[Source]) -> Result<()> {
    // The catalogue includes every directory and is in parent-before-child order.
    if let Some(meta) = inspect(root)? {
        ensure!(
            meta.is_dir(),
            "extraction destination is not a directory: {}",
            root.display()
        );
    }
    let mut siblings = HashMap::new();
    for file in files {
        let target = root.join(&file.name);
        let parent = target.parent().context("missing extraction parent")?;
        check_sibling(
            parent,
            target.file_name().context("missing extraction file name")?,
            &mut siblings,
        )?;
        if let Some(meta) = inspect(&target)? {
            ensure!(
                file.is_dir && meta.is_dir(),
                "extraction would overwrite {}",
                target.display()
            );
        }
    }
    Ok(())
}

#[cfg(unix)]
struct FileIdentity(u64, u64);

#[cfg(unix)]
impl FileIdentity {
    fn at(path: &Path) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path)?;
        Ok(Self(meta.dev(), meta.ino()))
    }

    fn matches(&self, path: &Path) -> bool {
        Self::at(path).is_ok_and(|at| (at.0, at.1) == (self.0, self.1))
    }
}

#[cfg(not(unix))]
struct FileIdentity(Handle);

#[cfg(not(unix))]
impl FileIdentity {
    fn at(path: &Path) -> Result<Self> {
        Ok(Self(Handle::from_path(path)?))
    }

    fn matches(&self, path: &Path) -> bool {
        Handle::from_path(path).is_ok_and(|at| at == self.0)
    }
}

#[derive(Default)]
struct Restore<'a> {
    files: Vec<(PathBuf, FileIdentity)>,
    dirs: Vec<(PathBuf, FileIdentity)>,
    new_dirs: HashSet<PathBuf>,
    existing_mtimes: BTreeMap<PathBuf, (FileIdentity, SystemTime)>,
    preserve_existing_mtimes: bool,
    /// Download mark for the directories this restore creates.
    mark: Option<&'a Mark>,
    committed: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        // A failure while applying directory modes can leave a newly created
        // directory read-only. Make our own directories writable for rollback.
        #[cfg(unix)]
        for (path, identity) in &self.dirs {
            if checked_path(path).is_ok()
                && identity.matches(path)
                && let Ok(Some(meta)) = inspect(path)
            {
                let _ = crate::paths::prepare_private_dir(path, &meta);
            }
        }
        for (path, identity) in self.files.iter().rev() {
            if checked_path(path).is_ok() && identity.matches(path) {
                let _ = fs::remove_file(path);
            }
        }
        for (path, identity) in self.dirs.iter().rev() {
            if checked_path(path).is_ok() && identity.matches(path) {
                let _ = fs::remove_dir(path);
            }
        }
        let _ = self.restore_existing_mtimes();
    }
}

impl Restore<'_> {
    fn remember_parent(&mut self, path: &Path) -> Result<()> {
        if !self.preserve_existing_mtimes {
            return Ok(());
        }
        let parent = path.parent().context("missing extraction parent")?;
        if !self.new_dirs.contains(parent) && !self.existing_mtimes.contains_key(parent) {
            let metadata = inspect(parent)?
                .with_context(|| format!("missing directory {}", parent.display()))?;
            self.existing_mtimes.insert(
                parent.to_path_buf(),
                (FileIdentity::at(parent)?, metadata.modified()?),
            );
        }
        Ok(())
    }

    fn restore_existing_mtimes(&self) -> Result<()> {
        for (path, (identity, modified)) in &self.existing_mtimes {
            checked_path(path)?;
            ensure!(
                identity.matches(path),
                "destination directory changed during extraction: {}",
                path.display()
            );
            set_mtime(path, *modified)?;
        }
        Ok(())
    }

    fn make_directory(&mut self, path: &Path) -> Result<()> {
        checked_path(path)?;
        if let Some(metadata) = inspect(path)? {
            ensure!(
                metadata.is_dir(),
                "extraction destination is not a directory: {}",
                path.display()
            );
            return Ok(());
        }
        self.remember_parent(path)?;
        match fs::create_dir(path) {
            Ok(()) => match FileIdentity::at(path) {
                Ok(identity) => {
                    self.dirs.push((path.to_path_buf(), identity));
                    self.new_dirs.insert(path.to_path_buf());
                    if let Some(mark) = self.mark {
                        mark.apply(path)?;
                    }
                }
                Err(error) => {
                    if checked_path(path).is_ok() {
                        let _ = fs::remove_dir(path);
                    }
                    return Err(error).with_context(|| {
                        format!("identifying created directory {}", path.display())
                    });
                }
            },
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                ensure!(
                    inspect(path)?.is_some_and(|meta| meta.is_dir()),
                    "extraction destination is not a directory: {}",
                    path.display()
                );
            }
            Err(error) => {
                return Err(error).with_context(|| format!("creating {}", path.display()));
            }
        }
        Ok(())
    }

    fn make_missing_dirs(&mut self, root: &Path) -> Result<()> {
        let base = nearest_directory(root)?;
        let mut prefix = base.clone();
        for part in root.strip_prefix(base)?.components() {
            prefix.push(part);
            self.make_directory(&prefix)?;
        }
        Ok(())
    }
}

pub(crate) fn set_mtime(path: &Path, modified: SystemTime) -> Result<()> {
    fs::set_times_nofollow(path, FileTimes::new().set_modified(modified))
        .with_context(|| format!("preserving the modified time of {}", path.display()))
}

pub(crate) fn publish_restore(
    root: &Path,
    files: &[Source],
    directories: &[DirectoryAttrs],
    mark: &Mark,
) -> Result<()> {
    preflight_restore(root, files)?;
    let mut restore = Restore::default();
    restore.preserve_existing_mtimes = true;
    restore.mark = Some(mark);
    restore.make_missing_dirs(root)?;
    for file in files {
        let target = root.join(&file.name);
        if file.is_dir {
            restore.make_directory(&target)?;
        } else {
            restore.remember_parent(&target)?;
            let identity = FileIdentity::at(&file.path)?;
            store_new(&file.path, &target)?;
            restore.files.push((target, identity));
        }
    }
    // Archive directory permissions and times are applied only after children
    // have been published, and only to directories created by this restore.
    for attrs in directories.iter().rev() {
        let directory = root.join(&attrs.name);
        if restore.new_dirs.contains(&directory) {
            checked_path(&directory)?;
            set_mtime(&directory, attrs.modified)?;
            #[cfg(unix)]
            fs::set_permissions(&directory, attrs.permissions.clone())?;
        }
    }
    restore.restore_existing_mtimes()?;
    restore.committed = true;
    Ok(())
}

/// Fast path for a destination that does not exist yet: create it, then move the verified
/// stage's top-level entries into it (usually a single rename) instead of publishing file by
/// file. Per-file publishing costs about 1 ms a file on Windows (4,050 files: ~3.7 s).
/// Returns `false` with nothing left behind when the fast path does not apply or a move fails,
/// so the caller can fall back to `publish_restore`.
pub(crate) fn publish_new_destination(
    root: &Path,
    files: &[Source],
    directories: &[DirectoryAttrs],
    mark: &Mark,
) -> Result<bool> {
    if inspect(root)?.is_some() {
        return Ok(false);
    }
    let parent = root.parent().context("missing extraction parent")?;
    if !inspect(parent)?.is_some_and(|meta| meta.is_dir()) {
        return Ok(false);
    }
    checked_path(root)?;
    match fs::create_dir(root) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error).with_context(|| format!("creating {}", root.display())),
    }
    // The archive can hold the contents of an app bundle, with this directory as the bundle.
    if let Err(error) = mark.apply(root) {
        let _ = fs::remove_dir(root);
        return Err(error);
    }
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    // Move the archive's own entries only. macOS moves the `._name` files it can keep marks in.
    for file in files.iter().filter(|file| !file.name.contains('/')) {
        let from = file.path.clone();
        let to = root.join(&file.name);
        if rename_with_retry(&from, &to).is_err() {
            for (from, to) in moved.iter().rev() {
                let _ = fs::rename(to, from);
            }
            let _ = fs::remove_dir(root);
            return Ok(false);
        }
        moved.push((from, to));
    }
    // Directory times and modes go last, children before parents, as in `publish_restore`.
    for attrs in directories.iter().rev() {
        let directory = root.join(&attrs.name);
        set_mtime(&directory, attrs.modified)?;
        #[cfg(unix)]
        fs::set_permissions(&directory, attrs.permissions.clone())?;
    }
    Ok(true)
}

/// A folder holding just-written files can be briefly locked on Windows while an antivirus
/// scanner still has one of them open.
fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut wait = std::time::Duration::from_millis(20);
    for _ in 0..5 {
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            result => return result,
        }
    }
    fs::rename(from, to)
}

pub(crate) fn publish_new_archive(staged: &Path, target: &Path) -> Result<()> {
    let mut restore = Restore::default();
    restore.make_missing_dirs(target.parent().context("missing archive parent")?)?;
    store_new(staged, target)?;
    restore.committed = true;
    Ok(())
}
