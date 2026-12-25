//! Verified volume sets and single-parity recovery for exact archive bytes.
//!
//! Files written from a downloaded archive or volume are marked as downloaded too, and
//! each operation returns a note when that did not work.

mod io_support;
mod layout;
#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use zipwiz_model::mark::{Mark, Note};
use zipwiz_model::progress;

use crate::io_support::{
    BUFFER_BYTES, FileRange, PublishedParts, close_staged, ensure_new, finish_hash, hash_stream,
    named_range, open_regular, parent, publish, publish_staged, verify_source_end, xor_at,
};
use crate::layout::{
    FOOTER_BYTES, FOOTER_MAGIC, GROUP_UNITS, MAX_BLOCK_BYTES, MAX_METADATA_BYTES, MAX_VOLUME_BYTES,
    NamedUnit, Protection, RECOVERY_MAGIC, Unit, VERSION, VolumeEnvelope, VolumeSet, hash_bytes,
    length_at, unit_count, validate_protection, validate_volume_set,
};

/// Write a manifest and adjacent regular-file volumes, optionally with XOR parity.
pub fn split(archive: &Path, manifest: &Path, part_bytes: u64, parity: bool) -> Result<Note> {
    ensure_new(manifest)?;
    let mut source = open_regular(archive)?;
    let mark = Mark::read([archive]);
    let initial = source.metadata()?;
    let archive_bytes = initial.len();
    let count = unit_count(archive_bytes, part_bytes, MAX_VOLUME_BYTES)?;
    progress::phase("Creating volumes", archive_bytes);

    let destination = parent(manifest);
    let staging = tempfile::Builder::new()
        .prefix(".zipwiz-stage-")
        .tempdir_in(destination)?;
    let stage_name = staging
        .path()
        .file_name()
        .context("staging directory has no name")?;
    let label: String = manifest
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("archive")
        .chars()
        .filter(|value| value.is_ascii_alphanumeric() || *value == '-')
        .take(32)
        .collect();
    let nonce = hash_bytes(stage_name.as_encoded_bytes());
    let prefix = format!("zw-{label}-{}", &nonce[..16]);

    let mut buffer = vec![0; BUFFER_BYTES];
    let mut whole = Sha256::new();
    let mut parts = Vec::with_capacity(count);
    let mut staged = Vec::with_capacity(count);
    for index in 0..count {
        let mut output = NamedTempFile::new_in(staging.path())?;
        let size = length_at(archive_bytes, part_bytes, index);
        let unit = hash_stream(&mut source, size, &mut buffer, |chunk| {
            whole.update(chunk);
            output.write_all(chunk)?;
            Ok(())
        })
        .with_context(|| format!("write data volume {}", index + 1))?;
        let name = format!("{prefix}.part-{:06}", index + 1);
        parts.push(NamedUnit {
            name: name.clone(),
            unit,
        });
        staged.push((close_staged(output)?, destination.join(name)));
    }
    verify_source_end(&mut source, &initial)?;

    let mut parities = parity.then(Vec::new);
    if let Some(parities) = &mut parities {
        let mut parity_staging = Vec::with_capacity(count.div_ceil(GROUP_UNITS));
        for (group_index, group) in staged.chunks(GROUP_UNITS).enumerate() {
            let begin = group_index * GROUP_UNITS;
            let unit_bytes = parts[begin].unit.bytes;
            let mut ranges: Vec<Option<FileRange>> = group
                .iter()
                .zip(&parts[begin..])
                .map(|((path, _), part)| {
                    Ok(Some(FileRange {
                        file: File::open(path)?,
                        start: 0,
                        bytes: part.unit.bytes,
                    }))
                })
                .collect::<Result<_>>()?;
            let mut output = NamedTempFile::new_in(staging.path())?;
            let unit =
                write_volume_parity(&mut ranges, unit_bytes, output.as_file_mut(), &mut buffer)?;
            let name = format!("{prefix}.parity-{:06}", group_index + 1);
            parities.push(NamedUnit {
                name: name.clone(),
                unit,
            });
            parity_staging.push((close_staged(output)?, destination.join(name)));
        }
        staged.extend(parity_staging);
    }

    let set = VolumeSet {
        version: VERSION,
        archive: Unit {
            bytes: archive_bytes,
            sha256: finish_hash(whole),
        },
        part_bytes,
        parts,
        parity: parities,
    };
    validate_volume_set(&set)?;
    let manifest_sha256 = hash_bytes(&serde_json::to_vec(&set)?);
    let envelope = VolumeEnvelope {
        manifest: set,
        manifest_sha256,
    };
    let mut manifest_file = NamedTempFile::new_in(staging.path())?;
    write_json(&mut manifest_file, &envelope)?;
    let staged_manifest = close_staged(manifest_file)?;
    mark.apply(&staged_manifest)?;
    for (temporary, _) in &staged {
        mark.apply(temporary)?;
    }
    progress::checkpoint()?;

    let mut published = PublishedParts::default();
    for (temporary, path) in staged {
        publish_staged(temporary, &path)?;
        published.push(path);
    }
    publish_staged(staged_manifest, manifest)?;
    published.commit();
    Ok(mark.note())
}

fn write_json(writer: &mut NamedTempFile, value: &impl serde::Serialize) -> Result<()> {
    let json = serde_json::to_vec(value)?;
    ensure!(
        (json.len() as u64) < MAX_METADATA_BYTES,
        "manifest exceeds the metadata size limit"
    );
    writer.write_all(&json)?;
    writer.write_all(b"\n")?;
    Ok(())
}

fn write_volume_parity(
    ranges: &mut [Option<FileRange>],
    bytes: u64,
    output: &mut File,
    scratch: &mut [u8],
) -> Result<Unit> {
    let mut data = vec![0; BUFFER_BYTES];
    let mut hash = Sha256::new();
    let mut offset = 0;
    while offset < bytes {
        let n = (bytes - offset).min(BUFFER_BYTES as u64) as usize;
        let strip = &mut data[..n];
        strip.fill(0);
        xor_at(ranges, offset, strip, scratch)?;
        output.write_all(strip)?;
        progress::checkpoint()?;
        hash.update(&*strip);
        offset += n as u64;
    }
    Ok(Unit {
        bytes,
        sha256: finish_hash(hash),
    })
}

fn load_volumes(manifest: &Path) -> Result<VolumeSet> {
    let mut input = open_regular(manifest)?;
    ensure!(
        input.metadata()?.len() <= MAX_METADATA_BYTES,
        "volume manifest exceeds metadata size limit"
    );
    let mut json = Vec::new();
    (&mut input)
        .take(MAX_METADATA_BYTES + 1)
        .read_to_end(&mut json)?;
    ensure!(
        json.len() as u64 <= MAX_METADATA_BYTES,
        "volume manifest exceeds metadata size limit"
    );
    let envelope: VolumeEnvelope =
        serde_json::from_slice(&json).context("parse volume manifest")?;
    let set = envelope.manifest;
    ensure!(
        hash_bytes(&serde_json::to_vec(&set)?) == envelope.manifest_sha256,
        "volume manifest SHA-256 mismatch"
    );
    validate_volume_set(&set)?;
    if let Some(basename) = manifest.file_name().and_then(|name| name.to_str()) {
        ensure!(
            !set.parts
                .iter()
                .chain(set.parity.iter().flatten())
                .any(|volume| volume.name.eq_ignore_ascii_case(basename)),
            "volume name refers to the manifest"
        );
    }
    Ok(set)
}

/// Join a volume set into a new file and reconstruct a single damaged part per
/// group when its verified parity volume is available.
pub fn join(manifest: &Path, output: &Path) -> Result<Note> {
    ensure_new(output)?;
    let set = load_volumes(manifest)?;
    let directory = parent(manifest);
    let volumes = set.parts.iter().chain(set.parity.iter().flatten());
    let mark = Mark::read(
        volumes
            .map(|volume| directory.join(&volume.name))
            .chain([manifest.to_path_buf()]),
    );
    // Every volume is verified and then copied.
    progress::phase("Joining volumes", set.archive.bytes.saturating_mul(2));
    let mut temp = NamedTempFile::new_in(parent(output))?;
    let mut restore = Restore::new(temp.as_file_mut());
    for (index, group) in set.parts.chunks(GROUP_UNITS).enumerate() {
        let mut ranges = Vec::with_capacity(group.len());
        let mut units = Vec::with_capacity(group.len());
        for volume in group {
            ranges.push(named_range(
                &directory.join(&volume.name),
                &volume.unit,
                &mut restore.scratch,
            )?);
            units.push(&volume.unit);
        }
        restore.group(index + 1, &units, &mut ranges, |scratch| {
            match &set.parity {
                Some(parities) => {
                    let volume = &parities[index];
                    named_range(&directory.join(&volume.name), &volume.unit, scratch)
                }
                None => Ok(None),
            }
        })?;
    }
    restore.finish(&set.archive)?;
    publish(temp, output, &mark)
}

/// Write a recovery record with hashes and one XOR parity block per eight input blocks.
pub fn protect(archive: &Path, recovery: &Path, block_bytes: u64) -> Result<Note> {
    ensure_new(recovery)?;
    let mut source = open_regular(archive)?;
    let mark = Mark::read([archive]);
    let initial = source.metadata()?;
    let archive_bytes = initial.len();
    let count = unit_count(archive_bytes, block_bytes, MAX_BLOCK_BYTES)?;
    progress::phase("Writing recovery data", archive_bytes);
    let mut output = NamedTempFile::new_in(parent(recovery))?;
    output.write_all(RECOVERY_MAGIC)?;

    let mut buffer = vec![0; BUFFER_BYTES];
    let mut parity = vec![0; archive_bytes.min(block_bytes) as usize];
    let mut whole = Sha256::new();
    let mut blocks = Vec::with_capacity(count);
    let mut parities = Vec::with_capacity(count.div_ceil(GROUP_UNITS));
    for begin in (0..count).step_by(GROUP_UNITS) {
        let group_size = length_at(archive_bytes, block_bytes, begin) as usize;
        let parity = &mut parity[..group_size];
        parity.fill(0);
        for index in begin..(begin + GROUP_UNITS).min(count) {
            let size = length_at(archive_bytes, block_bytes, index);
            let mut within = 0;
            let block = hash_stream(&mut source, size, &mut buffer, |chunk| {
                whole.update(chunk);
                let next = within + chunk.len();
                for (encoded_byte, original_byte) in parity[within..next].iter_mut().zip(chunk) {
                    *encoded_byte ^= original_byte;
                }
                within = next;
                Ok(())
            })
            .with_context(|| format!("read protected block {}", index + 1))?;
            blocks.push(block);
        }
        output.write_all(parity)?;
        parities.push(Unit {
            bytes: group_size as u64,
            sha256: hash_bytes(parity),
        });
    }
    verify_source_end(&mut source, &initial)?;

    let meta = Protection {
        version: VERSION,
        archive: Unit {
            bytes: archive_bytes,
            sha256: finish_hash(whole),
        },
        block_bytes,
        blocks,
        parity: parities,
    };
    validate_protection(&meta)?;
    let json = serde_json::to_vec(&meta)?;
    ensure!(
        json.len() as u64 <= MAX_METADATA_BYTES,
        "recovery metadata exceeds size limit"
    );
    output.write_all(&json)?;
    output.write_all(&Sha256::digest(&json))?;
    output.write_all(&(json.len() as u64).to_le_bytes())?;
    output.write_all(FOOTER_MAGIC)?;
    publish(output, recovery, &mark)
}

fn load_protection(file: &mut File) -> Result<Protection> {
    let bytes = file.metadata()?.len();
    ensure!(
        bytes >= RECOVERY_MAGIC.len() as u64 + FOOTER_BYTES,
        "recovery record is too short"
    );
    let mut magic = [0; 8];
    file.read_exact(&mut magic)?;
    ensure!(&magic == RECOVERY_MAGIC, "invalid recovery record magic");
    file.seek(SeekFrom::Start(bytes - FOOTER_BYTES))?;
    let mut footer = [0; FOOTER_BYTES as usize];
    file.read_exact(&mut footer)?;
    ensure!(
        &footer[40..] == FOOTER_MAGIC,
        "invalid recovery footer magic"
    );
    let metadata_bytes = u64::from_le_bytes(footer[32..40].try_into()?);
    ensure!(
        metadata_bytes <= MAX_METADATA_BYTES
            && metadata_bytes <= bytes - FOOTER_BYTES - RECOVERY_MAGIC.len() as u64,
        "invalid recovery metadata length"
    );
    let metadata_start = bytes - FOOTER_BYTES - metadata_bytes;
    file.seek(SeekFrom::Start(metadata_start))?;
    let mut json = vec![0; metadata_bytes as usize];
    file.read_exact(&mut json)?;
    let digest: [u8; 32] = Sha256::digest(&json).into();
    ensure!(digest == footer[..32], "recovery manifest SHA-256 mismatch");
    let meta: Protection = serde_json::from_slice(&json).context("parse recovery manifest")?;
    validate_protection(&meta)?;
    let expected_start =
        RECOVERY_MAGIC.len() as u64 + meta.parity.iter().map(|unit| unit.bytes).sum::<u64>();
    ensure!(
        metadata_start == expected_start,
        "recovery parity payload length mismatch"
    );
    Ok(meta)
}

/// Rebuild a protected archive into a new file using its original block hashes
/// and parity record. Each group can recover a single changed or absent block.
pub fn repair(archive: &Path, recovery: &Path, output: &Path) -> Result<Note> {
    ensure_new(output)?;
    let source = open_regular(archive)?;
    let mut record = open_regular(recovery)?;
    let mark = Mark::read([archive, recovery]);
    let meta = load_protection(&mut record)?;
    let source_bytes = source.metadata()?.len();
    ensure!(
        source_bytes <= meta.archive.bytes,
        "damaged archive is longer than its protected length"
    );

    // Every block is verified and then copied.
    progress::phase("Repairing archive", meta.archive.bytes.saturating_mul(2));
    let mut temp = NamedTempFile::new_in(parent(output))?;
    let mut restore = Restore::new(temp.as_file_mut());
    let mut parity_start = RECOVERY_MAGIC.len() as u64;
    for (group_index, group) in meta.blocks.chunks(GROUP_UNITS).enumerate() {
        let mut ranges = Vec::with_capacity(group.len());
        let mut units = Vec::with_capacity(group.len());
        for (index, unit) in group.iter().enumerate() {
            let start = ((group_index * GROUP_UNITS + index) as u64) * meta.block_bytes;
            let mut range = None;
            if start + unit.bytes <= source_bytes {
                let mut candidate = FileRange {
                    file: source.try_clone()?,
                    start,
                    bytes: unit.bytes,
                };
                if candidate.matches(unit, &mut restore.scratch)? {
                    range = Some(candidate);
                }
            }
            ranges.push(range);
            units.push(unit);
        }
        let parity = &meta.parity[group_index];
        restore.group(group_index + 1, &units, &mut ranges, |scratch| {
            let mut candidate = FileRange {
                file: record.try_clone()?,
                start: parity_start,
                bytes: parity.bytes,
            };
            if candidate.matches(parity, scratch)? {
                Ok(Some(candidate))
            } else {
                Ok(None)
            }
        })?;
        parity_start += parity.bytes;
    }
    restore.finish(&meta.archive)?;
    publish(temp, output, &mark)
}

struct Restore<'a> {
    output: &'a mut File,
    whole: Sha256,
    data: Vec<u8>,
    scratch: Vec<u8>,
}

impl<'a> Restore<'a> {
    fn new(output: &'a mut File) -> Self {
        Self {
            output,
            whole: Sha256::new(),
            data: vec![0; BUFFER_BYTES],
            scratch: vec![0; BUFFER_BYTES],
        }
    }

    fn group(
        &mut self,
        group_number: usize,
        units: &[&Unit],
        ranges: &mut [Option<FileRange>],
        parity: impl FnOnce(&mut [u8]) -> Result<Option<FileRange>>,
    ) -> Result<()> {
        let missing = ranges.iter().filter(|range| range.is_none()).count();
        ensure!(
            missing <= 1,
            "group {group_number} has {missing} missing or damaged units; one parity unit can recover at most one"
        );
        let mut parity = if missing == 1 {
            Some(parity(&mut self.scratch)?.with_context(|| {
                format!("group {group_number} has no verified parity for its damaged unit")
            })?)
        } else {
            None
        };
        for (index, expected) in units.iter().enumerate() {
            if let Some(range) = &mut ranges[index] {
                let actual = range.stream(&mut self.data, |chunk| {
                    self.whole.update(chunk);
                    self.output.write_all(chunk)?;
                    Ok(())
                })?;
                ensure!(
                    actual.sha256 == expected.sha256,
                    "data unit changed during restore"
                );
            } else {
                self.reconstruct(expected, ranges, parity.as_mut().context("missing parity")?)
                    .with_context(|| {
                        format!("reconstruct unit {} in group {group_number}", index + 1)
                    })?;
            }
        }
        Ok(())
    }

    fn reconstruct(
        &mut self,
        expected: &Unit,
        ranges: &mut [Option<FileRange>],
        parity: &mut FileRange,
    ) -> Result<()> {
        let mut offset = 0;
        let mut hash = Sha256::new();
        while offset < expected.bytes {
            let n = (expected.bytes - offset).min(BUFFER_BYTES as u64) as usize;
            let data = &mut self.data[..n];
            parity.read_at(offset, data)?;
            xor_at(ranges, offset, data, &mut self.scratch)?;
            hash.update(&*data);
            self.whole.update(&*data);
            self.output.write_all(data)?;
            progress::advance(n as u64)?;
            offset += n as u64;
        }
        ensure!(
            finish_hash(hash) == expected.sha256,
            "recovered unit SHA-256 mismatch"
        );
        Ok(())
    }

    fn finish(self, expected: &Unit) -> Result<()> {
        ensure!(
            self.output.metadata()?.len() == expected.bytes
                && finish_hash(self.whole) == expected.sha256,
            "restored archive length or SHA-256 mismatch"
        );
        Ok(())
    }
}
