use super::*;
use std::fs::OpenOptions;
use std::io::Cursor;
use std::path::PathBuf;
use tempfile::tempdir;

fn source(root: &Path, path: &str, name: &str, data: &[u8]) -> Source {
    let path = root.join(path);
    fs::write(&path, data).unwrap();
    Source {
        path,
        name: name.into(),
        size: data.len() as u64,
        is_dir: false,
    }
}

fn directory(path: PathBuf, name: &str) -> Source {
    fs::create_dir(&path).unwrap();
    Source {
        path,
        name: name.into(),
        size: 0,
        is_dir: true,
    }
}

#[test]
fn round_trips_files_paths_and_explicit_empty_directories() {
    let root = tempdir().unwrap();
    let data = b"lossless content including NUL \0 and newline \n".repeat(90);
    let sources = [
        source(root.path(), "content-a", "Folder/Å-file.txt", &data),
        directory(root.path().join("physical-dir"), "Folder/Empty directory"),
        source(
            root.path(),
            "content-b",
            "Folder/nested/Duplicate.txt",
            &data,
        ),
        source(root.path(), "content-c", "zero.bin", b""),
    ];
    for preset in [Preset::Quick, Preset::Standard, Preset::Maximum] {
        let options = Options {
            preset,
            ..Options::default()
        };
        let archive = root.path().join(format!("{preset:?}.zwz"));
        create(&archive, &sources, &options).unwrap();
        assert!(!is_encrypted(&archive).unwrap());
        test(&archive, &options).unwrap();
        let names = list(&archive, &options).unwrap();
        assert_eq!(
            names
                .iter()
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>(),
            [
                "Folder/Empty directory",
                "Folder/nested/Duplicate.txt",
                "Folder/Å-file.txt",
                "zero.bin"
            ]
        );
        assert!(names[0].is_dir);
        assert_eq!(names[1].size, data.len() as u64);
        assert_eq!(names[3].size, 0);
        let full = root.path().join(format!("{preset:?}-all"));
        fs::create_dir(&full).unwrap();
        extract(&archive, &full, &[], &options).unwrap();
        assert_eq!(fs::read(full.join("Folder/Å-file.txt")).unwrap(), data);
        assert_eq!(
            fs::read(full.join("Folder/nested/Duplicate.txt")).unwrap(),
            data
        );
        assert!(full.join("Folder/Empty directory").is_dir());
        assert_eq!(fs::metadata(full.join("zero.bin")).unwrap().len(), 0);

        let selected = root.path().join(format!("{preset:?}-selected"));
        fs::create_dir(&selected).unwrap();
        extract(&archive, &selected, &["Folder/nested".into()], &options).unwrap();
        assert_eq!(
            fs::read(selected.join("Folder/nested/Duplicate.txt")).unwrap(),
            data
        );
        assert!(!selected.join("Folder/Å-file.txt").exists());
    }
}

#[test]
fn empty_archive_and_estimates_are_supported() {
    let root = tempdir().unwrap();
    let archive = root.path().join("empty.zwz");
    let options = Options::default();
    create(&archive, &[], &options).unwrap();
    assert!(list(&archive, &options).unwrap().is_empty());
    assert!(sample_size(b"", &options).unwrap() > 0);
    let maximum = Options {
        preset: Preset::Maximum,
        ..Options::default()
    };
    assert!(sample_size(&[3; 4096], &maximum).unwrap() < 1024);
    let too_large = Options {
        level: Some(23),
        ..Options::default()
    };
    assert!(sample_size(b"test", &too_large).is_err());
}

#[test]
fn missing_member_and_nonempty_destination_are_rejected() {
    let root = tempdir().unwrap();
    let options = Options::default();
    let archive = root.path().join("simple.zwz");
    let file = source(root.path(), "input", "child/file.txt", b"data");
    create(&archive, &[file], &options).unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    assert!(extract(&archive, &dest, &["absent".into()], &options).is_err());
    assert!(fs::read_dir(&dest).unwrap().next().is_none());
    fs::write(dest.join("keep"), b"untouched").unwrap();
    assert!(extract(&archive, &dest, &[], &options).is_err());
    assert_eq!(fs::read(dest.join("keep")).unwrap(), b"untouched");
    assert!(create(&archive, &[], &options).is_err());
    assert_eq!(list(&archive, &options).unwrap().len(), 1);
}

#[test]
fn clear_archives_reject_truncation_trailing_bytes_and_bad_digests_before_extraction() {
    let root = tempdir().unwrap();
    for preset in [Preset::Standard, Preset::Maximum] {
        let options = Options {
            preset,
            ..Options::default()
        };
        let archive = root.path().join(format!("{preset:?}.zwz"));
        let file = source(root.path(), "input", "file.txt", &b"content".repeat(700));
        create(&archive, &[file], &options).unwrap();
        let original = fs::read(&archive).unwrap();
        let dest = root.path().join(format!("{preset:?}-dest"));
        fs::create_dir(&dest).unwrap();

        let mut bad_digest = original.clone();
        bad_digest[MAGIC.len() + 1 + 17] ^= 1;
        let mut trailing = original.clone();
        trailing.push(1);
        for bad in [
            original[..original.len() - 3].to_vec(),
            bad_digest,
            trailing,
        ] {
            fs::write(&archive, bad).unwrap();
            assert!(test(&archive, &options).is_err());
            assert!(extract(&archive, &dest, &[], &options).is_err());
            assert!(fs::read_dir(&dest).unwrap().next().is_none());
        }
    }
}

#[test]
fn real_age_passphrase_authenticates_the_payload_and_rejects_wrong_password() {
    let root = tempdir().unwrap();
    let archive = root.path().join("locked.zwz");
    let repeat = root.path().join("locked-again.zwz");
    let source = source(
        root.path(),
        "input",
        "secret.txt",
        b"small private test fixture",
    );
    let options = Options {
        password: Some("example test passphrase".into()),
        ..Options::default()
    };
    create(&archive, std::slice::from_ref(&source), &options).unwrap();
    create(&repeat, &[source], &options).unwrap();
    assert!(is_encrypted(&archive).unwrap());
    let bytes = fs::read(&archive).unwrap();
    assert_ne!(bytes, fs::read(repeat).unwrap());
    assert_eq!(&bytes[9..27], b"age-encryption.org");
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let wrong = Options {
        password: Some("incorrect".into()),
        ..Options::default()
    };
    assert!(extract(&archive, &dest, &[], &wrong).is_err());
    assert!(list(&archive, &Options::default()).is_err());
    assert!(fs::read_dir(&dest).unwrap().next().is_none());
    let mut altered = bytes.clone();
    *altered.last_mut().unwrap() ^= 1;
    fs::write(&archive, altered).unwrap();
    assert!(extract(&archive, &dest, &[], &options).is_err());
    assert!(fs::read_dir(&dest).unwrap().next().is_none());

    // The part after the ZipWiz prefix is an ordinary age passphrase file.
    let decryptor = age::Decryptor::new(Cursor::new(&bytes[9..])).unwrap();
    assert!(decryptor.is_scrypt());
    let identity =
        age::scrypt::Identity::new(SecretString::from("example test passphrase".to_owned()));
    let mut clear = decryptor
        .decrypt(std::iter::once(&identity as &dyn Identity))
        .unwrap();
    assert_eq!(clear.read(&mut [0]).unwrap(), 1);
    fs::write(&archive, bytes).unwrap();
    extract(&archive, &dest, &[], &options).unwrap();
    assert_eq!(
        fs::read(dest.join("secret.txt")).unwrap(),
        b"small private test fixture"
    );
}

#[test]
fn excessive_scrypt_work_reports_the_zipwiz_limit() {
    let root = tempdir().unwrap();
    let archive = root.path().join("over-limit.zwz");
    let declared_factor = SCRYPT_MAX_LOG_N + 1;
    // The limit is checked before authentication. Zero-filled fields make a complete header.
    let header = format!(
        "age-encryption.org/v1\n-> scrypt {} {declared_factor}\n{}\n--- {}\n",
        "A".repeat(22),
        "A".repeat(43),
        "A".repeat(43),
    );
    let mut bytes = MAGIC.to_vec();
    bytes.push(AGE_PASSPHRASE);
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&[0; 16]);
    fs::write(&archive, bytes).unwrap();
    let options = Options {
        password: Some("example test passphrase".into()),
        ..Options::default()
    };
    assert_eq!(
        test(&archive, &options).unwrap_err().to_string(),
        format!(
            "archive requires scrypt work factor {declared_factor}, above the ZipWiz limit of {SCRYPT_MAX_LOG_N}"
        ),
    );
}

#[test]
fn path_traversal_and_conflicts_are_rejected_on_write_and_read() {
    let root = tempdir().unwrap();
    let options = Options::default();
    let archive = root.path().join("unsafe.zwz");
    for name in [
        "../outside",
        "/absolute",
        "folder/../outside",
        "C:/file",
        "folder/NUL.txt",
    ] {
        let candidate = source(root.path(), "input", name, b"");
        assert!(create(&archive, &[candidate], &options).is_err(), "{name}");
        assert!(!archive.exists());
    }
    let same_dir_a = source(root.path(), "input-a", "Mixed/a", b"");
    let same_dir_b = source(root.path(), "input-b", "mixed/b", b"");
    assert!(create(&archive, &[same_dir_a, same_dir_b], &options).is_err());
    let parent = source(root.path(), "input-a", "name", b"");
    let child = source(root.path(), "input-b", "name/nested", b"");
    let other = source(root.path(), "input-c", "name-other", b"");
    assert!(create(&archive, &[parent, child, other], &options).is_err());

    // Forge an internally consistent test payload to exercise decoder name validation.
    let raw = b"\x01\x00\x0a../outside\x00";
    let tag = Encoder::Zstd(1);
    let out = tag
        .write(Vec::new(), Some(raw.len() as u64), |writer| {
            writer.write_all(raw)?;
            Ok(())
        })
        .unwrap();
    let mut file = File::create(&archive).unwrap();
    file.write_all(&MAGIC).unwrap();
    file.write_all(&[0, tag.tag()]).unwrap();
    file.write_all(&(raw.len() as u64).to_le_bytes()).unwrap();
    file.write_all(&(out.len() as u64).to_le_bytes()).unwrap();
    file.write_all(blake3::hash(raw).as_bytes()).unwrap();
    file.write_all(&out).unwrap();
    drop(file);
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    assert!(extract(&archive, &dest, &[], &options).is_err());
    assert!(fs::read_dir(&dest).unwrap().next().is_none());
    assert!(!root.path().join("outside").exists());
}

#[cfg(unix)]
#[test]
fn linked_sources_are_rejected() {
    let root = tempdir().unwrap();
    let mut source = source(root.path(), "input", "file", b"test");
    let alias = root.path().join("link");
    std::os::unix::fs::symlink(&source.path, &alias).unwrap();
    source.path = alias;
    assert!(
        create(
            &root.path().join("native.zwz"),
            &[source],
            &Options::default()
        )
        .is_err()
    );
}

#[test]
fn large_payload_streams_with_the_expected_size() {
    let root = tempdir().unwrap();
    let options = Options::default();
    let archive = root.path().join("big.zwz");
    let mut original = source(root.path(), "large", "large.dat", b"signature");
    original.size = 32 << 20;
    OpenOptions::new()
        .write(true)
        .open(&original.path)
        .unwrap()
        .set_len(original.size)
        .unwrap();
    create(&archive, &[original.clone()], &options).unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    extract(&archive, &dest, &[], &options).unwrap();
    let mut restored = File::open(dest.join("large.dat")).unwrap();
    assert_eq!(restored.metadata().unwrap().len(), original.size);
    let mut bytes = [0; 9];
    restored.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"signature");
    restored.seek(io::SeekFrom::End(-9)).unwrap();
    restored.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0; 9]);
}

#[test]
fn numeric_codec_is_selected_only_for_strong_aligned_samples() {
    let root = tempdir().unwrap();
    let mut bytes = Vec::new();
    for row in 0i32..65_536 {
        for lane in [row, 100_000 + row / 4, -row * 5, row / 40 - 1337] {
            bytes.extend_from_slice(&lane.to_le_bytes());
        }
    }
    let file = source(root.path(), "numeric-input", "nested/readings.bin", &bytes);
    let empty = source(root.path(), "empty-input", "nested/empty.txt", b"");
    for preset in [Preset::Quick, Preset::Standard, Preset::Maximum] {
        let options = Options {
            preset,
            ..Options::default()
        };
        let archive = root.path().join(format!("numeric-{preset:?}.zwz"));
        create(&archive, &[file.clone(), empty.clone()], &options).unwrap();
        let data = fs::read(&archive).unwrap();
        let expected = if preset == Preset::Quick {
            1
        } else {
            numeric::TAG
        };
        assert_eq!(data[MAGIC.len() + 1], expected, "preset {preset:?}");
        let dest = root.path().join(format!("numeric-{preset:?}"));
        fs::create_dir(&dest).unwrap();
        extract(&archive, &dest, &[], &options).unwrap();
        assert_eq!(fs::read(dest.join("nested/readings.bin")).unwrap(), bytes);
        assert!(fs::read(dest.join("nested/empty.txt")).unwrap().is_empty());
    }
    let quick = Options {
        preset: Preset::Quick,
        ..Options::default()
    };
    assert!(
        sample_size(&bytes[..65_536], &Options::default()).unwrap()
            < sample_size(&bytes[..65_536], &quick).unwrap()
    );
}

#[test]
fn metadata_survives_full_restore_and_is_separate_for_deduplicated_files() {
    use std::fs::FileTimes;
    use std::time::{Duration, UNIX_EPOCH};
    let root = tempdir().unwrap();
    let options = Options {
        preset: Preset::Maximum,
        ..Options::default()
    };
    let archive = root.path().join("metadata.zwz");
    let sources = [
        directory(root.path().join("folder"), "root"),
        directory(root.path().join("inner"), "root/child"),
        source(
            root.path(),
            "a",
            "root/child/exec.txt",
            b"identical duplicate",
        ),
        source(root.path(), "b", "root/related.txt", b"identical duplicate"),
    ];
    let stamps = [
        UNIX_EPOCH + Duration::new(1_234_567_890, 123_456_700),
        UNIX_EPOCH + Duration::new(1_234_567_800, 432_100_000),
        UNIX_EPOCH + Duration::new(1_300_100_100, 0),
        UNIX_EPOCH - Duration::new(1, 500_000_000),
    ];
    #[cfg(unix)]
    let modes = [0o751, 0o750, 0o6754, 0o640];
    for (index, (source, stamp)) in sources.iter().zip(stamps).enumerate() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&source.path, fs::Permissions::from_mode(modes[index])).unwrap();
        }
        let _ = index;
        fs::set_times_nofollow(&source.path, FileTimes::new().set_modified(stamp)).unwrap();
    }
    create(&archive, &sources, &options).unwrap();
    let entries = list(&archive, &options).unwrap();
    for (source, seconds) in sources
        .iter()
        .zip([1_234_567_890, 1_234_567_800, 1_300_100_100, -2])
    {
        let entry = entries
            .iter()
            .find(|entry| entry.name == source.name)
            .unwrap();
        assert_eq!(
            entry.modified_unix_seconds,
            Some(seconds),
            "{}",
            source.name
        );
    }
    let destination = root.path().join("out");
    fs::create_dir(&destination).unwrap();
    extract(&archive, &destination, &[], &options).unwrap();
    for (index, (source, stamp)) in sources.iter().zip(stamps).enumerate() {
        let target = destination.join(&source.name);
        let info = fs::metadata(&target).unwrap();
        assert_eq!(info.modified().unwrap(), stamp, "{}", source.name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(info.permissions().mode() & 0o7777, modes[index] & 0o777);
        }
        let _ = index;
        if !source.is_dir {
            assert_eq!(fs::read(target).unwrap(), b"identical duplicate");
        }
    }
}

#[test]
fn classic_table_archives_still_list_and_restore() {
    let root = tempdir().unwrap();
    let archive = root.path().join("classic.zwz");
    let raw = b"\x01\x00\x09hello.txt\x10test";
    let out = Encoder::Zstd(1)
        .write(Vec::new(), Some(raw.len() as u64), |writer| {
            writer.write_all(raw)?;
            Ok(())
        })
        .unwrap();
    let mut file = File::create(&archive).unwrap();
    file.write_all(&MAGIC).unwrap();
    file.write_all(&[0, 1]).unwrap();
    file.write_all(&(raw.len() as u64).to_le_bytes()).unwrap();
    file.write_all(&(out.len() as u64).to_le_bytes()).unwrap();
    file.write_all(blake3::hash(raw).as_bytes()).unwrap();
    file.write_all(&out).unwrap();
    drop(file);
    let options = Options::default();
    let entries = list(&archive, &options).unwrap();
    assert_eq!((&entries[0].name[..], entries[0].size), ("hello.txt", 4));
    assert_eq!(entries[0].modified_unix_seconds, None);
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    extract(&archive, &dest, &[], &options).unwrap();
    assert_eq!(fs::read(dest.join("hello.txt")).unwrap(), b"test");
}

#[test]
fn memory_and_disk_spools_copy_the_same_ranges() {
    let data: Vec<u8> = (0..600_000u32).map(|i| (i % 251) as u8).collect();
    let mut disk = tree::Spool::Disk(SpoolFile::new(None).unwrap());
    let mut memory = tree::Spool::Memory(Cursor::new(Vec::new()));
    disk.write_all(&data).unwrap();
    memory.write_all(&data).unwrap();
    let dir = tempdir().unwrap();
    for (offset, size) in [
        (0u64, 0u64),
        (0, 1),
        (17, 300_000),
        (262_143, 262_146),
        (599_999, 1),
    ] {
        for (name, spool) in [("disk", &disk), ("memory", &memory)] {
            let path = dir.path().join(format!("{name}-{offset}-{size}"));
            let mut out = File::create(&path).unwrap();
            spool
                .copy_range(offset, size, &mut out, &mut vec![0; 4096])
                .unwrap();
            drop(out);
            let start = offset as usize;
            assert_eq!(
                fs::read(&path).unwrap(),
                &data[start..start + size as usize],
                "{name} {offset}+{size}"
            );
        }
    }
    let mut out = File::create(dir.path().join("past-end")).unwrap();
    assert!(
        memory
            .copy_range(599_000, 2_000, &mut out, &mut vec![0; 4096])
            .is_err()
    );
    assert!(
        disk.copy_range(599_000, 2_000, &mut out, &mut vec![0; 4096])
            .is_err()
    );
}

fn codec_tag(archive: &Path) -> u8 {
    fs::read(archive).unwrap()[MAGIC.len() + 1]
}

#[test]
fn maximum_picks_ppmd_for_text_and_lzma2_for_binary() {
    let root = tempdir().unwrap();
    let options = Options {
        preset: Preset::Maximum,
        ..Options::default()
    };
    let text: Vec<u8> = (0..4000)
        .flat_map(|i| {
            format!("fn item_{i}() -> u32 {{ {i} * 7 }} // note {}\n", i % 13).into_bytes()
        })
        .collect();
    let mut state = 0x9e37_79b9_u32;
    let binary: Vec<u8> = (0..200_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    for (name, data, tag) in [("text", &text, PPMD_TAG), ("binary", &binary, 2)] {
        let input = source(root.path(), name, &format!("{name}.dat"), data);
        let archive = root.path().join(format!("{name}.zwz"));
        create(&archive, &[input], &options).unwrap();
        assert_eq!(codec_tag(&archive), tag, "{name}");
        let dest = root.path().join(format!("{name}-out"));
        fs::create_dir(&dest).unwrap();
        extract(&archive, &dest, &[], &options).unwrap();
        assert_eq!(
            &fs::read(dest.join(format!("{name}.dat"))).unwrap(),
            data,
            "{name}"
        );
    }
    // An explicit LZMA2 level keeps Maximum on LZMA2.
    let input = source(root.path(), "text2", "text.dat", &text);
    let archive = root.path().join("level.zwz");
    let leveled = Options {
        level: Some(9),
        ..options.clone()
    };
    create(&archive, &[input], &leveled).unwrap();
    assert_eq!(codec_tag(&archive), 2);
}

#[test]
fn ppmd_archives_with_excessive_model_memory_are_refused() {
    let root = tempdir().unwrap();
    let options = Options {
        preset: Preset::Maximum,
        ..Options::default()
    };
    let input = source(
        root.path(),
        "input",
        "notes.txt",
        &b"a line of notes\n".repeat(2000),
    );
    let archive = root.path().join("notes.zwz");
    create(&archive, &[input], &options).unwrap();
    assert_eq!(codec_tag(&archive), PPMD_TAG);
    let mut bytes = fs::read(&archive).unwrap();
    // Body: tag (1), sizes (8 + 8), BLAKE3 (32), then the PPMd order (1) and memory in MiB (4).
    let memory = MAGIC.len() + 1 + 1 + 8 + 8 + 32 + 1;
    bytes[memory..memory + 4].copy_from_slice(&(MAX_PPMD_MEMORY_MIB + 1).to_le_bytes());
    let tampered = root.path().join("tampered.zwz");
    fs::write(&tampered, &bytes).unwrap();
    let error = list(&tampered, &options).unwrap_err();
    assert!(
        format!("{error:#}").contains("PPMd model memory"),
        "{error:#}"
    );
}

#[test]
fn a_spool_that_leaves_its_folder_keeps_its_bytes_and_position() {
    let near = tempdir().unwrap();
    let mut spool = SpoolFile::new(Some(near.path())).unwrap();
    spool.write_all(b"first second").unwrap();
    spool.seek(io::SeekFrom::Start(6)).unwrap();
    spool.leave().unwrap();
    assert!(spool.leave().is_err());
    spool.write_all(b"SECOND, third").unwrap();
    spool.rewind().unwrap();
    let mut text = String::new();
    spool.read_to_string(&mut text).unwrap();
    assert_eq!(text, "first SECOND, third");
}

#[cfg(target_os = "linux")]
#[test]
fn a_spool_leaves_a_full_disk() {
    let full = || File::options().read(true).write(true).open("/dev/full");
    let mut spool = SpoolFile {
        file: full().unwrap(),
        near: true,
        moved: false,
    };
    spool.write_all(b"kept").unwrap();
    assert!(!spool.near);
    assert_eq!(spool.metadata().unwrap().len(), 4);
    // There is no third place, so the error names the folder that needs room.
    spool.file = full().unwrap();
    let error = spool.write_all(b"lost").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    let folder = std::env::temp_dir();
    assert!(error.to_string().contains(folder.to_str().unwrap()));
}

/// A full network disk can lose bytes that it accepted before.
#[test]
fn a_temporary_copy_that_lost_bytes_is_not_used() {
    let near = tempdir().unwrap();
    let text = b"first second third";
    let digest = blake3::hash(text);
    for lost in [false, true] {
        let mut file = SpoolFile::new(Some(near.path())).unwrap();
        file.write_all(text).unwrap();
        if lost {
            file.seek(io::SeekFrom::Start(6)).unwrap();
            file.write_all(&[0; 6]).unwrap();
        }
        file.leave().unwrap();
        let mut spool = tree::Spool::Disk(file);
        assert!(spool.moved());
        assert_eq!(spool.check(&digest).is_err(), lost);
    }

    let root = tempdir().unwrap();
    let sources =
        ["a", "b", "c"].map(|name| source(root.path(), name, name, name.repeat(100).as_bytes()));
    for lost in [false, true] {
        let mut plan = tree::Plan::build(&sources, true, Some(near.path())).unwrap();
        if lost {
            let file = &mut plan.spool.as_mut().unwrap().file;
            file.seek(io::SeekFrom::Start(150)).unwrap();
            file.write_all(&[0; 10]).unwrap();
        }
        let mut written = Vec::new();
        assert_eq!(plan.write_to(&mut written).is_err(), lost);
        assert!(lost || written.len() as u64 == plan.raw_size);
    }
}
