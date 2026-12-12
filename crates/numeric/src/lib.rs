//! Reversible representation for four interleaved little-endian 32-bit values.
//! Each block resets the four predictors. The parent container owns compression,
//! decoded length, integrity and the decision to use this representation.

use anyhow::{Result, bail, ensure};
use std::io::{Cursor, Read, Write};

const RECORD: usize = 16;
const BLOCK: usize = 256 * 1024;
const SAMPLE: usize = 64 * 1024;

fn validate(size: u64) -> Result<()> {
    ensure!(
        size > 0 && size.is_multiple_of(RECORD as u64),
        "expected complete 16-byte records"
    );
    Ok(())
}

fn encode_block(raw: &[u8], packed: &mut Vec<u8>) {
    packed.clear();
    for channel in 0..4 {
        let mut previous = 0u32;
        let start = 4 * channel;
        for record in raw.as_chunks::<RECORD>().0 {
            let value = u32::from_le_bytes(
                record[start..start + 4]
                    .try_into()
                    .expect("complete record"),
            );
            let delta = value.wrapping_sub(previous);
            previous = value;
            let mut code = (delta << 1) ^ (delta >> 31).wrapping_neg();
            while code >= 128 {
                packed.push((code as u8 & 127) | 128);
                code >>= 7;
            }
            packed.push(code as u8);
        }
    }
}

fn next_code(input: &mut &[u8]) -> Result<u32> {
    let mut code = 0u32;
    for shift in [0, 7, 14, 21, 28] {
        let (&byte, tail) = input
            .split_first()
            .ok_or_else(|| anyhow::anyhow!("incomplete numeric value"))?;
        *input = tail;
        ensure!(shift != 28 || byte <= 15, "numeric value exceeds 32 bits");
        code |= u32::from(byte & 127) << shift;
        if byte & 128 == 0 {
            ensure!(shift == 0 || byte != 0, "noncanonical numeric value");
            return Ok(code);
        }
    }
    bail!("unterminated numeric value")
}

fn decode_block(packed: &[u8], raw: &mut [u8]) -> Result<()> {
    let mut input = packed;
    for channel in 0..4 {
        let mut previous = 0u32;
        let start = 4 * channel;
        for record in raw.as_chunks_mut::<RECORD>().0 {
            let code = next_code(&mut input)?;
            let delta = (code >> 1) ^ (code & 1).wrapping_neg();
            previous = previous.wrapping_add(delta);
            record[start..start + 4].copy_from_slice(&previous.to_le_bytes());
        }
    }
    ensure!(input.is_empty(), "extra bytes in numeric block");
    Ok(())
}

/// Store one filtered stream, consuming exactly `original_size` source bytes.
pub fn encode(mut input: impl Read, mut output: impl Write, original_size: u64) -> Result<()> {
    validate(original_size)?;
    let mut remaining = original_size;
    let mut buf = vec![0; remaining.min(BLOCK as u64) as usize];
    let mut packed = Vec::with_capacity(buf.len());
    while remaining > 0 {
        let n = remaining.min(BLOCK as u64) as usize;
        input.read_exact(&mut buf[..n])?;
        encode_block(&buf[..n], &mut packed);
        output.write_all(&(packed.len() as u32).to_le_bytes())?;
        output.write_all(&packed)?;
        remaining -= n as u64;
    }
    Ok(())
}

/// Decode exactly the number of records specified by the enclosing archive.
pub fn decode(mut input: impl Read, mut output: impl Write, original_size: u64) -> Result<()> {
    validate(original_size)?;
    let mut remaining = original_size;
    let mut raw = vec![0; remaining.min(BLOCK as u64) as usize];
    let mut packed = Vec::new();
    while remaining > 0 {
        let n = remaining.min(BLOCK as u64) as usize;
        let mut header = [0; 4];
        input.read_exact(&mut header)?;
        let encoded = u32::from_le_bytes(header) as usize;
        ensure!(
            (n / 4..=5 * (n / 4)).contains(&encoded),
            "invalid numeric block size"
        );
        packed.resize(encoded, 0);
        input.read_exact(&mut packed)?;
        decode_block(&packed, &mut raw[..n])?;
        output.write_all(&raw[..n])?;
        remaining -= n as u64;
    }
    Ok(())
}

/// Try both representations on no more than 64 KiB before selecting the filter.
pub fn should_apply(sample: &[u8]) -> Result<bool> {
    let n = sample.len().min(SAMPLE) / RECORD * RECORD;
    if n < 4096 {
        return Ok(false);
    }
    let sample = &sample[..n];
    let plain = zstd::bulk::compress(sample, 3)?.len();
    let mut filtered = Vec::new();
    encode(Cursor::new(sample), &mut filtered, n as u64)?;
    let candidate = zstd::bulk::compress(&filtered, 3)?.len();
    Ok((candidate + 64) * 100 < plain * 85)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_bit_patterns_block_boundaries_and_exact_consumption() {
        let raw: Vec<u8> = (0..BLOCK + 32)
            .map(|i| (i.wrapping_mul(5731) >> (i % 7)) as u8)
            .collect();
        let mut filtered = Vec::new();
        encode(&raw[..], &mut filtered, raw.len() as u64).unwrap();
        filtered.push(42);
        let mut input = filtered.as_slice();
        let mut restored = Vec::new();
        decode(&mut input, &mut restored, raw.len() as u64).unwrap();
        assert_eq!(restored, raw);
        assert_eq!(input, [42]);
    }

    #[test]
    fn invalid_headers_lengths_and_noncanonical_values_are_rejected() {
        for data in [
            &[0xff; 8][..],
            &[5, 0, 0, 0, 128, 0, 0, 0, 0],
            &[4, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(decode(data, Vec::new(), 16).is_err());
        }
        assert!(encode([0; 17].as_slice(), Vec::new(), 17).is_err());
        assert!(!should_apply(&[0; 16]).unwrap());
    }
}
