use std::io;
use std::path::Path;
use tempfile::TempPath;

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
