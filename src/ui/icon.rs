//! The grid every painter-drawn icon is laid out on, as Material's and Lucide's icons
//! are: 24 units a side, scaled to the icon's square, the drawing kept 2 units from its
//! edges. Lines are `tokens::STROKE` whatever the icon's size, `STROKE_BOLD` for the
//! one that stands out; dots and the signs cut out of filled marks follow them too.
//! `docs/icons.png` shows them (`cargo test icon_gallery -- --ignored`).

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

use crate::ui::tokens::{STROKE, STROKE_BOLD};

/// Units on a side of the grid.
pub const UNITS: f32 = 24.0;

/// Room around the icon of a square widget (a button, a toggle, a field's icon), for its
/// hover fill: a tenth of its side on each side.
pub const MARGIN: f32 = 0.1;

/// A check mark (Lucide's check), for something done or passed.
pub const CHECK: [(f32, f32); 3] = [(4.0, 12.5), (9.0, 17.5), (20.0, 6.5)];

/// The grid of one icon: coordinates in units, from its top left corner, drawn in
/// `color`.
#[derive(Clone, Copy)]
pub struct Grid<'a> {
    painter: &'a Painter,
    origin: Pos2,
    /// The grid's middle, on a pixel's middle: what is snapped to the pixels is snapped
    /// from it, so that what is centered on it stays centered.
    mid: Pos2,
    unit: f32,
    pub color: Color32,
}

impl<'a> Grid<'a> {
    /// The grid of an icon in the square `rect` (the largest square centered in it) of
    /// a widget: [MARGIN] left around it.
    pub fn icon(painter: &'a Painter, rect: Rect, color: Color32) -> Self {
        let side = rect.width().min(rect.height());
        Self::mark(painter, rect.shrink(side * MARGIN), color)
    }

    /// The grid of a mark set in a line of text (a status, a callout's sign): it fills
    /// the square `rect` (the largest square centered in it), as tall as the text.
    pub fn mark(painter: &'a Painter, rect: Rect, color: Color32) -> Self {
        let unit = rect.width().min(rect.height()) / UNITS;
        // Its middle on a pixel's middle, so that what is centered on it stays centered
        // on the pixels.
        let c = rect.center();
        let mid = pos2(
            painter.round_to_pixel_center(c.x),
            painter.round_to_pixel_center(c.y),
        );
        Self {
            painter,
            origin: mid - vec2(UNITS / 2.0, UNITS / 2.0) * unit,
            mid,
            unit,
            color,
        }
    }

    /// The point at `(x, y)` units.
    pub fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.unit
    }

    /// The icon's line.
    pub fn stroke(&self) -> Stroke {
        Stroke::new(STROKE, self.color)
    }

    /// The line that stands out.
    pub fn bold(&self) -> Stroke {
        Stroke::new(STROKE_BOLD, self.color)
    }

    /// The line of a sign cut out of a filled mark (its "!", "i", check or cross), in
    /// `color`: `STROKE_BOLD`, thinner in a mark too small for it to leave room
    /// between the sign's parts.
    pub fn sign(&self, color: Color32) -> Stroke {
        Stroke::new(STROKE_BOLD.min(2.5 * self.unit), color)
    }

    /// A line through `points`.
    pub fn line(&self, points: &[(f32, f32)]) {
        self.path(points, false, 0.0, self.stroke());
    }

    /// A line through `points`, its corners rounded to `radius` units.
    pub fn rounded(&self, points: &[(f32, f32)], radius: f32) {
        self.path(points, false, radius, self.stroke());
    }

    /// A closed line through `points`, its corners rounded to `radius` units.
    pub fn closed(&self, points: &[(f32, f32)], radius: f32) {
        self.path(points, true, radius, self.stroke());
    }

    /// A line through `points` in `stroke`, `closed` or not, its corners rounded to
    /// `radius` units.
    pub fn path(&self, points: &[(f32, f32)], closed: bool, radius: f32, stroke: Stroke) {
        let points = self.round_corners(points, closed, radius);
        if let [a, b] = points[..]
            && !closed
        {
            self.painter.line_segment([a, b], stroke);
            return;
        }
        self.painter.add(if closed {
            Shape::closed_line(points, stroke)
        } else {
            Shape::line(points, stroke)
        });
    }

    /// A convex shape through `points`, filled with `fill`.
    pub fn fill(&self, points: &[(f32, f32)], fill: Color32) {
        let points = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.painter
            .add(Shape::convex_polygon(points, fill, Stroke::NONE));
    }

    /// The outline of the rectangle from `(x0, y0)` to `(x1, y1)`, its corners
    /// rounded to `radius` units: on its edges, as an SVG's.
    pub fn rect(&self, a: (f32, f32), b: (f32, f32), radius: f32, stroke: Stroke) {
        let rect = self.snapped_rect(a, b);
        self.painter.add(
            egui::epaint::RectShape::stroke(rect, radius * self.unit, stroke, StrokeKind::Middle)
                .with_round_to_pixels(false),
        );
    }

    /// The rectangle from `(x0, y0)` to `(x1, y1)` filled with `fill`, its corners
    /// rounded to `radius` units.
    pub fn rect_fill(
        &self,
        (x0, y0): (f32, f32),
        (x1, y1): (f32, f32),
        radius: f32,
        fill: Color32,
    ) {
        // Its edges between pixels, so that it is drawn sharp.
        let (a, b) = (self.at(x0, y0), self.at(x1, y1));
        let (m, e) = (self.mid, |v, m| self.snap_edge(v, m));
        let rect = Rect::from_min_max(
            pos2(e(a.x, m.x), e(a.y, m.y)),
            pos2(e(b.x, m.x), e(b.y, m.y)),
        );
        self.painter.add(
            egui::epaint::RectShape::filled(rect, radius * self.unit, fill)
                .with_round_to_pixels(false),
        );
    }

    /// A circle around `(x, y)`, `r` units wide.
    pub fn circle(&self, (x, y): (f32, f32), r: f32, stroke: Stroke) {
        self.painter
            .circle_stroke(self.at(x, y), r * self.unit, stroke);
    }

    /// A disc around `(x, y)`, `r` units wide, filled with `fill`.
    pub fn disc(&self, (x, y): (f32, f32), r: f32, fill: Color32) {
        self.painter
            .circle_filled(self.at(x, y), r * self.unit, fill);
    }

    /// A dot at `(x, y)`, a little wider than a line in `stroke` (the dot of an "i" or
    /// a "!"), in its color.
    pub fn dot(&self, (x, y): (f32, f32), stroke: Stroke) {
        self.painter
            .circle_filled(self.at(x, y), stroke.width * 0.65, stroke.color);
    }

    /// A cubic curve from `a` to `d`, pulled toward `b` and `c`.
    pub fn cubic(&self, [a, b, c, d]: [(f32, f32); 4], stroke: Stroke) {
        let points = [a, b, c, d].map(|(x, y)| self.at(x, y));
        self.painter
            .add(egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
    }

    /// The points of an arc around `(x, y)`, `r` units wide, from angle `from` to
    /// `to`, in degrees: 0 to the right, 90 down.
    pub fn arc_points(&self, (x, y): (f32, f32), r: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
        let steps = ((to - from).abs() / 15.0).ceil().max(2.0) as usize;
        (0..=steps)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect()
    }

    /// A capsule from `a` to `b`, `r` units wide around that line.
    pub fn capsule(&self, a: (f32, f32), b: (f32, f32), r: f32, stroke: Stroke) {
        let angle = (b.1 - a.1).atan2(b.0 - a.0).to_degrees();
        let mut points = self.arc_points(b, r, angle - 90.0, angle + 90.0);
        points.extend(self.arc_points(a, r, angle + 90.0, angle + 270.0));
        self.path(&points, true, 0.0, stroke);
    }

    /// `points` on the screen, the ends of a side that is level or upright on the middle
    /// of a pixel row or column, so that it is drawn sharp at any scale; slanted sides and
    /// curves are left where they are.
    fn snapped(&self, points: &[(f32, f32)], closed: bool) -> Vec<Pos2> {
        let n = points.len();
        let neighbors = |i: usize| {
            let prev = (i > 0 || closed).then(|| points[(i + n - 1) % n]);
            let next = (i + 1 < n || closed).then(|| points[(i + 1) % n]);
            [prev, next].into_iter().flatten()
        };
        (0..n)
            .map(|i| {
                let (x, y) = points[i];
                let mut p = self.at(x, y);
                if neighbors(i).any(|q| (q.0 - x).abs() < 1e-3) {
                    p.x = self.snap(p.x, self.mid.x);
                }
                if neighbors(i).any(|q| (q.1 - y).abs() < 1e-3) {
                    p.y = self.snap(p.y, self.mid.y);
                }
                p
            })
            .collect()
    }

    /// The rectangle from `a` to `b` on the screen, its edges on the middle of pixels.
    fn snapped_rect(&self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) -> Rect {
        let (a, b) = (self.at(x0, y0), self.at(x1, y1));
        let (m, s) = (self.mid, |v, m| self.snap(v, m));
        Rect::from_min_max(
            pos2(s(a.x, m.x), s(a.y, m.y)),
            pos2(s(b.x, m.x), s(b.y, m.y)),
        )
    }

    /// `v` moved to the middle of the nearest pixel, counted from `mid` (the middle of
    /// one) and rounding halves away from it: points the same distance either side of
    /// the grid's middle stay so.
    fn snap(&self, v: f32, mid: f32) -> f32 {
        let ppp = self.painter.pixels_per_point();
        mid + ((v - mid) * ppp).round() / ppp
    }

    /// `v` moved to the nearest edge between pixels, counted from `mid` (the middle of
    /// one) the same way either side of it: for the edges of a filled shape.
    fn snap_edge(&self, v: f32, mid: f32) -> f32 {
        let ppp = self.painter.pixels_per_point();
        let d = (v - mid) * ppp;
        mid + d.signum() * (d.abs().floor() + 0.5) / ppp
    }

    /// `points` on the screen, each corner (every point but a line's ends) rounded to
    /// `radius` units, or less where a side is too short for it.
    fn round_corners(&self, points: &[(f32, f32)], closed: bool, radius: f32) -> Vec<Pos2> {
        let pts = self.snapped(points, closed);
        let n = pts.len();
        if radius <= 0.0 || n < 3 {
            return pts;
        }
        let radius = radius * self.unit;
        let mut out = Vec::with_capacity(n * 6);
        for i in 0..n {
            let end = !closed && (i == 0 || i == n - 1);
            if end {
                out.push(pts[i]);
                continue;
            }
            let (prev, p, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
            let (a, b) = (prev - p, next - p);
            let (la, lb) = (a.length(), b.length());
            if la < f32::EPSILON || lb < f32::EPSILON {
                out.push(p);
                continue;
            }
            let (a, b) = (a / la, b / lb);
            // Half the angle between the sides; the cut along each side for an arc of
            // `radius` that touches both.
            let half = (a.dot(b).clamp(-1.0, 1.0)).acos() / 2.0;
            let cut = (radius / half.tan()).min(la / 2.0).min(lb / 2.0);
            if !cut.is_finite() || cut < 0.05 {
                out.push(p);
                continue;
            }
            let (from, to) = (p + a * cut, p + b * cut);
            // A quadratic curve through the corner, close enough to an arc at this size.
            for k in 0..=6 {
                let t = k as f32 / 6.0;
                let u = 1.0 - t;
                out.push(pos2(
                    u * u * from.x + 2.0 * u * t * p.x + t * t * to.x,
                    u * u * from.y + 2.0 * u * t * p.y + t * t * to.y,
                ));
            }
        }
        out
    }
}
