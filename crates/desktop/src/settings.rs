use eframe::egui::{self, Frame, Margin, vec2};
use wiz_ui::Button;
use wiz_ui::settings::{SettingsPage, SettingsState, settings_card, settings_view};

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
