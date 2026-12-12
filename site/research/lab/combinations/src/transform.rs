use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub(crate) enum Transform {
    Identity = 0,
    Shuffle4 = 1,
    Shuffle8 = 2,
    Delta4Shuffle4 = 3,
    Xor8Shuffle8 = 4,
    Delta4 = 5,
    DeltaLag16 = 6,
    DeltaLag16Shuffle4 = 7,
    XorLag16Shuffle4 = 8,
    Shuffle28 = 9,
    SaoShuffle28 = 10,
    SaoByteDeltaShuffle28 = 11,
}

impl Transform {
    pub(crate) fn from_tag(tag: u8) -> Result<Self, String> {
        match tag {
            0 => Ok(Self::Identity),
            1 => Ok(Self::Shuffle4),
            2 => Ok(Self::Shuffle8),
            3 => Ok(Self::Delta4Shuffle4),
            4 => Ok(Self::Xor8Shuffle8),
            5 => Ok(Self::Delta4),
            6 => Ok(Self::DeltaLag16),
            7 => Ok(Self::DeltaLag16Shuffle4),
            8 => Ok(Self::XorLag16Shuffle4),
            9 => Ok(Self::Shuffle28),
            10 => Ok(Self::SaoShuffle28),
            11 => Ok(Self::SaoByteDeltaShuffle28),
            _ => Err("unknown transform tag".into()),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Identity => "plain",
            Self::Shuffle4 => "shuffle4",
            Self::Shuffle8 => "shuffle8",
            Self::Delta4Shuffle4 => "delta4-shuffle4",
            Self::Xor8Shuffle8 => "xor8-shuffle8",
            Self::Delta4 => "delta4",
            Self::DeltaLag16 => "delta4-lag16",
            Self::DeltaLag16Shuffle4 => "delta4-lag16-shuffle4",
            Self::XorLag16Shuffle4 => "xor4-lag16-shuffle4",
            Self::Shuffle28 => "shuffle28",
            Self::SaoShuffle28 => "sao-shuffle28-header28",
            Self::SaoByteDeltaShuffle28 => "sao-bytedelta-shuffle28-header28",
        }
    }

    pub(crate) fn forward(self, input: &[u8]) -> Cow<'_, [u8]> {
        Cow::Owned(match self {
            Self::Identity => return Cow::Borrowed(input),
            Self::Shuffle4 => shuffle::<4, 0, false>(input),
            Self::Shuffle8 => shuffle::<8, 0, false>(input),
            Self::Delta4Shuffle4 => predict::<4, 1, false, true>(input),
            Self::Xor8Shuffle8 => predict::<8, 1, true, true>(input),
            Self::Delta4 => predict::<4, 1, false, false>(input),
            Self::DeltaLag16 => predict::<4, 4, false, false>(input),
            Self::DeltaLag16Shuffle4 => predict::<4, 4, false, true>(input),
            Self::XorLag16Shuffle4 => predict::<4, 4, true, true>(input),
            Self::Shuffle28 => shuffle::<28, 0, false>(input),
            Self::SaoShuffle28 => shuffle::<28, 28, false>(input),
            Self::SaoByteDeltaShuffle28 => shuffle::<28, 28, true>(input),
        })
    }

    pub(crate) fn inverse(self, mut input: Vec<u8>) -> Vec<u8> {
        match self {
            Self::Identity => input,
            Self::Shuffle4 => unshuffle::<4, 0, false>(&input),
            Self::Shuffle8 => unshuffle::<8, 0, false>(&input),
            Self::Delta4Shuffle4 => restore_shuffled::<4, 1, false>(&input),
            Self::Xor8Shuffle8 => restore_shuffled::<8, 1, true>(&input),
            Self::Delta4 => {
                restore_prediction::<4, 1, false>(&mut input);
                input
            }
            Self::DeltaLag16 => {
                restore_prediction::<4, 4, false>(&mut input);
                input
            }
            Self::DeltaLag16Shuffle4 => restore_shuffled::<4, 4, false>(&input),
            Self::XorLag16Shuffle4 => restore_shuffled::<4, 4, true>(&input),
            Self::Shuffle28 => unshuffle::<28, 0, false>(&input),
            Self::SaoShuffle28 => unshuffle::<28, 28, false>(&input),
            Self::SaoByteDeltaShuffle28 => unshuffle::<28, 28, true>(&input),
        }
    }
}

// Header and incomplete records pass through verbatim. Optional byte deltas
// are independent within each plane, initialized to zero per frame.
fn shuffle<const WIDTH: usize, const HEADER: usize, const DELTA: bool>(input: &[u8]) -> Vec<u8> {
    let (header, input) = input.split_at(input.len().min(HEADER));
    let records = input.len() / WIDTH;
    let tail = records * WIDTH;
    let mut result = vec![0; header.len() + input.len()];
    result[..header.len()].copy_from_slice(header);
    let output = &mut result[header.len()..];
    for lane in 0..WIDTH {
        let mut previous = 0;
        for (index, record) in input.chunks_exact(WIDTH).enumerate() {
            let current = record[lane];
            output[lane * records + index] = if DELTA {
                let residual = current.wrapping_sub(previous);
                previous = current;
                residual
            } else {
                current
            };
        }
    }
    output[tail..].copy_from_slice(&input[tail..]);
    result
}

fn unshuffle<const WIDTH: usize, const HEADER: usize, const DELTA: bool>(input: &[u8]) -> Vec<u8> {
    let (header, input) = input.split_at(input.len().min(HEADER));
    let records = input.len() / WIDTH;
    let tail = records * WIDTH;
    let mut result = vec![0; header.len() + input.len()];
    result[..header.len()].copy_from_slice(header);
    let output = &mut result[header.len()..];
    let mut previous = [0_u8; WIDTH];
    for (index, record) in output.chunks_exact_mut(WIDTH).enumerate() {
        for lane in 0..WIDTH {
            let value = input[lane * records + index];
            record[lane] = if DELTA {
                previous[lane] = previous[lane].wrapping_add(value);
                previous[lane]
            } else {
                value
            };
        }
    }
    output[tail..].copy_from_slice(&input[tail..]);
    result
}

fn little_endian<const WIDTH: usize>(word: &[u8]) -> u64 {
    let mut bytes = [0; 8];
    bytes[..WIDTH].copy_from_slice(word);
    u64::from_le_bytes(bytes)
}

// Each lane starts from zero per frame. Width is the word size in bytes and lag
// is in words. Wraparound and leftover bytes are part of the wire semantics.
fn predict<const WIDTH: usize, const LAG: usize, const XOR: bool, const SHUFFLE: bool>(
    input: &[u8],
) -> Vec<u8> {
    let words = input.len() / WIDTH;
    let mut output = vec![0; input.len()];
    let mut previous = [0; LAG];
    for (index, word) in input.chunks_exact(WIDTH).enumerate() {
        let current = little_endian::<WIDTH>(word);
        let prior = &mut previous[index % LAG];
        let residual = if XOR {
            current ^ *prior
        } else {
            current.wrapping_sub(*prior)
        };
        *prior = current;
        let bytes = residual.to_le_bytes();
        if SHUFFLE {
            for lane in 0..WIDTH {
                output[lane * words + index] = bytes[lane];
            }
        } else {
            output[index * WIDTH..][..WIDTH].copy_from_slice(&bytes[..WIDTH]);
        }
    }
    output[words * WIDTH..].copy_from_slice(&input[words * WIDTH..]);
    output
}

fn restore_prediction<const WIDTH: usize, const LAG: usize, const XOR: bool>(input: &mut [u8]) {
    let mut previous = [0; LAG];
    let mask = u64::MAX >> (64 - WIDTH * 8);
    for (index, word) in input.chunks_exact_mut(WIDTH).enumerate() {
        let residual = little_endian::<WIDTH>(word);
        let prior = &mut previous[index % LAG];
        let current = if XOR {
            residual ^ *prior
        } else {
            residual.wrapping_add(*prior) & mask
        };
        *prior = current;
        word.copy_from_slice(&current.to_le_bytes()[..WIDTH]);
    }
}

fn restore_shuffled<const WIDTH: usize, const LAG: usize, const XOR: bool>(
    input: &[u8],
) -> Vec<u8> {
    let mut output = unshuffle::<WIDTH, 0, false>(input);
    restore_prediction::<WIDTH, LAG, XOR>(&mut output);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_preserve_partial_words_and_wrapping() {
        let raw: Vec<u8> = (0_u8..=255).rev().cycle().take(519).collect();
        for tag in 0..=11 {
            let transform = Transform::from_tag(tag).unwrap();
            for length in (0..32).chain(508..=519) {
                let raw = &raw[..length];
                let encoded = transform.forward(raw).into_owned();
                assert_eq!(encoded.len(), raw.len());
                assert_eq!(transform.inverse(encoded), raw, "{transform:?}");
            }
        }
    }

    #[test]
    fn shuffle_without_padding() {
        assert_eq!(
            Transform::Shuffle4.forward(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
            [0, 4, 1, 5, 2, 6, 3, 7, 8].as_slice()
        );
    }

    #[test]
    fn lagged_prediction_differences_stay_in_channel() {
        let words = [u32::MAX, 2, 3, 4, 0, 3, 5, 7];
        let raw: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        let expected = [u32::MAX, 2, 3, 4, 1, 1, 2, 3];
        let expected: Vec<_> = expected.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(Transform::DeltaLag16.forward(&raw), expected.as_slice());
    }
}
