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

/// The warning about a reference of unknown size, for `file`: a triangle before its
/// question, the explanation in a warning callout. Returns what was clicked: (import,
/// cancel).
pub(super) fn reference_size_body(ui: &mut egui::Ui, file: &str) -> (bool, bool) {
    ui.set_max_width(420.0);
    ui.horizontal(|ui| {
        crate::ui::callout::warning_icon(ui, ui.visuals().warn_fg_color);
        ui.strong(tr!("TEMPLATE_REFERENCE_SIZE_QUESTION"));
    });
    ui.add_space(8.0);
    crate::ui::callout::callout(
        ui,
        crate::ui::callout::Tone::Warning,
        &tr!("TEMPLATE_REFERENCE_SIZE_QUESTION_TEXT", file = file),
    );
    ui.add_space(8.0);
    // From the right: Import (the main choice), Cancel on its left.
    dialog_button_row(ui, |ui| {
        let import = ui.button(tr!("TEMPLATE_REFERENCE_IMPORT")).clicked();
        let cancel = ui.button(tr!("CANCEL")).clicked();
        (import, cancel)
    })
}

/// The name of the file at `path`, or the whole path when it has none.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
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
    // A new template, not named yet.
    let name = (config.name.clone()).unwrap_or_else(|| tr!("UNTITLED_TEMPLATE").to_owned());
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
        form.focus_name |= std::mem::take(&mut editing.name_first);
        let (config, compare_clicked) = form.show(ui, compare, &compare_hint);
        if let Some(config) = &config {
            *seen = config.clone();
        }
        if compare_clicked {
            self.toggle_source_compare();
        }
        self.template_folder_buttons(ui);
        self.template_reference_section(ui);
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

    /// The Template properties panel's Reference section (see
    /// `layers::reference_section`), and what it asks for.
    fn template_reference_section(&mut self, ui: &mut egui::Ui) {
        let grid = super::dialogs::panel_grid(ui, "template_reference_grid");
        let out = crate::ui::layers::reference_section(ui, &mut self.doc, &self.layers_panel, grid);
        self.layers_output(ui.ctx(), out);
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

    /// Whether the template diagnostic finds errors in the template being edited, which
    /// keep it from being saved.
    pub(super) fn edited_check_fails(&mut self) -> bool {
        crate::template::check::has_errors(&self.edited_problems())
    }

    /// The Template check panel: the checklist (see [checklist]); a click on a problem
    /// about a shape selects it. It is checked again after every change.
    pub(super) fn template_check_panel(&mut self, ui: &mut egui::Ui) {
        let problems = self.edited_problems();
        if let Some(id) = checklist(ui, &problems, self.selected) {
            self.selected = Some(id);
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

    /// Brings the template element `id` into view, picked in the layer list: zoomed in on
    /// a small one, out for one larger than the view (see [CanvasState::reveal]). Not a
    /// shape, nor an element without shapes.
    pub(super) fn reveal_element(&mut self, id: u64) {
        if self.editing.is_none() {
            return;
        }
        let Some(Node::Group(g)) = self.doc.node(id) else {
            return;
        };
        if g.element.is_none() {
            return;
        }
        fn collect(nodes: &[Node], out: &mut Vec<crate::document::P2>) {
            for n in nodes {
                match n {
                    Node::Layer(l) => out.extend(l.corners()),
                    Node::Group(g) => collect(&g.children, out),
                }
            }
        }
        let mut corners = Vec::new();
        collect(&g.children, &mut corners);
        let Some(&first) = corners.first() else {
            return;
        };
        let (lo, hi) = corners.iter().fold((first, first), |(lo, hi), q| {
            (
                [lo[0].min(q[0]), lo[1].min(q[1])],
                [hi[0].max(q[0]), hi[1].max(q[1])],
            )
        });
        self.canvas.reveal(lo, hi, 0.0);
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
        let simplifiable = crate::template::edit::polygon_choices(&self.doc).len();
        if let Some(editing) = &mut self.editing {
            editing.offer_simplify = simplifiable;
        }
    }

    /// The question asked when a template opened has polygons that a rounded rectangle
    /// or a circle follows closely: simplify them (see [Self::simplify_polygons]) or not.
    pub(super) fn template_simplify_modal(&mut self, ctx: &egui::Context) {
        let n = self.editing.as_ref().map_or(0, |e| e.offer_simplify);
        if n == 0 {
            return;
        }
        let (mut accept, mut decline) = (false, false);
        let response = dialog(ctx, "offer_simplify_shapes").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(tr!("SIMPLIFY_SHAPES_QUESTION"));
            ui.add_space(4.0);
            ui.label(tr_n!("SIMPLIFY_SHAPES_QUESTION_TEXT", n));
            ui.add_space(8.0);
            dialog_button_row(ui, |ui| {
                accept |= ui.button(tr!("SIMPLIFY_SHAPES_ACCEPT")).clicked();
                decline |= ui.button(tr!("SIMPLIFY_SHAPES_DECLINE")).clicked();
            });
        });
        decline |= response.should_close();
        if !(accept || decline) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            editing.offer_simplify = 0;
        }
        if accept {
            self.simplify_polygons();
        }
    }

    /// Asks, for each of the template's polygons that a rounded rectangle or a circle
    /// follows closely, whether to make it that shape, easier to change, in the bar
    /// **Detect shapes** asks its choices in (see [Self::template_detect_choice_bar]).
    fn simplify_polygons(&mut self) {
        let (ids, choices): (Vec<u64>, Vec<_>) = crate::template::edit::polygon_choices(&self.doc)
            .into_iter()
            .unzip();
        let Some(editing) = self.editing.as_mut().filter(|_| !choices.is_empty()) else {
            return;
        };
        editing.detect_choices = Some(DetectChoices {
            picks: choices.iter().map(|c| c.default_pick()).collect(),
            found: crate::template::detect::Shapes {
                choices,
                ..Default::default()
            },
            mode: crate::template::edit::DetectMode::Add,
            step: 0,
            revealed: None,
            dims: DimFields::default(),
            typed: Vec::new(),
            reshaping: ids,
            moved: Vec::new(),
        });
    }

    /// Starts a new template: an empty outline to draw in, named in the Template
    /// properties panel, opened with its name field in hand.
    pub(super) fn new_template(&mut self) {
        let config = template::TemplateConfig {
            version: Some(template::FIRST_VERSION.to_owned()),
            ..Default::default()
        };
        self.start_template_editing(
            None,
            None,
            None,
            crate::template::edit::new_document(config),
        );
        if let Some(editing) = &mut self.editing {
            editing.name_first = true;
            self.panels.set_open(PanelId::TemplateSettings, true);
        }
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
            confirm_detect: false,
            offer_simplify: 0,
            reference_to_import: None,
            detect_choices: None,
            detecting: None,
            name_first: false,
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
        if config.description.is_none() {
            self.messages
                .push(tr!("TEMPLATE_DESCRIPTION_REQUIRED").to_owned());
            return;
        }
        // Not saved with errors: said, with what is wrong in sight.
        if self.edited_check_fails() {
            self.messages
                .push(tr!("TEMPLATE_SAVE_CHECK_FAILS").to_owned());
            self.show_template_check();
            return;
        }
        // Changed without a new version: asked whether to increase it, once it can be
        // saved.
        if self.version_question_due() {
            if let Some(editing) = &mut self.editing {
                editing.version_question = Some(AfterSave::Nothing);
            }
            return;
        }
        let Some(editing) = &self.editing else {
            return;
        };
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
                self.layers_panel.saved_shapes = crate::ui::layers::saved_shapes(&self.doc);
                if let Some(editing) = &mut self.editing {
                    editing.id = Some(id);
                    editing.copy_of = None;
                    editing.saved = true;
                    editing.last_saved = Some(SystemTime::now());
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

    /// The question asked by **Detect shapes** when the template already has shapes: add
    /// the shapes found to them, replace them all, or cancel.
    pub(super) fn template_detect_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.confirm_detect) {
            return;
        }
        let (mut add, mut replace, mut cancel) = (false, false, false);
        let response = dialog(ctx, "confirm_detect_shapes").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(tr!("DETECT_SHAPES_QUESTION"));
            ui.add_space(4.0);
            ui.label(tr!("DETECT_SHAPES_QUESTION_TEXT"));
            ui.add_space(8.0);
            dialog_button_row(ui, |ui| {
                add |= ui.button(tr!("DETECT_SHAPES_ADD")).clicked();
                cancel |= ui.button(tr!("CANCEL")).clicked();
                at_left_edge(ui, |ui| {
                    replace |= ui
                        .add(danger_button(tr!("DETECT_SHAPES_REPLACE")))
                        .clicked();
                });
            });
        });
        cancel |= response.should_close();
        if !(add || replace || cancel) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            editing.confirm_detect = false;
        }
        use crate::template::edit::DetectMode;
        if add {
            self.detect_template_shapes_now(ctx, DetectMode::Add);
        } else if replace {
            self.detect_template_shapes_now(ctx, DetectMode::Replace);
        }
    }

    /// The question asked before ending template editing with unsaved changes: save,
    /// don't save or cancel.
    pub(super) fn template_end_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.confirm_end) {
            return;
        }
        let name = edited_name(&self.doc);
        let can_save = !self.edited_check_fails();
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
                save |= ui
                    .add_enabled(can_save, egui::Button::new(tr!("SAVE")))
                    .on_disabled_hover_text(tr!("TEMPLATE_SAVE_CHECK_FAILS"))
                    .clicked();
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
    /// canvas, a distance or a diameter as picked last (see `canvas::Measure`).
    pub(super) fn scale_template_reference(&mut self) {
        let Some(id) = crate::template::edit::reference(&self.doc).map(|l| l.id) else {
            return;
        };
        let kind = self.canvas.measure_kind;
        self.canvas.measure = Some(crate::ui::canvas::Measure::new(id, kind));
    }

    /// Adds the shapes found on the template's reference image (see `template::detect`):
    /// its outline and its holes, one element per kind and size. A toast says what was
    /// added, or why the image can't be read.
    /// When the template already has shapes, asks first whether to add to them or replace
    /// them (see [Self::template_detect_modal]). Not while the choices of the last
    /// detection are being made.
    pub(super) fn detect_template_shapes(&mut self, ctx: &egui::Context) {
        let choosing = self
            .editing
            .as_ref()
            .is_some_and(|e| e.detect_choices.is_some() || e.detecting.is_some());
        if crate::template::edit::reference(&self.doc).is_none() || choosing {
            return;
        }
        if crate::template::edit::has_shapes(&self.doc) {
            if let Some(editing) = &mut self.editing {
                editing.confirm_detect = true;
            }
            return;
        }
        self.detect_template_shapes_now(ctx, crate::template::edit::DetectMode::Add);
    }

    /// Detects the shapes on the reference, adding them to the template's or replacing
    /// them as `mode` says; asks first which fit to use for the shapes two fit about as
    /// well (see [Self::template_detect_choice_bar]).
    fn detect_template_shapes_now(
        &mut self,
        ctx: &egui::Context,
        mode: crate::template::edit::DetectMode,
    ) {
        use crate::template::detect::Problem;
        let Some(reference) = crate::template::edit::reference(&self.doc).cloned() else {
            return self.toasts.push(detect_toast(&Err(Problem::NotImage)));
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        // On a thread of its own: a large image takes a moment (see
        // [Self::detect_progress_window]).
        let progress = crate::template::detect::Progress::default();
        let shared = progress.clone();
        let job = std::thread::spawn(move || {
            crate::template::detect::detect_layer_with(&reference, &shared)
        });
        editing.detecting = Some(DetectJob {
            job: Some(job),
            progress,
            mode,
            started: Instant::now(),
        });
        ctx.request_repaint();
    }

    /// Once **Detect shapes**' thread has finished: what it found, added or asked about
    /// (see [Self::template_detect_choice_bar]), or why it couldn't.
    pub(super) fn poll_detect(&mut self, ctx: &egui::Context) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(running) = &mut editing.detecting else {
            return;
        };
        if running.job.as_ref().is_some_and(|j| !j.is_finished()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let mode = running.mode;
        let result = running.job.take().map(std::thread::JoinHandle::join);
        editing.detecting = None;
        match result {
            Some(Ok(found)) => self.detected(ctx, found, mode),
            Some(Err(_)) | None => {
                let title = tr!("DETECT_SHAPES_FAILED_TITLE");
                let text = tr!("DETECT_SHAPES_FAILED_UNEXPECTEDLY");
                self.toasts
                    .push(Toast::new("detect_shapes", Intent::Error, title, text));
            }
        }
    }

    /// The window shown while **Detect shapes** runs, as while exporting: what it is
    /// doing, a progress bar, the time taken and Cancel. Modal: the template can't change
    /// meanwhile.
    pub(super) fn detect_progress_window(&mut self, ctx: &egui::Context) {
        let Some(running) = self.editing.as_ref().and_then(|e| e.detecting.as_ref()) else {
            return;
        };
        let (fraction, stage) = running.progress.get();
        let canceling = running.progress.is_canceled();
        let elapsed = running.started.elapsed().as_secs_f32().floor();
        let mut cancel = false;
        crate::app::dialog(ctx, "detect-progress").show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(tr!("DETECT_SHAPES_PROGRESS_TITLE"));
            ui.add_space(4.0);
            ui.label(if canceling {
                tr!("EXPORT_CANCELING")
            } else {
                stage.as_str()
            });
            ui.add(
                egui::ProgressBar::new(fraction)
                    .show_percentage()
                    .animate(true),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.weak(format!("{elapsed:.0} s"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui
                        .add_enabled(!canceling, egui::Button::new(tr!("CANCEL")))
                        .clicked();
                });
            });
        });
        if cancel {
            running.progress.cancel();
        }
    }

    /// What **Detect shapes** found, or why it found nothing.
    fn detected(
        &mut self,
        ctx: &egui::Context,
        found: Result<crate::template::detect::Shapes, crate::template::detect::Problem>,
        mode: crate::template::edit::DetectMode,
    ) {
        use crate::template::detect::Problem;
        match found {
            Err(Problem::Canceled) => {
                let title = tr!("DETECT_SHAPES_CANCELED_TITLE");
                self.toasts
                    .push(Toast::new("detect_shapes", Intent::Info, title, ""));
            }
            Err(problem) => self.toasts.push(detect_toast(&Err(problem))),
            Ok(found) if found.choices.is_empty() => self.add_found_shapes(ctx, &found, mode),
            Ok(found) => {
                if let Some(editing) = &mut self.editing {
                    editing.detect_choices = Some(DetectChoices {
                        picks: found.choices.iter().map(|c| c.default_pick()).collect(),
                        found,
                        mode,
                        step: 0,
                        revealed: None,
                        dims: DimFields::default(),
                        typed: Vec::new(),
                        reshaping: Vec::new(),
                        moved: Vec::new(),
                    });
                }
            }
        }
    }

    /// Adds the shapes found, the choices made, and says what was added.
    fn add_found_shapes(
        &mut self,
        ctx: &egui::Context,
        found: &crate::template::detect::Shapes,
        mode: crate::template::edit::DetectMode,
    ) {
        let added = crate::template::edit::add_found(&mut self.doc, found, mode);
        self.toasts.push(detect_toast(&Ok(added)));
        if added.shapes > 0 {
            crate::document::shape::sync(ctx, &mut self.doc, true);
            self.dirty = true;
        }
    }

    /// The choices **Detect shapes** leaves to the user (shapes two fits suit about as
    /// well: a near-circle, or a rectangle with fully rounded ends), one at a time, in a
    /// bar at the bottom of the canvas: its shapes drawn dotted on the canvas (in the fit
    /// picked, or the one under the pointer) and brought into view. Next (Enter) goes on,
    /// the last adds the shapes; Back goes back; Cancel (Esc) adds nothing.
    pub(super) fn template_detect_choice_bar(&mut self, ctx: &egui::Context) {
        let Some(p) = self
            .editing
            .as_mut()
            .and_then(|e| e.detect_choices.as_mut())
        else {
            self.canvas.proposed.clear();
            return;
        };
        let n = p.found.choices.len();
        p.step = p.step.min(n.saturating_sub(1));
        let step = p.step;
        let Some(choice) = p.found.choices.get(step) else {
            return;
        };
        let mut act = None;
        let mut hovered = None;
        let rect = self.canvas.rect;
        let shown = egui::Area::new(egui::Id::unique("detect_choice_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let reshaping = !p.reshaping.is_empty();
                (act, hovered) = choice_bar(ui, choice, step, n, &mut p.picks[step], reshaping);
            });
        // Not while typing in a field, which Esc and Enter leave.
        if act.is_none() && !ctx.egui_wants_keyboard_input() {
            ctx.input(|i| {
                if i.key_pressed(egui::Key::Escape) {
                    act = Some(ChoiceAct::Cancel);
                } else if i.key_pressed(egui::Key::Enter) {
                    act = Some(ChoiceAct::Next);
                }
            });
        }
        // The shapes asked about, in the fit under the pointer or else the one picked.
        let fit = hovered.unwrap_or(p.picks[step]);
        let proposed: Vec<Vec<crate::document::P2>> = choice
            .options
            .get(fit)
            .map(|p| p.outline())
            .into_iter()
            .collect();
        if proposed != self.canvas.proposed {
            self.canvas.proposed = proposed;
            ctx.request_repaint();
        }
        // Each choice's shapes brought into view once, clear of the bar.
        if p.revealed != Some(step) {
            p.revealed = Some(step);
            let pts = choice.options.iter().flat_map(|p| p.outline());
            let (lo, hi) = pts.fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), q| {
                (
                    [lo[0].min(q[0]), lo[1].min(q[1])],
                    [hi[0].max(q[0]), hi[1].max(q[1])],
                )
            });
            self.canvas
                .reveal(lo, hi, shown.response.rect.height() + 16.0);
            ctx.request_repaint();
        }
        // The picked fit's sizes, in fields beside it, to set them.
        let pick = p.picks[step];
        if let Some(placed) = p
            .found
            .choices
            .get_mut(step)
            .and_then(|c| c.options.get_mut(pick))
        {
            let avoid = [self.canvas.bar_rect(), shown.response.rect];
            let (cam, key) = (self.canvas.camera, (step, pick));
            if dimension_fields(ctx, placed, &mut p.dims, key, cam, rect, &avoid) {
                if !p.typed.contains(&key) {
                    p.typed.push(key);
                }
                ctx.request_repaint();
            }
        }
        match act {
            None => {}
            Some(ChoiceAct::Back) => p.step = step.saturating_sub(1),
            Some(ChoiceAct::Next) if step + 1 < n => p.step = step + 1,
            Some(ChoiceAct::Next | ChoiceAct::Cancel) => {
                let pending = self.editing.as_mut().and_then(|e| e.detect_choices.take());
                self.canvas.proposed.clear();
                if act == Some(ChoiceAct::Next)
                    && let Some(p) = &pending
                    && !p.reshaping.is_empty()
                {
                    self.reshape_polygons(ctx, p);
                } else if act == Some(ChoiceAct::Next)
                    && let Some(p) = pending
                {
                    let typed: Vec<bool> = (p.picks.iter().enumerate())
                        .map(|(i, &fit)| p.typed.contains(&(i, fit)))
                        .collect();
                    let found = p.found.resolve(&p.picks, &typed);
                    self.add_found_shapes(ctx, &found, p.mode);
                }
            }
        }
    }

    /// Makes each polygon asked about when the template was opened the rounded rectangle
    /// picked for it.
    fn reshape_polygons(&mut self, ctx: &egui::Context, p: &DetectChoices) {
        let mut changed = false;
        let picked = p.reshaping.iter().zip(&p.found.choices).zip(&p.picks);
        for (i, ((id, choice), &pick)) in picked.enumerate() {
            let Some(placed) = choice.options.get(pick) else {
                continue;
            };
            if !placed.is_polygon() {
                changed |= crate::template::edit::reshape(&mut self.doc, *id, placed);
                continue;
            }
            // The polygon kept as it is, but where the arrow keys moved it.
            let d = p.moved.get(i).copied().unwrap_or_default();
            if d != [0.0, 0.0]
                && let Some(layer) = self.doc.layer_mut(*id)
            {
                let c = &mut layer.transform.center;
                *c = [c[0] + d[0], c[1] + d[1]];
                changed = true;
            }
        }
        if changed {
            crate::document::shape::sync(ctx, &mut self.doc, true);
            self.dirty = true;
        }
    }

    /// While **Detect shapes** asks which fit to use, moves the shape asked about by `d`
    /// mm, in every fit (the arrow keys). Whether it was asking.
    pub(super) fn nudge_detect_choice(&mut self, d: crate::document::P2) -> bool {
        let Some(p) = self
            .editing
            .as_mut()
            .and_then(|e| e.detect_choices.as_mut())
        else {
            return false;
        };
        if let Some(choice) = p.found.choices.get_mut(p.step) {
            choice.translate(d);
            if p.moved.len() <= p.step {
                p.moved.resize(p.step + 1, [0.0, 0.0]);
            }
            let m = &mut p.moved[p.step];
            *m = [m[0] + d[0], m[1] + d[1]];
        }
        true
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
        let (mut layer, size_guessed) = match crate::template::reference::load(id, path) {
            Ok(l) => (l.layer, l.size_guessed),
            Err(e) => return self.messages.push(e),
        };
        if let Err(e) = Self::load_image(ctx, &mut layer) {
            return self.messages.push(e);
        }
        // A file that doesn't say its real size (an image's resolution, a drawing's units)
        // comes in at a guess, often far from it: asked first (see
        // [Self::template_reference_size_modal]).
        if size_guessed {
            if let Some(editing) = &mut self.editing {
                editing.reference_to_import = Some(Box::new(layer));
            }
            return;
        }
        self.place_template_reference(layer);
    }

    /// Makes `layer` the reference of the template being edited, in place of the one it
    /// had.
    fn place_template_reference(&mut self, layer: Layer) {
        // Not selected: it isn't picked on the canvas, its settings are in Template
        // properties.
        let id = crate::template::edit::set_reference(&mut self.doc, layer);
        if self.selected.is_some_and(|s| self.doc.layer(s).is_none()) || self.selected == Some(id) {
            self.selected = None;
        }
        self.dirty = true;
    }

    /// The warning shown when the chosen reference doesn't say its real size: import it
    /// at its guessed size (to be set in the Reference section or with Set scale), or
    /// cancel (the reference it had stays).
    pub(super) fn template_reference_size_modal(&mut self, ctx: &egui::Context) {
        let Some(file) = self
            .editing
            .as_ref()
            .and_then(|e| e.reference_to_import.as_ref())
            .map(|l| file_name(&l.source))
        else {
            return;
        };
        let mut answer = (false, false);
        let response = dialog(ctx, "reference_size_unknown").show(ctx, |ui| {
            answer = reference_size_body(ui, &file);
        });
        let (import, cancel) = answer;
        if !(import || cancel || response.should_close()) {
            return;
        }
        let layer = self
            .editing
            .as_mut()
            .and_then(|e| e.reference_to_import.take());
        if let Some(layer) = layer.filter(|_| import) {
            self.place_template_reference(*layer);
        }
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

    /// The Template panel's Edit button, a pencil next to the template field. A provided
    /// template is copied into the user's templates when saved.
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
        let tip = crate::ui::shortcuts::with_key(hint, keys.get(&Command::EditTemplate));
        if crate::ui::layers::tool_button(ui, crate::ui::layers::Tool::Pencil, can, &tip) {
            self.run_command(ui.ctx(), Command::EditTemplate);
        }
    }
}

/// What was asked in the bar of **Detect shapes**' choices.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ChoiceAct {
    Back,
    Next,
    Cancel,
}

/// The bar of **Detect shapes**' choices: choice `step` of `n` (one shape), its fits
/// (`pick` the one picked), Back, Next (Add the shapes for the last) and Cancel. Returns what
/// was clicked and the fit under the pointer.
fn choice_bar(
    ui: &mut egui::Ui,
    choice: &crate::template::detect::Choice,
    step: usize,
    n: usize,
    pick: &mut usize,
    reshaping: bool,
) -> (Option<ChoiceAct>, Option<usize>) {
    let (mut act, mut hovered) = (None, None);
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.horizontal(|ui| {
                ui.strong(tr!("DETECT_SHAPES_CHOICE_STEP", i = step + 1, n = n));
                if choice.outline {
                    ui.weak(tr!("DETECTED_CHOICE_OUTLINE"));
                } else {
                    ui.weak(tr!("DETECTED_CHOICE_HOLE"));
                }
            });
            ui.label(if reshaping {
                tr!("POLYGON_RECT_CHOICE_TEXT")
            } else {
                tr!("DETECT_SHAPES_CHOICE_TEXT")
            });
            ui.weak(tr!("DETECT_SHAPES_CHOICE_NUDGE"));
            ui.add_space(6.0);
            for (i, option) in choice.options.iter().enumerate() {
                let text = crate::template::edit::describe_detected(option);
                if ui.radio_value(pick, i, text).hovered() {
                    hovered = Some(i);
                }
            }
            ui.add_space(8.0);
            dialog_button_row(ui, |ui| {
                let main = if step + 1 == n && reshaping {
                    tr!("POLYGON_RECT_FINISH")
                } else if step + 1 == n {
                    tr!("DETECT_SHAPES_FINISH")
                } else {
                    tr!("DETECT_SHAPES_NEXT")
                };
                if ui.button(main).clicked() {
                    act = Some(ChoiceAct::Next);
                }
                let back = egui::Button::new(tr!("DETECT_SHAPES_BACK"));
                if ui.add_enabled(step > 0, back).clicked() {
                    act = Some(ChoiceAct::Back);
                }
                at_left_edge(ui, |ui| {
                    let hint = crate::ui::shortcuts::with_key(
                        if reshaping {
                            tr!("POLYGON_RECT_CANCEL_HINT")
                        } else {
                            tr!("DETECT_SHAPES_CANCEL_HINT")
                        },
                        Some(&"Esc".to_owned()),
                    );
                    if ui.button(tr!("CANCEL")).on_hover_text(hint).clicked() {
                        act = Some(ChoiceAct::Cancel);
                    }
                });
            });
        });
    (act, hovered)
}

/// Shapes **Detect shapes** found, waiting for the user to choose between two fits for
/// some of them.
pub(super) struct DetectChoices {
    pub(super) found: crate::template::detect::Shapes,
    /// Added to the template's shapes or replacing them.
    pub(super) mode: crate::template::edit::DetectMode,
    /// The fit chosen for each of `found.choices`: an index in its options, 0 the closer;
    /// at first [default_pick](crate::template::detect::Choice::default_pick).
    pub(super) picks: Vec<usize>,
    /// The choice being asked about.
    pub(super) step: usize,
    /// The choice whose shapes were last brought into view.
    pub(super) revealed: Option<usize>,
    /// The fields of the picked fit's sizes, on the canvas.
    pub(super) dims: DimFields,
    /// The fits whose sizes were typed, as (choice, fit): their sizes are kept as typed
    /// when the holes are grouped.
    pub(super) typed: Vec<(usize, usize)>,
    /// When a template was opened, not detecting: the layers of the polygons asked about,
    /// one per choice, each made the rounded rectangle picked for it, if it was.
    pub(super) reshaping: Vec<u64>,
    /// How far each choice was moved with the arrow keys, in mm (none for those missing):
    /// a polygon kept while reshaping is moved by it.
    pub(super) moved: Vec<crate::document::P2>,
}

/// **Detect shapes** running on a thread of its own: canceled when dropped (editing
/// ended).
pub(super) struct DetectJob {
    job: Option<std::thread::JoinHandle<DetectResult>>,
    progress: crate::template::detect::Progress,
    mode: crate::template::edit::DetectMode,
    started: Instant,
}

type DetectResult = Result<crate::template::detect::Shapes, crate::template::detect::Problem>;

impl Drop for DetectJob {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// The texts of the fields showing a shape's sizes while **Detect shapes** asks about it
/// (see [dimension_fields]).
#[derive(Default)]
pub(super) struct DimFields {
    /// The choice and the fit they are for.
    key: Option<(usize, usize)>,
    texts: Vec<String>,
    /// The field being typed in, last frame.
    focused: Option<usize>,
    /// The fields' widgets, last frame: Tab goes round them.
    ids: Vec<egui::Id>,
}

/// The sizes of `placed` (a diameter; a width and a height; and a corner radius), each in
/// a field on the canvas as the scale's length is, outside the shape and clear of
/// `avoid` (the bars over the canvas). They start at the sizes detected; what is typed
/// changes the shape as it is typed. `key` says which choice and fit they are for: their
/// texts start over for another. Returns true if the shape changed.
fn dimension_fields(
    ctx: &egui::Context,
    placed: &mut crate::template::detect::Placed,
    fields: &mut DimFields,
    key: (usize, usize),
    cam: crate::ui::canvas::Camera,
    rect: egui::Rect,
    avoid: &[egui::Rect],
) -> bool {
    use crate::template::detect::{Dim, Placed};
    use crate::ui::canvas::{Mark, length_field, parse_length, shape_label_rect};
    let mut dims = placed.dimensions();
    // While its width or height is being typed, an ellipse keeps both fields even when they
    // are equal for a moment (10 typed on the way to 10.5): a circle with one Ø field
    // only once the field is left.
    let typing = fields.key == Some(key) && fields.focused.is_some() && fields.texts.len() == 2;
    if typing
        && let Placed::Ellipse { size, .. } = *placed
        && size[0] == size[1]
    {
        dims = vec![(Dim::Width, size[0]), (Dim::Height, size[1])];
    }
    let text = |v: f32| format!("{v:.1}");
    // Tab and Shift+Tab go round the fields, not on to the rest of the window.
    if let Some(i) = fields.focused
        && fields.ids.len() == dims.len()
        && dims.len() > 1
    {
        let step = ctx.input_mut(|input| {
            // Shift+Tab first: Tab alone would take it too.
            if input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab) {
                Some(dims.len() - 1)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                Some(1)
            } else {
                None
            }
        });
        if let Some(step) = step {
            let next = fields.ids[(i + step) % dims.len()];
            ctx.memory_mut(|m| {
                m.move_focus(egui::FocusDirection::None);
                m.request_focus(next);
            });
        }
    }
    // A radius can be 0: square corners.
    let parse = |s: &str, dim: Dim| {
        parse_length(s).or_else(|| {
            let zero = s.trim().trim_end_matches("mm").trim().parse::<f32>() == Ok(0.0);
            (dim == Dim::Radius && zero).then_some(0.0)
        })
    };
    if fields.key != Some(key) || fields.texts.len() != dims.len() {
        fields.key = Some(key);
        fields.texts = dims.iter().map(|&(_, v)| text(v)).collect();
        fields.focused = None;
    }
    // A field not being typed in shows the shape's size (a radius made smaller by a side).
    for (i, &(dim, v)) in dims.iter().enumerate() {
        let shown = parse(&fields.texts[i], dim);
        if fields.focused != Some(i) && shown.is_none_or(|t| (t - v).abs() > 0.05) {
            fields.texts[i] = text(v);
        }
    }
    let points: Vec<egui::Pos2> = placed
        .outline()
        .into_iter()
        .map(|q| cam.to_screen(rect, q))
        .collect();
    let bounds = egui::Rect::from_points(&points);
    let mut avoid = avoid.to_vec();
    let (mut changed, mut focused) = (false, None);
    fields.ids.clear();
    for (i, &(dim, v)) in dims.iter().enumerate() {
        let id = egui::Id::unique("detect_dimension").with(i);
        let size = ctx
            .memory(|m| m.area_rect(id))
            .map_or(egui::vec2(80.0, 20.0), |r| r.size());
        let at = shape_label_rect(bounds, dim, size, rect, &avoid);
        avoid.push(at);
        let mark = match dim {
            Dim::Diameter => Mark::Diameter,
            Dim::Width => Mark::Name(tr!("LAYER_WIDTH_PREFIX")),
            Dim::Height => Mark::Name(tr!("LAYER_HEIGHT_PREFIX")),
            Dim::Radius => Mark::Name(tr!("DETECTED_RADIUS_PREFIX")),
        };
        egui::Area::new(id)
            .fixed_pos(at.min)
            .constrain_to(rect)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let tip = tr!("DETECTED_DIMENSION_HINT");
                let field = length_field(ui, mark, &mut fields.texts[i], v, tip);
                fields.ids.push(field.id);
                if field.has_focus() {
                    focused = Some(i);
                }
                if field.changed()
                    && let Some(t) = parse(&fields.texts[i], dim)
                {
                    match (&mut *placed, dim) {
                        // A round ellipse whose side is being typed (see above).
                        (Placed::Ellipse { size, .. }, Dim::Width | Dim::Height)
                            if t.is_finite() && t > 0.0 =>
                        {
                            size[usize::from(dim == Dim::Height)] = t;
                        }
                        _ => placed.set_dimension(dim, t),
                    }
                    changed = true;
                }
            });
    }
    fields.focused = focused;
    changed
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
    if added.variables > 0 {
        lines.push(tr_n!("DETECTED_VARIABLES", added.variables));
    }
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

    /// A hole about 3.7 mm across: a rounded rectangle or a circle.
    #[test]
    fn a_size_typed_on_the_canvas_changes_the_shape_asked_about() {
        use crate::template::detect::{Dim, Placed};
        let ctx = egui::Context::default();
        let mut placed = Placed::Ellipse {
            center: [50.0, 50.0],
            size: [10.0, 10.0],
            rotation: 0.0,
        };
        let mut fields = DimFields::default();
        let cam = crate::ui::canvas::Camera {
            zoom: 4.0,
            pan: egui::Vec2::ZERO,
            ..Default::default()
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let frame = |events: Vec<egui::Event>, placed: &mut Placed, fields: &mut DimFields| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut changed = false;
            ctx.run_ui(input, |_| {
                changed = dimension_fields(&ctx, placed, fields, (0, 0), cam, screen, &[]);
            })
            .textures_delta
            .clear();
            changed
        };
        // Twice: an area is sized on its first frame.
        frame(vec![], &mut placed, &mut fields);
        frame(vec![], &mut placed, &mut fields);
        // It shows the diameter detected.
        assert_eq!(fields.texts, vec!["10.0".to_owned()]);
        let id = egui::Id::unique("detect_dimension").with(0);
        let label = ctx.memory(|m| m.area_rect(id)).unwrap();
        // Outside the circle (180 to 220 points across on screen), right of it.
        assert!(label.left() > 220.0 && label.width() > 30.0, "{label:?}");
        let at = label.center();
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            vec![egui::Event::PointerMoved(at), click(true)],
            &mut placed,
            &mut fields,
        );
        frame(vec![click(false)], &mut placed, &mut fields);
        let select_all = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let typed = egui::Event::Text("12.5".into());
        assert!(frame(vec![select_all, typed], &mut placed, &mut fields));
        assert_eq!(placed.dimensions(), vec![(Dim::Diameter, 12.5)]);
        assert_eq!(placed.center(), [50.0, 50.0]);
        // Another fit or choice: its own sizes.
        let mut rect = Placed::Rect {
            center: [50.0, 50.0],
            size: [20.0, 8.0],
            rotation: 0.0,
            radius: 2.0,
        };
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        ctx.run_ui(input, |_| {
            dimension_fields(&ctx, &mut rect, &mut fields, (0, 1), cam, screen, &[]);
        })
        .textures_delta
        .clear();
        assert_eq!(fields.texts, vec!["20.0", "8.0", "2.0"]);
    }

    /// Runs the size fields of `placed` for a frame with `events`.
    fn run_dims(
        ctx: &egui::Context,
        placed: &mut crate::template::detect::Placed,
        fields: &mut DimFields,
        events: Vec<egui::Event>,
    ) {
        let cam = crate::ui::canvas::Camera {
            zoom: 4.0,
            pan: egui::Vec2::ZERO,
            ..Default::default()
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |_| {
            dimension_fields(ctx, placed, fields, (0, 0), cam, screen, &[]);
        })
        .textures_delta
        .clear();
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn an_ellipse_typed_round_on_the_way_keeps_its_two_fields() {
        use crate::template::detect::{Dim, Placed};
        let ctx = egui::Context::default();
        let mut placed = Placed::Ellipse {
            center: [50.0, 50.0],
            size: [10.0, 8.0],
            rotation: 0.0,
        };
        let mut fields = DimFields::default();
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        // Into the height field.
        let id = egui::Id::unique("detect_dimension").with(1);
        let at = ctx.memory(|m| m.area_rect(id)).unwrap().center();
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![egui::Event::PointerMoved(at), click(true)],
        );
        run_dims(&ctx, &mut placed, &mut fields, vec![click(false)]);
        assert_eq!(fields.focused, Some(1));
        let all = key(egui::Key::A, egui::Modifiers::COMMAND);
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![all, egui::Event::Text("10".into())],
        );
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        assert_eq!(fields.texts.len(), 2);
        assert_eq!(fields.focused, Some(1));
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![egui::Event::Text(".5".into())],
        );
        assert_eq!(
            placed.dimensions(),
            vec![(Dim::Width, 10.0), (Dim::Height, 10.5)]
        );
        // Typed round and left: a circle.
        let all = key(egui::Key::A, egui::Modifiers::COMMAND);
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![all, egui::Event::Text("10".into())],
        );
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![key(egui::Key::Escape, Default::default())],
        );
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        assert_eq!(placed.dimensions(), vec![(Dim::Diameter, 10.0)]);
        assert_eq!(fields.texts.len(), 1);
    }

    #[test]
    fn tab_and_shift_tab_go_round_the_size_fields() {
        use crate::template::detect::Placed;
        let ctx = egui::Context::default();
        let mut placed = Placed::Rect {
            center: [50.0, 50.0],
            size: [20.0, 8.0],
            rotation: 0.0,
            radius: 2.0,
        };
        let mut fields = DimFields::default();
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        let id = egui::Id::unique("detect_dimension").with(0);
        let at = ctx.memory(|m| m.area_rect(id)).unwrap().center();
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run_dims(
            &ctx,
            &mut placed,
            &mut fields,
            vec![egui::Event::PointerMoved(at), click(true)],
        );
        run_dims(&ctx, &mut placed, &mut fields, vec![click(false)]);
        let mut seen = vec![fields.focused];
        for _ in 0..4 {
            run_dims(
                &ctx,
                &mut placed,
                &mut fields,
                vec![key(egui::Key::Tab, Default::default())],
            );
            run_dims(&ctx, &mut placed, &mut fields, vec![]);
            seen.push(fields.focused);
        }
        let back = key(egui::Key::Tab, egui::Modifiers::SHIFT);
        run_dims(&ctx, &mut placed, &mut fields, vec![back]);
        run_dims(&ctx, &mut placed, &mut fields, vec![]);
        seen.push(fields.focused);
        assert_eq!(
            seen,
            [0, 1, 2, 0, 1, 0].map(Some).to_vec(),
            "round the fields"
        );
    }

    fn sample_choice() -> crate::template::detect::Choice {
        use crate::template::detect::Placed;
        crate::template::detect::Choice {
            outline: false,
            options: vec![
                Placed::Rect {
                    center: [10.0, 20.0],
                    size: [3.6, 3.8],
                    rotation: 0.0,
                    radius: 1.8,
                },
                Placed::Ellipse {
                    center: [10.0, 20.0],
                    size: [3.7, 3.7],
                    rotation: 0.0,
                },
            ],
        }
    }

    /// Runs the choice bar for a frame with `events`: what was clicked, the fit under the
    /// pointer, and where each text was drawn.
    fn run_bar(
        ctx: &egui::Context,
        step: usize,
        pick: &mut usize,
        events: Vec<egui::Event>,
    ) -> (Option<ChoiceAct>, Option<usize>, Vec<(String, egui::Pos2)>) {
        let choice = sample_choice();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 300.0),
            )),
            events,
            ..Default::default()
        };
        let mut got = (None, None);
        let mut out = ctx.run_ui(input, |ui| {
            got = choice_bar(ui, &choice, step, 4, pick, false)
        });
        out.textures_delta.clear();
        let texts = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                _ => None,
            })
            .collect();
        (got.0, got.1, texts)
    }

    #[test]
    fn the_choice_bar_says_which_shapes_and_steps_through_them() {
        let ctx = egui::Context::default();
        let mut pick = 0;
        let (_, _, texts) = run_bar(&ctx, 1, &mut pick, vec![]);
        let has = |t: &str| texts.iter().any(|(s, _)| s == t);
        assert!(has("Which shape? 2 of 4"), "{texts:?}");
        assert!(has("A hole"));
        assert!(has("Rounded rectangle 3.6 × 3.8 mm, corners 1.8 mm"));
        assert!(has("Circle Ø3.7 mm"));
        assert!(has("Next") && has("Back") && !has("Add the shapes"));
        let at = |t: &str| texts.iter().find(|(s, _)| s == t).unwrap().1 + egui::vec2(4.0, 6.0);
        let click = |ctx: &egui::Context, p: egui::Pos2, pick: &mut usize| {
            let mut got = (None, None);
            for pressed in [None, Some(true), Some(false)] {
                let mut events = vec![egui::Event::PointerMoved(p)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    });
                }
                let (act, hovered, _) = run_bar(ctx, 1, pick, events);
                got = (act.or(got.0), hovered);
            }
            got
        };
        // Pointing at the circle previews it; clicking picks it.
        let (act, hovered) = click(&ctx, at("Circle Ø3.7 mm"), &mut pick);
        assert_eq!((act, hovered, pick), (None, Some(1), 1));
        assert_eq!(click(&ctx, at("Back"), &mut pick).0, Some(ChoiceAct::Back));
        assert_eq!(click(&ctx, at("Next"), &mut pick).0, Some(ChoiceAct::Next));
        assert_eq!(
            click(&ctx, at("Cancel"), &mut pick).0,
            Some(ChoiceAct::Cancel)
        );
        // The last choice adds the shapes.
        let (_, _, texts) = run_bar(&ctx, 3, &mut pick, vec![]);
        assert!(texts.iter().any(|(s, _)| s == "Add the shapes"));
    }

    /// The canvas with a reference and the shapes of a choice drawn dotted, the bar over
    /// it: `DETECT_CHOICE_PREVIEW=out.png DETECT_CHOICE_REFERENCE=<png or jpeg> cargo test
    /// detect_choice_preview -- --ignored`. The first choice found on the reference, or its
    /// first holes shown as one when there is none.
    #[test]
    #[ignore]
    fn detect_choice_preview() {
        use std::cell::RefCell;
        let (Ok(path), Ok(file)) = (
            std::env::var("DETECT_CHOICE_PREVIEW"),
            std::env::var("DETECT_CHOICE_REFERENCE"),
        ) else {
            return;
        };
        let mut doc = crate::template::edit::new_document(Default::default());
        let layer =
            crate::template::reference::layer(doc.alloc_id(), std::path::Path::new(&file)).unwrap();
        crate::template::edit::set_reference(&mut doc, layer);
        let found = crate::template::edit::find_shapes(&doc).unwrap();
        let choice = found.choices.first().cloned().unwrap_or_else(|| {
            let hole = found.groups.first().and_then(|g| g.first()).cloned();
            crate::template::detect::Choice {
                outline: false,
                options: hole.into_iter().collect(),
            }
        });
        let n = found.choices.len().max(1);
        let doc = RefCell::new(doc);
        let state = RefCell::new(crate::ui::canvas::CanvasState::default());
        let last: RefCell<Option<egui::Context>> = Default::default();
        let revealed = RefCell::new(false);
        crate::ui::preview::render(&path, egui::vec2(1000.0, 700.0), |ui| {
            let mut doc = doc.borrow_mut();
            let mut state = state.borrow_mut();
            if last.borrow().as_ref() != Some(ui.ctx()) {
                if let Some(l) = crate::template::edit::reference_mut(&mut doc) {
                    let img = image::load_from_memory(l.data.as_ref().unwrap())
                        .unwrap()
                        .to_rgba8();
                    let side = ui.input(|i| i.max_texture_side) as u32;
                    let img = crate::render::downscale(&img, side);
                    let size = [img.width() as usize, img.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    l.texture = Some(ui.ctx().load_texture(
                        "reference",
                        color,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                *state = crate::ui::canvas::CanvasState::default();
                state.fit_pending = true;
                *revealed.borrow_mut() = false;
                *last.borrow_mut() = Some(ui.ctx().clone());
            }
            state.proposed = choice
                .options
                .first()
                .map(|p| p.outline())
                .into_iter()
                .collect();
            let mut sel = None;
            crate::ui::canvas::show(ui, &mut doc, &[], &mut sel, &mut state);
            // Framed as the app frames it, once the canvas knows its place.
            if !*revealed.borrow() && state.rect.is_positive() {
                let pts = state.proposed.iter().flatten();
                let lo = pts
                    .clone()
                    .fold([f32::MAX; 2], |m, q| [m[0].min(q[0]), m[1].min(q[1])]);
                let hi = pts.fold([f32::MIN; 2], |m, q| [m[0].max(q[0]), m[1].max(q[1])]);
                state.reveal(lo, hi, 190.0);
                *revealed.borrow_mut() = true;
            }
            let rect = state.rect;
            egui::Area::new(egui::Id::unique("detect_choice_preview_bar"))
                .pivot(egui::Align2::CENTER_BOTTOM)
                .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
                .show(ui.ctx(), |ui| choice_bar(ui, &choice, 0, n, &mut 0, false));
        });
    }

    #[test]
    fn the_reference_size_warning_offers_import_or_cancel() {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut answer = (true, true);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "r").show(ui.ctx(), |ui| {
                    answer = reference_size_body(ui, "plate.png");
                });
            });
            out.textures_delta.clear();
            assert_eq!(answer, (false, false), "nothing clicked");
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos.x)),
                    _ => None,
                })
                .collect();
        }
        let x = |text: &str| {
            texts
                .iter()
                .find(|(t, _)| t == text)
                .unwrap_or_else(|| panic!("{text} in {texts:?}"))
                .1
        };
        // Import rightmost, Cancel on its left; no other button.
        assert!(x("Cancel") < x("Import"));
        assert!(
            !texts.iter().any(|(t, _)| t.contains("set scale")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(t, _)| t.contains("plate.png doesn't say its real size")),
            "{texts:?}"
        );
    }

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
            variables: 6,
        }));
        assert_eq!(t.intent, Intent::Success);
        assert_eq!(
            t.text,
            "Added 31 shapes. New hole elements: 4.\nMade 6 variables for their sizes."
        );
        let t = detect_toast(&Ok(Added {
            shapes: 0,
            elements: 0,
            outline_kept: true,
            unrecognized: 1,
            variables: 0,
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
