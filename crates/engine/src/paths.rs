use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization;
use zipwiz_model::{Entry, MAX_IMPLIED_FOLDERS, Selection, Source, member_path};

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(crate) fn inspect(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if is_link(&meta) => bail!("symbolic link or reparse point: {}", path.display()),
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("checking {}", path.display())),
    }
}

#[cfg(target_os = "macos")]
fn darwin_root_alias(path: &Path) -> Result<Option<PathBuf>> {
    use std::os::unix::fs::MetadataExt;

    let (relative, target, allow_sticky) = match path.to_str() {
        Some("/var") => ("private/var", "/private/var", false),
        Some("/tmp") => ("private/tmp", "/private/tmp", true),
        _ => return Ok(None),
    };
    let link = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => meta,
        Ok(_) => return Ok(None),
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("checking {}", path.display())),
    };
    let destination = fs::read_link(path)?;
    ensure!(
        link.uid() == 0 && (destination == Path::new(relative) || destination == Path::new(target)),
        "untrusted macOS system alias: {}",
        path.display()
    );
    for (anchor, allow_sticky) in [("/", false), ("/private", false), (target, allow_sticky)] {
        let meta = fs::symlink_metadata(anchor).with_context(|| format!("checking {anchor}"))?;
        ensure!(
            meta.is_dir()
                && meta.uid() == 0
                && (meta.mode() & 0o022 == 0 || (allow_sticky && meta.mode() & 0o1000 != 0)),
            "untrusted macOS system directory: {anchor}"
        );
    }
    Ok(Some(PathBuf::from(target)))
}

/// Walk the spelling supplied by the caller before resolving each component.
pub(crate) fn checked_path(path: &Path) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "path is empty");
    let absolute = std::path::absolute(path)?;
    let mut resolved = PathBuf::new();
    let mut current = None;
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => resolved.push(component),
            Component::CurDir => continue,
            Component::ParentDir => {
                ensure!(
                    current.as_ref().is_none_or(Metadata::is_dir),
                    "{} is not a directory",
                    resolved.display()
                );
                ensure!(resolved.pop(), "path escapes its root: {}", path.display());
                current = inspect(&resolved)?;
            }
            Component::Normal(name) => {
                ensure!(
                    current.as_ref().is_none_or(Metadata::is_dir),
                    "{} is not a directory",
                    resolved.display()
                );
                resolved.push(name);
                #[cfg(target_os = "macos")]
                if let Some(target) = darwin_root_alias(&resolved)? {
                    resolved = target;
                }
                current = inspect(&resolved)?;
            }
        }
    }
    Ok(resolved)
}

/// Resolve links in the folders above what the user named, such as a `Documents` folder kept
/// on another disk. The checks for links apply from the named file or folder down.
fn follow_parent(path: &Path) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "path is empty");
    let absolute = std::path::absolute(path)?;
    let Some(parent) = absolute.parent().filter(|_| absolute.file_name().is_some()) else {
        return Ok(absolute);
    };
    for existing in parent.ancestors() {
        match fs::canonicalize(existing) {
            Ok(real) => return Ok(real.join(absolute.strip_prefix(existing)?)),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(error) => {
                return Err(error).with_context(|| format!("checking {}", existing.display()));
            }
        }
    }
    Ok(absolute)
}

pub(crate) fn existing_path(path: &Path) -> Result<(PathBuf, Metadata)> {
    let path = checked_path(&follow_parent(path)?)?;
    let meta =
        inspect(&path)?.with_context(|| format!("path does not exist: {}", path.display()))?;
    Ok((fs::canonicalize(&path)?, meta))
}

/// The set that a RAR volume belongs to: `a` for `a.rar`, `a.r00` and `a.part2.rar`.
fn rar_set(path: &Path) -> Option<String> {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let (stem, extension) = name.rsplit_once('.')?;
    let volume = extension
        .strip_prefix(|first: char| matches!(first, 'r'..='z'))
        .is_some_and(|rest| rest.len() == 2 && number(rest));
    if extension != "rar" && !volume {
        return None;
    }
    let set = stem
        .rsplit_once(".part")
        .filter(|(_, part)| number(part))
        .map_or(stem, |(set, _)| set);
    Some(set.to_owned())
}

/// The files that hold an archive. 7-Zip opens the other volumes of a RAR set by itself.
pub(crate) fn volumes(archive: &Path) -> Vec<PathBuf> {
    let mut files = vec![archive.to_path_buf()];
    if let Some(set) = rar_set(archive)
        && let Some(parent) = archive.parent()
        && let Ok(items) = fs::read_dir(parent)
    {
        files.extend(
            items
                .flatten()
                .map(|item| item.path())
                .filter(|path| rar_set(path).as_ref() == Some(&set)),
        );
    }
    files
}

#[cfg(test)]
#[test]
fn finds_the_other_volumes_of_a_rar_set() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let found = |name: &str| {
        let mut names: Vec<_> = volumes(&temp.path().join(name))
            .iter()
            .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        names.sort();
        names.dedup();
        names
    };
    for name in [
        "a.part1.rar",
        "A.part2.RAR",
        "a.zip",
        "a.rtf",
        "ab.rar",
        "b.rar",
        "b.r00",
        "b.s01",
        "b.parts.rar",
        "b.r00.txt",
    ] {
        fs::write(temp.path().join(name), "")?;
    }
    assert_eq!(found("a.part1.rar"), ["A.part2.RAR", "a.part1.rar"]);
    assert_eq!(found("b.rar"), ["b.r00", "b.rar", "b.s01"]);
    assert_eq!(found("a.zip"), ["a.zip"]);
    Ok(())
}

pub(crate) fn nearest_directory(path: &Path) -> Result<PathBuf> {
    let mut parent = path;
    loop {
        if let Some(meta) = inspect(parent)? {
            ensure!(meta.is_dir(), "{} is not a directory", parent.display());
            return Ok(parent.to_path_buf());
        }
        parent = parent.parent().context("missing destination directory")?;
    }
}

/// Where to restore to. Members are checked below the destination, so a link that the user
/// named as the destination is followed.
pub(crate) fn canonical_destination(path: &Path) -> Result<PathBuf> {
    if !path.as_os_str().is_empty() && path.is_dir() {
        return Ok(fs::canonicalize(path)?);
    }
    canonical_target(path)
}

pub(crate) fn canonical_target(path: &Path) -> Result<PathBuf> {
    let path = checked_path(&follow_parent(path)?)?;
    if inspect(&path)?.is_some() {
        return Ok(fs::canonicalize(path)?);
    }
    let ancestor = nearest_directory(path.parent().context("missing destination parent")?)?;
    Ok(fs::canonicalize(&ancestor)?.join(path.strip_prefix(&ancestor)?))
}

fn portable_key(name: &str) -> String {
    // ASCII is already normalized, and each ASCII character upper-cases to one ASCII character,
    // so this gives the same key as the Unicode path at a fraction of the cost.
    if name.is_ascii() {
        return name.to_ascii_uppercase();
    }
    unicode_key(name)
}

/// Canonical normalization plus a conservative case-insensitive key.
fn unicode_key(name: &str) -> String {
    name.nfc().flat_map(char::to_uppercase).nfc().collect()
}

#[cfg(test)]
#[test]
fn ascii_keys_match_the_unicode_key() {
    let every: String = (0u8..128).map(char::from).collect();
    for name in [every.as_str(), "src/Lib/main.rs", "ÅNGSTRÖM", "a/b"] {
        assert_eq!(portable_key(name), unicode_key(name), "{name:?}");
    }
}

#[cfg(test)]
#[test]
fn catalog_finds_conflicts_below_shared_parents() {
    let deep = format!("{}file", "a/".repeat(16_000));
    assert!(
        catalog([
            (deep.as_str(), false),
            ("Top/Sub/one", false),
            ("Top", true)
        ])
        .is_ok()
    );
    for names in [
        [("Top/Sub/one", false), ("Top/Sub/one", false)],
        [("Top/Sub", false), ("Top/Sub/one", false)],
        [("Top/Sub/one", false), ("Top/Sub", false)],
        [("Top", true), ("Top", true)],
        [("Top/caf\u{e9}/one", false), ("Top/cafe\u{301}/two", false)],
    ] {
        assert!(catalog(names).is_err(), "{names:?}");
    }
    assert_eq!(
        catalog([("Top/Sub/one", false), ("Top/sub/two", false)])
            .unwrap_err()
            .to_string(),
        r#"portable member-name collision: "Top/Sub" and "Top/sub""#
    );
    let many: Vec<_> = (0..100).map(|i| format!("{i}/{deep}")).collect();
    let error = catalog(many.iter().map(|name| (name.as_str(), false))).unwrap_err();
    assert!(error.to_string().contains("without listing them"));
}

pub(crate) fn is_within(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut path = path.components();
        root.components().all(|expected| {
            path.next().is_some_and(|candidate| {
                portable_key(&candidate.as_os_str().to_string_lossy())
                    == portable_key(&expected.as_os_str().to_string_lossy())
            })
        })
    }
    #[cfg(not(windows))]
    path.starts_with(root)
}

pub(crate) fn collect_inputs(inputs: &[PathBuf]) -> Result<Vec<Source>> {
    let mut roots: Vec<(PathBuf, String, Metadata)> = Vec::new();
    for input in inputs {
        let (path, meta) = existing_path(input)?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .with_context(|| format!("input needs a UTF-8 base name: {}", path.display()))?;
        member_path(name)?;
        for (root, _, _) in &roots {
            ensure!(
                !is_within(&path, root) && !is_within(root, &path),
                "input paths overlap: {} and {}",
                path.display(),
                root.display()
            );
        }
        roots.push((path.clone(), name.to_owned(), meta));
    }
    let mut files = Vec::new();
    for (path, name, meta) in roots {
        walk(&path, &name, &meta, &mut files, &mut |_, _, _| Ok(()))?;
    }
    finish_sources(&mut files)?;
    Ok(files)
}

pub(crate) fn collect_tree(root: &Path) -> Result<Vec<Source>> {
    collect_tree_with(root, &mut |_, _, _| Ok(()))
}

pub(crate) struct DirectoryAttrs {
    pub(crate) name: String,
    pub(crate) modified: SystemTime,
    #[cfg(unix)]
    pub(crate) permissions: fs::Permissions,
}

pub(crate) fn collect_for_restore(root: &Path) -> Result<(Vec<Source>, Vec<DirectoryAttrs>)> {
    let mut directories = Vec::new();
    let sources = collect_tree_with(root, &mut |path, name, metadata| {
        directories.push(DirectoryAttrs {
            name: name.into(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            permissions: metadata.permissions(),
        });
        // The extracted mode belongs to the final directory. The private
        // stage still needs to be traversable and movable until publication.
        prepare_private_dir(path, metadata)
    })?;
    Ok((sources, directories))
}

fn collect_tree_with(
    root: &Path,
    on_directory: &mut impl FnMut(&Path, &str, &Metadata) -> Result<()>,
) -> Result<Vec<Source>> {
    let mut files = Vec::new();
    for item in fs::read_dir(root)? {
        let item = item?;
        let path = item.path();
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("member path is not UTF-8: {}", path.display()))?;
        let meta = inspect(&path)?.context("file disappeared while reading staging directory")?;
        walk(&path, &name, &meta, &mut files, on_directory)?;
    }
    finish_sources(&mut files)?;
    Ok(files)
}

fn walk(
    path: &Path,
    name: &str,
    meta: &Metadata,
    files: &mut Vec<Source>,
    on_directory: &mut impl FnMut(&Path, &str, &Metadata) -> Result<()>,
) -> Result<()> {
    let mut pending = vec![(path.to_path_buf(), name.to_owned(), meta.clone())];
    while let Some((path, name, meta)) = pending.pop() {
        member_path(&name)?;
        ensure!(
            meta.is_file() || meta.is_dir(),
            "unsupported file type: {}",
            path.display()
        );
        if meta.is_dir() {
            on_directory(&path, &name, &meta)?;
            for item in
                fs::read_dir(&path).with_context(|| format!("reading {}", path.display()))?
            {
                let item = item?;
                let child = item.path();
                let base = item.file_name().into_string().map_err(|_| {
                    anyhow::anyhow!("member path is not UTF-8: {}", child.display())
                })?;
                let meta = inspect(&child)?
                    .with_context(|| format!("input disappeared: {}", child.display()))?;
                pending.push((child, format!("{name}/{base}"), meta));
            }
        }
        files.push(Source {
            path,
            name,
            size: if meta.is_dir() { 0 } else { meta.len() },
            is_dir: meta.is_dir(),
        });
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn prepare_private_dir(path: &Path, metadata: &Metadata) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = metadata.permissions().mode();
    if mode & 0o700 != 0o700 {
        fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn prepare_private_dir(_: &Path, _: &Metadata) -> Result<()> {
    Ok(())
}

pub(crate) fn finish_sources(files: &mut [Source]) -> Result<()> {
    files.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    catalog(files.iter().map(|file| (file.name.as_str(), file.is_dir)))?;
    Ok(())
}

struct Name<'a> {
    id: usize,
    spelling: &'a str,
    directory: bool,
    explicit: bool,
}

/// Names are kept per component below their parent, so memory follows the length of the names
/// instead of growing with the square of their depth.
fn catalog<'a>(entries: impl IntoIterator<Item = (&'a str, bool)>) -> Result<()> {
    let mut names = HashMap::<(usize, String), Name>::new();
    let mut implied = 0;
    for (path, directory) in entries {
        member_path(path)?;
        let mut parent = 0;
        let mut start = 0;
        for end in path
            .match_indices('/')
            .map(|(index, _)| index)
            .chain(std::iter::once(path.len()))
        {
            let component = &path[start..end];
            let explicit = end == path.len();
            let directory = !explicit || directory;
            let id = names.len() + 1;
            let previous = names
                .entry((parent, portable_key(component)))
                .or_insert_with(|| {
                    implied += usize::from(!explicit);
                    Name {
                        id,
                        spelling: component,
                        directory,
                        explicit: false,
                    }
                });
            ensure!(
                implied <= MAX_IMPLIED_FOLDERS,
                "archive names more than {MAX_IMPLIED_FOLDERS} folders without listing them"
            );
            let spelling = &path[..end];
            ensure!(
                previous.spelling == component,
                "portable member-name collision: {:?} and {spelling:?}",
                format!("{}{}", &path[..start], previous.spelling)
            );
            ensure!(
                previous.directory == directory,
                "member is both file and directory: {spelling:?}"
            );
            ensure!(
                !explicit || !previous.explicit,
                "duplicate archive member: {spelling:?}"
            );
            previous.explicit |= explicit;
            parent = previous.id;
            start = end + 1;
        }
    }
    Ok(())
}

pub(crate) fn validate_entries(entries: &[Entry]) -> Result<()> {
    catalog(
        entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.is_dir)),
    )
}

pub(crate) fn check_members(entries: &[Entry], members: &[String]) -> Result<()> {
    for member in members {
        member_path(member)?;
    }
    let names = entries.iter().map(|entry| entry.name.as_str());
    if let Some(member) = Selection::new(members).missing(names) {
        bail!("archive member does not exist: {member:?}");
    }
    Ok(())
}

pub(crate) fn validate_restore(
    entries: &[Entry],
    members: &[String],
    restored: &[Source],
) -> Result<()> {
    let mut expected = BTreeMap::<&str, (bool, u64)>::new();
    let members = Selection::new(members);
    for entry in entries.iter().filter(|entry| members.contains(&entry.name)) {
        expected.insert(&entry.name, (entry.is_dir, entry.size));
        for (index, _) in entry.name.match_indices('/') {
            expected.entry(&entry.name[..index]).or_insert((true, 0));
        }
    }
    ensure!(
        expected.len() == restored.len(),
        "restored tree does not match the archive listing"
    );
    for file in restored {
        let &(directory, size) = expected
            .get(file.name.as_str())
            .with_context(|| format!("unexpected restored member: {:?}", file.name))?;
        ensure!(
            directory == file.is_dir && (directory || size == file.size),
            "restored member has the wrong type or size: {:?}",
            file.name
        );
    }
    Ok(())
}

/// An existing sibling with a different spelling still conflicts on some hosts.
pub(crate) fn check_sibling(
    parent: &Path,
    name: &OsStr,
    cache: &mut HashMap<PathBuf, HashMap<String, std::ffi::OsString>>,
) -> Result<()> {
    let name = name.to_str().context("destination member is not UTF-8")?;
    if let std::collections::hash_map::Entry::Vacant(entry) = cache.entry(parent.to_path_buf()) {
        let mut names = HashMap::new();
        if let Some(meta) = inspect(parent)? {
            ensure!(meta.is_dir(), "{} is not a directory", parent.display());
            for item in fs::read_dir(parent)? {
                let sibling = item?.file_name();
                if let Some(text) = sibling.to_str() {
                    let key = portable_key(text);
                    // Retain a collision marker when this filesystem already holds both names.
                    names
                        .entry(key)
                        .and_modify(std::ffi::OsString::clear)
                        .or_insert(sibling);
                }
            }
        }
        entry.insert(names);
    }
    if let Some(existing) = cache[parent].get(&portable_key(name)) {
        ensure!(
            existing == name,
            "portable destination-name collision at {}",
            parent.join(name).display()
        );
    }
    Ok(())
}
