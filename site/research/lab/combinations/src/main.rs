use std::collections::{BTreeMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use zipwiz_lab::{Config, Entry, configs, decode, encode};

const DEFAULT_SEED: u64 = 12345;
const HELP: &str = "Usage:
  zipwiz-lab --root <case-root> --out <new.csv> [--cases <id,id>] [--configs <id,id>]
             [--rounds <n>] [--warmups <n>] [--seed <n>]
  zipwiz-lab --list-configs
  zipwiz-lab create <config-id> <fixture-dir> <new-archive>
  zipwiz-lab extract <archive> <new-directory>

The root's immediate directories are cases. Each contributes its regular files
recursively. Defaults: all cases/configs, 3 measured rounds, 1 warmup, seed 12345.
Each round shuffles case order, then configuration order separately for each case.
The CSV includes every attempted sample. Exclude rows with phase=warmup from statistics.";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("zipwiz-lab: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(());
    }
    match args.first().and_then(|arg| arg.to_str()) {
        Some("--list-configs") if args.len() == 1 => {
            let mut ids: Vec<_> = configs().into_iter().map(|config| config.id).collect();
            ids.sort_unstable();
            for id in ids {
                println!("{id}");
            }
            Ok(())
        }
        Some("create") => {
            let [_, id, fixture, archive] = args.as_slice() else {
                return Err("expected create <config-id> <fixture-dir> <new-archive>".into());
            };
            let id = id.to_str().ok_or("configuration ID must be UTF-8")?;
            create(id, Path::new(fixture), Path::new(archive))
        }
        Some("extract") => {
            let [_, archive, destination] = args.as_slice() else {
                return Err("expected extract <archive> <new-directory>".into());
            };
            extract(Path::new(archive), Path::new(destination))
        }
        _ => benchmark(Options::parse(args)?),
    }
}

struct Options {
    root: PathBuf,
    output: PathBuf,
    cases: Option<Vec<String>>,
    configs: Option<Vec<String>>,
    rounds: usize,
    warmups: usize,
    seed: u64,
}

impl Options {
    fn parse(args: Vec<OsString>) -> Result<Self, String> {
        let mut root = None;
        let mut output = None;
        let mut cases = None;
        let mut configs = None;
        let mut rounds = 3;
        let mut warmups = 1;
        let mut seed = DEFAULT_SEED;
        let mut seen = HashSet::new();
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            let name = flag.to_str().ok_or("option names must be UTF-8")?;
            if !seen.insert(flag.clone()) {
                return Err(format!("repeated option {name}"));
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {name}; see --help"))?;
            let text = || {
                value
                    .to_str()
                    .ok_or_else(|| format!("invalid value for {name}"))
            };
            match name {
                "--root" => root = Some(PathBuf::from(value)),
                "--out" => output = Some(PathBuf::from(value)),
                "--cases" => cases = Some(parse_ids(name, text()?)?),
                "--configs" => configs = Some(parse_ids(name, text()?)?),
                "--rounds" => {
                    rounds = text()?.parse().map_err(|_| "invalid --rounds value")?;
                }
                "--warmups" => {
                    warmups = text()?.parse().map_err(|_| "invalid --warmups value")?;
                }
                "--seed" => {
                    let value = text()?;
                    seed = match value.strip_prefix("0x") {
                        Some(hex) => u64::from_str_radix(hex, 16),
                        None => value.parse(),
                    }
                    .map_err(|_| "invalid --seed value")?;
                }
                _ => return Err(format!("unknown option {name}; see --help")),
            }
        }
        if rounds == 0 {
            return Err("--rounds must be at least one".into());
        }
        Ok(Self {
            root: root.ok_or("--root is required")?,
            output: output.ok_or("--out is required")?,
            cases,
            configs,
            rounds,
            warmups,
            seed,
        })
    }
}

fn parse_ids(flag: &str, value: &str) -> Result<Vec<String>, String> {
    let mut ids: Vec<_> = value.split(',').map(str::to_owned).collect();
    ids.sort_unstable();
    if ids[0].is_empty() || ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(format!(
            "{flag} requires distinct, nonempty comma-separated IDs"
        ));
    }
    Ok(ids)
}

fn io_error(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

fn read_fixture(root: &Path) -> Result<Vec<Entry>, String> {
    let metadata = fs::symlink_metadata(root).map_err(|error| io_error(root, error))?;
    if !metadata.is_dir() || is_link(&metadata) {
        return Err(format!("expected a regular directory: {}", root.display()));
    }
    let mut directories = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = directories.pop() {
        for item in fs::read_dir(&dir).map_err(|error| io_error(&dir, error))? {
            let item = item.map_err(|error| io_error(&dir, error))?;
            let path = item.path();
            let metadata = fs::symlink_metadata(&path).map_err(|error| io_error(&path, error))?;
            if is_link(&metadata) || !(metadata.is_file() || metadata.is_dir()) {
                return Err(format!("unsupported fixture entry: {}", path.display()));
            }
            if metadata.is_dir() {
                directories.push(path);
                continue;
            }
            let relative = path.strip_prefix(root).expect("fixture member under root");
            let mut parts = Vec::new();
            for part in relative.iter() {
                parts.push(part.to_str().ok_or_else(|| {
                    format!("fixture member path is not UTF-8: {}", path.display())
                })?);
            }
            let name = parts.join("/");
            validate_member_path(&name)?;
            let data = fs::read(&path).map_err(|error| io_error(&path, error))?;
            files.push(Entry { path: name, data });
        }
    }
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

#[cfg(windows)]
fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.is_symlink()
}

fn validate_member_path(path: &str) -> Result<(), String> {
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', '\0']) {
            return Err(format!("unsafe archive member path {path:?}"));
        }
        #[cfg(windows)]
        if !valid_windows_component(part) {
            return Err(format!("unsafe archive member path {path:?}"));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn valid_windows_component(part: &str) -> bool {
    if part.ends_with(['.', ' '])
        || part.contains([':', '<', '>', '"', '|', '?', '*'])
        || part.bytes().any(|byte| byte < 32)
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "AUX" | "CON" | "CONIN$" | "CONOUT$" | "NUL" | "PRN"
    ) {
        return false;
    }
    !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|port| {
            matches!(
                port,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn new_file(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| io_error(path, error))
}

fn create(id: &str, fixture: &Path, output: &Path) -> Result<(), String> {
    let config = configs()
        .into_iter()
        .find(|config| config.id == id)
        .ok_or_else(|| format!("unknown configuration {id:?}; see --list-configs"))?;
    let files = read_fixture(fixture)?;
    let archive = encode(&config, &files)?;
    new_file(output)?
        .write_all(&archive)
        .map_err(|error| io_error(output, error))
}

fn extract(input: &Path, destination: &Path) -> Result<(), String> {
    let archive = fs::read(input).map_err(|error| io_error(input, error))?;
    let entries = decode(&archive)?;
    for entry in &entries {
        validate_member_path(&entry.path)?;
    }
    let dir = DirBuilder::new();
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = dir;
        builder.mode(0o700);
        builder
    };
    dir.create(destination)
        .map_err(|error| io_error(destination, error))?;
    for entry in entries {
        let path = destination.join(entry.path);
        let parent = path.parent().expect("member path within destination");
        fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        new_file(&path)?
            .write_all(&entry.data)
            .map_err(|error| io_error(&path, error))?;
    }
    Ok(())
}

struct Case {
    id: String,
    files: Vec<Entry>,
    input_bytes: u64,
}

fn case_paths(root: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut paths = BTreeMap::new();
    for entry in fs::read_dir(root).map_err(|error| io_error(root, error))? {
        let entry = entry.map_err(|error| io_error(root, error))?;
        if entry
            .file_type()
            .map_err(|error| io_error(&entry.path(), error))?
            .is_dir()
        {
            let id = entry.file_name().into_string().map_err(|_| {
                format!(
                    "case directory name is not UTF-8: {}",
                    entry.path().display()
                )
            })?;
            paths.insert(id, entry.path());
        }
    }
    Ok(paths)
}

fn select<T>(
    kind: &str,
    mut choices: BTreeMap<String, T>,
    ids: Option<&[String]>,
) -> Result<BTreeMap<String, T>, String> {
    let selected = match ids {
        Some(ids) => {
            let mut selected = BTreeMap::new();
            for id in ids {
                let choice = choices
                    .remove(id)
                    .ok_or_else(|| format!("unknown {kind} {id:?}"))?;
                selected.insert(id.clone(), choice);
            }
            selected
        }
        None => choices,
    };
    if selected.is_empty() {
        return Err(format!("no {kind}s found"));
    }
    Ok(selected)
}

fn benchmark(options: Options) -> Result<(), String> {
    let mut roster = BTreeMap::new();
    for config in configs() {
        let id = config.id.clone();
        if roster.insert(id.clone(), config).is_some() {
            return Err(format!("duplicate configuration ID {id:?}"));
        }
    }
    let configs: Vec<_> = select("configuration", roster, options.configs.as_deref())?
        .into_values()
        .collect();
    let paths = select("case", case_paths(&options.root)?, options.cases.as_deref())?;
    let mut cases = Vec::new();
    for (id, path) in paths {
        let files = read_fixture(&path)?;
        let input_bytes = files.iter().map(|file| file.data.len() as u64).sum();
        cases.push(Case {
            id,
            files,
            input_bytes,
        });
    }
    let samples = options
        .rounds
        .checked_add(options.warmups)
        .and_then(|rounds| rounds.checked_mul(cases.len()))
        .and_then(|blocks| blocks.checked_mul(configs.len()))
        .ok_or("requested sample count exceeds the supported range")?;
    let mut csv = BufWriter::new(new_file(&options.output)?);
    writeln!(csv, "phase,round,case_position,config_position,sample,seed,case,config,entries,input_bytes,archive_bytes,encode_ns,decode_ns,archive_blake3,status,error")
        .and_then(|_| csv.flush())
        .map_err(|error| io_error(&options.output, error))?;

    let mut rng = SplitMix64(options.seed);
    let mut case_order: Vec<_> = (0..cases.len()).collect();
    let mut config_order: Vec<_> = (0..configs.len()).collect();
    let mut identities = vec![vec![None; configs.len()]; cases.len()];
    let mut completed = 0;
    eprintln!(
        "{} cases, {} configurations, {} total samples, seed {}",
        cases.len(),
        configs.len(),
        samples,
        options.seed
    );
    for (phase, rounds) in [("warmup", options.warmups), ("measure", options.rounds)] {
        for round in 1..=rounds {
            shuffle(&mut case_order, &mut rng);
            for (case_pos, &case_index) in case_order.iter().enumerate() {
                let case = &cases[case_index];
                shuffle(&mut config_order, &mut rng);
                for (config_pos, &config_index) in config_order.iter().enumerate() {
                    let config = &configs[config_index];
                    let mut sample = Sample::default();
                    let result =
                        sample.measure(case, config, &mut identities[case_index][config_index]);
                    let failure = result.as_ref().err().map(String::as_str);
                    let status = if failure.is_some() { "error" } else { "ok" };
                    writeln!(
                        csv,
                        "{phase},{round},{},{},{},{},{},{},{},{},{},{},{},{},{status},{}",
                        case_pos + 1,
                        config_pos + 1,
                        completed + 1,
                        options.seed,
                        Csv(&case.id),
                        Csv(&config.id),
                        case.files.len(),
                        case.input_bytes,
                        metric(sample.archive_bytes),
                        metric(sample.encode_ns),
                        metric(sample.decode_ns),
                        metric(sample.archive_digest),
                        Csv(failure.unwrap_or_default()),
                    )
                    .and_then(|_| csv.flush())
                    .map_err(|error| io_error(&options.output, error))?;
                    result.map_err(|error| {
                        format!(
                            "{phase} round {round}, {:?} / {:?}: {error}",
                            case.id, config.id
                        )
                    })?;
                    completed += 1;
                }
                eprintln!(
                    "{phase} {round}: {} ({completed}/{samples} samples)",
                    case.id
                );
            }
        }
    }
    assert_eq!(completed, samples);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ArchiveIdentity {
    bytes: usize,
    digest: blake3::Hash,
}

#[derive(Default)]
struct Sample {
    archive_bytes: Option<usize>,
    encode_ns: Option<u128>,
    decode_ns: Option<u128>,
    archive_digest: Option<blake3::Hash>,
}

impl Sample {
    fn measure(
        &mut self,
        case: &Case,
        config: &Config,
        previous: &mut Option<ArchiveIdentity>,
    ) -> Result<(), String> {
        let start = Instant::now();
        let archive = encode(config, &case.files);
        self.encode_ns = Some(start.elapsed().as_nanos());
        let archive = archive.map_err(|error| format!("encode failed: {error}"))?;
        self.archive_bytes = Some(archive.len());

        let start = Instant::now();
        let restored = decode(&archive);
        self.decode_ns = Some(start.elapsed().as_nanos());
        let restored = restored.map_err(|error| format!("decode failed: {error}"))?;
        verify_restored(&case.files, &restored)?;
        drop(restored);

        let digest = blake3::hash(&archive);
        self.archive_digest = Some(digest);
        let identity = ArchiveIdentity {
            bytes: archive.len(),
            digest,
        };
        if let Some(first) = previous {
            if *first != identity {
                return Err(format!(
                    "archive changed across repeats ({} bytes {} versus {} bytes {})",
                    first.bytes, first.digest, identity.bytes, identity.digest
                ));
            }
        } else {
            *previous = Some(identity);
        }
        Ok(())
    }
}

fn verify_restored(expected: &[Entry], restored: &[Entry]) -> Result<(), String> {
    if expected.len() != restored.len() {
        return Err(format!(
            "expected {} restored entries, got {}",
            expected.len(),
            restored.len()
        ));
    }
    for (expected, restored) in expected.iter().zip(restored) {
        if expected.path != restored.path {
            return Err(format!(
                "expected path {:?}, got {:?}",
                expected.path, restored.path
            ));
        }
        if expected.data != restored.data {
            return Err(format!(
                "restored bytes do not match for {:?}",
                expected.path
            ));
        }
    }
    Ok(())
}

fn metric(value: Option<impl ToString>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

struct Csv<'a>(&'a str);

impl std::fmt::Display for Csv<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.contains([',', '"', '\r', '\n']) {
            write!(out, "\"{}\"", self.0.replace('"', "\"\""))
        } else {
            out.write_str(self.0)
        }
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        bits ^ (bits >> 31)
    }

    fn below(&mut self, limit: u64) -> usize {
        let threshold = limit.wrapping_neg() % limit;
        loop {
            let random = self.next();
            if random >= threshold {
                return (random % limit) as usize;
            }
        }
    }
}

fn shuffle<T>(items: &mut [T], rng: &mut SplitMix64) {
    for index in (1..items.len()).rev() {
        let other = rng.below(index as u64 + 1);
        items.swap(index, other);
    }
}
