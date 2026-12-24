//! The mark that Windows and macOS put on downloaded files.
//!
//! Windows keeps it in the `Zone.Identifier` stream and macOS in the `com.apple.quarantine`
//! attribute. SmartScreen, Office Protected View and Gatekeeper check files that carry it, so
//! files written from a downloaded archive need it too. Linux has no such mark, and every call
//! does nothing there.

use crate::progress;
use anyhow::{Context, Result};
use std::cell::Cell;
use std::path::Path;
use std::{fs, io};

/// What to tell the user when new files may lack the mark. The operation itself succeeded.
pub type Note = Option<&'static str>;

/// The archive has a mark, and at least one new file or folder does not.
pub const NOT_STORED: &str = "The mark that these files came from the internet could not be stored on all of them, so your system may open them without a warning.";
/// Nothing is known about the mark of the archive.
pub const NOT_CHECKED: &str = "ZipWiz could not check whether the archive came from the internet, so your system may open its files without a warning.";
/// Progress phase that counts files instead of bytes.
pub const MARKING: &str = "Marking files";

/// The download mark of an archive, if it has one. A problem with the mark never stops an
/// operation. It becomes a [`Note`].
pub struct Mark {
    value: Option<Vec<u8>>,
    note: Cell<Note>,
    /// Whether the file system of the new files can store a mark, once that has been tried.
    storable: Cell<Option<bool>>,
}

impl Mark {
    /// Read the strictest mark on the files that make up an archive. Missing files are skipped.
    pub fn read<P: AsRef<Path>>(files: impl IntoIterator<Item = P>) -> Self {
        let mut value = None;
        let mut unchecked = false;
        for file in files {
            let path = file.as_ref();
            // The Windows marks differ only in their zone, and zone 4 sorts after zone 3.
            match system::read(path) {
                Ok(mark) => value = value.max(mark),
                Err(error) => unchecked |= !system::unsupported(path, &error),
            }
        }
        Self {
            note: Cell::new((unchecked && value.is_none()).then_some(NOT_CHECKED)),
            value,
            storable: Cell::new(None),
        }
    }

    /// Put the mark on a new file, or on macOS also on a new folder, and keep its modified time
    /// and permissions. All files must be on one file system. Fails when the file is gone or its
    /// permissions are lost, but not when it cannot be marked.
    pub fn apply(&self, path: &Path) -> Result<()> {
        let Some(mark) = &self.value else {
            return Ok(());
        };
        let storable = self.storable.get().unwrap_or_else(|| {
            let storable = can_store(path, mark);
            self.storable.set(Some(storable));
            storable
        });
        let stored = storable
            && write(path, mark)
                .with_context(|| format!("marking {} as downloaded", path.display()))?;
        if !stored {
            self.note.set(Some(NOT_STORED));
        }
        Ok(())
    }

    /// Mark the files of an archive in a progress phase of its own, which can be cancelled.
    pub fn apply_all<'a>(&self, files: impl ExactSizeIterator<Item = &'a Path>) -> Result<()> {
        if self.value.is_some() {
            progress::phase(MARKING, files.len() as u64);
            for file in files {
                progress::advance(1)?;
                self.apply(file)?;
            }
        }
        Ok(())
    }

    pub fn note(&self) -> Note {
        self.note.get()
    }
}

/// Try the mark on a private file beside `path`, so that the names in an archive cannot affect
/// the answer. Only a definite refusal counts.
fn can_store(path: &Path, mark: &[u8]) -> bool {
    let probe = || {
        let directory = tempfile::Builder::new()
            .prefix(".zipwiz-stage-")
            .tempdir_in(path.parent()?)
            .ok()?;
        let file = directory.path().join("probe");
        fs::write(&file, "").ok()?;
        match system::write(&file, mark) {
            // Some shared folders, such as those of WSL, create an ordinary file for a stream.
            Ok(()) if cfg!(windows) => Some(fs::read_dir(directory.path()).ok()?.count() == 1),
            Ok(()) => Some(true),
            Err(error) => Some(!system::unsupported(&file, &error)),
        }
    };
    probe().unwrap_or(true)
}

/// Returns `false` when the file is intact but not marked.
fn write(path: &Path, mark: &[u8]) -> io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    // Gatekeeper checks the folder of an app bundle. Windows marks only files.
    if metadata.is_dir() && cfg!(windows) {
        return Ok(true);
    }
    // Neither system adds a mark to a read-only file.
    let writable = system::writable(metadata.permissions());
    if let Some(writable) = &writable
        && fs::set_permissions(path, writable.clone()).is_err()
    {
        return fs::symlink_metadata(path).map(|_| false);
    }
    let stored = system::write(path, mark).is_ok();
    // On Windows, writing a stream changes the modified time of its file. Where that time can't
    // be set, extraction has already failed, and other new files don't need it.
    let modified = metadata.modified()?;
    if fs::symlink_metadata(path)?.modified()? != modified {
        let _ = fs::set_times_nofollow(path, fs::FileTimes::new().set_modified(modified));
    }
    if writable.is_some() {
        fs::set_permissions(path, metadata.permissions())?;
    }
    Ok(stored)
}

/// The mark to pass on from a `Zone.Identifier` stream: only the zone, because the stream can
/// also hold private download addresses. Windows checks files from zones 3 (internet) and 4
/// (restricted sites).
#[cfg(any(windows, test))]
fn zone_mark(stream: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(stream);
    let zone = text
        .lines()
        .map(str::trim)
        .skip_while(|line| !line.eq_ignore_ascii_case("[ZoneTransfer]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("ZoneId"))
        .map(|(_, value)| value.trim())?;
    matches!(zone, "3" | "4").then(|| format!("[ZoneTransfer]\r\nZoneId={zone}\r\n").into_bytes())
}

/// The mark to pass on from a `com.apple.quarantine` value, which is `flags;time;app;event` with
/// hexadecimal flags. Approval of the archive does not approve the programs inside it.
#[cfg(any(target_os = "macos", test))]
fn quarantine_mark(value: &[u8]) -> Vec<u8> {
    const USER_APPROVED: u32 = 0x0040;
    let text = String::from_utf8_lossy(value);
    match text
        .split_once(';')
        .and_then(|(flags, rest)| Some((u32::from_str_radix(flags, 16).ok()?, rest)))
    {
        Some((flags, rest)) => format!("{:04x};{rest}", flags & !USER_APPROVED).into_bytes(),
        None => value.to_vec(),
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::fs::{self, File, Permissions};
    use std::io::{self, Read};
    use std::path::Path;

    /// An absolute path, because `a:Zone.Identifier` would name a file on drive A.
    fn stream(path: &Path) -> io::Result<OsString> {
        let mut name = std::path::absolute(path)?.into_os_string();
        name.push(":Zone.Identifier");
        Ok(name)
    }

    pub(super) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let mut text = Vec::new();
        File::open(stream(path)?)?
            .take(64 * 1024)
            .read_to_end(&mut text)?;
        Ok(super::zone_mark(&text))
    }

    pub(super) fn write(path: &Path, mark: &[u8]) -> io::Result<()> {
        fs::write(stream(path)?, mark)
    }

    /// FAT rejects the name of a stream, and file servers without streams report it as missing.
    pub(super) fn unsupported(_: &Path, error: &io::Error) -> bool {
        const INVALID_FUNCTION: i32 = 1;
        const FILE_NOT_FOUND: i32 = 2;
        const PATH_NOT_FOUND: i32 = 3;
        const NOT_SUPPORTED: i32 = 50;
        const INVALID_PARAMETER: i32 = 87;
        const INVALID_NAME: i32 = 123;
        matches!(
            error.raw_os_error(),
            Some(
                INVALID_FUNCTION
                    | FILE_NOT_FOUND
                    | PATH_NOT_FOUND
                    | NOT_SUPPORTED
                    | INVALID_PARAMETER
                    | INVALID_NAME
            )
        )
    }

    pub(super) fn writable(mut permissions: Permissions) -> Option<Permissions> {
        permissions.readonly().then(|| {
            #[expect(
                clippy::permissions_set_readonly_false,
                reason = "it only makes files writable for everyone on Unix"
            )]
            permissions.set_readonly(false);
            permissions
        })
    }
}

#[cfg(target_os = "macos")]
mod system {
    use rustix::fs::{XattrFlags, getxattr, setxattr};
    use rustix::io::Errno;
    use std::fs::Permissions;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    const QUARANTINE: &str = "com.apple.quarantine";

    pub(super) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
        let mut value = [0; 4096];
        let length = getxattr(path, QUARANTINE, &mut value[..])?;
        Ok(Some(super::quarantine_mark(&value[..length])))
    }

    pub(super) fn write(path: &Path, mark: &[u8]) -> io::Result<()> {
        Ok(setxattr(path, QUARANTINE, mark, XattrFlags::empty())?)
    }

    /// File systems without attributes, such as FAT, keep them in a `._name` file beside `name`.
    /// macOS refuses attributes on such a file, which an archive can also contain.
    pub(super) fn unsupported(path: &Path, error: &io::Error) -> bool {
        match Errno::from_io_error(error) {
            Some(Errno::NOENT | Errno::NOATTR | Errno::NOTSUP | Errno::OPNOTSUPP) => true,
            Some(Errno::PERM) => path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"._")),
            _ => false,
        }
    }

    pub(super) fn writable(permissions: Permissions) -> Option<Permissions> {
        const OWNER_WRITE: u32 = 0o200;
        let mode = permissions.mode();
        (mode & OWNER_WRITE == 0).then(|| Permissions::from_mode(mode | OWNER_WRITE))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use std::fs::Permissions;
    use std::io;
    use std::path::Path;

    pub(super) fn read(_: &Path) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    pub(super) fn write(_: &Path, _: &[u8]) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn unsupported(_: &Path, _: &io::Error) -> bool {
        false
    }

    pub(super) fn writable(_: Permissions) -> Option<Permissions> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_zone_of_downloaded_files_is_passed_on() {
        let internet = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        for stream in [
            &internet[..],
            b"[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://a.example/?key=1\r\nHostUrl=https://a.example/b.zip\r\n",
            b"[other]\nZoneId=0\n\n[zonetransfer]\nHostUrl=about:internet\n zoneid = 3 ",
        ] {
            assert_eq!(zone_mark(stream).as_deref(), Some(&internet[..]));
        }
        let restricted = zone_mark(b"[ZoneTransfer]\r\nZoneId=4").unwrap();
        assert!(restricted > internet.to_vec());
        for stream in [
            &b""[..],
            b"ZoneId=3",
            b"[ZoneTransfer]\r\nZoneId=0",
            b"[ZoneTransfer]\r\nZoneId=2",
            b"[ZoneTransfer]\r\nZoneId=33",
            b"[ZoneTransfer]\r\n[other]\r\nZoneId=3",
        ] {
            assert_eq!(zone_mark(stream), None);
        }
    }

    #[test]
    fn approval_of_an_archive_is_not_passed_on() {
        for (value, expected) in [
            ("0083;65a1b2c3;Safari;UUID", "0083;65a1b2c3;Safari;UUID"),
            ("00c3;65a1b2c3;Safari;UUID", "0083;65a1b2c3;Safari;UUID"),
            ("01C1;65a1b2c3;Mail;", "0181;65a1b2c3;Mail;"),
            ("unknown", "unknown"),
        ] {
            assert_eq!(quarantine_mark(value.as_bytes()), expected.as_bytes());
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn downloaded() -> Mark {
        let value = if cfg!(windows) {
            zone_mark(b"[ZoneTransfer]\r\nZoneId=4").unwrap()
        } else {
            b"0083;65a1b2c3;Safari;".to_vec()
        };
        Mark {
            value: Some(value),
            note: Cell::new(None),
            storable: Cell::new(None),
        }
    }

    #[test]
    fn an_unmarked_archive_changes_nothing() {
        let mark = Mark::read([Path::new("missing.zip")]);
        mark.apply(Path::new("missing.txt")).unwrap();
        assert_eq!(mark.note(), None);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn marks_a_read_only_file_and_keeps_its_time() {
        use std::time::{Duration, SystemTime};
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("setup.exe");
        fs::write(&path, "program").unwrap();
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::set_times(&path, fs::FileTimes::new().set_modified(modified)).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();

        let mark = downloaded();
        mark.apply(&path).unwrap();
        assert_eq!(mark.note(), None);
        assert_eq!(Mark::read([&path]).value, mark.value);
        let metadata = fs::metadata(&path).unwrap();
        assert!(metadata.permissions().readonly());
        assert_eq!(metadata.modified().unwrap(), modified);
        assert_eq!(fs::read(&path).unwrap(), b"program");
        assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 1);
        #[cfg(windows)]
        fs::set_permissions(&path, system::writable(metadata.permissions()).unwrap()).unwrap();
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_file_that_cannot_be_marked_does_not_stop_the_others() {
        let scratch = tempfile::tempdir().unwrap();
        let [blocked, free] = ["blocked.exe", "free.exe"].map(|name| scratch.path().join(name));
        fs::write(&blocked, "program").unwrap();
        fs::write(&free, "program").unwrap();
        // Another program holds the stream open, or the file is locked in Finder.
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt;
            let stream = format!("{}:Zone.Identifier", blocked.display());
            let mut options = fs::File::options();
            options.write(true).create(true).share_mode(0);
            options.open(stream).unwrap()
        };
        #[cfg(target_os = "macos")]
        let lock = |flag: &str| {
            let mut command = std::process::Command::new("/usr/bin/chflags");
            assert!(command.arg(flag).arg(&blocked).status().unwrap().success());
        };
        #[cfg(target_os = "macos")]
        lock("uchg");

        let mark = downloaded();
        let files = [blocked.as_path(), free.as_path()];
        mark.apply_all(files.into_iter()).unwrap();
        assert_eq!(mark.note(), Some(NOT_STORED));
        assert_eq!(fs::read(&blocked).unwrap(), b"program");
        assert_eq!(Mark::read([&free]).value, mark.value);
        #[cfg(target_os = "macos")]
        lock("nouchg");

        fs::remove_file(&free).unwrap();
        assert!(mark.apply(&free).is_err());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_file_system_without_marks_is_not_an_unknown_mark() {
        // Invalid function, not supported and invalid name; ENOTSUP and EOPNOTSUPP.
        let without: &[i32] = if cfg!(windows) {
            &[1, 50, 123]
        } else {
            &[45, 102]
        };
        // Access denied, sharing violation and disk full; EPERM, EACCES and ENOSPC.
        let failures: &[i32] = if cfg!(windows) {
            &[5, 32, 112]
        } else {
            &[1, 13, 28]
        };
        let unsupported =
            |code: &i32| system::unsupported(Path::new("a"), &io::Error::from_raw_os_error(*code));
        assert!(without.iter().all(unsupported));
        assert!(!failures.iter().any(unsupported));
    }
}
