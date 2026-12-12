use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const MAGIC: &[u8] = b"ZWD\x01";
const HEADER_BYTES: usize = MAGIC.len() + 1 + 8 + 32;
const MAX_RAW: usize = 256 << 20;
const MAX_MEMBERS: usize = 100_000;
const MAX_PATH: usize = 4096;

#[derive(Clone, Copy)]
enum Codec {
    Xz9,
    XzExtreme,
    XzText,
    Zstd16,
    Zstd22,
}

impl Codec {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "xz9" => Ok(Self::Xz9),
            "xz9e" => Ok(Self::XzExtreme),
            "xz9e-pb0" => Ok(Self::XzText),
            "zstd16" => Ok(Self::Zstd16),
            "zstd22" => Ok(Self::Zstd22),
            _ => Err("expected xz9, xz9e, xz9e-pb0, zstd16, or zstd22".into()),
        }
    }

    fn tag(self) -> u8 {
        match self {
            Self::Xz9 | Self::XzExtreme | Self::XzText => 1,
            Self::Zstd16 | Self::Zstd22 => 2,
        }
    }

    fn encode(self, raw: &[u8]) -> Result<Vec<u8>> {
        match self {
            Self::Xz9 | Self::XzExtreme | Self::XzText => {
                run_xz(raw, Some(self), MAX_RAW + (1 << 20))
            }
            Self::Zstd16 => Ok(zstd::bulk::compress(raw, 16)?),
            Self::Zstd22 => Ok(zstd::bulk::compress(raw, 22)?),
        }
    }
}

#[derive(Clone, Copy)]
enum Layout {
    Path,
    Type,
    History,
}

impl Layout {
    fn parse(name: &str) -> Result<Self> {
        match name {
            "path" => Ok(Self::Path),
            "type" => Ok(Self::Type),
            "history" => Ok(Self::History),
            _ => Err("expected path, type, or history order".into()),
        }
    }
}

struct Member {
    name: String,
    contents: Vec<u8>,
}

fn run_xz(input: &[u8], encode: Option<Codec>, max_output: usize) -> Result<Vec<u8>> {
    let executable = std::env::var_os("ZIPWIZ_DENSITY_XZ").unwrap_or_else(|| "xz".into());
    let mut command = Command::new(executable);
    command
        .env_remove("XZ_DEFAULTS")
        .env_remove("XZ_OPT")
        .args(["--threads=1", "--stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    match encode {
        Some(Codec::Xz9) => {
            command.args(["--check=none", "--lzma2=preset=9,dict=32MiB"]);
        }
        Some(Codec::XzExtreme) => {
            command.args(["--check=none", "--lzma2=preset=9e,dict=32MiB"]);
        }
        Some(Codec::XzText) => {
            command.args(["--check=none", "--lzma2=preset=9e,dict=32MiB,pb=0"]);
        }
        Some(_) => return Err("unsupported xz encoder".into()),
        None => {
            command.args(["--decompress", "--memlimit-decompress=256MiB"]);
        }
    }
    let mut child = command.spawn()?;
    let mut sink = child.stdin.take().ok_or("missing xz input pipe")?;
    let mut source = child.stdout.take().ok_or("missing xz output pipe")?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || sink.write_all(input));
        let mut bytes = Vec::new();
        let read = source
            .by_ref()
            .take((max_output + 1) as u64)
            .read_to_end(&mut bytes);
        if read.is_err() || bytes.len() > max_output {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let written = writer.join().map_err(|_| "xz input writer panicked")?;
        read?;
        if bytes.len() > max_output {
            return Err("xz output exceeded its bound".into());
        }
        if !status.success() {
            return Err(format!("xz failed: {status}").into());
        }
        written?;
        Ok(bytes)
    })
}

fn check_name(name: &str) -> Result<()> {
    if name.len() > MAX_PATH
        || name
            .split('/')
            .any(|part| matches!(part, "" | "." | "..") || part.contains(['\\', ':', '\0']))
    {
        return Err(format!("unsupported member path: {name:?}").into());
    }
    Ok(())
}

fn file_tree(root: &Path) -> Result<Vec<Member>> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err("fixture root must be a regular directory".into());
    }
    let mut paths = vec![root.to_path_buf()];
    let mut members = Vec::new();
    let mut total = 0usize;
    while let Some(directory) = paths.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                paths.push(path);
                continue;
            }
            if !kind.is_file() {
                return Err(format!("non-regular input: {}", path.display()).into());
            }
            let name = path
                .strip_prefix(root)?
                .iter()
                .map(|part| part.to_str().ok_or("non-UTF-8 input filename"))
                .collect::<std::result::Result<Vec<_>, _>>()?
                .join("/");
            check_name(&name)?;
            let remaining = MAX_RAW - total;
            let file = File::open(&path)?;
            if file.metadata()?.len() > remaining as u64 {
                return Err("fixture exceeds the 256 MiB data bound".into());
            }
            let mut contents = Vec::new();
            file.take(remaining as u64 + 1).read_to_end(&mut contents)?;
            if contents.len() > remaining || members.len() >= MAX_MEMBERS {
                return Err("fixture exceeds a file count or data bound".into());
            }
            total += contents.len();
            members.push(Member { name, contents });
        }
    }
    Ok(members)
}

fn order(members: &mut [Member], layout: Layout) {
    match layout {
        Layout::Path => members.sort_unstable_by(|a, b| a.name.cmp(&b.name)),
        Layout::Type => members.sort_by_cached_key(|member| {
            let extension = Path::new(&member.name)
                .extension()
                .and_then(OsStr::to_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            (extension, member.name.clone())
        }),
        Layout::History => members.sort_by_cached_key(|member| {
            let relative = member
                .name
                .split_once('/')
                .map_or(member.name.as_str(), |(_, relative)| relative);
            (relative.to_owned(), member.name.clone())
        }),
    }
}

fn write_varint(out: &mut Vec<u8>, mut number: usize) {
    while number >= 128 {
        out.push((number as u8 & 127) | 128);
        number >>= 7;
    }
    out.push(number as u8);
}

fn take<'a>(input: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    let (value, rest) = input
        .split_at_checked(length)
        .ok_or("truncated archive table")?;
    *input = rest;
    Ok(value)
}

fn read_varint(input: &mut &[u8]) -> Result<usize> {
    let mut result = 0;
    for shift in (0..usize::BITS).step_by(7) {
        let byte = take(input, 1)?[0];
        let payload = usize::from(byte & 127);
        if payload > usize::MAX >> shift {
            return Err("archive varint overflow".into());
        }
        result |= payload << shift;
        if byte & 128 == 0 {
            if shift != 0 && payload == 0 {
                return Err("non-canonical archive varint".into());
            }
            return Ok(result);
        }
    }
    Err("archive varint overflow".into())
}

fn table_and_data(members: &[Member], dedup: bool) -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    let mut data_offsets = Vec::new();
    let mut previous: &[u8] = &[];
    let mut earlier = HashMap::new();
    write_varint(&mut raw, members.len());
    for (index, member) in members.iter().enumerate() {
        let name = member.name.as_bytes();
        let prefix = previous
            .iter()
            .zip(name)
            .take_while(|(a, b)| a == b)
            .count();
        let tail = &name[prefix..];
        write_varint(&mut raw, prefix);
        write_varint(&mut raw, tail.len());
        raw.extend(tail);
        previous = name;

        // A digest only locates a candidate. Comparing bytes makes deduplication exact.
        let reference = dedup
            .then(|| {
                let key = blake3::hash(&member.contents);
                let found = earlier.get(&key).copied();
                earlier.entry(key).or_insert(index);
                found
            })
            .flatten()
            .filter(|&earlier: &usize| members[earlier].contents == member.contents);
        if let Some(position) = reference {
            write_varint(&mut raw, position * 2 + 1);
        } else {
            write_varint(&mut raw, member.contents.len() * 2);
            data_offsets.push(index);
        }
        if raw.len() > MAX_RAW {
            return Err("archive table exceeded its bound".into());
        }
    }
    for index in data_offsets {
        let bytes = &members[index].contents;
        if bytes.len() > MAX_RAW - raw.len() {
            return Err("archive table and data exceed their bound".into());
        }
        raw.extend(bytes);
    }
    Ok(raw)
}

fn parse_raw(raw: &[u8]) -> Result<Vec<(PathBuf, Range<usize>)>> {
    let mut cursor = raw;
    let count = read_varint(&mut cursor)?;
    if count > MAX_MEMBERS {
        return Err("archive member count exceeds its bound".into());
    }
    let mut table = Vec::new();
    let mut previous = Vec::new();
    let mut names = HashSet::new();
    for index in 0..count {
        let prefix = read_varint(&mut cursor)?;
        let tail = read_varint(&mut cursor)?;
        if prefix > previous.len() || tail > MAX_PATH - prefix {
            return Err("invalid archive path prefix or length".into());
        }
        previous.truncate(prefix);
        previous.extend_from_slice(take(&mut cursor, tail)?);
        let name = std::str::from_utf8(&previous)?;
        check_name(name)?;
        let name = PathBuf::from(name);
        if !names.insert(name.clone()) {
            return Err("duplicate archive member name".into());
        }
        let descriptor = read_varint(&mut cursor)?;
        if descriptor % 2 == 1 && descriptor / 2 >= index {
            return Err("invalid archive reference".into());
        }
        table.push((name, descriptor));
    }
    let mut regions = Vec::<(PathBuf, Range<usize>)>::new();
    for (name, descriptor) in table {
        if name.ancestors().skip(1).any(|path| names.contains(path)) {
            return Err("an archive member is also a parent directory".into());
        }
        let number = descriptor / 2;
        let region = if descriptor % 2 == 1 {
            regions[number].1.clone()
        } else {
            let offset = raw.len() - cursor.len();
            take(&mut cursor, number)?;
            offset..offset + number
        };
        regions.push((name, region));
    }
    if !cursor.is_empty() {
        return Err("trailing bytes in archive data".into());
    }
    Ok(regions)
}

fn create(codec: Codec, layout: Layout, dedup: bool, input: &Path, output: &Path) -> Result<()> {
    let mut members = file_tree(input)?;
    order(&mut members, layout);
    let raw = table_and_data(&members, dedup)?;
    let compressed = codec.encode(&raw)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    file.write_all(MAGIC)?;
    file.write_all(&[codec.tag()])?;
    file.write_all(&(raw.len() as u64).to_le_bytes())?;
    file.write_all(blake3::hash(&raw).as_bytes())?;
    file.write_all(&compressed)?;
    file.flush()?;
    Ok(())
}

fn extract(archive: &Path, output: &Path) -> Result<()> {
    let mut file = File::open(archive)?;
    let mut header = [0; HEADER_BYTES];
    file.read_exact(&mut header)?;
    let magic_len = MAGIC.len();
    if &header[..magic_len] != MAGIC {
        return Err("invalid density archive signature".into());
    }
    let length = usize::try_from(u64::from_le_bytes(
        header[magic_len + 1..magic_len + 9].try_into()?,
    ))?;
    if length > MAX_RAW {
        return Err("archive decoded length exceeds its bound".into());
    }
    let compressed_bound = MAX_RAW + (1 << 20);
    let mut encoded = Vec::new();
    file.take(compressed_bound as u64 + 1)
        .read_to_end(&mut encoded)?;
    if encoded.len() > compressed_bound {
        return Err("archive input exceeds its bound".into());
    }
    let raw = match header[magic_len] {
        1 => run_xz(&encoded, None, length)?,
        2 => zstd::bulk::decompress(&encoded, length)?,
        _ => return Err("unknown density archive codec".into()),
    };
    if raw.len() != length || blake3::hash(&raw).as_bytes() != &header[magic_len + 9..] {
        return Err("density archive length or integrity check failed".into());
    }
    let members = parse_raw(&raw)?;
    fs::create_dir(output)?;
    for (name, region) in members {
        let target = output.join(name);
        fs::create_dir_all(target.parent().ok_or("missing member parent")?)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?
            .write_all(&raw[region])?;
    }
    Ok(())
}

fn run() -> Result<()> {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    match arguments.as_slice() {
        [operation, codec, layout, dedup, input, output] if operation == "create" => {
            let dedup = match dedup.to_str() {
                Some("dedup") => true,
                Some("plain") => false,
                _ => return Err("expected plain or dedup storage".into()),
            };
            create(
                Codec::parse(codec.to_str().ok_or("invalid codec")?)?,
                Layout::parse(layout.to_str().ok_or("invalid layout")?)?,
                dedup,
                Path::new(input),
                Path::new(output),
            )
        }
        [operation, archive, output] if operation == "extract" => {
            extract(Path::new(archive), Path::new(output))
        }
        [operation] if operation == "--version" => {
            println!("zipwiz-density {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(
            "usage: zipwiz-density create CODEC ORDER plain|dedup DIRECTORY NEW-ARCHIVE \
                  or zipwiz-density extract ARCHIVE NEW-DIRECTORY"
                .into(),
        ),
    }
}

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("zipwiz-density: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_preserve_names_empty_files_and_exact_references() {
        let members = [
            Member {
                name: "docs/a".into(),
                contents: b"content".to_vec(),
            },
            Member {
                name: "docs/\u{e9}".into(),
                contents: b"content".to_vec(),
            },
            Member {
                name: "docs/\u{ea}".into(),
                contents: Vec::new(),
            },
        ];
        let raw = table_and_data(&members, true).unwrap();
        let decoded = parse_raw(&raw).unwrap();
        assert_eq!(decoded[0].1, decoded[1].1);
        for (original, (name, region)) in members.iter().zip(&decoded) {
            assert_eq!(Path::new(&original.name), name);
            assert_eq!(original.contents, &raw[region.clone()]);
        }
        assert!(parse_raw(&raw[..raw.len() - 1]).is_err());
    }

    #[test]
    fn rejects_traversal_and_member_parent_collisions() {
        assert!(check_name("../outside").is_err());
        assert!(check_name(r"folder\outside").is_err());
        let members = [
            Member {
                name: "docs".into(),
                contents: Vec::new(),
            },
            Member {
                name: "docs/inside".into(),
                contents: Vec::new(),
            },
        ];
        assert!(parse_raw(&table_and_data(&members, true).unwrap()).is_err());
    }

    #[test]
    fn rejects_invalid_varints() {
        for invalid in [vec![0x80], vec![0x80, 0x00], vec![0xff; 25]] {
            assert!(read_varint(&mut invalid.as_slice()).is_err());
        }
        for value in [0, 1, 127, 128, 16_384, usize::MAX] {
            let mut encoded = Vec::new();
            write_varint(&mut encoded, value);
            assert_eq!(read_varint(&mut encoded.as_slice()).unwrap(), value);
        }
    }
}
