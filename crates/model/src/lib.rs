use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod mark;
pub mod progress;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Quick,
    #[default]
    Standard,
    Maximum,
}

#[derive(Clone, Default)]
pub struct Options {
    pub preset: Preset,
    pub password: Option<String>,
    pub level: Option<i32>,
    pub format: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    /// UTC modification time rounded down to whole Unix seconds, when the archive reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_unix_seconds: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Capability {
    pub format: String,
    pub read: bool,
    pub create: bool,
    pub password: bool,
    pub backend: String,
}

/// How many folders an archive may name only as part of other names. Such a folder costs the
/// archive a few compressed bytes, so without a limit a tiny archive could fill the memory.
pub const MAX_IMPLIED_FOLDERS: usize = 1_000_000;

/// How long all member names together may be. Long names that repeat also compress to almost
/// nothing. This leaves room for five million names of 100 bytes.
pub const MAX_NAME_BYTES: usize = 512 << 20;

/// Return an interoperable relative member path or a precise validation error.
pub fn member_path(name: &str) -> Result<PathBuf> {
    if name.is_empty()
        || name.len() > 32768
        || name.contains(['\\', ':'])
        || name.chars().any(|c| c.is_control())
    {
        bail!("invalid archive member name: {name:?}");
    }
    for part in name.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| {
                matches!(
                    s,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        if part.is_empty()
            || part.ends_with(['.', ' '])
            || part.contains(['<', '>', '"', '|', '?', '*'])
            || device
        {
            bail!("archive member cannot be represented portably: {name:?}");
        }
    }
    Ok(Path::new(name).to_owned())
}

/// An empty selection means every member. A selected directory includes its descendants.
pub fn selected(name: &str, members: &[String]) -> bool {
    members.is_empty()
        || members.iter().any(|s| {
            name == s
                || name
                    .strip_prefix(s)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_components_and_unicode_names() {
        assert!(member_path("source/café.txt").is_ok());
        for name in [
            "",
            "/tmp/file",
            "../file",
            "dir/../x",
            "C:/file",
            "a\\b",
            "a//b",
            "a/",
            "aux.txt",
            "a/lpt¹.txt",
            "item.",
            "item ",
            "file:x",
            "a\0b",
        ] {
            assert!(member_path(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn selection_matches_a_complete_directory_component() {
        let members = vec!["data".to_owned()];
        assert!(selected("data", &members));
        assert!(selected("data/file", &members));
        assert!(!selected("database/file", &members));
        assert!(selected("other", &[]));
    }
}
