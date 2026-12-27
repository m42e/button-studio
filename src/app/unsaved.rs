//! Keeps unsaved work safe: the question before it is discarded, automatic backups,
//! and the window to restore them.

use super::*;
use crate::backup::{self, Backup, Backups, QuitGuard};
use std::{
    sync::Arc,
    time::{Instant, SystemTime},
};

/// A project that takes the place of the current one.
#[derive(Clone)]
pub(super) struct ProjectToOpen {
    pub design: Design,
    pub source: ProjectSource,
}

#[derive(Clone)]
pub(super) enum ProjectSource {
    File(PathBuf),
    /// Restored from a backup of the project with this name.
    Backup(String),
}

/// What the user wanted to do when unsaved changes got in the way.
pub(super) enum PendingAction {
    Quit,
    Open(Box<ProjectToOpen>),
}

#[derive(Clone, Copy)]
enum Answer {
    Save,
    Discard,
    Cancel,
}

#[derive(Default)]
pub(super) struct RestoreWindow {
    pub open: bool,
    /// Opened by itself because the last session ended without saving.
    after_crash: bool,
    backups: Vec<Backup>,
    selected: Option<usize>,
    /// The selected backup, once it was read.
    preview: Option<Result<(Design, egui::TextureHandle), String>>,
}

impl ButtonStudio {
    pub fn quit_guard(&self) -> Arc<QuitGuard> {
        self.quit_guard.clone()
    }

    pub(super) fn is_edited(&self) -> bool {
        self.saved_design.as_ref() != Some(&self.design)
    }

    pub(super) fn project_name(&self) -> String {
        self.project_path
            .as_deref()
            .and_then(|path| path.file_stem())
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .or_else(|| self.restored_name.clone())
            .unwrap_or_else(|| "Untitled button".into())
    }

    /// Starts automatic backups and offers work that a crash left behind.
    pub(super) fn start_backups(&mut self, directory: Option<PathBuf>) {
        let result = directory
            .ok_or_else(|| "no folder for application data".to_owned())
            .and_then(|path| Backups::open(&path).map_err(|error| error.to_string()));
        match result {
            Ok((backups, recovered)) => {
                self.backups = Some(backups);
                if let Some(newest) = recovered.first() {
                    self.open_restore_window();
                    self.restore.after_crash = true;
                    self.restore.selected = self
                        .restore
                        .backups
                        .iter()
                        .position(|backup| backup.path == newest.path);
                }
            }
            Err(error) => {
                self.set_status(format!("Automatic backups are off: {error}"), true);
            }
        }
    }

    /// The part of a frame that also runs while the window is hidden.
    pub(super) fn frame_logic(&mut self, context: &egui::Context) {
        self.sync_from_document(context);
        let edited = self.is_edited();
        self.quit_guard.update(edited, self.document_revision);

        // The platform's quit command, unlike closing the window, arrives through the guard.
        let quit = self.quit_guard.take_request();
        let close = context.input(|input| input.viewport().close_requested());
        if (quit || close) && !self.quitting {
            if edited {
                if close {
                    context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                self.unsaved_prompt = Some(PendingAction::Quit);
                context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                context.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if quit {
                self.quit(context);
            }
        }

        let name = self.project_name();
        if let Some(backups) = &mut self.backups {
            if let Some(delay) = backups.track(&self.design, &name, edited, Instant::now()) {
                context.request_repaint_after(delay);
            }
            if let Some(error) = backups.take_error() {
                self.set_status(format!("Could not back up your changes: {error}"), true);
            }
        }
    }

    fn quit(&mut self, context: &egui::Context) {
        self.quitting = true;
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Finishes the last backup when the application ends.
    pub(super) fn close_backups(&mut self) {
        let edited = self.is_edited();
        let name = self.project_name();
        if let Some(mut backups) = self.backups.take() {
            if edited {
                backups.back_up_now(&self.design, &name);
            }
            // Ended without asking, for example by the system: offer the work next time.
            backups.close(!edited || self.quitting);
        }
    }

    /// Opens a project now, or after asking about unsaved changes.
    pub(super) fn request_open(&mut self, context: &egui::Context, project: ProjectToOpen) {
        if self.is_edited() {
            self.unsaved_prompt = Some(PendingAction::Open(Box::new(project)));
        } else {
            self.pending_project = Some(project);
        }
        context.request_repaint();
    }

    pub(super) fn replace_project(&mut self, context: &egui::Context, project: ProjectToOpen) {
        let edited = self.is_edited();
        let name = self.project_name();
        if let Some(backups) = &mut self.backups {
            if edited {
                backups.back_up_now(&self.design, &name);
            }
            backups.start_project();
        }
        self.design = project.design;
        match project.source {
            ProjectSource::File(path) => {
                self.saved_design = Some(self.design.clone());
                self.project_path = Some(path);
                self.restored_name = None;
                self.set_status("Project opened", false);
            }
            // Saving asks for a file, so a backup never silently replaces the project.
            ProjectSource::Backup(name) => {
                self.saved_design = None;
                self.project_path = None;
                self.restored_name = Some(name);
                self.set_status("Backup restored · Save it to keep it", false);
            }
        }
        self.selected = self.design.elements.last().map(|element| element.id);
        self.view = canvas::CanvasView::default();
        self.history.clear();
        self.reload_textures(context);
    }

    pub(super) fn unsaved_changes_prompt(&mut self, context: &egui::Context) {
        let Some(action) = &self.unsaved_prompt else {
            return;
        };
        let quitting = matches!(action, PendingAction::Quit);
        let mut answer = None;
        let frame = Frame::popup(&context.global_style()).inner_margin(20);
        let modal = egui::Modal::new(egui::Id::new("unsaved-changes")).frame(frame);
        let modal = modal.show(context, |ui| {
            ui.set_width(400.0);
            ui.heading("Save your changes?");
            ui.add_space(4.0);
            ui.label(format!(
                "“{}” has changes that are not saved yet.",
                truncate(&self.project_name(), 40)
            ));
            if self.backups.is_some() {
                ui.label(
                    RichText::new(
                        "If you don't save, a backup is kept for a while under \
                         File › Restore a backup.",
                    )
                    .color(MUTED),
                );
            }
            if self.status_is_error {
                ui.colored_label(ui.visuals().error_fg_color, &self.status);
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let discard = ui.button("Don't save");
                if discard.clicked() {
                    answer = Some(Answer::Discard);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if quitting {
                        "Save and close"
                    } else {
                        "Save and open"
                    };
                    let save = Button::new(RichText::new(label).strong().color(Color32::WHITE))
                        .fill(ACCENT);
                    if ui.add(save).clicked() {
                        answer = Some(Answer::Save);
                    }
                    let cancel = ui.button("Cancel");
                    if cancel.clicked() {
                        answer = Some(Answer::Cancel);
                    }
                    // Return saves, unless the keyboard was moved to another button.
                    if !discard.has_focus()
                        && !cancel.has_focus()
                        && ui.input(|input| input.key_pressed(Key::Enter))
                    {
                        answer = Some(Answer::Save);
                    }
                });
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(Answer::Cancel);
        }
        match answer {
            Some(Answer::Save) => {
                self.save_project();
                // Still edited when the file dialog was cancelled or saving failed: keep asking.
                if !self.is_edited() {
                    self.continue_pending_action(context);
                }
            }
            Some(Answer::Discard) => self.continue_pending_action(context),
            Some(Answer::Cancel) => self.unsaved_prompt = None,
            None => {}
        }
    }

    fn continue_pending_action(&mut self, context: &egui::Context) {
        match self.unsaved_prompt.take() {
            Some(PendingAction::Quit) => self.quit(context),
            Some(PendingAction::Open(project)) => {
                self.pending_project = Some(*project);
                context.request_repaint();
            }
            None => {}
        }
    }

    pub(super) fn open_restore_window(&mut self) {
        let Some(backups) = &self.backups else {
            return;
        };
        let backups = backup::list(backups.directory());
        self.restore = RestoreWindow {
            open: true,
            selected: (!backups.is_empty()).then_some(0),
            backups,
            ..Default::default()
        };
    }

    pub(super) fn restore_window(&mut self, context: &egui::Context) {
        if !self.restore.open {
            return;
        }
        if let (None, Some(index)) = (&self.restore.preview, self.restore.selected) {
            self.restore.preview = Some(read_backup(context, &self.restore.backups[index]));
        }
        let folder = self
            .backups
            .as_ref()
            .map(|backups| backups.directory().display().to_string())
            .unwrap_or_default();
        let mut open = true;
        let mut chosen = None;
        let mut restore = false;
        let mut cancel = false;
        let window = &self.restore;
        centered_window(context, "Restore a backup")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                ui.set_width(560.0);
                ui.label(if window.after_crash {
                    "Button Designer closed before your last changes were saved. \
                     The selected backup has your latest work."
                } else {
                    "Unsaved changes are backed up automatically while you work."
                });
                ui.add_space(8.0);
                if window.backups.is_empty() {
                    ui.label(RichText::new("There are no backups yet.").color(MUTED));
                    return;
                }
                ui.horizontal_top(|ui| {
                    let list = Layout::top_down_justified(Align::Min);
                    ui.allocate_ui_with_layout(vec2(284.0, 260.0), list, |ui| {
                        ScrollArea::vertical()
                            .id_salt("backup-list")
                            .max_height(260.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let now = SystemTime::now();
                                for (index, backup) in window.backups.iter().enumerate() {
                                    let label = format!(
                                        "{}\n{}",
                                        truncate(&backup.name, 28),
                                        backup::age_label(backup.modified, now)
                                    );
                                    let selected = window.selected == Some(index);
                                    let entry = Button::selectable(selected, label)
                                        .min_size(vec2(ui.available_width(), 40.0));
                                    if ui.add(entry).clicked() && !selected {
                                        chosen = Some(index);
                                    }
                                }
                            });
                    });
                    ui.vertical(|ui| match &window.preview {
                        Some(Ok((_, texture))) => {
                            ui.add(egui::Image::new(texture).fit_to_exact_size(Vec2::splat(260.0)));
                        }
                        Some(Err(error)) => {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                format!("This backup cannot be read: {error}"),
                            );
                        }
                        None => {}
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let readable = matches!(window.preview, Some(Ok(_)));
                    let button =
                        Button::new(RichText::new("Restore").strong().color(Color32::WHITE))
                            .fill(ACCENT);
                    restore = ui.add_enabled(readable, button).clicked();
                    cancel = ui
                        .button(if window.after_crash {
                            "Not now"
                        } else {
                            "Cancel"
                        })
                        .clicked();
                });
                ui.label(
                    RichText::new(format!("Kept in {folder}"))
                        .size(11.0)
                        .color(MUTED),
                );
            });
        if let Some(index) = chosen {
            self.restore.selected = Some(index);
            self.restore.preview = None;
            context.request_repaint();
        }
        if restore
            && let Some(index) = self.restore.selected
            && let Some(Ok((design, _))) = self.restore.preview.take()
        {
            let name = self.restore.backups[index].name.clone();
            self.request_open(
                context,
                ProjectToOpen {
                    design,
                    source: ProjectSource::Backup(name),
                },
            );
        }
        if !open || cancel || restore {
            self.restore = RestoreWindow::default();
        }
    }
}

fn read_backup(
    context: &egui::Context,
    backup: &Backup,
) -> Result<(Design, egui::TextureHandle), String> {
    let bytes = fs::read(&backup.path).map_err(|error| error.to_string())?;
    let design = Design::from_project_json(&bytes, None)?;
    let png = render_project_preview_png(&design, 520)?;
    let image = image::load_from_memory(&png)
        .map_err(|error| error.to_string())?
        .into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let texture = context.load_texture(
        "backup-preview",
        egui::ColorImage::from_rgba_unmultiplied(size, &image),
        egui::TextureOptions::LINEAR,
    );
    Ok((design, texture))
}
