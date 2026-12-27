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
        &["formats", "--password-stdin", "--json"][..],
    ] {
        let output = run(scratch.path(), args, None);
        assert!(output.stdout.is_empty(), "{args:?}");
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

/// Run `zwz` somewhere with summer time, two hours ahead of UTC in July.
#[cfg(unix)]
fn run_in_central_europe(directory: &Path, args: &[&str]) {
    let status = Command::new(env!("CARGO_BIN_EXE_zwz"))
        .current_dir(directory)
        .args(args)
        .env("TZ", "CET-1CEST,M3.5.0,M10.5.0/3")
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "{args:?}");
}

#[cfg(unix)]
fn modified_seconds(path: &Path) -> u64 {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    modified.duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[cfg(unix)]
#[test]
fn zip_times_without_a_zone_are_read_as_local_time() {
    // One stored member "a" holding "x", dated 2020-07-15 12:00 in the DOS field only.
    let time = (12u16 << 11).to_le_bytes();
    let date = ((40u16 << 9) | (7 << 5) | 15).to_le_bytes();
    let mut common = vec![10, 0, 0, 0, 0, 0];
    common.extend(time);
    common.extend(date);
    common.extend(0x8cdc_1683u32.to_le_bytes());
    common.extend(1u32.to_le_bytes());
    common.extend(1u32.to_le_bytes());
    common.extend([1, 0, 0, 0]);
    let mut zip = b"PK\x03\x04".to_vec();
    zip.extend(&common);
    zip.extend(b"ax");
    let start = zip.len() as u32;
    zip.extend(b"PK\x01\x02\x0a\x00");
    zip.extend(&common);
    zip.extend([0; 14]);
    zip.push(b'a');
    let size = zip.len() as u32 - start;
    zip.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    zip.extend(size.to_le_bytes());
    zip.extend(start.to_le_bytes());
    zip.extend([0; 2]);
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("dos.zip"), zip).unwrap();
    run_in_central_europe(root, &["extract", "dos.zip", "out"]);
    assert_eq!(modified_seconds(&root.join("out/a")), 1_594_807_200);

    // Writing puts local time back into the DOS field.
    run_in_central_europe(root, &["create", "new.zip", "out/a"]);
    let new = fs::read(root.join("new.zip")).unwrap();
    assert_eq!(new[10..14], [time, date].concat());
}

#[cfg(unix)]
#[test]
fn cpio_members_keep_their_time_and_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let formats = json(root, &["--json", "formats"]);
    let cpio = formats
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["format"] == "cpio" && row["read"] == true);
    if !cpio {
        return;
    }
    let mut archive = Vec::new();
    for (name, mode, mtime, data) in [
        ("run", 0o100_755, 1_594_814_400u32, "#!/bin/sh\n"),
        ("TRAILER!!!", 0, 0, ""),
    ] {
        let fields = [
            1,
            mode,
            0,
            0,
            1,
            mtime,
            data.len() as u32,
            0,
            0,
            0,
            0,
            name.len() as u32 + 1,
            0,
        ];
        archive.extend(b"070701");
        for field in fields {
            archive.extend(format!("{field:08x}").bytes());
        }
        archive.extend(name.bytes());
        archive.push(0);
        archive.resize(archive.len().next_multiple_of(4), 0);
        archive.extend(data.bytes());
        archive.resize(archive.len().next_multiple_of(4), 0);
    }
    fs::write(root.join("old.cpio"), archive).unwrap();
    run_in_central_europe(root, &["extract", "old.cpio", "out"]);
    let program = root.join("out/run");
    assert_eq!(modified_seconds(&program), 1_594_814_400);
    let mode = fs::metadata(&program).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[cfg(unix)]
#[test]
fn large_files_do_not_need_the_system_temporary_folder() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("data"), vec![b'a'; 1 << 16]).unwrap();
    for args in [
        &["create", "a.zwz", "data", "--preset", "maximum"][..],
        &["extract", "a.zwz", "out"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zwz"))
            .current_dir(root)
            .args(args)
            .env("TMPDIR", root.join("missing"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
    assert_eq!(fs::read(root.join("out/data")).unwrap().len(), 1 << 16);
}

#[cfg(unix)]
#[test]
fn protected_archives_leave_no_plain_copy_beside_them() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("data"), vec![b'a'; 1 << 16]).unwrap();
    let run = |temporary: &Path, args: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_zwz"))
            .current_dir(root)
            .args(args)
            .arg("--password-stdin")
            .env("TMPDIR", temporary)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(b"test-password-42\n").unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    // Without a temporary folder there is no place left for what is not encrypted.
    let missing = root.join("missing");
    for preset in ["quick", "maximum"] {
        let (created, error) = run(&missing, &["create", "a.zwz", "data", "--preset", preset]);
        assert!(!created && error.contains("spool"), "{preset}: {error}");
        assert!(!root.join("a.zwz").exists());
    }
    fs::write(root.join("more"), "more").unwrap();
    for archive in ["a.zwz", "a.zip"] {
        let (created, error) = run(&std::env::temp_dir(), &["create", archive, "data"]);
        assert!(created, "{error}");
        let (added, error) = run(&missing, &["add", archive, "more"]);
        assert!(!added && error.contains("missing"), "{archive}: {error}");
        let (added, error) = run(&std::env::temp_dir(), &["add", archive, "more"]);
        assert!(added, "{archive}: {error}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_beside_the_archive_does_not_choose_the_destination() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    fs::write(root.join("file"), "content").unwrap();
    success(root, &["create", "data.zip", "file"]);
    fs::create_dir(root.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink("elsewhere", root.join("data")).unwrap();

    let refused = run(root, &["extract", "data.zip"], None);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("is a link"));
    assert!(!root.join("elsewhere/file").exists());

    success(root, &["extract", "data.zip", "data"]);
    assert!(root.join("elsewhere/file").exists());
}

#[cfg(unix)]
#[test]
fn ctrl_c_removes_the_unfinished_files() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    // Data that does not compress keeps Maximum busy long enough to interrupt it.
    let mut state = 1u64;
    let noise: Vec<u8> = (0..8 << 20)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 56) as u8
        })
        .collect();
    fs::write(root.join("noise"), noise).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_zwz"))
        .current_dir(root)
        .args(["create", "noise.zwz", "noise", "--preset", "maximum"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let staging = || {
        fs::read_dir(root).unwrap().any(|item| {
            let name = item.unwrap().file_name();
            name.to_string_lossy().starts_with(".zipwiz-stage-")
        })
    };
    for _ in 0..1000 {
        if staging() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(staging(), "the job never started");
    let id = child.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-INT", &id])
            .status()
            .unwrap()
            .success()
    );
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130), "{output:?}");
    assert!(!staging());
    assert!(!root.join("noise.zwz").exists());
}

/// Runs `zwz` with a standard output that nobody reads any more.
fn run_unread(directory: &Path, args: &[&str]) -> Output {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    Command::new(env!("CARGO_BIN_EXE_zwz"))
        .current_dir(directory)
        .args(args)
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

#[test]
fn a_closed_output_pipe_ends_quietly_only_after_the_work() {
    let scratch = tempfile::tempdir().unwrap();
    fs::write(scratch.path().join("file.txt"), "text").unwrap();
    for args in [
        &["create", "demo.zip", "file.txt"][..],
        &["extract", "demo.zip", "restored"][..],
        &["list", "demo.zip", "--json"][..],
        &["formats"][..],
    ] {
        let output = run_unread(scratch.path(), args);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    }
    assert_eq!(
        fs::read(scratch.path().join("restored/file.txt")).unwrap(),
        b"text"
    );
    for args in [
        &["create", "other.zip", "missing.txt"][..],
        &["extract", "missing.zip", "nowhere"][..],
    ] {
        let output = run_unread(scratch.path(), args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
    }
    assert!(!scratch.path().join("other.zip").exists());
}
