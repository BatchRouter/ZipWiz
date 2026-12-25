use anyhow::{Context, Result, bail};
use eframe::egui;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;
use zipwiz_engine as engine;
use zipwiz_model::mark::Note;
use zipwiz_model::progress::{self, Progress};
use zipwiz_model::{Entry, Options, member_path};
use zipwiz_recovery as recovery;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArchiveStamp {
    size: u64,
    modified: SystemTime,
}

impl ArchiveStamp {
    fn read(path: &Path) -> Result<Self> {
        let metadata =
            std::fs::metadata(path).with_context(|| format!("Checking {}", path.display()))?;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    fn check(self, path: &Path) -> Result<()> {
        if self != Self::read(path)? {
            bail!(
                "The archive changed since it was opened. Reopen {} before modifying it.",
                path.display()
            );
        }
        Ok(())
    }
}

pub(crate) struct Loaded {
    pub archive: PathBuf,
    pub options: Options,
    pub entries: Vec<Entry>,
    pub stamp: ArchiveStamp,
    pub edit_blocked: Option<String>,
}

pub(crate) struct WorkingCopy {
    pub file: PathBuf,
    _directory: tempfile::TempDir,
}

pub(crate) enum Output {
    Dropped(PathBuf, bool),
    Archive(Loaded, String),
    WorkingCopy(WorkingCopy, String),
    Message(String),
    /// The archive at this path was saved, and its file list was not read again.
    Unlisted(PathBuf, String),
    /// A finished job wrote files at this path, which the user can reveal.
    Saved(String, PathBuf),
}

/// Message for an archive the Create job wrote; the app offers to show it in its folder.
pub(crate) const CREATED: &str = "Archive created";

pub(crate) enum Job {
    ProbeDrop(PathBuf, bool),
    Open(PathBuf, Options),
    Create(PathBuf, Vec<PathBuf>, Options),
    Extract(Vec<(PathBuf, PathBuf)>, Vec<String>, Options),
    Test(PathBuf, Options),
    Update(PathBuf, Vec<PathBuf>, Vec<String>, Options, ArchiveStamp),
    Rename(PathBuf, String, String, Options, ArchiveStamp),
    StageEdit(PathBuf, String, Options, ArchiveStamp),
    SaveEdit(PathBuf, String, PathBuf, Options, ArchiveStamp),
    Split(PathBuf, PathBuf, u64, bool),
    Join(PathBuf, PathBuf),
    Protect(PathBuf, PathBuf, u64),
    Repair(PathBuf, PathBuf, PathBuf),
}

impl Job {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::ProbeDrop(..) => "Checking dropped file",
            Self::Open(..) => "Opening archive",
            Self::Create(..) => "Creating archive",
            Self::Extract(..) => "Extracting",
            Self::Test(..) => "Testing archive",
            Self::Update(..) => "Updating archive",
            Self::Rename(..) => "Renaming member",
            Self::StageEdit(..) => "Preparing working copy",
            Self::SaveEdit(..) => "Saving member back",
            Self::Split(..) => "Creating volumes",
            Self::Join(..) => "Joining volumes",
            Self::Protect(..) => "Writing recovery data",
            Self::Repair(..) => "Repairing archive",
        }
    }

    fn run(self) -> Result<Output> {
        match self {
            Self::ProbeDrop(path, hint) => {
                let archive = path.is_file() && (hint || engine::is_archive(&path));
                Ok(Output::Dropped(path, archive))
            }
            Self::Open(archive, options) => load(archive, options, "Archive opened"),
            Self::Create(archive, inputs, options) => {
                if archive.exists() {
                    bail!(
                        "Choose a new archive path. {} already exists.",
                        archive.display()
                    );
                }
                engine::create(&archive, &inputs, &options)?;
                load_after_save(archive, options, CREATED)
            }
            Self::Extract(requests, members, options) => {
                let mut seen = BTreeSet::new();
                for (_, target) in &requests {
                    if target.exists() {
                        bail!(
                            "Choose a new destination. {} already exists.",
                            target.display()
                        );
                    }
                    let path_key = if cfg!(any(windows, target_os = "macos")) {
                        target.as_os_str().to_string_lossy().to_lowercase()
                    } else {
                        target.as_os_str().to_string_lossy().into_owned()
                    };
                    if !seen.insert(path_key) {
                        bail!(
                            "Two archives would use {}. Extract them separately.",
                            target.display()
                        );
                    }
                }
                let total = requests.len();
                let first = requests.first().map(|(_, target)| target.clone());
                let mut note = None;
                for (completed, (archive, target)) in requests.into_iter().enumerate() {
                    if target.exists() {
                        bail!(
                            "{} appeared after the preflight. {completed} of {total} archives were already restored.",
                            target.display()
                        );
                    }
                    match engine::extract(&archive, &target, &members, &options) {
                        Ok(extracted) => note = note.or(extracted),
                        Err(error) if completed > 0 && progress::is_cancellation(&error) => {
                            return Ok(Output::Message(format!(
                                "Cancelled. {completed} of {total} archives were already restored."
                            )));
                        }
                        Err(error) => {
                            return Err(error.context(format!(
                                "Could not restore {}. {completed} of {total} archives were already restored.",
                                archive.display()
                            )));
                        }
                    }
                }
                let message = format!(
                    "Extracted {total} {}",
                    if total == 1 { "archive" } else { "archives" }
                );
                let shown = match first {
                    // One archive: reveal its new folder. Several: reveal the shared parent.
                    // Finder selects an item in its parent, so there the first one does.
                    Some(target) if total == 1 || cfg!(target_os = "macos") => Some(target),
                    Some(target) => target.parent().map(Path::to_owned),
                    None => None,
                };
                Ok(match (shown, note) {
                    (Some(path), None) => {
                        Output::Saved(format!("{message} to {}", path.display()), path)
                    }
                    // The status bar has one line, and the link shows where the files are.
                    (Some(path), note) => Output::Saved(with_note(&message, note), path),
                    (None, note) => Output::Message(with_note(&message, note)),
                })
            }
            Self::Test(archive, options) => {
                engine::test(&archive, &options)?;
                Ok(Output::Message("Archive test passed".into()))
            }
            Self::Update(archive, add, remove, options, stamp) => {
                stamp.check(&archive)?;
                let note = engine::update(&archive, &add, &remove, &options)?;
                load_after_save(archive, options, &with_note("Archive updated", note))
            }
            Self::Rename(archive, member, destination, options, stamp) => {
                stamp.check(&archive)?;
                let note = engine::rename_member(&archive, &member, &destination, &options)?;
                load_after_save(archive, options, &with_note("Member renamed", note))
            }
            Self::StageEdit(archive, member, options, stamp) => {
                stamp.check(&archive)?;
                let relative = member_path(&member)?;
                let directory =
                    zipwiz_model::private_folder("zipwiz-edit-", &std::env::temp_dir())?;
                let output = directory.path().join("working");
                let note = engine::extract(&archive, &output, &[member], &options)?;
                stamp.check(&archive)?;
                let file = output.join(relative);
                if !file.is_file() {
                    bail!("The archive did not produce the requested regular file.");
                }
                Ok(Output::WorkingCopy(
                    WorkingCopy {
                        file,
                        _directory: directory,
                    },
                    with_note("Working copy ready", note),
                ))
            }
            Self::SaveEdit(archive, member, replacement, options, stamp) => {
                stamp.check(&archive)?;
                let note = engine::replace_member(&archive, &member, &replacement, &options)?;
                load_after_save(archive, options, &with_note("Member saved back", note))
            }
            Self::Split(source, output, size, parity) => {
                let note = recovery::split(&source, &output, size, parity)?;
                Ok(Output::Message(with_note(
                    &format!("Created volumes for {}", output.display()),
                    note,
                )))
            }
            Self::Join(source, output) => {
                let note = recovery::join(&source, &output)?;
                Ok(Output::Message(with_note(
                    &format!("Joined archive at {}", output.display()),
                    note,
                )))
            }
            Self::Protect(source, output, block) => {
                let note = recovery::protect(&source, &output, block)?;
                Ok(Output::Message(with_note(
                    &format!("Saved recovery data to {}", output.display()),
                    note,
                )))
            }
            Self::Repair(archive, source, output) => {
                let note = recovery::repair(&archive, &source, &output)?;
                Ok(Output::Message(with_note(
                    &format!("Repaired archive saved to {}", output.display()),
                    note,
                )))
            }
        }
    }
}

/// A result, and what the user should know about the download mark of the new files.
fn with_note(message: &str, note: Note) -> String {
    match note {
        Some(note) => format!("{message}. {note}"),
        None => message.into(),
    }
}

fn load(archive: PathBuf, options: Options, message: &str) -> Result<Output> {
    let stamp = ArchiveStamp::read(&archive)?;
    let entries = engine::list(&archive, &options)
        .with_context(|| format!("Could not list {}", archive.display()))?;
    let edit_blocked = match engine::can_edit(&archive, &options) {
        Ok(true) => None,
        Ok(false) => Some("Read-only in ZipWiz. This archive cannot be rewritten while preserving its format or metadata.".into()),
        Err(error) => Some(format!("Editing unavailable. {error:#}")),
    };
    stamp.check(&archive)?;
    Ok(Output::Archive(
        Loaded {
            archive,
            options,
            entries,
            stamp,
            edit_blocked,
        },
        message.into(),
    ))
}

fn load_after_save(archive: PathBuf, options: Options, message: &str) -> Result<Output> {
    let loaded = load(archive.clone(), options, message);
    after_save(loaded, archive, message)
}

/// The archive is saved, so a failure to read it again must not say that nothing changed.
fn after_save(loaded: Result<Output>, archive: PathBuf, message: &str) -> Result<Output> {
    match loaded {
        Err(error) if progress::is_cancellation(&error) => {
            let message = format!("{message}. The file list was not refreshed.");
            Ok(Output::Unlisted(archive, message))
        }
        loaded => loaded.with_context(|| {
            format!(
                "{message} at {}. The refreshed archive list was unavailable.",
                archive.display()
            )
        }),
    }
}

/// Run an archive job on its own thread and report its progress to the returned handle.
pub(crate) fn start(
    job: Job,
    context: egui::Context,
) -> Result<(Receiver<Result<Output>>, Arc<Progress>)> {
    let (sender, receiver) = mpsc::channel();
    let shared = Progress::new();
    let watched = shared.clone();
    std::thread::Builder::new()
        .name("zipwiz-archive".into())
        .spawn(move || {
            let session = progress::watch(watched);
            let result = job.run();
            drop(session);
            let _ = sender.send(result);
            context.request_repaint();
        })?;
    Ok((receiver, shared))
}

/// Run a size estimate beside any archive job. Estimates never report progress.
pub(crate) fn start_estimate(
    inputs: Vec<PathBuf>,
    options: Options,
    context: egui::Context,
) -> Result<Receiver<Result<engine::Estimate>>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("zipwiz-estimate".into())
        .spawn(move || {
            let _ = sender.send(engine::estimate(&inputs, &options));
            context.request_repaint();
        })?;
    Ok(receiver)
}

/// Open a restored folder, or the folder that holds a file. Finder selects the item instead,
/// because opening a folder that is an application bundle would launch it.
pub(crate) fn reveal(path: &Path) -> Result<()> {
    let path = std::path::absolute(path)?;
    #[cfg(not(target_os = "macos"))]
    let folder = if path.is_dir() {
        &path
    } else {
        path.parent().unwrap_or(&path)
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "macos")]
    command.arg("-R").arg(&path);
    #[cfg(target_os = "windows")]
    let mut command = crate::defaults::windows_program("explorer.exe");
    #[cfg(target_os = "windows")]
    std::os::windows::process::CommandExt::raw_arg(&mut command, explorer_folder(folder)?);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    command.arg(folder);
    command
        .spawn()
        .with_context(|| format!("Could not open {}", path.display()))?;
    Ok(())
}

/// A folder as one Explorer argument. The quotes keep a comma in its name from starting another
/// option, and the final separator keeps `Report` from naming `Report.exe` beside it. Explorer
/// doesn't read that separator as an escape, and opens Documents if it is doubled.
#[cfg(any(windows, test))]
fn explorer_folder(path: &Path) -> Result<std::ffi::OsString> {
    let bytes = path.as_os_str().as_encoded_bytes();
    anyhow::ensure!(!bytes.contains(&b'"'), "the folder name contains a quote");
    let mut argument = std::ffi::OsString::from("\"");
    argument.push(path);
    argument.push(if bytes.ends_with(b"\\") { "" } else { r"\" });
    argument.push("\"");
    Ok(argument)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::{Dialog, EditForm};

    #[test]
    fn explorer_receives_a_folder_as_one_quoted_argument() {
        for (path, expected) in [
            (r"E:\photos,/select,x", r#""E:\photos,/select,x\""#),
            (r"E:\a b, c", r#""E:\a b, c\""#),
            (r"E:\Report", r#""E:\Report\""#),
            (r"E:\Report\", r#""E:\Report\""#),
            (r"C:\", r#""C:\""#),
        ] {
            let argument = explorer_folder(Path::new(path)).unwrap();
            assert_eq!(argument, expected);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut command = crate::defaults::windows_program("explorer.exe");
                command.raw_arg(&argument);
                assert!(format!("{command:?}").ends_with(&format!(" {expected}")));
            }
        }
        assert!(explorer_folder(Path::new("E:\\a\"b")).is_err());
    }

    /// Opens Explorer windows, so it only runs in CI.
    #[cfg(windows)]
    #[test]
    fn explorer_shows_the_restored_folder() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        for name in ["photos,root", "a b, c", "Report"] {
            let folder = root.path().join(name);
            std::fs::create_dir(&folder).unwrap();
            reveal(&folder).unwrap();
            let script = format!(
                "foreach ($try in 1..40) {{ \
                   foreach ($window in (New-Object -ComObject Shell.Application).Windows()) {{ \
                     if ((Split-Path -Leaf $window.Document.Folder.Self.Path) -eq '{name}') {{ $window.Quit(); exit 0 }} \
                   }}; Start-Sleep -Milliseconds 500 }}; \
                 (New-Object -ComObject Shell.Application).Windows() | % {{ $_.Document.Folder.Self.Path }}; exit 1"
            );
            let output =
                crate::defaults::windows_program(r"System32\WindowsPowerShell\v1.0\powershell.exe")
                    .args(["-NoProfile", "-Command", &script])
                    .output()
                    .unwrap();
            let shown = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success(),
                "{name} is not shown, only: {shown}"
            );
        }
    }

    #[test]
    fn cancelling_the_reread_still_reports_the_save() {
        let cancelled = Err(anyhow::anyhow!(progress::CANCELLED));
        let Ok(Output::Unlisted(_, message)) =
            after_save(cancelled, "a.zwz".into(), "Archive updated")
        else {
            panic!("a saved archive was reported as unchanged");
        };
        assert_eq!(message, "Archive updated. The file list was not refreshed.");
    }

    #[test]
    fn a_working_copy_keeps_its_dialog_open() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("example.zwz");
        std::fs::write(&path, "archive").unwrap();
        let stamp = ArchiveStamp::read(&path).unwrap();
        let form = || EditForm::new(path.clone(), "member".into(), Options::default(), stamp);
        assert!(!Dialog::Edit(form()).holds_work());
        let mut form = form();
        form.working = Some(WorkingCopy {
            file: directory.path().join("working"),
            _directory: tempfile::tempdir().unwrap(),
        });
        assert!(Dialog::Edit(form).holds_work());
    }

    #[test]
    fn modified_archive_requires_reopening() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("example.zwz");
        std::fs::write(&path, "original").unwrap();
        let original = ArchiveStamp::read(&path).unwrap();
        original.check(&path).unwrap();
        std::fs::write(&path, "changed to a longer archive").unwrap();
        assert!(original.check(&path).is_err());
    }
}
