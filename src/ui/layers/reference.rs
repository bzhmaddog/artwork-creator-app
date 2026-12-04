//! The Reference section of the template editor's Template properties panel: the
//! template's reference, its file, place, size, turn and opacity, and what acts on it.
//! The reference isn't picked on the canvas: it is set here only.

use super::*;

/// The Reference section: the reference's file (eye, name), opacity, position (then
/// buttons lining it up with the page's edges and middle, and one centering the panel
/// found on it),
/// size (its aspect kept) and rotation, laid out in `grid`, then Choose / Remove; a note
/// with a Choose button when there is none. Set scale is in the canvas' tool bar, Detect
/// shapes and Import shapes beside the Elements panel's Element button.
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
                        out.choose_reference |= ui
                            .button(tr!("CHOOSE_TEMPLATE_REFERENCE_BUTTON"))
                            .on_hover_text(&choose_hint)
                            .clicked();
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
                out.changed |= ui
                    .add(Slider::new(&mut layer.opacity, 0.0..=1.0).fixed_decimals(2))
                    .changed();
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
                    out.center_panel |= tool_button(ui, Tool::CenterPanel, !layer.broken, hint);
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
                    if let Some(file) = file_size(ui, &layer.source) {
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
                        |ui| ui.add(DragValue::new(rot).fixed_decimals(1).speed(0.5)),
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

/// The size the reference's file at `path` gives, in mm (see
/// `template::reference::file_size_mm`): read once, then kept in the context's memory.
fn file_size(ui: &Ui, path: &std::path::Path) -> Option<P2> {
    let id = egui::Id::unique("template_reference_file_size").with(path);
    if let Some(size) = ui.data(|d| d.get_temp::<Option<P2>>(id)) {
        return size;
    }
    let size = crate::template::reference::file_size_mm(path);
    ui.data_mut(|d| d.insert_temp(id, size));
    size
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
