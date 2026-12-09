use super::dialogs::DIALOG_MARGIN;
use super::file::{project_save_path, template_archive_path};
use super::project_template::{
    compare_bar_body, problem_color, problems_tooltip, template_differs_body,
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
fn changing_the_template_asks_first_when_layers_follow_it() {
    let mut app = ArtworkApp::for_tests();
    app.user_templates_dir = Some(crate::template::tests::fixtures_dir());
    let ctx = egui::Context::default();
    let focus = vec![egui::Event::WindowFocused(true)];
    testing::frame(&ctx, focus, |ctx| app.rescan_on_focus(ctx));
    // Nothing follows the template: changed at once.
    app.change_template(Some("cosmox - T16".into()));
    assert_eq!(app.doc.template.as_deref(), Some("cosmox - T16"));
    assert!(app.ask_template_change.is_none());
    // A layer linked to one of its shapes: asked first, the template kept meanwhile.
    let mut layer = crate::document::shape::new_layer(
        1,
        crate::document::shape::ShapeKind::Ellipse,
        [0.0, 0.0],
    );
    (layer.bindings).insert(crate::document::variables::Field::X, "b_1_x".into());
    app.doc
        .layers
        .push(crate::document::Node::Layer(Box::new(layer)));
    app.doc.template_points = vec![("b-1".into(), [40.0, 60.0])];
    app.change_template(None);
    assert_eq!(app.doc.template.as_deref(), Some("cosmox - T16"));
    assert_eq!(app.ask_template_change, Some(None));
    // The popup says how many follow it; Cancel keeps the template.
    let texts = testing::settle(&ctx, |ctx| app.template_change_modal(ctx));
    let layers = tr_n!("CHANGE_TEMPLATE_LAYERS", 1);
    assert!(texts.iter().any(|(t, _)| *t == layers), "{texts:?}");
    testing::click(&ctx, tr!("CANCEL"), |ctx| app.template_change_modal(ctx));
    assert!(app.ask_template_change.is_none());
    assert_eq!(app.doc.template.as_deref(), Some("cosmox - T16"));
    // Change template changes it.
    app.change_template(None);
    let button = tr!("CHANGE_TEMPLATE_BUTTON");
    testing::click(&ctx, button, |ctx| app.template_change_modal(ctx));
    assert!(app.ask_template_change.is_none());
    assert_eq!(app.doc.template, None);
    // Picking the template in use again asks nothing.
    app.change_template(None);
    assert!(app.ask_template_change.is_none());
    // A change asked about is dropped when the project's template is replaced meanwhile
    // (another project opened, an undo).
    app.ask_template_change = Some(Some("cosmox - T16".into()));
    app.load_template();
    assert!(app.ask_template_change.is_none());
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
fn an_image_layer_is_decoded_into_its_pixmaps_and_texture() {
    let dir = std::env::temp_dir().join(format!("artwork-load-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("image.png");
    image::RgbaImage::from_pixel(40, 10, image::Rgba([0, 128, 255, 255]))
        .save(&file)
        .unwrap();
    let mut layer = Layer::new(1, "Image".to_owned(), file);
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
    let mut layer = Layer::new(1, "Reference".to_owned(), file);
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

/// Draws the template selector with its list open, to look at it:
/// `TEMPLATE_SELECTOR_PREVIEW=out.png cargo test template_selector_preview -- --ignored`.
#[test]
#[ignore]
fn template_selector_preview() {
    let Ok(path) = std::env::var("TEMPLATE_SELECTOR_PREVIEW") else {
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let mut templates = template::scan(&dir);
    // One of each origin, to see their marks; the project's own one chosen.
    if let Some(last) = templates.last_mut() {
        last.origin = template::Origin::User;
    }
    if let Some(first) = templates.first_mut() {
        first.origin = template::Origin::Project;
    }
    let chosen = templates.first().map(|t| t.id.clone());
    crate::ui::preview::render(&path, egui::vec2(320.0, 200.0), |ui| {
        ui.set_width(300.0);
        let (_, field) = template_selector(ui, "Cosmox - T16 (1.0)", &templates, &chosen);
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&field));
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
            compare_bar_body(ui);
        });
    });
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
            .show(ui, |ui| {
                template_differs_body(ui, "Cosmox - T16", "1.0", "1.1")
            });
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
                            ui.add_space(10.0);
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
fn each_origin_has_its_mark_and_none_an_empty_space_as_wide() {
    let ctx = egui::Context::default();
    let mut widths = Vec::new();
    // Twice: the provided template's icon is loaded once, then kept.
    for _ in 0..2 {
        widths.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for origin in [
                None,
                Some(template::Origin::Provided),
                Some(template::Origin::Installed),
                Some(template::Origin::User),
                Some(template::Origin::Project),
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
fn each_editor_takes_its_guided_tour_once_by_itself_and_again_from_help() {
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
    // Editing a template ends the artwork editor's tour and takes the template editor's.
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    assert!(app.tour.is_some());
    app.start_template_editing(None, None, None, Document::default());
    let texts = testing::settle(&ctx, |ctx| app.tour_frame(ctx));
    assert!(
        texts
            .iter()
            .any(|(t, _)| t == tr!("TOUR_TEMPLATE_EDITOR_TITLE"))
    );
    assert!(app.tours_seen.template);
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
fn the_tour_opens_the_file_menu_for_its_save_step_and_steps_aside_for_export() {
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
    assert!(!app.tour_opens_file_menu(&ctx));
}

#[test]
fn the_tour_template_is_listed_only_during_the_tour_and_then_alone() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan(&dir);
    let ids = |app: &ArtworkApp| -> Vec<String> {
        app.listed_templates().into_iter().map(|t| t.id).collect()
    };
    let tour_id = crate::ui::tour::TEMPLATE_ID.to_owned();
    assert!(app.templates.iter().any(|t| t.id == tour_id), "provided");
    assert!(!ids(&app).contains(&tour_id) && !ids(&app).is_empty());
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    assert_eq!(ids(&app), vec![tour_id]);
}

#[test]
fn the_tour_template_alone_is_offered_everywhere_templates_are_listed_during_the_tour() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let ctx = egui::Context::default();
    let mut app = ArtworkApp::for_tests();
    app.templates = template::scan(&dir);
    testing::frame(&ctx, Vec::new(), |ctx| app.run_command(ctx, Command::Tour));
    // The Template panel's list: the tour's template alone.
    let texts = testing::settle(&ctx, |ctx| {
        egui::Area::new(egui::Id::unique("panel")).show(ctx, |ui| app.template_panel(ui));
    });
    assert!(!texts.is_empty());
    // The manager, opened and listed again: the same.
    testing::frame(&ctx, Vec::new(), |ctx| {
        app.run_command(ctx, Command::ManageTemplates)
    });
    assert!(app.template_manager.is_some());
    app.rescan_templates();
    // The question before deleting the template in use offers no other template then.
    app.ask_delete_template();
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

#[test]
fn the_tours_taken_are_kept_between_sessions() {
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
