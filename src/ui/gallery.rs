//! The widget gallery: one of each widget the app uses, drawn to `docs/widgets.png`,
//! and the design tokens they are made with (`ui::tokens`), drawn to `docs/tokens.png`.
//! Every icon the app draws is drawn to `docs/icons.png`. `cargo test widget_gallery --
//! --ignored`, `cargo test ui_tokens -- --ignored` and `cargo test icon_gallery --
//! --ignored` draw them again.

use egui::{Ui, vec2};

use crate::document::gradient::Gradient;
use crate::document::variables::{Bindings, Field, Kind};
use crate::ui::callout::{self, Tone};
use crate::ui::{colors, dial, gradient, layers, text_links, tokens, variables};

/// A titled row of the gallery.
fn row(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.add_sized(
            [150.0, 18.0],
            egui::Label::new(egui::RichText::new(title).weak()),
        );
        ui.vertical(add);
    });
    ui.add_space(6.0);
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(4.0);
    ui.strong(title);
    ui.separator();
}

/// The theme's colors the widgets use, by name, as `docs/tokens.png` shows them.
fn theme_colors(v: &egui::Visuals) -> [(&'static str, egui::Color32); 10] {
    [
        ("text", v.text_color()),
        ("weak text", v.weak_text_color()),
        ("panel", v.panel_fill),
        ("field", v.extreme_bg_color),
        ("widget", v.widgets.inactive.weak_bg_fill),
        ("hover", v.widgets.hovered.weak_bg_fill),
        ("selection", v.selection.bg_fill),
        ("info / link", v.hyperlink_color),
        ("warning", v.warn_fg_color),
        ("error", v.error_fg_color),
    ]
}

/// A filled square with a frame, `side` wide.
fn sample(ui: &mut Ui, side: f32, fill: egui::Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    let frame = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter()
        .rect(rect, radius, fill, frame, egui::StrokeKind::Inside);
}

/// The rows of a tokens section, slightly indented.
fn block(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.add_space(12.0);
        ui.vertical(add);
    });
    ui.add_space(6.0);
}

/// A color token: its swatch, name and hex value (with its opacity when not opaque).
fn color_row(ui: &mut Ui, name: &str, c: egui::Color32) {
    ui.horizontal(|ui| {
        sample(ui, 18.0, c, tokens::RADIUS);
        ui.label(name);
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        let alpha = if a < 255 {
            format!(", {:.0}% opacity", f32::from(a) / 2.55)
        } else {
            String::new()
        };
        ui.weak(format!("#{r:02X}{g:02X}{b:02X}{alpha}"));
    });
}

/// A length token: a bar that long, its name and value.
fn length_row(ui: &mut Ui, name: &str, len: f32) {
    ui.horizontal(|ui| {
        // At its true length, in a column as wide as the longest.
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 12.0), egui::Sense::hover());
        let bar = egui::Rect::from_min_size(rect.min, vec2(len, rect.height()));
        ui.painter()
            .rect_filled(bar, 0.0, ui.visuals().selection.bg_fill);
        ui.label(name);
        ui.weak(format!("{len} pt"));
    });
}

#[test]
#[ignore = "draws docs/tokens.png"]
fn ui_tokens() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/tokens.png");
    crate::ui::preview::render(path, vec2(400.0, 1216.0), |ui| {
        section(ui, "Theme colors (egui Visuals)");
        block(ui, |ui| {
            for (name, c) in theme_colors(ui.visuals()) {
                color_row(ui, name, c);
            }
        });

        section(ui, "Fixed colors");
        block(ui, |ui| {
            color_row(ui, "DANGER", tokens::DANGER);
            color_row(ui, "ACCENT", tokens::ACCENT);
            color_row(ui, "GUIDE", tokens::GUIDE);
            color_row(ui, "SAFE_AREA", tokens::SAFE_AREA);
            color_row(ui, "BLEED_LINE", tokens::BLEED_LINE);
            color_row(ui, "tip (TIP_DARK / TIP_LIGHT)", tokens::tip(ui.visuals()));
            color_row(ui, "CALLOUT_FILL_DARK", tokens::CALLOUT_FILL_DARK);
            color_row(ui, "CALLOUT_BORDER_DARK", tokens::CALLOUT_BORDER_DARK);
            color_row(ui, "CALLOUT_TEXT_DARK", tokens::CALLOUT_TEXT_DARK);
        });

        section(ui, "Sizes");
        block(ui, |ui| {
            ui.horizontal(|ui| {
                let fill = ui.visuals().widgets.inactive.weak_bg_fill;
                for (name, side) in [
                    ("ICON_TOOL", tokens::ICON_TOOL),
                    ("ICON_PANEL", tokens::ICON_PANEL),
                    ("ICON_ROW", tokens::ICON_ROW),
                    ("DIAL", tokens::DIAL),
                    ("THUMB", tokens::THUMB),
                    ("PROGRESS", tokens::PROGRESS),
                ] {
                    ui.vertical(|ui| {
                        sample(ui, side, fill, 0.0);
                        ui.weak(format!("{name}\n{side} pt"));
                    });
                }
            });
        });

        section(ui, "Corner radii");
        block(ui, |ui| {
            ui.horizontal(|ui| {
                let fill = ui.visuals().widgets.inactive.weak_bg_fill;
                for (name, r) in [
                    ("RADIUS", tokens::RADIUS),
                    ("RADIUS_CALLOUT", f32::from(tokens::RADIUS_CALLOUT)),
                    ("RADIUS_PROGRESS", tokens::RADIUS_PROGRESS),
                ] {
                    sample(ui, 32.0, fill, r);
                    ui.weak(format!("{name}, {r} pt"));
                }
            });
        });

        section(ui, "Spacing");
        block(ui, |ui| {
            length_row(ui, "DIALOG_MARGIN", f32::from(tokens::DIALOG_MARGIN));
            length_row(ui, "LAYER_INDENT", tokens::LAYER_INDENT);
            length_row(ui, "HEADER_GAP", tokens::HEADER_GAP);
            length_row(ui, "DIALOG_ROW_GAP", tokens::DIALOG_ROW_GAP);
            length_row(ui, "COLUMN_GAP", tokens::COLUMN_GAP);
            length_row(ui, "TABLE_COLUMN_GAP", tokens::TABLE_COLUMN_GAP);
            length_row(ui, "INDENT", tokens::INDENT);
            length_row(ui, "PANEL_ROW_GAP", tokens::PANEL_ROW_GAP);
            length_row(ui, "BUTTONS_GAP", tokens::BUTTONS_GAP);
            length_row(ui, "BLOCK_GAP", tokens::BLOCK_GAP);
            length_row(ui, "TEXT_GAP", tokens::TEXT_GAP);
        });

        section(ui, "Strokes");
        block(ui, |ui| {
            for (name, width) in [
                ("STROKE", tokens::STROKE),
                ("STROKE_BOLD", tokens::STROKE_BOLD),
            ] {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(60.0, 12.0), egui::Sense::hover());
                    let c = ui.visuals().text_color();
                    ui.painter().hline(
                        rect.x_range(),
                        rect.center().y,
                        egui::Stroke::new(width, c),
                    );
                    ui.label(name);
                    ui.weak(format!("{width} pt"));
                });
            }
        });

        section(ui, "Text styles (egui)");
        block(ui, |ui| {
            for style in [
                egui::TextStyle::Heading,
                egui::TextStyle::Body,
                egui::TextStyle::Button,
                egui::TextStyle::Monospace,
                egui::TextStyle::Small,
            ] {
                let size = style.resolve(ui.style()).size;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{style:?}")).text_style(style));
                    ui.weak(format!("{size} pt"));
                });
            }
        });
    });
}

#[test]
#[ignore = "draws docs/widgets.png"]
fn widget_gallery() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/widgets.png");
    crate::ui::preview::render(path, vec2(640.0, 1805.0), |ui| {
        layers::field_frames(ui);

        section(ui, "egui widgets, as the app uses them");
        row(ui, "Button, selectable", |ui| {
            ui.horizontal(|ui| {
                let _ = ui.button("Button");
                ui.add_enabled(false, egui::Button::new("Disabled"));
                let _ = ui.selectable_label(true, "Selected");
                let _ = ui.selectable_label(false, "Not selected");
            });
        });
        row(ui, "Delete or discard", |ui| {
            ui.horizontal(|ui| {
                let _ = ui.add(crate::app::danger_button("Delete"));
                ui.add_enabled(false, crate::app::danger_button("Disabled"));
            });
        });
        row(ui, "Icon buttons (flat)", |ui| {
            ui.horizontal(|ui| {
                let _ = layers::tool_icon(ui, layers::Tool::Add, true, "Add");
                let _ = layers::tool_icon(ui, layers::Tool::Delete, true, "Delete");
                let _ = layers::tool_icon(ui, layers::Tool::Delete, false, "Disabled");
                // A generator with a seed, from a plugin.
                let reg = crate::render::effects::registry();
                let seeded = reg
                    .generators()
                    .find(|g| g.params().iter().any(|p| p.seed_range().is_some()));
                if let Some(g) = seeded {
                    let mut inst = crate::render::effects::EffectInstance::generator(g);
                    crate::ui::effects::regenerate_button(ui, &mut inst);
                }
                ui.weak("toolbar, disabled, next to a field");
            });
        });
        row(ui, "Checkbox, radio", |ui| {
            ui.horizontal(|ui| {
                let (mut on, mut off) = (true, false);
                ui.checkbox(&mut on, "On");
                ui.checkbox(&mut off, "Off");
                let _ = ui.radio(true, "Picked");
                let _ = ui.radio(false, "Not picked");
            });
        });
        row(ui, "Switch", |ui| {
            ui.horizontal(|ui| {
                crate::ui::switch::switch(ui, &mut true, "On");
                crate::ui::switch::switch(ui, &mut false, "Off");
            });
        });
        row(ui, "Number, unit, slider", |ui| {
            ui.horizontal(|ui| {
                let (mut mm, mut k) = (30.0f32, 0.4f32);
                ui.add(egui::DragValue::new(&mut mm).fixed_decimals(1));
                layers::unit(ui, "mm");
                crate::ui::slider::add(ui, &mut k, 0.0..=1.0, Some(2));
            });
        });
        row(ui, "Combo box, text", |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("gallery_combo")
                    .selected_text("Landscape")
                    .show_ui(ui, |_| {});
                let mut text = "Some text".to_owned();
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(120.0));
            });
        });
        row(ui, "Collapsing section", |ui| {
            egui::CollapsingHeader::new("Section")
                .default_open(false)
                .show(ui, |_| {});
        });
        row(ui, "Inline completion (ui::suggest)", |ui| {
            // "Fighting St" typed, the rest of the value completed, selected.
            let mut text = "Fighting Stick Alpha".to_owned();
            let id = ui.make_persistent_id("gallery_suggest");
            ui.memory_mut(|m| m.request_focus(id));
            let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(11),
                    egui::text::CCursor::new(text.chars().count()),
                )));
            edit.store(ui.ctx(), id);
            crate::ui::suggest::suggest_field(
                ui,
                "gallery_suggest",
                &mut text,
                "",
                200.0,
                |_| Vec::new(),
                Vec::new,
            );
        });
        row(ui, "Progress (ui::progress)", |ui| {
            ui.set_width(320.0);
            crate::ui::progress::show(ui, "Finding the regions", 0.42);
        });

        section(ui, "Numbers and angles");
        row(ui, "Field (takes formulas)", |ui| {
            ui.horizontal(|ui| {
                let mut bindings = Bindings::new();
                let mut v = 12.5;
                variables::field(ui, &mut bindings, Field::Width, &mut v, |d| {
                    d.fixed_decimals(1)
                });
                layers::unit(ui, "mm");
                let mut bound = Bindings::new();
                bound.insert(Field::Height, "buttonSize / 2".into());
                let mut h = 15.0;
                variables::field(ui, &mut bound, Field::Height, &mut h, |d| {
                    d.fixed_decimals(1)
                });
                layers::unit(ui, "mm");
            });
        });
        row(ui, "Prefix (input group)", |ui| {
            ui.horizontal(|ui| {
                let (mut x, mut y) = (148.5f32, 105.0f32);
                layers::prefixed(ui, "x", |ui| {
                    ui.add(egui::DragValue::new(&mut x).fixed_decimals(1))
                });
                let mut bindings = Bindings::new();
                layers::prefixed(ui, "y", |ui| {
                    variables::field(ui, &mut bindings, Field::Y, &mut y, |d| d.fixed_decimals(1))
                });
                layers::unit(ui, "mm");
                // An icon instead of a letter: a corner radius.
                let mut radius = 1.6f32;
                layers::prefixed_icon(ui, layers::corner_icon, |ui| {
                    variables::field(ui, &mut bindings, Field::CornerRadius, &mut radius, |d| {
                        d.fixed_decimals(1)
                    })
                });
                layers::unit(ui, "mm");
            });
        });
        row(ui, "Angle dial", |ui| {
            ui.horizontal(|ui| {
                let (mut ccw, mut cw) = (135.0, 30.0);
                dial::angle_dial(ui, &mut ccw, dial::Turn::FromRight, 0.0);
                ui.weak("135° from the right, counterclockwise");
                dial::angle_dial(ui, &mut cw, dial::Turn::FromTop, 0.0);
                ui.weak("30° from the top, clockwise");
            });
        });

        section(ui, "Colors");
        row(ui, "Color button", |ui| {
            ui.horizontal(|ui| {
                let mut c = [220, 20, 60, 255];
                colors::button(ui, &mut c, true, None);
                let mut white = [255, 255, 255, 255];
                colors::button(ui, &mut white, true, None);
                let mut half = [0, 120, 255, 128];
                colors::button(ui, &mut half, true, None);
                let mut linked = Some("red".to_owned());
                colors::button(ui, &mut c, true, Some(&mut linked));
                ui.weak("plain, white, see-through, linked");
            });
        });
        row(ui, "Swatches", |ui| {
            ui.horizontal(|ui| {
                colors::swatch(ui, [255, 200, 0, 255], false, false);
                colors::swatch(ui, [255, 200, 0, 255], true, false);
                colors::swatch(ui, [255, 200, 0, 255], false, true);
                ui.weak("plain, selected, linked");
            });
        });
        row(ui, "Gradient", |ui| {
            let mut color = [220, 20, 60, 255];
            let mut link = None;
            let mut g = Some(Gradient {
                angle: 45.0,
                ..Gradient::from_color(color)
            });
            let mut fill = gradient::Fill {
                color: &mut color,
                link: &mut link,
                gradient: &mut g,
                pattern: None,
                generator: None,
                units_per_mm: 1.0,
                alpha: true,
                pick_pattern: false,
            };
            ui.horizontal(|ui| gradient::inline(ui, "gallery", &mut fill));
            ui.set_max_width(300.0);
            gradient::rows(ui, "gallery", &mut fill);
        });

        section(ui, "Variables and links");
        row(ui, "Variable kinds", |ui| {
            ui.horizontal(|ui| {
                for kind in Kind::ALL {
                    variables::kind_icon(ui, kind);
                }
            });
        });
        row(ui, "Links", |ui| {
            ui.horizontal(|ui| {
                let mut link = None;
                text_links::link_button(ui, &mut link);
                ui.weak("text link");
                variables::broken_links_badge(ui, &["gone".to_owned()]);
                ui.weak("broken link");
            });
        });

        section(ui, "Layers panel");
        row(ui, "Icons, tools, text style", |ui| {
            layers::sample_widgets(ui);
        });

        section(ui, "Canvas");
        row(ui, "Measure label", |ui| {
            ui.horizontal(|ui| {
                // While the line or circle is drawn: painted beside it.
                for diameter in [false, true] {
                    let (rect, _) = ui.allocate_exact_size(vec2(78.0, 22.0), egui::Sense::hover());
                    let at = rect.left_bottom() + vec2(3.0, -3.0);
                    let spot = |s: egui::Vec2| egui::Rect::from_min_size(at - vec2(0.0, s.y), s);
                    crate::ui::canvas::paint_length_label(ui.painter(), spot, diameter, 28.1);
                }
                // Once placed: a field, the length measured faded in it, or the one typed.
                let mut empty = String::new();
                use crate::ui::canvas::Mark;
                crate::ui::canvas::length_field(ui, Mark::Diameter, &mut empty, 28.1, "");
                let mut typed = "30".to_owned();
                crate::ui::canvas::length_field(ui, Mark::None, &mut typed, 28.1, "");
                let mut width = "40.0".to_owned();
                crate::ui::canvas::length_field(ui, Mark::Name("w"), &mut width, 40.0, "");
            });
            ui.weak("drawn (a distance, a diameter), then a field (measured, typed, a width)");
        });

        section(ui, "Messages");
        row(ui, "Toasts", |ui| {
            use crate::ui::toast::{Intent, Toast, card};
            for (intent, title, text, actions) in [
                (
                    Intent::Info,
                    "Plugin updates",
                    "A new version of 1 plugin is available. Review it in the plugin manager?",
                    vec!["Review".to_owned()],
                ),
                (Intent::Success, "Success", "Something done.", vec![]),
                (
                    Intent::Warning,
                    "Warning",
                    "Something to look out for.",
                    vec![],
                ),
                (Intent::Error, "Error", "Something that failed.", vec![]),
            ] {
                let toast = Toast {
                    key: "gallery",
                    intent,
                    title: title.into(),
                    text: text.into(),
                    actions,
                };
                card(ui, &toast);
            }
        });
        row(ui, "Callouts", |ui| {
            ui.set_max_width(440.0);
            callout::callout(ui, Tone::Info, "Info: an explanation or an empty state.");
            callout::callout(ui, Tone::Tip, "Tip: how to do something.");
            callout::callout(ui, Tone::Warning, "Warning: something to look out for.");
            callout::callout(ui, Tone::Error, "Error: something wrong.");
            callout::callout_with(ui, Tone::Error, "With a button at its end.", |ui| {
                let _ = ui.button("Install");
            });
            callout::callout_small(ui, Tone::Warning, "A small one, in a tight place.");
        });
        row(ui, "Field errors", |ui| {
            // A field whose value is wrong: outlined, what is wrong right under it.
            let mut text = String::new();
            callout::field_error(ui, Some("The template needs a name to be saved."), |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).desired_width(240.0))
            });
        });
        row(ui, "Checklist marks", |ui| {
            ui.horizontal(|ui| {
                use callout::Status;
                for s in [Status::Passed, Status::Warning, Status::Failed] {
                    callout::status_icon(ui, s);
                }
                ui.weak("passed, warnings only, failed");
            });
        });
        row(ui, "Warning marks", |ui| {
            ui.horizontal(|ui| {
                callout::warning_icon(ui, ui.visuals().warn_fg_color);
                callout::warning_icon(ui, ui.visuals().error_fg_color);
                ui.weak("warning, error");
            });
        });
        row(ui, "Dialog buttons", |ui| {
            // At the right of a dialog's bottom row, as wide as what is above it.
            ui.weak("The dialog's contents, above its buttons.");
            crate::app::dialog_button_row(ui, |ui| {
                let _ = ui.button("OK");
                let _ = ui.button("Cancel");
                crate::app::at_left_edge(ui, |ui| ui.add(crate::app::danger_button("Don't save")));
            });
        });
    });
}

/// One icon of the icon sheet: drawn by `add` at its own size, its name under it.
fn icon_cell(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui(vec2(92.0, 52.0), |ui| {
        ui.vertical_centered(|ui| {
            ui.set_width(92.0);
            ui.allocate_ui(vec2(92.0, 30.0), |ui| {
                ui.centered_and_justified(|ui| {
                    ui.horizontal_centered(|ui| add(ui));
                });
            });
            ui.label(egui::RichText::new(name).small().weak());
        });
    });
}

/// An icon drawn by `paint` in a square of `side`, in the text color.
fn painted(ui: &mut Ui, side: f32, paint: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32)) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    let c = ui.visuals().widgets.inactive.fg_stroke.color;
    paint(ui.painter(), rect, c);
}

/// Every icon the app draws, by where it is used, each with its name.
#[test]
#[ignore = "draws docs/icons.png"]
fn icon_gallery() {
    use crate::document::paint::BrushKind;
    use crate::document::variables::Kind;
    use crate::ui::toast::Intent;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/icons.png");
    crate::ui::preview::render(path, vec2(960.0, 900.0), |ui| {
        let section = |ui: &mut Ui, title: &str, cells: &mut dyn FnMut(&mut Ui)| {
            ui.add_space(6.0);
            ui.strong(title);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                cells(ui);
            });
        };
        let tool = |ui: &mut Ui, t: layers::Tool, name: &str| {
            icon_cell(ui, name, |ui| {
                let _ = layers::tool_icon(ui, t, true, name);
            });
        };
        section(ui, "Toolbars (tool_icon)", &mut |ui| {
            use layers::Tool::*;
            for (t, name) in [
                (Add, "Add"),
                (AddElement, "AddElement"),
                (AddOutline, "AddOutline"),
                (AddImage, "AddImage"),
                (AddText, "AddText"),
                (AddShape, "AddShape"),
                (AddCanvas, "AddCanvas"),
                (Group, "Group"),
                (Ungroup, "Ungroup"),
                (Duplicate, "Duplicate"),
                (Delete, "Delete"),
                (Top, "Top"),
                (Up, "Up"),
                (Down, "Down"),
                (Bottom, "Bottom"),
                (Reset, "Reset"),
                (Select, "Select"),
                (Pencil, "Pencil"),
                (Eraser, "Eraser"),
                (Eyedropper, "Eyedropper"),
                (ClearPaint, "ClearPaint"),
                (Measure, "Measure"),
                (MeasureDistance, "MeasureDistance"),
                (MeasureDiameter, "MeasureDiameter"),
                (DetectShapes, "DetectShapes"),
                (ImportShapes, "ImportShapes"),
                (CenterPanel, "CenterPanel"),
                (Straighten, "Straighten"),
                (FlipH, "FlipH"),
                (FlipV, "FlipV"),
                (Perspective, "Perspective"),
                (OpenFolder, "OpenFolder"),
                (Export, "Export"),
                (Push, "Push"),
                (Paste, "Paste"),
                (Refresh, "Refresh"),
            ] {
                tool(ui, t, name);
            }
        });
        section(ui, "Brushes (Tool::Brush)", &mut |ui| {
            for b in BrushKind::ALL {
                tool(ui, layers::Tool::Brush(b), &format!("{b:?}"));
            }
        });
        section(ui, "Align (Tool::Align)", &mut |ui| {
            for a in layers::Align::ALL {
                tool(ui, layers::Tool::Align(a), &format!("{a:?}"));
            }
        });
        section(ui, "Layer list", &mut |ui| {
            icon_cell(ui, "eye on", |ui| {
                let _ = layers::icons::eye_toggle(ui, &mut true, false);
            });
            icon_cell(ui, "eye off", |ui| {
                let _ = layers::icons::eye_toggle(ui, &mut false, false);
            });
            icon_cell(ui, "lock on", |ui| {
                let _ = layers::icons::lock_toggle(ui, &mut true, false);
            });
            icon_cell(ui, "lock off", |ui| {
                let _ = layers::icons::lock_toggle(ui, &mut false, false);
            });
            icon_cell(ui, "expander open", |ui| {
                layers::icons::expander(ui, &mut true)
            });
            icon_cell(ui, "expander closed", |ui| {
                layers::icons::expander(ui, &mut false)
            });
            icon_cell(ui, "folder", |ui| {
                layers::icons::folder_icon(ui);
            });
            icon_cell(ui, "clip mark", layers::icons::clip_mark);
            icon_cell(ui, "error mark", |ui| {
                let _ = layers::icons::error_mark(ui, "");
            });
            icon_cell(ui, "broken links", |ui| {
                let _ = variables::broken_links_badge(ui, &["w".to_owned()]);
            });
        });
        section(ui, "Properties", &mut |ui| {
            icon_cell(ui, "aspect locked", |ui| {
                let _ = layers::icons::aspect_lock(ui, &mut false);
            });
            icon_cell(ui, "aspect free", |ui| {
                let _ = layers::icons::aspect_lock(ui, &mut true);
            });
            icon_cell(ui, "corner", layers::corner_icon);
            icon_cell(ui, "diameter field", layers::diameter_icon);
            icon_cell(ui, "link", |ui| {
                let side = ui.spacing().interact_size.y;
                painted(ui, side, |p, r, c| variables::paint_link(p, r, c, false));
            });
            for k in Kind::ALL {
                icon_cell(ui, &format!("kind {k:?}"), |ui| {
                    let _ = variables::kind_icon(ui, k);
                });
            }
            icon_cell(ui, "regenerate", |ui| {
                let _ = crate::ui::effects::regenerate_icon(ui, true, "");
            });
            icon_cell(ui, "fit to trim line", |ui| {
                painted(ui, tokens::ICON_TOOL, crate::ui::template::draw_fit_page);
            });
        });
        section(ui, "Panels", &mut |ui| {
            icon_cell(ui, "menu", |ui| {
                let _ = crate::ui::panels::menu_button(ui);
            });
            icon_cell(ui, "close", |ui| {
                let _ = crate::ui::panels::cross_button(ui, "");
            });
        });
        section(ui, "Marks and status", &mut |ui| {
            for tone in [Tone::Info, Tone::Tip, Tone::Warning, Tone::Error] {
                icon_cell(ui, &format!("callout {tone:?}"), |ui| {
                    let v = ui.visuals().clone();
                    painted(ui, 16.0, |p, r, c| callout::paint_icon(p, r, tone, c, &v));
                });
            }
            icon_cell(ui, "warning", |ui| {
                let c = ui.visuals().warn_fg_color;
                let _ = callout::warning_icon(ui, c);
            });
            for s in [
                callout::Status::Passed,
                callout::Status::Warning,
                callout::Status::Failed,
            ] {
                icon_cell(ui, &format!("status {s:?}"), |ui| {
                    let _ = callout::status_icon(ui, s);
                });
            }
            for i in [
                Intent::Info,
                Intent::Success,
                Intent::Warning,
                Intent::Error,
            ] {
                icon_cell(ui, &format!("toast {i:?}"), |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    let c = ui.visuals().widgets.inactive.fg_stroke.color;
                    crate::ui::toast::paint_icon(ui, rect, i, c);
                });
            }
            icon_cell(ui, "verified", |ui| {
                let _ = crate::ui::template_manager::verified_mark(ui);
            });
            icon_cell(ui, "plugin updated", |ui| {
                let _ = crate::ui::plugins::updated_mark(ui);
            });
            icon_cell(ui, "diameter", |ui| {
                painted(ui, 14.0, crate::ui::canvas::diameter_mark);
            });
            for (name, origin) in [
                ("origin provided", crate::template::Origin::Provided),
                ("origin read-only", crate::template::Origin::Installed),
                ("origin yours", crate::template::Origin::User),
                ("origin project", crate::template::Origin::Project),
            ] {
                icon_cell(ui, name, |ui| {
                    let mark = crate::app::origin_mark(ui, Some(origin));
                    let _ = ui.add(egui::Button::new(mark).frame(false));
                });
            }
        });
    });
}
