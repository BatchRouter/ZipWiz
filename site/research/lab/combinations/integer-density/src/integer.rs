const LANES: usize = 4;
pub(crate) const RECORD_BYTES: usize = LANES * 4;
const BLOCK: usize = 128;
const PATCHED: u8 = 0x80;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Recipe {
    Plain = 0,
    Varint = 1,
    Bits = 2,
    Patched = 3,
    SecondPatched = 4,
}

impl Recipe {
    pub(crate) const ALL: [Self; 5] = [
        Self::Plain,
        Self::Varint,
        Self::Bits,
        Self::Patched,
        Self::SecondPatched,
    ];

    pub(crate) fn from_tag(tag: u8) -> Result<Self> {
        Self::ALL
            .get(usize::from(tag))
            .copied()
            .ok_or_else(|| "invalid integer transform".into())
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain-zstd16",
            Self::Varint => "delta-varint-zstd16",
            Self::Bits => "delta-bitpack128-zstd16",
            Self::Patched => "delta-patched128-zstd16",
            Self::SecondPatched => "delta2-patched128-zstd16",
        }
    }
}

#[derive(Default)]
struct Predictor {
    last_value: u32,
    last_delta: u32,
}

impl Predictor {
    fn encode(&mut self, value: u32, second: bool) -> u32 {
        let delta = value.wrapping_sub(self.last_value);
        let signed = if second {
            delta.wrapping_sub(self.last_delta)
        } else {
            delta
        } as i32;
        self.last_value = value;
        self.last_delta = delta;
        ((signed as u32) << 1) ^ ((signed >> 31) as u32)
    }

    fn decode(&mut self, code: u32, second: bool) -> u32 {
        let signed = (code >> 1) ^ (code & 1).wrapping_neg();
        let delta = if second {
            signed.wrapping_add(self.last_delta)
        } else {
            signed
        };
        let value = self.last_value.wrapping_add(delta);
        self.last_value = value;
        self.last_delta = delta;
        value
    }
}

pub(crate) fn encode(data: &[u8], recipe: Recipe) -> Vec<u8> {
    let (records, _) = data.as_chunks::<RECORD_BYTES>();
    let mut encoded = Vec::new();
    let mut codes = [0; BLOCK];
    for lane in 0..LANES {
        let mut predictor = Predictor::default();
        let offset = lane * 4;
        for block in records.chunks(BLOCK) {
            for (record, code) in block.iter().zip(&mut codes) {
                let bytes = record[offset..offset + 4].try_into().unwrap();
                *code =
                    predictor.encode(u32::from_le_bytes(bytes), recipe == Recipe::SecondPatched);
            }
            let codes = &codes[..block.len()];
            if recipe == Recipe::Varint {
                for &code in codes {
                    write_varint(&mut encoded, code);
                }
            } else {
                encode_block(
                    &mut encoded,
                    codes,
                    matches!(recipe, Recipe::Patched | Recipe::SecondPatched),
                );
            }
        }
    }
    encoded
}

pub(crate) fn decode(mut encoded: &[u8], size: usize, recipe: Recipe) -> Result<Vec<u8>> {
    let mut result = vec![0; size];
    let (records, _) = result.as_chunks_mut::<RECORD_BYTES>();
    let mut codes = [0; BLOCK];
    for lane in 0..LANES {
        let mut predictor = Predictor::default();
        let offset = lane * 4;
        for block in records.chunks_mut(BLOCK) {
            let codes = &mut codes[..block.len()];
            if recipe == Recipe::Varint {
                for code in codes.iter_mut() {
                    *code = read_varint(&mut encoded)?;
                }
            } else {
                decode_block(&mut encoded, codes, recipe != Recipe::Bits)?;
            }
            for (record, &mut code) in block.iter_mut().zip(codes) {
                let value = predictor.decode(code, recipe == Recipe::SecondPatched);
                record[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    if !encoded.is_empty() {
        return Err("unused integer stream bytes".into());
    }
    Ok(result)
}

fn width(code: u32) -> usize {
    (u32::BITS - code.leading_zeros()) as usize
}

fn low_mask(bits: usize) -> u32 {
    ((1_u64 << bits) - 1) as u32
}

fn encode_block(out: &mut Vec<u8>, codes: &[u32], allow_patches: bool) {
    let max = width(codes.iter().copied().max().unwrap_or(0));
    let (bits, patches) = if allow_patches {
        best_width(codes, max)
    } else {
        (max, 0)
    };
    out.push(bits as u8 | if patches > 0 { PATCHED } else { 0 });
    if patches > 0 {
        out.push(patches as u8);
    }
    pack(out, codes, bits);
    if patches > 0 {
        for (index, &code) in codes.iter().enumerate() {
            let high = code >> bits;
            if high != 0 {
                out.push(index as u8);
                write_varint(out, high);
            }
        }
    }
}

// Price the complete representation before the outer compressor. A patch
// stores one position byte plus the high bits as a varint. The low bits are
// already present in the shared packed segment.
fn best_width(codes: &[u32], max: usize) -> (usize, usize) {
    let mut frequencies = [0; 33];
    for &code in codes {
        frequencies[width(code)] += 1;
    }
    let mut best = (max, 0);
    let mut cost = (codes.len() * max).div_ceil(8);
    for bits in 0..max {
        let mut patch_bytes = 1;
        let mut patches = 0;
        for (high_bits, &count) in frequencies[bits + 1..=max].iter().enumerate() {
            patches += count;
            patch_bytes += count * (1 + (high_bits + 1).div_ceil(7));
        }
        let candidate = patch_bytes + (codes.len() * bits).div_ceil(8);
        if candidate < cost {
            cost = candidate;
            best = (bits, patches);
        }
    }
    best
}

fn pack(out: &mut Vec<u8>, codes: &[u32], bits: usize) {
    let mask = low_mask(bits);
    let mut accumulator = 0_u64;
    let mut occupied = 0;
    for &code in codes {
        accumulator |= u64::from(code & mask) << occupied;
        occupied += bits;
        while occupied >= 8 {
            out.push(accumulator as u8);
            accumulator >>= 8;
            occupied -= 8;
        }
    }
    if occupied > 0 {
        out.push(accumulator as u8);
    }
}

fn decode_block(input: &mut &[u8], codes: &mut [u32], allow_patches: bool) -> Result<()> {
    let header = take(input, 1)?[0];
    let bits = usize::from(header & !PATCHED);
    let patched = header & PATCHED != 0;
    if bits > 32 || patched && (!allow_patches || bits == 32) {
        return Err("invalid bitpacking header".into());
    }
    let patches = if patched {
        usize::from(take(input, 1)?[0])
    } else {
        0
    };
    if patches > codes.len() || patched && patches == 0 {
        return Err("invalid bitpacking exception count".into());
    }

    let packed = take(input, (codes.len() * bits).div_ceil(8))?;
    let mask = low_mask(bits);
    let mut source = packed.iter().copied();
    let mut accumulator = 0_u64;
    let mut occupied = 0;
    for code in codes.iter_mut() {
        while occupied < bits {
            accumulator |= u64::from(source.next().unwrap()) << occupied;
            occupied += 8;
        }
        *code = accumulator as u32 & mask;
        accumulator >>= bits;
        occupied -= bits;
    }

    let mut first_available = 0;
    for _ in 0..patches {
        let index = usize::from(take(input, 1)?[0]);
        let high = read_varint(input)?;
        if index < first_available || index >= codes.len() || high == 0 || high > u32::MAX >> bits {
            return Err("invalid patch position or value".into());
        }
        codes[index] |= high << bits;
        first_available = index + 1;
    }
    Ok(())
}

fn write_varint(out: &mut Vec<u8>, mut code: u32) {
    while code >= 128 {
        out.push(code as u8 | 0x80);
        code >>= 7;
    }
    out.push(code as u8);
}

fn read_varint(input: &mut &[u8]) -> Result<u32> {
    let mut code = 0;
    for shift in (0..32).step_by(7) {
        let byte = take(input, 1)?[0];
        if shift == 28 && byte > 15 {
            return Err("overflowing 32-bit varint".into());
        }
        code |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(code);
        }
    }
    Err("unterminated varint".into())
}

pub(crate) fn take<'a>(input: &mut &'a [u8], count: usize) -> Result<&'a [u8]> {
    let (bytes, remaining) = input.split_at_checked(count).ok_or("truncated stream")?;
    *input = remaining;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitpack_patches_preserve_outliers_and_boundaries() -> Result<()> {
        let mut codes = [3; BLOCK];
        codes[0] = 0;
        codes[9] = u32::MAX;
        codes[127] = 1 << 31;
        let mut encoded = Vec::new();
        encode_block(&mut encoded, &codes, true);
        assert_eq!(encoded[0] & PATCHED, PATCHED);
        let mut restored = [0; BLOCK];
        decode_block(&mut encoded.as_slice(), &mut restored, true)?;
        assert_eq!(restored, codes);
        decode_block(&mut encoded.as_slice(), &mut restored, false).unwrap_err();
        Ok(())
    }

    #[test]
    fn predictors_wrap_both_directions() {
        let values = [
            0,
            u32::MAX,
            1,
            i32::MIN as u32,
            i32::MAX as u32,
            0,
            u32::MAX,
        ];
        for second in [false, true] {
            let mut writer = Predictor::default();
            let mut reader = Predictor::default();
            for value in values {
                assert_eq!(reader.decode(writer.encode(value, second), second), value);
            }
        }
    }
}
