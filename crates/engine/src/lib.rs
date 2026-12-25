#![forbid(unsafe_code)]

mod estimate;
mod paths;
mod publish;

use anyhow::{Context, Result, ensure};
use std::collections::HashSet;
use std::fs::{self, File, FileTimes};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

pub use anyhow;
pub use estimate::{Estimate, estimate};
pub use zipwiz_model::{
    Capability, Entry, Options, Preset, Selection, Source, mark, member_path, progress,
};

use mark::{Mark, Note};
use paths::{
    canonical_destination, canonical_target, check_members, collect_for_restore, collect_inputs,
    collect_tree, existing_path, finish_sources, inspect, is_within, nearest_directory,
    validate_entries, validate_restore, volumes,
};
use publish::{Original, publish_new_archive, publish_new_destination, publish_restore};

const NATIVE_MAGIC: [u8; 8] = *b"ZWZ\x1aBR\x01\n";

#[derive(Clone, Copy)]
enum Backend {
    Native,
    Foreign,
}

impl Backend {
    fn read(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let mut signature = [0; NATIVE_MAGIC.len()];
        match file.read_exact(&mut signature) {
            Ok(()) if signature == NATIVE_MAGIC => Ok(Self::Native),
            Ok(()) => Ok(Self::Foreign),
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(Self::Foreign),
            Err(error) => Err(error.into()),
        }
    }

    fn list(self, path: &Path, options: &Options) -> Result<Vec<Entry>> {
        let mut entries = match self {
            Self::Native => zipwiz_native::list(path, options)?,
            Self::Foreign => zipwiz_formats::list(path, options)?,
        };
        validate_entries(&entries)?;
        entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    fn create(self, path: &Path, inputs: &[Source], options: &Options) -> Result<()> {
        match self {
            Self::Native => zipwiz_native::create(path, inputs, options),
            Self::Foreign => zipwiz_formats::create(path, inputs, options),
        }
    }

    fn extract(
        self,
        path: &Path,
        dest: &Path,
        members: &[String],
        options: &Options,
    ) -> Result<()> {
        match self {
            Self::Native => zipwiz_native::extract(path, dest, members, options),
            Self::Foreign => zipwiz_formats::extract(path, dest, members, options),
        }
    }

    fn test(self, path: &Path, options: &Options) -> Result<()> {
        match self {
            Self::Native => zipwiz_native::test(path, options),
            Self::Foreign => zipwiz_formats::test(path, options),
        }
    }
}

fn native_format(format: &str) -> bool {
    format.eq_ignore_ascii_case("zwz") || format.eq_ignore_ascii_case("native")
}

fn for_creation(path: &Path, options: &Options) -> Result<(Backend, Options)> {
    let mut selected = options.clone();
    let format = match options.format.as_deref() {
        Some(explicit) => explicit,
        None if path.extension().is_none()
            || path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(native_format) =>
        {
            "zwz"
        }
        None => zipwiz_formats::format_for_path(path)
            .context("unrecognized output extension; specify the archive format explicitly")?,
    };
    ensure!(!format.is_empty(), "the requested archive format is empty");
    selected.format = Some(format.into());
    let backend = if native_format(format) {
        Backend::Native
    } else {
        Backend::Foreign
    };
    Ok((backend, selected))
}

fn archive_file(path: &Path) -> Result<PathBuf> {
    let (path, meta) = existing_path(path)?;
    ensure!(
        meta.is_file(),
        "archive is not a regular file: {}",
        path.display()
    );
    Ok(path)
}

struct PrivateStage {
    directory: Option<tempfile::TempDir>,
    parent_mtime: Option<(PathBuf, std::time::SystemTime)>,
}

impl PrivateStage {
    fn path(&self) -> &Path {
        self.directory
            .as_ref()
            .expect("live staging directory")
            .path()
    }
}

impl Drop for PrivateStage {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(directory) = &self.directory {
            // Staging is private and can contain successfully restored
            // directories whose intended mode would prevent cleanup.
            let mut pending = vec![directory.path().to_path_buf()];
            while let Some(path) = pending.pop() {
                if let Ok(Some(meta)) = inspect(&path)
                    && meta.is_dir()
                    && paths::prepare_private_dir(&path, &meta).is_ok()
                    && let Ok(items) = fs::read_dir(path)
                {
                    pending.extend(
                        items
                            .flatten()
                            .filter(|item| item.file_type().is_ok_and(|kind| kind.is_dir()))
                            .map(|item| item.path()),
                    );
                }
            }
        }
        drop(self.directory.take());
        if let Some((parent, modified)) = &self.parent_mtime
            && paths::checked_path(parent).is_ok()
        {
            let _ = publish::set_mtime(parent, *modified);
        }
    }
}

fn stage_in(directory: &Path) -> Result<PrivateStage> {
    let staging = tempfile::Builder::new()
        .prefix(".zipwiz-stage-")
        .tempdir_in(directory)
        .with_context(|| {
            format!(
                "creating a private staging directory in {}",
                directory.display()
            )
        })?;
    Ok(PrivateStage {
        directory: Some(staging),
        parent_mtime: None,
    })
}

/// Files are created in a private folder and renamed into place, and a rename keeps the
/// permissions and group given where a file was created. So an existing destination holds the
/// folder itself; a new one inherits from its parent, so the folder goes there.
fn extraction_stage(root: &Path) -> Result<PrivateStage> {
    let Some(metadata) = inspect(root)? else {
        let parent = root.parent().context("missing extraction parent")?;
        return stage_in(&nearest_directory(parent)?);
    };
    ensure!(
        metadata.is_dir(),
        "extraction destination is not a directory"
    );
    let modified = metadata.modified()?;
    let mut stage = stage_in(root)?;
    stage.parent_mtime = Some((root.to_path_buf(), modified));
    Ok(stage)
}

fn check_sources(target: &Path, inputs: &[Source], target_exists: bool) -> Result<()> {
    let identity = target_exists
        .then(|| same_file::Handle::from_path(target))
        .transpose()?;
    for input in inputs {
        ensure!(
            !is_within(target, &input.path),
            "the archive destination overlaps an input: {}",
            input.path.display()
        );
        if let Some(identity) = &identity
            && !input.is_dir
        {
            ensure!(
                same_file::Handle::from_path(&input.path)? != *identity,
                "the archive is also an input: {}",
                input.path.display()
            );
        }
    }
    Ok(())
}

/// Create and verify an archive before publishing it at a previously unused name.
pub fn create(archive: &Path, inputs: &[PathBuf], options: &Options) -> Result<()> {
    ensure!(!inputs.is_empty(), "provide at least one input path");
    let target = canonical_target(archive)?;
    ensure!(
        inspect(&target)?.is_none(),
        "archive already exists: {}",
        target.display()
    );
    let sources = collect_inputs(inputs)?;
    check_sources(&target, &sources, false)?;
    let (backend, options) = for_creation(&target, options)?;
    let input_bytes = file_bytes(&sources);
    progress::phase("Compressing", input_bytes);
    let parent = nearest_directory(target.parent().context("missing archive parent")?)?;
    let scratch = stage_in(&parent)?;
    let staged = scratch
        .path()
        .join(target.file_name().context("missing archive name")?);
    backend.create(&staged, &sources, &options)?;
    // The native reader adds its decoded size itself; other formats count member bytes.
    progress::phase(
        "Verifying archive",
        if matches!(backend, Backend::Native) {
            0
        } else {
            input_bytes
        },
    );
    backend
        .test(&staged, &options)
        .context("verifying the staged archive")?;
    File::options().write(true).open(&staged)?.sync_all()?;
    progress::checkpoint()?;
    publish_new_archive(&staged, &target)
}

/// List regular files and directories identified by archive contents.
pub fn list(archive: &Path, options: &Options) -> Result<Vec<Entry>> {
    let path = archive_file(archive)?;
    progress::phase("Reading archive", 0);
    Backend::read(&path)?.list(&path, options)
}

/// Restore all members or the named members and directory subtrees. Files restored from a
/// downloaded archive are marked as downloaded too, and a note says when that did not work.
pub fn extract(archive: &Path, dest: &Path, members: &[String], options: &Options) -> Result<Note> {
    let path = archive_file(archive)?;
    let root = canonical_destination(dest)?;
    ensure!(
        !is_within(&root, &path),
        "the extraction destination overlaps the archive"
    );
    let mark = Mark::read(volumes(&path));
    let scratch = extraction_stage(&root)?;
    let backend = Backend::read(&path)?;
    progress::phase("Checking archive", 0);
    let entries = match backend {
        // One decode: the same checks as `list` + `check_members` run on the verified listing
        // before any file is written.
        Backend::Native => {
            zipwiz_native::extract_checked(&path, scratch.path(), members, options, |entries| {
                validate_entries(entries)?;
                check_members(entries, members)?;
                progress::phase("Writing files", selected_bytes(entries, members));
                Ok(())
            })?
        }
        Backend::Foreign => {
            // One listing: the same checks as `list` + `check_members` run before any write.
            let mut entries = zipwiz_formats::extract_checked(
                &path,
                scratch.path(),
                members,
                options,
                |entries| {
                    validate_entries(entries)?;
                    check_members(entries, members)?;
                    progress::phase("Extracting", selected_bytes(entries, members));
                    Ok(())
                },
            )?;
            entries.sort_unstable_by(|a, b| a.name.cmp(&b.name));
            entries
        }
    };
    let (sources, directories) = collect_for_restore(scratch.path())?;
    validate_restore(&entries, members, &sources)?;
    mark.apply_all(sources.iter().map(|source| source.path.as_path()))?;
    if !publish_new_destination(&root, &sources, &directories, &mark)? {
        publish_restore(&root, &sources, &directories, &mark)?;
    }
    Ok(mark.note())
}

/// Verify data integrity and check that all member names are portable.
pub fn test(archive: &Path, options: &Options) -> Result<()> {
    let path = archive_file(archive)?;
    let backend = Backend::read(&path)?;
    progress::phase("Testing archive", 0);
    let entries = backend.list(&path, options)?;
    match backend {
        // A native listing already decodes the whole payload and checks its BLAKE3 digest.
        Backend::Native => Ok(()),
        Backend::Foreign => {
            progress::phase("Testing archive", selected_bytes(&entries, &[]));
            backend.test(&path, options)
        }
    }
}

/// Bytes of the regular files in `sources`.
fn file_bytes(sources: &[Source]) -> u64 {
    sources
        .iter()
        .filter(|source| !source.is_dir)
        .map(|source| source.size)
        .sum()
}

/// Bytes of the regular members a restore of `members` writes. An empty selection means all.
fn selected_bytes(entries: &[Entry], members: &[String]) -> u64 {
    let members = Selection::new(members);
    entries
        .iter()
        .filter(|entry| !entry.is_dir && members.contains(&entry.name))
        .map(|entry| entry.size)
        .sum()
}

pub fn capabilities() -> Vec<Capability> {
    let mut capabilities = vec![Capability {
        format: "zwz".into(),
        read: true,
        create: true,
        password: true,
        backend: "native ZipWiz".into(),
    }];
    capabilities.extend(zipwiz_formats::capabilities());
    capabilities
}

/// Determine whether the current archive is eligible for a metadata-preserving edit.
pub fn can_edit(archive: &Path, options: &Options) -> Result<bool> {
    let path = archive_file(archive)?;
    match Backend::read(&path)? {
        Backend::Native => Ok(!zipwiz_native::is_encrypted(&path)?
            || options.password.as_ref().is_some_and(|p| !p.is_empty())),
        Backend::Foreign => Ok(zipwiz_formats::editable_format(&path, options).is_ok()),
    }
}

/// Recognize a supported archive by contents, regardless of its filename.
pub fn is_archive(path: &Path) -> bool {
    let Ok(path) = archive_file(path) else {
        return false;
    };
    match Backend::read(&path) {
        Ok(Backend::Native) => true,
        Ok(Backend::Foreign) => zipwiz_formats::detect(&path).is_ok(),
        Err(_) => false,
    }
}

/// Remove named members and append new inputs. To change an existing file explicitly,
/// remove its old name first or use `replace_member`. Every edit keeps the download mark on the
/// archive, and a note says when that did not work.
pub fn update(
    archive: &Path,
    add: &[PathBuf],
    remove: &[String],
    options: &Options,
) -> Result<Note> {
    ensure!(
        !add.is_empty() || !remove.is_empty(),
        "provide archive members to add or remove"
    );
    edit(archive, options, |target, entries, files, _| {
        check_members(entries, remove)?;
        if !remove.is_empty() {
            let remove = Selection::new(remove);
            files.retain(|file| !remove.contains(&file.name));
        }
        let mut additions = collect_inputs(add)?;
        check_sources(target, &additions, true)?;
        let existing_dirs: HashSet<_> = files
            .iter()
            .filter(|file| file.is_dir)
            .map(|file| file.name.as_str())
            .collect();
        additions.retain(|file| !file.is_dir || !existing_dirs.contains(file.name.as_str()));
        files.extend(additions);
        Ok(())
    })
}

/// Replace the bytes of a single existing file while keeping its archive path.
pub fn replace_member(
    archive: &Path,
    member: &str,
    replacement: &Path,
    options: &Options,
) -> Result<Note> {
    member_path(member)?;
    edit(archive, options, |target, _, files, work| {
        let entry = files
            .iter_mut()
            .find(|file| file.name == member)
            .with_context(|| format!("archive member does not exist: {member:?}"))?;
        ensure!(
            !entry.is_dir,
            "cannot replace the contents of a directory: {member:?}"
        );
        let (replacement, meta) = existing_path(replacement)?;
        ensure!(
            meta.is_file(),
            "replacement is not a regular file: {}",
            replacement.display()
        );
        let mut source = Source {
            path: replacement,
            name: member.into(),
            size: meta.len(),
            is_dir: false,
        };
        check_sources(target, std::slice::from_ref(&source), true)?;
        let old = fs::metadata(&entry.path)?;
        let staged = work.join("edited-member");
        let mut output = File::create_new(&staged)?;
        let copied = io::copy(&mut File::open(&source.path)?, &mut output)?;
        ensure!(
            copied == source.size,
            "the replacement source changed while reading it"
        );
        output.set_times(FileTimes::new().set_modified(old.modified()?))?;
        #[cfg(unix)]
        output.set_permissions(old.permissions())?;
        drop(output);
        source.path = staged;
        *entry = source;
        Ok(())
    })
}

/// Rename an existing file or directory subtree within the original archive format.
pub fn rename_member(archive: &Path, from: &str, to: &str, options: &Options) -> Result<Note> {
    member_path(from)?;
    member_path(to)?;
    ensure!(from != to, "choose a different name for the archive member");
    ensure!(
        !to.strip_prefix(from)
            .is_some_and(|suffix| suffix.starts_with('/')),
        "a member cannot be moved into its own subtree"
    );
    edit(archive, options, |_, entries, files, _| {
        check_members(entries, &[from.to_owned()])?;
        for file in files.iter_mut() {
            if let Some(suffix) = file
                .name
                .strip_prefix(from)
                .filter(|suffix| suffix.is_empty() || suffix.starts_with('/'))
            {
                file.name = format!("{to}{suffix}");
            }
        }
        Ok(())
    })
}

fn edit(
    archive: &Path,
    options: &Options,
    changes: impl FnOnce(&Path, &[Entry], &mut Vec<Source>, &Path) -> Result<()>,
) -> Result<Note> {
    let path = archive_file(archive)?;
    let mut original = Original::lock(&path)?;
    let work = stage_in(path.parent().context("missing archive parent")?)?;
    let backup_dir = work.path().join("original");
    fs::create_dir(&backup_dir)?;
    let basename = path.file_name().context("missing archive name")?;
    let backup = backup_dir.join(basename);
    original.backup(&backup)?;
    let backend = Backend::read(&backup)?;
    let mut options = options.clone();
    let (format, native_encrypted) = match backend {
        Backend::Native => {
            ensure!(
                options.format.as_deref().is_none_or(native_format),
                "editing preserves the original ZipWiz format"
            );
            let encrypted = zipwiz_native::is_encrypted(&backup)?;
            if encrypted {
                ensure!(
                    options.password.as_ref().is_some_and(|p| !p.is_empty()),
                    "the original archive requires its password"
                );
            } else {
                options.password = None;
            }
            ("zwz".to_owned(), Some(encrypted))
        }
        Backend::Foreign => {
            let format = zipwiz_formats::editable_format(&backup, &options)?;
            if let Some(requested) = &options.format {
                let alias = format!("archive.{requested}");
                ensure!(
                    requested.eq_ignore_ascii_case(&format)
                        || zipwiz_formats::format_for_path(Path::new(&alias))
                            == Some(format.as_str()),
                    "editing preserves the original {format} format"
                );
            }
            (format, None)
        }
    };
    options.format = Some(format.clone());

    // The members are not encrypted, so they stay off the disk that holds a protected archive.
    let private = match &options.password {
        Some(_) => Some(stage_in(&std::env::temp_dir())?),
        None => None,
    };
    let members = private.as_ref().unwrap_or(&work).path();
    let restored = members.join("original-members");
    fs::create_dir(&restored)?;
    let entries = backend.list(&backup, &options)?;
    backend
        .extract(&backup, &restored, &[], &options)
        .with_context(|| {
            format!(
                "unpacking the archive for the edit in {}",
                members.display()
            )
        })?;
    let mut files = collect_tree(&restored)
        .context("reading the restored tree with its original permissions for an edit")?;
    validate_restore(&entries, &[], &files)?;
    changes(&path, &entries, &mut files, members)?;
    finish_sources(&mut files)?;
    let output_dir = work.path().join("output");
    fs::create_dir(&output_dir)?;
    let replacement = output_dir.join(basename);
    backend.create(&replacement, &files, &options)?;
    backend
        .test(&replacement, &options)
        .context("verifying the staged update")?;
    if let Some(encrypted) = native_encrypted {
        ensure!(
            zipwiz_native::is_encrypted(&replacement)? == encrypted,
            "the staged update changed encryption mode"
        );
    } else {
        ensure!(
            zipwiz_formats::editable_format(&replacement, &options)? == format,
            "the staged update did not preserve the original editable format"
        );
    }
    progress::checkpoint()?;
    original.publish(&replacement, &path)
}

#[cfg(test)]
mod tests;
