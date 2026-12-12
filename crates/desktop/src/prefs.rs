use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl IconSize {
    pub(crate) const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }

    pub(crate) fn points(self) -> f32 {
        match self {
            Self::Small => 16.0,
            Self::Medium => 23.0,
            Self::Large => 32.0,
        }
    }

    pub(crate) fn load() -> Self {
        icon_size_file().map_or_else(Self::default, |path| Self::read(&path))
    }

    pub(crate) fn save(self) -> io::Result<()> {
        let path = icon_size_file()
            .ok_or_else(|| io::Error::other("No user configuration directory was found"))?;
        self.write(&path)
    }

    fn read(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .as_deref()
            .and_then(|contents| {
                Self::ALL
                    .into_iter()
                    .find(|mode| mode.label() == contents.trim())
            })
            .unwrap_or_default()
    }

    fn write(self, path: &Path) -> io::Result<()> {
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("No parent directory for settings"))?;
        std::fs::create_dir_all(folder)?;
        let mut staging = tempfile::NamedTempFile::new_in(folder)?;
        writeln!(staging, "{}", self.label())?;
        staging.as_file().sync_all()?;
        let staged = staging.into_temp_path();
        std::fs::rename(&staged, path)
    }
}

fn icon_size_file() -> Option<PathBuf> {
    let profile = if cfg!(target_os = "windows") {
        absolute_env("APPDATA").or_else(|| absolute_env("LOCALAPPDATA"))
    } else if cfg!(target_os = "macos") {
        absolute_env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        absolute_env("XDG_CONFIG_HOME")
            .or_else(|| absolute_env("HOME").map(|home| home.join(".config")))
    };
    profile.map(|path| path.join("ZipWiz").join("toolbar-size"))
}

fn absolute_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_recover_in_an_isolated_profile() -> io::Result<()> {
        let profile = tempfile::tempdir()?;
        let path = profile.path().join("ZipWiz/toolbar-size");
        assert!(IconSize::read(&path) == IconSize::Medium);
        for choice in IconSize::ALL {
            choice.write(&path)?;
            assert!(IconSize::read(&path) == choice);
        }
        std::fs::write(&path, "unknown future setting\n")?;
        assert!(IconSize::read(&path) == IconSize::Medium);
        Ok(())
    }
}
