use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::Value;

fn run(directory: &Path, args: &[&str], input: Option<&[u8]>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_zwz"))
        .current_dir(directory)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn success(directory: &Path, args: &[&str]) -> Output {
    let output = run(directory, args, None);
    assert!(
        output.status.success(),
        "{args:?} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn json(directory: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&success(directory, args).stdout).unwrap()
}

#[test]
fn native_archive_workflow_and_selection() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::create_dir(root.join("group")).unwrap();
    fs::write(root.join("source.txt"), b"start").unwrap();
    let readme = root.join("group/Readme.md");
    fs::write(&readme, b"inside").unwrap();
    let modified = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::File::options()
        .write(true)
        .open(&readme)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    fs::write(root.join("added.txt"), b"extra").unwrap();
    fs::write(root.join("later.txt"), b"new").unwrap();
    fs::write(root.join("replacement.bin"), b"updated content").unwrap();

    success(
        root,
        &[
            "create",
            "demo.zwz",
            "source.txt",
            "group",
            "--preset",
            "quick",
        ],
    );
    let original = fs::read(root.join("demo.zwz")).unwrap();
    assert!(
        !run(root, &["create", "demo.zwz", "added.txt"], None)
            .status
            .success()
    );
    assert_eq!(fs::read(root.join("demo.zwz")).unwrap(), original);

    let contents = json(root, &["list", "demo.zwz", "--member", "group", "--json"]);
    assert!(
        contents
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "group/Readme.md")
    );
    assert!(
        !contents
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "source.txt")
    );
    let found = json(root, &["--json", "find", "demo.zwz", "README"]);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["name"], "group/Readme.md");
    let missing = json(root, &["find", "demo.zwz", "absent", "--json"]);
    assert!(missing.as_array().unwrap().is_empty());
    let inspection = json(root, &["inspect", "demo.zwz", "--json"]);
    assert_eq!(inspection["files"], 2);
    assert_eq!(inspection["unpacked_bytes"], 11);
    assert_eq!(inspection["archive_bytes"], original.len());

    let missing_selection = run(
        root,
        &[
            "extract",
            "demo.zwz",
            "missing-selection",
            "--member",
            "not-in-archive",
        ],
        None,
    );
    assert_eq!(missing_selection.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing_selection.stderr).contains("not-in-archive"));
    assert!(!root.join("missing-selection").exists());

    success(root, &["extract", "demo.zwz", "--member", "group"]);
    assert_eq!(
        fs::read(root.join("demo/group/Readme.md")).unwrap(),
        b"inside"
    );
    assert_eq!(
        fs::metadata(root.join("demo/group/Readme.md"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    assert!(!root.join("demo/source.txt").exists());
    assert!(
        !run(
            root,
            &["extract", "demo.zwz", "demo", "--member", "group"],
            None
        )
        .status
        .success()
    );
    assert_eq!(
        fs::read(root.join("demo/group/Readme.md")).unwrap(),
        b"inside"
    );

    success(root, &["add", "demo.zwz", "added.txt"]);
    success(
        root,
        &["update", "demo.zwz", "later.txt", "--remove", "source.txt"],
    );
    success(
        root,
        &[
            "replace-member",
            "demo.zwz",
            "group/Readme.md",
            "replacement.bin",
        ],
    );
    success(root, &["delete", "demo.zwz", "--member", "later.txt"]);
    let before_collision = fs::read(root.join("demo.zwz")).unwrap();
    let collision = run(
        root,
        &["rename", "demo.zwz", "added.txt", "group/Readme.md"],
        None,
    );
    assert_eq!(collision.status.code(), Some(1));
    assert_eq!(fs::read(root.join("demo.zwz")).unwrap(), before_collision);
    success(
        root,
        &["rename", "demo.zwz", "group/Readme.md", "group/index.md"],
    );
    success(root, &["test", "demo.zwz"]);
    success(root, &["extract", "demo.zwz", "--output", "final"]);
    assert_eq!(fs::read(root.join("final/added.txt")).unwrap(), b"extra");
    assert_eq!(
        fs::read(root.join("final/group/index.md")).unwrap(),
        b"updated content"
    );
    assert!(!root.join("final/group/Readme.md").exists());
    assert!(!root.join("final/source.txt").exists());
    assert!(!root.join("final/later.txt").exists());
    assert!(!root.join("final/replacement.bin").exists());
}

#[test]
fn identifies_as_zwz_in_help_version_and_errors() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();

    let help = success(root, &["--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("Usage: zwz "));
    assert!(help.contains("zwz create photos.zwz Photos"));

    let version = success(root, &["--version"]);
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim_end(),
        concat!("zwz ", env!("CARGO_PKG_VERSION"))
    );

    let parser_error = run(root, &["create"], None);
    assert!(!parser_error.status.success());
    assert!(String::from_utf8_lossy(&parser_error.stderr).contains("Usage: zwz create "));

    let archive_error = run(root, &["list", "missing.zwz"], None);
    assert!(!archive_error.status.success());
    assert!(String::from_utf8_lossy(&archive_error.stderr).starts_with("zwz: "));
}

#[test]
fn formats_estimate_and_zip_creation() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("file.txt"), b"portable archive").unwrap();

    let formats = json(root, &["formats", "--json"]);
    for extension in ["zwz", "zip"] {
        assert!(formats.as_array().unwrap().iter().any(|item| {
            item["format"] == extension && item["read"] == true && item["create"] == true
        }));
    }
    let estimate = json(
        root,
        &["estimate", "file.txt", "--preset", "maximum", "--json"],
    );
    assert_eq!(estimate["input_bytes"], 16);
    assert!(estimate["estimated_bytes"].as_u64().unwrap() > 0);
    assert!(estimate["sample_bytes"].as_u64().unwrap() <= 16);
    assert!(estimate["estimated_ms"].is_u64());
    assert!(!estimate["notes"].as_array().unwrap().is_empty());

    success(
        root,
        &[
            "pack",
            "portable.zip",
            "file.txt",
            "--format",
            "zip",
            "--level",
            "6",
        ],
    );
    success(root, &["rename", "portable.zip", "file.txt", "renamed.txt"]);
    success(root, &["test", "portable.zip"]);
    success(
        root,
        &[
            "extract",
            "portable.zip",
            "restored",
            "--member",
            "renamed.txt",
        ],
    );
    assert_eq!(
        fs::read(root.join("restored/renamed.txt")).unwrap(),
        b"portable archive"
    );
    assert!(!root.join("restored/file.txt").exists());
}

#[test]
fn renames_a_file_in_a_zipwiz_written_targz() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("original.txt"), b"ordinary tar member").unwrap();

    success(root, &["create", "portable.tar.gz", "original.txt"]);
    success(
        root,
        &["rename", "portable.tar.gz", "original.txt", "renamed.txt"],
    );
    success(root, &["test", "portable.tar.gz"]);
    success(root, &["extract", "portable.tar.gz", "restored"]);
    assert_eq!(
        fs::read(root.join("restored/renamed.txt")).unwrap(),
        b"ordinary tar member"
    );
    assert!(!root.join("restored/original.txt").exists());
}

#[test]
fn password_works_over_stdin_and_a_piped_prompt_fails() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("file.txt"), b"protected data").unwrap();
    let password = b"  test-password-42 \r\n";

    let no_terminal = run(
        root,
        &["create", "rejected.zwz", "file.txt", "--password"],
        None,
    );
    assert_eq!(no_terminal.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&no_terminal.stderr).contains("--password-stdin"));
    assert!(!root.join("rejected.zwz").exists());

    let created = run(
        root,
        &["create", "secret.zwz", "file.txt", "--password-stdin"],
        Some(password),
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let absent = run(root, &["extract", "secret.zwz", "nopassword"], None);
    assert!(!absent.status.success());
    let incorrect = run(
        root,
        &["test", "secret.zwz", "--password-stdin"],
        Some(b"another-test-value\n"),
    );
    assert!(!incorrect.status.success());
    assert!(!String::from_utf8_lossy(&incorrect.stderr).contains("another-test-value"));

    let extracted = run(
        root,
        &["--password-stdin", "extract", "secret.zwz", "opened"],
        Some(password),
    );
    assert!(
        extracted.status.success(),
        "{}",
        String::from_utf8_lossy(&extracted.stderr)
    );
    assert_eq!(
        fs::read(root.join("opened/file.txt")).unwrap(),
        b"protected data"
    );
}

#[test]
fn split_combine_protect_and_repair_a_real_archive() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let mut state = 0x1234_5678u32;
    let payload: Vec<_> = (0..65_536)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    fs::write(root.join("random.bin"), payload).unwrap();

    success(root, &["create", "data.zwz", "random.bin"]);
    let original = fs::read(root.join("data.zwz")).unwrap();
    success(
        root,
        &[
            "split",
            "data.zwz",
            "volume.json",
            "--part-size",
            "16KiB",
            "--parity",
        ],
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(root.join("volume.json")).unwrap()).unwrap();
    let parts = manifest["manifest"]["parts"].as_array().unwrap();
    assert!(parts.len() > 1);
    fs::remove_file(root.join(parts[0]["name"].as_str().unwrap())).unwrap();
    success(root, &["combine", "volume.json", "joined.zwz"]);
    assert_eq!(fs::read(root.join("joined.zwz")).unwrap(), original);

    success(
        root,
        &[
            "protect",
            "data.zwz",
            "recovery.bin",
            "--block-size",
            "16KiB",
        ],
    );
    let mut damaged = original.clone();
    let index = damaged.len() / 2;
    damaged[index] ^= 0x80;
    fs::write(root.join("data.zwz"), &damaged).unwrap();
    success(
        root,
        &["repair", "data.zwz", "recovery.bin", "repaired.zwz"],
    );
    assert_eq!(fs::read(root.join("repaired.zwz")).unwrap(), original);
    assert_eq!(fs::read(root.join("data.zwz")).unwrap(), damaged);
    success(root, &["test", "repaired.zwz"]);
}

#[test]
fn malformed_invocations_have_a_usage_exit_status() {
    let scratch = tempfile::tempdir().unwrap();
    for args in [
        &["delete", "demo.zwz"][..],
        &["update", "demo.zwz"][..],
        &["split", "demo.zwz", "volume.json", "--part-size", "0"][..],
        &["--password", "list", "demo.zwz", "--password-stdin"][..],
    ] {
        let output = run(scratch.path(), args, None);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn damaged_archive_errors_do_not_send_control_characters_to_the_terminal() {
    let temp = tempfile::tempdir().unwrap();
    let mut first = [0u8; 512];
    first[..5].copy_from_slice(b"first");
    for (start, end) in [(100, 107), (108, 115), (116, 123), (124, 135), (136, 147)] {
        first[start..end].fill(b'0');
    }
    first[148..156].fill(b' ');
    first[156] = b'0';
    first[257..265].copy_from_slice(b"ustar\x0000");
    let checksum: u32 = first.iter().map(|byte| u32::from(*byte)).sum();
    first[148..156].copy_from_slice(format!("{checksum:06o}\0 ").as_bytes());
    let mut damaged = first;
    damaged[..9].copy_from_slice(b"a\x1b[31mred");
    damaged[148..154].copy_from_slice(b"broken");
    fs::write(
        temp.path().join("damaged.tar"),
        [first, damaged, [0; 512], [0; 512]].concat(),
    )
    .unwrap();
    let output = run(temp.path(), &["list", "damaged.tar"], None);
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains(r"a\u{1b}[31mred"), "{message:?}");
    assert!(
        !message.trim_end().chars().any(char::is_control),
        "{message:?}"
    );
}
