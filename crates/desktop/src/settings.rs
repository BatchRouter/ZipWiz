use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Frame, Margin, vec2};
use wiz_ui::Button;
use wiz_ui::settings::{SettingsPage, SettingsState, settings_card, settings_view};

use crate::icons::Icon;

const PAGES: &[SettingsPage<'static>] = &[
    SettingsPage {
        id: "appearance",
        title: "Appearance",
        keywords: &[
            "palette",
            "colors",
            "theme",
            "ShellWiz",
            "original",
            "system title bar",
            "window",
        ],
    },
    SettingsPage {
        id: "associations",
        title: "File associations",
        keywords: &["default app", "open archives", "file types extensions"],
    },
];

pub(crate) struct TitleBarPreference {
    path: Option<PathBuf>,
    pub(crate) use_system: bool,
    initial_use_system: bool,
    error: Option<String>,
}

impl TitleBarPreference {
    pub(crate) fn load() -> Self {
        let path = preference_path();
        let value = path.as_deref().map_or(Ok(true), read_preference);
        let (use_system, error) = match value {
            Ok(value) => (value, None),
            Err(error) => (
                true,
                Some(format!("Could not read the title bar setting. {error}")),
            ),
        };
        Self {
            path,
            use_system,
            initial_use_system: use_system,
            error,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, system_active: bool) {
        let available = cfg!(any(windows, target_os = "macos")) && self.path.is_some();
        let mut use_system = !available || self.use_system;
        let response = ui
            .add_enabled_ui(available, |ui| {
                wiz_ui::switch(ui, &mut use_system, "Use system title bar")
            })
            .inner;
        if response.changed()
            && let Some(path) = self.path.as_deref()
        {
            match write_preference(path, use_system) {
                Ok(()) => {
                    self.use_system = use_system;
                    self.error = None;
                }
                Err(error) => {
                    self.error = Some(format!("Could not save the title bar setting. {error}"))
                }
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(crate::app::ERROR, error);
        }
        if available
            && self.use_system != system_active
            && self.use_system != self.initial_use_system
        {
            ui.label("The current title bar will stay in use until you restart ZipWiz.");
        } else if available && system_active && !self.use_system {
            ui.label("The integrated title bar is unavailable for this window.");
        }
    }
}

fn preference_path() -> Option<PathBuf> {
    fn absolute_env(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    #[cfg(windows)]
    let directory = absolute_env("LOCALAPPDATA");
    #[cfg(target_os = "macos")]
    let directory = absolute_env("HOME").map(|home| home.join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let directory = absolute_env("XDG_CONFIG_HOME")
        .or_else(|| absolute_env("HOME").map(|home| home.join(".config")));

    directory.map(|path| path.join("ZipWiz").join("title-bar-preview.txt"))
}

fn read_preference(path: &Path) -> io::Result<bool> {
    match fs::read_to_string(path) {
        Ok(value) => match value.trim() {
            "system" => Ok(true),
            "integrated" => Ok(false),
            _ => Err(io::Error::new(
                ErrorKind::InvalidData,
                "Unknown title bar setting.",
            )),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn write_preference(path: &Path, use_system: bool) -> io::Result<()> {
    let directory = path
        .parent()
        .expect("title bar setting has a parent directory");
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    let value = if use_system { "system" } else { "integrated" };
    writeln!(temporary, "{value}")?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[test]
fn title_bar_preference_round_trips_and_rejects_bad_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ZipWiz/title-bar-preview.txt");
    assert!(!read_preference(&path).unwrap());
    for system in [true, false, true] {
        write_preference(&path, system).unwrap();
        assert_eq!(read_preference(&path).unwrap(), system);
    }
    fs::write(&path, "unknown").unwrap();
    assert_eq!(
        read_preference(&path).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}

#[derive(Default)]
pub(crate) struct Settings {
    navigation: SettingsState,
}

impl Settings {
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        title_bar: &mut TitleBarPreference,
        system_title_bar_active: bool,
    ) -> (bool, bool) {
        let size = (ctx.content_rect().size() - vec2(56.0, 56.0))
            .min(vec2(720.0, 480.0))
            .max(egui::Vec2::ZERO);
        let modal = egui::Modal::new(egui::Id::new("zipwiz-settings"))
            .frame(Frame::popup(&ctx.global_style()).inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.set_height(size.y);
                let close = ui
                    .horizontal(|ui| {
                        ui.label(wiz_ui::fonts::heading(ctx, "Settings").size(22.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(Button::quiet(Icon::Close, "Close")).clicked()
                        })
                        .inner
                    })
                    .inner;
                ui.add_space(6.0);
                let make_default = settings_view(ui, &mut self.navigation, PAGES, |ui, page| {
                    if page == "associations" {
                        return settings_card(
                            ui,
                            "Default archive app",
                            Some(
                                "Open supported archive types with ZipWiz from your file manager.",
                            ),
                            |ui| {
                                ui.add(Button::secondary(Icon::Archive, "Set as default"))
                                    .clicked()
                            },
                        );
                    }
                    settings_card(
                        ui,
                        "Title bar",
                        Some(if cfg!(any(windows, target_os = "macos")) {
                            "Restart ZipWiz to apply a title bar change."
                        } else {
                            "ZipWiz uses your desktop’s window controls."
                        }),
                        |ui| title_bar.show(ui, system_title_bar_active),
                    );
                    settings_card(
                        ui,
                        "Shared Wiz colors",
                        Some("Choose a shared color theme in ShellWiz → Personalization → Themes. ZipWiz updates while it is open."),
                        |_| {},
                    );
                    false
                })
                .unwrap_or(false);
                (close, make_default)
            });
        (modal.inner.0 || modal.should_close(), modal.inner.1)
    }
}
