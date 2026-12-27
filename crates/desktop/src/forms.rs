use crate::app::{ERROR, OCHRE, icon_button};
use crate::icons::Icon;
use crate::jobs::{ArchiveStamp, Job, WorkingCopy, reveal};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use wiz_base::size::size;
use zipwiz_model::{Capability, Options, Preset};

fn choose_archive(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter(
            "Common archives",
            &[
                "zwz", "zip", "7z", "rar", "tar", "gz", "gzip", "zst", "zstd", "xz", "bz2",
                "bzip2", "tgz", "tbz", "tbz2", "txz", "tzst",
            ],
        )
        .add_filter("All files", &["*"])
        .pick_file()
}

pub(crate) fn pick_archive() -> Option<PathBuf> {
    choose_archive("Open an archive")
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn archive_name(path: &Path) -> String {
    let name = file_name(path);
    for extension in [
        ".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2", ".tar.lz4", ".tar.br",
    ] {
        if name.to_ascii_lowercase().ends_with(extension) && name.len() > extension.len() {
            return name[..name.len() - extension.len()].to_owned();
        }
    }
    path.file_stem()
        .filter(|name| !name.is_empty())
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn extract_name(path: &Path) -> String {
    format!("{} extracted", archive_name(path))
}

fn password_box(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.label(RichText::new(label).strong());
    let edit = wiz_ui::text_edit(ui, value)
        .password(true)
        .hint_text(hint)
        .desired_width(ui.available_width().min(330.0));
    ui.add(edit);
}

fn has_password(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

fn choose_inputs(ui: &mut egui::Ui, inputs: &mut Vec<PathBuf>) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if icon_button(ui, Icon::Add, RichText::new("Add files…"), true, false).clicked()
            && let Some(paths) = rfd::FileDialog::new()
                .set_title("Choose files")
                .pick_files()
        {
            for path in paths {
                if !inputs.contains(&path) {
                    inputs.push(path);
                    changed = true;
                }
            }
        }
        if icon_button(ui, Icon::Folder, RichText::new("Add folder…"), true, false).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Choose folder")
                .pick_folder()
            && !inputs.contains(&path)
        {
            inputs.push(path);
            changed = true;
        }
    });
    let mut remove = None;
    egui::ScrollArea::vertical()
        .id_salt("zipwiz-dialog-inputs")
        .max_height(67.0)
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 18.0;
            ui.spacing_mut().item_spacing.y = 3.0;
            for (index, path) in inputs.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("Remove")
                        .on_hover_text("Remove input from this list")
                        .clicked()
                    {
                        remove = Some(index);
                    }
                    ui.add(egui::Label::new(file_name(path)).truncate())
                        .on_hover_text(path.display().to_string());
                });
            }
        });
    if let Some(index) = remove {
        inputs.remove(index);
        changed = true;
    }
    changed
}

fn show_path(ui: &mut egui::Ui, path: Option<&Path>, placeholder: &str) {
    let label = path.map_or_else(|| placeholder.to_owned(), |path| path.display().to_string());
    ui.label(RichText::new(label).color(wiz_ui::palette(ui.ctx()).muted));
}

pub(crate) struct CreateForm {
    pub inputs: Vec<PathBuf>,
    format: String,
    effort: u8,
    password: String,
    repeat: String,
    pub estimate: Option<zipwiz_engine::Estimate>,
    pub estimate_error: Option<String>,
    needs_estimate: bool,
}

impl CreateForm {
    pub(crate) fn new(inputs: Vec<PathBuf>) -> Self {
        Self {
            inputs,
            format: "zwz".into(),
            effort: 1,
            password: String::new(),
            repeat: String::new(),
            estimate: None,
            estimate_error: None,
            needs_estimate: true,
        }
    }

    pub(crate) fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let original_len = self.inputs.len();
        for path in paths {
            if !self.inputs.contains(&path) {
                self.inputs.push(path);
            }
        }
        if self.inputs.len() != original_len {
            self.update_estimate();
        }
    }

    fn options(&self) -> Options {
        let preset = match self.effort {
            0 => Preset::Quick,
            2 => Preset::Maximum,
            _ => Preset::Standard,
        };
        Options {
            preset,
            password: has_password(&self.password),
            format: Some(self.format.clone()),
            ..Options::default()
        }
    }

    /// Nothing opens a new archive whose password was mistyped, so it is typed twice.
    fn passwords_match(&self) -> bool {
        self.password == self.repeat
    }

    fn update_estimate(&mut self) {
        self.estimate = None;
        self.estimate_error = None;
        self.needs_estimate = true;
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        capabilities: &[Capability],
        can_start: bool,
    ) -> FormAction {
        ui.label(RichText::new("Source files & folders").strong());
        if choose_inputs(ui, &mut self.inputs) {
            self.update_estimate();
        }
        ui.separator();
        let old_format = self.format.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Format").strong());
            egui::ComboBox::from_id_salt("write-format")
                .selected_text(format_label(&self.format))
                .show_ui(ui, |ui| {
                    for capability in capabilities.iter().filter(|row| row.create) {
                        ui.selectable_value(
                            &mut self.format,
                            capability.format.clone(),
                            format_label(&capability.format),
                        )
                        .on_hover_text(&capability.backend);
                    }
                });
        });
        if old_format != self.format {
            self.password.clear();
            self.repeat.clear();
            self.update_estimate();
        }
        let supports_password = capabilities
            .iter()
            .any(|row| row.format == self.format && row.create && row.password);
        if supports_password {
            let heading = if self.password.is_empty() {
                "Password protection (optional)"
            } else {
                "Password protection enabled"
            };
            egui::CollapsingHeader::new(RichText::new(heading).color(OCHRE))
                .id_salt("create-password")
                .show(ui, |ui| {
                    password_box(ui, "Password", &mut self.password, "Enter a password");
                    let label = "Repeat password";
                    password_box(ui, label, &mut self.repeat, "Enter it again");
                });
            // Outside the section, so it shows when the section is closed.
            if !self.passwords_match() {
                ui.label(RichText::new("The two passwords differ.").color(ERROR));
            }
        }
        ui.separator();
        self.effort_control(ui);
        self.estimate_summary(ui);
        // Estimates run beside other work and never block creating the archive.
        let _ = can_start;
        if self.format == "zwz" && !self.inputs.is_empty() && self.needs_estimate {
            self.needs_estimate = false;
            return FormAction::Estimate(self.inputs.clone(), self.options());
        }
        FormAction::None
    }

    /// One step: choose where to save, then create. The save dialog opens beside the sources.
    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        let ready = can_start && !self.inputs.is_empty() && self.passwords_match();
        if !primary_button(ui, Icon::Create, "Create archive…", ready) {
            return FormAction::None;
        }
        let name = self
            .inputs
            .first()
            .map_or_else(|| "archive".into(), |path| archive_name(path));
        let mut dialog = rfd::FileDialog::new()
            .set_title("Save the new archive")
            .set_file_name(format!("{name}.{}", self.format));
        if let Some(folder) = source_folder(&self.inputs) {
            dialog = dialog.set_directory(folder);
        }
        match dialog.save_file() {
            Some(path) => FormAction::CloseAndRun(Job::Create(
                add_suffix(path, &self.format),
                self.inputs.clone(),
                self.options(),
            )),
            None => FormAction::None,
        }
    }

    fn effort_control(&mut self, ui: &mut egui::Ui) {
        const PRESETS: [(&str, &str); 3] = [
            ("Quick", "Prioritize creation speed"),
            ("Standard", "Balance archive size and creation time"),
            ("Maximum", "Spend more effort reducing archive size"),
        ];
        let palette = wiz_ui::palette(ui.ctx());
        let label = ui.label(RichText::new("Compression effort").strong()).id;
        let before = self.effort;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 150.0).clamp(100.0, 325.0);
            ui.add(wiz_ui::Slider::new(&mut self.effort, 0..=2).width(width))
                .labelled_by(label)
                .on_hover_text("Compression effort. Use the arrow keys or choose a preset below.");
            let position = PRESETS[usize::from(self.effort)].0;
            ui.label(RichText::new(position).color(palette.accent).strong());
        });
        ui.horizontal_wrapped(|ui| {
            for (position, (name, description)) in (0u8..=2).zip(PRESETS) {
                let selected = position == self.effort;
                let label = if selected {
                    RichText::new(name).color(palette.accent).strong()
                } else {
                    RichText::new(name)
                };
                if ui
                    .add(egui::Button::new(label).small().selected(selected))
                    .on_hover_text(description)
                    .clicked()
                {
                    self.effort = position;
                }
            }
        });
        if before != self.effort {
            self.update_estimate();
        }
    }

    fn estimate_summary(&self, ui: &mut egui::Ui) {
        let palette = wiz_ui::palette(ui.ctx());
        let Some(estimate) = &self.estimate else {
            let (message, color) = if let Some(error) = &self.estimate_error {
                (error.as_str(), ERROR)
            } else if self.format == "zwz" {
                (
                    "Estimated size and codec time use a bounded sample of your files.",
                    palette.muted,
                )
            } else {
                (
                    "Sample estimates are available for the native .zwz format.",
                    palette.muted,
                )
            };
            ui.label(RichText::new(message).small().color(color));
            return;
        };
        egui::Frame::new()
            .fill(palette.surface)
            .stroke(egui::Stroke::new(1.0_f32, palette.line))
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if estimate.input_bytes > 0 {
                    let saving = (1.0
                        - estimate.estimated_bytes as f64 / estimate.input_bytes as f64)
                        * 100.0;
                    let change = if saving < 0.0 { "larger" } else { "smaller" };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("≈ {} payload", size(estimate.estimated_bytes)))
                                .color(palette.accent)
                                .strong(),
                        );
                        ui.label(format!(
                            "{:.1}% {change}  ·  ≈ {} ms codec time",
                            saving.abs(),
                            estimate.estimated_ms
                        ));
                    });
                }
                ui.label(
                    RichText::new(format!(
                        "Sampled {} of {}. Headers, encryption and file I/O add overhead.",
                        size(estimate.sample_bytes),
                        size(estimate.input_bytes)
                    ))
                    .small()
                    .color(palette.muted),
                );
                egui::CollapsingHeader::new(
                    RichText::new("Estimate details")
                        .small()
                        .color(palette.accent),
                )
                .show(ui, |ui| {
                    for note in &estimate.notes {
                        ui.label(RichText::new(note).small().color(palette.muted));
                    }
                });
            });
    }
}

/// The folder that holds the first source, where a new archive is usually wanted.
fn source_folder(inputs: &[PathBuf]) -> Option<PathBuf> {
    inputs
        .first()
        .and_then(|path| path.parent())
        .filter(|folder| !folder.as_os_str().is_empty() && folder.is_dir())
        .map(Path::to_owned)
}

/// The main action of a dialog, drawn in the same place and style in every dialog.
pub(crate) fn primary_button(ui: &mut egui::Ui, icon: Icon, label: &str, enabled: bool) -> bool {
    icon_button(ui, icon, RichText::new(label).strong(), enabled, true).clicked()
}

fn add_suffix(path: PathBuf, extension: &str) -> PathBuf {
    let suffix = format!(".{extension}");
    if path
        .as_os_str()
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(&suffix)
    {
        path
    } else {
        let mut path = path.into_os_string();
        path.push(suffix);
        path.into()
    }
}

fn format_label(format: &str) -> String {
    if format == "zwz" {
        "ZipWiz (.zwz)".into()
    } else {
        format!(".{format}")
    }
}

pub(crate) struct ExtractForm {
    archives: Vec<PathBuf>,
    selection: Vec<String>,
    parent: Option<PathBuf>,
    password: String,
}

impl ExtractForm {
    pub(crate) fn new(archives: Vec<PathBuf>, selection: Vec<String>, password: String) -> Self {
        let parent = archives
            .first()
            .and_then(|path| path.parent())
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_owned);
        Self {
            archives,
            selection,
            parent,
            password,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        ui.label(if self.selection.is_empty() {
            format!(
                "Restore all members from {} archive(s).",
                self.archives.len()
            )
        } else {
            format!(
                "Restore {} selected members or folders.",
                self.selection.len()
            )
        });
        if ui.button("Choose parent folder…").clicked()
            && let Some(parent) = rfd::FileDialog::new()
                .set_title("Choose extraction parent folder")
                .pick_folder()
        {
            self.parent = Some(parent);
        }
        show_path(
            ui,
            self.parent.as_deref(),
            "Choose the parent folder for the restored files.",
        );
        if let Some(parent) = &self.parent {
            for archive in self.archives.iter().take(5) {
                ui.label(
                    RichText::new(parent.join(extract_name(archive)).display().to_string())
                        .color(wiz_ui::palette(ui.ctx()).muted),
                );
            }
            if self.archives.len() > 5 {
                ui.label(
                    RichText::new(format!("And {} further folders.", self.archives.len() - 5))
                        .color(wiz_ui::palette(ui.ctx()).muted),
                );
            }
        }
        ui.label("Each archive gets a new folder. Existing folders are preserved.");
        password_box(
            ui,
            "Password",
            &mut self.password,
            "Only if the archive is protected",
        );
        let _ = can_start;
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        if primary_button(
            ui,
            Icon::Extract,
            "Extract",
            can_start && self.parent.is_some(),
        ) && let Some(parent) = &self.parent
        {
            let requests = self
                .archives
                .iter()
                .map(|archive| (archive.clone(), parent.join(extract_name(archive))))
                .collect();
            let options = Options {
                password: has_password(&self.password),
                ..Options::default()
            };
            return FormAction::CloseAndRun(Job::Extract(
                requests,
                self.selection.clone(),
                options,
            ));
        }
        FormAction::None
    }
}

pub(crate) struct OpenForm {
    pub archive: Option<PathBuf>,
    password: String,
}

impl OpenForm {
    pub(crate) fn new(archive: Option<PathBuf>) -> Self {
        Self {
            archive,
            password: String::new(),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        if ui.button("Choose archive…").clicked()
            && let Some(path) = pick_archive()
        {
            self.archive = Some(path);
        }
        show_path(
            ui,
            self.archive.as_deref(),
            "Choose the archive you want to open.",
        );
        password_box(
            ui,
            "Password",
            &mut self.password,
            "Only if the archive is protected",
        );
        let _ = can_start;
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        if primary_button(ui, Icon::Open, "Open", can_start && self.archive.is_some())
            && let Some(archive) = &self.archive
        {
            return FormAction::CloseAndRun(Job::Open(
                archive.clone(),
                Options {
                    password: has_password(&self.password),
                    ..Options::default()
                },
            ));
        }
        FormAction::None
    }
}

pub(crate) struct ChangeForm {
    pub archive: PathBuf,
    pub options: Options,
    pub add: Vec<PathBuf>,
    pub remove: Vec<String>,
    pub stamp: ArchiveStamp,
}

impl ChangeForm {
    pub(crate) fn add_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if !self.add.contains(&path) {
                self.add.push(path);
            }
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        show_path(ui, Some(&self.archive), "");
        if self.remove.is_empty() {
            ui.label("The archive will be rewritten with these additional files or folders.");
            choose_inputs(ui, &mut self.add);
        } else {
            ui.label(format!(
                "Remove {} selected members or folders from this archive?",
                self.remove.len()
            ));
            egui::ScrollArea::vertical()
                .max_height(125.0)
                .show(ui, |ui| {
                    for member in &self.remove {
                        ui.label(RichText::new(member).color(wiz_ui::palette(ui.ctx()).muted));
                    }
                });
        }
        let _ = can_start;
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        let (icon, label) = if self.remove.is_empty() {
            (Icon::Add, "Add to archive")
        } else {
            (Icon::Trash, "Remove from archive")
        };
        let ready = can_start && (!self.add.is_empty() || !self.remove.is_empty());
        if primary_button(ui, icon, label, ready) {
            return FormAction::CloseAndRun(Job::Update(
                self.archive.clone(),
                self.add.clone(),
                self.remove.clone(),
                self.options.clone(),
                self.stamp,
            ));
        }
        FormAction::None
    }
}

pub(crate) struct RenameForm {
    archive: PathBuf,
    from: String,
    to: String,
    options: Options,
    stamp: ArchiveStamp,
}

impl RenameForm {
    pub(crate) fn new(
        archive: PathBuf,
        from: String,
        options: Options,
        stamp: ArchiveStamp,
    ) -> Self {
        Self {
            archive,
            to: from.clone(),
            from,
            options,
            stamp,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        show_path(ui, Some(&self.archive), "");
        ui.label(RichText::new(format!("From {}", self.from)).strong());
        ui.label("New path in archive");
        let text = wiz_ui::text_edit(ui, &mut self.to).desired_width(350.0);
        ui.add(text);
        ui.label("Use / between folders. Renaming a folder moves its entire subtree.");
        let changed = self.from != self.to;
        let validation = changed
            .then(|| zipwiz_model::member_path(&self.to))
            .transpose();
        if let Err(error) = &validation {
            ui.label(RichText::new(error.to_string()).color(egui::Color32::LIGHT_RED));
        }
        let _ = can_start;
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        let changed = self.from != self.to;
        let valid = !changed || zipwiz_model::member_path(&self.to).is_ok();
        if primary_button(ui, Icon::Edit, "Rename", can_start && changed && valid) {
            return FormAction::KeepAndRun(Job::Rename(
                self.archive.clone(),
                self.from.clone(),
                self.to.clone(),
                self.options.clone(),
                self.stamp,
            ));
        }
        FormAction::None
    }
}

pub(crate) struct EditForm {
    pub archive: PathBuf,
    pub member: String,
    pub options: Options,
    pub working: Option<WorkingCopy>,
    stamp: ArchiveStamp,
    replacement: Option<PathBuf>,
    reveal: Option<Receiver<std::io::Result<()>>>,
    error: Option<String>,
}

impl EditForm {
    pub(crate) fn new(
        archive: PathBuf,
        member: String,
        options: Options,
        stamp: ArchiveStamp,
    ) -> Self {
        Self {
            archive,
            member,
            options,
            working: None,
            stamp,
            replacement: None,
            reveal: None,
            error: None,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        if let Some(shown) = &self.reveal
            && let Ok(result) = shown.try_recv()
        {
            self.reveal = None;
            self.error = result
                .err()
                .map(|error| format!("Could not show the working copy — {error}"));
        }
        ui.label(RichText::new(&self.member).strong());
        ui.label("Make an isolated working copy and edit it with an application you choose, or select a finished replacement file.");
        if let Some(copy) = &self.working {
            show_path(ui, Some(&copy.file), "");
            if ui.button("Reveal working copy").clicked() {
                self.reveal = Some(reveal(&copy.file, ui.ctx().clone()));
            }
        } else if ui
            .add_enabled(can_start, egui::Button::new("Prepare working copy"))
            .clicked()
        {
            return FormAction::KeepAndRun(Job::StageEdit(
                self.archive.clone(),
                self.member.clone(),
                self.options.clone(),
                self.stamp,
            ));
        }
        if ui.button("Choose replacement file…").clicked()
            && let Some(file) = rfd::FileDialog::new()
                .set_title("Choose replacement file")
                .pick_file()
        {
            self.replacement = Some(file);
        }
        let replacement = self
            .replacement
            .as_ref()
            .or_else(|| self.working.as_ref().map(|copy| &copy.file));
        show_path(
            ui,
            replacement.map(PathBuf::as_path),
            "Prepare a working copy or choose a replacement.",
        );
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(egui::Color32::LIGHT_RED));
        }
        ui.label("Save back replaces this member in the archive. Close the editor first.");
        if self.working.is_some() {
            ui.label(
                RichText::new("Cancel closes this dialog and discards the temporary working copy.")
                    .color(wiz_ui::palette(ui.ctx()).muted),
            );
        }
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        let replacement = self
            .replacement
            .as_ref()
            .or_else(|| self.working.as_ref().map(|copy| &copy.file));
        if primary_button(
            ui,
            Icon::Edit,
            "Save back to archive",
            can_start && replacement.is_some(),
        ) && let Some(replacement) = replacement
        {
            return FormAction::KeepAndRun(Job::SaveEdit(
                self.archive.clone(),
                self.member.clone(),
                replacement.clone(),
                self.options.clone(),
                self.stamp,
            ));
        }
        FormAction::None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryMode {
    Split,
    Join,
    Protect,
    Repair,
}

impl RecoveryMode {
    fn title(self) -> &'static str {
        match self {
            Self::Split => "Split into volumes",
            Self::Join => "Join volumes",
            Self::Protect => "Make recovery data",
            Self::Repair => "Repair archive",
        }
    }

    fn source_label(self) -> &'static str {
        match self {
            Self::Join => "Volume manifest",
            _ => "Archive",
        }
    }

    fn output_name(self) -> &'static str {
        match self {
            Self::Split => "archive.zwv",
            Self::Join => "joined.zwz",
            Self::Protect => "archive.zwr",
            Self::Repair => "repaired.zwz",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Split => {
                "Write a volume manifest and sized parts beside it. Optional parity covers missing or damaged parts within its limit."
            }
            Self::Join => {
                "Read a manifest and adjacent parts, verify their bytes and write a separate archive."
            }
            Self::Protect => "Write a sidecar to repair recoverable damage to this archive later.",
            Self::Repair => {
                "Use a recovery sidecar to write a verified repaired copy at a new path."
            }
        }
    }
}

pub(crate) struct RecoveryForm {
    mode: RecoveryMode,
    archive: Option<PathBuf>,
    sidecar: Option<PathBuf>,
    output: Option<PathBuf>,
    mib: u64,
    parity: bool,
}

impl RecoveryForm {
    pub(crate) fn new(mode: RecoveryMode, archive: Option<PathBuf>) -> Self {
        Self {
            mode,
            archive,
            sidecar: None,
            output: None,
            mib: if mode == RecoveryMode::Protect { 4 } else { 64 },
            parity: false,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        ui.label(RichText::new(self.mode.description()).color(wiz_ui::palette(ui.ctx()).muted));
        if ui
            .button(format!(
                "Choose {}…",
                self.mode.source_label().to_lowercase()
            ))
            .clicked()
        {
            let path = if self.mode == RecoveryMode::Join {
                rfd::FileDialog::new()
                    .set_title("Choose volume manifest")
                    .pick_file()
            } else {
                choose_archive("Choose archive for recovery operation")
            };
            if let Some(path) = path {
                self.archive = Some(path);
            }
        }
        show_path(ui, self.archive.as_deref(), "Choose input.");
        if self.mode == RecoveryMode::Repair {
            if ui.button("Choose recovery sidecar…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose recovery sidecar")
                    .pick_file()
            {
                self.sidecar = Some(path);
            }
            show_path(
                ui,
                self.sidecar.as_deref(),
                "Choose the sidecar created for this archive.",
            );
        }
        if ui.button("Choose new output path…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title(self.mode.title())
                .set_file_name(self.mode.output_name())
                .save_file()
        {
            self.output = Some(path);
        }
        show_path(ui, self.output.as_deref(), "Choose output.");
        if matches!(self.mode, RecoveryMode::Split | RecoveryMode::Protect) {
            let label = if self.mode == RecoveryMode::Split {
                "Size per volume (MiB)"
            } else {
                "Recovery block (MiB)"
            };
            let limit = if self.mode == RecoveryMode::Split {
                1_048_576
            } else {
                64
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(label);
                ui.add(
                    egui::DragValue::new(&mut self.mib)
                        .range(1..=limit)
                        .speed(1),
                );
            });
        }
        if self.mode == RecoveryMode::Split {
            wiz_ui::checkbox(ui, &mut self.parity, "Include parity parts");
        }
        let _ = can_start;
        FormAction::None
    }

    fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        let ready = can_start
            && self.archive.is_some()
            && self.output.is_some()
            && (self.mode != RecoveryMode::Repair || self.sidecar.is_some());
        if primary_button(ui, Icon::Recovery, self.mode.title(), ready)
            && let (Some(archive), Some(output)) = (&self.archive, &self.output)
        {
            let bytes = self.mib << 20;
            let job = match self.mode {
                RecoveryMode::Split => {
                    Job::Split(archive.clone(), output.clone(), bytes, self.parity)
                }
                RecoveryMode::Join => Job::Join(archive.clone(), output.clone()),
                RecoveryMode::Protect => Job::Protect(archive.clone(), output.clone(), bytes),
                RecoveryMode::Repair => {
                    let Some(sidecar) = &self.sidecar else {
                        return FormAction::None;
                    };
                    Job::Repair(archive.clone(), sidecar.clone(), output.clone())
                }
            };
            return FormAction::CloseAndRun(job);
        }
        FormAction::None
    }
}

pub(crate) struct DropForm {
    pub archive: PathBuf,
    pub options: Options,
    pub stamp: ArchiveStamp,
    pub paths: Vec<PathBuf>,
}

impl DropForm {
    fn show(&self, ui: &mut egui::Ui) -> FormAction {
        ui.label(format!("{} dropped files or folders", self.paths.len()));
        show_path(ui, Some(&self.archive), "");
        ui.label("Choose whether these inputs belong in the open archive or a separate one.");
        FormAction::None
    }

    fn primary(&self, ui: &mut egui::Ui) -> FormAction {
        if primary_button(ui, Icon::Create, "Create new archive", true) {
            return FormAction::Replace(Dialog::Create(CreateForm::new(self.paths.clone())));
        }
        if icon_button(
            ui,
            Icon::Add,
            RichText::new("Add to open archive"),
            true,
            false,
        )
        .clicked()
        {
            return FormAction::Replace(Dialog::Change(ChangeForm {
                archive: self.archive.clone(),
                options: self.options.clone(),
                stamp: self.stamp,
                add: self.paths.clone(),
                remove: vec![],
            }));
        }
        FormAction::None
    }
}

pub(crate) enum Dialog {
    Open(OpenForm),
    Dropped(DropForm),
    Create(CreateForm),
    Extract(ExtractForm),
    Change(ChangeForm),
    Rename(RenameForm),
    Edit(EditForm),
    Recovery(RecoveryForm),
}

impl Dialog {
    /// Whether closing the dialog would delete something the user may have changed.
    pub(crate) fn holds_work(&self) -> bool {
        matches!(self, Self::Edit(form) if form.working.is_some())
    }

    pub(crate) fn title(&self) -> &'static str {
        match self {
            Self::Open(_) => "Open archive",
            Self::Dropped(_) => "Dropped files and folders",
            Self::Create(_) => "Create archive",
            Self::Extract(_) => "Extract archive",
            Self::Change(form) if form.remove.is_empty() => "Add to archive",
            Self::Change(_) => "Delete archive members",
            Self::Rename(_) => "Rename archive member",
            Self::Edit(_) => "Edit archive member",
            Self::Recovery(form) => form.mode.title(),
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        capabilities: &[Capability],
        can_start: bool,
    ) -> FormAction {
        match self {
            Self::Open(form) => form.show(ui, can_start),
            Self::Dropped(form) => form.show(ui),
            Self::Create(form) => form.show(ui, capabilities, can_start),
            Self::Extract(form) => form.show(ui, can_start),
            Self::Change(form) => form.show(ui, can_start),
            Self::Rename(form) => form.show(ui, can_start),
            Self::Edit(form) => form.show(ui, can_start),
            Self::Recovery(form) => form.show(ui, can_start),
        }
    }

    /// Draw the dialog's main action, right-aligned in its footer.
    pub(crate) fn primary(&mut self, ui: &mut egui::Ui, can_start: bool) -> FormAction {
        match self {
            Self::Open(form) => form.primary(ui, can_start),
            Self::Dropped(form) => form.primary(ui),
            Self::Create(form) => form.primary(ui, can_start),
            Self::Extract(form) => form.primary(ui, can_start),
            Self::Change(form) => form.primary(ui, can_start),
            Self::Rename(form) => form.primary(ui, can_start),
            Self::Edit(form) => form.primary(ui, can_start),
            Self::Recovery(form) => form.primary(ui, can_start),
        }
    }

    /// The symbol shown beside the dialog title.
    pub(crate) fn icon(&self) -> Icon {
        match self {
            Self::Open(_) => Icon::Open,
            Self::Dropped(_) | Self::Create(_) => Icon::Create,
            Self::Extract(_) => Icon::Extract,
            Self::Change(form) if form.remove.is_empty() => Icon::Add,
            Self::Change(_) => Icon::Trash,
            Self::Rename(_) => Icon::Edit,
            Self::Edit(_) => Icon::Edit,
            Self::Recovery(_) => Icon::Recovery,
        }
    }
}

pub(crate) enum FormAction {
    None,
    KeepAndRun(Job),
    CloseAndRun(Job),
    Replace(Dialog),
    /// Sample the inputs for a size estimate without blocking other work.
    Estimate(Vec<PathBuf>, Options),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_password_must_be_entered_twice() {
        let mut form = CreateForm::new(vec![]);
        assert!(form.passwords_match());
        form.password = "secret".into();
        assert!(!form.passwords_match());
        form.repeat = "secret".into();
        assert!(form.passwords_match());
    }
}
