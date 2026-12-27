use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use zipwiz_model::Preset;

#[derive(Parser)]
#[command(
    name = env!("CARGO_BIN_NAME"),
    bin_name = env!("CARGO_BIN_NAME"),
    version,
    about = "Create, inspect, extract, and recover archives",
    after_help = "Examples:\n  zwz create photos.zwz Photos\n  zwz extract photos.zwz Restored\n  zwz formats --json"
)]
pub(crate) struct Cli {
    /// Archive format override, e.g. zwz, zip, or tar.zst
    #[arg(long, global = true, value_name = "FORMAT")]
    pub(crate) format: Option<String>,

    /// Compression preset for creation and updates
    #[arg(long, global = true, value_enum, default_value_t = PresetArg::Standard)]
    pub(crate) preset: PresetArg,

    /// Backend-specific compression level override
    #[arg(
        long,
        global = true,
        allow_negative_numbers = true,
        value_name = "LEVEL"
    )]
    pub(crate) level: Option<i32>,

    /// Prompt for an archive password on the terminal without echoing it
    #[arg(short = 'p', long, global = true, conflicts_with = "password_stdin")]
    pub(crate) password: bool,

    /// Read one password line from standard input
    #[arg(long, global = true)]
    pub(crate) password_stdin: bool,

    /// Write one JSON value to standard output
    #[arg(long, global = true)]
    pub(crate) json: bool,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum PresetArg {
    Quick,
    Standard,
    Maximum,
}

impl From<PresetArg> for Preset {
    fn from(value: PresetArg) -> Self {
        match value {
            PresetArg::Quick => Self::Quick,
            PresetArg::Standard => Self::Standard,
            PresetArg::Maximum => Self::Maximum,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Create an archive at a new path
    #[command(visible_alias = "pack")]
    Create {
        archive: PathBuf,
        #[arg(required = true, value_name = "INPUT")]
        inputs: Vec<PathBuf>,
    },
    /// Add files or directories to an existing archive
    Add {
        archive: PathBuf,
        #[arg(required = true, value_name = "INPUT")]
        inputs: Vec<PathBuf>,
    },
    /// List archive members
    List {
        archive: PathBuf,
        /// Select a member or directory within the archive (repeatable)
        #[arg(long = "member", value_name = "NAME")]
        members: Vec<String>,
    },
    /// Find member names containing a substring
    Find {
        archive: PathBuf,
        query: String,
        /// Search within a member or directory (repeatable)
        #[arg(long = "member", value_name = "NAME")]
        members: Vec<String>,
    },
    /// Extract into a destination folder
    Extract {
        archive: PathBuf,
        /// Defaults to a folder beside the archive named after its stem
        #[arg(value_name = "DESTINATION")]
        destination: Option<PathBuf>,
        /// Set the destination folder by name
        #[arg(
            short = 'o',
            long,
            visible_alias = "to",
            conflicts_with = "destination"
        )]
        output: Option<PathBuf>,
        /// Select a member or directory within the archive (repeatable)
        #[arg(long = "member", value_name = "NAME")]
        members: Vec<String>,
    },
    /// Verify archive integrity
    Test { archive: PathBuf },
    /// Report archive size and member totals
    Inspect { archive: PathBuf },
    /// Delete one or more members from an archive
    Delete {
        archive: PathBuf,
        /// Member or directory within the archive
        #[arg(value_name = "NAME", required_unless_present = "members")]
        names: Vec<String>,
        /// Select a member or directory within the archive (repeatable)
        #[arg(long = "member", value_name = "NAME")]
        members: Vec<String>,
    },
    /// Add inputs and remove members in one update
    Update {
        archive: PathBuf,
        #[arg(value_name = "INPUT", required_unless_present = "remove")]
        inputs: Vec<PathBuf>,
        /// Remove a member or directory within the archive (repeatable)
        #[arg(long, value_name = "NAME")]
        remove: Vec<String>,
    },
    /// Replace the contents of a member while preserving its name
    ReplaceMember {
        archive: PathBuf,
        member: String,
        replacement: PathBuf,
    },
    /// Rename an archive member without overwriting an existing member
    Rename {
        archive: PathBuf,
        from: String,
        to: String,
    },
    /// List the formats and operations available in this build
    Formats,
    /// Estimate archive size and creation time from a sample
    Estimate {
        #[arg(required = true, value_name = "INPUT")]
        inputs: Vec<PathBuf>,
    },
    /// Split an archive and write a manifest for joining the parts
    Split {
        archive: PathBuf,
        manifest: PathBuf,
        /// Part size in bytes or with a suffix such as MiB
        #[arg(long, value_parser = byte_size, value_name = "SIZE")]
        part_size: u64,
        /// Create one parity volume for each group of up to eight data volumes
        #[arg(long)]
        parity: bool,
    },
    /// Join archive parts described by a manifest
    #[command(visible_alias = "combine")]
    Join { manifest: PathBuf, output: PathBuf },
    /// Create a recovery file for an archive
    Protect {
        archive: PathBuf,
        recovery: PathBuf,
        /// Recovery block size in bytes or with a suffix such as MiB
        #[arg(long, value_parser = byte_size, default_value = "1MiB", value_name = "SIZE")]
        block_size: u64,
    },
    /// Repair an archive into a new output file using a recovery file
    Repair {
        archive: PathBuf,
        recovery: PathBuf,
        output: PathBuf,
    },
}

impl Command {
    /// Whether the command leaves unfinished files behind when it is killed.
    pub(crate) fn writes_files(&self) -> bool {
        !matches!(
            self,
            Self::List { .. }
                | Self::Find { .. }
                | Self::Test { .. }
                | Self::Inspect { .. }
                | Self::Formats
                | Self::Estimate { .. }
        )
    }

    pub(crate) fn accepts_password(&self) -> bool {
        !matches!(
            self,
            Self::Formats
                | Self::Split { .. }
                | Self::Join { .. }
                | Self::Protect { .. }
                | Self::Repair { .. }
        )
    }
}

fn byte_size(input: &str) -> Result<u64, &'static str> {
    let input = input.trim();
    let boundary = input
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(input.len());
    let (number, unit) = input.split_at(boundary);
    let number: u64 = number
        .parse()
        .map_err(|_| "expected a positive whole number of bytes, KB, MB, GB, KiB, MiB, or GiB")?;
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kb" => 1_000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        _ => return Err("expected a size unit of B, KB, MB, GB, KiB, MiB, or GiB"),
    };
    number
        .checked_mul(multiplier)
        .filter(|&bytes| bytes > 0)
        .ok_or("size must be positive and fit in 64 bits")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_byte_units_and_rejects_bad_sizes() {
        assert_eq!(byte_size("500").unwrap(), 500);
        assert_eq!(byte_size("8 MB").unwrap(), 8_000_000);
        assert_eq!(byte_size("64MiB").unwrap(), 64 << 20);
        for invalid in ["0", "32.5MiB", "-1", "12 TB", "18446744073709551615MiB"] {
            assert!(byte_size(invalid).is_err(), "{invalid}");
        }
    }
}
