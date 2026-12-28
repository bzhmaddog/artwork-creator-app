//! **Fix perspective**: a reference photographed at an angle, corrected by the corners of the
//! panel on it, dragged on the canvas, and its real size, typed in a bar (see
//! `template::perspective`), step by step. The panel's corners are found first, when they can be.

use super::*;
use crate::template::{edit, perspective};
use crate::ui::canvas::{BeforeAfter, Corners, parse_length};
use crate::ui::tokens::{BLOCK_GAP, COLUMN_GAP, TEXT_GAP};

/// The room the bar takes at the bottom of the canvas, in screen points.
const BAR_ROOM: f32 = 210.0;

/// How far from where they were the marks may be, as a part of the panel's larger side, to be on
/// the same points still.
const SAME_MARKS: f32 = 0.015;
/// How far the trim line's sides may be from the panel's, as a part of them, to be alike.
const ALIKE: f32 = 0.03;

/// What a corrected image is made from: the corners on the page, the panel's real size.
type Wanted = ([P2; 4], P2);

/// The reference corrected, with the image its texture is to be made of.
type Corrected = Option<(Layer, ColorImage)>;

/// The reference's perspective being fixed. Its corners are the canvas'.
pub(super) struct PerspectiveTool {
    /// The reference as it was.
    original: Layer,
    /// The reference corrected last, and from what.
    corrected: Option<(Wanted, Layer)>,
    /// The corners being found, the reference being corrected, on threads of their own.
    finding: Option<JoinHandle<Option<[P2; 4]>>>,
    /// The holes being found, for a corner dropped on one to go to its center.
    holes: Option<JoinHandle<Vec<(P2, f32)>>>,
    correcting: Option<(Wanted, JoinHandle<Corrected>)>,
    /// What it can't be corrected from: not tried again.
    failed: Option<Wanted>,
    step: Step,
    start: Start,
    /// The panel's corners, once found.
    panel: Option<[P2; 4]>,
    /// The marks and the real size it was corrected by before.
    last: Option<([P2; 4], P2)>,
    bar: Bar,
    /// Offered for a reference just chosen, not asked for.
    offer: Option<Offer>,
}

/// The perspective of a reference just chosen, offered to be fixed.
struct Offer {
    /// The panel's tilt, asked about if this is declined.
    tilt: Option<f32>,
    /// Made this frame: an Enter pressed for something else isn't its answer.
    fresh: bool,
}

/// Where the marks are to start with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    /// Anywhere: they are to be dragged.
    Anywhere,
    /// On the panel's corners, found.
    Found,
    /// Where they were when it was last corrected.
    Last,
}

/// The steps of the tool, one bar each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Whether to fix it, when it wasn't asked for.
    Offer,
    /// The corners are dragged.
    Marks,
    /// The real size is typed.
    Size,
    /// The reference is compared with it corrected.
    Compare,
}

impl Step {
    /// Its number, but the offer's.
    const COUNT: usize = 3;

    fn next(self) -> Self {
        match self {
            Self::Offer => Self::Marks,
            Self::Marks => Self::Size,
            Self::Size | Self::Compare => Self::Compare,
        }
    }

    fn back(self) -> Self {
        match self {
            Self::Compare => Self::Size,
            _ => Self::Marks,
        }
    }
}

/// The real size as typed.
#[derive(Default)]
struct Bar {
    /// The panel's real width and height as typed; empty, as measured on the photo.
    width: String,
    height: String,
    /// The width is to have the keyboard: the step was just reached.
    focus: bool,
    filled: Option<Filled>,
}

/// The size the fields were filled with, before anything is typed.
struct Filled {
    width: String,
    height: String,
    /// Where it comes from.
    note: &'static str,
}

impl Bar {
    /// A side is typed: the real size is known.
    fn is_sized(&self) -> bool {
        !(self.width.trim().is_empty() && self.height.trim().is_empty())
    }

    /// The fields are as they were filled.
    fn is_as_filled(&self) -> bool {
        (self.filled.as_ref()).is_some_and(|f| f.width == self.width && f.height == self.height)
    }

    /// Fills the fields with the size `known` and where it comes from, or empties them of one
    /// that no longer holds. What was typed stays.
    fn fill(&mut self, known: Option<(P2, &'static str)>) {
        if self.is_sized() && !self.is_as_filled() {
            return;
        }
        let text = |v: f32| {
            let text = format!("{v:.2}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        self.filled = known.map(|([w, h], note)| Filled {
            width: text(w),
            height: text(h),
            note,
        });
        (self.width, self.height) = (self.filled.as_ref())
            .map_or_else(Default::default, |f| (f.width.clone(), f.height.clone()));
    }

    /// The panel's size: as typed, a side left empty in proportion to the other as `measured`
    /// on the photo, or as measured without either; none when what is typed is no size.
    fn size(&self, measured: P2) -> Option<P2> {
        let side = |text: &str| match text.trim() {
            "" => Some(None),
            text => parse_length(text).map(Some),
        };
        let [w, h] = measured;
        Some(match (side(&self.width)?, side(&self.height)?) {
            (Some(width), Some(height)) => [width, height],
            (Some(width), None) => [width, h * width / w],
            (None, Some(height)) => [w * height / h, height],
            (None, None) => measured,
        })
    }
}

/// What the bar was answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// To the next step; from the last one, the correction is kept.
    Next,
    Back,
    Cancel,
}

/// What a step's bar says besides the size typed.
struct Look {
    step: Step,
    /// The panel's size on the photo.
    measured: P2,
    /// Where the marks are, until one is dragged.
    start: Start,
    /// The next step can be gone to.
    ready: bool,
    /// Something is being worked out.
    busy: bool,
}

/// The bar of a step: its number, what to do, then its buttons.
fn perspective_bar(ui: &mut egui::Ui, bar: &mut Bar, look: &Look) -> Option<Answer> {
    let mut answer = None;
    let (n, title, text, next) = match look.step {
        Step::Offer => (
            0,
            tr!("FIX_PERSPECTIVE_QUESTION"),
            tr!("FIX_PERSPECTIVE_REASON"),
            tr!("START_PERSPECTIVE"),
        ),
        Step::Marks => (
            1,
            tr!("PLACE_MARKS_TITLE"),
            match look.start {
                Start::Anywhere => tr!("PLACE_MARKS_TEXT"),
                Start::Found => tr!("CHECK_MARKS_TEXT"),
                Start::Last => tr!("LAST_MARKS_TEXT"),
            },
            tr!("PERSPECTIVE_NEXT"),
        ),
        Step::Size => (
            2,
            tr!("PANEL_REAL_SIZE_TITLE"),
            tr!("PANEL_REAL_SIZE_TEXT"),
            tr!("PERSPECTIVE_NEXT"),
        ),
        Step::Compare => (
            3,
            tr!("COMPARE_PERSPECTIVE_TITLE"),
            tr!("COMPARE_PERSPECTIVE_TEXT"),
            tr!("APPLY_PERSPECTIVE"),
        ),
    };
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            // As wide at every step.
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                ui.strong(title);
                if n > 0 {
                    let step = tr!("PERSPECTIVE_STEP", n = n, count = Step::COUNT);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(step)
                    });
                }
            });
            ui.add_space(TEXT_GAP);
            ui.label(text);
            if look.step == Step::Size {
                ui.add_space(BLOCK_GAP);
                if size_fields(ui, bar, look.measured) && look.ready {
                    answer = Some(Answer::Next);
                }
            }
            dialog_button_row(ui, |ui| {
                let next = ui.add_enabled(look.ready, egui::Button::new(next));
                let next = match look.step {
                    Step::Size => next.on_disabled_hover_text(tr!("TYPE_PANEL_REAL_SIZE")),
                    _ => next,
                };
                if next.clicked() {
                    answer = Some(Answer::Next);
                }
                if matches!(look.step, Step::Size | Step::Compare)
                    && ui.button(tr!("PERSPECTIVE_BACK")).clicked()
                {
                    answer = Some(Answer::Back);
                }
                let cancel = match look.step {
                    Step::Offer => tr!("IGNORE_REFERENCE_FIX"),
                    _ => tr!("CANCEL"),
                };
                if ui.button(cancel).clicked() {
                    answer = Some(Answer::Cancel);
                }
                if look.busy {
                    ui.spinner();
                }
            });
        });
    answer
}

/// The fields of the panel's real size, `measured` on the photo. Returns whether Enter was
/// pressed in one.
fn size_fields(ui: &mut egui::Ui, bar: &mut Bar, measured: P2) -> bool {
    // What an empty side is taken as, once the other is typed: before, only the photo's guessed
    // scale would give one, far from the real one, that would look typed.
    let hint = bar.size(measured).filter(|_| bar.is_sized());
    let hint = [0, 1].map(|i| hint.map_or(String::new(), |s| format!("{:.1}", s[i])));
    let mut entered = false;
    let focus = std::mem::take(&mut bar.focus);
    ui.horizontal(|ui| {
        for (label, text, hint, focus) in [
            (tr!("PANEL_REAL_WIDTH"), &mut bar.width, &hint[0], focus),
            (tr!("PANEL_REAL_HEIGHT"), &mut bar.height, &hint[1], false),
        ] {
            let label = ui.label(label);
            let text_len = text.chars().count();
            let field = ui
                .add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint.as_str())
                        .desired_width(56.0),
                )
                .labelled_by(label.id);
            if focus {
                field.request_focus();
            }
            // Selected, for typing to replace what it was filled with.
            let tabbed = field.gained_focus() && ui.input(|i| i.key_pressed(Key::Tab));
            if focus || tabbed {
                let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(text_len),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), field.id);
            }
            entered |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.label("mm");
            ui.add_space(COLUMN_GAP);
        }
    });
    // Its line is kept once something is typed, for the bar not to jump.
    if let Some(filled) = &bar.filled {
        ui.weak(if bar.is_as_filled() { filled.note } else { "" });
    }
    entered
}

/// The real size between the marks `at`, when it is known, and where from: they are where they
/// were when the photo was last corrected, or on the corners of the template tour's sample, whose
/// user has no panel to measure, or of a panel shaped as the box of the `trim` line.
fn known_size(
    tool: &PerspectiveTool,
    at: &[P2; 4],
    trim: Option<P2>,
) -> Option<(P2, &'static str)> {
    let shown = perspective::shown_size(at);
    let reach = SAME_MARKS * shown[0].max(shown[1]);
    let on =
        |q: &[P2; 4]| (q.iter().zip(at)).all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) <= reach);
    if let Some((_, size)) = tool.last.filter(|(q, _)| on(q)) {
        return Some((size, tr!("REAL_SIZE_FROM_LAST_FIX")));
    }
    if (tool.panel).is_some_and(|q| on(&q)) && crate::ui::tour::is_sample(&tool.original.source) {
        let mut size = crate::ui::tour::SAMPLE_PANEL_MM;
        // Turned by a quarter.
        if shown[1] > shown[0] {
            size.swap(0, 1);
        }
        return Some((size, tr!("REAL_SIZE_OF_TOUR_PANEL")));
    }
    let trim = trim.filter(|t| t[0] > 0.0 && t[1] > 0.0)?;
    tool.panel.filter(|q| on(q))?;
    let [across, down] = [0, 1].map(|i| trim[i] / shown[i]);
    let alike = |a: f32, b: f32| (a / b - 1.0).abs() <= ALIKE;
    // As large as the photo shows the panel, it may have been traced from it: that tells nothing
    // of its real size.
    let traced = alike(across, 1.0) && alike(down, 1.0);
    (alike(across, down) && !traced).then(|| (trim, tr!("REAL_SIZE_FROM_TRIM_LINE")))
}

/// Corners to drag from, before the panel's are found: a little inside `layer` as it shows.
fn first_corners(layer: &Layer) -> [P2; 4] {
    let (lo, hi) = edit::bounds(layer.corners()).unwrap_or(([0.0; 2], [1.0; 2]));
    let at = |x: f32, y: f32| [lo[0] + (hi[0] - lo[0]) * x, lo[1] + (hi[1] - lo[1]) * y];
    [
        at(0.15, 0.15),
        at(0.85, 0.15),
        at(0.85, 0.85),
        at(0.15, 0.85),
    ]
}

impl ArtworkApp {
    /// Whether the reference's perspective is being fixed: how it shows meanwhile is no undo
    /// step, and only the canvas can be used.
    pub(super) fn perspective_open(&self) -> bool {
        (self.editing.as_ref()).is_some_and(|e| e.perspective.is_some())
    }

    /// The Reference section's **Fix perspective**: shows the corners to drag onto the panel,
    /// where the panel is found when it is, and the bar.
    pub(super) fn fix_template_perspective(&mut self, ctx: &egui::Context) {
        if !self.shapes_busy() {
            self.open_perspective(ctx, None, None);
        }
    }

    /// Offers to fix the perspective of the reference just chosen, its panel's `corners` seen
    /// at an angle: **Fix perspective**, saying why. Declined, the panel's `tilt` is asked
    /// about.
    pub(super) fn offer_perspective(
        &mut self,
        ctx: &egui::Context,
        corners: [P2; 4],
        tilt: Option<f32>,
    ) {
        self.open_perspective(ctx, Some(corners), Some(Offer { tilt, fresh: true }));
    }

    /// Opens the tool, at its first step; the panel's `corners` are looked for when not given,
    /// unless it was corrected before: the marks are where they were then.
    fn open_perspective(
        &mut self,
        ctx: &egui::Context,
        corners: Option<[P2; 4]>,
        offer: Option<Offer>,
    ) {
        let Some(layer) =
            edit::reference(&self.doc).filter(|l| crate::template::detect::reads_as_image(l))
        else {
            return;
        };
        let original = layer.clone();
        let Some(editing) = &mut self.editing else {
            return;
        };
        self.canvas.measure = None;
        let step = if offer.is_some() {
            Step::Offer
        } else {
            Step::Marks
        };
        let last = perspective::last_marks(&original);
        let (start, at) = match (corners, last) {
            (Some(q), _) => (Start::Found, q),
            (None, Some((q, _))) => (Start::Last, q),
            (None, None) => (Start::Anywhere, first_corners(&original)),
        };
        let mut marks = Corners::new(at);
        marks.shown = step == Step::Marks;
        self.canvas.corners = Some(marks);
        let (lo, hi) = edit::bounds(original.corners()).unwrap_or_default();
        if hi[0] > lo[0] {
            self.canvas.show_box(lo, hi, BAR_ROOM);
        }
        let finding = (start == Start::Anywhere).then(|| {
            let layer = original.clone();
            std::thread::spawn(move || perspective::panel_corners(&layer))
        });
        let layer = original.clone();
        let holes = std::thread::spawn(move || perspective::holes(&layer));
        editing.perspective = Some(Box::new(PerspectiveTool {
            original,
            corrected: None,
            finding,
            holes: Some(holes),
            correcting: None,
            failed: None,
            step,
            start,
            panel: corners,
            last,
            bar: Bar::default(),
            offer,
        }));
        ctx.request_repaint();
    }

    /// The bar of **Fix perspective** at the bottom of the canvas, for the step it is at: the
    /// offer, the marks, the real size, then the reference compared with it corrected. Enter
    /// goes to the next, the last one keeping the correction; Cancel or Ignore (Esc), or closing
    /// the window, leaves the reference as it was. `typing`: a text field had the keyboard as
    /// the frame began, so Enter and Esc were its.
    pub(super) fn template_perspective_bar(&mut self, ctx: &egui::Context, typing: bool) {
        if self.perspective_open() {
            self.mark_reference_picture(ctx);
        }
        let Some(editing) = &mut self.editing else {
            return;
        };
        let Some(mut tool) = editing.perspective.take() else {
            return;
        };
        let Some(corners) = &mut self.canvas.corners else {
            return;
        };
        if let Some(found) = tool.finding.take_if(|f| f.is_finished())
            && let Ok(Some(q)) = found.join()
        {
            tool.panel = Some(q);
            if !corners.moved {
                corners.at = q;
                tool.start = Start::Found;
            }
        }
        if let Some(found) = tool.holes.take_if(|h| h.is_finished()) {
            corners.holes = found.join().unwrap_or_default();
        }
        if let Some((from, job)) = tool.correcting.take_if(|(_, job)| job.is_finished()) {
            match job.join() {
                Ok(Some((mut layer, color))) => {
                    layer.texture = Some(add::reference_texture(ctx, &layer, color));
                    tool.corrected = Some((from, layer));
                }
                _ => tool.failed = Some(from),
            }
        }
        let measured = perspective::shown_size(&corners.at);
        let good = perspective::are_corners(&corners.at);
        let size = tool.bar.size(measured).filter(|_| tool.bar.is_sized());
        let wanted = size.filter(|_| good).map(|size| (corners.at, size));
        let done = |tool: &PerspectiveTool| {
            (tool.corrected.as_ref()).is_some_and(|(from, _)| Some(*from) == wanted)
        };
        let look = Look {
            step: tool.step,
            measured,
            start: if corners.moved {
                Start::Anywhere
            } else {
                tool.start
            },
            ready: match tool.step {
                Step::Offer => true,
                Step::Marks => good && tool.finding.is_none(),
                Step::Size => wanted.is_some(),
                Step::Compare => done(&tool),
            },
            busy: tool.finding.is_some() || tool.correcting.is_some(),
        };
        let shown = egui::Area::new(egui::Id::unique("reference_perspective_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(self.canvas.rect.center_bottom() - egui::vec2(0.0, 16.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| perspective_bar(ui, &mut tool.bar, &look));
        // The template tour's step about the question points here, raised above its shade.
        let r = &shown.response;
        let anchor = crate::ui::tour::Anchor::ReferenceQuestion;
        crate::ui::tour::mark_on(ctx, anchor, r.rect, r.layer_id);
        let answer = shown.inner;
        let fresh = (tool.offer.as_mut()).is_some_and(|o| std::mem::take(&mut o.fresh));
        let keys = !fresh && !typing && !ctx.egui_wants_keyboard_input();
        let (closing, enter, escape) = ctx.input(|i| {
            (
                i.viewport().close_requested(),
                keys && i.key_pressed(Key::Enter),
                keys && i.key_pressed(Key::Escape),
            )
        });
        let cancel = closing || escape || answer == Some(Answer::Cancel);
        let next = !cancel && look.ready && (enter || answer == Some(Answer::Next));
        let apply = next && tool.step == Step::Compare;
        if apply
            && let Some((_, layer)) = &tool.corrected
            && let Some(l) = edit::reference_mut(&mut self.doc).filter(|l| l.id == layer.id)
        {
            *l = layer.clone();
        }
        if apply || cancel {
            self.canvas.corners = None;
            self.canvas.before_after = None;
            self.dirty |= apply;
            ctx.request_repaint();
            // Declined: it may still be straightened.
            if let Some(offer) = tool.offer.filter(|_| cancel && !closing) {
                self.ask_tilt(ctx, offer.tilt);
            }
            return;
        }
        let before = tool.step;
        if next {
            tool.step = tool.step.next();
        } else if answer == Some(Answer::Back) {
            tool.step = tool.step.back();
        }
        if tool.step == Step::Compare && wanted.is_some() && tool.failed == wanted {
            let title = tr!("FIX_PERSPECTIVE_FAILED_TITLE");
            let text = tr!("FIX_PERSPECTIVE_FAILED_TEXT");
            let toast = Toast::new("fix_perspective", Intent::Warning, title, text);
            self.toasts.push(toast);
            tool.failed = None;
            tool.step = Step::Marks;
        }
        if tool.step != before {
            tool.bar.focus = tool.step == Step::Size;
            if before == Step::Marks && tool.step == Step::Size {
                let trim =
                    edit::outline_bounds(&self.doc).map(|(lo, hi)| [hi[0] - lo[0], hi[1] - lo[1]]);
                let known = known_size(&tool, &corners.at, trim);
                tool.bar.fill(known);
            }
            ctx.request_repaint();
        }
        corners.shown = matches!(tool.step, Step::Marks | Step::Size);
        corners.measured = tool.step == Step::Size;
        if tool.step != Step::Compare {
            self.canvas.before_after = None;
        } else if let Some((from, layer)) = tool.corrected.as_ref().filter(|_| done(&tool)) {
            // At the left edge: the whole of it corrected is seen first.
            self.canvas.before_after.get_or_insert_with(|| {
                let after = perspective::over_photo(layer, &from.0, from.1);
                BeforeAfter {
                    split: BeforeAfter::left_of(&tool.original, &after),
                    after: Some(after),
                    label: tr!("SHOW_REFERENCE_CORRECTED"),
                }
            });
        } else if let Some(from) = wanted
            && tool.correcting.is_none()
        {
            let original = tool.original.clone();
            let job = std::thread::spawn(move || {
                let mut layer = perspective::corrected(&original, from.0, from.1)?;
                let color = Self::decode_reference(&mut layer).ok()?;
                Some((layer, color))
            });
            tool.correcting = Some((from, job));
        }
        if tool.finding.is_some() || tool.holes.is_some() || tool.correcting.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        editing.perspective = Some(tool);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{click, escape, frame, settle};
    use super::*;
    use crate::template::perspective::panel_photo;

    impl ArtworkApp {
        /// Whether something is being worked out for the perspective tool.
        pub(in crate::app) fn perspective_busy(&self) -> bool {
            (self.editing.as_ref())
                .and_then(|e| e.perspective.as_ref())
                .is_some_and(|t| t.finding.is_some() || t.holes.is_some() || t.correcting.is_some())
        }
    }

    /// An app editing a new template, the photo of a panel as its reference, its perspective
    /// being fixed and the panel's corners found.
    fn fixing(ctx: &egui::Context) -> ArtworkApp {
        i18n::set(i18n::Language::English);
        let mut app = ArtworkApp::for_tests();
        app.new_template();
        app.canvas.rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let mut photo = panel_photo();
        photo.id = app.doc.alloc_id();
        edit::set_reference(&mut app.doc, photo);
        app.history.reset(&app.doc);
        app.fix_template_perspective(ctx);
        wait(ctx, &mut app);
        app
    }

    /// Draws the bar until nothing is being worked out.
    fn wait(ctx: &egui::Context, app: &mut ArtworkApp) {
        let started = Instant::now();
        loop {
            frame(ctx, vec![], |ctx| app.template_perspective_bar(ctx, false));
            let tool = app.editing.as_ref().unwrap().perspective.as_ref();
            if tool
                .is_none_or(|t| t.finding.is_none() && t.holes.is_none() && t.correcting.is_none())
            {
                return;
            }
            assert!(started.elapsed().as_secs() < 60, "takes too long");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn reference(app: &ArtworkApp) -> &Layer {
        edit::reference(&app.doc).unwrap()
    }

    fn step(app: &ArtworkApp) -> Step {
        app.editing
            .as_ref()
            .unwrap()
            .perspective
            .as_ref()
            .unwrap()
            .step
    }

    /// Clicks the bar's button `text`, then waits for what it starts.
    fn answer(ctx: &egui::Context, app: &mut ArtworkApp, text: &str) {
        click(ctx, text, |ctx| app.template_perspective_bar(ctx, false));
        wait(ctx, app);
    }

    fn type_size(app: &mut ArtworkApp, width: &str, height: &str) {
        let tool = app.editing.as_mut().unwrap().perspective.as_mut().unwrap();
        (tool.bar.width, tool.bar.height) = (width.into(), height.into());
    }

    #[test]
    fn a_photo_is_corrected_by_its_panels_corners_and_real_size() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        assert!(app.app_locked() && app.shapes_busy() && app.perspective_open());
        let before = reference(&app).clone();
        let expected = perspective::panel_corners(&before).unwrap();
        assert_eq!(app.canvas.corners.as_ref().unwrap().at, expected);
        // The photo, larger than the page, is in view, above the bar.
        for p in before.corners() {
            let p = app.canvas.camera.to_screen(app.canvas.rect, p);
            let room = egui::vec2(1000.0, 800.0 - BAR_ROOM);
            assert!(
                egui::Rect::from_min_size(egui::Pos2::ZERO, room).contains(p),
                "{p:?}"
            );
        }
        assert_eq!(app.canvas.corners.as_ref().unwrap().holes.len(), 31);
        // The marks, dragged; then the size, the marks staying; then both compared.
        let marks = |app: &ArtworkApp| {
            let c = app.canvas.corners.as_ref().unwrap();
            (c.shown, c.measured)
        };
        let (next, back) = (tr!("PERSPECTIVE_NEXT"), tr!("PERSPECTIVE_BACK"));
        assert_eq!((step(&app), marks(&app)), (Step::Marks, (true, false)));
        answer(&ctx, &mut app, next);
        assert_eq!((step(&app), marks(&app)), (Step::Size, (true, true)));
        type_size(&mut app, "290", "195,5 mm");
        answer(&ctx, &mut app, next);
        assert_eq!((step(&app), marks(&app).0), (Step::Compare, false));
        let size = |app: &ArtworkApp| {
            let compared = app.canvas.before_after.as_ref().unwrap();
            let after = compared.after.as_ref().unwrap();
            assert!(after.texture.is_some());
            after.perspective.unwrap().size
        };
        frame(&ctx, vec![], |ctx| app.template_perspective_bar(ctx, false));
        assert_eq!(size(&app), [290.0, 195.5]);
        // The whole of it corrected is seen first.
        let compared = app.canvas.before_after.as_ref().unwrap();
        for l in [&before, compared.after.as_ref().unwrap()] {
            assert!(l.corners().iter().all(|p| p[0] >= compared.split));
        }
        assert!(reference(&app).perspective.is_none(), "on the canvas alone");
        // Back to what was typed, and to the marks; then on again.
        answer(&ctx, &mut app, back);
        assert!(step(&app) == Step::Size && app.canvas.before_after.is_none());
        type_size(&mut app, "295", "195,5 mm");
        answer(&ctx, &mut app, back);
        assert_eq!((step(&app), marks(&app)), (Step::Marks, (true, false)));
        answer(&ctx, &mut app, next);
        answer(&ctx, &mut app, next);
        frame(&ctx, vec![], |ctx| app.template_perspective_bar(ctx, false));
        assert_eq!(size(&app), [295.0, 195.5]);
        answer(&ctx, &mut app, tr!("APPLY_PERSPECTIVE"));
        assert!(app.canvas.before_after.is_none());
        assert!(!app.perspective_open() && !app.app_locked() && app.canvas.corners.is_none());
        assert_eq!(reference(&app).perspective.unwrap().size, [295.0, 195.5]);
        // One step: Undo gives the photo back, Redo the corrected one.
        app.history.update(&app.doc, true);
        app.undo();
        assert_eq!(reference(&app).size_mm(), before.size_mm());
        assert!(reference(&app).perspective.is_none() && reference(&app).data == before.data);
        app.redo();
        assert!(reference(&app).perspective.is_some());
    }

    /// An app editing a new template, the photo of a panel just chosen as its reference and how
    /// its panel lies measured.
    fn chosen(ctx: &egui::Context) -> ArtworkApp {
        i18n::set(i18n::Language::English);
        let mut app = ArtworkApp::for_tests();
        app.new_template();
        app.canvas.rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        let mut photo = panel_photo();
        photo.id = app.doc.alloc_id();
        edit::set_reference(&mut app.doc, photo);
        app.history.reset(&app.doc);
        app.measure_reference_tilt(ctx);
        let started = Instant::now();
        while app.editing.as_ref().unwrap().measuring_tilt.is_some() {
            assert!(started.elapsed().as_secs() < 60, "takes too long");
            std::thread::sleep(Duration::from_millis(5));
            frame(ctx, vec![], |ctx| app.poll_tilt(ctx));
        }
        app
    }

    #[test]
    fn a_photo_taken_at_an_angle_is_offered_to_be_fixed_once_chosen() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx);
        assert!(app.perspective_open() && !app.tilt_asked());
        let expected = perspective::panel_corners(reference(&app)).unwrap();
        assert_eq!(app.canvas.corners.as_ref().unwrap().at, expected);
        // Asked first, nothing drawn on the photo.
        let texts = settle(&ctx, |ctx| app.template_perspective_bar(ctx, false));
        let question = tr!("FIX_PERSPECTIVE_QUESTION");
        assert!(texts.iter().any(|(t, _)| t == question), "{texts:?}");
        assert!(step(&app) == Step::Offer && !app.canvas.corners.as_ref().unwrap().shown);
        answer(&ctx, &mut app, tr!("START_PERSPECTIVE"));
        assert!(step(&app) == Step::Marks && app.canvas.corners.as_ref().unwrap().shown);
        // The marks are where the corners were found, until one is dragged.
        let says = |app: &mut ArtworkApp, text: &str| {
            let texts = settle(&ctx, |ctx| app.template_perspective_bar(ctx, false));
            texts.iter().any(|(t, _)| t == text)
        };
        assert!(says(&mut app, tr!("CHECK_MARKS_TEXT")));
        app.canvas.corners.as_mut().unwrap().moved = true;
        assert!(says(&mut app, tr!("PLACE_MARKS_TEXT")));
        // Enter goes on as the buttons do.
        let enter = |app: &mut ArtworkApp| {
            let key = egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&ctx, vec![key], |ctx| {
                let typing = ctx.egui_wants_keyboard_input();
                app.template_perspective_bar(ctx, typing);
            });
            wait(&ctx, app);
        };
        enter(&mut app);
        assert_eq!(step(&app), Step::Size);
        enter(&mut app);
        assert_eq!(step(&app), Step::Size, "no size typed");
        type_size(&mut app, "295", "195.5");
        app.editing
            .as_mut()
            .unwrap()
            .perspective
            .as_mut()
            .unwrap()
            .bar
            .focus = true;
        settle(&ctx, |ctx| app.template_perspective_bar(ctx, false));
        assert!(ctx.egui_wants_keyboard_input());
        enter(&mut app);
        assert_eq!(step(&app), Step::Compare);
        enter(&mut app);
        assert!(!app.perspective_open() && !app.tilt_asked());
        assert_eq!(reference(&app).perspective.unwrap().size, [295.0, 195.5]);
    }

    #[test]
    fn the_marks_follow_a_photo_moved_and_resized_while_it_is_measured() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx);
        app.drop_reference_questions();
        app.measure_reference_tilt(&ctx);
        let t = &mut edit::reference_mut(&mut app.doc).unwrap().transform;
        t.center = [t.center[0] + 40.0, t.center[1] - 15.0];
        t.scale = t.scale.map(|s| s * 1.5);
        let started = Instant::now();
        while app.editing.as_ref().unwrap().measuring_tilt.is_some() {
            assert!(started.elapsed().as_secs() < 60, "takes too long");
            std::thread::sleep(Duration::from_millis(5));
            frame(&ctx, vec![], |ctx| app.poll_tilt(ctx));
        }
        let expected = perspective::panel_corners(reference(&app)).unwrap();
        let at = app.canvas.corners.as_ref().unwrap().at;
        for (a, b) in at.iter().zip(expected) {
            assert!(
                (a[0] - b[0]).hypot(a[1] - b[1]) < 0.5,
                "{at:?} {expected:?}"
            );
        }
    }

    #[test]
    fn the_offer_declined_leaves_the_photo_and_asks_about_its_tilt() {
        let ctx = egui::Context::default();
        let mut app = chosen(&ctx);
        // The key that ended something else isn't its answer.
        escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
        assert!(app.perspective_open());
        escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
        assert!(
            !app.perspective_open() && !app.tilt_asked(),
            "no clear tilt"
        );
        assert!(reference(&app).perspective.is_none());
        let corners = perspective::panel_corners(reference(&app)).unwrap();
        app.offer_perspective(&ctx, corners, Some(1.5));
        let ignore = tr!("IGNORE_REFERENCE_FIX");
        click(&ctx, ignore, |ctx| app.template_perspective_bar(ctx, false));
        assert!(!app.perspective_open() && app.tilt_asked());
    }

    #[test]
    fn a_side_left_empty_keeps_the_panels_proportions() {
        let size = |width: &str, height: &str| {
            let (width, height) = (width.into(), height.into());
            let bar = Bar {
                width,
                height,
                ..Default::default()
            };
            bar.size([400.0, 200.0])
        };
        assert_eq!(size("", " "), Some([400.0, 200.0]));
        assert_eq!(size("300", ""), Some([300.0, 150.0]));
        assert_eq!(size("", "100"), Some([200.0, 100.0]));
        assert_eq!(size("300", "160"), Some([300.0, 160.0]));
        assert_eq!(size("300", "0"), None);
        assert_eq!(size("wide", ""), None);
    }

    fn typed(app: &ArtworkApp) -> [String; 2] {
        let tool = app.editing.as_ref().unwrap().perspective.as_ref().unwrap();
        [tool.bar.width.clone(), tool.bar.height.clone()]
    }

    #[test]
    fn a_photo_corrected_again_starts_from_its_marks_and_size() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        let next = tr!("PERSPECTIVE_NEXT");
        answer(&ctx, &mut app, next);
        assert_eq!(typed(&app), ["", ""], "nothing tells it");
        type_size(&mut app, "295", "195,5");
        answer(&ctx, &mut app, next);
        answer(&ctx, &mut app, tr!("APPLY_PERSPECTIVE"));
        // Whether it is then mirrored, or turned by a quarter.
        for (mirrored, turned, expected) in [
            (false, 0.0, ["295", "195.5"]),
            (true, 0.0, ["295", "195.5"]),
            (false, 90.0, ["195.5", "295"]),
        ] {
            let layer = edit::reference_mut(&mut app.doc).unwrap();
            layer.transform.flip_x = mirrored;
            layer.transform.rotation_deg = turned;
            app.fix_template_perspective(&ctx);
            wait(&ctx, &mut app);
            let at = app.canvas.corners.as_ref().unwrap().at;
            assert!(perspective::are_corners(&at));
            let shown = perspective::shown_size(&at);
            let real: [f32; 2] = expected.map(|v| v.parse().unwrap());
            assert!((shown[0] - real[0]).abs() < 0.2 && (shown[1] - real[1]).abs() < 0.2);
            answer(&ctx, &mut app, next);
            assert_eq!(typed(&app), expected);
            // On other points, it no longer holds; put back, it does.
            answer(&ctx, &mut app, tr!("PERSPECTIVE_BACK"));
            app.canvas.corners.as_mut().unwrap().at[0] = [at[0][0] + 20.0, at[0][1] + 20.0];
            answer(&ctx, &mut app, next);
            assert_eq!(typed(&app), ["", ""]);
            answer(&ctx, &mut app, tr!("PERSPECTIVE_BACK"));
            app.canvas.corners.as_mut().unwrap().at = at;
            answer(&ctx, &mut app, next);
            assert_eq!(typed(&app), expected);
            // What is typed stays.
            type_size(&mut app, "300", "");
            answer(&ctx, &mut app, tr!("PERSPECTIVE_BACK"));
            answer(&ctx, &mut app, next);
            assert_eq!(typed(&app), ["300", ""]);
            escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
            escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
            assert!(!app.perspective_open());
        }
    }

    #[test]
    fn the_size_of_the_tours_panel_is_known_between_its_corners() {
        let ctx = egui::Context::default();
        i18n::set(i18n::Language::English);
        let mut app = ArtworkApp::for_tests();
        app.new_template();
        app.canvas.rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        // As a system file dialog may give its path: another one for the same file.
        let sample = crate::ui::tour::sample_reference().unwrap();
        let folder = sample.parent().unwrap();
        let path = folder.join("..").join(folder.file_name().unwrap());
        let mut layer =
            crate::template::reference::layer(1, &path.join(sample.file_name().unwrap())).unwrap();
        assert_ne!(layer.source, sample);
        layer.id = app.doc.alloc_id();
        edit::set_reference(&mut app.doc, layer);
        for (turned, expected) in [(0.0, [326.0, 224.0]), (90.0, [224.0, 326.0])] {
            let layer = edit::reference_mut(&mut app.doc).unwrap();
            layer.transform.rotation_deg = turned;
            app.fix_template_perspective(&ctx);
            wait(&ctx, &mut app);
            let at = app.canvas.corners.as_ref().unwrap().at;
            let tool = app.editing.as_ref().unwrap().perspective.as_ref().unwrap();
            let known = |at: &[P2; 4]| known_size(tool, at, None).map(|k| k.0);
            assert_eq!(known(&at), Some(expected), "turned by {turned}");
            // A mark put a little better: still its corners. Elsewhere on it: not.
            let moved = |by: f32| {
                let mut at = at;
                at[0] = [at[0][0] + by, at[0][1] + by];
                at
            };
            assert_eq!(known(&moved(1.0)), Some(expected));
            assert_eq!(known(&moved(20.0)), None);
            escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
            assert!(!app.perspective_open());
        }
    }

    #[test]
    fn the_trim_line_gives_the_size_of_a_panel_of_its_shape() {
        let ctx = egui::Context::default();
        let app = fixing(&ctx);
        let tool = app.editing.as_ref().unwrap().perspective.as_ref().unwrap();
        let at = app.canvas.corners.as_ref().unwrap().at;
        let [w, h] = perspective::shown_size(&at);
        let known = |at: &[P2; 4], trim: P2| known_size(tool, at, Some(trim)).map(|k| k.0);
        assert_eq!(known(&at, [295.0, 195.5]), Some([295.0, 195.5]));
        assert_eq!(known(&at, [300.0, 300.0]), None, "of another shape");
        assert_eq!(known(&at, [w, h]), None, "traced from the photo");
        let inside = at.map(|p| [p[0] + 10.0, p[1]]);
        assert_eq!(known(&inside, [295.0, 195.5]), None, "not its corners");
        assert_eq!(known_size(tool, &at, None), None);
    }

    #[test]
    fn the_fields_are_filled_from_the_templates_trim_line() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        // A trim line of 295 x 195.5 mm.
        let (doc, outline, _, _) = edit::tests::outline_shape_doc();
        let mut photo = reference(&app).clone();
        app.doc = doc;
        photo.id = app.doc.alloc_id();
        edit::set_reference(&mut app.doc, photo);
        let (lo, hi) = edit::outline_bounds(&app.doc).unwrap();
        let scale = &mut app.doc.layer_mut(outline).unwrap().transform.scale;
        scale[0] *= 295.0 / (hi[0] - lo[0]);
        scale[1] *= 195.5 / (hi[1] - lo[1]);
        answer(&ctx, &mut app, tr!("PERSPECTIVE_NEXT"));
        assert_eq!(typed(&app), ["295", "195.5"]);
        answer(&ctx, &mut app, tr!("PERSPECTIVE_NEXT"));
        assert_eq!(step(&app), Step::Compare);
    }

    #[test]
    fn a_filled_size_is_replaced_by_typing() {
        let ctx = egui::Context::default();
        i18n::set(i18n::Language::English);
        let mut bar = Bar {
            focus: true,
            ..Default::default()
        };
        bar.fill(Some(([295.0, 195.25], tr!("REAL_SIZE_FROM_TRIM_LINE"))));
        assert_eq!([&*bar.width, &*bar.height], ["295", "195.25"]);
        let look = Look {
            step: Step::Size,
            measured: [442.5, 293.7],
            start: Start::Found,
            ready: true,
            busy: false,
        };
        let mut show = |events: Vec<egui::Event>| {
            let texts = frame(&ctx, events, |ctx| {
                egui::Area::new(egui::Id::unique("bar")).show(ctx, |ui| {
                    perspective_bar(ui, &mut bar, &look);
                });
            });
            let note = tr!("REAL_SIZE_FROM_TRIM_LINE");
            texts.iter().any(|(t, _)| t == note)
        };
        show(vec![]);
        assert!(show(vec![]));
        show(vec![egui::Event::Text("310".into())]);
        assert!(!show(vec![]), "no longer from there");
        assert_eq!([&*bar.width, &*bar.height], ["310", "195.25"]);
    }

    #[test]
    fn canceling_leaves_the_photo_as_it_was() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        let before = reference(&app).clone();
        // From the last step.
        let next = tr!("PERSPECTIVE_NEXT");
        answer(&ctx, &mut app, next);
        type_size(&mut app, "295", "");
        answer(&ctx, &mut app, next);
        assert_eq!(step(&app), Step::Compare);
        escape(&ctx, |ctx| app.template_perspective_bar(ctx, true));
        assert!(app.perspective_open(), "typed in a field");
        escape(&ctx, |ctx| app.template_perspective_bar(ctx, false));
        assert!(!app.perspective_open() && app.canvas.corners.is_none());
        assert!(app.canvas.before_after.is_none());
        assert!(reference(&app).perspective.is_none());
        assert_eq!(reference(&app).size_mm(), before.size_mm());
        app.history.update(&app.doc, true);
        assert!(!app.history.can_undo());
    }

    #[test]
    fn a_step_isnt_left_with_corners_that_cross_or_without_a_size() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        let next = tr!("PERSPECTIVE_NEXT");
        app.canvas.corners.as_mut().unwrap().at.swap(0, 1);
        answer(&ctx, &mut app, next);
        assert_eq!(step(&app), Step::Marks);
        app.canvas.corners.as_mut().unwrap().at.swap(0, 1);
        answer(&ctx, &mut app, next);
        for (width, height) in [("", ""), ("wide", ""), ("295", "0")] {
            type_size(&mut app, width, height);
            answer(&ctx, &mut app, next);
            assert_eq!(step(&app), Step::Size, "{width:?} {height:?}");
        }
        type_size(&mut app, "295", "");
        answer(&ctx, &mut app, next);
        assert_eq!(step(&app), Step::Compare);
    }

    #[test]
    fn a_photo_that_cant_be_corrected_goes_back_to_the_marks() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        let next = tr!("PERSPECTIVE_NEXT");
        answer(&ctx, &mut app, next);
        type_size(&mut app, "295", "195.5");
        let tool = app.editing.as_mut().unwrap().perspective.as_mut().unwrap();
        tool.original.data = Some(Arc::new(b"no image".to_vec()));
        answer(&ctx, &mut app, next);
        wait(&ctx, &mut app);
        assert_eq!(step(&app), Step::Marks);
        assert!(app.toasts.is_up("fix_perspective"));
    }

    #[test]
    fn a_corrected_photo_is_saved_as_it_was_taken_and_opens_corrected() {
        let ctx = egui::Context::default();
        let mut app = fixing(&ctx);
        answer(&ctx, &mut app, tr!("PERSPECTIVE_NEXT"));
        type_size(&mut app, "295", "195.5");
        answer(&ctx, &mut app, tr!("PERSPECTIVE_NEXT"));
        answer(&ctx, &mut app, tr!("APPLY_PERSPECTIVE"));
        let corrected = reference(&app).clone();
        let photo = std::fs::read(&corrected.source).unwrap();
        let source = crate::template::tests::fixture();
        let mut doc = edit::open(&source, source.config.clone()).unwrap();
        edit::set_reference(&mut doc, corrected.clone());
        let dir = std::env::temp_dir().join(format!("artwork-perspective-{}", std::process::id()));
        edit::save(&doc, &dir).unwrap();
        let entry = crate::template::read_entry(&dir).unwrap();
        let again = edit::open(&entry, entry.config.clone()).unwrap();
        let saved = std::fs::read(dir.join("reference.jpg")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saved == photo, "the photo itself");
        let l = edit::reference(&again).unwrap();
        assert!(!l.broken);
        assert_eq!(
            (l.perspective, l.size_px),
            (corrected.perspective, corrected.size_px)
        );
        assert!(l.data == corrected.data);
        let (a, b) = (l.size_mm(), corrected.size_mm());
        assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01);
    }

    #[test]
    #[ignore = "draws the bar to $PERSPECTIVE_PREVIEW"]
    fn perspective_bar_preview() {
        let Ok(path) = std::env::var("PERSPECTIVE_PREVIEW") else {
            return;
        };
        crate::ui::preview::render(&path, egui::vec2(520.0, 760.0), |ui| {
            let steps = [
                Step::Offer,
                Step::Marks,
                Step::Marks,
                Step::Size,
                Step::Compare,
            ];
            for (i, step) in steps.into_iter().enumerate() {
                let mut bar = Bar::default();
                bar.fill(Some(([295.0, 195.5], tr!("REAL_SIZE_FROM_TRIM_LINE"))));
                let look = Look {
                    step,
                    measured: [442.5, 293.7],
                    start: if i == 1 {
                        Start::Found
                    } else {
                        Start::Anywhere
                    },
                    ready: true,
                    busy: false,
                };
                ui.push_id(i, |ui| perspective_bar(ui, &mut bar, &look));
                ui.add_space(10.0);
            }
        });
    }
}
