//! The template editing mode: starting, saving and leaving it, its panels and
//! the check of the edited template.

use super::*;

/// What follows a save held by the question about the template's version.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum AfterSave {
    Nothing,
    End,
    Export,
}

/// The fingerprint of the files that saving `doc` over the template `entry` leaves
/// (see `TemplateFiles::fingerprint`): `entry`'s files copied into a scratch folder, and
/// `doc` saved there. `None` when it can't be told.
pub(super) fn saved_fingerprint(entry: &TemplateEntry, doc: &Document) -> Option<String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir()
        .join("artwork-creator-version-check")
        .join(format!("{}-{n}", std::process::id()))
        .join(&entry.id);
    let fingerprint = (|| {
        template::TemplateFiles::read(entry)
            .ok()?
            .write_into(&dir)
            .ok()?;
        crate::template::edit::save(doc, &dir).ok()?;
        let saved = template::read_entry(&dir)?;
        Some(template::TemplateFiles::read(&saved).ok()?.fingerprint())
    })();
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
    fingerprint
}

/// Whether saving asks whether to increase the version: `opened`, what saving the template
/// as it was opened gave (`None`: never asked), its version then (`before`) and now the
/// same, one that can go up, and `saved`, what saving it now gives, different.
fn asks_version(
    opened: Option<&str>,
    before: Option<&str>,
    now: Option<&str>,
    saved: impl FnOnce() -> Option<String>,
) -> bool {
    let Some(opened) = opened else {
        return false;
    };
    let now = now.map(str::trim);
    if now != before.map(str::trim) || now.and_then(template::next_version).is_none() {
        return false;
    }
    saved().is_some_and(|fp| fp != opened)
}

/// The popup asking whether to increase the version of the template `name`, changed
/// and saved: Increase to `next` (the main button), Keep `current`, or Cancel (not
/// saved).
pub(super) fn template_version_body(
    ui: &mut egui::Ui,
    name: &str,
    current: &str,
    next: &str,
) -> (bool, bool, bool) {
    ui.set_max_width(420.0);
    ui.strong(tr!("TEMPLATE_CHANGED_NEW_VERSION", name = name));
    ui.add_space(4.0);
    ui.label(tr!("TEMPLATE_NEW_VERSION_HINT"));
    ui.add_space(8.0);
    // From the right: Increase (the main choice), Cancel on its left, then Keep.
    dialog_button_row(ui, |ui| {
        let increase = ui
            .button(tr!("INCREASE_TEMPLATE_VERSION", version = next))
            .clicked();
        let cancel = ui.button(tr!("CANCEL")).clicked();
        let keep = ui
            .button(tr!("KEEP_TEMPLATE_VERSION", version = current))
            .clicked();
        (increase, keep, cancel)
    })
}

/// The name of the template edited in `doc`, as shown: vendor and name.
pub(super) fn edited_name(doc: &Document) -> String {
    let Some(config) = crate::template::edit::config(doc) else {
        return String::new();
    };
    let name = config.name.clone().unwrap_or_default();
    match &config.vendor {
        Some(v) => format!("{v} - {name}"),
        None => name,
    }
}

/// The name of a copy of the template `name` of `vendor`: "Copy of name", or "Copy (2)
/// of name" and so on, so that it is listed unlike any of `templates` of the vendor.
pub(super) fn copy_name(templates: &[TemplateEntry], name: &str, vendor: Option<&str>) -> String {
    let key = |v: Option<&str>| v.map(|v| v.trim().to_lowercase());
    let taken = |n: &str| {
        templates
            .iter()
            .any(|t| key(t.vendor.as_deref()) == key(vendor) && t.name.eq_ignore_ascii_case(n))
    };
    let first = tr!("TEMPLATE_COPY_NAME", name = name).to_owned();
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| tr!("TEMPLATE_COPY_NAME_NUMBERED", name = name, n = n).to_owned())
        .find(|c| !taken(c))
        .expect("some number is free")
}

impl ArtworkApp {
    /// The Template properties panel: the settings of the template being edited, taken
    /// at once (Undo goes back; written when it is saved). A new page moves the shapes
    /// with the template, centered on it.
    pub(super) fn template_settings_panel(&mut self, ui: &mut egui::Ui) {
        let compare = self
            .template_source_entry()
            .map(|_| self.editing.as_ref().is_some_and(|e| e.comparing.is_some()));
        let keys = self.shortcuts.texts(ui.ctx());
        let compare_hint = crate::ui::shortcuts::with_key(
            tr!("COMPARE_TEMPLATE_SOURCE_HINT"),
            keys.get(&Command::CompareTemplateSource),
        );
        let (Some(editing), Some(config)) =
            (&mut self.editing, crate::template::edit::config(&self.doc))
        else {
            return;
        };
        if editing.form.as_ref().is_none_or(|(_, seen)| seen != config) {
            editing.form = Some((
                Box::new(crate::ui::template::PropertiesForm::new(config)),
                config.clone(),
            ));
        }
        let Some((form, seen)) = &mut editing.form else {
            return;
        };
        let (config, compare_clicked) = form.show(ui, compare, &compare_hint);
        if let Some(config) = &config {
            *seen = config.clone();
        }
        if compare_clicked {
            self.toggle_source_compare();
        }
        self.template_folder_buttons(ui);
        let Some(config) = config else {
            return;
        };
        let page = self.doc.page_mm();
        crate::template::edit::set_config(&mut self.doc, config);
        // Moved with their shapes, linked positions are not changes by hand.
        self.applied.clear();
        if page != self.doc.page_mm() {
            self.canvas.fit_pending = true;
        }
        self.dirty = true;
    }

    /// The Template properties panel's buttons about the template's folder: Open folder,
    /// and Delete... in red (it asks first).
    pub(super) fn template_folder_buttons(&mut self, ui: &mut egui::Ui) {
        let keys = self.shortcuts.texts(ui.ctx());
        let tip =
            |hint: &str, command: Command| crate::ui::shortcuts::with_key(hint, keys.get(&command));
        let can_delete = self.edited_user_template().is_some();
        let can_open = self.edited_template_folder().is_some();
        let (mut open, mut delete) = (false, false);
        ui.add_space(8.0);
        // At the panel's right edge, Delete last.
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                delete = ui
                    .add_enabled(can_delete, danger_button(tr!("DELETE_TEMPLATE_ELLIPSIS")))
                    .on_hover_text(tip(tr!("DELETE_TEMPLATE_HINT"), Command::DeleteTemplate))
                    .on_disabled_hover_text(tr!("DELETE_TEMPLATE_UNSAVED_HINT"))
                    .clicked();
                open = ui
                    .add_enabled(
                        can_open,
                        egui::Button::new(tr!("OPEN_TEMPLATE_FOLDER_BUTTON")),
                    )
                    .on_hover_text(tip(
                        tr!("OPEN_TEMPLATE_FOLDER_HINT"),
                        Command::OpenTemplateFolder,
                    ))
                    .on_disabled_hover_text(tr!("OPEN_TEMPLATE_FOLDER_UNSAVED_HINT"))
                    .clicked();
            },
        );
        if open {
            self.open_template_folder();
        }
        if delete {
            self.ask_delete_template();
        }
    }

    /// What the template diagnostic finds in the template being edited, checked again
    /// after each change.
    pub(super) fn edited_problems(&mut self) -> Vec<Problem> {
        let Some(editing) = &mut self.editing else {
            return Vec::new();
        };
        let key = self.history.key();
        match &editing.check {
            Some((checked, problems)) if checked == key => problems.clone(),
            _ => {
                let problems = crate::template::check::check_document(&self.doc);
                editing.check = Some((key.to_owned(), problems.clone()));
                problems
            }
        }
    }

    /// The Template check panel: what makes the template being edited invalid, errors
    /// first; a click on a problem about a shape selects it.
    /// It is checked again after every change; Check, at its bottom, checks it again now.
    pub(super) fn template_check_panel(&mut self, ui: &mut egui::Ui) {
        let problems = self.edited_problems();
        if let Some(id) = problem_list(ui, &problems, self.selected) {
            self.selected = Some(id);
        }
        ui.add_space(6.0);
        let mut check = false;
        ui.vertical_centered(|ui| {
            check = ui
                .button(tr!("CHECK_TEMPLATE_BUTTON"))
                .on_hover_text(tr!("CHECK_TEMPLATE_AGAIN_HINT"))
                .clicked();
        });
        if check && let Some(editing) = &mut self.editing {
            editing.check = None;
        }
    }

    /// The template the one being edited was made from, when it is installed: the
    /// provided one it is a copy of, or else the one its `source` names (by vendor, if
    /// any, and name).
    pub(super) fn template_source_entry(&self) -> Option<&TemplateEntry> {
        let editing = self.editing.as_ref()?;
        if let Some(e) = &editing.copy_of {
            return Some(e);
        }
        let source = crate::template::edit::config(&self.doc)?.source.as_ref()?;
        self.templates.iter().find(|t| {
            editing.id.as_ref() != Some(&t.id)
                && t.name.eq_ignore_ascii_case(source.name.trim())
                && t.vendor.as_deref().map(str::trim).map(str::to_lowercase)
                    == source
                        .vendor
                        .as_deref()
                        .map(str::trim)
                        .map(str::to_lowercase)
        })
    }

    /// Starts or ends comparing the template being edited with its source on the canvas.
    pub(super) fn toggle_source_compare(&mut self) {
        let Some(editing) = &self.editing else {
            return;
        };
        if editing.comparing.is_some() {
            if let Some(editing) = &mut self.editing {
                editing.comparing = None;
            }
            return;
        }
        let Some(entry) = self.template_source_entry() else {
            return;
        };
        let name =
            template::TemplateSource::of(entry).map_or_else(|| entry.full_name(), |s| s.describe());
        match template::load(entry) {
            Ok(t) => {
                if let Some(editing) = &mut self.editing {
                    editing.comparing = Some((name, t));
                }
            }
            Err(e) => self.messages.push(e),
        }
    }

    /// While the template being edited is compared with its source: a bar at the bottom
    /// of the canvas to end it; Esc ends it too.
    pub(super) fn source_compare_bar(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.comparing.is_some()) {
            return;
        }
        let rect = self.canvas.rect;
        let mut end = false;
        egui::Area::new(egui::Id::unique("source_compare_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let accent = ui.visuals().selection.bg_fill;
                egui::Frame::popup(ui.style())
                    .inner_margin(egui::Margin::same(10))
                    .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
                    .show(ui, |ui| {
                        ui.spacing_mut().button_padding = egui::vec2(16.0, 8.0);
                        end = ui
                            .button(egui::RichText::new(tr!("END_COMPARE")).size(16.0))
                            .on_hover_text(crate::ui::shortcuts::with_key(
                                tr!("END_COMPARE_HINT"),
                                Some(&"Esc".to_owned()),
                            ))
                            .clicked();
                    });
            });
        // Not while typing in a field, which Esc leaves.
        end |= !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if end {
            self.toggle_source_compare();
        }
    }

    /// Shows the Template check panel of the template being edited.
    pub(super) fn show_template_check(&mut self) {
        if self.editing.is_some() {
            self.panels.set_open(PanelId::TemplateCheck, true);
        }
    }

    /// The panels left out now.
    pub(super) fn hidden_panels(&self) -> &'static [PanelId] {
        if self.editing.is_some() {
            &Self::HIDDEN_WHILE_EDITING
        } else {
            &Self::ONLY_WHILE_EDITING
        }
    }

    /// The template "Edit template" opens: the installed one the project uses, or its
    /// own copy when it isn't installed.
    pub(super) fn template_to_edit(&self) -> Option<&TemplateEntry> {
        self.doc
            .template
            .as_deref()
            .and_then(|id| self.installed(id))
            .or_else(|| self.current_entry())
    }

    /// The name of a copy of the template `name` of `vendor`: "Copy of name", or "Copy
    /// (2) of name" and so on, so that no two templates of the vendor are listed alike.
    pub(super) fn copy_name(&self, name: &str, vendor: Option<&str>) -> String {
        copy_name(&self.templates, name, vendor)
    }

    /// Edits the project's template in the window. A provided template, or one the
    /// project alone has, is copied into the user's templates when saved, named as a copy.
    /// A copy is edited only once the user agreed to and named it (`copy_name`): asked
    /// first.
    pub(super) fn edit_template(&mut self, copy_name: Option<String>) {
        let Some(entry) = self.template_to_edit() else {
            return;
        };
        let user = entry.origin == template::Origin::User
            && self
                .installed(&entry.id)
                .is_some_and(|e| e.folder == entry.folder);
        if !user && copy_name.is_none() {
            // Provided or installed read-only, else only in the project.
            let installed = self
                .installed(&entry.id)
                .is_some_and(|e| e.folder == entry.folder);
            let origin = if installed {
                entry.origin
            } else {
                template::Origin::Project
            };
            self.template_dialog = Some(crate::ui::template::Dialog::EditCopy {
                name: entry.full_name(),
                copy: self.copy_name(&entry.name, entry.vendor.as_deref()),
                origin,
            });
            return;
        }
        let mut config = entry.config.clone();
        let (id, copy_of) = if user {
            (Some(entry.id.clone()), None)
        } else {
            config.name = copy_name;
            config.vendor = entry.vendor.clone();
            // Said where it comes from (when that is fully known); its own versions
            // start from its source's.
            config.source = template::TemplateSource::of(entry);
            config.version = Some(
                entry
                    .version
                    .clone()
                    .filter(|v| template::is_valid_version(v))
                    .unwrap_or_else(|| template::FIRST_VERSION.to_owned()),
            );
            (None, Some(entry.clone()))
        };
        let doc = match crate::template::edit::open(entry, config) {
            Ok(doc) => doc,
            Err(e) => {
                self.messages.push(e);
                return;
            }
        };
        // A reference whose file couldn't be read: said, and shown crossed out.
        if let Some(l) = crate::template::edit::reference(&doc).filter(|l| l.broken) {
            let text = tr!("TEMPLATE_REFERENCE_NOT_LOADED", path = l.source.display());
            self.toasts.push(Toast::new(
                "reference_not_loaded",
                Intent::Warning,
                tr!("TEMPLATE_REFERENCE_NOT_LOADED_TITLE"),
                &text,
            ));
        }
        let from = self.doc.template.clone();
        self.start_template_editing(id, copy_of, from, doc);
    }

    /// Starts a new template named `name`: an empty outline to draw in.
    pub(super) fn new_template(
        &mut self,
        _ctx: &egui::Context,
        name: String,
        vendor: Option<String>,
    ) {
        let config = template::TemplateConfig {
            name: Some(name),
            vendor,
            version: Some(template::FIRST_VERSION.to_owned()),
            ..Default::default()
        };
        self.start_template_editing(
            None,
            None,
            None,
            crate::template::edit::new_document(config),
        );
    }

    /// Puts the project aside and edits `doc`, the template of folder `id`.
    pub(super) fn start_template_editing(
        &mut self,
        id: Option<String>,
        copy_of: Option<TemplateEntry>,
        from: Option<String>,
        doc: Document,
    ) {
        if self.editing.is_some() {
            return;
        }
        let config_before = crate::template::edit::config(&doc)
            .cloned()
            .unwrap_or_default();
        let installed = id.as_deref().and_then(|id| self.installed(id));
        let last_saved = installed.and_then(|e| modified_time(&e.config_path()));
        let opened_fingerprint = installed.and_then(|e| saved_fingerprint(e, &doc));
        let history = History::new(&doc);
        let project = std::mem::replace(&mut self.doc, doc);
        let history = std::mem::replace(&mut self.history, history);
        self.editing = Some(TemplateEditing {
            id,
            copy_of,
            from,
            config_before,
            form: None,
            saved: false,
            project,
            history,
            selected: self.selected.take(),
            confirm_end: false,
            confirm_export: false,
            then_quit: false,
            check: None,
            comparing: None,
            last_saved,
            opened_fingerprint,
            version_question: None,
        });
        self.after_switching_documents();
    }

    /// Writes the template being edited into its folder of the user's templates (a new
    /// one into a new folder, named after it).
    pub(super) fn save_template_edit(&mut self) {
        // Changed without a new version: first asked whether to increase it.
        if self.version_question_due() {
            if let Some(editing) = &mut self.editing {
                editing.version_question = Some(AfterSave::Nothing);
            }
            return;
        }
        let Some(editing) = &self.editing else {
            return;
        };
        if editing.version_question.is_some() {
            return;
        }
        let Some(dir) = self.user_templates_dir.clone() else {
            self.messages
                .push(tr!("NO_USER_TEMPLATES_FOLDER").to_owned());
            return;
        };
        let Some(config) = crate::template::edit::config(&self.doc).cloned() else {
            return;
        };
        if config.name.is_none() {
            self.messages.push(tr!("TEMPLATE_NAME_REQUIRED").to_owned());
            return;
        }
        let id = editing.id.clone().unwrap_or_else(|| {
            let taken: Vec<String> = self.templates.iter().map(|t| t.id.clone()).collect();
            template::unique_folder_name(&edited_name(&self.doc), &taken, &dir)
        });
        // A provided template: its files copied first, so what the editor doesn't
        // write is kept.
        let folder = match (&editing.id, &editing.copy_of) {
            (None, Some(source)) => {
                let taken: Vec<String> = self.templates.iter().map(|t| t.id.clone()).collect();
                let name = config.name.clone().unwrap_or_default();
                match source.duplicate(&dir, &name, config.vendor.as_deref(), &taken) {
                    Ok(folder) => folder,
                    Err(e) => {
                        self.messages.push(e);
                        return;
                    }
                }
            }
            _ => dir.join(&id),
        };
        let id = folder
            .file_name()
            .map_or(id, |f| f.to_string_lossy().into_owned());
        match crate::template::edit::save(&self.doc, &folder) {
            Ok(saved) => {
                // The files it lists now: the next save deletes those it no longer does.
                // Its shapes keep their ids.
                if let Some(e) = &mut self.doc.edited_template {
                    e.config = saved.config;
                    e.shape_ids = saved.shape_ids;
                }
                self.history.mark_saved(&self.doc);
                if let Some(editing) = &mut self.editing {
                    editing.id = Some(id);
                    editing.copy_of = None;
                    editing.saved = true;
                    editing.last_saved = Some(SystemTime::now());
                }
                // Saved anyway: an unfinished template is worth keeping. Said, with
                // what is wrong in sight.
                let errors = self
                    .edited_problems()
                    .iter()
                    .filter(|p| p.severity == Severity::Error)
                    .count();
                if errors > 0 {
                    self.messages
                        .push(tr_n!("TEMPLATE_SAVED_WITH_ERRORS", errors));
                    self.show_template_check();
                }
                // Listed at once, a new folder too: Delete and Open folder find it. The
                // project's template is checked again when editing ends.
                self.templates = self.scan_templates();
                self.dirty = self.is_modified();
            }
            Err(e) => {
                // A copy made just now goes again: the next save copies anew.
                if self.editing.as_ref().is_some_and(|e| e.id.is_none()) {
                    let _ = std::fs::remove_dir_all(&folder);
                }
                self.messages.push(e)
            }
        }
    }

    /// Whether saving asks first whether to increase the version: one of the user's
    /// templates, not asked yet while it is edited, its version as when editing began,
    /// and its files as saved changed (its guides don't count).
    fn version_question_due(&self) -> bool {
        let Some(editing) = self
            .editing
            .as_ref()
            .filter(|e| e.version_question.is_none())
        else {
            return false;
        };
        let Some(config) = crate::template::edit::config(&self.doc) else {
            return false;
        };
        asks_version(
            editing.opened_fingerprint.as_deref(),
            editing.config_before.version.as_deref(),
            config.version.as_deref(),
            || saved_fingerprint(self.installed(editing.id.as_deref()?)?, &self.doc),
        )
    }

    /// When a save waits for the question about the version, what follows it.
    pub(super) fn after_version_question(&mut self, after: AfterSave) {
        if let Some(question) = self
            .editing
            .as_mut()
            .and_then(|e| e.version_question.as_mut())
        {
            *question = after;
        }
    }

    /// The question asked when a save changes one of the user's templates without a new
    /// version: increase it (x.y to x.y+1) and save, keep it and save, or cancel (not
    /// saved). Asked once while it is edited; then the save goes on to what was asked
    /// (ending editing, exporting).
    pub(super) fn template_version_modal(&mut self, ctx: &egui::Context) {
        let Some(after) = self.editing.as_ref().and_then(|e| e.version_question) else {
            return;
        };
        let Some(config) = crate::template::edit::config(&self.doc).cloned() else {
            return;
        };
        let current = config.version.clone().unwrap_or_default();
        let current = current.trim();
        let Some(next) = template::next_version(current) else {
            if let Some(editing) = &mut self.editing {
                editing.version_question = None;
            }
            return;
        };
        let name = edited_name(&self.doc);
        let response = dialog(ctx, "template_version")
            .show(ctx, |ui| template_version_body(ui, &name, current, &next));
        let (increase, keep, mut cancel) = response.inner;
        cancel |= response.should_close();
        if !(increase || keep || cancel) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            editing.version_question = None;
            if !cancel {
                editing.opened_fingerprint = None;
            } else if after == AfterSave::End {
                // Not saved, so still editing: the closing of the window or the restart
                // that ending it was for is called off, as the end popup's Cancel does.
                editing.then_quit = false;
                self.restarting = false;
            }
        }
        if cancel {
            return;
        }
        if increase {
            let mut config = config;
            config.version = Some(next);
            crate::template::edit::set_config(&mut self.doc, config);
            self.dirty = true;
        }
        self.save_template_edit();
        if self.dirty {
            return;
        }
        match after {
            AfterSave::Nothing => {}
            AfterSave::End => self.end_template_editing_now(),
            AfterSave::Export => self.ask_export_template(ctx),
        }
    }

    /// Ends editing the template, first asking whether to save its unsaved changes.
    pub(super) fn end_template_editing(&mut self) {
        if self.dirty {
            if let Some(editing) = &mut self.editing {
                editing.confirm_end = true;
            }
        } else {
            self.end_template_editing_now();
        }
    }

    /// Ends editing the template, saved or not: the project comes back. When it uses
    /// the template saved, it takes the saved version (Undo goes back).
    pub(super) fn end_template_editing_now(&mut self) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let config = crate::template::edit::config(&self.doc)
            .cloned()
            .unwrap_or_default();
        self.doc = editing.project;
        self.history = editing.history;
        self.selected = editing.selected;
        self.after_switching_documents();
        self.rescan_templates();
        // The project uses the template saved: the saved version, or the copy made of a
        // provided one.
        if editing.saved
            && editing.id.is_some()
            && editing.from.is_some()
            && self.doc.template == editing.from
        {
            if editing.from == editing.id {
                self.use_installed_template();
            } else {
                self.select_template(editing.id.clone());
            }
            if config.page != editing.config_before.page {
                self.use_template_page();
            }
        }
        // Closing the window ended it: on with closing, the project now.
        self.quit_after_editing = editing.then_quit;
    }

    /// The bar under the menus while a template is edited: which one, and its buttons.
    pub(super) fn template_bar(&mut self, ui: &mut egui::Ui) {
        let Some(editing) = &self.editing else {
            return;
        };
        let name = edited_name(&self.doc);
        let accent = ui.visuals().selection.bg_fill;
        let on_accent = ui.visuals().selection.stroke.color;
        let copy_of = editing.copy_of.as_ref().map(|e| e.full_name());
        let mut close = false;
        egui::Frame::NONE
            .fill(accent)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr!("EDITING_TEMPLATE", name = name))
                            .strong()
                            .color(on_accent),
                    );
                    if let Some(source) = &copy_of {
                        ui.label(
                            egui::RichText::new(tr!("EDITING_TEMPLATE_COPY", name = source))
                                .color(on_accent),
                        )
                        .on_hover_text(tr!("EDITING_TEMPLATE_COPY_HINT"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = ui
                            .button(tr!("CLOSE_TEMPLATE"))
                            .on_hover_text(tr!("CLOSE_TEMPLATE_HINT"))
                            .clicked();
                    });
                });
            });
        if close {
            self.end_template_editing();
        }
    }

    /// The question asked before ending template editing with unsaved changes: save,
    /// don't save or cancel.
    pub(super) fn template_end_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.confirm_end) {
            return;
        }
        let name = edited_name(&self.doc);
        let (mut save, mut discard, mut cancel) = (false, false, false);
        let response = dialog(ctx, "confirm_end_template").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(tr!("CONFIRM_SAVE_TEMPLATE", name = name));
            ui.add_space(4.0);
            crate::ui::callout::callout(
                ui,
                crate::ui::callout::Tone::Warning,
                tr!("UNSAVED_TEMPLATE_WARNING"),
            );
            ui.add_space(8.0);
            dialog_button_row(ui, |ui| {
                save |= ui.button(tr!("SAVE")).clicked();
                cancel |= ui.button(tr!("CANCEL")).clicked();
                at_left_edge(ui, |ui| {
                    discard |= ui.add(danger_button(tr!("DONT_SAVE"))).clicked();
                });
            });
        });
        cancel |= response.should_close();
        if let Some(editing) = &mut self.editing
            && (save || discard || cancel)
        {
            editing.confirm_end = false;
            if cancel {
                editing.then_quit = false;
                self.restarting = false;
            }
        }
        if save {
            self.save_template_edit();
            // Saved: done; failed: still editing, the message says why; asked about
            // its version: done once answered.
            if !self.dirty {
                self.end_template_editing_now();
            } else {
                self.after_version_question(AfterSave::End);
            }
        } else if discard {
            self.end_template_editing_now();
        }
    }

    /// The user template being edited, as installed: one that can be deleted.
    pub(super) fn edited_user_template(&self) -> Option<&TemplateEntry> {
        let id = self.editing.as_ref()?.id.as_deref()?;
        self.installed(id)
            .filter(|e| e.origin == template::Origin::User)
    }

    /// The folder of the template being edited: its saved one in your templates, or the
    /// provided template it is a copy of until saved. `None` for a new one not saved yet.
    pub(super) fn edited_template_folder(&self) -> Option<&Path> {
        let editing = self.editing.as_ref()?;
        match editing.id.as_deref() {
            Some(id) => self.installed(id).map(|e| e.folder.as_path()),
            None => editing.copy_of.as_ref().map(|e| e.folder.as_path()),
        }
    }

    /// Shows the folder of the template being edited in the system's file manager.
    pub(super) fn open_template_folder(&mut self) {
        if let Some(folder) = self.edited_template_folder()
            && let Err(e) = crate::ui::file_dialog::open_folder(folder)
        {
            self.messages.push(e);
        }
    }

    /// The template Delete acts on: the user template being edited (a provided or
    /// read-only one is edited as a copy, which isn't installed until saved), else the
    /// project's template, installed in any folder.
    pub(super) fn template_to_delete(&self) -> Option<&TemplateEntry> {
        if let Some(id) = &self.delete_target {
            return self.installed(id).filter(|e| e.can_be_deleted());
        }
        if self.editing.is_some() {
            return self.edited_user_template();
        }
        self.installed(self.doc.template.as_deref()?)
            .filter(|e| e.can_be_deleted())
    }

    /// Deletes the template being edited, and ends editing it, or the project's template.
    /// Projects that use it keep their own copy of it.
    pub(super) fn delete_template(&mut self, replacement: Option<String>) -> Result<(), String> {
        let entry = self
            .template_to_delete()
            .ok_or_else(|| tr!("NO_TEMPLATE_TO_DELETE").to_owned())?;
        let project_uses = self.doc.template.as_deref() == Some(entry.id.as_str());
        entry.delete()?;
        if self.editing.is_none() {
            self.rescan_templates();
            // One picked in the template manager that the project doesn't use: done.
            if self.delete_target.is_some() && !project_uses {
                return Ok(());
            }
            // The project's: it takes the one chosen in the dialog (Undo goes back).
            let page = replacement.is_some();
            self.select_template(replacement);
            if page {
                self.use_template_page();
            }
            return Ok(());
        }
        let in_use = self.project_uses_edited_template();
        if let Some(editing) = &mut self.editing {
            // Nothing left for the project to take.
            editing.saved = false;
        }
        self.end_template_editing_now();
        // The project used it: the template chosen in the dialog now, with its page, or
        // none (Undo goes back).
        if in_use {
            let page = replacement.is_some();
            self.select_template(replacement);
            if page {
                self.use_template_page();
            }
        }
        Ok(())
    }

    /// The project set aside uses the saved template being edited.
    pub(super) fn project_uses_edited_template(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|e| e.id.is_some() && e.project.template == e.id)
    }

    /// The question asked before deleting the installed template `id`, picked in the
    /// template manager; with the template the project uses instead, when it uses it.
    pub(super) fn ask_delete_installed(&mut self, id: String) {
        if self.editing.is_some() {
            return;
        }
        let Some(entry) = self.installed(&id).filter(|e| e.can_be_deleted()) else {
            return;
        };
        let in_use = self.doc.template.as_deref() == Some(id.as_str());
        let others = in_use.then(|| {
            (self.templates.iter())
                .filter(|t| t.id != id)
                .cloned()
                .collect()
        });
        self.template_dialog = Some(crate::ui::template::Dialog::Delete {
            name: entry.full_name(),
            others,
            replacement: None,
        });
        self.delete_target = Some(id);
    }

    /// The question asked before deleting the template being edited.
    pub(super) fn ask_delete_template(&mut self) {
        let in_use = self.editing.is_none() || self.project_uses_edited_template();
        let Some(entry) = self.template_to_delete() else {
            return;
        };
        // What the project may use instead: any other template.
        let others = in_use.then(|| {
            self.templates
                .iter()
                .filter(|t| t.id != entry.id)
                .cloned()
                .collect()
        });
        self.template_dialog = Some(crate::ui::template::Dialog::Delete {
            name: entry.full_name(),
            others,
            replacement: None,
        });
    }

    /// Starts setting the scale of the template's reference by a known length on the
    /// canvas (see `canvas::Measure`), the reference selected.
    pub(super) fn scale_template_reference(&mut self) {
        let Some(id) = crate::template::edit::reference(&self.doc).map(|l| l.id) else {
            return;
        };
        self.selected = Some(id);
        self.canvas.measure = Some(crate::ui::canvas::Measure::new(id));
    }

    /// Adds the shapes found on the template's reference image (see `template::detect`):
    /// its outline and its holes, one element per kind and size. A toast says what was
    /// added, or why the image can't be read.
    pub(super) fn detect_template_shapes(&mut self, ctx: &egui::Context) {
        if crate::template::edit::reference(&self.doc).is_none() {
            return;
        }
        let result = crate::template::edit::detect_shapes(&mut self.doc);
        self.toasts.push(detect_toast(&result));
        if result.is_ok_and(|added| added.shapes > 0) {
            crate::document::shape::sync(ctx, &mut self.doc, true);
            self.dirty = true;
        }
    }

    /// Opens the dialog to choose the reference of the template being edited.
    pub(super) fn pick_template_reference(&mut self, ctx: &egui::Context) {
        if self.editing.is_none() {
            return;
        }
        self.request_file(
            ctx,
            Request {
                purpose: Purpose::TemplateReference,
                title: tr!("TEMPLATE_REFERENCE_DIALOG_TITLE"),
                save: false,
                multiple: false,
                filters: REFERENCE_FILTERS,
                default_name: String::new(),
            },
        );
    }

    /// Makes the file at `path` the reference of the template being edited, in place of
    /// the one it had, and selects it.
    pub(super) fn set_template_reference(&mut self, ctx: &egui::Context, path: &Path) {
        if self.editing.is_none() {
            return;
        }
        let id = self.doc.alloc_id();
        let mut layer = match crate::template::reference::layer(id, path) {
            Ok(layer) => layer,
            Err(e) => return self.messages.push(e),
        };
        if let Err(e) = Self::load_image(ctx, &mut layer) {
            return self.messages.push(e);
        }
        self.selected = Some(crate::template::edit::set_reference(&mut self.doc, layer));
        self.dirty = true;
    }

    /// Whether a template can be made or edited now: not while one is edited, an import
    /// waits for the user's choice, or the template manager is open (editing would start
    /// under it).
    pub(super) fn can_start_template_editing(&self) -> bool {
        self.editing.is_none()
            && self.pending_import.is_none()
            && self.import_mode.is_none()
            && self.template_manager.is_none()
    }

    /// The Template panel's Edit button, next to the template field. A provided template
    /// is copied into the user's templates when saved.
    pub(super) fn edit_template_button(&mut self, ui: &mut egui::Ui) {
        let Some(entry) = self.template_to_edit() else {
            return;
        };
        let keys = self.shortcuts.texts(ui.ctx());
        let hint = match entry.origin {
            template::Origin::User => tr!("EDIT_TEMPLATE_HINT"),
            template::Origin::Installed => tr!("EDIT_INSTALLED_TEMPLATE_HINT"),
            _ => tr!("EDIT_PROVIDED_TEMPLATE_HINT"),
        };
        let can = self.can_start_template_editing();
        if ui
            .add_enabled(can, egui::Button::new(tr!("EDIT_TEMPLATE_BUTTON")))
            .on_hover_text(crate::ui::shortcuts::with_key(
                hint,
                keys.get(&Command::EditTemplate),
            ))
            .clicked()
        {
            self.run_command(ui.ctx(), Command::EditTemplate);
        }
    }
}

/// The toast saying what **Detect shapes** added, or why it couldn't.
fn detect_toast(
    result: &Result<crate::template::edit::Added, crate::template::detect::Problem>,
) -> Toast {
    let key = "detect_shapes";
    let added = match result {
        Ok(added) => added,
        Err(problem) => {
            let title = tr!("DETECT_SHAPES_FAILED_TITLE");
            return Toast::new(key, Intent::Warning, title, &problem.text());
        }
    };
    let mut lines = vec![tr_n!(
        "SHAPES_DETECTED",
        added.shapes,
        elements = added.elements
    )];
    if added.outline_kept {
        lines.push(tr!("DETECTED_OUTLINE_KEPT").to_owned());
    }
    if added.unrecognized > 0 {
        lines.push(tr_n!("DETECTED_UNRECOGNIZED", added.unrecognized));
    }
    let intent = if added.shapes > 0 {
        Intent::Success
    } else {
        Intent::Info
    };
    let title = tr!("DETECT_TEMPLATE_SHAPES_TITLE");
    Toast::new(key, intent, title, &lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_detect_toast_says_what_was_added_or_why_not() {
        use crate::template::detect::Problem;
        use crate::template::edit::Added;
        let t = detect_toast(&Err(Problem::LowContrast));
        assert_eq!(t.intent, Intent::Warning);
        assert_eq!(t.title, "Shapes not detected");
        assert!(t.text.contains("two clear tones"), "{}", t.text);
        let t = detect_toast(&Ok(Added {
            shapes: 31,
            elements: 4,
            outline_kept: false,
            unrecognized: 0,
        }));
        assert_eq!(t.intent, Intent::Success);
        assert_eq!(t.text, "Added 31 shapes. New hole elements: 4.");
        let t = detect_toast(&Ok(Added {
            shapes: 0,
            elements: 0,
            outline_kept: true,
            unrecognized: 1,
        }));
        assert_eq!(t.intent, Intent::Info);
        let lines: Vec<&str> = t.text.lines().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[1].contains("already has shapes"));
        assert!(lines[2].starts_with("1 region matched"));
    }

    #[test]
    fn saving_asks_about_the_version_once_a_change_keeps_it() {
        let changed = || Some("b".to_owned());
        let same = || Some("a".to_owned());
        assert!(asks_version(Some("a"), Some("1.2"), Some(" 1.2 "), changed));
        // Never asked (a new template, a copy, or asked already).
        assert!(!asks_version(None, Some("1.2"), Some("1.2"), changed));
        // Saved as it was, or can't be told.
        assert!(!asks_version(Some("a"), Some("1.2"), Some("1.2"), same));
        assert!(!asks_version(Some("a"), Some("1.2"), Some("1.2"), || None));
        // A new version set by hand, or one that can't go up.
        assert!(!asks_version(Some("a"), Some("1.2"), Some("2.0"), changed));
        assert!(!asks_version(Some("a"), Some("v1"), Some("v1"), changed));
        assert!(!asks_version(Some("a"), None, None, changed));
    }

    #[test]
    fn the_version_question_offers_the_next_version_or_the_same() {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut answer = (true, true, true);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "v").show(ui.ctx(), |ui| {
                    answer = template_version_body(ui, "Cosmox - T16", "1.2", "1.3");
                });
            });
            out.textures_delta.clear();
            assert_eq!(answer, (false, false, false), "nothing clicked");
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos.x)),
                    _ => None,
                })
                .collect();
        }
        for text in ["Increase to 1.3", "Keep 1.2", "Cancel"] {
            assert!(texts.iter().any(|(t, _)| t == text), "{text} in {texts:?}");
        }
        // Increase rightmost, Cancel on its left, Keep left of Cancel.
        let x = |text: &str| texts.iter().find(|(t, _)| t == text).unwrap().1;
        assert!(x("Keep 1.2") < x("Cancel") && x("Cancel") < x("Increase to 1.3"));
        assert!(
            texts.iter().any(|(t, _)| t.contains("Cosmox - T16")),
            "{texts:?}"
        );
    }

    #[test]
    fn only_a_change_that_projects_see_alters_the_saved_fingerprint() {
        let t16 = crate::template::tests::t16();
        let mut config = t16.config.clone();
        config
            .version
            .get_or_insert_with(|| template::FIRST_VERSION.to_owned());
        let doc = crate::template::edit::open(&t16, config.clone()).unwrap();
        let opened = saved_fingerprint(&t16, &doc).expect("T16 saves");
        // Saved again as it is: the same files.
        assert_eq!(saved_fingerprint(&t16, &doc).as_ref(), Some(&opened));
        // A guide added: projects don't use guides.
        let mut guided = doc.clone();
        guided.guides.push(crate::document::Guide {
            vertical: true,
            at: 12.0,
        });
        assert_eq!(saved_fingerprint(&t16, &guided).as_ref(), Some(&opened));
        // Another vendor: a change.
        let mut changed = doc.clone();
        config.vendor = Some("Someone else".into());
        crate::template::edit::set_config(&mut changed, config);
        let fp = saved_fingerprint(&t16, &changed).expect("still saves");
        assert_ne!(fp, opened);
    }
}
