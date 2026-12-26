//! The four corners of a rectangle on the template's reference (the panel's, or the centers of
//! four holes), dragged onto it for **Fix perspective** (see `app::template_perspective`).

use super::*;

/// The rectangle's corners on the page: top left, top right, bottom right, bottom left.
pub struct Corners {
    pub at: [P2; 4],
    /// They are shown. Hidden or not, nothing else is done on the canvas.
    pub shown: bool,
    /// The distances between them are being typed: each side is named, and they can't be
    /// dragged.
    pub measured: bool,
    /// One was dragged: they are the user's from then on.
    pub moved: bool,
    /// The holes on the reference, by their center and how far they reach from it (page mm):
    /// a corner dropped on one goes to its center.
    pub holes: Vec<(P2, f32)>,
    /// The corner dragged, and where it is from the pointer (page mm).
    grab: Option<(usize, P2)>,
}

/// How near (screen points) a corner must be to be grabbed.
const REACH_PX: f32 = 14.0;
/// Half the size of a corner's mark, in screen points.
const MARK_PX: f32 = 9.0;

impl Corners {
    pub fn new(at: [P2; 4]) -> Self {
        Self {
            at,
            shown: true,
            measured: false,
            moved: false,
            holes: Vec::new(),
            grab: None,
        }
    }

    /// The center of the hole `p` (page mm) is on, or within `reach` mm of its center.
    fn hole_at(&self, p: P2, reach: f32) -> Option<P2> {
        let away = |c: P2| (c[0] - p[0]).hypot(c[1] - p[1]);
        (self.holes.iter())
            .filter(|(c, r)| away(*c) <= r.max(reach))
            .min_by(|a, b| away(a.0).total_cmp(&away(b.0)))
            .map(|(c, _)| *c)
    }

    /// The corner a drag from the screen point `p` takes.
    fn hit(&self, p: Pos2, cam: Camera, rect: Rect) -> Option<usize> {
        let away = |i: &usize| cam.to_screen(rect, self.at[*i]).distance(p);
        (0..4)
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .filter(|i| away(i) <= REACH_PX)
    }
}

/// Drags the corners; one dropped on a hole goes to its center, unless Alt is held. Returns
/// whether the tool is on: it takes the pointer then, on a corner or not, so that nothing else
/// changes meanwhile.
pub(super) fn input(
    ui: &egui::Ui,
    corners: &mut Option<Corners>,
    cam: Camera,
    rect: Rect,
    response: &egui::Response,
    hover: Option<Pos2>,
    space: bool,
) -> bool {
    let Some(c) = corners else {
        return false;
    };
    if !c.shown || c.measured || space {
        c.grab = None;
        return true;
    }
    if response.drag_started_by(PointerButton::Primary)
        && let Some(from) = ui.input(|i| i.pointer.press_origin())
    {
        let at = cam.to_mm(rect, from);
        c.grab = (c.hit(from, cam, rect)).map(|i| (i, [c.at[i][0] - at[0], c.at[i][1] - at[1]]));
    }
    if let Some((i, off)) = c.grab {
        if response.dragged_by(PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos()
        {
            let at = cam.to_mm(rect, p);
            c.at[i] = [at[0] + off[0], at[1] + off[1]];
            c.moved = true;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if hover.is_some_and(|p| c.hit(p, cam, rect).is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if response.drag_stopped() {
        let free = ui.input(|i| i.modifiers.alt);
        if let Some((i, _)) = c.grab.take()
            && !free
            && let Some(center) = c.hole_at(c.at[i], MARK_PX / cam.zoom)
        {
            c.at[i] = center;
        }
    }
    true
}

/// The rectangle's sides, and a mark on each corner: a cross in a ring, what is under it in
/// sight. In amber when no rectangle has such corners. Each side's name when they are
/// measured.
pub(super) fn paint(painter: &egui::Painter, corners: &Option<Corners>, cam: Camera, rect: Rect) {
    let Some(c) = corners.as_ref().filter(|c| c.shown) else {
        return;
    };
    let good = crate::template::perspective::are_corners(&c.at);
    let color = if good {
        ACCENT
    } else {
        Color32::from_rgb(245, 165, 0)
    };
    let at = c.at.map(|p| cam.to_screen(rect, p));
    let halo = Stroke::new(3.0, Color32::from_white_alpha(160));
    for stroke in [halo, Stroke::new(1.5, color)] {
        for i in 0..4 {
            // Between the marks: the corners stay clear.
            let (a, b) = (at[i], at[(i + 1) % 4]);
            let d = (b - a).normalized() * MARK_PX;
            if a.distance(b) > 2.0 * MARK_PX {
                painter.line_segment([a + d, b - d], stroke);
            }
        }
        for p in at {
            painter.circle_stroke(p, MARK_PX, stroke);
            for d in [vec2(MARK_PX, 0.0), vec2(0.0, MARK_PX)] {
                painter.line_segment([p - d, p - d * 0.3], stroke);
                painter.line_segment([p + d * 0.3, p + d], stroke);
            }
        }
    }
    if c.measured {
        // Along the top and left sides, as long as the ones across.
        for (i, name) in [(0, tr!("PANEL_REAL_WIDTH")), (3, tr!("PANEL_REAL_HEIGHT"))] {
            let middle = at[i].lerp(at[(i + 1) % 4], 0.5);
            let font = egui::FontId::proportional(13.0);
            let galley = painter.layout_no_wrap(name.to_owned(), font, Color32::WHITE);
            let chip = Rect::from_center_size(middle, galley.size() + vec2(14.0, 8.0));
            painter.rect_filled(chip, 4.0, color);
            painter.galley(chip.min + vec2(7.0, 4.0), galley, Color32::WHITE);
        }
    }
}
