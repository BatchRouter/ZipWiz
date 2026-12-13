use crate::icons::{Icon, paint};
use crate::jobs::Loaded;
use eframe::egui::{
    self, Color32, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, WidgetInfo, WidgetType,
    pos2, vec2,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;
use zipwiz_model::Entry;

const ROW_HEIGHT: f32 = 22.0;
const HEADER_HEIGHT: f32 = 24.0;
const LOCATION_HEIGHT: f32 = 23.0;
const CELL_PADDING: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Size,
    Kind,
    Modified,
}

struct Row {
    name: String,
    label: String,
    sort_name: String,
    kind: String,
    size: u64,
    directory: bool,
    modified: Option<i64>,
}

impl Row {
    fn new(name: String, label: String, size: u64, directory: bool, modified: Option<i64>) -> Self {
        let extension = extension(&label);
        let kind = if directory {
            "Folder".into()
        } else if extension.is_empty() {
            "File".into()
        } else {
            extension.to_uppercase()
        };
        Self {
            name,
            sort_name: label.to_lowercase(),
            label,
            kind,
            size,
            directory,
            modified,
        }
    }

    fn icon(&self) -> Icon {
        if self.directory {
            return Icon::Folder;
        }
        match self.kind.as_str() {
            "TXT" | "MD" | "RST" | "RTF" | "PDF" | "DOC" | "DOCX" => Icon::Text,
            "PNG" | "JPG" | "JPEG" | "WEBP" | "GIF" | "SVG" | "BMP" => Icon::Image,
            "MP3" | "WAV" | "FLAC" | "OGG" => Icon::Audio,
            "MOV" | "MP4" | "WEBM" | "AVI" | "MKV" => Icon::Video,
            "RS" | "PY" | "JS" | "TS" | "HTML" | "CSS" | "JSON" | "YAML" | "TOML" | "SH" => {
                Icon::Code
            }
            "CSV" | "TSV" | "XLS" | "XLSX" | "ODS" => Icon::Table,
            "ZWZ" | "ZIP" | "7Z" | "TAR" | "GZ" | "RAR" => Icon::Archive,
            _ => Icon::File,
        }
    }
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
    reset_scroll: bool,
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
            reset_scroll: true,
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
        self.reset_scroll = true;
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
        self.reset_scroll = true;
        self.rebuild();
    }

    fn set_sort(&mut self, sort: Sort) {
        if self.sort == sort {
            self.ascending = !self.ascending;
        } else {
            self.sort = sort;
            self.ascending = true;
        }
        self.reset_scroll = true;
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
            entries
                .entry(name.clone())
                .and_modify(|row: &mut Row| {
                    if !nested {
                        row.modified = entry.modified_unix_seconds;
                    }
                })
                .or_insert_with(|| {
                    Row::new(
                        name,
                        label.to_owned(),
                        if nested { 0 } else { entry.size },
                        nested || entry.is_dir,
                        if nested {
                            None
                        } else {
                            entry.modified_unix_seconds
                        },
                    )
                });
        }
        self.rows = entries.into_values().collect();
        let sort = self.sort;
        let ascending = self.ascending;
        self.rows.sort_by(|first, second| {
            let folders_first = second.directory.cmp(&first.directory);
            let known_first = if sort == Sort::Modified {
                second.modified.is_some().cmp(&first.modified.is_some())
            } else {
                Ordering::Equal
            };
            let comparison = match sort {
                Sort::Name => first.sort_name.cmp(&second.sort_name),
                Sort::Size => first.size.cmp(&second.size),
                Sort::Kind => first.kind.cmp(&second.kind),
                Sort::Modified => first.modified.cmp(&second.modified),
            };
            folders_first
                .then(known_first)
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

    fn show_breadcrumbs(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut navigate = None;
        ui.allocate_ui_with_layout(
            vec2(width, LOCATION_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                if self.folder.is_empty() {
                    let (_, rect) = ui.allocate_space(vec2(17.0, LOCATION_HEIGHT));
                    paint(
                        ui.painter(),
                        Rect::from_center_size(rect.center(), vec2(15.0, 15.0)),
                        Icon::Archive,
                        ui.visuals().weak_text_color(),
                        ui.visuals().selection.stroke.color,
                    );
                    ui.strong("Archive root");
                    return;
                }
                let (parent, leaf) = self
                    .folder
                    .rsplit_once('/')
                    .unwrap_or(("", self.folder.as_str()));
                let up = ui.add_sized([LOCATION_HEIGHT; 2], egui::Button::new(""));
                up.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Parent folder"));
                let tone = ui.style().interact(&up).fg_stroke.color;
                paint(
                    ui.painter(),
                    Rect::from_center_size(up.rect.center(), vec2(15.0, 15.0)),
                    Icon::Up,
                    tone,
                    ui.visuals().selection.stroke.color,
                );
                if up.on_hover_text("Parent folder").clicked() {
                    navigate = Some(parent.into());
                }
                if ui
                    .button("Root")
                    .on_hover_text("Go to archive root")
                    .clicked()
                {
                    navigate = Some(String::new());
                }
                ui.weak("/");
                if !parent.is_empty() {
                    ui.menu_button("…", |ui| {
                        for (index, _) in self.folder.match_indices('/') {
                            let prefix = &self.folder[..index];
                            if ui
                                .add(egui::Button::new(prefix).truncate())
                                .on_hover_text(prefix)
                                .clicked()
                            {
                                navigate = Some(prefix.to_owned());
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Choose an ancestor folder");
                    ui.weak("/");
                }
                ui.add(egui::Label::new(RichText::new(leaf).strong()).truncate())
                    .on_hover_text(&self.folder);
            },
        );
        if let Some(folder) = navigate {
            self.go(folder);
        }
    }

    fn show_filter(&mut self, ui: &mut egui::Ui) {
        let count = format!("{} shown", self.rows.len());
        let count_width = ui
            .painter()
            .layout_no_wrap(
                count,
                egui::TextStyle::Small.resolve(ui.style()),
                Color32::WHITE,
            )
            .size()
            .x;
        let width = (ui.available_width() - count_width - ui.spacing().item_spacing.x).max(0.0);
        let search = egui::TextEdit::singleline(&mut self.query)
            .hint_text("Filter by name")
            .font(egui::TextStyle::Small)
            .margin(egui::Margin::symmetric(7, 3))
            .desired_width(width);
        if ui.add_sized([width, LOCATION_HEIGHT], search).changed() {
            self.reset_scroll = true;
            self.rebuild();
        }
        ui.label(
            RichText::new(format!("{} shown", self.rows.len()))
                .small()
                .weak(),
        );
    }

    fn show_location(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().interact_size.y = LOCATION_HEIGHT;
        ui.spacing_mut().button_padding = vec2(6.0, 2.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        let width = ui.available_width();
        if width >= 405.0 {
            ui.horizontal(|ui| {
                let filter_width = (width * 0.31).clamp(172.0, 270.0);
                self.show_breadcrumbs(ui, width - filter_width - ui.spacing().item_spacing.x);
                self.show_filter(ui);
            });
        } else {
            self.show_breadcrumbs(ui, width);
            ui.horizontal(|ui| self.show_filter(ui));
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        ui.scope(|ui| self.show_location(ui));
        if !self.query.trim().is_empty() && !self.selected.is_empty() {
            let shown_selected = self
                .rows
                .iter()
                .filter(|row| self.selected.contains(&row.name))
                .count();
            let hidden_selected = self.selected.len() - shown_selected;
            if hidden_selected > 0 {
                ui.weak(format!(
                    "{hidden_selected} selected members are outside this filter."
                ));
            }
        }
        if !self.can_extract_view() {
            ui.weak("Select a member or clear the filter to extract all.");
        }
        if self.rows.is_empty() {
            ui.add_space(12.0);
            ui.label(if self.query.is_empty() {
                "This folder is empty."
            } else {
                "No members match this filter."
            });
            return None;
        }

        ui.add_space(2.0);
        ui.scope(|ui| self.show_table(ui)).inner
    }

    fn show_table(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let width = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(0.0);
        if let Some(sort) = draw_header(ui, width, self.sort, self.ascending) {
            self.set_sort(sort);
        }

        let mut choice = None;
        let mut activation = None;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("archive-members")
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_rows(ui, ROW_HEIGHT, self.rows.len(), |ui, row_range| {
            for index in row_range {
                let row = &self.rows[index];
                let selected = self.selected.contains(&row.name);
                let response = draw_row(ui, width, row, selected, index);
                let enter = response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                if response.double_clicked() || enter {
                    activation = Some(index);
                } else if response.clicked() {
                    response.request_focus();
                    choice = Some((index, ui.input(|input| input.modifiers)));
                } else if response.has_focus() {
                    choice = self.move_focus(ui, &response, index).or(choice);
                }
            }
        });
        if let Some((index, modifiers)) = choice {
            self.choose(index, modifiers);
        }
        let row = &self.rows[activation?];
        if row.directory {
            self.go(row.name.clone());
            None
        } else {
            Some(Action::Edit(row.name.clone()))
        }
    }

    fn move_focus(
        &self,
        ui: &egui::Ui,
        response: &egui::Response,
        index: usize,
    ) -> Option<(usize, egui::Modifiers)> {
        let (step, modifiers) = ui.input_mut(|input| {
            let modifiers = input.modifiers;
            let step = i32::from(input.consume_key(modifiers, Key::ArrowDown))
                - i32::from(input.consume_key(modifiers, Key::ArrowUp));
            (step, modifiers)
        });
        if step == 0 {
            return None;
        }
        // The table moves by row, including when the next row is outside the viewport.
        ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        let next = index.saturating_add_signed(step as isize);
        if next == index || next >= self.rows.len() {
            return None;
        }
        ui.memory_mut(|memory| memory.request_focus(row_id(ui, &self.rows[next].name)));
        ui.scroll_to_rect(
            response.rect.translate(vec2(0.0, step as f32 * ROW_HEIGHT)),
            None,
        );
        (!modifiers.command || modifiers.shift).then_some((next, modifiers))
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
    Row::new(
        entry.name.clone(),
        entry.name.clone(),
        entry.size,
        entry.is_dir,
        entry.modified_unix_seconds,
    )
}

fn extension(name: &str) -> &str {
    name.rsplit('/')
        .next()
        .and_then(|leaf| leaf.rsplit_once('.'))
        .filter(|(stem, _)| !stem.is_empty())
        .map_or("", |(_, extension)| extension)
}

fn row_id(ui: &egui::Ui, name: &str) -> egui::Id {
    ui.id().with(("archive-member", name))
}

struct Columns {
    name: Rect,
    kind: Rect,
    size: Rect,
    modified: Option<Rect>,
}

fn columns(rect: Rect) -> Columns {
    let width = rect.width();
    let modified =
        (width >= 570.0).then(|| rect.with_min_x(rect.right() - (width * 0.2).clamp(132.0, 176.0)));
    let size_right = modified.map_or(rect.right(), |cell| cell.left());
    let size_width = (width * 0.14).clamp(92.0, 108.0).min(width * 0.4);
    let kind_width = (width * 0.15).clamp(58.0, 120.0).min(width * 0.3);
    let size_left = size_right - size_width;
    let kind_left = size_left - kind_width;
    Columns {
        name: rect.with_max_x(kind_left),
        kind: rect.with_min_x(kind_left).with_max_x(size_left),
        size: rect.with_min_x(size_left).with_max_x(size_right),
        modified,
    }
}

fn draw_header(ui: &mut egui::Ui, width: f32, sort: Sort, ascending: bool) -> Option<Sort> {
    let (_, rect) = ui.allocate_space(vec2(width, HEADER_HEIGHT));
    let visuals = ui.visuals();
    let line = Stroke::new(1.0_f32, visuals.widgets.noninteractive.bg_stroke.color);
    let emphasis = visuals.text_color();
    let muted = visuals.weak_text_color();
    ui.painter()
        .rect_filled(rect, 3.0, visuals.widgets.noninteractive.bg_fill);
    ui.painter().hline(rect.x_range(), rect.bottom(), line);

    let mut changed = None;
    let cells = columns(rect);
    for (cell, field, title, hint) in [
        (Some(cells.name), Sort::Name, "Name", "Sort by name"),
        (Some(cells.kind), Sort::Kind, "Type", "Sort by type"),
        (Some(cells.size), Sort::Size, "Size", "Sort by size"),
        (
            cells.modified,
            Sort::Modified,
            "Modified",
            "Sort by modification time (UTC)",
        ),
    ] {
        let Some(cell) = cell else { continue };
        let active = field == sort;
        let right = field == Sort::Size;
        let response = ui.interact(
            cell,
            ui.id().with(("archive-column", title)),
            Sense::click(),
        );
        response.widget_info(|| {
            let label = if active {
                let order = if ascending { "ascending" } else { "descending" };
                format!("{hint}, {order}")
            } else {
                hint.to_owned()
            };
            WidgetInfo::selected(WidgetType::Button, true, active, label)
        });
        if response.hovered() {
            ui.painter()
                .rect_filled(cell.shrink(1.0), 3.0, visuals.widgets.hovered.weak_bg_fill);
        }
        if response.has_focus() {
            focus_outline(ui, cell);
        }
        let inner = cell.shrink2(vec2(CELL_PADDING, 0.0));
        let indicator_width = if active { 13.0 } else { 0.0 };
        let title_rect = if right {
            inner.with_min_x(inner.left() + indicator_width)
        } else {
            inner.with_max_x(inner.right() - indicator_width)
        };
        let title_width = paint_cell(
            ui,
            title_rect,
            title.to_owned(),
            FontId::proportional(13.0),
            if active { emphasis } else { muted },
            right,
        );
        if active && title_width > 0.0 {
            let x = if right {
                title_rect.right() - title_width - 8.0
            } else {
                title_rect.left() + title_width + 8.0
            };
            let center = pos2(x, inner.center().y);
            let rise = if ascending { -2.0 } else { 2.0 };
            ui.painter().with_clip_rect(inner).add(egui::Shape::line(
                vec![
                    center + vec2(-3.0, -rise),
                    center + vec2(0.0, rise),
                    center + vec2(3.0, -rise),
                ],
                Stroke::new(1.3_f32, visuals.selection.stroke.color),
            ));
        }
        if field != Sort::Name {
            ui.painter()
                .vline(cell.left(), cell.top() + 6.0..=cell.bottom() - 6.0, line);
        }
        if response.clicked() {
            changed = Some(field);
        }
        response.on_hover_text(hint);
    }
    changed
}

fn focus_outline(ui: &egui::Ui, rect: Rect) {
    ui.painter().rect_stroke(
        rect.shrink(1.0),
        3.0,
        Stroke::new(1.5_f32, ui.visuals().selection.stroke.color),
        StrokeKind::Inside,
    );
}

fn paint_cell(
    ui: &egui::Ui,
    rect: Rect,
    label: String,
    font: FontId,
    color: Color32,
    align_right: bool,
) -> f32 {
    if rect.width() <= 0.0 {
        return 0.0;
    }
    let mut layout = egui::text::LayoutJob::simple_singleline(label, font, color);
    layout.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(layout);
    let width = galley.size().x;
    let x = if align_right {
        rect.right() - width
    } else {
        rect.left()
    };
    let pos = pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(rect).galley(pos, galley, color);
    width
}

fn draw_row(
    ui: &mut egui::Ui,
    width: f32,
    row: &Row,
    selected: bool,
    index: usize,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(vec2(width, ROW_HEIGHT));
    let response = ui.interact(rect, row_id(ui, &row.name), Sense::click());
    let modified = row
        .modified
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            true,
            selected,
            format!(
                "{}. {}. {}",
                row.label,
                row.kind,
                modified_description(modified)
            ),
        )
    });
    let visuals = ui.visuals();
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 3.0, visuals.selection.bg_fill);
        painter.vline(
            rect.left() + 2.0,
            rect.top() + 4.0..=rect.bottom() - 4.0,
            Stroke::new(2.0_f32, visuals.selection.stroke.color),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
    } else if index.is_multiple_of(2) {
        painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
    }
    if response.has_focus() {
        focus_outline(ui, rect);
    }
    let Columns {
        name,
        kind,
        size,
        modified: date_cell,
    } = columns(rect);
    let icon_color = if visuals.dark_mode {
        Color32::from_rgb(164, 216, 209)
    } else {
        Color32::from_rgb(34, 104, 94)
    };
    let folder_color = if visuals.dark_mode {
        Color32::from_rgb(227, 188, 115)
    } else {
        Color32::from_rgb(145, 92, 26)
    };
    if name.width() > 24.0 {
        paint(
            painter,
            Rect::from_center_size(pos2(name.left() + 15.0, name.center().y), vec2(15.0, 15.0)),
            row.icon(),
            if row.directory {
                folder_color
            } else {
                icon_color
            },
            visuals.selection.stroke.color,
        );
    }
    paint_cell(
        ui,
        name.with_min_x(name.left() + 28.0)
            .with_max_x(name.right() - 8.0),
        row.label.clone(),
        FontId::proportional(12.5),
        visuals.text_color(),
        false,
    );
    paint_cell(
        ui,
        kind.shrink2(vec2(CELL_PADDING, 0.0)),
        row.kind.clone(),
        FontId::proportional(12.0),
        visuals.weak_text_color(),
        false,
    );
    paint_cell(
        ui,
        size.shrink2(vec2(CELL_PADDING, 0.0)),
        if row.directory {
            "—".into()
        } else {
            display_bytes(row.size)
        },
        FontId::monospace(12.0),
        visuals.weak_text_color(),
        true,
    );
    if let Some(date_cell) = date_cell {
        paint_cell(
            ui,
            date_cell.shrink2(vec2(CELL_PADDING, 0.0)),
            modified.map_or_else(|| "—".into(), display_timestamp),
            FontId::monospace(11.5),
            visuals.weak_text_color(),
            false,
        );
    }
    response.on_hover_ui(|ui| {
        ui.add(egui::Label::new(&row.name).wrap());
        if !row.directory {
            ui.weak(format!("{} bytes", row.size));
        }
        ui.weak(modified_description(modified));
    })
}

fn display_timestamp(time: OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
    )
}

fn modified_description(time: Option<OffsetDateTime>) -> String {
    time.map_or_else(
        || "Modification time unavailable".into(),
        |time| {
            format!(
                "Modified {}:{:02} UTC",
                display_timestamp(time),
                time.second()
            )
        },
    )
}

pub(crate) fn display_bytes(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")];
    UNITS.iter().find(|(scale, _)| bytes >= *scale).map_or_else(
        || format!("{bytes} B"),
        |(scale, unit)| format!("{:.1} {unit}", bytes as f64 / *scale as f64),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{self, Job, Output};
    use std::{fs, time::Duration};
    use zipwiz_model::Options;

    fn label(output: &egui::FullOutput, text: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(shape) if shape.galley.text() == text => {
                    Some(shape.pos + shape.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no visible label {text:?}"))
    }

    fn key(key: Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn click(pos: egui::Pos2, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        [
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            },
        ]
        .into()
    }

    #[test]
    fn sorts_and_navigates_the_archive_table_at_both_widths() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("assets");
        fs::create_dir(&folder)?;
        fs::write(folder.join("détail.txt"), b"file in folder")?;
        let mut sources = vec![folder];
        let alpha = vec![b'a'; 128_000];
        for (name, data, modified) in [
            ("alpha.csv", alpha.as_slice(), 4000),
            ("notes.json", b"bb".as_slice(), 2000),
            ("zeta.txt", b"c".as_slice(), 3000),
        ] {
            let path = temp.path().join(name);
            fs::write(&path, data)?;
            fs::OpenOptions::new()
                .write(true)
                .open(&path)?
                .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(modified))?;
            sources.push(path);
        }
        let archive = temp.path().join("fixture.zwz");
        let options = Options::default();
        zipwiz_engine::create(&archive, &sources, &options)?;
        let ctx = egui::Context::default();
        let Output::Archive(loaded, _) = jobs::start(Job::Open(archive, options), ctx.clone())?
            .0
            .recv()??
        else {
            panic!("expected an opened archive");
        };
        let mut browser = Browser::new(loaded);
        let render = |browser: &mut Browser, width, time, modifiers, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 420.0))),
                    time: Some(time),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ui| {
                    browser.show(ui);
                },
            )
        };
        let none = egui::Modifiers::NONE;
        let wide = render(&mut browser, 800.0, 0.0, none, vec![]);
        render(
            &mut browser,
            800.0,
            1.0,
            none,
            click(label(&wide, "Size"), none),
        );
        assert_eq!(browser.rows[1].name, "zeta.txt");
        let wide = render(&mut browser, 800.0, 1.5, none, vec![]);
        let wide = render(
            &mut browser,
            800.0,
            2.0,
            none,
            click(label(&wide, "Size"), none),
        );
        assert_eq!(browser.rows[1].name, "alpha.csv");
        render(
            &mut browser,
            800.0,
            2.5,
            none,
            click(label(&wide, "Modified"), none),
        );
        assert_eq!(browser.rows[1].name, "notes.json");

        let narrow = render(&mut browser, 320.0, 3.0, none, vec![]);
        render(
            &mut browser,
            320.0,
            4.0,
            none,
            click(label(&narrow, "Type"), none),
        );
        assert_eq!(browser.rows[1].name, "alpha.csv");
        let narrow = render(&mut browser, 320.0, 4.5, none, vec![]);
        label(&narrow, "Type");
        label(&narrow, "125.0 KiB");
        render(
            &mut browser,
            320.0,
            5.0,
            none,
            click(label(&narrow, "alpha.csv"), none),
        );
        render(&mut browser, 320.0, 5.5, none, vec![]);
        render(
            &mut browser,
            320.0,
            6.0,
            none,
            vec![key(Key::ArrowDown, none)],
        );
        assert_eq!(browser.selection(), ["notes.json"]);
        for (time, arrow, expected) in [
            (6.1, Key::ArrowUp, "alpha.csv"),
            (6.2, Key::ArrowDown, "notes.json"),
        ] {
            render(&mut browser, 320.0, time, none, vec![key(arrow, none)]);
            assert_eq!(browser.selection(), [expected]);
        }
        let shift = egui::Modifiers::SHIFT;
        render(
            &mut browser,
            320.0,
            7.0,
            shift,
            click(label(&narrow, "zeta.txt"), shift),
        );
        assert_eq!(browser.selection(), ["notes.json", "zeta.txt"]);

        let snapshot = render(&mut browser, 320.0, 8.0, none, vec![]);
        let location = label(&snapshot, "assets");
        render(&mut browser, 320.0, 9.0, none, click(location, none));
        render(&mut browser, 320.0, 9.1, none, click(location, none));
        assert_eq!(browser.folder, "assets");
        assert!(browser.selection().is_empty());
        // The folder contents are rebuilt after processing the double click.
        let nested = render(&mut browser, 320.0, 9.2, none, vec![]);
        label(&nested, "détail.txt");

        render(
            &mut browser,
            320.0,
            10.0,
            none,
            click(label(&nested, "Filter by name"), none),
        );
        render(
            &mut browser,
            320.0,
            11.0,
            none,
            vec![egui::Event::Text("ZEta".into())],
        );
        assert_eq!(browser.rows.len(), 1);
        assert_eq!(browser.rows[0].name, "zeta.txt");
        Ok(())
    }
}
