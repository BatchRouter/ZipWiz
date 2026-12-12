use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use super::*;

fn fixture(bytes: usize) -> Vec<u8> {
    (0..bytes)
        .map(|index| (index.wrapping_mul(71) ^ (index >> 3) ^ (index >> 11)) as u8)
        .collect()
}

fn names(directory: &Path) -> Vec<PathBuf> {
    let mut list: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    list.sort();
    list
}

fn write_manifest(path: &Path, set: VolumeSet) {
    let manifest_sha256 = hash_bytes(&serde_json::to_vec(&set).unwrap());
    let envelope = VolumeEnvelope {
        manifest: set,
        manifest_sha256,
    };
    fs::write(path, serde_json::to_vec(&envelope).unwrap()).unwrap();
}

fn change_byte(path: &Path, index: usize) {
    let mut contents = fs::read(path).unwrap();
    contents[index] ^= 0xff;
    fs::write(path, contents).unwrap();
}

#[test]
fn joins_good_volumes_and_reconstructs_bad_units_in_two_groups() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive.zwz");
    let manifest = directory.path().join("volumes.json");
    let block_bytes = 132_101;
    let original = fixture(9 * block_bytes + 1_003);
    fs::write(&archive, &original).unwrap();
    split(&archive, &manifest, block_bytes as u64, true).unwrap();
    let set = load_volumes(&manifest).unwrap();
    assert_eq!(set.parts.len(), 10);
    assert_eq!(set.parity.as_ref().unwrap().len(), 2);
    assert_eq!(set.archive.sha256, hash_bytes(&original));

    let complete = directory.path().join("complete.zwz");
    join(&manifest, &complete).unwrap();
    assert_eq!(fs::read(&complete).unwrap(), original);

    let missing = directory.path().join(&set.parts[2].name);
    let corrupt = directory.path().join(&set.parts[9].name);
    fs::remove_file(&missing).unwrap();
    change_byte(&corrupt, 999);
    let corrupted = fs::read(&corrupt).unwrap();
    fs::remove_file(&archive).unwrap();

    let recovered = directory.path().join("recovered.zwz");
    join(&manifest, &recovered).unwrap();
    assert_eq!(fs::read(&recovered).unwrap(), original);
    assert_eq!(fs::read(&corrupt).unwrap(), corrupted);
    assert!(!missing.exists());
}

#[test]
fn joins_without_usable_parity_when_all_data_is_sound() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let original = fixture(2100);
    fs::write(&archive, &original).unwrap();
    split(&archive, &manifest, 1000, true).unwrap();
    let set = load_volumes(&manifest).unwrap();
    let parity = directory.path().join(&set.parity.unwrap()[0].name);
    change_byte(&parity, 7);
    let joined = directory.path().join("joined");
    join(&manifest, &joined).unwrap();
    assert_eq!(fs::read(joined).unwrap(), original);

    fs::remove_file(directory.path().join(&set.parts[0].name)).unwrap();
    let before = names(directory.path());
    let failed = directory.path().join("failed");
    assert!(
        join(&manifest, &failed)
            .unwrap_err()
            .to_string()
            .contains("no verified parity")
    );
    assert_eq!(names(directory.path()), before);
}

#[test]
fn unrecoverable_join_preserves_existing_files_and_cleans_staging() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(510)).unwrap();
    split(&archive, &manifest, 100, true).unwrap();
    let set = load_volumes(&manifest).unwrap();
    fs::remove_file(directory.path().join(&set.parts[0].name)).unwrap();
    fs::remove_file(directory.path().join(&set.parts[1].name)).unwrap();
    let before = names(directory.path());
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("2 missing or damaged units")
    );
    assert_eq!(names(directory.path()), before);

    fs::write(&output, b"preserve").unwrap();
    assert!(join(&manifest, &output).is_err());
    assert!(split(&archive, &manifest, 100, false).is_err());
    assert_eq!(fs::read(output).unwrap(), b"preserve");
    assert_eq!(fs::read(archive).unwrap(), fixture(510));
}

#[test]
fn concurrent_splits_publish_only_one_complete_set() {
    use std::sync::Barrier;

    let directory = tempdir().unwrap();
    let left = directory.path().join("left");
    let right = directory.path().join("right");
    let manifest = directory.path().join("manifest");
    let original = fixture(301_122);
    let mut alternative = original.clone();
    alternative[203_123] ^= 0xff;
    fs::write(&left, &original).unwrap();
    fs::write(&right, &alternative).unwrap();
    let signal = Barrier::new(2);
    let outcomes = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            signal.wait();
            split(&left, &manifest, 65_537, true)
        });
        let second = scope.spawn(|| {
            signal.wait();
            split(&right, &manifest, 65_537, true)
        });
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_ne!(outcomes.0.is_ok(), outcomes.1.is_ok());

    let set = load_volumes(&manifest).unwrap();
    let mut expected = vec![left, right, manifest.clone()];
    expected.extend(
        set.parts
            .iter()
            .chain(set.parity.iter().flatten())
            .map(|part| directory.path().join(&part.name)),
    );
    expected.sort();
    assert_eq!(names(directory.path()), expected);

    let output = directory.path().join("output");
    join(&manifest, &output).unwrap();
    assert_eq!(
        fs::read(output).unwrap(),
        if outcomes.0.is_ok() {
            original
        } else {
            alternative
        }
    );
}

#[test]
fn parity_disabled_joins_all_units_and_rejects_an_erasure() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let original = fixture(701);
    fs::write(&archive, &original).unwrap();
    split(&archive, &manifest, 101, false).unwrap();
    let set = load_volumes(&manifest).unwrap();
    assert!(set.parity.is_none());
    let complete = directory.path().join("complete");
    join(&manifest, &complete).unwrap();
    assert_eq!(fs::read(complete).unwrap(), original);
    fs::remove_file(directory.path().join(&set.parts[1].name)).unwrap();
    let output = directory.path().join("output");
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("no verified parity")
    );
    assert!(!output.exists());
}

#[test]
fn repairs_accessible_corruption_and_truncated_final_block() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let recovery = directory.path().join("recovery");
    let output = directory.path().join("output");
    let block_bytes = 72_431;
    let original = fixture(9 * block_bytes + 497);
    fs::write(&archive, &original).unwrap();
    protect(&archive, &recovery, block_bytes as u64).unwrap();

    change_byte(&archive, 2 * block_bytes + 65_540);
    let file = fs::OpenOptions::new().write(true).open(&archive).unwrap();
    file.set_len((original.len() - 13) as u64).unwrap();
    drop(file);
    let damaged = fs::read(&archive).unwrap();

    repair(&archive, &recovery, &output).unwrap();
    assert_eq!(fs::read(&output).unwrap(), original);
    assert_eq!(fs::read(&archive).unwrap(), damaged);
    assert!(protect(&archive, &recovery, block_bytes as u64).is_err());
    assert!(repair(&archive, &recovery, &archive).is_err());
}

#[test]
fn repair_rejects_bad_parity_or_multiple_bad_blocks() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let recovery = directory.path().join("recovery");
    let output = directory.path().join("output");
    let block_bytes = 2048;
    let original = fixture(3 * block_bytes);
    fs::write(&archive, &original).unwrap();
    protect(&archive, &recovery, block_bytes as u64).unwrap();
    change_byte(&archive, 10);
    change_byte(&archive, block_bytes + 30);
    let before = names(directory.path());
    assert!(
        repair(&archive, &recovery, &output)
            .unwrap_err()
            .to_string()
            .contains("2 missing or damaged units")
    );
    assert_eq!(names(directory.path()), before);

    fs::write(&archive, &original).unwrap();
    change_byte(&archive, 50);
    change_byte(&recovery, RECOVERY_MAGIC.len() + 50);
    assert!(
        repair(&archive, &recovery, &output)
            .unwrap_err()
            .to_string()
            .contains("no verified parity")
    );
    assert_eq!(names(directory.path()), before);
}

#[test]
fn zero_bytes_and_a_single_erasure_round_trip() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let recovery = directory.path().join("recovery");
    let output = directory.path().join("output");
    let joined = directory.path().join("joined");
    fs::write(&archive, []).unwrap();
    split(&archive, &manifest, 100, true).unwrap();
    let empty = load_volumes(&manifest).unwrap();
    assert!(empty.parts.is_empty());
    assert!(empty.parity.unwrap().is_empty());
    join(&manifest, &joined).unwrap();
    protect(&archive, &recovery, 100).unwrap();
    repair(&archive, &recovery, &output).unwrap();
    assert!(fs::read(joined).unwrap().is_empty());
    assert!(fs::read(output).unwrap().is_empty());

    let single_recovery = directory.path().join("single-recovery");
    let single_output = directory.path().join("single-output");
    fs::write(&archive, b"one short block").unwrap();
    protect(&archive, &single_recovery, 100).unwrap();
    fs::write(&archive, []).unwrap();
    repair(&archive, &single_recovery, &single_output).unwrap();
    assert_eq!(fs::read(single_output).unwrap(), b"one short block");
}

#[test]
fn rejects_metadata_changes_and_unsafe_names_before_opening_parts() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(25)).unwrap();
    split(&archive, &manifest, 10, true).unwrap();
    let valid = fs::read(&manifest).unwrap();
    let mut unchecked: serde_json::Value = serde_json::from_slice(&valid).unwrap();
    unchecked["manifest"]["part_bytes"] = serde_json::Value::from(1);
    fs::write(&manifest, serde_json::to_vec(&unchecked).unwrap()).unwrap();
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("manifest SHA-256")
    );

    for name in [
        "../other",
        "x/y",
        "x\\y",
        "file:stream",
        "NUL.bin",
        "LPT5.foo",
        "x.",
        ".",
        "/abs",
        "C:\\file",
    ] {
        fs::write(&manifest, &valid).unwrap();
        let mut set = load_volumes(&manifest).unwrap();
        set.parts[0].name = name.into();
        write_manifest(&manifest, set);
        assert!(
            join(&manifest, &output)
                .unwrap_err()
                .to_string()
                .contains("unsafe volume name"),
            "{name}"
        );
    }

    fs::write(&manifest, &valid).unwrap();
    let mut set = load_volumes(&manifest).unwrap();
    set.parity.as_mut().unwrap()[0].name = set.parts[0].name.to_ascii_uppercase();
    write_manifest(&manifest, set);
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("duplicate volume name")
    );

    fs::write(&manifest, &valid).unwrap();
    let mut set = load_volumes(&manifest).unwrap();
    set.parts[0].name = "manifest".into();
    write_manifest(&manifest, set);
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("refers to the manifest")
    );
    assert!(!output.exists());
}

#[test]
fn rejects_excessive_sizes_and_incorrect_whole_archive_digest() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let recovery = directory.path().join("recovery");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(70_000)).unwrap();
    assert!(split(&archive, &manifest, 1, true).is_err());
    assert!(split(&archive, &manifest, 0, true).is_err());
    assert!(split(&archive, &manifest, MAX_VOLUME_BYTES + 1, true).is_err());
    assert!(protect(&archive, &recovery, MAX_BLOCK_BYTES + 1).is_err());
    assert_eq!(names(directory.path()), std::slice::from_ref(&archive));

    split(&archive, &manifest, 30_000, true).unwrap();
    let valid = fs::read(&manifest).unwrap();
    let mut set = load_volumes(&manifest).unwrap();
    set.parts[0].unit.bytes = u64::MAX;
    write_manifest(&manifest, set);
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("invalid length")
    );

    fs::write(&manifest, &valid).unwrap();
    let mut set = load_volumes(&manifest).unwrap();
    set.archive.sha256 = "0".repeat(64);
    write_manifest(&manifest, set);
    let before = names(directory.path());
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("archive length or SHA-256")
    );
    assert_eq!(names(directory.path()), before);
}

#[test]
fn rejects_recovery_metadata_size_and_checksum_and_appended_input() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let recovery = directory.path().join("recovery");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(500)).unwrap();
    protect(&archive, &recovery, 230).unwrap();
    let valid = fs::read(&recovery).unwrap();
    let footer = valid.len() - FOOTER_BYTES as usize;
    change_byte(&recovery, footer);
    assert!(
        repair(&archive, &recovery, &output)
            .unwrap_err()
            .to_string()
            .contains("manifest SHA-256")
    );

    fs::write(&recovery, valid).unwrap();
    let mut sidecar = fs::OpenOptions::new().write(true).open(&recovery).unwrap();
    sidecar.seek(SeekFrom::Start((footer + 32) as u64)).unwrap();
    sidecar.write_all(&u64::MAX.to_le_bytes()).unwrap();
    drop(sidecar);
    assert!(
        repair(&archive, &recovery, &output)
            .unwrap_err()
            .to_string()
            .contains("metadata length")
    );
    assert!(!output.exists());

    let other = directory.path().join("second-recovery");
    protect(&archive, &other, 230).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&archive)
        .unwrap()
        .write_all(b"!")
        .unwrap();
    assert!(
        repair(&archive, &other, &output)
            .unwrap_err()
            .to_string()
            .contains("longer than its protected length")
    );
}

#[test]
fn rejects_non_regular_volume_inside_the_manifest_directory() {
    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(300)).unwrap();
    split(&archive, &manifest, 100, true).unwrap();
    let set = load_volumes(&manifest).unwrap();
    let selected = directory.path().join(&set.parts[0].name);
    fs::remove_file(&selected).unwrap();
    fs::create_dir(&selected).unwrap();
    let before = names(directory.path());
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("expected a regular file")
    );
    assert_eq!(names(directory.path()), before);
}

#[cfg(unix)]
#[test]
fn rejects_a_volume_symlink_even_when_target_bytes_match() {
    use std::os::unix::fs::symlink;

    let directory = tempdir().unwrap();
    let archive = directory.path().join("archive");
    let manifest = directory.path().join("manifest");
    let output = directory.path().join("output");
    fs::write(&archive, fixture(300)).unwrap();
    split(&archive, &manifest, 100, true).unwrap();
    let set = load_volumes(&manifest).unwrap();
    let selected = directory.path().join(&set.parts[0].name);
    let exact_copy = directory.path().join("other");
    fs::rename(&selected, &exact_copy).unwrap();
    symlink(exact_copy, selected).unwrap();
    assert!(
        join(&manifest, &output)
            .unwrap_err()
            .to_string()
            .contains("expected a regular file")
    );
    assert!(!output.exists());
}
