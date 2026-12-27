use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub mod local_time;
pub mod mark;
mod persist;
pub mod progress;

pub use persist::private_folder;
/// Give a finished temporary file its name without replacing anything, also on exFAT, FAT
/// and SMB.
pub use wiz_base::save::persist_new;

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

/// The members chosen for an operation, indexed so that asking about every entry of a large
/// archive stays fast. An empty choice means every member. A chosen folder includes what is
/// below it.
pub struct Selection<'a> {
    members: &'a [String],
    chosen: HashSet<&'a str>,
    longest: usize,
}

impl<'a> Selection<'a> {
    pub fn new(members: &'a [String]) -> Self {
        Self {
            members,
            chosen: members.iter().map(String::as_str).collect(),
            longest: members.iter().map(String::len).max().unwrap_or(0),
        }
    }

    /// The names as they were chosen.
    pub fn members(&self) -> &'a [String] {
        self.members
    }

    pub fn contains(&self, name: &str) -> bool {
        self.members.is_empty() || self.roots(name).any(|root| self.chosen.contains(root))
    }

    /// The first chosen member that none of `names` is or lies below.
    pub fn missing<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> Option<&'a String> {
        let mut unseen = self.chosen.clone();
        for name in names {
            if unseen.is_empty() {
                break;
            }
            for root in self.roots(name) {
                unseen.remove(root);
            }
        }
        self.members
            .iter()
            .find(|member| unseen.contains(member.as_str()))
    }

    /// The folders above `name` and `name` itself, as far as any chosen name reaches.
    fn roots<'n>(&self, name: &'n str) -> impl Iterator<Item = &'n str> {
        let longest = self.longest;
        name.match_indices('/')
            .map(|(end, _)| &name[..end])
            .chain([name])
            .take_while(move |root| root.len() <= longest)
    }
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
        let selection = Selection::new(&members);
        assert!(selection.contains("data"));
        assert!(selection.contains("data/file"));
        assert!(!selection.contains("database/file"));
        assert!(Selection::new(&[]).contains("other"));
    }

    #[test]
    fn many_chosen_members_are_checked_in_one_pass() {
        let names: Vec<String> = (0..50_000).map(|i| format!("folder/file-{i}")).collect();
        let mut chosen = names.clone();
        let selection = Selection::new(&chosen);
        assert_eq!(selection.missing(names.iter().map(String::as_str)), None);
        assert!(names.iter().all(|name| selection.contains(name)));
        chosen.push("folder/none".to_owned());
        chosen.push("folder".to_owned());
        let selection = Selection::new(&chosen);
        assert_eq!(
            selection.missing(names.iter().map(String::as_str)),
            Some(&"folder/none".to_owned())
        );
    }

    #[test]
    fn local_readings_convert_back_to_the_same_moment() {
        // Noon in January and in July, which have different offsets where clocks change.
        for unix in [1_579_089_600, 1_594_814_400] {
            assert_eq!(local_time::to_utc(unix + local_time::offset(unix)), unix);
        }
    }
}
