//! The start screen: no project is open until one is created or opened. The app then keeps an
//! empty document, which nothing shows or changes; the template editor works meanwhile, and
//! comes back to this screen.

use super::*;
use crate::ui::tokens::{BLOCK_GAP, BUTTONS_GAP};
use crate::ui::tour::{self, Anchor};

impl ArtworkApp {
    /// Whether no project is open, nor a template edited: what needs one is off.
    pub(super) fn on_start_screen(&self) -> bool {
        self.no_project && self.editing.is_none()
    }

    /// Whether the start screen shows in place of the canvas: not while the canvas compares
    /// a template imported with the installed one, or one with the repository's.
    pub(super) fn shows_start_screen(&self) -> bool {
        self.on_start_screen()
            && self.template_compare.is_none()
            && !(self.pending_import.as_ref()).is_some_and(|p| p.is_comparing())
    }

    /// The command does something while no project is open.
    pub(super) fn works_without_project(command: Command) -> bool {
        matches!(
            command,
            Command::NewProject
                | Command::OpenProject
                | Command::Quit
                | Command::KeyboardShortcuts
                | Command::Preferences
                | Command::NewTemplate
                | Command::ImportTemplate
                | Command::ManageTemplates
                | Command::ManagePlugins
                | Command::PictureLibrary
                | Command::About
                | Command::Tour
        )
    }

    /// The start screen, in the middle of `ui`: the app's name, and the two ways to start.
    pub(super) fn start_screen(&mut self, ui: &mut egui::Ui) {
        let keys = self.shortcuts.texts(ui.ctx());
        let mut clicked = None;
        // As high as its title and buttons, to be centered.
        let height = 140.0;
        ui.vertical_centered(|ui| {
            ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
            ui.label(egui::RichText::new("Artwork Creator").size(28.0).strong());
            ui.add_space(BUTTONS_GAP);
            ui.spacing_mut().item_spacing.y = BLOCK_GAP;
            ui.spacing_mut().button_padding = egui::vec2(16.0, 8.0);
            let size = egui::vec2(260.0, 0.0);
            let visuals = ui.visuals().selection;
            // The main one in the accent color, as in the bars on the canvas.
            let project = egui::RichText::new(tr!("CREATE_NEW_PROJECT"))
                .size(16.0)
                .color(visuals.stroke.color);
            let project = egui::Button::new(project).fill(visuals.bg_fill);
            let template = egui::RichText::new(tr!("CREATE_NEW_TEMPLATE")).size(16.0);
            for (button, command, hint) in [
                (project, Command::NewProject, tr!("CREATE_NEW_PROJECT_HINT")),
                (
                    egui::Button::new(template),
                    Command::NewTemplate,
                    tr!("NEW_TEMPLATE_HINT"),
                ),
            ] {
                let tip = crate::ui::shortcuts::with_key(hint, keys.get(&command));
                let button = ui.add(button.min_size(size)).on_hover_text(tip);
                if command == Command::NewProject {
                    tour::mark(ui.ctx(), Anchor::CreateProject, button.rect);
                }
                if button.clicked() {
                    clicked = Some(command);
                }
            }
        });
        if let Some(command) = clicked {
            self.run_command(ui.ctx(), command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app as it starts.
    fn started() -> ArtworkApp {
        let startup = Startup {
            no_project: true,
            ..Default::default()
        };
        ArtworkApp::with(None, startup)
    }

    /// The whole app's window.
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

    fn texts(app: &mut ArtworkApp, ctx: &egui::Context) -> Vec<String> {
        (testing::settle(ctx, |ctx| window(app, ctx)).into_iter())
            .map(|(t, _)| t)
            .collect()
    }

    fn t16() -> TemplateCopy {
        TemplateCopy::of(&crate::template::tests::t16()).unwrap()
    }

    #[test]
    fn the_app_starts_without_a_project_and_shows_its_panels_once_one_is_created() {
        let ctx = egui::Context::default();
        let mut app = started();
        let shown = texts(&mut app, &ctx);
        let has = |shown: &[String], text: &str| shown.iter().any(|t| t == text);
        assert!(has(&shown, tr!("CREATE_NEW_PROJECT")), "{shown:?}");
        assert!(has(&shown, tr!("CREATE_NEW_TEMPLATE")));
        assert!(!has(&shown, PanelId::Layers.title()), "{shown:?}");
        assert!(!app.dirty);
        assert_eq!(app.title, "Artwork Creator");
        // Canceled, choosing the template comes back to it.
        testing::click(&ctx, tr!("CREATE_NEW_PROJECT"), |ctx| window(&mut app, ctx));
        assert_eq!(app.choosing_for(), Some(ChoiceFor::NewProject));
        app.close_template_manager();
        assert!(app.on_start_screen());
        app.new_project();
        app.use_chosen_template("cosmox-t16".into(), Ok(t16()));
        assert!(!app.on_start_screen());
        let shown = texts(&mut app, &ctx);
        assert!(!has(&shown, tr!("CREATE_NEW_PROJECT")), "{shown:?}");
        assert!(has(&shown, PanelId::Layers.title()), "{shown:?}");
    }

    #[test]
    fn what_needs_a_project_does_nothing_without_one() {
        let ctx = egui::Context::default();
        let mut app = started();
        for command in [
            Command::AddShape,
            Command::AddText,
            Command::Save,
            Command::SaveAs,
            Command::CloseProject,
            Command::Export,
            Command::Print,
        ] {
            app.run_command(&ctx, command);
        }
        assert!(app.doc.layers.is_empty() && !app.export_open && !app.print_open);
        assert!(!app.browser.is_open());
        app.add_dropped(&ctx, vec!["picture.png".into()]);
        assert!(app.messages.is_empty() && app.toasts.is_up("no_project"));
        // Pasted text would add a layer.
        let paste = vec![egui::Event::Paste("text".into())];
        testing::frame(&ctx, paste, |ctx| app.shortcuts(ctx));
        assert!(app.doc.layers.is_empty());
        // These work.
        app.run_command(&ctx, Command::Preferences);
        app.run_command(&ctx, Command::ManageTemplates);
        assert!(app.preferences.is_some() && app.template_manager.is_some());
    }

    #[test]
    fn closing_the_project_comes_back_to_it() {
        let ctx = egui::Context::default();
        let mut app = started();
        app.start_project("cosmox-t16".into(), t16());
        texts(&mut app, &ctx);
        // Saved: closed at once, the tour about it too.
        app.project_path = Some("mine.artwork".into());
        app.take_tour(crate::ui::tour::Running::new(
            crate::ui::tour::Tour::Artwork,
        ));
        app.run_command(&ctx, Command::CloseProject);
        assert!(app.on_start_screen() && app.tour.is_none());
        assert!(app.project_path.is_none() && app.doc.template.is_none());
        let shown = texts(&mut app, &ctx);
        assert!(shown.iter().any(|t| t == tr!("CREATE_NEW_PROJECT")));
        assert_eq!(app.title, "Artwork Creator");
        assert!(!app.dirty && app.template.is_none() && !app.history.can_undo());

        // Changed: asked first; canceled, it stays.
        app.start_project("cosmox-t16".into(), t16());
        app.add_shape(&ctx, ShapeKind::Ellipse);
        texts(&mut app, &ctx);
        app.run_command(&ctx, Command::CloseProject);
        assert_eq!(app.confirm_leave, Some(Leave::CloseProject));
        testing::click(&ctx, tr!("CANCEL"), |ctx| window(&mut app, ctx));
        assert!(!app.on_start_screen() && app.doc.layers.len() == 1);
        app.run_command(&ctx, Command::CloseProject);
        testing::click(&ctx, tr!("CLOSE_WITHOUT_SAVING"), |ctx| {
            window(&mut app, ctx)
        });
        assert!(app.on_start_screen() && app.doc.layers.is_empty());
        assert!(!app.closing, "the app stays open");
        // Not from the template editor.
        app.start_project("cosmox-t16".into(), t16());
        app.new_template();
        app.run_command(&ctx, Command::CloseProject);
        assert!(!app.no_project && app.confirm_leave.is_none());
    }

    #[test]
    fn the_template_editor_works_from_it_and_comes_back_to_it() {
        let ctx = egui::Context::default();
        let mut app = started();
        testing::click(&ctx, tr!("CREATE_NEW_TEMPLATE"), |ctx| {
            window(&mut app, ctx)
        });
        assert!(app.editing.is_some() && !app.on_start_screen());
        let shown = texts(&mut app, &ctx);
        let close = tr!("CLOSE_TEMPLATE_TO_START");
        assert!(shown.iter().any(|t| t == close), "{shown:?}");
        app.end_template_editing_now();
        let shown = texts(&mut app, &ctx);
        assert!(app.on_start_screen() && !app.dirty);
        assert!(shown.iter().any(|t| t == tr!("CREATE_NEW_PROJECT")));
    }

    #[test]
    fn a_project_opened_skips_it_but_one_that_cant_be_opened_doesnt() {
        let ctx = egui::Context::default();
        let dir = std::env::temp_dir().join(format!("artwork-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = started();
        app.open_project_now(&ctx, dir.join("missing.artwork"));
        assert!(app.on_start_screen() && !app.messages.is_empty());
        let doc = Document {
            template: Some("cosmox-t16".into()),
            template_copy: Some(t16()),
            ..Default::default()
        };
        let path = dir.join("p.artwork");
        crate::files::project::save(&doc, &ExportSettings::default(), &path).unwrap();
        app.open_project_now(&ctx, path);
        assert!(!app.on_start_screen());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_artwork_tour_starts_from_its_button() {
        let ctx = egui::Context::default();
        let mut app = started();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
        app.templates_dir = Some(dir);
        app.rescan_templates();
        app.run_command(&ctx, Command::Tour);
        testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| window(&mut app, ctx));
        // The button, not the Project menu.
        assert_eq!(app.tour_menu_entry(&ctx), None);
        let shown = texts(&mut app, &ctx);
        let text = tr!("TOUR_CREATE_PROJECT");
        assert!(shown.iter().any(|t| t == text), "{shown:?}");
        // Skipped, it creates the project.
        testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| window(&mut app, ctx));
        assert!(!app.on_start_screen());
        assert_eq!(app.doc.template.as_deref(), Some(tour::TEMPLATE_ID));
        texts(&mut app, &ctx);
        assert_eq!(app.tour_goal(), Some(tour::Goal::Variable));
    }

    #[test]
    fn the_artwork_tour_ends_when_its_template_is_missing() {
        let ctx = egui::Context::default();
        let mut app = started();
        app.run_command(&ctx, Command::Tour);
        testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| window(&mut app, ctx));
        testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| window(&mut app, ctx));
        assert!(app.on_start_screen() && app.tour.is_none());
    }

    /// Draws the start screen, to look at it:
    /// `START_SCREEN=out.png cargo test start_screen_image -- --ignored`.
    #[test]
    #[ignore]
    fn start_screen_image() {
        let Ok(path) = std::env::var("START_SCREEN") else {
            return;
        };
        let app = std::cell::RefCell::new(started());
        crate::ui::preview::render(&path, egui::vec2(900.0, 600.0), |ui| {
            let mut frame = eframe::Frame::_new_kittest();
            eframe::App::ui(&mut *app.borrow_mut(), ui, &mut frame);
        });
    }
}
