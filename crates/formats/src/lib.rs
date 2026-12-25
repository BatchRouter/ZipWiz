#![forbid(unsafe_code)]

mod common;
mod seven;
mod streams;
mod vendor;
mod zip_backend;

use anyhow::{Context, Result, bail};
use common::Action;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use streams::Compression;
use zipwiz_model::{Capability, Entry, Options, Selection, Source};

#[derive(Clone, Copy)]
enum Format {
    Zip,
    SevenZip,
    Tar,
    Stream(Compression),
    CompressedTar(Compression),
    Vendor(vendor::Format),
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Tar => "tar",
            Self::Stream(c) => c.name(),
            Self::CompressedTar(c) => c.tar_name(),
            Self::Vendor(c) => c.name(),
        }
    }

    fn target(name: &str) -> Option<Self> {
        let format = match name.to_ascii_lowercase().as_str() {
            "zip" => Self::Zip,
            "7z" | "7zip" => Self::SevenZip,
            "tar" => Self::Tar,
            "gz" | "gzip" => Self::Stream(Compression::Gzip),
            "bz2" | "bzip2" => Self::Stream(Compression::Bzip2),
            "xz" => Self::Stream(Compression::Xz),
            "zst" | "zstd" => Self::Stream(Compression::Zstd),
            "tar.gz" | "tgz" => Self::CompressedTar(Compression::Gzip),
            "tar.bz2" | "tbz" | "tbz2" => Self::CompressedTar(Compression::Bzip2),
            "tar.xz" | "txz" => Self::CompressedTar(Compression::Xz),
            "tar.zst" | "tzst" => Self::CompressedTar(Compression::Zstd),
            "rar" => Self::Vendor(vendor::Format::Rar5),
            _ => return None,
        };
        Some(format)
    }
}

/// Canonical format inferred for a user-facing archive name, including compound suffixes.
pub fn format_for_path(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if let Some((_, rest)) = name.rsplit_once('.') {
        for suffix in ["tar.gz", "tar.bz2", "tar.xz", "tar.zst"] {
            if name
                .strip_suffix(suffix)
                .is_some_and(|stem| stem.ends_with('.'))
            {
                return Format::target(suffix).map(Format::name);
            }
        }
        Format::target(rest).map(Format::name)
    } else {
        None
    }
}

fn signature(archive: &Path) -> Result<Format> {
    let mut file = File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut header = Vec::new();
    (&mut file).take(512).read_to_end(&mut header)?;
    if header.starts_with(b"PK\x03\x04") || header.starts_with(b"PK\x05\x06") {
        return Ok(Format::Zip);
    }
    if header.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Ok(Format::SevenZip);
    }
    if let Some(compression) = Compression::signature(&header) {
        return Ok(Format::Stream(compression));
    }
    if streams::is_tar_header(&header) {
        return Ok(Format::Tar);
    }
    if let Some(format) = vendor::Format::signature(&header) {
        return Ok(Format::Vendor(format));
    }
    // ISO 9660 starts after its system area. Scan a bounded volume descriptor range.
    let length = file.metadata()?.len();
    if length >= 17 * 2048 {
        file.seek(SeekFrom::Start(16 * 2048))?;
        let mut descriptors = Vec::new();
        (&mut file).take(16 * 2048).read_to_end(&mut descriptors)?;
        if descriptors.as_chunks::<2048>().0.iter().any(|descriptor| {
            matches!(descriptor[0], 0 | 1 | 2 | 3 | 255) && &descriptor[1..7] == b"CD001\x01"
        }) {
            return Ok(Format::Vendor(vendor::Format::Iso));
        }
    }
    if length >= 512 {
        file.seek(SeekFrom::End(-512))?;
        let mut descriptor = [0; 8];
        file.read_exact(&mut descriptor)?;
        if descriptor == *b"koly\0\0\0\x04" {
            return Ok(Format::Vendor(vendor::Format::Dmg));
        }
    }
    if header.len() == 512 && header.iter().all(|byte| *byte == 0) && length >= 1024 {
        file.seek(SeekFrom::Start(512))?;
        let mut second = [0; 512];
        file.read_exact(&mut second)?;
        if second.iter().all(|byte| *byte == 0) {
            return Ok(Format::Tar);
        }
    }
    bail!("unrecognized archive signature")
}

/// Identify an archive by its contents. Compressed TAR is distinguished from single-file streams.
pub fn detect(archive: &Path) -> Result<&'static str> {
    Ok(match signature(archive)? {
        Format::Stream(compression) if streams::contains_tar(archive, compression)? => {
            Format::CompressedTar(compression).name()
        }
        format => format.name(),
    })
}

/// Verify that the source can be rebuilt with its supported member metadata and protection.
/// Call this before staging an edit. Create the replacement with the returned target format.
pub fn editable_format(archive: &Path, options: &Options) -> Result<String> {
    let format = match signature(archive)? {
        Format::Stream(compression) if streams::contains_tar(archive, compression)? => {
            Format::CompressedTar(compression)
        }
        format => format,
    };
    match format {
        Format::Zip => zip_backend::editable(archive, options)?,
        Format::SevenZip => seven::editable(archive, options)?,
        Format::Tar => streams::editable(archive, options, None)?,
        Format::CompressedTar(compression) => {
            streams::editable(archive, options, Some(compression))?
        }
        _ => bail!("editing {} archives is unavailable", format.name()),
    }
    Ok(format.name().into())
}

pub fn create(archive: &Path, sources: &[Source], options: &Options) -> Result<()> {
    let name = options
        .format
        .as_deref()
        .or_else(|| format_for_path(archive))
        .context("specify an output archive format")?;
    let format =
        Format::target(name).with_context(|| format!("creation is unavailable for {name}"))?;
    common::check_sources(sources)?;
    match format {
        Format::Zip => zip_backend::create(archive, sources, options),
        Format::SevenZip => seven::create(archive, sources, options),
        Format::Tar => streams::create_tar(archive, sources, options, None),
        Format::CompressedTar(c) => streams::create_tar(archive, sources, options, Some(c)),
        Format::Stream(c) => streams::create_stream(archive, sources, options, c),
        Format::Vendor(vendor::Format::Rar5) => vendor::create_rar(archive, sources, options),
        Format::Vendor(_) => bail!("creation is unavailable for {name}"),
    }
}

/// `listed` says that the caller has read the listing and checked its selection.
fn visit(
    archive: &Path,
    options: &Options,
    action: Action<'_>,
    listed: bool,
) -> Result<Vec<Entry>> {
    match signature(archive)? {
        Format::Zip => zip_backend::visit(archive, options, action),
        Format::SevenZip => seven::visit(archive, options, action),
        Format::Tar => streams::visit_tar(archive, options, action, listed),
        Format::Stream(compression) => {
            streams::visit_stream(archive, options, action, compression, listed)
        }
        Format::Vendor(format) => vendor::visit(archive, options, action, format, &mut |_| Ok(())),
        Format::CompressedTar(_) => {
            unreachable!("compressed streams are detected by the stream reader")
        }
    }
}

pub fn list(archive: &Path, options: &Options) -> Result<Vec<Entry>> {
    visit(archive, options, Action::List, false)
}

pub fn extract(archive: &Path, dest: &Path, members: &[String], options: &Options) -> Result<()> {
    restore(archive, dest, members, options, false)
}

fn restore(
    archive: &Path,
    dest: &Path,
    members: &[String],
    options: &Options,
    listed: bool,
) -> Result<()> {
    common::require_empty(dest)?;
    for member in members {
        zipwiz_model::member_path(member)?;
    }
    let members = &Selection::new(members);
    let action = Action::Extract { dest, members };
    visit(archive, options, action, listed).map(|_| ())
}

/// Restore after `check` approves the archive listing, and return that listing. Formats read
/// through 7-Zip are listed once, and `check` runs before any member is written; listing a
/// large archive through 7-Zip costs as much as a small restore. Other formats are listed first.
pub fn extract_checked(
    archive: &Path,
    dest: &Path,
    members: &[String],
    options: &Options,
    mut check: impl FnMut(&[Entry]) -> Result<()>,
) -> Result<Vec<Entry>> {
    if let Format::Vendor(format) = signature(archive)? {
        common::require_empty(dest)?;
        for member in members {
            zipwiz_model::member_path(member)?;
        }
        return vendor::visit(
            archive,
            options,
            Action::Extract {
                dest,
                members: &Selection::new(members),
            },
            format,
            &mut check,
        );
    }
    let entries = list(archive, options)?;
    check(&entries)?;
    restore(archive, dest, members, options, true)?;
    Ok(entries)
}

pub fn test(archive: &Path, options: &Options) -> Result<()> {
    visit(archive, options, Action::Test, false).map(|_| ())
}

pub fn capabilities() -> Vec<Capability> {
    let mut result = vec![
        capability("zip", true, true, true, "built-in Rust ZIP"),
        capability("7z", true, true, true, "built-in Rust 7z"),
        capability("tar", true, true, false, "built-in Rust TAR"),
    ];
    for compression in Compression::ALL {
        result.push(capability(
            compression.tar_name(),
            true,
            true,
            false,
            "built-in TAR + stream codec",
        ));
        result.push(capability(
            compression.name(),
            true,
            true,
            false,
            "built-in single-file stream codec",
        ));
    }
    result.extend(vendor::capabilities());
    result
}

fn capability(format: &str, read: bool, create: bool, password: bool, backend: &str) -> Capability {
    Capability {
        format: format.into(),
        read,
        create,
        password,
        backend: backend.into(),
    }
}
