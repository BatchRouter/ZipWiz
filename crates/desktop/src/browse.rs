use crate::jobs::Loaded;
use eframe::egui::{self, Align2, FontId, Key, RichText, Sense, WidgetInfo, WidgetType, vec2};
use std::collections::{BTreeMap, BTreeSet};
use wiz_ui::{ACCENT, LINE, MUTED, SURFACE, TEXT};
use zipwiz_model::Entry;

const ROW_HEIGHT: f32 = 34.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Size,
    Kind,
}

#[derive(Clone)]
struct Row {
    name: String,
    label: String,
    size: u64,
    directory: bool,
}

pub(crate) struct Browser {
    pub loaded: Loaded,
    folder: String,
    query: String,
    sort: Sort,
    ascending: bool,
    rows: Vec<Row>,
    selected: BTreeSet<String>,
    anchor: Option<String>,
    totals: (usize, u64),
}

pub(crate) enum Action {
    Edit(String),
}

impl Browser {
    pub(crate) fn new(loaded: Loaded) -> Self {
        let totals = entry_totals(&loaded.entries);
        let mut browser = Self {
            loaded,
            folder: String::new(),
            query: String::new(),
            sort: Sort::Name,
            ascending: true,
            rows: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            totals,
        };
        browser.rebuild();
        browser
    }

    pub(crate) fn refresh(&mut self, loaded: Loaded) {
        self.totals = entry_totals(&loaded.entries);
        self.loaded = loaded;
        self.selected.clear();
        self.anchor = None;
        self.rebuild();
        if self.rows.is_empty()
            && !self.folder.is_empty()
            && !self
                .loaded
                .entries
                .iter()
                .any(|entry| entry.name == self.folder)
        {
            self.go(String::new());
        }
    }

    pub(crate) fn totals(&self) -> (usize, u64) {
        self.totals
    }

    pub(crate) fn selection_count(&self) -> usize {
        self.selected.len()
    }

    pub(crate) fn can_extract_view(&self) -> bool {
        self.query.trim().is_empty() || !self.selected.is_empty()
    }

    pub(crate) fn single_member(&self) -> Option<String> {
        (self.selected.len() == 1)
            .then(|| self.selected.iter().next().cloned())
            .flatten()
    }

    pub(crate) fn selection(&self) -> Vec<String> {
        self.selected.iter().cloned().collect()
    }

    pub(crate) fn single_file(&self) -> Option<String> {
        if self.selected.len() != 1 {
            return None;
        }
        let name = self.selected.first()?;
        self.loaded
            .entries
            .iter()
            .find(|entry| &entry.name == name && !entry.is_dir)
            .map(|entry| entry.name.clone())
    }

    fn go(&mut self, folder: String) {
        self.folder = folder;
        self.query.clear();
        self.selected.clear();
        self.anchor = None;
        self.rebuild();
    }

    fn set_sort(&mut self, sort: Sort) {
        if self.sort == sort {
            self.ascending = !self.ascending;
        } else {
            self.sort = sort;
            self.ascending = true;
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let query = self.query.trim().to_lowercase();
        let mut entries = BTreeMap::new();
        for entry in &self.loaded.entries {
            if !query.is_empty() {
                if entry.name.to_lowercase().contains(&query) {
                    entries.insert(entry.name.clone(), full_row(entry));
                }
                continue;
            }
            let tail = if self.folder.is_empty() {
                entry.name.as_str()
            } else if let Some(tail) = entry
                .name
                .strip_prefix(&self.folder)
                .and_then(|tail| tail.strip_prefix('/'))
            {
                tail
            } else {
                continue;
            };
            let (label, nested) = tail
                .split_once('/')
                .map_or((tail, false), |(head, _)| (head, true));
            let name = if self.folder.is_empty() {
                label.to_owned()
            } else {
                format!("{}/{label}", self.folder)
            };
            entries.entry(name.clone()).or_insert_with(|| Row {
                name,
                label: label.to_owned(),
                size: if nested { 0 } else { entry.size },
                directory: nested || entry.is_dir,
            });
        }
        self.rows = entries.into_values().collect();
        let sort = self.sort;
        let ascending = self.ascending;
        self.rows.sort_by(|first, second| {
            let folders_first = second.directory.cmp(&first.directory);
            let comparison = match sort {
                Sort::Name => first.label.to_lowercase().cmp(&second.label.to_lowercase()),
                Sort::Size => first.size.cmp(&second.size),
                Sort::Kind => extension(&first.label).cmp(extension(&second.label)),
            };
            folders_first
                .then(if ascending {
                    comparison
                } else {
                    comparison.reverse()
                })
                .then_with(|| first.name.cmp(&second.name))
        });
    }

    fn choose(&mut self, index: usize, modifiers: egui::Modifiers) {
        let name = &self.rows[index].name;
        if modifiers.shift
            && let Some(anchor) = self.anchor.as_ref()
            && let Some(first) = self.rows.iter().position(|row| &row.name == anchor)
        {
            if !modifiers.command {
                self.selected.clear();
            }
            for row in &self.rows[first.min(index)..=first.max(index)] {
                self.selected.insert(row.name.clone());
            }
            return;
        }
        if modifiers.command {
            if !self.selected.remove(name) {
                self.selected.insert(name.clone());
            }
        } else {
            self.selected.clear();
            self.selected.insert(name.clone());
        }
        self.anchor = Some(name.clone());
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut navigate = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Archive root").clicked() {
                navigate = Some(String::new());
            }
            let mut prefix = String::new();
            for component in self.folder.split('/').filter(|part| !part.is_empty()) {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(component);
                ui.label(RichText::new("/").color(MUTED));
                if ui.button(component).on_hover_text(&prefix).clicked() {
                    navigate = Some(prefix.clone());
                }
            }
        });
        if let Some(folder) = navigate {
            self.go(folder);
        }

        ui.horizontal(|ui| {
            let search = wiz_ui::text_edit(ui, &mut self.query)
                .hint_text("Filter archive by name")
                .desired_width((ui.available_width() - 112.0).clamp(140.0, 360.0));
            let response = ui.add(search);
            if response.changed() {
                self.rebuild();
            }
            ui.label(RichText::new(format!("{} shown", self.rows.len())).color(MUTED));
        });
        if !self.query.trim().is_empty() && !self.selected.is_empty() {
            let shown_selected = self
                .rows
                .iter()
                .filter(|row| self.selected.contains(&row.name))
                .count();
            let hidden_selected = self.selected.len() - shown_selected;
            if hidden_selected > 0 {
                ui.label(
                    RichText::new(format!(
                        "{hidden_selected} selected members are outside this filter."
                    ))
                    .color(MUTED),
                );
            }
        }
        if !self.can_extract_view() {
            ui.label(
                RichText::new("Select a member or clear the filter to extract all.").color(MUTED),
            );
        }
        if self.rows.is_empty() {
            ui.add_space(28.0);
            ui.label(if self.query.is_empty() {
                "This folder is empty."
            } else {
                "No members match this filter."
            });
            return None;
        }

        let mut sort = None;
        ui.horizontal(|ui| {
            for (field, label) in [
                (Sort::Name, "Name"),
                (Sort::Size, "Size"),
                (Sort::Kind, "Type"),
            ] {
                let order = if field == self.sort {
                    if self.ascending { " (asc)" } else { " (desc)" }
                } else {
                    ""
                };
                if ui
                    .selectable_label(field == self.sort, format!("{label}{order}"))
                    .on_hover_text(format!("Sort by {}", label.to_lowercase()))
                    .clicked()
                {
                    sort = Some(field);
                }
            }
        });
        if let Some(sort) = sort {
            self.set_sort(sort);
        }
        ui.separator();

        let mut clicked = None;
        let mut activate = None;
        egui::ScrollArea::vertical()
            .id_salt("archive-members")
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, self.rows.len(), |ui, row_range| {
                for index in row_range {
                    let row = &self.rows[index];
                    let selected = self.selected.contains(&row.name);
                    let response = draw_row(ui, row, selected, index);
                    let enter =
                        response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                    if response.double_clicked() || enter {
                        activate = Some(row.clone());
                    } else if response.clicked() {
                        clicked = Some((index, ui.input(|input| input.modifiers)));
                    }
                }
            });
        if let Some((index, modifiers)) = clicked {
            self.choose(index, modifiers);
        }
        match activate {
            Some(row) if row.directory => {
                self.go(row.name);
                None
            }
            Some(row) => Some(Action::Edit(row.name)),
            None => None,
        }
    }
}

fn entry_totals(entries: &[Entry]) -> (usize, u64) {
    entries
        .iter()
        .filter(|entry| !entry.is_dir)
        .fold((0, 0_u64), |(count, bytes), entry| {
            (count + 1, bytes.saturating_add(entry.size))
        })
}

fn full_row(entry: &Entry) -> Row {
    Row {
        name: entry.name.clone(),
        label: entry.name.clone(),
        size: entry.size,
        directory: entry.is_dir,
    }
}

fn extension(name: &str) -> &str {
    name.rsplit('/')
        .next()
        .and_then(|leaf| leaf.rsplit_once('.'))
        .map_or("", |(_, extension)| extension)
}

fn draw_row(ui: &mut egui::Ui, row: &Row, selected: bool, index: usize) -> egui::Response {
    let width = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(width, ROW_HEIGHT - 4.0));
    let response = ui.interact(
        rect,
        ui.id().with(("archive-member", &row.name)),
        Sense::click(),
    );
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &row.label)
    });
    let rect = response.rect;
    let painter = ui.painter();
    if selected || response.hovered() {
        let fill = if selected {
            ACCENT.gamma_multiply(0.19)
        } else {
            SURFACE
        };
        painter.rect_filled(rect, 5, fill);
    } else if index.is_multiple_of(2) {
        painter.rect_filled(rect, 5, SURFACE.gamma_multiply(0.5));
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            5,
            egui::Stroke::new(1.0_f32, ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    let kind = if row.directory {
        "Folder"
    } else {
        extension(&row.label)
    };
    let kind = if kind.is_empty() { "File" } else { kind };
    let size = if row.directory {
        "—".into()
    } else {
        display_bytes(row.size)
    };
    let detail_width = if width > 510.0 { 180.0 } else { 92.0 };
    let center = rect.center().y;
    if row.directory {
        let icon = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, center - 4.0),
            vec2(13.0, 9.0),
        );
        let pen = egui::Stroke::new(1.0_f32, ACCENT);
        painter.rect_stroke(icon, 2, pen, egui::StrokeKind::Inside);
        painter.line_segment(
            [
                egui::pos2(icon.left() + 1.0, icon.top() - 2.0),
                egui::pos2(icon.left() + 6.0, icon.top() - 2.0),
            ],
            pen,
        );
    } else {
        painter.circle_filled(egui::pos2(rect.left() + 16.0, center), 1.7, MUTED);
    }
    let text_area = rect.with_max_x((rect.right() - detail_width).max(rect.left() + 30.0));
    painter.with_clip_rect(text_area).text(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        &row.label,
        FontId::proportional(14.0),
        TEXT,
    );
    if width > 510.0 {
        let kind_area = egui::Rect::from_min_max(
            egui::pos2(rect.right() - 168.0, rect.top()),
            egui::pos2(rect.right() - 96.0, rect.bottom()),
        );
        painter.with_clip_rect(kind_area).text(
            egui::pos2(kind_area.left(), rect.center().y),
            Align2::LEFT_CENTER,
            kind,
            FontId::proportional(12.0),
            MUTED,
        );
    }
    painter.text(
        egui::pos2(rect.right() - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        size,
        FontId::monospace(12.0),
        MUTED,
    );
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(0.4_f32, LINE),
    );
    response.on_hover_text(&row.name)
}

pub(crate) fn display_bytes(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")];
    UNITS.iter().find(|(scale, _)| bytes >= *scale).map_or_else(
        || format!("{bytes} B"),
        |(scale, unit)| format!("{:.1} {unit}", bytes as f64 / *scale as f64),
    )
}
