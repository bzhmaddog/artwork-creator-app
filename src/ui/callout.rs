//! Callouts: the app's helper texts (explanations, empty states, tips, warnings) in a
//! rounded box, gray in the dark theme and tinted with their tone's color in the light
//! one, with an accent bar in that color along the left edge and a drawn icon, so they stand apart from the settings around them. Data shown
//! for information (sizes, counts, paths) stays plain weak text.

use egui::{
    Color32, CornerRadius, Frame, Label, Margin, Painter, Rect, Response, RichText, Sense, Stroke,
    Ui, Visuals, pos2, vec2,
};

use crate::ui::icon::Grid;
use crate::ui::tokens::{CALLOUT_BORDER_DARK, CALLOUT_FILL_DARK, CALLOUT_TEXT_DARK, STROKE};

/// What a callout says, which sets its color and icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// An explanation or an empty state: blue, an "i" in a circle.
    Info,
    /// How to do something: green, a light bulb.
    Tip,
    /// Something to look out for: amber, a triangle with "!".
    Warning,
    /// Something wrong: red, a triangle with "!".
    Error,
}

impl Tone {
    /// The tone's color, for the accent bar and the icon, and in the light theme the tint
    /// and the border.
    pub fn color(self, visuals: &Visuals) -> Color32 {
        match self {
            Tone::Info => visuals.hyperlink_color,
            Tone::Tip => crate::ui::tokens::tip(visuals),
            Tone::Warning => visuals.warn_fg_color,
            Tone::Error => visuals.error_fg_color,
        }
    }
}

/// Corner radius of a callout, in points.
const RADIUS: u8 = crate::ui::tokens::RADIUS_CALLOUT;
/// Width of the accent bar along the left edge, in points.
const BAR: f32 = 3.0;

/// A callout as wide as the room it is given, its text wrapped.
pub fn callout(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    show(ui, tone, RichText::new(text), false, None)
}

/// A callout as wide as the room it is given, with what `right` adds (a button) at its
/// right end, centered on the text.
pub fn callout_with(ui: &mut Ui, tone: Tone, text: &str, right: impl FnOnce(&mut Ui)) -> Response {
    show(ui, tone, RichText::new(text), false, Some(Box::new(right)))
}

/// A small callout, as wide as its text, for tight places: a menu, a table cell, a bar
/// of buttons.
pub fn callout_small(ui: &mut Ui, tone: Tone, text: &str) -> Response {
    show(ui, tone, RichText::new(text).small(), true, None)
}

/// What goes at the right end of a callout.
type Right<'a> = Option<Box<dyn FnOnce(&mut Ui) + 'a>>;

fn show(ui: &mut Ui, tone: Tone, text: RichText, compact: bool, right: Right) -> Response {
    let color = tone.color(ui.visuals());
    let icon = if compact { 13.0 } else { 16.0 };
    let pad: i8 = if compact { 4 } else { 7 };
    let (fill, border, ink) = if ui.visuals().dark_mode {
        (CALLOUT_FILL_DARK, CALLOUT_BORDER_DARK, CALLOUT_TEXT_DARK)
    } else {
        let text = ui.visuals().text_color();
        (color.gamma_multiply(0.08), color.gamma_multiply(0.35), text)
    };
    let frame = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(RADIUS)
        .inner_margin(Margin {
            left: BAR as i8 + pad + 2,
            right: pad + 2,
            top: pad,
            bottom: pad,
        });
    let response = frame
        .show(ui, |ui| {
            if !compact {
                ui.set_width(ui.available_width());
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = if compact { 5.0 } else { 8.0 };
                // The icon sits on the first line of the text.
                let line = ui.text_style_height(&egui::TextStyle::Body);
                let height = if compact { icon } else { line.max(icon) };
                let (rect, _) = ui.allocate_exact_size(vec2(icon, height), Sense::hover());
                let rect = Rect::from_center_size(rect.center(), vec2(icon, icon));
                paint_icon(ui.painter(), rect, tone, color, ui.visuals());
                let label = Label::new(text.color(ink)).wrap();
                match right {
                    None => {
                        ui.add(label);
                    }
                    Some(right) => {
                        // One row as tall as the button, the text wrapping left of it.
                        let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
                        let layout = egui::Layout::right_to_left(egui::Align::Center);
                        ui.allocate_ui_with_layout(row, layout, |ui| {
                            right(ui);
                            let left = egui::Layout::left_to_right(egui::Align::Center);
                            ui.with_layout(left, |ui| ui.add(label));
                        });
                    }
                }
            });
        })
        .response;
    let r = response.rect;
    let bar = Rect::from_min_max(r.min, pos2(r.left() + BAR, r.bottom()));
    let round = CornerRadius {
        nw: RADIUS,
        sw: RADIUS,
        ne: 0,
        se: 0,
    };
    ui.painter().rect_filled(bar, round, color);
    response
}

/// Draws `tone`'s icon in `rect`, in `color`, its marks cut out in the panel color.
pub(crate) fn paint_icon(
    painter: &Painter,
    rect: Rect,
    tone: Tone,
    color: Color32,
    visuals: &Visuals,
) {
    let g = Grid::mark(painter, rect, color);
    let cut = g.sign(visuals.panel_fill);
    match tone {
        Tone::Info => {
            // Lucide's info, filled: an "i" cut out of a disc.
            g.disc((12.0, 12.0), 10.0, color);
            g.dot((12.0, 7.5), cut);
            g.path(&[(12.0, 11.0), (12.0, 17.0)], false, 0.0, cut);
        }
        Tone::Tip => {
            // Lucide's lightbulb, filled: the bulb, a glint on its glass, its base.
            g.disc((12.0, 9.5), 7.0, color);
            g.rect_fill((8.5, 13.0), (15.5, 18.0), 1.0, color);
            g.path(&[(9.5, 21.0), (14.5, 21.0)], false, 0.0, g.bold());
            g.dot((9.5, 8.0), Stroke::new(STROKE, visuals.panel_fill));
        }
        Tone::Warning | Tone::Error => paint_warning(painter, rect, color, visuals.panel_fill),
    }
}

/// Draws the warning triangle in `rect`, in `color`, its "!" cut out in `cut`.
fn paint_warning(painter: &Painter, rect: Rect, color: Color32, cut: Color32) {
    // Lucide's triangle-alert, filled.
    let g = Grid::mark(painter, rect, color);
    g.fill(&[(12.0, 2.0), (22.5, 20.5), (1.5, 20.5)], color);
    let cut = g.sign(cut);
    g.path(&[(12.0, 8.5), (12.0, 13.5)], false, 0.0, cut);
    g.dot((12.0, 17.0), cut);
}

/// A warning triangle in `color` at the cursor, as tall as a line of text: drawn, so it
/// shows whatever the font has.
pub fn warning_icon(ui: &mut Ui, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
    let rect = Rect::from_center_size(rect.center(), egui::Vec2::splat(13.0));
    paint_warning(ui.painter(), rect, color, ui.visuals().panel_fill);
    response
}

/// How a checklist item came out (see [status_icon]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing fails it: a check mark in a green circle.
    Passed,
    /// Only warnings: "!" in an amber circle.
    Warning,
    /// An error fails it: a cross in a red circle.
    Failed,
}

/// A checklist item's mark, the size of [warning_icon]: a filled circle in the status'
/// color, its sign in white.
pub fn status_icon(ui: &mut Ui, status: Status) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
    let v = ui.visuals();
    let fill = match status {
        Status::Passed => crate::ui::tokens::tip(v),
        Status::Warning => v.warn_fg_color,
        Status::Failed => v.error_fg_color,
    };
    // A disc as tall as the line, its sign in white.
    let square = Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.height()));
    let g = Grid::mark(ui.painter(), square, fill);
    g.disc((12.0, 12.0), 10.0, fill);
    let ink = g.sign(Color32::WHITE);
    match status {
        Status::Passed => g.path(&[(7.0, 12.5), (10.5, 16.0), (17.0, 9.0)], false, 0.0, ink),
        Status::Failed => {
            g.path(&[(8.0, 8.0), (16.0, 16.0)], false, 0.0, ink);
            g.path(&[(16.0, 8.0), (8.0, 16.0)], false, 0.0, ink);
        }
        Status::Warning => {
            g.path(&[(12.0, 6.5), (12.0, 13.0)], false, 0.0, ink);
            g.dot((12.0, 17.0), ink);
        }
    }
    response
}

/// A warning triangle in `color`, as tall as a line of text, to put in a row or a
/// button: drawn, so it shows whatever the font has.
pub fn warning_mark(color: Color32) -> egui::Atom<'static> {
    egui::Atom::paint(egui::Vec2::splat(14.0), move |ui, args| {
        let rect = Rect::from_center_size(args.rect.center(), egui::Vec2::splat(13.0));
        paint_warning(ui.painter(), rect, color, ui.visuals().panel_fill);
    })
}

/// A field and what is wrong with its value, as a web form shows it: when `error` is
/// set, the field (added by `field`) is outlined in the error color (see
/// [mark_field]), with `error` in small text of that color right under it, as wide as
/// the field (see [field_error_text]). Returns the field's response.
pub fn field_error(
    ui: &mut Ui,
    error: Option<&str>,
    field: impl FnOnce(&mut Ui) -> Response,
) -> Response {
    // Always in the same child Ui, error or not: the field's id, which comes from its
    // Ui's, stays the same when an error comes or goes, and so does its focus.
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = FIELD_ERROR_GAP;
        let response = field(ui);
        if let Some(error) = error {
            mark_field(ui, response.rect);
            field_error_text(ui, error, response.rect.left(), response.rect.width());
        }
        response
    })
    .inner
}

/// Space between a wrong field and what is wrong with it, in points.
pub const FIELD_ERROR_GAP: f32 = 4.0;

/// Outlines field `rect` in the error color: its value is wrong. Inside its edge, so a
/// panel's edge doesn't cut it.
pub fn mark_field(ui: &Ui, rect: Rect) {
    let radius = ui.visuals().widgets.inactive.corner_radius;
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.5, ui.visuals().error_fg_color),
        egui::StrokeKind::Inside,
    );
}

/// What is wrong with a field, in small text of the error color, from `left` (the
/// field's left edge, under it) and at most `width` wide.
pub fn field_error_text(ui: &mut Ui, error: &str, left: f32, width: f32) {
    let color = ui.visuals().error_fg_color;
    ui.horizontal(|ui| {
        ui.add_space((left - ui.cursor().left()).max(0.0));
        ui.scope(|ui| {
            ui.set_max_width(width);
            ui.add(Label::new(RichText::new(error).small().color(color)).wrap());
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callout_fills_its_width_and_a_small_one_fits_its_text() {
        let ctx = egui::Context::default();
        let mut rects = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(300.0);
            rects.push(callout(ui, Tone::Info, "Short").rect);
            rects.push(callout_small(ui, Tone::Tip, "Short").rect);
            rects.push(callout(ui, Tone::Warning, &"A long warning. ".repeat(20)).rect);
        });
        out.textures_delta.clear();
        let [full, small, long] = [rects[0], rects[1], rects[2]];
        assert!((full.width() - 300.0).abs() < 1.0, "{full:?}");
        assert!(small.width() < 120.0, "{small:?}");
        assert!(
            long.width() <= 301.0 && long.height() > 3.0 * small.height(),
            "wrapped"
        );
        // Each tone has its own color, in both themes.
        for v in [Visuals::dark(), Visuals::light()] {
            let c = [Tone::Info, Tone::Tip, Tone::Warning, Tone::Error].map(|t| t.color(&v));
            for i in 0..c.len() {
                assert!(c[i + 1..].iter().all(|o| *o != c[i]));
            }
        }
    }

    #[test]
    fn a_field_keeps_its_id_when_its_error_comes_and_goes() {
        let ctx = egui::Context::default();
        let mut ids = Vec::new();
        for error in [None, Some("Wrong."), None] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut text = String::new();
                let response = field_error(ui, error, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut text))
                });
                ids.push(response.id);
            });
            out.textures_delta.clear();
        }
        assert!(ids.windows(2).all(|w| w[0] == w[1]), "{ids:?}");
    }

    /// Draws sample callouts in both themes to the PNG named by `CALLOUT_PREVIEW`, to
    /// look at them: `CALLOUT_PREVIEW=out.png cargo test callout_preview -- --ignored`.
    #[test]
    #[ignore]
    fn callout_preview() {
        let Ok(path) = std::env::var("CALLOUT_PREVIEW") else {
            return;
        };
        crate::ui::preview::render(&path, vec2(340.0, 460.0), |ui| {
            ui.heading("Variables");
            callout(
                ui,
                Tone::Info,
                "No variables yet. Add one, then use it with a field's fx button, a color picker or a text's link button.",
            );
            ui.add_space(6.0);
            let _ = ui.button("Add a variable");
            ui.add_space(10.0);
            ui.heading("Effects");
            callout(
                ui,
                Tone::Tip,
                "Applied top to bottom. Drag the dots to reorder.",
            );
            ui.add_space(10.0);
            ui.heading("Image");
            callout(ui, Tone::Warning, "Printed at 96 DPI: it may look blurry.");
            ui.add_space(10.0);
            callout_with(
                ui,
                Tone::Error,
                "This effect's plugin isn't installed.",
                |ui| {
                    let _ = ui.button("Install");
                },
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label("Shape layer");
                callout_small(ui, Tone::Info, "Add a shape layer first");
            });
            ui.add_space(6.0);
            callout_small(ui, Tone::Tip, "Ctrl+click to select several files");
        });
    }
}
