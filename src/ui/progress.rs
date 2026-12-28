//! The progress windows (Export, Print, Detect shapes, opening a template for editing,
//! converting a DWG) and their bar: a line saying what
//! is being done with how far it is at its right, and a thin bar under it.

use egui::{Rect, Sense, Ui, vec2};

use crate::i18n::tr;
use crate::ui::tokens;

/// `stage` at the left, `fraction` (0 to 1) as a percentage at the right, and the bar
/// under them, as wide as the room there is.
pub fn show(ui: &mut Ui, stage: &str, fraction: f32) {
    let fraction = fraction.clamp(0.0, 1.0);
    ui.horizontal(|ui| {
        ui.label(stage);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.weak(format!("{:.0}%", fraction * 100.0));
        });
    });
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), tokens::PROGRESS), Sense::hover());
    let v = ui.visuals();
    let radius = tokens::RADIUS_PROGRESS;
    // The empty part a button's gray, seen against the window in both themes.
    ui.painter()
        .rect_filled(rect, radius, v.widgets.inactive.bg_fill);
    if fraction > 0.0 {
        let done = Rect::from_min_size(rect.min, vec2(rect.width() * fraction, rect.height()));
        ui.painter().rect_filled(done, radius, v.selection.bg_fill);
    }
}

/// A progress window's contents: `title`, what is being done (or that it is being
/// canceled) with its bar, then the time taken and Cancel. Whether Cancel was clicked.
pub fn window(
    ui: &mut Ui,
    title: &str,
    (stage, fraction): (&str, f32),
    seconds: f32,
    canceling: bool,
) -> bool {
    ui.set_width(320.0);
    ui.heading(title);
    ui.add_space(tokens::TEXT_GAP);
    let stage = if canceling {
        tr!("EXPORT_CANCELING")
    } else {
        stage
    };
    show(ui, stage, fraction);
    ui.add_space(tokens::BUTTONS_GAP);
    let mut cancel = false;
    ui.horizontal(|ui| {
        ui.weak(format!("{:.0} s", seconds.floor()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            cancel = ui
                .add_enabled(!canceling, egui::Button::new(tr!("CANCEL")))
                .clicked();
        });
    });
    cancel
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rectangles drawn and texts written for `fraction`.
    fn drawn(fraction: f32) -> (Vec<Rect>, Vec<String>) {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(300.0, 200.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show(ui, "Working", fraction));
        out.textures_delta.clear();
        let (mut rects, mut texts) = (Vec::new(), Vec::new());
        for c in out.shapes {
            match c.shape {
                egui::Shape::Rect(r) => rects.push(r.rect),
                egui::Shape::Text(t) => texts.push(t.galley.text().to_owned()),
                _ => {}
            }
        }
        (rects, texts)
    }

    #[test]
    fn the_bar_is_filled_as_far_as_the_work_has_gone() {
        let (rects, texts) = drawn(0.25);
        assert_eq!(texts, ["Working", "25%"]);
        let [track, done] = rects[..] else {
            panic!("{rects:?}")
        };
        assert_eq!(track.height(), tokens::PROGRESS);
        assert_eq!(done.left(), track.left());
        assert!((done.width() - track.width() / 4.0).abs() < 0.01);
    }

    /// The texts of a progress window, with where its Cancel button is, and whether it
    /// was clicked when `click` is given.
    fn run_window(canceling: bool, click: Option<egui::Pos2>) -> (Vec<(String, egui::Pos2)>, bool) {
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        let mut canceled = false;
        let mut events = vec![vec![], vec![]];
        if let Some(p) = click {
            events.push(vec![egui::Event::PointerMoved(p)]);
            for pressed in [true, false] {
                events.push(vec![egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }]);
            }
        }
        for events in events {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                canceled |= window(ui, "Detecting shapes", ("Reading", 0.5), 2.7, canceling);
            });
            out.textures_delta.clear();
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                    _ => None,
                })
                .collect();
        }
        (texts, canceled)
    }

    #[test]
    fn a_progress_window_says_what_it_does_and_can_be_canceled_once() {
        let (texts, _) = run_window(false, None);
        let names: Vec<&str> = texts.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            names,
            ["Detecting shapes", "Reading", "50%", "2 s", "Cancel"]
        );
        let at = texts[4].1 + vec2(4.0, 4.0);
        assert!(run_window(false, Some(at)).1);
        // Being canceled: said so, and Cancel no longer answers.
        let (texts, canceled) = run_window(true, Some(at));
        assert!(!canceled);
        assert_eq!(texts[1].0, "Canceling…");
    }

    #[test]
    fn nothing_done_draws_only_the_track_and_more_than_all_is_all() {
        assert_eq!(drawn(0.0).0.len(), 1);
        let (rects, texts) = drawn(1.5);
        assert_eq!(texts[1], "100%");
        assert_eq!(rects[0], rects[1]);
    }
}
