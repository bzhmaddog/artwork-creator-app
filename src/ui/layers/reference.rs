//! The Reference section of the template editor's Template properties panel: the
//! template's reference, its file, place, size, turn and opacity, and what acts on it.
//! The reference isn't picked on the canvas: it is set here only.

use super::*;

/// The Reference section: the reference's file (eye, name), opacity, position (then
/// buttons lining it up with the page's edges and middle, and one centering the panel
/// found on it),
/// size (its aspect kept) and rotation (then a button straightening it), laid out in `grid`, then Choose / Remove; a note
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
    section(
        ui,
        "template_reference",
        RichText::new(tr!("TEMPLATE_REFERENCE_TITLE")).strong(),
        |_| false,
        |ui| {
            let id = crate::template::edit::reference(doc).map(|l| l.id);
            let page = doc.page_mm();
            let Some(layer) = id.and_then(|id| doc.layer_mut(id)) else {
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
            grid.show(ui, |ui| {
                ui.label(tr!("TEMPLATE_REFERENCE_FILE"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    out.changed |= eye_toggle(ui, &mut layer.visible, false)
                        .on_hover_text(tr!("TEMPLATE_REFERENCE_SHOWN_HINT"))
                        .changed();
                    let path = layer.source.display().to_string();
                    let name = layer
                        .source
                        .file_name()
                        .map_or(path.clone(), |n| n.to_string_lossy().into_owned());
                    let text = if layer.broken {
                        RichText::new(name).color(ui.visuals().error_fg_color)
                    } else {
                        RichText::new(name)
                    };
                    let tip = if layer.broken {
                        tr!("LAYER_FILE_MISSING", path = path)
                    } else {
                        path
                    };
                    ui.add(egui::Label::new(text).truncate()).on_hover_text(tip);
                });
                ui.end_row();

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
                    // Back to the size the file gives (after Set scale, or a size typed).
                    if let Some(file) = true_size(&file_sizes(ui, &layer.source), layer.size_mm()) {
                        let [w, h] = layer.size_mm();
                        let differs = (w - file[0]).abs() > 0.005 || (h - file[1]).abs() > 0.005;
                        let tip = if differs {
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
                            let mut r =
                                ui.add(DragValue::new(&mut *rot).fixed_decimals(1).speed(0.5));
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
                    let straighten = field_icon(ui, Tool::Straighten, can, hint);
                    out.straighten_reference |= can && straighten.clicked();
                });
                ui.end_row();
            });
            ui.add_space(4.0);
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
            if remove && let Some(id) = id {
                doc.remove(id);
                out.changed = true;
            }
        },
    );
    out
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
