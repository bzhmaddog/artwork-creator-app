//! Setting the template reference's scale by a known length: a distance (two points
//! clicked on it) or a diameter (a circle, its center clicked, then a point of its edge),
//! adjusted by dragging, then the real length typed in its label, and the reference is
//! scaled (uniformly, about the line's first point or the circle's center) so that it
//! measures that.

use super::*;

/// What is measured on the reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeasureKind {
    /// The distance between two points.
    #[default]
    Distance,
    /// A circle's diameter: its center, then a point of its edge.
    Diameter,
}

/// The reference's scale being set: the points clicked so far (page mm: a line's two
/// ends, or a circle's center then a point of its edge), then the length typed.
pub struct Measure {
    /// The reference layer.
    pub layer: u64,
    pub kind: MeasureKind,
    points: Vec<P2>,
    /// The real length, as typed (mm).
    length: String,
    /// The label's field has been focused once (again after a click or a drag on the
    /// canvas, which takes the focus).
    focused: bool,
    /// What is being dragged, and where the pointer was last (page mm).
    grab: Option<(Grab, P2)>,
    /// The line or circle is being drawn by a drag: its first point placed where it
    /// started, the second goes where it ends.
    drawing: bool,
}

impl Measure {
    pub fn new(layer: u64, kind: MeasureKind) -> Self {
        Self {
            layer,
            kind,
            points: Vec::new(),
            length: String::new(),
            focused: false,
            grab: None,
            drawing: false,
        }
    }
}

/// The length measured from the two points: their distance, or the circle's diameter.
fn measured(kind: MeasureKind, a: P2, b: P2) -> f32 {
    match kind {
        MeasureKind::Distance => distance(a, b),
        MeasureKind::Diameter => 2.0 * distance(a, b),
    }
}

/// What a drag takes, once both points are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    /// One end of the line: the other stays.
    End(usize),
    /// The circle's edge, or the point on it: its size changes, its center stays.
    Rim,
    /// The whole line or circle (a circle by its center or its inside).
    Move,
}

/// How near (screen points) a point must be to be grabbed.
const HANDLE_PX: f32 = 8.0;
/// How near (screen points) the line or the circle's edge must be.
const EDGE_PX: f32 = 6.0;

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
pub fn parse_length(s: &str) -> Option<f32> {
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

/// What a drag from the screen point `p` takes, if anything.
fn hit(m: &Measure, p: Pos2, cam: Camera, rect: Rect) -> Option<Grab> {
    let [Some(&a), Some(&b)] = [m.points.first(), m.points.get(1)] else {
        return None;
    };
    let (sa, sb) = (cam.to_screen(rect, a), cam.to_screen(rect, b));
    let (da, db) = (sa.distance(p), sb.distance(p));
    match m.kind {
        MeasureKind::Distance => {
            if da.min(db) <= HANDLE_PX {
                return Some(Grab::End(usize::from(db < da)));
            }
            let ab = sb - sa;
            let t = ((p - sa).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            ((sa + ab * t).distance(p) <= EDGE_PX).then_some(Grab::Move)
        }
        MeasureKind::Diameter => {
            let r = sa.distance(sb);
            if db <= HANDLE_PX || (da - r).abs() <= EDGE_PX {
                Some(Grab::Rim)
            } else {
                (da < r || da <= HANDLE_PX).then_some(Grab::Move)
            }
        }
    }
}

/// The cursor over what a drag would take.
fn cursor(grab: Grab, dragging: bool) -> CursorIcon {
    match grab {
        Grab::Move if dragging => CursorIcon::Grabbing,
        Grab::Move => CursorIcon::Grab,
        Grab::End(_) | Grab::Rim => CursorIcon::Crosshair,
    }
}

/// Applies a drag of `grab` to the pointer at `at` (page mm), from `last`.
fn drag(m: &mut Measure, grab: Grab, last: P2, at: P2, keys: egui::Modifiers, px_per_mm: f32) {
    match grab {
        Grab::End(i) => {
            let other = m.points[1 - i];
            let q = constrained(other, at, keys, px_per_mm);
            if distance(other, q) > 1e-3 {
                m.points[i] = q;
            }
        }
        Grab::Move => {
            let d = [at[0] - last[0], at[1] - last[1]];
            for p in &mut m.points {
                *p = [p[0] + d[0], p[1] + d[1]];
            }
        }
        Grab::Rim => {
            if distance(m.points[0], at) > 1e-3 {
                m.points[1] = at;
            }
        }
    }
}

/// While measuring: two left clicks, or a drag from the first to the second, place the
/// two points (a line's second end snapping level or plumb when nearly so; Shift keeps
/// it so, Alt places it freely); then a drag
/// moves a line's end (snapping the same way), the line or the circle, or the circle's
/// edge (its size). Esc ends it. Returns whether it took the pointer (nothing is
/// selected then).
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
    let keys = ui.input(|i| i.modifiers);
    let scale = px_per_mm(cam, rect);
    if m.points.len() < 2 {
        if hover.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        // Drawn by a drag: its first point where it starts, the second where it ends.
        if m.points.is_empty()
            && response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            m.points.push(cam.to_mm(rect, origin));
            m.drawing = true;
        }
        let released = m.drawing && response.drag_stopped();
        // Or by two clicks.
        let clicked = response.clicked_by(PointerButton::Primary);
        if (released || clicked)
            && let Some(p) = response.interact_pointer_pos()
        {
            m.drawing = false;
            let at = cam.to_mm(rect, p);
            let at = match (m.points.first(), m.kind) {
                (Some(&from), MeasureKind::Distance) => constrained(from, at, keys, scale),
                _ => at,
            };
            // Two points apart: a length to scale by (a drag ending where it started
            // leaves the first point, for a click to place the second).
            if m.points
                .first()
                .is_none_or(|&from| distance(from, at) > 1e-3)
            {
                m.points.push(at);
            }
        }
        return true;
    }
    // Both placed: adjusted by dragging.
    if response.drag_started_by(PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        m.grab = hit(m, origin, cam, rect).map(|g| (g, cam.to_mm(rect, origin)));
    }
    if let Some((grab, last)) = m.grab {
        if response.dragged_by(PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos()
        {
            let at = cam.to_mm(rect, p);
            drag(m, grab, last, at, keys, scale);
            m.grab = Some((grab, at));
        }
        ui.ctx().set_cursor_icon(cursor(grab, true));
    } else if let Some(g) = hover.and_then(|h| hit(m, h, cam, rect)) {
        ui.ctx().set_cursor_icon(cursor(g, false));
    }
    // A click or a drag on the canvas takes the focus from the label's field: given back.
    if response.drag_stopped() || response.clicked() {
        m.grab = None;
        m.focused = false;
    }
    true
}

/// A point's handle: an accent dot ringed in white.
fn handle(painter: &egui::Painter, at: Pos2) {
    painter.circle(at, 3.0, ACCENT, Stroke::new(1.0, Color32::WHITE));
}

/// Gap between the label and the point it is beside, in screen points.
const LABEL_GAP: f32 = 8.0;

/// Where a label of `size` goes (screen), for a line from `a` to `b` or a circle around
/// `a` through `b`: the first place, in order, that is whole inside `canvas`, out of
/// `bar` (`LABEL_MARGIN` from both), off the line (the circle's radius) and, for a
/// circle, off its outline, so neither is ever under it.
///
/// For a line: beside its middle, then `b`, then `a`, each time above right, below left,
/// above left, then below right of it; then centered above, then below, its middle.
/// For a circle, outside it first: just past its edge's point, then around the circle
/// from there, a little further each way in turn; then inside it, when it has the room:
/// beside its center, then centered above or below it.
///
/// Last, these moved in from the canvas' edges and out of the bar ([place]): the first
/// still clear of what it measures, or else the first.
fn label_rect(
    kind: MeasureKind,
    a: Pos2,
    b: Pos2,
    size: egui::Vec2,
    canvas: Rect,
    bar: Rect,
) -> Rect {
    let g = LABEL_GAP;
    let beside = |p: Pos2| {
        [
            vec2(g, -g - size.y),
            vec2(-g - size.x, g),
            vec2(-g - size.x, -g - size.y),
            vec2(g, g),
        ]
        .map(|d| Rect::from_min_size(p + d, size))
    };
    let above_below = |p: Pos2| {
        let x = p.x - size.x / 2.0;
        [
            Rect::from_min_size(Pos2::new(x, p.y - g - size.y), size),
            Rect::from_min_size(Pos2::new(x, p.y + g), size),
        ]
    };
    let radius = a.distance(b);
    let mut spots: Vec<Rect> = Vec::new();
    match kind {
        MeasureKind::Distance => {
            let middle = a + (b - a) / 2.0;
            for p in [middle, b, a] {
                spots.extend(beside(p));
            }
            spots.extend(above_below(middle));
        }
        MeasureKind::Diameter => {
            // Outside: centered on a direction from the center, far enough along it to
            // be past the circle (by its own extent that way).
            let start = (b - a).angle();
            for i in 0..=12 {
                for side in [1.0, -1.0] {
                    if i == 0 && side < 0.0 || i == 12 && side < 0.0 {
                        continue;
                    }
                    let angle = start + side * i as f32 * std::f32::consts::PI / 12.0;
                    let u = egui::Vec2::angled(angle);
                    let reach = u.x.abs() * size.x / 2.0 + u.y.abs() * size.y / 2.0;
                    let c = a + u * (radius + g + reach);
                    spots.push(Rect::from_center_size(c, size));
                }
            }
            // Inside.
            spots.extend(beside(a));
            spots.extend(above_below(a));
        }
    }
    let room = canvas.shrink(LABEL_MARGIN);
    let keep_out = bar.expand(LABEL_MARGIN);
    // A little room around it, for the lines' width and the points' handles.
    let clear = |r: &Rect| {
        let r = r.expand(4.0);
        !crosses(r, a, b) && (kind == MeasureKind::Distance || off_circle(r, a, radius))
    };
    if let Some(r) = spots
        .iter()
        .find(|r| room.contains_rect(**r) && !r.intersects(keep_out) && clear(r))
    {
        return *r;
    }
    let moved: Vec<Rect> = spots.iter().map(|r| place(*r, canvas, bar)).collect();
    moved.iter().find(|r| clear(r)).copied().unwrap_or(moved[0])
}

/// Whether `r` is wholly outside the circle around `c` of `radius`, or wholly inside it:
/// its outline doesn't cross it.
fn off_circle(r: Rect, c: Pos2, radius: f32) -> bool {
    let nearest = c.clamp(r.min, r.max).distance(c);
    let farthest = [
        r.left_top(),
        r.right_top(),
        r.left_bottom(),
        r.right_bottom(),
    ]
    .map(|p| p.distance(c))
    .into_iter()
    .fold(0.0_f32, f32::max);
    nearest > radius || farthest < radius
}

/// Whether the segment from `a` to `b` crosses `r`, or lies in it (Liang-Barsky).
fn crosses(r: Rect, a: Pos2, b: Pos2) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [
        (-d.x, a.x - r.left()),
        (d.x, r.right() - a.x),
        (-d.y, a.y - r.top()),
        (d.y, r.bottom() - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// The width of the diameter's mark (Ø) before its length, in screen points.
const MARK_W: f32 = 9.0;

/// The diameter's mark (Ø), drawn in `rect` rather than typed: the fonts' Ø sits off the
/// digits' line.
pub(crate) fn diameter_mark(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.36;
    let s = Stroke::new(1.2, color);
    painter.circle_stroke(c, r, s);
    let d = vec2(r * 1.25, -r * 1.25);
    painter.line_segment([c - d, c + d], s);
}

/// The line measured, from the first point to the second (or to the pointer), or the
/// circle around the first through the second, its points marked; while the second
/// point is being placed, its length in a label (once placed, the label is the field the
/// real length is typed in: see [dialog]).
pub(super) fn paint(
    ui: &egui::Ui,
    measure: &Option<Measure>,
    cam: Camera,
    rect: Rect,
    bar: Rect,
    hover: Option<Pos2>,
) {
    let Some(m) = measure else { return };
    let Some(&from) = m.points.first() else {
        return;
    };
    let keys = ui.input(|i| i.modifiers);
    let scale = px_per_mm(cam, rect);
    let placed = m.points.get(1).copied();
    let to = placed.or_else(|| {
        let at = cam.to_mm(rect, hover?);
        Some(match m.kind {
            MeasureKind::Distance => constrained(from, at, keys, scale),
            MeasureKind::Diameter => at,
        })
    });
    let painter = ui.painter_at(rect);
    let a = cam.to_screen(rect, from);
    let Some(to) = to else {
        handle(&painter, a);
        return;
    };
    let b = cam.to_screen(rect, to);
    let stroke = Stroke::new(2.0, ACCENT);
    match m.kind {
        MeasureKind::Distance => {
            painter.line_segment([a, b], stroke);
        }
        MeasureKind::Diameter => {
            painter.circle_stroke(a, a.distance(b), stroke);
            painter.line_segment([a, b], Stroke::new(1.0, ACCENT));
        }
    }
    handle(&painter, a);
    handle(&painter, b);
    if placed.is_some() {
        return;
    }
    let diameter = m.kind == MeasureKind::Diameter;
    let length = measured(m.kind, from, to);
    let clip = painter.clip_rect();
    let spot = |size| label_rect(m.kind, a, b, size, clip, bar);
    paint_length_label(&painter, spot, diameter, length);
}

/// A length shown on the canvas beside what it measures, while it is drawn: white on
/// the accent color, a diameter's mark (Ø) before it and mm after it, where `spot` puts
/// a label of the size it is given (see [label_rect]).
pub fn paint_length_label(
    painter: &egui::Painter,
    spot: impl FnOnce(egui::Vec2) -> Rect,
    diameter: bool,
    length: f32,
) {
    let text = format!("{length:.1} mm");
    let font = egui::FontId::proportional(13.0);
    let galley = painter.layout_no_wrap(text, font, Color32::WHITE);
    let mark = if diameter { MARK_W + 1.0 } else { 0.0 };
    let size = galley.size() + vec2(mark, 0.0);
    let inner = spot(size + vec2(6.0, 6.0)).shrink(3.0);
    painter.rect_filled(inner.expand(3.0), 3.0, ACCENT);
    if diameter {
        let r = Rect::from_min_size(inner.min, vec2(MARK_W, size.y));
        diameter_mark(painter, r, Color32::WHITE);
    }
    painter.galley(inner.min + vec2(mark, 0.0), galley, Color32::WHITE);
}

/// Least gap between the label and the canvas' edges (the rulers', when shown), in points.
const LABEL_MARGIN: f32 = 8.0;

/// Where to show a label wanted at `r` (screen): inside `canvas` and out of `bar` (the
/// tool bar over its top left), `LABEL_MARGIN` from both; below the bar, or right of it
/// when that is the shorter move.
fn place(r: Rect, canvas: Rect, bar: Rect) -> Rect {
    let r = r.translate(into(r, canvas.shrink(LABEL_MARGIN)));
    let keep_out = bar.expand(LABEL_MARGIN);
    if !r.intersects(keep_out) {
        return r;
    }
    let down = keep_out.bottom() - r.top();
    let right = keep_out.right() - r.left();
    if down <= right {
        r.translate(vec2(0.0, down))
    } else {
        r.translate(vec2(right, 0.0))
    }
}

/// Where a label of `size` showing a shape's `dim` goes (screen), the shape within
/// `bounds` (screen): outside it, a width centered above it (else below), a height or a
/// diameter right of its middle (else left, then above, then below), a corner radius
/// beside its top right corner (else another corner). The first of these whole inside
/// `canvas` (`LABEL_MARGIN` in) and clear of `avoid` (the bars over the canvas, the
/// labels already placed); else the first, moved in from the canvas' edges.
pub fn shape_label_rect(
    bounds: Rect,
    dim: crate::template::detect::Dim,
    size: egui::Vec2,
    canvas: Rect,
    avoid: &[Rect],
) -> Rect {
    use crate::template::detect::Dim;
    let g = LABEL_GAP;
    let b = bounds;
    let (w, h) = (size.x, size.y);
    let at = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), size);
    let above = at(b.center().x - w / 2.0, b.top() - g - h);
    let below = at(b.center().x - w / 2.0, b.bottom() + g);
    let right = at(b.right() + g, b.center().y - h / 2.0);
    let left = at(b.left() - g - w, b.center().y - h / 2.0);
    let spots = match dim {
        Dim::Width => vec![above, below],
        Dim::Height | Dim::Diameter => vec![right, left, above, below],
        Dim::Radius => vec![
            at(b.right() + g, b.top() - g - h),
            at(b.right() + g, b.bottom() + g),
            at(b.left() - g - w, b.top() - g - h),
            at(b.left() - g - w, b.bottom() + g),
        ],
    };
    let room = canvas.shrink(LABEL_MARGIN);
    let clear = |r: &Rect| avoid.iter().all(|a| !r.intersects(a.expand(4.0)));
    spots
        .iter()
        .find(|r| room.contains_rect(**r) && clear(r))
        .copied()
        .unwrap_or_else(|| spots[0].translate(into(spots[0], room)))
}

/// How far to move `r` for it to lie inside `bounds` (its top left kept in when it is
/// larger).
fn into(r: Rect, bounds: Rect) -> egui::Vec2 {
    let axis = |lo: f32, hi: f32, min: f32, max: f32| {
        if hi > max {
            (max - hi).max(min - lo)
        } else {
            (min - lo).max(0.0)
        }
    };
    vec2(
        axis(r.left(), r.right(), bounds.left(), bounds.right()),
        axis(r.top(), r.bottom(), bounds.top(), bounds.bottom()),
    )
}

/// The label once what it measures is placed: the same, but a field, `measured` shown
/// faded in it until the real length is typed (`text`), mm after it. Returns the
/// field's response.
pub fn length_field(
    ui: &mut egui::Ui,
    mark: Mark,
    text: &mut String,
    measured: f32,
    tip: &str,
) -> egui::Response {
    let white = Color32::WHITE;
    let visuals = ui.visuals_mut();
    visuals.text_cursor.stroke.color = white;
    visuals.selection.bg_fill = white.gamma_multiply(0.35);
    visuals.override_text_color = Some(white);
    let frame = egui::Frame::new()
        .fill(ACCENT)
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.horizontal(|ui| {
                let font = egui::TextStyle::Body.resolve(ui.style());
                match mark {
                    Mark::None => {}
                    Mark::Diameter => {
                        let h = ui.text_style_height(&egui::TextStyle::Body);
                        let size = vec2(MARK_W, h);
                        let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                        diameter_mark(ui.painter(), r, white);
                    }
                    Mark::Name(name) => {
                        ui.label(egui::RichText::new(name).color(white.gamma_multiply(0.75)));
                        ui.add_space(3.0);
                    }
                }
                let measured_text = format!("{measured:.1}");
                // As wide as what it shows, so that mm follows it closely.
                let shown = if text.is_empty() {
                    measured_text.clone()
                } else {
                    text.clone()
                };
                let width = ui.painter().layout_no_wrap(shown, font, white).size().x;
                let hint = egui::RichText::new(measured_text).color(white.gamma_multiply(0.7));
                let field = ui.add(
                    egui::TextEdit::singleline(text)
                        .frame(egui::Frame::NONE)
                        .text_color(white)
                        .hint_text(hint)
                        .desired_width(width + 2.0)
                        .margin(egui::Margin::ZERO)
                        // On the line of the mark and mm, the field being taller than
                        // its text.
                        .align(egui::Align2::LEFT_CENTER),
                );
                ui.add_space(2.0);
                ui.label("mm");
                field
            })
            .inner
        });
    frame.response.on_hover_text(tip);
    frame.inner
}

/// What goes before the length in a [length_field]: nothing, a diameter's mark (Ø), or
/// the short name of what it is ("w", "h", "r").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark<'a> {
    None,
    Diameter,
    Name(&'a str),
}

/// Once both points are placed: the label, a field showing the length measured, where
/// the real one is typed, kept inside the canvas; Enter scales the reference (about the
/// line's first point or the circle's center), or with nothing typed takes the length
/// measured as it is (the scale left alone); Esc stops. Returns true if the document changed.
pub(super) fn dialog(
    ctx: &egui::Context,
    doc: &mut Document,
    measure: &mut Option<Measure>,
    cam: Camera,
    rect: Rect,
    bar: Rect,
) -> bool {
    let Some(m) = measure else { return false };
    let [Some(&a), Some(&b)] = [m.points.first(), m.points.get(1)] else {
        return false;
    };
    let measured = measured(m.kind, a, b);
    let length = parse_length(&m.length);
    let (mut apply, mut keep) = (false, false);
    let (sa, sb) = (cam.to_screen(rect, a), cam.to_screen(rect, b));
    // Beside a point, on the canvas, never over the panels beside it or the tool bar:
    // placed by its size when last shown.
    let id = egui::Id::unique("reference_measure_label");
    let size = ctx
        .memory(|mem| mem.area_rect(id))
        .map_or(vec2(90.0, 20.0), |r| r.size());
    egui::Area::new(id)
        .fixed_pos(label_rect(m.kind, sa, sb, size, rect, bar).min)
        .pivot(egui::Align2::LEFT_TOP)
        .constrain_to(rect.shrink(LABEL_MARGIN))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let diameter = m.kind == MeasureKind::Diameter;
            let mark = if diameter { Mark::Diameter } else { Mark::None };
            let tip = tr!("REFERENCE_SCALE_LABEL_HINT");
            let field = length_field(ui, mark, &mut m.length, measured, tip);
            if !m.focused && m.grab.is_none() {
                field.request_focus();
                m.focused = true;
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                match length {
                    Some(_) => apply = true,
                    // Nothing typed: the length measured, shown in it, taken as it is.
                    None if m.length.trim().is_empty() => keep = true,
                    // Not a length: the field keeps the focus.
                    None => m.focused = false,
                }
            }
        });
    if keep {
        *measure = None;
        return false;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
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
impl Measure {
    /// Both points placed: `a` then `b` (page mm).
    pub fn placed(layer: u64, kind: MeasureKind, a: P2, b: P2) -> Self {
        Self {
            points: vec![a, b],
            ..Self::new(layer, kind)
        }
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;

    #[test]
    fn a_label_goes_beside_a_point_where_it_fits() {
        let canvas = Rect::from_min_max(Pos2::new(300.0, 0.0), Pos2::new(1000.0, 600.0));
        let bar = Rect::from_min_size(Pos2::new(308.0, 8.0), vec2(120.0, 32.0));
        let size = vec2(60.0, 20.0);
        let spot = |kind, a: (f32, f32), b: (f32, f32)| {
            let (a, b) = (Pos2::new(a.0, a.1), Pos2::new(b.0, b.1));
            label_rect(kind, a, b, size, canvas, bar).min
        };
        use MeasureKind::{Diameter, Distance};
        // Room above right of the line's middle (600, 300).
        assert_eq!(
            spot(Distance, (500.0, 300.0), (700.0, 300.0)),
            Pos2::new(608.0, 272.0)
        );
        // Its middle at the right edge: below left of it.
        assert_eq!(
            spot(Distance, (980.0, 300.0), (980.0, 320.0)),
            Pos2::new(912.0, 318.0)
        );
        // Its middle near the tool bar: below right of it, the only side clear of both
        // the bar and the canvas' top.
        assert_eq!(
            spot(Distance, (330.0, 30.0), (600.0, 30.0)),
            Pos2::new(473.0, 38.0)
        );
        // A circle: outside it, just past its edge's point.
        assert_eq!(
            spot(Diameter, (500.0, 300.0), (600.0, 300.0)),
            Pos2::new(608.0, 290.0)
        );
        // No room past its edge's point (the canvas' right edge): elsewhere around it,
        // still outside, off its outline.
        let (a, b) = (Pos2::new(900.0, 300.0), Pos2::new(980.0, 300.0));
        let r = label_rect(Diameter, a, b, size, canvas, bar);
        assert!(canvas.shrink(LABEL_MARGIN).contains_rect(r), "{r:?}");
        assert!(a.clamp(r.min, r.max).distance(a) > 84.0, "outside: {r:?}");
        // No room around it: inside it, beside its center, off its radius.
        let square = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let (a, b) = (Pos2::new(100.0, 100.0), Pos2::new(100.0, 10.0));
        let r = label_rect(Diameter, a, b, size, square, Rect::NOTHING);
        assert_eq!(r.min, Pos2::new(108.0, 72.0));
        // A falling line: above right of its middle would be on it; above left is not.
        assert_eq!(
            spot(Distance, (500.0, 300.0), (700.0, 100.0)),
            Pos2::new(532.0, 172.0)
        );
        // A line too short for the corners around it, in a small canvas: centered above
        // its middle, not on it.
        let small = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 60.0));
        let (a, b) = (Pos2::new(45.0, 40.0), Pos2::new(55.0, 40.0));
        let r = label_rect(Distance, a, b, size, small, Rect::NOTHING);
        assert_eq!(r.min, Pos2::new(20.0, 12.0));
    }

    #[test]
    fn a_rect_is_off_a_circle_outline_or_not() {
        let c = Pos2::new(0.0, 0.0);
        let r = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), vec2(10.0, 10.0));
        assert!(off_circle(r(-5.0, -5.0), c, 50.0), "inside");
        assert!(off_circle(r(60.0, -5.0), c, 50.0), "outside");
        assert!(!off_circle(r(45.0, -5.0), c, 50.0), "across it");
    }

    #[test]
    fn a_segment_crosses_a_rect_or_not() {
        let r = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(10.0, 10.0));
        let p = |x: f32, y: f32| Pos2::new(x, y);
        assert!(crosses(r, p(-5.0, 5.0), p(15.0, 5.0)), "through it");
        assert!(crosses(r, p(2.0, 2.0), p(3.0, 3.0)), "inside it");
        assert!(crosses(r, p(5.0, 5.0), p(50.0, 50.0)), "from inside out");
        assert!(!crosses(r, p(-5.0, 12.0), p(15.0, 12.0)), "below it");
        assert!(!crosses(r, p(12.0, -5.0), p(30.0, 20.0)), "past its corner");
    }

    #[test]
    fn a_label_keeps_out_of_the_tool_bar() {
        let canvas = Rect::from_min_max(Pos2::new(300.0, 0.0), Pos2::new(1000.0, 600.0));
        let bar = Rect::from_min_size(Pos2::new(308.0, 8.0), vec2(120.0, 32.0));
        let r = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), vec2(60.0, 20.0));
        // Under the bar's left: moved below it.
        assert_eq!(
            place(r(320.0, 20.0), canvas, bar).min,
            Pos2::new(320.0, 48.0)
        );
        // Over its right end: moved right of it, the shorter way.
        assert_eq!(
            place(r(420.0, 30.0), canvas, bar).min,
            Pos2::new(436.0, 30.0)
        );
        // Clear of it: where it was.
        assert_eq!(
            place(r(500.0, 20.0), canvas, bar).min,
            Pos2::new(500.0, 20.0)
        );
        // No bar.
        assert_eq!(
            place(r(320.0, 20.0), canvas, Rect::NOTHING).min,
            Pos2::new(320.0, 20.0)
        );
    }

    #[test]
    fn a_label_is_moved_into_the_canvas() {
        let canvas = Rect::from_min_max(Pos2::new(300.0, 0.0), Pos2::new(1000.0, 600.0));
        let r = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), vec2(60.0, 20.0));
        // Inside: left where it is.
        assert_eq!(into(r(400.0, 100.0), canvas), vec2(0.0, 0.0));
        // Past the left (over the side panel) or the top: moved in.
        assert_eq!(into(r(250.0, -5.0), canvas), vec2(50.0, 5.0));
        // Past the right or the bottom.
        assert_eq!(into(r(980.0, 590.0), canvas), vec2(-40.0, -10.0));
    }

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
