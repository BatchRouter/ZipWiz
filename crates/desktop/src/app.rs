use crate::Launch;
use crate::browse::{self, Browser, display_bytes};
use crate::forms::{
    self, ChangeForm, CreateForm, Dialog, DropForm, EditForm, ExtractForm, FormAction, OpenForm,
    RecoveryForm, RecoveryMode, RenameForm,
};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Output};
use crate::settings::{self, CreateDefaults};
use anyhow::Result;
use eframe::egui::{self, Color32, Frame, Key, Margin, RichText, Stroke, Ui, vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use wiz_ui::settings::SettingsState;
use wiz_ui::{Button, Palette, Product};
use zipwiz_model::progress::{self, Progress};
use zipwiz_model::{Capability, Options};

/// The ZipWiz palette shared with the website and the other Wiz apps.
const ZIPWIZ: Palette = Product::ZipWiz.palette();
pub(crate) const INK: Color32 = ZIPWIZ.bg;
pub(crate) const PANEL: Color32 = ZIPWIZ.panel;
pub(crate) const SURFACE: Color32 = ZIPWIZ.surface;
pub(crate) const LINE: Color32 = ZIPWIZ.line;
pub(crate) const TEXT: Color32 = ZIPWIZ.text;
pub(crate) const MUTED: Color32 = ZIPWIZ.muted;
pub(crate) const AQUAMARINE: Color32 = ZIPWIZ.accent;
pub(crate) const LIGHT_TEAL: Color32 = Color32::from_rgb(164, 216, 209);
pub(crate) const OCHRE: Color32 = Color32::from_rgb(240, 197, 125);
pub(crate) const ERROR: Color32 = Color32::from_rgb(255, 164, 169);

/// The shared Wiz look in the ZipWiz palette, with the websites' Inter font.
fn configure(ctx: &egui::Context) {
    wiz_ui::configure_product(ctx, Product::ZipWiz);
    ctx.global_style_mut(|style| {
        style.visuals.warn_fg_color = OCHRE;
        style.visuals.error_fg_color = ERROR;
    });
}

/// A shared Wiz button: the primary style for a dialog's main action, the secondary style otherwise.
pub(crate) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    label: RichText,
    // Kept for call sites; the shared buttons colour their icons themselves.
    _tint: Color32,
    enabled: bool,
    primary: bool,
) -> egui::Response {
    let text = label.text();
    let button = if primary {
        Button::primary(icon, text)
    } else {
        Button::secondary(icon, text)
    };
    ui.add_enabled(enabled, button)
}

fn mark(ui: &mut Ui, icon: Icon, size: f32, foreground: Color32, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    icons::paint(ui.painter(), rect, icon, foreground, accent);
}

/// The frame every dialog and the progress card share: centred, rounded, with room to breathe.
fn dialog_frame() -> Frame {
    Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(14)
        .inner_margin(Margin::same(22))
        .shadow(egui::Shadow {
            offset: [0, 12],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
}

fn dialog_heading(ui: &mut Ui, icon: Icon, title: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8, SURFACE);
        icons::paint(ui.painter(), rect.shrink(6.0), icon, AQUAMARINE, AQUAMARINE);
        ui.add_space(4.0);
        ui.label(wiz_ui::fonts::heading(ui.ctx(), title));
    });
}

fn job_icon(job: &Job) -> Icon {
    match job {
        Job::Open(..) | Job::ProbeDrop(..) => Icon::Open,
        Job::Create(..) => Icon::Create,
        Job::Extract(..) | Job::StageEdit(..) => Icon::Extract,
        Job::Test(..) => Icon::Test,
        Job::Update(..) => Icon::Add,
        Job::Rename(..) => Icon::Edit,
        Job::SaveEdit(..) => Icon::Edit,
        Job::Split(..) | Job::Join(..) | Job::Protect(..) | Job::Repair(..) => Icon::Recovery,
    }
}

/// "12.3 MiB of 45.6 MiB · 34 MiB/s · about 3 s left", or what is known of it.
fn progress_detail(snapshot: progress::Snapshot, phase_elapsed: Duration) -> String {
    // 7-Zip reports this phase as a percentage, not in bytes.
    if snapshot.phase == "Checking every member" {
        return "7-Zip is verifying each member's data and checksum".into();
    }
    let mut parts = vec![if snapshot.total > 0 {
        format!(
            "{} of {}",
            display_bytes(snapshot.done),
            display_bytes(snapshot.total)
        )
    } else if snapshot.done > 0 {
        display_bytes(snapshot.done)
    } else {
        "Preparing".into()
    }];
    let seconds = phase_elapsed.as_secs_f64();
    if seconds >= 1.0 && snapshot.done > 0 {
        let rate = snapshot.done as f64 / seconds;
        parts.push(format!("{}/s", display_bytes(rate as u64)));
        if snapshot.total > snapshot.done && rate > 0.0 {
            let left = ((snapshot.total - snapshot.done) as f64 / rate).ceil() as u64;
            parts.push(if left < 60 {
                format!("about {left} s left")
            } else {
                format!("about {} min left", left.div_ceil(60))
            });
        }
    }
    parts.join("  ·  ")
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
    /// Files were written here; the footer offers to show them.
    Saved(String, PathBuf),
}

struct Busy {
    label: &'static str,
    icon: Icon,
    opening: bool,
    reply: Receiver<Result<Output>>,
    progress: Arc<Progress>,
    started: Instant,
    /// The phase being timed for the speed and time-left estimate, and when it started.
    phase: (&'static str, Instant),
}

/// Jobs shorter than this finish without flashing the progress card.
const PROGRESS_DELAY: Duration = Duration::from_millis(250);

const SETTINGS_HINT: &str = "Open Settings • Ctrl/⌘ ,";

#[derive(Default)]
struct Preferences {
    nav: SettingsState,
    notice: Option<Result<String, String>>,
}

pub(crate) struct Desktop {
    browser: Option<Browser>,
    page: Page,
    dialog: Option<Dialog>,
    busy: Option<Busy>,
    estimate: Option<Receiver<Result<zipwiz_engine::Estimate>>>,
    notice: Option<Notice>,
    pending_archive: Option<PathBuf>,
    recent: VecDeque<PathBuf>,
    capabilities: Vec<Capability>,
    settings: Option<Preferences>,
    settings_path: Option<PathBuf>,
    create_defaults: CreateDefaults,
}

impl Desktop {
    pub(crate) fn new(ctx: &egui::Context, launch: Launch) -> Self {
        Self::with_settings_path(ctx, launch, settings::path())
    }

    fn with_settings_path(
        ctx: &egui::Context,
        launch: Launch,
        settings_path: Option<PathBuf>,
    ) -> Self {
        configure(ctx);
        let capabilities = zipwiz_engine::capabilities();
        let mut notice = None;
        let create_defaults =
            settings_path
                .as_deref()
                .map_or_else(CreateDefaults::default, |path| {
                    match CreateDefaults::load(path, &capabilities) {
                        Ok(defaults) => defaults,
                        Err(error) => {
                            notice = Some(Notice::Error(format!(
                                "Could not load creation defaults: {error:#}"
                            )));
                            CreateDefaults::default()
                        }
                    }
                });
        let mut desktop = Self {
            browser: None,
            page: Page::Contents,
            dialog: None,
            busy: None,
            estimate: None,
            notice,
            pending_archive: None,
            recent: VecDeque::new(),
            capabilities,
            settings: None,
            settings_path,
            create_defaults,
        };
        match launch {
            Launch::Open(path) => desktop.open(path, ctx),
            Launch::Compress(paths) => desktop.create(paths),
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

    fn create(&mut self, paths: Vec<PathBuf>) {
        self.dialog = Some(Dialog::Create(CreateForm::new(
            paths,
            &self.create_defaults,
        )));
    }

    fn start(&mut self, job: Job, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        let label = job.label();
        let icon = job_icon(&job);
        let opening = matches!(&job, Job::Open(..));
        self.notice = None;
        match jobs::start(job, ctx.clone()) {
            Ok((reply, progress)) => {
                let now = Instant::now();
                self.busy = Some(Busy {
                    label,
                    icon,
                    opening,
                    reply,
                    progress,
                    started: now,
                    phase: ("", now),
                })
            }
            Err(error) => self.notice = Some(Notice::Error(error.to_string())),
        }
    }

    fn start_estimate(&mut self, inputs: Vec<PathBuf>, options: Options, ctx: &egui::Context) {
        // A newer request replaces an older one; its late result is dropped with the receiver.
        match jobs::start_estimate(inputs, options, ctx.clone()) {
            Ok(reply) => self.estimate = Some(reply),
            Err(error) => {
                if let Some(Dialog::Create(form)) = &mut self.dialog {
                    form.estimate_error = Some(format!("Estimate unavailable. {error:#}"));
                }
            }
        }
    }

    fn update_estimate(&mut self) {
        let Some(reply) = &self.estimate else {
            return;
        };
        let result = match reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("The estimate stopped early.")),
        };
        self.estimate = None;
        if let Some(Dialog::Create(form)) = &mut self.dialog {
            match result {
                Ok(estimate) => form.estimate = Some(estimate),
                Err(error) => {
                    form.estimate_error = Some(format!("Estimate unavailable. {error:#}"))
                }
            }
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
                self.notice = Some(if message == jobs::CREATED {
                    let archive = self.browser.as_ref().map(|b| b.loaded.archive.clone());
                    match archive {
                        Some(path) => Notice::Saved(format!("Saved {}", path.display()), path),
                        None => Notice::Info(message),
                    }
                } else {
                    Notice::Info(message)
                });
            }
            Ok(Output::WorkingCopy(working)) => {
                if let Some(Dialog::Edit(form)) = &mut self.dialog {
                    form.working = Some(working);
                }
                self.notice = Some(Notice::Info("Working copy ready".into()));
            }
            Ok(Output::Message(message)) => self.notice = Some(Notice::Info(message)),
            Ok(Output::Saved(message, path)) => {
                self.notice = Some(Notice::Saved(
                    format!("{message} to {}", path.display()),
                    path,
                ))
            }
            Err(error) if progress::is_cancellation(&error) => {
                self.pending_archive = None;
                self.notice = Some(Notice::Info("Cancelled. Nothing was changed.".into()));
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
            Action::Create => self.create(vec![]),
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

    /// The shared Wiz header: the ZipWiz mark and name, archive actions, then menus.
    fn header(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // Leave room for both groups before the right-aligned menus are laid out.
        // The breakpoints include the shared header's margins and product name.
        let width = ui.available_width();
        let show_full_menu_bar = width >= 960.0;
        let available = self.dialog.is_none() && self.busy.is_none();
        let browser = self.browser.as_ref();
        let selection = browser.map_or(0, Browser::selection_count);
        let writable = browser.is_some_and(|browser| browser.loaded.edit_blocked.is_none());
        let can_extract = browser.is_some_and(Browser::can_extract_view);
        let can_edit = writable && browser.and_then(Browser::single_file).is_some();
        let has_archive = browser.is_some();
        let extract_hint = if selection == 0 {
            "Extract all files to a new folder • Ctrl/⌘ E"
        } else {
            "Extract selected members to a new folder • Ctrl/⌘ E"
        };
        let archive_actions = [
            (
                Icon::Create,
                "Create",
                Action::Create,
                true,
                "New archive • Ctrl/⌘ N",
            ),
            (
                Icon::Open,
                "Open",
                Action::Open,
                true,
                "Open an archive • Ctrl/⌘ O",
            ),
            (
                Icon::Extract,
                "Extract",
                Action::Extract,
                can_extract,
                extract_hint,
            ),
            (
                Icon::Add,
                "Add",
                Action::Add,
                writable,
                "Add files to the open archive",
            ),
            (
                Icon::Test,
                "Test",
                Action::Test,
                has_archive,
                "Verify archive integrity • Ctrl/⌘ T",
            ),
        ];
        let direct_count = if width >= 720.0 {
            archive_actions.len()
        } else {
            3 // Create, Open, and Extract stay on the bar at the minimum window width.
        };
        let (direct, overflow) = archive_actions.split_at(direct_count);
        let manage = |ui: &mut Ui| {
            ui.label(nav_label("Selected members"));
            let mut action = None;
            for (icon, label, chosen, enabled) in [
                (
                    Icon::Edit,
                    "Rename…",
                    Action::Rename,
                    writable && selection == 1,
                ),
                (Icon::Edit, "Edit…", Action::Edit, can_edit),
                (
                    Icon::Trash,
                    "Delete…",
                    Action::Delete,
                    writable && selection != 0,
                ),
            ] {
                if ui
                    .add_enabled(enabled, Button::quiet(icon, label))
                    .clicked()
                {
                    action = Some(chosen);
                    ui.close();
                }
            }
            ui.separator();
            if ui.add(Button::quiet(Icon::Lock, "Password…")).clicked() {
                action = Some(Action::Password);
                ui.close();
            }
            action
        };
        let recent = |ui: &mut Ui| {
            let mut open = None;
            for path in &self.recent {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                if ui
                    .add(Button::quiet(Icon::Archive, &name))
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    open = Some(path.clone());
                    ui.close();
                }
            }
            open
        };
        let mut action = None;
        let mut open_recent = None;
        let mut open_settings = false;
        wiz_ui::Header::new(Product::ZipWiz).show_inside(ui, |bar| {
            bar.leading(|ui| {
                for &(icon, label, chosen, enabled, hint) in direct {
                    let button = if matches!(chosen, Action::Create) {
                        Button::primary(icon, label)
                    } else {
                        Button::secondary(icon, label)
                    };
                    if ui
                        .add_enabled(available && enabled, button)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        action = Some(chosen);
                    }
                }
            });
            bar.trailing(|ui| {
                ui.add_enabled_ui(available, |ui| {
                    if show_full_menu_bar {
                        open_settings = ui
                            .add(Button::quiet(Icon::Settings, "Settings"))
                            .on_hover_text(SETTINGS_HINT)
                            .clicked();
                        let (_, chosen) =
                            wiz_ui::button::menu(ui, Button::quiet(Icon::Folder, "Manage"), |ui| {
                                ui.set_min_width(190.0);
                                manage(ui)
                            });
                        action = chosen.flatten().or(action);
                        ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
                            let (_, chosen) = wiz_ui::button::menu(
                                ui,
                                Button::quiet(Icon::Recent, "Recent"),
                                |ui| {
                                    ui.set_min_width(190.0);
                                    recent(ui)
                                },
                            );
                            open_recent = chosen.flatten();
                        });
                    } else {
                        wiz_ui::button::menu(ui, Button::quiet(Icon::More, "More"), |ui| {
                            egui::ScrollArea::vertical()
                                .max_height((ctx.content_rect().height() - 72.0).max(0.0))
                                .show(ui, |ui| {
                                    if ui
                                        .add(Button::quiet(Icon::Settings, "Settings"))
                                        .on_hover_text(SETTINGS_HINT)
                                        .clicked()
                                    {
                                        open_settings = true;
                                        ui.close();
                                    }
                                    ui.separator();
                                    for &(icon, label, chosen, enabled, hint) in overflow {
                                        if ui
                                            .add_enabled(enabled, Button::quiet(icon, label))
                                            .on_hover_text(hint)
                                            .clicked()
                                        {
                                            action = Some(chosen);
                                            ui.close();
                                        }
                                    }
                                    if !overflow.is_empty() {
                                        ui.separator();
                                    }
                                    action = manage(ui).or(action);
                                    if !self.recent.is_empty() {
                                        ui.separator();
                                        ui.label(nav_label("Recent archives"));
                                        open_recent = recent(ui);
                                    }
                                });
                        });
                    }
                });
            });
        });
        if open_settings {
            self.settings = Some(Preferences::default());
        }
        if let Some(path) = open_recent {
            self.open(path, ctx);
        }
        if let Some(action) = action {
            self.handle(action, ctx);
        }
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let Some(preferences) = &mut self.settings else {
            return;
        };
        let screen = ctx.content_rect();
        let width = (screen.width() - 56.0).clamp(0.0, 880.0);
        let height = (screen.height() - 56.0).clamp(0.0, 640.0);
        let mut draft = self.create_defaults.clone();
        let response = egui::Modal::new(egui::Id::new("zipwiz-settings"))
            .frame(dialog_frame().inner_margin(Margin::same(18)))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_height(height);
                let close = ui
                    .horizontal(|ui| {
                        ui.label(wiz_ui::fonts::heading(ui.ctx(), "Settings").size(22.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.button("Close").clicked()
                        })
                        .inner
                    })
                    .inner;
                ui.add_space(6.0);
                let footer = wiz_ui::CONTROL_HEIGHT * 2.0 + 4.0;
                let body = vec2(
                    ui.available_width(),
                    (ui.available_height() - footer).max(0.0),
                );
                let make_default = ui
                    .allocate_ui_with_layout(body, egui::Layout::top_down(egui::Align::Min), |ui| {
                        settings::show(ui, &mut preferences.nav, &self.capabilities, &mut draft)
                    })
                    .inner;
                if make_default {
                    preferences.notice =
                        Some(crate::defaults::make_default().map_err(|error| format!("{error:#}")));
                }
                if draft != self.create_defaults {
                    let result = self
                        .settings_path
                        .as_deref()
                        .ok_or_else(|| {
                            anyhow::anyhow!("No user configuration directory is available")
                        })
                        .and_then(|path| draft.save(path));
                    preferences.notice = Some(match result {
                        Ok(()) => {
                            self.create_defaults = draft;
                            Ok("Creation defaults saved".into())
                        }
                        Err(error) => Err(format!("Could not save creation defaults: {error:#}")),
                    });
                }
                if let Some(notice) = &preferences.notice {
                    ui.add_space(4.0);
                    match notice {
                        Ok(message) => ui.colored_label(MUTED, message),
                        Err(error) => ui.colored_label(ERROR, error),
                    };
                }
                close
            });
        if response.inner || response.should_close() {
            self.settings = None;
        }
    }

    /// Switch between the archive contents and the volume and recovery tools.
    fn tabs(&mut self, ui: &mut Ui, narrow: bool) {
        let available = self.dialog.is_none() && self.busy.is_none();
        ui.add_enabled_ui(available, |ui| {
            ui.horizontal(|ui| {
                let recovery = if narrow {
                    "Recovery"
                } else {
                    "Volumes & recovery"
                };
                for (page, icon, title) in [
                    (Page::Contents, Icon::Archive, "Archive"),
                    (Page::Recovery, Icon::Recovery, recovery),
                ] {
                    if ui
                        .add(Button::tab(self.page == page, icon, title))
                        .clicked()
                    {
                        self.page = page;
                    }
                }
            });
        });
    }

    fn contents(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if let Some(browser) = &mut self.browser {
            let name = browser
                .loaded
                .archive
                .file_name()
                .unwrap_or(browser.loaded.archive.as_os_str())
                .to_string_lossy();
            let (files, bytes) = browser.totals();
            let selection = browser.selection_count();
            ui.horizontal_wrapped(|ui| {
                mark(ui, Icon::Archive, 18.0, LIGHT_TEAL, AQUAMARINE);
                ui.add(
                    egui::Label::new(RichText::new(name.as_ref()).size(17.0).strong()).truncate(),
                )
                .on_hover_text(browser.loaded.archive.display().to_string());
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
                            .color(AQUAMARINE),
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
            ui.add_space(2.0);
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
            frame.stroke(Stroke::new(1.0_f32, AQUAMARINE))
        } else {
            frame
        };
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                mark(ui, Icon::Archive, 31.0, LIGHT_TEAL, AQUAMARINE);
                ui.vertical(|ui| {
                    ui.heading(RichText::new("Drop files or folders here").size(21.0).strong());
                    ui.label(RichText::new("Drop one archive to open it. Drop source files or folders to create an archive.").color(MUTED));
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if icon_button(ui, Icon::Open, RichText::new("Open archive…"), LIGHT_TEAL, enabled, false).clicked() {
                    self.handle(Action::Open, ctx);
                }
                if icon_button(ui, Icon::Create, RichText::new("Create archive…").strong(), AQUAMARINE, enabled, true).clicked() {
                    self.handle(Action::Create, ctx);
                }
            });
        });
    }

    fn recovery(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            mark(ui, Icon::Recovery, 24.0, OCHRE, LIGHT_TEAL);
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

    fn footer(&mut self, ui: &mut Ui) {
        let mut reveal = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(busy) = &self.busy {
                let snapshot = busy.progress.snapshot();
                ui.spinner();
                ui.label(RichText::new(busy.label).small().color(AQUAMARINE).strong());
                if let Some(fraction) = snapshot.fraction() {
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(160.0)
                            .desired_height(8.0)
                            .fill(AQUAMARINE),
                    );
                    ui.label(
                        RichText::new(format!("{:.0}%", fraction * 100.0))
                            .small()
                            .color(MUTED),
                    );
                }
                return;
            }
            match &self.notice {
                Some(Notice::Info(message)) => {
                    mark(ui, Icon::Check, 13.0, AQUAMARINE, AQUAMARINE);
                    ui.label(RichText::new(message).small().color(AQUAMARINE));
                }
                Some(Notice::Saved(message, path)) => {
                    mark(ui, Icon::Check, 13.0, AQUAMARINE, AQUAMARINE);
                    ui.add(
                        egui::Label::new(RichText::new(message).small().color(AQUAMARINE))
                            .truncate(),
                    )
                    .on_hover_text(path.display().to_string());
                    if ui.link(RichText::new("Show in folder").small()).clicked() {
                        reveal = Some(path.clone());
                    }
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
        if let Some(path) = reveal {
            // Show a written archive inside its folder, or open a restored folder itself.
            let folder = if path.is_dir() {
                path
            } else {
                path.parent().map(Path::to_owned).unwrap_or(path)
            };
            if let Err(error) = jobs::reveal_directory(&folder) {
                self.notice = Some(Notice::Error(format!("{error:#}")));
            }
        }
    }

    /// A centred card with the phase, a bar, bytes, speed, time left and a Cancel button.
    fn show_progress(&mut self, ctx: &egui::Context) {
        let Some(busy) = &mut self.busy else {
            return;
        };
        if busy.started.elapsed() < PROGRESS_DELAY {
            return;
        }
        let snapshot = busy.progress.snapshot();
        if busy.phase.0 != snapshot.phase {
            busy.phase = (snapshot.phase, Instant::now());
        }
        let cancelling = busy.progress.is_cancelled();
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("zipwiz-progress"))
            .frame(dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(420.0);
                dialog_heading(ui, busy.icon, busy.label);
                ui.add_space(4.0);
                let phase = if cancelling {
                    "Cancelling"
                } else {
                    snapshot.phase
                };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if phase.is_empty() { "Starting" } else { phase })
                            .color(MUTED),
                    );
                    if let Some(fraction) = snapshot.fraction() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", fraction * 100.0))
                                    .strong()
                                    .color(TEXT),
                            );
                        });
                    }
                });
                ui.add_space(8.0);
                let bar = match snapshot.fraction() {
                    Some(fraction) => egui::ProgressBar::new(fraction),
                    None => egui::ProgressBar::new(0.0).animate(true),
                };
                ui.add(bar.desired_height(10.0).fill(AQUAMARINE));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(progress_detail(snapshot, busy.phase.1.elapsed()))
                        .small()
                        .color(MUTED),
                );
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui
                        .add_enabled(!cancelling, egui::Button::new("Cancel"))
                        .on_hover_text("Stop and leave your files as they were")
                        .clicked();
                });
            });
        if cancel {
            busy.progress.cancel();
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let enabled = self.busy.is_none();
        let mut cancelled = false;
        let mut action = FormAction::None;
        let width = (ctx.content_rect().width() - 64.0).clamp(300.0, 520.0);
        let height = (ctx.content_rect().height() - 190.0).clamp(160.0, 560.0);
        let modal = egui::Modal::new(egui::Id::new("zipwiz-dialog"))
            .frame(dialog_frame())
            .show(ctx, |ui| {
                ui.set_width(width);
                dialog_heading(ui, dialog.icon(), dialog.title());
                ui.add_space(12.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(enabled, |ui| {
                            action = dialog.show(ui, &self.capabilities, enabled);
                        });
                    });
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(enabled, |ui| {
                        let primary = dialog.primary(ui, enabled, &self.create_defaults);
                        if !matches!(primary, FormAction::None) {
                            action = primary;
                        }
                        cancelled = ui.button("Cancel").clicked();
                    });
                    if let Some(busy) = &self.busy {
                        ui.label(RichText::new(busy.label).small().color(MUTED));
                        ui.spinner();
                    }
                });
            });
        if enabled && (cancelled || modal.should_close()) {
            return;
        }
        match action {
            FormAction::None => self.dialog = Some(dialog),
            FormAction::Replace(next) => self.dialog = Some(next),
            FormAction::Estimate(inputs, options) => {
                self.dialog = Some(dialog);
                self.start_estimate(inputs, options, ctx);
            }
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
            self.create(paths);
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
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Comma)) {
            self.settings.get_or_insert_with(Preferences::default);
            return;
        }
        if self.settings.is_some() {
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
        self.update_estimate();
        if self.settings.is_none() {
            self.handle_drop(&ctx);
        }
        self.shortcuts(&ctx);
        if self.busy.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        let narrow = ui.available_width() < 660.0;
        self.header(ui, &ctx);
        egui::Panel::top("zipwiz_tabs")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show_inside(ui, |ui| self.tabs(ui, narrow));
        egui::Panel::bottom("zipwiz_status")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(12, 4)),
            )
            .show_inside(ui, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(INK)
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show_inside(ui, |ui| match self.page {
                Page::Contents => self.contents(ui, &ctx),
                Page::Recovery => self.recovery(ui),
            });
        self.show_settings(&ctx);
        self.show_dialog(&ctx);
        if self.dialog.is_none() {
            self.show_progress(&ctx);
        }
        if self.busy.is_some() || self.estimate.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_creation_defaults_are_used_by_launch_create_and_drop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        CreateDefaults {
            format: "zip".into(),
            preset: zipwiz_model::Preset::Maximum,
        }
        .save(&path)
        .unwrap();
        let ctx = egui::Context::default();
        let mut desktop = Desktop::with_settings_path(
            &ctx,
            Launch::Compress(vec![PathBuf::from("example.txt")]),
            Some(path),
        );
        let assert_defaults = |desktop: &Desktop| {
            let Some(Dialog::Create(form)) = &desktop.dialog else {
                panic!("expected Create")
            };
            let options = form.options();
            assert_eq!(options.format.as_deref(), Some("zip"));
            assert_eq!(options.preset, zipwiz_model::Preset::Maximum);
        };
        assert_defaults(&desktop);
        desktop.handle(Action::Create, &ctx);
        assert_defaults(&desktop);
        desktop.prepare_dropped(vec![PathBuf::from("another.txt")]);
        assert_defaults(&desktop);
    }

    #[test]
    fn command_comma_opens_settings_and_escape_returns_to_the_previous_view() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        desktop.page = Page::Recovery;
        let screen = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(490.0, 430.0),
        ));
        let key = |key, modifiers| egui::RawInput {
            screen_rect: screen,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run_ui(key(Key::Comma, egui::Modifiers::COMMAND), |_| {
            desktop.shortcuts(&ctx);
            desktop.show_settings(&ctx);
        });
        assert!(desktop.settings.is_some());
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            },
            |_| {
                desktop.show_settings(&ctx);
            },
        );
        let tree = output
            .platform_output
            .accesskit_update
            .expect("accessibility tree");
        for label in [
            "Close",
            "Search settings",
            "Archive creation",
            "File associations",
        ] {
            let bounds = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("settings dialog is missing {label}"));
            assert!(
                bounds.x0 >= 0.0 && bounds.y0 >= 0.0 && bounds.x1 <= 490.0 && bounds.y1 <= 430.0,
                "{label} exceeds the minimum window: {bounds:?}"
            );
        }
        let _ = ctx.run_ui(key(Key::Escape, egui::Modifiers::NONE), |_| {
            desktop.shortcuts(&ctx);
            desktop.show_settings(&ctx);
        });
        assert!(desktop.settings.is_none());
        assert!(desktop.page == Page::Recovery);
    }

    fn header_frame(
        desktop: &mut Desktop,
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::accesskit::Rect)> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(width, 430.0),
                )),
                events,
                ..Default::default()
            },
            |ui| desktop.header(ui, ctx),
        );
        output
            .platform_output
            .accesskit_update
            .expect("accessibility tree")
            .nodes
            .into_iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
            .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.bounds()?)))
            .collect()
    }

    #[test]
    fn header_buttons_fit_at_supported_widths() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        desktop.recent.push_back(PathBuf::from("example.zwz"));

        for (width, expected) in [
            (490.0, &["Create", "Open", "Extract", "More"][..]),
            (651.0, &["Create", "Open", "Extract", "More"]),
            (652.0, &["Create", "Open", "Extract", "More"]),
            (719.0, &["Create", "Open", "Extract", "More"]),
            (720.0, &["Create", "Open", "Extract", "Add", "Test", "More"]),
            (879.0, &["Create", "Open", "Extract", "Add", "Test", "More"]),
            (959.0, &["Create", "Open", "Extract", "Add", "Test", "More"]),
            (
                960.0,
                &[
                    "Create", "Open", "Extract", "Add", "Test", "Recent", "Manage", "Settings",
                ],
            ),
            (
                1110.0,
                &[
                    "Create", "Open", "Extract", "Add", "Test", "Recent", "Manage", "Settings",
                ],
            ),
        ] {
            let mut buttons = header_frame(&mut desktop, &ctx, width, Vec::new());
            buttons.sort_by(|(_, a), (_, b)| a.x0.total_cmp(&b.x0));
            let labels: Vec<_> = buttons.iter().map(|(label, _)| label.as_str()).collect();
            assert_eq!(labels, expected, "width {width}");
            for (label, bounds) in &buttons {
                assert!(
                    bounds.x0 >= 16.0 && bounds.x1 <= f64::from(width) - 16.0,
                    "{label} exceeds the header at width {width}: {bounds:?}"
                );
            }
            for pair in buttons.windows(2) {
                assert!(
                    pair[0].1.x1 <= pair[1].1.x0,
                    "{} and {} overlap at width {width}",
                    pair[0].0,
                    pair[1].0
                );
            }
        }
    }

    #[test]
    fn more_keeps_archive_actions_and_each_menu_available() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        desktop.recent.push_back(PathBuf::from("example.zwz"));

        let width = 490.0;
        let buttons = header_frame(&mut desktop, &ctx, width, Vec::new());
        let (_, more) = buttons.iter().find(|(label, _)| label == "More").unwrap();
        let pos = egui::pos2(
            ((more.x0 + more.x1) * 0.5) as f32,
            ((more.y0 + more.y1) * 0.5) as f32,
        );
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        header_frame(
            &mut desktop,
            &ctx,
            width,
            vec![egui::Event::PointerMoved(pos), click(true)],
        );
        header_frame(&mut desktop, &ctx, width, vec![click(false)]);
        let buttons = header_frame(&mut desktop, &ctx, width, Vec::new());
        for expected in [
            "Add",
            "Test",
            "Rename…",
            "Edit…",
            "Delete…",
            "Password…",
            "Settings",
            "example.zwz",
        ] {
            assert!(
                buttons.iter().any(|(label, _)| label == expected),
                "More is missing {expected}"
            );
        }
    }
}
