use super::*;

fn file(path: &Path, contents: &[u8]) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    path.to_owned()
}

#[test]
fn native_create_and_restore_with_conflict_preflight() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let tree = temp.path().join("input");
    file(&tree.join("nested/file"), b"content");
    file(&tree.join("zero"), b"");
    fs::create_dir(tree.join("empty"))?;
    let archive = temp.path().join("new/fixture.zwz");
    let opts = Options::default();
    assert!(
        create(
            &tree.join("nested/inside.zwz"),
            std::slice::from_ref(&tree),
            &opts
        )
        .is_err()
    );
    assert!(!tree.join("nested/inside.zwz").exists());
    create(&archive, std::slice::from_ref(&tree), &opts)?;
    let saved = fs::read(&archive)?;
    assert!(create(&archive, &[tree], &opts).is_err());
    assert_eq!(fs::read(&archive)?, saved);
    test(&archive, &opts)?;

    let out = temp.path().join("restore/subfolder");
    file(&out.join("input/zero"), b"original destination bytes");
    assert!(extract(&archive, &out, &[], &opts).is_err());
    assert!(!out.join("input/nested").exists());
    assert_eq!(
        fs::read(out.join("input/zero"))?,
        b"original destination bytes"
    );

    extract(
        &archive,
        &out,
        &["input/nested".into(), "input/empty".into()],
        &opts,
    )?;
    assert_eq!(fs::read(out.join("input/nested/file"))?, b"content");
    assert!(out.join("input/empty").is_dir());
    assert!(extract(&archive, &out, &["input/not-there".into()], &opts).is_err());
    Ok(())
}

#[test]
fn native_update_and_replace_preserve_path_and_original_on_error() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("archive.zwz");
    let input = temp.path().join("in/sub");
    file(&input.join("café"), b"old");
    file(&input.join("remove"), b"remove");
    let new = file(&temp.path().join("new/sub/extra"), b"new");
    let duplicate = file(&temp.path().join("dup/sub/café"), b"duplicate");
    let opts = Options::default();
    create(&archive, &[input], &opts)?;
    let before = fs::read(&archive)?;
    assert!(update(&archive, &[duplicate.parent().unwrap().into()], &[], &opts).is_err());
    assert_eq!(fs::read(&archive)?, before);

    update(
        &archive,
        &[new.parent().unwrap().into()],
        &["sub/remove".into()],
        &opts,
    )?;
    let replacement = file(&temp.path().join("unrelated-name"), b"replaced");
    replace_member(&archive, "sub/café", &replacement, &opts)?;
    let out = temp.path().join("fresh/restore");
    extract(&archive, &out, &[], &opts)?;
    assert_eq!(fs::read(out.join("sub/café"))?, b"replaced");
    assert_eq!(fs::read(out.join("sub/extra"))?, b"new");
    assert!(!out.join("sub/remove").exists());
    Ok(())
}

#[test]
fn encrypted_edit_requires_password_and_reuses_it() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("archive.zwz");
    let initial = file(&temp.path().join("message"), b"initial");
    let replacement = file(&temp.path().join("replacement"), b"replacement");
    let password = Options {
        password: Some("fixture password".into()),
        ..Options::default()
    };
    create(&archive, &[initial], &password)?;
    let before = fs::read(&archive)?;
    assert!(replace_member(&archive, "message", &replacement, &Options::default()).is_err());
    let incorrect = Options {
        password: Some("incorrect".into()),
        ..Options::default()
    };
    assert!(replace_member(&archive, "message", &replacement, &incorrect).is_err());
    assert_eq!(fs::read(&archive)?, before);
    replace_member(&archive, "message", &replacement, &password)?;
    assert!(zipwiz_native::is_encrypted(&archive)?);
    let out = temp.path().join("out");
    extract(&archive, &out, &[], &password)?;
    assert_eq!(fs::read(out.join("message"))?, b"replacement");
    Ok(())
}

#[test]
fn zip_create_and_rename_dispatch_by_signature() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let input = file(&temp.path().join("input"), b"zip content");
    let archive = temp.path().join("wrong-extension.zwz");
    let zip = Options {
        format: Some("zip".into()),
        ..Options::default()
    };
    create(&archive, &[input], &zip)?;
    assert_eq!(zipwiz_formats::detect(&archive)?, "zip");
    let opts = Options::default();
    assert!(can_edit(&archive, &opts)?);
    rename_member(&archive, "input", "renamed", &opts)?;
    assert_eq!(zipwiz_formats::detect(&archive)?, "zip");
    let out = temp.path().join("out");
    extract(&archive, &out, &[], &opts)?;
    assert_eq!(fs::read(out.join("renamed"))?, b"zip content");
    assert!(!out.join("input").exists());
    assert!(estimate(&[out.join("renamed")], &zip).is_err());
    Ok(())
}

#[test]
fn single_stream_rename_preserves_archive_on_refusal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = file(&temp.path().join("input"), b"content");
    let archive = temp.path().join("input.gz");
    let opts = Options::default();
    create(&archive, &[source], &opts)?;
    let before = fs::read(&archive)?;
    assert!(!can_edit(&archive, &opts)?);
    assert!(rename_member(&archive, "input", "renamed", &opts).is_err());
    assert_eq!(fs::read(&archive)?, before);
    Ok(())
}

#[test]
fn native_rename_checks_subtree_and_portable_conflicts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("folder");
    file(&dir.join("sub/file"), b"contents");
    let other = file(&temp.path().join("other"), b"unrelated");
    let archive = temp.path().join("archive.zwz");
    let opts = Options::default();
    create(&archive, &[dir, other], &opts)?;
    let before = fs::read(&archive)?;
    assert!(rename_member(&archive, "folder", "folder/sub", &opts).is_err());
    assert!(rename_member(&archive, "folder", "OTHER", &opts).is_err());
    assert_eq!(fs::read(&archive)?, before);
    rename_member(&archive, "folder", "renamed", &opts)?;
    let out = temp.path().join("out");
    extract(&archive, &out, &[], &opts)?;
    assert_eq!(fs::read(out.join("renamed/sub/file"))?, b"contents");
    assert_eq!(fs::read(out.join("other"))?, b"unrelated");
    assert!(!out.join("folder").exists());
    Ok(())
}

#[test]
fn native_restore_keeps_existing_directory_mtimes_and_applies_new_metadata() -> Result<()> {
    use std::time::{Duration, UNIX_EPOCH};
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("input");
    let source = file(&root.join("new/file"), b"file contents");
    let old = UNIX_EPOCH + Duration::from_secs(1_600_000_123);
    let archived = UNIX_EPOCH + Duration::from_secs(1_650_000_987);
    publish::set_mtime(&source, archived)?;
    publish::set_mtime(&root.join("new"), archived)?;
    publish::set_mtime(&root, archived)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("new"), fs::Permissions::from_mode(0o500))?;
        fs::set_permissions(&source, fs::Permissions::from_mode(0o640))?;
    }
    let archive = temp.path().join("archive.zwz");
    let opts = Options::default();
    create(&archive, std::slice::from_ref(&root), &opts)?;
    let out = temp.path().join("out");
    fs::create_dir_all(out.join("input"))?;
    publish::set_mtime(&out.join("input"), old)?;
    extract(&archive, &out, &[], &opts)?;
    assert_eq!(fs::metadata(out.join("input"))?.modified()?, old);
    assert_eq!(fs::metadata(out.join("input/new"))?.modified()?, archived);
    assert_eq!(
        fs::metadata(out.join("input/new/file"))?.modified()?,
        archived
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(out.join("input/new"))?.permissions().mode() & 0o777,
            0o500
        );
        assert_eq!(
            fs::metadata(out.join("input/new/file"))?
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
        fs::set_permissions(root.join("new"), fs::Permissions::from_mode(0o700))?;
        fs::set_permissions(out.join("input/new"), fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[test]
fn concurrent_creates_publish_only_one_archive() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let a = file(&temp.path().join("one"), b"one");
    let b = file(&temp.path().join("two"), b"two");
    let archive = temp.path().join("race.zwz");
    let ready = std::sync::Barrier::new(2);
    let opts = Options::default();
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            ready.wait();
            create(&archive, &[a], &opts)
        });
        let b = scope.spawn(|| {
            ready.wait();
            create(&archive, &[b], &opts)
        });
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_ne!(a.is_ok(), b.is_ok());
    let expected = if a.is_ok() { "one" } else { "two" };
    let entries = list(&archive, &opts)?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, expected);
    Ok(())
}

#[test]
fn rejects_aliases_through_implicit_directories_and_unicode() {
    fn file(name: &str) -> Entry {
        Entry {
            name: name.into(),
            size: 1,
            is_dir: false,
            modified_unix_seconds: None,
        }
    }
    assert!(validate_entries(&[file("one/file"), file("ONE/other")]).is_err());
    assert!(validate_entries(&[file("parent"), file("parent/child")]).is_err());
    assert!(validate_entries(&[file("café"), file("cafe\u{301}")]).is_err());
    assert!(validate_entries(&[file("../outside")]).is_err());
}

#[test]
fn portable_case_conflict_in_destination_is_not_overwritten() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("input.zwz");
    let source = file(&temp.path().join("input/File"), b"archive bytes");
    let dest = temp.path().join("existing");
    let existing = file(&dest.join("file"), b"destination bytes");
    let opts = Options::default();
    create(&archive, &[source], &opts)?;
    assert!(extract(&archive, &dest, &[], &opts).is_err());
    assert_eq!(fs::read(existing)?, b"destination bytes");
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn extraction_rejects_link_ancestor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("archive.zwz");
    let outside = temp.path().join("outside");
    fs::create_dir(&outside)?;
    let link = temp.path().join("alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link)?;
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_dir(&outside, &link) {
        if error.raw_os_error() != Some(1314) {
            return Err(error.into());
        }
        // Windows also exposes directory reparse points as junctions.
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path $env:ZIPWIZ_TEST_LINK -Target $env:ZIPWIZ_TEST_OUTSIDE | Out-Null"])
            .env("ZIPWIZ_TEST_LINK", &link).env("ZIPWIZ_TEST_OUTSIDE", &outside).output()?;
        ensure!(
            output.status.success(),
            "could not create fixture junction: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let source = file(&temp.path().join("tree/folder/file"), b"bytes");
    let opts = Options::default();
    let tree = source.parent().unwrap().to_owned();
    create(&archive, &[tree], &opts)?;

    // A link that leads to what the user named is followed.
    extract(&archive, &link.join("sub"), &[], &opts)?;
    assert_eq!(fs::read(outside.join("sub/folder/file"))?, b"bytes");
    extract(&archive, &link, &[], &opts)?;
    assert_eq!(fs::read(outside.join("folder/file"))?, b"bytes");
    let through = link.join("through.zwz");
    create(&through, &[link.join("folder")], &opts)?;
    assert_eq!(list(&through, &opts)?.len(), 2);

    // One found below the destination is refused.
    let dest = temp.path().join("dest");
    fs::create_dir(&dest)?;
    fs::rename(&link, dest.join("folder"))?;
    fs::remove_file(outside.join("folder/file"))?;
    let error = extract(&archive, &dest, &[], &opts).unwrap_err();
    assert!(format!("{error:#}").contains("symbolic link"));
    assert!(!outside.join("file").exists());
    Ok(())
}

#[test]
fn an_existing_destination_holds_its_own_staging_folder() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = fs::canonicalize(temp.path())?;
    let existing = root.join("existing");
    fs::create_dir(&existing)?;
    let stage = extraction_stage(&existing)?;
    assert_eq!(stage.path().parent(), Some(existing.as_path()));
    let stage = extraction_stage(&root.join("new/deeper"))?;
    assert_eq!(stage.path().parent(), Some(root.as_path()));
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn darwin_system_aliases_and_links_above_the_destination_are_followed() -> Result<()> {
    let opts = Options::default();
    for (physical, alias) in [("/private/tmp", "/tmp"), ("/private/var/tmp", "/var/tmp")] {
        let temp = tempfile::tempdir_in(physical)?;
        let root = Path::new(alias).join(temp.path().file_name().unwrap());
        let source = file(&root.join("input"), b"aliased path contents");
        let archive = root.join("fixture.zwz");
        create(&archive, &[source], &opts)?;
        assert_eq!(list(&archive, &opts)?[0].name, "input");

        let dest = root.join("restored");
        extract(&archive, &dest, &[], &opts)?;
        assert_eq!(fs::read(dest.join("input"))?, b"aliased path contents");

        let outside = temp.path().join("outside");
        fs::create_dir(&outside)?;
        let nested_link = root.join("user-link");
        std::os::unix::fs::symlink(&outside, &nested_link)?;
        extract(&archive, &nested_link.join("sub"), &[], &opts)?;
        assert!(outside.join("sub/input").is_file());
    }
    Ok(())
}

#[test]
fn estimate_records_actual_bounded_codec_sample() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = file(&temp.path().join("sample"), &vec![b'x'; 1024 * 1024]);
    let estimate = estimate(&[source], &Options::default())?;
    assert_eq!(estimate.input_bytes, 1024 * 1024);
    assert!(estimate.sample_bytes < estimate.input_bytes);
    assert!(estimate.sample_encoded_bytes > 0);
    assert_ne!(estimate.estimated_bytes, estimate.input_bytes);
    assert!(!estimate.notes.is_empty());
    Ok(())
}
