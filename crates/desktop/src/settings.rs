use crate::forms::format_label;
use eframe::egui::{ComboBox, Ui};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use wiz_ui::settings::{SettingsPage, SettingsState, settings_card, settings_view};
use wiz_ui::{Button, Icon};
use zipwiz_model::{Capability, Preset};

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
        id: "associations",
        title: "File associations",
        keywords: &["default app", "open archives", "file types extensions"],
    },
];

const PRESETS: [Preset; 3] = [Preset::Quick, Preset::Standard, Preset::Maximum];

fn preset_label(preset: Preset) -> &'static str {
    match preset {
        Preset::Quick => "Quick",
        Preset::Standard => "Standard",
        Preset::Maximum => "Maximum",
    }
}

pub(crate) fn show(
    ui: &mut Ui,
    state: &mut SettingsState,
    capabilities: &[Capability],
    defaults: &mut CreateDefaults,
) -> bool {
    settings_view(ui, state, PAGES, |ui, page| match page {
        "create" => {
            settings_card(
                ui,
                "Archive format",
                Some("Initial format for new archives."),
                |ui| {
                    ComboBox::from_id_salt("default-format")
                        .selected_text(format_label(&defaults.format))
                        .show_ui(ui, |ui| {
                            for capability in capabilities.iter().filter(|row| row.create) {
                                ui.selectable_value(
                                    &mut defaults.format,
                                    capability.format.clone(),
                                    format_label(&capability.format),
                                );
                            }
                        });
                },
            );
            settings_card(
                ui,
                "Compression preset",
                Some("Initial compression effort for new archives."),
                |ui| {
                    ComboBox::from_id_salt("default-preset")
                        .selected_text(preset_label(defaults.preset))
                        .show_ui(ui, |ui| {
                            for preset in PRESETS {
                                ui.selectable_value(
                                    &mut defaults.preset,
                                    preset,
                                    preset_label(preset),
                                );
                            }
                        });
                },
            );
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
        _ => false,
    })
    .unwrap_or(false)
}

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
        let dir = path
            .parent()
            .expect("desktop settings file has a parent directory");
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

fn absolute_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub(crate) fn path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let dir = absolute_env("APPDATA")?.join("ZipWiz");
    #[cfg(target_os = "macos")]
    let dir = absolute_env("HOME")?.join("Library/Application Support/ZipWiz");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let dir = absolute_env("XDG_CONFIG_HOME")
        .or_else(|| absolute_env("HOME").map(|home| home.join(".config")))?
        .join("zipwiz");
    Some(dir.join("settings.json"))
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
}
