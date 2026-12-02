//! The Reference section of the template editor's Template properties panel: the
//! template's reference, its file, place, size, turn and opacity, and what acts on it.
//! The reference isn't picked on the canvas: it is set here only.

use super::*;

/// The Reference section: the reference's file (eye, name), opacity, position (then
/// buttons centering it on the page across and down),
/// size (its aspect kept) and rotation, laid out in `grid`, then Choose / Remove; a note
/// with a Choose button when there is none. Set scale and Detect shapes are in the canvas'
/// tool bar.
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
                            ui.add(mm_value(DragValue::new(v), f32::NEG_INFINITY))
                        })
                        .changed();
                    }
                    unit(ui, "mm");
                });
                ui.end_row();

                // Centered on the page, across or down: a row of its own, as the panel
                // may be too narrow for them after the position.
                ui.label(tr!("TEMPLATE_REFERENCE_CENTER"));
                ui.horizontal(|ui| {
                    for (axis, a) in [(0, Align::CenterX), (1, Align::CenterY)] {
                        let mid = page[axis] / 2.0;
                        if tool_button(ui, Tool::Align(a), true, a.tip())
                            && layer.transform.center[axis] != mid
                        {
                            layer.transform.center[axis] = mid;
                            out.changed = true;
                        }
                    }
                });
                ui.end_row();

                // Its aspect kept: a drawing or a photo isn't stretched.
                ui.label(tr!("LAYER_SIZE"));
                ui.horizontal(|ui| {
                    let [px_w, px_h] = layer.size_px.map(|v| v.max(1) as f32);
                    let [mut w, mut h] = layer.size_mm();
                    let rw = prefixed(ui, tr!("LAYER_WIDTH_PREFIX"), |ui| {
                        ui.add(mm_value(DragValue::new(&mut w), 0.01))
                    });
                    let rh = prefixed(ui, tr!("LAYER_HEIGHT_PREFIX"), |ui| {
                        ui.add(mm_value(DragValue::new(&mut h), 0.01))
                    });
                    unit(ui, "mm");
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
