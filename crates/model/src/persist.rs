use std::io;
use std::path::Path;
use tempfile::TempDir;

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
