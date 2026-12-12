use std::cmp::Reverse;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

const MAGIC: &[u8] = b"ZWTEXT\x01";
const ONE_BYTE_WORDS: usize = 96;
const DICTIONARY_LIMIT: usize = 2048;
const MAX_WORD_BYTES: usize = 48;
const ESCAPE: u8 = 0xff;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn safe_name(name: &str) -> io::Result<&str> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':', '\0'])
        || name.ends_with(['.', ' '])
    {
        return Err(invalid("Expected a single portable filename"));
    }
    Ok(name)
}

fn ascii_words(bytes: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut end = 0;
    std::iter::from_fn(move || {
        let start = end + bytes[end..].iter().position(u8::is_ascii_alphabetic)?;
        end = start
            + bytes[start..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphabetic())
                .count();
        Some((start, end))
    })
}

fn token_end(bytes: &[u8], end: usize) -> usize {
    end + usize::from(bytes.get(end) == Some(&b' '))
}

fn train_dictionary(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut counts = HashMap::<Vec<u8>, usize>::new();
    for (start, end) in ascii_words(bytes) {
        let token = &bytes[start..token_end(bytes, end)];
        if (3..=MAX_WORD_BYTES).contains(&token.len()) {
            *counts.entry(token.to_ascii_lowercase()).or_default() += 1;
        }
    }
    let mut candidates: Vec<_> = counts
        .into_iter()
        .filter(|(_, count)| *count >= 3)
        .collect();
    candidates.sort_unstable_by(|(left, left_count), (right, right_count)| {
        let savings = |word: &[u8], count: usize| Reverse((word.len() - 2) * count);
        savings(left, *left_count)
            .cmp(&savings(right, *right_count))
            .then_with(|| left.cmp(right))
    });
    candidates.truncate(DICTIONARY_LIMIT);
    candidates.into_iter().map(|(word, _)| word).collect()
}

#[derive(Default)]
struct WordCases {
    count: usize,
    modes: Vec<u8>,
    mixed: Vec<u8>,
}

impl WordCases {
    fn push(&mut self, word: &[u8]) {
        let mode = if word.iter().all(u8::is_ascii_lowercase) {
            0
        } else if word[0].is_ascii_uppercase() && word[1..].iter().all(u8::is_ascii_lowercase) {
            1
        } else if word.iter().all(u8::is_ascii_uppercase) {
            2
        } else {
            for block in word.chunks(8) {
                let mask = block.iter().enumerate().fold(0, |mask, (index, byte)| {
                    mask | (u8::from(byte.is_ascii_uppercase()) << index)
                });
                self.mixed.push(mask);
            }
            3
        };
        if self.count.is_multiple_of(4) {
            self.modes.push(0);
        }
        let position = (self.count % 4) * 2;
        *self.modes.last_mut().unwrap() |= mode << position;
        self.count += 1;
    }

    fn payload(mut self) -> Vec<u8> {
        self.modes.append(&mut self.mixed);
        self.modes
    }
}

fn literal(out: &mut Vec<u8>, bytes: &[u8], tokens: bool) {
    if tokens {
        for &byte in bytes {
            if byte >= 0x80 {
                out.push(ESCAPE);
            }
            out.push(byte);
        }
    } else {
        out.extend_from_slice(bytes);
    }
}

fn emit_token(out: &mut Vec<u8>, index: usize) {
    if index < ONE_BYTE_WORDS {
        out.push(0x80 + index as u8);
    } else {
        let index = index - ONE_BYTE_WORDS;
        out.push(0xe0 + (index / 256) as u8);
        out.push((index % 256) as u8);
    }
}

fn transform(bytes: &[u8], dictionary: &[Vec<u8>]) -> (Vec<u8>, WordCases) {
    let lookup: HashMap<_, _> = dictionary.iter().map(Vec::as_slice).zip(0..).collect();
    let tokens = !lookup.is_empty();
    let mut body = Vec::with_capacity(bytes.len());
    let mut case = WordCases::default();
    let mut previous = 0;
    let mut key = Vec::new();
    for (start, end) in ascii_words(bytes) {
        literal(&mut body, &bytes[previous..start], tokens);
        case.push(&bytes[start..end]);
        let end_with_space = token_end(bytes, end);
        key.clear();
        key.extend(
            bytes[start..end_with_space]
                .iter()
                .map(u8::to_ascii_lowercase),
        );
        if let Some(&index) = lookup.get(key.as_slice()) {
            emit_token(&mut body, index);
            previous = end_with_space;
        } else {
            body.extend_from_slice(&key[..end - start]);
            previous = end;
        }
    }
    literal(&mut body, &bytes[previous..], tokens);
    (body, case)
}

fn expand(body: Vec<u8>, dictionary: &[Vec<u8>], original_len: usize) -> io::Result<Vec<u8>> {
    if dictionary.is_empty() {
        if body.len() != original_len {
            return Err(invalid("Wrong length for literal text"));
        }
        return Ok(body);
    }
    let mut bytes = Vec::new();
    let mut input = body.into_iter();
    while let Some(code) = input.next() {
        match code {
            0x00..=0x7f => bytes.push(code),
            ESCAPE => bytes.push(
                input
                    .next()
                    .ok_or_else(|| invalid("Truncated byte escape"))?,
            ),
            _ => {
                let index = match code {
                    0x80..=0xdf => usize::from(code - 0x80),
                    _ => {
                        let low = input
                            .next()
                            .ok_or_else(|| invalid("Truncated word token"))?;
                        ONE_BYTE_WORDS + usize::from(code - 0xe0) * 256 + usize::from(low)
                    }
                };
                let word = dictionary
                    .get(index)
                    .ok_or_else(|| invalid("Unknown word token"))?;
                bytes.extend_from_slice(word);
            }
        }
        if bytes.len() > original_len {
            return Err(invalid("Expanded text exceeds the declared length"));
        }
    }
    if bytes.len() != original_len {
        return Err(invalid("Wrong length for expanded text"));
    }
    Ok(bytes)
}

fn restore_case(bytes: &mut [u8], word_count: usize, payload: &[u8]) -> io::Result<()> {
    let (modes, mut mixed) = payload
        .split_at_checked(word_count.div_ceil(4))
        .ok_or_else(|| invalid("Truncated case modes"))?;
    let mut position = 0;
    let mut count = 0;
    while position < bytes.len() {
        let token = &bytes[position..];
        let Some((start, end)) = ascii_words(token).next() else {
            break;
        };
        let word = &mut bytes[position + start..position + end];
        if count == word_count || word.iter().any(u8::is_ascii_uppercase) {
            return Err(invalid("Unexpected normalized word"));
        }
        match (modes[count / 4] >> ((count % 4) * 2)) & 3 {
            0 => {}
            1 => word[0].make_ascii_uppercase(),
            2 => word.make_ascii_uppercase(),
            3 => {
                let (mask, remaining) = mixed
                    .split_at_checked(word.len().div_ceil(8))
                    .ok_or_else(|| invalid("Truncated mixed-case mask"))?;
                for (index, byte) in word.iter_mut().enumerate() {
                    if mask[index / 8] >> (index % 8) & 1 != 0 {
                        byte.make_ascii_uppercase();
                    }
                }
                mixed = remaining;
            }
            _ => unreachable!(),
        }
        position += end;
        count += 1;
    }
    if count != word_count || !mixed.is_empty() {
        return Err(invalid("Unexpected end of case stream"));
    }
    Ok(())
}

struct Metadata<'a> {
    name: &'a str,
    original_len: usize,
    word_count: usize,
    dictionary: Vec<Vec<u8>>,
}

impl Metadata<'_> {
    fn serialize(&self) -> io::Result<Vec<u8>> {
        let name_len = u16::try_from(self.name.len()).map_err(|_| invalid("Filename too long"))?;
        let mut header = MAGIC.to_vec();
        header.extend_from_slice(&name_len.to_le_bytes());
        header.extend_from_slice(self.name.as_bytes());
        header.extend_from_slice(&(self.original_len as u64).to_le_bytes());
        header.extend_from_slice(&(self.word_count as u64).to_le_bytes());
        header.extend_from_slice(&(self.dictionary.len() as u16).to_le_bytes());
        for entry in &self.dictionary {
            header.push(entry.len() as u8);
            header.extend_from_slice(entry);
        }
        Ok(header)
    }
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> io::Result<&'a [u8]> {
    let (result, remainder) = input
        .split_at_checked(length)
        .ok_or_else(|| invalid("Truncated text metadata"))?;
    *input = remainder;
    Ok(result)
}

fn int16(input: &mut &[u8]) -> io::Result<usize> {
    Ok(usize::from(u16::from_le_bytes(
        take(input, 2)?.try_into().unwrap(),
    )))
}

fn int64(input: &mut &[u8]) -> io::Result<usize> {
    usize::try_from(u64::from_le_bytes(take(input, 8)?.try_into().unwrap()))
        .map_err(|_| invalid("Text field too large for this platform"))
}

fn parse_metadata(mut input: &[u8]) -> io::Result<Metadata<'_>> {
    if take(&mut input, MAGIC.len())? != MAGIC {
        return Err(invalid("Unsupported text layout"));
    }
    let name_len = int16(&mut input)?;
    let name = std::str::from_utf8(take(&mut input, name_len)?)
        .map_err(|_| invalid("Invalid filename encoding"))?;
    let name = safe_name(name)?;
    let original_len = int64(&mut input)?;
    let word_count = int64(&mut input)?;
    let dictionary_len = int16(&mut input)?;
    if dictionary_len > DICTIONARY_LIMIT || word_count > original_len {
        return Err(invalid("Invalid text layout counts"));
    }
    let mut dictionary = Vec::with_capacity(dictionary_len);
    for _ in 0..dictionary_len {
        let length = usize::from(take(&mut input, 1)?[0]);
        let entry = take(&mut input, length)?;
        let word = entry.strip_suffix(b" ").unwrap_or(entry);
        if !(3..=MAX_WORD_BYTES).contains(&length) || !word.iter().all(u8::is_ascii_lowercase) {
            return Err(invalid("Invalid word in text dictionary"));
        }
        dictionary.push(entry.to_vec());
    }
    if !input.is_empty() {
        return Err(invalid("Unexpected trailing text metadata"));
    }
    Ok(Metadata {
        name,
        original_len,
        word_count,
        dictionary,
    })
}

fn encode(mode: &OsStr, source: &Path, destination: &Path) -> io::Result<()> {
    let name = source
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| invalid("Expected a UTF-8 input filename"))?;
    let name = safe_name(name)?;
    let bytes = fs::read(source)?;
    let dictionary = match mode.to_str() {
        Some("case") => Vec::new(),
        Some("words") => train_dictionary(&bytes),
        _ => return Err(invalid("Expected case or words layout")),
    };
    let (body, flags) = transform(&bytes, &dictionary);
    let header = Metadata {
        name,
        original_len: bytes.len(),
        word_count: flags.count,
        dictionary,
    };
    fs::write(destination.join("layout.bin"), header.serialize()?)?;
    fs::write(destination.join("body.bin"), body)?;
    fs::write(destination.join("cases.bin"), flags.payload())
}

fn decode(source: &Path, destination: &Path) -> io::Result<()> {
    let header = fs::read(source.join("layout.bin"))?;
    let metadata = parse_metadata(&header)?;
    let body = fs::read(source.join("body.bin"))?;
    let mut bytes = expand(body, &metadata.dictionary, metadata.original_len)?;
    restore_case(
        &mut bytes,
        metadata.word_count,
        &fs::read(source.join("cases.bin"))?,
    )?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination.join(metadata.name))?
        .write_all(&bytes)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, mode, source, destination] if command == "encode" => {
            encode(mode, Path::new(source), Path::new(destination))
        }
        [command, source, destination] if command == "decode" => {
            decode(Path::new(source), Path::new(destination))
        }
        _ => Err(invalid(
            "Usage: text-density encode case|words SOURCE STAGING_DIR or text-density decode STAGING_DIR OUTPUT_DIR",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_layouts_round_trip_every_byte_and_mixed_case() {
        let mut original: Vec<u8> = (0..=255).collect();
        original
            .extend_from_slice(b" English words English words English words eNGLiSH wORdS ABC A ");
        original.extend_from_slice(&[0x80, 0xdf, 0xe0, 0xfe, 0xff]);
        let dictionary = train_dictionary(&original);
        assert!(!dictionary.is_empty());
        for dict in [&[][..], &dictionary[..]] {
            let (body, flags) = transform(&original, dict);
            let header = Metadata {
                name: "dickens",
                original_len: original.len(),
                word_count: flags.count,
                dictionary: dict.to_vec(),
            };
            let header = header.serialize().unwrap();
            let metadata = parse_metadata(&header).unwrap();
            let mut restored = expand(body, &metadata.dictionary, metadata.original_len).unwrap();
            restore_case(&mut restored, metadata.word_count, &flags.payload()).unwrap();
            assert_eq!(restored, original);
        }
    }

    #[test]
    fn two_byte_tokens_and_truncated_streams() {
        let dictionary = vec![b"word ".to_vec(); 600];
        let mut encoded = Vec::new();
        for index in [0, 95, 96, 352, 599] {
            emit_token(&mut encoded, index);
        }
        assert_eq!(
            expand(encoded, &dictionary, 25).unwrap(),
            b"word word word word word "
        );
        assert!(expand(vec![0xe0], &dictionary, 5).is_err());
        assert!(expand(vec![0xff], &dictionary, 1).is_err());
        assert!(restore_case(&mut b"longer".to_vec(), 1, &[3]).is_err());
        assert!(restore_case(&mut b"longer".to_vec(), 0, &[]).is_err());
    }

    #[test]
    fn rejects_destinations_outside_the_restore_directory() {
        for name in [
            "",
            ".",
            "..",
            "../child",
            "folder\\name",
            "C:other",
            "file\0name",
        ] {
            assert!(safe_name(name).is_err(), "{name:?}");
        }
    }
}
