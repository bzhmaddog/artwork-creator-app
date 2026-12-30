//! The template editing mode: starting, saving and leaving it, its panels and
//! the check of the edited template.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::template::detect::ProblemText;
use crate::ui::template::{CopyAs, EditChoice};
use crate::ui::tokens::{BLOCK_GAP, DIALOG_MARGIN, TEXT_GAP};

/// The bar at the bottom of the canvas (`rect`) while it only shows two templates compared:
/// End comparison, `hint` told on hover. Returns whether it was clicked, or Esc pressed.
/// `typing`: a text field had the keyboard as the frame began, so Esc was its.
pub(super) fn end_compare_bar(
    ctx: &egui::Context,
    rect: egui::Rect,
    hint: &str,
    typing: bool,
) -> bool {
    let mut end = false;
    egui::Area::new(egui::Id::unique("end_compare_bar"))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let accent = ui.visuals().selection.bg_fill;
            egui::Frame::popup(ui.style())
                .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
                .show(ui, |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(16.0, 8.0);
                    end = ui
                        .button(egui::RichText::new(tr!("END_COMPARE")).size(16.0))
                        .on_hover_text(crate::ui::shortcuts::with_key(
                            hint,
                            Some(&"Esc".to_owned()),
                        ))
                        .clicked();
                });
        });
    // Not while typing in a field, which Esc leaves.
    end || (!typing
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| i.key_pressed(egui::Key::Escape)))
}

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
    let dir = crate::files::scratch::dir()
        .ok()?
        .join("version-check")
        .join(n.to_string())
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
    ui.add_space(TEXT_GAP);
    crate::ui::callout::callout(
        ui,
        crate::ui::callout::Tone::Warning,
        &tr!("TEMPLATE_REFERENCE_SIZE_QUESTION_TEXT", file = file),
    );
    // From the right: Import (the main choice), Cancel on its left.
    dialog_button_row(ui, |ui| {
        let import = ui.button(tr!("TEMPLATE_REFERENCE_IMPORT")).clicked();
        let cancel = ui.button(tr!("CANCEL")).clicked();
        (import, cancel)
    })
}

/// The question asked once Import shapes is over, the drawing `file` shown as the
/// reference meanwhile: keep it (the main button), or remove it. Returns which was
/// clicked.
pub(super) fn keep_reference_body(ui: &mut egui::Ui, file: &str) -> (bool, bool) {
    ui.set_max_width(420.0);
    ui.strong(tr!("KEEP_IMPORT_REFERENCE_QUESTION", file = file));
    ui.add_space(TEXT_GAP);
    ui.label(tr!("KEEP_IMPORT_REFERENCE_TEXT"));
    // From the right: Keep (the main choice), Remove on its left.
    dialog_button_row(ui, |ui| {
        let keep = ui.button(tr!("KEEP_IMPORT_REFERENCE")).clicked();
        let remove = ui.button(tr!("REMOVE_IMPORT_REFERENCE")).clicked();
        (keep, remove)
    })
}

/// The question asked before a DXF whose units are in doubt is read (by **Import
/// shapes**, or as the reference): that it doesn't say them, or that it says inches
/// (`says_inches`) and why that is doubted, then millimeters or inches as radio buttons,
/// `pick` (mm per unit, the guess `guess` to start with), each with the size the
/// drawing has in them under it (`size`: in mm, read in inches), the guess's said to be
/// the likelier, then Cancel and Import at the right. Returns (import, cancel).
pub(super) fn units_body(
    ui: &mut egui::Ui,
    file: &str,
    says_inches: bool,
    size: [f64; 2],
    guess: f64,
    pick: &mut f64,
) -> (bool, bool) {
    ui.set_max_width(420.0);
    if says_inches {
        ui.strong(tr!("DXF_UNITS_SAY_INCHES", file = file));
        ui.add_space(TEXT_GAP);
        ui.label(tr!("DXF_UNITS_SAY_INCHES_WHY"));
    } else {
        ui.strong(tr!("DXF_UNITS_QUESTION", file = file));
    }
    ui.add_space(TEXT_GAP);
    ui.label(tr!("DXF_UNITS_TEXT"));
    for (k, label) in [(1.0, tr!("DXF_UNITS_MM")), (25.4, tr!("DXF_UNITS_INCHES"))] {
        ui.add_space(BLOCK_GAP);
        ui.radio_value(pick, k, label);
        let size = size_text(size.map(|mm| mm * k / 25.4));
        ui.indent(label, |ui| {
            ui.weak(if k == guess {
                tr!("DXF_UNITS_SIZE_GUESSED", size = size)
            } else {
                tr!("DXF_UNITS_SIZE", size = size)
            })
        });
    }
    crate::app::dialog_buttons(ui, tr!("DXF_UNITS_IMPORT"), true)
}

/// The question which converter converts the DWG `file`: each of `choices` by its name,
/// its path under it, the one picked in `pick`; "Remember my choice" in `remember`.
/// Returns which button was clicked: (Convert, Cancel).
pub(super) fn converter_body(
    ui: &mut egui::Ui,
    file: &str,
    choices: &[crate::template::dwg::Converter],
    pick: &mut usize,
    remember: &mut bool,
) -> (bool, bool) {
    ui.set_max_width(420.0);
    ui.strong(tr!("DWG_CONVERTER_QUESTION", file = file));
    ui.add_space(TEXT_GAP);
    ui.label(tr!("DWG_CONVERSION_WHY"));
    for (i, c) in choices.iter().enumerate() {
        ui.add_space(BLOCK_GAP);
        ui.radio_value(pick, i, c.name());
        ui.indent(("dwg_converter_path", i), |ui| {
            ui.weak(c.path().display().to_string())
        });
    }
    ui.add_space(BLOCK_GAP);
    ui.checkbox(remember, tr!("DWG_CONVERTER_REMEMBER"))
        .on_hover_text(tr!("DWG_CONVERTER_REMEMBER_HINT"));
    crate::app::dialog_buttons(ui, tr!("DWG_CONVERT"), true)
}

/// A drawing's size `[w, h]` (mm) as the units question shows it: in millimeters under
/// 1 m, else in meters.
fn size_text([w, h]: [f64; 2]) -> String {
    if w.max(h) < 1000.0 {
        format!("{w:.0} × {h:.0} mm")
    } else {
        format!("{:.1} × {:.1} m", w / 1000.0, h / 1000.0)
    }
}

/// For a DXF whose units are in doubt (it doesn't say them, or says inches but would be
/// huge in them: see `geom::units_doubt`), the doubt, to be asked about before it is
/// read (see [units_body]); None for any other drawing.
pub(super) fn units_question(path: &Path) -> Option<crate::template::geom::UnitsDoubt> {
    let dxf = path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("dxf"));
    dxf.then(|| crate::template::geom::units_doubt(path))
        .flatten()
}

/// What a DXF that doesn't say its units was chosen for, asked them first.
pub(super) enum UnitsFor {
    /// **Import shapes**, its shapes added or replacing the template's.
    Import(crate::template::edit::DetectMode),
    /// The template's reference.
    Reference,
}

/// A DXF whose units are in doubt, waiting for them (see [units_body]).
pub(super) struct UnitsAsk {
    pub path: PathBuf,
    pub then: UnitsFor,
    /// Whether its header says inches (else it says no units).
    pub says_inches: bool,
    /// Its size in mm read in inches.
    pub size: [f64; 2],
    /// mm per unit guessed: selected to start with.
    pub guess: f64,
    /// mm per unit selected.
    pub pick: f64,
}

/// The name of the file at `path`, or the whole path when it has none. A DXF converted
/// from a DWG is named after the DWG: the file the user chose.
fn file_name(path: &Path) -> String {
    if let Some(dwg) = crate::template::dwg::converted_from(path) {
        return dwg;
    }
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
    ui.add_space(TEXT_GAP);
    ui.label(tr!("TEMPLATE_NEW_VERSION_HINT"));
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
        self.controllers.start(ui.ctx());
        let controllers = self.controllers.get();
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
        form.trim_size = crate::template::edit::outline_bounds(&self.doc)
            .map(|(lo, hi)| [hi[0] - lo[0], hi[1] - lo[1]]);
        form.focus_name |= std::mem::take(&mut editing.name_first);
        let (config, compare_clicked) =
            form.show(ui, compare, &compare_hint, controllers.as_deref());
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
        ui.add_space(BLOCK_GAP);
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
    /// `typing`: a text field had the keyboard as the frame began, so Esc was its.
    pub(super) fn source_compare_bar(&mut self, ctx: &egui::Context, typing: bool) {
        if !self.editing.as_ref().is_some_and(|e| e.comparing.is_some()) {
            return;
        }
        let hint = tr!("END_COMPARE_HINT");
        if end_compare_bar(ctx, self.canvas.rect, hint, typing) {
            self.toggle_source_compare();
        }
    }

    /// Brings the template element `id` into view, picked in the layer list: zoomed in on
    /// a small one, out for one larger than the view (see [CanvasState::reveal]). Not a
    /// shape, nor an element without shapes.
    pub(super) fn reveal_element(&mut self, id: u64) {
        if self.editing.is_none() {
            return;
        }
        if let Some((lo, hi)) = crate::template::edit::element_bounds(&self.doc, id) {
            self.canvas.bring_into_view(lo, hi);
        }
    }

    /// The panels left out now.
    pub(super) fn hidden_panels(&self) -> &'static [PanelId] {
        if self.editing.is_some() {
            &Self::HIDDEN_WHILE_EDITING
        } else if self.on_start_screen() {
            &PanelId::ALL
        } else {
            &Self::ONLY_WHILE_EDITING
        }
    }

    /// The user's template the project's is, if it is one of theirs: installed in the same
    /// folder, and not another one's that only shares its name.
    pub(super) fn original_template(&self) -> Option<&TemplateEntry> {
        let entry = (self.installed(self.doc.template.as_deref()?))
            .filter(|e| e.origin == template::Origin::User)?;
        let from = (self.doc.template_copy.as_ref()).and_then(|c| c.repository.as_ref());
        let of = template::archive::repository_id(entry);
        from.is_none_or(|r| of == Some((r.url.clone(), r.id.clone())))
            .then_some(entry)
    }

    /// The name of a copy of the template `name` of `vendor`: "Copy of name", or "Copy
    /// (2) of name" and so on, so that no two templates of the vendor are listed alike.
    pub(super) fn copy_name(&self, name: &str, vendor: Option<&str>) -> String {
        copy_name(&self.templates, name, vendor)
    }

    /// Asks how to edit the project's template: only for the project, the user's own it
    /// comes from, or as a copy in the user's templates.
    pub(super) fn edit_template(&mut self) {
        let Some(entry) = self.current_entry() else {
            return;
        };
        let original =
            (self.original_template()).map(crate::ui::template_manager::name_and_version);
        // The original is the version in the works already.
        let version = if original.is_none() {
            self.next_version_of(entry)
        } else {
            None
        };
        self.template_dialog = Some(crate::ui::template::Dialog::Edit {
            name: entry.full_name(),
            copy: self.copy_name(&entry.name, entry.vendor.as_deref()),
            original,
            version,
            choice: EditChoice::Project,
            pushes: self.local_repository_takes_pushes(),
        });
    }

    /// Asks in the background whether a local repository the user lists takes pushes: true
    /// once one says so.
    fn local_repository_takes_pushes(&self) -> Arc<AtomicBool> {
        let pushes = Arc::new(AtomicBool::new(false));
        if self.online {
            let pushes = pushes.clone();
            std::thread::spawn(move || {
                let urls = template::repository::Repositories::read().list();
                let any = !template::upload::targets(&urls).is_empty();
                pushes.store(any, Ordering::Relaxed);
            });
        }
        pushes
    }

    /// Edits the project's template in the window, with the changes made to it in the
    /// project: for the project alone, or as `copy`, put into the user's templates when
    /// saved.
    pub(super) fn edit_project_template(&mut self, copy: Option<CopyAs>) {
        if !self.can_start_template_editing() {
            return;
        }
        let Some(own) = self.current_entry() else {
            return;
        };
        let modified = (self.doc.template_copy.as_ref()).is_some_and(TemplateCopy::is_modified);
        // The installed one with the very same files has its reference too, which projects
        // don't keep.
        let fingerprint = self.copy_fingerprint();
        let same = |e: &&TemplateEntry| {
            let files = template::TemplateFiles::read(e).ok();
            files.map(|f| f.fingerprint()) == fingerprint
        };
        let entry = (self.doc.template.as_deref())
            .and_then(|id| self.installed(id))
            .filter(same)
            .unwrap_or(own)
            .clone();
        let mut config = entry.config.clone();
        config.reference = config.reference.filter(|r| {
            template::normal_path(&r.file).is_some_and(|file| entry.folder.join(file).is_file())
        });
        let mut version_of = None;
        if let Some(copy) = &copy {
            config.vendor = entry.vendor.clone();
            // Said where it comes from (when that is fully known); its own versions
            // start from its source's.
            config.source = template::TemplateSource::of(&entry);
            config.version = Some(
                entry
                    .version
                    .clone()
                    .filter(|v| template::is_valid_version(v))
                    .unwrap_or_else(|| template::FIRST_VERSION.to_owned()),
            );
            // The same files at the same version: verified if its source is.
            config.verified = entry.verified() && !modified;
            match copy {
                CopyAs::Other(name) => config.name = Some(name.clone()),
                // The same template, one version up: not verified yet.
                CopyAs::NextVersion => {
                    config.name = Some(entry.name.clone());
                    config.version = (config.version.as_deref())
                        .and_then(template::next_version)
                        .or(config.version);
                    config.verified = false;
                    version_of = self.repository_of(own);
                }
            }
        }
        // The editor at once, empty, while the template is read on a thread of its own
        // (a large reference takes a moment): see [Self::template_load_window].
        let empty = crate::template::edit::new_document(config.clone());
        if !self.begin_template_editing(None, Some(entry.clone()), None, empty, (None, None)) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            editing.for_project = copy.is_none();
            editing.offer = copy == Some(CopyAs::NextVersion);
            editing.version_of = version_of;
            editing.loading = Some(read_job(entry, config, None));
        }
    }

    /// Which template of which repository `entry` is a version of: as the project recorded
    /// when it took it, for its own copy, else as its folder says.
    fn repository_of(&self, entry: &TemplateEntry) -> Option<(String, String)> {
        let own = || {
            (self.current_entry()).filter(|e| e.folder == entry.folder)?;
            let from = self.doc.template_copy.as_ref()?.repository.as_ref()?;
            // It comes from the project file.
            template::upload::is_valid_id(&from.id).then(|| (from.url.clone(), from.id.clone()))
        };
        own().or_else(|| template::archive::repository_id(entry))
    }

    /// The next version of `entry`, a template of a repository, for the Edit a copy dialog
    /// to offer; or the user's template that is a version of it already.
    fn next_version_of(&self, entry: &TemplateEntry) -> Option<crate::ui::template::NextVersion> {
        let of = self.repository_of(entry)?;
        // The latest, should there be several.
        let mine = (self.templates.iter())
            .filter(|t| t.origin == template::Origin::User)
            .filter(|t| template::archive::repository_id(t).as_ref() == Some(&of))
            .max_by_key(|t| template::repository::version_parts_of(t))
            .map(|t| {
                (
                    t.id.clone(),
                    crate::ui::template_manager::name_and_version(t),
                )
            });
        let version = entry.version.as_deref();
        let next = version
            .and_then(template::next_version)
            .unwrap_or_else(|| template::FIRST_VERSION.to_owned());
        Some(crate::ui::template::NextVersion {
            name: format!("{} {next}", entry.name),
            mine,
        })
    }

    /// Edits the user's template of folder `id`, a version of the project's, instead of making
    /// a copy: offered to the project when editing ends, once saved.
    pub(super) fn edit_mine_instead(&mut self, id: String) {
        self.edit_installed(id);
        if let Some(editing) = &mut self.editing {
            editing.offer = true;
        }
    }

    /// Once the template opened for editing is read: it in the editor, or back to the
    /// project when it couldn't be read or reading was canceled.
    pub(super) fn poll_template_load(&mut self, ctx: &egui::Context) {
        let Some(job) = self.editing.as_mut().and_then(|e| e.loading.as_mut()) else {
            return;
        };
        let Some(loaded) = job.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        if let Some(editing) = &mut self.editing {
            editing.loading = None;
        }
        match loaded {
            Loaded::Read(read) => self.template_read(ctx, *read),
            Loaded::Canceled => self.end_template_editing_now(),
            Loaded::Failed(e) => {
                self.end_template_editing_now();
                self.messages.push(e);
            }
        }
    }

    /// Whether the template opened for editing is still being read: the editor shows,
    /// but nothing in it can be changed yet.
    pub(super) fn template_loading(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.loading.is_some())
    }

    /// Nothing can be done but answer the question at hand: while the project or the template
    /// opened is read, or while Center the panel asks which shape is the panel (the reference must
    /// stay as it was read for it), or whether to straighten the reference is asked. Panels, menus, the canvas, shortcuts and dropped files
    /// do nothing meanwhile.
    pub(super) fn app_locked(&self) -> bool {
        self.template_loading()
            || self.project_load.is_some()
            || self
                .editing
                .as_ref()
                .is_some_and(|e| e.center_pick.is_some())
            || self.tilt_asked()
            || self.perspective_open()
    }

    /// The window shown while the template opened for editing is read (see
    /// [LoadJob::window]).
    pub(super) fn template_load_window(&self, ctx: &egui::Context) {
        if let Some(job) = self.editing.as_ref().and_then(|e| e.loading.as_ref()) {
            job.window(ctx);
        }
    }

    /// The template read for the editor in place of the empty one shown meanwhile, as if
    /// it had been opened at once, then what follows opening it: what is wrong with its
    /// reference, which shape is the outline when it has several, and the offer to
    /// simplify its polygons.
    fn template_read(&mut self, ctx: &egui::Context, mut read: ReadTemplate) {
        let (last_saved, opened_fingerprint) = (read.last_saved, read.opened_fingerprint.take());
        let (doc, toast, message) = read.into_document(ctx);
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.config_before = crate::template::edit::config(&doc)
            .cloned()
            .unwrap_or_default();
        editing.last_saved = last_saved;
        editing.opened_fingerprint = opened_fingerprint;
        editing.form = None;
        self.history = History::new(&doc);
        self.doc = doc;
        self.after_switching_documents();
        if let Some(toast) = toast {
            self.toasts.push(toast);
        }
        self.messages.extend(message);
        // An outline of several shapes: which one is the outline, asked first; the offer
        // to simplify comes once it is answered, however it is.
        if let Some(editing) = &mut self.editing {
            sync_outline_pick(&mut self.doc, &mut editing.outline_pick);
            if editing.outline_pick.is_some() {
                editing.simplify_after_pick = true;
                return;
            }
        }
        self.offer_simplify();
    }

    /// Opens the dialog offering to simplify the template's polygons that a rounded
    /// rectangle or a circle follows closely, if it has any (see
    /// [Self::template_simplify_modal]).
    fn offer_simplify(&mut self) {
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
            ui.add_space(TEXT_GAP);
            ui.label(tr_n!("SIMPLIFY_SHAPES_QUESTION_TEXT", n));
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
            picks: choices.iter().map(|c| Some(c.default_pick())).collect(),
            found: crate::template::detect::Shapes {
                choices,
                ..Default::default()
            },
            mode: crate::template::edit::DetectMode::Add,
            imported: false,
            step: 0,
            revealed: None,
            dims: DimFields::default(),
            typed: Vec::new(),
            reshaping: ids,
            moved: Vec::new(),
            skip: false,
        });
    }

    /// Edits the user's template of folder `id` itself. When it is the project's, in the
    /// version the project has, the project takes it once saved.
    pub(super) fn edit_installed(&mut self, id: String) {
        if !self.can_start_template_editing() {
            return;
        }
        let Some(entry) = (self.installed(&id))
            .filter(|e| e.origin == template::Origin::User)
            .cloned()
        else {
            return;
        };
        // The project's own copy may be another version: asked then, once editing ends,
        // whether it takes this one (see `template_differs_modal`).
        let same_as_copy = |e: &&TemplateEntry| {
            (self.doc.template_copy.as_ref()).is_none_or(|copy| {
                template::TemplateFiles::read(e)
                    .is_ok_and(|files| files.fingerprint() == copy.fingerprint)
            })
        };
        let from = (self.original_template())
            .filter(|e| e.id == id)
            .filter(same_as_copy)
            .map(|e| e.id.clone());
        let config = entry.config.clone();
        let empty = crate::template::edit::new_document(config.clone());
        if !self.begin_template_editing(Some(id), None, from, empty, (None, None)) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            // What saving it unchanged gives is worked out on that thread too.
            let installed = Some(entry.clone());
            editing.loading = Some(read_job(entry, config, installed));
        }
    }

    /// Starts a new template, without elements (the outline is added with the Elements
    /// panel's Outline button), named in the Template properties panel, opened and
    /// unfolded with its name field in hand. The first time, the template tour starts with it.
    /// In the tour, its page is A2, landscape: larger than the sample's trim line needs,
    /// so that **Fit to trim line** visibly changes it.
    pub(super) fn new_template(&mut self) {
        let page = self.new_template_in_tour().then(|| template::PageConfig {
            size: Some(template::PageSizeConfig::Named("A2".into())),
            orientation: Some("landscape".into()),
        });
        let config = template::TemplateConfig {
            version: Some(template::FIRST_VERSION.to_owned()),
            page,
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
            // Opened and unfolded: its name field has the focus.
            self.panels.reveal(PanelId::TemplateSettings);
            self.tour_after_new_template();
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
        let installed = id.as_deref().and_then(|id| self.installed(id));
        let last_saved = installed.and_then(|e| modified_time(&e.config_path()));
        let opened_fingerprint = installed.and_then(|e| saved_fingerprint(e, &doc));
        self.begin_template_editing(id, copy_of, from, doc, (last_saved, opened_fingerprint));
    }

    /// What [Self::start_template_editing] does, with when the template's settings were
    /// last saved and what saving it unchanged gives (`opened`) already known. Returns
    /// whether editing started: not when a template is already edited.
    fn begin_template_editing(
        &mut self,
        id: Option<String>,
        copy_of: Option<TemplateEntry>,
        from: Option<String>,
        doc: Document,
        opened: (Option<SystemTime>, Option<String>),
    ) -> bool {
        if self.editing.is_some() {
            return false;
        }
        let (last_saved, opened_fingerprint) = opened;
        let config_before = crate::template::edit::config(&doc)
            .cloned()
            .unwrap_or_default();
        let history = History::new(&doc);
        let project = std::mem::replace(&mut self.doc, doc);
        let history = std::mem::replace(&mut self.history, history);
        self.editing = Some(TemplateEditing {
            id,
            copy_of,
            for_project: false,
            project_entry: None,
            offer: false,
            version_of: None,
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
            simplify_after_pick: false,
            reference_to_import: None,
            measuring_tilt: None,
            tilt_question: None,
            perspective: None,
            detect_choices: None,
            detecting: None,
            converting: None,
            loading: None,
            import_asked: false,
            import_mode: None,
            import_outline: None,
            import_turn: None,
            import_reference: None,
            ask_keep_reference: false,
            ask_units: None,
            ask_converter: None,
            center_pick: None,
            outline_pick: None,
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
        true
    }

    /// Saves the template edited for the project into the project's own copy of it, which its
    /// file then holds once the project is saved. The project shows it when editing ends.
    fn save_into_project(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // As the project has it already.
        if !self.is_modified() {
            return;
        }
        let Some(editing) = &self.editing else {
            return;
        };
        let (Some(copy), Some(source)) = (&editing.project.template_copy, &editing.copy_of) else {
            return;
        };
        let doc = &self.doc;
        let saved = (|| {
            let folder = match &editing.project_entry {
                Some(entry) => entry.folder.clone(),
                None => {
                    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let folder = (crate::files::scratch::dir()?.join("project-template"))
                        .join(n.to_string())
                        .join(&source.id);
                    // What the editor doesn't write is kept.
                    copy.files.write_into(&folder)?;
                    folder
                }
            };
            let saved = crate::template::edit::save(doc, &folder)?;
            let entry = template::read_entry(&folder)
                .ok_or_else(|| tr!("TEMPLATE_NOT_FOUND", id = source.id))?;
            let copy = copy.changed_to(&entry)?;
            Ok::<_, String>((saved, entry, copy))
        })();
        match saved {
            Ok((saved, entry, copy)) => {
                self.template_saved(&entry.folder, saved);
                if let Some(editing) = &mut self.editing {
                    editing.project.template_copy = Some(copy);
                    editing.project_entry = Some(entry);
                    editing.saved = true;
                    editing.last_saved = Some(SystemTime::now());
                }
            }
            Err(e) => self.messages.push(e),
        }
    }

    /// The template edited is now `saved` in `folder`: edited on from there.
    fn template_saved(&mut self, folder: &Path, saved: crate::template::edit::Saved) {
        // The reference read from the template's copy, not the file chosen.
        crate::template::edit::use_saved_reference(&mut self.doc, folder, &saved.config);
        // The files it lists now: the next save deletes those it no longer does.
        // Its shapes and groups keep their ids.
        if let Some(e) = &mut self.doc.edited_template {
            e.config = saved.config;
            e.shape_ids = saved.shape_ids;
            e.group_ids = saved.group_ids;
        }
        self.history.mark_saved(&self.doc);
        self.layers_panel.saved_shapes = crate::ui::layers::saved_shapes(&self.doc);
        self.layers_panel.saved_reference = crate::ui::layers::saved_reference(&self.doc);
        self.dirty = self.is_modified();
    }

    /// Writes the template being edited into its folder of the user's templates (a new
    /// one into a new folder, named after it), or into the project when it is edited for it.
    pub(super) fn save_template_edit(&mut self) {
        let Some(editing) = &self.editing else {
            return;
        };
        if editing.version_question.is_some() {
            return;
        }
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
        // Not saved with errors: said; the Checklist shows what is wrong.
        if self.edited_check_fails() {
            self.messages
                .push(tr!("TEMPLATE_SAVE_CHECK_FAILS").to_owned());
            return;
        }
        if self.editing.as_ref().is_some_and(|e| e.for_project) {
            self.save_into_project();
            return;
        }
        let Some(dir) = self.user_templates_dir.clone() else {
            self.messages
                .push(tr!("NO_USER_TEMPLATES_FOLDER").to_owned());
            return;
        };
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
        // A copy: the files of its source first, so what the editor doesn't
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
                self.template_saved(&folder, saved);
                if let Some(editing) = &mut self.editing {
                    // The next version of a template of a repository: pushed there as it.
                    if let Some((repository, id)) = editing.version_of.take() {
                        let marker = template::archive::ImportedMarker {
                            fingerprint: None,
                            repository: Some(repository),
                            id: Some(id),
                        };
                        if let Err(e) = marker.write(&folder) {
                            self.messages.push(e);
                        }
                    }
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

    /// Ends editing the template, saved or not: the project comes back, with what was saved
    /// for it or in the user's template it uses (Undo goes back). A new version made of its
    /// template is offered to it.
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
        if editing.saved && editing.for_project {
            // Its own copy, as saved: one step to undo.
            self.load_template();
            if config.page != editing.config_before.page {
                self.use_template_page();
            }
        } else if editing.saved && editing.from.is_some() && self.doc.template == editing.from {
            // The project's: it takes the saved version, unless that would lose the changes
            // made in the project: asked then (see `template_differs_modal`).
            if !(self.doc.template_copy.as_ref()).is_some_and(TemplateCopy::is_modified) {
                self.use_installed_template();
                if config.page != editing.config_before.page {
                    self.use_template_page();
                }
            }
        } else if editing.saved && editing.offer {
            // A new version of it: the project keeps its own unless told otherwise.
            self.offered_version = editing.id;
            self.postponed_fingerprint = None;
            self.refresh_installed();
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
        let for_project = editing.for_project;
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
                    if for_project {
                        let text = egui::RichText::new(tr!("EDITING_PROJECT_TEMPLATE"));
                        ui.label(text.color(on_accent))
                            .on_hover_text(tr!("EDITING_PROJECT_TEMPLATE_HINT"));
                    } else if let Some(source) = &copy_of {
                        ui.label(
                            egui::RichText::new(tr!("EDITING_TEMPLATE_COPY", name = source))
                                .color(on_accent),
                        )
                        .on_hover_text(tr!("EDITING_TEMPLATE_COPY_HINT"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, hint) = if self.no_project {
                            (
                                tr!("CLOSE_TEMPLATE_TO_START"),
                                tr!("CLOSE_TEMPLATE_TO_START_HINT"),
                            )
                        } else {
                            (tr!("CLOSE_TEMPLATE"), tr!("CLOSE_TEMPLATE_HINT"))
                        };
                        close = ui.button(label).on_hover_text(hint).clicked();
                    });
                });
            });
        if close {
            self.end_template_editing();
        }
    }

    /// The question asked by **Detect shapes** and **Import shapes** when the template
    /// already has shapes: add the shapes found to them, replace them all, or cancel.
    pub(super) fn template_detect_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.confirm_detect) {
            return;
        }
        let (mut add, mut replace, mut cancel) = (false, false, false);
        let response = dialog(ctx, "confirm_detect_shapes").show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.strong(tr!("DETECT_SHAPES_QUESTION"));
            ui.add_space(TEXT_GAP);
            ui.label(tr!("DETECT_SHAPES_QUESTION_TEXT"));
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
        let mut importing = false;
        if let Some(editing) = &mut self.editing {
            editing.confirm_detect = false;
            importing = std::mem::take(&mut editing.import_asked);
        }
        use crate::template::edit::DetectMode;
        let mode = if add {
            DetectMode::Add
        } else if replace {
            DetectMode::Replace
        } else {
            return;
        };
        if importing {
            self.open_shapes_dialog(ctx, mode);
        } else {
            self.detect_template_shapes_now(ctx, mode);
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
            ui.add_space(TEXT_GAP);
            crate::ui::callout::callout(
                ui,
                crate::ui::callout::Tone::Warning,
                tr!("UNSAVED_TEMPLATE_WARNING"),
            );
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

    /// The folder of the template being edited, in your templates. `None` for one not saved
    /// there yet, or edited for the project alone.
    pub(super) fn edited_template_folder(&self) -> Option<&Path> {
        let id = self.editing.as_ref()?.id.as_deref()?;
        self.installed(id).map(|e| e.folder.as_path())
    }

    /// Shows the folder of the template being edited in the system's file manager.
    pub(super) fn open_template_folder(&mut self) {
        if let Some(folder) = self.edited_template_folder()
            && let Err(e) = crate::ui::file_dialog::open_folder(folder)
        {
            self.messages.push(e);
        }
    }

    /// The template Delete acts on: the user template being edited (a provided
    /// one is edited as a copy, which isn't installed until saved), else the project's
    /// template.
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
    /// Projects that use it, the one open too, keep their own copy of it.
    pub(super) fn delete_template(&mut self) -> Result<(), String> {
        let entry = self
            .template_to_delete()
            .ok_or_else(|| tr!("NO_TEMPLATE_TO_DELETE").to_owned())?;
        entry.delete()?;
        if let Some(editing) = &mut self.editing {
            // Nothing left for the project to take.
            editing.saved = false;
            self.end_template_editing_now();
        } else {
            self.rescan_templates();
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
    /// template manager.
    pub(super) fn ask_delete_installed(&mut self, id: String) {
        if self.editing.is_some() {
            return;
        }
        let Some(entry) = self.installed(&id).filter(|e| e.can_be_deleted()) else {
            return;
        };
        let in_use = self.doc.template.as_deref() == Some(id.as_str());
        self.template_dialog = Some(crate::ui::template::Dialog::Delete {
            name: entry.full_name(),
            in_use,
        });
        self.delete_target = Some(id);
    }

    /// The question asked before deleting the template being edited.
    pub(super) fn ask_delete_template(&mut self) {
        let in_use = self.editing.is_none() || self.project_uses_edited_template();
        let Some(entry) = self.template_to_delete() else {
            return;
        };
        self.template_dialog = Some(crate::ui::template::Dialog::Delete {
            name: entry.full_name(),
            in_use,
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

    /// Moves the reference so the panel found on it lines up with the template's outline,
    /// or the page's middle without one (see `template::edit::center_reference_panel`); a
    /// toast says why when no panel is found.
    pub(super) fn center_template_panel(&mut self, ctx: &egui::Context) {
        if self.shapes_busy() {
            return;
        }
        // A drawing: its paths read, the one that is the panel asked when several can be.
        match center_question(&self.doc) {
            Some(Ok(middle)) => {
                self.dirty |= crate::template::edit::center_reference_at(&mut self.doc, middle);
                return;
            }
            Some(Err(pick)) => {
                if let Some(editing) = &mut self.editing {
                    editing.center_pick = Some(*pick);
                }
                ctx.request_repaint();
                return;
            }
            None => {}
        }
        match crate::template::edit::center_reference_panel(&mut self.doc) {
            Ok(moved) => self.dirty |= moved,
            Err(problem) => self.toasts.push(Toast::new(
                "center_panel",
                Intent::Warning,
                tr!("CENTER_TEMPLATE_PANEL_FAILED_TITLE"),
                &problem.text(),
            )),
        }
    }

    /// Adds the shapes found on the template's reference image (see `template::detect`):
    /// its outline and its holes, one element per kind and size. A toast says what was
    /// added, or why the image can't be read.
    /// When the template already has shapes, asks first whether to add to them or replace
    /// them (see [Self::template_detect_modal]). Not while the choices of the last
    /// detection are being made.
    pub(super) fn detect_template_shapes(&mut self, ctx: &egui::Context) {
        if crate::template::edit::reference(&self.doc).is_none() || self.shapes_busy() {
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
            return self
                .toasts
                .push(detect_toast(&Err(Problem::NotImage), false));
        };
        // A drawing (an SVG, a DXF, a PDF of paths): its paths read, as Import shapes reads them,
        // where the reference lies.
        if crate::template::import::is_drawing(&reference) {
            let title = tr!("DETECT_SHAPES_FAILED_TITLE");
            return match crate::template::import::on_reference(&reference) {
                Ok(imported) if imported.candidates.is_empty() => {
                    let text = tr!("IMPORT_SHAPES_NO_CLOSED_PATH");
                    self.toasts
                        .push(Toast::new("detect_shapes", Intent::Warning, title, text));
                }
                Ok(imported) => self.import_shapes_now(ctx, imported, mode),
                Err(e) => {
                    self.toasts
                        .push(Toast::new("detect_shapes", Intent::Error, title, &e));
                }
            };
        }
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
        let seconds = running.started.elapsed().as_secs_f32();
        let title = tr!("DETECT_SHAPES_PROGRESS_TITLE");
        let mut cancel = false;
        crate::app::dialog(ctx, "detect-progress").show(ctx, |ui| {
            let progress = (stage.as_str(), fraction);
            cancel = crate::ui::progress::window(ui, title, progress, seconds, canceling);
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
            Err(problem) => self.toasts.push(detect_toast(&Err(problem), false)),
            Ok(mut found) => {
                // The template's own outline kept: the one found isn't asked about.
                crate::template::edit::drop_kept_outline(&self.doc, &mut found, mode);
                self.found_shapes(ctx, found, mode, false);
            }
        }
    }

    /// The shapes Detect shapes found, or Import shapes read (`imported`): added, or first
    /// the choices left to the user.
    fn found_shapes(
        &mut self,
        ctx: &egui::Context,
        found: crate::template::detect::Shapes,
        mode: crate::template::edit::DetectMode,
        imported: bool,
    ) {
        if found.choices.is_empty() {
            return self.add_found_shapes(ctx, &found, mode, imported);
        }
        if let Some(editing) = &mut self.editing {
            editing.detect_choices = Some(DetectChoices {
                picks: (found.choices.iter())
                    .map(|c| Some(c.default_pick()))
                    .collect(),
                found,
                mode,
                imported,
                step: 0,
                revealed: None,
                dims: DimFields::default(),
                typed: Vec::new(),
                reshaping: Vec::new(),
                moved: Vec::new(),
                skip: false,
            });
        }
    }

    /// Adds the shapes found, the choices made, and says what was added.
    fn add_found_shapes(
        &mut self,
        ctx: &egui::Context,
        found: &crate::template::detect::Shapes,
        mode: crate::template::edit::DetectMode,
        imported: bool,
    ) {
        let added = crate::template::edit::add_found(&mut self.doc, found, mode);
        // A trim line detected on the reference, or imported with the drawing shown as one:
        // both put in the middle of the page. Import shapes without one already puts its
        // trim line there.
        let shown = self.import_reference_pending();
        if (!imported || shown) && found.outline.is_some() && !added.outline_kept {
            crate::template::edit::center_on_page(&mut self.doc);
        }
        // The drawing shown while importing: kept as the reference, if the user wants.
        if shown && let Some(editing) = &mut self.editing {
            editing.ask_keep_reference = true;
        }
        self.toasts.push(detect_toast(&Ok(added), imported));
        // Done: the whole page in view again, after the choices' close-ups.
        self.canvas.fit_pending = true;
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
    /// `typing`: a text field had the keyboard as the frame began, so Enter and Esc were
    /// its.
    pub(super) fn template_detect_choice_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let skip_key = self.shortcuts.texts(ctx).get(&Command::Delete).cloned();
        let Some(p) = self
            .editing
            .as_mut()
            .and_then(|e| e.detect_choices.as_mut())
        else {
            // The outline asked about by Import shapes is drawn by its own bar.
            if self.editing.as_ref().is_none_or(|e| {
                e.import_outline.is_none()
                    && e.import_turn.is_none()
                    && e.outline_pick.is_none()
                    && e.center_pick.is_none()
            }) {
                self.canvas.proposed.clear();
            }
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
                let pick = &mut p.picks[step];
                let key = skip_key.as_ref();
                (act, hovered) = choice_bar(ui, choice, step, n, pick, reshaping, key);
            });
        // The template tour's step about the choices points here, raised above its shade.
        let r = &shown.response;
        crate::ui::tour::mark_on(
            ctx,
            crate::ui::tour::Anchor::DetectChoices,
            r.rect,
            r.layer_id,
        );
        // Skipped with the Delete command: as with Skip.
        if std::mem::take(&mut p.skip) && act.is_none() && p.reshaping.is_empty() {
            p.picks[step] = None;
            act = Some(ChoiceAct::Next);
        }
        // Not while typing in a field, which Esc and Enter leave.
        if act.is_none() && !typing && !ctx.egui_wants_keyboard_input() {
            ctx.input(|i| {
                if i.key_pressed(egui::Key::Escape) {
                    act = Some(ChoiceAct::Cancel);
                } else if i.key_pressed(egui::Key::Enter) {
                    act = Some(ChoiceAct::Next);
                }
            });
        }
        // The shapes asked about, in the fit under the pointer or else the one picked;
        // none when dismissed.
        let fit = hovered.or(p.picks[step]);
        let proposed: Vec<Vec<crate::document::P2>> = fit
            .and_then(|fit| choice.options.get(fit))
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
            if let Some((lo, hi)) = crate::template::edit::bounds(pts) {
                let clear = shown.response.rect.height() + 16.0;
                self.canvas.reveal(lo, hi, clear);
                ctx.request_repaint();
            }
        }
        // The picked fit's sizes, in fields beside it, to set them.
        if let Some(pick) = p.picks[step]
            && let Some(placed) =
                (p.found.choices.get_mut(step)).and_then(|c| c.options.get_mut(pick))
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
                if act == Some(ChoiceAct::Cancel) {
                    self.drop_import_reference();
                }
                // Over, the shapes added or not: the whole page in view again.
                self.canvas.fit_pending = true;
                if act == Some(ChoiceAct::Next)
                    && let Some(p) = &pending
                    && !p.reshaping.is_empty()
                {
                    self.reshape_polygons(ctx, p);
                } else if act == Some(ChoiceAct::Next)
                    && let Some(p) = pending
                {
                    let typed: Vec<bool> = (p.picks.iter().enumerate())
                        .map(|(i, fit)| fit.is_some_and(|fit| p.typed.contains(&(i, fit))))
                        .collect();
                    let found = p.found.resolve(&p.picks, &typed);
                    self.add_found_shapes(ctx, &found, p.mode, p.imported);
                }
            }
        }
    }

    /// Makes each polygon asked about when the template was opened the rounded rectangle
    /// picked for it.
    fn reshape_polygons(&mut self, ctx: &egui::Context, p: &DetectChoices) {
        if p.reshape(&mut self.doc) {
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
        p.nudge(d);
        true
    }

    /// While **Detect shapes** asks which fit to use (not reshaping polygons), the Delete
    /// command skips the shape asked about, as the bar's Skip does, rather than delete a
    /// layer. Whether it did.
    pub(super) fn skip_detect_choice(&mut self) -> bool {
        let p = (self.editing.as_mut())
            .and_then(|e| e.detect_choices.as_mut())
            .filter(|p| p.reshaping.is_empty());
        p.map(|p| p.skip = true).is_some()
    }

    /// Whether **Detect shapes** or **Import shapes** is under way: running, asking a
    /// question, or waiting for the user's choices. Neither starts again meanwhile.
    pub(super) fn shapes_busy(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| {
            e.detect_choices.is_some()
                || e.detecting.is_some()
                || e.import_outline.is_some()
                || e.import_turn.is_some()
                || e.outline_pick.is_some()
                || e.confirm_detect
                || e.import_reference.is_some()
                || e.ask_keep_reference
                || e.ask_units.is_some()
                || e.center_pick.is_some()
                || e.tilt_question.is_some()
                || e.perspective.is_some()
                || e.converting.is_some()
                || e.ask_converter.is_some()
        })
    }

    /// Converts the DWG at `path` to a DXF on a thread of its own (the converter can take
    /// a while, or hang: see `template::dwg`), the DXF then read as `purpose` says, as
    /// the reference or by Import shapes (see [Self::poll_dwg_conversion]).
    ///
    /// When it wasn't converted before, no converter was chosen in Preferences and several
    /// are installed, asks first which to use (see [Self::dwg_converter_modal]).
    pub(super) fn convert_dwg(&mut self, ctx: &egui::Context, purpose: Purpose, path: PathBuf) {
        use crate::template::dwg;
        let Some(editing) = &mut self.editing else {
            return;
        };
        if editing.converting.is_some() || editing.ask_converter.is_some() {
            return;
        }
        let chosen = || {
            dwg::chosen()
                .as_deref()
                .and_then(dwg::converter_at)
                .is_some()
        };
        if let Some(choices) = converter_question(chosen, dwg::all_installed) {
            editing.ask_converter = Some(ConverterAsk::new(purpose, path, choices));
            return;
        }
        self.start_dwg_conversion(ctx, purpose, path, None);
    }

    /// Asks which of the converters installed converts the DWG (see [Self::convert_dwg]),
    /// then converts it with the one picked, kept as the Preferences' choice when
    /// "Remember my choice" is checked. Cancel converts nothing.
    pub(super) fn dwg_converter_modal(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.editing.as_mut().and_then(|e| e.ask_converter.as_mut()) else {
            return;
        };
        let file = file_name(&ask.path);
        let mut answer = (false, false);
        let response = dialog(ctx, "dwg_converter").show(ctx, |ui| {
            answer = converter_body(ui, &file, &ask.choices, &mut ask.pick, &mut ask.remember);
        });
        let (convert, cancel) = answer;
        if !(convert || cancel || response.should_close()) {
            return;
        }
        let Some(ask) = self.editing.as_mut().and_then(|e| e.ask_converter.take()) else {
            return;
        };
        let Some(answer) = ask.answered(convert) else {
            return;
        };
        if answer.remember {
            crate::template::dwg::set_chosen(Some(answer.converter.path().to_path_buf()));
        }
        self.start_dwg_conversion(ctx, answer.purpose, answer.path, Some(answer.converter));
    }

    /// Converts the DWG at `path` on a thread of its own, with `converter` (else the
    /// one found): see [Self::convert_dwg].
    fn start_dwg_conversion(
        &mut self,
        ctx: &egui::Context,
        purpose: Purpose,
        path: PathBuf,
        converter: Option<crate::template::dwg::Converter>,
    ) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let progress = export::Progress::default();
        let shared = progress.clone();
        let file = file_name(&path);
        let job =
            std::thread::spawn(move || crate::template::dwg::to_dxf(&path, &shared, converter));
        editing.converting = Some(ConvertJob {
            job: Some(job),
            progress,
            purpose,
            file,
            started: Instant::now(),
        });
        ctx.request_repaint();
    }

    /// Once a DWG is converted (see [Self::convert_dwg]): its DXF read as the reference or
    /// by Import shapes, or a message saying why it couldn't be converted. Nothing when
    /// it was canceled.
    pub(super) fn poll_dwg_conversion(&mut self, ctx: &egui::Context) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(running) = &mut editing.converting else {
            return;
        };
        if running.job.as_ref().is_some_and(|j| !j.is_finished()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let canceled = running.progress.is_canceled();
        let (purpose, file) = (running.purpose, running.file.clone());
        let result = running.job.take().map(std::thread::JoinHandle::join);
        // Over before the DXF is read: Import shapes doesn't start while it runs.
        editing.converting = None;
        if canceled {
            return;
        }
        match result {
            Some(Ok(Ok(dxf))) if purpose == Purpose::TemplateReference => {
                self.set_template_reference(ctx, &dxf);
            }
            Some(Ok(Ok(dxf))) => self.import_template_shapes(ctx, &dxf),
            Some(Ok(Err(e))) => self.messages.push(e),
            Some(Err(_)) | None => {
                let e = tr!("DWG_CONVERSION_FAILED_UNEXPECTEDLY");
                self.messages
                    .push(tr!("DWG_NOT_CONVERTED", file = file, e = e));
            }
        }
    }

    /// The window shown while a DWG is converted, as while exporting: what it is doing,
    /// a progress bar, the time taken and Cancel. Modal: nothing else is chosen meanwhile.
    pub(super) fn dwg_progress_window(&self, ctx: &egui::Context) {
        let Some(running) = self.editing.as_ref().and_then(|e| e.converting.as_ref()) else {
            return;
        };
        let (fraction, stage) = running.progress.get();
        let canceling = running.progress.is_canceled();
        let seconds = running.started.elapsed().as_secs_f32();
        let title = tr!("DWG_CONVERTING_TITLE", file = running.file);
        let mut cancel = false;
        crate::app::dialog(ctx, "dwg-progress").show(ctx, |ui| {
            let progress = (stage.as_str(), fraction);
            cancel = crate::ui::progress::window(ui, &title, progress, seconds, canceling);
        });
        if cancel {
            running.progress.cancel();
        }
    }

    /// Opens the dialog to choose the drawing (SVG, PDF or DXF) **Import shapes** reads.
    /// When the template already has shapes, asks first whether to add the shapes read to
    /// them or replace them (see [Self::template_detect_modal]), as Detect shapes does.
    pub(super) fn pick_template_shapes(&mut self, ctx: &egui::Context) {
        if self.editing.is_none() || self.shapes_busy() {
            return;
        }
        if crate::template::edit::has_shapes(&self.doc) {
            if let Some(editing) = &mut self.editing {
                editing.import_asked = true;
                editing.confirm_detect = true;
            }
            return;
        }
        self.open_shapes_dialog(ctx, crate::template::edit::DetectMode::Add);
    }

    /// Opens Import shapes' file dialog, the drawing chosen to be added as `mode` says.
    fn open_shapes_dialog(&mut self, ctx: &egui::Context, mode: crate::template::edit::DetectMode) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.import_mode = Some(mode);
        self.request_file(
            ctx,
            Request {
                purpose: Purpose::TemplateShapes,
                title: tr!("IMPORT_TEMPLATE_SHAPES_DIALOG_TITLE"),
                save: false,
                multiple: false,
                filters: with_dwg_if_readable(SHAPES_FILTERS, SHAPES_FILTERS_WITH_DWG),
                default_name: String::new(),
            },
        );
    }

    /// **Import shapes** from the drawing at `path`: its paths read, its outline confirmed
    /// (see [Self::template_import_outline_bar]), and its shapes added to the template's
    /// or replacing them, as answered before the file dialog opened, as Detect shapes
    /// adds what it finds.
    pub(super) fn import_template_shapes(&mut self, ctx: &egui::Context, path: &Path) {
        if self.shapes_busy() {
            return;
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        let mode = (editing.import_mode.take()).unwrap_or(crate::template::edit::DetectMode::Add);
        // A DXF whose units are in doubt: asked first (see [Self::template_units_modal]).
        if let Some(doubt) = units_question(path) {
            let guess = doubt.guess;
            editing.ask_units = Some(UnitsAsk {
                path: path.to_owned(),
                says_inches: doubt.says_inches,
                size: doubt.size,
                then: UnitsFor::Import(mode),
                guess,
                pick: guess,
            });
            return;
        }
        self.import_template_shapes_in(ctx, path, mode, None);
    }

    /// [Self::import_template_shapes] once its units are known: a DXF read at `units` mm
    /// per drawing unit when given.
    fn import_template_shapes_in(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        mode: crate::template::edit::DetectMode,
        units: Option<f64>,
    ) {
        match read_drawing(path, units) {
            Ok(imported) => {
                let imported = (self.show_import_reference(ctx, path, units)).unwrap_or(imported);
                self.import_shapes_now(ctx, imported, mode);
            }
            Err(toast) => self.toasts.push(toast),
        }
    }

    /// The question asked before Import shapes reads a DXF that doesn't say its units, or
    /// it is made the reference: millimeters or inches (the guess selected to start with),
    /// then Import, or Cancel (nothing imported, the reference it had stays).
    pub(super) fn template_units_modal(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.editing.as_mut().and_then(|e| e.ask_units.as_mut()) else {
            return;
        };
        let file = file_name(&ask.path);
        let mut answer = (false, false);
        let response = dialog(ctx, "import_units").show(ctx, |ui| {
            answer = units_body(
                ui,
                &file,
                ask.says_inches,
                ask.size,
                ask.guess,
                &mut ask.pick,
            );
        });
        let (import, cancel) = answer;
        if !(import || cancel || response.should_close()) {
            return;
        }
        let Some(ask) = self.editing.as_mut().and_then(|e| e.ask_units.take()) else {
            return;
        };
        if !import {
            return;
        }
        let units = Some(ask.pick);
        match ask.then {
            UnitsFor::Import(mode) => self.import_template_shapes_in(ctx, &ask.path, mode, units),
            UnitsFor::Reference => self.load_template_reference(ctx, &ask.path, units),
        }
    }

    /// When the template has no reference, shows the drawing at `path` as its reference
    /// while Import shapes runs (see `import_reference`), centered on the template, and
    /// reads its paths where it shows them. None when it has one, or the drawing can't be
    /// shown at its true size: the import goes on without.
    fn show_import_reference(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        units: Option<f64>,
    ) -> Option<crate::template::import::Imported> {
        self.editing.as_ref()?;
        let (id, read) = show_drawing_as_reference(&mut self.doc, ctx, path, units)?;
        if let Some(editing) = &mut self.editing {
            editing.import_reference = Some(id);
        }
        Some(read)
    }

    /// The reference Import shapes showed, taken off (the import canceled, or the user
    /// didn't keep it).
    pub(super) fn drop_import_reference(&mut self) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.ask_keep_reference = false;
        if let Some(id) = editing.import_reference.take() {
            crate::template::edit::remove_reference(&mut self.doc, id);
        }
    }

    /// Whether Import shapes shows a reference of its own, not yet kept or taken off.
    pub(super) fn import_reference_pending(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|e| e.import_reference.is_some())
    }

    /// Asks which path is the outline, when there are several to choose from; else goes
    /// on with the one there is.
    fn import_shapes_now(
        &mut self,
        ctx: &egui::Context,
        imported: crate::template::import::Imported,
        mode: crate::template::edit::DetectMode,
    ) {
        match OutlinePick::new(&self.doc, imported, mode) {
            Ok((imported, only)) => self.import_with_outline(ctx, &imported, only, mode),
            Err(pick) => {
                if let Some(editing) = &mut self.editing {
                    editing.import_outline = Some(*pick);
                }
                ctx.request_repaint();
            }
        }
    }

    /// The imported drawing's shapes, path `outline` its outline: added, or first the
    /// choices left to the user, as Detect shapes' (see [Self::template_detect_choice_bar]).
    fn import_with_outline(
        &mut self,
        ctx: &egui::Context,
        imported: &crate::template::import::Imported,
        outline: usize,
        mode: crate::template::edit::DetectMode,
    ) {
        // Drawn the other way from the page: asked how to turn it first.
        if let Some(portrait) = super::template_turn::needs_turn(
            &self.doc,
            imported,
            outline,
            mode,
            self.import_reference_pending(),
        ) {
            self.ask_turn(ctx, imported.clone(), outline, mode, portrait);
            return;
        }
        self.import_turned(ctx, imported, outline, mode);
    }

    /// The imported drawing's shapes, path `outline` its outline, the drawing turned as
    /// asked (see [Self::template_import_turn_bar]): added, or first the choices left to
    /// the user, as Detect shapes'.
    pub(super) fn import_turned(
        &mut self,
        ctx: &egui::Context,
        imported: &crate::template::import::Imported,
        outline: usize,
        mode: crate::template::edit::DetectMode,
    ) {
        let at = crate::template::edit::import_center(&self.doc, mode);
        let shown = self.import_reference_pending();
        // The drawing shown as the reference, the template keeping its own trim line: moved
        // so that the path picked lies on it, as the shapes read then do.
        let moved = if shown && crate::template::edit::keeps_outline(&self.doc, mode) {
            move_reference_to(&mut self.doc, imported, outline, at)
        } else {
            None
        };
        let imported = moved.as_ref().unwrap_or(imported);
        let mut found = imported.shapes(outline, at);
        // The template's own outline kept: the one read isn't asked about.
        crate::template::edit::drop_kept_outline(&self.doc, &mut found, mode);
        // Read on the reference: detected, as far as the user is told; the drawing shown
        // only while importing, imported.
        self.found_shapes(ctx, found, mode, !imported.in_place || shown);
    }

    /// The question **Import shapes** asks first, when the drawing has several paths that
    /// could be the panel's outline: which one is, in a bar at the bottom of the canvas as
    /// Detect shapes' choices, the one picked (or under the pointer) drawn dotted. Next
    /// (Enter) goes on with the holes inside it; Cancel (Esc) adds nothing.
    /// `typing`: a text field had the keyboard as the frame began, so Enter and Esc were
    /// its.
    pub(super) fn template_import_outline_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let Some(p) = self
            .editing
            .as_mut()
            .and_then(|e| e.import_outline.as_mut())
        else {
            return;
        };
        let Some(act) = outline_step(ctx, p, &mut self.canvas, typing) else {
            return;
        };
        let Some(p) = self.editing.as_mut().and_then(|e| e.import_outline.take()) else {
            return;
        };
        if act == ChoiceAct::Next
            && let PickFor::Import(mode) = p.purpose
            && let Some(&(outline, _)) = p.options.get(p.pick)
        {
            self.import_with_outline(ctx, &p.imported, outline, mode);
        } else {
            self.drop_import_reference();
        }
    }

    /// **Center the panel**'s question which path of the drawing reference is the panel
    /// (see [center_question]), in a bar as Import shapes asks for the trim line: Center
    /// lines it up, Cancel (Esc) leaves the reference where it is. `typing`: a text field
    /// had the keyboard as the frame began, so Enter and Esc were its.
    pub(super) fn template_center_pick_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let Some(p) = self.editing.as_mut().and_then(|e| e.center_pick.as_mut()) else {
            return;
        };
        let Some(act) = outline_step(ctx, p, &mut self.canvas, typing) else {
            return;
        };
        let Some(p) = self.editing.as_mut().and_then(|e| e.center_pick.take()) else {
            return;
        };
        if act == ChoiceAct::Next
            && let Some(middle) = (p.options.get(p.pick)).and_then(|&(i, _)| p.imported.middle(i))
        {
            self.dirty |= crate::template::edit::center_reference_at(&mut self.doc, middle);
        }
    }

    /// Asks which shape of an outline group of several is the outline (see
    /// [shape_outline_step]). Done keeps it and deletes the others; Cancel (an SVG file's
    /// shapes only) adds nothing. Once the question asked when the template was opened
    /// is over, however it ended, offers to simplify its polygons. `typing`: a text field
    /// had the keyboard as the frame began, so Enter and Esc were its.
    pub(super) fn template_outline_pick_bar(&mut self, ctx: &egui::Context, typing: bool) {
        // In step with the document: what Undo brings back is asked about again.
        let mut ended = false;
        if let Some(editing) = &mut self.editing {
            ended = sync_outline_pick(&mut self.doc, &mut editing.outline_pick);
        }
        if ended {
            self.dirty = true;
            self.outline_picked();
        }
        let Some(p) = self.editing.as_mut().and_then(|e| e.outline_pick.as_mut()) else {
            return;
        };
        let Some(act) = shape_outline_step(ctx, p, &mut self.canvas, &self.doc, typing) else {
            return;
        };
        let Some(p) = self.editing.as_mut().and_then(|e| e.outline_pick.take()) else {
            return;
        };
        match act {
            ChoiceAct::Next if p.cancelable => {
                // An SVG file's shape, added only now: one step for Undo. Never a second
                // outline.
                if crate::template::edit::outline_layer(&self.doc).is_none()
                    && crate::template::edit::outline_to_pick(&self.doc).is_none()
                    && let Some(layer) = p.pending.get(p.pick).cloned()
                {
                    let id = crate::template::edit::make_outline_from(&mut self.doc, layer);
                    self.selected = Some(id);
                    self.dirty = true;
                    crate::document::shape::sync(ctx, &mut self.doc, true);
                }
            }
            ChoiceAct::Next => {
                // Not a shape (a group added into the outline group): asked again.
                if let Some(&keep) = p.shapes.get(p.pick)
                    && crate::template::edit::keep_outline(&mut self.doc, p.group, keep)
                {
                    self.selected = Some(keep);
                    self.dirty = true;
                    self.outline_picked();
                }
            }
            // Canceled (an SVG file's shapes): nothing was added.
            _ => {}
        }
    }

    /// The question which shape is the outline is over: the offer to simplify the
    /// polygons, held back while it was asked on opening, comes now, once.
    fn outline_picked(&mut self) {
        if self
            .editing
            .as_mut()
            .is_some_and(|e| std::mem::take(&mut e.simplify_after_pick))
        {
            self.offer_simplify();
        }
    }

    /// Opens the dialog to choose the reference of the template being edited; during the
    /// template tour's step choosing it, in the folder of the tour's sample, offering it.
    pub(super) fn pick_template_reference(&mut self, ctx: &egui::Context) {
        if self.editing.is_none() {
            return;
        }
        let sample = self.tour_sample_offered();
        self.request_file_offering(
            ctx,
            Request {
                purpose: Purpose::TemplateReference,
                title: tr!("TEMPLATE_REFERENCE_DIALOG_TITLE"),
                save: false,
                multiple: false,
                filters: with_dwg_if_readable(REFERENCE_FILTERS, REFERENCE_FILTERS_WITH_DWG),
                default_name: String::new(),
            },
            sample.as_deref(),
        );
    }

    /// Makes the file at `path` the reference of the template being edited, in place of
    /// the one it had, and selects it.
    pub(super) fn set_template_reference(&mut self, ctx: &egui::Context, path: &Path) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        // A DXF whose units are in doubt: asked first (see [Self::template_units_modal]),
        // rather than warned about the size guessed.
        if let Some(doubt) = units_question(path) {
            let guess = doubt.guess;
            editing.ask_units = Some(UnitsAsk {
                path: path.to_owned(),
                says_inches: doubt.says_inches,
                size: doubt.size,
                then: UnitsFor::Reference,
                guess,
                pick: guess,
            });
            return;
        }
        self.load_template_reference(ctx, path, None);
    }

    /// [Self::set_template_reference] once its units are known: a DXF read at `units` mm
    /// per drawing unit when given.
    fn load_template_reference(&mut self, ctx: &egui::Context, path: &Path, units: Option<f64>) {
        if self.editing.is_none() {
            return;
        }
        let id = self.doc.alloc_id();
        let loaded = crate::template::reference::load_with_units(id, path, units);
        let (mut layer, size_guessed) = match loaded {
            Ok(l) => (l.layer, l.size_guessed),
            Err(e) => return self.messages.push(e),
        };
        if let Err(e) = Self::load_reference(ctx, &mut layer) {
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
        self.place_template_reference(ctx, layer);
    }

    /// Makes `layer` the reference of the template being edited, in place of the one it
    /// had; then offers to straighten it if the panel on it is tilted (see
    /// [Self::poll_tilt]).
    fn place_template_reference(&mut self, ctx: &egui::Context, layer: Layer) {
        // Asked about the one it replaces.
        self.drop_reference_questions();
        // Not selected: it isn't picked on the canvas, its settings are in Template
        // properties.
        let id = crate::template::edit::set_reference(&mut self.doc, layer);
        if self.selected.is_some_and(|s| self.doc.layer(s).is_none()) || self.selected == Some(id) {
            self.selected = None;
        }
        self.dirty = true;
        self.measure_reference_tilt(ctx);
    }

    /// Once Import shapes has added the shapes, with the drawing shown as the reference
    /// (see `import_reference`): keep it as the template's reference, or take it off (Esc
    /// too).
    pub(super) fn template_keep_reference_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.ask_keep_reference) {
            return;
        }
        let file = crate::template::edit::reference(&self.doc)
            .map(|l| file_name(&l.source))
            .unwrap_or_default();
        let mut answer = (false, false);
        let response = dialog(ctx, "keep_import_reference").show(ctx, |ui| {
            answer = keep_reference_body(ui, &file);
        });
        let (keep, remove) = answer;
        if keep {
            if let Some(editing) = &mut self.editing {
                editing.ask_keep_reference = false;
                editing.import_reference = None;
            }
            self.dirty = true;
        } else if remove || response.should_close() {
            self.drop_import_reference();
        }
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
            self.place_template_reference(ctx, *layer);
        }
    }

    /// Whether a template can be made or edited now: not while one is edited, an import
    /// waits for the user's choice, the template manager is open (editing would start
    /// under it) or the assistant works.
    pub(super) fn can_start_template_editing(&self) -> bool {
        self.editing.is_none()
            && self.pending_import.is_none()
            && self.template_manager.is_none()
            && !self.assistant_running()
    }

    /// The Template panel's Edit button, at the right of its title, where the other panels
    /// have their menu.
    pub(super) fn edit_template_button(&mut self, ui: &mut egui::Ui) {
        if self.current_entry().is_none() {
            return;
        }
        let keys = self.shortcuts.texts(ui.ctx());
        let icon = crate::ui::layers::Tool::Pencil;
        let can = self.can_start_template_editing();
        let hint = tr!("EDIT_PROJECT_TEMPLATE_HINT");
        let tip = crate::ui::shortcuts::with_key(hint, keys.get(&Command::EditTemplate));
        if crate::ui::layers::field_icon(ui, icon, can, &tip).clicked() {
            self.run_command(ui.ctx(), Command::EditTemplate);
        }
    }
}

/// What was asked in the bar of **Detect shapes**' choices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ChoiceAct {
    Back,
    Next,
    Cancel,
}

/// The bar of **Detect shapes**' choices: choice `step` of `n` (one shape), its fits
/// (`pick` the one picked), Next (Finish for the last, adding the shapes), Skip (`pick` then
/// `None`, and on to the next, in one click; its shortcut `skip_key`, the Delete
/// command's; not while `reshaping` the template's polygons), Back and Cancel. Returns
/// what was clicked and the fit under the pointer.
pub(super) fn choice_bar(
    ui: &mut egui::Ui,
    choice: &crate::template::detect::Choice,
    step: usize,
    n: usize,
    pick: &mut Option<usize>,
    reshaping: bool,
    skip_key: Option<&String>,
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
            ui.add_space(TEXT_GAP);
            ui.label(if reshaping {
                tr!("POLYGON_RECT_CHOICE_TEXT")
            } else {
                tr!("DETECT_SHAPES_CHOICE_TEXT")
            });
            ui.weak(tr!("DETECT_SHAPES_CHOICE_NUDGE"));
            ui.add_space(BLOCK_GAP);
            for (i, option) in choice.options.iter().enumerate() {
                let text = crate::template::edit::describe_detected(option);
                if ui.radio_value(pick, Some(i), text).hovered() {
                    hovered = Some(i);
                }
            }
            // Skipped, come back to: a fit picked brings it back.
            if !reshaping && pick.is_none() {
                ui.weak(tr!("DETECT_SHAPES_DISMISSED"));
            }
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
                // Left out (a speck, a mark that is no hole), and on to the next.
                if !reshaping {
                    let hint =
                        crate::ui::shortcuts::with_key(tr!("DETECT_SHAPES_DISMISS_HINT"), skip_key);
                    if ui
                        .button(tr!("DETECT_SHAPES_DISMISS"))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        *pick = None;
                        act = Some(ChoiceAct::Next);
                    }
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

/// Shows the drawing at `path` as the reference of the template `doc`, centered on it
/// (a DXF at `units` mm per drawing unit when given), and reads its paths where it
/// shows them: (the reference's layer id, the paths). None,
/// no layer added (an id may be used up), when the template has a reference, or the
/// drawing can't be shown at its true size or has no closed path.
pub(super) fn show_drawing_as_reference(
    doc: &mut Document,
    ctx: &egui::Context,
    path: &Path,
    units: Option<f64>,
) -> Option<(u64, crate::template::import::Imported)> {
    use crate::template::{edit, import};
    if edit::reference(doc).is_some() {
        return None;
    }
    let loaded = crate::template::reference::load_with_units(doc.alloc_id(), path, units).ok()?;
    if loaded.size_guessed {
        return None;
    }
    let mut layer = loaded.layer;
    ArtworkApp::load_reference(ctx, &mut layer).ok()?;
    let id = edit::set_reference(doc, layer);
    let read = edit::reference(doc)
        .and_then(|l| import::on_reference(l).ok())
        .filter(|i| !i.candidates.is_empty());
    if read.is_none() {
        edit::remove_reference(doc, id);
    }
    Some((id, read?))
}

/// Moves the reference of `doc` so that the middle of path `outline` of what was read on
/// it (`imported`) is at `at`, and reads its paths again where they now are.
pub(super) fn move_reference_to(
    doc: &mut Document,
    imported: &crate::template::import::Imported,
    outline: usize,
    at: crate::document::P2,
) -> Option<crate::template::import::Imported> {
    let mid = imported.middle(outline)?;
    // Read where it goes first: it stays put when the drawing can't be read again.
    let mut moved = crate::template::edit::reference(doc)?.clone();
    let c = &mut moved.transform.center;
    *c = [c[0] + at[0] - mid[0], c[1] + at[1] - mid[1]];
    let read = crate::template::import::on_reference(&moved).ok()?;
    crate::template::edit::reference_mut(doc)?.transform.center = moved.transform.center;
    Some(read)
}

/// The drawing at `path` read for **Import shapes** (a DXF at `units` mm per drawing
/// unit when given), its paths prepared; or the toast saying why there is nothing to
/// import (unreadable, or no closed path).
pub(super) fn read_drawing(
    path: &Path,
    units: Option<f64>,
) -> Result<crate::template::import::Imported, Toast> {
    let key = "import_shapes";
    let title = tr!("IMPORT_SHAPES_FAILED_TITLE");
    let imported = match crate::template::import::read(path, units) {
        Ok(items) => crate::template::import::prepare(items),
        Err(e) => return Err(Toast::new(key, Intent::Error, title, &e)),
    };
    if imported.candidates.is_empty() {
        let text = tr!("IMPORT_SHAPES_NO_CLOSED_PATH");
        return Err(Toast::new(key, Intent::Warning, title, text));
    }
    Ok(imported)
}

/// One frame of **Import shapes**' outline question over `canvas`: its bar (see
/// [outline_bar]) at the bottom, the path picked (or under the pointer) drawn dotted, and
/// every path offered brought into view the first time. Returns the answer: Next (Enter)
/// or Cancel (Esc), not the keys while `typing` (a text field had the keyboard as the
/// frame began: the Enter or Esc that leaves it is its); once answered, nothing is
/// proposed on the canvas any more and the page is fitted again.
pub(super) fn outline_step(
    ctx: &egui::Context,
    p: &mut OutlinePick,
    canvas: &mut crate::ui::canvas::CanvasState,
    typing: bool,
) -> Option<ChoiceAct> {
    let mut act = None;
    let mut hovered = None;
    let rect = canvas.rect;
    let shown = egui::Area::new(egui::Id::unique("import_outline_bar"))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            (act, hovered) = outline_bar(ui, p.purpose, &p.options, &mut p.pick);
        });
    if act.is_none() && !typing && !ctx.egui_wants_keyboard_input() {
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                act = Some(ChoiceAct::Cancel);
            } else if i.key_pressed(egui::Key::Enter) {
                act = Some(ChoiceAct::Next);
            }
        });
    }
    if act.is_some() {
        canvas.proposed.clear();
        canvas.fit_pending = true;
        return act;
    }
    let shown_fit = hovered.unwrap_or(p.pick);
    let proposed: Vec<Vec<crate::document::P2>> = (p.options.get(shown_fit))
        .map(|(_, placed)| placed.outline())
        .into_iter()
        .collect();
    if proposed != canvas.proposed {
        canvas.proposed = proposed;
        ctx.request_repaint();
    }
    // Every path offered brought into view once, clear of the bar.
    if !p.revealed {
        p.revealed = true;
        let pts = p.options.iter().flat_map(|(_, placed)| placed.outline());
        if let Some((lo, hi)) = crate::template::edit::bounds(pts) {
            let clear = shown.response.rect.height() + 16.0;
            canvas.reveal(lo, hi, clear);
            ctx.request_repaint();
        }
    }
    None
}

/// Asks which shape of outline group `p.group` is the outline, in a bar at the bottom of
/// the canvas as Import shapes asks for the panel's outline: the shape picked (or under the
/// pointer) drawn dotted, all of them brought into view the first time. Returns the answer:
/// Done (Enter), or Cancel (Esc) when `p.cancelable`; not the keys while `typing` (a text
/// field had the keyboard as the frame began: the Enter or Esc that leaves it is its).
pub(super) fn shape_outline_step(
    ctx: &egui::Context,
    p: &mut ShapeOutlinePick,
    canvas: &mut crate::ui::canvas::CanvasState,
    doc: &crate::document::Document,
    typing: bool,
) -> Option<ChoiceAct> {
    // The shapes offered: an SVG file's, kept aside, or the outline group's.
    let layers: Vec<Option<&crate::document::Layer>> = if p.pending.is_empty() {
        p.shapes.iter().map(|&id| doc.layer(id)).collect()
    } else {
        p.pending.iter().map(Some).collect()
    };
    let shapes: Vec<Vec<Vec<crate::document::P2>>> = (layers.iter())
        .map(|l| {
            (l.map(crate::document::shape::page_contours))
                .unwrap_or_default()
                .into_iter()
                .map(|(points, _)| points)
                .collect()
        })
        .collect();
    let labels: Vec<String> = (layers.iter().zip(&shapes))
        .map(|(l, contours)| {
            let name = l.map_or("", |l| l.name.as_str());
            match crate::template::edit::bounds(contours.iter().flatten().copied()) {
                Some((lo, hi)) => {
                    format!("{name} — {:.1} × {:.1} mm", hi[0] - lo[0], hi[1] - lo[1])
                }
                None => name.to_owned(),
            }
        })
        .collect();
    let mut act = None;
    let mut hovered = None;
    let rect = canvas.rect;
    let shown = egui::Area::new(egui::Id::unique("outline_pick_bar"))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            (act, hovered) = shape_outline_bar(ui, &labels, &mut p.pick, p.cancelable);
        });
    if act.is_none() && !typing && !ctx.egui_wants_keyboard_input() {
        ctx.input(|i| {
            if p.cancelable && i.key_pressed(egui::Key::Escape) {
                act = Some(ChoiceAct::Cancel);
            } else if i.key_pressed(egui::Key::Enter) {
                act = Some(ChoiceAct::Next);
            }
        });
    }
    if act.is_some() {
        canvas.proposed.clear();
        canvas.fit_pending = true;
        return act;
    }
    let shown_pick = hovered.unwrap_or(p.pick);
    let proposed = shapes.get(shown_pick).cloned().unwrap_or_default();
    if proposed != canvas.proposed {
        canvas.proposed = proposed;
        ctx.request_repaint();
    }
    // Every shape offered brought into view once, clear of the bar.
    if !p.revealed {
        p.revealed = true;
        let pts = shapes.iter().flatten().flatten().copied();
        if let Some((lo, hi)) = crate::template::edit::bounds(pts) {
            let clear = shown.response.rect.height() + 16.0;
            canvas.reveal(lo, hi, clear);
            ctx.request_repaint();
        }
    }
    None
}

/// The bar asking which of an outline group's shapes (`labels`, their names and sizes)
/// is the outline, `pick` the one picked: Done, and Cancel when `cancelable` (an SVG
/// file's shapes). Returns what was clicked and the shape under the pointer.
fn shape_outline_bar(
    ui: &mut egui::Ui,
    labels: &[String],
    pick: &mut usize,
    cancelable: bool,
) -> (Option<ChoiceAct>, Option<usize>) {
    let (mut act, mut hovered) = (None, None);
    let accent = ui.visuals().selection.bg_fill;
    let n = labels.len();
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.strong(tr!("OUTLINE_PICK_QUESTION"));
            ui.add_space(TEXT_GAP);
            if cancelable {
                ui.label(tr!("OUTLINE_PICK_SVG_TEXT", n = n));
            } else {
                ui.label(tr!("OUTLINE_PICK_TEXT", n = n));
            }
            ui.add_space(BLOCK_GAP);
            for (i, label) in labels.iter().enumerate() {
                if ui.radio_value(pick, i, label).hovered() {
                    hovered = Some(i);
                }
            }
            dialog_button_row(ui, |ui| {
                let hint = crate::ui::shortcuts::with_key(
                    tr!("OUTLINE_PICK_DONE"),
                    Some(&"Enter".to_owned()),
                );
                if ui
                    .button(tr!("OUTLINE_PICK_DONE"))
                    .on_hover_text(hint)
                    .clicked()
                {
                    act = Some(ChoiceAct::Next);
                }
                if cancelable {
                    at_left_edge(ui, |ui| {
                        let hint =
                            crate::ui::shortcuts::with_key(tr!("CANCEL"), Some(&"Esc".to_owned()));
                        if ui.button(tr!("CANCEL")).on_hover_text(hint).clicked() {
                            act = Some(ChoiceAct::Cancel);
                        }
                    });
                }
            });
        });
    (act, hovered)
}

/// Keeps the question which shape is the outline in step with the document: asked
/// (not cancelable) while an outline group of several shapes is there, an older
/// template's or one Undo brought back; its shapes read again. A group left with one
/// shape makes it the outline; one left with none is taken away (no outline, which
/// Outline adds again); gone, it ends the question. An SVG file's shapes, kept aside,
/// aren't in the document: left as they are. Whether it ended the question.
pub(super) fn sync_outline_pick(
    doc: &mut crate::document::Document,
    pick: &mut Option<ShapeOutlinePick>,
) -> bool {
    if pick.as_ref().is_some_and(|p| p.cancelable) {
        return false;
    }
    match crate::template::edit::outline_to_pick(doc) {
        Some((group, shapes)) => match pick {
            Some(p) => {
                p.group = group;
                if p.shapes != shapes {
                    // The shape picked stays picked, wherever it now is; the first one if
                    // it is gone.
                    let picked = p.shapes.get(p.pick).copied();
                    p.pick = (shapes.iter())
                        .position(|&id| Some(id) == picked)
                        .unwrap_or(0);
                    p.shapes = shapes;
                }
            }
            None => {
                *pick = Some(ShapeOutlinePick {
                    group,
                    shapes,
                    pending: Vec::new(),
                    pick: 0,
                    revealed: false,
                    cancelable: false,
                });
            }
        },
        None => {
            // Asked about, and left with one shape (the others deleted meanwhile): it is
            // the outline.
            let Some(p) = pick.take() else {
                return false;
            };
            let left = (doc.node(p.group).and_then(Node::as_group)).map(|g| {
                match g.children.as_slice() {
                    [Node::Layer(l)] => Some(l.id),
                    _ => None,
                }
                .ok_or(g.children.is_empty())
            });
            match left {
                Some(Ok(id)) => {
                    crate::template::edit::keep_outline(doc, p.group, id);
                }
                // Left empty: no outline, as such a group opens.
                Some(Err(true)) => doc.layers.retain(|n| n.id() != p.group),
                _ => {}
            }
            return true;
        }
    }
    false
}

/// **Center the panel** on a drawing reference (an SVG, a DXF, a PDF of paths) of `doc`:
/// its closed paths read where it shows them (see `template::import::on_reference`), and
/// the question which one is the panel, the one nearest the trim line's size picked to
/// start with (without a trim line, the one enclosing the most); or, when only one can
/// be, its middle on the page. None for an image, or a drawing whose paths can't be read
/// or that has no closed path: its panel is then found on its image.
pub(super) fn center_question(
    doc: &crate::document::Document,
) -> Option<Result<crate::document::P2, Box<OutlinePick>>> {
    use crate::template::{edit, import};
    let layer = edit::reference(doc).filter(|l| import::is_drawing(l))?;
    let imported = import::on_reference(layer).ok()?;
    let options = imported.candidate_shapes([0.0; 2]);
    if let [(only, _)] = options[..] {
        return imported.middle(only).map(Ok);
    }
    if options.is_empty() {
        return None;
    }
    let trim = edit::outline_bounds(doc).map(|(lo, hi)| [hi[0] - lo[0], hi[1] - lo[1]]);
    let pick = trim.map_or(0, |size| nearest_in_size(&options, size));
    Some(Err(Box::new(OutlinePick {
        imported,
        options,
        pick,
        purpose: PickFor::Center,
        revealed: false,
    })))
}

/// Of `options`, the one whose box is nearest `size` (mm), by the ratios of their widths
/// and heights.
fn nearest_in_size(
    options: &[(usize, crate::template::detect::Placed)],
    size: crate::document::P2,
) -> usize {
    let off = |placed: &crate::template::detect::Placed| {
        crate::template::edit::bounds(placed.outline()).map_or(f32::INFINITY, |(lo, hi)| {
            let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
            (w / size[0]).ln().abs() + (h / size[1]).ln().abs()
        })
    };
    (0..options.len())
        .min_by(|&a, &b| off(&options[a].1).total_cmp(&off(&options[b].1)))
        .unwrap_or(0)
}

/// The bar of **Import shapes**' question: which of `options` (the paths that could be the
/// outline, as shapes) is the panel's outline, `pick` the one picked; Next and Cancel. Or,
/// for `purpose` [PickFor::Center], which is the panel to center: Center and Cancel.
/// Returns what was clicked and the option under the pointer.
pub(super) fn outline_bar(
    ui: &mut egui::Ui,
    purpose: PickFor,
    options: &[(usize, crate::template::detect::Placed)],
    pick: &mut usize,
) -> (Option<ChoiceAct>, Option<usize>) {
    let (mut act, mut hovered) = (None, None);
    let (question, text, next, cancel_hint) = match purpose {
        PickFor::Import(_) => (
            tr!("IMPORT_SHAPES_OUTLINE_QUESTION"),
            tr!("IMPORT_SHAPES_OUTLINE_TEXT"),
            tr!("DETECT_SHAPES_NEXT"),
            tr!("IMPORT_SHAPES_CANCEL_HINT"),
        ),
        PickFor::Center => (
            tr!("CENTER_PANEL_PICK_QUESTION"),
            tr!("CENTER_PANEL_PICK_TEXT"),
            tr!("CENTER_PANEL_PICK_DONE"),
            tr!("CENTER_PANEL_PICK_CANCEL_HINT"),
        ),
    };
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.strong(question);
            ui.add_space(TEXT_GAP);
            ui.label(text);
            ui.add_space(BLOCK_GAP);
            for (i, (_, option)) in options.iter().enumerate() {
                let text = crate::template::edit::describe_detected(option);
                if ui.radio_value(pick, i, text).hovered() {
                    hovered = Some(i);
                }
            }
            dialog_button_row(ui, |ui| {
                if ui.button(next).clicked() {
                    act = Some(ChoiceAct::Next);
                }
                at_left_edge(ui, |ui| {
                    let hint = crate::ui::shortcuts::with_key(cancel_hint, Some(&"Esc".to_owned()));
                    if ui.button(tr!("CANCEL")).on_hover_text(hint).clicked() {
                        act = Some(ChoiceAct::Cancel);
                    }
                });
            });
        });
    (act, hovered)
}

/// Several shapes waiting for the user to pick the one that is the outline: those of an
/// outline group (see `template::edit::outline_to_pick`), a template saved so, or an SVG
/// file's, kept aside (`pending`) by Outline > Path from an SVG file.
pub(super) struct ShapeOutlinePick {
    /// The outline group; none for an SVG file's shapes.
    pub(super) group: u64,
    /// The shapes' ids, top of the list first.
    pub(super) shapes: Vec<u64>,
    /// An SVG file's shapes, not in the document: the one picked is added as the outline.
    pub(super) pending: Vec<crate::document::Layer>,
    /// The one picked, in `shapes`.
    pub(super) pick: usize,
    /// The shapes were brought into view.
    pub(super) revealed: bool,
    /// Cancel (Esc) takes the group away, adding nothing: an SVG file's shapes. A
    /// template opened can't go on without its outline picked.
    pub(super) cancelable: bool,
}

/// What a path is picked for in an [OutlinePick].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PickFor {
    /// **Import shapes**' trim line, the shapes then added as the mode says.
    Import(crate::template::edit::DetectMode),
    /// **Center the panel**: the panel on a drawing reference (see [center_question]).
    Center,
}

/// **Import shapes** or **Center the panel** waiting for the user to say which path is
/// the outline, or the panel.
pub(super) struct OutlinePick {
    pub(super) imported: crate::template::import::Imported,
    /// The paths offered, as indexes in `imported.items`, each as the shape it makes.
    pub(super) options: Vec<(usize, crate::template::detect::Placed)>,
    /// The one picked, in `options`.
    pub(super) pick: usize,
    pub(super) purpose: PickFor,
    /// The paths offered were brought into view.
    pub(super) revealed: bool,
}

impl OutlinePick {
    /// The question which of `imported`'s paths is the outline, its shapes placed as they
    /// will be added to `doc` (see `edit::import_center`); or, when only one path can be,
    /// `imported` back with that path, nothing to ask.
    pub(super) fn new(
        doc: &crate::document::Document,
        imported: crate::template::import::Imported,
        mode: crate::template::edit::DetectMode,
    ) -> Result<(crate::template::import::Imported, usize), Box<Self>> {
        if let [only] = imported.candidates[..] {
            return Ok((imported, only));
        }
        let at = crate::template::edit::import_center(doc, mode);
        let options = imported.candidate_shapes(at);
        Err(Box::new(Self {
            imported,
            options,
            pick: 0,
            purpose: PickFor::Import(mode),
            revealed: false,
        }))
    }
}

/// Shapes **Detect shapes** found, waiting for the user to choose between two fits for
/// some of them.
pub(super) struct DetectChoices {
    pub(super) found: crate::template::detect::Shapes,
    /// Added to the template's shapes or replacing them.
    pub(super) mode: crate::template::edit::DetectMode,
    /// Read from a file by **Import shapes**, not detected on the reference.
    pub(super) imported: bool,
    /// The fit chosen for each of `found.choices`: an index in its options, 0 the closer;
    /// at first [default_pick](crate::template::detect::Choice::default_pick). `None` for
    /// a shape dismissed: it isn't added.
    pub(super) picks: Vec<Option<usize>>,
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
    /// The Delete command asked to skip the choice shown: left out at the next frame, as
    /// with the bar's Skip.
    pub(super) skip: bool,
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

/// A DWG to convert, waiting for the converter to use (see `dwg_converter_modal`).
pub(super) struct ConverterAsk {
    /// What the DXF is for: the reference, or Import shapes.
    purpose: Purpose,
    /// The DWG.
    path: PathBuf,
    /// The converters installed, in the order they are found.
    choices: Vec<crate::template::dwg::Converter>,
    /// The one picked, an index in `choices`.
    pick: usize,
    /// Keep it as the converter chosen in Preferences.
    remember: bool,
}

impl ConverterAsk {
    /// Asks about `choices` for the DWG at `path`, the first one picked.
    fn new(purpose: Purpose, path: PathBuf, choices: Vec<crate::template::dwg::Converter>) -> Self {
        Self {
            purpose,
            path,
            choices,
            pick: 0,
            remember: false,
        }
    }

    /// What to convert with once answered: nothing when canceled (`convert` false).
    fn answered(self, convert: bool) -> Option<ConverterAnswer> {
        let converter = self
            .choices
            .into_iter()
            .nth(self.pick)
            .filter(|_| convert)?;
        Some(ConverterAnswer {
            purpose: self.purpose,
            path: self.path,
            converter,
            remember: self.remember,
        })
    }
}

/// The converter picked to convert a DWG with (see [ConverterAsk::answered]).
#[derive(Debug, PartialEq)]
struct ConverterAnswer {
    purpose: Purpose,
    path: PathBuf,
    converter: crate::template::dwg::Converter,
    /// Kept as the converter chosen in Preferences.
    remember: bool,
}

/// The converters to ask about before converting a DWG: those `installed` when there
/// are several, unless one was `chosen` in Preferences. Asked each time, a DWG
/// converted before too: the user may want the other converter's result (each converter's
/// is kept apart, see `template::dwg`). The folders are looked in only when none was
/// chosen.
fn converter_question(
    chosen: impl FnOnce() -> bool,
    installed: impl FnOnce() -> Vec<crate::template::dwg::Converter>,
) -> Option<Vec<crate::template::dwg::Converter>> {
    if chosen() {
        return None;
    }
    Some(installed()).filter(|all| all.len() > 1)
}

/// A DWG chosen as the reference or for Import shapes, converted to a DXF on a thread of
/// its own (see [ArtworkApp::poll_dwg_conversion]): canceled when dropped (editing ended).
pub(super) struct ConvertJob {
    job: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
    progress: export::Progress,
    /// What the DXF is for: the reference, or Import shapes.
    purpose: Purpose,
    /// The DWG's name.
    file: String,
    started: Instant,
}

impl Drop for ConvertJob {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// Starts reading the template `entry` for the editor, with settings `config`, on a thread of
/// its own (see [read_for_editing] and [ArtworkApp::poll_template_load]); `installed`, the
/// user's template it saves over, if any.
fn read_job(
    entry: TemplateEntry,
    config: template::TemplateConfig,
    installed: Option<TemplateEntry>,
) -> LoadJob<ReadTemplate> {
    LoadJob::start(
        tr!("OPEN_TEMPLATE_PROGRESS_TITLE"),
        tr!("OPEN_TEMPLATE_FAILED_UNEXPECTEDLY"),
        move |progress| read_for_editing(&entry, config, installed.as_ref(), progress),
    )
}

/// A template read for the editor by [read_for_editing].
pub(super) struct ReadTemplate {
    doc: Document,
    /// The image its reference's texture is made of, when it is an image read.
    reference: Option<ColorImage>,
    /// Why its reference's image, read, couldn't be decoded.
    undecoded: Option<String>,
    /// When the settings of the user's template it saves over were last saved.
    last_saved: Option<SystemTime>,
    /// What saving it unchanged over that template gives (see [saved_fingerprint]).
    opened_fingerprint: Option<String>,
}

impl ReadTemplate {
    /// The document read, its reference's texture made (which only the UI thread can),
    /// with what to tell: that its reference's file couldn't be read (a toast), or why its
    /// image couldn't be decoded (a message). Either way the reference is crossed out.
    pub(super) fn into_document(
        self,
        ctx: &egui::Context,
    ) -> (Document, Option<Toast>, Option<String>) {
        let ReadTemplate {
            mut doc,
            reference,
            undecoded,
            ..
        } = self;
        let mut toast = None;
        if let Some(l) = crate::template::edit::reference_mut(&mut doc) {
            if let Some(color) = reference {
                l.texture = Some(add::reference_texture(ctx, l, color));
            }
            if l.broken {
                let text = tr!("TEMPLATE_REFERENCE_NOT_LOADED", path = l.source.display());
                toast = Some(Toast::new(
                    "reference_not_loaded",
                    Intent::Warning,
                    tr!("TEMPLATE_REFERENCE_NOT_LOADED_TITLE"),
                    &text,
                ));
            }
            // Read but not decoded: crossed out, as when its image is loaded on the canvas.
            l.broken |= undecoded.is_some();
        }
        (doc, toast, undecoded)
    }
}

/// What saving `doc`, opened for editing, unchanged over the template `installed` gives
/// (see [saved_fingerprint]), as it is shown: its reference crossed out when its image
/// couldn't be `decoded` (see [ReadTemplate::into_document]).
fn opened_fingerprint(
    installed: &TemplateEntry,
    doc: &Document,
    undecoded: bool,
) -> Option<String> {
    if !undecoded {
        return saved_fingerprint(installed, doc);
    }
    let mut shown = doc.clone();
    if let Some(l) = crate::template::edit::reference_mut(&mut shown) {
        l.broken = true;
    }
    saved_fingerprint(installed, &shown)
}

/// Share of the progress bar taken by reading the template's drawing; its reference's
/// image takes the rest.
const READ_DRAWING_SHARE: f32 = 0.2;

/// The template `entry` opened for editing with settings `config` (see
/// [crate::template::edit::open]), its reference's image decoded: all but its texture,
/// which only the UI thread can make, and what saving it unchanged over `installed`, the
/// user's template it saves over, gives. Says how far it is in `progress`; `None` once
/// canceled there.
pub(super) fn read_for_editing(
    entry: &TemplateEntry,
    config: template::TemplateConfig,
    installed: Option<&TemplateEntry>,
    progress: &export::Progress,
) -> Result<Option<ReadTemplate>, String> {
    progress.set(tr!("OPEN_TEMPLATE_STEP_DRAWING"), 0.0);
    let mut doc = crate::template::edit::open(entry, config)?;
    if progress.is_canceled() {
        return Ok(None);
    }
    let (mut reference, mut undecoded) = (None, None);
    if let Some(l) =
        crate::template::edit::reference_mut(&mut doc).filter(|l| !l.broken && l.data.is_some())
    {
        progress.set(tr!("OPEN_TEMPLATE_STEP_REFERENCE"), READ_DRAWING_SHARE);
        match ArtworkApp::decode_reference(l) {
            Ok(color) => reference = Some(color),
            Err(e) => undecoded = Some(e),
        }
        if progress.is_canceled() {
            return Ok(None);
        }
    }
    let opened_fingerprint =
        installed.and_then(|e| opened_fingerprint(e, &doc, undecoded.is_some()));
    if progress.is_canceled() {
        return Ok(None);
    }
    progress.set(tr!("EXPORT_STEP_DONE"), 1.0);
    Ok(Some(ReadTemplate {
        doc,
        reference,
        undecoded,
        last_saved: installed.and_then(|e| modified_time(&e.config_path())),
        opened_fingerprint,
    }))
}

impl DetectChoices {
    /// Moves the shape asked about by `d` mm, in every fit (the arrow keys).
    fn nudge(&mut self, d: crate::document::P2) {
        let Some(choice) = self.found.choices.get_mut(self.step) else {
            return;
        };
        choice.translate(d);
        if self.moved.len() <= self.step {
            self.moved.resize(self.step + 1, [0.0, 0.0]);
        }
        let m = &mut self.moved[self.step];
        *m = [m[0] + d[0], m[1] + d[1]];
    }

    /// Makes each polygon asked about in `doc` the rounded rectangle picked for it, or
    /// moves it as the arrow keys did when it is kept. Whether `doc` changed.
    fn reshape(&self, doc: &mut crate::document::Document) -> bool {
        let mut changed = false;
        let picked = self
            .reshaping
            .iter()
            .zip(&self.found.choices)
            .zip(&self.picks);
        for (i, ((id, choice), pick)) in picked.enumerate() {
            let Some(placed) = pick.and_then(|pick| choice.options.get(pick)) else {
                continue;
            };
            if !placed.is_polygon() {
                changed |= crate::template::edit::reshape(doc, *id, placed);
                continue;
            }
            // The polygon kept as it is, but where the arrow keys moved it.
            let d = self.moved.get(i).copied().unwrap_or_default();
            if d != [0.0, 0.0]
                && let Some(layer) = doc.layer_mut(*id)
            {
                let c = &mut layer.transform.center;
                *c = [c[0] + d[0], c[1] + d[1]];
                changed = true;
            }
        }
        changed
    }
}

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
    imported: bool,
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
    if added.ignored > 0 {
        lines.push(tr_n!("IMPORTED_IGNORED", added.ignored));
    }
    let intent = if added.shapes > 0 {
        Intent::Success
    } else {
        Intent::Info
    };
    let title = if imported {
        tr!("IMPORT_TEMPLATE_SHAPES_TITLE")
    } else {
        tr!("DETECT_TEMPLATE_SHAPES_TITLE")
    };
    Toast::new(key, intent, title, &lines.join("\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dwg_conversion_is_canceled_once_editing_ends() {
        let progress = export::Progress::default();
        let job = super::ConvertJob {
            job: None,
            progress: progress.clone(),
            purpose: super::Purpose::TemplateShapes,
            file: "panel.dwg".to_owned(),
            started: std::time::Instant::now(),
        };
        assert!(!progress.is_canceled());
        drop(job);
        assert!(progress.is_canceled());
    }

    #[test]
    fn a_template_is_read_for_the_editor_with_its_reference_decoded_or_not_once_canceled() {
        let source = crate::template::tests::fixture();
        let mut doc = crate::template::edit::open(&source, source.config.clone()).unwrap();
        let dir =
            std::env::temp_dir().join(format!("artwork-read-for-editing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("scan.png");
        image::RgbaImage::from_pixel(30, 20, image::Rgba([200, 10, 10, 255]))
            .save(&file)
            .unwrap();
        let layer = crate::template::reference::layer(doc.alloc_id(), &file).unwrap();
        crate::template::edit::set_reference(&mut doc, layer);
        let folder = dir.join("template");
        crate::template::edit::save(&doc, &folder).unwrap();
        let entry = crate::template::read_entry(&folder).unwrap();

        let progress = export::Progress::default();
        let read = super::read_for_editing(&entry, entry.config.clone(), Some(&entry), &progress)
            .unwrap()
            .expect("not canceled");
        // What saving it unchanged gives, worked out here too.
        assert!(read.last_saved.is_some());
        assert_eq!(
            read.opened_fingerprint,
            saved_fingerprint(&entry, &read.doc)
        );
        assert!(read.opened_fingerprint.is_some());
        // Decoded off the UI thread: only the texture is left to make.
        assert_eq!(read.reference.as_ref().map(|c| c.size), Some([30, 20]));
        assert!(read.undecoded.is_none());
        let l = crate::template::edit::reference(&read.doc).unwrap();
        assert!(l.pixmap.is_some() && l.preview.is_some() && l.texture.is_none());
        assert_eq!(progress.get().0, 1.0);

        // Canceled: nothing comes.
        let canceled = export::Progress::default();
        canceled.cancel();
        let read = super::read_for_editing(&entry, entry.config.clone(), None, &canceled).unwrap();
        assert!(read.is_none());

        // A reference that can't be read: shown crossed out, the template read all the same.
        std::fs::write(folder.join("reference.png"), b"not a png").unwrap();
        let entry = crate::template::read_entry(&folder).unwrap();
        let read = super::read_for_editing(&entry, entry.config.clone(), None, &progress);
        let _ = std::fs::remove_dir_all(&dir);
        let read = read.unwrap().unwrap();
        assert!(read.reference.is_none() && read.undecoded.is_none());
        assert!(crate::template::edit::reference(&read.doc).is_some_and(|l| l.broken));
    }

    #[test]
    fn a_reference_not_decoded_is_saved_crossed_out() {
        let dir = std::env::temp_dir().join(format!("artwork-load-shown-{}", std::process::id()));
        let entry = template_with_reference(&dir);
        let mut doc = crate::template::edit::open(&entry, entry.config.clone()).unwrap();
        // Moved since it was saved: saved where it is now when decoded, as it was when not.
        let moved = crate::template::edit::reference_mut(&mut doc).unwrap();
        moved.transform.center[0] += 1.0;
        let decoded = super::opened_fingerprint(&entry, &doc, false);
        let undecoded = super::opened_fingerprint(&entry, &doc, true);
        let saved = saved_fingerprint(&entry, &doc);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(decoded, saved);
        assert!(decoded.is_some() && undecoded.is_some());
        assert_ne!(decoded, undecoded);
        // The document itself is left as it was.
        assert!(crate::template::edit::reference(&doc).is_some_and(|l| !l.broken));
    }

    /// The template of `read_for_editing`'s test, with a 30 x 20 pixel PNG reference, in a
    /// folder of its own under `dir`.
    fn template_with_reference(dir: &std::path::Path) -> TemplateEntry {
        let source = crate::template::tests::fixture();
        let mut doc = crate::template::edit::open(&source, source.config.clone()).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let file = dir.join("scan.png");
        image::RgbaImage::from_pixel(30, 20, image::Rgba([200, 10, 10, 255]))
            .save(&file)
            .unwrap();
        let layer = crate::template::reference::layer(doc.alloc_id(), &file).unwrap();
        crate::template::edit::set_reference(&mut doc, layer);
        let folder = dir.join("template");
        crate::template::edit::save(&doc, &folder).unwrap();
        crate::template::read_entry(&folder).unwrap()
    }

    /// The job's result once its thread has finished.
    fn finished(job: &mut LoadJob<super::ReadTemplate>) -> super::Loaded<super::ReadTemplate> {
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Some(loaded) = job.poll() {
                return loaded;
            }
            assert!(Instant::now() < deadline, "still reading");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A job whose thread gives `result`.
    fn job_giving(
        result: impl FnOnce() -> Result<Option<super::ReadTemplate>, String> + Send + 'static,
    ) -> LoadJob<super::ReadTemplate> {
        LoadJob::start(
            tr!("OPEN_TEMPLATE_PROGRESS_TITLE"),
            tr!("OPEN_TEMPLATE_FAILED_UNEXPECTEDLY"),
            |_| result(),
        )
    }

    #[test]
    fn a_template_read_in_the_background_comes_with_its_reference_texture() {
        let dir = std::env::temp_dir().join(format!("artwork-load-job-{}", std::process::id()));
        let entry = template_with_reference(&dir);
        let mut job = super::read_job(entry.clone(), entry.config.clone(), None);
        let loaded = finished(&mut job);
        let _ = std::fs::remove_dir_all(&dir);
        let super::Loaded::Read(read) = loaded else {
            panic!("not read");
        };
        let ctx = egui::Context::default();
        let (doc, toast, message) = (*read).into_document(&ctx);
        let l = crate::template::edit::reference(&doc).unwrap();
        assert!(l.texture.is_some() && !l.broken);
        assert!(toast.is_none() && message.is_none());
        // Dropped (editing ended): canceled.
        let progress = job.progress();
        drop(job);
        assert!(progress.is_canceled());
    }

    #[test]
    fn a_reference_that_cannot_be_read_or_decoded_is_said_and_crossed_out() {
        let source = crate::template::tests::fixture();
        let mut doc = crate::template::edit::open(&source, source.config.clone()).unwrap();
        let id = doc.alloc_id();
        let mut layer = Layer::new(id, "Reference".to_owned(), PathBuf::from("gone.png"));
        layer.size_px = [1, 1];
        crate::template::edit::set_reference(&mut doc, layer);
        let ctx = egui::Context::default();
        let read = |doc: &Document, undecoded: Option<&str>| super::ReadTemplate {
            doc: doc.clone(),
            reference: None,
            undecoded: undecoded.map(str::to_owned),
            last_saved: None,
            opened_fingerprint: None,
        };
        // Read but not decoded: a message, no toast.
        let (opened, toast, message) = read(&doc, Some("bad")).into_document(&ctx);
        assert!(toast.is_none());
        assert_eq!(message.as_deref(), Some("bad"));
        assert!(crate::template::edit::reference(&opened).unwrap().broken);
        // Its file not read: a toast.
        crate::template::edit::reference_mut(&mut doc)
            .unwrap()
            .broken = true;
        let (_, toast, message) = read(&doc, None).into_document(&ctx);
        assert!(toast.is_some() && message.is_none());
    }

    #[test]
    fn reading_that_fails_or_is_canceled_says_so() {
        let failed = |mut job| match finished(&mut job) {
            super::Loaded::Failed(e) => e,
            _ => panic!("not failed"),
        };
        assert_eq!(
            failed(job_giving(|| Err("unreadable".to_owned()))),
            "unreadable"
        );
        assert!(matches!(
            finished(&mut job_giving(|| Ok(None))),
            super::Loaded::Canceled
        ));
        assert_eq!(
            failed(job_giving(|| panic!("read"))),
            tr!("OPEN_TEMPLATE_FAILED_UNEXPECTEDLY")
        );
    }

    #[test]
    fn cancel_wins_over_a_read_that_finished_meanwhile() {
        let source = crate::template::tests::fixture();
        let doc = crate::template::edit::open(&source, source.config.clone()).unwrap();
        let mut job = job_giving(move || {
            Ok(Some(super::ReadTemplate {
                doc,
                reference: None,
                undecoded: None,
                last_saved: None,
                opened_fingerprint: None,
            }))
        });
        job.progress().cancel();
        assert!(matches!(finished(&mut job), super::Loaded::Canceled));
    }

    #[test]
    fn the_progress_window_says_what_is_read_and_cancel_stops_it() {
        let job = job_giving(|| Ok(None));
        job.progress().set(tr!("OPEN_TEMPLATE_STEP_REFERENCE"), 0.5);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut texts = Vec::new();
        let mut first = Vec::new();
        let mut events: Vec<Vec<egui::Event>> = Vec::new();
        let mut clicking = false;
        for _ in 0..5 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events: events.pop().unwrap_or_default(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| job.window(ui.ctx()));
            out.textures_delta.clear();
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if first.is_empty() {
                first = texts.iter().map(|(t, _)| t.clone()).collect();
            }
            // Then Cancel clicked, once it has settled.
            if clicking {
                continue;
            }
            clicking = texts.iter().any(|(t, _)| t == tr!("CANCEL"));
            if let Some((_, at)) = texts.iter().find(|(t, _)| t == tr!("CANCEL")) {
                let at = *at + egui::vec2(4.0, 4.0);
                let button = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                events = vec![
                    vec![button(false)],
                    vec![egui::Event::PointerMoved(at), button(true)],
                ];
            }
        }
        assert_eq!(
            first,
            [
                tr!("OPEN_TEMPLATE_PROGRESS_TITLE"),
                tr!("OPEN_TEMPLATE_STEP_REFERENCE"),
                "50%",
                "0 s",
                tr!("CANCEL")
            ]
        );
        // Canceled: said so.
        assert!(job.progress().is_canceled());
        assert_eq!(texts[1].0, tr!("EXPORT_CANCELING"));
    }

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

    /// A template with one polygon close to a rounded rectangle, asked about as when the
    /// template is opened: the polygon kept (the first fit) at first.
    fn reshaping_choices() -> (crate::document::Document, DetectChoices, u64) {
        use crate::template::detect::{Placed, Shapes};
        use crate::template::edit;
        let mut doc = edit::new_document(Default::default());
        let rounded = Placed::Rect {
            center: [100.0, 80.0],
            size: [60.0, 30.0],
            rotation: 0.0,
            radius: 5.0,
        };
        let mut ring = rounded.outline();
        ring.pop();
        let found = Shapes {
            outline: None,
            groups: vec![vec![Placed::Polygon {
                points: ring,
                handles: Vec::new(),
            }]],
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        edit::add_detected(&mut doc, &found);
        let (ids, choices): (Vec<u64>, Vec<_>) = edit::polygon_choices(&doc).into_iter().unzip();
        assert_eq!(ids.len(), 1, "{choices:?}");
        let p = DetectChoices {
            found: Shapes { choices, ..found },
            mode: edit::DetectMode::Replace,
            imported: false,
            picks: vec![Some(0)],
            step: 0,
            revealed: None,
            dims: DimFields::default(),
            typed: Vec::new(),
            reshaping: ids.clone(),
            moved: Vec::new(),
            skip: false,
        };
        (doc, p, ids[0])
    }

    #[test]
    fn a_polygon_kept_moves_as_the_arrow_keys_moved_it_and_one_reshaped_takes_its_fit() {
        let (mut doc, mut p, id) = reshaping_choices();
        let before = doc.layer(id).unwrap().transform.center;
        let fit = p.found.choices[0].options[1].center();
        // Untouched: nothing to do.
        assert!(!p.reshape(&mut doc));
        p.nudge([1.0, 0.0]);
        p.nudge([1.0, -0.5]);
        assert_eq!(p.moved, vec![[2.0, -0.5]]);
        // Every fit moved with it.
        let moved = p.found.choices[0].options[1].center();
        assert!((moved[0] - fit[0] - 2.0).abs() < 1e-3 && (moved[1] - fit[1] + 0.5).abs() < 1e-3);
        assert!(p.reshape(&mut doc));
        let after = doc.layer(id).unwrap().transform.center;
        assert_eq!(after, [before[0] + 2.0, before[1] - 0.5]);
        // The rounded rectangle picked: the layer becomes one.
        p.picks = vec![Some(1)];
        assert!(p.reshape(&mut doc));
        let shape = doc.layer(id).unwrap().shape.as_deref().unwrap().kind;
        assert_eq!(shape, crate::document::shape::ShapeKind::Rectangle);
        // Past the last choice: nothing to move.
        p.step = 1;
        p.nudge([1.0, 0.0]);
        assert_eq!(p.moved, vec![[2.0, -0.5]]);
    }

    /// Runs the choice bar for a frame with `events`: what was clicked, the fit under the
    /// pointer, and where each text was drawn.
    fn run_bar(
        ctx: &egui::Context,
        step: usize,
        pick: &mut Option<usize>,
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
            got = choice_bar(ui, &choice, step, 4, pick, false, None)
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

    /// What the bar says of a shape skipped.
    const DISMISSED: &str = "Skipped: it won't be added. Pick a fit to add it.";

    #[test]
    fn the_choice_bar_says_which_shapes_and_steps_through_them() {
        let ctx = egui::Context::default();
        let mut pick = Some(0);
        let (_, _, texts) = run_bar(&ctx, 1, &mut pick, vec![]);
        let has = |t: &str| texts.iter().any(|(s, _)| s == t);
        assert!(has("Which shape? 2 of 4"), "{texts:?}");
        assert!(has("A hole"));
        assert!(has("Rounded rectangle 3.6 × 3.8 mm, corners 1.8 mm"));
        assert!(has("Circle Ø3.7 mm"));
        assert!(has("Next") && has("Back") && !has("Finish"));
        let at = |t: &str| texts.iter().find(|(s, _)| s == t).unwrap().1 + egui::vec2(4.0, 6.0);
        let click = |ctx: &egui::Context, p: egui::Pos2, pick: &mut Option<usize>| {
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
        assert_eq!((act, hovered, pick), (None, Some(1), Some(1)));
        // Skip: dismissed, and on to the next, in one click; said when come back to.
        assert!(has("Skip") && !has(DISMISSED));
        assert_eq!(click(&ctx, at("Skip"), &mut pick).0, Some(ChoiceAct::Next));
        assert_eq!(pick, None);
        let (_, _, texts) = run_bar(&ctx, 1, &mut pick, vec![]);
        assert!(texts.iter().any(|(s, _)| s == DISMISSED));
        // A fit picked brings it back: the bar as before.
        click(&ctx, at("Circle Ø3.7 mm"), &mut pick);
        assert_eq!(pick, Some(1));
        assert_eq!(click(&ctx, at("Back"), &mut pick).0, Some(ChoiceAct::Back));
        assert_eq!(click(&ctx, at("Next"), &mut pick).0, Some(ChoiceAct::Next));
        assert_eq!(
            click(&ctx, at("Cancel"), &mut pick).0,
            Some(ChoiceAct::Cancel)
        );
        // The last choice finishes: it adds the shapes.
        let (_, _, texts) = run_bar(&ctx, 3, &mut pick, vec![]);
        assert!(texts.iter().any(|(s, _)| s == "Finish"), "{texts:?}");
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
        let t = detect_toast(&Err(Problem::LowContrast), false);
        assert_eq!(t.intent, Intent::Warning);
        assert_eq!(t.title, "Shapes not detected");
        assert!(t.text.contains("two clear tones"), "{}", t.text);
        let t = detect_toast(
            &Ok(Added {
                shapes: 31,
                elements: 4,
                outline_kept: false,
                unrecognized: 0,
                ignored: 0,
                variables: 6,
            }),
            false,
        );
        assert_eq!(t.intent, Intent::Success);
        assert_eq!(
            t.text,
            "Added 31 shapes. New hole elements: 4.\nMade 6 variables for their sizes."
        );
        let t = detect_toast(
            &Ok(Added {
                shapes: 0,
                elements: 0,
                outline_kept: true,
                unrecognized: 1,
                ignored: 0,
                variables: 0,
            }),
            false,
        );
        assert_eq!(t.intent, Intent::Info);
        let lines: Vec<&str> = t.text.lines().collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[1].contains("already has a trim line"));
        assert!(lines[2].starts_with("1 region matched"));
    }

    #[test]
    fn the_import_toast_says_it_imported_and_what_was_left_out() {
        let t = detect_toast(
            &Ok(crate::template::edit::Added {
                shapes: 3,
                elements: 1,
                outline_kept: false,
                unrecognized: 0,
                ignored: 2,
                variables: 1,
            }),
            true,
        );
        assert_eq!(t.title, tr!("IMPORT_TEMPLATE_SHAPES_TITLE"));
        assert!(t.text.contains("2 paths were left out"), "{}", t.text);
    }

    /// `svg` written into a file of the tests' temporary folder.
    fn drawing(name: &str, svg: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-import-flow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, svg).unwrap();
        path
    }

    const SVG_HEAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80">"#;

    #[test]
    fn a_drawing_shown_as_the_reference_gives_its_shapes_where_it_shows_them() {
        use crate::template::{detect::Placed, edit, import};
        // A 100 × 60 mm panel with a 10 mm hole, 20 mm from its top-left corner.
        let svg = format!(
            r#"{SVG_HEAD}<rect x="10" y="10" width="100" height="60"/><circle cx="30" cy="30" r="5"/></svg>"#
        );
        let path = drawing("shown.svg", &svg);
        let mut doc = edit::new_document(Default::default());
        let id = doc.alloc_id();
        let loaded = crate::template::reference::load(id, &path).unwrap();
        assert!(!loaded.size_guessed);
        let id = edit::set_reference(&mut doc, loaded.layer);
        let read = import::on_reference(edit::reference(&doc).unwrap()).unwrap();
        let outline = read.candidates[0];
        // In place: the shapes lie on the reference, the hole 20 mm in from the corner.
        let found = read.shapes(outline, [0.0, 0.0]);
        let Some(Placed::Rect { center, size, .. }) = found.outline else {
            panic!("{:?}", found.outline);
        };
        let near = |a: crate::document::P2, b: crate::document::P2| {
            (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
        };
        assert!(near(size, [100.0, 60.0]));
        assert_eq!(read.middle(outline).map(|m| near(m, center)), Some(true));
        let hole = found.groups[0][0].center();
        assert!(near(hole, [center[0] - 30.0, center[1] - 10.0]), "{hole:?}");
        // Moved so that the trim line's middle is at a given point, read again there.
        let at = [40.0, 50.0];
        let layer = edit::reference_mut(&mut doc).unwrap();
        let c = &mut layer.transform.center;
        *c = [c[0] + at[0] - center[0], c[1] + at[1] - center[1]];
        let again = import::on_reference(edit::reference(&doc).unwrap()).unwrap();
        let moved = again.shapes(outline, at);
        assert!(near(moved.outline.unwrap().center(), at));
        // Taken off: no reference left, and only that one is.
        assert!(!edit::remove_reference(&mut doc, id + 1000));
        assert!(edit::remove_reference(&mut doc, id));
        assert!(edit::reference(&doc).is_none());
    }

    #[test]
    fn a_drawing_is_shown_as_the_reference_only_when_it_can_be() {
        use crate::template::edit;
        let ctx = egui::Context::default();
        let panel = format!(
            r#"{SVG_HEAD}<rect x="10" y="10" width="100" height="60"/><circle cx="30" cy="30" r="5"/></svg>"#
        );
        let mut doc = edit::new_document(Default::default());
        let path = drawing("panel.svg", &panel);
        let (id, read) = show_drawing_as_reference(&mut doc, &ctx, &path, None).expect("shown");
        assert_eq!(edit::reference(&doc).map(|l| l.id), Some(id));
        assert!(edit::reference(&doc).unwrap().texture.is_some());
        // Moved: the picked path's middle where asked, read again there.
        let outline = read.candidates[0];
        let at = [40.0, 50.0];
        let moved = move_reference_to(&mut doc, &read, outline, at).expect("read again");
        let mid = moved.middle(outline).unwrap();
        assert!(
            (mid[0] - at[0]).abs() < 0.01 && (mid[1] - at[1]).abs() < 0.01,
            "{mid:?}"
        );
        assert!(
            move_reference_to(&mut doc, &read, 99, at).is_none(),
            "no such path"
        );
        // The drawing gone: not read again, the reference left where it is.
        let before = edit::reference(&doc).unwrap().transform.center;
        std::fs::remove_file(&path).unwrap();
        assert!(move_reference_to(&mut doc, &moved, outline, [0.0, 0.0]).is_none());
        assert_eq!(edit::reference(&doc).unwrap().transform.center, before);
        std::fs::write(&path, &panel).unwrap();
        // A template with a reference keeps it.
        assert!(show_drawing_as_reference(&mut doc, &ctx, &path, None).is_none());
        assert_eq!(edit::reference(&doc).map(|l| l.id), Some(id));
        // Nothing closed on it, or a size it doesn't say: not shown, nothing left.
        let mut doc = edit::new_document(Default::default());
        let lines =
            format!(r#"{SVG_HEAD}<line x1="0" y1="0" x2="50" y2="0" stroke="black"/></svg>"#);
        assert!(
            show_drawing_as_reference(&mut doc, &ctx, &drawing("open.svg", &lines), None).is_none()
        );
        assert!(edit::reference(&doc).is_none());
        let no_size = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80"><rect x="10" y="10" width="100" height="60"/></svg>"#;
        assert!(
            show_drawing_as_reference(&mut doc, &ctx, &drawing("unsized.svg", no_size), None)
                .is_none()
        );
        assert!(edit::reference(&doc).is_none());
        assert!(
            show_drawing_as_reference(&mut doc, &ctx, &drawing("gone.svg", ""), None).is_none()
        );
    }

    #[test]
    fn the_keep_reference_question_names_the_file_and_offers_keep_or_remove() {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut answer = (true, true);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "k").show(ui.ctx(), |ui| {
                    answer = keep_reference_body(ui, "panel.svg");
                });
            });
            out.textures_delta.clear();
            assert_eq!(answer, (false, false), "nothing clicked");
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        let has = |text: &str| texts.iter().any(|t| t.contains(text));
        assert!(has("panel.svg"), "{texts:?}");
        assert!(has(tr!("KEEP_IMPORT_REFERENCE")), "{texts:?}");
        assert!(has(tr!("REMOVE_IMPORT_REFERENCE")), "{texts:?}");
    }

    #[test]
    fn import_shapes_reads_the_drawing_or_says_why_not() {
        let t = read_drawing(&drawing("missing.svg", ""), None).unwrap_err();
        assert_eq!(t.intent, Intent::Error);
        assert_eq!(t.title, tr!("IMPORT_SHAPES_FAILED_TITLE"));
        let lines =
            format!(r#"{SVG_HEAD}<line x1="0" y1="0" x2="50" y2="0" stroke="black"/></svg>"#);
        let t = read_drawing(&drawing("lines.svg", &lines), None).unwrap_err();
        assert_eq!(t.intent, Intent::Warning);
        assert_eq!(t.text, tr!("IMPORT_SHAPES_NO_CLOSED_PATH"));
        // One closed path: it is the outline, nothing to ask.
        let one = format!(r#"{SVG_HEAD}<rect x="0" y="0" width="100" height="60"/></svg>"#);
        let doc = crate::template::edit::new_document(Default::default());
        let add = crate::template::edit::DetectMode::Add;
        let imported = read_drawing(&drawing("one.svg", &one), None).unwrap();
        let (_, only) = OutlinePick::new(&doc, imported, add).ok().unwrap();
        assert_eq!(only, 0);
    }

    #[test]
    fn the_shape_picked_stays_picked_when_another_goes() {
        use crate::document::shape::{self, ShapeKind};
        let (mut doc, outline, _, circle) = crate::template::edit::tests::outline_shape_doc();
        let group =
            crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Outline);
        let third = doc.alloc_id();
        let extra = shape::new_layer(third, ShapeKind::Ellipse, [50.0, 50.0]);
        let mut nodes = vec![Node::Layer(Box::new(extra))];
        for id in [outline, circle] {
            nodes.push(doc.remove(id).unwrap().1);
        }
        let g = doc.node_mut(group).and_then(Node::as_group_mut).unwrap();
        g.children.extend(nodes);
        let mut pick = None;
        sync_outline_pick(&mut doc, &mut pick);
        // The middle one picked; the one above it deleted.
        let p = pick.as_mut().unwrap();
        assert_eq!(p.shapes.len(), 3);
        p.pick = 1;
        let picked = p.shapes[1];
        let above = p.shapes[0];
        doc.remove(above);
        sync_outline_pick(&mut doc, &mut pick);
        let p = pick.as_ref().unwrap();
        assert_eq!(p.shapes.len(), 2);
        assert_eq!(p.shapes[p.pick], picked);
    }

    #[test]
    fn the_opening_pick_follows_the_outline_group() {
        let (mut doc, outline, _, circle) = crate::template::edit::tests::outline_shape_doc();
        let group =
            crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Outline);
        for id in [outline, circle] {
            let (_, node) = doc.remove(id).unwrap();
            let g = doc.node_mut(group).and_then(Node::as_group_mut).unwrap();
            g.children.push(node);
        }
        let snapshot = doc.clone();
        // An outline group of several shapes: asked about, not cancelable.
        let mut pick = None;
        sync_outline_pick(&mut doc, &mut pick);
        let p = pick.as_ref().expect("asked");
        assert!(!p.cancelable);
        assert_eq!(p.shapes.len(), 2);
        // A shape deleted meanwhile: the one left is the outline, nothing to ask.
        assert!(!sync_outline_pick(&mut doc, &mut pick));
        doc.remove(circle);
        assert!(sync_outline_pick(&mut doc, &mut pick));
        assert!(pick.is_none());
        assert_eq!(crate::template::edit::outline_layer(&doc), Some(outline));
        // Undo brings the group back: asked again.
        doc = snapshot.clone();
        sync_outline_pick(&mut doc, &mut pick);
        assert!(pick.is_some());
        // Every shape deleted meanwhile: the empty group goes too, no outline is left,
        // and Outline can add one again.
        doc.remove(circle);
        doc.remove(outline);
        assert!(sync_outline_pick(&mut doc, &mut pick));
        assert!(pick.is_none());
        assert!(doc.node(group).is_none());
        assert!(crate::template::edit::outline_layer(&doc).is_none());
    }

    #[test]
    fn the_outline_pick_asks_which_shape_and_cannot_be_canceled_on_opening() {
        use crate::ui::canvas::CanvasState;
        let (mut doc, outline, _, circle) = crate::template::edit::tests::outline_shape_doc();
        // An older template's outline group of two shapes.
        let group =
            crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Outline);
        for id in [outline, circle] {
            let (_, node) = doc.remove(id).unwrap();
            let g = doc.node_mut(group).and_then(Node::as_group_mut).unwrap();
            g.children.push(node);
        }
        let (_, shapes) = crate::template::edit::outline_to_pick(&doc).unwrap();
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut canvas = CanvasState::default();
        canvas.rect = screen;
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let frame = |p: &mut ShapeOutlinePick, canvas: &mut CanvasState, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut act = None;
            let mut out = ctx.run_ui(input, |ui| {
                act = shape_outline_step(ui.ctx(), p, canvas, &doc, false)
            });
            out.textures_delta.clear();
            let texts: Vec<String> = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
            (act, texts)
        };
        let mut p = ShapeOutlinePick {
            group,
            shapes: shapes.clone(),
            pending: Vec::new(),
            pick: 0,
            revealed: false,
            cancelable: false,
        };
        frame(&mut p, &mut canvas, Vec::new());
        let (act, texts) = frame(&mut p, &mut canvas, Vec::new());
        assert!(act.is_none());
        assert!(
            texts.iter().any(|t| t == tr!("OUTLINE_PICK_QUESTION")),
            "{texts:?}"
        );
        assert!(!texts.iter().any(|t| t == tr!("CANCEL")), "{texts:?}");
        // The one picked drawn dotted.
        assert_eq!(canvas.proposed.len(), 1);
        // Esc does nothing; Enter goes on.
        let (act, _) = frame(&mut p, &mut canvas, vec![key(egui::Key::Escape)]);
        assert!(act.is_none());
        // Not the Enter that ends typing in a field.
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![key(egui::Key::Enter)],
            ..Default::default()
        };
        let mut act = None;
        let mut out = ctx.run_ui(input, |ui| {
            act = shape_outline_step(ui.ctx(), &mut p, &mut canvas, &doc, true)
        });
        out.textures_delta.clear();
        assert!(act.is_none());
        let (act, _) = frame(&mut p, &mut canvas, vec![key(egui::Key::Enter)]);
        assert_eq!(act, Some(ChoiceAct::Next));
        // An SVG file's shapes: Esc adds nothing.
        let mut p = ShapeOutlinePick {
            group,
            shapes,
            pending: Vec::new(),
            pick: 0,
            revealed: false,
            cancelable: true,
        };
        frame(&mut p, &mut canvas, Vec::new());
        let (_, texts) = frame(&mut p, &mut canvas, Vec::new());
        assert!(texts.iter().any(|t| t == tr!("CANCEL")), "{texts:?}");
        let (act, _) = frame(&mut p, &mut canvas, vec![key(egui::Key::Escape)]);
        assert_eq!(act, Some(ChoiceAct::Cancel));
    }

    #[test]
    fn the_outline_question_shows_the_paths_and_takes_the_answer() {
        use crate::ui::canvas::CanvasState;
        let svg = format!(
            r#"{SVG_HEAD}<rect x="0" y="0" width="100" height="60"/>
              <rect x="10" y="10" width="30" height="20"/>
              <circle cx="18" cy="20" r="3"/><circle cx="32" cy="20" r="3"/>
              <circle cx="110" cy="70" r="8"/></svg>"#
        );
        let doc = crate::template::edit::new_document(Default::default());
        let imported = read_drawing(&drawing("panel.svg", &svg), None).unwrap();
        let mode = crate::template::edit::DetectMode::Add;
        let Err(mut pick) = OutlinePick::new(&doc, imported, mode) else {
            panic!("asked")
        };
        assert_eq!(pick.options.len(), 3);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut canvas = CanvasState::default();
        canvas.rect = screen;
        let frame = |pick: &mut OutlinePick, canvas: &mut CanvasState, events| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut act = None;
            let mut out = ctx.run_ui(input, |ui| {
                act = outline_step(ui.ctx(), pick, canvas, false)
            });
            out.textures_delta.clear();
            let texts: Vec<(String, egui::Pos2)> = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                    _ => None,
                })
                .collect();
            (act, texts)
        };
        // Twice: an area is sized on its first frame.
        frame(&mut pick, &mut canvas, Vec::new());
        let (act, texts) = frame(&mut pick, &mut canvas, Vec::new());
        assert!(act.is_none());
        let question = tr!("IMPORT_SHAPES_OUTLINE_QUESTION");
        assert!(texts.iter().any(|(t, _)| t == question), "{texts:?}");
        // The one picked drawn dotted, all brought into view.
        assert_eq!(canvas.proposed.len(), 1);
        assert!(pick.revealed);
        // Another one clicked: picked.
        let second = crate::template::edit::describe_detected(&pick.options[1].1);
        let at = (texts.iter().find(|(t, _)| *t == second))
            .unwrap_or_else(|| panic!("{second} in {texts:?}"))
            .1
            + egui::vec2(4.0, 6.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            &mut pick,
            &mut canvas,
            vec![egui::Event::PointerMoved(at), button(true)],
        );
        frame(&mut pick, &mut canvas, vec![button(false)]);
        assert_eq!(pick.pick, 1);
        // Not the Enter or Esc that ends typing in a field.
        for k in [egui::Key::Enter, egui::Key::Escape] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![key(k, Default::default())],
                ..Default::default()
            };
            let mut act = None;
            let mut out = ctx.run_ui(input, |ui| {
                act = outline_step(ui.ctx(), &mut pick, &mut canvas, true)
            });
            out.textures_delta.clear();
            assert!(act.is_none());
        }
        // Esc cancels, Enter goes on; then nothing is proposed and the page is fitted.
        let (act, _) = frame(
            &mut pick,
            &mut canvas,
            vec![key(egui::Key::Escape, Default::default())],
        );
        assert_eq!(act, Some(ChoiceAct::Cancel));
        let (act, _) = frame(
            &mut pick,
            &mut canvas,
            vec![key(egui::Key::Enter, Default::default())],
        );
        assert_eq!(act, Some(ChoiceAct::Next));
        assert!(canvas.proposed.is_empty());
        assert!(canvas.fit_pending);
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

    const C16: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/drawings/C16.dxf"
    );

    #[test]
    fn a_unitless_dxf_is_asked_its_units_with_a_guess() {
        let doubt = units_question(Path::new(C16)).map(|d| (d.guess, d.says_inches));
        assert_eq!(doubt, Some((1.0, false)));
        let svg = format!(r#"{SVG_HEAD}<rect x="10" y="10" width="100" height="60"/></svg>"#);
        assert_eq!(units_question(&drawing("units.svg", &svg)), None);
        // A DXF that says its units: read as it says.
        let mut d = dxf::Drawing::new();
        // R12, the default, has no units in its header.
        d.header.version = dxf::enums::AcadVersion::R2000;
        d.header.default_drawing_units = dxf::enums::Units::Millimeters;
        let circle = dxf::entities::Circle::new(dxf::Point::origin(), 5.0);
        d.add_entity(dxf::entities::Entity::new(
            dxf::entities::EntityType::Circle(circle),
        ));
        let mm = drawing("in-mm.dxf", "");
        d.save_file(&mm).unwrap();
        assert_eq!(units_question(&mm), None);
    }

    #[test]
    fn a_unitless_dxf_is_shown_as_the_reference_at_the_units_given() {
        use crate::template::edit;
        let ctx = egui::Context::default();
        // C16 is drawn 4096 px wide: as large as a graphics card takes.
        let input = egui::RawInput {
            max_texture_side: Some(8192),
            ..Default::default()
        };
        ctx.run_ui(input, |_| {}).textures_delta.clear();
        let mut doc = edit::new_document(Default::default());
        // Its size a guess: not shown.
        assert!(show_drawing_as_reference(&mut doc, &ctx, Path::new(C16), None).is_none());
        assert!(edit::reference(&doc).is_none());
        let (_, read) =
            show_drawing_as_reference(&mut doc, &ctx, Path::new(C16), Some(1.0)).expect("shown");
        let l = edit::reference(&doc).unwrap();
        let width = l.size_px[0] as f32 * l.transform.scale[0];
        assert!((width - 635.27).abs() < 0.05, "{width}");
        // The case, the frame in it (most of it) and the plate: not the plate's holes.
        assert_eq!(read.candidates.len(), 3);
    }

    #[test]
    fn the_converter_is_asked_only_when_several_could_convert_the_dwg() {
        use crate::template::dwg::Converter;
        let libre = Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"));
        let oda = Converter::Oda(PathBuf::from("/usr/bin/ODAFileConverter"));
        let both = || vec![libre.clone(), oda.clone()];
        let (yes, no) = (|| true, || false);
        assert_eq!(converter_question(no, both), Some(both()));
        // One chosen in Preferences: nothing looked for.
        let never = || -> Vec<Converter> { panic!("looked for") };
        assert_eq!(converter_question(yes, never), None);
        // One installed, or none: nothing to ask.
        assert_eq!(converter_question(no, || vec![oda.clone()]), None);
        assert_eq!(converter_question(no, Vec::new), None);
    }

    #[test]
    fn the_converter_picked_is_used_and_remembered_when_asked() {
        use crate::template::dwg::Converter;
        let libre = Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"));
        let oda = Converter::Oda(PathBuf::from("/usr/bin/ODAFileConverter"));
        let dwg = PathBuf::from("/drawings/R16.dwg");
        let ask = || {
            ConverterAsk::new(
                Purpose::TemplateReference,
                dwg.clone(),
                vec![libre.clone(), oda.clone()],
            )
        };
        assert_eq!(ask().pick, 0, "the first one picked to start with");
        assert_eq!(ask().answered(false), None, "canceled");
        let mut picked = ask();
        picked.pick = 1;
        picked.remember = true;
        assert_eq!(
            picked.answered(true),
            Some(ConverterAnswer {
                purpose: Purpose::TemplateReference,
                path: dwg.clone(),
                converter: oda.clone(),
                remember: true,
            })
        );
        let first = ask().answered(true).unwrap();
        assert_eq!((first.converter, first.remember), (libre.clone(), false));
    }

    #[test]
    fn the_converter_question_names_the_file_and_each_converter() {
        use crate::template::dwg::Converter;
        crate::i18n::set(crate::i18n::Language::English);
        let ctx = egui::Context::default();
        let choices = [
            Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf")),
            Converter::Oda(PathBuf::from("/usr/bin/ODAFileConverter")),
        ];
        let (mut pick, mut remember) = (0, false);
        let mut texts: Vec<(String, egui::Rect)> = Vec::new();
        let mut answer = (true, true);
        let mut run = |events: Vec<egui::Event>, answer: &mut (bool, bool)| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                dialog(ui.ctx(), "c").show(ui.ctx(), |ui| {
                    *answer = converter_body(ui, "R16.dwg", &choices, &mut pick, &mut remember);
                });
            });
            out.textures_delta.clear();
            (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        egui::Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // The first frame sizes the dialog; the second draws it.
        for _ in 0..2 {
            texts = run(vec![], &mut answer);
        }
        assert_eq!(answer, (false, false), "nothing clicked");
        let has = |text: &str| texts.iter().any(|(t, _)| t.contains(text));
        let question = tr!("DWG_CONVERTER_QUESTION", file = "R16.dwg");
        for text in [
            question.as_str(),
            "LibreDWG dwg2dxf",
            "/usr/bin/dwg2dxf",
            "ODA File Converter",
            "/usr/bin/ODAFileConverter",
            tr!("DWG_CONVERTER_REMEMBER"),
            tr!("DWG_CONVERT"),
        ] {
            assert!(has(text), "{text:?} not in {texts:?}");
        }
        // Picking the ODA File Converter, remembering it, then Convert.
        let at = |name: &str| {
            texts
                .iter()
                .find(|(t, _)| t == name)
                .map(|(_, r)| r.center())
                .unwrap()
        };
        for name in [
            "ODA File Converter",
            tr!("DWG_CONVERTER_REMEMBER"),
            tr!("DWG_CONVERT"),
        ] {
            let pos = at(name);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            let mut clicked = (false, false);
            run(
                vec![egui::Event::PointerMoved(pos), button(true)],
                &mut clicked,
            );
            run(vec![button(false)], &mut clicked);
            answer.0 |= clicked.0;
        }
        assert_eq!(pick, 1);
        assert!(remember);
        assert!(answer.0, "Convert clicked");
    }

    #[test]
    fn the_dialogs_name_a_converted_dwg_after_itself() {
        let cache = crate::cache_dir().unwrap().join("dwg");
        assert_eq!(file_name(&cache.join("ab12").join("R16.dxf")), "R16.dwg");
        assert_eq!(file_name(Path::new("/drawings/R16.dxf")), "R16.dxf");
    }

    #[test]
    fn a_dxf_that_says_inches_is_asked_with_its_size_in_them() {
        let ctx = egui::Context::default();
        let mut pick = 1.0;
        let mut texts = Vec::new();
        // The first frame sizes the dialog; the second draws it.
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "u").show(ui.ctx(), |ui| {
                    units_body(ui, "R16.dxf", true, [7533.4, 4993.4], 1.0, &mut pick);
                });
            });
            out.textures_delta.clear();
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<String>>();
        }
        let has = |text: &str| texts.iter().any(|t| t.contains(text));
        assert!(
            has(&tr!("DXF_UNITS_SAY_INCHES", file = "R16.dxf")),
            "{texts:?}"
        );
        assert!(has(tr!("DXF_UNITS_SAY_INCHES_WHY")), "{texts:?}");
        // Each choice with the size it gives, millimeters guessed.
        let mm = tr!("DXF_UNITS_SIZE_GUESSED", size = "297 × 197 mm");
        assert!(has(&mm), "{texts:?}");
        assert!(
            has(&tr!("DXF_UNITS_SIZE", size = "7.5 × 5.0 m")),
            "{texts:?}"
        );
    }

    #[test]
    fn the_units_question_names_the_file_and_offers_millimeters_or_inches() {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        let mut pick = 1.0;
        for _ in 0..2 {
            let mut answer = (true, true);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "u").show(ui.ctx(), |ui| {
                    answer = units_body(ui, "C16.dxf", false, [7533.4, 4993.4], 1.0, &mut pick);
                });
            });
            out.textures_delta.clear();
            assert_eq!(answer, (false, false), "nothing clicked");
            assert_eq!(pick, 1.0, "the guess stays selected");
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        let has = |text: &str| texts.iter().any(|t| t.contains(text));
        assert!(has("C16.dxf"), "{texts:?}");
        assert!(has(tr!("DXF_UNITS_MM")), "{texts:?}");
        assert!(has(tr!("DXF_UNITS_INCHES")), "{texts:?}");
        let guessed = tr!("DXF_UNITS_SIZE_GUESSED", size = "297 × 197 mm");
        assert!(has(&guessed), "{texts:?}");
        assert!(has(tr!("DXF_UNITS_IMPORT")), "{texts:?}");
        assert!(has(tr!("CANCEL")), "{texts:?}");
    }

    #[test]
    fn center_the_panel_asks_which_shape_of_a_drawing_is_the_panel() {
        use crate::template::{edit, import};
        let mut doc = edit::new_document(Default::default());
        let layer =
            crate::template::reference::load_with_units(doc.alloc_id(), Path::new(C16), Some(1.0))
                .unwrap()
                .layer;
        edit::set_reference(&mut doc, layer);
        // No trim line: the case, enclosing the most, picked to start with.
        let Some(Err(pick)) = center_question(&doc) else {
            panic!("asked");
        };
        assert_eq!(pick.purpose, PickFor::Center);
        // The case, the frame in it (most of it) and the plate: not the plate's holes.
        assert_eq!(pick.options.len(), 3);
        assert_eq!(pick.pick, 0);
        // The top plate's size: it is the one picked.
        let plate = nearest_in_size(&pick.options, [293.2, 140.3]);
        let (lo, hi) = edit::bounds(pick.options[plate].1.outline()).unwrap();
        assert!((hi[0] - lo[0] - 293.2).abs() < 0.1, "{lo:?} {hi:?}");
        // Picked: the plate's middle in the middle of the page, the case off it.
        let middle = pick.imported.middle(pick.options[plate].0).unwrap();
        assert!(edit::center_reference_at(&mut doc, middle));
        let read = import::on_reference(edit::reference(&doc).unwrap()).unwrap();
        let now = read.middle(pick.options[plate].0).unwrap();
        let page = doc.page_mm().map(|v| v / 2.0);
        assert!(
            (now[0] - page[0]).abs() < 0.05 && (now[1] - page[1]).abs() < 0.05,
            "{now:?}"
        );
        // An image: no question, its panel found on the image.
        let mut png = Layer::new(doc.alloc_id(), "plate.png".into(), "plate.png".into());
        png.size_px = [600, 400];
        edit::set_reference(&mut doc, png);
        assert!(center_question(&doc).is_none());
    }

    #[test]
    fn a_dxf_of_stray_marks_only_has_no_closed_shape() {
        let mut d = dxf::Drawing::new();
        d.header.version = dxf::enums::AcadVersion::R2000;
        d.header.default_drawing_units = dxf::enums::Units::Millimeters;
        let line = dxf::entities::Line::new(dxf::Point::origin(), dxf::Point::new(2.0, 0.0, 0.0));
        d.add_entity(dxf::entities::Entity::new(dxf::entities::EntityType::Line(
            line,
        )));
        let path = drawing("strays-only.dxf", "");
        d.save_file(&path).unwrap();
        let t = read_drawing(&path, None).unwrap_err();
        assert_eq!(t.intent, Intent::Warning);
        assert_eq!(t.text, tr!("IMPORT_SHAPES_NO_CLOSED_PATH"));
    }

    /// The DWG and units questions as the app asks them, with converters that fail: the
    /// converter chosen is the program's, so these hold its lock.
    mod in_the_app {
        use super::super::*;
        use super::C16;
        use crate::app::testing::{click, settle};
        use crate::template::{dwg, edit};

        /// An app editing a new template, and a folder holding a DWG and a "converter"
        /// that can't run, named as dwg2dxf is.
        fn editing(name: &str) -> (ArtworkApp, PathBuf, PathBuf) {
            i18n::set(i18n::Language::English);
            let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let dwg = dir.join("R16.dwg");
            std::fs::write(&dwg, format!("not a DWG {name} {}", std::process::id())).unwrap();
            let converter = dir.join("dwg2dxf");
            std::fs::write(&converter, "").unwrap();
            let mut app = ArtworkApp::for_tests();
            app.begin_template_editing(None, None, None, Document::default(), (None, None));
            (app, dwg, converter)
        }

        /// Waits for the conversion running to end, its result acted on.
        fn finish(app: &mut ArtworkApp, ctx: &egui::Context) {
            let start = Instant::now();
            while app.editing.as_ref().is_some_and(|e| e.converting.is_some()) {
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "still converting"
                );
                std::thread::sleep(Duration::from_millis(10));
                app.poll_dwg_conversion(ctx);
            }
        }

        fn not_converted(app: &ArtworkApp) -> bool {
            let said = tr!("DWG_NOT_CONVERTED", file = "R16.dwg", e = "");
            (app.messages.last()).is_some_and(|m| m.starts_with(said.trim_end()))
        }

        #[test]
        fn the_converter_picked_converts_and_is_kept_when_asked() {
            let _settings = (dwg::SETTINGS_LOCK.lock()).unwrap_or_else(|e| e.into_inner());
            let before = dwg::chosen();
            let (mut app, path, converter) = editing("dwg-ask");
            let oda = dwg::Converter::Oda(PathBuf::from("/opt/ODAFileConverter"));
            let choices = vec![dwg::Converter::LibreDwg(converter.clone()), oda];
            let ask = ConverterAsk::new(Purpose::TemplateShapes, path.clone(), choices);
            app.editing.as_mut().unwrap().ask_converter = Some(ask);
            let ctx = egui::Context::default();
            let texts = settle(&ctx, |ctx| app.dwg_converter_modal(ctx));
            let has = |text: &str| texts.iter().any(|(t, _)| t == text);
            assert!(has(&tr!("DWG_CONVERTER_QUESTION", file = "R16.dwg")));
            assert!(has(tr!("DWG_CONVERSION_WHY")));
            click(&ctx, tr!("DWG_CONVERTER_REMEMBER"), |ctx| {
                app.dwg_converter_modal(ctx)
            });
            click(&ctx, tr!("DWG_CONVERT"), |ctx| app.dwg_converter_modal(ctx));
            let kept = dwg::chosen();
            dwg::set_chosen(before);
            let editing = app.editing.as_ref().unwrap();
            assert!(editing.ask_converter.is_none());
            assert!(editing.converting.is_some());
            assert_eq!(kept.as_ref(), Some(&converter));
            // Its progress shown meanwhile, then the converter's failure said.
            let texts = settle(&ctx, |ctx| app.dwg_progress_window(ctx));
            let title = tr!("DWG_CONVERTING_TITLE", file = "R16.dwg");
            assert!(texts.iter().any(|(t, _)| *t == title), "{texts:?}");
            finish(&mut app, &ctx);
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
            assert!(not_converted(&app), "{:?}", app.messages);
        }

        #[test]
        fn cancel_converts_nothing() {
            let (mut app, path, converter) = editing("dwg-cancel");
            let choices = vec![dwg::Converter::LibreDwg(converter)];
            let ask = ConverterAsk::new(Purpose::TemplateReference, path.clone(), choices);
            app.editing.as_mut().unwrap().ask_converter = Some(ask);
            let ctx = egui::Context::default();
            click(&ctx, tr!("CANCEL"), |ctx| app.dwg_converter_modal(ctx));
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
            let editing = app.editing.as_ref().unwrap();
            assert!(editing.ask_converter.is_none() && editing.converting.is_none());
            assert!(app.messages.is_empty());
        }

        #[test]
        fn a_dwg_chosen_is_converted_with_the_converter_chosen_without_asking() {
            let _settings = (dwg::SETTINGS_LOCK.lock()).unwrap_or_else(|e| e.into_inner());
            let before = dwg::chosen();
            let (mut app, path, converter) = editing("dwg-chosen");
            dwg::set_chosen(Some(converter));
            let ctx = egui::Context::default();
            app.on_files(&ctx, Purpose::TemplateReference, vec![path.clone()], true);
            let asked = app.editing.as_ref().unwrap().ask_converter.is_some();
            // Chosen again while it converts: nothing more.
            app.on_files(&ctx, Purpose::TemplateShapes, vec![path.clone()], true);
            finish(&mut app, &ctx);
            dwg::set_chosen(before);
            let _ = std::fs::remove_dir_all(path.parent().unwrap());
            assert!(!asked);
            assert!(not_converted(&app), "{:?}", app.messages);
            assert_eq!(app.messages.len(), 1, "{:?}", app.messages);
        }

        #[test]
        fn a_dxf_without_units_asks_them_before_it_is_read() {
            i18n::set(i18n::Language::English);
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            let doc = edit::new_document(Default::default());
            app.begin_template_editing(None, None, None, doc, (None, None));
            // By Import shapes: canceled, nothing read.
            app.import_template_shapes(&ctx, Path::new(C16));
            let ask = app.editing.as_ref().and_then(|e| e.ask_units.as_ref());
            assert!(ask.is_some_and(|a| !a.says_inches && a.size[0] > 1000.0));
            let texts = settle(&ctx, |ctx| app.template_units_modal(ctx));
            let question = tr!("DXF_UNITS_QUESTION", file = "C16.dxf");
            assert!(texts.iter().any(|(t, _)| *t == question), "{texts:?}");
            click(&ctx, tr!("CANCEL"), |ctx| app.template_units_modal(ctx));
            assert!(app.editing.as_ref().unwrap().ask_units.is_none());
            assert!(!edit::has_shapes(&app.doc));
            // As the reference: read in the units picked.
            app.set_template_reference(&ctx, Path::new(C16));
            assert!(app.editing.as_ref().unwrap().ask_units.is_some());
            click(&ctx, tr!("DXF_UNITS_IMPORT"), |ctx| {
                app.template_units_modal(ctx)
            });
            let editing = app.editing.as_ref().unwrap();
            assert!(editing.ask_units.is_none());
            assert!(app.messages.is_empty(), "{:?}", app.messages);
            assert!(edit::reference(&app.doc).is_some() || editing.reference_to_import.is_some());
        }
    }

    /// Edit... on a card of the template manager.
    mod from_the_manager {
        use super::super::*;

        /// An app with the provided T16 and one of the user's installed, its project using
        /// `uses`.
        fn app(uses: Option<&str>) -> ArtworkApp {
            i18n::set(i18n::Language::English);
            let mut app = ArtworkApp::for_tests();
            let mut mine = crate::template::tests::t16();
            mine.id = "my stick".into();
            mine.origin = template::Origin::User;
            app.templates = vec![crate::template::tests::t16(), mine];
            app.doc.template = uses.map(str::to_owned);
            app
        }

        #[test]
        fn a_template_of_the_users_is_edited_at_once_and_left_out_of_the_project() {
            let mut app = app(Some("cosmox - T16"));
            app.edit_installed("my stick".into());
            let editing = app.editing.as_ref().expect("editing");
            assert_eq!(editing.id.as_deref(), Some("my stick"));
            // Saved, the project keeps its own template.
            assert_eq!(editing.from, None);
        }

        #[test]
        fn the_projects_template_is_edited_as_by_edit_template() {
            let mut app = app(Some("my stick"));
            app.edit_installed("my stick".into());
            let editing = app.editing.as_ref().expect("editing");
            assert_eq!(editing.from.as_deref(), Some("my stick"));
        }

        #[test]
        fn only_the_users_templates_are_edited_themselves() {
            let mut app = app(None);
            app.edit_installed("cosmox - T16".into());
            assert!(app.editing.is_none() && app.template_dialog.is_none());
        }

        /// Waits for the template opened to be read.
        fn read(app: &mut ArtworkApp) {
            let ctx = egui::Context::default();
            while app.editing.as_ref().is_some_and(|e| e.loading.is_some()) {
                std::thread::sleep(Duration::from_millis(5));
                app.poll_template_load(&ctx);
            }
            assert!(app.editing.is_some(), "{:?}", app.messages);
        }

        /// Changes the template edited and saves it.
        fn change(app: &mut ArtworkApp, description: &str) {
            let edited = app.doc.edited_template.as_mut().unwrap();
            edited.config.description = Some(description.into());
            app.history.update(&app.doc, true);
            app.dirty = app.is_modified();
            app.save_template_edit();
            assert!(app.messages.is_empty(), "{:?}", app.messages);
            assert!(!app.dirty, "saved");
        }

        #[test]
        fn a_change_for_the_project_alone_is_one_step_and_marks_it_modified() {
            let dir = std::env::temp_dir().join(format!("artwork-own-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            app.history.reset(&app.doc);
            let before = app.doc.template_copy.clone().unwrap();
            app.edit_project_template(None);
            read(&mut app);
            // Saved twice, still one step.
            change(&mut app, "One");
            change(&mut app, "Two");
            app.end_template_editing();
            assert!(app.editing.is_none());
            let copy = app.doc.template_copy.clone().unwrap();
            assert!(copy.is_modified());
            assert_eq!(copy.taken_fingerprint, before.taken_fingerprint);
            assert_eq!(copy.repository, before.repository);
            let description =
                |app: &ArtworkApp| app.current_entry().unwrap().config.description.clone();
            assert_eq!(description(&app).as_deref(), Some("Two"));
            assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
            // Nothing of it in the user's templates, nor offered.
            assert!(!dir.join("mine").exists() && app.templates.is_empty());
            assert_eq!(app.installed_differs(), None);
            app.history.update(&app.doc, true);
            assert!(app.is_modified());
            app.undo();
            assert!(!app.is_modified());
            assert_ne!(description(&app).as_deref(), Some("Two"));
            assert!(!app.doc.template_copy.as_ref().unwrap().is_modified());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_change_for_the_project_alone_not_saved_leaves_it_as_it_was() {
            let dir = std::env::temp_dir().join(format!("artwork-unsaved-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            let before = app.copy_fingerprint();
            app.edit_project_template(None);
            read(&mut app);
            // Nothing changed: nothing to save, and it isn't written otherwise.
            app.save_template_edit();
            assert!(!app.editing.as_ref().unwrap().saved);
            app.end_template_editing_now();
            assert_eq!(app.copy_fingerprint(), before);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_change_made_in_the_project_is_kept_in_its_file_and_its_copies() {
            let dir = std::env::temp_dir().join(format!("artwork-kept-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            app.edit_project_template(None);
            read(&mut app);
            change(&mut app, "Changed here");
            app.end_template_editing();
            let path = dir.join("p.artwork");
            std::fs::create_dir_all(&dir).unwrap();
            crate::files::project::save(&app.doc, &app.export_settings, &path).unwrap();
            let mut app = ArtworkApp::for_tests();
            app.user_templates_dir = Some(dir.join("mine"));
            app.open_project_now(&egui::Context::default(), path);
            assert!(app.doc.template_copy.as_ref().unwrap().is_modified());
            // A copy has the change too, and isn't said verified.
            app.edit_project_template(Some(CopyAs::Other("Mine".into())));
            read(&mut app);
            let config = crate::template::edit::config(&app.doc).unwrap();
            assert_eq!(config.description.as_deref(), Some("Changed here"));
            assert!(!config.verified);
            change(&mut app, "A copy");
            app.end_template_editing();
            // The project keeps its own, and isn't asked.
            assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
            assert!(app.offered_version.is_none() && app.installed_differs().is_none());
            assert_eq!(app.templates.len(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_new_version_is_offered_to_the_project_which_keeps_its_own_by_default() {
            let dir = std::env::temp_dir().join(format!("artwork-offer-{}", std::process::id()));
            let make = |name: &str| {
                let mut app = app_with_project_s(&dir.join(name));
                app.edit_project_template(Some(CopyAs::NextVersion));
                read(&mut app);
                change(&mut app, "Next");
                app.end_template_editing();
                assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
                let fp = app.installed_differs().expect("offered");
                (app, fp)
            };
            let ctx = egui::Context::default();
            let (mut app, fp) = make("keep");
            let texts = testing::settle(&ctx, |ctx| app.template_differs_modal(ctx));
            let title = tr!("NEW_TEMPLATE_VERSION_TITLE");
            assert!(texts.iter().any(|(t, _)| t == title), "{texts:?}");
            app.template_choice(false, true, false, fp);
            assert_eq!(app.installed_differs(), None);
            assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
            // Compared, then used.
            let (mut app, fp) = make("use");
            app.history.reset(&app.doc);
            app.template_choice(true, false, false, fp.clone());
            assert!(app.comparing.is_some());
            app.template_choice(false, false, true, fp);
            assert_ne!(app.doc.template.as_deref(), Some("cosmox-t16"));
            assert_eq!(app.installed_differs(), None);
            let copy = app.doc.template_copy.as_ref().unwrap();
            assert_eq!(copy.repository.as_ref().unwrap().id, "cosmox-t16");
            app.history.update(&app.doc, true);
            app.undo();
            assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_original_changed_is_taken_unless_the_project_has_changes_of_its_own() {
            let dir = std::env::temp_dir().join(format!("artwork-original-{}", std::process::id()));
            for modified in [false, true] {
                let _ = std::fs::remove_dir_all(&dir);
                let files = template::TemplateFiles::read(&crate::template::tests::t16()).unwrap();
                files.write_into(&dir.join("mine")).unwrap();
                let mut app = ArtworkApp::for_tests();
                app.user_templates_dir = Some(dir.clone());
                app.rescan_templates();
                app.take_template(Some("mine".into()));
                app.edit_template();
                assert!(matches!(
                    app.template_dialog.take(),
                    Some(crate::ui::template::Dialog::Edit {
                        original: Some(_),
                        choice: EditChoice::Project,
                        ..
                    })
                ));
                if modified {
                    app.edit_project_template(None);
                    read(&mut app);
                    change(&mut app, "Mine alone");
                    app.end_template_editing();
                    assert_eq!(app.installed_differs(), None, "the one it was made from");
                }
                app.edit_installed("mine".into());
                read(&mut app);
                // Not asked about its version here.
                app.editing.as_mut().unwrap().opened_fingerprint = None;
                change(&mut app, "The original");
                app.end_template_editing();
                let entry = app.current_entry().unwrap();
                let description = entry.config.description.as_deref();
                let expected = if modified {
                    "Mine alone"
                } else {
                    "The original"
                };
                assert_eq!(description, Some(expected));
                assert_eq!(app.installed_differs().is_some(), modified, "asked");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_original_changed_is_only_offered_to_a_project_with_another_version_of_it() {
            let dir = std::env::temp_dir().join(format!("artwork-older-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let files = template::TemplateFiles::read(&crate::template::tests::t16()).unwrap();
            files.write_into(&dir.join("mine")).unwrap();
            let mut app = ArtworkApp::for_tests();
            app.user_templates_dir = Some(dir.clone());
            app.rescan_templates();
            app.take_template(Some("mine".into()));
            // The project took another version, and refused the user's.
            let own = app.doc.template_copy.as_mut().unwrap();
            let refused = std::mem::replace(&mut own.fingerprint, "later".into());
            own.taken_fingerprint = Some("later".into());
            own.refuse(refused);
            assert_eq!(app.installed_differs(), None);
            app.edit_installed("mine".into());
            assert_eq!(app.editing.as_ref().unwrap().from, None);
            read(&mut app);
            // Not asked about its version here.
            app.editing.as_mut().unwrap().opened_fingerprint = None;
            change(&mut app, "The original");
            app.end_template_editing();
            assert_eq!(app.copy_fingerprint().as_deref(), Some("later"));
            assert!(app.installed_differs().is_some(), "asked");
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn the_project_s_template_is_exported_unchanged_while_edited_for_it() {
            let dir = std::env::temp_dir().join(format!("artwork-as-is-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            app.edit_project_template(None);
            read(&mut app);
            let entry = app.template_to_export().expect("the project's");
            assert_eq!(entry.id, "cosmox-t16");
            // Once changed and saved, what was saved.
            change(&mut app, "Changed here");
            let entry = app.template_to_export().unwrap();
            assert_eq!(entry.config.description.as_deref(), Some("Changed here"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A project keeping the T16 of a repository, not installed, in an app whose
        /// templates are in `dir`.
        fn app_with_project_s(dir: &Path) -> ArtworkApp {
            i18n::set(i18n::Language::English);
            let _ = std::fs::remove_dir_all(dir);
            let mut copy = TemplateCopy::of(&crate::template::tests::t16()).unwrap();
            copy.repository = Some(crate::document::RepositoryTemplate {
                url: "https://example.com/templates.json".into(),
                id: "cosmox-t16".into(),
            });
            let mut app = ArtworkApp::for_tests();
            app.user_templates_dir = Some(dir.join("mine"));
            app.doc.template = Some("cosmox-t16".into());
            app.doc.template_copy = Some(copy);
            app.load_template();
            assert!(app.messages.is_empty(), "{:?}", app.messages);
            app
        }

        #[test]
        fn the_next_version_keeps_the_template_s_name_and_id() {
            let dir = std::env::temp_dir().join(format!("artwork-next-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            let entry = app.current_entry().unwrap().clone();
            let of = app.repository_of(&entry);
            assert!(of.is_some());
            let before = (entry.name.clone(), entry.version.clone());
            app.edit_template();
            let Some(crate::ui::template::Dialog::Edit {
                version: Some(next),
                original: None,
                ..
            }) = &app.template_dialog
            else {
                panic!("the next version isn't offered");
            };
            assert!(next.mine.is_none());
            app.edit_project_template(Some(CopyAs::NextVersion));
            let ctx = egui::Context::default();
            while app.editing.as_ref().is_some_and(|e| e.loading.is_some()) {
                std::thread::sleep(Duration::from_millis(5));
                app.poll_template_load(&ctx);
            }
            let edited = app.doc.edited_template.as_mut().unwrap();
            edited.config.description = Some("A controller".into());
            app.save_template_edit();
            assert!(app.messages.is_empty(), "{:?}", app.messages);
            let id = app.editing.as_ref().unwrap().id.clone().unwrap();
            let mut mine = template::read_entry(&dir.join("mine").join(&id)).unwrap();
            mine.origin = template::Origin::User;
            assert_eq!(mine.name, before.0);
            assert_eq!(mine.version, template::next_version(&before.1.unwrap()));
            assert_eq!(template::archive::repository_id(&mine), of);
            // From then on that one is offered, not a second.
            let mut app = app_with_project_s(&dir.join("again"));
            app.templates = vec![mine];
            let entry = app.current_entry().unwrap().clone();
            let offered = app.next_version_of(&entry).unwrap();
            assert_eq!(offered.mine.map(|(folder, _)| folder), Some(id));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_different_template_takes_no_id() {
            let dir = std::env::temp_dir().join(format!("artwork-other-{}", std::process::id()));
            let mut app = app_with_project_s(&dir);
            app.edit_project_template(Some(CopyAs::Other("Copy of T16".into())));
            assert!(app.editing.as_ref().unwrap().version_of.is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn nothing_is_edited_under_the_template_manager_or_when_not_installed() {
            let mut app = app(None);
            app.edit_installed("gone".into());
            assert!(app.editing.is_none() && app.template_dialog.is_none());
            app.template_manager = Some(crate::ui::template_manager::Manager::new(&[]));
            app.edit_installed("my stick".into());
            assert!(app.editing.is_none());
        }
    }
}
