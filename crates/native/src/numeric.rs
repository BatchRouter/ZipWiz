use crate::{Encoder, HashWriter};
use anyhow::{Context, Result, ensure};
use std::io::{self, Read, Seek, SeekFrom, Write};
use zipwiz_model::{Options, Preset, Source, progress};

const RECORD_BYTES: u64 = 16;
const SAMPLE_BYTES: u64 = 64 << 10;
const MIN_SAMPLE_BYTES: u64 = 4 << 10;

pub(crate) const TAG: u8 = 3;

pub(crate) struct Candidate<'a> {
    source: &'a Source,
    pub(crate) level: i32,
}

fn level(options: &Options) -> Option<i32> {
    match options.preset {
        Preset::Quick => None,
        Preset::Standard => Some(options.level.unwrap_or(3)),
        Preset::Maximum => Some(16),
    }
}

fn wins(data: &[u8], ordinary: Encoder, level: i32) -> Result<bool> {
    if !zipwiz_numeric::should_apply(data)? {
        return Ok(false);
    }
    let plain = ordinary.sample(data)?;
    let filtered = filtered_size(data, level)?;
    Ok((filtered + 4) * 100 < plain * 90)
}

fn filtered_size(data: &[u8], level: i32) -> Result<u64> {
    let count = Encoder::Zstd(level).write(crate::Counter::default(), None, |writer| {
        zipwiz_numeric::encode(data, writer, data.len() as u64)
    })?;
    Ok(count.0)
}

pub(crate) fn sample(data: &[u8], ordinary: Encoder, options: &Options) -> Result<Option<u64>> {
    let Some(level) = level(options) else {
        return Ok(None);
    };
    let length = data.len() as u64;
    if length < MIN_SAMPLE_BYTES || !length.is_multiple_of(RECORD_BYTES) {
        return Ok(None);
    }
    let sample = &data[..length.min(SAMPLE_BYTES) as usize];
    if wins(sample, ordinary, level)? {
        return Ok(Some(filtered_size(data, level)? + 4));
    }
    Ok(None)
}

pub(crate) fn choose<'a>(
    sources: &'a [Source],
    ordinary: Encoder,
    options: &Options,
) -> Result<Option<Candidate<'a>>> {
    let Some(level) = level(options) else {
        return Ok(None);
    };
    let mut regular = sources
        .iter()
        .filter(|source| !source.is_dir && source.size > 0);
    let Some(source) = regular.next() else {
        return Ok(None);
    };
    if regular.next().is_some()
        || source.size < MIN_SAMPLE_BYTES
        || !source.size.is_multiple_of(RECORD_BYTES)
    {
        return Ok(None);
    }
    let mut file = crate::tree::open_regular(&source.path)?;
    ensure!(
        file.metadata()?.len() == source.size,
        "source size changed: {}",
        source.path.display()
    );
    let sample_size = source.size.min(SAMPLE_BYTES);
    let last = source.size - sample_size;
    let middle = (last / 2) / RECORD_BYTES * RECORD_BYTES;
    let mut sample = vec![0; sample_size as usize];
    let mut previous = None;
    for offset in [0, middle, last] {
        if previous == Some(offset) {
            continue;
        }
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut sample)?;
        if !wins(&sample, ordinary, level)? {
            return Ok(None);
        }
        previous = Some(offset);
    }
    Ok(Some(Candidate { source, level }))
}

struct DigestReader<'a, R> {
    input: R,
    digest: &'a mut blake3::Hasher,
}

impl<R: Read> Read for DigestReader<'_, R> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let amount = self.input.read(data)?;
        self.digest.update(&data[..amount]);
        Ok(amount)
    }
}

impl Candidate<'_> {
    pub(crate) fn write_to(&self, output: &mut dyn Write, table: &[u8]) -> Result<blake3::Hash> {
        output.write_all(&u32::try_from(table.len())?.to_le_bytes())?;
        output.write_all(table)?;
        let mut digest = blake3::Hasher::new();
        digest.update(table);
        let mut input = crate::tree::open_regular(&self.source.path)?;
        ensure!(
            input.metadata()?.len() == self.source.size,
            "source size changed: {}",
            self.source.path.display()
        );
        let reader = DigestReader {
            input: &mut input,
            digest: &mut digest,
        };
        zipwiz_numeric::encode(progress::Reader(reader), output, self.source.size)
            .context("encoding numeric records")?;
        ensure!(
            input.read(&mut [0])? == 0,
            "source grew while encoding numeric records"
        );
        Ok(digest.finalize())
    }
}

pub(crate) fn decode(
    mut input: impl Read,
    output: &mut HashWriter<crate::tree::Spool>,
    raw_size: u64,
) -> Result<u64> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let table_size = u64::from(u32::from_le_bytes(header));
    ensure!(
        (1..=crate::tree::MAX_TABLE_BYTES).contains(&table_size) && table_size < raw_size,
        "invalid numeric archive table length"
    );
    ensure!(
        io::copy(&mut (&mut input).take(table_size), output)? == table_size,
        "truncated numeric archive table"
    );
    zipwiz_numeric::decode(&mut input, output, raw_size - table_size)
        .context("decoding numeric records")?;
    ensure!(
        input.read(&mut [0])? == 0,
        "numeric archive contains trailing bytes"
    );
    Ok(table_size)
}
