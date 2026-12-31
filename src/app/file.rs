//! Project menu actions: new, open and save projects, recovery copies, recent
//! projects, file dialogs, and leaving a modified project.

use super::*;
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};

/// When a file was last written, if it can be told.
pub(super) fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The file a project is saved to: with the project extension added if it lacks it.
pub(super) fn project_save_path(path: PathBuf) -> PathBuf {
    if project::is_archive(&path) {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(project::EXTENSION);
    name.into()
}

/// `path` with the template archive extension, added when it has none.
pub(super) fn template_archive_path(path: PathBuf) -> PathBuf {
    let ext = crate::template::archive::EXTENSION;
    if path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(ext))
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(ext);
    name.into()
}

impl ArtworkApp {
    /// Asks for files with a native dialog, or with the built-in browser where there is
    /// none.
    pub(super) fn request_file(&mut self, ctx: &egui::Context, req: Request) {
        self.request_file_offering(ctx, req, None);
    }

    /// [Self::request_file], offering the file `offer` (the guided tour's sample): the
    /// dialog opens in its folder, and the built-in browser stays there with it selected.
    pub(super) fn request_file_offering(
        &mut self,
        ctx: &egui::Context,
        req: Request,
        offer: Option<&Path>,
    ) {
        if self.browser.is_open() {
            return;
        }
        if self.native_dialogs {
            let paths = file_dialog::native(&req, offer);
            if !paths.is_empty() {
                self.on_files(ctx, req.purpose, paths, true);
            }
        } else if let Some(offer) = offer {
            self.browser.open_offering(req, offer);
        } else {
            self.browser.open(req);
        }
    }

    /// Acts on the paths chosen in a file dialog. Before a save or export replaces
    /// existing files, asks the user; `native` dialogs have already asked about the
    /// chosen file itself.
    pub(super) fn on_files(
        &mut self,
        ctx: &egui::Context,
        purpose: Purpose,
        mut paths: Vec<PathBuf>,
        native: bool,
    ) {
        if paths.is_empty() {
            return;
        }
        let chosen = paths.swap_remove(0);
        let path = match purpose {
            Purpose::AddImages => {
                paths.insert(0, chosen);
                return self.add_images(ctx, paths);
            }
            Purpose::ImportSvg => {
                paths.insert(0, chosen);
                for path in paths {
                    self.add_svg(ctx, &path);
                }
                return;
            }
            Purpose::OutlineSvg => return self.add_outline_svg(ctx, &chosen),
            Purpose::TemplateReference | Purpose::TemplateShapes => {
                // Nothing while a DWG converts, nor Import shapes while shapes are being
                // read (see `import_template_shapes`): checked before a DWG is converted.
                let converting = (self.editing.as_ref())
                    .is_some_and(|e| e.converting.is_some() || e.ask_converter.is_some());
                if converting || (purpose == Purpose::TemplateShapes && self.shapes_busy()) {
                    return;
                }
                // A DWG is read as the DXF a converter turns it into, on a thread of its
                // own (see `convert_dwg`).
                if crate::template::dwg::is_dwg(&chosen) {
                    return self.convert_dwg(ctx, purpose, chosen);
                }
                return if purpose == Purpose::TemplateReference {
                    self.set_template_reference(ctx, &chosen)
                } else {
                    self.import_template_shapes(ctx, &chosen)
                };
            }
            Purpose::Pattern(target) => return self.set_pattern(target, chosen),
            Purpose::OpenProject => return self.open_project_path(ctx, chosen),
            Purpose::SaveProject => project_save_path(chosen.clone()),
            Purpose::Export | Purpose::SavePicture | Purpose::ExportPicture => chosen.clone(),
            Purpose::ImportTemplate => return self.import_templates(vec![chosen]),
            Purpose::DwgConverter => return self.choose_dwg_converter(chosen),
            Purpose::SearchedFolder => return self.find_settings.add_folder(chosen),
            Purpose::ExportTemplate => template_archive_path(chosen.clone()),
        };
        let existing: Vec<PathBuf> = self
            .files_written(purpose, &path)
            .into_iter()
            .filter(|p| p.exists() && !(native && *p == chosen))
            .collect();
        if existing.is_empty() {
            self.write_files(ctx, purpose, path);
        } else {
            self.overwrite = Some(Overwrite {
                purpose,
                path,
                existing,
            });
        }
    }

    /// The files a save or export to `path` writes.
    pub(super) fn files_written(&self, purpose: Purpose, path: &Path) -> Vec<PathBuf> {
        match purpose {
            Purpose::Export => self.export_settings.files(path, self.doc.page_mm()),
            _ => vec![path.to_path_buf()],
        }
    }

    /// Saves or exports to `path`, once any overwrite is agreed.
    pub(super) fn write_files(&mut self, ctx: &egui::Context, purpose: Purpose, path: PathBuf) {
        match purpose {
            Purpose::SaveProject => self.save_to(path),
            Purpose::Export => self.start_export(path),
            Purpose::ExportTemplate => self.export_template(&path),
            Purpose::SavePicture => self.save_picture(ctx, path),
            Purpose::ExportPicture => self.export_picture(ctx, path),
            Purpose::AddImages
            | Purpose::ImportSvg
            | Purpose::OutlineSvg
            | Purpose::TemplateReference
            | Purpose::TemplateShapes
            | Purpose::Pattern(_)
            | Purpose::OpenProject
            | Purpose::ImportTemplate
            | Purpose::SearchedFolder
            | Purpose::DwgConverter => {}
        }
    }

    /// Asks whether to replace the files a save or export would overwrite.
    pub(super) fn overwrite_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.overwrite else {
            return;
        };
        let names: Vec<String> = pending
            .existing
            .iter()
            .map(|p| {
                p.file_name()
                    .unwrap_or(p.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        let folder = pending
            .existing
            .first()
            .and_then(|p| p.parent())
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let mut replace = false;
        let mut cancel = false;
        let response = dialog(ctx, "overwrite").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(if names.len() == 1 {
                tr!("CONFIRM_REPLACE_FILE")
            } else {
                tr!("CONFIRM_REPLACE_FILES")
            });
            ui.add_space(TEXT_GAP);
            for name in &names {
                ui.label(name);
            }
            ui.add_space(BLOCK_GAP);
            crate::ui::callout::callout(
                ui,
                crate::ui::callout::Tone::Warning,
                &tr_n!("FILES_ALREADY_EXIST", names.len(), folder = folder),
            );
            dialog_button_row(ui, |ui| {
                replace |= ui.button(tr!("REPLACE")).clicked();
                cancel |= ui.button(tr!("CANCEL")).clicked();
            });
        });
        cancel |= response.should_close();
        if replace && !cancel {
            if let Some(Overwrite { purpose, path, .. }) = self.overwrite.take() {
                self.write_files(ctx, purpose, path);
            }
        } else if cancel {
            self.overwrite = None;
        }
    }

    /// Stores the app's own settings that are not the project's: how projects are printed
    /// and the View panel's display settings.
    pub(super) fn save_settings(&self, storage: &mut dyn eframe::Storage) {
        // Without the project's choices of what to export, which aren't the app's.
        let print = self
            .export_settings
            .with_choices_of(&ExportSettings::default());
        eframe::set_value(storage, PRINT_SETTINGS_KEY, &print);
        self.canvas.save(storage);
    }

    /// Closes the window or replaces the project, first asking whether to save it when
    /// it has unsaved changes.
    pub(super) fn leave(&mut self, ctx: &egui::Context, leave: Leave) {
        if self.dirty && !self.no_project {
            self.confirm_leave = Some(leave);
        } else {
            self.leave_now(ctx, leave);
        }
    }

    /// Closes the window or replaces the project, unsaved changes or not.
    pub(super) fn leave_now(&mut self, ctx: &egui::Context, leave: Leave) {
        match leave {
            Leave::Close if self.pictures.would_be_lost() => {
                self.confirm_leave = Some(Leave::CloseWithoutPicture);
            }
            Leave::Close | Leave::CloseWithoutPicture => self.closing = true,
            Leave::CloseProject => self.close_project(),
            Leave::New => self.new_project(),
            Leave::Open => self.open_project(ctx),
            Leave::OpenPath(path) => self.open_project_path(ctx, path),
            Leave::Recover => self.recover(ctx),
        }
    }

    /// Opens the first copy left by a crash, as the project it was made from with its
    /// changes unsaved (see `project_read`). A copy that can't be opened, or whose opening is
    /// canceled, is kept, to be offered again at the next start.
    pub(super) fn recover(&mut self, ctx: &egui::Context) {
        if self.orphans.is_empty() {
            return;
        }
        let orphan = self.orphans.remove(0);
        self.load_project(ctx, orphan.copy_path(), Some(orphan));
    }

    /// The question asked at the start for each copy left by a crash: recover it, keep
    /// it for later, or delete it.
    pub(super) fn recovery_modal(&mut self, ctx: &egui::Context) {
        if self.confirm_leave.is_some()
            || self.leave_after_save.is_some()
            || self.project_load.is_some()
        {
            return;
        }
        let Some(orphan) = self.orphans.first() else {
            return;
        };
        let (mut recover, mut later, mut discard) = (false, false, false);
        let more = self.orphans.len() - 1;
        let response = dialog(ctx, "recovery").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(tr!("RECOVERY_TITLE"));
            ui.add_space(TEXT_GAP);
            ui.label(tr!(
                "RECOVERY_TEXT",
                name = orphan.info.name,
                age = i18n::time_ago(orphan.info.saved_time())
            ));
            if let Some(path) = &orphan.info.original {
                ui.weak(path.display().to_string());
            }
            if more > 0 {
                ui.weak(tr_n!("RECOVERY_MORE", more));
            }
            dialog_button_row(ui, |ui| {
                recover |= ui.button(tr!("RECOVER")).clicked();
                later |= ui
                    .button(tr!("RECOVER_LATER"))
                    .on_hover_text(tr!("RECOVER_LATER_HINT"))
                    .clicked();
                at_left_edge(ui, |ui| {
                    discard |= ui
                        .add(danger_button(tr!("DISCARD_RECOVERY")))
                        .on_hover_text(tr!("DISCARD_RECOVERY_HINT"))
                        .clicked();
                });
            });
        });
        later |= response.should_close();
        if discard {
            self.orphans.remove(0).discard();
        } else if recover {
            self.leave(ctx, Leave::Recover);
        } else if later {
            // Let go: offered again at the next start.
            self.orphans.remove(0);
        }
    }

    /// New project: opens the template manager to choose its template. The project open
    /// stays until one is created (see `use_chosen_template`): closing the window cancels.
    pub(super) fn new_project(&mut self) {
        self.open_template_chooser(ChoiceFor::NewProject);
    }

    /// Opens the template manager to choose the template of a new project, or of the one open.
    pub(super) fn open_template_chooser(&mut self, choice: ChoiceFor) {
        // One open to manage the templates: its download goes on.
        self.close_template_manager();
        // Listed again: templates may have been added or removed outside the app.
        self.rescan_templates();
        let tour = self.tour_template();
        let manager =
            crate::ui::template_manager::Manager::to_choose(&self.templates, choice, tour);
        self.template_manager = Some(manager);
    }

    /// Creates the project with the template chosen, `copy`, of folder `id`, or gives it to
    /// the one open when it was chosen for it, once sure it can be used. If it can't, the
    /// template manager says why, and the project open stays as it was.
    pub(super) fn use_chosen_template(&mut self, id: String, copy: Result<TemplateCopy, String>) {
        let choice = self.choosing_for();
        match copy.and_then(|copy| copy.check(&id).map(|()| copy)) {
            Ok(copy) => {
                self.close_template_manager();
                match choice {
                    Some(ChoiceFor::OpenProject) => self.give_template(id, copy),
                    _ => self.start_project(id, copy),
                }
            }
            Err(error) => {
                let text = match choice {
                    Some(ChoiceFor::OpenProject) => tr!("TEMPLATE_NOT_USED", error = error),
                    _ => tr!("PROJECT_NOT_CREATED", error = error),
                };
                match &mut self.template_manager {
                    Some(manager) => manager.show_error(text),
                    None => self.messages.push(text),
                }
            }
        }
    }

    /// Starts an empty project with its template: `copy`, of folder `id`.
    pub(super) fn start_project(&mut self, id: String, copy: TemplateCopy) {
        self.no_project = false;
        self.replace_project(Document {
            template: Some(id),
            template_copy: Some(copy),
            ..Document::default()
        });
    }

    /// Closes the project, saved or its changes let go: back to the start screen.
    fn close_project(&mut self) {
        // The artwork tour's steps are about a project.
        if (self.tour).is_some_and(|t| t.tour() == crate::ui::tour::Tour::Artwork) {
            self.tour = None;
        }
        self.no_project = true;
        self.replace_project(Document::default());
        self.after_switching_documents();
    }

    /// Puts `doc`, never saved, in place of the project's document, with nothing left of the
    /// project open before.
    fn replace_project(&mut self, doc: Document) {
        self.new_conversation();
        self.doc = doc;
        self.selected = None;
        self.project_path = None;
        // Nothing of the last project's to follow.
        self.template = None;
        self.offered_version = None;
        self.forget_template_version();
        self.load_template();
        self.refuse_installed_other();
        self.use_template_page();
        self.canvas.fit_pending = true;
        // The print settings stay: they are the app's.
        self.export_settings = self
            .export_settings
            .with_choices_of(&ExportSettings::default());
        self.saved_export = self.export_settings.clone();
        self.dirty = false;
        self.last_saved = None;
        self.applied.clear();
        self.history.reset(&self.doc);
    }

    /// Opens the dialog to choose a project file.
    pub(super) fn open_project(&mut self, ctx: &egui::Context) {
        self.request_file(
            ctx,
            Request {
                purpose: Purpose::OpenProject,
                title: tr!("OPEN_PROJECT_DIALOG_TITLE"),
                save: false,
                multiple: false,
                filters: PROJECT_FILTERS,
                default_name: String::new(),
            },
        );
    }

    /// Plugin settings saved by a version the one installed may read differently are
    /// recorded as the installed version's from now on, a toast naming their layers. Run
    /// when a project is opened and when plugins change (updated without a restart).
    pub(super) fn update_plugin_versions(&mut self) {
        let reg = crate::render::effects::registry();
        self.plugin_generation = reg.generation();
        let mut outdated = Vec::new();
        self.doc.for_each_layer_mut(|layer| {
            let generator = layer.shape.as_mut().and_then(|s| s.fill_generator.as_mut());
            let mut older = false;
            for inst in layer.effects.iter_mut().chain(generator) {
                older |= reg.update_version(inst);
            }
            if older {
                outdated.push(layer.name.clone());
            }
        });
        if !outdated.is_empty() {
            let text = tr!("PLUGIN_SETTINGS_OUTDATED", layers = outdated.join("\n"));
            self.toasts.push(Toast::new(
                "plugin_settings_outdated",
                Intent::Warning,
                tr!("PLUGIN_SETTINGS_OUTDATED_TITLE"),
                &text,
            ));
        }
    }

    /// Saves to the current file, or asks for one (always with `save_as`).
    pub(super) fn save_project(&mut self, ctx: &egui::Context, save_as: bool) {
        match (&self.project_path, save_as) {
            (Some(p), false) => self.save_to(p.clone()),
            _ => self.request_file(
                ctx,
                Request {
                    purpose: Purpose::SaveProject,
                    title: tr!("SAVE_PROJECT_DIALOG_TITLE"),
                    save: true,
                    multiple: false,
                    filters: PROJECT_FILTERS,
                    default_name: format!("{}.{}", self.project_name(), project::EXTENSION),
                },
            ),
        }
    }

    /// Writes the project to `path` and marks it as saved.
    pub(super) fn save_to(&mut self, path: PathBuf) {
        match project::save(&self.doc, &self.export_settings, &path) {
            Ok(()) => {
                self.recent.add(&path);
                self.project_path = Some(path);
                self.history.mark_saved(&self.doc);
                self.saved_export = self.export_settings.clone();
                self.dirty = false;
                self.last_saved = Some(SystemTime::now());
                self.pictures.project_saved(&self.doc);
            }
            Err(e) => self.messages.push(e),
        }
    }

    /// Project file name without extensions, or "Untitled". Used in the title and for
    /// exports.
    pub(super) fn project_name(&self) -> String {
        self.project_path
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().trim_end_matches(".artwork").to_owned())
            .unwrap_or_else(|| tr!("UNTITLED_PROJECT").into())
    }

    /// Entries of Project > Open Recent. Projects that are missing (e.g. on an unplugged
    /// drive) stay listed but grayed out.
    pub(super) fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        // Projects of the linked JSON format, no longer read, are left out.
        for path in self
            .recent
            .paths()
            .iter()
            .filter(|p| project::is_archive(p))
        {
            let exists = path.is_file();
            let button = egui::Button::new(recent::label(path));
            let r = ui
                .add_enabled(exists, button)
                .on_hover_text(path.display().to_string())
                .on_disabled_hover_text(tr!("RECENT_FILE_NOT_FOUND", path = path.display()));
            if r.clicked() {
                open = Some(path.clone());
            }
        }
        ui.separator();
        if ui.button(tr!("CLEAR_RECENT_LIST")).clicked() {
            self.recent.clear();
        }
        if let Some(path) = open {
            let ctx = ui.ctx().clone();
            self.leave(&ctx, Leave::OpenPath(path));
        }
    }

    /// Keeps the window open when it is asked to close with unsaved changes, and asks
    /// whether to save them first.
    pub(super) fn guard_close(&mut self, ctx: &egui::Context) {
        // What the assistant has done so far is asked about as any other change.
        if ctx.input(|i| i.viewport().close_requested()) {
            self.stop_assistant();
        }
        // While a template is edited, editing ends first (asking about it), then the
        // project is closed as usual.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.closing
            && let Some(editing) = &mut self.editing
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            editing.then_quit = true;
            self.end_template_editing();
            return;
        }
        if std::mem::take(&mut self.quit_after_editing) {
            self.leave(ctx, Leave::Close);
            return;
        }
        // Already closing, once a picture is saved: that isn't asked again over its file dialog.
        if ctx.input(|i| i.viewport().close_requested())
            && self.leave_after_save == Some(Leave::CloseWithoutPicture)
            && (self.browser.is_open() || self.overwrite.is_some())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        let unsaved = self.dirty && !self.no_project;
        if ctx.input(|i| i.viewport().close_requested())
            && (unsaved || self.pictures.would_be_lost())
            && !self.closing
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // One question at a time: the picture's comes after the project's.
            self.confirm_leave = Some(if unsaved {
                Leave::Close
            } else {
                Leave::CloseWithoutPicture
            });
        }
    }

    /// The question asked before closing the app while a picture is being made, or is nowhere
    /// but here or in a project that isn't saved. Without an answer, the app closes once it is no
    /// longer so.
    fn picture_modal(&mut self, ctx: &egui::Context) {
        let (mut stay, mut save) = (false, false);
        let mut quit = !self.pictures.would_be_lost();
        if !quit {
            let making = self.pictures.is_making();
            let response = dialog(ctx, "picture_lost").show(ctx, |ui| {
                ui.set_max_width(420.0);
                let (title, text) = if making {
                    let title = tr!("QUIT_MAKING_PICTURE").to_owned();
                    (title, tr!("QUIT_MAKING_PICTURE_TEXT"))
                } else {
                    let name = self.pictures.unsaved_name().unwrap_or_default();
                    let title = tr!("QUIT_UNSAVED_PICTURE", name = name);
                    (title, tr!("QUIT_UNSAVED_PICTURE_TEXT"))
                };
                ui.strong(title);
                ui.add_space(TEXT_GAP);
                crate::ui::callout::callout(ui, crate::ui::callout::Tone::Warning, text);
                dialog_button_row(ui, |ui| {
                    if making {
                        stay |= ui.button(tr!("WAIT_FOR_PICTURE")).clicked();
                    } else {
                        // One at a time: the one being written may be this one.
                        let can_save = !self.pictures.is_saving();
                        let button = egui::Button::new(tr!("SAVE_PICTURE_AS"));
                        save |= ui.add_enabled(can_save, button).clicked();
                        stay |= ui.button(tr!("CANCEL")).clicked();
                    }
                    at_left_edge(ui, |ui| {
                        quit |= ui.add(danger_button(tr!("QUIT_ANYWAY"))).clicked();
                    });
                });
            });
            stay |= response.should_close();
        }
        if save {
            self.confirm_leave = None;
            // The rest once it is saved (see `close_modal`).
            self.leave_after_save = Some(Leave::CloseWithoutPicture);
            self.pick_picture_file(ctx);
        } else if quit {
            self.confirm_leave = None;
            self.leave_now(ctx, Leave::CloseWithoutPicture);
        } else if stay {
            self.confirm_leave = None;
            self.restarting = false;
        }
    }

    /// The question asked before closing or replacing the project with unsaved changes:
    /// save, don't save or cancel.
    pub(super) fn close_modal(&mut self, ctx: &egui::Context) {
        if self.confirm_leave == Some(Leave::CloseWithoutPicture) {
            self.picture_modal(ctx);
        } else if let Some(leave) = self.confirm_leave.clone() {
            let closing = matches!(leave, Leave::Close | Leave::CloseProject);
            let (mut save, mut discard, mut cancel) = (false, false, false);
            let response = dialog(ctx, "confirm_leave").show(ctx, |ui| {
                ui.set_max_width(420.0);
                let name = self.project_name();
                ui.strong(if closing {
                    tr!("CONFIRM_SAVE_BEFORE_CLOSING", name = name)
                } else {
                    tr!("CONFIRM_SAVE_BEFORE_REPLACING", name = name)
                });
                ui.add_space(TEXT_GAP);
                crate::ui::callout::callout(
                    ui,
                    crate::ui::callout::Tone::Warning,
                    tr!("UNSAVED_CHANGES_WARNING"),
                );
                // Save (and close) at the right edge, Cancel (back to the project) on its
                // left, the one that loses work apart at the left. Closing, both buttons
                // that close the app or the project say so.
                let (save_label, discard_label) = if closing {
                    (tr!("SAVE_AND_CLOSE"), tr!("CLOSE_WITHOUT_SAVING"))
                } else {
                    (tr!("SAVE"), tr!("DONT_SAVE"))
                };
                dialog_button_row(ui, |ui| {
                    save |= ui.button(save_label).clicked();
                    cancel |= ui.button(tr!("CANCEL")).clicked();
                    at_left_edge(ui, |ui| {
                        discard |= ui.add(danger_button(discard_label)).clicked();
                    });
                });
            });
            cancel |= response.should_close();
            if save || discard || cancel {
                self.confirm_leave = None;
            }
            if cancel {
                self.restarting = false;
            }
            if discard {
                self.leave_now(ctx, leave);
            } else if save {
                self.leave_after_save = Some(leave);
                self.save_project(ctx, false);
            }
        }
        // Once the save is done: saved, go on; given up (no file chosen, the overwrite
        // question canceled) or failed, stay.
        let for_picture = self.leave_after_save == Some(Leave::CloseWithoutPicture);
        let waiting = self.browser.is_open()
            || self.overwrite.is_some()
            || (for_picture && self.pictures.is_saving());
        if !waiting && let Some(leave) = self.leave_after_save.take() {
            if !for_picture {
                if !self.dirty {
                    self.leave_now(ctx, leave);
                }
            } else if self.pictures.chosen_is_saved() {
                // Another picture may be in the same case.
                self.leave_now(ctx, Leave::Close);
            } else {
                self.restarting = false;
            }
        }
        if self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
