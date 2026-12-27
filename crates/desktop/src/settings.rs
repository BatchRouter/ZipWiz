use eframe::egui;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use wiz_base::folders::{self, Base};
use wiz_ui::Button;
use wiz_ui::settings::{SettingsPage, SettingsState, SettingsWindow, settings_card, settings_view};
use zipwiz_model::{Capability, Preset};

use crate::app::ERROR;
use crate::forms::format_label;
use crate::icons::Icon;

const PAGES: &[SettingsPage<'static>] = &[
    SettingsPage {
        id: "create",
        title: "Archive creation",
        keywords: &[
            "default format",
            "compression preset effort",
            "zip zwz 7z tar",
        ],
    },
    SettingsPage {
        id: "appearance",
        title: "Appearance",
        keywords: &["palette", "colors", "theme", "ShellWiz", "original"],
    },
    SettingsPage {
        id: "associations",
        title: "File associations",
        keywords: &["default app", "open archives", "file types extensions"],
    },
];

#[derive(Default)]
pub(crate) struct Settings {
    navigation: SettingsState,
    /// Why the choices for new archives could not be read or saved.
    pub(crate) error: Option<String>,
}

impl Settings {
    /// Draw the window. Returns whether to close it and whether to make ZipWiz the default
    /// app. A changed choice for new archives is left in `defaults`.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        capabilities: &[Capability],
        defaults: &mut CreateDefaults,
    ) -> (bool, bool) {
        let mut make_default = false;
        let close = SettingsWindow::new().show(ctx, |ui| {
            make_default = settings_view(ui, &mut self.navigation, PAGES, |ui, page| match page {
                "create" => {
                    create_page(ui, capabilities, defaults, self.error.as_deref());
                    false
                }
                "associations" => settings_card(
                    ui,
                    "Default archive app",
                    Some("Open supported archive types with ZipWiz from your file manager."),
                    |ui| {
                        ui.add(Button::secondary(Icon::Archive, "Set as default"))
                            .clicked()
                    },
                ),
                _ => {
                    settings_card(
                        ui,
                        "Shared Wiz colors",
                        Some("Choose a shared color theme in ShellWiz → Personalization → Themes. ZipWiz updates while it is open."),
                        |_| {},
                    );
                    false
                }
            })
            .unwrap_or(false);
        });
        (close, make_default)
    }
}

fn create_page(
    ui: &mut egui::Ui,
    capabilities: &[Capability],
    defaults: &mut CreateDefaults,
    error: Option<&str>,
) {
    if let Some(error) = error {
        ui.colored_label(ERROR, error);
    }
    settings_card(
        ui,
        "Archive format",
        Some("The format chosen when you start a new archive."),
        |ui| {
            let formats: Vec<(String, String)> = capabilities
                .iter()
                .filter(|row| row.create)
                .map(|row| (row.format.clone(), format_label(&row.format)))
                .collect();
            let options: Vec<(String, &str)> = formats
                .iter()
                .map(|(format, label)| (format.clone(), label.as_str()))
                .collect();
            wiz_ui::dropdown(ui, "Archive format", &mut defaults.format, &options);
        },
    );
    settings_card(
        ui,
        "Compression preset",
        Some("The compression effort chosen when you start a new archive."),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                for (preset, label) in [
                    (Preset::Quick, "Quick"),
                    (Preset::Standard, "Standard"),
                    (Preset::Maximum, "Maximum"),
                ] {
                    wiz_ui::radio_value(ui, &mut defaults.preset, preset, label);
                }
            });
        },
    );
}

/// What a new archive starts with. A password is never part of it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct CreateDefaults {
    pub(crate) format: String,
    pub(crate) preset: Preset,
}

impl Default for CreateDefaults {
    fn default() -> Self {
        Self {
            format: "zwz".into(),
            preset: Preset::Standard,
        }
    }
}

impl CreateDefaults {
    pub(crate) fn load(path: &Path, capabilities: &[Capability]) -> anyhow::Result<Self> {
        let contents = match std::fs::read(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut defaults: Self = serde_json::from_slice(&contents)?;
        if !capabilities
            .iter()
            .any(|entry| entry.create && entry.format == defaults.format)
        {
            defaults.format = Self::default().format;
        }
        Ok(defaults)
    }

    pub(crate) fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        wiz_base::save::replace(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

/// Where the choices are kept, when the system names a folder for settings.
pub(crate) fn path() -> Option<PathBuf> {
    let name = if cfg!(any(windows, target_os = "macos")) {
        "ZipWiz"
    } else {
        "zipwiz"
    };
    Some(
        folders::base(Base::Roaming)?
            .join(name)
            .join("settings.json"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_defaults_round_trip_and_skip_unavailable_formats() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ZipWiz/settings.json");
        let capabilities = zipwiz_engine::capabilities();
        assert_eq!(
            CreateDefaults::load(&path, &capabilities).unwrap(),
            CreateDefaults::default()
        );

        let mut defaults = CreateDefaults {
            format: "zip".into(),
            preset: Preset::Quick,
        };
        defaults.save(&path).unwrap();
        assert_eq!(
            CreateDefaults::load(&path, &capabilities).unwrap(),
            defaults
        );

        defaults.format = "unavailable".into();
        defaults.preset = Preset::Maximum;
        defaults.save(&path).unwrap();
        let loaded = CreateDefaults::load(&path, &capabilities).unwrap();
        assert_eq!(loaded.format, "zwz");
        assert_eq!(loaded.preset, Preset::Maximum);
    }

    #[test]
    fn partial_and_damaged_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let capabilities = zipwiz_engine::capabilities();
        std::fs::write(&path, r#"{"preset":"quick","later":true}"#).unwrap();
        let loaded = CreateDefaults::load(&path, &capabilities).unwrap();
        assert_eq!(
            (loaded.format.as_str(), loaded.preset),
            ("zwz", Preset::Quick)
        );
        std::fs::write(&path, "{").unwrap();
        assert!(CreateDefaults::load(&path, &capabilities).is_err());
    }
}
