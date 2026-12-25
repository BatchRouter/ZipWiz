use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempPath};
use zipwiz_model::mark::{Mark, Note};
use zipwiz_model::{persist_new, progress};

use crate::layout::Unit;

pub(crate) const BUFFER_BYTES: usize = 64 * 1024;

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

pub(crate) fn ensure_new(path: &Path) -> Result<()> {
    ensure!(path.file_name().is_some(), "output needs a file name");
    match fs::symlink_metadata(path) {
        Ok(_) => anyhow::bail!("output already exists: {}", path.display()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

fn is_regular(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_file()
    }
}

pub(crate) fn open_optional(path: &Path) -> Result<Option<File>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("inspect {}", path.display())),
    };
    ensure!(
        is_regular(&metadata),
        "expected a regular file at {}",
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
    let file = options
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    ensure!(
        is_regular(&file.metadata()?),
        "expected a regular file at {}",
        path.display()
    );
    Ok(Some(file))
}

pub(crate) fn open_regular(path: &Path) -> Result<File> {
    open_optional(path)?.with_context(|| format!("file is missing: {}", path.display()))
}

pub(crate) fn close_staged(mut temp: NamedTempFile) -> Result<TempPath> {
    temp.as_file_mut().flush()?;
    temp.as_file().sync_all().context("sync staged output")?;
    Ok(temp.into_temp_path())
}

pub(crate) fn publish_staged(temp: TempPath, path: &Path) -> Result<()> {
    persist_new(temp, path).with_context(|| format!("publish new file {}", path.display()))?;
    Ok(())
}

pub(crate) fn publish(temp: NamedTempFile, path: &Path, mark: &Mark) -> Result<Note> {
    let staged = close_staged(temp)?;
    mark.apply(&staged)?;
    progress::checkpoint()?;
    publish_staged(staged, path)?;
    Ok(mark.note())
}

#[derive(Default)]
pub(crate) struct PublishedParts(Vec<PathBuf>);

impl PublishedParts {
    pub(crate) fn push(&mut self, path: PathBuf) {
        self.0.push(path);
    }

    pub(crate) fn commit(mut self) {
        self.0.clear();
    }
}

impl Drop for PublishedParts {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

pub(crate) struct FileRange {
    pub(crate) file: File,
    pub(crate) start: u64,
    pub(crate) bytes: u64,
}

impl FileRange {
    pub(crate) fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> Result<()> {
        self.file.seek(SeekFrom::Start(self.start + offset))?;
        self.file.read_exact(buffer)?;
        Ok(())
    }

    pub(crate) fn stream(
        &mut self,
        buffer: &mut [u8],
        consume: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<Unit> {
        self.file.seek(SeekFrom::Start(self.start))?;
        hash_stream(&mut self.file, self.bytes, buffer, consume)
    }

    pub(crate) fn matches(&mut self, expected: &Unit, buffer: &mut [u8]) -> Result<bool> {
        if self.bytes != expected.bytes {
            return Ok(false);
        }
        let actual = self.stream(buffer, |_| Ok(()))?;
        Ok(actual.sha256 == expected.sha256)
    }
}

pub(crate) fn hash_stream(
    reader: &mut File,
    bytes: u64,
    buffer: &mut [u8],
    mut consume: impl FnMut(&[u8]) -> Result<()>,
) -> Result<Unit> {
    let mut remaining = bytes;
    let mut hash = Sha256::new();
    while remaining != 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        let chunk = &mut buffer[..n];
        reader.read_exact(chunk)?;
        hash.update(&*chunk);
        consume(chunk)?;
        progress::advance(n as u64)?;
        remaining -= n as u64;
    }
    Ok(Unit {
        bytes,
        sha256: finish_hash(hash),
    })
}

pub(crate) fn finish_hash(hash: Sha256) -> String {
    format!("{:x}", hash.finalize())
}

pub(crate) fn verify_source_end(reader: &mut File, before: &Metadata) -> Result<()> {
    ensure!(
        reader.read(&mut [0; 1])? == 0,
        "input grew while being read"
    );
    let after = reader.metadata()?;
    ensure!(
        after.len() == before.len() && after.modified().ok() == before.modified().ok(),
        "input changed while being read"
    );
    Ok(())
}

pub(crate) fn named_range(
    path: &Path,
    expect: &Unit,
    buffer: &mut [u8],
) -> Result<Option<FileRange>> {
    let Some(file) = open_optional(path)? else {
        return Ok(None);
    };
    let mut range = FileRange {
        bytes: file.metadata()?.len(),
        file,
        start: 0,
    };
    if range
        .matches(expect, buffer)
        .with_context(|| format!("verify {}", path.display()))?
    {
        Ok(Some(range))
    } else {
        Ok(None)
    }
}

pub(crate) fn xor_at(
    ranges: &mut [Option<FileRange>],
    offset: u64,
    output: &mut [u8],
    scratch: &mut [u8],
) -> Result<()> {
    for range in ranges.iter_mut().flatten() {
        let n = range.bytes.saturating_sub(offset).min(output.len() as u64) as usize;
        if n == 0 {
            continue;
        }
        range.read_at(offset, &mut scratch[..n])?;
        for (byte, other) in output.iter_mut().zip(&scratch[..n]) {
            *byte ^= other;
        }
    }
    Ok(())
}
