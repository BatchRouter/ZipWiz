use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, UNIX_EPOCH},
};
use zipwiz_formats::{capabilities, create, detect, extract, list, test};
use zipwiz_model::{Options, Preset, Source};

fn file(source: &Path, name: &str) -> Result<Source> {
    Ok(Source {
        path: source.into(),
        name: name.into(),
        size: source.metadata()?.len(),
        is_dir: false,
    })
}

fn settings(format: &str) -> Options {
    Options {
        format: Some(format.into()),
        preset: Preset::Quick,
        ..Options::default()
    }
}

#[test]
fn builtin_archive_formats_have_content_driven_paths_and_selected_restores() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let payload = scratch.path().join("input.txt");
    let alternate = scratch.path().join("skip.txt");
    let contents = "One format, multiple archive readers.\n".repeat(200);
    fs::write(&payload, &contents)?;
    fs::write(&alternate, b"Other member")?;
    let seconds = 1_704_067_260;
    fs::set_times(
        &payload,
        fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(seconds as u64)),
    )?;
    let sources = [
        file(&payload, "folder/retained file.txt")?,
        file(&alternate, "skip.txt")?,
    ];
    for format in ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let archive = scratch.path().join(format!("a-{format}.stage"));
        let options = settings(format);
        create(&archive, &sources, &options)?;
        assert_eq!(detect(&archive)?, format);
        let entries = list(&archive, &Options::default())?;
        assert_eq!(entries.len(), 2);
        let stored = entries
            .iter()
            .find(|entry| entry.name == sources[0].name)
            .unwrap();
        assert_eq!(stored.modified_unix_seconds, Some(seconds), "{format}");
        test(&archive, &Options::default())?;
        let restore = tempfile::tempdir()?;
        extract(
            &archive,
            restore.path(),
            &["folder".into()],
            &Options::default(),
        )?;
        assert_eq!(
            fs::read_to_string(restore.path().join("folder/retained file.txt"))?,
            contents
        );
        assert!(!restore.path().join("skip.txt").exists());
    }
    Ok(())
}

#[test]
fn a_file_can_end_the_way_it_starts() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let payload = scratch.path().join("input.bin");
    // The repeat is almost the whole file away, so readers need the full dictionary.
    let mut state = 1_u32;
    let mut contents: Vec<u8> = (0..5_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect();
    contents.extend_from_within(..500);
    fs::write(&payload, &contents)?;
    for format in ["zip", "7z", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let archive = scratch.path().join(format!("a-{format}.stage"));
        create(&archive, &[file(&payload, "input.bin")?], &settings(format))?;
        let restore = tempfile::tempdir()?;
        extract(&archive, restore.path(), &[], &Options::default())?;
        assert!(
            fs::read(restore.path().join("input.bin"))? == contents,
            "{format}"
        );
    }
    Ok(())
}

#[test]
fn plain_streams_restore_regular_bytes() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let payload = scratch.path().join("original.bin");
    // All-zero opaque input is a legitimate stream, not necessarily a TAR empty archive.
    let contents = vec![0_u8; 2048];
    fs::write(&payload, &contents)?;
    for (format, suffix) in [
        ("gzip", "gz"),
        ("bzip2", "bz2"),
        ("xz", "xz"),
        ("zstd", "zst"),
    ] {
        let archive = scratch.path().join(format!("original.bin.{suffix}"));
        create(
            &archive,
            &[file(&payload, "original.bin")?],
            &settings(format),
        )?;
        assert_eq!(detect(&archive)?, format);
        let entries = list(&archive, &Options::default())?;
        assert_eq!(entries[0].size, 2048);
        assert_eq!(entries[0].modified_unix_seconds, None);
        test(&archive, &Options::default())?;
        let restore = tempfile::tempdir()?;
        extract(&archive, restore.path(), &[], &Options::default())?;
        assert_eq!(fs::read(restore.path().join("original.bin"))?, contents);
    }
    Ok(())
}

#[test]
fn zip_lists_only_dates_with_unambiguous_utc_values() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("utc.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path)?);
    let local_date = zip::DateTime::from_date_and_time(2024, 1, 1, 2, 0, 0).unwrap();
    let local = zip::write::SimpleFileOptions::default().last_modified_time(local_date);
    writer.start_file("dos-only.txt", local)?;
    writer.write_all(b"local time")?;
    writer.start_file(
        "info-zip.txt",
        local.with_extended_timestamp(
            Some(u32::from_ne_bytes((-123_i32).to_ne_bytes())),
            None,
            None,
        )?,
    )?;
    writer.write_all(b"UTC time")?;
    let ntfs_time =
        sevenz_rust2::NtTime::try_from(UNIX_EPOCH - Duration::from_millis(1250)).unwrap();
    writer.start_file(
        "ntfs.txt",
        local
            .with_extended_timestamp(Some(42), None, None)?
            .with_ntfs_times(ntfs_time.into(), 0, 0)?,
    )?;
    writer.write_all(b"NTFS time takes precedence")?;
    drop(writer.finish()?);
    let entries = list(&path, &Options::default())?;
    assert_eq!(entries[0].modified_unix_seconds, None);
    assert_eq!(entries[1].modified_unix_seconds, Some(-123));
    assert_eq!(entries[2].modified_unix_seconds, Some(-2));
    Ok(())
}

#[test]
fn tar_lists_signed_header_and_fractional_pax_dates() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("utc.tar");
    let mut builder = tar::Builder::new(fs::File::create(&path)?);
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(1);
    header.as_gnu_mut().unwrap().mtime.fill(0xff);
    builder.append_data(&mut header, "gnu.txt", &b"a"[..])?;
    builder.append_pax_extensions([("mtime", &b"-2.125"[..])])?;
    header.set_mtime(0);
    builder.append_data(&mut header, "pax.txt", &b"b"[..])?;
    drop(builder.into_inner()?);
    let entries = list(&path, &Options::default())?;
    assert_eq!(entries[0].modified_unix_seconds, Some(-1));
    assert_eq!(entries[1].modified_unix_seconds, Some(-3));
    Ok(())
}

#[test]
fn seven_zip_lists_only_flagged_dates() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("undated.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::new(fs::File::create(&path)?)?;
    let entry = sevenz_rust2::ArchiveEntry::new_file("undated.txt");
    writer.push_archive_entry(entry, Some(Cursor::new(b"undated")))?;
    let mut entry = sevenz_rust2::ArchiveEntry::new_file("dated.txt");
    entry.has_last_modified_date = true;
    entry.last_modified_date = (UNIX_EPOCH - Duration::from_millis(1250))
        .try_into()
        .unwrap();
    writer.push_archive_entry(entry, Some(Cursor::new(b"dated")))?;
    drop(writer.finish()?);
    let entries = list(&path, &Options::default())?;
    assert_eq!(entries[0].modified_unix_seconds, None);
    assert_eq!(entries[1].modified_unix_seconds, Some(-2));
    Ok(())
}

#[test]
fn authenticated_zip_and_password_protected_7z_reject_wrong_credentials() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let payload = scratch.path().join("secret.txt");
    let contents = b"A test value for an encrypted archive.";
    fs::write(&payload, contents)?;
    for format in ["zip", "7z"] {
        let archive = scratch.path().join(format!("secret.{format}"));
        let mut good = settings(format);
        good.password = Some("test fixture password".into());
        create(&archive, &[file(&payload, "secret.txt")?], &good)?;
        assert!(test(&archive, &Options::default()).is_err());
        let bad = Options {
            password: Some("wrong".into()),
            ..Options::default()
        };
        assert!(test(&archive, &bad).is_err());
        let extract_dir = tempfile::tempdir()?;
        extract(&archive, extract_dir.path(), &[], &good)?;
        assert_eq!(fs::read(extract_dir.path().join("secret.txt"))?, contents);
    }
    Ok(())
}

#[test]
fn portable_path_conflicts_fail_before_archive_creation() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let payload = scratch.path().join("input");
    fs::write(&payload, b"local fixture")?;
    let archive = scratch.path().join("test.zip");
    for names in [
        ["Folder/one", "folder/two"],
        ["same", "same"],
        ["ancestor", "ancestor/descendant"],
    ] {
        let files = [file(&payload, names[0])?, file(&payload, names[1])?];
        assert!(create(&archive, &files, &settings("zip")).is_err());
        assert!(!archive.exists());
    }
    Ok(())
}

#[test]
fn tar_metadata_is_bounded_while_member_data_is_not() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let archive = scratch.path().join("test.tar.gz");
    let write = |kind, length: u64| -> Result<()> {
        let output =
            flate2::write::GzEncoder::new(fs::File::create(&archive)?, flate2::Compression::fast());
        let mut builder = tar::Builder::new(output);
        for (kind, name, length) in [
            (kind, "record", length),
            (tar::EntryType::Regular, "last", 0),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(kind);
            header.set_path(name)?;
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_size(length);
            header.set_cksum();
            builder.append(&header, std::io::repeat(b'a').take(length))?;
        }
        builder.into_inner()?.finish()?;
        Ok(())
    };
    let size = 17 << 20;
    for kind in [
        tar::EntryType::GNULongName,
        tar::EntryType::GNULongLink,
        tar::EntryType::XHeader,
    ] {
        write(kind, size)?;
        let error = list(&archive, &Options::default()).unwrap_err();
        assert!(format!("{error:#}").contains("16 MiB limit"), "{error:#}");
    }
    write(tar::EntryType::GNULongName, 300)?;
    let entries = list(&archive, &Options::default())?;
    assert_eq!(entries[0].name, "a".repeat(300));
    write(tar::EntryType::Regular, size)?;
    let entries = list(&archive, &Options::default())?;
    assert_eq!((entries.len(), entries[0].size), (2, size));
    test(&archive, &Options::default())?;
    Ok(())
}

#[test]
fn independent_tools_optional() -> Result<()> {
    let Some(executable) = env::var_os("ZIPWIZ_7Z").map(PathBuf::from) else {
        return Ok(());
    };
    let scratch = tempfile::tempdir()?;
    let data = b"Vendor baseline and native codec round trip.\n".repeat(200);
    let source = scratch.path().join("sample.txt");
    fs::write(&source, &data)?;
    let caps = capabilities();
    for format in ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let archive = scratch.path().join(format!("sample.{format}"));
        create(&archive, &[file(&source, "sample.txt")?], &settings(format))?;
        let suffix = format.rsplit('.').next().unwrap();
        let initial_tar = archive.with_file_name("reader-input.tar");
        let (reader_archive, expected) = if format.starts_with("tar.") {
            let output = Command::new(&executable)
                .args(["x", "-so", "-bso0", "--"])
                .arg(&archive)
                .output()?;
            ensure!(
                output.status.success(),
                "7-Zip could not decompress {suffix}"
            );
            fs::write(&initial_tar, output.stdout)?;
            (initial_tar.as_path(), "sample.txt")
        } else {
            (archive.as_path(), "sample.txt")
        };
        let output = Command::new(&executable)
            .args(["x", "-so", "-bso0", "--"])
            .arg(reader_archive)
            .arg(expected)
            .output()?;
        ensure!(output.status.success(), "7-Zip could not read {format}");
        assert_eq!(output.stdout, data, "{format}");
    }
    for format in ["zip", "7z"] {
        for password in [None, Some("interop-fixture-password")] {
            let archive = scratch
                .path()
                .join(format!("native-{}.{format}", password.is_some()));
            let mut options = settings(format);
            options.password = password.map(str::to_owned);
            create(&archive, &[file(&source, "sample.txt")?], &options)?;
            let mut command = Command::new(&executable);
            command.args(["x", "-so", "-bso0"]);
            if let Some(password) = password {
                command.arg(format!("-p{password}"));
            }
            let output = command.arg("--").arg(&archive).arg("sample.txt").output()?;
            ensure!(
                output.status.success(),
                "7-Zip could not restore protected {format}"
            );
            assert_eq!(output.stdout, data, "{format}");
            let other = scratch
                .path()
                .join(format!("vendor-{}.{format}", password.is_some()));
            let mut command = Command::new(&executable);
            command.args(["a", &format!("-t{format}")]);
            if let Some(password) = password {
                command.arg(format!("-p{password}"));
                command.arg(if format == "7z" {
                    "-mhe=on"
                } else {
                    "-mem=AES256"
                });
            }
            let result = command
                .arg("--")
                .arg(&other)
                .arg("sample.txt")
                .current_dir(scratch.path())
                .output()?;
            ensure!(
                result.status.success(),
                "7-Zip could not create {format}: {:?}",
                result.stderr
            );
            let dest = tempfile::tempdir()?;
            extract(&other, dest.path(), &[], &options)?;
            assert_eq!(fs::read(dest.path().join("sample.txt"))?, data);
        }
    }
    if let Some(fixtures) = env::var_os("ZIPWIZ_TEST_VENDOR_FIXTURES").map(PathBuf::from) {
        let source = fs::read(fixtures.join("source/sample.txt"))?;
        for format in ["rar", "cab", "iso", "cpio", "ar", "wim", "xar"] {
            let archive = fixtures.join(format!("sample.{format}"));
            if !archive.exists() {
                continue;
            }
            ensure!(
                caps.iter().any(|c| c.format == format && c.read),
                "missing handler for {format}"
            );
            assert_eq!(detect(&archive)?, format);
            let names: Vec<_> = list(&archive, &Options::default())?
                .into_iter()
                .map(|e| e.name)
                .collect();
            let member = names
                .iter()
                .find(|name| name.to_ascii_lowercase().ends_with("sample.txt"))
                .with_context(|| format!("unexpected {format} listing: {names:?}"))?;
            test(&archive, &Options::default())?;
            let dest = tempfile::tempdir()?;
            extract(
                &archive,
                dest.path(),
                std::slice::from_ref(member),
                &Options::default(),
            )?;
            assert_eq!(fs::read(dest.path().join(member))?, source, "{format}");
        }
    }
    if env::var_os("ZIPWIZ_RAR").is_some() {
        assert!(caps.iter().any(|c| c.format == "rar" && c.create));
        let output = scratch.path().join("rar.stage");
        create(
            &output,
            &[file(&source, "path/sample.txt")?],
            &settings("rar"),
        )?;
        assert_eq!(detect(&output)?, "rar");
        let dest = tempfile::tempdir()?;
        extract(&output, dest.path(), &[], &Options::default())?;
        assert_eq!(fs::read(dest.path().join("path/sample.txt"))?, data);
    }
    Ok(())
}

/// Vendor formats are restored from one 7-Zip stream split by listed sizes. Members of every
/// size, including empty files, must land in the right files for full and partial restores.
#[test]
fn vendor_members_split_from_one_stream() -> Result<()> {
    let Some(executable) = env::var_os("ZIPWIZ_7Z").map(PathBuf::from) else {
        return Ok(());
    };
    let scratch = tempfile::tempdir()?;
    let tree = scratch.path().join("tree");
    let files: [(&str, Vec<u8>); 5] = [
        ("a.txt", b"first member\n".to_vec()),
        ("empty.txt", Vec::new()),
        (
            "dir/b.bin",
            (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect(),
        ),
        ("dir/sub/c.txt", b"nested member\n".repeat(50)),
        ("dir/sub/d.txt", b"last member".to_vec()),
    ];
    for (name, data) in &files {
        let path = tree.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
    }
    let archive = scratch.path().join("tree.wim");
    let result = Command::new(&executable)
        .args(["a", "-twim", "-r", "--"])
        .arg(&archive)
        .arg("*")
        .current_dir(&tree)
        .output()?;
    ensure!(result.status.success(), "7-Zip could not create WIM");
    if !capabilities().iter().any(|c| c.format == "wim" && c.read) {
        return Ok(());
    }

    let all = tempfile::tempdir()?;
    extract(&archive, all.path(), &[], &Options::default())?;
    for (name, data) in &files {
        assert_eq!(&fs::read(all.path().join(name))?, data, "{name}");
    }

    let some = tempfile::tempdir()?;
    let members = ["dir/sub".to_owned(), "empty.txt".to_owned()];
    extract(&archive, some.path(), &members, &Options::default())?;
    for (name, data) in &files {
        let path = some.path().join(name);
        if name.starts_with("dir/sub/") || *name == "empty.txt" {
            assert_eq!(&fs::read(&path)?, data, "{name}");
        } else {
            assert!(!path.exists(), "{name} was not selected");
        }
    }
    Ok(())
}

/// Outside Windows, a single large member is restored by giving 7-Zip its output file as stdout.
/// The file must match byte for byte, and empty folders must still be created, for full and
/// selected restores.
#[test]
fn single_large_vendor_member_goes_straight_to_its_file() -> Result<()> {
    let Some(executable) = env::var_os("ZIPWIZ_7Z").map(PathBuf::from) else {
        return Ok(());
    };
    let scratch = tempfile::tempdir()?;
    let tree = scratch.path().join("tree");
    let big: Vec<u8> = (0..6_000_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    fs::create_dir_all(tree.join("data"))?;
    fs::create_dir_all(tree.join("empty"))?;
    fs::write(tree.join("data/big.bin"), &big)?;
    let archive = scratch.path().join("tree.wim");
    let result = Command::new(&executable)
        .args(["a", "-twim", "-r", "--"])
        .arg(&archive)
        .arg("*")
        .current_dir(&tree)
        .output()?;
    ensure!(result.status.success(), "7-Zip could not create WIM");
    if !capabilities().iter().any(|c| c.format == "wim" && c.read) {
        return Ok(());
    }

    let all = tempfile::tempdir()?;
    extract(&archive, all.path(), &[], &Options::default())?;
    assert_eq!(fs::read(all.path().join("data/big.bin"))?, big);
    assert!(all.path().join("empty").is_dir(), "empty folder restored");

    let one = tempfile::tempdir()?;
    extract(
        &archive,
        one.path(),
        &["data/big.bin".to_owned()],
        &Options::default(),
    )?;
    assert_eq!(fs::read(one.path().join("data/big.bin"))?, big);
    assert!(
        !one.path().join("empty").exists(),
        "empty folder was not selected"
    );
    Ok(())
}

#[test]
fn builtin_metadata_and_edit_admission() -> Result<()> {
    use std::time::{Duration, SystemTime};
    use zipwiz_formats::editable_format;

    let scratch = tempfile::tempdir()?;
    let source_dir = scratch.path().join("folder");
    fs::create_dir(&source_dir)?;
    let payload = source_dir.join("tool.sh");
    fs::write(&payload, "#!/bin/sh\nexit 0\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&payload, fs::Permissions::from_mode(0o751))?;
        fs::set_permissions(&source_dir, fs::Permissions::from_mode(0o750))?;
    }
    let mtime = SystemTime::UNIX_EPOCH + Duration::new(1_705_000_123, 123_456_700);
    fs::set_times(&payload, fs::FileTimes::new().set_modified(mtime))?;
    fs::set_times(&source_dir, fs::FileTimes::new().set_modified(mtime))?;
    let sources = [
        Source {
            path: source_dir,
            name: "folder".into(),
            size: 0,
            is_dir: true,
        },
        file(&payload, "folder/tool.sh")?,
    ];
    for (format, protected) in [
        ("zip", false),
        ("zip", true),
        ("7z", false),
        ("7z", true),
        ("tar", false),
        ("tar.gz", false),
        ("tar.bz2", false),
        ("tar.xz", false),
        ("tar.zst", false),
    ] {
        let archive = scratch
            .path()
            .join(format!("metadata-{format}-{protected}.part"));
        let mut options = settings(format);
        if protected {
            options.password = Some("test metadata password".into());
        }
        create(&archive, &sources, &options)?;
        assert_eq!(
            editable_format(&archive, &options)
                .with_context(|| format!("editable {format}/{protected}"))?,
            format
        );
        if format == "zip" || format == "7z" {
            let mut other = options.clone();
            other.password = if protected {
                None
            } else {
                Some("do not apply to plaintext".into())
            };
            assert!(editable_format(&archive, &other).is_err());
        }
        let restore = tempfile::tempdir()?;
        extract(&archive, restore.path(), &[], &options)?;
        for (name, _mode) in [("folder", 0o750), ("folder/tool.sh", 0o751)] {
            let recovered = fs::metadata(restore.path().join(name))?;
            let precision = if format.starts_with("tar") {
                Duration::from_secs(1)
            } else {
                Duration::from_nanos(100)
            };
            let difference = recovered
                .modified()?
                .duration_since(mtime)
                .unwrap_or_else(|e| e.duration());
            assert!(
                difference < precision,
                "{format}/{protected}/{name}: modified by {difference:?}"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    recovered.permissions().mode() & 0o777,
                    _mode,
                    "{format}/{protected}/{name}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn foreign_edit_gate_rejects_archive_comments_and_gzip_wrapper_metadata() -> Result<()> {
    use flate2::{Compression, GzBuilder};
    use std::{fs::File, io::Write};
    use zipwiz_formats::editable_format;

    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("commented.zip");
    let mut zip = zip::ZipWriter::new(File::create(&path)?);
    zip.set_comment("Retain this comment")?;
    zip.start_file("file.txt", zip::write::SimpleFileOptions::default())?;
    zip.write_all(b"fixture")?;
    zip.finish()?;
    assert!(list(&path, &Options::default()).is_ok());
    assert!(editable_format(&path, &Options::default()).is_err());

    let input = scratch.path().join("input.txt");
    let archive = scratch.path().join("input.tar");
    let path = scratch.path().join("commented.tar.gz");
    fs::write(&input, b"fixture")?;
    create(&archive, &[file(&input, "file.txt")?], &settings("tar"))?;
    let mut output = GzBuilder::new()
        .filename("original-name.tar")
        .write(File::create(&path)?, Compression::fast());
    std::io::copy(&mut File::open(archive)?, &mut output)?;
    output.finish()?;
    assert_eq!(detect(&path)?, "tar.gz");
    assert!(editable_format(&path, &Options::default()).is_err());
    Ok(())
}

#[test]
fn empty_tars_keep_their_format_on_extensionless_stage_paths() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    for format in ["tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let path = scratch.path().join("archive.part");
        create(&path, &[], &settings(format))?;
        assert_eq!(detect(&path)?, format);
        assert!(list(&path, &Options::default())?.is_empty());
    }
    Ok(())
}

#[test]
fn a_git_archive_global_header_is_passed_over() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("repo.tar");
    let mut builder = tar::Builder::new(fs::File::create(&archive)?);
    for (kind, name, data) in [
        (
            tar::EntryType::XGlobalHeader,
            "pax_global_header",
            &b"19 comment=0123456\n"[..],
        ),
        (tar::EntryType::Regular, "file", b"data"),
    ] {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(kind);
        header.set_mode(0o644);
        header.set_size(data.len() as u64);
        builder.append_data(&mut header, name, data)?;
    }
    builder.finish()?;
    drop(builder);
    let options = Options::default();
    let names: Vec<_> = list(&archive, &options)?
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["file"]);
    test(&archive, &options)?;
    let out = temp.path().join("out");
    fs::create_dir(&out)?;
    extract(&archive, &out, &[], &options)?;
    assert_eq!(fs::read_dir(&out)?.count(), 1);
    assert_eq!(fs::read(out.join("file"))?, b"data");
    assert!(zipwiz_formats::editable_format(&archive, &options).is_err());
    Ok(())
}

#[test]
fn zip_backslashes_separate_folders_and_stay_read_only() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("windows.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&archive)?);
    let stored = zip::write::SimpleFileOptions::default();
    writer.start_file(r"dir\file", stored)?;
    writer.write_all(b"data")?;
    writer.finish()?;
    let options = Options::default();
    assert_eq!(list(&archive, &options)?[0].name, "dir/file");
    let out = temp.path().join("out");
    fs::create_dir(&out)?;
    extract(&archive, &out, &["dir".into()], &options)?;
    assert_eq!(fs::read(out.join("dir/file"))?, b"data");
    let error = zipwiz_formats::editable_format(&archive, &options).unwrap_err();
    assert!(format!("{error:#}").contains("backslashes"), "{error:#}");
    Ok(())
}
