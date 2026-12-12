use crate::Launch;
use crate::browse::{self, Browser, display_bytes};
use crate::forms::{
    self, ChangeForm, CreateForm, Dialog, DropForm, EditForm, ExtractForm, FormAction, OpenForm,
    RecoveryForm, RecoveryMode, RenameForm,
};
use crate::jobs::{self, Job, Output};
use anyhow::Result;
use eframe::egui::{self, Frame, Key, Margin, RichText, Stroke, Ui, vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;
use wiz_ui::{ACCENT, BG, LINE, MUTED, PANEL, SURFACE};
use zipwiz_model::{Capability, Options};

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
        wiz_ui::configure(ctx);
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

    fn toolbar(&mut self, ui: &mut Ui) -> Option<Action> {
        let mut result = None;
        let editing = self.dialog.is_some() || self.busy.is_some();
        let has_archive = self.browser.is_some();
        let selection = self.browser.as_ref().map_or(0, Browser::selection_count);
        let writable = self
            .browser
            .as_ref()
            .is_some_and(|browser| browser.loaded.edit_blocked.is_none());
        let can_edit = writable
            && self
                .browser
                .as_ref()
                .and_then(Browser::single_file)
                .is_some();
        let can_extract = self.browser.as_ref().is_some_and(Browser::can_extract_view);
        ui.horizontal_wrapped(|ui| {
            let tools = [
                ("Open…", Action::Open, true, "Choose an archive • Ctrl/⌘ O"),
                (
                    "Create…",
                    Action::Create,
                    true,
                    "Create a new archive • Ctrl/⌘ N",
                ),
                (
                    if selection == 0 {
                        "Extract all…"
                    } else {
                        "Extract selected…"
                    },
                    Action::Extract,
                    can_extract,
                    "Restore files to a new folder",
                ),
                (
                    "Test",
                    Action::Test,
                    has_archive,
                    "Run the format-specific archive test",
                ),
                ("Add…", Action::Add, writable, "Add to the open archive"),
                (
                    "Delete…",
                    Action::Delete,
                    writable && selection != 0,
                    "Review removal of selected archive members",
                ),
                (
                    "Rename…",
                    Action::Rename,
                    writable && selection == 1,
                    "Rename a selected member or folder",
                ),
                (
                    "Edit…",
                    Action::Edit,
                    can_edit,
                    "Prepare a working copy or choose a replacement file",
                ),
                (
                    "Password…",
                    Action::Password,
                    true,
                    "Choose an archive and supply a password",
                ),
            ];
            for (title, action, enabled, hint) in tools {
                let button = if matches!(action, Action::Create) {
                    egui::Button::new(RichText::new(title).color(ACCENT).strong())
                } else {
                    egui::Button::new(title)
                };
                if ui
                    .add_enabled(!editing && enabled, button)
                    .on_hover_text(hint)
                    .clicked()
                {
                    result = Some(action);
                }
            }
        });
        result
    }

    fn navigation(&mut self, ui: &mut Ui, ctx: &egui::Context, narrow: bool) {
        let enabled = self.dialog.is_none() && self.busy.is_none();
        let mut open_recent = None;
        ui.add_enabled_ui(enabled, |ui| {
            if narrow {
                ui.horizontal_wrapped(|ui| self.pages(ui));
            } else {
                ui.label(RichText::new("Workspace").small().color(MUTED));
                ui.add_space(4.0);
                self.pages(ui);
                ui.add_space(22.0);
                ui.label(RichText::new("Recent archives").small().color(MUTED));
                if self.recent.is_empty() {
                    ui.label(RichText::new("No archives opened").small().color(MUTED));
                }
                for path in &self.recent {
                    let name = path
                        .file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy();
                    if ui
                        .add(egui::Button::new(name.as_ref()).truncate())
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
        ui.selectable_value(&mut self.page, Page::Contents, "Archive browser");
        ui.selectable_value(&mut self.page, Page::Recovery, "Volumes & recovery");
    }

    fn contents(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if let Some(browser) = &mut self.browser {
            let name = browser
                .loaded
                .archive
                .file_name()
                .unwrap_or(browser.loaded.archive.as_os_str())
                .to_string_lossy();
            ui.heading(RichText::new(name.as_ref()).size(30.0).strong())
                .on_hover_text(browser.loaded.archive.display().to_string());
            if let Some(parent) = browser
                .loaded
                .archive
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
            {
                ui.label(RichText::new(parent.display().to_string()).color(MUTED));
            }
            let (files, bytes) = browser.totals();
            let selection = browser.selection_count();
            ui.label(
                RichText::new(format!(
                    "{files} files  ·  {} unpacked  ·  {selection} selected",
                    display_bytes(bytes)
                ))
                .color(ACCENT),
            );
            if let Some(reason) = browser.loaded.edit_blocked.as_deref() {
                ui.label(RichText::new(reason).small().color(MUTED));
            }
            ui.add_space(9.0);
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

        ui.heading(RichText::new("Archive browser").size(31.0).strong());
        ui.label(
            RichText::new("Open a supported archive to inspect, test, or restore its files.")
                .color(MUTED),
        );
        ui.add_space(18.0);
        Frame::new().fill(SURFACE).stroke(Stroke::new(1.0_f32, LINE)).corner_radius(10)
            .inner_margin(Margin::same(24)).show(ui, |ui| {
                ui.set_min_width((ui.available_width() - 3.0).max(0.0));
                ui.heading("Drop files or folders here");
                ui.label(RichText::new("Drop a single archive to open it. Drop other files or folders to create an archive.").color(MUTED));
                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    let available = self.busy.is_none() && self.dialog.is_none();
                    if ui.add_enabled(available, egui::Button::new("Open archive…")).clicked() {
                        self.handle(Action::Open, ctx);
                    }
                    if ui.add_enabled(available, egui::Button::new(RichText::new("Create archive…").color(ACCENT))).clicked() {
                        self.handle(Action::Create, ctx);
                    }
                });
            });
    }

    fn recovery(&mut self, ui: &mut Ui) {
        ui.heading(RichText::new("Volumes & recovery").size(30.0).strong());
        ui.label(
            RichText::new("Split an archive for transfer, or add repair data ahead of time.")
                .color(MUTED),
        );
        ui.add_space(13.0);
        let mut action = None;
        let enabled = self.dialog.is_none() && self.busy.is_none();
        let tools = [
            (
                RecoveryMode::Split,
                "Split into volumes",
                "Write sized parts with optional parity.",
            ),
            (
                RecoveryMode::Join,
                "Join volumes",
                "Verify and reassemble a volume set.",
            ),
            (
                RecoveryMode::Protect,
                "Make recovery data",
                "Add a repair sidecar for one archive.",
            ),
            (
                RecoveryMode::Repair,
                "Repair archive",
                "Use a sidecar to save a repaired copy.",
            ),
        ];
        ui.add_enabled_ui(enabled, |ui| {
            for (mode, title, note) in tools {
                Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .corner_radius(8)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(title).clicked() {
                                action = Some(mode);
                            }
                            ui.label(RichText::new(note).color(MUTED));
                        });
                    });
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
        if let Some(busy) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(busy.label).color(ACCENT).strong());
            });
            wiz_ui::activity_bar(ui);
        } else {
            match &self.notice {
                Some(Notice::Info(message)) => {
                    ui.label(RichText::new(message).color(ACCENT));
                }
                Some(Notice::Error(message)) => {
                    ui.label(RichText::new(message).color(egui::Color32::LIGHT_RED));
                }
                None => {
                    ui.label(RichText::new("Ready").color(MUTED));
                }
            }
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let enabled = self.busy.is_none();
        let mut open = true;
        let mut cancelled = false;
        let mut action = FormAction::None;
        let width = (ctx.content_rect().width() - 34.0).min(510.0);
        let height = (ctx.content_rect().height() - 75.0).clamp(220.0, 615.0);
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

        let narrow = ui.available_width() < 740.0;
        egui::Panel::top("zipwiz_toolbar")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(16, 11)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ZipWiz").color(ACCENT).size(24.0).strong());
                    ui.label(RichText::new("Archive manager").size(13.0).color(MUTED));
                });
                ui.add_space(4.0);
                if let Some(action) = self.toolbar(ui) {
                    self.handle(action, &ctx);
                }
            });
        egui::Panel::bottom("zipwiz_status")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(13, 8)),
            )
            .show_inside(ui, |ui| self.footer(ui));
        if !narrow {
            egui::Panel::left("zipwiz_navigation")
                .resizable(false)
                .default_size(180.0)
                .frame(
                    Frame::new()
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(12, 17)),
                )
                .show_inside(ui, |ui| self.navigation(ui, &ctx, false));
        }
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(16, 14)),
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
