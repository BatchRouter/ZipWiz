use crate::common::{self, Action, Attributes, Catalog};
use anyhow::{Result, ensure};
use sevenz_rust2::{
    ArchiveEntry, ArchiveReader, ArchiveWriter, Password,
    encoder_options::{AesEncoderOptions, Lzma2Options},
};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter},
    path::Path,
};
use zipwiz_model::{Entry, Options, Source, progress};

/// How much memory the file list of an archive may take, and each decoder. The library allows
/// the decoders of one block four times as much together. A list takes about 600 to 800 bytes
/// per file, so this has room for more than a million files.
const MEMORY_LIMIT: usize = 1 << 30;

fn encryption(password: &str) -> Result<AesEncoderOptions> {
    let mut iv = [0; 16];
    let mut salt = [0; 16];
    getrandom::fill(&mut iv).map_err(|e| anyhow::anyhow!("7z IV generation failed: {e}"))?;
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("7z salt generation failed: {e}"))?;
    Ok(AesEncoderOptions {
        password: Password::from(password),
        iv,
        salt,
        num_cycles_power: 19,
    })
}

pub(crate) fn create(path: &Path, sources: &[Source], options: &Options) -> Result<()> {
    let level = common::level(options, [1, 5, 7], 0, 9)?;
    if let Some(password) = &options.password {
        ensure!(!password.is_empty(), "7z password cannot be empty");
    }
    let mut writer = ArchiveWriter::new(BufWriter::new(File::create(path)?))?;
    let capacity = match level {
        0..=1 => 1 << 20,
        2..=5 => 8 << 20,
        _ => 16 << 20,
    };
    for source in sources {
        let mut entry = ArchiveEntry::from_path(&source.path, source.name.clone());
        entry.has_access_date = false;
        entry.has_creation_date = false;
        entry.windows_attributes &= !(0o7000 << 16);
        if source.is_dir {
            writer.push_archive_entry(entry, None::<io::Empty>)?;
            continue;
        }
        let mut config = Lzma2Options::from_level(level as u32);
        // The library rounds the size down when it records it, and readers then reject the file.
        // It records powers of two exactly.
        let dictionary = source.size.min(capacity).max(4096).next_power_of_two();
        config.set_dictionary_size(dictionary as u32);
        let mut methods = Vec::new();
        if let Some(password) = options.password.as_deref() {
            methods.push(encryption(password)?.into());
        }
        methods.push(config.into());
        writer.set_content_methods(methods);
        let data = BufReader::new(progress::Reader(File::open(&source.path)?));
        let item = writer.push_archive_entry(entry, Some(data))?;
        ensure!(
            item.size == source.size,
            "source size changed: {:?}",
            source.path
        );
    }
    if let Some(password) = options.password.as_deref() {
        // Header encryption is based on the configured methods at finish time.
        writer.set_content_methods(vec![
            encryption(password)?.into(),
            Lzma2Options::from_level(1).into(),
        ]);
        writer.set_encrypt_header(true);
    }
    use std::io::Write;
    writer.finish()?.flush()?;
    Ok(())
}

fn member(item: &ArchiveEntry) -> Result<Option<(Entry, Attributes)>> {
    let kind = (item.windows_attributes >> 16) & 0o170000;
    let expected = if item.is_directory {
        0o040000
    } else {
        0o100000
    };
    ensure!(
        !item.is_anti_item
            && item.windows_attributes & 0x440 == 0
            && (kind == 0 || kind == expected),
        "unsupported 7z member type: {:?}",
        item.name
    );
    Ok(
        common::entry_name(&item.name, item.is_directory).map(|name| {
            let attributes = attributes(item);
            let entry = Entry {
                name: name.into(),
                size: item.size,
                is_dir: item.is_directory,
                modified_unix_seconds: attributes.modified.and_then(common::unix_seconds),
            };
            (entry, attributes)
        }),
    )
}

fn attributes(item: &ArchiveEntry) -> Attributes {
    Attributes {
        modified: item
            .has_last_modified_date
            .then(|| item.last_modified_date.into()),
        mode: (item.windows_attributes & 0x8000 != 0).then_some(item.windows_attributes >> 16),
    }
}

fn open(path: &Path, password: Option<&str>) -> Result<ArchiveReader<BufReader<File>>> {
    let password = password.map(Password::from).unwrap_or_else(Password::empty);
    let source = BufReader::new(File::open(path)?);
    let mut reader = ArchiveReader::new_with_memory_limit(source, password, MEMORY_LIMIT / 1024)
        .map_err(|error| match error {
            sevenz_rust2::Error::MaxMemLimited { .. } => anyhow::anyhow!(
                "the 7z file list needs more than {} MiB of memory",
                MEMORY_LIMIT >> 20
            ),
            error => error.into(),
        })?;
    reader.set_thread_count(1);
    Ok(reader)
}

pub(crate) fn visit(path: &Path, options: &Options, action: Action<'_>) -> Result<Vec<Entry>> {
    let mut reader = open(path, options.password.as_deref())?;
    let mut catalog = Catalog::default();
    let mut entries = Vec::new();
    let mut root_seen = false;
    for item in &reader.archive().files {
        if let Some((entry, attributes)) = member(item)? {
            catalog.add(&entry)?;
            entries.push((entry, attributes));
        } else {
            ensure!(
                !root_seen && item.size == 0,
                "duplicate or invalid 7z root directory"
            );
            root_seen = true;
        }
    }
    action.checked_selection(&catalog)?;
    for (entry, _) in entries.iter().filter(|(entry, _)| entry.is_dir) {
        action.directory(entry)?;
    }
    if !matches!(action, Action::List) {
        reader.for_each_entries(|item, data| {
            let write = || -> Result<()> {
                if let Some((entry, attributes)) = member(item)?
                    && !entry.is_dir
                {
                    action.content(&entry, data)?;
                    attributes.apply(action, &entry)?;
                }
                Ok(())
            };
            write().map_err(|error| sevenz_rust2::Error::from(io::Error::other(error)))?;
            Ok(true)
        })?;
    }
    common::apply_directories(
        action,
        entries
            .iter()
            .filter(|(entry, _)| entry.is_dir)
            .map(|(entry, attrs)| (entry, *attrs)),
    )?;
    Ok(entries.into_iter().map(|(entry, _)| entry).collect())
}

pub(crate) fn editable(path: &Path, options: &Options) -> Result<()> {
    let reader = open(path, options.password.as_deref())?;
    let archive = reader.archive();
    let mut catalog = Catalog::default();
    let mut encryption = None;
    for (index, item) in archive.files.iter().enumerate() {
        let Some((entry, attrs)) = member(item)? else {
            continue;
        };
        catalog.add(&entry)?;
        common::editable_mode(attrs.mode, entry.is_dir)?;
        let allowed_dos = if attrs.mode.is_some() { 0x8031 } else { 0x0030 };
        ensure!(
            item.windows_attributes & 0xffff & !allowed_dos == 0
                && !item.has_access_date
                && !item.has_creation_date,
            "7z access/creation timestamps or attributes cannot be preserved by editing"
        );
        if !entry.is_dir && item.has_stream {
            common::add_protection(&mut encryption, archive.is_file_encrypted(index))?;
        }
    }
    let header_encrypted = options.password.is_some() && open(path, None).is_err();
    if encryption.is_none() && header_encrypted {
        encryption = Some(true);
    }
    common::same_protection(encryption, options)?;
    ensure!(
        encryption.unwrap_or(false) == header_encrypted,
        "7z editing cannot change the archive's filename encryption policy"
    );
    Ok(())
}

#[test]
fn a_short_file_list_cannot_claim_many_members() -> Result<()> {
    const MEMBERS: usize = 16 << 20;
    let crc = |data: &[u8]| {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        crc.sum()
    };
    // An archive that is only a file list: 16 million members, then nothing about them.
    let mut header = vec![0x01, 0x05, 0xff];
    header.extend((MEMBERS as u64).to_le_bytes());
    header.resize(header.len() + MEMBERS, 0);
    let mut start = vec![0; 8];
    start.extend((header.len() as u64).to_le_bytes());
    start.extend(crc(&header).to_le_bytes());
    let mut archive = b"7z\xbc\xaf\x27\x1c\0\x04".to_vec();
    archive.extend(crc(&start).to_le_bytes());
    archive.extend(start);
    archive.extend(header);

    let file = tempfile::NamedTempFile::new()?;
    std::fs::write(file.path(), archive)?;
    let error = open(file.path(), None).err().unwrap();
    assert_eq!(
        error.to_string(),
        "the 7z file list needs more than 1024 MiB of memory"
    );
    Ok(())
}
