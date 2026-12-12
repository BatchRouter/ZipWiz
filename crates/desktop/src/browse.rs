use crate::icons::{Icon, paint};
use crate::jobs::Loaded;
use eframe::egui::{
    self, Color32, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, WidgetInfo, WidgetType,
    pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet};
use zipwiz_model::Entry;

const ROW_HEIGHT: f32 = 24.0;
const HEADER_HEIGHT: f32 = 29.0;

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
    sort_name: String,
    kind: String,
    size: u64,
    directory: bool,
}

impl Row {
    fn new(name: String, label: String, size: u64, directory: bool) -> Self {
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
            entries.entry(name.clone()).or_insert_with(|| {
                Row::new(
                    name,
                    label.to_owned(),
                    if nested { 0 } else { entry.size },
                    nested || entry.is_dir,
                )
            });
        }
        self.rows = entries.into_values().collect();
        let sort = self.sort;
        let ascending = self.ascending;
        self.rows.sort_by(|first, second| {
            let folders_first = second.directory.cmp(&first.directory);
            let comparison = match sort {
                Sort::Name => first.sort_name.cmp(&second.sort_name),
                Sort::Size => first.size.cmp(&second.size),
                Sort::Kind => first.kind.cmp(&second.kind),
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

    fn show_breadcrumbs(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut navigate = None;
        ui.allocate_ui_with_layout(
            vec2(width, 27.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(width);
                if self.folder.is_empty() {
                    ui.strong("Archive root");
                    return;
                }
                let (parent, leaf) = self
                    .folder
                    .rsplit_once('/')
                    .unwrap_or(("", self.folder.as_str()));
                let up = ui.add_sized([25.0, 25.0], egui::Button::new(""));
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
        let search = wiz_ui::text_edit(ui, &mut self.query)
            .hint_text("Filter by name")
            .desired_width(width);
        if ui.add_sized([width, 25.0], search).changed() {
            self.reset_scroll = true;
            self.rebuild();
        }
        ui.label(
            RichText::new(format!("{} shown", self.rows.len()))
                .small()
                .weak(),
        );
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let width = ui.available_width();
        if width >= 480.0 {
            ui.horizontal(|ui| {
                let filter_width = (width * 0.38).clamp(184.0, 310.0);
                self.show_breadcrumbs(ui, width - filter_width - ui.spacing().item_spacing.x);
                self.show_filter(ui);
            });
        } else {
            self.show_breadcrumbs(ui, width);
            ui.horizontal(|ui| self.show_filter(ui));
        }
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

        ui.add_space(6.0);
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
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        let (step, modifiers) = ui.input_mut(|input| {
            let modifiers = input.modifiers;
            let step = i32::from(input.consume_key(modifiers, Key::ArrowDown))
                - i32::from(input.consume_key(modifiers, Key::ArrowUp));
            (step, modifiers)
        });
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

fn columns(rect: Rect) -> [Rect; 3] {
    let width = rect.width();
    let kind_width = (width * 0.18).clamp(54.0, 130.0).min(width * 0.3);
    let size_width = (width * 0.15).clamp(76.0, 120.0).min(width * 0.4);
    let size_left = rect.right() - size_width;
    let kind_left = size_left - kind_width;
    [
        rect.with_max_x(kind_left),
        rect.with_min_x(kind_left).with_max_x(size_left),
        rect.with_min_x(size_left),
    ]
}

fn draw_header(ui: &mut egui::Ui, width: f32, sort: Sort, ascending: bool) -> Option<Sort> {
    let (_, rect) = ui.allocate_space(vec2(width, HEADER_HEIGHT));
    let visuals = ui.visuals();
    let line = Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
    let emphasis = visuals.text_color();
    let muted = visuals.weak_text_color();
    ui.painter()
        .rect_filled(rect, 3.0, visuals.widgets.noninteractive.bg_fill);
    ui.painter().hline(rect.x_range(), rect.bottom(), line);

    let mut changed = None;
    for (column, field, title) in [
        (0, Sort::Name, "Name"),
        (1, Sort::Kind, "Type"),
        (2, Sort::Size, "Size"),
    ] {
        let cell = columns(rect)[column];
        let active = field == sort;
        let right = field == Sort::Size;
        let response = ui.interact(
            cell,
            ui.id().with(("archive-column", title)),
            Sense::click(),
        );
        let direction = if ascending { "↑" } else { "↓" };
        let caption = if !active {
            title.to_owned()
        } else if right {
            format!("{direction}  {title}")
        } else {
            format!("{title}  {direction}")
        };
        response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, &caption));
        if response.hovered() {
            ui.painter()
                .rect_filled(cell.shrink(1.0), 3.0, visuals.widgets.hovered.weak_bg_fill);
        }
        if response.has_focus() {
            focus_outline(ui, cell);
        }
        paint_cell(
            ui,
            cell.shrink2(vec2(10.0, 0.0)),
            caption,
            FontId::proportional(13.0),
            if active { emphasis } else { muted },
            right,
        );
        if column > 0 {
            ui.painter()
                .vline(cell.left(), cell.top() + 6.0..=cell.bottom() - 6.0, line);
        }
        if response.clicked() {
            changed = Some(field);
        }
        response.on_hover_text(format!("Sort by {}", title.to_lowercase()));
    }
    changed
}

fn focus_outline(ui: &egui::Ui, rect: Rect) {
    ui.painter().rect_stroke(
        rect.shrink(1.0),
        3.0,
        Stroke::new(1.5, ui.visuals().selection.stroke.color),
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
) {
    if rect.width() <= 0.0 {
        return;
    }
    let mut layout = egui::text::LayoutJob::simple_singleline(label, font, color);
    layout.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.painter().layout_job(layout);
    let x = if align_right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    let pos = pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(rect).galley(pos, galley, color);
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
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &row.label)
    });
    let visuals = ui.visuals();
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 3.0, visuals.selection.bg_fill);
        painter.vline(
            rect.left() + 2.0,
            rect.top() + 4.0..=rect.bottom() - 4.0,
            Stroke::new(2.0, visuals.selection.stroke.color),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
    } else if index.is_multiple_of(2) {
        painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
    }
    if response.has_focus() {
        focus_outline(ui, rect);
    }
    let [name, kind, size] = columns(rect);
    let icon_color = if visuals.dark_mode {
        Color32::from_rgb(161, 174, 237)
    } else {
        Color32::from_rgb(76, 80, 146)
    };
    let folder_color = if visuals.dark_mode {
        Color32::from_rgb(227, 188, 115)
    } else {
        Color32::from_rgb(145, 92, 26)
    };
    if name.width() > 25.0 {
        paint(
            painter,
            Rect::from_center_size(pos2(name.left() + 17.0, name.center().y), vec2(16.0, 16.0)),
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
        name.with_min_x(name.left() + 33.0)
            .with_max_x(name.right() - 8.0),
        row.label.clone(),
        FontId::proportional(13.0),
        visuals.text_color(),
        false,
    );
    paint_cell(
        ui,
        kind.shrink2(vec2(10.0, 0.0)),
        row.kind.clone(),
        FontId::proportional(12.0),
        visuals.weak_text_color(),
        false,
    );
    paint_cell(
        ui,
        size.shrink2(vec2(10.0, 0.0)),
        if row.directory {
            "—".into()
        } else {
            display_bytes(row.size)
        },
        FontId::monospace(12.0),
        visuals.weak_text_color(),
        true,
    );
    response.on_hover_ui(|ui| {
        ui.add(egui::Label::new(&row.name).wrap());
    })
}

pub(crate) fn display_bytes(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")];
    UNITS.iter().find(|(scale, _)| bytes >= *scale).map_or_else(
        || format!("{bytes} B"),
        |(scale, unit)| format!("{:.1} {unit}", bytes as f64 / *scale as f64),
    )
}
