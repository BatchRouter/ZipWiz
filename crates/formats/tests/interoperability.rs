use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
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
    let sources = [
        file(&payload, "folder/retained file.txt")?,
        file(&alternate, "skip.txt")?,
    ];
    for format in ["zip", "7z", "tar", "tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
        let archive = scratch.path().join(format!("a-{format}.stage"));
        let options = settings(format);
        create(&archive, &sources, &options)?;
        assert_eq!(detect(&archive)?, format);
        assert_eq!(list(&archive, &Options::default())?.len(), 2);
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
        assert_eq!(list(&archive, &Options::default())?[0].size, 2048);
        test(&archive, &Options::default())?;
        let restore = tempfile::tempdir()?;
        extract(&archive, restore.path(), &[], &Options::default())?;
        assert_eq!(fs::read(restore.path().join("original.bin"))?, contents);
    }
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
                &[member.clone()],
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

#[test]
fn builtin_metadata_and_edit_admission() -> Result<()> {
    use filetime::FileTime;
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
    filetime::set_file_mtime(&payload, FileTime::from_system_time(mtime))?;
    filetime::set_file_mtime(&source_dir, FileTime::from_system_time(mtime))?;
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
    zip.set_comment("Retain this comment");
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
