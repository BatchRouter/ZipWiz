//! Archives that the system marked as downloaded pass the mark on to every file made from them.
#![cfg(any(windows, target_os = "macos"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

/// The mark on the archive, with parts that must not be passed on.
#[cfg(windows)]
const DOWNLOADED: &str = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://files.example/?key=1\r\nHostUrl=https://files.example/a.zip\r\n";
#[cfg(windows)]
const EXPECTED: &str = "[ZoneTransfer]\r\nZoneId=3";
#[cfg(target_os = "macos")]
const DOWNLOADED: &str = "00c3;65a1b2c3;Safari;11111111-2222-3333-4444-555555555555";
#[cfg(target_os = "macos")]
const EXPECTED: &str = "0083;65a1b2c3;Safari;11111111-2222-3333-4444-555555555555";

#[cfg(windows)]
fn stream(path: &Path) -> String {
    format!("{}:Zone.Identifier", path.display())
}

#[cfg(windows)]
fn download(path: &Path) {
    fs::write(stream(path), DOWNLOADED).unwrap();
}

#[cfg(windows)]
fn mark(path: &Path) -> Option<String> {
    let text = fs::read_to_string(stream(path)).ok()?;
    Some(text.trim().to_owned())
}

#[cfg(target_os = "macos")]
fn download(path: &Path) {
    let status = Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine", DOWNLOADED])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(target_os = "macos")]
fn mark(path: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/xattr")
        .args(["-p", "com.apple.quarantine"])
        .arg(path)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    output.status.success().then(|| text.trim().to_owned())
}

/// Folders carry the mark on macOS only.
fn folder_mark() -> Option<&'static str> {
    cfg!(target_os = "macos").then_some(EXPECTED)
}

fn zwz(directory: &Path, args: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_zwz"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?} failed: {errors}");
    assert_eq!(errors, "", "{args:?}");
}

/// Archive `Sample.app`, with a read-only program in it, and mark the archive as downloaded.
fn downloaded(root: &Path, archive: &str) -> PathBuf {
    let program = root.join("Sample.app/Contents/run");
    if !program.exists() {
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(root.join("Sample.app/notes.txt"), "notes").unwrap();
        fs::write(&program, "program").unwrap();
        let modified = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        fs::set_times(&program, fs::FileTimes::new().set_modified(modified)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o555)).unwrap();
        }
    }
    zwz(root, &["create", archive, "Sample.app"]);
    let archive = root.join(archive);
    assert_eq!(mark(&archive), None);
    download(&archive);
    archive
}

#[test]
fn extraction_marks_every_new_file_and_nothing_else() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    for name in ["sample.zwz", "sample.zip", "sample.7z", "sample.tar.gz"] {
        downloaded(root, name);
        let out = root.join(format!("{name} whole"));
        zwz(root, &["extract", name, out.to_str().unwrap()]);
        for file in ["Sample.app/Contents/run", "Sample.app/notes.txt"] {
            let file = out.join(file);
            assert_eq!(mark(&file).as_deref(), Some(EXPECTED), "{file:?}");
        }
        for folder in ["", "Sample.app", "Sample.app/Contents"] {
            let folder = out.join(folder);
            assert_eq!(mark(&folder).as_deref(), folder_mark(), "{folder:?}");
        }
        let program = fs::metadata(out.join("Sample.app/Contents/run")).unwrap();
        assert_eq!(
            program.modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(1_600_000_000)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(program.permissions().mode() & 0o777, 0o555);
        }

        // One member, added to a folder that already holds a file.
        let merged = root.join(format!("{name} merged"));
        fs::create_dir(&merged).unwrap();
        fs::write(merged.join("mine.txt"), "mine").unwrap();
        zwz(
            root,
            &[
                "extract",
                name,
                merged.to_str().unwrap(),
                "--member",
                "Sample.app/Contents",
            ],
        );
        let program = merged.join("Sample.app/Contents/run");
        assert_eq!(mark(&program).as_deref(), Some(EXPECTED));
        assert_eq!(mark(&merged.join("Sample.app")).as_deref(), folder_mark());
        assert_eq!(mark(&merged), None);
        assert_eq!(mark(&merged.join("mine.txt")), None);
    }

    zwz(root, &["create", "local.zip", "Sample.app"]);
    zwz(root, &["extract", "local.zip", "local"]);
    for path in ["local", "local/Sample.app", "local/Sample.app/notes.txt"] {
        assert_eq!(mark(&root.join(path)), None, "{path}");
    }
}

#[test]
fn edits_keep_the_mark_on_the_archive() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("added.txt"), "added").unwrap();
    let archive = downloaded(root, "sample.zwz");
    zwz(root, &["add", "sample.zwz", "added.txt"]);
    assert_eq!(mark(&archive).as_deref(), Some(EXPECTED));
    zwz(root, &["rename", "sample.zwz", "added.txt", "renamed.txt"]);
    assert_eq!(mark(&archive).as_deref(), Some(EXPECTED));
}

#[test]
fn volumes_and_repairs_keep_the_mark() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    downloaded(root, "sample.zwz");
    zwz(root, &["protect", "sample.zwz", "sample.recovery"]);
    zwz(
        root,
        &["repair", "sample.zwz", "sample.recovery", "repaired.zwz"],
    );
    for name in ["sample.recovery", "repaired.zwz"] {
        assert_eq!(mark(&root.join(name)).as_deref(), Some(EXPECTED), "{name}");
    }

    let volumes = |folder: &str, archive: &str| {
        fs::create_dir(root.join(folder)).unwrap();
        let manifest = format!("{folder}/set.json");
        zwz(
            root,
            &[
                "split",
                archive,
                &manifest,
                "--part-size",
                "128",
                "--parity",
            ],
        );
        let files: Vec<_> = fs::read_dir(root.join(folder))
            .unwrap()
            .map(|item| item.unwrap().path())
            .collect();
        assert!(files.len() > 2);
        files
    };
    for file in volumes("marked", "sample.zwz") {
        assert_eq!(mark(&file).as_deref(), Some(EXPECTED), "{file:?}");
    }

    // A single marked volume is enough.
    zwz(root, &["create", "local.zwz", "Sample.app"]);
    let files = volumes("local", "local.zwz");
    assert!(files.iter().all(|file| mark(file).is_none()));
    zwz(root, &["join", "local/set.json", "local-joined.zwz"]);
    assert_eq!(mark(&root.join("local-joined.zwz")), None);
    let last = files
        .iter()
        .filter(|file| file.to_string_lossy().contains(".part-"))
        .max()
        .unwrap();
    download(last);
    zwz(root, &["join", "local/set.json", "joined.zwz"]);
    assert_eq!(mark(&root.join("joined.zwz")).as_deref(), Some(EXPECTED));
}
