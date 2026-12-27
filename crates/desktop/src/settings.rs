use eframe::egui;
use wiz_ui::Button;
use wiz_ui::settings::{SettingsPage, SettingsState, SettingsWindow, settings_card, settings_view};

use crate::icons::Icon;

const PAGES: &[SettingsPage<'static>] = &[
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
}

impl Settings {
    pub(crate) fn show(&mut self, ctx: &egui::Context) -> (bool, bool) {
        let mut make_default = false;
        let close = SettingsWindow::new().show(ctx, |ui| {
            make_default = settings_view(ui, &mut self.navigation, PAGES, |ui, page| {
                if page == "associations" {
                    return settings_card(
                        ui,
                        "Default archive app",
                        Some("Open supported archive types with ZipWiz from your file manager."),
                        |ui| {
                            ui.add(Button::secondary(Icon::Archive, "Set as default"))
                                .clicked()
                        },
                    );
                }
                settings_card(
                    ui,
                    "Shared Wiz colors",
                    Some("Choose a shared color theme in ShellWiz → Personalization → Themes. ZipWiz updates while it is open."),
                    |_| {},
                );
                false
            })
            .unwrap_or(false);
        });
        (close, make_default)
    }
}
