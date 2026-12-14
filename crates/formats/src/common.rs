use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::SystemTime;
use zipwiz_model::{Entry, Options, Source, member_path, progress, selected};

#[derive(Clone, Copy)]
pub(crate) enum Action<'a> {
    List,
    Test,
    Extract {
        dest: &'a Path,
        members: &'a [String],
    },
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Attributes {
    pub(crate) modified: Option<SystemTime>,
    pub(crate) mode: Option<u32>,
}

pub(crate) fn unix_seconds(time: SystemTime) -> Option<i64> {
    let seconds = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(duration) => i128::from(duration.as_secs()),
        Err(error) => {
            let duration = error.duration();
            -i128::from(duration.as_secs()) - i128::from(duration.subsec_nanos() != 0)
        }
    };
    i64::try_from(seconds).ok()
}

impl Attributes {
    pub(crate) fn apply(self, action: Action<'_>, entry: &Entry) -> Result<()> {
        let Action::Extract { dest, members } = action else {
            return Ok(());
        };
        if !selected(&entry.name, members) {
            return Ok(());
        }
        let path = dest.join(member_path(&entry.name)?);
        if let Some(modified) = self.modified {
            fs::set_times(&path, fs::FileTimes::new().set_modified(modified))
                .with_context(|| format!("setting modification time for {:?}", entry.name))?;
        }
        #[cfg(unix)]
        if let Some(mode) = self.mode {
            use std::os::unix::fs::PermissionsExt;
            // Staging needs owner traversal even for an archive that takes it away.
            let mode = (mode & 0o777) | if entry.is_dir { 0o500 } else { 0 };
            fs::set_permissions(&path, fs::Permissions::from_mode(mode))
                .with_context(|| format!("setting permissions for {:?}", entry.name))?;
        }
        Ok(())
    }
}

pub(crate) fn apply_directories<'a>(
    action: Action<'_>,
    directories: impl IntoIterator<Item = (&'a Entry, Attributes)>,
) -> Result<()> {
    if !matches!(action, Action::Extract { .. }) {
        return Ok(());
    }
    let mut directories: Vec<_> = directories.into_iter().collect();
    directories.sort_by_key(|(entry, _)| std::cmp::Reverse(entry.name.matches('/').count()));
    for (entry, attributes) in directories {
        attributes.apply(action, entry)?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn normal_mode(directory: bool) -> u32 {
    if directory { 0o755 } else { 0o644 }
}

pub(crate) fn source_mode(metadata: &Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    normal_mode(metadata.is_dir())
}

pub(crate) fn editable_mode(mode: Option<u32>, directory: bool) -> Result<()> {
    let Some(mode) = mode else { return Ok(()) };
    ensure!(
        mode & 0o7000 == 0,
        "archive contains special permission bits that cannot be preserved by editing"
    );
    #[cfg(unix)]
    {
        let required = if directory { 0o700 } else { 0o400 };
        ensure!(
            mode & required == required,
            "archive member permissions restrict editing in private staging"
        );
    }
    #[cfg(not(unix))]
    ensure!(
        mode & 0o777 == normal_mode(directory),
        "this system cannot retain the archive member's Unix mode during editing"
    );
    Ok(())
}

pub(crate) fn same_protection(encryption: Option<bool>, options: &Options) -> Result<()> {
    let encrypted = encryption.unwrap_or(false);
    let password = options.password.as_deref().is_some_and(|p| !p.is_empty());
    ensure!(
        encrypted == password,
        "an archive edit must use the existing protection and password"
    );
    ensure!(
        options.password.is_none() || password,
        "archive passwords cannot be empty"
    );
    Ok(())
}

pub(crate) fn add_protection(encryption: &mut Option<bool>, encrypted: bool) -> Result<()> {
    ensure!(
        encryption.is_none_or(|value| value == encrypted),
        "archives mixing encrypted and plaintext files cannot be edited"
    );
    *encryption = Some(encrypted);
    Ok(())
}

impl Action<'_> {
    pub(crate) fn wants(self, name: &str) -> bool {
        match self {
            Self::List => false,
            Self::Test => true,
            Self::Extract { members, .. } => selected(name, members),
        }
    }

    pub(crate) fn directory(self, entry: &Entry) -> Result<()> {
        if let Self::Extract { dest, members } = self
            && selected(&entry.name, members)
        {
            fs::create_dir_all(dest.join(member_path(&entry.name)?))?;
        }
        Ok(())
    }

    pub(crate) fn content(self, entry: &Entry, reader: impl Read) -> Result<()> {
        match self {
            Self::Test => copy_exact(reader, io::sink(), entry.size),
            Self::Extract { dest, members } if selected(&entry.name, members) => {
                let mut file = new_output(dest, &entry.name)?;
                copy_exact(reader, &mut file, entry.size)?;
                file.flush()?;
                Ok(())
            }
            _ => Ok(()),
        }
        .with_context(|| format!("reading archive member {:?}", entry.name))
    }

    /// Create the output file for a selected member, or `None` when this action writes nothing
    /// for it.
    pub(crate) fn output(self, entry: &Entry) -> Result<Option<File>> {
        match self {
            Self::Extract { dest, members } if selected(&entry.name, members) => {
                Ok(Some(new_output(dest, &entry.name)?))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn checked_selection(self, catalog: &Catalog) -> Result<()> {
        if let Self::Extract { members, .. } = self {
            for member in members {
                ensure!(
                    catalog.contains(member),
                    "archive member not found: {member:?}"
                );
            }
        }
        Ok(())
    }
}

pub(crate) fn no_password(options: &Options) -> Result<()> {
    ensure!(
        options.password.is_none(),
        "this archive backend does not support passwords"
    );
    Ok(())
}

pub(crate) fn copy_exact(
    mut reader: impl Read,
    mut writer: impl Write,
    expected: u64,
) -> Result<()> {
    // Copy in chunks of up to 1 MiB: io::copy's 8 KiB buffer was a measurable cost on large
    // members, and sizing the buffer to the member keeps small files cheap.
    let mut limited = progress::Reader(reader.by_ref().take(expected));
    let mut buffer = vec![0; expected.clamp(1, 1 << 20) as usize];
    let mut actual = 0u64;
    loop {
        let read = match limited.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        writer.write_all(&buffer[..read])?;
        actual += read as u64;
    }
    ensure!(
        actual == expected,
        "member is shorter than its declared length"
    );
    ensure!(
        reader.read(&mut [0])? == 0,
        "member exceeds its declared length"
    );
    Ok(())
}

pub(crate) fn new_output(dest: &Path, name: &str) -> Result<File> {
    let target = dest.join(member_path(name)?);
    fs::create_dir_all(target.parent().context("missing output parent")?)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .with_context(|| format!("creating staged archive member {name:?}"))
}

fn reparse(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(crate) fn require_empty(dest: &Path) -> Result<()> {
    let info = fs::symlink_metadata(dest).context("opening private extraction directory")?;
    ensure!(
        info.is_dir() && !reparse(&info),
        "extraction staging must be a regular directory"
    );
    ensure!(
        dest.read_dir()?.next().is_none(),
        "extraction staging directory must be empty"
    );
    Ok(())
}

pub(crate) fn check_sources(sources: &[Source]) -> Result<()> {
    let mut structure = Catalog::default();
    for source in sources {
        structure.add(&Entry {
            name: source.name.clone(),
            size: source.size,
            is_dir: source.is_dir,
            modified_unix_seconds: None,
        })?;
        let metadata = fs::symlink_metadata(&source.path)
            .with_context(|| format!("opening {}", source.path.display()))?;
        let valid_type = if source.is_dir {
            metadata.is_dir()
        } else {
            metadata.is_file()
        };
        ensure!(
            valid_type && !reparse(&metadata),
            "unsupported source type: {:?}",
            source.path
        );
        ensure!(
            source.is_dir || metadata.len() == source.size,
            "source size changed: {:?}",
            source.path
        );
    }
    Ok(())
}

struct Node {
    original: String,
    directory: bool,
    explicit: bool,
}

#[derive(Default)]
pub(crate) struct Catalog(BTreeMap<String, Node>);

impl Catalog {
    fn add_part(&mut self, name: &str, directory: bool, explicit: bool) -> Result<()> {
        use std::collections::btree_map::Entry as MapEntry;
        match self.0.entry(name.to_lowercase()) {
            MapEntry::Occupied(mut found) => {
                let node = found.get_mut();
                ensure!(
                    node.original == name,
                    "archive member names differ only by case: {:?} and {name:?}",
                    node.original
                );
                ensure!(
                    node.directory && directory,
                    "duplicate or conflicting archive member: {name:?}"
                );
                ensure!(
                    !(node.explicit && explicit),
                    "duplicate archive directory: {name:?}"
                );
                node.explicit |= explicit;
            }
            MapEntry::Vacant(slot) => {
                slot.insert(Node {
                    original: name.to_owned(),
                    directory,
                    explicit,
                });
            }
        }
        Ok(())
    }

    pub(crate) fn add(&mut self, entry: &Entry) -> Result<()> {
        member_path(&entry.name)?;
        ensure!(
            !entry.is_dir || entry.size == 0,
            "directory {:?} has unexpected data",
            entry.name
        );
        for (index, _) in entry.name.match_indices('/') {
            self.add_part(&entry.name[..index], true, false)?;
        }
        self.add_part(&entry.name, entry.is_dir, true)
    }

    fn contains(&self, name: &str) -> bool {
        self.0
            .get(&name.to_lowercase())
            .is_some_and(|node| node.original == name)
    }
}

pub(crate) fn level(options: &Options, defaults: [i32; 3], min: i32, max: i32) -> Result<i32> {
    use zipwiz_model::Preset;
    let value = options.level.unwrap_or(match options.preset {
        Preset::Quick => defaults[0],
        Preset::Standard => defaults[1],
        Preset::Maximum => defaults[2],
    });
    if !(min..=max).contains(&value) {
        bail!("compression level must be between {min} and {max}");
    }
    Ok(value)
}

pub(crate) fn entry_name(name: &str, is_dir: bool) -> Option<&str> {
    if is_dir && matches!(name, "." | "./") {
        return None;
    }
    let name = name.strip_prefix("./").unwrap_or(name);
    let name = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    Some(name)
}
