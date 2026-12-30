use super::dialogs::DIALOG_MARGIN;
use super::file::{project_save_path, template_archive_path};
use super::project_template::{
    Offer, compare_bar_body, problem_color, problems_tooltip, template_differs_body,
};
use super::template_import::{import_compare_bar_body, import_exists_body};
use super::*;

#[test]
fn the_templates_are_listed_again_when_the_window_gets_the_focus_back() {
    let mut app = ArtworkApp::for_tests();
    app.user_templates_dir = Some(crate::template::tests::fixtures_dir());
    let ctx = egui::Context::default();
    let listed = |app: &ArtworkApp| app.installed("cosmox - T16").is_some();
    // Nothing happens without the focus coming back.
    testing::frame(&ctx, Vec::new(), |ctx| app.rescan_on_focus(ctx));
    assert!(!listed(&app));
    // Not while a template is edited.
    app.start_template_editing(None, None, None, Document::default());
    let focus = vec![egui::Event::WindowFocused(true)];
    testing::frame(&ctx, focus.clone(), |ctx| app.rescan_on_focus(ctx));
    assert!(!listed(&app));
    app.editing = None;
    testing::frame(&ctx, focus, |ctx| app.rescan_on_focus(ctx));
    assert!(listed(&app));
}

#[test]
fn the_template_manager_starts_a_new_template_and_closes() {
    let mut app = ArtworkApp::for_tests();
    app.user_templates_dir = Some(crate::template::tests::fixtures_dir());
    let ctx = egui::Context::default();
    let focus = vec![egui::Event::WindowFocused(true)];
    testing::frame(&ctx, focus, |ctx| app.rescan_on_focus(ctx));
    app.template_manager = Some(crate::ui::template_manager::Manager::for_tests(
        &app.templates,
    ));
    app.doc.template = Some("cosmox - T16".into());
    let new = tr!("NEW_TEMPLATE");
    testing::click(&ctx, new, |ctx| app.templates_window(ctx));
    assert!(app.template_manager.is_none());
    assert!(app.editing.is_some());
    // Its shortcut, shown in the button's tooltip, does the same.
    app.editing = None;
    app.template_manager = Some(crate::ui::template_manager::Manager::for_tests(
        &app.templates,
    ));
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::NewTemplate)
    });
    assert!(app.template_manager.is_none());
    assert!(app.editing.is_some());
}

#[test]
fn dwg_files_are_offered_only_when_a_converter_is_installed() {
    let _settings = (crate::template::dwg::SETTINGS_LOCK.lock()).unwrap_or_else(|e| e.into_inner());
    let filters = with_dwg_if_readable(SHAPES_FILTERS, SHAPES_FILTERS_WITH_DWG);
    let expected = if crate::template::dwg::find().is_some() {
        SHAPES_FILTERS_WITH_DWG
    } else {
        SHAPES_FILTERS
    };
    assert!(std::ptr::eq(filters, expected));
}

#[test]
fn an_image_the_user_picks_is_added_and_one_that_cant_be_read_is_reported() {
    let dir = std::env::temp_dir().join(format!("artwork-add-images-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("picked.png");
    image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 128, 255, 255]))
        .save(&file)
        .unwrap();
    let mut app = ArtworkApp::for_tests();
    let ctx = egui::Context::default();
    app.add_images(&ctx, vec![file.clone(), dir.join("missing.png")]);
    let _ = std::fs::remove_dir_all(&dir);
    let added: Vec<_> = app
        .doc
        .leaves()
        .into_iter()
        .map(|l| l.layer.name.clone())
        .collect();
    assert_eq!(added, ["picked"]);
    let layer = app.doc.leaves()[0].layer;
    assert!(layer.data.is_some() && layer.texture.is_some());
    assert_eq!(app.messages.len(), 1);
    assert!(
        app.messages[0].contains("missing.png"),
        "{:?}",
        app.messages
    );
}

#[test]
fn an_image_is_never_read_from_the_path_a_layer_names() {
    // As a project or a paste may name any file: only the bytes the layer holds count.
    let dir = std::env::temp_dir().join(format!("artwork-named-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("image.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]))
        .save(&file)
        .unwrap();
    let mut layer = Layer::new(1, "Image".to_owned(), file);
    let ctx = egui::Context::default();
    let loaded = ArtworkApp::load_image(&ctx, &mut layer);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(loaded.unwrap_err().contains("image.png"));
    assert!(layer.data.is_none() && layer.texture.is_none());
}

#[test]
fn an_image_layer_is_decoded_into_its_pixmaps_and_texture() {
    let dir = std::env::temp_dir().join(format!("artwork-load-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("image.png");
    image::RgbaImage::from_pixel(40, 10, image::Rgba([0, 128, 255, 255]))
        .save(&file)
        .unwrap();
    let mut layer = Layer::new(1, "Image".to_owned(), file.clone());
    layer.data = Some(Arc::new(std::fs::read(&file).unwrap()));
    layer.broken = true;
    let ctx = egui::Context::default();
    let loaded = ArtworkApp::load_image(&ctx, &mut layer);
    let _ = std::fs::remove_dir_all(&dir);
    loaded.unwrap();
    assert_eq!(layer.size_px, [40, 10]);
    assert!(layer.data.is_some() && layer.pixmap.is_some() && layer.preview.is_some());
    assert_eq!(layer.texture.as_ref().map(|t| t.size()), Some([40, 10]));
    assert!(!layer.broken);
}

#[test]
fn a_reference_is_shown_with_all_its_pixels_and_sharp_zoomed_in() {
    let dir = std::env::temp_dir().join(format!("artwork-load-reference-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("reference.png");
    // Larger than other images' texture.
    image::RgbaImage::from_pixel(5000, 10, image::Rgba([0, 0, 0, 255]))
        .save(&file)
        .unwrap();
    let mut layer = Layer::new(1, "Reference".to_owned(), file.clone());
    layer.data = Some(Arc::new(std::fs::read(&file).unwrap()));
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        max_texture_side: Some(8192),
        ..Default::default()
    };
    ctx.run_ui(input, |_| {}).textures_delta.clear();
    let loaded = ArtworkApp::load_reference(&ctx, &mut layer);
    let _ = std::fs::remove_dir_all(&dir);
    loaded.unwrap();
    let texture = layer.texture.as_ref().unwrap();
    assert_eq!(texture.size(), [5000, 10]);
    let options = ctx.tex_manager().read().meta(texture.id()).unwrap().options;
    assert_eq!(options, add::REFERENCE_TEXTURE);
}

#[test]
fn a_drawing_reference_is_shown_smoothed() {
    // Its pixels are drawn from the file, not the file's: the canvas draws it again sharp.
    let dir = std::env::temp_dir().join(format!("artwork-load-drawing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("reference.svg");
    std::fs::write(
        &file,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm"><rect x="5" y="5" width="20" height="10"/></svg>"#,
    )
    .unwrap();
    let mut layer = crate::template::reference::layer(1, &file).unwrap();
    let ctx = egui::Context::default();
    let loaded = ArtworkApp::load_reference(&ctx, &mut layer);
    let _ = std::fs::remove_dir_all(&dir);
    loaded.unwrap();
    let texture = layer.texture.as_ref().unwrap();
    let options = ctx.tex_manager().read().meta(texture.id()).unwrap().options;
    assert_eq!(options, add::IMAGE_TEXTURE);
}

#[test]
fn a_reference_larger_than_the_gpu_takes_is_shown_smaller_and_smoothed() {
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        max_texture_side: Some(2048),
        ..Default::default()
    };
    ctx.run_ui(input, |_| {}).textures_delta.clear();
    let mut layer = Layer::new(1, "Reference".to_owned(), "reference.png".into());
    layer.size_px = [4096, 20];
    let color = ColorImage::new([4096, 20], vec![Color32::BLACK; 4096 * 20]);
    let texture = add::reference_texture(&ctx, &layer, color);
    assert_eq!(texture.size(), [2048, 10]);
    let options = ctx.tex_manager().read().meta(texture.id()).unwrap().options;
    assert_eq!(options, add::IMAGE_TEXTURE);
}

/// An app with the T16 as its project's template, and its first holes element.
fn app_with_t16() -> (ArtworkApp, crate::template::TemplateElement) {
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan(&crate::template::tests::fixtures_dir());
    app.take_template(Some("cosmox - T16".into()));
    app.use_template_page();
    let t = app.template.as_ref().expect("loaded");
    let holes = |e: &&crate::template::TemplateElement| e.kind == ElementKind::Holes;
    let e = t.elements.iter().find(holes).unwrap().clone();
    (app, e)
}

#[test]
fn the_template_panel_turns_holes_off() {
    let (mut app, e) = app_with_t16();
    let ctx = egui::Context::default();
    let n = e.polylines.len();
    let panel = |app: &mut ArtworkApp, ctx: &egui::Context| {
        egui::Area::new(egui::Id::unique("panel"))
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(300.0);
                app.template_panel(ui);
            });
    };
    // The switch at the right end of the row `text` is on, clicked.
    let click = |app: &mut ArtworkApp, text: &str, from_right: bool| {
        let texts = testing::settle(&ctx, |ctx| panel(app, ctx));
        let row = (texts.iter().find(|(t, _)| t == text))
            .unwrap_or_else(|| panic!("no {text:?} in {texts:?}"))
            .1;
        let x = if from_right { 285.0 } else { row.left() - 12.0 };
        let pos = egui::pos2(x, row.center().y);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            testing::frame(&ctx, vec![egui::Event::PointerMoved(pos), button], |ctx| {
                panel(app, ctx)
            });
        }
        // The fold opens over a few frames.
        for _ in 0..30 {
            testing::frame(&ctx, Vec::new(), |ctx| panel(app, ctx));
        }
    };
    let hole = tr!("HOLE_NUMBER", n = 1);
    let name = translate(&e.name).to_string();
    // Folded at first; the arrow left of the name unfolds it.
    let texts = testing::settle(&ctx, |ctx| panel(&mut app, ctx));
    assert!(texts.iter().all(|(t, _)| *t != hole), "{texts:?}");
    click(&mut app, &name, false);
    // Hole 1 off: pointed at, it is drawn on the canvas all the same.
    click(&mut app, &hole, true);
    assert!(app.doc.holes_off.contains(&e.hole_key(0)));
    assert!(app.canvas.pointed.is_some());
    let count = tr!("HOLES_ON_COUNT", on = n - 1, n = n);
    let texts = testing::settle(&ctx, |ctx| panel(&mut app, ctx));
    assert!(texts.iter().any(|(t, _)| *t == count), "{texts:?}");
    // The group off: its holes' switches do nothing, and keep what they were.
    click(&mut app, &name, true);
    assert!(app.doc.holes_off.contains(&e.group_key()));
    click(&mut app, &hole, true);
    assert!(app.doc.holes_off.contains(&e.hole_key(0)));
    click(&mut app, &name, true);
    click(&mut app, &hole, true);
    assert!(app.doc.holes_off.is_empty());
}

#[test]
fn holes_stay_off_in_a_renamed_copy_of_the_template() {
    let (mut app, e) = app_with_t16();
    let dir = std::env::temp_dir().join(format!("artwork-holes-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A copy in a folder of its own, its group and one of its holes renamed.
    let source = app.installed("cosmox - T16").unwrap();
    let copy = source.duplicate(&dir, "My T16", None, &[]).unwrap();
    let group = e.id.clone().unwrap();
    let hole = e.ids[0].clone().expect("an id");
    for file in ["template.svg", "template.json"] {
        let text = std::fs::read_to_string(copy.join(file)).unwrap();
        let text = (text.replace(&format!("\"{hole}\""), "\"renamed-hole\""))
            .replace(&format!("\"{group}\""), "\"renamed-group\"");
        std::fs::write(copy.join(file), text).unwrap();
    }
    app.templates.extend(template::scan(&dir));
    app.doc.holes_off.set(&e, Some(0), false);
    app.doc.holes_off.set(&e, Some(1), false);
    let id = copy.file_name().unwrap().to_string_lossy().into_owned();
    app.take_template(Some(id));
    let on = |app: &ArtworkApp| -> Vec<usize> {
        let t = app.template.as_ref().expect("loaded");
        let holes = |e: &&crate::template::TemplateElement| e.kind == ElementKind::Holes;
        let e = t.elements.iter().find(holes).unwrap();
        (0..e.polylines.len())
            .filter(|&i| !app.doc.hole_on(e, i))
            .collect()
    };
    let t = app.template.as_ref().unwrap();
    assert!((t.elements.iter()).any(|e| e.id.as_deref() == Some("renamed-group")));
    assert_eq!(on(&app), [0, 1]);
    assert!(!app.toasts.is_up("holes_back_on"));
    // A template without them: said, and nothing is off.
    app.take_template(Some("test-stick".into()));
    assert!(app.doc.holes_off.is_empty());
    assert!(app.toasts.is_up("holes_back_on"));
    std::fs::remove_dir_all(&dir).ok();
}

/// A project of the T16 with a layer linked to one of its shapes and a variable computed
/// from one of its variables, and the names both use.
fn app_linked_to_t16() -> (ArtworkApp, [String; 2]) {
    use crate::document::variables::{Field, Value, Variable, point_names};
    let (mut app, e) = app_with_t16();
    let [x, _] = point_names(&e.points[0].0);
    let var = app.doc.template_variables[0].name.clone();
    let mut layer = crate::document::shape::new_layer(
        1,
        crate::document::shape::ShapeKind::Ellipse,
        [12.0, 34.0],
    );
    layer.bindings.insert(Field::X, x.clone());
    // Linked to the project's own variable: no template's business.
    layer.bindings.insert(Field::Width, "mine".into());
    let layer = crate::document::Node::Layer(Box::new(layer));
    app.doc.layers.push(layer);
    app.doc.variables = vec![Variable {
        name: "mine".into(),
        value: Value::Length(7.0),
        formula: Some(format!("{var} + 1")),
    }];
    (app, [x, var])
}

#[test]
fn a_version_or_a_copy_of_the_template_keeps_the_links() {
    use crate::document::variables::Field;
    let (mut app, [x, var]) = app_linked_to_t16();
    let linked = |app: &ArtworkApp| {
        let layer = app.doc.leaves()[0].layer;
        assert_eq!(layer.bindings.get(&Field::X), Some(&x));
        let formula = app.doc.variables[0].formula.clone();
        assert_eq!(formula, Some(format!("{var} + 1")));
    };
    // The installed template is another version, all its shapes elsewhere.
    let dir = std::env::temp_dir().join(format!("artwork-links-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = app.installed("cosmox - T16").unwrap().clone();
    let stick = app.installed("test-stick").unwrap().clone();
    let mut version = stick.clone();
    version.id = source.id.clone();
    (version.name, version.vendor) = (source.name.clone(), source.vendor.clone());
    app.templates.retain(|t| t.id != source.id);
    app.templates.push(version);
    app.use_installed_template();
    linked(&app);
    // Back to it, then a copy that doesn't say what it was made from.
    app.templates.retain(|t| t.id != source.id);
    app.templates.push(source.clone());
    app.use_installed_template();
    let copy = source.duplicate(&dir, "Mine", None, &[]).unwrap();
    let id = copy.file_name().unwrap().to_string_lossy().into_owned();
    app.templates.extend(template::scan(&dir));
    app.take_template(Some(id.clone()));
    assert_eq!(app.doc.template, Some(id));
    linked(&app);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_project_records_the_repository_its_template_comes_from() {
    let dir = std::env::temp_dir().join(format!("artwork-from-repo-{}", std::process::id()));
    let folder = dir.join("mine");
    let fixture = crate::template::tests::fixture();
    let files = template::TemplateFiles::read(&fixture).unwrap();
    files.write_into(&folder).unwrap();
    template::archive::ImportedMarker {
        fingerprint: None,
        repository: Some("https://example.com/templates.json".into()),
        id: Some("test-stick".into()),
    }
    .write(&folder)
    .unwrap();
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan_all(None, Some(&dir));
    app.take_template(Some("mine".into()));
    let from = app.doc.template_copy.as_ref().unwrap().repository.clone();
    let from = from.expect("recorded");
    assert_eq!(from.url, "https://example.com/templates.json");
    assert_eq!(from.id, "test-stick");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_version_refused_is_not_offered_again_once_the_project_is_reopened() {
    let (mut app, _) = app_with_t16();
    let dir = std::env::temp_dir().join(format!("artwork-refused-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The installed template of the same folder is another one.
    let mut version = app.installed("test-stick").unwrap().clone();
    version.id = "cosmox - T16".into();
    app.templates.retain(|t| t.id != version.id);
    app.templates.push(version.clone());
    app.refresh_installed();
    let fp = app.installed_differs().expect("another version");
    app.dirty = false;
    app.template_choice(false, true, false, fp.clone());
    assert_eq!(app.installed_differs(), None);
    assert!(app.dirty, "the choice is to be saved");
    let path = dir.join("p.artwork");
    crate::files::project::save(&app.doc, &app.export_settings, &path).unwrap();

    let mut app = ArtworkApp::for_tests();
    app.templates = vec![version];
    app.open_project_now(&egui::Context::default(), path);
    assert_eq!(app.installed_fingerprint, Some(fp.clone()));
    assert_eq!(app.installed_differs(), None);
    // Another version is offered.
    app.installed_fingerprint = Some("later".into());
    assert_eq!(app.installed_differs().as_deref(), Some("later"));
    // Used after all, nothing is refused any more.
    app.installed_fingerprint = Some(fp);
    app.use_installed_template();
    let copy = app.doc.template_copy.as_ref().unwrap();
    assert!(copy.refused_fingerprints.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_compared_template_leaves_out_the_same_holes_whatever_their_ids() {
    let (mut app, e) = app_with_t16();
    let mut t = app.template.clone().unwrap();
    let k = (t.elements.iter())
        .position(|t| t.kind == ElementKind::Holes)
        .unwrap();
    // The first hole's id is now the second's: the one off is still where it was.
    t.elements[k].ids.swap(0, 1);
    app.doc.holes_off.set(&e, Some(0), false);
    let points = |e: &PlacedElement| -> Vec<Vec<P2>> {
        e.polylines.iter().map(|p| p.points.clone()).collect()
    };
    let shown = points(&app.elements()[k]);
    app.comparing = Some((app.template_entry.clone().unwrap(), t));
    let (compared, _) = app.compared_elements().unwrap();
    assert_eq!(compared[k].polylines.len(), e.polylines.len() - 1);
    assert_eq!(points(&compared[k]), shown);
}

/// Draws the Template panel with holes turned off, to look at it:
/// `TEMPLATE_HOLES_PREVIEW=out.png cargo test template_holes_preview -- --ignored`.
#[test]
#[ignore]
fn template_holes_preview() {
    let Ok(path) = std::env::var("TEMPLATE_HOLES_PREVIEW") else {
        return;
    };
    let (mut app, e) = app_with_t16();
    app.doc.holes_off.set(&e, Some(1), false);
    app.canvas.element_show[0] = false;
    let t = app.template.as_mut().unwrap();
    for e in &mut t.elements {
        if let Some(name) = e.names.get_mut(2) {
            *name = Some("Heavy punch, the one at the right of the panel".into());
        }
    }
    let app = std::cell::RefCell::new(app);
    crate::ui::preview::render(&path, egui::vec2(300.0, 420.0), |ui| {
        let fold = ui.make_persistent_id(("template-holes", e.group_key()));
        let mut fold =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), fold, true);
        fold.set_open(true);
        fold.store(ui.ctx());
        app.borrow_mut().template_panel(ui);
    });
}

/// Draws a template's problems as the Template check panel and the template list's
/// tooltip show them, to look at them:
/// `TEMPLATE_CHECK_PREVIEW=out.png cargo test template_check_preview -- --ignored`.
#[test]
#[ignore]
fn template_check_preview() {
    let Ok(path) = std::env::var("TEMPLATE_CHECK_PREVIEW") else {
        return;
    };
    use crate::template::check::Item;
    let problem = |item, severity, text: &str, layer| Problem {
        severity,
        text: text.to_owned(),
        layer,
        item,
    };
    let problems = [
        problem(
            Item::Properties,
            Severity::Error,
            "The template needs a description to be saved.",
            None,
        ),
        problem(
            Item::Shapes,
            Severity::Warning,
            "The group \"Menu buttons\" has no shapes: delete it, or put shapes in it",
            None,
        ),
        problem(
            Item::Holes,
            Severity::Error,
            "Action buttons: Circle 30.0 mm crosses the outline",
            Some(1),
        ),
        problem(
            Item::Holes,
            Severity::Error,
            "Circle 24.0 mm (Action buttons) and Circle 30.0 mm (Action buttons) overlap",
            Some(2),
        ),
    ];
    crate::ui::preview::render(&path, egui::vec2(560.0, 420.0), |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(260.0);
                checklist(ui, &problems, Some(1));
                ui.add_space(12.0);
                checklist(ui, &[], None);
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(260.0);
                    problems_tooltip(ui, &problems);
                });
                ui.add_space(12.0);
                let mark = crate::ui::callout::warning_mark(problem_color(ui, Severity::Error));
                let _ = ui.add(egui::Button::selectable(
                    false,
                    (
                        "T16",
                        mark,
                        egui::Atom::grow(),
                        egui::RichText::new("1.2").weak(),
                    ),
                ));
                let mark = crate::ui::callout::warning_mark(problem_color(ui, Severity::Error));
                let _ = ui.add(egui::Button::new((mark, "Check")));
            });
        });
    });
}

/// Draws the bar shown while comparing templates, to look at it:
/// `COMPARE_BAR_PREVIEW=out.png cargo test compare_bar_preview -- --ignored`.
#[test]
#[ignore]
fn compare_bar_preview() {
    let Ok(path) = std::env::var("COMPARE_BAR_PREVIEW") else {
        return;
    };
    crate::ui::preview::render(&path, egui::vec2(520.0, 110.0), |ui| {
        ui.add_space(20.0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            compare_bar_body(ui, OfferKind::Changed);
        });
    });
}

/// A new version of the T16, whose use would lose changes and links.
fn offer() -> Offer<'static> {
    static LINKS: std::sync::LazyLock<Vec<String>> =
        std::sync::LazyLock::new(|| vec!["Logo: holes_3_x, holes_3_y".to_owned()]);
    Offer {
        kind: OfferKind::Released,
        name: "Cosmox - T16",
        project: "1.0",
        offered: "1.1",
        modified: true,
        links: &LINKS,
    }
}

/// Draws the popup about a changed installed template, to look at it:
/// `TEMPLATE_DIFFERS_PREVIEW=out.png cargo test template_differs_preview -- --ignored`.
#[test]
#[ignore]
fn template_differs_preview() {
    let Ok(path) = std::env::var("TEMPLATE_DIFFERS_PREVIEW") else {
        return;
    };
    crate::ui::preview::render(&path, egui::vec2(520.0, 260.0), |ui| {
        egui::Frame::window(ui.style())
            .inner_margin(egui::Margin::same(DIALOG_MARGIN))
            .show(ui, |ui| template_differs_body(ui, &offer()));
    });
}

/// Draws the popup about importing a template already installed, and the bar shown
/// while comparing them, to look at them:
/// `TEMPLATE_IMPORT_PREVIEW=out.png cargo test template_import_preview -- --ignored`.
#[test]
#[ignore]
fn template_import_preview() {
    let Ok(path) = std::env::var("TEMPLATE_IMPORT_PREVIEW") else {
        return;
    };
    crate::ui::preview::render(&path, egui::vec2(540.0, 620.0), |ui| {
        egui::Frame::window(ui.style())
            .inner_margin(egui::Margin::same(DIALOG_MARGIN))
            .show(ui, |ui| {
                import_exists_body(ui, "Cosmox - T16", "1.0", "1.1", true)
            });
        ui.push_id("provided", |ui| {
            egui::Frame::window(ui.style())
                .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                .show(ui, |ui| {
                    import_exists_body(ui, "Cosmox - T16", "1.0", "1.1", false)
                });
        });
        ui.add_space(20.0);
        import_compare_bar_body(ui, "Cosmox - T16 is already installed.", true);
        import_compare_bar_body(ui, "Cosmox - T16 is already installed.", false);
    });
}

#[test]
fn dialog_buttons_sit_right_without_widening_the_window() {
    let ctx = egui::Context::default();
    let mut found = Vec::new();
    for _ in 0..4 {
        let mut window = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let shown = egui::Window::new("w")
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    padded(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(250.0);
                            ui.label("A row of settings, longer than the minimum width");
                            dialog_buttons(ui, "Export…", true);
                        })
                    })
                });
            window = shown.unwrap().response.rect;
        });
        out.textures_delta.clear();
        // Where the button texts were drawn: Cancel then Export, at the right edge.
        let mut texts: Vec<(String, f32)> = Vec::new();
        for clipped in &out.shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push((t.galley.text().to_owned(), t.pos.x + t.galley.size().x));
            }
        }
        found.push((window.width(), texts));
    }
    let (width, texts) = found.last().unwrap();
    assert_eq!(found[1].0, *width, "the window keeps its width");
    let x = |name: &str| texts.iter().find(|(t, _)| t == name).unwrap().1;
    assert!(x("Cancel") < x("Export…"));
    let content_right = texts
        .iter()
        .find(|(t, _)| t.starts_with("A row"))
        .unwrap()
        .1;
    assert!((x("Export…") - content_right).abs() < 12.0, "{texts:?}");
}

#[test]
fn every_dialog_has_the_same_room_above_its_buttons() {
    type Body = fn(&mut egui::Ui);
    // A dialog's contents, the last text above its buttons and one of them.
    let dialogs: [(Body, &str, &str); 3] = [
        (
            |ui| {
                ui.label("Some text");
                dialog_buttons(ui, "Go", true);
            },
            "Some text",
            "Go",
        ),
        (
            |ui| {
                template_differs_body(ui, &offer());
            },
            "Logo: holes_3_x, holes_3_y",
            tr!("KEEP_PROJECT_TEMPLATE"),
        ),
        (
            |ui| {
                template_import::save_before_export_body(ui, "T16");
            },
            tr!("TEMPLATE_EXPORT_SAVED_ONLY"),
            tr!("SAVE_AND_EXPORT"),
        ),
    ];
    let gaps = dialogs.map(|(body, last, button)| {
        let ctx = egui::Context::default();
        let mut gap = None;
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                dialog(ui.ctx(), "t").show(ui.ctx(), body);
            });
            out.textures_delta.clear();
            let at = |name: &str| {
                (out.shapes.iter()).find_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.text() == name => {
                        Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
            };
            // Not drawn while it is first laid out.
            gap = at(button).zip(at(last)).map(|(b, l)| b.top() - l.bottom());
        }
        gap.expect(button)
    });
    // To the pixel, rounded; a grid's row is a little taller than its text.
    for gap in gaps {
        assert!((gap - gaps[0]).abs() < 4.0, "{gaps:?}");
        assert!(gap >= crate::ui::tokens::BUTTONS_GAP, "{gaps:?}");
    }
}

#[test]
fn a_dialog_with_three_buttons_keeps_the_main_one_right_and_one_apart_left() {
    let ctx = egui::Context::default();
    let mut found = Vec::new();
    for _ in 0..4 {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            dialog(ui.ctx(), "t").show(ui.ctx(), |ui| {
                ui.set_max_width(420.0);
                ui.label("Save the changes before closing?");
                dialog_button_row(ui, |ui| {
                    let _ = ui.button("Save and close");
                    let _ = ui.button("Cancel");
                    at_left_edge(ui, |ui| ui.button("Close without saving"));
                });
            });
        });
        out.textures_delta.clear();
        let mut texts: Vec<(String, f32, f32)> = Vec::new();
        for clipped in &out.shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                texts.push((
                    t.galley.text().to_owned(),
                    t.pos.x,
                    t.pos.x + t.galley.size().x,
                ));
            }
        }
        found.push(texts);
    }
    let texts = found.last().unwrap();
    let at = |name: &str| {
        texts
            .iter()
            .find(|(t, ..)| t == name)
            .map(|(_, a, b)| ((), *a, *b))
            .unwrap()
    };
    let (_, label_left, label_right) = at("Save the changes before closing?");
    assert!(
        at("Save and close").1 > at("Cancel").1 && at("Cancel").1 > at("Close without saving").1
    );
    assert!(
        (at("Save and close").2 - label_right).abs() < 12.0,
        "Save at the right: {texts:?}"
    );
    assert!(
        (at("Close without saving").1 - label_left).abs() < 12.0,
        "Close without saving at the left"
    );
}

#[test]
fn template_archive_path_adds_zip_extension() {
    assert_eq!(
        template_archive_path(PathBuf::from("/a/T16.ZIP")),
        PathBuf::from("/a/T16.ZIP")
    );
    assert_eq!(
        template_archive_path(PathBuf::from("/a/T16")),
        PathBuf::from("/a/T16.zip")
    );
}

#[test]
fn project_save_path_adds_archive_extension() {
    let p = |s: &str| project_save_path(PathBuf::from(s));
    let ours = format!("/a/stick.{}", project::EXTENSION);
    assert_eq!(p(&ours), PathBuf::from(&ours));
    // A .json file is no longer a project: saved as an archive beside it.
    assert_eq!(
        p("/a/stick.json"),
        PathBuf::from(format!("/a/stick.json.{}", project::EXTENSION))
    );
    assert_eq!(
        p("/a/stick"),
        PathBuf::from(format!("/a/stick.{}", project::EXTENSION))
    );
    // A dot in the name is not an extension of ours.
    assert_eq!(
        p("/a/v1.2"),
        PathBuf::from(format!("/a/v1.2.{}", project::EXTENSION))
    );
}

#[test]
fn each_origin_has_its_mark_all_as_wide() {
    let ctx = egui::Context::default();
    let mut widths = Vec::new();
    // Twice: the provided template's icon is loaded once, then kept.
    for _ in 0..2 {
        widths.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for origin in [
                template::Origin::Provided,
                template::Origin::User,
                template::Origin::Project,
            ] {
                let mark = origin_mark(ui, origin);
                let button = egui::Button::new(mark).frame(false);
                widths.push(ui.add(button).rect.width());
            }
        });
        out.textures_delta.clear();
    }
    assert!(
        widths.iter().all(|w| (w - widths[0]).abs() < 0.5),
        "{widths:?}"
    );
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
            .show(ui.ctx(), |ui| {
                super::template_edit::choice_bar(ui, &choice, 0, n, &mut Some(0), false, None)
            });
    });
}

#[test]
fn the_artwork_tour_is_taken_once_by_itself_and_each_tour_again_from_help() {
    use crate::ui::tour::Goal;
    let ctx = egui::Context::default();
    let startup = Startup {
        tours: true,
        ..Default::default()
    };
    let mut app = ArtworkApp::with(None, startup);
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(texts.iter().any(|(t, _)| t == tr!("TOUR_WELCOME_TITLE")));
    testing::click(&ctx, tr!("TOUR_END"), |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none() && app.tours_seen.artwork);
    // Not again by itself.
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none());
    // Editing a template ends the artwork tour, and takes no tour by itself.
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    assert!(app.tour.is_some());
    app.start_template_editing(None, None, None, Document::default());
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none() && !app.tours_seen.template);
    // Help > Guided tour there: the template tour, from its intro, then naming it.
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    let intro = tr!("TOUR_TEMPLATE_INTRO_TITLE");
    assert!(texts.iter().any(|(t, _)| t == intro));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    assert_eq!(app.tour.and_then(|t| t.goal()), Some(Goal::Named));
    assert!(app.tours_seen.template);
}

/// The artwork tour at its last card, the offer of the template tour.
fn at_the_offer(app: &mut ArtworkApp) {
    use crate::ui::tour::{Running, Tour};
    let mut running = Running::new(Tour::Artwork);
    loop {
        let step = running.step();
        running.advance();
        if running.step() == step {
            break;
        }
    }
    app.tour = Some(running);
}

#[test]
fn not_now_leaves_the_template_tour_for_the_first_new_template() {
    use crate::ui::tour::{Goal, Seen};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.tours_seen = Seen {
        artwork: true,
        template: false,
    };
    at_the_offer(&mut app);
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t == tr!("TOUR_OFFER_TEMPLATE_TITLE"))
    );
    testing::click(&ctx, tr!("TOUR_NOT_NOW"), |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none() && !app.tours_seen.template);
    // Editing a template doesn't start it.
    app.start_template_editing(None, None, None, Document::default());
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none());
    app.end_template_editing_now();
    // A new template does, from its intro, once.
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::NewTemplate)
    });
    assert!(app.tours_seen.template);
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    let intro = tr!("TOUR_TEMPLATE_INTRO_TITLE");
    assert!(texts.iter().any(|(t, _)| t == intro), "{texts:?}");
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    assert_eq!(app.tour.and_then(|t| t.goal()), Some(Goal::Named));
}

#[test]
fn the_template_tour_opens_tools_and_templates_for_new_template() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    at_the_offer(&mut app);
    let take = tr!("TOUR_TAKE_TEMPLATE_TOUR");
    testing::click(&ctx, take, |ctx| app.tour_frame(ctx));
    assert_eq!(app.tour_menu_entry(&ctx), Some(Command::NewTemplate));
    let mut show = |ctx: &egui::Context| {
        egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
    };
    // Tools opens on the frame after the one asking for it, Templates on the next.
    testing::settle(&ctx, &mut show);
    let texts = testing::settle(&ctx, &mut show);
    assert!(
        texts.iter().any(|(t, _)| t == tr!("NEW_TEMPLATE")),
        "{texts:?}"
    );
    assert!(
        !texts.iter().any(|(t, _)| t == tr!("SAVE")),
        "not the Project menu"
    );
}

#[test]
fn the_artwork_tour_opens_the_template_and_plugin_managers_on_their_available_tabs() {
    use crate::ui::tour::{Goal, Running, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    // From the step exporting a PDF, skipped.
    let mut running = Running::new(Tour::Artwork);
    while running.menu_entry() != Some(Command::Export) {
        running.advance();
    }
    app.tour = Some(running);
    testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| app.tour_frame(ctx));
    let goal = |app: &ArtworkApp| app.tour.and_then(|t| t.goal());
    let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
    let menus = |app: &mut ArtworkApp| {
        let mut show = |ctx: &egui::Context| {
            egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
            app.tour_frame(ctx);
        };
        // Tools opens on the frame after the one asking for it, its submenu on the next.
        testing::settle(&ctx, &mut show);
        testing::settle(&ctx, &mut show)
    };
    let windows = |app: &mut ArtworkApp| {
        testing::settle(&ctx, |ctx| {
            app.templates_window(ctx);
            app.plugins_window(ctx);
            app.tour_frame(ctx);
        })
    };
    // The card's outline, above the manager's window.
    let outlined = |name: &str| {
        ctx.memory(|m| {
            let order: Vec<_> = m.layer_ids().collect();
            // Its last layer (one of another order stays listed after use).
            let at = |id| order.iter().rposition(|l| l.id == egui::Id::unique(id));
            at("tour_outline") > at(name)
        })
    };

    // Tools > Templates > Manage templates..., to click.
    assert_eq!(goal(&app), Some(Goal::TemplateManagerOpen));
    let texts = menus(&mut app);
    assert!(has(&texts, tr!("MANAGE_TEMPLATES")), "{texts:?}");
    assert!(has(&texts, tr!("TOUR_MANAGE_TEMPLATES_TITLE")));
    assert!(!has(&texts, tr!("SAVE")), "not the Project menu");
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::ManageTemplates)
    });
    // It opens on its Available tab, which the next step is about, over the window.
    assert!(app.template_manager.as_ref().unwrap().on_available());
    windows(&mut app);
    assert_eq!(goal(&app), Some(Goal::TemplateManagerClosed));
    let texts = windows(&mut app);
    assert!(
        has(&texts, tr!("TOUR_AVAILABLE_TEMPLATES_TITLE")),
        "{texts:?}"
    );
    assert!(outlined("templates"));
    // Preferences, where its card says to add repositories, opens over it: the tour steps
    // aside meanwhile.
    app.open_preferences();
    let texts = testing::settle(&ctx, |ctx| {
        app.preferences_window(ctx);
        app.templates_window(ctx);
        app.tour_frame(ctx);
    });
    assert!(!has(&texts, tr!("TOUR_AVAILABLE_TEMPLATES_TITLE")));
    let above = ctx.memory(|m| {
        let order: Vec<_> = m.layer_ids().collect();
        let at = |id| order.iter().rposition(|l| l.id == egui::Id::unique(id));
        at("preferences") > at("templates")
    });
    assert!(above, "Preferences under the manager");
    app.preferences = None;
    windows(&mut app);
    // Skip closes it: on to the plugin manager, opened on its Available tab too.
    testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| {
        app.templates_window(ctx);
        app.tour_frame(ctx);
    });
    assert!(app.template_manager.is_none());
    windows(&mut app);
    assert_eq!(goal(&app), Some(Goal::PluginManagerOpen));
    let texts = menus(&mut app);
    assert!(has(&texts, tr!("MANAGE_PLUGINS")), "{texts:?}");
    assert!(has(&texts, tr!("TOUR_MANAGE_PLUGINS_TITLE")));
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::ManagePlugins)
    });
    assert!(app.plugin_manager.as_ref().unwrap().on_available());
    windows(&mut app);
    assert_eq!(goal(&app), Some(Goal::PluginManagerClosed));
    let texts = windows(&mut app);
    assert!(
        has(&texts, tr!("TOUR_AVAILABLE_PLUGINS_TITLE")),
        "{texts:?}"
    );
    assert!(outlined("plugins"));
    // The card takes clicks over the window: Skip goes on and closes it.
    testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| {
        app.plugins_window(ctx);
        app.tour_frame(ctx);
    });
    assert!(app.plugin_manager.is_none());
    assert_ne!(goal(&app), Some(Goal::PluginManagerClosed), "skipped");
    // Then the offer of the template tour.
    let texts = windows(&mut app);
    assert!(has(&texts, tr!("TOUR_TAKE_TEMPLATE_TOUR")), "{texts:?}");
    // Outside the tour, the plugin manager opens on its Installed tab.
    app.tour = None;
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::ManageTemplates);
        app.run_command(ctx, Command::ManagePlugins);
    });
    assert!(app.template_manager.as_ref().unwrap().on_available());
    assert!(!app.plugin_manager.as_ref().unwrap().on_available());
}

#[test]
fn preferences_opened_over_a_manager_is_above_it() {
    for (command, name) in [
        (Command::ManageTemplates, "templates"),
        (Command::ManagePlugins, "plugins"),
    ] {
        let ctx = egui::Context::default();
        let mut app = ArtworkApp::for_tests();
        let windows = |app: &mut ArtworkApp| {
            testing::settle(&ctx, |ctx| {
                app.preferences_window(ctx);
                app.templates_window(ctx);
                app.plugins_window(ctx);
            });
        };
        // Opened and closed once before the manager.
        app.open_preferences();
        windows(&mut app);
        app.preferences = None;
        windows(&mut app);
        testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, command));
        windows(&mut app);
        app.open_preferences();
        windows(&mut app);
        // Asked for again (its shortcut works over it): it stays as it is.
        app.preferences.as_mut().unwrap().tab = super::preferences::Tab::Printing;
        app.open_preferences();
        let tab = app.preferences.as_ref().unwrap().tab;
        assert_eq!(tab, super::preferences::Tab::Printing);
        let top = ctx.memory(|m| m.top_modal_layer()).map(|l| l.id);
        assert_eq!(top, Some(egui::Id::unique("preferences")), "over {name}");
        let above = ctx.memory(|m| {
            let order: Vec<_> = m.layer_ids().collect();
            let at = |id| order.iter().rposition(|l| l.id == egui::Id::unique(id));
            at("preferences") > at(name)
        });
        assert!(above, "over {name}");
    }
}

#[test]
fn the_sample_reference_is_shipped_at_its_true_size() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.new_template();
    let path = crate::ui::tour::sample_reference().expect("tour/ in the source tree");
    app.set_template_reference(&ctx, &path);
    let editing = app.editing.as_ref().unwrap();
    assert!(
        editing.reference_to_import.is_none(),
        "no size warning: the sample is to say its resolution, 254 DPI, which image editors may drop"
    );
    let layer = crate::template::edit::reference(&app.doc).unwrap();
    let width = layer.size_px[0] as f32 * layer.transform.scale[0];
    assert!((width - 335.8).abs() < 0.5, "{width} mm");
}

#[test]
fn the_template_tour_makes_a_template_from_the_sample() {
    use crate::ui::tour::{Goal, Seen};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let dir = std::env::temp_dir().join(format!("artwork-tour-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    app.user_templates_dir = Some(dir.clone());
    app.tours_seen = Seen::default();
    at_the_offer(&mut app);
    let goal = |app: &ArtworkApp| app.tour.and_then(|t| t.goal());
    let tour = |app: &mut ArtworkApp| testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    // From the main tour's offer: Create a template, in the artwork editor.
    let take = tr!("TOUR_TAKE_TEMPLATE_TOUR");
    testing::click(&ctx, take, |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::NewTemplate));
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::NewTemplate)
    });
    tour(&mut app);
    assert_eq!(
        goal(&app),
        Some(Goal::Named),
        "on to naming it, in the template editor"
    );
    // Its page is A2, larger than needed, for Fit to trim line to change.
    assert_eq!(app.doc.page, PageSize::A2);
    assert_eq!(app.doc.orientation, Orientation::Landscape);
    // Named and described.
    let mut config = crate::template::edit::config(&app.doc).cloned().unwrap();
    let (name, description) = crate::ui::tour::asked_name();
    config.name = Some(name.into());
    config.description = Some(description.into());
    crate::template::edit::set_config(&mut app.doc, config);
    tour(&mut app);
    assert_eq!(goal(&app), Some(Goal::Reference));
    // Choose...: the file dialog offers the sample, kept in its folder; opened.
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::ChooseReference)
    });
    let sample = crate::ui::tour::sample_reference().unwrap();
    assert_eq!(app.browser.offered(), Some(sample.as_path()));
    app.browser.close();
    app.on_files(&ctx, Purpose::TemplateReference, vec![sample], false);
    tour(&mut app);
    assert_eq!(goal(&app), Some(Goal::Reference), "how it lies is measured");
    // Seen at an angle: Fix the perspective, its bar and its card shown together.
    app.canvas.rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
    let asking = |ctx: &egui::Context, app: &mut ArtworkApp| {
        app.poll_tilt(ctx);
        app.template_perspective_bar(ctx, false);
        app.tour_frame(ctx);
    };
    let wait = |app: &mut ArtworkApp| {
        let started = std::time::Instant::now();
        while app.editing.as_ref().unwrap().measuring_tilt.is_some() || app.perspective_busy() {
            assert!(started.elapsed().as_secs() < 120, "takes too long");
            std::thread::sleep(std::time::Duration::from_millis(20));
            testing::frame(&ctx, Vec::new(), |ctx| asking(ctx, app));
        }
        testing::frame(&ctx, Vec::new(), |ctx| asking(ctx, app));
    };
    wait(&mut app);
    assert_eq!(goal(&app), Some(Goal::PerspectiveAnswered));
    let texts = testing::settle(&ctx, |ctx| asking(ctx, &mut app));
    let has = |key: &str| texts.iter().any(|(t, _)| t == key);
    assert!(has(tr!("TOUR_FIX_PERSPECTIVE_TITLE")) && has(tr!("FIX_PERSPECTIVE_QUESTION")));
    let next = tr!("PERSPECTIVE_NEXT");
    for button in [
        tr!("START_PERSPECTIVE"),
        next,
        next,
        tr!("APPLY_PERSPECTIVE"),
    ] {
        assert_eq!(goal(&app), Some(Goal::PerspectiveAnswered), "{button}");
        // Nothing to type: the size of the tour's panel is filled in.
        testing::click(&ctx, button, |ctx| asking(ctx, &mut app));
        wait(&mut app);
    }
    let reference = crate::template::edit::reference(&app.doc).unwrap();
    assert_eq!(reference.perspective.unwrap().size, [326.0, 224.0]);
    // Upright now: Straighten it is passed by. What else the section offers, which only tells.
    tour(&mut app);
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    let title = tr!("TOUR_ADJUST_REFERENCE_TITLE");
    assert!(texts.iter().any(|(t, _)| t == title), "{texts:?}");
    assert_eq!(goal(&app), None, "it only tells");
    app.tour_reveal();
    let settings = PanelId::TemplateSettings;
    assert!(app.panels.is_open(settings) && !app.panels.is_folded(settings));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Detected));
    // Detect shapes, run to its end: the card points at the canvas meanwhile.
    app.detect_template_shapes(&ctx);
    assert!(app.detecting());
    let started = std::time::Instant::now();
    while app.detecting() {
        assert!(
            started.elapsed().as_secs() < 120,
            "detection takes too long"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        testing::frame(&ctx, Vec::new(), |ctx| {
            app.poll_detect(ctx);
            app.tour_frame(ctx);
        });
    }
    tour(&mut app);
    // Pick the fits: the trim line first, then the hole stretched a little in the sample
    // (top right), an ellipse or a circle.
    let choices = &app.editing.as_ref().unwrap().detect_choices.as_ref();
    let choices = &choices.expect("asked").found.choices;
    assert!(choices[0].outline, "the trim line first");
    use crate::template::detect::Placed;
    let round = choices[1..].iter().find(|c| {
        matches!(c.options[..], [ref a, ref b]
            if matches!(a, Placed::Ellipse { .. }) && !a.is_circle() && b.is_circle())
    });
    assert!(round.is_some(), "an ellipse or a circle: {choices:?}");
    let asked = true;
    if asked {
        assert_eq!(goal(&app), Some(Goal::ShapesAdded));
        // Where the canvas would be drawn: the bar goes at its bottom.
        app.canvas.rect =
            egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(600.0, 800.0));
        let bar = |app: &mut ArtworkApp, events| {
            testing::frame(&ctx, events, |ctx| {
                app.template_detect_choice_bar(ctx, false);
                app.tour_frame(ctx);
            })
        };
        bar(&mut app, Vec::new());
        let outline = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("tour_outline"));
        assert!(ctx.memory(|m| m.layer_ids().any(|l| l == outline)));
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        };
        while app
            .editing
            .as_ref()
            .is_some_and(|e| e.detect_choices.is_some())
        {
            bar(&mut app, vec![enter.clone()]);
        }
    }
    tour(&mut app);
    tour(&mut app);
    // The elements found, in the Elements panel (unfolded for it): the trim line and the
    // holes' groups.
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(texts.iter().any(|(t, _)| t == tr!("TOUR_ELEMENTS_TITLE")));
    assert_eq!(goal(&app), None, "it only tells");
    app.tour_reveal();
    assert!(app.panels.is_open(PanelId::Layers) && !app.panels.is_folded(PanelId::Layers));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    // The variables made for the groups' sizes, in the Variables panel: the circles'
    // diameters and the ellipse's width and height.
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t == tr!("TOUR_TEMPLATE_VARIABLES_TITLE"))
    );
    assert_eq!(goal(&app), None, "it only tells");
    app.tour_reveal();
    assert!(app.panels.is_open(PanelId::Variables));
    assert!(!app.panels.is_folded(PanelId::Variables));
    let names: Vec<&str> = app.doc.variables.iter().map(|v| v.name.as_str()).collect();
    assert!(names.iter().any(|n| n.ends_with("_diameter")), "{names:?}");
    assert!(names.iter().any(|n| n.ends_with("_width")), "{names:?}");
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::PageFits));
    // Fit to trim line: A3 landscape, or Tabloid in a region using Letter, as the A4 page
    // doesn't hold it.
    let (lo, hi) = crate::template::edit::outline_bounds(&app.doc).unwrap();
    let trim = [hi[0] - lo[0], hi[1] - lo[1]];
    use crate::document::PaperFamily;
    let in_family = |family| PageSize::smallest_fitting_in(trim, family);
    assert_eq!(
        in_family(PaperFamily::Iso),
        Some((PageSize::A3, Orientation::Landscape))
    );
    assert_eq!(
        in_family(PaperFamily::NorthAmerican),
        Some((PageSize::Tabloid, Orientation::Landscape))
    );
    let (page, _) = PageSize::smallest_fitting(trim, app.page_presets).unwrap();
    let mut config = crate::template::edit::config(&app.doc).cloned().unwrap();
    config.page = Some(crate::template::PageConfig {
        size: Some(crate::template::PageSizeConfig::Named(format!("{page:?}"))),
        orientation: Some("landscape".into()),
    });
    crate::template::edit::set_config(&mut app.doc, config);
    app.dirty = true;
    tour(&mut app);
    assert_eq!(goal(&app), None, "Check it only tells");
    assert!(
        app.edited_problems().is_empty(),
        "{:?}",
        app.edited_problems()
    );
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::TemplateSaved));
    app.save_template_edit();
    assert!(app.messages.is_empty(), "{:?}", app.messages);
    tour(&mut app);
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t == tr!("TOUR_TEMPLATE_DONE_TITLE"))
    );
    testing::click(&ctx, tr!("OK"), |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_tests_app_takes_no_tour_by_itself() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(app.tour.is_none());
}

#[test]
fn the_tour_opens_the_panel_it_is_about_and_puts_it_back_after() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.panels.set_open(PanelId::Variables, false);
    let step = |app: &mut ArtworkApp, button: &str| {
        testing::click(&ctx, button, |ctx| {
            app.tour_reveal();
            app.tour_frame(ctx);
        });
        app.tour_reveal();
    };
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    step(&mut app, tr!("TOUR_NEXT"));
    // Picking the template, skipped: then the variable, in the Variables panel.
    step(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.tour.and_then(|t| t.panel()), Some(PanelId::Variables));
    assert!(app.panels.is_open(PanelId::Variables));
    // Its value, in the same panel: still open; then the shape, in Layers: put back.
    step(&mut app, tr!("TOUR_SKIP"));
    assert!(app.panels.is_open(PanelId::Variables));
    step(&mut app, tr!("TOUR_SKIP"));
    assert!(!app.panels.is_open(PanelId::Variables));
}

#[test]
fn skip_does_the_artwork_tour_s_steps_in_the_user_s_place() {
    use crate::ui::tour::{Goal, TEMPLATE_ID};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan(&dir);
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    let click = |app: &mut ArtworkApp, text: &str| {
        testing::click(&ctx, text, |ctx| app.tour_frame(ctx));
    };
    click(&mut app, tr!("TOUR_NEXT"));
    click(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.doc.template.as_deref(), Some(TEMPLATE_ID));
    assert!(app.template.is_some());
    // As each frame of the app does.
    app.doc.template_points = (app.template.iter().flat_map(|t| &t.elements))
        .flat_map(|e| e.points.clone())
        .collect();
    assert_eq!(app.tour_goal(), Some(Goal::Variable));
    click(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.doc.variables.len(), 1);
    assert_eq!(app.tour_goal(), Some(Goal::VariableValue));
    // Back, then Skip again: no second variable.
    click(&mut app, tr!("TOUR_BACK"));
    click(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.doc.variables.len(), 1);
    click(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.doc.variables[0].value, variables::Value::Length(32.0));
    assert_eq!(app.tour_goal(), Some(Goal::Layer));
    click(&mut app, tr!("TOUR_SKIP"));
    let id = app.selected.expect("the shape added");
    // The variable deleted meanwhile: made again to be used.
    app.doc.variables.clear();
    assert_eq!(app.tour_goal(), Some(Goal::Linked));
    click(&mut app, tr!("TOUR_SKIP"));
    let name = app.doc.variables[0].name.clone();
    let layer = app.doc.layer(id).unwrap();
    for field in [variables::Field::Width, variables::Field::Height] {
        assert_eq!(layer.bindings.get(&field), Some(&name));
    }
    assert_eq!(app.tour_goal(), Some(Goal::Snapped));
    click(&mut app, tr!("TOUR_SKIP"));
    assert!(variables::follows_template(&app.doc));
    let hole = &app.doc.layer(id).unwrap().bindings[&variables::Field::X];
    assert!(!hole.starts_with("outline"), "{hole}");
    assert_eq!(app.tour_goal(), Some(Goal::Effect));
    click(&mut app, tr!("TOUR_SKIP"));
    assert_eq!(app.doc.layer(id).unwrap().effects.len(), 1);
    // Saving is the user's: only passed by.
    assert_eq!(app.tour_goal(), Some(Goal::Saved));
    click(&mut app, tr!("TOUR_SKIP"));
    assert!(app.project_path.is_none() && app.dirty);
    assert_eq!(app.tour_goal(), Some(Goal::ExportedPdf));
}

#[test]
fn skip_fills_in_the_name_and_description_left_empty() {
    use crate::ui::tour::{Editor, Goal, Running, Tour, asked_name};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.new_template();
    let mut config = crate::template::edit::config(&app.doc).unwrap().clone();
    config.name = Some("Mine".into());
    crate::template::edit::set_config(&mut app.doc, config);
    let mut running = Running::in_editor(Tour::Template, Editor::Template);
    running.advance();
    app.tour = Some(running);
    assert_eq!(app.tour_goal(), Some(Goal::Named));
    testing::click(&ctx, tr!("TOUR_SKIP"), |ctx| app.tour_frame(ctx));
    let config = crate::template::edit::config(&app.doc).unwrap();
    assert_eq!(config.name.as_deref(), Some("Mine"), "typed: kept");
    assert_eq!(config.description.as_deref(), Some(asked_name().1));
    assert_eq!(app.tour_goal(), Some(Goal::Reference));
}

#[test]
fn the_artwork_tour_creates_its_project_in_the_template_manager() {
    use crate::ui::tour::{Goal, TEMPLATE_ID};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.templates_dir = Some(dir);
    app.rescan_templates();
    let show = |app: &mut ArtworkApp| {
        let mut all = |ctx: &egui::Context| {
            egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
            app.templates_window(ctx);
            app.tour_frame(ctx);
        };
        testing::settle(&ctx, &mut all);
        testing::settle(&ctx, &mut all)
    };
    let has = |texts: &[(String, egui::Rect)], text: &str| texts.iter().any(|(t, _)| t == text);
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    // File is opened for New.
    assert_eq!(app.tour_menu_entry(&ctx), Some(Command::NewProject));
    let texts = show(&mut app);
    assert!(has(&texts, tr!("NEW_PROJECT")), "{texts:?}");
    assert!(has(&texts, tr!("TOUR_NEW_PROJECT_TITLE")), "{texts:?}");
    let new = |app: &mut ArtworkApp| {
        // Nothing to save, as the app finds at the end of each frame.
        app.dirty = app.is_modified();
        testing::frame(&ctx, Vec::new(), |ctx| {
            app.run_command(ctx, Command::NewProject)
        });
    };
    new(&mut app);
    assert_eq!(app.tour_menu_entry(&ctx), None, "the menu isn't kept open");
    let texts = show(&mut app);
    assert!(has(&texts, tr!("TOUR_PICK_TEMPLATE_TITLE")), "{texts:?}");
    // Closed without choosing: back to New.
    app.close_template_manager();
    let texts = show(&mut app);
    assert!(has(&texts, tr!("TOUR_NEW_PROJECT_TITLE")), "{texts:?}");
    // The tour's template chosen: on to the next step.
    new(&mut app);
    testing::click(&ctx, tr!("CREATE_PROJECT"), |ctx| app.templates_window(ctx));
    assert!(app.template_manager.is_none());
    assert_eq!(app.doc.template.as_deref(), Some(TEMPLATE_ID));
    show(&mut app);
    assert_eq!(app.tour_goal(), Some(Goal::Variable));
}

/// The T16 downloaded from a repository, as the template manager gives it.
fn t16_downloaded(name: &str) -> crate::template::archive::Imported {
    let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let zip = dir.join("t16.zip");
    crate::template::archive::export(&crate::template::tests::t16(), &zip).unwrap();
    let mut imported = crate::template::archive::import(&zip).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    imported.id = "cosmox-t16".into();
    imported.downloaded = true;
    imported.copied_from = Some(("https://example.com/t.json".into(), "cosmox-t16".into()));
    imported
}

/// An app with a project with a layer, saved, choosing the template of a new one.
fn choosing_app(ctx: &egui::Context) -> ArtworkApp {
    let mut app = ArtworkApp::for_tests();
    app.add_shape(ctx, ShapeKind::Ellipse);
    app.project_path = Some("old.artwork".into());
    app.template_manager = Some(crate::ui::template_manager::Manager::for_tests_to_choose(
        &app.templates,
    ));
    app
}

#[test]
fn a_project_is_created_with_a_template_downloaded_but_not_installed() {
    let ctx = egui::Context::default();
    let mut app = choosing_app(&ctx);
    let manager = app.template_manager.as_mut().unwrap();
    manager.downloads(t16_downloaded("create-project"));
    for _ in 0..200 {
        testing::frame(&ctx, Vec::new(), |ctx| app.templates_window(ctx));
        if app.template_manager.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.template_manager.is_none(), "not created");
    assert!(app.messages.is_empty(), "{:?}", app.messages);
    assert!(app.doc.layers.is_empty() && app.project_path.is_none());
    assert!(app.template.is_some());
    assert_eq!(app.doc.template.as_deref(), Some("cosmox-t16"));
    let copy = app.doc.template_copy.as_ref().unwrap();
    let of = copy.repository.as_ref().unwrap();
    assert_eq!(
        (of.url.as_str(), of.id.as_str()),
        ("https://example.com/t.json", "cosmox-t16")
    );
    assert_eq!(copy.taken_fingerprint.as_ref(), Some(&copy.fingerprint));
    // The same as one taken from the installed template.
    let installed = TemplateCopy::of(&crate::template::tests::t16()).unwrap();
    assert_eq!(copy.fingerprint, installed.fingerprint);
    // Nothing to save nor to undo, and nothing installed.
    assert!(!app.dirty && !app.history.can_undo());
    assert!(app.templates.is_empty() && app.pending_import.is_none());
}

#[test]
fn a_new_project_canceled_or_failed_leaves_the_one_open() {
    let ctx = egui::Context::default();
    // Closed while downloading: the download isn't installed either.
    let mut app = choosing_app(&ctx);
    let manager = app.template_manager.as_mut().unwrap();
    manager.downloads(t16_downloaded("cancel-project"));
    app.close_template_manager();
    assert!(app.template_download.is_none());
    assert_eq!(app.doc.layers.len(), 1);
    // A template that can't be used: said in the window, which stays.
    let mut app = choosing_app(&ctx);
    app.use_chosen_template("empty".into(), Ok(TemplateCopy::default()));
    let manager = app.template_manager.as_ref().expect("closed");
    assert!(manager.error().is_some());
    assert_eq!(app.doc.layers.len(), 1);
    assert_eq!(app.project_path, Some("old.artwork".into()));
}

#[test]
fn another_template_of_the_same_folder_is_not_offered_in_place_of_the_one_chosen() {
    let mut app = ArtworkApp::for_tests();
    let mut mine = crate::template::tests::t16();
    mine.id = "cosmox-t16".into();
    app.templates = vec![mine];
    // Another version: its version changed.
    let mut imported = t16_downloaded("other-version");
    imported.rename("T16 newer").unwrap();
    imported.id = "cosmox-t16".into();
    let copy = TemplateCopy::of_download(&imported);
    app.use_chosen_template("cosmox-t16".into(), copy);
    assert!(app.installed_fingerprint.is_some());
    assert_eq!(app.installed_differs(), None);
    assert!(!app.dirty);
}

#[test]
fn new_project_asks_to_save_before_its_template_is_chosen() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.dirty = true;
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::NewProject)
    });
    assert!(app.confirm_leave.is_some() && app.template_manager.is_none());
}

#[test]
fn the_tour_goes_on_once_what_a_step_asks_is_done() {
    use crate::ui::tour::{Goal, TEMPLATE_ID};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    let goal = |app: &ArtworkApp| app.tour.and_then(|t| t.goal());
    assert_eq!(goal(&app), Some(Goal::Template));
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Template), "not done yet");
    app.doc.template = Some(TEMPLATE_ID.to_owned());
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Variable));
    // A new variable: done; its value as new: not yet; set: done.
    let kind = crate::document::variables::Kind::Length;
    app.doc.variables.push(variables::Variable {
        name: "button".into(),
        value: kind.new_value(),
        formula: None,
    });
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(
        goal(&app),
        Some(Goal::VariableValue),
        "added: on to its value"
    );
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::VariableValue), "not set yet");
    app.doc.variables[0].value = variables::Value::Length(32.0);
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Layer));
}

#[test]
fn back_shows_a_step_done_already_until_what_it_asks_changes() {
    use crate::ui::tour::{Goal, TEMPLATE_ID};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    testing::click(&ctx, tr!("TOUR_NEXT"), |ctx| app.tour_frame(ctx));
    let goal = |app: &ArtworkApp| app.tour.and_then(|t| t.goal());
    app.doc.template = Some(TEMPLATE_ID.to_owned());
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Variable));
    // Back to picking the template, picked already: shown, not passed by.
    testing::click(&ctx, tr!("TOUR_BACK"), |ctx| app.tour_frame(ctx));
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Template), "shown again");
    // No template, then the tour's again: on.
    app.doc.template = None;
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Template));
    app.doc.template = Some(TEMPLATE_ID.to_owned());
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(goal(&app), Some(Goal::Variable));
}

#[test]
fn the_step_picking_the_fits_is_passed_by_when_detect_shapes_asks_for_none() {
    use crate::ui::tour::{Editor, Goal, Running, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.new_template();
    // Detect shapes skipped: no trim line, no choices.
    let mut running = Running::in_editor(Tour::Template, Editor::Template);
    while running.goal() != Some(Goal::ShapesAdded) {
        running.advance();
    }
    app.tour = Some(running);
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_ne!(app.tour.and_then(|t| t.goal()), Some(Goal::ShapesAdded));
}

#[test]
fn a_new_template_during_the_artwork_tour_takes_the_template_tour_the_first_time() {
    use crate::ui::tour::{Running, Seen, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.tours_seen = Seen {
        artwork: true,
        template: false,
    };
    app.tour = Some(Running::new(Tour::Artwork));
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::NewTemplate)
    });
    testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(app.editing.is_some());
    assert!(app.tour.is_some_and(|t| t.tour() == Tour::Template));
    assert!(app.tours_seen.template);
}

#[test]
fn the_tour_opens_the_project_menu_for_its_save_step_and_steps_aside_for_export() {
    use crate::ui::tour::{Running, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let mut running = Running::new(Tour::Artwork);
    while running.menu_entry() != Some(Command::Save) {
        running.advance();
    }
    app.tour = Some(running);
    let mut show = |ctx: &egui::Context| {
        egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
    };
    // The menu opens on the frame after the one asking for it.
    testing::settle(&ctx, &mut show);
    let texts = testing::settle(&ctx, &mut show);
    assert!(texts.iter().any(|(t, _)| t == tr!("SAVE")), "{texts:?}");
    // The Export window open, the tour steps aside: the menu isn't kept open.
    app.export_open = true;
    assert_eq!(app.tour_menu_entry(&ctx), None);
}

#[test]
fn the_tour_template_is_given_only_during_the_tour() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan(&dir);
    assert!(app.tour_template().is_none());
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    let of_tour = app.tour_template().map(|t| t.id);
    assert_eq!(of_tour.as_deref(), Some(crate::ui::tour::TEMPLATE_ID));
}

/// The Template panel's texts.
fn template_panel_texts(ctx: &egui::Context, app: &mut ArtworkApp) -> Vec<String> {
    let texts = testing::settle(ctx, |ctx| {
        egui::Area::new(egui::Id::unique("panel"))
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| app.template_title(ui));
                app.template_panel(ui);
            });
    });
    texts.into_iter().map(|(t, _)| t).collect()
}

#[test]
fn the_template_panel_shows_the_template_its_version_and_whether_it_was_modified() {
    let (mut app, _) = app_with_t16();
    let ctx = egui::Context::default();
    let entry = app.current_entry().unwrap();
    let (name, version) = (entry.full_name(), entry.version.clone().unwrap());
    let texts = template_panel_texts(&ctx, &mut app);
    let has = |texts: &[String], text: &str| texts.iter().any(|t| t == text);
    assert!(
        has(&texts, &name) && has(&texts, &format!("({version})")),
        "{texts:?}"
    );
    assert!(!has(&texts, tr!("TEMPLATE_MODIFIED_MARK")), "{texts:?}");
    // Nothing to choose: a project keeps its template.
    assert!(!has(&texts, tr!("CHOOSE_PROJECT_TEMPLATE")), "{texts:?}");
    // Changed since the project took it.
    app.doc.template_copy.as_mut().unwrap().fingerprint = "other".into();
    let texts = template_panel_texts(&ctx, &mut app);
    assert!(has(&texts, tr!("TEMPLATE_MODIFIED_MARK")), "{texts:?}");
    // Not known in a project of an older version.
    app.doc.template_copy.as_mut().unwrap().taken_fingerprint = None;
    let texts = template_panel_texts(&ctx, &mut app);
    assert!(!has(&texts, tr!("TEMPLATE_MODIFIED_MARK")), "{texts:?}");
}

#[test]
fn a_project_without_a_template_chooses_one_once() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.add_shape(&ctx, ShapeKind::Ellipse);
    app.project_path = Some("old.artwork".into());
    app.history.reset(&app.doc);
    let texts = template_panel_texts(&ctx, &mut app);
    let choose = tr!("CHOOSE_PROJECT_TEMPLATE");
    assert!(texts.iter().any(|t| t == choose), "{texts:?}");
    app.choose_project_template();
    assert_eq!(app.choosing_for(), Some(ChoiceFor::OpenProject));
    // One that can't be used: said in the window, the project as it was.
    app.use_chosen_template("empty".into(), Ok(TemplateCopy::default()));
    assert!(app.template_manager.as_ref().unwrap().error().is_some());
    assert!(app.doc.template.is_none() && app.doc.template_copy.is_none());
    // Given to the project open, which stays.
    let copy = TemplateCopy::of_download(&t16_downloaded("open-project"));
    app.use_chosen_template("cosmox-t16".into(), copy);
    assert!(app.template_manager.is_none() && app.template.is_some());
    assert_eq!(app.doc.layers.len(), 1);
    assert_eq!(app.project_path, Some("old.artwork".into()));
    assert!(app.dirty);
    let texts = template_panel_texts(&ctx, &mut app);
    assert!(!texts.iter().any(|t| t == choose), "{texts:?}");
    // Undo takes it back: one can be chosen again.
    app.history.update(&app.doc, true);
    app.undo();
    assert!(app.doc.template.is_none() && app.can_choose_template());
    assert_eq!(app.doc.layers.len(), 1);
}

#[test]
fn the_choice_of_the_project_s_template_ends_once_it_has_one() {
    let ctx = egui::Context::default();
    let (mut app, _) = app_with_t16();
    let copy = app.doc.template_copy.clone();
    (app.doc.template, app.doc.template_copy) = (None, None);
    app.load_template();
    app.choose_project_template();
    // Redo, say.
    (app.doc.template, app.doc.template_copy) = (Some("cosmox - T16".into()), copy);
    app.load_template();
    testing::frame(&ctx, Vec::new(), |ctx| app.templates_window(ctx));
    assert!(app.template_manager.is_none());
}

#[test]
fn a_project_whose_template_is_missing_keeps_its_page_and_links() {
    use crate::document::variables::Field;
    let (mut app, [x, _]) = app_linked_to_t16();
    let copy = app.doc.template_copy.take().unwrap();
    app.templates.clear();
    app.load_template();
    assert!(app.can_choose_template());
    // Said once: not again when the templates are listed again, as to choose one.
    assert_eq!(app.messages.len(), 1);
    app.messages.clear();
    app.choose_project_template();
    app.rescan_templates();
    assert!(app.messages.is_empty(), "{:?}", app.messages);
    app.close_template_manager();
    app.doc.page = PageSize::A3;
    app.give_template("cosmox - T16".into(), copy);
    assert!(app.template.is_some());
    assert_eq!(app.doc.page, PageSize::A3);
    let layer = app.doc.leaves()[0].layer;
    assert_eq!(layer.bindings.get(&Field::X), Some(&x));
}

#[test]
fn deleting_the_template_of_the_project_leaves_it_its_copy() {
    let dir = std::env::temp_dir().join(format!("artwork-delete-used-{}", std::process::id()));
    let folder = dir.join("mine");
    let files = template::TemplateFiles::read(&crate::template::tests::fixture()).unwrap();
    files.write_into(&folder).unwrap();
    let mut app = ArtworkApp::for_tests();
    app.user_templates_dir = Some(dir.clone());
    app.rescan_templates();
    app.take_template(Some("mine".into()));
    app.ask_delete_installed("mine".into());
    let asked = app.template_dialog.take();
    assert!(matches!(
        asked,
        Some(crate::ui::template::Dialog::Delete { in_use: true, .. })
    ));
    app.delete_template().unwrap();
    assert!(!folder.exists() && app.installed("mine").is_none());
    assert_eq!(app.doc.template.as_deref(), Some("mine"));
    assert!(app.template.is_some() && app.messages.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn help_guided_tour_starts_the_tour() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let mut show = |ctx: &egui::Context| {
        egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
    };
    testing::click(&ctx, tr!("MENU_HELP"), &mut show);
    testing::click(&ctx, tr!("MENU_TOUR"), &mut show);
    assert!(app.tour.is_some());
}

/// Settings kept in memory.
#[derive(Default)]
struct Memory(std::collections::HashMap<String, String>);
impl eframe::Storage for Memory {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn the_tours_taken_are_kept_between_sessions() {
    let mut app = ArtworkApp::for_tests();
    app.tours_seen = crate::ui::tour::Seen::default();
    app.tours_seen.set(crate::ui::tour::Tour::Artwork);
    let mut storage = Memory::default();
    eframe::App::save(&mut app, &mut storage);
    let kept: crate::ui::tour::Seen =
        eframe::get_value(&storage, crate::ui::tour::STORAGE_KEY).unwrap();
    assert!(kept.has(crate::ui::tour::Tour::Artwork));
    assert!(!kept.has(crate::ui::tour::Tour::Template));
}

#[test]
fn the_assistant_settings_are_kept_between_sessions() {
    use crate::assistant::settings::{Provider, Settings};
    let mut app = ArtworkApp::for_tests();
    app.assistant_settings = Settings {
        provider: Some(Provider::Mistral),
        model: "a-model".into(),
        ..Settings::default()
    };
    let mut storage = Memory::default();
    eframe::App::save(&mut app, &mut storage);
    let next = ArtworkApp::with(Some(&storage), Startup::default());
    assert_eq!(next.assistant_settings, app.assistant_settings);
}

#[test]
fn each_goal_of_the_artwork_tour_is_seen_done() {
    use crate::ui::tour::{Goal, Running, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let mut running = Running::new(Tour::Artwork);
    let mut at = |app: &mut ArtworkApp, goal: Goal| {
        while running.goal() != Some(goal) {
            running.advance();
        }
        app.tour = Some(running);
        testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
        assert_eq!(app.tour.and_then(|t| t.goal()), Some(goal), "not done yet");
    };
    let gone = |app: &ArtworkApp, goal: Goal| app.tour.and_then(|t| t.goal()) != Some(goal);
    let again = ctx.clone();
    let step = |app: &mut ArtworkApp| {
        testing::frame(&again, Vec::new(), |ctx| app.tour_frame(ctx));
    };
    // A shape added, in a group: the layer goal.
    at(&mut app, Goal::Layer);
    let kind = crate::document::shape::ShapeKind::Ellipse;
    let mut layer = crate::document::shape::new_layer(1, kind, [0.0, 0.0]);
    app.doc
        .layers
        .push(crate::document::Node::Group(crate::document::Group {
            id: 2,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![],
            element: None,
        }));
    app.doc
        .layers
        .push(crate::document::Node::Layer(Box::new(layer.clone())));
    step(&mut app);
    assert!(gone(&app, Goal::Layer));
    // Its position following a hole of the template: linked, then snapped.
    app.doc.template_points = vec![("b-1".into(), [40.0, 60.0])];
    layer.bindings.insert(variables::Field::X, "b_1_x".into());
    layer
        .bindings
        .insert(variables::Field::Width, "length1".into());
    app.doc.variables.push(variables::Variable {
        name: "length1".into(),
        value: variables::Value::Length(32.0),
        formula: None,
    });
    at(&mut app, Goal::Linked);
    app.doc.layers[1] = crate::document::Node::Layer(Box::new(layer.clone()));
    step(&mut app);
    assert!(gone(&app, Goal::Linked));
    // A step a frame: the next one, already done, on the frame after.
    step(&mut app);
    assert!(gone(&app, Goal::Snapped), "already on a hole");
    // An effect added to it.
    at(&mut app, Goal::Effect);
    let effect: crate::render::effects::EffectInstance =
        serde_json::from_str(r#"{"effect": "drop_shadow"}"#).unwrap();
    if let crate::document::Node::Layer(l) = &mut app.doc.layers[1] {
        l.effects.push(effect);
    }
    step(&mut app);
    assert!(gone(&app, Goal::Effect));
    // Saved, then a PDF exported.
    at(&mut app, Goal::Saved);
    app.project_path = Some("test.artwork".into());
    app.dirty = false;
    step(&mut app);
    assert!(gone(&app, Goal::Saved));
    at(&mut app, Goal::ExportedPdf);
    app.tour_exported_pdf = true;
    // A new step forgets it: the flag is set after the step began.
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
}

#[test]
fn the_naming_step_goes_on_once_both_fields_hold_what_it_asks() {
    use crate::ui::tour::{Editor, Goal, Running, Tour};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.new_template();
    let mut running = Running::in_editor(Tour::Template, Editor::Template);
    running.advance();
    app.tour = Some(running);
    let show = |app: &mut ArtworkApp, events: Vec<egui::Event>| {
        testing::frame(&ctx, events, |ctx| {
            egui::Area::new(egui::Id::unique("properties"))
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(400.0);
                    app.template_settings_panel(ui);
                });
            app.tour_frame(ctx);
        })
    };
    let click = |app: &mut ArtworkApp, at: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        show(app, vec![egui::Event::PointerMoved(at), button(true)]);
        show(app, vec![button(false)]);
    };
    let goal = |app: &ArtworkApp| app.tour.and_then(|t| t.goal());
    show(&mut app, Vec::new());
    let texts = show(&mut app, Vec::new());
    // Each field: the first text drawn after its label (its text, empty, or its hint),
    // in its middle.
    let field = |label: &str| {
        let at = texts.iter().position(|(t, _)| t == label).unwrap();
        let text = texts[at + 1].1;
        egui::pos2(text.left() + 60.0, text.center().y)
    };
    let (name, description) = (
        field(tr!("TEMPLATE_NAME")),
        field(tr!("TEMPLATE_DESCRIPTION")),
    );
    // The card says what to type.
    let (asked_name, asked_description) = (
        tr!("TOUR_TEMPLATE_NAME_VALUE"),
        tr!("TOUR_TEMPLATE_DESCRIPTION_VALUE"),
    );
    for asked in [asked_name, asked_description] {
        assert!(
            texts.iter().any(|(t, _)| t == asked),
            "the card says {asked}"
        );
    }
    // Something else typed: not on.
    click(&mut app, name);
    show(&mut app, vec![egui::Event::Text("My panel".into())]);
    click(&mut app, description);
    show(&mut app, vec![egui::Event::Text("Fight stick".into())]);
    show(&mut app, Vec::new());
    assert_eq!(goal(&app), Some(Goal::Named), "not what it asks");
    // What it asks, the description still being typed (no Enter): on.
    let select_all = egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    };
    click(&mut app, name);
    show(&mut app, vec![select_all.clone()]);
    show(&mut app, vec![egui::Event::Text(asked_name.into())]);
    show(&mut app, Vec::new());
    assert_eq!(goal(&app), Some(Goal::Named), "the description is not yet");
    click(&mut app, description);
    show(&mut app, vec![select_all]);
    show(&mut app, vec![egui::Event::Text(asked_description.into())]);
    show(&mut app, Vec::new());
    let config = crate::template::edit::config(&app.doc).unwrap();
    assert_eq!(config.name.as_deref(), Some(asked_name));
    assert_eq!(config.description.as_deref(), Some(asked_description));
    assert_eq!(goal(&app), Some(Goal::Reference));
    // The step gone on, the field left: the keys are no longer typed in it.
    show(&mut app, Vec::new());
    assert_eq!(ctx.memory(|m| m.focused()), None, "the field left");
}

#[test]
fn the_name_and_description_the_tour_asks_for_are_filled_in_by_a_click() {
    use crate::ui::tour::{Editor, Goal, Running, Tour, asked_name};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.new_template();
    app.dirty = false;
    let mut running = Running::in_editor(Tour::Template, Editor::Template);
    running.advance();
    app.tour = Some(running);
    let (name, description) = asked_name();
    let config = |app: &ArtworkApp| {
        let config = crate::template::edit::config(&app.doc).unwrap();
        (config.name.clone(), config.description.clone())
    };
    // At an end of its text: in the middle of a line, or over two of them, its box holds more
    // than its words.
    let click = |app: &mut ArtworkApp, text: &str, end: fn(egui::Rect) -> egui::Pos2| {
        let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
        let rect = texts.iter().find(|(t, _)| t == text).unwrap().1;
        let at = end(rect.shrink(5.0));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let press = vec![egui::Event::PointerMoved(at), button(true)];
        testing::frame(&ctx, press, |ctx| app.tour_frame(ctx));
        testing::frame(&ctx, vec![button(false)], |ctx| app.tour_frame(ctx));
    };
    let before = config(&app);
    click(&mut app, description, |r| r.left_bottom());
    assert_eq!(config(&app), (before.0, Some(description.to_owned())));
    assert!(app.dirty);
    assert_eq!(app.tour_goal(), Some(Goal::Named), "the name is not yet");
    click(&mut app, name, |r| r.right_bottom());
    let both = (Some(name.to_owned()), Some(description.to_owned()));
    assert_eq!(config(&app), both);
    // Both filled in: on.
    testing::frame(&ctx, Vec::new(), |ctx| app.tour_frame(ctx));
    assert_eq!(app.tour_goal(), Some(Goal::Reference));
}

#[test]
fn the_export_and_print_windows_open_in_the_middle_of_the_window() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));
    let rect = |id: &str| ctx.memory(|m| m.area_rect(egui::Id::unique(id))).unwrap();
    let centered = |r: egui::Rect| (r.center() - screen.center()).length() < 2.0;
    app.open_export();
    for _ in 0..3 {
        testing::frame(&ctx, Vec::new(), |ctx| app.export_window(ctx));
    }
    let export = rect("export_window");
    assert!(centered(export), "{export:?}");
    // Dragged by its title, then closed and opened again: back in the middle.
    let texts = testing::frame(&ctx, Vec::new(), |ctx| app.export_window(ctx));
    let title = (texts.iter().find(|(t, _)| t == tr!("EXPORT_WINDOW_TITLE")))
        .unwrap()
        .1
        .center();
    let to = title - egui::vec2(150.0, 100.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    for events in [
        vec![egui::Event::PointerMoved(title), button(title, true)],
        vec![egui::Event::PointerMoved(title - egui::vec2(10.0, 10.0))],
        vec![egui::Event::PointerMoved(to)],
        vec![button(to, false)],
        vec![],
    ] {
        testing::frame(&ctx, events, |ctx| app.export_window(ctx));
    }
    assert!(!centered(rect("export_window")), "moved");
    app.export_open = false;
    testing::frame(&ctx, Vec::new(), |ctx| app.export_window(ctx));
    app.open_export();
    for _ in 0..2 {
        testing::frame(&ctx, Vec::new(), |ctx| app.export_window(ctx));
    }
    assert!(
        centered(rect("export_window")),
        "{:?}",
        rect("export_window")
    );
    app.open_print();
    for _ in 0..3 {
        testing::frame(&ctx, Vec::new(), |ctx| app.print_window(ctx));
    }
    assert!(centered(rect("print_window")), "{:?}", rect("print_window"));
}

#[test]
fn the_page_shows_the_settings_its_fill_has() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let shown = |app: &mut ArtworkApp| {
        let mut texts = Vec::new();
        for _ in 0..2 {
            texts = testing::frame(&ctx, Vec::new(), |ctx| {
                egui::Window::new("page").show(ctx, |ui| app.page_panel(ui));
            });
        }
        texts.iter().any(|(t, _)| t == tr!("GRADIENT_ANGLE"))
    };
    assert!(!shown(&mut app), "one color has none");
    app.doc.background_gradient = Some(crate::document::gradient::Gradient::from_color([
        0, 0, 0, 255,
    ]));
    assert!(shown(&mut app));
}

#[cfg(not(windows))]
#[test]
fn borderless_is_picked_only_where_the_printer_offers_it() {
    use crate::export::printing::{BorderlessPapers, Paper, Printers};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.doc.page = crate::document::PageSize::A4;
    app.print_open = true;
    app.output_opened = true;
    app.printers = Some(Printers {
        names: vec!["office".into()],
        default: None,
    });
    app.print_to.printer = "office".into();
    let papers = "PageSize/Media Size: *A4 A4.Borderless A5";
    app.borderless_papers = Some(BorderlessPapers::known("office", papers));
    let click = |app: &mut ArtworkApp| {
        for _ in 0..3 {
            testing::frame(&ctx, Vec::new(), |ctx| app.print_window(ctx));
        }
        let texts = testing::frame(&ctx, Vec::new(), |ctx| app.print_window(ctx));
        let pos = (texts.iter().find(|(t, _)| t == tr!("PRINT_BORDERLESS")))
            .unwrap()
            .1
            .center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        for events in [
            vec![egui::Event::PointerMoved(pos)],
            vec![button(true)],
            vec![button(false)],
        ] {
            testing::frame(&ctx, events, |ctx| app.print_window(ctx));
        }
    };
    let borderless = |app: &ArtworkApp| {
        let paper = Paper::of(&app.doc, &app.export_settings);
        app.print_destination(&paper).borderless
    };
    assert!(!borderless(&app), "off by default");
    click(&mut app);
    assert!(borderless(&app));

    // On a paper without it: not sent, and a click changes nothing.
    app.doc.page = crate::document::PageSize::A5;
    assert!(!borderless(&app));
    click(&mut app);
    app.doc.page = crate::document::PageSize::A4;
    assert!(borderless(&app), "kept for a paper that has it");

    // Asked again: no print until CUPS answers, or it would have margins, unless
    // Borderless is unchecked.
    let ready = |app: &mut ArtworkApp| {
        let mut ready = false;
        testing::frame(&ctx, Vec::new(), |ctx| {
            egui::Window::new("controls").show(ctx, |ui| ready = app.print_controls(ui));
        });
        ready
    };
    assert!(ready(&mut app));
    app.borderless_papers = Some(BorderlessPapers::waiting("office"));
    assert!(!ready(&mut app));
    click(&mut app);
    assert!(!app.print_to.borderless);
    assert!(ready(&mut app));
    app.print_to.borderless = true;
    app.borderless_papers = Some(BorderlessPapers::known("office", papers));
    assert!(ready(&mut app) && borderless(&app));

    // Another printer's papers don't count.
    app.print_to.printer = "home".into();
    assert!(!borderless(&app));
}

#[test]
fn a_new_template_unfolds_template_properties_for_its_name() {
    let mut app = ArtworkApp::for_tests();
    app.panels = crate::ui::panels::Layout::default();
    assert!(
        app.panels.is_folded(PanelId::TemplateSettings),
        "folded by default"
    );
    app.new_template();
    assert!(app.panels.is_open(PanelId::TemplateSettings));
    assert!(!app.panels.is_folded(PanelId::TemplateSettings));
}

#[test]
fn the_page_panel_lists_the_page_sizes_preferred() {
    use crate::document::{PagePresets, PageSize};
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.doc.page = PageSize::A4;
    let listed = |app: &mut ArtworkApp| {
        let show = |app: &mut ArtworkApp, ctx: &egui::Context| {
            egui::Area::new(egui::Id::unique("page_panel"))
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_width(300.0);
                    app.page_panel(ui);
                });
        };
        // The list opened from the size shown.
        testing::click(&ctx, &PageSize::A4.label([0.0; 2]), |ctx| show(app, ctx));
        let texts = testing::settle(&ctx, |ctx| show(app, ctx));
        testing::escape(&ctx, |ctx| show(app, ctx));
        (PageSize::ALL.into_iter())
            .filter(|p| {
                let label = p.label(app.doc.custom_page_mm);
                texts.iter().filter(|(t, _)| *t == label).count() >= 1
            })
            .collect::<Vec<_>>()
    };
    // A sizes by default.
    let a_sizes = [
        PageSize::A5,
        PageSize::A4,
        PageSize::A3,
        PageSize::A2,
        PageSize::Custom,
    ];
    assert_eq!(listed(&mut app), a_sizes);
    app.page_presets = PagePresets::Both;
    assert_eq!(listed(&mut app), PageSize::ALL);
}

#[test]
fn snap_to_other_items_is_a_command_that_toggles_it() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    assert!(app.canvas.snap_to_items);
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::SnapToItems)
    });
    assert!(!app.canvas.snap_to_items);
    assert_eq!(Command::SnapToItems.label(), tr!("SNAP_TO_ITEMS"));
}

#[test]
fn closing_a_template_while_a_variable_is_typed_asks_to_save_it() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    let mut doc = crate::template::edit::new_document(Default::default());
    doc.variables.push(variables::Variable {
        name: "length1".into(),
        value: variables::Value::Length(32.25),
        formula: None,
    });
    app.start_template_editing(None, None, None, doc);
    app.panels.reveal(PanelId::Variables);
    let mut eframe = eframe::Frame::_new_kittest();
    let mut show = |app: &mut ArtworkApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 2400.0),
            )),
            max_texture_side: Some(8192),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut eframe));
        out.textures_delta.clear();
        (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()).center(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for _ in 0..3 {
        show(&mut app, Vec::new());
    }
    assert!(!app.dirty, "just opened");
    let texts = show(&mut app, Vec::new());
    let at = |text: &str| {
        (texts.iter().find(|(t, _)| t == text))
            .unwrap_or_else(|| panic!("{text:?} not drawn in {texts:?}"))
            .1
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    let (value, close) = (at("32.25"), at(tr!("CLOSE_TEMPLATE")));
    show(
        &mut app,
        vec![egui::Event::PointerMoved(value), button(value, true)],
    );
    show(&mut app, vec![button(value, false)]);
    show(&mut app, Vec::new());
    assert!(!app.dirty, "a field entered is no change");
    show(&mut app, vec![egui::Event::Text("45".into())]);
    show(&mut app, Vec::new());
    assert_eq!(app.doc.variables[0].value, variables::Value::Length(45.0));
    // Straight from the field to Close: no Enter, no click elsewhere.
    show(
        &mut app,
        vec![egui::Event::PointerMoved(close), button(close, true)],
    );
    show(&mut app, vec![button(close, false)]);
    assert!(
        app.editing.as_ref().is_some_and(|e| e.confirm_end),
        "asked whether to save"
    );
}

#[test]
fn the_checklist_is_not_in_the_panels_menu() {
    let mut app = app_with_t16().0;
    app.start_template_editing(None, None, None, Document::default());
    let ctx = egui::Context::default();
    let texts = testing::settle(&ctx, |ctx| {
        egui::Area::new(egui::Id::unique("menu")).show(ctx, |ui| app.panels_menu(ui));
    });
    let has = |id: PanelId| texts.iter().any(|(t, _)| t == id.title());
    assert!(has(PanelId::Variables) && has(PanelId::TemplateSettings));
    assert!(!has(PanelId::TemplateCheck), "{texts:?}");
}

#[test]
fn esc_cancels_the_export_and_print_windows_but_not_from_a_field_or_a_dialog() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.open_export();
    testing::escape(&ctx, |ctx| app.cancel_output_on_escape(ctx, true));
    assert!(app.export_open, "the field's");
    let modal = |ctx: &egui::Context| {
        dialog(ctx, "over").show(ctx, |ui| ui.label("Over it"));
    };
    for _ in 0..2 {
        testing::frame(&ctx, Vec::new(), modal);
    }
    testing::escape(&ctx, |ctx| {
        app.cancel_output_on_escape(ctx, false);
        modal(ctx);
    });
    assert!(app.export_open, "the dialog's");
    for _ in 0..2 {
        testing::frame(&ctx, Vec::new(), |_| {});
    }
    testing::escape(&ctx, |ctx| {
        app.cancel_output_on_escape(ctx, false);
        assert!(!ctx.input(|i| i.key_pressed(egui::Key::Escape)), "taken");
    });
    assert!(!app.export_open);
    app.open_print();
    testing::escape(&ctx, |ctx| app.cancel_output_on_escape(ctx, false));
    assert!(!app.print_open);
}

#[test]
fn the_export_window_s_buttons_are_level_with_the_preview_s_bottom() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.open_export();
    let mut texts = Vec::new();
    for _ in 0..4 {
        texts = testing::frame(&ctx, Vec::new(), |ctx| {
            app.update_export_preview(ctx);
            app.export_window(ctx);
        });
    }
    let window = ctx
        .memory(|m| m.area_rect(egui::Id::unique("export_window")))
        .unwrap();
    let button = (texts.iter().find(|(t, _)| t == tr!("START_EXPORT")))
        .unwrap()
        .1;
    let below = window.bottom() - button.bottom();
    let margin = f32::from(DIALOG_MARGIN);
    assert!((margin..margin + 8.0).contains(&below), "{below}");
}

#[test]
fn esc_that_leaves_a_field_keeps_the_export_window_open() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.open_export();
    let mut eframe = eframe::Frame::_new_kittest();
    let field = egui::Id::unique("typed-in");
    let mut text = String::new();
    let mut show = |app: &mut ArtworkApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            max_texture_side: Some(8192),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            eframe::App::ui(app, ui, &mut eframe);
            egui::Area::new(egui::Id::unique("over")).show(ui.ctx(), |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id(field));
            });
        });
        out.textures_delta.clear();
    };
    let escape = || {
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }]
    };
    show(&mut app, Vec::new());
    ctx.memory_mut(|m| m.request_focus(field));
    show(&mut app, Vec::new());
    assert!(ctx.memory(|m| m.has_focus(field)));
    show(&mut app, escape());
    assert!(!ctx.memory(|m| m.has_focus(field)), "left");
    assert!(app.export_open, "the field's Esc");
    show(&mut app, escape());
    assert!(!app.export_open, "the window's Esc");
}

#[test]
fn a_tall_page_s_preview_leaves_the_export_window_s_buttons_on_screen() {
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.doc.page = PageSize::Custom;
    app.doc.custom_page_mm = [200.0, 600.0];
    app.doc.orientation = Orientation::Portrait;
    assert_eq!(app.doc.page_mm(), [200.0, 600.0]);
    app.open_export();
    let mut texts = Vec::new();
    for _ in 0..4 {
        texts = testing::frame(&ctx, Vec::new(), |ctx| {
            app.update_export_preview(ctx);
            app.export_window(ctx);
        });
    }
    let window = ctx
        .memory(|m| m.area_rect(egui::Id::unique("export_window")))
        .unwrap();
    assert!(
        window.top() >= 0.0 && window.bottom() <= 900.0,
        "{window:?}"
    );
    let button = (texts.iter().find(|(t, _)| t == tr!("START_EXPORT")))
        .unwrap()
        .1;
    assert!(button.bottom() < window.bottom(), "{button:?}");
}

#[test]
fn a_template_without_the_hole_a_layer_follows_says_the_link_is_lost() {
    let ctx = egui::Context::default();
    let (mut app, _) = app_with_t16();
    app.add_shape(&ctx, ShapeKind::Ellipse);
    let points = |t: &Template| -> Vec<(String, P2)> {
        t.elements.iter().flat_map(|e| e.points.clone()).collect()
    };
    let (id, _) = points(app.template.as_ref().unwrap())[0].clone();
    let [x, _] = variables::point_names(&id);
    let layer = app.doc.leaves()[0].layer.id;
    let layer = app.doc.layer_mut(layer).unwrap();
    layer.name = "Logo".into();
    layer.bindings.insert(variables::Field::X, x.clone());
    let old = app.template.as_ref().unwrap();
    let lost = |new: &Template| super::project_template::links_lost(&app.doc, Some(old), new, &[]);
    assert!(lost(old).is_empty());
    let mut new = old.clone();
    for e in &mut new.elements {
        e.points.retain(|(p, _)| *p != id);
    }
    assert_eq!(lost(&new), [format!("Logo: {x}")]);
}

/// The left side with its panels, as the app draws it.
fn left_side(app: &mut ArtworkApp, ui: &mut egui::Ui) {
    let mut panels = std::mem::take(&mut app.panels);
    panels.begin_frame(ui.max_rect());
    panels.show_dock(ui, crate::ui::panels::Side::Left, app);
    app.panels = panels;
}

#[test]
fn the_template_is_the_title_of_its_panel_which_folds_and_edits_it() {
    let (mut app, _) = app_with_t16();
    let ctx = egui::Context::default();
    let frame = |app: &mut ArtworkApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| left_side(app, ui));
        out.textures_delta.clear();
        (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let click = |app: &mut ArtworkApp, pos: egui::Pos2| {
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(app, vec![button]);
        }
        frame(app, Vec::new())
    };
    let name = app.current_entry().unwrap().full_name();
    let shown = click(&mut app, egui::pos2(900.0, 600.0));
    let find = |shown: &[(String, egui::Rect)], text: &str| {
        shown.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    };
    let title = find(&shown, &name).expect("the title");
    // In place of the panel's name, above the others.
    let page = find(&shown, PanelId::Page.title()).unwrap();
    assert!(title.top() < page.top());
    let named =
        |(t, r): &(String, egui::Rect)| t == PanelId::Template.title() && r.top() < page.top();
    assert!(!shown.iter().any(named), "{shown:?}");
    assert!(!app.panels.is_folded(PanelId::Template));
    click(&mut app, title.center());
    assert!(app.panels.is_folded(PanelId::Template));
    // Edit, at the right, where the others have their menu.
    let side = app.panels.docked_width(crate::ui::panels::Side::Left);
    click(&mut app, egui::pos2(side - 18.0, title.center().y));
    assert!(matches!(
        app.template_dialog,
        Some(crate::ui::template::Dialog::Edit { .. })
    ));
    assert!(app.panels.is_folded(PanelId::Template), "still folded");
}

/// Draws the left side with its panels, to look at the Template panel's title:
/// `LEFT_SIDE=out.png cargo test left_side_preview -- --ignored`.
#[test]
#[ignore]
fn left_side_preview() {
    let Ok(path) = std::env::var("LEFT_SIDE") else {
        return;
    };
    let (mut app, _) = app_with_t16();
    app.doc.template_copy.as_mut().unwrap().fingerprint = "other".into();
    let app = std::cell::RefCell::new(app);
    crate::ui::preview::render(&path, egui::vec2(420.0, 420.0), |ui| {
        left_side(&mut app.borrow_mut(), ui);
    });
}

#[test]
fn only_its_window_works_while_a_template_is_chosen() {
    let ctx = egui::Context::default();
    let mut app = choosing_app(&ctx);
    let window = |app: &mut ArtworkApp, events: Vec<egui::Event>| {
        testing::frame(&ctx, events, |ctx| {
            app.shortcuts(ctx);
            egui::Area::new(egui::Id::unique("menus")).show(ctx, |ui| app.menu_bar(ui));
            app.templates_window(ctx);
        });
    };
    let click = |app: &mut ArtworkApp| {
        let pos = egui::pos2(8.0, 8.0);
        window(app, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            window(app, vec![button]);
        }
        window(app, Vec::new());
    };
    window(&mut app, Vec::new());
    window(&mut app, Vec::new());
    // The menu bar, beside the window.
    click(&mut app);
    assert!(app.choosing_template(), "closed by a click beside it");
    assert!(!egui::Popup::is_any_open(&ctx), "a menu opened");
    // The shortcuts, on the project behind it.
    for command in [
        Command::Preferences,
        Command::OpenProject,
        Command::Undo,
        Command::ManageTemplates,
        Command::Tour,
    ] {
        app.run_command(&ctx, command);
    }
    window(&mut app, vec![egui::Event::Paste("text".into())]);
    assert!(app.choosing_template() && app.preferences.is_none() && app.tour.is_none());
    assert!(!app.browser.is_open() && app.confirm_leave.is_none());
    assert_eq!(app.doc.layers.len(), 1);
    // Files dropped, and the panels, in windows of their own too.
    let svg = std::env::temp_dir().join(format!("artwork-choosing-{}.svg", std::process::id()));
    let shape = "<svg xmlns='http://www.w3.org/2000/svg' width='9mm' height='9mm' \
                 viewBox='0 0 9 9'><rect width='9' height='9'/></svg>";
    std::fs::write(&svg, shape).unwrap();
    app.add_dropped(&ctx, vec![svg.clone()]);
    assert_eq!(app.doc.layers.len(), 1);
    let mut enabled = true;
    testing::frame(&ctx, Vec::new(), |ctx| {
        egui::Area::new(egui::Id::unique("panel")).show(ctx, |ui| {
            crate::ui::panels::Contents::contents(&mut app, ui, PanelId::Page);
            enabled = ui.is_enabled();
        });
    });
    assert!(!enabled, "the panels");
    // Managing the templates, a click beside the window closes it, as other windows.
    app.template_manager = Some(crate::ui::template_manager::Manager::for_tests(
        &app.templates,
    ));
    window(&mut app, Vec::new());
    window(&mut app, Vec::new());
    click(&mut app);
    assert!(app.template_manager.is_none());
    // Files can be dropped again.
    app.add_dropped(&ctx, vec![svg.clone()]);
    std::fs::remove_file(&svg).ok();
    assert_eq!(app.doc.layers.len(), 2);
}
