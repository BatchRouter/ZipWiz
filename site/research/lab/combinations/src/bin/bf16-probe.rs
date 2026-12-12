use std::borrow::Cow;
use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Instant;

const MAGIC: &[u8; 4] = b"ZB16";
const HEADER_BYTES: usize = 64;
const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
const TIMED_ROUNDS: usize = 7;
const ORDER_SEED: u64 = 0x5C81_2E39_D07A_B4F6;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy)]
#[repr(u8)]
enum Layout {
    Original = 0,
    Shuffled = 1,
    Exponent = 2,
    BytePlanes = 3,
}

impl Layout {
    fn from_byte(tag: u8) -> Result<Self> {
        match tag {
            0 => Ok(Self::Original),
            1 => Ok(Self::Shuffled),
            2 => Ok(Self::Exponent),
            3 => Ok(Self::BytePlanes),
            _ => Err("invalid layout tag".into()),
        }
    }

    fn separate(self) -> bool {
        matches!(self, Self::Exponent | Self::BytePlanes)
    }
}

#[derive(Clone, Copy)]
enum PlaneCodec {
    Store,
    Zstd,
    Smaller,
}

#[derive(Clone, Copy)]
struct Recipe {
    name: &'static str,
    level: i32,
    layout: Layout,
    first: PlaneCodec,
    second: PlaneCodec,
}

impl Recipe {
    const fn new(
        name: &'static str,
        level: i32,
        layout: Layout,
        first: PlaneCodec,
        second: PlaneCodec,
    ) -> Self {
        Self {
            name,
            level,
            layout,
            first,
            second,
        }
    }
}

use Layout::{BytePlanes, Exponent, Original, Shuffled};
use PlaneCodec::{Smaller, Store, Zstd};

const RECIPES: &[Recipe] = &[
    Recipe::new("store", 1, Original, Store, Store),
    Recipe::new("zstd1", 1, Original, Zstd, Store),
    Recipe::new("zstd3", 3, Original, Zstd, Store),
    Recipe::new("shuffle2-zstd1", 1, Shuffled, Zstd, Store),
    Recipe::new("shuffle2-zstd3", 3, Shuffled, Zstd, Store),
    Recipe::new("byte-planes-adaptive1", 1, BytePlanes, Smaller, Smaller),
    Recipe::new("byte-planes-adaptive3", 3, BytePlanes, Smaller, Smaller),
    Recipe::new("exponent-zstd1-residual-store", 1, Exponent, Zstd, Store),
    Recipe::new("exponent-zstd3-residual-store", 3, Exponent, Zstd, Store),
    Recipe::new("exponent-planes-adaptive1", 1, Exponent, Smaller, Smaller),
    Recipe::new("exponent-planes-adaptive3", 3, Exponent, Smaller, Smaller),
];

fn split_words(data: &[u8], exponent: bool) -> Vec<u8> {
    let mut planes = vec![0; data.len()];
    let (first, second) = planes.split_at_mut(data.len() / 2);
    for ((word, a), b) in data.chunks_exact(2).zip(first).zip(second) {
        let lo = word[0];
        let hi = word[1];
        if exponent {
            // BF16 bits 14..7 are the exponent. The residual is sign and fraction.
            *a = (hi << 1) | (lo >> 7);
            *b = (hi & 0x80) | (lo & 0x7f);
        } else {
            *a = lo;
            *b = hi;
        }
    }
    planes
}

fn join_words(first: &[u8], second: &[u8], exponent: bool) -> Vec<u8> {
    let mut result = vec![0; first.len() + second.len()];
    for ((word, &a), &b) in result.chunks_exact_mut(2).zip(first).zip(second) {
        if exponent {
            word[0] = (a << 7) | (b & 0x7f);
            word[1] = (b & 0x80) | (a >> 1);
        } else {
            word[0] = a;
            word[1] = b;
        }
    }
    result
}

fn seal<'a>(
    codec: PlaneCodec,
    data: &'a [u8],
    compressor: &mut zstd::bulk::Compressor<'_>,
) -> Result<(bool, Cow<'a, [u8]>)> {
    if matches!(codec, Store) {
        return Ok((false, Cow::Borrowed(data)));
    }
    let compressed = compressor.compress(data)?;
    if matches!(codec, Smaller) && compressed.len() >= data.len() {
        return Ok((false, Cow::Borrowed(data)));
    }
    Ok((true, Cow::Owned(compressed)))
}

fn encode(
    data: &[u8],
    recipe: Recipe,
    compressor: &mut zstd::bulk::Compressor<'_>,
) -> Result<Vec<u8>> {
    let transformed = match recipe.layout {
        Original => Cow::Borrowed(data),
        layout => Cow::Owned(split_words(data, matches!(layout, Exponent))),
    };
    let (first, second) = if recipe.layout.separate() {
        transformed.split_at(data.len() / 2)
    } else {
        (transformed.as_ref(), &[][..])
    };
    let (first_zstd, first) = seal(recipe.first, first, compressor)?;
    let (second_zstd, second) = seal(recipe.second, second, compressor)?;
    let mut frame = Vec::with_capacity(HEADER_BYTES + first.len() + second.len());
    frame.extend_from_slice(MAGIC);
    frame.push(recipe.layout as u8);
    frame.push(u8::from(first_zstd) | (u8::from(second_zstd) << 1));
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&(data.len() as u64).to_le_bytes());
    frame.extend_from_slice(&(first.len() as u64).to_le_bytes());
    frame.extend_from_slice(&(second.len() as u64).to_le_bytes());
    frame.extend_from_slice(blake3::hash(data).as_bytes());
    frame.extend_from_slice(&first);
    frame.extend_from_slice(&second);
    Ok(frame)
}

fn read_size(bytes: &[u8]) -> Result<usize> {
    Ok(usize::try_from(u64::from_le_bytes(bytes.try_into()?))?)
}

fn unseal<'a>(
    encoded: &'a [u8],
    bytes: usize,
    compressed: bool,
    decompressor: &mut zstd::bulk::Decompressor<'_>,
) -> Result<Cow<'a, [u8]>> {
    let decoded = if compressed {
        Cow::Owned(decompressor.decompress(encoded, bytes)?)
    } else {
        Cow::Borrowed(encoded)
    };
    if decoded.len() != bytes {
        return Err("incorrect decoded plane size".into());
    }
    Ok(decoded)
}

fn decode(frame: &[u8], decompressor: &mut zstd::bulk::Decompressor<'_>) -> Result<Vec<u8>> {
    if frame.len() < HEADER_BYTES || &frame[..4] != MAGIC || frame[5] > 3 {
        return Err("invalid BF16 probe frame".into());
    }
    if frame[6..8] != [0, 0] {
        return Err("nonzero reserved bytes".into());
    }
    let layout = Layout::from_byte(frame[4])?;
    let original_len = read_size(&frame[8..16])?;
    let first_len = read_size(&frame[16..24])?;
    let second_len = read_size(&frame[24..32])?;
    if original_len == 0
        || original_len > MAX_INPUT_BYTES
        || original_len % 2 != 0
        || first_len.checked_add(second_len) != Some(frame.len() - HEADER_BYTES)
        || (!layout.separate() && (second_len != 0 || frame[5] & 2 != 0))
    {
        return Err("invalid BF16 probe lengths".into());
    }
    let (first, second) = frame[HEADER_BYTES..].split_at(first_len);
    let materialized = if layout.separate() {
        let first = unseal(first, original_len / 2, frame[5] & 1 != 0, decompressor)?;
        let second = unseal(second, original_len / 2, frame[5] & 2 != 0, decompressor)?;
        join_words(&first, &second, matches!(layout, Exponent))
    } else {
        let first = unseal(first, original_len, frame[5] & 1 != 0, decompressor)?;
        match layout {
            Original => first.into_owned(),
            _ => {
                let (lo, hi) = first.split_at(original_len / 2);
                join_words(lo, hi, false)
            }
        }
    };
    if blake3::hash(&materialized).as_bytes() != &frame[32..HEADER_BYTES] {
        return Err("BF16 probe checksum mismatch".into());
    }
    Ok(materialized)
}

fn random_word(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let value = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn shuffled_jobs(count: usize, state: &mut u64) -> Vec<usize> {
    let mut jobs: Vec<_> = (0..count).collect();
    for i in (1..jobs.len()).rev() {
        let j = (random_word(state) % (i + 1) as u64) as usize;
        jobs.swap(i, j);
    }
    jobs
}

fn main() -> Result<()> {
    let fixtures: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|name| -> Result<_> {
            let path = PathBuf::from(name);
            let label = path.file_name().ok_or("missing fixture filename")?;
            let label = label.to_str().ok_or("fixture filename is not UTF-8")?;
            if !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
            {
                return Err("fixture filename may only contain alphanumerics, -, _, or .".into());
            }
            let len = fs::metadata(&path)?.len();
            if len == 0 || len > MAX_INPUT_BYTES as u64 || len % 2 != 0 {
                return Err(
                    "fixture must be a nonempty file of at most 32 MiB of BF16 words".into(),
                );
            }
            let data = fs::read(&path)?;
            if data.len() as u64 != len {
                return Err("fixture size changed during read".into());
            }
            Ok((label.to_owned(), data))
        })
        .collect::<Result<_>>()?;
    if fixtures.is_empty() {
        return Err("usage: bf16-probe <attention.bf16> [more .bf16 files]".into());
    }

    let mut compressors = [
        zstd::bulk::Compressor::new(1)?,
        zstd::bulk::Compressor::new(3)?,
    ];
    let mut decoder = zstd::bulk::Decompressor::new()?;
    let mut order_state = ORDER_SEED;
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "fixture,recipe,round,position,input_bytes,frame_bytes,first_payload_bytes,second_payload_bytes,codec_flags,encode_ns,decode_ns"
    )?;
    for round in 0..=TIMED_ROUNDS {
        for (position, job) in shuffled_jobs(fixtures.len() * RECIPES.len(), &mut order_state)
            .into_iter()
            .enumerate()
        {
            let (label, data) = &fixtures[job / RECIPES.len()];
            let recipe = RECIPES[job % RECIPES.len()];
            let compressor = &mut compressors[usize::from(recipe.level == 3)];
            let start = Instant::now();
            let frame = encode(data, recipe, compressor)?;
            let encode_ns = start.elapsed().as_nanos();
            let start = Instant::now();
            let output = decode(&frame, &mut decoder)?;
            let decode_ns = start.elapsed().as_nanos();
            if &output != data {
                return Err(format!("byte mismatch for {label} and {}", recipe.name).into());
            }
            if round > 0 {
                writeln!(
                    out,
                    "{label},{},{round},{position},{},{},{},{},{},{encode_ns},{decode_ns}",
                    recipe.name,
                    data.len(),
                    frame.len(),
                    read_size(&frame[16..24])?,
                    read_size(&frame[24..32])?,
                    frame[5],
                )?;
            }
        }
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bf16_word_round_trips_in_all_frames() -> Result<()> {
        let source: Vec<u8> = (0..=u16::MAX).flat_map(u16::to_le_bytes).collect();
        let mut decompressor = zstd::bulk::Decompressor::new()?;
        for &recipe in RECIPES {
            let mut compressor = zstd::bulk::Compressor::new(recipe.level)?;
            let mut frame = encode(&source, recipe, &mut compressor)?;
            assert_eq!(
                decode(&frame, &mut decompressor)?,
                source,
                "{}",
                recipe.name
            );
            frame[32] ^= 1;
            assert!(decode(&frame, &mut decompressor).is_err());
        }
        Ok(())
    }
}
