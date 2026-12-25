use crate::common::{self, Action, Attributes, Catalog};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    time::{Duration, SystemTime},
};
use zipwiz_model::{Capability, Entry, Options, Source, local_time, progress};

const MAX_INVENTORY_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Rar,
    Rar5,
    Cab,
    Iso,
    Arj,
    Lzh,
    Wim,
    Xar,
    Cpio,
    Ar,
    Deb,
    Rpm,
    Dmg,
}

impl Format {
    const READ_VARIANTS: [Self; 13] = [
        Self::Rar,
        Self::Rar5,
        Self::Cab,
        Self::Iso,
        Self::Arj,
        Self::Lzh,
        Self::Wim,
        Self::Xar,
        Self::Cpio,
        Self::Ar,
        Self::Deb,
        Self::Rpm,
        Self::Dmg,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Rar | Self::Rar5 => "rar",
            Self::Cab => "cab",
            Self::Iso => "iso",
            Self::Arj => "arj",
            Self::Lzh => "lha",
            Self::Wim => "wim",
            Self::Xar => "xar",
            Self::Cpio => "cpio",
            Self::Ar => "ar",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Dmg => "dmg",
        }
    }

    /// Formats that store wall-clock time rather than UTC.
    fn stores_local_time(self) -> bool {
        matches!(self, Self::Rar | Self::Cab | Self::Arj | Self::Lzh)
    }

    fn handler(self) -> &'static str {
        match self {
            Self::Rar => "Rar",
            Self::Rar5 => "Rar5",
            Self::Cab => "Cab",
            Self::Iso => "Iso",
            Self::Arj => "Arj",
            Self::Lzh => "Lzh",
            Self::Wim => "Wim",
            Self::Xar => "Xar",
            Self::Cpio => "Cpio",
            Self::Ar | Self::Deb => "Ar",
            Self::Rpm => "Rpm",
            Self::Dmg => "Dmg",
        }
    }

    pub(crate) fn signature(bytes: &[u8]) -> Option<Self> {
        for (prefix, format) in [
            (&b"Rar!\x1a\x07\x01\x00"[..], Self::Rar5),
            (&b"Rar!\x1a\x07\x00"[..], Self::Rar),
            (&b"MSCF"[..], Self::Cab),
            (&b"\x60\xea"[..], Self::Arj),
            (&b"MSWIM\x00\x00\x00"[..], Self::Wim),
            (&b"xar!"[..], Self::Xar),
            (&b"070701"[..], Self::Cpio),
            (&b"070702"[..], Self::Cpio),
            (&b"070707"[..], Self::Cpio),
            (&b"\xed\xab\xee\xdb"[..], Self::Rpm),
        ] {
            if bytes.starts_with(prefix) {
                return Some(format);
            }
        }
        if bytes.starts_with(b"!<arch>\n") {
            return Some(if bytes[8..].starts_with(b"debian-binary") {
                Self::Deb
            } else {
                Self::Ar
            });
        }
        if let Some(method) = bytes.get(2..7)
            && (&method[..3] == b"-lh" || &method[..3] == b"-lz")
            && method[4] == b'-'
        {
            return Some(Self::Lzh);
        }
        None
    }
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let can_execute = {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let can_execute = true;
    path.is_absolute() && meta.is_file() && can_execute
}

fn explicit(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).map(PathBuf::from)
}

fn path_tools(names: &[&str]) -> Vec<PathBuf> {
    let cwd = env::current_dir()
        .ok()
        .and_then(|path| path.canonicalize().ok());
    env::var_os("PATH")
        .map(|path| {
            env::split_paths(&path)
                .filter(|dir| {
                    dir.is_absolute()
                        && dir
                            .canonicalize()
                            .ok()
                            .is_some_and(|path| Some(path) != cwd)
                })
                .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
                .filter(|file| executable(file))
                .collect()
        })
        .unwrap_or_default()
}

fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn inventory(exe: &Path, args: &[&str]) -> Result<String> {
    let mut child = command(exe).args(args).stdout(Stdio::piped()).spawn()?;
    let mut bytes = Vec::new();
    let collected = child
        .stdout
        .take()
        .context("missing archive tool output")?
        .take(MAX_INVENTORY_BYTES + 1)
        .read_to_end(&mut bytes);
    if collected.is_err() || bytes.len() as u64 > MAX_INVENTORY_BYTES {
        stop(&mut child);
        collected?;
        bail!("archive tool listing exceeds the supported size");
    }
    ensure!(
        child.wait()?.success(),
        "archive tool could not read this archive or its metadata"
    );
    String::from_utf8(bytes).context("archive tool returned a non-UTF-8 listing")
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[derive(Clone)]
struct Tool {
    path: PathBuf,
    handlers: Vec<String>,
}

impl Tool {
    fn supports(&self, format: Format) -> bool {
        self.handlers
            .iter()
            .any(|handler| handler.eq_ignore_ascii_case(format.handler()))
    }
}

fn probe_seven(path: PathBuf) -> Option<Tool> {
    if !executable(&path) {
        return None;
    }
    let output = inventory(&path, &["i", "-sccUTF-8"]).ok()?;
    if !output.lines().any(|line| line.starts_with("7-Zip ")) {
        return None;
    }
    let mut lines = output.lines().skip_while(|line| line.trim() != "Formats:");
    let handlers = lines
        .by_ref()
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let bits: Vec<&str> = line.split_whitespace().collect();
            // Installed 7z.dll can prefix a decimal plugin index. Flags precede the format name.
            let first = usize::from(
                bits.first()
                    .is_some_and(|value| value.parse::<u32>().is_ok()),
            );
            let mut effective = first;
            if bits.get(first) == Some(&"CK") {
                effective += 1;
            }
            // Match format names only in the first few columns. Extension names appear later.
            [effective + 1, effective + 2]
                .into_iter()
                .filter_map(|i| bits.get(i))
                .find(|name| {
                    Format::READ_VARIANTS
                        .iter()
                        .any(|f| f.handler().eq_ignore_ascii_case(name))
                })
                .map(|name| (*name).to_owned())
        })
        .collect();
    Some(Tool { path, handlers })
}

/// The 7-Zip reader, probed once per process. Each probe starts 7-Zip, and an open,
/// test or restore used to probe two or three times. A changed `ZIPWIZ_7Z` probes again.
type SevenCache = Option<(Option<std::ffi::OsString>, Option<Tool>)>;
static SEVEN_CACHE: std::sync::Mutex<SevenCache> = std::sync::Mutex::new(None);

fn seven_tool() -> Option<Tool> {
    let setting = env::var_os("ZIPWIZ_7Z");
    let mut cache = SEVEN_CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((cached_setting, tool)) = cache.as_ref()
        && *cached_setting == setting
    {
        return tool.clone();
    }
    let tool = probe_seven_tool();
    *cache = Some((setting, tool.clone()));
    tool
}

/// The 7-Zip that `seven_tool` will most likely choose, found without starting it: the cached
/// choice, or the first candidate it would probe.
fn likely_seven() -> Option<PathBuf> {
    let setting = env::var_os("ZIPWIZ_7Z");
    if let Ok(cache) = SEVEN_CACHE.try_lock()
        && let Some((cached_setting, tool)) = cache.as_ref()
        && *cached_setting == setting
    {
        return tool.as_ref().map(|tool| tool.path.clone());
    }
    seven_candidates().into_iter().find(|path| executable(path))
}

fn probe_seven_tool() -> Option<Tool> {
    seven_candidates()
        .into_iter()
        .filter_map(probe_seven)
        .find(|tool| !tool.handlers.is_empty())
}

fn seven_candidates() -> Vec<PathBuf> {
    if let Some(path) = explicit("ZIPWIZ_7Z") {
        return vec![path];
    }
    let exe = if cfg!(windows) { "7z.exe" } else { "7zz" };
    let mut candidates = Vec::new();
    if let Ok(current) = env::current_exe()
        && let Some(bin) = current.parent()
    {
        candidates.push(bin.join("backends/7zip").join(exe));
        #[cfg(target_os = "macos")]
        if let Some(contents) = bin.parent() {
            let resources = contents.join("Resources/7zip");
            let arch = if cfg!(target_arch = "aarch64") {
                "apple-silicon"
            } else {
                "intel"
            };
            candidates.push(resources.join(arch).join(exe));
            candidates.push(resources.join(exe));
        }
    }
    #[cfg(target_os = "linux")]
    candidates.push(PathBuf::from("/usr/lib/zipwiz/7zip").join(exe));
    #[cfg(windows)]
    candidates.extend(
        ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(env::var_os)
            .map(|origin| PathBuf::from(origin).join("7-Zip/7z.exe")),
    );
    candidates.extend(path_tools(if cfg!(windows) {
        &["7z.exe", "7zz.exe"]
    } else {
        &["7zz", "7z"]
    }));
    candidates
}

fn probe_rar(path: PathBuf) -> Option<PathBuf> {
    if !executable(&path) {
        return None;
    }
    let output = command(&path).arg("-?").output().ok()?;
    let stdout = std::str::from_utf8(&output.stdout).ok()?;
    stdout
        .lines()
        .any(|line| line.trim_start().starts_with("RAR ") && line.contains("Copyright"))
        .then_some(path)
}

fn rar_tool() -> Option<PathBuf> {
    if let Some(path) = explicit("ZIPWIZ_RAR") {
        return probe_rar(path);
    }
    #[cfg(windows)]
    if let Some(path) = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|origin| PathBuf::from(origin).join("WinRAR/Rar.exe"))
        .find_map(probe_rar)
    {
        return Some(path);
    }
    path_tools(if cfg!(windows) {
        &["rar.exe"]
    } else {
        &["rar"]
    })
    .into_iter()
    .find_map(probe_rar)
}

pub(crate) fn capabilities() -> Vec<Capability> {
    let reader = seven_tool();
    let writer = rar_tool();
    let mut formats = Vec::new();
    for format in Format::READ_VARIANTS {
        if matches!(format, Format::Rar5) {
            continue;
        }
        let rar = matches!(format, Format::Rar);
        let read = reader
            .as_ref()
            .is_some_and(|tool| tool.supports(format) || (rar && tool.supports(Format::Rar5)));
        let create = rar
            && writer.is_some()
            && reader
                .as_ref()
                .is_some_and(|tool| tool.supports(Format::Rar5));
        let backend = if create {
            "7-Zip verifier + user-installed RAR writer"
        } else if read {
            "7-Zip reader"
        } else {
            "requires full 7-Zip reader"
        };
        formats.push(crate::capability(
            format.name(),
            read,
            create,
            false,
            backend,
        ));
    }
    formats
}

/// The fields of one listing record. A record has a few dozen fields at most, so a list is
/// faster to build and search than a hash map.
struct Fields<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Fields<'a> {
    fn get(&self, key: &str) -> Option<&&'a str> {
        self.0
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value)
    }

    fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    fn insert(&mut self, key: &'a str, value: &'a str) {
        self.0.push((key, value));
    }
}

fn property_set(record: &str) -> Result<Fields<'_>> {
    let mut result = Fields(Vec::with_capacity(32));
    for line in record.lines() {
        let (key, value) = line
            .split_once(" = ")
            .context("unsupported archive member listing line")?;
        ensure!(
            !value.chars().any(|c| c.is_control()),
            "archive member listing contains a control character"
        );
        ensure!(
            !result.contains_key(key),
            "duplicate field in archive member listing: {key}"
        );
        if matches!(key, "Link" | "Symbolic Link" | "Hard Link" | "Copy Link")
            && !matches!(value, "" | "-")
        {
            bail!("unsupported linked or special archive member");
        }
        result.insert(key, value);
    }
    Ok(result)
}

struct Listed {
    argument: String,
    entry: Entry,
    attributes: Attributes,
}

/// The UTC seconds of a listed `YYYY-MM-DD HH:MM:SS` time. 7-Zip prints local time, using
/// today's offset for every date. A format that stores local time comes out as stored, so it
/// takes the offset of its own date.
fn modified_seconds(value: &str, stored_local: bool) -> Option<i64> {
    let mut parts = value
        .split(['-', ' ', ':', '.'])
        .map(|part| part.parse::<u16>().ok());
    let mut next = || parts.next().flatten();
    let year = i32::from(next()?);
    let month = time::Month::try_from(u8::try_from(next()?).ok()?).ok()?;
    let day = u8::try_from(next()?).ok()?;
    let hour = u8::try_from(next()?).ok()?;
    let minute = u8::try_from(next()?).ok()?;
    let second = u8::try_from(next().unwrap_or(0)).ok()?;
    let printed = time::PrimitiveDateTime::new(
        time::Date::from_calendar_date(year, month, day).ok()?,
        time::Time::from_hms(hour, minute, second).ok()?,
    )
    .assume_utc()
    .unix_timestamp();
    Some(if stored_local {
        local_time::to_utc(printed)
    } else {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        printed - local_time::offset(now)
    })
}

/// The permission bits of a listed mode such as `-rwxr-xr-x`.
fn mode_bits(mode: &str) -> Option<u32> {
    let bits = mode.get(1..10)?.bytes().fold(0, |bits, flag| {
        bits << 1 | u32::from(!matches!(flag, b'-' | b'S' | b'T'))
    });
    (bits != 0).then_some(bits)
}

fn parse_listing(text: &str, action: Action<'_>, stored_local: bool) -> Result<Vec<Listed>> {
    let mut catalog = Catalog::default();
    let mut result = Vec::new();
    let mut root_seen = false;
    let text = text.replace("\r\n", "\n");
    for record in text.split("\n\n").filter(|part| !part.trim().is_empty()) {
        ensure!(
            record.starts_with("Path = "),
            "unexpected archive tool listing record"
        );
        let fields = property_set(record)?;
        let raw = *fields
            .get("Path")
            .context("archive tool omitted member name")?;
        let size_field = *fields
            .get("Size")
            .context("archive tool omitted member size")?;
        ensure!(
            fields.get("Encrypted").is_none_or(|value| *value == "-"),
            "encrypted members require a different reader"
        );
        for flag in [
            "Split Before",
            "Split After",
            "Anti",
            "Alternate Stream",
            "Reparse Point",
        ] {
            ensure!(
                fields
                    .get(flag)
                    .is_none_or(|value| matches!(*value, "-" | "")),
                "unsupported archive member flag: {flag}"
            );
        }
        ensure!(
            fields
                .get("Alternate Streams")
                .is_none_or(|value| matches!(*value, "" | "-" | "0")),
            "unsupported alternate streams"
        );
        let attributes = fields.get("Attributes").copied().unwrap_or("");
        let ntfs = attributes.split_whitespace().next().unwrap_or("");
        ensure!(!ntfs.contains('L'), "unsupported reparse member");
        let mode = fields.get("Mode").copied().or_else(|| {
            attributes.split_whitespace().find(|word| {
                word.len() >= 10 && word.as_bytes()[1..].iter().all(|b| b"rwx-stST".contains(b))
            })
        });
        if let Some(mode) = mode {
            ensure!(
                mode.is_empty() || mode.starts_with(['d', '-']),
                "unsupported special archive member"
            );
        }
        let is_dir = match fields.get("Folder").copied() {
            Some("+") => true,
            Some("-") | None => ntfs.contains('D') || mode.is_some_and(|s| s.starts_with('d')),
            _ => bail!("unsupported archive folder marker"),
        };
        // Some formats, such as WIM, leave the size of a folder empty.
        let size = if is_dir && size_field.is_empty() {
            0
        } else {
            size_field
                .parse::<u64>()
                .with_context(|| format!("invalid archive member size {size_field:?}"))?
        };
        if !is_dir
            && let Some(links) = fields.get("Links")
            && !links.is_empty()
        {
            ensure!(
                links.parse::<u64>()? <= 1,
                "unsupported multiply linked archive file"
            );
        }
        let logical = raw.replace('\\', "/");
        let Some(name) = common::entry_name(&logical, is_dir) else {
            ensure!(
                !root_seen && size == 0,
                "duplicate or invalid archive root directory"
            );
            root_seen = true;
            continue;
        };
        let modified_unix_seconds = fields
            .get("Modified")
            .and_then(|value| modified_seconds(value, stored_local));
        let attributes = Attributes {
            modified: modified_unix_seconds.and_then(|seconds| {
                let offset = Duration::from_secs(seconds.unsigned_abs());
                if seconds < 0 {
                    SystemTime::UNIX_EPOCH.checked_sub(offset)
                } else {
                    SystemTime::UNIX_EPOCH.checked_add(offset)
                }
            }),
            mode: mode.and_then(mode_bits),
        };
        let entry = Entry {
            name: name.into(),
            size,
            is_dir,
            modified_unix_seconds,
        };
        catalog.add(&entry)?;
        result.push(Listed {
            entry,
            attributes,
            argument: raw.to_owned(),
        });
    }
    action.checked_selection(&catalog)?;
    Ok(result)
}

pub(crate) fn visit(
    path: &Path,
    options: &Options,
    action: Action<'_>,
    format: Format,
    check: &mut dyn FnMut(&[Entry]) -> Result<()>,
) -> Result<Vec<Entry>> {
    common::no_password(options)?;
    let archive_path = path.canonicalize()?;
    let archive_arg = archive_path
        .to_str()
        .context("non-UTF-8 archive filename is unsupported by this backend")?;
    let kind = format!("-t{}", format.handler());
    let listing_args: Vec<String> = ["l", "-slt", "-ba", "-sccUTF-8", "-bd", &kind, "--"]
        .into_iter()
        .chain([archive_arg])
        .map(str::to_owned)
        .collect();
    // Probing 7-Zip, listing the archive and starting a full restore's decode each start 7-Zip,
    // which costs tens of milliseconds on Windows. Start the listing and the decode with the tool
    // the probe will most likely choose while it runs, and use them only if it chooses that tool.
    // The decode writes only into its pipe, which is read once the listing is approved.
    let guess = likely_seven();
    let early_listing = guess.clone().map(|exe| {
        let args = listing_args.clone();
        std::thread::spawn(move || {
            inventory(&exe, &args.iter().map(String::as_str).collect::<Vec<_>>())
        })
    });
    let mut early = Early(None);
    if let Action::Extract { members, .. } = action
        && members.members().is_empty()
        && let Some(exe) = &guess
    {
        let args = extract_args(&kind, archive_arg, &[]);
        early.0 = command(exe).args(args).stdout(Stdio::piped()).spawn().ok();
        if let Some(stdout) = early.0.as_ref().and_then(|child| child.stdout.as_ref()) {
            widen_pipe(stdout);
        }
    }
    let reader = seven_tool()
        .filter(|tool| tool.supports(format))
        .with_context(|| {
            format!(
                "install the full 7-Zip CLI to open {} archives",
                format.name()
            )
        })?;
    let listing = match early_listing {
        Some(job) if guess.as_deref() == Some(reader.path.as_path()) => job
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("archive listing stopped unexpectedly")))?,
        _ => {
            early.stop();
            let args: Vec<&str> = listing_args.iter().map(String::as_str).collect();
            inventory(&reader.path, &args)?
        }
    };
    let entries = parse_listing(&listing, action, format.stores_local_time())?;
    // The caller approves the listing before anything is tested or written.
    check(
        &entries
            .iter()
            .map(|item| item.entry.clone())
            .collect::<Vec<_>>(),
    )?;
    if matches!(action, Action::Test) {
        test_with_progress(&reader.path, &kind, archive_arg)?;
    }
    if matches!(action, Action::Extract { .. }) {
        let folders: Vec<&Listed> = entries.iter().filter(|item| item.entry.is_dir).collect();
        let wanted: Vec<&Listed> = entries
            .iter()
            .filter(|item| !item.entry.is_dir && action.wants(&item.entry.name))
            .collect();
        if wanted.is_empty() {
            create_folders(&folders, action)?;
        } else {
            let tool = &reader.path;
            let lists = (&entries[..], &wanted[..], &folders[..]);
            stream_members(tool, &kind, archive_arg, lists, &mut early, action)?;
        }
        // 7-Zip writes only bytes, so times and permissions are set once everything is there.
        for item in &wanted {
            item.attributes.apply(action, &item.entry)?;
        }
        common::apply_directories(
            action,
            folders.iter().map(|item| (&item.entry, item.attributes)),
        )?;
    }
    Ok(entries.into_iter().map(|item| item.entry).collect())
}

/// A full restore's 7-Zip decode, started before its listing was approved. It writes only into
/// its pipe, which nothing reads until then. Dropping it unused stops 7-Zip.
struct Early(Option<Child>);

impl Early {
    fn take(&mut self) -> Option<Child> {
        self.0.take()
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            stop(&mut child);
        }
    }
}

impl Drop for Early {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            stop(child);
        }
    }
}

/// `7z x` arguments that write the archive's members, or only `include`, to stdout.
fn extract_args(kind: &str, archive_arg: &str, include: &[&Listed]) -> Vec<String> {
    let mut args: Vec<String> = ["x", "-so", "-spd", "-r-", "-bso0", "-bsp0", "-bd", kind]
        .into_iter()
        .map(str::to_owned)
        .collect();
    args.extend(include.iter().map(|item| format!("-i!{}", item.argument)));
    args.extend(["--".to_owned(), archive_arg.to_owned()]);
    args
}

fn create_folders(folders: &[&Listed], action: Action<'_>) -> Result<()> {
    for item in folders {
        action.directory(&item.entry)?;
    }
    Ok(())
}

/// Members named on the command line one by one; beyond this, stream every file and skip the rest.
const MAX_INCLUDE_ARGUMENTS: usize = 256;

/// How long those names may be together. Windows limits a command line to 32,767 characters,
/// and the rest of the command needs room too.
const MAX_INCLUDE_LENGTH: usize = 30_000;

fn fits_command_line(wanted: &[&Listed]) -> bool {
    // Each name takes `-i!`, two quotes and a space besides itself.
    let length = |item: &&Listed| item.argument.encode_utf16().count() + 6;
    wanted.len() <= MAX_INCLUDE_ARGUMENTS
        && wanted.iter().map(length).sum::<usize>() <= MAX_INCLUDE_LENGTH
}

/// Restore regular members in one decode pass. 7-Zip writes the selected members to stdout,
/// concatenated in archive order, and they are split here by their listed sizes. The external
/// command writes only stdout; all filesystem output is ours.
///
/// One pass matters for solid archives, where each separate extraction decodes the solid block
/// from its start again.
fn stream_members(
    exe: &Path,
    kind: &str,
    archive_arg: &str,
    (entries, wanted, folders): (&[Listed], &[&Listed], &[&Listed]),
    early: &mut Early,
    action: Action<'_>,
) -> Result<()> {
    let files = entries.iter().filter(|item| !item.entry.is_dir).count();
    let filtered = wanted.len() < files && fits_command_line(wanted);
    let streamed: Vec<&Listed> = if filtered {
        wanted.to_vec()
    } else {
        entries.iter().filter(|item| !item.entry.is_dir).collect()
    };
    let args = extract_args(kind, archive_arg, if filtered { wanted } else { &[] });
    // One large member on macOS: 7-Zip's stdout is the output file created here at the checked
    // path, so the bytes skip the pipe and the copy through this process. 7-Zip still opens no
    // path. Windows keeps the pipe, which measured faster with Defender (0.37 s against 0.45 s
    // for one 384 MiB member). Linux keeps the pipe too: widened and spliced, it overlaps the
    // listing and beat writing the file directly.
    if cfg!(not(any(windows, target_os = "linux")))
        && let [only] = streamed.as_slice()
        && only.entry.size > PARALLEL_MEMBER_BYTES
        && let Some(file) = action.output(&only.entry)?
    {
        early.stop();
        create_folders(folders, action)?;
        return stream_to_file(exe, &args, only, file);
    }
    // An early decode was started with exactly these arguments: only for a full restore.
    let mut child = match early.take() {
        Some(child) if !filtered => child,
        unused => {
            if let Some(mut child) = unused {
                stop(&mut child);
            }
            command(exe).args(&args).stdout(Stdio::piped()).spawn()?
        }
    };
    let mut stdout = child.stdout.take().context("missing member stream")?;
    widen_pipe(&stdout);
    // Folders are made while the members stream in: on some file systems a folder costs as much
    // as hundreds of small files. A writer makes any parent folder it needs itself.
    let (folders_made, result) = std::thread::scope(|scope| {
        let folders_made = scope.spawn(move || create_folders(folders, action));
        let result = write_members(&mut stdout, &streamed, action);
        (folders_made.join(), result)
    });
    let result = result.and_then(|()| {
        folders_made.unwrap_or_else(|_| bail!("folder creation stopped unexpectedly"))
    });
    if let Err(error) = result {
        stop(&mut child);
        return Err(error);
    }
    ensure!(
        child.wait()?.success(),
        "7-Zip could not extract the archive members"
    );
    Ok(())
}

/// Let 7-Zip write one member straight into the file created for it. The file's growing size is
/// the progress, and a cancel stops 7-Zip within a few milliseconds.
fn stream_to_file(exe: &Path, args: &[String], item: &Listed, file: File) -> Result<()> {
    let written = file.try_clone()?;
    let mut child = command(exe).args(args).stdout(Stdio::from(file)).spawn()?;
    use std::time::{Duration, Instant};
    // Notice 7-Zip finishing within a millisecond, since that wait adds to the restore. Read the
    // file's size for progress less often: on Windows, frequent size queries slow 7-Zip's writes.
    const SIZE_EVERY: Duration = Duration::from_millis(50);
    let mut reported = 0;
    let mut sized = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let progress = if sized.elapsed() >= SIZE_EVERY {
            sized = Instant::now();
            let size = written.metadata()?.len();
            let step = size.saturating_sub(reported);
            reported = reported.max(size);
            progress::advance(step)
        } else {
            progress::checkpoint()
        };
        if let Err(error) = progress {
            stop(&mut child);
            return Err(error.into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let size = written.metadata()?.len();
    progress::advance(size.saturating_sub(reported))?;
    ensure!(
        status.success(),
        "7-Zip could not extract the archive members"
    );
    ensure!(
        size == item.entry.size,
        "member length differs from the archive listing: {:?}",
        item.entry.name
    );
    Ok(())
}

/// Phase name for a test that 7-Zip performs and reports as a percentage.
pub const CHECKING_MEMBERS: &str = "Checking every member";

/// Members up to this size are read into memory and written by a pool of threads; larger ones
/// are written straight from the stream.
const PARALLEL_MEMBER_BYTES: u64 = 4 << 20;
/// Writer threads, and members that may wait for one.
const WRITERS: usize = 8;
const QUEUED_MEMBERS: usize = 64;

/// Let 7-Zip run further ahead of the reader. Linux's default 64 KiB pipe nearly doubled the
/// time to stream one 384 MiB member (0.42 s against 0.24 s with 1 MiB). A larger size is a
/// request: the system may refuse it, and the default still works.
fn widen_pipe(stdout: &ChildStdout) {
    #[cfg(target_os = "linux")]
    let _ = rustix::pipe::fcntl_setpipe_size(stdout, 1 << 20);
    #[cfg(not(target_os = "linux"))]
    let _ = stdout;
}

/// Write a member too large to hold in memory straight from the stream. On Linux the kernel
/// moves the bytes from 7-Zip's pipe into the file without copying them through this process.
fn write_large(stdout: &mut ChildStdout, item: &Listed, action: Action<'_>) -> Result<()> {
    #[cfg(target_os = "linux")]
    if let Some(file) = action.output(&item.entry)? {
        return splice_member(stdout, &file, item.entry.size)
            .with_context(|| format!("reading archive member {:?}", item.entry.name));
    }
    action.content(&item.entry, stdout.take(item.entry.size))
}

#[cfg(target_os = "linux")]
fn splice_member(stdout: &ChildStdout, file: &File, size: u64) -> Result<()> {
    use rustix::pipe::{SpliceFlags, splice};
    const STEP: u64 = 1 << 20;
    let mut left = size;
    while left > 0 {
        let step = left.min(STEP) as usize;
        let moved = match splice(stdout, None, file, None, step, SpliceFlags::MOVE) {
            Ok(moved) => moved as u64,
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(io::Error::from(error).into()),
        };
        ensure!(moved > 0, "member is shorter than its declared length");
        left -= moved;
        progress::advance(moved)?;
    }
    Ok(())
}

/// Split 7-Zip's member stream into files. One thread reads the stream in order; creating and
/// writing small files runs on several threads, which is where many-file archives spend their
/// time. The first error stops the reader and is returned.
fn write_members(stdout: &mut ChildStdout, streamed: &[&Listed], action: Action<'_>) -> Result<()> {
    use std::sync::{Mutex, mpsc};
    let failure: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let failed = || failure.lock().map(|slot| slot.is_some()).unwrap_or(true);
    let fail = |error: anyhow::Error| {
        if let Ok(mut slot) = failure.lock()
            && slot.is_none()
        {
            *slot = Some(error);
        }
    };
    let (sender, receiver) = mpsc::sync_channel::<(&Listed, Vec<u8>)>(QUEUED_MEMBERS);
    let receiver = Mutex::new(receiver);
    std::thread::scope(|scope| {
        for _ in 0..WRITERS {
            scope.spawn(|| {
                loop {
                    let next = receiver.lock().ok().and_then(|queue| queue.recv().ok());
                    let Some((item, data)) = next else { break };
                    if failed() {
                        continue;
                    }
                    if let Err(error) = action.content(&item.entry, &data[..]) {
                        fail(error);
                    }
                }
            });
        }
        let read = (|| -> Result<()> {
            for item in streamed {
                if failed() {
                    return Ok(());
                }
                let size = item.entry.size;
                if !action.wants(&item.entry.name) {
                    common::copy_exact((&mut *stdout).take(size), io::sink(), size)?;
                } else if size <= PARALLEL_MEMBER_BYTES {
                    let mut data = Vec::with_capacity(size as usize);
                    (&mut *stdout).take(size).read_to_end(&mut data)?;
                    ensure!(
                        data.len() as u64 == size,
                        "member is shorter than its declared length: {:?}",
                        item.entry.name
                    );
                    if sender.send((item, data)).is_err() {
                        return Ok(());
                    }
                } else {
                    write_large(stdout, item, action)?;
                }
            }
            ensure!(
                stdout.read(&mut [0])? == 0,
                "7-Zip produced more member data than the archive listing declared"
            );
            Ok(())
        })();
        drop(sender);
        if let Err(error) = read {
            fail(error);
        }
    });
    match failure.into_inner() {
        Ok(None) => Ok(()),
        Ok(Some(error)) => Err(error),
        Err(_) => bail!("a member writer stopped unexpectedly"),
    }
}

/// Run `7z t` and report its own percentage as progress. A cancel stops 7-Zip within a
/// moment even while it prints nothing, because this thread polls instead of reading.
fn test_with_progress(exe: &Path, kind: &str, archive_arg: &str) -> Result<()> {
    progress::phase(CHECKING_MEMBERS, 100);
    // `-bsp1` sends 7-Zip's percentage to stdout. Do not add `-bd`: it disables it again.
    let mut child = command(exe)
        .args(["t", "-bso0", "-bse0", "-bsp1", kind, "--", archive_arg])
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().context("missing test progress")?;
    let reader = std::thread::spawn(move || read_percentages(stdout));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if let Err(error) = progress::checkpoint() {
            stop(&mut child);
            let _ = reader.join();
            return Err(error.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let _ = reader.join();
    ensure!(
        status.success(),
        "7-Zip reported archive data or checksum failure"
    );
    Ok(())
}

/// Parse "NN%" updates from 7-Zip, which separates them with backspaces.
fn read_percentages(mut stdout: impl Read) {
    let mut buffer = [0; 512];
    let mut digits = Vec::new();
    while let Ok(read) = stdout.read(&mut buffer) {
        if read == 0 {
            return;
        }
        for &byte in &buffer[..read] {
            match byte {
                b'0'..=b'9' => digits.push(byte),
                b'%' => {
                    if let Ok(percent) = std::str::from_utf8(&digits).unwrap_or("").parse::<u64>() {
                        // The polling thread handles a cancel.
                        let _ = progress::set_done(percent.min(100));
                    }
                    digits.clear();
                }
                _ => digits.clear(),
            }
        }
    }
}

/// Copy the inputs for RAR to pack, with the times and permissions it is to record.
fn stage_sources(staged: &Path, sources: &[Source]) -> Result<()> {
    let mut folders = Vec::new();
    for source in sources {
        let metadata = fs::metadata(&source.path)?;
        if source.is_dir {
            let folder = staged.join(zipwiz_model::member_path(&source.name)?);
            fs::create_dir_all(&folder)?;
            folders.push((folder, metadata));
        } else {
            let mut dest = common::new_output(staged, &source.name)?;
            common::copy_exact(File::open(&source.path)?, &mut dest, source.size)?;
            dest.flush()?;
            dest.set_times(fs::FileTimes::new().set_modified(metadata.modified()?))?;
            // The copy stays readable for RAR whoever owns the source.
            #[cfg(unix)]
            set_mode(&dest, &metadata, 0o400)?;
        }
    }
    // A folder's time changes while its children are written, so folders come last.
    folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.components().count()));
    for (folder, metadata) in folders {
        fs::set_times(
            &folder,
            fs::FileTimes::new().set_modified(metadata.modified()?),
        )?;
        // The owner keeps write access, so the private copies can be removed.
        #[cfg(unix)]
        set_mode(&File::open(&folder)?, &metadata, 0o700)?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(copy: &File, source: &fs::Metadata, owner: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = source.permissions().mode() & 0o777 | owner;
    copy.set_permissions(fs::Permissions::from_mode(mode))
}

pub(crate) fn create_rar(path: &Path, sources: &[Source], options: &Options) -> Result<()> {
    common::no_password(options)?;
    let writer =
        rar_tool().context("RAR creation requires a user-installed RAR command-line executable")?;
    ensure!(
        seven_tool().is_some_and(|tool| tool.supports(Format::Rar5)),
        "RAR creation requires full 7-Zip to verify the result"
    );
    let level = common::level(options, [1, 3, 5], 0, 5)?;
    ensure!(!sources.is_empty(), "RAR creation requires an input member");
    let scratch = zipwiz_model::private_folder("zipwiz-rar-", &std::env::temp_dir())?;
    let staged = scratch.path().join("files");
    fs::create_dir(&staged)?;
    stage_sources(&staged, sources)?;
    let rar = scratch.path().join("payload.rar");
    let status = command(&writer)
        .current_dir(&staged)
        .args([
            "a",
            "-ma5",
            "-cfg-",
            "-idq",
            "-mt1",
            "-r",
            &format!("-m{level}"),
            "--",
        ])
        .arg(&rar)
        .arg(".")
        .stdout(Stdio::null())
        .status()?;
    ensure!(
        status.success(),
        "RAR executable could not create the archive"
    );
    let mut output = File::create(path)?;
    io::copy(&mut File::open(rar)?, &mut output)?;
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_not_put_on_the_command_line() {
        let listed = |name: String| Listed {
            entry: Entry {
                name: name.clone(),
                size: 0,
                is_dir: false,
                modified_unix_seconds: None,
            },
            argument: name,
            attributes: Attributes::default(),
        };
        let short: Vec<Listed> = (0..200).map(|i| listed(format!("{i}"))).collect();
        let long: Vec<Listed> = (0..200)
            .map(|i| listed(format!("{}{i}", "n".repeat(170))))
            .collect();
        assert!(fits_command_line(&short.iter().collect::<Vec<_>>()));
        assert!(!fits_command_line(&long.iter().collect::<Vec<_>>()));
    }

    #[test]
    fn listed_modes_and_times_are_read() {
        assert_eq!(mode_bits("-rwxr-xr-x"), Some(0o755));
        assert_eq!(mode_bits("drwSr--r-T"), Some(0o644));
        assert_eq!(mode_bits("----------"), None);
        let noon = 1_579_089_600;
        assert_eq!(
            modified_seconds("2020-01-15 12:00:00.1234567", true),
            Some(local_time::to_utc(noon))
        );
        assert_eq!(modified_seconds("", true), None);
    }

    #[test]
    fn rar_copies_keep_the_source_times() -> Result<()> {
        let root = tempfile::tempdir()?;
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        let times = fs::FileTimes::new().set_modified(old);
        let folder = root.path().join("folder");
        fs::create_dir(&folder)?;
        let file = folder.join("run");
        fs::write(&file, "data")?;
        File::options().write(true).open(&file)?.set_times(times)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o750))?;
        }
        fs::set_times(&folder, times)?;
        let source = |path: &Path, name: &str, is_dir: bool| Source {
            path: path.to_owned(),
            name: name.into(),
            size: if is_dir { 0 } else { 4 },
            is_dir,
        };
        let staged = root.path().join("staged");
        fs::create_dir(&staged)?;
        stage_sources(
            &staged,
            &[
                source(&folder, "folder", true),
                source(&file, "folder/run", false),
            ],
        )?;
        assert_eq!(fs::metadata(staged.join("folder"))?.modified()?, old);
        let copy = fs::metadata(staged.join("folder/run"))?;
        assert_eq!(copy.modified()?, old);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(copy.permissions().mode() & 0o777, 0o750);
        }
        Ok(())
    }
}
