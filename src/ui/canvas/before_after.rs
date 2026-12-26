//! The template's reference as it is, left of a divider dragged across the canvas, and as a fix
//! would leave it, right of it, to compare them before answering (**Straighten**, **Fix
//! perspective**).

use super::*;

/// What the reference is compared with.
pub struct BeforeAfter {
    /// The reference fixed, laid over it; none while there is nothing to compare with yet.
    pub after: Option<Layer>,
    /// Where the divider is across the page, in mm.
    pub split: f32,
    /// What it is right of the divider.
    pub label: &'static str,
}

impl BeforeAfter {
    /// Where the divider starts: at the left edge of both, so that the whole of `after` shows.
    pub fn left_of(before: &Layer, after: &Layer) -> f32 {
        (before.corners().iter().chain(&after.corners()))
            .map(|p| p[0])
            .fold(f32::INFINITY, f32::min)
    }

    /// The divider's place on screen, kept in sight when the view moves, and what is shown
    /// right of it.
    pub(super) fn shown(&self, cam: Camera, rect: Rect) -> Option<(f32, &Layer)> {
        let layer = self.after.as_ref()?;
        let x = cam.to_screen(rect, [self.split, 0.0]).x;
        let edge = rect.width() * 0.02;
        Some((x.clamp(rect.left() + edge, rect.right() - edge), layer))
    }
}

/// The divider, dragged across the canvas. Returns true while the pointer is on it.
pub(super) fn divider(ui: &egui::Ui, state: &mut CanvasState, rect: Rect) -> bool {
    let cam = state.camera;
    let Some(b) = &mut state.before_after else {
        return false;
    };
    let Some((x, _)) = b.shown(cam, rect) else {
        return false;
    };
    let (on, to) = navigate::drag_divider(ui, "before_after_divider", x, rect);
    if let Some(x) = to {
        b.split = cam.to_mm(rect, pos2(x, rect.top()))[0];
    }
    on
}

pub(super) fn paint(ui: &egui::Ui, painter: &egui::Painter, state: &CanvasState, rect: Rect) {
    if let Some(b) = &state.before_after
        && let Some((x, _)) = b.shown(state.camera, rect)
    {
        let labels = [
            tr!("SHOW_REFERENCE_ORIGINAL").to_owned(),
            b.label.to_owned(),
        ];
        draw::paint_divider(ui, painter, rect, x, &labels);
    }
}
