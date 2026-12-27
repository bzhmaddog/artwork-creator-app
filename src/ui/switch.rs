//! A switch: a setting that is on or off, turned at once.

use egui::{Response, Sense, Ui, WidgetInfo, pos2, vec2};

/// Its width, in points; it is as high as a field.
pub const WIDTH: f32 = 30.0;

/// A switch turning `on` on or off by a click (or Space, focused): a knob at the right of a
/// filled track when on, at the left of a gray one when off. It has no text of its own: a
/// label says what it turns on, `name` the same to a screen reader. For a setting on a
/// labeled row, or a section's as a whole in its header; one whose text follows it is a
/// checkbox.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut r) =
        ui.allocate_exact_size(vec2(WIDTH, ui.spacing().interact_size.y), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(egui::Role::Switch, enabled, *on, name));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(r.id, *on);
        let visuals = ui.style().interact(&r);
        let track = rect.shrink2(vec2(0.0, 2.0));
        let radius = track.height() / 2.0;
        let fill = visuals
            .bg_fill
            .lerp_to_gamma(ui.visuals().selection.bg_fill, t);
        let knob = (visuals.fg_stroke.color).lerp_to_gamma(ui.visuals().selection.stroke.color, t);
        let p = ui.painter();
        p.rect_filled(track, radius, fill);
        if r.hovered() || r.has_focus() {
            let line = egui::Stroke::new(1.0, visuals.fg_stroke.color);
            p.rect_stroke(track, radius, line, egui::StrokeKind::Inside);
        }
        let x = egui::lerp(track.left() + radius..=track.right() - radius, t);
        p.circle_filled(pos2(x, track.center().y), radius - 3.0, knob);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton};

    #[test]
    fn a_click_turns_it_on_then_off() {
        let ctx = egui::Context::default();
        let mut on = false;
        let mut rect = egui::Rect::NOTHING;
        let mut frame = |events: Vec<Event>| {
            let mut changed = false;
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let r = switch(ui, &mut on, "Visible");
                rect = r.rect;
                changed = r.changed();
            });
            out.textures_delta.clear();
            (rect.center(), changed, on)
        };
        let (at, changed, _) = frame(vec![]);
        assert!(!changed);
        for expected in [true, false] {
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![Event::PointerMoved(at), press(true)]);
            let (_, changed, on) = frame(vec![press(false)]);
            assert!(changed);
            assert_eq!(on, expected);
        }
    }
}
