//! Importing and exporting templates as zip files (see `template::archive`). An import
//! asks first how the template is installed: read-only (in the installed templates
//! folder; editing it makes a copy) or as an editable copy (in the user's templates).
//! One of a template already installed, by folder or by name, then asks whether it goes
//! beside it or, for one installed the same way, replaces it, and can compare them on the
//! canvas. An editable copy of one of the user's own templates (a zip of it exported) is
//! matched with it, so it can replace it.

use super::*;
use crate::template::archive::Imported;
use crate::ui::tokens::{BLOCK_GAP, COLUMN_GAP, DIALOG_MARGIN, DIALOG_ROW_GAP, TEXT_GAP};

/// A template to import: a zip the user picked, or one downloaded from a repository
/// (already read and checked).
pub(super) enum Import {
    Archive(PathBuf),
    Downloaded(Box<Imported>),
}

/// A checked import waiting for the user to choose how it is installed.
pub(super) struct ImportMode {
    imported: Imported,
    /// Read-only, else an editable copy (the default).
    read_only: bool,
    /// This version is installed read-only already: only an editable copy can be made.
    installed: bool,
}

/// A checked import of a template already installed, waiting for the user's choice.
pub(super) struct PendingImport {
    imported: Imported,
    /// The installed template of the same folder or name.
    installed: TemplateEntry,
    /// While comparing them on the canvas: the installed one, loaded.
    comparing: Option<Template>,
    /// The name it takes when kept beside the installed one ("Copy of T16").
    copy_name: String,
    /// The installed template has the very same files: there is nothing to import.
    same_files: bool,
    /// See `edited_since_import`: worked out once, as it reads the installed files.
    edited: bool,
}

/// What the user chose about a pending import.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ImportChoice {
    pub compare: bool,
    pub keep_both: bool,
    pub replace: bool,
    pub cancel: bool,
}

/// What follows a choice about a pending import.
pub(super) enum Step {
    /// Still waiting for the user (comparing, or a choice that can't be made).
    Ask(PendingImport),
    /// Install it, in place of that template or beside the others.
    Install(Imported, Option<TemplateEntry>),
    Canceled,
}

impl PendingImport {
    /// The import waits for the user when an installed template (not the project's own
    /// copy) has its folder name, or else its vendor and name; otherwise it is given back.
    /// One installed as the import will be, which it can replace, comes first. The user's
    /// own version of a template installed read-only doesn't count (see `own_version`).
    pub(super) fn new(
        imported: Imported,
        templates: &[TemplateEntry],
    ) -> Result<Self, Box<Imported>> {
        let target = target_origin(&imported);
        let same = same_template(templates, &imported, |t| t.origin == target)
            .or_else(|| same_template(templates, &imported, |t| !own_version(t, &imported)));
        match same {
            Some(t) => Ok(Self {
                same_files: files_match(t, &imported),
                edited: edited_since_import(t, &imported),
                installed: t.clone(),
                copy_name: super::template_edit::copy_name(
                    templates,
                    &imported.name,
                    imported.vendor.as_deref(),
                ),
                imported,
                comparing: None,
            }),
            None => Err(Box::new(imported)),
        }
    }

    /// Only a template installed as the import will be can be replaced: one of the
    /// user's by an editable copy, one installed read-only by a read-only import. A
    /// provided one stays. One of the user's isn't replaced by a template from a
    /// repository unless it is an earlier copy of it left as installed: edits are never
    /// lost to an update (see `edited_since_import`).
    fn can_replace(&self) -> bool {
        self.installed.origin == target_origin(&self.imported) && !self.edited
    }

    /// What the popup and the comparison bar say about the installed template.
    fn text(&self) -> String {
        let name = self.installed.full_name();
        let text = match self.installed.origin {
            _ if self.edited => {
                tr!("TEMPLATE_EDITED_SINCE_IMPORT_TEXT", name = name)
            }
            _ if self.can_replace() => tr!("TEMPLATE_ALREADY_INSTALLED_TEXT", name = name),
            template::Origin::User => tr!("TEMPLATE_ALREADY_EDITABLE_TEXT", name = name),
            template::Origin::Installed => tr!("TEMPLATE_ALREADY_READ_ONLY_TEXT", name = name),
            _ => tr!("TEMPLATE_ALREADY_PROVIDED_TEXT", name = name),
        };
        text.to_owned()
    }

    /// The installed and the imported versions, as shown.
    fn versions(&self) -> (String, String) {
        (
            shown_version(self.installed.version.as_ref()),
            shown_version(self.imported.version.as_ref()),
        )
    }

    /// What `choice` leads to, and the error of a comparison that couldn't start.
    pub(super) fn choose(mut self, choice: ImportChoice) -> (Step, Option<String>) {
        if choice.cancel {
            return (Step::Canceled, None);
        }
        if choice.keep_both {
            // Named as a copy, not to be listed like the installed one.
            return match self.imported.rename(&self.copy_name) {
                Ok(()) => (Step::Install(self.imported, None), None),
                Err(e) => (Step::Ask(self), Some(e)),
            };
        }
        if choice.replace && self.can_replace() {
            return (Step::Install(self.imported, Some(self.installed)), None);
        }
        let mut error = None;
        if choice.compare {
            match template::load(&self.installed) {
                Ok(t) => self.comparing = Some(t),
                Err(e) => error = Some(e),
            }
        }
        (Step::Ask(self), error)
    }

    /// While comparing: the installed template left of the divider, the imported one
    /// right of it, both placed on the page of `doc`.
    pub(super) fn compare(&self, doc: &Document) -> Option<canvas::Compare> {
        let installed = self.comparing.as_ref()?;
        let imported = &self.imported.template;
        let (installed_version, imported_version) = self.versions();
        // All their holes: those the project turned off are its own template's.
        let all = crate::document::holes_off::HolesOff::default();
        Some(canvas::Compare {
            elements: render::placed_without(doc, imported, &all),
            colors: canvas::element_colors(imported),
            labels: [
                tr!("COMPARE_INSTALLED_LABEL", version = installed_version),
                tr!("COMPARE_IMPORTED_LABEL", version = imported_version),
            ],
            on_left: false,
            own: Some((
                render::placed_without(doc, installed, &all),
                canvas::element_colors(installed),
            )),
        })
    }
}

/// Installs `imported` into `dir`, the user's templates folder, in place of `replace`
/// or beside the installed `templates`. Returns the text telling it is done.
pub(super) fn install(
    dir: Option<&Path>,
    templates: &[TemplateEntry],
    imported: &Imported,
    replace: Option<&TemplateEntry>,
) -> Result<String, String> {
    let dir = dir.ok_or_else(|| tr!("NO_USER_TEMPLATES_FOLDER").to_owned())?;
    // The project's own copy isn't installed: an import of it takes its folder.
    let taken: Vec<String> = templates
        .iter()
        .filter(|t| t.origin != template::Origin::Project)
        .map(|t| t.id.clone())
        .collect();
    template::archive::install(imported, dir, replace, &taken)?;
    Ok(if imported.read_only {
        tr!(
            "TEMPLATE_IMPORTED_READ_ONLY_TEXT",
            name = imported.full_name()
        )
    } else {
        tr!("TEMPLATE_IMPORTED_TEXT", name = imported.full_name())
    })
}

/// The name of an editable copy of the template `name`: "T16 - imported". One named so
/// already (a copy exported, then imported again) keeps its name.
fn imported_name(name: &str) -> String {
    let named = tr!("TEMPLATE_IMPORTED_NAME", name = name).to_owned();
    let suffix = tr!("TEMPLATE_IMPORTED_NAME", name = "").to_owned();
    if name.trim().ends_with(suffix.trim()) {
        name.to_owned()
    } else {
        named
    }
}

/// The installed template (not the project's own copy) among `templates` that `keep`
/// keeps and that has the folder name of `imported`, or else its vendor and name.
fn same_template<'a>(
    templates: &'a [TemplateEntry],
    imported: &Imported,
    keep: impl Fn(&TemplateEntry) -> bool,
) -> Option<&'a TemplateEntry> {
    let key = |v: Option<&str>| v.map(|v| v.trim().to_lowercase());
    let installed = || {
        templates
            .iter()
            .filter(|t| t.origin != template::Origin::Project && keep(t))
    };
    installed()
        .find(|t| t.id.eq_ignore_ascii_case(&imported.id))
        .or_else(|| {
            installed().find(|t| {
                key(t.vendor.as_deref()) == key(imported.vendor.as_deref())
                    && t.name.trim().eq_ignore_ascii_case(imported.name.trim())
            })
        })
}

/// The version `imported` is of its template is installed read-only already: from the same
/// repository, or under the same vendor and name when either has none.
fn installed_read_only(templates: &[TemplateEntry], imported: &Imported) -> bool {
    let of = (imported.source.as_ref()).map(|s| (s.repository.clone(), s.id.clone()));
    let key = |vendor: Option<&str>, name: &str| {
        [vendor.unwrap_or_default(), name].map(|s| s.trim().to_lowercase())
    };
    let name = key(imported.vendor.as_deref(), &imported.name);
    (templates.iter())
        .filter(|t| t.origin == template::Origin::Installed)
        .filter(|t| t.version.is_some() && t.version == imported.version)
        .any(|t| match (template::archive::repository_id(t), &of) {
            (Some(theirs), Some(of)) => theirs == *of,
            _ => key(t.vendor.as_deref(), &t.name) == name,
        })
}

/// `installed` is the user's own version of the template `imported` is, from the same
/// repository, and `imported` is installed read-only: they go side by side, under the same
/// name, as the versions of one template.
fn own_version(installed: &TemplateEntry, imported: &Imported) -> bool {
    let of = (imported.source.as_ref()).map(|s| (s.repository.clone(), s.id.clone()));
    imported.read_only
        && installed.origin == template::Origin::User
        && of.is_some()
        && template::archive::repository_id(installed) == of
}

/// Makes `imported` an editable copy: the user's, no longer the template it was imported
/// from, so without its source (its repository and id are kept, as `copied_from`). Named "T16 - imported", not to be taken for the T16
/// installed, unless it is a zip of one of the user's own templates (picked by hand, so
/// with no repository behind it, and of the same folder or name as one of theirs): it
/// keeps its name then, to be offered to replace it. One downloaded from a repository is
/// always renamed, so that it is never offered in place of the user's own work.
fn make_editable_copy(imported: &mut Imported, templates: &[TemplateEntry]) -> Result<(), String> {
    let source = imported.source.take();
    let downloaded = source.is_some();
    imported.downloaded |= downloaded;
    if let Some(source) = source {
        imported.copied_from = Some((source.repository, source.id));
    }
    let users = |t: &TemplateEntry| t.origin == template::Origin::User;
    if !downloaded && same_template(templates, imported, users).is_some() {
        return Ok(());
    }
    imported.rename(&imported_name(&imported.name))
}

/// `installed`, which `imported` would replace, is one of the user's, and `imported`
/// comes from a repository, but `installed` isn't an editable copy of it left as
/// installed: edited since, or never installed from one.
fn edited_since_import(installed: &TemplateEntry, imported: &Imported) -> bool {
    imported.downloaded
        && installed.origin == template::Origin::User
        && !template::archive::unchanged_since_import(installed)
}

/// `installed` has the very same files as `imported`.
fn files_match(installed: &TemplateEntry, imported: &Imported) -> bool {
    template::archive::files(installed)
        .is_ok_and(|f| f.fingerprint() == imported.files.fingerprint())
}

/// Where `imported` goes: among the templates installed read-only, or the user's.
fn target_origin(imported: &Imported) -> template::Origin {
    if imported.read_only {
        template::Origin::Installed
    } else {
        template::Origin::User
    }
}

/// The popup asking how a template is imported: read-only or as an editable copy, each
/// with what it means; Cancel and Import at the right. `installed`: this version is
/// installed read-only already, so that choice is grayed out and says so. Returns
/// (import, cancel).
pub(super) fn import_mode_body(
    ui: &mut egui::Ui,
    name: &str,
    version: &str,
    installed: bool,
    read_only: &mut bool,
) -> (bool, bool) {
    ui.set_width(420.0);
    ui.strong(tr!(
        "IMPORT_TEMPLATE_MODE_TITLE",
        name = name,
        version = version
    ));
    let read_only_hint = if installed {
        tr!("IMPORT_TEMPLATE_READ_ONLY_INSTALLED", version = version)
    } else {
        tr!("IMPORT_TEMPLATE_READ_ONLY_HINT").to_owned()
    };
    for (value, enabled, label, hint) in [
        (
            true,
            !installed,
            tr!("IMPORT_TEMPLATE_READ_ONLY"),
            read_only_hint.as_str(),
        ),
        (
            false,
            true,
            tr!("IMPORT_TEMPLATE_EDITABLE"),
            tr!("IMPORT_TEMPLATE_EDITABLE_HINT"),
        ),
    ] {
        ui.add_space(BLOCK_GAP);
        ui.add_enabled_ui(enabled, |ui| ui.radio_value(read_only, value, label));
        ui.indent(label, |ui| ui.weak(hint));
    }
    crate::app::dialog_buttons(ui, tr!("IMPORT_TEMPLATE_BUTTON"), true)
}

/// The popup asking to save the template `name` before exporting it: Cancel and Save and
/// export at the right. Returns (save, cancel).
pub(super) fn save_before_export_body(ui: &mut egui::Ui, name: &str) -> (bool, bool) {
    ui.set_max_width(420.0);
    ui.strong(tr!("CONFIRM_SAVE_BEFORE_EXPORT", name = name));
    ui.add_space(TEXT_GAP);
    ui.label(tr!("TEMPLATE_EXPORT_SAVED_ONLY"));
    crate::app::dialog_buttons(ui, tr!("SAVE_AND_EXPORT"), true)
}

/// The popup about an import of a template already installed: both versions, Compare at
/// the left edge, then Keep both, Cancel and Replace at the right.
pub(super) fn import_exists_body(
    ui: &mut egui::Ui,
    text: &str,
    installed: &str,
    imported: &str,
    can_replace: bool,
) -> ImportChoice {
    let mut choice = ImportChoice::default();
    ui.set_width(420.0);
    ui.strong(tr!("TEMPLATE_ALREADY_INSTALLED_TITLE"));
    ui.add_space(TEXT_GAP);
    ui.label(text);
    ui.add_space(BLOCK_GAP);
    let grid = egui::Grid::new("import_versions").spacing([COLUMN_GAP, DIALOG_ROW_GAP]);
    grid.show(ui, |ui| {
        ui.label(tr!("TEMPLATE_INSTALLED_VERSION"));
        ui.strong(installed);
        ui.end_row();
        ui.label(tr!("TEMPLATE_IMPORTED_VERSION"));
        ui.strong(imported);
        ui.end_row();
    });
    dialog_button_row(ui, |ui| {
        let keep_both = |ui: &mut egui::Ui| {
            ui.button(tr!("KEEP_BOTH_TEMPLATES"))
                .on_hover_text(tr!("KEEP_BOTH_TEMPLATES_HINT"))
                .clicked()
        };
        // Without Replace, Keep both is the main choice, at the right.
        if can_replace {
            choice.replace = ui
                .button(tr!("REPLACE_TEMPLATE"))
                .on_hover_text(tr!("REPLACE_TEMPLATE_HINT"))
                .clicked();
            choice.cancel = ui.button(tr!("CANCEL")).clicked();
            choice.keep_both = keep_both(ui);
        } else {
            choice.keep_both = keep_both(ui);
            choice.cancel = ui.button(tr!("CANCEL")).clicked();
        }
        at_left_edge(ui, |ui| {
            choice.compare = ui
                .button(tr!("COMPARE_TEMPLATES"))
                .on_hover_text(tr!("COMPARE_IMPORTED_TEMPLATE_HINT"))
                .clicked();
        });
    });
    choice
}

/// The bar under the canvas while comparing an import with the installed template: what
/// the popup says about it, then its choices as large buttons, Replace (the main one, in
/// the accent color) at the right, in a frame outlined in the accent color.
pub(super) fn import_compare_bar_body(
    ui: &mut egui::Ui,
    text: &str,
    can_replace: bool,
) -> ImportChoice {
    let mut choice = ImportChoice::default();
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(560.0);
            ui.label(text);
            ui.add_space(BLOCK_GAP);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.spacing_mut().button_padding = egui::vec2(16.0, 8.0);
                let text = |key: &str| egui::RichText::new(i18n::translate(key)).size(16.0);
                // The main choice, at the right in the accent color.
                let main = |ui: &mut egui::Ui, key: &str| {
                    ui.add(
                        egui::Button::new(text(key).color(ui.visuals().selection.stroke.color))
                            .fill(accent),
                    )
                };
                if can_replace {
                    choice.keep_both = ui
                        .button(text(tr_noop!("KEEP_BOTH_TEMPLATES")))
                        .on_hover_text(tr!("KEEP_BOTH_TEMPLATES_HINT"))
                        .clicked();
                    choice.cancel = ui.button(text(tr_noop!("CANCEL"))).clicked();
                    choice.replace = main(ui, tr_noop!("REPLACE_TEMPLATE"))
                        .on_hover_text(tr!("REPLACE_TEMPLATE_HINT"))
                        .clicked();
                } else {
                    choice.cancel = ui.button(text(tr_noop!("CANCEL"))).clicked();
                    choice.keep_both = main(ui, tr_noop!("KEEP_BOTH_TEMPLATES"))
                        .on_hover_text(tr!("KEEP_BOTH_TEMPLATES_HINT"))
                        .clicked();
                }
            });
        });
    choice
}

/// The file dialog asking for a template archive: one to import, or where to export
/// `export` (named after its folder).
fn archive_request(export: Option<&TemplateEntry>) -> Request {
    Request {
        purpose: if export.is_some() {
            Purpose::ExportTemplate
        } else {
            Purpose::ImportTemplate
        },
        title: if export.is_some() {
            tr!("EXPORT_TEMPLATE_DIALOG_TITLE")
        } else {
            tr!("IMPORT_TEMPLATE_DIALOG_TITLE")
        },
        save: export.is_some(),
        multiple: false,
        filters: TEMPLATE_ARCHIVE_FILTERS,
        default_name: export
            .map(|e| format!("{}.{}", e.id, template::archive::EXTENSION))
            .unwrap_or_default(),
    }
}

/// Writes `entry` into the archive `path`. Returns the text telling it is done.
fn export(entry: &TemplateEntry, path: &Path) -> Result<String, String> {
    template::archive::export(entry, path)?;
    Ok(tr!(
        "TEMPLATE_EXPORTED_TEXT",
        name = entry.full_name(),
        path = path.display()
    ))
}

/// A version as shown, or "unknown".
fn shown_version(v: Option<&String>) -> String {
    v.cloned()
        .unwrap_or_else(|| tr!("TEMPLATE_VERSION_UNKNOWN").to_owned())
}

impl ArtworkApp {
    /// Opens the dialog to choose a template archive to import.
    pub(super) fn pick_template_archive(&mut self, ctx: &egui::Context) {
        self.request_file(ctx, archive_request(None));
    }

    /// Imports the template archives `paths` one after the other: the next once the user
    /// has chosen what to do with one already installed.
    pub(super) fn import_templates(&mut self, paths: Vec<PathBuf>) {
        self.import_queue
            .extend(paths.into_iter().map(Import::Archive));
        self.next_import();
    }

    /// Imports `imported`, downloaded from a repository, once the imports before it are
    /// done.
    pub(super) fn import_downloaded(&mut self, imported: Imported) {
        self.import_queue
            .push(Import::Downloaded(Box::new(imported)));
        self.next_import();
    }

    /// Installs the template downloaded after its manager was closed, once its download is
    /// over, or tells why it couldn't be.
    pub(super) fn template_download_done(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.template_download else {
            return;
        };
        if !job.is_finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        match self.template_download.take().unwrap().join() {
            Ok(imported) => self.import_downloaded(imported),
            Err(e) => self.import_failed(&e),
        }
    }

    /// Tells why a template was not imported, in an error toast.
    fn import_failed(&mut self, e: &str) {
        let title = tr!("TEMPLATE_NOT_IMPORTED_TITLE");
        (self.toasts).push(Toast::new("template_not_imported", Intent::Error, title, e));
    }

    /// Imports the archives waiting, until one waits for the user's choice.
    fn next_import(&mut self) {
        while self.pending_import.is_none()
            && self.import_mode.is_none()
            && !self.import_queue.is_empty()
        {
            match self.import_queue.remove(0) {
                Import::Archive(path) => self.import_template(&path),
                Import::Downloaded(imported) => self.import_checked(*imported),
            }
        }
    }

    /// Reads and checks the template of the archive at `path` (see
    /// `template::archive::import`). One already installed waits for the user's choice
    /// (`import_modal`); any other is installed into the user's templates.
    fn import_template(&mut self, path: &Path) {
        match template::archive::import(path) {
            Ok(imported) => self.import_checked(imported),
            Err(e) => self.import_failed(&e),
        }
    }

    /// `imported`, read and checked: the user is asked how to install it first, which
    /// gives the name it is installed under (see `import_as`).
    fn import_checked(&mut self, imported: Imported) {
        self.ask_import_mode(imported);
    }

    fn ask_import_mode(&mut self, imported: Imported) {
        self.import_mode = Some(ImportMode {
            installed: installed_read_only(&self.templates, &imported),
            imported,
            read_only: false,
        });
    }

    /// `imported`, its mode chosen, checked against the installed templates under the name it is installed under
    /// ("T16 - imported" for an editable copy): nothing to do when one of the same folder
    /// or name has the very same files, compared with it when its files differ.
    fn import_as(&mut self, imported: Imported) {
        match PendingImport::new(imported, &self.templates) {
            Ok(pending) if pending.same_files => {
                let text = tr!(
                    "TEMPLATE_SAME_FILES_TEXT",
                    name = pending.installed.full_name()
                );
                let title = tr!("TEMPLATE_ALREADY_INSTALLED_TITLE");
                (self.toasts).push(Toast::new("template_same", Intent::Info, title, &text));
            }
            Ok(pending) => self.compare_import(pending),
            Err(imported) => self.install_import(&imported, None),
        }
    }

    /// Shows `pending` compared with the installed template on the canvas at once, its
    /// choices in the bar under it; the popup instead if the installed one can't be read.
    fn compare_import(&mut self, pending: PendingImport) {
        let (step, error) = pending.choose(ImportChoice {
            compare: true,
            ..Default::default()
        });
        if let Some(e) = error {
            self.import_failed(&e);
        }
        if let Step::Ask(pending) = step {
            self.pending_import = Some(pending);
        }
    }

    /// The popup asking how a template is imported. Esc cancels the import.
    pub(super) fn import_mode_modal(&mut self, ctx: &egui::Context) {
        let blocked = self.editing.is_some()
            || !self.messages.is_empty()
            || !self.orphans.is_empty()
            || self.confirm_leave.is_some()
            || self.overwrite.is_some();
        let Some(mode) = self.import_mode.as_mut().filter(|_| !blocked) else {
            return;
        };
        let name = mode.imported.full_name();
        let version = shown_version(mode.imported.version.as_ref());
        let response = dialog(ctx, "template_import_mode").show(ctx, |ui| {
            import_mode_body(ui, &name, &version, mode.installed, &mut mode.read_only)
        });
        let (import, cancel) = response.inner;
        if import {
            let ImportMode {
                mut imported,
                read_only,
                ..
            } = self.import_mode.take().unwrap();
            imported.read_only = read_only;
            let renamed = match read_only {
                true => Ok(()),
                false => make_editable_copy(&mut imported, &self.templates),
            };
            match renamed {
                Ok(()) => self.import_as(imported),
                Err(e) => self.import_failed(&e),
            }
        } else if cancel || response.should_close() {
            self.import_mode = None;
        }
        self.next_import();
    }

    /// Installs `imported` (see `install`), then lists it.
    fn install_import(&mut self, imported: &Imported, replace: Option<&TemplateEntry>) {
        let dir = if imported.read_only {
            self.installed_templates_dir.clone()
        } else {
            self.user_templates_dir.clone()
        };
        match install(dir.as_deref(), &self.templates, imported, replace) {
            Ok(text) => {
                self.rescan_templates();
                let title = tr!("TEMPLATE_IMPORTED_TITLE");
                (self.toasts).push(Toast::new(
                    "template_imported",
                    Intent::Success,
                    title,
                    &text,
                ));
            }
            Err(e) => self.import_failed(&e),
        }
    }

    /// Carries out a choice about the pending import.
    fn import_choice(&mut self, choice: ImportChoice) {
        if choice == ImportChoice::default() {
            return;
        }
        let Some(pending) = self.pending_import.take() else {
            return;
        };
        let (step, error) = pending.choose(choice);
        if let Some(e) = error {
            self.import_failed(&e);
        }
        match step {
            Step::Ask(pending) => self.pending_import = Some(pending),
            Step::Install(imported, replace) => self.install_import(&imported, replace.as_ref()),
            Step::Canceled => {}
        }
        self.next_import();
    }

    /// The popup asking what to do with an import of a template already installed.
    /// Esc cancels the import.
    pub(super) fn import_modal(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_import.as_ref().filter(|p| {
            // After the popups already up.
            p.comparing.is_none()
                && self.editing.is_none()
                && self.messages.is_empty()
                && self.orphans.is_empty()
                && self.confirm_leave.is_none()
                && self.overwrite.is_none()
        }) else {
            return;
        };
        let (can_replace, text) = (pending.can_replace(), pending.text());
        let (installed, imported) = pending.versions();
        let response = dialog(ctx, "template_import").show(ctx, |ui| {
            import_exists_body(ui, &text, &installed, &imported, can_replace)
        });
        let mut choice = response.inner;
        choice.cancel |= response.should_close() && choice == ImportChoice::default();
        self.import_choice(choice);
    }

    /// While comparing an import with the installed template: the bar at the bottom of
    /// the canvas with the popup's choices; Esc goes back to the popup.
    /// `typing`: a text field had the keyboard as the frame began, so Esc was its.
    pub(super) fn import_compare_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let Some(pending) = self
            .pending_import
            .as_mut()
            .filter(|p| p.comparing.is_some() && self.editing.is_none())
        else {
            return;
        };
        let (can_replace, text) = (pending.can_replace(), pending.text());
        // Not while typing in a field, which Esc leaves.
        if !typing
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            pending.comparing = None;
        }
        let mut choice = ImportChoice::default();
        egui::Area::new(egui::Id::unique("import_compare_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(self.canvas.rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                choice = import_compare_bar_body(ui, &text, can_replace)
            });
        self.import_choice(choice);
    }

    /// The template Export writes: the one picked in the template manager, else the one
    /// being edited, as saved (`None` until it is saved once), else the project's.
    pub(super) fn template_to_export(&self) -> Option<&TemplateEntry> {
        if let Some(id) = &self.export_target {
            return self.installed(id);
        }
        match &self.editing {
            Some(editing) => self.installed(editing.id.as_deref()?),
            None => self.template_to_edit(),
        }
    }

    /// Exports the template being edited: at once when it is saved, else after asking to
    /// save it first (the zip holds the files as saved).
    pub(super) fn export_edited_template(&mut self, ctx: &egui::Context) {
        // A pick in the template manager whose export was canceled is no longer wanted.
        self.export_target = None;
        // Not exported with errors: said, with what is wrong in sight.
        if self.edited_check_fails() {
            self.toasts.push(Toast::new(
                "template_not_exported",
                Intent::Error,
                tr!("TEMPLATE_NOT_EXPORTED"),
                tr!("TEMPLATE_EXPORT_CHECK_FAILS"),
            ));
            return;
        }
        if !self.dirty && self.template_to_export().is_some() {
            self.ask_export_template(ctx);
        } else if let Some(editing) = &mut self.editing {
            editing.confirm_export = true;
        }
    }

    /// The question asked before exporting the template being edited with unsaved
    /// changes, or never saved: save and export, or cancel.
    pub(super) fn template_export_modal(&mut self, ctx: &egui::Context) {
        if !self.editing.as_ref().is_some_and(|e| e.confirm_export) {
            return;
        }
        let name = super::template_edit::edited_name(&self.doc);
        let response = dialog(ctx, "confirm_export_template")
            .show(ctx, |ui| save_before_export_body(ui, &name));
        let (save, cancel) = response.inner;
        if !(save || cancel || response.should_close()) {
            return;
        }
        if let Some(editing) = &mut self.editing {
            editing.confirm_export = false;
        }
        if save {
            self.save_template_edit();
            // Saved: exported; failed: still editing, the message says why; asked about
            // its version: exported once answered.
            if !self.dirty {
                self.ask_export_template(ctx);
            } else {
                self.after_version_question(super::template_edit::AfterSave::Export);
            }
        }
    }

    /// Opens the dialog to choose where to export the installed template `id`, picked in
    /// the template manager.
    pub(super) fn ask_export_installed(&mut self, ctx: &egui::Context, id: String) {
        if self.installed(&id).is_none() {
            return;
        }
        self.export_target = Some(id);
        self.open_export_dialog(ctx);
    }

    /// Opens the dialog to choose where to export the template being edited, or the
    /// project's (see `template_to_export`).
    pub(super) fn ask_export_template(&mut self, ctx: &egui::Context) {
        self.export_target = None;
        self.open_export_dialog(ctx);
    }

    fn open_export_dialog(&mut self, ctx: &egui::Context) {
        if let Some(entry) = self.template_to_export() {
            let request = archive_request(Some(entry));
            self.request_file(ctx, request);
        }
    }

    /// Writes the template to export (see `template_to_export`) into the archive `path`.
    pub(super) fn export_template(&mut self, path: &Path) {
        let exported = self.template_to_export().map(|entry| export(entry, path));
        self.export_target = None;
        match exported {
            Some(Ok(text)) => {
                let title = tr!("TEMPLATE_EXPORTED_TITLE");
                (self.toasts).push(Toast::new(
                    "template_exported",
                    Intent::Success,
                    title,
                    &text,
                ));
            }
            Some(Err(e)) => self.messages.push(e),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The provided templates, and T16 exported then imported (its folder "cosmox - T16").
    fn setup(name: &str) -> (Vec<TemplateEntry>, Imported) {
        // The T16 is no longer shipped: its test fixture stands for a provided template.
        let templates = template::tests::real_templates();
        let t16 = templates.iter().find(|t| t.id == "cosmox - T16").unwrap();
        let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t16.zip");
        template::archive::export(t16, &path).unwrap();
        let imported = template::archive::import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (templates, imported)
    }

    fn pending(templates: &[TemplateEntry], imported: Imported) -> PendingImport {
        PendingImport::new(imported, templates).unwrap_or_else(|_| panic!("no match"))
    }

    #[test]
    fn an_import_waits_when_its_folder_or_name_is_installed() {
        let (templates, mut imported) = setup("import-match");
        // Same folder.
        imported.id = "COSMOX - t16".into();
        let by_folder = pending(&templates, imported);
        assert_eq!(by_folder.installed.id, "cosmox - T16");
        assert!(!by_folder.can_replace());
        // Same vendor and name, another folder.
        let mut imported = by_folder.imported;
        imported.id = "elsewhere".into();
        let by_name = pending(&templates, imported);
        assert_eq!(by_name.installed.id, "cosmox - T16");
        // Neither: installed at once. The project's own copy isn't installed.
        let mut imported = by_name.imported;
        imported.name = "T17".into();
        let mut templates = templates;
        for t in &mut templates {
            t.origin = template::Origin::Project;
        }
        assert!(PendingImport::new(imported, &templates).is_err());
    }

    #[test]
    fn a_version_installed_read_only_is_only_imported_as_a_copy() {
        let (templates, mut imported) = setup("import-installed");
        let dir =
            std::env::temp_dir().join(format!("artwork-import-installed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = |repository: &str| template::repository::Source {
            repository: repository.into(),
            id: "cosmox-t16".into(),
            version: "1.2".into(),
            fingerprint: String::new(),
            verified: false,
        };
        let mut t = templates.iter().find(|t| t.name == "T16").unwrap().clone();
        t.origin = template::Origin::Installed;
        t.version = Some("1.2".into());
        t.folder = dir.clone();
        source("https://example.com/t.json").write(&dir).unwrap();
        imported.version = Some("1.2".into());
        imported.source = Some(source("https://example.com/t.json"));
        let is = |t: &TemplateEntry, i: &Imported| installed_read_only(std::slice::from_ref(t), i);
        assert!(is(&t, &imported));
        // Another repository's, and a zip of it.
        imported.source = Some(source("https://other.example/t.json"));
        assert!(!is(&t, &imported));
        imported.source = None;
        assert!(is(&t, &imported));
        // Another version, or the user's own.
        imported.version = Some("1.3".into());
        assert!(!is(&t, &imported));
        imported.version = Some("1.2".into());
        t.origin = template::Origin::User;
        assert!(!is(&t, &imported));
        std::fs::remove_dir_all(&dir).ok();
        // The popup says so in place of what read-only means, and a click changes nothing.
        let ctx = egui::Context::default();
        let read_only = std::cell::Cell::new(false);
        let popup = |ctx: &egui::Context| {
            egui::Area::new(egui::Id::unique("popup")).show(ctx, |ui| {
                let mut value = read_only.get();
                import_mode_body(ui, "Cosmox - T16", "1.2", true, &mut value);
                read_only.set(value);
            });
        };
        let texts = testing::settle(&ctx, popup);
        let said = tr!("IMPORT_TEMPLATE_READ_ONLY_INSTALLED", version = "1.2");
        assert!(texts.iter().any(|(t, _)| *t == said), "{texts:?}");
        testing::click(&ctx, tr!("IMPORT_TEMPLATE_READ_ONLY"), popup);
        assert!(!read_only.get());
    }

    #[test]
    fn a_read_only_version_goes_beside_the_user_s_own_unasked() {
        let (templates, mut imported) = setup("import-version");
        let dir =
            std::env::temp_dir().join(format!("artwork-import-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The user's own T16, a version of the repository's.
        let mut mine = templates.iter().find(|t| t.name == "T16").unwrap().clone();
        mine.id = "Cosmox - mine".into();
        mine.origin = template::Origin::User;
        mine.folder = dir.clone();
        let of = |repository: &str| template::archive::ImportedMarker {
            fingerprint: None,
            repository: Some(repository.into()),
            id: Some("cosmox-t16".into()),
        };
        of("https://example.com/templates.json")
            .write(&dir)
            .unwrap();
        imported.id = "cosmox-t16".into();
        imported.read_only = true;
        imported.source = Some(template::repository::Source {
            repository: "https://example.com/templates.json".into(),
            id: "cosmox-t16".into(),
            version: "1.2".into(),
            fingerprint: String::new(),
            verified: false,
        });
        let result = PendingImport::new(imported, std::slice::from_ref(&mine));
        let Err(imported) = result else {
            panic!("asked about the user's own version")
        };
        // One of the same name from another repository is another template: asked.
        of("https://elsewhere.com/templates.json")
            .write(&dir)
            .unwrap();
        let p = pending(std::slice::from_ref(&mine), *imported);
        assert_eq!(p.installed.id, mine.id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_installs_beside_replaces_a_users_or_cancels() {
        let (templates, imported) = setup("import-choice");
        let p = pending(&templates, imported);
        let (installed, imported_version) = p.versions();
        assert_eq!(installed, imported_version);
        // A provided template can't be replaced: still asked.
        let (step, _) = p.choose(ImportChoice {
            replace: true,
            ..Default::default()
        });
        let Step::Ask(mut p) = step else {
            panic!("replaced a provided template")
        };
        p.installed.origin = template::Origin::User;
        let (step, _) = p.choose(ImportChoice {
            replace: true,
            ..Default::default()
        });
        let Step::Install(imported, Some(replaced)) = step else {
            panic!("not replaced")
        };
        assert_eq!(replaced.id, "cosmox - T16");
        let p = pending(&templates, imported);
        let (step, _) = p.choose(ImportChoice {
            cancel: true,
            ..Default::default()
        });
        assert!(matches!(step, Step::Canceled));
    }

    #[test]
    fn a_users_copy_from_a_repository_is_replaced_only_as_installed() {
        let (_, mut imported) = setup("import-edited");
        imported.downloaded = true;
        let dir =
            std::env::temp_dir().join(format!("artwork-import-edited-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder = template::archive::install(&imported, &dir, None, &[]).unwrap();
        let installed = || {
            let mut t = template::read_entry(&folder).unwrap();
            t.origin = template::Origin::User;
            vec![t]
        };
        // As installed: an update may replace it.
        let p = pending(&installed(), imported);
        assert!(!p.edited && p.can_replace());
        // Edited since: kept, and told why.
        let config = folder.join(template::CONFIG_FILE);
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
        json["description"] = "My own".into();
        std::fs::write(&config, json.to_string()).unwrap();
        let p = pending(&installed(), p.imported);
        assert!(p.edited && !p.can_replace());
        assert!(p.text().contains(&installed()[0].full_name()));
        let (step, _) = p.choose(ImportChoice {
            replace: true,
            ..Default::default()
        });
        let Step::Ask(p) = step else {
            panic!("replaced an edited template")
        };
        // A zip picked by hand may replace it: the user's own choice, as before.
        let mut imported = p.imported;
        imported.downloaded = false;
        let p = pending(&installed(), imported);
        assert!(p.can_replace());
        // Without the file saying how it was installed: one of the user's own.
        std::fs::remove_file(folder.join(template::archive::IMPORTED_FILE)).unwrap();
        let mut imported = p.imported;
        imported.downloaded = true;
        assert!(!pending(&installed(), imported).can_replace());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_template_kept_beside_is_named_as_a_copy() {
        let (mut templates, imported) = setup("import-copy");
        // "Copy of T16" is taken already: the next number.
        let mut taken = templates[0].clone();
        (taken.name, taken.vendor) = ("Copy of T16".into(), Some("Cosmox".into()));
        templates.push(taken);
        let p = pending(&templates, imported);
        assert!(p.same_files);
        let (step, error) = p.choose(ImportChoice {
            keep_both: true,
            ..Default::default()
        });
        assert!(error.is_none());
        let Step::Install(imported, None) = step else {
            panic!("not kept beside")
        };
        assert_eq!(imported.name, "Copy (2) of T16");
        assert_eq!(imported.id, "Cosmox - Copy (2) of T16");
        let (_, json) = (imported.files.0.iter())
            .find(|(n, _)| n == template::CONFIG_FILE)
            .unwrap();
        let config: template::TemplateConfig = serde_json::from_slice(json).unwrap();
        assert_eq!(config.name.as_deref(), Some("Copy (2) of T16"));
        assert_eq!(config.vendor.as_deref(), Some("Cosmox"));
        // Other files than the installed template's.
        let mut imported = imported;
        imported.id = "cosmox - T16".into();
        assert!(!pending(&templates, imported).same_files);
    }

    #[test]
    fn comparing_shows_the_installed_template_left_and_the_imported_right() {
        let (templates, imported) = setup("import-compare");
        let doc = Document::default();
        let p = pending(&templates, imported);
        assert!(p.compare(&doc).is_none());
        let (step, error) = p.choose(ImportChoice {
            compare: true,
            ..Default::default()
        });
        assert!(error.is_none());
        let Step::Ask(p) = step else {
            panic!("not comparing")
        };
        let compare = p.compare(&doc).unwrap();
        assert!(!compare.on_left);
        let (own, _) = compare.own.unwrap();
        assert_eq!(own.len(), compare.elements.len());
        assert!(compare.labels[0].contains(&p.versions().0));
        // A template that can't be loaded any more: told, still asked.
        let mut p = p;
        p.comparing = None;
        p.installed.folder = std::env::temp_dir().join("artwork-import-gone");
        p.installed
            .sources
            .iter_mut()
            .for_each(|s| s.path = p.installed.folder.join("x.svg"));
        let (step, error) = p.choose(ImportChoice {
            compare: true,
            ..Default::default()
        });
        assert!(error.is_some());
        assert!(matches!(step, Step::Ask(_)));
    }

    #[test]
    fn templates_are_exported_where_the_dialog_says() {
        let (templates, _) = setup("export-request");
        let t16 = &templates.iter().find(|t| t.id == "cosmox - T16").unwrap();
        let import = archive_request(None);
        assert!(matches!(import.purpose, Purpose::ImportTemplate) && !import.save);
        let export_to = archive_request(Some(t16));
        assert!(matches!(export_to.purpose, Purpose::ExportTemplate) && export_to.save);
        assert_eq!(export_to.default_name, "cosmox - T16.zip");
        let dir = std::env::temp_dir().join(format!("artwork-export-text-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let done = export(t16, &dir.join(&export_to.default_name));
        let refused = export(t16, &dir.join("missing").join("t16.zip"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(done.unwrap().contains("Cosmox - T16"));
        assert!(refused.is_err());
    }

    #[test]
    fn an_import_is_installed_into_the_users_templates() {
        let (templates, imported) = setup("import-install");
        assert!(install(None, &templates, &imported, None).is_err());
        let dir = std::env::temp_dir().join(format!("artwork-import-into-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = install(Some(&dir), &templates, &imported, None);
        let installed = dir
            .join("cosmox - T16 (2)")
            .join(template::CONFIG_FILE)
            .is_file();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.unwrap().contains(&imported.full_name()));
        assert!(installed);
    }

    #[test]
    fn the_popup_and_the_bar_offer_replace_only_when_it_can_be() {
        let ctx = egui::Context::default();
        for can_replace in [true, false] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let popup = import_exists_body(ui, "Cosmox - T16", "1.0", "1.1", can_replace);
                let mut read_only = true;
                let mode = import_mode_body(ui, "Cosmox - T16", "1.1", false, &mut read_only);
                assert_eq!(mode, (false, false));
                let bar = import_compare_bar_body(ui, "Cosmox - T16", can_replace);
                assert_eq!(popup, ImportChoice::default());
                assert_eq!(bar, ImportChoice::default());
            });
            out.textures_delta.clear();
            let replace = tr!("REPLACE_TEMPLATE");
            let shown = out
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == replace))
                .count();
            // In the popup and in the bar, or in neither.
            assert_eq!(shown, if can_replace { 2 } else { 0 });
        }
    }

    #[test]
    fn saving_before_an_export_is_asked_with_save_and_export() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert_eq!(save_before_export_body(ui, "T16"), (false, false));
        });
        out.textures_delta.clear();
        let texts: Vec<String> = (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == tr!("SAVE_AND_EXPORT")));
        assert!(texts.iter().any(|t| t.contains("T16")));
    }

    #[test]
    fn an_editable_copy_is_checked_under_its_imported_name() {
        let (templates, mut imported) = setup("import-editable-match");
        imported
            .rename(&imported_name(&imported.name.clone()))
            .unwrap();
        // "T16 - imported" isn't the T16 installed.
        let Err(imported) = PendingImport::new(imported, &templates) else {
            panic!("matched the T16")
        };
        // Once installed, the same import has its very same files.
        let dir = std::env::temp_dir().join(format!("artwork-import-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        template::archive::install(&imported, &dir, None, &[]).unwrap();
        let installed = template::scan(&dir);
        let again = PendingImport::new(*imported, &installed).map(|p| p.same_files);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(again, Ok(true)));
    }

    #[test]
    fn an_editable_copy_is_named_as_imported_once() {
        let named = imported_name("T16");
        assert_eq!(named, tr!("TEMPLATE_IMPORTED_NAME", name = "T16"));
        assert_ne!(named, "T16");
        assert_eq!(imported_name(&named), named);
        // Renamed, a template from a repository loses its source.
        let (_, mut imported) = setup("import-editable-name");
        imported.source = Some(crate::template::repository::Source {
            repository: "https://example.com/templates.json".into(),
            id: "cosmox-t16".into(),
            version: "1.0".into(),
            fingerprint: String::new(),
            verified: false,
        });
        imported.rename(&imported_name("T16")).unwrap();
        assert_eq!(imported.name, named);
        assert_eq!(imported.id, format!("Cosmox - {named}"));
        assert!(imported.source.is_none());
    }

    #[test]
    fn an_editable_copy_of_a_users_template_keeps_its_name_to_replace_it() {
        let (mut templates, imported) = setup("import-own");
        // Only the T16 provided: renamed, not to be taken for it.
        let (_, mut copy) = setup("import-own-copy");
        make_editable_copy(&mut copy, &templates).unwrap();
        assert_eq!(copy.name, imported_name("T16"));
        // One of the user's of that name, in another folder than the provided one of the
        // same folder name.
        let mut mine = (templates.iter())
            .find(|t| t.id == "cosmox - T16")
            .unwrap()
            .clone();
        (mine.id, mine.origin) = ("my T16".into(), template::Origin::User);
        templates.push(mine);
        // Downloaded from a repository: renamed all the same, never offered in place of
        // the user's own work, and without its source.
        let (_, mut downloaded) = setup("import-own-downloaded");
        downloaded.source = Some(crate::template::repository::Source {
            repository: "https://example.com/templates.json".into(),
            id: "cosmox-t16".into(),
            version: "1.0".into(),
            fingerprint: String::new(),
            verified: false,
        });
        make_editable_copy(&mut downloaded, &templates).unwrap();
        assert_eq!(downloaded.name, imported_name("T16"));
        assert!(downloaded.source.is_none());
        assert_eq!(
            downloaded.copied_from,
            Some((
                "https://example.com/templates.json".to_owned(),
                "cosmox-t16".to_owned()
            ))
        );
        // A zip picked by hand: kept as it is, it is offered to replace the user's.
        let mut imported = imported;
        make_editable_copy(&mut imported, &templates).unwrap();
        assert_eq!(imported.name, "T16");
        let p = pending(&templates, imported);
        assert_eq!(p.installed.id, "my T16");
        assert!(p.can_replace());
    }

    #[test]
    fn only_a_template_installed_the_same_way_can_be_replaced() {
        let (templates, imported) = setup("import-mode");
        let mut p = pending(&templates, imported);
        for (installed, read_only, can) in [
            (template::Origin::User, false, true),
            (template::Origin::User, true, false),
            (template::Origin::Installed, true, true),
            (template::Origin::Installed, false, false),
            (template::Origin::Provided, true, false),
            (template::Origin::Provided, false, false),
        ] {
            p.installed.origin = installed;
            p.imported.read_only = read_only;
            assert_eq!(p.can_replace(), can, "{installed:?} read-only {read_only}");
            assert!(p.text().contains(&p.installed.full_name()));
        }
        // Read-only, it is told so once installed.
        p.imported.read_only = true;
        let dir = std::env::temp_dir().join(format!("artwork-import-ro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = install(Some(&dir), &[], &p.imported, None);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            text.unwrap(),
            tr!(
                "TEMPLATE_IMPORTED_READ_ONLY_TEXT",
                name = p.imported.full_name()
            )
        );
    }
}
