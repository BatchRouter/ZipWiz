//! The native, streaming ZipWiz archive format.

mod attributes;
mod numeric;
mod tree;

use age::{DecryptError, Decryptor, Encryptor, Identity, Recipient, scrypt, secrecy::SecretString};
use anyhow::{Context, Result, bail, ensure};
use liblzma::stream::{Check, Filters, LzmaOptions, PRESET_EXTREME, Stream};
use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::Path;
use zipwiz_model::{Entry, Options, Preset, Source, progress};

pub const MAGIC: [u8; 8] = [0x5a, 0x57, 0x5a, 0x1a, 0x42, 0x52, 0x01, 0x0a];
pub(crate) const MAX_RAW_BYTES: u64 = 64 << 30;
const MAX_ARCHIVE_BYTES: u64 = MAX_RAW_BYTES + (1 << 30);
const AGE_PASSPHRASE: u8 = 1;
const SCRYPT_CREATE_LOG_N: u8 = 17;
const SCRYPT_MAX_LOG_N: u8 = 18;
const MAX_AGE_HEADER_BYTES: usize = 64 << 10;
const MAX_XZ_DECODER_MEMORY: u64 = 128 << 20;
const MAX_ZSTD_WINDOW_LOG: u32 = 27;

const PPMD_TAG: u8 = 4;
/// PPMd model order used by Maximum for text-like payloads. On the curl, Nushell and ripgrep
/// fixtures order 48 was within 0.3% of the best of 24/32/48/64.
const PPMD_ORDER: u32 = 48;
/// Upper bound on PPMd model memory, for writing and for accepting archives. The decoder
/// needs the same memory as the encoder.
const MAX_PPMD_MEMORY_MIB: u32 = 1024;

#[derive(Clone, Copy)]
enum Encoder {
    Zstd(i32),
    Xz(u32),
    /// PPMd variant H (the 7z variant) with order and model memory in MiB.
    Ppmd {
        order: u32,
        memory_mib: u32,
    },
}

/// Model memory for a payload: PPMd's ratio keeps improving with memory well past the input
/// size (curl, 17.6 MB: 2,019,389 B at 256 MiB vs 1,930,474 B at 1 GiB), so give it about
/// 64 bytes per input byte, between 16 MiB and the cap.
fn ppmd_memory_mib(raw_size: u64) -> u32 {
    let wanted = raw_size.saturating_mul(64) >> 20;
    wanted.clamp(16, u64::from(MAX_PPMD_MEMORY_MIB)) as u32
}

/// Share of bytes that look like text (ASCII printable, whitespace, or UTF-8 continuation and
/// lead bytes). Source code and documents sit above 0.95; executables and media far below.
fn text_share(sample: &[u8]) -> f64 {
    if sample.is_empty() {
        return 0.0;
    }
    let texty = sample
        .iter()
        .filter(|&&b| matches!(b, b'\t' | b'\n' | b'\r' | 0x20..=0x7e | 0x80..=0xf4))
        .count();
    texty as f64 / sample.len() as f64
}

/// Maximum's codec: PPMd for text-like payloads, LZMA2 otherwise. Clear cases are decided by
/// the byte mix; mixed payloads by compressing the sample both ways.
fn choose_maximum(plan: &mut tree::Plan, lzma: Encoder) -> Result<Encoder> {
    let sample = plan.sample(8, 128 << 10)?;
    if sample.len() < 4096 {
        return Ok(lzma);
    }
    let ppmd = Encoder::Ppmd {
        order: PPMD_ORDER,
        memory_mib: ppmd_memory_mib(plan.raw_size),
    };
    let share = text_share(&sample);
    if share >= 0.95 {
        return Ok(ppmd);
    }
    if share < 0.60 {
        return Ok(lzma);
    }
    let trial = Encoder::Ppmd {
        order: PPMD_ORDER,
        memory_mib: ppmd_memory_mib(sample.len() as u64),
    };
    Ok(if trial.sample(&sample)? < lzma.sample(&sample)? {
        ppmd
    } else {
        lzma
    })
}

impl Encoder {
    fn choose(options: &Options) -> Result<Self> {
        match options.preset {
            Preset::Maximum => {
                let level = options.level.unwrap_or(9);
                ensure!(
                    (0..=9).contains(&level),
                    "Maximum LZMA2 level must be in 0..=9"
                );
                Ok(Self::Xz(level as u32))
            }
            preset => {
                let level = options
                    .level
                    .unwrap_or(if preset == Preset::Quick { 1 } else { 3 });
                ensure!(
                    (-7..=22).contains(&level),
                    "Zstandard level must be in -7..=22"
                );
                Ok(Self::Zstd(level))
            }
        }
    }

    fn tag(self) -> u8 {
        match self {
            Self::Zstd(_) => 1,
            Self::Xz(_) => 2,
            Self::Ppmd { .. } => PPMD_TAG,
        }
    }

    fn write<W: Write>(
        self,
        output: W,
        size: Option<u64>,
        write_payload: impl FnOnce(&mut dyn Write) -> Result<()>,
    ) -> Result<W> {
        match self {
            Self::Zstd(level) => {
                let mut encoder = zstd::stream::write::Encoder::new(output, level)?;
                encoder.set_pledged_src_size(size)?;
                write_payload(&mut encoder)?;
                Ok(encoder.finish()?)
            }
            Self::Xz(level) => {
                let mut options = LzmaOptions::new_preset(level | PRESET_EXTREME)?;
                // Short payloads cannot benefit from history larger than their entire length.
                let dictionary = size
                    .unwrap_or(32 << 20)
                    .clamp(4096, 32 << 20)
                    .next_power_of_two();
                options.dict_size(dictionary as u32).position_bits(0);
                let mut filters = Filters::new();
                filters.lzma2(&options);
                let stream = Stream::new_stream_encoder(&filters, Check::None)?;
                let mut encoder = liblzma::write::XzEncoder::new_stream(output, stream);
                write_payload(&mut encoder)?;
                Ok(encoder.finish()?)
            }
            Self::Ppmd { order, memory_mib } => {
                // Stream parameters: order (1 byte) and model memory in MiB (4 bytes, LE).
                // The range coder emits single bytes: buffer them.
                let mut output = io::BufWriter::with_capacity(256 << 10, output);
                output.write_all(&[order as u8])?;
                output.write_all(&memory_mib.to_le_bytes())?;
                let mut encoder = ppmd_rust::Ppmd7Encoder::new(output, order, memory_mib << 20)
                    .map_err(|error| anyhow::anyhow!("starting PPMd encoder: {error:?}"))?;
                write_payload(&mut encoder)?;
                encoder
                    .finish(true)?
                    .into_inner()
                    .map_err(|error| error.into_error().into())
            }
        }
    }
}

pub(crate) struct HashWriter<W> {
    output: W,
    hash: blake3::Hasher,
}

impl<W> HashWriter<W> {
    pub(crate) fn new(output: W) -> Self {
        Self {
            output,
            hash: blake3::Hasher::new(),
        }
    }

    pub(crate) fn finish(self) -> (W, blake3::Hash) {
        (self.output, self.hash.finalize())
    }
}

impl<W: Write> Write for HashWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let written = self.output.write(data)?;
        self.hash.update(&data[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[derive(Default)]
pub(crate) struct Counter(u64);

impl Write for Counter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 += data.len() as u64;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Encoder {
    fn sample(self, data: &[u8]) -> Result<u64> {
        let count = self.write(Counter::default(), Some(data.len() as u64), |writer| {
            writer.write_all(data)?;
            Ok(())
        })?;
        Ok(count.0)
    }
}

/// Estimate native codec output for an independent sample. File metadata and
/// cross-file matches are outside this estimate.
pub fn sample_size(data: &[u8], options: &Options) -> Result<u64> {
    let encoder = Encoder::choose(options)?;
    if let Some(size) = numeric::sample(data, encoder, options)? {
        return Ok(size);
    }
    encoder.sample(data)
}

/// Estimate the ordinary codec for a sample from a multi-file archive.
pub fn sample_size_unfiltered(data: &[u8], options: &Options) -> Result<u64> {
    Encoder::choose(options)?.sample(data)
}

/// Create a complete archive at a new path. The file is staged in its parent
/// directory and is published only once compression and encryption finish.
pub fn create(archive: &Path, sources: &[Source], options: &Options) -> Result<()> {
    let password = options.password.as_deref();
    ensure!(
        password.is_none_or(|value| !value.is_empty()),
        "an archive password cannot be empty"
    );
    let encoder = Encoder::choose(options)?;
    let parent = folder_of(archive);
    ensure!(
        !archive.exists(),
        "archive already exists: {}",
        archive.display()
    );
    // The spools are not encrypted, so they stay off the disk that a protected archive goes to.
    let spools = password.is_none().then_some(parent);
    let filter = numeric::choose(sources, encoder, options)?;
    let mut plan = tree::Plan::build(
        sources,
        filter.is_none() && matches!(encoder, Encoder::Xz(_)),
        spools,
    )?;
    let raw_size = plan.raw_size;
    // Maximum without an explicit LZMA2 level picks PPMd or LZMA2 from the payload itself.
    let encoder =
        if filter.is_none() && matches!(encoder, Encoder::Xz(_)) && options.level.is_none() {
            choose_maximum(&mut plan, encoder)?
        } else {
            encoder
        };
    let mut compressed = SpoolFile::new(spools).context("creating compressed archive spool")?;
    let (tag, digest) = if let Some(filter) = filter {
        let mut digest = None;
        Encoder::Zstd(filter.level).write(&mut compressed, None, |writer| {
            digest = Some(filter.write_to(writer, plan.table())?);
            Ok(())
        })?;
        (
            numeric::TAG,
            digest.context("numeric encoder produced no digest")?,
        )
    } else {
        let mut digest = None;
        encoder.write(&mut compressed, Some(raw_size), |writer| {
            let mut hashed = HashWriter::new(writer);
            plan.write_to(&mut hashed)?;
            digest = Some(hashed.finish().1);
            Ok(())
        })?;
        (
            encoder.tag(),
            digest.context("archive encoder produced no digest")?,
        )
    };
    let compressed_size = compressed.stream_position()?;
    ensure!(
        (1..=MAX_ARCHIVE_BYTES).contains(&compressed_size),
        "compressed archive exceeds its limit"
    );
    drop(plan);

    let seal = |compressed: &mut File| {
        compressed.rewind()?;
        let staging = tempfile::NamedTempFile::new_in(parent).context("staging the new archive")?;
        write_archive(
            staging,
            password,
            tag,
            raw_size,
            compressed_size,
            digest,
            compressed,
        )
    };
    let staging = match seal(&mut compressed) {
        // The spool may hold the room that the archive needs.
        Err(error) if disk_full(&error) => {
            if compressed.leave().is_err() {
                progress::checkpoint()?;
                return Err(error);
            }
            seal(&mut compressed)
        }
        result => result,
    }?;
    ensure!(
        staging.as_file().metadata()?.len() <= MAX_ARCHIVE_BYTES,
        "archive exceeds its file size limit"
    );
    staging.as_file().sync_all()?;
    zipwiz_model::persist_new(staging.into_temp_path(), archive)
        .with_context(|| format!("publishing archive {}", archive.display()))?;
    Ok(())
}

fn write_archive(
    mut staging: tempfile::NamedTempFile,
    password: Option<&str>,
    tag: u8,
    raw_size: u64,
    compressed_size: u64,
    digest: blake3::Hash,
    compressed: &mut File,
) -> Result<tempfile::NamedTempFile> {
    staging.write_all(&MAGIC)?;
    staging.write_all(&[if password.is_some() {
        AGE_PASSPHRASE
    } else {
        0
    }])?;
    if let Some(password) = password {
        let mut recipient = scrypt::Recipient::new(SecretString::from(password.to_owned()));
        recipient.set_work_factor(SCRYPT_CREATE_LOG_N);
        let encryptor = Encryptor::with_recipients(std::iter::once(&recipient as &dyn Recipient))?;
        let mut encrypted = encryptor.wrap_output(&mut staging)?;
        write_body(
            &mut encrypted,
            tag,
            raw_size,
            compressed_size,
            digest,
            compressed,
        )?;
        encrypted.finish()?;
    } else {
        write_body(
            &mut staging,
            tag,
            raw_size,
            compressed_size,
            digest,
            compressed,
        )?;
    }
    Ok(staging)
}

fn disk_full(error: &anyhow::Error) -> bool {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|cause| {
            matches!(
                cause.kind(),
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
            )
        })
}

/// An unnamed temporary file for bytes on their way into or out of an archive. The system's
/// temporary folder is often held in memory, so the file starts in a folder near the output. It
/// moves when that disk is full or, like FAT, cannot hold a file of this size.
///
/// A network disk can accept bytes and lose them when it turns out to be full. So the content has
/// to be checked against a hash once the file has `moved`.
pub(crate) struct SpoolFile {
    file: File,
    near: bool,
    moved: bool,
}

impl SpoolFile {
    /// Without a folder, or when it cannot be written, the file starts in the system's temporary
    /// folder.
    pub(crate) fn new(folder: Option<&Path>) -> io::Result<Self> {
        if let Some(file) = folder.and_then(|folder| tempfile::tempfile_in(folder).ok()) {
            return Ok(Self {
                file,
                near: true,
                moved: false,
            });
        }
        Ok(Self {
            file: tempfile::tempfile()?,
            near: false,
            moved: false,
        })
    }

    /// Move to the system's temporary folder, and keep the position. Fails when already there.
    pub(crate) fn leave(&mut self) -> io::Result<()> {
        if !self.near {
            return Err(io::Error::other("already in the temporary folder"));
        }
        let position = self.file.stream_position()?;
        let length = self.file.metadata()?.len();
        self.file.rewind()?;
        let mut file = tempfile::tempfile()?;
        if io::copy(&mut tree::Cancellable((&self.file).take(length)), &mut file)? != length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        file.seek(io::SeekFrom::Start(position))?;
        *self = Self {
            file,
            near: false,
            moved: true,
        };
        Ok(())
    }
}

impl std::ops::Deref for SpoolFile {
    type Target = File;
    fn deref(&self) -> &File {
        &self.file
    }
}

impl std::ops::DerefMut for SpoolFile {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.file
    }
}

impl Write for SpoolFile {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        use io::ErrorKind::{FileTooLarge, QuotaExceeded, StorageFull};
        let error = match self.file.write(data) {
            Err(error) if matches!(error.kind(), FileTooLarge | QuotaExceeded | StorageFull) => {
                error
            }
            result => return result,
        };
        if self.near {
            if self.leave().is_ok() {
                return self.write(data);
            }
            progress::checkpoint()?;
            return Err(error);
        }
        let folder = std::env::temp_dir();
        let message = format!(
            "no room in the temporary folder {}: {error}",
            folder.display()
        );
        Err(io::Error::new(error.kind(), message))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The folder that holds `path`.
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn write_body(
    output: &mut impl Write,
    tag: u8,
    raw_size: u64,
    compressed_size: u64,
    digest: blake3::Hash,
    compressed: &mut File,
) -> Result<()> {
    output.write_all(&[tag])?;
    output.write_all(&raw_size.to_le_bytes())?;
    output.write_all(&compressed_size.to_le_bytes())?;
    output.write_all(digest.as_bytes())?;
    ensure!(
        io::copy(compressed, output)? == compressed_size,
        "compressed spool was truncated"
    );
    Ok(())
}

/// Report whether the outer native header marks a passphrase archive.
pub fn is_encrypted(archive: &Path) -> Result<bool> {
    let (_, encrypted) = open_archive(archive)?;
    Ok(encrypted)
}

fn open_archive(archive: &Path) -> Result<(File, bool)> {
    let mut input = tree::open_regular(archive)
        .with_context(|| format!("opening archive {}", archive.display()))?;
    ensure!(
        input.metadata()?.len() <= MAX_ARCHIVE_BYTES,
        "archive exceeds its file size limit"
    );
    let mut header = [0; 9];
    input
        .read_exact(&mut header)
        .context("reading native archive signature")?;
    ensure!(
        header[..8] == MAGIC,
        "not a supported ZipWiz native archive"
    );
    match header[8] {
        0 => Ok((input, false)),
        AGE_PASSPHRASE => Ok((input, true)),
        _ => bail!("unknown native archive flags"),
    }
}

struct HeaderReader<'a, R> {
    input: R,
    remaining: &'a Cell<Option<usize>>,
}

impl<R: Read> Read for HeaderReader<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let Some(remaining) = self.remaining.get() else {
            return self.input.read(output);
        };
        if output.is_empty() {
            return Ok(0);
        }
        if remaining == 0 {
            return Err(io::Error::other("password envelope header exceeds 64 KiB"));
        }
        let limit = output.len().min(remaining);
        let length = self.input.read(&mut output[..limit])?;
        self.remaining.set(Some(remaining - length));
        Ok(length)
    }
}

/// The decoded copy of a large archive goes beside `dest`, where its files will go. Without one it
/// goes beside the archive, but never when that is protected.
fn read_archive(archive: &Path, options: &Options, dest: Option<&Path>) -> Result<tree::Tree> {
    let (input, encrypted) = open_archive(archive)?;
    if !encrypted {
        return read_body(input, Some(folder_of(dest.unwrap_or(archive))));
    }
    let password = options
        .password
        .as_deref()
        .filter(|value| !value.is_empty())
        .context("this archive requires a password")?;
    // The unbuffered age constructor reads exactly its header and nonce.
    // Buffer the underlying file to keep these small reads cheap.
    let remaining = Cell::new(Some(MAX_AGE_HEADER_BYTES));
    let input = HeaderReader {
        input: BufReader::new(input),
        remaining: &remaining,
    };
    let decryptor = Decryptor::new(input).context("invalid ZipWiz password envelope")?;
    ensure!(
        decryptor.is_scrypt(),
        "ZipWiz requires a passphrase-encrypted age payload"
    );
    remaining.set(None);
    let mut identity = scrypt::Identity::new(SecretString::from(password.to_owned()));
    identity.set_max_work_factor(SCRYPT_MAX_LOG_N);
    let plaintext = match decryptor.decrypt(std::iter::once(&identity as &dyn Identity)) {
        Err(DecryptError::ExcessiveWork { required, .. }) => {
            bail!(
                "archive requires scrypt work factor {required}, above the ZipWiz limit of {SCRYPT_MAX_LOG_N}"
            );
        }
        result => result.context("could not open encrypted archive with the supplied password")?,
    };
    read_body(plaintext, dest.map(folder_of)).context("validating encrypted archive")
}

fn read_body(mut input: impl Read, folder: Option<&Path>) -> Result<tree::Tree> {
    let mut header = [0; 49];
    input
        .read_exact(&mut header)
        .context("reading native payload header")?;
    let raw_size = u64::from_le_bytes(header[1..9].try_into()?);
    let compressed_size = u64::from_le_bytes(header[9..17].try_into()?);
    ensure!(
        (1..=MAX_RAW_BYTES).contains(&raw_size),
        "invalid decoded archive size"
    );
    ensure!(
        (1..=MAX_ARCHIVE_BYTES).contains(&compressed_size),
        "invalid compressed archive size"
    );
    progress::add_total(raw_size);

    let mut spool = HashWriter::new(tree::Spool::new(raw_size, folder)?);
    let mut compressed = BufReader::with_capacity(64 << 10, (&mut input).take(compressed_size));
    let mut filtered_table_size = None;
    let written = match header[0] {
        1 => {
            let mut decoder =
                zstd::stream::read::Decoder::with_buffer(&mut compressed)?.single_frame();
            decoder.window_log_max(MAX_ZSTD_WINDOW_LOG)?;
            copy_bounded(progress::Reader(&mut decoder), &mut spool, raw_size)?
        }
        2 => {
            let stream = Stream::new_stream_decoder(MAX_XZ_DECODER_MEMORY, 0)?;
            let mut decoder = liblzma::bufread::XzDecoder::new_stream(&mut compressed, stream);
            copy_bounded(progress::Reader(&mut decoder), &mut spool, raw_size)?
        }
        PPMD_TAG => {
            let mut parameters = [0; 5];
            compressed
                .read_exact(&mut parameters)
                .context("reading PPMd stream parameters")?;
            let order = u32::from(parameters[0]);
            let memory_mib = u32::from_le_bytes(parameters[1..].try_into()?);
            ensure!(
                (ppmd_rust::PPMD7_MIN_ORDER..=ppmd_rust::PPMD7_MAX_ORDER).contains(&order),
                "invalid PPMd model order"
            );
            ensure!(
                (1..=MAX_PPMD_MEMORY_MIB).contains(&memory_mib),
                "PPMd model memory exceeds the ZipWiz limit of {MAX_PPMD_MEMORY_MIB} MiB"
            );
            let mut decoder =
                ppmd_rust::Ppmd7Decoder::new(&mut compressed, order, memory_mib << 20)
                    .map_err(|error| anyhow::anyhow!("starting PPMd decoder: {error:?}"))?;
            let copied = io::copy(
                &mut progress::Reader((&mut decoder).take(raw_size)),
                &mut spool,
            )?;
            // The writer ends the stream with an end marker; reading on must find it.
            ensure!(
                decoder.read(&mut [0])? == 0,
                "decoded archive exceeds its declared size"
            );
            copied
        }
        numeric::TAG => {
            let mut decoder =
                zstd::stream::read::Decoder::with_buffer(&mut compressed)?.single_frame();
            decoder.window_log_max(MAX_ZSTD_WINDOW_LOG)?;
            filtered_table_size = Some(numeric::decode(
                progress::Reader(decoder),
                &mut spool,
                raw_size,
            )?);
            raw_size
        }
        _ => bail!("unknown native compression codec"),
    };
    ensure!(
        written == raw_size,
        "decoded archive size does not match its header"
    );
    ensure!(
        compressed.get_ref().limit() == 0 && compressed.buffer().is_empty(),
        "compressed payload has an invalid length or trailing bytes"
    );
    ensure!(
        input.read(&mut [0])? == 0,
        "archive contains trailing bytes"
    );
    let (mut spool, actual_digest) = spool.finish();
    ensure!(
        actual_digest.as_bytes() == &header[17..],
        "ZipWiz archive integrity check failed"
    );
    ensure!(
        spool.stream_position()? == raw_size,
        "decoded archive spool has an invalid size"
    );
    spool.rewind()?;
    if spool.moved() {
        spool.check(&actual_digest)?;
    }
    tree::Tree::read(spool, raw_size, actual_digest, filtered_table_size)
}

fn copy_bounded(mut reader: impl Read, output: &mut impl Write, limit: u64) -> Result<u64> {
    let copied = io::copy(&mut (&mut reader).take(limit), output)?;
    // Read one byte beyond the limit without writing it to the spool. This also
    // drives the decoder through any checksum or frame trailer.
    ensure!(
        reader.read(&mut [0])? == 0,
        "decoded archive exceeds its declared size"
    );
    Ok(copied)
}

/// Fully verify the archive, then return its entries in path order.
pub fn list(archive: &Path, options: &Options) -> Result<Vec<Entry>> {
    Ok(read_archive(archive, options, None)?.list())
}

/// Verify before writing into the engine's empty, private staging directory.
pub fn extract(archive: &Path, dest: &Path, members: &[String], options: &Options) -> Result<()> {
    check_destination(dest)?;
    let verified = read_archive(archive, options, Some(dest))?;
    check_destination(dest)?;
    verified.extract(dest, members)
}

/// Decode and verify once, let the caller check the listing, then extract. Returns the listing
/// in path order. Equivalent to `list` followed by `extract`, at the cost of one decode
/// instead of two (a PPMd payload with a 1 GiB model takes ~2.3 s to decode for curl).
pub fn extract_checked(
    archive: &Path,
    dest: &Path,
    members: &[String],
    options: &Options,
    check: impl FnOnce(&[Entry]) -> Result<()>,
) -> Result<Vec<Entry>> {
    check_destination(dest)?;
    let verified = read_archive(archive, options, Some(dest))?;
    let entries = verified.entries();
    check(&entries)?;
    check_destination(dest)?;
    verified.extract(dest, members)?;
    Ok(entries)
}

fn check_destination(dest: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(dest)
        .with_context(|| format!("opening extraction directory {}", dest.display()))?;
    ensure!(
        metadata.is_dir() && !tree::is_link(&metadata),
        "extraction destination must be a regular directory"
    );
    ensure!(
        fs::read_dir(dest)?.next().is_none(),
        "native extraction needs an empty staging directory"
    );
    Ok(())
}

/// Fully validate the archive, including its payload and member table.
pub fn test(archive: &Path, options: &Options) -> Result<()> {
    read_archive(archive, options, None)?;
    Ok(())
}

#[cfg(test)]
mod tests;
