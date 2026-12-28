//! The Reference section of the template editor's Template properties panel: the
//! template's reference, whether it shows, its place, size, turn and opacity, and what acts on it.
//! The reference isn't picked on the canvas: it is set here only.

use super::*;

/// The rotation field's width: room for "-180.0", the longest angle.
const ROTATION_WIDTH: f32 = 56.0;

/// The Reference section: a switch showing or hiding it at the right of its header, its file when missing, opacity, position (then
/// buttons lining it up with the page's edges and middle, and one centering the panel
/// found on it),
/// size (its aspect kept) and rotation (then a button straightening it), then a row of buttons
/// mirroring it and one fixing its perspective, laid out in `grid`, then Choose / Remove; a note
/// with a Choose button when there is none. Set scale is in the canvas' tool bar, Detect
/// shapes and Import shapes in the Elements panel's toolbar.
pub fn reference_section(
    ui: &mut Ui,
    doc: &mut Document,
    state: &LayersPanel,
    grid: egui::Grid,
) -> LayersOutput {
    let mut out = LayersOutput::default();
    let choose_hint = state.hint(
        tr!("CHOOSE_TEMPLATE_REFERENCE_HINT"),
        Command::ChooseReference,
    );
    let mut shown = crate::template::edit::reference(doc).map(|l| l.visible);
    let mut switched = false;
    section(
        ui,
        "template_reference",
        RichText::new(tr!("TEMPLATE_REFERENCE_TITLE")).strong(),
        |ui| {
            if let Some(shown) = &mut shown {
                let hint = tr!("TEMPLATE_REFERENCE_SHOWN_HINT");
                switched = crate::ui::switch::switch(ui, shown, hint)
                    .on_hover_text(hint)
                    .changed();
            }
            false
        },
        |ui| {
            let id = crate::template::edit::reference(doc).map(|l| l.id);
            let page = doc.page_mm();
            let Some(layer) = id.and_then(|id| doc.layer_mut(id)) else {
                ui.add_space(BLOCK_GAP);
                crate::ui::callout::callout_with(
                    ui,
                    crate::ui::callout::Tone::Info,
                    tr!("NO_TEMPLATE_REFERENCE"),
                    |ui| {
                        let choose = ui
                            .button(tr!("CHOOSE_TEMPLATE_REFERENCE_BUTTON"))
                            .on_hover_text(&choose_hint);
                        // The template tour's step choosing the reference points here.
                        let anchor = crate::ui::tour::Anchor::ChooseReference;
                        crate::ui::tour::mark_scrolled(ui, anchor, choose.rect);
                        out.choose_reference |= choose.clicked();
                    },
                );
                return;
            };
            // Why nothing shows, whatever the switch says.
            if layer.broken {
                let path = layer.source.display().to_string();
                let text = tr!("LAYER_FILE_MISSING", path = path);
                ui.add_space(BLOCK_GAP);
                crate::ui::callout::callout(ui, crate::ui::callout::Tone::Error, &text);
                ui.add_space(BLOCK_GAP);
            }
            grid.show(ui, |ui| {
                ui.label(tr!("OPACITY"));
                out.changed |=
                    crate::ui::slider::add(ui, &mut layer.opacity, 0.0..=1.0, Some(2)).changed();
                ui.end_row();

                ui.label(tr!("LAYER_POSITION"));
                ui.horizontal(|ui| {
                    let [x, y] = &mut layer.transform.center;
                    for (prefix, v) in [("x", x), ("y", y)] {
                        out.changed |= prefixed(ui, prefix, |ui| {
                            mm_field(ui, |ui, fine| {
                                ui.add(mm_value(DragValue::new(v), f32::NEG_INFINITY, fine))
                            })
                        })
                        .changed();
                    }
                    unit(ui, "mm");
                    // Back to where it was last saved; nothing to go back to for a file
                    // chosen since.
                    let saved = (state.saved_reference.as_ref())
                        .filter(|s| s.id == layer.id)
                        .map(|s| s.center);
                    let now = layer.transform.center;
                    let differs = saved.is_some_and(|s| {
                        (s[0] - now[0]).abs() > 0.005 || (s[1] - now[1]).abs() > 0.005
                    });
                    let tip = match saved {
                        Some(s) if differs => tr!(
                            "TEMPLATE_REFERENCE_RESET_POSITION_HINT",
                            x = format!("{:.2}", s[0]),
                            y = format!("{:.2}", s[1])
                        ),
                        Some(_) => tr!("TEMPLATE_REFERENCE_POSITION_IS_SAVED").to_owned(),
                        None => tr!("TEMPLATE_REFERENCE_POSITION_NOT_SAVED").to_owned(),
                    };
                    if field_icon(ui, Tool::Reset, differs, &tip).clicked()
                        && let Some(s) = saved.filter(|_| differs)
                    {
                        layer.transform.center = s;
                        out.changed = true;
                    }
                });
                ui.end_row();

                // Lined up with the page's edges or middle, as drawn (turned): a row of
                // its own, as the panel may be too narrow for them after the position.
                ui.label(tr!("TEMPLATE_REFERENCE_ALIGN"));
                ui.horizontal(|ui| {
                    for a in Align::ALL {
                        if tool_button(ui, Tool::Align(a), true, a.tip()) {
                            out.changed |= align_reference(layer, a, page);
                        }
                    }
                    // By the panel found on it, not the image's edges: an image whose
                    // margins around the panel differ.
                    ui.separator();
                    let hint = tr!("CENTER_TEMPLATE_PANEL_HINT");
                    let can = !layer.broken && !state.shapes_busy;
                    out.center_panel |= tool_button(ui, Tool::CenterPanel, can, hint);
                });
                ui.end_row();

                // Its aspect kept: a drawing or a photo isn't stretched.
                ui.label(tr!("LAYER_SIZE"));
                ui.horizontal(|ui| {
                    let [px_w, px_h] = layer.size_px.map(|v| v.max(1) as f32);
                    let [mut w, mut h] = layer.size_mm();
                    let rw = prefixed(ui, tr!("LAYER_WIDTH_PREFIX"), |ui| {
                        mm_field(ui, |ui, fine| {
                            ui.add(mm_value(DragValue::new(&mut w), 0.01, fine))
                        })
                    });
                    let rh = prefixed(ui, tr!("LAYER_HEIGHT_PREFIX"), |ui| {
                        mm_field(ui, |ui, fine| {
                            ui.add(mm_value(DragValue::new(&mut h), 0.01, fine))
                        })
                    });
                    unit(ui, "mm");
                    // Back to the size the file gives (after Set scale, or a size typed), or to the
                    // one its perspective was fixed with.
                    let corrected = layer.perspective.is_some();
                    let file = match layer.perspective {
                        Some(_) => crate::template::perspective::true_size_mm(layer),
                        None => true_size(&file_sizes(ui, &layer.source), layer.size_mm()),
                    };
                    if let Some(file) = file {
                        let [w, h] = layer.size_mm();
                        let differs = (w - file[0]).abs() > 0.005 || (h - file[1]).abs() > 0.005;
                        let tip = if differs && corrected {
                            tr!("TEMPLATE_REFERENCE_RESET_CORRECTED_SIZE_HINT").to_owned()
                        } else if corrected {
                            tr!("TEMPLATE_REFERENCE_SIZE_IS_CORRECTED").to_owned()
                        } else if differs {
                            tr!(
                                "TEMPLATE_REFERENCE_RESET_SIZE_HINT",
                                w = format!("{:.1}", file[0]),
                                h = format!("{:.1}", file[1])
                            )
                        } else {
                            tr!("TEMPLATE_REFERENCE_SIZE_IS_FILE").to_owned()
                        };
                        if field_icon(ui, Tool::Reset, differs, &tip).clicked() && differs {
                            reset_size(layer, file);
                            out.changed = true;
                            return;
                        }
                    }
                    let s = &mut layer.transform.scale;
                    let k = if rw.changed() {
                        w / px_w / s[0]
                    } else if rh.changed() {
                        h / px_h / s[1]
                    } else {
                        1.0
                    };
                    if k != 1.0 && k.is_finite() && k > 0.0 {
                        *s = s.map(|v| v * k);
                        out.changed = true;
                    }
                });
                ui.end_row();

                ui.label(tr!("LAYER_ROTATION"));
                ui.horizontal(|ui| {
                    let rot = &mut layer.transform.rotation_deg;
                    if prefixed_icon(
                        ui,
                        |ui| {
                            variables_ui::kind_icon(ui, crate::document::variables::Kind::Angle);
                        },
                        |ui| {
                            // As wide whatever the angle: what follows stays in place.
                            let size = egui::vec2(ROTATION_WIDTH, ui.spacing().interact_size.y);
                            let field = DragValue::new(&mut *rot).fixed_decimals(1).speed(0.5);
                            let mut r = ui.add_sized(size, field);
                            crate::ui::slider::angle_wheel(&mut r, rot, variables::wrap_degrees);
                            r
                        },
                    )
                    .changed()
                    {
                        *rot = variables::wrap_degrees(*rot);
                        out.changed = true;
                    }
                    unit(ui, "°");
                    out.changed |=
                        crate::ui::dial::angle_dial(ui, rot, crate::ui::dial::Turn::FromTop, 0.0)
                            .changed();
                    // By the panel found on it, as Center the panel.
                    let can = !layer.broken && !state.shapes_busy;
                    let hint = tr!("STRAIGHTEN_REFERENCE_HINT");
                    out.straighten_reference |=
                        field_icon(ui, Tool::Straighten, can, hint).clicked() && can;
                });
                ui.end_row();

                ui.label(tr!("TEMPLATE_REFERENCE_FLIP"));
                ui.horizontal(|ui| {
                    for (tool, horizontally, hint) in [
                        (Tool::FlipH, true, tr!("FLIP_REFERENCE_HORIZONTALLY_HINT")),
                        (Tool::FlipV, false, tr!("FLIP_REFERENCE_VERTICALLY_HINT")),
                    ] {
                        if tool_button(ui, tool, !layer.broken, hint) {
                            mirror_reference(layer, horizontally);
                            out.changed = true;
                        }
                    }
                });
                ui.end_row();

                ui.label(tr!("TEMPLATE_REFERENCE_PERSPECTIVE"));
                ui.horizontal(|ui| {
                    // Hidden, the marks would be placed on nothing.
                    let can = !layer.broken
                        && layer.visible
                        && !state.shapes_busy
                        && crate::template::detect::reads_as_image(layer);
                    let hint = tr!("FIX_PERSPECTIVE_HINT");
                    out.fix_perspective |= tool_button(ui, Tool::Perspective, can, hint);
                });
                ui.end_row();
            });
            ui.add_space(BLOCK_GAP);
            // At the section's right edge, Remove last, as the panel's folder buttons.
            let mut remove = false;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    remove = ui
                        .add(crate::app::danger_button(tr!(
                            "REMOVE_TEMPLATE_REFERENCE_BUTTON"
                        )))
                        .on_hover_text(tr!("REMOVE_TEMPLATE_REFERENCE"))
                        .clicked();
                    out.choose_reference |= ui
                        .button(tr!("CHOOSE_TEMPLATE_REFERENCE_BUTTON"))
                        .on_hover_text(&choose_hint)
                        .clicked();
                },
            );
            // The template tour's step about what the section offers points here.
            let anchor = crate::ui::tour::Anchor::ReferenceSection;
            crate::ui::tour::mark_scrolled(ui, anchor, ui.min_rect());
            if remove && let Some(id) = id {
                doc.remove(id);
                out.changed = true;
            }
        },
    );
    if switched
        && let Some(shown) = shown
        && let Some(layer) = crate::template::edit::reference_mut(doc)
    {
        layer.visible = shown;
        out.changed = true;
    }
    out
}

/// Mirrors the reference `layer` in place, left to right (`horizontally`) or top to bottom,
/// as it shows on the page: its turn goes the other way, so that one straightened stays
/// straight.
fn mirror_reference(layer: &mut Layer, horizontally: bool) {
    let t = &mut layer.transform;
    // Not -0 for a reference not turned.
    t.rotation_deg = 0.0 - t.rotation_deg;
    if horizontally {
        t.flip_x ^= true;
    } else {
        t.flip_y ^= true;
    }
}

/// Moves the reference so that its box, as drawn, lines up with the page of `page` mm as
/// `how` says. Whether it moved.
fn align_reference(layer: &mut Layer, how: Align, page: P2) -> bool {
    let corners = layer.corners();
    let lo = corners
        .iter()
        .fold([f32::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
    let hi = corners
        .iter()
        .fold([f32::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
    let d = ops::align_offset((lo, hi), how, ([0.0, 0.0], page));
    if d == [0.0, 0.0] {
        return false;
    }
    let c = &mut layer.transform.center;
    *c = [c[0] + d[0], c[1] + d[1]];
    true
}

/// The sizes the reference's file at `path` may give, in mm (see
/// `template::reference::file_sizes_mm`): read once, then kept in the context's memory.
fn file_sizes(ui: &Ui, path: &std::path::Path) -> Vec<P2> {
    let id = egui::Id::unique("template_reference_file_size").with(path);
    if let Some(sizes) = ui.data(|d| d.get_temp::<Vec<P2>>(id)) {
        return sizes;
    }
    let sizes = crate::template::reference::file_sizes_mm(path);
    ui.data_mut(|d| d.insert_temp(id, sizes.clone()));
    sizes
}

/// Of `sizes` (mm), the one closest to the size `shown`, by their ratio: a DXF without
/// units, answered in millimeters or in inches when it was chosen, keeps that answer.
fn true_size(sizes: &[P2], shown: P2) -> Option<P2> {
    let off = |s: &P2| (shown[0] / s[0]).ln().abs();
    sizes
        .iter()
        .copied()
        .min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// Gives the reference the size `size` (mm) again, its center and rotation kept.
fn reset_size(layer: &mut Layer, size: P2) {
    let [w, h] = layer.size_px.map(|v| v.max(1) as f32);
    layer.transform.scale = [size[0] / w, size[1] / h];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unitless_dxf_resets_to_the_units_it_was_shown_in() {
        let c16 = std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/drawings/C16.dxf"
        ));
        let sizes = crate::template::reference::file_sizes_mm(c16);
        assert_eq!(sizes.len(), 2, "{sizes:?}");
        // Shown in millimeters, then scaled a little: back to its size in millimeters.
        let mm = true_size(&sizes, [700.0, 500.0]).unwrap();
        assert!((mm[0] - 635.27).abs() < 0.05, "{mm:?}");
        // Shown in inches: back to its size in inches.
        let inches = true_size(&sizes, [15_000.0, 11_000.0]).unwrap();
        assert!((inches[0] - 635.27 * 25.4).abs() < 1.0, "{inches:?}");
        // Any other file: its one size.
        assert_eq!(true_size(&[[10.0, 5.0]], [400.0, 200.0]), Some([10.0, 5.0]));
        assert_eq!(true_size(&[], [400.0, 200.0]), None);
    }

    #[test]
    fn a_reference_is_mirrored_as_it_shows_on_the_page() {
        let mut layer = Layer::new(1, "ref".into(), "ref.png".into());
        layer.size_px = [200, 100];
        layer.transform.scale = [0.5, 0.25];
        layer.transform.center = [60.0, 70.0];
        layer.transform.rotation_deg = 20.0;
        let points = [[0.0, 0.0], [30.0, 10.0], [200.0, 100.0]];
        let shown = |l: &Layer| points.map(|p| l.affine().apply(p));
        for (horizontally, axis, middle) in [(true, 0, 60.0), (false, 1, 70.0)] {
            let before = layer.transform;
            let mut expected = shown(&layer);
            expected
                .iter_mut()
                .for_each(|p| p[axis] = 2.0 * middle - p[axis]);
            mirror_reference(&mut layer, horizontally);
            for (p, q) in shown(&layer).iter().zip(expected) {
                assert!((p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3);
            }
            // Twice: as it was.
            let mut twice = layer.clone();
            mirror_reference(&mut twice, horizontally);
            assert_eq!(twice.transform, before);
        }
    }

    #[test]
    fn a_photo_of_a_panels_back_mirrored_gives_its_front() {
        let mut back = crate::template::perspective::panel_photo();
        back.transform.center = [300.0, 200.0];
        let mut front = back.clone();
        mirror_reference(&mut front, true);
        let holes = |l: &Layer| {
            let found = crate::template::detect::detect_layer(l).unwrap();
            assert!(found.outline.is_some(), "the trim line");
            let choices = found
                .choices
                .iter()
                .map(|c| c.options[c.default_pick()].center());
            let mut all: Vec<_> = (found.groups.iter().flatten().map(|p| p.center()))
                .chain(choices)
                .collect();
            all.sort_by(|a, b| a[0].total_cmp(&b[0]));
            all
        };
        let (back, front) = (holes(&back), holes(&front));
        assert_eq!((back.len(), front.len()), (31, 31));
        // Each hole on the other side of the photo's middle, as high as it was.
        for p in &back {
            let q = [600.0 - p[0], p[1]];
            let found =
                (front.iter()).any(|f| (f[0] - q[0]).abs() < 0.3 && (f[1] - q[1]).abs() < 0.3);
            assert!(found, "{q:?} not in {front:?}");
        }
    }

    #[test]
    fn the_reference_lines_up_with_the_page_as_drawn() {
        let page = [297.0, 210.0];
        let mut layer = Layer::new(1, "ref".into(), "ref.png".into());
        layer.size_px = [200, 100];
        layer.transform.scale = [0.5, 0.5];
        layer.transform.center = [60.0, 70.0];
        let [w, h] = layer.size_mm();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(align_reference(&mut layer, Align::Left, page));
        assert!(near(layer.transform.center[0], w / 2.0));
        assert!(!align_reference(&mut layer, Align::Left, page));
        assert!(align_reference(&mut layer, Align::Bottom, page));
        assert!(near(layer.transform.center[1], page[1] - h / 2.0));
        assert!(align_reference(&mut layer, Align::Right, page));
        assert!(near(layer.transform.center[0], page[0] - w / 2.0));
        assert!(align_reference(&mut layer, Align::Top, page));
        assert!(near(layer.transform.center[1], h / 2.0));
        // Turned a quarter: its height lies across.
        layer.transform.rotation_deg = 90.0;
        assert!(align_reference(&mut layer, Align::Left, page));
        assert!(near(layer.transform.center[0], h / 2.0));
        assert!(align_reference(&mut layer, Align::CenterX, page));
        assert!(near(layer.transform.center[0], page[0] / 2.0));
        assert!(align_reference(&mut layer, Align::CenterY, page));
        assert!(near(layer.transform.center[1], page[1] / 2.0));
    }

    #[test]
    fn the_reference_goes_back_to_its_file_size() {
        let mut layer = Layer::new(1, "ref".into(), "ref.png".into());
        layer.size_px = [200, 100];
        layer.transform.scale = [0.3, 0.3];
        layer.transform.center = [60.0, 70.0];
        layer.transform.rotation_deg = 30.0;
        reset_size(&mut layer, [50.0, 25.0]);
        assert_eq!(layer.size_mm(), [50.0, 25.0]);
        assert_eq!(layer.transform.center, [60.0, 70.0]);
        assert_eq!(layer.transform.rotation_deg, 30.0);
    }
}
