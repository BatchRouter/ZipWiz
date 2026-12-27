//! ZipWiz draws the shared Wiz icon set, so its symbols match the other Wiz apps and websites.

use eframe::egui::{Color32, Painter, Rect};

pub(crate) use wiz_ui::Icon;

/// Draw `icon` in `rect`: `foreground` for its outline, `accent` for its one detail.
pub(crate) fn paint(
    painter: &Painter,
    rect: Rect,
    icon: Icon,
    foreground: Color32,
    accent: Color32,
) {
    wiz_ui::icons::paint(painter, rect, icon, foreground, accent);
}
