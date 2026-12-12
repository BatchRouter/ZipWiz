//! Single-file archive for the four-channel byte layout experiment.

use std::error::Error;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::{env, fs};

const MAGIC: &[u8; 8] = b"ZWTDENS\x01";
const LANES: usize = 16;
const BLOCK: usize = 256 * 1024;
const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_ARCHIVE: usize = MAX_INPUT + (MAX_INPUT / BLOCK) * LANES * 4 + 66 * 1024;
const ZSTD_FLAG: u32 = 1 << 31;
const DIGEST: usize = blake3::OUT_LEN;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Layout {
    Plain = 0,
    Typed = 1,
}

impl Layout {
    fn from_tag(tag: u8) -> Result<Self> {
        match tag {
            0 => Ok(Self::Plain),
            1 => Ok(Self::Typed),
            _ => Err("unknown transform ID".into()),
        }
    }

    fn streams(self) -> usize {
        match self {
            Self::Plain => 1,
            Self::Typed => LANES,
        }
    }

    fn check_length(self, len: usize) -> Result<()> {
        if len > MAX_INPUT {
            return Err("input exceeds the 32 MiB experiment limit".into());
        }
        if self == Self::Typed && (len == 0 || !len.is_multiple_of(LANES)) {
            return Err("typed data must contain whole four-channel 32-bit records".into());
        }
        Ok(())
    }
}

fn filename(text: &str) -> Result<&str> {
    let stem = text.split('.').next().unwrap_or("").trim_end_matches(' ');
    let device = stem.to_ascii_uppercase();
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].into_iter().any(|prefix| {
        device.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if text.is_empty()
        || text.len() > u16::MAX as usize
        || text.ends_with(['.', ' '])
        || text
            .chars()
            .any(|c| c.is_control() || r#"/\:<>"|?*"#.contains(c))
        || reserved
    {
        return Err("expected one portable UTF-8 filename".into());
    }
    Ok(text)
}

// Same 256 KiB blocks and per-plane predictor as lane-probe.rs. A block
// holds 16-byte rows. Its 16 byte planes start their predictors at zero.
fn transpose_delta(source: &[u8], output: &mut [u8]) {
    let (records, _) = source.as_chunks::<LANES>();
    for (lane, plane) in output.chunks_exact_mut(records.len()).enumerate() {
        let mut previous = 0_u8;
        for (byte, record) in plane.iter_mut().zip(records) {
            let current = record[lane];
            *byte = current.wrapping_sub(previous);
            previous = current;
        }
    }
}

fn restore_transposed_delta(planes: &mut [u8], output: &mut [u8]) {
    let (records, _) = output.as_chunks_mut::<LANES>();
    let record_count = records.len();
    for plane in planes.chunks_exact_mut(record_count) {
        let mut previous = 0_u8;
        for byte in plane {
            previous = previous.wrapping_add(*byte);
            *byte = previous;
        }
    }
    for (index, record) in records.iter_mut().enumerate() {
        for (lane, byte) in record.iter_mut().enumerate() {
            *byte = planes[lane * record_count + index];
        }
    }
}

fn encode(name: &str, data: &[u8], layout: Layout, level: i32) -> Result<Vec<u8>> {
    let name = filename(name)?;
    layout.check_length(data.len())?;
    let mut compressor = zstd::bulk::Compressor::new(level)?;
    let mut encoded = Vec::new();
    encoded.extend_from_slice(MAGIC);
    encoded.extend_from_slice(&(data.len() as u32).to_le_bytes());
    encoded.push(layout as u8);
    encoded.extend_from_slice(&(name.len() as u16).to_le_bytes());
    encoded.extend_from_slice(name.as_bytes());
    let mut reordered = vec![
        0;
        if layout == Layout::Typed {
            BLOCK.min(data.len())
        } else {
            0
        }
    ];
    let mut compressed =
        Vec::with_capacity(zstd::zstd_safe::compress_bound(BLOCK / layout.streams()));
    for block in data.chunks(BLOCK) {
        let transformed = match layout {
            Layout::Plain => block,
            Layout::Typed => {
                let planes = &mut reordered[..block.len()];
                transpose_delta(block, planes);
                planes
            }
        };
        for stream in transformed.chunks_exact(block.len() / layout.streams()) {
            compressed.clear();
            compressor.compress_to_buffer(stream, &mut compressed)?;
            let (flag, stored) = if compressed.len() < stream.len() {
                (ZSTD_FLAG, compressed.as_slice())
            } else {
                (0, stream)
            };
            encoded.extend_from_slice(&(stored.len() as u32 | flag).to_le_bytes());
            encoded.extend_from_slice(stored);
        }
    }
    encoded.extend_from_slice(blake3::hash(data).as_bytes());
    let wire_hash = blake3::hash(&encoded);
    encoded.extend_from_slice(wire_hash.as_bytes());
    Ok(encoded)
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (field, rest) = input.split_at_checked(len).ok_or("truncated archive")?;
    *input = rest;
    Ok(field)
}

fn read_u32(input: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(input, 4)?.try_into()?))
}

fn decode(encoded: &[u8]) -> Result<(&str, Vec<u8>)> {
    if encoded.len() < MAGIC.len() + 7 + DIGEST * 2 || !encoded.starts_with(MAGIC) {
        return Err("wrong archive signature or truncated header".into());
    }
    let (body, wire_hash) = encoded.split_at(encoded.len() - DIGEST);
    if blake3::hash(body).as_bytes() != wire_hash {
        return Err("archive checksum mismatch".into());
    }
    let (body, data_hash) = body.split_at(body.len() - DIGEST);
    let mut input = &body[MAGIC.len()..];
    let len = read_u32(&mut input)? as usize;
    let layout = Layout::from_tag(take(&mut input, 1)?[0])?;
    layout.check_length(len)?;
    let name_len = u16::from_le_bytes(take(&mut input, 2)?.try_into()?) as usize;
    let name = filename(std::str::from_utf8(take(&mut input, name_len)?)?)?;

    let mut output = vec![0_u8; len];
    let mut reordered = vec![
        0;
        if layout == Layout::Typed {
            BLOCK.min(len)
        } else {
            0
        }
    ];
    let mut decompressor = zstd::bulk::Decompressor::new()?;
    for block in output.chunks_mut(BLOCK) {
        let stream_len = block.len() / layout.streams();
        let target = match layout {
            Layout::Plain => &mut *block,
            Layout::Typed => &mut reordered[..block.len()],
        };
        for stream in target.chunks_exact_mut(stream_len) {
            let field = read_u32(&mut input)?;
            let stored = take(&mut input, (field & !ZSTD_FLAG) as usize)?;
            if field & ZSTD_FLAG != 0 {
                if decompressor.decompress_to_buffer(stored, stream)? != stream.len() {
                    return Err("unexpected Zstd stream length".into());
                }
            } else if stored.len() == stream.len() {
                stream.copy_from_slice(stored);
            } else {
                return Err("unexpected raw stream length".into());
            }
        }
        if layout == Layout::Typed {
            restore_transposed_delta(&mut reordered[..block.len()], block);
        }
    }
    if !input.is_empty() || blake3::hash(&output).as_bytes() != data_hash {
        return Err("unexpected archive extent or original-data checksum mismatch".into());
    }
    Ok((name, output))
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut data)?;
    if data.len() > max {
        return Err("file exceeds the experiment size limit".into());
    }
    Ok(data)
}

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--version" => {
            println!("ZipWiz typed lab {} (Zstd {})", env!("CARGO_PKG_VERSION"), zstd::zstd_safe::version_string());
        }
        [command, layout, level, source, archive] if command == "create" => {
            let layout = match layout.to_str() {
                Some("plain") => Layout::Plain,
                Some("typed") => Layout::Typed,
                _ => return Err("layout must be plain or typed".into()),
            };
            let level: i32 = level.to_str().ok_or("invalid Zstd level")?.parse()?;
            if !matches!(level, 3 | 8 | 16) {
                return Err("benchmark supports Zstd levels 3, 8 and 16".into());
            }
            let source = Path::new(source);
            let name = source.file_name().and_then(|value| value.to_str()).ok_or("expected a UTF-8 input filename")?;
            write_new(Path::new(archive), &encode(name, &read_bounded(source, MAX_INPUT)?, layout, level)?)?;
        }
        [command, archive, destination] if command == "extract" => {
            let archive = read_bounded(Path::new(archive), MAX_ARCHIVE)?;
            let (name, data) = decode(&archive)?;
            let destination = Path::new(destination);
            fs::create_dir_all(destination)?;
            write_new(&destination.join(name), &data)?;
        }
        _ => return Err("Usage: zipwiz-typed-density create plain|typed 3|8|16 FILE ARCHIVE; zipwiz-typed-density extract ARCHIVE DIRECTORY".into()),
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_layouts_restore_two_blocks_and_utf8_name() {
        let source: Vec<u8> = (0..BLOCK + LANES).map(|i| (i / 11) as u8).collect();
        for layout in [Layout::Plain, Layout::Typed] {
            let volume = encode("väder 🇸🇪.i32le", &source, layout, 3).unwrap();
            let (name, restored) = decode(&volume).unwrap();
            assert_eq!(name, "väder 🇸🇪.i32le");
            assert_eq!(restored, source);
        }
    }

    #[test]
    fn plain_accepts_empty_and_odd_byte_files() {
        for source in [&b""[..], &b"abc"[..]] {
            let volume = encode("source.txt", source, Layout::Plain, 8).unwrap();
            assert_eq!(decode(&volume).unwrap().1, source);
            assert!(encode("source.txt", source, Layout::Typed, 8).is_err());
        }
    }

    #[test]
    fn corrupt_frames_and_wrong_data_hash_fail() {
        let volume = encode("source.txt", b"archive integrity", Layout::Plain, 3).unwrap();
        assert!(decode(&volume[..volume.len() - 3]).is_err());
        let mut changed = volume.clone();
        let wire_start = changed.len() - DIGEST;
        changed[wire_start - 1] ^= 0x80;
        assert!(decode(&changed).is_err());
        let wire_hash = blake3::hash(&changed[..wire_start]);
        changed[wire_start..].copy_from_slice(wire_hash.as_bytes());
        assert!(decode(&changed).is_err());
    }

    #[test]
    fn filename_rejects_directory_traversal_and_device_names() {
        for name in [
            "", ".", "..", "../data", r"x\data", "x:y", "NUL.txt", "COM¹", "a.txt.",
        ] {
            assert!(filename(name).is_err(), "{name}");
        }
    }
}
