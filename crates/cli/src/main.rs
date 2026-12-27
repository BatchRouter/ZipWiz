mod args;

use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use clap::{CommandFactory, Parser, error::ErrorKind};
use serde::Serialize;
use wiz_base::json_text::escape_controls;
use wiz_base::terminal::escape;
use zipwiz_engine as engine;
use zipwiz_model::{Entry, Options, Selection, mark, member_path, progress};
use zipwiz_recovery as recovery;

use args::{Cli, Command};

fn main() -> ExitCode {
    let cli = Cli::parse();
    // Clap can parse global flags on opposite sides of a subcommand before
    // propagating their values to the root, so check this conflict once more.
    if cli.password && cli.password_stdin {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "--password and --password-stdin cannot be used together",
            )
            .exit();
    }
    if (cli.password || cli.password_stdin) && !cli.command.accepts_password() {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "this command does not use an archive password",
            )
            .exit();
    }
    let stdout = io::stdout();
    let mut out = Output {
        inner: stdout.lock(),
        closed: false,
    };
    match run(cli, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        // Every command writes its output after its work is done, so a reader that went away
        // leaves nothing unfinished. Any other broken pipe is a failure like the rest.
        Err(_) if out.closed => ExitCode::SUCCESS,
        Err(_) if INTERRUPTED.load(Ordering::Relaxed) => {
            let _ = writeln!(
                io::stderr().lock(),
                "{}: cancelled; nothing was changed",
                env!("CARGO_BIN_NAME")
            );
            ExitCode::from(130)
        }
        Err(error) => {
            // Format readers can quote bytes of a damaged archive in their errors.
            let error = format!("{error:#}");
            let message = escape(&error, &['\n']);
            let _ = writeln!(io::stderr().lock(), "{}: {message}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}

/// Standard output that remembers that its reader went away.
struct Output<W> {
    inner: W,
    closed: bool,
}

impl<W> Output<W> {
    fn note<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        self.closed |= result
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::BrokenPipe);
        result
    }
}

impl<W: Write> Write for Output<W> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let result = self.inner.write(buffer);
        self.note(result)
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = self.inner.flush();
        self.note(result)
    }
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Let Ctrl-C end a job through its error path, which removes the unfinished files. A second
/// press quits at once.
fn stop_on_interrupt() -> Result<progress::Session> {
    let job = progress::Progress::new();
    let session = progress::watch(job.clone());
    let stop = move || {
        if INTERRUPTED.swap(true, Ordering::Relaxed) {
            // SAFETY: `_exit` may be called from a signal handler.
            unsafe { libc::_exit(130) }
        }
        job.cancel();
    };
    // SAFETY: the handler only touches atomics and calls `_exit`.
    unsafe { signal_hook_registry::register(libc::SIGINT, stop) }
        .context("could not watch for Ctrl-C")?;
    Ok(session)
}

fn run(cli: Cli, out: &mut impl Write) -> Result<()> {
    let Cli {
        format,
        preset,
        level,
        password,
        password_stdin,
        json,
        command,
    } = cli;
    let options = Options {
        preset: preset.into(),
        password: archive_password(
            password,
            password_stdin,
            matches!(command, Command::Create { .. }),
        )?,
        level,
        format,
    };
    let _job = command.writes_files().then(stop_on_interrupt).transpose()?;

    match command {
        Command::Create { archive, inputs } => {
            engine::create(&archive, &inputs, &options)
                .with_context(|| format!("could not create {}", archive.display()))?;
            receipt(out, json, "created", &archive)?;
        }
        Command::Add { archive, inputs } => {
            update(out, json, &archive, &inputs, &[], &options)?;
        }
        Command::List { archive, members } => {
            let entries = filtered_entries(&archive, &members, &options)?;
            write_entries(out, json, &entries)?;
        }
        Command::Find {
            archive,
            query,
            members,
        } => {
            if query.is_empty() {
                bail!("the search query must not be empty");
            }
            let query = query.to_lowercase();
            let mut entries = filtered_entries(&archive, &members, &options)?;
            entries.retain(|entry| entry.name.to_lowercase().contains(&query));
            write_entries(out, json, &entries)?;
        }
        Command::Extract {
            archive,
            destination,
            output,
            members,
        } => {
            validate_members(&members)?;
            let destination = match destination.or(output) {
                Some(destination) => destination,
                None => {
                    let destination = default_destination(&archive)?;
                    // The archive chose this name, not the user, so a link there is a trap.
                    ensure!(
                        !fs::symlink_metadata(&destination).is_ok_and(|meta| meta.is_symlink()),
                        "{} is a link. Name the destination to extract through it.",
                        destination.display()
                    );
                    destination
                }
            };
            let note =
                engine::extract(&archive, &destination, &members, &options).with_context(|| {
                    format!(
                        "could not extract {} to {}",
                        archive.display(),
                        destination.display()
                    )
                })?;
            tell(note);
            receipt(out, json, "extracted", &destination)?;
        }
        Command::Test { archive } => {
            engine::test(&archive, &options)
                .with_context(|| format!("could not verify {}", archive.display()))?;
            receipt(out, json, "verified", &archive)?;
        }
        Command::Inspect { archive } => inspect(out, json, &archive, &options)?,
        Command::Delete {
            archive,
            mut names,
            members,
        } => {
            names.extend(members);
            update(out, json, &archive, &[], &names, &options)?;
        }
        Command::Update {
            archive,
            inputs,
            remove,
        } => {
            update(out, json, &archive, &inputs, &remove, &options)?;
        }
        Command::ReplaceMember {
            archive,
            member,
            replacement,
        } => {
            member_path(&member)?;
            let note = engine::replace_member(&archive, &member, &replacement, &options)
                .with_context(|| {
                    format!("could not replace {member:?} in {}", archive.display())
                })?;
            tell(note);
            receipt(out, json, "updated", &archive)?;
        }
        Command::Rename { archive, from, to } => {
            member_path(&from)?;
            member_path(&to)?;
            let note =
                engine::rename_member(&archive, &from, &to, &options).with_context(|| {
                    format!(
                        "could not rename {from:?} to {to:?} in {}",
                        archive.display()
                    )
                })?;
            tell(note);
            receipt(out, json, "updated", &archive)?;
        }
        Command::Formats => {
            let entries = engine::capabilities();
            if json {
                write_json(out, &entries)?;
            } else {
                writeln!(out, "FORMAT\tREAD\tCREATE\tPASSWORD\tBACKEND")?;
                for entry in entries {
                    writeln!(
                        out,
                        "{}\t{}\t{}\t{}\t{}",
                        entry.format, entry.read, entry.create, entry.password, entry.backend
                    )?;
                }
            }
        }
        Command::Estimate { inputs } => {
            let result = engine::estimate(&inputs, &options)
                .context("could not estimate archive creation")?;
            if json {
                write_json(out, &result)?;
            } else {
                writeln!(out, "Input bytes: {}", result.input_bytes)?;
                writeln!(out, "Estimated payload bytes: {}", result.estimated_bytes)?;
                writeln!(out, "Estimated codec time: {} ms", result.estimated_ms)?;
                writeln!(out, "Sample bytes: {}", result.sample_bytes)?;
                for note in result.notes {
                    writeln!(out, "{note}")?;
                }
            }
        }
        Command::Split {
            archive,
            manifest,
            part_size,
            parity,
        } => {
            let note = recovery::split(&archive, &manifest, part_size, parity)
                .with_context(|| format!("could not split {}", archive.display()))?;
            tell(note);
            receipt(out, json, "split", &manifest)?;
        }
        Command::Join { manifest, output } => {
            let note = recovery::join(&manifest, &output)
                .with_context(|| format!("could not join parts from {}", manifest.display()))?;
            tell(note);
            receipt(out, json, "joined", &output)?;
        }
        Command::Protect {
            archive,
            recovery: recovery_path,
            block_size,
        } => {
            let note = recovery::protect(&archive, &recovery_path, block_size)
                .with_context(|| format!("could not protect {}", archive.display()))?;
            tell(note);
            receipt(out, json, "protected", &recovery_path)?;
        }
        Command::Repair {
            archive,
            recovery: recovery_path,
            output,
        } => {
            let note = recovery::repair(&archive, &recovery_path, &output)
                .with_context(|| format!("could not repair {}", archive.display()))?;
            tell(note);
            receipt(out, json, "repaired", &output)?;
        }
    }
    out.flush()?;
    Ok(())
}

fn ask_password(prompt: &str) -> Result<String> {
    rpassword::prompt_password(prompt)
        .context("could not read the archive password from the terminal")
}

/// Nothing opens a new archive whose password was mistyped, so it is typed twice.
fn confirm_password(first: &str, second: &str) -> Result<()> {
    if first != second {
        bail!("the two passwords differ, so nothing was created; run the command again");
    }
    Ok(())
}

fn archive_password(prompt: bool, from_stdin: bool, new_archive: bool) -> Result<Option<String>> {
    let password = if prompt {
        if !io::stdin().is_terminal() {
            bail!("--password requires a terminal; use --password-stdin for noninteractive input");
        }
        let password = ask_password("Archive password: ")?;
        if new_archive && !password.is_empty() {
            confirm_password(&password, &ask_password("Repeat the password: ")?)?;
        }
        password
    } else if from_stdin {
        read_password_line(io::stdin().lock())
            .context("could not read the archive password from standard input")?
    } else {
        return Ok(None);
    };
    if password.is_empty() {
        bail!("the archive password must not be empty");
    }
    Ok(Some(password))
}

fn read_password_line(mut input: impl BufRead) -> io::Result<String> {
    let mut password = String::new();
    input.read_line(&mut password)?;
    if password.ends_with('\n') {
        password.pop();
        if password.ends_with('\r') {
            password.pop();
        }
    }
    Ok(password)
}

fn default_destination(archive: &Path) -> Result<PathBuf> {
    let mut stem = archive
        .file_stem()
        .context("an archive filename is required")?
        .to_os_string();
    if archive.extension().is_none() {
        stem.push(".extracted");
    } else if archive
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "gz" | "bz2" | "xz" | "zst" | "lz4"
            )
        })
    {
        let candidate = Path::new(&stem);
        if candidate
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("tar"))
        {
            stem = candidate
                .file_stem()
                .context("a tar archive filename is required")?
                .to_os_string();
        }
    }
    // Without its extension, a name such as "...zip" would otherwise select a parent directory.
    if stem
        .to_string_lossy()
        .chars()
        .all(|character| matches!(character, '.' | ' '))
    {
        stem.push(".extracted");
    }
    Ok(archive.with_file_name(stem))
}

fn validate_members(members: &[String]) -> Result<()> {
    for member in members {
        member_path(member)?;
    }
    Ok(())
}

fn filtered_entries(archive: &Path, members: &[String], options: &Options) -> Result<Vec<Entry>> {
    validate_members(members)?;
    let mut entries = engine::list(archive, options)
        .with_context(|| format!("could not list {}", archive.display()))?;
    let members = Selection::new(members);
    entries.retain(|entry| members.contains(&entry.name));
    Ok(entries)
}

fn write_entries(out: &mut impl Write, json: bool, entries: &[Entry]) -> Result<()> {
    if json {
        return write_json(out, entries);
    }
    for entry in entries {
        let category = if entry.is_dir { "dir" } else { "file" };
        writeln!(out, "{category}\t{}\t{}", entry.size, entry.name)?;
    }
    Ok(())
}

fn update(
    out: &mut impl Write,
    json: bool,
    archive: &Path,
    add: &[PathBuf],
    remove: &[String],
    options: &Options,
) -> Result<()> {
    validate_members(remove)?;
    let note = engine::update(archive, add, remove, options)
        .with_context(|| format!("could not update {}", archive.display()))?;
    tell(note);
    receipt(out, json, "updated", archive)
}

fn inspect(out: &mut impl Write, json: bool, archive: &Path, options: &Options) -> Result<()> {
    let entries = filtered_entries(archive, &[], options)?;
    let archive_bytes = fs::metadata(archive)
        .with_context(|| format!("could not read size of {}", archive.display()))?
        .len();
    let mut unpacked_bytes = 0u64;
    let mut files = 0;
    for entry in &entries {
        if !entry.is_dir {
            unpacked_bytes = unpacked_bytes
                .checked_add(entry.size)
                .context("unpacked size exceeds the supported range")?;
            files += 1;
        }
    }
    let directories = entries.len() - files;
    if json {
        write_json(
            out,
            &serde_json::json!({
                "archive": archive.to_string_lossy(),
                "archive_bytes": archive_bytes,
                "unpacked_bytes": unpacked_bytes,
                "entries": entries.len(),
                "files": files,
                "directories": directories,
            }),
        )
    } else {
        writeln!(out, "Archive: {}", archive.display())?;
        writeln!(out, "Archive bytes: {archive_bytes}")?;
        writeln!(out, "Unpacked bytes: {unpacked_bytes}")?;
        writeln!(out, "Files: {files}")?;
        writeln!(out, "Directories: {directories}")?;
        Ok(())
    }
}

/// Tell the user on standard error that new files may lack the download mark. The files are
/// written by now, so a closed standard error does not matter.
fn tell(note: mark::Note) {
    if let Some(note) = note {
        let _ = writeln!(io::stderr().lock(), "{}: {note}", env!("CARGO_BIN_NAME"));
    }
}

fn receipt(out: &mut impl Write, json: bool, action: &str, path: &Path) -> Result<()> {
    if json {
        write_json(
            out,
            &serde_json::json!({ "action": action, "path": path.to_string_lossy() }),
        )
    } else {
        writeln!(out, "{action} {}", path.display())?;
        Ok(())
    }
}

fn write_json(out: &mut impl Write, value: &(impl Serialize + ?Sized)) -> Result<()> {
    // Names come from the archive, so no control character goes out as it is.
    writeln!(out, "{}", escape_controls(serde_json::to_string(value)?))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_a_closed_output_pipe_while_writing_results() {
        struct ClosedPipe;

        impl Write for ClosedPipe {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut out = Output {
            inner: ClosedPipe,
            closed: false,
        };
        assert!(write_json(&mut out, &["result"]).is_err());
        assert!(out.closed);
    }

    #[test]
    fn password_line_preserves_spaces_and_only_removes_the_line_ending() {
        assert_eq!(
            read_password_line(&b"  secret\t \r\nanything else"[..]).unwrap(),
            "  secret\t "
        );
        assert_eq!(
            read_password_line(&b"without newline"[..]).unwrap(),
            "without newline"
        );
        assert_eq!(read_password_line(&b"literal\r"[..]).unwrap(), "literal\r");
    }

    #[test]
    fn a_new_password_must_be_typed_the_same_twice() {
        assert!(confirm_password("secret", "secret").is_ok());
        assert!(confirm_password("secret", "secert").is_err());
    }

    #[test]
    fn derives_a_sibling_folder_from_the_archive_name() {
        assert_eq!(
            default_destination(Path::new("backups/my.files.zip")).unwrap(),
            Path::new("backups/my.files")
        );
        assert_eq!(
            default_destination(Path::new("backup.tar.ZST")).unwrap(),
            Path::new("backup")
        );
        assert_eq!(
            default_destination(Path::new("extensionless")).unwrap(),
            Path::new("extensionless.extracted")
        );
        for (archive, folder) in [
            ("...zip", "...extracted"),
            ("..zip", "..extracted"),
            (".. .zip", ".. .extracted"),
            ("...tar.gz", "...extracted"),
        ] {
            assert_eq!(
                default_destination(&Path::new("downloads").join(archive)).unwrap(),
                Path::new("downloads").join(folder)
            );
        }
    }
}
