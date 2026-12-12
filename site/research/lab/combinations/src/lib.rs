//! In-memory compression experiments in a common self-contained envelope.
//! The wire tags and limits are specific to this benchmark.

mod codec;
mod config;
mod selector;
mod transform;

pub use config::{Config, configs};

use codec::{Decoder, Encoder, Payload};
use config::{Boundary, CDC_AVG, CDC_MAX, CDC_MIN, Order};
use std::borrow::Cow;
use std::collections::HashMap;
use transform::Transform;

const MAGIC: &[u8; 8] = b"ZWLAB\0\x01\0";
const DIGEST_LEN: usize = blake3::OUT_LEN;
const FEATURE_REFERENCES: u8 = 1;
const MAX_RAW_BYTES: usize = 1 << 30;

/// One regular file and its portable UTF-8 relative path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
}

/// Encode files into a standalone archive. The archive owns all information
/// needed to decode it, with BLAKE3 digests of the wire and the decoded content.
pub fn encode(config: &Config, files: &[Entry]) -> Result<Vec<u8>, String> {
    if config.sampled_selection {
        return encode(&selector::select(files)?, files);
    }
    let mut files: Vec<_> = files.iter().collect();
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    if files.windows(2).any(|pair| pair[0].path == pair[1].path) {
        return Err("duplicate member path".into());
    }
    if config.order == Order::Suffix {
        files.sort_by(|a, b| suffix(&a.path).cmp(suffix(&b.path)));
    }

    let mut wire = Vec::new();
    wire.extend_from_slice(MAGIC);
    wire.push(if config.dedup { FEATURE_REFERENCES } else { 0 });
    write_u32(&mut wire, files.len())?;
    let mut total = 0;
    for file in &files {
        check_path(&file.path)?;
        total = extend_total(total, file.data.len())?;
        write_u32(&mut wire, file.path.len())?;
        wire.extend_from_slice(file.path.as_bytes());
        write_u64(&mut wire, file.data.len());
    }

    let mut content = blake3::Hasher::new();
    content.update(&wire);
    let joined = if config.boundary == Boundary::File {
        Cow::Borrowed([].as_slice())
    } else {
        join_files(&files, total)
    };
    let mut writer = FrameWriter {
        wire,
        content,
        encoder: Encoder::new(config)?,
        seen: config.dedup.then(HashMap::new),
        frame_index: 0,
    };
    match config.boundary {
        Boundary::File => {
            for file in &files {
                writer.write(&file.data)?;
            }
        }
        Boundary::Solid => writer.write(&joined)?,
        Boundary::Fixed(size) => {
            for frame in joined.chunks(size) {
                writer.write(frame)?;
            }
        }
        Boundary::Cdc => {
            let cdc = fastcdc::v2020::FastCDC::new(
                &joined,
                CDC_MIN as u32,
                CDC_AVG as u32,
                CDC_MAX as u32,
            );
            for chunk in cdc {
                writer.write(&joined[chunk.offset..][..chunk.length])?;
            }
        }
    }
    Ok(writer.finish())
}

fn join_files<'a>(files: &[&'a Entry], total: usize) -> Cow<'a, [u8]> {
    match files {
        [] => Cow::Borrowed(&[]),
        [file] => Cow::Borrowed(&file.data),
        _ => {
            let mut raw = Vec::with_capacity(total);
            for file in files {
                raw.extend_from_slice(&file.data);
            }
            Cow::Owned(raw)
        }
    }
}

fn suffix(path: &str) -> &str {
    let basename = path.rsplit('/').next().unwrap_or(path);
    basename.rsplit_once('.').map_or("", |(_, suffix)| suffix)
}

fn check_path(path: &str) -> Result<(), String> {
    if path.contains(['\0', '\\'])
        || path
            .split('/')
            .any(|component| matches!(component, "" | "." | ".."))
    {
        return Err(format!("invalid member path {path:?}"));
    }
    Ok(())
}

fn extend_total(total: usize, add: usize) -> Result<usize, String> {
    total
        .checked_add(add)
        .filter(|&next| next <= MAX_RAW_BYTES)
        .ok_or_else(|| "content exceeds the 1 GiB benchmark limit".into())
}

struct FrameWriter<'a, 'b> {
    wire: Vec<u8>,
    content: blake3::Hasher,
    encoder: Encoder<'a>,
    seen: Option<HashMap<blake3::Hash, Vec<Material<'b>>>>,
    frame_index: u32,
}

struct Material<'a> {
    index: u32,
    raw: &'a [u8],
}

impl<'a> FrameWriter<'_, 'a> {
    fn write(&mut self, raw: &'a [u8]) -> Result<(), String> {
        if raw.is_empty() {
            return Ok(());
        }
        self.content.update(raw);
        let index = self.frame_index;
        self.frame_index = index.checked_add(1).ok_or("too many frames")?;
        if let Some(seen) = &mut self.seen {
            let matches = seen.entry(blake3::hash(raw)).or_default();
            if let Some(material) = matches.iter().find(|candidate| candidate.raw == raw) {
                write_frame(
                    &mut self.wire,
                    Payload::Reference,
                    Transform::Identity,
                    raw.len(),
                    &material.index.to_le_bytes(),
                );
                return Ok(());
            }
            matches.push(Material { index, raw });
        }
        let (codec, transform, payload) = self.encoder.encode(raw)?;
        write_frame(&mut self.wire, codec, transform, raw.len(), &payload);
        Ok(())
    }

    fn finish(mut self) -> Vec<u8> {
        self.wire
            .extend_from_slice(self.content.finalize().as_bytes());
        let digest = blake3::hash(&self.wire);
        self.wire.extend_from_slice(digest.as_bytes());
        self.wire
    }
}

fn write_frame(
    out: &mut Vec<u8>,
    codec: Payload,
    transform: Transform,
    length: usize,
    bytes: &[u8],
) {
    out.extend_from_slice(&[codec as u8, transform as u8]);
    write_u64(out, length);
    write_u64(out, bytes.len());
    out.extend_from_slice(bytes);
}

fn write_u32(out: &mut Vec<u8>, value: usize) -> Result<(), String> {
    let value = u32::try_from(value).map_err(|error| error.to_string())?;
    out.extend_from_slice(&value.to_le_bytes());
    Ok(())
}

fn write_u64(out: &mut Vec<u8>, value: usize) {
    out.extend_from_slice(&(value as u64).to_le_bytes());
}

/// Verify and decode the archive into canonical path-sorted entries.
pub fn decode(archive: &[u8]) -> Result<Vec<Entry>, String> {
    if archive.len() < MAGIC.len() + 1 + 4 + 2 * DIGEST_LEN {
        return Err("truncated archive".into());
    }
    let (checked_wire, wire_digest) = archive.split_at(archive.len() - DIGEST_LEN);
    if blake3::hash(checked_wire).as_bytes() != wire_digest {
        return Err("archive checksum mismatch".into());
    }
    let (body, content_digest) = checked_wire.split_at(checked_wire.len() - DIGEST_LEN);
    let mut reader = Reader(body);
    if reader.take(MAGIC.len())? != MAGIC {
        return Err("unsupported archive signature".into());
    }
    let features = reader.byte()?;
    if features & !FEATURE_REFERENCES != 0 {
        return Err("unknown archive features".into());
    }
    let mut manifest = Manifest::read(&mut reader)?;
    let mut content = blake3::Hasher::new();
    content.update(&body[..body.len() - reader.0.len()]);

    let mut codec_decoder = Decoder::default();
    let mut materials: Option<Vec<Option<Cow<'_, [u8]>>>> =
        (features & FEATURE_REFERENCES != 0).then(Vec::new);
    while !reader.0.is_empty() {
        let codec = Payload::from_tag(reader.byte()?)?;
        let transform = Transform::from_tag(reader.byte()?)?;
        let length = reader.usize64()?;
        if length == 0 || length > manifest.remaining {
            return Err("invalid frame extent".into());
        }
        let encoded_length = reader.usize64()?;
        let payload = reader.take(encoded_length)?;
        let raw = if codec == Payload::Reference {
            if transform != Transform::Identity {
                return Err("invalid transform on a reference".into());
            }
            let target = u32::from_le_bytes(payload.try_into().map_err(|_| "invalid reference")?);
            let raw = materials
                .as_ref()
                .and_then(|frames| frames.get(target as usize))
                .and_then(Option::as_deref)
                .filter(|raw| raw.len() == length)
                .ok_or("invalid backward reference")?;
            content.update(raw);
            manifest.write(raw)?;
            None
        } else {
            let raw = codec_decoder.decode(payload, codec, transform, length)?;
            content.update(&raw);
            manifest.write(&raw)?;
            Some(raw)
        };
        if let Some(materials) = &mut materials {
            materials.push(raw);
        }
    }
    if content.finalize().as_bytes() != content_digest {
        return Err("decoded content checksum mismatch".into());
    }
    manifest.finish()
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let (prefix, rest) = self.0.split_at_checked(length).ok_or("truncated archive")?;
        self.0 = rest;
        Ok(prefix)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn usize32(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()) as usize)
    }

    fn usize64(&mut self) -> Result<usize, String> {
        let length = u64::from_le_bytes(self.take(8)?.try_into().unwrap());
        usize::try_from(length).map_err(|_| "archive length exceeds address space".into())
    }
}

struct Manifest {
    entries: Vec<(Entry, usize)>,
    index: usize,
    remaining: usize,
}

impl Manifest {
    fn read(reader: &mut Reader<'_>) -> Result<Self, String> {
        let count = reader.usize32()?;
        // Each entry requires at least a path length, one byte, and a size.
        if count > reader.0.len() / 13 {
            return Err("invalid manifest count".into());
        }
        let mut entries = Vec::new();
        let mut remaining = 0;
        for _ in 0..count {
            let path_length = reader.usize32()?;
            let path = std::str::from_utf8(reader.take(path_length)?)
                .map_err(|_| "invalid UTF-8 member path")?;
            check_path(path)?;
            let size = reader.usize64()?;
            remaining = extend_total(remaining, size)?;
            entries.push((
                Entry {
                    path: path.into(),
                    data: Vec::new(),
                },
                size,
            ));
        }
        Ok(Self {
            entries,
            index: 0,
            remaining,
        })
    }

    fn write(&mut self, mut raw: &[u8]) -> Result<(), String> {
        self.remaining -= raw.len();
        while !raw.is_empty() {
            let (entry, length) = &mut self.entries[self.index];
            let unwritten = *length - entry.data.len();
            let to_write = unwritten.min(raw.len());
            if to_write != 0 {
                if entry.data.is_empty() {
                    entry
                        .data
                        .try_reserve_exact(*length)
                        .map_err(|error| error.to_string())?;
                }
                entry.data.extend_from_slice(&raw[..to_write]);
                raw = &raw[to_write..];
            }
            if to_write == unwritten {
                self.index += 1;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<Entry>, String> {
        if self.remaining != 0 {
            return Err("file data ends before manifest extents".into());
        }
        let mut files: Vec<_> = self.entries.into_iter().map(|(entry, _)| entry).collect();
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        if files.windows(2).any(|pair| pair[0].path == pair[1].path) {
            return Err("duplicate member path".into());
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn config(id: &str) -> Config {
        configs()
            .into_iter()
            .find(|config| config.id == id)
            .unwrap()
    }

    fn entry(path: &str, data: Vec<u8>) -> Entry {
        Entry {
            path: path.into(),
            data,
        }
    }

    #[test]
    fn every_configuration_restores_file_splits_tails_and_empty_entries() {
        let files = vec![
            entry("nested/雪.a", vec![7; 15]),
            entry("0-empty", vec![]),
            entry("b-empty", vec![]),
            entry(
                "a.rs",
                (0..256 * 1024 + 7).map(|byte| (byte % 251) as u8).collect(),
            ),
            entry("z-empty", vec![]),
        ];
        let mut expected = files.clone();
        expected.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        let all_configs = configs();
        let mut ids = HashSet::new();
        let mut recipes = HashSet::new();
        assert!(all_configs.len() > 50);
        for config in all_configs {
            assert!(ids.insert(config.id.clone()), "duplicate ID {}", config.id);
            assert!(
                recipes.insert((
                    config.order,
                    config.boundary,
                    config.codec,
                    config.transform,
                    config.raw_fallback,
                    config.dedup,
                    config.sampled_selection,
                )),
                "duplicate recipe {}",
                config.id
            );
            let archive = encode(&config, &files).unwrap();
            assert_eq!(decode(&archive).unwrap(), expected, "{}", config.id);
        }
    }

    #[test]
    fn no_files_and_only_empty_files_are_valid() {
        for files in [vec![], vec![entry("empty.txt", vec![])]] {
            let archive = encode(&config("path-solid-zstd3"), &files).unwrap();
            assert_eq!(decode(&archive).unwrap(), files);
        }
    }

    #[test]
    fn dedup_reuses_actual_fixed_chunks() {
        let raw: Vec<u8> = (0..64 * 1024).map(|byte| (byte % 251) as u8).collect();
        let files = vec![entry("a", raw.clone()), entry("b", raw)];
        let fixed = encode(&config("path-64k-store"), &files).unwrap();
        let dedup = encode(&config("path-64k-store-dedup"), &files).unwrap();
        assert_eq!(fixed.len() - dedup.len(), 64 * 1024 - 4);
        assert_eq!(decode(&dedup).unwrap(), files);
    }

    #[test]
    fn cdc_reuses_chunks_of_a_shifted_file() {
        let mut state = 0x1234_5678_u32;
        let raw: Vec<u8> = (0..1024 * 1024)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let mut shifted = b"inserted bytes".to_vec();
        shifted.extend_from_slice(&raw);
        let files = vec![entry("a", raw), entry("b", shifted)];
        let fixed = encode(&config("path-64k-store-dedup"), &files).unwrap();
        let cdc = encode(&config("path-cdc64k-store-dedup"), &files).unwrap();
        assert!(fixed.len() - cdc.len() > 512 * 1024);
        assert_eq!(decode(&cdc).unwrap(), files);
    }

    #[test]
    fn all_single_byte_mutations_and_truncations_are_rejected() {
        let files = vec![entry("a.txt", b"stored payload".to_vec())];
        let mut archive = encode(&config("path-solid-store"), &files).unwrap();
        for byte in 0..archive.len() {
            assert!(decode(&archive[..byte]).is_err());
            archive[byte] ^= 0x01;
            assert!(decode(&archive).is_err(), "accepted mutation at {byte}");
            archive[byte] ^= 0x01;
        }
        let mut extended = archive.clone();
        extended.push(0);
        assert!(decode(&extended).is_err());

        // Check the decoded-content digest independently of the wire digest.
        let length = archive.len();
        archive[length - 2 * DIGEST_LEN - 1] ^= 0x01;
        let wire_digest = blake3::hash(&archive[..length - DIGEST_LEN]);
        archive[length - DIGEST_LEN..].copy_from_slice(wire_digest.as_bytes());
        assert_eq!(
            decode(&archive).unwrap_err(),
            "decoded content checksum mismatch"
        );
    }
}
