//! A 16-lane byte shuffle and ByteDelta control for the Blosc2 experiment.
//! Each block resets the byte predictors. Split mode writes independent Zstd
//! frames for the planes, with raw fallback. Blosc2 uses its native split
//! streams and codec tuning. Its byte-delta and shuffle implementations
//! are independent of these Rust loops.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Instant;

const MAGIC: &[u8; 8] = b"ZLANE\0\x01\0";
const LANES: usize = 16;
const BLOCK: usize = 256 * 1024;
const MAX_SOURCE: usize = 32 * 1024 * 1024;
const DIGEST: usize = blake3::OUT_LEN;
const ZSTD_FLAG: u32 = 1 << 31;
const ROUNDS: usize = 7;
const ORDER_SEED: u64 = 0xC93D_1B37_288A_DA79;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
enum Transform {
    Plain = 0,
    Transpose = 1,
    ByteDelta = 2,
}

use Transform::{ByteDelta, Plain, Transpose};

impl Transform {
    fn from_tag(tag: u8) -> Result<Self> {
        match tag {
            0 => Ok(Plain),
            1 => Ok(Transpose),
            2 => Ok(ByteDelta),
            _ => Err("unknown transform".into()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Plain => "plain",
            Transpose => "transpose16",
            ByteDelta => "transpose16-bytedelta",
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    transform: Transform,
    split: bool,
}

impl Layout {
    fn streams(self) -> usize {
        if self.split { LANES } else { 1 }
    }
}

#[derive(Clone, Copy)]
struct Recipe {
    layout: Layout,
    level: i32,
}

impl Recipe {
    fn name(self) -> String {
        let grouping = if self.layout.split { "split" } else { "joint" };
        format!(
            "{}-{grouping}-zstd{}-raw",
            self.layout.transform.name(),
            self.level
        )
    }
}

fn recipes() -> Vec<Recipe> {
    let mut recipes = Vec::new();
    for level in [3, 8] {
        for (transform, split) in [
            (Plain, false),
            (Transpose, false),
            (Transpose, true),
            (ByteDelta, false),
            (ByteDelta, true),
        ] {
            recipes.push(Recipe {
                layout: Layout { transform, split },
                level,
            });
        }
    }
    recipes
}

fn transpose_block(source: &[u8], output: &mut [u8], delta: bool) {
    let (records, _) = source.as_chunks::<LANES>();
    for (lane, plane) in output.chunks_exact_mut(records.len()).enumerate() {
        let mut previous = 0;
        for (byte, record) in plane.iter_mut().zip(records) {
            let current = record[lane];
            *byte = if delta {
                current.wrapping_sub(previous)
            } else {
                current
            };
            previous = current;
        }
    }
}

fn restore_block(planes: &mut [u8], output: &mut [u8], delta: bool) {
    let (records, _) = output.as_chunks_mut::<LANES>();
    let record_count = records.len();
    if delta {
        for plane in planes.chunks_exact_mut(record_count) {
            let mut previous = 0_u8;
            for byte in plane {
                previous = previous.wrapping_add(*byte);
                *byte = previous;
            }
        }
    }
    for (index, record) in records.iter_mut().enumerate() {
        for (lane, byte) in record.iter_mut().enumerate() {
            *byte = planes[lane * record_count + index];
        }
    }
}

fn valid_size(size: usize) -> bool {
    size > 0 && size <= MAX_SOURCE && size.is_multiple_of(LANES)
}

// Header: magic, total raw length, transform, stream count. Each block contains
// one or 16 streams, with a 32-bit length and a high bit for Zstd on each.
// The decoded extent is determined by the total, block size, and stream count.
// BLAKE3 covers decoded bytes and all preceding encoded bytes separately.
fn encode(
    source: &[u8],
    layout: Layout,
    compressor: &mut zstd::bulk::Compressor<'_>,
) -> Result<Vec<u8>> {
    if !valid_size(source.len()) {
        return Err("input must hold whole 16-byte records and at most 32 MiB".into());
    }
    let mut archive = Vec::new();
    archive.extend_from_slice(MAGIC);
    archive.extend_from_slice(&(source.len() as u32).to_le_bytes());
    archive.extend_from_slice(&[layout.transform as u8, layout.streams() as u8]);
    let mut reordered = if layout.transform == Plain {
        Vec::new()
    } else {
        vec![0; BLOCK.min(source.len())]
    };
    let cap = if layout.split { BLOCK / LANES } else { BLOCK };
    let mut compressed = Vec::with_capacity(zstd::zstd_safe::compress_bound(cap));

    for block in source.chunks(BLOCK) {
        let input = match layout.transform {
            Plain => block,
            transform => {
                let planes = &mut reordered[..block.len()];
                transpose_block(block, planes, transform == ByteDelta);
                planes
            }
        };
        for stream in input.chunks_exact(input.len() / layout.streams()) {
            compressed.clear();
            compressor.compress_to_buffer(stream, &mut compressed)?;
            let (flag, stored) = if compressed.len() < stream.len() {
                (ZSTD_FLAG, compressed.as_slice())
            } else {
                (0, stream)
            };
            archive.extend_from_slice(&(stored.len() as u32 | flag).to_le_bytes());
            archive.extend_from_slice(stored);
        }
    }
    archive.extend_from_slice(blake3::hash(source).as_bytes());
    let digest = blake3::hash(&archive);
    archive.extend_from_slice(digest.as_bytes());
    Ok(archive)
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (field, rest) = input.split_at_checked(len).ok_or("truncated archive")?;
    *input = rest;
    Ok(field)
}

fn read_u32(input: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into()?))
}

fn decode(archive: &[u8], decompressor: &mut zstd::bulk::Decompressor<'_>) -> Result<Vec<u8>> {
    if archive.len() < MAGIC.len() + 6 + 2 * DIGEST || !archive.starts_with(MAGIC) {
        return Err("invalid lane-probe signature or length".into());
    }
    let (framed, wire_digest) = archive.split_at(archive.len() - DIGEST);
    if blake3::hash(framed).as_bytes() != wire_digest {
        return Err("encoded checksum mismatch".into());
    }
    let (framed, decoded_digest) = framed.split_at(framed.len() - DIGEST);
    let mut payload = &framed[MAGIC.len()..];
    let total = read_u32(&mut payload)? as usize;
    if !valid_size(total) {
        return Err("unexpected decoded extent".into());
    }
    let fields = take(&mut payload, 2)?;
    let transform = Transform::from_tag(fields[0])?;
    let streams = usize::from(fields[1]);
    if !(streams == 1 || streams == LANES && transform != Plain) {
        return Err("invalid stream count".into());
    }

    let mut restored = vec![0; total];
    let mut scratch = if transform == Plain {
        Vec::new()
    } else {
        vec![0; BLOCK.min(total)]
    };
    for block in restored.chunks_mut(BLOCK) {
        let stream_size = block.len() / streams;
        let decoded = if transform == Plain {
            &mut *block
        } else {
            &mut scratch[..block.len()]
        };
        for stream in decoded.chunks_exact_mut(stream_size) {
            let tagged = read_u32(&mut payload)?;
            let stored = take(&mut payload, (tagged & !ZSTD_FLAG) as usize)?;
            if tagged & ZSTD_FLAG != 0 {
                if decompressor.decompress_to_buffer(stored, stream)? != stream_size {
                    return Err("unexpected decompressed stream extent".into());
                }
            } else {
                if stored.len() != stream_size {
                    return Err("unexpected raw stream extent".into());
                }
                stream.copy_from_slice(stored);
            }
        }
        if transform != Plain {
            restore_block(&mut scratch[..block.len()], block, transform == ByteDelta);
        }
    }
    if !payload.is_empty() || blake3::hash(&restored).as_bytes() != decoded_digest {
        return Err("unexpected trailing data or decoded checksum mismatch".into());
    }
    Ok(restored)
}

fn random_word(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let value = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn shuffled_jobs(count: usize, state: &mut u64) -> Vec<usize> {
    let mut jobs: Vec<_> = (0..count).collect();
    for index in (1..jobs.len()).rev() {
        let other = (random_word(state) % (index + 1) as u64) as usize;
        jobs.swap(index, other);
    }
    jobs
}

struct Fixture {
    name: String,
    data: Vec<u8>,
    hash: blake3::Hash,
}

fn load_fixture(path: PathBuf) -> Result<Fixture> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            name.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        })
        .ok_or("fixture filename may only contain alphanumerics, -, _, or .")?
        .to_owned();
    let metadata = fs::metadata(&path)?;
    if !metadata.is_file() || !valid_size(usize::try_from(metadata.len())?) {
        return Err("fixture must hold whole 16-byte records and at most 32 MiB".into());
    }
    let data = fs::read(&path)?;
    if metadata.len() != data.len() as u64 {
        return Err("fixture size changed during read".into());
    }
    let hash = blake3::hash(&data);
    Ok(Fixture { name, data, hash })
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let recipes = recipes();
    if args == ["--list-recipes"] {
        for recipe in recipes {
            println!("{}", recipe.name());
        }
        return Ok(());
    }
    if args.is_empty() {
        return Err("usage: lane-probe <file> [file ...] or --list-recipes".into());
    }
    let fixtures: Vec<_> = args
        .into_iter()
        .map(|name| load_fixture(PathBuf::from(name)))
        .collect::<Result<_>>()?;
    let mut compressors = [
        zstd::bulk::Compressor::new(3)?,
        zstd::bulk::Compressor::new(8)?,
    ];
    let mut decompressor = zstd::bulk::Decompressor::new()?;
    let mut state = ORDER_SEED;
    let mut output = io::BufWriter::new(io::stdout().lock());
    writeln!(
        output,
        "phase,round,position,fixture,input_bytes,input_blake3,recipe,zstd_level,block_bytes,streams,archive_bytes,encode_ns,decode_ns,verified"
    )?;
    for round in 0..=ROUNDS {
        let phase = if round == 0 { "warmup" } else { "measured" };
        for (position, job) in shuffled_jobs(fixtures.len() * recipes.len(), &mut state)
            .into_iter()
            .enumerate()
        {
            let fixture = &fixtures[job / recipes.len()];
            let recipe = recipes[job % recipes.len()];
            let compressor = &mut compressors[usize::from(recipe.level == 8)];
            let start = Instant::now();
            let archive = encode(&fixture.data, recipe.layout, compressor)?;
            let encode_ns = start.elapsed().as_nanos();
            let start = Instant::now();
            let restored = decode(&archive, &mut decompressor)?;
            let decode_ns = start.elapsed().as_nanos();
            if restored != fixture.data {
                return Err(
                    format!("byte mismatch for {} and {}", fixture.name, recipe.name()).into(),
                );
            }
            writeln!(
                output,
                "{phase},{round},{position},{},{},{},{},{},{BLOCK},{},{},{encode_ns},{decode_ns},true",
                fixture.name,
                fixture.data.len(),
                fixture.hash,
                recipe.name(),
                recipe.level,
                recipe.layout.streams(),
                archive.len()
            )?;
        }
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_is_bytewise_and_resets_each_plane() {
        let mut input = [0; 2 * LANES];
        input[0] = 255;
        input[1] = 10;
        input[LANES + 1] = 8;
        let mut transformed = [0; 2 * LANES];
        transpose_block(&input, &mut transformed, true);
        assert_eq!(transformed[..4], [255, 1, 10, 254]);
        let mut restored = [0; 2 * LANES];
        restore_block(&mut transformed, &mut restored, true);
        assert_eq!(restored, input);
    }

    #[test]
    fn all_recipes_restore_blocks_and_check_both_digests() -> Result<()> {
        let mut state = ORDER_SEED;
        let mut input = vec![0; BLOCK + 3 * LANES];
        for (index, byte) in input.iter_mut().enumerate() {
            *byte = if index % LANES == 1 {
                random_word(&mut state) as u8
            } else {
                index as u8
            };
        }
        let mut decompressor = zstd::bulk::Decompressor::new()?;
        for recipe in recipes() {
            let mut compressor = zstd::bulk::Compressor::new(recipe.level)?;
            let mut archive = encode(&input, recipe.layout, &mut compressor)?;
            assert_eq!(
                decode(&archive, &mut decompressor)?,
                input,
                "{}",
                recipe.name()
            );
            let wire = archive.len() - DIGEST;
            archive[wire - 1] ^= 0x1;
            assert!(decode(&archive, &mut decompressor).is_err());
            let digest = blake3::hash(&archive[..wire]);
            archive[wire..].copy_from_slice(digest.as_bytes());
            assert!(decode(&archive, &mut decompressor).is_err());
        }
        Ok(())
    }
}
