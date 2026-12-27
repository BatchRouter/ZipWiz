use crate::attributes::{self, Attributes};
use crate::{HashWriter, MAX_RAW_BYTES, SpoolFile, disk_full};
use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zipwiz_model::{Entry, Selection, Source, member_path, progress};

const MAX_ENTRIES: usize = 1_000_000;
const MAX_NAME: usize = 32_768;
pub(crate) const MAX_TABLE_BYTES: u64 = 64 << 20;
const BUFFER_SIZE: usize = 64 << 10;
const LOST_BYTES: &str = "the disk lost part of a temporary copy, which can happen when a network disk is full; free some space and try again";

enum Kind {
    File(u64),
    Reference(usize),
    Directory,
}

/// The files of a dense plan, one after the other, with the size and hash of each.
pub(crate) struct Dense {
    pub(crate) file: SpoolFile,
    parts: Vec<(u64, blake3::Hash)>,
}

pub(crate) struct Plan<'a> {
    sources: Vec<&'a Source>,
    table: Vec<u8>,
    pub(crate) spool: Option<Dense>,
    pub(crate) raw_size: u64,
}

impl<'a> Plan<'a> {
    /// `folder` holds the data spool of a dense plan.
    pub(crate) fn build(sources: &'a [Source], dense: bool, folder: Option<&Path>) -> Result<Self> {
        ensure!(sources.len() <= MAX_ENTRIES, "too many archive members");
        validate_names(
            sources
                .iter()
                .map(|source| (source.name.as_str(), source.is_dir)),
        )?;

        let mut logical_bytes = 0;
        let mut with_attributes = Vec::with_capacity(sources.len());
        for source in sources {
            let metadata = fs::symlink_metadata(&source.path)
                .with_context(|| format!("reading source {}", source.path.display()))?;
            ensure!(
                !is_link(&metadata),
                "linked source: {}",
                source.path.display()
            );
            if source.is_dir {
                ensure!(
                    metadata.is_dir() && source.size == 0,
                    "invalid directory source: {}",
                    source.path.display()
                );
            } else {
                ensure!(
                    metadata.is_file() && metadata.len() == source.size,
                    "source type or size changed: {}",
                    source.path.display()
                );
                logical_bytes = bounded_add(logical_bytes, source.size)?;
            }
            with_attributes.push((source, Attributes::from_metadata(&metadata)));
        }

        if dense {
            with_attributes.sort_by_cached_key(|&(source, _)| {
                (extension(source).to_ascii_lowercase(), source.name.as_str())
            });
        } else {
            with_attributes.sort_unstable_by(|a, b| a.0.name.cmp(&b.0.name));
        }
        let sources = with_attributes
            .iter()
            .map(|(source, _)| *source)
            .collect::<Vec<_>>();

        let (kinds, spool, payload_bytes) = if dense {
            let (kinds, spool, size) = spool_deduplicated(&sources, folder)?;
            (kinds, Some(spool), size)
        } else {
            let kinds = sources
                .iter()
                .map(|source| {
                    if source.is_dir {
                        Kind::Directory
                    } else {
                        Kind::File(source.size)
                    }
                })
                .collect();
            (kinds, None, logical_bytes)
        };

        let mut table = Vec::new();
        let mut previous: &[u8] = &[];
        let epoch = with_attributes
            .first()
            .and_then(|(_, attrs)| attrs.seconds())
            .unwrap_or_default();
        write_varint(&mut table, attributes::TABLE_MARKER);
        write_varint(&mut table, sources.len() as u64);
        attributes::write_signed(&mut table, epoch);
        for ((source, attrs), kind) in with_attributes.into_iter().zip(kinds) {
            let name = source.name.as_bytes();
            let prefix = previous
                .iter()
                .zip(name)
                .take_while(|(a, b)| a == b)
                .count();
            let suffix = &name[prefix..];
            write_varint(&mut table, prefix as u64);
            write_varint(&mut table, suffix.len() as u64);
            table.extend_from_slice(suffix);
            let tagged = match kind {
                Kind::File(size) => size << 2,
                Kind::Reference(index) => (index as u64) << 2 | 1,
                Kind::Directory => 2,
            };
            write_varint(&mut table, tagged);
            attrs.write(&mut table, epoch);
            previous = name;
            ensure!(
                table.len() as u64 <= MAX_TABLE_BYTES,
                "archive member table exceeds 64 MiB"
            );
        }
        let raw_size = bounded_add(payload_bytes, table.len() as u64)?;
        Ok(Self {
            sources,
            table,
            spool,
            raw_size,
        })
    }

    pub(crate) fn table(&self) -> &[u8] {
        &self.table
    }

    /// Evenly spaced pieces of the payload that will be compressed (deduplicated spool only),
    /// for choosing a codec. Empty when the plan streams straight from the sources.
    pub(crate) fn sample(&mut self, pieces: u64, piece: usize) -> Result<Vec<u8>> {
        let Some(spool) = &mut self.spool else {
            return Ok(Vec::new());
        };
        let data_size = self.raw_size - self.table.len() as u64;
        let mut out = Vec::new();
        let step = (data_size / pieces.max(1)).max(1);
        let mut buffer = vec![0; piece];
        for index in 0..pieces {
            let start = index * step;
            if start >= data_size {
                break;
            }
            let length = (data_size - start).min(piece as u64) as usize;
            spool.file.seek(SeekFrom::Start(start))?;
            spool.file.read_exact(&mut buffer[..length])?;
            out.extend_from_slice(&buffer[..length]);
        }
        Ok(out)
    }

    pub(crate) fn write_to(&mut self, writer: &mut impl Write) -> Result<()> {
        writer.write_all(&self.table)?;
        if let Some(spool) = &mut self.spool {
            spool.file.rewind()?;
            // The hash in the archive is made from these bytes, so nothing after this would notice
            // that the disk lost some.
            for (size, digest) in &spool.parts {
                let mut hashed = HashWriter::new(&mut *writer);
                // Maximum compresses here for a long time, so a cancel must be able to stop it.
                let mut part = Cancellable((&mut *spool.file).take(*size));
                io::copy(&mut part, &mut hashed)?;
                ensure!(hashed.finish().1 == *digest, LOST_BYTES);
            }
        } else {
            for source in &self.sources {
                if !source.is_dir {
                    copy_source(source, writer)?;
                }
            }
        }
        Ok(())
    }
}

/// Fails once the operation is cancelled. The bytes were counted when they were spooled.
pub(crate) struct Cancellable<R>(pub(crate) R);

impl<R: Read> Read for Cancellable<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        progress::checkpoint()?;
        self.0.read(buffer)
    }
}

fn extension(source: &Source) -> &[u8] {
    if source.is_dir {
        return b"";
    }
    Path::new(&source.name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .as_bytes()
}

fn spool_deduplicated(
    sources: &[&Source],
    folder: Option<&Path>,
) -> Result<(Vec<Kind>, Dense, u64)> {
    let mut spool = SpoolFile::new(folder).context("creating archive data spool")?;
    let mut parts = Vec::new();
    let mut end = 0;
    let mut kinds = Vec::with_capacity(sources.len());
    let mut seen: HashMap<(u64, blake3::Hash), (usize, u64)> = HashMap::new();
    for (index, source) in sources.iter().enumerate() {
        if source.is_dir {
            kinds.push(Kind::Directory);
            continue;
        }
        spool.seek(SeekFrom::Start(end))?;
        let mut writer = HashWriter::new(&mut spool);
        copy_source(source, &mut writer)?;
        let (_, digest) = writer.finish();
        let key = (source.size, digest);
        if let Some(&(reference, start)) = seen.get(&key)
            && equal_regions(&mut spool, start, end, source.size)?
        {
            spool.set_len(end)?;
            kinds.push(Kind::Reference(reference));
        } else {
            seen.entry(key).or_insert((index, end));
            end = bounded_add(end, source.size)?;
            parts.push((source.size, digest));
            kinds.push(Kind::File(source.size));
        }
    }
    Ok((kinds, Dense { file: spool, parts }, end))
}

fn equal_regions(file: &mut File, first: u64, second: u64, size: u64) -> Result<bool> {
    let mut a = vec![0; size.min(BUFFER_SIZE as u64) as usize];
    let mut b = vec![0; a.len()];
    let mut read = 0;
    while read < size {
        let amount = (size - read).min(a.len() as u64) as usize;
        file.seek(SeekFrom::Start(first + read))?;
        file.read_exact(&mut a[..amount])?;
        file.seek(SeekFrom::Start(second + read))?;
        file.read_exact(&mut b[..amount])?;
        if a[..amount] != b[..amount] {
            return Ok(false);
        }
        read += amount as u64;
    }
    Ok(true)
}

pub(crate) fn open_regular(path: &Path) -> Result<File> {
    let original = fs::symlink_metadata(path)?;
    ensure!(
        original.is_file() && !is_link(&original),
        "input must be a regular file: {}",
        path.display()
    );
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let input = options.open(path)?;
    let metadata = input.metadata()?;
    ensure!(
        metadata.is_file() && !is_link(&metadata),
        "input must be a regular file: {}",
        path.display()
    );
    Ok(input)
}

fn copy_source(source: &Source, writer: &mut impl Write) -> Result<()> {
    let mut input = open_regular(&source.path)
        .with_context(|| format!("opening source {}", source.path.display()))?;
    ensure!(
        input.metadata()?.len() == source.size,
        "source size changed: {}",
        source.path.display()
    );
    let copied = io::copy(
        &mut progress::Reader((&mut input).take(source.size)),
        writer,
    )?;
    ensure!(
        copied == source.size && input.read(&mut [0])? == 0,
        "source size changed while reading {}",
        source.path.display()
    );
    Ok(())
}

pub(crate) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn validate_names<'a>(members: impl Iterator<Item = (&'a str, bool)>) -> Result<()> {
    let mut ordered = Vec::new();
    let mut name_bytes = 0;
    for (name, is_dir) in members {
        member_path(name)?;
        name_bytes += name.len() as u64;
        ensure!(
            name_bytes <= MAX_TABLE_BYTES,
            "archive member names exceed 64 MiB"
        );
        // NUL sorts before any legal character, keeping descendants next to their parent.
        use unicode_normalization::UnicodeNormalization;
        let key = name
            .nfc()
            .collect::<String>()
            .to_lowercase()
            .replace('/', "\0");
        ordered.push((key, name, is_dir));
    }
    ordered.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    for pair in ordered.windows(2) {
        let [(first, name_a, dir_a), (second, name_b, _)] = pair else {
            unreachable!("window size is two");
        };
        ensure!(
            first != second,
            "archive member names collide: {name_a:?} and {name_b:?}"
        );
        if !dir_a
            && second
                .strip_prefix(first)
                .is_some_and(|suffix| suffix.starts_with('\0'))
        {
            bail!("file member is also a parent directory: {name_a:?}");
        }
        for ((key_a, key_b), (a, b)) in first
            .split('\0')
            .zip(second.split('\0'))
            .zip(name_a.split('/').zip(name_b.split('/')))
        {
            if key_a != key_b {
                break;
            }
            ensure!(
                a == b,
                "archive paths have conflicting directory spellings: {name_a:?} and {name_b:?}"
            );
        }
    }
    Ok(())
}

fn bounded_add(current: u64, next: u64) -> Result<u64> {
    ensure!(
        next <= MAX_RAW_BYTES - current,
        "archive data exceeds 64 GiB"
    );
    Ok(current + next)
}

pub(crate) fn write_varint(out: &mut Vec<u8>, mut number: u64) {
    while number >= 128 {
        out.push((number as u8 & 127) | 128);
        number >>= 7;
    }
    out.push(number as u8);
}

pub(crate) fn read_varint(input: &mut impl Read) -> Result<u64> {
    let mut answer = 0;
    for shift in (0..64).step_by(7) {
        let mut byte = [0];
        input.read_exact(&mut byte)?;
        let value = u64::from(byte[0] & 127);
        ensure!(value <= u64::MAX >> shift, "archive varint overflow");
        answer |= value << shift;
        if byte[0] < 128 {
            ensure!(shift == 0 || value != 0, "non-canonical archive varint");
            return Ok(answer);
        }
    }
    bail!("archive varint overflow");
}

fn read_index(input: &mut impl Read) -> Result<Vec<(String, Kind, Attributes)>> {
    let first = read_varint(input)?;
    let (count, epoch) = if first == attributes::TABLE_MARKER {
        (read_varint(input)?, Some(attributes::read_signed(input)?))
    } else {
        (first, None)
    };
    let count = usize::try_from(count)?;
    ensure!(count <= MAX_ENTRIES, "too many archive members");
    let mut records = Vec::new();
    let mut previous = Vec::new();
    let mut name_bytes = 0;
    for index in 0..count {
        let prefix = usize::try_from(read_varint(input)?)?;
        let suffix = usize::try_from(read_varint(input)?)?;
        ensure!(
            prefix <= previous.len() && prefix <= MAX_NAME && suffix <= MAX_NAME - prefix,
            "invalid archive name prefix or suffix length"
        );
        previous.resize(prefix + suffix, 0);
        input.read_exact(&mut previous[prefix..])?;
        let name = std::str::from_utf8(&previous)?;
        name_bytes += name.len() as u64;
        ensure!(
            name_bytes <= MAX_TABLE_BYTES,
            "archive member names exceed 64 MiB"
        );
        let value = read_varint(input)?;
        let kind = match value & 3 {
            0 => Kind::File(value >> 2),
            1 => {
                let reference = usize::try_from(value >> 2)?;
                ensure!(reference < index, "invalid forward archive reference");
                Kind::Reference(reference)
            }
            2 if value == 2 => Kind::Directory,
            _ => bail!("invalid archive member kind"),
        };
        let attrs = epoch
            .map(|epoch| Attributes::read(input, epoch))
            .transpose()?
            .unwrap_or_default();
        records.push((name.to_owned(), kind, attrs));
    }
    validate_names(
        records
            .iter()
            .map(|(name, kind, _)| (name.as_str(), matches!(kind, Kind::Directory))),
    )?;
    Ok(records)
}

struct Stored {
    metadata: Entry,
    offset: u64,
    attributes: Attributes,
}

pub(crate) struct Tree {
    raw: Spool,
    digest: blake3::Hash,
    entries: Vec<Stored>,
}

impl Tree {
    /// `raw` holds the decoded bytes that `digest` was made from.
    pub(crate) fn read(
        raw: Spool,
        length: u64,
        digest: blake3::Hash,
        filtered_table_size: Option<u64>,
    ) -> Result<Self> {
        let mut input = BufReader::new(raw).take(MAX_TABLE_BYTES);
        let records = read_index(&mut input).context("validating archive tree")?;
        let mut data = MAX_TABLE_BYTES - input.limit();
        if let Some(expected) = filtered_table_size {
            ensure!(
                data == expected,
                "numeric archive table length does not match"
            );
        }
        let raw = input.into_inner().into_inner();
        let mut entries: Vec<Stored> = Vec::with_capacity(records.len());
        let mut logical_bytes = 0;
        for (name, kind, attributes) in records {
            let (offset, size, is_dir) = match kind {
                Kind::File(size) => {
                    let offset = data;
                    data = bounded_add(data, size)?;
                    (offset, size, false)
                }
                Kind::Reference(index) => {
                    let referenced = &entries[index];
                    ensure!(
                        !referenced.metadata.is_dir,
                        "archive file reference points to a directory"
                    );
                    (referenced.offset, referenced.metadata.size, false)
                }
                Kind::Directory => (0, 0, true),
            };
            logical_bytes = bounded_add(logical_bytes, size)?;
            entries.push(Stored {
                metadata: Entry {
                    name,
                    size,
                    is_dir,
                    modified_unix_seconds: attributes.seconds(),
                },
                offset,
                attributes,
            });
        }
        if filtered_table_size.is_some() {
            ensure!(
                entries
                    .iter()
                    .filter(|entry| entry.metadata.size > 0)
                    .count()
                    == 1,
                "numeric archive must contain exactly one nonempty file"
            );
        }
        ensure!(
            data == length,
            "archive sizes do not match its decoded payload"
        );
        Ok(Self {
            raw,
            digest,
            entries,
        })
    }

    /// The listing in path order, keeping the tree for extraction.
    pub(crate) fn entries(&self) -> Vec<Entry> {
        let mut entries = self
            .entries
            .iter()
            .map(|entry| entry.metadata.clone())
            .collect::<Vec<_>>();
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        entries
    }

    pub(crate) fn list(self) -> Vec<Entry> {
        let mut entries = self
            .entries
            .into_iter()
            .map(|entry| entry.metadata)
            .collect::<Vec<_>>();
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        entries
    }

    pub(crate) fn extract(mut self, dest: &Path, members: &[String]) -> Result<()> {
        for item in members {
            member_path(item)?;
        }
        let members = Selection::new(members);
        let names = self
            .entries
            .iter()
            .map(|entry| entry.metadata.name.as_str());
        if let Some(item) = members.missing(names) {
            bail!("archive member not found: {item:?}");
        }
        // Folders first, in table order, so every parent exists before any file is written.
        let mut directories = Vec::new();
        let mut files = Vec::new();
        let mut made = std::collections::HashSet::new();
        for item in self.entries {
            if !members.contains(&item.metadata.name) {
                continue;
            }
            let target: PathBuf = dest.join(&item.metadata.name);
            let folder = if item.metadata.is_dir {
                target.clone()
            } else {
                target
                    .parent()
                    .context("archive file has no parent")?
                    .to_path_buf()
            };
            if made.insert(folder.clone()) {
                fs::create_dir_all(&folder)?;
            }
            if item.metadata.is_dir {
                directories.push((target, item.attributes));
            } else {
                files.push((target, item.offset, item.metadata.size, item.attributes));
            }
        }
        if let Err(error) = write_files(&self.raw, &files) {
            // The decoded copy may hold the room that the files need.
            if !disk_full(&error) {
                return Err(error);
            }
            for (target, ..) in &files {
                let _ = fs::remove_file(target);
            }
            if self.raw.leave().is_err() {
                progress::checkpoint()?;
                return Err(error);
            }
            self.raw.check(&self.digest)?;
            write_files(&self.raw, &files)?;
        }
        directories.sort_unstable_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        for (path, attributes) in directories {
            attributes.apply(&path)?;
        }
        Ok(())
    }
}

/// Decoded, verified archive bytes. Small payloads stay in memory: on Windows, positional reads
/// from the temporary spool file were the largest cost of extracting many small files (curl,
/// 4,050 files: 1.74 s of writing with the file spool vs 0.95 s without its reads, one thread;
/// 2.37 s vs 0.81 s with eight, because reads on one synchronous handle are serialized).
pub(crate) enum Spool {
    Memory(io::Cursor<Vec<u8>>),
    Disk(SpoolFile),
}

/// Decoded payloads up to this size are held in memory instead of a temporary file.
pub(crate) const MEMORY_SPOOL_LIMIT: u64 = 512 << 20;

impl Spool {
    pub(crate) fn new(decoded_size: u64, folder: Option<&Path>) -> Result<Self> {
        Ok(if decoded_size <= MEMORY_SPOOL_LIMIT {
            Self::Memory(io::Cursor::new(Vec::with_capacity(decoded_size as usize)))
        } else {
            Self::Disk(SpoolFile::new(folder).context("creating decoded archive spool")?)
        })
    }

    fn leave(&mut self) -> io::Result<()> {
        match self {
            Self::Memory(_) => Err(io::Error::other("not on a disk")),
            Self::Disk(file) => file.leave(),
        }
    }

    pub(crate) fn moved(&self) -> bool {
        matches!(self, Self::Disk(file) if file.moved)
    }

    /// Make sure that the disk still holds the bytes that `digest` was made from.
    pub(crate) fn check(&mut self, digest: &blake3::Hash) -> Result<()> {
        self.rewind()?;
        let mut hashed = HashWriter::new(io::sink());
        io::copy(&mut Cancellable(&mut *self), &mut hashed)?;
        ensure!(hashed.finish().1 == *digest, LOST_BYTES);
        self.rewind()?;
        Ok(())
    }

    /// Copy `size` bytes starting at `offset` into `output`, without moving any cursor.
    pub(crate) fn copy_range(
        &self,
        offset: u64,
        size: u64,
        output: &mut File,
        buffer: &mut [u8],
    ) -> Result<()> {
        match self {
            Self::Memory(data) => {
                let data = data.get_ref();
                let start = usize::try_from(offset)?;
                let end = start
                    .checked_add(usize::try_from(size)?)
                    .filter(|&end| end <= data.len())
                    .context("archive spool ended during extraction")?;
                output.write_all(&data[start..end])?;
            }
            Self::Disk(file) => {
                let mut done = 0u64;
                while done < size {
                    let want = (size - done).min(buffer.len() as u64) as usize;
                    let got = read_at(file, &mut buffer[..want], offset + done)?;
                    ensure!(got > 0, "archive spool ended during extraction");
                    output.write_all(&buffer[..got])?;
                    done += got as u64;
                }
            }
        }
        Ok(())
    }
}

impl Read for Spool {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Memory(data) => data.read(buf),
            Self::Disk(file) => file.read(buf),
        }
    }
}

impl Write for Spool {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Memory(data) => data.write(buf),
            Self::Disk(file) => file.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Memory(data) => data.flush(),
            Self::Disk(file) => file.flush(),
        }
    }
}

impl Seek for Spool {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match self {
            Self::Memory(data) => data.seek(position),
            Self::Disk(file) => file.seek(position),
        }
    }
}

/// Write the verified spool's files on several threads. Small-file extraction is bound by
/// per-file create/close latency, not by bytes, so files are written in parallel.
fn write_files(raw: &Spool, files: &[(PathBuf, u64, u64, Attributes)]) -> Result<()> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 8)
        .min(files.len().max(1));
    // Work goes out as runs of up to RUN files that share a parent folder, so threads mostly
    // create files in different folders at the same time.
    const RUN: usize = 32;
    let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
    let mut start = 0;
    for i in 1..=files.len() {
        if i == files.len() || i - start == RUN || files[i].0.parent() != files[start].0.parent() {
            runs.push(start..i);
            start = i;
        }
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let first_error: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut buffer = Vec::new();
                while !failed.load(Relaxed) {
                    let Some(run) = runs.get(next.fetch_add(1, Relaxed)) else {
                        return;
                    };
                    for (target, offset, size, attributes) in &files[run.clone()] {
                        if let Err(error) =
                            write_one(raw, target, *offset, *size, *attributes, &mut buffer)
                        {
                            failed.store(true, Relaxed);
                            first_error.lock().expect("error slot").get_or_insert(error);
                            return;
                        }
                    }
                }
            });
        }
    });
    match first_error.into_inner().expect("error slot") {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn write_one(
    raw: &Spool,
    target: &Path,
    offset: u64,
    size: u64,
    attributes: Attributes,
    buffer: &mut Vec<u8>,
) -> Result<()> {
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(target)
        .with_context(|| format!("creating extracted member {}", target.display()))?;
    if size > 0 {
        // Pre-size the new file instead of growing it write by write.
        output.set_len(size)?;
    }
    if matches!(raw, Spool::Disk(_)) && buffer.is_empty() {
        buffer.resize(256 << 10, 0);
    }
    raw.copy_range(offset, size, &mut output, buffer)?;
    progress::advance(size)?;
    // Times (and Unix modes) through the open handle: no second open of the new file.
    attributes.apply_to_file(&output, target)
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}
