//! Setting the template reference's scale by a known length: two points clicked on it,
//! then the real distance between them typed, and the reference is scaled (uniformly,
//! about the first point) so that they are that far apart.

use super::*;

/// The reference's scale being set: the points clicked so far (page mm), then the length
/// typed.
pub struct Measure {
    /// The reference layer.
    pub layer: u64,
    points: Vec<P2>,
    /// The real length, as typed (mm).
    length: String,
    /// The field has been focused once.
    focused: bool,
}

impl Measure {
    pub fn new(layer: u64) -> Self {
        Self {
            layer,
            points: Vec::new(),
            length: String::new(),
            focused: false,
        }
    }
}

/// Within this angle of level or plumb, the line snaps to it.
const SNAP_DEG: f32 = 3.0;
/// Or within this many screen pixels of it, for a short line.
const SNAP_PX: f32 = 6.0;

/// `p` held level with or plumb under `from`, whichever is nearer: always with Shift,
/// and when it is nearly so (within [SNAP_DEG], or [SNAP_PX] at `px_per_mm`) unless Alt
/// places it freely.
fn constrained(from: P2, p: P2, keys: egui::Modifiers, px_per_mm: f32) -> P2 {
    let (dx, dy) = ((p[0] - from[0]).abs(), (p[1] - from[1]).abs());
    let (along, off) = (dx.max(dy), dx.min(dy));
    let near = off <= along * SNAP_DEG.to_radians().tan() || off * px_per_mm <= SNAP_PX;
    if !(keys.shift || near && !keys.alt) {
        return p;
    }
    if dx >= dy {
        [p[0], from[1]]
    } else {
        [from[0], p[1]]
    }
}

/// Screen pixels per page mm.
fn px_per_mm(cam: Camera, rect: Rect) -> f32 {
    let (a, b) = (
        cam.to_screen(rect, [0.0, 0.0]),
        cam.to_screen(rect, [1.0, 0.0]),
    );
    (b - a).length()
}

fn distance(a: P2, b: P2) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// A length typed in mm ("30", "30,5", "30 mm"), if it is one above zero.
pub(super) fn parse_length(s: &str) -> Option<f32> {
    let s = s.trim();
    let s = s.strip_suffix("mm").unwrap_or(s).trim().replace(',', ".");
    s.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// Scales `layer` by `k` about the page point `fixed`, which stays where it is.
pub fn scale_about(layer: &mut Layer, fixed: P2, k: f32) {
    let c = layer.transform.center;
    layer.transform.center = [
        fixed[0] + (c[0] - fixed[0]) * k,
        fixed[1] + (c[1] - fixed[1]) * k,
    ];
    layer.transform.scale = layer.transform.scale.map(|s| s * k);
}

/// While measuring: the left clicks place the two points (the line snapping level or
/// plumb when nearly so; Shift keeps it so, Alt places it freely), Esc ends it. Returns whether it took the pointer (nothing is selected then).
pub(super) fn input(
    ui: &egui::Ui,
    doc: &Document,
    measure: &mut Option<Measure>,
    cam: Camera,
    rect: Rect,
    response: &egui::Response,
    hover: Option<Pos2>,
) -> bool {
    let Some(m) = measure else {
        return false;
    };
    // The reference gone (removed, or editing ended): nothing to measure.
    if !crate::template::edit::is_reference(doc, m.layer) {
        *measure = None;
        return false;
    }
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        *measure = None;
        return true;
    }
    if m.points.len() < 2 {
        if hover.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if response.clicked_by(PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos()
        {
            let at = cam.to_mm(rect, p);
            let keys = ui.input(|i| i.modifiers);
            let at = match m.points.first() {
                Some(&from) => constrained(from, at, keys, px_per_mm(cam, rect)),
                None => at,
            };
            // Two points apart: a length to scale by.
            if m.points
                .first()
                .is_none_or(|&from| distance(from, at) > 1e-3)
            {
                m.points.push(at);
            }
        }
    }
    true
}

/// The line measured, from the first point to the second (or to the pointer), its ends
/// marked, and its length on the page.
pub(super) fn paint(
    ui: &egui::Ui,
    measure: &Option<Measure>,
    cam: Camera,
    rect: Rect,
    hover: Option<Pos2>,
) {
    let Some(m) = measure else { return };
    let Some(&from) = m.points.first() else {
        return;
    };
    let keys = ui.input(|i| i.modifiers);
    let scale = px_per_mm(cam, rect);
    let to = m
        .points
        .get(1)
        .copied()
        .or_else(|| hover.map(|h| constrained(from, cam.to_mm(rect, h), keys, scale)));
    let painter = ui.painter_at(rect);
    let a = cam.to_screen(rect, from);
    painter.circle_filled(a, 4.0, ACCENT);
    let Some(to) = to else { return };
    let b = cam.to_screen(rect, to);
    painter.line_segment([a, b], Stroke::new(2.0, ACCENT));
    painter.circle_filled(b, 4.0, ACCENT);
    let text = format!("{:.1} mm", distance(from, to));
    let at = a + (b - a) / 2.0 + vec2(8.0, -8.0);
    let font = egui::FontId::proportional(13.0);
    let galley = painter.layout_no_wrap(text, font, Color32::WHITE);
    let back = Rect::from_min_size(at - vec2(0.0, galley.size().y), galley.size()).expand(3.0);
    painter.rect_filled(back, 3.0, ACCENT);
    painter.galley(back.min + vec2(3.0, 3.0), galley, Color32::WHITE);
}

/// Once both points are placed: a box beside the second one asking for the real length,
/// with Apply (or Enter) and Cancel (or Esc). Applying scales the reference. Returns true
/// if the document changed.
pub(super) fn dialog(
    ctx: &egui::Context,
    doc: &mut Document,
    measure: &mut Option<Measure>,
    cam: Camera,
    rect: Rect,
) -> bool {
    let Some(m) = measure else { return false };
    let [Some(&a), Some(&b)] = [m.points.first(), m.points.get(1)] else {
        return false;
    };
    let measured = distance(a, b);
    let length = parse_length(&m.length);
    let (mut apply, mut cancel) = (false, false);
    let at = cam.to_screen(rect, b) + vec2(12.0, 12.0);
    egui::Area::new(egui::Id::unique("reference_measure"))
        .fixed_pos(at)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(260.0);
                ui.label(tr!(
                    "REFERENCE_SCALE_MEASURED",
                    length = format!("{measured:.1}")
                ));
                ui.horizontal(|ui| {
                    ui.label(tr!("REFERENCE_SCALE_REAL"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut m.length)
                            .desired_width(70.0)
                            .hint_text("30"),
                    );
                    if !m.focused {
                        field.request_focus();
                        m.focused = true;
                    }
                    ui.label("mm");
                    apply |= field.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && length.is_some();
                });
                ui.add_space(4.0);
                let (ok, no) =
                    crate::app::dialog_buttons(ui, tr!("REFERENCE_SCALE_APPLY"), length.is_some());
                apply |= ok;
                cancel |= no;
            });
        });
    cancel |= ctx.input(|i| i.key_pressed(Key::Escape));
    if cancel {
        *measure = None;
        return false;
    }
    let (true, Some(length)) = (apply, length) else {
        return false;
    };
    let id = m.layer;
    *measure = None;
    match doc.layer_mut(id) {
        Some(layer) => {
            scale_about(layer, a, length / measured);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;

    #[test]
    fn a_nearly_level_or_plumb_line_snaps_to_it() {
        let none = egui::Modifiers::NONE;
        // 2° off level over 100 mm: level.
        let p = [100.0, 100.0 * 2f32.to_radians().tan()];
        assert_eq!(constrained([0.0; 2], p, none, 4.0), [100.0, 0.0]);
        // Nearly plumb, upward.
        assert_eq!(constrained([0.0; 2], [2.0, -80.0], none, 4.0), [0.0, -80.0]);
        // 10° off: left as it is, unless Shift.
        let p = [100.0, 100.0 * 10f32.to_radians().tan()];
        assert_eq!(constrained([0.0; 2], p, none, 4.0), p);
        assert_eq!(
            constrained([0.0; 2], p, egui::Modifiers::SHIFT, 4.0),
            [100.0, 0.0]
        );
        // A short line a pixel off: snapped, though steeper than 3°.
        assert_eq!(constrained([0.0; 2], [5.0, 1.0], none, 1.0), [5.0, 0.0]);
        // Alt places it freely.
        let p = [100.0, 2.0];
        assert_eq!(constrained([0.0; 2], p, egui::Modifiers::ALT, 4.0), p);
    }
}
