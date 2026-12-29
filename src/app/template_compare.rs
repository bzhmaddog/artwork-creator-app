//! Comparing one of the user's templates with a version of the repository it comes from, from
//! the My templates tab of the template manager: both on the canvas, the repository's left of
//! a divider, the user's right of it. It only shows them: nothing is installed or changed.
//! The manager is hidden meanwhile, and shown again once the comparison ends.

use super::template_import::{files_match, shown_version};
use super::*;
use crate::template::archive::Imported;

/// The two templates compared on the canvas.
pub(super) struct TemplateCompare {
    /// The repository's version.
    theirs: Template,
    /// The user's.
    yours: Template,
    /// What each side shows: left, then right.
    labels: [String; 2],
}

impl TemplateCompare {
    /// Both on the page of `doc`, all their holes shown: those the project turned off are its
    /// own template's.
    pub(super) fn on_canvas(&self, doc: &Document) -> canvas::Compare {
        let all = crate::document::holes_off::HolesOff::default();
        canvas::Compare {
            elements: render::placed_without(doc, &self.theirs, &all),
            colors: canvas::element_colors(&self.theirs),
            labels: self.labels.clone(),
            on_left: true,
            own: Some((
                render::placed_without(doc, &self.yours, &all),
                canvas::element_colors(&self.yours),
            )),
        }
    }
}

impl ArtworkApp {
    /// Compares the user's template `id` with `imported`, the repository's version, on the
    /// canvas; a toast instead when their files are the very same.
    pub(super) fn compare_with_repository(&mut self, id: &str, imported: Imported) {
        // Gone since it was listed (removed in another program): listed again.
        let Some(entry) = self.installed(id) else {
            self.rescan_templates();
            return;
        };
        let theirs = shown_version(imported.version.as_ref());
        let yours = shown_version(entry.version.as_ref());
        if files_match(entry, &imported) {
            let text = tr!(
                "TEMPLATES_IDENTICAL_TEXT",
                name = entry.full_name(),
                version = theirs
            );
            let title = tr!("TEMPLATES_IDENTICAL_TITLE");
            (self.toasts).push(Toast::new(
                "templates_identical",
                Intent::Info,
                title,
                &text,
            ));
            return;
        }
        match template::load(entry) {
            Ok(template) => {
                self.template_compare = Some(TemplateCompare {
                    theirs: imported.template,
                    yours: template,
                    labels: [
                        tr!("COMPARE_REPOSITORY_LABEL", version = theirs),
                        tr!("COMPARE_YOURS_LABEL", version = yours),
                    ],
                });
            }
            Err(e) => self.messages.push(e),
        }
    }

    /// While one of the user's templates is compared with the repository's: the bar at the
    /// bottom of the canvas to go back to the template manager; Esc does too. After an import
    /// that came meanwhile.
    pub(super) fn template_compare_bar(&mut self, ctx: &egui::Context, typing: bool) {
        if self.template_compare.is_none()
            || self.pending_import.is_some()
            || !self.messages.is_empty()
        {
            return;
        }
        let hint = tr!("END_REPOSITORY_COMPARE_HINT");
        if super::template_edit::end_compare_bar(ctx, self.canvas.rect, hint, typing) {
            self.template_compare = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::template_manager::Manager;

    /// The T16, one of the user's templates, and the app on its start screen with the
    /// template manager open.
    fn scene() -> (ArtworkApp, TemplateEntry) {
        let startup = Startup {
            no_project: true,
            ..Default::default()
        };
        let mut app = ArtworkApp::with(None, startup);
        let mut mine = crate::template::tests::t16();
        mine.origin = template::Origin::User;
        app.templates = vec![mine.clone()];
        app.template_manager = Some(Manager::for_tests(&app.templates));
        (app, mine)
    }

    /// The repository's version of `entry`: other files when `changed`.
    fn repository_version(entry: &TemplateEntry, changed: bool) -> Imported {
        let dir = crate::files::scratch::dir().unwrap();
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let zip = dir.join(format!("template-compare-{n}.zip"));
        template::archive::export(entry, &zip).unwrap();
        let mut imported = template::archive::import(&zip).unwrap();
        if changed {
            imported.rename("Other").unwrap();
            imported.version = Some("0.9".into());
        }
        imported
    }

    fn window(app: &mut ArtworkApp, ctx: &egui::Context) {
        let mut frame = eframe::Frame::_new_kittest();
        egui::Area::new(egui::Id::unique("window"))
            .fixed_pos(egui::Pos2::ZERO)
            .order(egui::Order::Background)
            .show(ctx, |ui| {
                ui.set_min_size(egui::vec2(1200.0, 900.0));
                eframe::App::ui(app, ui, &mut frame);
            });
    }

    #[test]
    fn a_comparison_hides_the_manager_until_it_ends_and_changes_nothing() {
        let ctx = egui::Context::default();
        let (mut app, mine) = scene();
        app.compare_with_repository(&mine.id, repository_version(&mine, true));
        assert!(!app.shows_start_screen());
        let compare = app.template_compare.as_ref().unwrap().on_canvas(&app.doc);
        assert!(compare.on_left && compare.own.is_some());
        assert!(compare.labels[0].contains("0.9"), "{:?}", compare.labels);
        let has = |app: &mut ArtworkApp, text: &str| {
            let texts = testing::settle(&ctx, |ctx| window(app, ctx));
            texts.iter().any(|(t, _)| t == text)
        };
        assert!(has(&mut app, tr!("END_COMPARE")));
        assert!(!has(&mut app, tr!("TEMPLATES_TITLE")));
        testing::click(&ctx, tr!("END_COMPARE"), |ctx| window(&mut app, ctx));
        assert!(app.template_compare.is_none() && app.shows_start_screen());
        assert!(has(&mut app, tr!("TEMPLATES_TITLE")));
        assert!(app.templates.len() == 1 && !app.dirty);
    }

    #[test]
    fn the_same_files_are_told_and_a_closed_manager_ends_the_comparison() {
        let (mut app, mine) = scene();
        app.compare_with_repository(&mine.id, repository_version(&mine, false));
        assert!(app.template_compare.is_none() && app.messages.is_empty());
        app.compare_with_repository(&mine.id, repository_version(&mine, true));
        assert!(app.template_compare.is_some());
        app.close_template_manager();
        assert!(app.template_compare.is_none());
        // Gone meanwhile: nothing to compare.
        app.templates.clear();
        app.compare_with_repository(&mine.id, repository_version(&mine, true));
        assert!(app.template_compare.is_none());
    }

    /// Nothing changes the project, of one layer, shown by `app`'s window.
    fn assert_locked(app: &mut ArtworkApp, ctx: &egui::Context) {
        use crate::ui::shortcuts::Command;
        testing::settle(ctx, |ctx| window(app, ctx));
        assert!(app.project_locked() && app.canvas.view_only);
        let mut enabled = true;
        testing::frame(ctx, Vec::new(), |ctx| {
            egui::Area::new(egui::Id::unique("panel")).show(ctx, |ui| {
                crate::ui::panels::Contents::contents(app, ui, PanelId::Page);
                enabled = ui.is_enabled();
            });
        });
        assert!(!enabled, "the panels");
        for command in [
            Command::AddShape,
            Command::Delete,
            Command::Undo,
            Command::CloseProject,
            Command::EditTemplate,
        ] {
            app.run_command(ctx, command);
        }
        testing::frame(ctx, vec![egui::Event::Paste("text".into())], |ctx| {
            app.shortcuts(ctx)
        });
        app.add_dropped(ctx, vec!["picture.png".into()]);
        assert!(app.messages.is_empty(), "{:?}", app.messages);
        assert!(app.doc.layers.len() == 1 && !app.no_project && app.editing.is_none());
        assert!(app.confirm_leave.is_none() && app.template_dialog.is_none());
        // The view still moves.
        let zoom = app.canvas.camera.zoom;
        app.run_command(ctx, Command::ZoomIn);
        assert!(app.canvas.camera.zoom > zoom);
    }

    /// An app with a project of one layer using the T16, the user's.
    fn project(ctx: &egui::Context) -> (ArtworkApp, TemplateEntry) {
        let mut app = ArtworkApp::for_tests();
        let mut mine = crate::template::tests::t16();
        mine.origin = template::Origin::User;
        app.templates = vec![mine.clone()];
        app.take_template(Some(mine.id.clone()));
        app.add_shape(ctx, ShapeKind::Ellipse);
        app.history.reset(&app.doc);
        assert!(!app.project_locked());
        (app, mine)
    }

    #[test]
    fn the_project_cannot_be_changed_while_templates_are_managed_and_compared() {
        let ctx = egui::Context::default();
        let (mut app, mine) = project(&ctx);
        app.template_manager = Some(Manager::for_tests(&app.templates));
        app.compare_with_repository(&mine.id, repository_version(&mine, true));
        assert!(app.template_compare.is_some());
        assert_locked(&mut app, &ctx);
        app.close_template_manager();
        testing::settle(&ctx, |ctx| window(&mut app, ctx));
        assert!(!app.project_locked() && !app.canvas.view_only);
    }

    #[test]
    fn the_project_cannot_be_changed_while_its_new_version_is_compared() {
        let ctx = egui::Context::default();
        let (mut app, _) = project(&ctx);
        // The installed template isn't the project's any more.
        let copy = app.doc.template_copy.as_mut().unwrap();
        copy.fingerprint = "other".into();
        copy.taken_fingerprint = Some("other".into());
        app.compare_installed_template();
        assert!(app.comparing.is_some());
        assert_locked(&mut app, &ctx);
        // Esc: back to the popup, to decide later there.
        testing::escape(&ctx, |ctx| window(&mut app, ctx));
        assert!(app.comparing.is_none() && !app.project_locked());
        let texts = testing::settle(&ctx, |ctx| window(&mut app, ctx));
        let keep = tr!("KEEP_PROJECT_TEMPLATE");
        assert!(texts.iter().any(|(t, _)| t == keep), "{texts:?}");
    }

    #[test]
    fn the_project_cannot_be_changed_while_an_import_is_compared() {
        let ctx = egui::Context::default();
        let (mut app, mine) = project(&ctx);
        let dir = crate::files::scratch::dir().unwrap();
        let zip = dir.join("template-compare-import.zip");
        let folder = dir.join("template-compare-import").join(&mine.id);
        template::TemplateFiles::read(&mine)
            .unwrap()
            .write_into(&folder)
            .unwrap();
        let json = folder.join("template.json");
        let mut config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
        config["version"] = "99.0".into();
        std::fs::write(&json, config.to_string()).unwrap();
        template::archive::export(&template::read_entry(&folder).unwrap(), &zip).unwrap();
        app.add_dropped(&ctx, vec![zip]);
        testing::settle(&ctx, |ctx| window(&mut app, ctx));
        assert!(
            app.pending_import
                .as_ref()
                .is_some_and(|p| p.is_comparing())
        );
        assert_locked(&mut app, &ctx);
    }

    /// Draws the window while comparing, to look at it:
    /// `TEMPLATE_COMPARE=out.png cargo test template_compare_image -- --ignored`.
    #[test]
    #[ignore]
    fn template_compare_image() {
        let Ok(path) = std::env::var("TEMPLATE_COMPARE") else {
            return;
        };
        // One for each theme, which has its own textures.
        let new = || {
            let (mut app, mine) = scene();
            app.compare_with_repository(&mine.id, repository_version(&mine, true));
            app
        };
        let app = std::cell::RefCell::new(new());
        let last: std::cell::RefCell<Option<egui::Context>> = Default::default();
        crate::ui::preview::render(&path, egui::vec2(1000.0, 700.0), |ui| {
            if last.borrow().as_ref() != Some(ui.ctx()) {
                *app.borrow_mut() = new();
                *last.borrow_mut() = Some(ui.ctx().clone());
            }
            let mut frame = eframe::Frame::_new_kittest();
            eframe::App::ui(&mut *app.borrow_mut(), ui, &mut frame);
        });
    }
}
