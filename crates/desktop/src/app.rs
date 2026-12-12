use crate::Launch;
use crate::browse::{self, Browser, display_bytes};
use crate::forms::{
    self, ChangeForm, CreateForm, Dialog, DropForm, EditForm, ExtractForm, FormAction, OpenForm,
    RecoveryForm, RecoveryMode, RenameForm,
};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Output};
use anyhow::Result;
use eframe::egui::{self, Color32, Frame, Key, Margin, RichText, Stroke, Ui, vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;
use zipwiz_model::{Capability, Options};

pub(crate) const INK: Color32 = Color32::from_rgb(15, 20, 33);
pub(crate) const PANEL: Color32 = Color32::from_rgb(21, 28, 46);
pub(crate) const SURFACE: Color32 = Color32::from_rgb(28, 37, 58);
pub(crate) const LINE: Color32 = Color32::from_rgb(46, 60, 85);
pub(crate) const TEXT: Color32 = Color32::from_rgb(238, 242, 255);
pub(crate) const MUTED: Color32 = Color32::from_rgb(166, 181, 208);
pub(crate) const MINT: Color32 = Color32::from_rgb(125, 232, 199);
pub(crate) const VIOLET: Color32 = Color32::from_rgb(197, 182, 255);
pub(crate) const OCHRE: Color32 = Color32::from_rgb(240, 197, 125);
pub(crate) const ERROR: Color32 = Color32::from_rgb(255, 164, 169);

fn configure(ctx: &egui::Context) {
    wiz_ui::configure(ctx);
    ctx.global_style_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.panel_fill = INK;
        visuals.window_fill = PANEL;
        visuals.window_stroke = Stroke::new(1.0_f32, LINE);
        visuals.extreme_bg_color = INK;
        visuals.faint_bg_color = SURFACE;
        visuals.override_text_color = None;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        visuals.selection.bg_fill = Color32::from_rgb(31, 63, 72);
        visuals.selection.stroke = Stroke::new(1.0_f32, MINT);
        visuals.hyperlink_color = VIOLET;
        visuals.warn_fg_color = OCHRE;
        visuals.error_fg_color = ERROR;
        for (widget, fill, border) in [
            (&mut visuals.widgets.inactive, SURFACE, LINE),
            (
                &mut visuals.widgets.hovered,
                Color32::from_rgb(39, 51, 79),
                VIOLET,
            ),
            (
                &mut visuals.widgets.active,
                Color32::from_rgb(35, 64, 76),
                MINT,
            ),
            (&mut visuals.widgets.open, SURFACE, VIOLET),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0_f32, border);
            widget.fg_stroke = Stroke::new(1.0_f32, TEXT);
            widget.corner_radius = egui::CornerRadius::same(6);
        }
        style.spacing.item_spacing = vec2(7.0, 5.0);
        style.spacing.button_padding = vec2(9.0, 4.0);
        style.spacing.interact_size.y = 28.0;
    });
}

pub(crate) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    label: RichText,
    tint: Color32,
    enabled: bool,
    primary: bool,
) -> egui::Response {
    const SLOT: &str = "zipwiz-command-icon";
    let content = (
        egui::Atom::custom(egui::Id::new(SLOT), vec2(16.0, 16.0)),
        label,
    );
    let button = egui::Button::new(content).gap(6.0).truncate();
    let button = if primary && enabled {
        button
            .fill(Color32::from_rgb(32, 63, 66))
            .stroke(Stroke::new(1.0_f32, MINT.gamma_multiply(0.65)))
    } else {
        button
    };
    ui.add_enabled_ui(enabled, |ui| {
        let layout = button.atom_ui(ui);
        for (_, rect) in layout.custom_rects() {
            let color = ui.painter().opacity() * if ui.is_enabled() { 1.0 } else { 0.62 };
            icons::paint(
                ui.painter(),
                rect,
                icon,
                tint.gamma_multiply(color),
                tint.gamma_multiply(color),
            );
        }
        layout.response
    })
    .inner
}

fn mark(ui: &mut Ui, icon: Icon, size: f32, foreground: Color32, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    icons::paint(ui.painter(), rect, icon, foreground, accent);
}

fn nav_label(text: &'static str) -> RichText {
    RichText::new(text).small().color(MUTED).strong()
}

fn section_card(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Contents,
    Recovery,
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Create,
    Extract,
    Test,
    Add,
    Delete,
    Rename,
    Edit,
    Password,
}

enum Notice {
    Info(String),
    Error(String),
}

struct Busy {
    label: &'static str,
    estimate: bool,
    opening: bool,
    reply: Receiver<Result<Output>>,
}

pub(crate) struct Desktop {
    browser: Option<Browser>,
    page: Page,
    dialog: Option<Dialog>,
    busy: Option<Busy>,
    notice: Option<Notice>,
    pending_archive: Option<PathBuf>,
    recent: VecDeque<PathBuf>,
    capabilities: Vec<Capability>,
}

impl Desktop {
    pub(crate) fn new(ctx: &egui::Context, launch: Launch) -> Self {
        configure(ctx);
        let mut desktop = Self {
            browser: None,
            page: Page::Contents,
            dialog: None,
            busy: None,
            notice: None,
            pending_archive: None,
            recent: VecDeque::new(),
            capabilities: zipwiz_engine::capabilities(),
        };
        match launch {
            Launch::Open(path) => desktop.open(path, ctx),
            Launch::Compress(paths) => {
                desktop.dialog = Some(Dialog::Create(CreateForm::new(paths)))
            }
            Launch::Extract(paths) => {
                desktop.dialog = Some(Dialog::Extract(ExtractForm::new(
                    paths,
                    vec![],
                    String::new(),
                )))
            }
            _ => {}
        }
        desktop
    }

    fn start(&mut self, job: Job, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let label = job.label();
        let estimate = matches!(&job, Job::Estimate(..));
        let opening = matches!(&job, Job::Open(..));
        self.notice = None;
        match jobs::start(job, ctx.clone()) {
            Ok(reply) => {
                self.busy = Some(Busy {
                    label,
                    estimate,
                    opening,
                    reply,
                })
            }
            Err(error) => self.notice = Some(Notice::Error(error.to_string())),
        }
    }

    fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.pending_archive = Some(path.clone());
        self.start(Job::Open(path, Options::default()), ctx);
    }

    fn remember(&mut self, path: &Path) {
        self.recent.retain(|entry| entry != path);
        self.recent.push_front(path.to_owned());
        self.recent.truncate(6);
    }

    fn update_task(&mut self, ctx: &egui::Context) {
        let Some(busy) = &self.busy else {
            return;
        };
        let estimate = busy.estimate;
        let opening = busy.opening;
        let result = match busy.reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("The archive worker exited early."))
            }
        };
        self.busy = None;
        match result {
            Ok(Output::Dropped(path, true)) => self.open(path, ctx),
            Ok(Output::Dropped(path, false)) => self.prepare_dropped(vec![path]),
            Ok(Output::Archive(loaded, message)) => {
                self.remember(&loaded.archive);
                if let Some(browser) = &mut self.browser
                    && browser.loaded.archive == loaded.archive
                {
                    browser.refresh(loaded);
                } else {
                    self.browser = Some(Browser::new(loaded));
                }
                self.page = Page::Contents;
                self.pending_archive = None;
                if matches!(self.dialog, Some(Dialog::Edit(_) | Dialog::Rename(_))) {
                    self.dialog = None;
                }
                self.notice = Some(Notice::Info(message));
            }
            Ok(Output::Estimate(estimate)) => {
                if let Some(Dialog::Create(form)) = &mut self.dialog {
                    form.estimate = Some(estimate);
                }
            }
            Ok(Output::WorkingCopy(working)) => {
                if let Some(Dialog::Edit(form)) = &mut self.dialog {
                    form.working = Some(working);
                }
                self.notice = Some(Notice::Info("Working copy ready".into()));
            }
            Ok(Output::Message(message)) => self.notice = Some(Notice::Info(message)),
            Err(error) if estimate => {
                if let Some(Dialog::Create(form)) = &mut self.dialog {
                    form.estimate_error = Some(format!("Estimate unavailable. {error:#}"));
                }
            }
            Err(error) => {
                let message = format!("{error:#}");
                if opening && let Some(path) = self.pending_archive.clone() {
                    let failure = error
                        .chain()
                        .skip(1)
                        .map(|cause| cause.to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_ascii_lowercase();
                    if ["password", "passphrase", "encrypted"]
                        .iter()
                        .any(|term| failure.contains(term))
                    {
                        self.dialog = Some(Dialog::Open(OpenForm::new(Some(path))));
                    }
                }
                self.notice = Some(Notice::Error(message));
            }
        }
    }

    fn handle(&mut self, action: Action, ctx: &egui::Context) {
        if self.busy.is_some() || self.dialog.is_some() {
            return;
        }
        match action {
            Action::Open => {
                if let Some(path) = forms::pick_archive() {
                    self.open(path, ctx);
                }
            }
            Action::Create => self.dialog = Some(Dialog::Create(CreateForm::new(vec![]))),
            Action::Password => {
                let archive = self.pending_archive.clone().or_else(|| {
                    self.browser
                        .as_ref()
                        .map(|browser| browser.loaded.archive.clone())
                });
                self.dialog = Some(Dialog::Open(OpenForm::new(archive)));
            }
            _ => {
                let Some(browser) = &self.browser else {
                    return;
                };
                let archive = browser.loaded.archive.clone();
                let options = browser.loaded.options.clone();
                let writable = browser.loaded.edit_blocked.is_none();
                match action {
                    Action::Extract if browser.can_extract_view() => {
                        self.dialog = Some(Dialog::Extract(ExtractForm::new(
                            vec![archive],
                            browser.selection(),
                            options.password.unwrap_or_default(),
                        )))
                    }
                    Action::Test => self.start(Job::Test(archive, options), ctx),
                    Action::Add | Action::Delete if writable => {
                        let remove = if matches!(action, Action::Delete) {
                            browser.selection()
                        } else {
                            vec![]
                        };
                        if matches!(action, Action::Add) || !remove.is_empty() {
                            self.dialog = Some(Dialog::Change(ChangeForm {
                                archive,
                                options,
                                add: vec![],
                                remove,
                                stamp: browser.loaded.stamp,
                            }));
                        }
                    }
                    Action::Rename if writable => {
                        if let Some(from) = browser.single_member() {
                            self.dialog = Some(Dialog::Rename(RenameForm::new(
                                archive,
                                from,
                                options,
                                browser.loaded.stamp,
                            )));
                        }
                    }
                    Action::Edit if writable => {
                        if let Some(member) = browser.single_file() {
                            self.edit(member);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn edit(&mut self, member: String) {
        if let Some(browser) = &self.browser
            && browser.loaded.edit_blocked.is_none()
        {
            self.dialog = Some(Dialog::Edit(EditForm::new(
                browser.loaded.archive.clone(),
                member,
                browser.loaded.options.clone(),
                browser.loaded.stamp,
            )));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, narrow: bool) -> Option<Action> {
        let mut selected = None;
        let available = self.dialog.is_none() && self.busy.is_none();
        let browser = self.browser.as_ref();
        let selection = browser.map_or(0, Browser::selection_count);
        let writable = browser.is_some_and(|browser| browser.loaded.edit_blocked.is_none());
        let can_edit = writable && browser.and_then(Browser::single_file).is_some();
        let can_extract = browser.is_some_and(Browser::can_extract_view);
        let extract_hint = if selection == 0 {
            "Extract all files to a new folder • Ctrl/⌘ E"
        } else {
            "Extract selected members to a new folder • Ctrl/⌘ E"
        };
        ui.horizontal_wrapped(|ui| {
            let commands = [
                (
                    "Create",
                    Icon::Create,
                    MINT,
                    Action::Create,
                    true,
                    "New archive • Ctrl/⌘ N",
                ),
                (
                    "Open",
                    Icon::Open,
                    VIOLET,
                    Action::Open,
                    true,
                    "Open an archive • Ctrl/⌘ O",
                ),
                (
                    "Extract",
                    Icon::Extract,
                    MINT,
                    Action::Extract,
                    can_extract,
                    extract_hint,
                ),
                (
                    "Add",
                    Icon::Add,
                    VIOLET,
                    Action::Add,
                    writable,
                    "Add files to the open archive",
                ),
                (
                    "Test",
                    Icon::Test,
                    OCHRE,
                    Action::Test,
                    browser.is_some(),
                    "Verify archive integrity • Ctrl/⌘ T",
                ),
            ];
            for (label, icon, tint, action, enabled, hint) in commands {
                let primary = matches!(action, Action::Create);
                if icon_button(
                    ui,
                    icon,
                    RichText::new(label).strong(),
                    tint,
                    available && enabled,
                    primary,
                )
                .on_hover_text(hint)
                .clicked()
                {
                    selected = Some(action);
                }
            }
            let menu = icon_button(
                ui,
                Icon::ChevronDown,
                RichText::new("Manage"),
                VIOLET,
                available,
                false,
            )
            .on_hover_text("Rename, edit, delete or open with a password");
            egui::Popup::menu(&menu).show(|ui| {
                ui.set_min_width(182.0);
                ui.label(nav_label("Selected members"));
                let actions = [
                    (
                        "Rename…",
                        Icon::Rename,
                        VIOLET,
                        Action::Rename,
                        writable && selection == 1,
                    ),
                    ("Edit…", Icon::Edit, VIOLET, Action::Edit, can_edit),
                    (
                        "Delete…",
                        Icon::Delete,
                        ERROR,
                        Action::Delete,
                        writable && selection != 0,
                    ),
                ];
                for (title, icon, tint, action, enabled) in actions {
                    if icon_button(ui, icon, RichText::new(title), tint, enabled, false).clicked() {
                        selected = Some(action);
                        ui.close();
                    }
                }
                ui.separator();
                if icon_button(
                    ui,
                    Icon::Lock,
                    RichText::new("Password…"),
                    OCHRE,
                    available,
                    false,
                )
                .clicked()
                {
                    selected = Some(Action::Password);
                    ui.close();
                }
            });
            if !narrow
                && icon_button(
                    ui,
                    Icon::Lock,
                    RichText::new("Password"),
                    OCHRE,
                    available,
                    false,
                )
                .on_hover_text("Open a protected archive with a password")
                .clicked()
            {
                selected = Some(Action::Password);
            }
        });
        selected
    }

    fn navigation(&mut self, ui: &mut Ui, ctx: &egui::Context, narrow: bool) {
        let enabled = self.dialog.is_none() && self.busy.is_none();
        let mut open_recent = None;
        ui.add_enabled_ui(enabled, |ui| {
            if narrow {
                ui.horizontal_wrapped(|ui| self.pages(ui));
            } else {
                ui.label(nav_label("Workspace"));
                ui.add_space(3.0);
                self.pages(ui);
                if !self.recent.is_empty() {
                    ui.add_space(15.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(nav_label("Recent archives"));
                }
                for path in &self.recent {
                    let name = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    if icon_button(
                        ui,
                        Icon::Archive,
                        RichText::new(name.as_ref()).small(),
                        MUTED,
                        true,
                        false,
                    )
                    .on_hover_text(path.display().to_string())
                    .clicked()
                    {
                        open_recent = Some(path.clone());
                    }
                }
            }
        });
        if let Some(path) = open_recent {
            self.open(path, ctx);
        }
    }

    fn pages(&mut self, ui: &mut Ui) {
        for (page, icon, title, tint) in [
            (Page::Contents, Icon::Archive, "Archive browser", VIOLET),
            (Page::Recovery, Icon::Recovery, "Volumes & recovery", OCHRE),
        ] {
            let label = if self.page == page {
                RichText::new(title).color(tint).strong()
            } else {
                RichText::new(title)
            };
            if icon_button(ui, icon, label, tint, true, self.page == page).clicked() {
                self.page = page;
            }
        }
    }

    fn contents(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if let Some(browser) = &mut self.browser {
            let name = browser
                .loaded
                .archive
                .file_name()
                .unwrap_or(browser.loaded.archive.as_os_str())
                .to_string_lossy();
            ui.horizontal(|ui| {
                mark(ui, Icon::Archive, 24.0, VIOLET, MINT);
                ui.add(
                    egui::Label::new(RichText::new(name.as_ref()).size(24.0).strong()).truncate(),
                )
                .on_hover_text(browser.loaded.archive.display().to_string());
            });
            let (files, bytes) = browser.totals();
            let selection = browser.selection_count();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{files} files  ·  {} unpacked",
                        display_bytes(bytes)
                    ))
                    .small()
                    .color(MUTED),
                );
                if selection > 0 {
                    ui.label(
                        RichText::new(format!("{selection} selected"))
                            .small()
                            .color(MINT),
                    );
                }
                if let Some(reason) = browser.loaded.edit_blocked.as_deref() {
                    ui.label(RichText::new("Read only").small().color(OCHRE))
                        .on_hover_text(reason);
                }
                if browser.loaded.options.password.is_some() {
                    mark(ui, Icon::Lock, 13.0, OCHRE, OCHRE);
                    ui.label(RichText::new("Password supplied").small().color(OCHRE));
                }
            });
            ui.add_space(5.0);
            let result = ui
                .add_enabled_ui(self.dialog.is_none() && self.busy.is_none(), |ui| {
                    browser.show(ui)
                })
                .inner;
            if let Some(browse::Action::Edit(member)) = result {
                self.edit(member);
            }
            return;
        }

        let hovered = self.busy.is_none() && ctx.input(|input| !input.raw.hovered_files.is_empty());
        let enabled = self.busy.is_none() && self.dialog.is_none();
        ui.add_space(5.0);
        let frame = section_card(SURFACE);
        let frame = if hovered {
            frame.stroke(Stroke::new(1.0_f32, MINT))
        } else {
            frame
        };
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                mark(ui, Icon::Archive, 31.0, VIOLET, MINT);
                ui.vertical(|ui| {
                    ui.heading(RichText::new("Drop files or folders here").size(21.0).strong());
                    ui.label(RichText::new("Drop one archive to open it. Drop source files or folders to create an archive.").color(MUTED));
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if icon_button(ui, Icon::Open, RichText::new("Open archive…"), VIOLET, enabled, false).clicked() {
                    self.handle(Action::Open, ctx);
                }
                if icon_button(ui, Icon::Create, RichText::new("Create archive…").strong(), MINT, enabled, true).clicked() {
                    self.handle(Action::Create, ctx);
                }
            });
        });
    }

    fn recovery(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            mark(ui, Icon::Recovery, 24.0, OCHRE, VIOLET);
            ui.heading(RichText::new("Volumes & recovery").size(23.0).strong());
        });
        ui.add_space(5.0);
        let mut action = None;
        let enabled = self.dialog.is_none() && self.busy.is_none();
        let tools = [
            (
                RecoveryMode::Split,
                Icon::Archive,
                "Split into volumes",
                "Write sized parts with optional parity.",
            ),
            (
                RecoveryMode::Join,
                Icon::Add,
                "Join volumes",
                "Verify and reassemble a volume set.",
            ),
            (
                RecoveryMode::Protect,
                Icon::Lock,
                "Make recovery data",
                "Save a repair sidecar for one archive.",
            ),
            (
                RecoveryMode::Repair,
                Icon::Recovery,
                "Repair archive",
                "Use a sidecar to write a repaired copy.",
            ),
        ];
        let mut group = |ui: &mut Ui, offset| {
            for &(mode, icon, title, description) in &tools[offset..offset + 2] {
                section_card(SURFACE).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if icon_button(
                        ui,
                        icon,
                        RichText::new(title).strong(),
                        OCHRE,
                        enabled,
                        false,
                    )
                    .clicked()
                    {
                        action = Some(mode);
                    }
                    ui.label(RichText::new(description).small().color(MUTED));
                });
            }
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            if ui.available_width() >= 520.0 {
                ui.columns(2, |columns| {
                    group(&mut columns[0], 0);
                    group(&mut columns[1], 2);
                });
            } else {
                group(ui, 0);
                group(ui, 2);
            }
        });
        if let Some(mode) = action {
            let archive = if mode == RecoveryMode::Join {
                None
            } else {
                self.browser
                    .as_ref()
                    .map(|browser| browser.loaded.archive.clone())
            };
            self.dialog = Some(Dialog::Recovery(RecoveryForm::new(mode, archive)));
        }
    }

    fn footer(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some(busy) = &self.busy {
                ui.spinner();
                ui.label(RichText::new(busy.label).small().color(MINT).strong());
                return;
            }
            match &self.notice {
                Some(Notice::Info(message)) => {
                    mark(ui, Icon::Check, 13.0, MINT, MINT);
                    ui.label(RichText::new(message).small().color(MINT));
                }
                Some(Notice::Error(message)) => {
                    ui.add(
                        egui::Label::new(RichText::new(message).small().color(ERROR)).truncate(),
                    )
                    .on_hover_text(message);
                }
                None => {
                    ui.label(RichText::new("Ready").small().color(MUTED));
                }
            }
        });
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let enabled = self.busy.is_none();
        let mut open = true;
        let mut cancelled = false;
        let mut action = FormAction::None;
        let width = (ctx.content_rect().width() - 38.0).min(540.0);
        let height = (ctx.content_rect().height() - 67.0).clamp(220.0, 615.0);
        egui::Window::new(dialog.title())
            .id(egui::Id::new("zipwiz-dialog"))
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .resizable(false)
            .collapsible(false)
            .open(&mut open)
            .default_width(width)
            .max_width(width)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            action = dialog.show(ui, &self.capabilities, enabled);
                            ui.add_space(5.0);
                            if ui.button("Cancel").clicked() {
                                cancelled = true;
                            }
                        });
                        if !enabled && let Some(busy) = &self.busy {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(busy.label);
                            });
                        }
                    });
            });
        if cancelled || (enabled && ctx.input(|input| input.key_pressed(Key::Escape))) {
            open = false;
        }
        match action {
            FormAction::None if open || !enabled => self.dialog = Some(dialog),
            FormAction::None => {}
            FormAction::Replace(next) => self.dialog = Some(next),
            FormAction::KeepAndRun(job) => {
                self.dialog = Some(dialog);
                self.start(job, ctx);
            }
            FormAction::CloseAndRun(job) => {
                if let Job::Open(path, _) = &job {
                    self.pending_archive = Some(path.clone());
                }
                self.start(job, ctx);
            }
        }
    }

    fn handle_drop(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let paths: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        if paths.is_empty() {
            return;
        }
        match &mut self.dialog {
            Some(Dialog::Create(form)) => form.add_paths(paths),
            Some(Dialog::Change(form)) if form.remove.is_empty() => form.add_paths(paths),
            Some(_) => {
                self.notice = Some(Notice::Info(
                    "Drop source files in Create or Add to use them.".into(),
                ))
            }
            None => {
                if let [path] = paths.as_slice() {
                    let hint = self.looks_like_archive(path);
                    self.start(Job::ProbeDrop(path.clone(), hint), ctx);
                } else {
                    self.prepare_dropped(paths);
                }
            }
        }
    }

    fn prepare_dropped(&mut self, paths: Vec<PathBuf>) {
        if let Some(browser) = &self.browser
            && browser.loaded.edit_blocked.is_none()
        {
            self.dialog = Some(Dialog::Dropped(DropForm {
                archive: browser.loaded.archive.clone(),
                options: browser.loaded.options.clone(),
                stamp: browser.loaded.stamp,
                paths,
            }));
        } else {
            self.dialog = Some(Dialog::Create(CreateForm::new(paths)));
        }
    }

    fn looks_like_archive(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        [".zwz", ".rar", ".tgz", ".tbz", ".tbz2", ".txz", ".tzst"]
            .iter()
            .any(|suffix| name.ends_with(*suffix))
            || self
                .capabilities
                .iter()
                .any(|entry| entry.read && name.ends_with(&format!(".{}", entry.format)))
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() || self.dialog.is_some() {
            return;
        }
        let action = ctx.input_mut(|input| {
            let command = egui::Modifiers::COMMAND;
            for (key, action) in [
                (Key::O, Action::Open),
                (Key::N, Action::Create),
                (Key::E, Action::Extract),
                (Key::T, Action::Test),
            ] {
                if input.consume_key(command, key) {
                    return Some(action);
                }
            }
            None
        });
        if let Some(action) = action {
            self.handle(action, ctx);
        } else if !ctx.egui_wants_keyboard_input()
            && ctx.input(|input| input.key_pressed(Key::Delete))
        {
            self.handle(Action::Delete, ctx);
        }
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.update_task(&ctx);
        self.handle_drop(&ctx);
        self.shortcuts(&ctx);
        if self.busy.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        let narrow = ui.available_width() < 735.0;
        egui::Panel::top("zipwiz_toolbar")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(11, 6)),
            )
            .show_inside(ui, |ui| {
                if narrow {
                    if let Some(action) = self.toolbar(ui, true) {
                        self.handle(action, &ctx);
                    }
                } else {
                    ui.horizontal(|ui| {
                        mark(ui, Icon::Archive, 21.0, MINT, VIOLET);
                        ui.label(RichText::new("ZipWiz").size(20.0).strong());
                        ui.add_space(4.0);
                        ui.separator();
                        if let Some(action) = self.toolbar(ui, false) {
                            self.handle(action, &ctx);
                        }
                    });
                }
            });
        egui::Panel::bottom("zipwiz_status")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(12, 4)),
            )
            .show_inside(ui, |ui| self.footer(ui));
        if !narrow {
            egui::Panel::left("zipwiz_navigation")
                .resizable(false)
                .default_size(166.0)
                .frame(
                    Frame::new()
                        .fill(PANEL)
                        .stroke(Stroke::new(1.0_f32, LINE))
                        .inner_margin(Margin::symmetric(9, 10)),
                )
                .show_inside(ui, |ui| self.navigation(ui, &ctx, false));
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(Margin::symmetric(11, 9)),
            )
            .show_inside(ui, |ui| {
                if narrow {
                    self.navigation(ui, &ctx, true);
                    ui.separator();
                }
                match self.page {
                    Page::Contents => self.contents(ui, &ctx),
                    Page::Recovery => self.recovery(ui),
                }
            });
        self.show_dialog(&ctx);
        if self.busy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}
