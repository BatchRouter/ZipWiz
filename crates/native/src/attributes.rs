use crate::tree::{read_varint, write_varint};
use anyhow::{Context, Result, ensure};
use std::fs::{FileTimes, Metadata};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const TABLE_MARKER: u64 = 1_000_001;
const MODIFIED: u8 = 1;
const FRACTION: u8 = 2;
const UNIX_MODE: u8 = 4;
const MODE_MASK: u64 = 0o777;

#[derive(Clone, Copy, Default)]
pub(crate) struct Attributes {
    modified: Option<(i64, u32)>,
    mode: Option<u16>,
}

impl Attributes {
    pub(crate) fn from_metadata(metadata: &Metadata) -> Self {
        let mode;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            mode = Some((metadata.permissions().mode() as u64 & MODE_MASK) as u16);
        }
        #[cfg(not(unix))]
        {
            mode = None;
        }
        Self {
            modified: metadata.modified().ok().and_then(time_parts),
            mode,
        }
    }

    pub(crate) fn seconds(self) -> Option<i64> {
        self.modified.map(|(seconds, _)| seconds)
    }

    pub(crate) fn write(self, out: &mut Vec<u8>, epoch: i64) {
        let mut flags = 0;
        if let Some((_, nanoseconds)) = self.modified {
            flags |= MODIFIED;
            if nanoseconds > 0 {
                flags |= FRACTION;
            }
        }
        if self.mode.is_some() {
            flags |= UNIX_MODE;
        }
        out.push(flags);
        if let Some((seconds, nanoseconds)) = self.modified {
            write_signed(out, seconds.wrapping_sub(epoch));
            if nanoseconds > 0 {
                write_varint(out, u64::from(nanoseconds));
            }
        }
        if let Some(mode) = self.mode {
            write_varint(out, u64::from(mode));
        }
    }

    pub(crate) fn read(input: &mut impl Read, epoch: i64) -> Result<Self> {
        let mut flags = [0];
        input.read_exact(&mut flags)?;
        let flags = flags[0];
        ensure!(
            flags & !(MODIFIED | FRACTION | UNIX_MODE) == 0
                && (flags & FRACTION == 0 || flags & MODIFIED != 0),
            "invalid native metadata flags"
        );
        let modified = if flags & MODIFIED != 0 {
            let seconds = epoch.wrapping_add(read_signed(input)?);
            let nanoseconds = if flags & FRACTION != 0 {
                let fraction = read_varint(input)?;
                ensure!(
                    (1..1_000_000_000).contains(&fraction),
                    "invalid modification-time fraction"
                );
                fraction as u32
            } else {
                0
            };
            Some((seconds, nanoseconds))
        } else {
            None
        };
        let mode = if flags & UNIX_MODE != 0 {
            let mode = read_varint(input)?;
            ensure!(mode <= MODE_MASK, "invalid native Unix permission bits");
            Some(mode as u16)
        } else {
            None
        };
        Ok(Self { modified, mode })
    }

    /// Apply to a file this process just created, through its open handle: no second open
    /// (each extra open/close of a new file costs a scan on Windows).
    pub(crate) fn apply_to_file(self, file: &std::fs::File, target: &Path) -> Result<()> {
        if let Some((seconds, nanoseconds)) = self.modified {
            let modified = system_time(seconds, nanoseconds)
                .context("archive modification time is outside the platform timestamp range")?;
            file.set_times(FileTimes::new().set_modified(modified))
                .with_context(|| format!("setting modification time of {}", target.display()))?;
        }
        #[cfg(unix)]
        if let Some(mode) = self.mode {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(u32::from(mode)))
                .with_context(|| format!("setting permissions of {}", target.display()))?;
        }
        Ok(())
    }

    pub(crate) fn apply(self, target: &Path) -> Result<()> {
        if let Some((seconds, nanoseconds)) = self.modified {
            let modified = system_time(seconds, nanoseconds)
                .context("archive modification time is outside the platform timestamp range")?;
            std::fs::set_times_nofollow(target, FileTimes::new().set_modified(modified))
                .with_context(|| format!("setting modification time of {}", target.display()))?;
        }
        #[cfg(unix)]
        if let Some(mode) = self.mode {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(target, std::fs::Permissions::from_mode(u32::from(mode)))
                .with_context(|| format!("setting permissions of {}", target.display()))?;
        }
        Ok(())
    }
}

fn time_parts(time: SystemTime) -> Option<(i64, u32)> {
    let (seconds, nanos) = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (i128::from(duration.as_secs()), duration.subsec_nanos()),
        Err(error) => {
            let duration = error.duration();
            let seconds = -i128::from(duration.as_secs());
            let nanos = duration.subsec_nanos();
            if nanos == 0 {
                (seconds, 0)
            } else {
                (seconds - 1, 1_000_000_000 - nanos)
            }
        }
    };
    Some((i64::try_from(seconds).ok()?, nanos))
}

fn system_time(seconds: i64, nanos: u32) -> Option<SystemTime> {
    if seconds >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(seconds as u64, nanos))
    } else if nanos == 0 {
        UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs()))
    } else {
        UNIX_EPOCH.checked_sub(Duration::new(
            seconds.unsigned_abs() - 1,
            1_000_000_000 - nanos,
        ))
    }
}

pub(crate) fn write_signed(out: &mut Vec<u8>, value: i64) {
    write_varint(out, ((value as u64) << 1) ^ ((value >> 63) as u64));
}

pub(crate) fn read_signed(input: &mut impl Read) -> Result<i64> {
    let value = read_varint(input)?;
    Ok(((value >> 1) as i64) ^ -((value & 1) as i64))
}
