use std::io;
use std::path::Path;
use tempfile::{TempDir, TempPath};

/// Give a finished temporary file its name without replacing anything.
pub fn persist_new(staged: TempPath, target: &Path) -> io::Result<()> {
    match staged.persist_noclobber(target) {
        Ok(()) => Ok(()),
        // Some volumes (exFAT, FAT, SMB) have neither an exclusive rename nor hard links.
        #[cfg(unix)]
        Err(error)
            if error.error.raw_os_error().is_some_and(|code| {
                [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS, libc::EPERM].contains(&code)
            }) =>
        {
            claim_and_rename(&error.path, target)
        }
        Err(error) => Err(error.error),
    }
}

/// Reserve the name with a new empty file, which fails when it is taken, then move onto it.
#[cfg(unix)]
fn claim_and_rename(staged: &Path, target: &Path) -> io::Result<()> {
    std::fs::File::create_new(target)?;
    std::fs::rename(staged, target).inspect_err(|_| {
        let _ = std::fs::remove_file(target);
    })
}

/// A temporary folder that nobody else on the computer can look into. The folders that
/// `tempfile` makes by itself are open to every user, also in `/tmp`.
pub fn private_folder(prefix: &str, parent: &Path) -> io::Result<TempDir> {
    let mut folder = tempfile::Builder::new();
    folder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        folder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    folder.tempdir_in(parent)
}

#[cfg(all(test, unix))]
#[test]
fn nobody_else_can_open_a_private_folder() {
    use std::os::unix::fs::PermissionsExt;
    let folder = private_folder("zipwiz-", &std::env::temp_dir()).unwrap();
    let mode = folder.path().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

#[cfg(all(test, unix))]
#[test]
fn a_volume_without_hard_links_still_never_overwrites() {
    let folder = tempfile::tempdir().unwrap();
    let (staged, target) = (folder.path().join("staged"), folder.path().join("target"));
    std::fs::write(&staged, "new").unwrap();
    claim_and_rename(&staged, &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
    assert!(!staged.exists());
    std::fs::write(&staged, "other").unwrap();
    assert!(claim_and_rename(&staged, &target).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), b"new");
}
