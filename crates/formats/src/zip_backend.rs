use crate::common::{self, Action, Attributes, Catalog};
use anyhow::{Context, Result, bail, ensure};
use sevenz_rust2::NtTime;
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, SystemTime},
};
use zip::extra_fields::ExtraField;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, DateTime, ZipArchive, ZipWriter};
use zipwiz_model::{Entry, Options, Source, local_time, progress};

pub(crate) fn create(path: &Path, sources: &[Source], options: &Options) -> Result<()> {
    let level = common::level(options, [1, 6, 9], 0, 9)?;
    if let Some(password) = &options.password {
        ensure!(!password.is_empty(), "ZIP password cannot be empty");
        ensure!(
            sources.iter().any(|source| !source.is_dir),
            "ZIP password protection requires at least one regular file"
        );
    }
    let mut writer = ZipWriter::new(File::create(path)?);
    for source in sources {
        let attributes = fs::metadata(&source.path)?;
        let modified = attributes.modified()?;
        let date = time::OffsetDateTime::from(modified);
        // The DOS field holds local time.
        let date = i32::try_from(local_time::offset(date.unix_timestamp()))
            .ok()
            .and_then(|seconds| time::UtcOffset::from_whole_seconds(seconds).ok())
            .and_then(|offset| date.checked_to_offset(offset))
            .unwrap_or(date);
        let dos = DateTime::try_from(time::PrimitiveDateTime::new(date.date(), date.time()))
            .unwrap_or_default();
        let canonical_time = NtTime::try_from(modified).map_err(|error| {
            anyhow::anyhow!("ZIP modification time is outside the NTFS timestamp range: {error:?}")
        })?;
        let common = SimpleFileOptions::default()
            .unix_permissions(common::source_mode(&attributes))
            .last_modified_time(dos)
            .with_ntfs_times(canonical_time.into(), 0, 0)?;
        if source.is_dir {
            writer.add_directory(format!("{}/", source.name), common)?;
            continue;
        }
        let entry_options = if level == 0 {
            common.compression_method(CompressionMethod::Stored)
        } else {
            common
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(i64::from(level)))
        }
        .large_file(source.size >= u32::MAX as u64);
        let entry_options = match options.password.as_deref() {
            Some(password) => entry_options.with_aes_encryption(AesMode::Aes256, password),
            None => entry_options,
        };
        writer.start_file(&source.name, entry_options)?;
        common::copy_exact(
            progress::Reader(File::open(&source.path)?),
            &mut writer,
            source.size,
        )?;
    }
    writer.finish()?;
    Ok(())
}

fn attributes(item: &zip::read::ZipFile<'_, BufReader<File>>) -> (Attributes, Option<i64>) {
    let ntfs = item.extra_data_fields().find_map(|field| match field {
        ExtraField::Ntfs(times) if times.mtime() != 0 => {
            Some(SystemTime::from(NtTime::from(times.mtime())))
        }
        _ => None,
    });
    let unix_raw = item.extra_data_fields().find_map(|field| match field {
        ExtraField::ExtendedTimestamp(times) => times.mod_time(),
        _ => None,
    });
    let unix = unix_raw.and_then(|seconds| {
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(u64::from(seconds)))
    });
    let dos = || {
        item.last_modified()
            .and_then(|stamp| time::PrimitiveDateTime::try_from(stamp).ok())
            .map(|stamp| local_time::to_utc(stamp.assume_utc().unix_timestamp()))
            .and_then(|seconds| u64::try_from(seconds).ok())
            .and_then(|seconds| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
    };
    // DOS entries have no explicit Unix mode. The decoder synthesizes one, which is not archive metadata.
    let mode = item.external_attributes() >> 16;
    let mode = (mode != 0).then_some(mode);
    // The DOS field is local time. Info-ZIP's UTC extension stores a signed 32-bit value.
    let modified_unix_seconds = ntfs
        .and_then(common::unix_seconds)
        .or_else(|| unix_raw.map(|seconds| i64::from(seconds as i32)));
    (
        Attributes {
            modified: ntfs.or(unix).or_else(dos),
            mode,
        },
        modified_unix_seconds,
    )
}

struct Member {
    index: usize,
    encrypted: bool,
    entry: Entry,
    attributes: Attributes,
}

fn open(path: &Path) -> Result<ZipArchive<BufReader<File>>> {
    let mut reader = ZipArchive::new(BufReader::new(File::open(path)?))?;
    reader.validate_header_consistency()?;
    Ok(reader)
}

fn members(
    reader: &mut ZipArchive<BufReader<File>>,
    options: &Options,
    action: Action<'_>,
) -> Result<Vec<Member>> {
    let mut catalog = Catalog::default();
    let mut entries = Vec::new();
    let mut root_seen = false;
    for index in 0..reader.len() {
        let item = reader.by_index_raw(index)?;
        // Some older Windows tools separate folders with a backslash.
        let raw_name = item.name()?.replace('\\', "/");
        let is_dir = item.is_dir();
        let expected_type = if is_dir { 0o040000 } else { 0o100000 };
        ensure!(
            !item.is_symlink()
                && item.unix_mode().is_none_or(|mode| {
                    mode & 0o170000 == 0 || mode & 0o170000 == expected_type
                }),
            "unsupported ZIP member type: {raw_name:?}"
        );
        let Some(name) = common::entry_name(&raw_name, is_dir) else {
            ensure!(
                !root_seen && item.size() == 0,
                "duplicate or invalid ZIP root directory"
            );
            root_seen = true;
            continue;
        };
        let (attributes, modified_unix_seconds) = attributes(&item);
        let entry = Entry {
            name: name.into(),
            size: item.size(),
            is_dir,
            modified_unix_seconds,
        };
        catalog.add(&entry)?;
        if !is_dir && action.wants(&entry.name) && item.encrypted() {
            ensure!(
                options.password.is_some(),
                "password required for ZIP member {:?}",
                entry.name
            );
        }
        entries.push(Member {
            index,
            encrypted: item.encrypted(),
            entry,
            attributes,
        });
    }
    action.checked_selection(&catalog)?;
    Ok(entries)
}

pub(crate) fn visit(path: &Path, options: &Options, action: Action<'_>) -> Result<Vec<Entry>> {
    let mut reader = open(path)?;
    let entries = members(&mut reader, options, action)?;
    for member in &entries {
        if member.entry.is_dir {
            action.directory(&member.entry)?;
        } else if action.wants(&member.entry.name) {
            let item = if member.encrypted {
                let password = options
                    .password
                    .as_deref()
                    .context("ZIP password required")?;
                reader.by_index_decrypt(member.index, password.as_bytes())?
            } else {
                reader.by_index(member.index)?
            };
            action.content(&member.entry, item)?;
            member.attributes.apply(action, &member.entry)?;
        }
    }
    common::apply_directories(
        action,
        entries
            .iter()
            .filter(|item| item.entry.is_dir)
            .map(|item| (&item.entry, item.attributes)),
    )?;
    Ok(entries.into_iter().map(|member| member.entry).collect())
}

fn check_local_metadata(source: &mut File, start: u64, modified: Option<SystemTime>) -> Result<()> {
    source.seek(SeekFrom::Start(
        start
            .checked_add(26)
            .context("ZIP local header offset overflow")?,
    ))?;
    let mut lengths = [0; 4];
    source.read_exact(&mut lengths)?;
    let name = u16::from_le_bytes([lengths[0], lengths[1]]);
    let extra = u16::from_le_bytes([lengths[2], lengths[3]]);
    source.seek(SeekFrom::Current(i64::from(name)))?;
    let mut data = vec![0; usize::from(extra)];
    source.read_exact(&mut data)?;
    let mut fields = data.as_slice();
    while !fields.is_empty() {
        let [kind_a, kind_b, size_a, size_b, tail @ ..] = fields else {
            bail!("invalid ZIP local extra field")
        };
        let kind = u16::from_le_bytes([*kind_a, *kind_b]);
        let size = usize::from(u16::from_le_bytes([*size_a, *size_b]));
        let (body, remaining) = tail
            .split_at_checked(size)
            .context("truncated ZIP local extra field")?;
        match kind {
            0x0001 | 0x7075 | 0x9901 => {}
            0x000a => {
                let [0, 0, 0, 0, 1, 0, 24, 0, stamp @ ..] = body else {
                    bail!("unsupported ZIP NTFS timestamp metadata")
                };
                ensure!(
                    stamp.len() == 24 && stamp[8..].iter().all(|value| *value == 0),
                    "ZIP access/creation timestamps cannot be preserved by editing"
                );
                let local = u64::from_le_bytes(stamp[..8].try_into()?);
                ensure!(
                    local == 0 || modified == Some(SystemTime::from(NtTime::from(local))),
                    "ZIP member has inconsistent modification timestamps"
                );
            }
            0x5455 => match body {
                [0] => {}
                [1, seconds @ ..] if seconds.len() == 4 => {
                    let local = u64::from(u32::from_le_bytes(seconds.try_into()?));
                    let central =
                        modified.and_then(|date| date.duration_since(SystemTime::UNIX_EPOCH).ok());
                    ensure!(
                        central.is_some_and(|date| date.as_secs() == local),
                        "ZIP member has inconsistent modification timestamps"
                    );
                }
                _ => bail!("ZIP extended timestamp metadata cannot be preserved by editing"),
            },
            _ => bail!("ZIP local extra field {kind:#06x} cannot be preserved by editing"),
        }
        fields = remaining;
    }
    Ok(())
}

pub(crate) fn editable(path: &Path, options: &Options) -> Result<()> {
    let mut reader = open(path)?;
    ensure!(
        reader.comment().is_empty(),
        "ZIP archive comments cannot be preserved by editing"
    );
    ensure!(
        reader
            .raw_zip64_extensible_data_sector()
            .is_none_or(|extra| extra.is_empty()),
        "ZIP archive extensions cannot be preserved by editing"
    );
    let entries = members(&mut reader, options, Action::List)?;
    let mut encryption = None;
    let mut raw = File::open(path)?;
    for member in entries {
        let item = reader.by_index_raw(member.index)?;
        ensure!(
            !item.name()?.contains('\\'),
            "ZIP names with backslashes cannot be preserved by editing"
        );
        ensure!(
            item.comment().is_empty(),
            "ZIP member comments cannot be preserved by editing"
        );
        common::editable_mode(member.attributes.mode, member.entry.is_dir)?;
        let raw_attributes = item.external_attributes();
        ensure!(
            raw_attributes & 0x0000_ffcf == 0,
            "ZIP member attributes cannot be preserved by editing"
        );
        let mut aes256 = false;
        for field in item.extra_data_fields() {
            match field {
                ExtraField::Ntfs(times) if times.atime() == 0 && times.ctime() == 0 => {}
                ExtraField::ExtendedTimestamp(times)
                    if times.ac_time().is_none() && times.cr_time().is_none() => {}
                ExtraField::Zip64ExtendedInformation(_) | ExtraField::UnicodePath(_) => {}
                ExtraField::AeXEncryption(aes) => {
                    let mut record = Vec::new();
                    aes.write(&mut record)?;
                    aes256 = record.get(8) == Some(&3);
                }
                _ => bail!("ZIP extra metadata cannot be preserved by editing"),
            }
        }
        check_local_metadata(&mut raw, item.header_start(), member.attributes.modified)?;
        if !member.entry.is_dir {
            common::add_protection(&mut encryption, member.encrypted)?;
            ensure!(
                !member.encrypted || aes256,
                "only ZIP AES-256 protection is eligible for editing"
            );
        }
    }
    common::same_protection(encryption, options)
}
