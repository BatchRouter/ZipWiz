use crate::common::{self, Action, Attributes, Catalog};
use anyhow::{Context, Result, ensure};
use bzip2::{Compression as BzLevel, read::MultiBzDecoder, write::BzEncoder};
use flate2::{Compression as GzipLevel, GzBuilder, read::MultiGzDecoder};
use lzma_rust2::{XzOptions, XzReader, XzWriter};
use std::{
    cell::Cell,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Cursor, Read, Write},
    path::Path,
    time::{Duration, SystemTime},
};
use zipwiz_model::{Entry, Options, Source, progress};

#[derive(Clone, Copy)]
pub(crate) enum Compression {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Compression {
    pub(crate) const ALL: [Self; 4] = [Self::Gzip, Self::Bzip2, Self::Xz, Self::Zstd];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Bzip2 => "bzip2",
            Self::Xz => "xz",
            Self::Zstd => "zstd",
        }
    }

    pub(crate) fn tar_name(self) -> &'static str {
        match self {
            Self::Gzip => "tar.gz",
            Self::Bzip2 => "tar.bz2",
            Self::Xz => "tar.xz",
            Self::Zstd => "tar.zst",
        }
    }

    fn suffixes(self) -> &'static [&'static str] {
        match self {
            Self::Gzip => &[".gz", ".gzip"],
            Self::Bzip2 => &[".bz2", ".bzip2"],
            Self::Xz => &[".xz"],
            Self::Zstd => &[".zst", ".zstd"],
        }
    }

    pub(crate) fn signature(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x1f\x8b\x08") {
            return Some(Self::Gzip);
        }
        if bytes.starts_with(b"BZh") && bytes.get(3).is_some_and(|b| (b'1'..=b'9').contains(b)) {
            return Some(Self::Bzip2);
        }
        if bytes.starts_with(b"\xfd7zXZ\x00") {
            return Some(Self::Xz);
        }
        if bytes.starts_with(b"\x28\xb5\x2f\xfd")
            || (bytes.len() >= 4
                && (0x50..=0x5f).contains(&bytes[0])
                && bytes[1..4] == [0x2a, 0x4d, 0x18])
        {
            return Some(Self::Zstd);
        }
        None
    }
}

type Decoder = Box<dyn Read>;

fn open_decoder(path: &Path, compression: Compression) -> Result<(Decoder, Option<Vec<u8>>)> {
    let input = BufReader::new(File::open(path)?);
    let reader: Box<dyn Read> = match compression {
        Compression::Gzip => {
            let reader = MultiGzDecoder::new(input);
            let name = reader
                .header()
                .and_then(|h| h.filename())
                .map(<[u8]>::to_vec);
            return Ok((Box::new(reader), name));
        }
        Compression::Bzip2 => Box::new(MultiBzDecoder::new(input)),
        Compression::Xz => Box::new(XzReader::new_mem_limit(input, true, 256 * 1024)),
        Compression::Zstd => {
            let mut reader = zstd::stream::read::Decoder::with_buffer(input)?;
            reader.window_log_max(27)?;
            Box::new(reader)
        }
    };
    Ok((reader, None))
}

/// TAR checksum is evaluated with the eight checksum characters treated as spaces.
pub(crate) fn is_tar_header(bytes: &[u8]) -> bool {
    let Some(block) = bytes.get(..512) else {
        return false;
    };
    if block[0] == 0 {
        return false;
    }
    let digits = block[148..156]
        .split(|b| *b == 0)
        .next()
        .unwrap_or_default();
    let Some(checksum) = std::str::from_utf8(digits)
        .ok()
        .and_then(|d| u32::from_str_radix(d.trim(), 8).ok())
    else {
        return false;
    };
    let total: u32 = block[..148]
        .iter()
        .chain(&block[156..])
        .map(|b| u32::from(*b))
        .sum();
    checksum == total + 8 * 32
}

fn prefix_is_tar(path: &Path, prefix: &[u8]) -> bool {
    is_tar_header(prefix)
        || (prefix.len() == 512
            && prefix.iter().all(|b| *b == 0)
            && crate::format_for_path(path).is_some_and(|suffix| suffix.starts_with("tar.")))
}

pub(crate) fn contains_tar(path: &Path, compression: Compression) -> Result<bool> {
    let (mut decoder, _) = open_decoder(path, compression)?;
    let mut prefix = Vec::new();
    decoder.by_ref().take(512).read_to_end(&mut prefix)?;
    Ok(prefix_is_tar(path, &prefix))
}

fn write_output(
    path: &Path,
    compression: Option<Compression>,
    options: &Options,
    name: Option<&str>,
    data: impl FnOnce(&mut dyn Write) -> Result<()>,
) -> Result<()> {
    common::no_password(options)?;
    let out = BufWriter::new(File::create(path)?);
    let mut finished = match compression {
        None => {
            let mut out = out;
            data(&mut out)?;
            out
        }
        Some(Compression::Gzip) => {
            let level = common::level(options, [1, 6, 9], 0, 9)?;
            let mut builder = GzBuilder::new();
            if let Some(name) = name {
                builder = builder.filename(name.as_bytes());
            }
            let mut out = builder.write(out, GzipLevel::new(level as u32));
            data(&mut out)?;
            out.finish()?
        }
        Some(Compression::Bzip2) => {
            let level = common::level(options, [1, 6, 9], 1, 9)?;
            let mut out = BzEncoder::new(out, BzLevel::new(level as u32));
            data(&mut out)?;
            out.finish()?
        }
        Some(Compression::Xz) => {
            let level = common::level(options, [1, 6, 9], 0, 9)?;
            let mut out = XzWriter::new(out, XzOptions::with_preset(level as u32))?;
            data(&mut out)?;
            out.finish()?
        }
        Some(Compression::Zstd) => {
            let level = common::level(options, [1, 3, 8], -7, 22)?;
            let mut out = zstd::stream::Encoder::new(out, level)?;
            out.include_checksum(true)?;
            data(&mut out)?;
            out.finish()?
        }
    };
    finished.flush()?;
    Ok(())
}

pub(crate) fn create_stream(
    path: &Path,
    sources: &[Source],
    options: &Options,
    compression: Compression,
) -> Result<()> {
    let [source] = sources else {
        anyhow::bail!("a single-file compression stream takes exactly one input file")
    };
    ensure!(
        !source.is_dir,
        "a single-file compression stream cannot store a directory"
    );
    let name = source
        .name
        .rsplit('/')
        .next()
        .context("missing stream filename")?;
    write_output(path, Some(compression), options, Some(name), |writer| {
        common::copy_exact(
            progress::Reader(File::open(&source.path)?),
            writer,
            source.size,
        )
    })
}

pub(crate) fn create_tar(
    path: &Path,
    sources: &[Source],
    options: &Options,
    compression: Option<Compression>,
) -> Result<()> {
    write_output(path, compression, options, None, |writer| {
        let mut builder = tar::Builder::new(writer);
        if sources.is_empty() {
            let mut root = tar::Header::new_gnu();
            root.set_entry_type(tar::EntryType::Directory);
            root.set_mode(0o755);
            root.set_size(0);
            root.set_uid(0);
            root.set_gid(0);
            root.set_path(".")?;
            root.set_cksum();
            builder.append(&root, io::empty())?;
        }
        for source in sources {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(if source.is_dir {
                tar::EntryType::Directory
            } else {
                tar::EntryType::Regular
            });
            let metadata = fs::metadata(&source.path)?;
            header.set_mode(common::source_mode(&metadata));
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(
                metadata
                    .modified()?
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .context("TAR writer cannot represent a pre-1970 modification time")?
                    .as_secs(),
            );
            header.set_size(source.size);
            if source.is_dir {
                builder.append_data(&mut header, &source.name, io::empty())?;
            } else {
                let mut file = File::open(&source.path)?;
                let mut data = progress::Reader((&mut file).take(source.size));
                builder.append_data(&mut header, &source.name, &mut data)?;
                ensure!(
                    data.0.limit() == 0 && file.read(&mut [0])? == 0,
                    "source size changed: {:?}",
                    source.path
                );
            }
        }
        builder.finish()?;
        Ok(())
    })
}

/// The largest set of long-name and PAX records accepted ahead of one TAR member.
const TAR_METADATA_LIMIT: u64 = 16 << 20;

/// The TAR reader holds the records ahead of a member in memory, whatever length they declare.
/// This stops it once `remaining` bytes have been read; `None` leaves member data unlimited.
struct TarInput<'a, R> {
    reader: R,
    remaining: &'a Cell<Option<u64>>,
}

impl<R: Read> Read for TarInput<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(remaining) = self.remaining.get() else {
            return self.reader.read(buffer);
        };
        if remaining == 0 && !buffer.is_empty() {
            return Err(io::Error::other(
                "TAR member metadata exceeds the 16 MiB limit",
            ));
        }
        let length = buffer
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let count = self.reader.read(&mut buffer[..length])?;
        self.remaining.set(Some(remaining - count as u64));
        Ok(count)
    }
}

fn traverse_tar(reader: impl Read, action: Action<'_>, editing: bool) -> Result<Vec<Entry>> {
    let remaining = Cell::new(None);
    let mut archive = tar::Archive::new(TarInput {
        reader,
        remaining: &remaining,
    });
    let mut catalog = Catalog::default();
    let mut entries = Vec::new();
    let mut directories = Vec::new();
    let mut root_seen = false;
    let mut items = archive.entries()?;
    loop {
        remaining.set(Some(TAR_METADATA_LIMIT));
        let Some(item) = items.next() else { break };
        let mut item = item?;
        remaining.set(None);
        let kind = item.header().entry_type();
        if kind.is_pax_global_extensions() {
            skip_global_header(&mut item, editing)?;
            continue;
        }
        let is_dir = kind.is_dir();
        ensure!(is_dir || kind.is_file(), "unsupported TAR member type");
        let raw_name = item.path_bytes();
        let name = std::str::from_utf8(&raw_name).context("TAR member name is not UTF-8")?;
        let Some(name) = common::entry_name(name, is_dir) else {
            ensure!(
                !root_seen && item.size() == 0,
                "duplicate or invalid TAR root directory"
            );
            root_seen = true;
            continue;
        };
        let name = name.to_owned();
        let header_seconds = item.header().mtime()?;
        let modified_unix_seconds = tar_modified_seconds(&mut item, header_seconds);
        let entry = Entry {
            name,
            size: item.size(),
            is_dir,
            modified_unix_seconds,
        };
        catalog.add(&entry)?;
        if editing {
            check_edit_metadata(&mut item, is_dir)?;
        }
        let attributes = Attributes {
            modified: SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(header_seconds)),
            mode: Some(item.header().mode()?),
        };
        if is_dir {
            action.directory(&entry)?;
            if matches!(action, Action::Extract { .. }) {
                directories.push((entry.clone(), attributes));
            }
        } else {
            action.content(&entry, &mut item)?;
            attributes.apply(action, &entry)?;
            // Pass over unread data here, so that only metadata counts toward the limit.
            io::copy(&mut item, &mut io::sink())?;
        }
        entries.push(entry);
    }
    remaining.set(None);
    // Force verification of the enclosing stream and reject non-padding past TAR's end marker.
    let mut reader = archive.into_inner();
    let mut tail_bytes = 0u64;
    let mut buffer = [0; 8192];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        ensure!(
            buffer[..count].iter().all(|byte| *byte == 0),
            "nonzero data after TAR end marker"
        );
        tail_bytes = tail_bytes
            .checked_add(count as u64)
            .context("TAR padding length overflow")?;
    }
    ensure!(
        tail_bytes >= 512 && tail_bytes.is_multiple_of(512),
        "missing or truncated TAR end marker"
    );
    action.checked_selection(&catalog)?;
    common::apply_directories(
        action,
        directories
            .iter()
            .map(|(entry, attributes)| (entry, *attributes)),
    )?;
    Ok(entries)
}

/// `git archive` starts a TAR with a global PAX record that holds the commit ID. Nothing in
/// it is restored, so records that would rename or resize members are refused.
fn skip_global_header(item: &mut tar::Entry<'_, impl Read>, editing: bool) -> Result<()> {
    ensure!(!editing, "TAR PAX metadata cannot be preserved by editing");
    ensure!(
        item.size() <= TAR_METADATA_LIMIT,
        "TAR member metadata exceeds the 16 MiB limit"
    );
    if let Some(fields) = item.pax_extensions()? {
        for field in fields {
            ensure!(
                !matches!(field?.key_bytes(), b"path" | b"linkpath" | b"size"),
                "unsupported TAR global header"
            );
        }
    }
    Ok(())
}

fn tar_modified_seconds(item: &mut tar::Entry<'_, impl Read>, header_seconds: u64) -> Option<i64> {
    let field = &item.header().as_old().mtime;
    let mut seconds = if field[0] & 0x80 != 0 {
        // The base-256 marker replaces the top bit of a signed 12-byte time.
        let sign = if field[0] & 0x40 != 0 { 0xff } else { 0 };
        let mut extended = [sign; 16];
        extended[4..].copy_from_slice(field);
        extended[4] = (extended[4] & 0x7f) | (sign & 0x80);
        i64::try_from(i128::from_be_bytes(extended)).ok()
    } else {
        i64::try_from(header_seconds).ok()
    };
    if let Some(fields) = item.pax_extensions().ok()? {
        for field in fields {
            let field = field.ok()?;
            if field.key_bytes() == b"mtime" {
                seconds = pax_modified_seconds(field.value().ok()?);
            }
        }
    }
    seconds
}

fn pax_modified_seconds(value: &str) -> Option<i64> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, "0"));
    if fraction.is_empty() || !fraction.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let seconds = whole.parse::<i64>().ok()?;
    let negative_fraction = whole.starts_with('-') && fraction.bytes().any(|digit| digit != b'0');
    seconds.checked_sub(i64::from(negative_fraction))
}

fn check_edit_metadata(item: &mut tar::Entry<'_, impl Read>, directory: bool) -> Result<()> {
    let header = item.header();
    common::editable_mode(Some(header.mode()?), directory)?;
    let bytes = header.as_bytes();
    let absent = |field: &[u8]| field.iter().all(|byte| matches!(*byte, 0 | b' '));
    let ordinary_uid = absent(&bytes[108..116]) || header.uid()? == 0;
    let ordinary_gid = absent(&bytes[116..124]) || header.gid()? == 0;
    ensure!(
        ordinary_uid
            && ordinary_gid
            && header.username_bytes().is_none_or(|value| value.is_empty())
            && header
                .groupname_bytes()
                .is_none_or(|value| value.is_empty()),
        "TAR ownership metadata cannot be preserved by editing"
    );
    if let Some(gnu) = header.as_gnu() {
        ensure!(
            gnu.atime().unwrap_or(0) == 0 && gnu.ctime().unwrap_or(0) == 0,
            "TAR access or creation timestamps cannot be preserved by editing"
        );
    }
    if let Some(pax) = item.pax_extensions()? {
        for field in pax {
            let field = field?;
            ensure!(
                matches!(field.key()?, "path" | "size"),
                "TAR PAX metadata cannot be preserved by editing"
            );
        }
    }
    Ok(())
}

pub(crate) fn editable(
    path: &Path,
    options: &Options,
    compression: Option<Compression>,
) -> Result<()> {
    common::no_password(options)?;
    if matches!(compression, Some(Compression::Gzip)) {
        // A single gzip stream can be re-encoded without discarding other members or user metadata.
        let mut reader = flate2::bufread::GzDecoder::new(BufReader::new(File::open(path)?));
        let header = reader.header().context("missing gzip header")?;
        ensure!(
            header.mtime() == 0
                && header.filename().is_none()
                && header.comment().is_none()
                && header.extra().is_none(),
            "gzip wrapper metadata cannot be preserved by editing"
        );
        traverse_tar(&mut reader, Action::List, true)?;
        ensure!(
            reader.into_inner().fill_buf()?.is_empty(),
            "multi-member gzip cannot be preserved by editing"
        );
        return Ok(());
    }
    let reader = match compression {
        Some(compression) => open_decoder(path, compression)?.0,
        None => Box::new(BufReader::new(File::open(path)?)) as Decoder,
    };
    traverse_tar(reader, Action::List, true).map(|_| ())
}

/// Whether a restore must read the archive once before writing, to find a wrong member name.
fn check_first(action: Action<'_>, listed: bool) -> bool {
    matches!(action, Action::Extract { members, .. } if !listed && !members.members().is_empty())
}

/// `listed` says that the caller has read the listing and checked its selection.
pub(crate) fn visit_tar(
    path: &Path,
    options: &Options,
    action: Action<'_>,
    listed: bool,
) -> Result<Vec<Entry>> {
    common::no_password(options)?;
    if check_first(action, listed) {
        let entries = traverse_tar(BufReader::new(File::open(path)?), Action::List, false)?;
        ensure_selection(&entries, action)?;
    }
    traverse_tar(BufReader::new(File::open(path)?), action, false)
}

fn ensure_selection(entries: &[Entry], action: Action<'_>) -> Result<()> {
    let mut catalog = Catalog::default();
    for entry in entries {
        catalog.add(entry)?;
    }
    action.checked_selection(&catalog)
}

fn stream_name(path: &Path, name: Option<Vec<u8>>, compression: Compression) -> Result<String> {
    if let Some(name) = name {
        let name = String::from_utf8(name).context("gzip member filename is not UTF-8")?;
        ensure!(
            !name.contains('/'),
            "gzip member filename is not a basename"
        );
        return Ok(name);
    }
    let basename = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("stream filename is not UTF-8")?;
    let lower = basename.to_ascii_lowercase();
    for suffix in compression.suffixes() {
        if let Some(stem) = lower.strip_suffix(suffix)
            && !stem.is_empty()
        {
            return Ok(basename[..stem.len()].to_owned());
        }
    }
    Ok(format!("{basename}.out"))
}

pub(crate) fn visit_stream(
    path: &Path,
    options: &Options,
    action: Action<'_>,
    compression: Compression,
    listed: bool,
) -> Result<Vec<Entry>> {
    common::no_password(options)?;
    let (mut decoder, name) = open_decoder(path, compression)?;
    let mut prefix = Vec::new();
    decoder.by_ref().take(512).read_to_end(&mut prefix)?;
    if prefix_is_tar(path, &prefix) {
        if check_first(action, listed) {
            let entries = traverse_tar(Cursor::new(prefix).chain(decoder), Action::List, false)?;
            ensure_selection(&entries, action)?;
            return traverse_tar(open_decoder(path, compression)?.0, action, false);
        }
        return traverse_tar(Cursor::new(prefix).chain(decoder), action, false);
    }
    let name = stream_name(path, name, compression)?;
    zipwiz_model::member_path(&name)?;
    let mut data = progress::Reader(Cursor::new(prefix).chain(decoder));
    let size = match action {
        Action::Extract { dest, members } => {
            ensure!(
                members.members().iter().all(|x| x == &name),
                "requested member is not the decompressed stream filename: {name:?}"
            );
            let mut file = common::new_output(dest, &name)?;
            let size = io::copy(&mut data, &mut file)?;
            file.flush()?;
            size
        }
        Action::List | Action::Test => io::copy(&mut data, &mut io::sink())?,
    };
    Ok(vec![Entry {
        name,
        size,
        is_dir: false,
        modified_unix_seconds: None,
    }])
}
