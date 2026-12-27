use crate::Launch;
use crate::browse::{self, Browser};
use crate::forms::{
    self, ChangeForm, CreateForm, Dialog, DropForm, EditForm, ExtractForm, FormAction, OpenForm,
    RecoveryForm, RecoveryMode, RenameForm,
};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job, Output};
use crate::settings::{self, CreateDefaults, Settings};
use anyhow::Result;
use eframe::egui::{self, Color32, Frame, Key, Margin, RichText, Stroke, Ui, vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use wiz_base::size::size;
use wiz_ui::{Button, Palette, Product};
use zipwiz_model::mark::MARKING;
use zipwiz_model::progress::{self, Progress};
use zipwiz_model::{Capability, Options};

pub(crate) const OCHRE: Color32 = Color32::from_rgb(240, 197, 125);
pub(crate) const ERROR: Color32 = Color32::from_rgb(255, 164, 169);
const SUCCESS: Color32 = Color32::from_rgb(87, 220, 202);
/// From this window width the header has room for the menus. Below it, More holds them.
const MENUS_IN_HEADER: f32 = 690.0;

/// Use the shared Wiz look with ZipWiz as the default theme.
fn configure(ctx: &egui::Context) {
    wiz_ui::configure_product(ctx, Product::ZipWiz);
    ctx.global_style_mut(|style| {
        style.visuals.warn_fg_color = OCHRE;
        style.visuals.error_fg_color = ERROR;
    });
}

/// A shared Wiz button: the primary style for a main action, the secondary style otherwise.
pub(crate) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    label: RichText,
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

/// The frame of the progress card: centred, rounded, with room to breathe.
fn dialog_frame(palette: Palette) -> Frame {
    Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0_f32, palette.line))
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
    let palette = wiz_ui::palette(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8, palette.surface);
        icons::paint(
            ui.painter(),
            rect.shrink(6.0),
            icon,
            palette.accent,
            palette.accent,
        );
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
    if snapshot.phase == MARKING {
        return format!("{} of {} files and folders", snapshot.done, snapshot.total);
    }
    let mut parts = vec![if snapshot.total > 0 {
        format!("{} of {}", size(snapshot.done), size(snapshot.total))
    } else if snapshot.done > 0 {
        size(snapshot.done)
    } else {
        "Preparing".into()
    }];
    let seconds = phase_elapsed.as_secs_f64();
    if seconds >= 1.0 && snapshot.done > 0 {
        let rate = snapshot.done as f64 / seconds;
        parts.push(format!("{}/s", size(rate as u64)));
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

fn nav_label(palette: Palette, text: &'static str) -> RichText {
    RichText::new(text).small().color(palette.muted).strong()
}

/// What the View menu holds.
fn view_items(ui: &mut Ui, choice: &mut Option<Choice>) {
    if ui
        .add(Button::quiet(
            Icon::Archive,
            "Make ZipWiz the default for archives",
        ))
        .on_hover_text("Open .zip, .7z, .rar, .tar, .gz, .xz, .zst and .zwz files with ZipWiz")
        .clicked()
    {
        *choice = Some(Choice::MakeDefault);
        ui.close();
    }
}

fn section_card(palette: Palette) -> Frame {
    Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0_f32, palette.line))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Contents,
    Recovery,
}

/// What was picked in one of the header's menus.
enum Choice {
    Do(Action),
    Open(PathBuf),
    MakeDefault,
    Settings,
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

const SETTINGS_HINT: &str = "Settings · Ctrl/⌘ + ,";

/// Jobs shorter than this finish without flashing the progress card.
const PROGRESS_DELAY: Duration = Duration::from_millis(250);

pub(crate) struct Desktop {
    browser: Option<Browser>,
    page: Page,
    dialog: Option<Dialog>,
    settings: Option<Settings>,
    settings_path: Option<PathBuf>,
    create_defaults: CreateDefaults,
    /// Why the choices for new archives could not be read.
    defaults_error: Option<String>,
    busy: Option<Busy>,
    estimate: Option<Receiver<Result<zipwiz_engine::Estimate>>>,
    notice: Option<Notice>,
    reveal: Option<Receiver<std::io::Result<()>>>,
    pending_archive: Option<PathBuf>,
    recent: VecDeque<PathBuf>,
    capabilities: Vec<Capability>,
}

impl Desktop {
    pub(crate) fn new(ctx: &egui::Context, launch: Launch) -> Self {
        Self::with_settings_path(ctx, launch, settings::path())
    }

    /// [`Self::new`] with the file that keeps the choices for new archives, so that a test
    /// does not touch the person's own.
    fn with_settings_path(
        ctx: &egui::Context,
        launch: Launch,
        settings_path: Option<PathBuf>,
    ) -> Self {
        configure(ctx);
        let capabilities = zipwiz_engine::capabilities();
        let mut defaults_error = None;
        let create_defaults = settings_path
            .as_deref()
            .map(|path| CreateDefaults::load(path, &capabilities))
            .and_then(|loaded| {
                loaded
                    .map_err(|error| {
                        defaults_error =
                            Some(format!("Could not load creation defaults: {error:#}"));
                    })
                    .ok()
            })
            .unwrap_or_default();
        let mut desktop = Self {
            browser: None,
            page: Page::Contents,
            dialog: None,
            settings: None,
            settings_path,
            create_defaults,
            notice: defaults_error.clone().map(Notice::Error),
            defaults_error,
            busy: None,
            estimate: None,
            reveal: None,
            pending_archive: None,
            recent: VecDeque::new(),
            capabilities,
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

    /// Ask for a new archive of these inputs, starting with the saved choices.
    fn create(&mut self, paths: Vec<PathBuf>) {
        let form = CreateForm::new(paths, &self.create_defaults);
        self.dialog = Some(Dialog::Create(form));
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
            Ok(Output::WorkingCopy(working, message)) => {
                if let Some(Dialog::Edit(form)) = &mut self.dialog {
                    form.working = Some(working);
                }
                self.notice = Some(Notice::Info(message));
            }
            Ok(Output::Message(message)) => self.notice = Some(Notice::Info(message)),
            Ok(Output::Unlisted(archive, message)) => {
                // The list on screen shows the archive as it was before the save.
                if self
                    .browser
                    .as_ref()
                    .is_some_and(|browser| browser.loaded.archive == archive)
                {
                    self.browser = None;
                }
                self.pending_archive = None;
                if matches!(self.dialog, Some(Dialog::Edit(_) | Dialog::Rename(_))) {
                    self.dialog = None;
                }
                self.notice = Some(Notice::Info(message));
            }
            Ok(Output::Saved(message, path)) => {
                self.notice = Some(Notice::Saved(message, path));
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
        let width = ui.available_width();
        let compact = width < 970.0;
        let available = self.dialog.is_none() && self.settings.is_none() && self.busy.is_none();
        let browser = self.browser.as_ref();
        let selection = browser.map_or(0, Browser::selection_count);
        let writable = browser.is_some_and(|browser| browser.loaded.edit_blocked.is_none());
        let can_extract = browser.is_some_and(Browser::can_extract_view);
        let has_archive = browser.is_some();
        let extract_hint = if selection == 0 {
            "Extract all files to a new folder • Ctrl/⌘ E"
        } else {
            "Extract selected members to a new folder • Ctrl/⌘ E"
        };
        let mut action = None;
        let mut choice = None;
        wiz_ui::Header::new(Product::ZipWiz)
            .window()
            .show_inside(ui, |bar| {
                bar.leading(|ui| {
                    for (button, chosen, enabled, hint) in [
                        (
                            Button::primary(Icon::Create, "Create"),
                            Action::Create,
                            true,
                            "New archive • Ctrl/⌘ N",
                        ),
                        (
                            Button::secondary(Icon::Open, "Open"),
                            Action::Open,
                            true,
                            "Open an archive • Ctrl/⌘ O",
                        ),
                        (
                            Button::secondary(Icon::Extract, "Extract"),
                            Action::Extract,
                            can_extract,
                            extract_hint,
                        ),
                        (
                            Button::secondary(Icon::Add, "Add"),
                            Action::Add,
                            writable,
                            "Add files to the open archive",
                        ),
                        (
                            Button::secondary(Icon::Test, "Test"),
                            Action::Test,
                            has_archive,
                            "Verify archive integrity • Ctrl/⌘ T",
                        ),
                    ] {
                        if ui
                            .add_enabled(
                                available && enabled,
                                if compact { button.icon_only() } else { button },
                            )
                            .on_hover_text(hint)
                            .clicked()
                        {
                            action = Some(chosen);
                        }
                    }
                });
                bar.trailing(|ui| {
                    ui.add_enabled_ui(available, |ui| {
                        if width < MENUS_IN_HEADER {
                            choice = self.more(ui);
                        } else {
                            let settings = ui
                                .add(Button::icon(Icon::Settings, "Settings"))
                                .on_hover_text(SETTINGS_HINT)
                                .clicked();
                            choice = self.menus(ui, width >= 1120.0);
                            if settings {
                                choice = Some(Choice::Settings);
                            }
                        }
                    });
                });
            });
        self.choose(choice, ctx);
        if let Some(action) = action {
            self.handle(action, ctx);
        }
    }

    /// The View, Manage and Recent menus, from the right edge inwards.
    fn menus(&self, ui: &mut Ui, names: bool) -> Option<Choice> {
        fn short(button: Button<'_>, names: bool) -> Button<'_> {
            if names { button } else { button.icon_only() }
        }
        let mut choice = None;
        wiz_ui::button::menu(ui, short(Button::quiet(Icon::View, "View"), names), |ui| {
            ui.set_min_width(250.0);
            view_items(ui, &mut choice);
        });
        wiz_ui::button::menu(
            ui,
            short(Button::quiet(Icon::Settings, "Manage"), names),
            |ui| {
                ui.set_min_width(190.0);
                self.manage_items(ui, &mut choice);
            },
        );
        ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
            wiz_ui::button::menu(
                ui,
                short(Button::quiet(Icon::Recent, "Recent"), names),
                |ui| {
                    ui.set_min_width(190.0);
                    self.recent_items(ui, &mut choice);
                },
            );
        });
        choice
    }

    /// One menu with everything a small window has no room for.
    fn more(&self, ui: &mut Ui) -> Option<Choice> {
        let mut choice = None;
        wiz_ui::button::menu(ui, Button::icon(Icon::More, "More"), |ui| {
            ui.set_min_width(250.0);
            let room = ui.ctx().content_rect().height() - wiz_ui::header::HEIGHT - 24.0;
            egui::ScrollArea::vertical()
                .max_height(room)
                .min_scrolled_height(room)
                .show(ui, |ui| {
                    if ui
                        .add(Button::quiet(Icon::Settings, "Settings"))
                        .on_hover_text(SETTINGS_HINT)
                        .clicked()
                    {
                        choice = Some(Choice::Settings);
                        ui.close();
                    }
                    view_items(ui, &mut choice);
                    ui.separator();
                    self.manage_items(ui, &mut choice);
                    if !self.recent.is_empty() {
                        ui.separator();
                        let palette = wiz_ui::palette(ui.ctx());
                        ui.label(nav_label(palette, "Recent archives"));
                        self.recent_items(ui, &mut choice);
                    }
                });
        });
        choice
    }

    fn manage_items(&self, ui: &mut Ui, choice: &mut Option<Choice>) {
        let browser = self.browser.as_ref();
        let selection = browser.map_or(0, Browser::selection_count);
        let writable = browser.is_some_and(|browser| browser.loaded.edit_blocked.is_none());
        let can_edit = writable && browser.and_then(Browser::single_file).is_some();
        ui.label(nav_label(wiz_ui::palette(ui.ctx()), "Selected members"));
        for (button, item, enabled) in [
            (
                Button::quiet(Icon::Edit, "Rename…"),
                Action::Rename,
                writable && selection == 1,
            ),
            (Button::quiet(Icon::Edit, "Edit…"), Action::Edit, can_edit),
            (
                Button::quiet(Icon::Trash, "Delete…"),
                Action::Delete,
                writable && selection != 0,
            ),
        ] {
            if ui.add_enabled(enabled, button).clicked() {
                *choice = Some(Choice::Do(item));
                ui.close();
            }
        }
        ui.separator();
        if ui.add(Button::quiet(Icon::Lock, "Password…")).clicked() {
            *choice = Some(Choice::Do(Action::Password));
            ui.close();
        }
    }

    fn recent_items(&self, ui: &mut Ui, choice: &mut Option<Choice>) {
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
                *choice = Some(Choice::Open(path.clone()));
                ui.close();
            }
        }
    }

    fn choose(&mut self, choice: Option<Choice>, ctx: &egui::Context) {
        match choice {
            Some(Choice::Do(action)) => self.handle(action, ctx),
            Some(Choice::Open(path)) => self.open(path, ctx),
            Some(Choice::MakeDefault) => self.make_default(),
            Some(Choice::Settings) => self.open_settings(),
            None => {}
        }
    }

    fn open_settings(&mut self) {
        let mut settings = Settings::default();
        settings.error = self.defaults_error.clone();
        self.settings = Some(settings);
    }

    fn show_settings(&mut self, ctx: &egui::Context) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let mut chosen = self.create_defaults.clone();
        let (close, make_default) = settings.show(ctx, &self.capabilities, &mut chosen);
        // Kept only once it is on disk, so the window never shows a choice that will be lost.
        if chosen != self.create_defaults {
            let saved = match &self.settings_path {
                Some(path) => chosen.save(path),
                None => Err(anyhow::anyhow!("there is no folder for settings")),
            };
            match saved {
                Ok(()) => {
                    self.create_defaults = chosen;
                    self.defaults_error = None;
                    settings.error = None;
                }
                Err(error) => {
                    settings.error = Some(format!("Could not save creation defaults: {error:#}"));
                }
            }
            ctx.request_repaint();
        }
        if close || make_default {
            self.settings = None;
        }
        if make_default {
            self.make_default();
        }
    }

    /// Switch between the archive contents and the volume and recovery tools.
    fn tabs(&mut self, ui: &mut Ui, width: f32) {
        let available = self.dialog.is_none() && self.settings.is_none() && self.busy.is_none();
        ui.add_enabled_ui(available, |ui| {
            ui.horizontal(|ui| {
                let recovery = if width < 660.0 {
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
        let palette = wiz_ui::palette(ctx);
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
                mark(ui, Icon::Archive, 18.0, palette.muted, palette.accent);
                ui.add(
                    egui::Label::new(RichText::new(name.as_ref()).size(17.0).strong()).truncate(),
                )
                .on_hover_text(browser.loaded.archive.display().to_string());
                ui.label(
                    RichText::new(format!("{files} files  ·  {} unpacked", size(bytes)))
                        .small()
                        .color(palette.muted),
                );
                if selection > 0 {
                    ui.label(
                        RichText::new(format!("{selection} selected"))
                            .small()
                            .color(palette.accent),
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
        let frame = section_card(palette);
        let frame = if hovered {
            frame.stroke(Stroke::new(1.0_f32, palette.accent))
        } else {
            frame
        };
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                mark(ui, Icon::Archive, 31.0, palette.muted, palette.accent);
                ui.vertical(|ui| {
                    ui.heading(RichText::new("Drop files or folders here").size(21.0).strong());
                    ui.label(RichText::new("Drop one archive to open it. Drop source files or folders to create an archive.").color(palette.muted));
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if icon_button(ui, Icon::Open, RichText::new("Open archive…"), enabled, false).clicked() {
                    self.handle(Action::Open, ctx);
                }
                if icon_button(ui, Icon::Create, RichText::new("Create archive…").strong(), enabled, true).clicked() {
                    self.handle(Action::Create, ctx);
                }
            });
        });
    }

    fn recovery(&mut self, ui: &mut Ui) {
        let palette = wiz_ui::palette(ui.ctx());
        ui.horizontal(|ui| {
            mark(ui, Icon::Recovery, 24.0, OCHRE, palette.muted);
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
                section_card(palette).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if icon_button(ui, icon, RichText::new(title).strong(), enabled, false)
                        .clicked()
                    {
                        action = Some(mode);
                    }
                    ui.label(RichText::new(description).small().color(palette.muted));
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
        let palette = wiz_ui::palette(ui.ctx());
        let mut reveal = None;
        if let Some(shown) = &self.reveal
            && let Ok(result) = shown.try_recv()
        {
            self.reveal = None;
            if let Err(error) = result {
                self.notice = Some(Notice::Error(format!(
                    "Could not show it in the file manager — {error}"
                )));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(busy) = &self.busy {
                let snapshot = busy.progress.snapshot();
                ui.spinner();
                ui.label(
                    RichText::new(busy.label)
                        .small()
                        .color(palette.accent)
                        .strong(),
                );
                if let Some(fraction) = snapshot.fraction() {
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(160.0)
                            .desired_height(8.0)
                            .fill(palette.accent),
                    );
                    ui.label(
                        RichText::new(format!("{:.0}%", fraction * 100.0))
                            .small()
                            .color(palette.muted),
                    );
                }
                return;
            }
            match &self.notice {
                Some(Notice::Info(message)) => {
                    mark(ui, Icon::Check, 13.0, SUCCESS, SUCCESS);
                    ui.add(
                        egui::Label::new(RichText::new(message).small().color(SUCCESS)).truncate(),
                    )
                    .on_hover_text(message);
                }
                Some(Notice::Saved(message, path)) => {
                    mark(ui, Icon::Check, 13.0, SUCCESS, SUCCESS);
                    ui.add(
                        egui::Label::new(RichText::new(message).small().color(SUCCESS)).truncate(),
                    )
                    .on_hover_text(format!("{message}\n{}", path.display()));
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
                    ui.label(RichText::new("Ready").small().color(palette.muted));
                }
            }
        });
        if let Some(path) = reveal {
            self.reveal = Some(jobs::reveal(&path, ui.ctx().clone()));
        }
    }

    /// A centred card with the phase, a bar, bytes, speed, time left and a Cancel button.
    fn show_progress(&mut self, ctx: &egui::Context) {
        let palette = wiz_ui::palette(ctx);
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
            .frame(dialog_frame(palette))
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
                            .color(palette.muted),
                    );
                    if let Some(fraction) = snapshot.fraction() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0}%", fraction * 100.0))
                                    .strong()
                                    .color(palette.text),
                            );
                        });
                    }
                });
                ui.add_space(8.0);
                let bar = match snapshot.fraction() {
                    Some(fraction) => egui::ProgressBar::new(fraction),
                    None => egui::ProgressBar::new(0.0).animate(true),
                };
                ui.add(bar.desired_height(10.0).fill(palette.accent));
                ui.add_space(6.0);
                ui.label(
                    RichText::new(progress_detail(snapshot, busy.phase.1.elapsed()))
                        .small()
                        .color(palette.muted),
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
        let palette = wiz_ui::palette(ctx);
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let enabled = self.busy.is_none();
        let mut action = FormAction::None;
        let question = wiz_ui::Dialog::new(dialog.title(), "")
            .yes(dialog.answer())
            .icon(dialog.icon())
            .width(520.0)
            .ready(dialog.ready(enabled))
            .busy(!enabled)
            // A stray click or Esc must not discard the edits in a working copy.
            .keep_open(dialog.holds_work());
        let question = if dialog.destroys() {
            question.danger()
        } else {
            question
        };
        let answer = question.show_with(ctx, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                action = dialog.show(ui, &self.capabilities, enabled);
            });
            if let Some(busy) = &self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(busy.label).small().color(palette.muted));
                });
            }
        });
        match answer {
            Some(false) => return,
            Some(true) => {
                let primary = dialog.primary(enabled, &self.create_defaults);
                if !matches!(primary, FormAction::None) {
                    action = primary;
                }
            }
            None => {}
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
        if self.busy.is_some() || self.settings.is_some() {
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
        if self.busy.is_some() || self.dialog.is_some() || self.settings.is_some() {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Comma)) {
            self.open_settings();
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

    fn make_default(&mut self) {
        self.notice = Some(match crate::defaults::make_default() {
            Ok(message) => Notice::Info(message),
            Err(error) => Notice::Error(format!("{error:#}")),
        });
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.update_task(&ctx);
        self.update_estimate();
        self.handle_drop(&ctx);
        self.shortcuts(&ctx);
        if self.busy.is_some() && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        let palette = wiz_ui::palette(&ctx);
        let width = ui.available_width();
        self.header(ui, &ctx);
        egui::Panel::top("zipwiz_tabs")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(palette.bg)
                    .inner_margin(Margin::symmetric(14, 6)),
            )
            .show_inside(ui, |ui| self.tabs(ui, width));
        egui::Panel::bottom("zipwiz_status")
            .frame(
                Frame::new()
                    .fill(palette.panel)
                    .stroke(Stroke::new(1.0_f32, palette.line))
                    .inner_margin(Margin::symmetric(12, 4)),
            )
            .show_inside(ui, |ui| self.footer(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.bg)
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show_inside(ui, |ui| match self.page {
                Page::Contents => self.contents(ui, &ctx),
                Page::Recovery => self.recovery(ui),
            });
        self.show_dialog(&ctx);
        self.show_settings(&ctx);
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

    fn frame(
        desktop: &mut Desktop,
        ctx: &egui::Context,
        width: f32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 430.0),
            )),
            events,
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        ctx.run_ui(input, |ui| eframe::App::ui(desktop, ui, &mut frame))
    }

    /// The names of the controls on screen, and where each one is.
    fn named(output: egui::FullOutput) -> Vec<(String, egui::accesskit::Rect)> {
        let tree = output.platform_output.accesskit_update.expect("a tree");
        tree.nodes
            .into_iter()
            .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.bounds()?)))
            .collect()
    }

    fn click(desktop: &mut Desktop, ctx: &egui::Context, width: f32, name: &str) {
        let controls = named(frame(desktop, ctx, width, vec![]));
        let (_, place) = controls
            .iter()
            .find(|(label, _)| label == name)
            .unwrap_or_else(|| panic!("no {name} in {controls:?}"));
        let pos = egui::pos2(
            ((place.x0 + place.x1) * 0.5) as f32,
            ((place.y0 + place.y1) * 0.5) as f32,
        );
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = egui::Event::PointerMoved(pos);
        frame(desktop, ctx, width, vec![moved, button(true)]);
        frame(desktop, ctx, width, vec![button(false)]);
    }

    /// The buttons of the header and the row below it stay apart at every width.
    #[test]
    fn header_buttons_stay_apart() {
        let ctx = egui::Context::default();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        let mut frame = eframe::Frame::_new_kittest();
        for width in (490..=1300).step_by(5) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, 540.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| eframe::App::ui(&mut desktop, ui, &mut frame));
            let buttons: Vec<egui::Rect> = ctx.viewport(|viewport| {
                let layers = viewport.prev_pass.widgets.layers();
                layers
                    .flat_map(|(_, widgets)| widgets)
                    .filter(|widget| {
                        widget.sense.senses_click()
                            && !widget.sense.senses_drag()
                            // The edges that resize the window are lower than any button.
                            && widget.rect.height() > 20.0
                            && widget.rect.bottom() < 2.0 * wiz_ui::header::HEIGHT
                    })
                    .map(|widget| widget.rect)
                    .collect()
            });
            // Five actions, three window buttons, two tabs, and More or Settings and three menus.
            let expected = if (width as f32) < MENUS_IN_HEADER {
                11
            } else {
                14
            };
            assert!(buttons.len() >= expected, "{width}: {buttons:?}");
            for (index, a) in buttons.iter().enumerate() {
                assert!(
                    a.left() >= 0.0 && a.right() <= width as f32,
                    "{width}: {a:?}"
                );
                for b in &buttons[index + 1..] {
                    let apart = !a.expand(0.9).intersects(b.expand(0.9));
                    assert!(apart, "{width}: {a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn a_small_window_reaches_every_action_through_more() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        desktop.recent.push_back(PathBuf::from("example.zwz"));
        for width in [490.0, MENUS_IN_HEADER - 1.0] {
            click(&mut desktop, &ctx, width, "More");
            let controls = named(frame(&mut desktop, &ctx, width, vec![]));
            for expected in [
                "Create",
                "Open",
                "Extract",
                "Add",
                "Test",
                "Settings",
                "Make ZipWiz the default for archives",
                "Rename…",
                "Edit…",
                "Delete…",
                "Password…",
                "example.zwz",
            ] {
                assert!(
                    controls.iter().any(|(label, _)| label == expected),
                    "{width}: {expected} is missing"
                );
            }
            click(&mut desktop, &ctx, width, "More");
        }
        click(&mut desktop, &ctx, 490.0, "More");
        click(&mut desktop, &ctx, 490.0, "Settings");
        assert!(desktop.settings.is_some());
    }

    #[test]
    fn saved_choices_start_every_new_archive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        CreateDefaults {
            format: "zip".into(),
            preset: zipwiz_model::Preset::Maximum,
        }
        .save(&path)
        .unwrap();
        let ctx = egui::Context::default();
        let inputs = vec![PathBuf::from("example.txt")];
        let launch = Launch::Compress(inputs.clone());
        let mut desktop = Desktop::with_settings_path(&ctx, launch, Some(path));
        let started_with_them = |desktop: &mut Desktop| {
            let Some(Dialog::Create(form)) = desktop.dialog.take() else {
                panic!("expected Create")
            };
            let options = form.options();
            assert_eq!(options.format.as_deref(), Some("zip"));
            assert_eq!(options.preset, zipwiz_model::Preset::Maximum);
            assert!(options.password.is_none());
        };
        started_with_them(&mut desktop);
        desktop.handle(Action::Create, &ctx);
        started_with_them(&mut desktop);
        desktop.prepare_dropped(inputs.clone());
        started_with_them(&mut desktop);
        // Files dropped while an archive is open, then "Create new archive".
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "text").unwrap();
        let archive = dir.path().join("open.zip");
        zipwiz_engine::create(&archive, &[file], &Options::default()).unwrap();
        let job = Job::Open(archive, Options::default());
        let (reply, _) = jobs::start(job, ctx.clone()).unwrap();
        let Ok(Output::Archive(loaded, _)) = reply.recv().unwrap() else {
            panic!("the archive did not open")
        };
        desktop.browser = Some(Browser::new(loaded));
        desktop.prepare_dropped(inputs);
        let mut dropped = desktop.dialog.take().expect("a question");
        let FormAction::Replace(next) = dropped.primary(true, &desktop.create_defaults) else {
            panic!("expected another dialog")
        };
        desktop.dialog = Some(next);
        started_with_them(&mut desktop);
    }

    #[test]
    fn a_choice_in_settings_is_saved_and_damage_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "not settings").unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, Some(path.clone()));
        assert!(matches!(desktop.notice, Some(Notice::Error(_))));
        desktop.open_settings();
        // The window slides in.
        for _ in 0..30 {
            frame(&mut desktop, &ctx, 900.0, vec![]);
        }
        click(&mut desktop, &ctx, 900.0, "Maximum");
        let saved = CreateDefaults::load(&path, &desktop.capabilities).unwrap();
        assert_eq!(saved.preset, zipwiz_model::Preset::Maximum);
        assert_eq!(saved, desktop.create_defaults);
        assert!(desktop.defaults_error.is_none());
    }

    #[test]
    fn command_comma_opens_settings_and_escape_returns_to_the_previous_view() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut desktop = Desktop::with_settings_path(&ctx, Launch::Empty, None);
        desktop.page = Page::Recovery;
        let key = |key, modifiers| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        let comma = key(Key::Comma, egui::Modifiers::COMMAND);
        frame(&mut desktop, &ctx, 490.0, comma);
        assert!(desktop.settings.is_some());
        for _ in 0..30 {
            frame(&mut desktop, &ctx, 490.0, vec![]);
        }
        let controls = named(frame(&mut desktop, &ctx, 490.0, vec![]));
        for expected in [
            "Close",
            "Search settings",
            "Archive creation",
            "File associations",
        ] {
            let (_, place) = controls
                .iter()
                .find(|(label, _)| label == expected)
                .unwrap_or_else(|| panic!("{expected} is missing: {controls:?}"));
            assert!(
                place.x0 >= 0.0 && place.y0 >= 0.0 && place.x1 <= 490.0 && place.y1 <= 430.0,
                "{expected} leaves the smallest window: {place:?}"
            );
        }
        let escape = key(Key::Escape, egui::Modifiers::NONE);
        frame(&mut desktop, &ctx, 490.0, escape);
        assert!(desktop.settings.is_none());
        assert!(desktop.page == Page::Recovery);
    }
}
