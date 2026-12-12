mod integer;

use integer::{RECORD_BYTES, Recipe, take};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

const MAGIC: &[u8; 8] = b"ZWINT\0\x01\0";
const DIGEST_BYTES: usize = 32;
const MAX_SOURCE: usize = 32 * 1024 * 1024;
const MAX_TRANSFORM_RATIO: usize = 2;
const LEVEL: i32 = 16;
const ROUNDS: usize = 3;
const SEED: u64 = 0xD045_F1E3_A960_8012;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn valid_size(size: usize) -> bool {
    size != 0 && size <= MAX_SOURCE && size.is_multiple_of(RECORD_BYTES)
}

fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['\0', '/', '\\'])
}

fn encode(
    name: &str,
    raw: &[u8],
    recipe: Recipe,
    compressor: &mut zstd::bulk::Compressor<'_>,
) -> Result<Vec<u8>> {
    if !valid_name(name) || !valid_size(raw.len()) {
        return Err("invalid filename or input must be whole 16-byte records up to 32 MiB".into());
    }
    let transformed = if recipe == Recipe::Plain {
        Cow::Borrowed(raw)
    } else {
        Cow::Owned(integer::encode(raw, recipe))
    };
    let frame = compressor.compress(&transformed)?;
    let name_len = u16::try_from(name.len())?;
    let mut archive =
        Vec::with_capacity(MAGIC.len() + 11 + name.len() + frame.len() + 2 * DIGEST_BYTES);
    archive.extend_from_slice(MAGIC);
    archive.push(recipe as u8);
    archive.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    archive.extend_from_slice(&(transformed.len() as u32).to_le_bytes());
    archive.extend_from_slice(&name_len.to_le_bytes());
    archive.extend_from_slice(name.as_bytes());
    archive.extend_from_slice(&frame);
    archive.extend_from_slice(&Sha256::digest(raw));
    let wire_digest = Sha256::digest(&archive);
    archive.extend_from_slice(&wire_digest);
    Ok(archive)
}

fn read_u32(input: &mut &[u8]) -> Result<usize> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into()?) as usize)
}

fn decode<'a>(
    archive: &'a [u8],
    decompressor: &mut zstd::bulk::Decompressor<'_>,
) -> Result<(&'a str, Vec<u8>)> {
    if archive.len() < MAGIC.len() + 11 + 2 * DIGEST_BYTES || !archive.starts_with(MAGIC) {
        return Err("invalid integer archive signature or length".into());
    }
    let (body, wire_digest) = archive.split_at(archive.len() - DIGEST_BYTES);
    if &Sha256::digest(body)[..] != wire_digest {
        return Err("encoded checksum mismatch".into());
    }
    let (body, decoded_digest) = body.split_at(body.len() - DIGEST_BYTES);
    let mut body = &body[MAGIC.len()..];
    let recipe = Recipe::from_tag(take(&mut body, 1)?[0])?;
    let raw_len = read_u32(&mut body)?;
    let transformed_len = read_u32(&mut body)?;
    if !valid_size(raw_len)
        || transformed_len == 0
        || transformed_len > raw_len * MAX_TRANSFORM_RATIO
    {
        return Err("invalid size fields".into());
    }
    let name_len = u16::from_le_bytes(take(&mut body, 2)?.try_into()?) as usize;
    let name = std::str::from_utf8(take(&mut body, name_len)?)?;
    if !valid_name(name) {
        return Err("invalid filename".into());
    }
    let transformed = decompressor.decompress(body, transformed_len)?;
    if transformed.len() != transformed_len {
        return Err("unexpected transformed byte length".into());
    }
    let decoded = if recipe == Recipe::Plain {
        transformed
    } else {
        integer::decode(&transformed, raw_len, recipe)?
    };
    if decoded.len() != raw_len || &Sha256::digest(&decoded)[..] != decoded_digest {
        return Err("decoded length or SHA-256 mismatch".into());
    }
    Ok((name, decoded))
}

struct Case {
    id: String,
    name: String,
    data: Vec<u8>,
    digest: String,
}

fn load(id: &OsString, path: &Path) -> Result<Case> {
    let id = id
        .to_str()
        .filter(|text| {
            !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .ok_or("case ID must contain only ASCII alphanumerics or hyphens")?
        .to_owned();
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("expected UTF-8 filename")?;
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || !valid_size(usize::try_from(metadata.len())?) || !valid_name(name) {
        return Err("invalid filename or input must be whole 16-byte records up to 32 MiB".into());
    }
    let data = fs::read(path)?;
    if metadata.len() != data.len() as u64 {
        return Err("fixture size changed during read".into());
    }
    let digest = format!("{:x}", Sha256::digest(&data));
    Ok(Case {
        id,
        name: name.into(),
        data,
        digest,
    })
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

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args == ["--zstd-version"] {
        println!("{}", zstd::zstd_safe::version_string());
        return Ok(());
    }
    let (pairs, leftover) = args.as_chunks::<2>();
    if pairs.is_empty() || !leftover.is_empty() {
        return Err(
            "usage: zipwiz-integer-density <case-id> <fixture> [<case-id> <fixture> ...]".into(),
        );
    }
    let cases: Vec<Case> = pairs
        .iter()
        .map(|[id, path]| load(id, Path::new(path)))
        .collect::<Result<_>>()?;
    let mut compressor = zstd::bulk::Compressor::new(LEVEL)?;
    let mut decompressor = zstd::bulk::Decompressor::new()?;
    let mut state = SEED;
    let mut output = io::BufWriter::new(io::stdout().lock());
    writeln!(
        output,
        "case,method,phase,round,position,input_bytes,input_sha256,archive_bytes,encode_ns,decode_ns,verified"
    )?;
    for round in 0..=ROUNDS {
        let phase = if round == 0 { "warmup" } else { "measured" };
        for (position, job) in shuffled_jobs(cases.len() * Recipe::ALL.len(), &mut state)
            .into_iter()
            .enumerate()
        {
            let fixture = &cases[job / Recipe::ALL.len()];
            let recipe = Recipe::ALL[job % Recipe::ALL.len()];
            let start = Instant::now();
            let archive = encode(&fixture.name, &fixture.data, recipe, &mut compressor)?;
            let encode_ns = start.elapsed().as_nanos();
            let start = Instant::now();
            let (name, restored) = decode(&archive, &mut decompressor)?;
            let decode_ns = start.elapsed().as_nanos();
            if name != fixture.name || restored != fixture.data {
                return Err(format!(
                    "exact restore failed for {} and {}",
                    fixture.id,
                    recipe.name()
                )
                .into());
            }
            writeln!(
                output,
                "{},{},{phase},{round},{},{},{},{},{encode_ns},{decode_ns},1",
                fixture.id,
                recipe.name(),
                position + 1,
                fixture.data.len(),
                fixture.digest,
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
    fn every_envelope_restores_wide_codes_partial_blocks_and_name() -> Result<()> {
        let mut state = SEED;
        let mut raw = (0..513 * RECORD_BYTES)
            .map(|_| random_word(&mut state) as u8)
            .collect::<Vec<_>>();
        raw[426..1300].fill(0xff);
        let mut compressor = zstd::bulk::Compressor::new(1)?;
        let mut decompressor = zstd::bulk::Decompressor::new()?;
        for recipe in Recipe::ALL {
            let mut encoded = encode("data-雪.bin", &raw, recipe, &mut compressor)?;
            let (name, restored) = decode(&encoded, &mut decompressor)?;
            assert_eq!(name, "data-雪.bin");
            assert_eq!(restored, raw);
            let wire = encoded.len() - DIGEST_BYTES;
            encoded[wire - 1] ^= 0x80;
            assert!(decode(&encoded, &mut decompressor).is_err());
            let wire_digest = Sha256::digest(&encoded[..wire]);
            encoded[wire..].copy_from_slice(&wire_digest);
            assert!(decode(&encoded, &mut decompressor).is_err());
        }
        Ok(())
    }
}
