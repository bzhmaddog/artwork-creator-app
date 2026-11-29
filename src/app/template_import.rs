//! Importing and exporting templates as zip files (see `template::archive`). An import
//! of a template already installed, by folder or by name, asks first whether it goes
//! beside it or, for one of the user's, replaces it, and can compare them on the canvas.

use super::*;
use crate::template::archive::Imported;

/// A checked import of a template already installed, waiting for the user's choice.
pub(super) struct PendingImport {
    imported: Imported,
    /// The installed template of the same folder or name.
    installed: TemplateEntry,
    /// While comparing them on the canvas: the installed one, loaded.
    comparing: Option<Template>,
    /// The name it takes when kept beside the installed one ("Copy of T16").
    copy_name: String,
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
    pub(super) fn new(
        imported: Imported,
        templates: &[TemplateEntry],
    ) -> Result<Self, Box<Imported>> {
        let key = |v: Option<&str>| v.map(|v| v.trim().to_lowercase());
        let installed = || {
            templates
                .iter()
                .filter(|t| t.origin != template::Origin::Project)
        };
        let same = installed()
            .find(|t| t.id.eq_ignore_ascii_case(&imported.id))
            .or_else(|| {
                installed().find(|t| {
                    key(t.vendor.as_deref()) == key(imported.vendor.as_deref())
                        && t.name.trim().eq_ignore_ascii_case(imported.name.trim())
                })
            });
        match same {
            Some(t) => Ok(Self {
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

    /// The installed template has the very same files: there is nothing to import.
    fn same_files(&self) -> bool {
        template::archive::files(&self.installed)
            .is_ok_and(|f| f.fingerprint() == self.imported.files.fingerprint())
    }

    /// Only one of the user's templates can be replaced: a provided one stays.
    fn can_replace(&self) -> bool {
        self.installed.origin == template::Origin::User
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
        Some(canvas::Compare {
            elements: render::placed_elements(doc, imported),
            colors: canvas::element_colors(imported),
            labels: [
                tr!("COMPARE_INSTALLED_LABEL", version = installed_version),
                tr!("COMPARE_IMPORTED_LABEL", version = imported_version),
            ],
            on_left: false,
            own: Some((
                render::placed_elements(doc, installed),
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
    Ok(tr!("TEMPLATE_IMPORTED_TEXT", name = imported.full_name()))
}

/// The popup about an import of a template already installed: both versions, Compare at
/// the left edge, then Keep both, Cancel and Replace at the right.
pub(super) fn import_exists_body(
    ui: &mut egui::Ui,
    name: &str,
    installed: &str,
    imported: &str,
    can_replace: bool,
) -> ImportChoice {
    let mut choice = ImportChoice::default();
    ui.set_width(420.0);
    ui.strong(tr!("TEMPLATE_ALREADY_INSTALLED_TITLE"));
    ui.add_space(4.0);
    ui.label(if can_replace {
        tr!("TEMPLATE_ALREADY_INSTALLED_TEXT", name = name)
    } else {
        tr!("TEMPLATE_ALREADY_PROVIDED_TEXT", name = name)
    });
    ui.add_space(4.0);
    egui::Grid::new("import_versions").show(ui, |ui| {
        ui.label(tr!("TEMPLATE_INSTALLED_VERSION"));
        ui.strong(installed);
        ui.end_row();
        ui.label(tr!("TEMPLATE_IMPORTED_VERSION"));
        ui.strong(imported);
        ui.end_row();
    });
    ui.add_space(8.0);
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

/// The bar under the canvas while comparing an import with the installed template: the
/// popup's choices as large buttons, Replace (the main one, in the accent color) at the
/// right, in a frame outlined in the accent color.
pub(super) fn import_compare_bar_body(ui: &mut egui::Ui, can_replace: bool) -> ImportChoice {
    let mut choice = ImportChoice::default();
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(10))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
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
        self.import_queue.extend(paths);
        self.next_import();
    }

    /// Tells why a template was not imported, in an error toast.
    fn import_failed(&mut self, e: &str) {
        let title = tr!("TEMPLATE_NOT_IMPORTED_TITLE");
        (self.toasts).push(Toast::new("template_not_imported", Intent::Error, title, e));
    }

    /// Imports the archives waiting, until one waits for the user's choice.
    fn next_import(&mut self) {
        while self.pending_import.is_none() && !self.import_queue.is_empty() {
            let path = self.import_queue.remove(0);
            self.import_template(&path);
        }
    }

    /// Reads and checks the template of the archive at `path` (see
    /// `template::archive::import`). One already installed waits for the user's choice
    /// (`import_modal`); any other is installed into the user's templates.
    fn import_template(&mut self, path: &Path) {
        match template::archive::import(path).map(|i| PendingImport::new(i, &self.templates)) {
            Ok(Ok(pending)) if pending.same_files() => {
                let text = tr!(
                    "TEMPLATE_SAME_FILES_TEXT",
                    name = pending.installed.full_name()
                );
                let title = tr!("TEMPLATE_ALREADY_INSTALLED_TITLE");
                (self.toasts).push(Toast::new("template_same", Intent::Info, title, &text));
            }
            Ok(Ok(pending)) => self.pending_import = Some(pending),
            Ok(Err(imported)) => self.install_import(&imported, None),
            Err(e) => self.import_failed(&e),
        }
    }

    /// Installs `imported` (see `install`), then lists it.
    fn install_import(&mut self, imported: &Imported, replace: Option<&TemplateEntry>) {
        let dir = self.user_templates_dir.clone();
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
        let (can_replace, name) = (pending.can_replace(), pending.installed.full_name());
        let (installed, imported) = pending.versions();
        let response = dialog(ctx, "template_import").show(ctx, |ui| {
            import_exists_body(ui, &name, &installed, &imported, can_replace)
        });
        let mut choice = response.inner;
        choice.cancel |= response.should_close() && choice == ImportChoice::default();
        self.import_choice(choice);
    }

    /// While comparing an import with the installed template: the bar at the bottom of
    /// the canvas with the popup's choices; Esc goes back to the popup.
    pub(super) fn import_compare_bar(&mut self, ctx: &egui::Context) {
        let Some(pending) = self
            .pending_import
            .as_mut()
            .filter(|p| p.comparing.is_some() && self.editing.is_none())
        else {
            return;
        };
        let can_replace = pending.can_replace();
        // Not while typing in a field, which Esc leaves.
        if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            pending.comparing = None;
        }
        let mut choice = ImportChoice::default();
        egui::Area::new(egui::Id::unique("import_compare_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(self.canvas.rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| choice = import_compare_bar_body(ui, can_replace));
        self.import_choice(choice);
    }

    /// Opens the dialog to choose where to export the project's template.
    pub(super) fn ask_export_template(&mut self, ctx: &egui::Context) {
        if let Some(entry) = self.template_to_edit() {
            let request = archive_request(Some(entry));
            self.request_file(ctx, request);
        }
    }

    /// Writes the project's template into the archive `path`.
    pub(super) fn export_template(&mut self, path: &Path) {
        match self.template_to_edit().map(|entry| export(entry, path)) {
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
        let provided = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
        let templates = template::scan(&provided);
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
    fn a_template_kept_beside_is_named_as_a_copy() {
        let (mut templates, imported) = setup("import-copy");
        // "Copy of T16" is taken already: the next number.
        let mut taken = templates[0].clone();
        (taken.name, taken.vendor) = ("Copy of T16".into(), Some("Cosmox".into()));
        templates.push(taken);
        let p = pending(&templates, imported);
        assert!(p.same_files());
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
        assert!(!pending(&templates, imported).same_files());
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
                let bar = import_compare_bar_body(ui, can_replace);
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
}
