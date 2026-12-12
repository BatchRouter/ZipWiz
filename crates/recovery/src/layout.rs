use std::collections::HashSet;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(crate) const VERSION: u32 = 1;
pub(crate) const GROUP_UNITS: usize = 8;
pub(crate) const MAX_UNIT_COUNT: u64 = 65_536;
pub(crate) const MAX_VOLUME_BYTES: u64 = 1 << 40;
pub(crate) const MAX_BLOCK_BYTES: u64 = 64 << 20;
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 1 << 50;
pub(crate) const MAX_METADATA_BYTES: u64 = 32 << 20;
pub(crate) const RECOVERY_MAGIC: &[u8; 8] = b"ZWRP\r\n\x1a\n";
pub(crate) const FOOTER_MAGIC: &[u8; 8] = b"ZWRPEND1";
pub(crate) const FOOTER_BYTES: u64 = 48;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Unit {
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NamedUnit {
    pub(crate) name: String,
    pub(crate) unit: Unit,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VolumeSet {
    pub(crate) version: u32,
    pub(crate) archive: Unit,
    pub(crate) part_bytes: u64,
    pub(crate) parts: Vec<NamedUnit>,
    pub(crate) parity: Option<Vec<NamedUnit>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VolumeEnvelope {
    pub(crate) manifest: VolumeSet,
    pub(crate) manifest_sha256: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Protection {
    pub(crate) version: u32,
    pub(crate) archive: Unit,
    pub(crate) block_bytes: u64,
    pub(crate) blocks: Vec<Unit>,
    pub(crate) parity: Vec<Unit>,
}

pub(crate) fn hash_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn unit_count(archive_bytes: u64, unit_bytes: u64, maximum_unit: u64) -> Result<usize> {
    ensure!(
        (1..=maximum_unit).contains(&unit_bytes),
        "unit size must be between 1 and {maximum_unit} bytes"
    );
    ensure!(
        archive_bytes <= MAX_ARCHIVE_BYTES,
        "archive exceeds the {MAX_ARCHIVE_BYTES}-byte format limit"
    );
    let count = archive_bytes.div_ceil(unit_bytes);
    ensure!(
        count <= MAX_UNIT_COUNT,
        "archive requires {count} units, exceeding the {MAX_UNIT_COUNT}-unit format limit"
    );
    Ok(count as usize)
}

pub(crate) fn length_at(archive_bytes: u64, unit_bytes: u64, index: usize) -> u64 {
    (archive_bytes - index as u64 * unit_bytes).min(unit_bytes)
}

fn validate_units<'a>(
    archive: &Unit,
    unit_bytes: u64,
    maximum_unit: u64,
    units: impl ExactSizeIterator<Item = &'a Unit>,
    parity: Option<impl ExactSizeIterator<Item = &'a Unit>>,
) -> Result<()> {
    ensure!(valid_hash(&archive.sha256), "invalid archive SHA-256");
    let count = unit_count(archive.bytes, unit_bytes, maximum_unit)?;
    ensure!(units.len() == count, "incorrect data unit count");
    for (index, unit) in units.enumerate() {
        ensure!(
            unit.bytes == length_at(archive.bytes, unit_bytes, index) && valid_hash(&unit.sha256),
            "invalid length or SHA-256 for data unit {}",
            index + 1
        );
    }
    if let Some(parity) = parity {
        ensure!(
            parity.len() == count.div_ceil(GROUP_UNITS),
            "incorrect parity unit count"
        );
        for (index, unit) in parity.enumerate() {
            ensure!(
                unit.bytes == length_at(archive.bytes, unit_bytes, index * GROUP_UNITS)
                    && valid_hash(&unit.sha256),
                "invalid length or SHA-256 for parity unit {}",
                index + 1
            );
        }
    }
    Ok(())
}

pub(crate) fn validate_volume_set(set: &VolumeSet) -> Result<()> {
    ensure!(
        set.version == VERSION,
        "unsupported volume manifest version"
    );
    validate_units(
        &set.archive,
        set.part_bytes,
        MAX_VOLUME_BYTES,
        set.parts.iter().map(|item| &item.unit),
        set.parity
            .as_ref()
            .map(|items| items.iter().map(|item| &item.unit)),
    )?;
    let mut names = HashSet::new();
    for item in set.parts.iter().chain(set.parity.iter().flatten()) {
        ensure!(safe_name(&item.name), "unsafe volume name {:?}", item.name);
        ensure!(
            names.insert(item.name.to_ascii_lowercase()),
            "duplicate volume name {:?}",
            item.name
        );
    }
    Ok(())
}

pub(crate) fn validate_protection(meta: &Protection) -> Result<()> {
    ensure!(
        meta.version == VERSION,
        "unsupported recovery record version"
    );
    validate_units(
        &meta.archive,
        meta.block_bytes,
        MAX_BLOCK_BYTES,
        meta.blocks.iter(),
        Some(meta.parity.iter()),
    )
}

// A single portable basename. Excluding Windows devices, alternate streams, and
// path separators on every platform keeps moved sets confined to one directory.
fn safe_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 120
        || name.starts_with('.')
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}
