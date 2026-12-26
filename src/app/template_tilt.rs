//! **Straighten**: a reference whose panel is tilted (a scan laid a little askew) turned
//! upright. Offered once a scan is chosen, when its panel is clearly tilted; at any time
//! by the Reference section's button.

use super::*;
use crate::template::detect::ProblemText;
use crate::template::perspective::{Lie, panel_lie};
use crate::template::{edit, tilt};
use crate::ui::canvas::BeforeAfter;

/// How the panel on a reference just chosen lies, being measured on a thread of its own.
pub(super) struct TiltJob {
    job: JoinHandle<Lie>,
    /// The reference's layer id, and its rotation and mirroring when it was chosen.
    id: u64,
    rotation: f32,
    flip: [bool; 2],
}

/// The question whether to straighten the reference just chosen, compared on the canvas with it
/// straightened meanwhile.
pub(super) struct TiltQuestion {
    /// The panel's tilt, in degrees.
    tilt: f32,
    /// Asked this frame: an Enter pressed for something else isn't its answer.
    fresh: bool,
}

/// The room the bar takes at the bottom of the canvas, in screen points.
const BAR_ROOM: f32 = 150.0;

/// The bar of the question: how much the panel is tilted by, then Ignore and Straighten.
/// Returns whether to straighten it, once answered.
fn tilt_bar(ui: &mut egui::Ui, tilt: f32) -> Option<bool> {
    let mut answer = None;
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.strong(tr!("STRAIGHTEN_REFERENCE_QUESTION"));
            ui.label(tr!(
                "STRAIGHTEN_REFERENCE_TEXT",
                deg = format!("{:.1}", tilt.abs())
            ));
            ui.add_space(8.0);
            dialog_button_row(ui, |ui| {
                if ui.button(tr!("STRAIGHTEN_REFERENCE_BUTTON")).clicked() {
                    answer = Some(true);
                }
                if ui.button(tr!("IGNORE_REFERENCE_FIX")).clicked() {
                    answer = Some(false);
                }
            });
        });
    answer
}

impl ArtworkApp {
    /// Measures the tilt of the panel on the reference just chosen, when it is an image, on
    /// a thread of its own (see [Self::poll_tilt]).
    pub(super) fn measure_reference_tilt(&mut self, ctx: &egui::Context) {
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.measuring_tilt = edit::reference(&self.doc)
            .filter(|l| crate::template::detect::reads_as_image(l))
            .map(|l| {
                let layer = l.clone();
                TiltJob {
                    id: l.id,
                    rotation: l.transform.rotation_deg,
                    flip: [l.transform.flip_x, l.transform.flip_y],
                    job: std::thread::spawn(move || panel_lie(&layer)),
                }
            });
        ctx.request_repaint();
    }

    /// Once how the panel on the reference just chosen lies is measured, offers to fix its
    /// perspective if it is seen at an angle (see [Self::offer_perspective]), else asks whether
    /// to straighten it if it is clearly tilted (see [Self::template_tilt_bar]). Not once the reference
    /// was turned, mirrored, replaced or removed, nor while something else is done with it.
    pub(super) fn poll_tilt(&mut self, ctx: &egui::Context) {
        let Some(job) = (self.editing.as_ref()).and_then(|e| e.measuring_tilt.as_ref()) else {
            return;
        };
        let same = edit::reference(&self.doc).is_some_and(|l| {
            let t = &l.transform;
            l.id == job.id && t.rotation_deg == job.rotation && [t.flip_x, t.flip_y] == job.flip
        });
        let wanted = same && !self.shapes_busy() && self.canvas.measure.is_none();
        // Not under a drag, nor before the choice of the reference is an undo step.
        let waits = !job.job.is_finished() || ctx.input(|i| i.pointer.any_down());
        if wanted && waits {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let job = self.editing.as_mut().and_then(|e| e.measuring_tilt.take());
        let Some(job) = job.filter(|_| wanted) else {
            return;
        };
        // No panel found, or no clear tilt: nothing to ask.
        let Ok(lie) = job.job.join() else {
            return;
        };
        match lie.at_an_angle {
            Some(corners) => self.offer_perspective(ctx, corners, lie.tilt),
            None => self.ask_tilt(ctx, lie.tilt),
        }
    }

    /// Asks whether to straighten the reference, its panel tilted by `tilt`; nothing when it
    /// isn't clearly.
    pub(super) fn ask_tilt(&mut self, ctx: &egui::Context, tilt: Option<f32>) {
        let Some(tilt) = tilt.filter(|t| t.abs() >= tilt::MIN_ASKED_DEG) else {
            return;
        };
        let Some(before) = edit::reference(&self.doc).cloned() else {
            return;
        };
        let Some(editing) = &mut self.editing else {
            return;
        };
        editing.tilt_question = Some(TiltQuestion { tilt, fresh: true });
        // Straightened for the comparison only, until answered.
        edit::straighten_reference(&mut self.doc, tilt);
        let after =
            edit::reference_mut(&mut self.doc).map(|l| std::mem::replace(l, before.clone()));
        let (lo, hi) = edit::bounds(before.corners()).unwrap_or_default();
        self.canvas.measure = None;
        // At the left edge: the whole of it straightened is seen first.
        let split = after
            .as_ref()
            .map_or(lo[0], |l| BeforeAfter::left_of(&before, l));
        self.canvas.before_after = Some(BeforeAfter {
            after,
            split,
            label: tr!("SHOW_REFERENCE_STRAIGHTENED"),
        });
        if hi[0] > lo[0] {
            self.canvas.show_box(lo, hi, BAR_ROOM);
        }
        ctx.request_repaint();
    }

    /// Whether the question to straighten the reference is asked: only the canvas' view and
    /// divider can be moved meanwhile.
    pub(super) fn tilt_asked(&self) -> bool {
        (self.editing.as_ref()).is_some_and(|e| e.tilt_question.is_some())
    }

    /// The question whether to straighten the reference just chosen, in a bar at the bottom
    /// of the canvas, where a divider compares both: Straighten (Enter) turns it; Ignore (Esc),
    /// or closing the window, leaves it as it was. `typing`: a text field had the keyboard as
    /// the frame began, so Enter and Esc were its.
    pub(super) fn template_tilt_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let Some(q) = (self.editing.as_mut()).and_then(|e| e.tilt_question.as_mut()) else {
            return;
        };
        let tilt = q.tilt;
        let clicked = egui::Area::new(egui::Id::unique("reference_tilt_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(self.canvas.rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| tilt_bar(ui, tilt))
            .inner;
        let fresh = std::mem::take(&mut q.fresh);
        let keys = !fresh && !typing && !ctx.egui_wants_keyboard_input();
        let answer = ctx.input(|i| {
            if i.viewport().close_requested() || keys && i.key_pressed(Key::Escape) {
                Some(false)
            } else if keys && i.key_pressed(Key::Enter) {
                Some(true)
            } else {
                clicked
            }
        });
        let Some(straighten) = answer else {
            return;
        };
        if let Some(editing) = &mut self.editing {
            editing.tilt_question = None;
        }
        self.canvas.before_after = None;
        if straighten {
            self.dirty |= edit::straighten_reference(&mut self.doc, tilt);
        }
        ctx.request_repaint();
    }

    /// The Reference section's **Straighten**: turns the reference so that the panel on it
    /// is upright; a toast says when it is already, or why it can't be.
    pub(super) fn straighten_template_reference(&mut self) {
        if self.shapes_busy() {
            return;
        }
        let Some(layer) = edit::reference(&self.doc) else {
            return;
        };
        let (intent, title, text) = match tilt::panel_tilt(layer) {
            Ok(Some(tilt)) if tilt.abs() >= tilt::STRAIGHT_DEG => {
                self.dirty |= edit::straighten_reference(&mut self.doc, tilt);
                return;
            }
            Ok(Some(_)) => (
                Intent::Info,
                tr!("REFERENCE_ALREADY_STRAIGHT"),
                String::new(),
            ),
            Ok(None) => (
                Intent::Warning,
                tr!("STRAIGHTEN_REFERENCE_FAILED_TITLE"),
                tr!("REFERENCE_TILT_UNCLEAR", max = tilt::MAX_TILT_DEG),
            ),
            Err(problem) => (
                Intent::Warning,
                tr!("STRAIGHTEN_REFERENCE_FAILED_TITLE"),
                problem.text(),
            ),
        };
        let toast = Toast::new("straighten_reference", intent, title, &text);
        self.toasts.push(toast);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{click, escape, frame, settle};
    use super::*;
    use crate::template::tilt::tilted_plate_png;

    /// An app editing a new template, the plate tilted by `deg` chosen as its reference (at
    /// its guessed size) and its tilt measured. `name`: the test's folder.
    fn chosen(ctx: &egui::Context, name: &str, deg: f32) -> ArtworkApp {
        i18n::set(i18n::Language::English);
        let dir = std::env::temp_dir().join(format!("artwork-tilt-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plate.png");
        std::fs::write(&path, tilted_plate_png(deg)).unwrap();
        let mut app = ArtworkApp::for_tests();
        app.new_template();
        app.history.reset(&app.doc);
        // Where the canvas would be drawn: the bar goes at its bottom.
        app.canvas.rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        frame(ctx, vec![], |ctx| app.set_template_reference(ctx, &path));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!app.tilt_asked());
        click(ctx, tr!("TEMPLATE_REFERENCE_IMPORT"), |ctx| {
            app.template_reference_size_modal(ctx)
        });
        app.history.update(&app.doc, true);
        measured(ctx, &mut app);
        app
    }

    /// Waits for the tilt being measured.
    fn measured(ctx: &egui::Context, app: &mut ArtworkApp) {
        let started = Instant::now();
        while app.editing.as_ref().unwrap().measuring_tilt.is_some() {
            assert!(started.elapsed().as_secs() < 60, "takes too long");
            std::thread::sleep(Duration::from_millis(5));
            frame(ctx, vec![], |ctx| app.poll_tilt(ctx));
        }
    }

    fn rotation(app: &ArtworkApp) -> f32 {
        edit::reference(&app.doc).unwrap().transform.rotation_deg
    }

    #[test]
    fn a_tilted_scan_chosen_is_straightened_when_answered_so() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx, "straighten", 1.2);
        assert!(app.tilt_asked() && app.app_locked() && app.shapes_busy());
        // Compared on the canvas alone, from its left edge.
        assert_eq!(rotation(&app), 0.0);
        let compared = app.canvas.before_after.as_ref().unwrap();
        let after = compared.after.as_ref().unwrap();
        assert!((after.transform.rotation_deg + 1.2).abs() < 0.05);
        assert!(after.corners().iter().all(|p| p[0] >= compared.split));
        assert!(after.corners().iter().any(|p| p[0] < compared.split + 10.0));
        let texts = settle(&ctx, |ctx| app.template_tilt_bar(ctx, false));
        let text = tr!("STRAIGHTEN_REFERENCE_TEXT", deg = "1.2");
        assert!(texts.iter().any(|(t, _)| *t == text), "{texts:?}");
        click(&ctx, tr!("STRAIGHTEN_REFERENCE_BUTTON"), |ctx| {
            app.template_tilt_bar(ctx, false)
        });
        assert!(!app.tilt_asked() && !app.app_locked() && app.canvas.before_after.is_none());
        assert!((rotation(&app) + 1.2).abs() < 0.05);
        // One step of its own: Undo gives the tilt back, the reference staying.
        app.history.update(&app.doc, true);
        app.undo();
        assert_eq!(rotation(&app), 0.0);
        // The button does the same; then there is nothing more to straighten.
        app.straighten_template_reference();
        assert!((rotation(&app) + 1.2).abs() < 0.05);
        assert!(!app.toasts.is_up("straighten_reference"));
        app.straighten_template_reference();
        assert!((rotation(&app) + 1.2).abs() < 0.05);
        assert!(app.toasts.is_up("straighten_reference"));
    }

    #[test]
    fn a_tilted_scan_is_kept_as_it_is_when_answered_so() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx, "keep", -2.0);
        assert!(app.tilt_asked());
        // The key that ended something else isn't its answer.
        escape(&ctx, |ctx| app.template_tilt_bar(ctx, false));
        assert!(app.tilt_asked());
        escape(&ctx, |ctx| app.template_tilt_bar(ctx, true));
        assert!(app.tilt_asked(), "typed in a field");
        escape(&ctx, |ctx| app.template_tilt_bar(ctx, false));
        assert!(!app.tilt_asked());
        assert_eq!(rotation(&app), 0.0);
    }

    #[test]
    fn ignore_leaves_the_reference_as_it_was() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx, "ignored", 1.2);
        let ignore = tr!("IGNORE_REFERENCE_FIX");
        click(&ctx, ignore, |ctx| app.template_tilt_bar(ctx, false));
        assert!(!app.tilt_asked() && app.canvas.before_after.is_none());
        assert_eq!(rotation(&app), 0.0);
    }

    #[test]
    #[ignore = "draws the bar to $TILT_PREVIEW"]
    fn tilt_bar_preview() {
        let Ok(path) = std::env::var("TILT_PREVIEW") else {
            return;
        };
        crate::ui::preview::render(&path, egui::vec2(560.0, 140.0), |ui| {
            tilt_bar(ui, 1.2);
        });
    }

    #[test]
    fn a_straight_scan_asks_nothing() {
        let ctx = egui::Context::default();
        let app = chosen(&ctx, "straight", 0.0);
        assert!(!app.tilt_asked());
        assert_eq!(rotation(&app), 0.0);
    }

    #[test]
    fn nothing_is_asked_once_the_reference_was_turned_or_removed() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx, "changed", 0.0);
        let data = Some(Arc::new(tilted_plate_png(3.0)));
        edit::reference_mut(&mut app.doc).unwrap().data = data;
        app.measure_reference_tilt(&ctx);
        edit::reference_mut(&mut app.doc)
            .unwrap()
            .transform
            .rotation_deg = -3.0;
        measured(&ctx, &mut app);
        assert!(!app.tilt_asked());
        assert_eq!(rotation(&app), -3.0);
        // Mirrored: it leans the other way now.
        app.measure_reference_tilt(&ctx);
        edit::reference_mut(&mut app.doc).unwrap().transform.flip_x = true;
        measured(&ctx, &mut app);
        assert!(!app.tilt_asked());
        app.measure_reference_tilt(&ctx);
        let id = edit::reference(&app.doc).unwrap().id;
        edit::remove_reference(&mut app.doc, id);
        measured(&ctx, &mut app);
        assert!(!app.tilt_asked());
    }

    #[test]
    fn the_button_says_when_no_tilt_can_be_measured() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx, "unclear", 20.0);
        assert!(!app.tilt_asked());
        app.straighten_template_reference();
        assert_eq!(rotation(&app), 0.0);
        assert!(app.toasts.is_up("straighten_reference"));
        app.toasts = Default::default();
        edit::reference_mut(&mut app.doc).unwrap().broken = true;
        app.straighten_template_reference();
        assert_eq!(rotation(&app), 0.0);
        assert!(app.toasts.is_up("straighten_reference"));
    }

    #[test]
    fn the_tours_sample_is_asked_about_only_when_laid_askew() {
        let ctx = egui::Context::default();
        let mut app = ArtworkApp::for_tests();
        app.new_template();
        let sample = crate::ui::tour::sample_reference().unwrap();
        app.set_template_reference(&ctx, &sample);
        assert!(app.editing.as_ref().unwrap().measuring_tilt.is_some());
        measured(&ctx, &mut app);
        assert!(!app.tilt_asked());
        // The same scan laid askew: asked about.
        let l = edit::reference_mut(&mut app.doc).unwrap();
        l.transform.rotation_deg = 1.7;
        *l = tilt::straightened(l).unwrap();
        app.measure_reference_tilt(&ctx);
        measured(&ctx, &mut app);
        assert!(app.tilt_asked());
        let after = app.canvas.before_after.as_ref().unwrap().after.as_ref();
        let turned = after.unwrap().transform.rotation_deg;
        assert!((turned + 1.7).abs() < 0.05, "{turned}");
    }
}
