use anyhow::{Context, Result, bail};
use eframe::egui;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;
use zipwiz_engine as engine;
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
    Estimate(engine::Estimate),
    WorkingCopy(WorkingCopy),
    Message(String),
}

pub(crate) enum Job {
    ProbeDrop(PathBuf, bool),
    Open(PathBuf, Options),
    Create(PathBuf, Vec<PathBuf>, Options),
    Estimate(Vec<PathBuf>, Options),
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
            Self::Estimate(..) => "Sampling compression",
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
                load_after_save(archive, options, "Archive created")
            }
            Self::Estimate(inputs, options) => {
                Ok(Output::Estimate(engine::estimate(&inputs, &options)?))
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
                for (completed, (archive, target)) in requests.into_iter().enumerate() {
                    if target.exists() {
                        bail!(
                            "{} appeared after the preflight. {completed} of {total} archives were already restored.",
                            target.display()
                        );
                    }
                    engine::extract(&archive, &target, &members, &options).with_context(|| {
                        format!("Could not restore {}. {completed} of {total} archives were already restored.",
                            archive.display())
                    })?;
                }
                Ok(Output::Message(format!(
                    "Restored {total} {}",
                    if total == 1 { "archive" } else { "archives" }
                )))
            }
            Self::Test(archive, options) => {
                engine::test(&archive, &options)?;
                Ok(Output::Message("Archive test passed".into()))
            }
            Self::Update(archive, add, remove, options, stamp) => {
                stamp.check(&archive)?;
                engine::update(&archive, &add, &remove, &options)?;
                load_after_save(archive, options, "Archive updated")
            }
            Self::Rename(archive, member, destination, options, stamp) => {
                stamp.check(&archive)?;
                engine::rename_member(&archive, &member, &destination, &options)?;
                load_after_save(archive, options, "Member renamed")
            }
            Self::StageEdit(archive, member, options, stamp) => {
                stamp.check(&archive)?;
                let relative = member_path(&member)?;
                let directory = tempfile::Builder::new().prefix("zipwiz-edit-").tempdir()?;
                let output = directory.path().join("working");
                engine::extract(&archive, &output, &[member], &options)?;
                stamp.check(&archive)?;
                let file = output.join(relative);
                if !file.is_file() {
                    bail!("The archive did not produce the requested regular file.");
                }
                Ok(Output::WorkingCopy(WorkingCopy {
                    file,
                    _directory: directory,
                }))
            }
            Self::SaveEdit(archive, member, replacement, options, stamp) => {
                stamp.check(&archive)?;
                engine::replace_member(&archive, &member, &replacement, &options)?;
                load_after_save(archive, options, "Member saved back")
            }
            Self::Split(source, output, size, parity) => {
                recovery::split(&source, &output, size, parity)?;
                Ok(Output::Message(format!(
                    "Created volumes for {}",
                    output.display()
                )))
            }
            Self::Join(source, output) => {
                recovery::join(&source, &output)?;
                Ok(Output::Message(format!(
                    "Joined archive at {}",
                    output.display()
                )))
            }
            Self::Protect(source, output, block) => {
                recovery::protect(&source, &output, block)?;
                Ok(Output::Message(format!(
                    "Saved recovery data to {}",
                    output.display()
                )))
            }
            Self::Repair(archive, source, output) => {
                recovery::repair(&archive, &source, &output)?;
                Ok(Output::Message(format!(
                    "Repaired archive saved to {}",
                    output.display()
                )))
            }
        }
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
    load(archive.clone(), options, message).with_context(|| {
        format!(
            "{message} at {}. The refreshed archive list was unavailable.",
            archive.display()
        )
    })
}

pub(crate) fn start(job: Job, context: egui::Context) -> Result<Receiver<Result<Output>>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("zipwiz-archive".into())
        .spawn(move || {
            let _ = sender.send(job.run());
            context.request_repaint();
        })?;
    Ok(receiver)
}

pub(crate) fn reveal_directory(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    let command = "explorer.exe";
    #[cfg(target_os = "macos")]
    let command = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let command = "xdg-open";
    std::process::Command::new(command)
        .arg(path)
        .spawn()
        .with_context(|| format!("Could not open {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
