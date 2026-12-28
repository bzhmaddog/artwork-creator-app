//! **Import shapes**' question how to turn a drawing whose trim line runs the other way
//! from the template's page (portrait against landscape): asked once the trim line is
//! known, each quarter turn shown on the canvas as it is picked.

use super::*;
use crate::document::Transform;
use crate::template::edit::DetectMode;
use crate::template::import::{Imported, Turn};
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};
use template_edit::ChoiceAct;

/// **Import shapes** waiting for the user to say how to turn the drawing, its trim line
/// running the other way from the template's page.
pub(super) struct TurnPick {
    /// The drawing as read, not turned.
    imported: Imported,
    /// Its trim line, as an index in `imported.items`.
    outline: usize,
    mode: DetectMode,
    /// The turn picked.
    pick: Turn,
    /// The turn shown on the canvas (picked or under the pointer); none yet.
    shown: Option<Turn>,
    /// The transform of the reference Import shapes shows, before any turn; none when it
    /// shows none (the template has a reference of its own): the outlines alone turn.
    original: Option<Transform>,
    /// The trim line is portrait (the page landscape), else landscape.
    portrait: bool,
    /// Every turn's outlines were brought into view.
    revealed: bool,
    /// Asked this frame: the Enter that answered the question before it isn't its answer.
    fresh: bool,
}

impl TurnPick {
    /// The question how to turn `imported`, path `outline` its trim line (`portrait`: it
    /// is portrait), 90° clockwise picked to start with. `original`: the transform of the
    /// reference Import shapes shows, if it shows one.
    pub(super) fn new(
        imported: Imported,
        outline: usize,
        mode: DetectMode,
        portrait: bool,
        original: Option<Transform>,
    ) -> Self {
        Self {
            imported,
            outline,
            mode,
            pick: Turn::Clockwise,
            shown: None,
            original,
            portrait,
            revealed: false,
            fresh: true,
        }
    }
}

/// Whether the trim line of `imported` (path `outline`) runs the other way from where
/// its shapes go: the template's trim line when `mode` keeps it, else `doc`'s page.
/// `Some(true)` when it is portrait and that landscape, `Some(false)` the reverse; none
/// when both run the same way, or either is square. None too for paths read on the
/// template's own reference (Detect shapes): they go where it lies. `shown`: the drawing
/// is the one Import shapes shows, which turns with them.
pub(super) fn needs_turn(
    doc: &Document,
    imported: &Imported,
    outline: usize,
    mode: DetectMode,
    shown: bool,
) -> Option<bool> {
    if imported.in_place && !shown {
        return None;
    }
    let portrait = imported.is_portrait(outline)?;
    let kept = crate::template::edit::keeps_outline(doc, mode)
        .then(|| crate::template::edit::outline_bounds(doc))
        .flatten();
    let [w, h] = kept.map_or_else(|| doc.page_mm(), |(lo, hi)| [hi[0] - lo[0], hi[1] - lo[1]]);
    if (w - h).abs() < 0.01 {
        return None;
    }
    (portrait != (h > w)).then_some(portrait)
}

/// The text of turn `t`.
fn turn_label(t: Turn) -> &'static str {
    match t {
        Turn::None => tr!("IMPORT_SHAPES_TURN_NONE"),
        Turn::Clockwise => tr!("IMPORT_SHAPES_TURN_CLOCKWISE"),
        Turn::Half => tr!("IMPORT_SHAPES_TURN_HALF"),
        Turn::Counterclockwise => tr!("IMPORT_SHAPES_TURN_COUNTERCLOCKWISE"),
    }
}

/// The bar of the turn question: what runs which way, a radio button for each turn, Next
/// and Cancel. Returns what was clicked and the turn under the pointer.
fn turn_bar(
    ui: &mut egui::Ui,
    portrait: bool,
    pick: &mut Turn,
) -> (Option<ChoiceAct>, Option<Turn>) {
    let (mut act, mut hovered) = (None, None);
    let accent = ui.visuals().selection.bg_fill;
    egui::Frame::popup(ui.style())
        .inner_margin(egui::Margin::same(crate::ui::tokens::DIALOG_MARGIN))
        .stroke(egui::Stroke::new(crate::ui::tokens::STROKE, accent))
        .show(ui, |ui| {
            ui.set_max_width(520.0);
            ui.strong(tr!("IMPORT_SHAPES_TURN_QUESTION"));
            ui.add_space(TEXT_GAP);
            ui.label(if portrait {
                tr!("IMPORT_SHAPES_TURN_TEXT_PORTRAIT")
            } else {
                tr!("IMPORT_SHAPES_TURN_TEXT_LANDSCAPE")
            });
            ui.add_space(BLOCK_GAP);
            for t in Turn::ALL {
                if ui.radio_value(pick, t, turn_label(t)).hovered() {
                    hovered = Some(t);
                }
            }
            dialog_button_row(ui, |ui| {
                if ui.button(tr!("DETECT_SHAPES_NEXT")).clicked() {
                    act = Some(ChoiceAct::Next);
                }
                at_left_edge(ui, |ui| {
                    let hint = crate::ui::shortcuts::with_key(
                        tr!("IMPORT_SHAPES_CANCEL_HINT"),
                        Some(&"Esc".to_owned()),
                    );
                    if ui.button(tr!("CANCEL")).on_hover_text(hint).clicked() {
                        act = Some(ChoiceAct::Cancel);
                    }
                });
            });
        });
    (act, hovered)
}

impl ArtworkApp {
    /// Asks how to turn `imported`, its trim line (path `outline`) running the other way
    /// from the page (`portrait`: it is portrait): see [Self::template_import_turn_bar].
    pub(super) fn ask_turn(
        &mut self,
        ctx: &egui::Context,
        imported: Imported,
        outline: usize,
        mode: DetectMode,
        portrait: bool,
    ) {
        let original = (self.import_reference_pending())
            .then(|| crate::template::edit::reference(&self.doc).map(|l| l.transform))
            .flatten();
        if let Some(editing) = &mut self.editing {
            let pick = TurnPick::new(imported, outline, mode, portrait, original);
            editing.import_turn = Some(pick);
        }
        ctx.request_repaint();
    }

    /// The question **Import shapes** asks once the trim line is known, when it runs the
    /// other way from the template's page: how to turn the drawing (see [turn_step]).
    /// Next goes on with the drawing turned as picked; Cancel adds nothing. `typing`: a
    /// text field had the keyboard as the frame began, so Enter and Esc were its.
    pub(super) fn template_import_turn_bar(&mut self, ctx: &egui::Context, typing: bool) {
        let Some(p) = self.editing.as_mut().and_then(|e| e.import_turn.as_mut()) else {
            return;
        };
        let Some(act) = turn_step(ctx, p, &mut self.doc, &mut self.canvas, typing) else {
            return;
        };
        let Some(p) = self.editing.as_mut().and_then(|e| e.import_turn.take()) else {
            return;
        };
        if act == ChoiceAct::Next {
            let turned = finish_turn(&mut self.doc, &p);
            self.import_turned(ctx, &turned, p.outline, p.mode);
        } else {
            self.drop_import_reference();
        }
    }
}

/// One frame of **Import shapes**' turn question over `canvas`: its bar (see [turn_bar])
/// at the bottom, the turn picked (or under the pointer) shown at once (the reference
/// Import shapes shows turned in `doc`, the trim line and holes drawn dotted where they
/// would go), every turn brought into view the first time. Returns the answer: Next
/// (Enter) or Cancel (Esc); not the keys while `typing` (a text field had the keyboard as
/// the frame began) nor in the frame it is asked (the Enter that answered the trim line
/// question). Once answered, nothing is proposed on the canvas any more and the page is
/// fitted again.
pub(super) fn turn_step(
    ctx: &egui::Context,
    p: &mut TurnPick,
    doc: &mut Document,
    canvas: &mut CanvasState,
    typing: bool,
) -> Option<ChoiceAct> {
    let (mut act, mut hovered) = (None, None);
    let rect = canvas.rect;
    let bar = egui::Area::new(egui::Id::unique("import_turn_bar"))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(rect.center_bottom() - egui::vec2(0.0, 16.0))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            (act, hovered) = turn_bar(ui, p.portrait, &mut p.pick);
        });
    let fresh = std::mem::take(&mut p.fresh);
    if act.is_none() && !fresh && !typing && !ctx.egui_wants_keyboard_input() {
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                act = Some(ChoiceAct::Cancel);
            } else if i.key_pressed(egui::Key::Enter) {
                act = Some(ChoiceAct::Next);
            }
        });
    }
    if act.is_some() {
        canvas.proposed.clear();
        canvas.fit_pending = true;
        return act;
    }
    let about = p.imported.middle(p.outline);
    let at = crate::template::edit::import_center(doc, p.mode);
    let shown = hovered.unwrap_or(p.pick);
    if p.shown != Some(shown) {
        p.shown = Some(shown);
        show_turn(doc, p, about, shown);
        canvas.proposed = p.imported.turned(p.outline, shown).outlines(p.outline, at);
        ctx.request_repaint();
    }
    // Every turn brought into view once, clear of the bar.
    if !p.revealed {
        p.revealed = true;
        let pts = (Turn::ALL.iter())
            .flat_map(|&t| p.imported.turned(p.outline, t).outlines(p.outline, at))
            .flatten();
        if let Some((lo, hi)) = crate::template::edit::bounds(pts) {
            canvas.reveal(lo, hi, bar.response.rect.height() + 16.0);
            ctx.request_repaint();
        }
    }
    None
}

/// The turn question answered Next: the reference Import shapes shows left at the turn
/// picked (not the one last under the pointer), and the drawing turned so.
pub(super) fn finish_turn(doc: &mut Document, p: &TurnPick) -> Imported {
    show_turn(doc, p, p.imported.middle(p.outline), p.pick);
    p.imported.turned(p.outline, p.pick)
}

/// The reference Import shapes shows, if any, turned by `turn` around `about` (the trim
/// line's middle on the page) from where it was before the question.
fn show_turn(doc: &mut Document, p: &TurnPick, about: Option<P2>, turn: Turn) {
    if let (Some(original), Some(about)) = (p.original, about)
        && let Some(l) = crate::template::edit::reference_mut(doc)
    {
        l.transform = turned_transform(&original, about, turn);
    }
}

/// Transform `t` (a reference's) turned by `turn` around `about` on the page (y down),
/// clockwise as seen: its center moved around `about`, its rotation increased.
pub(super) fn turned_transform(t: &Transform, about: P2, turn: Turn) -> Transform {
    let (x, y) = (t.center[0] - about[0], t.center[1] - about[1]);
    // Clockwise on the page, y down, exactly.
    let [x, y] = match turn {
        Turn::None => [x, y],
        Turn::Clockwise => [-y, x],
        Turn::Half => [-x, -y],
        Turn::Counterclockwise => [y, -x],
    };
    Transform {
        center: [about[0] + x, about[1] + y],
        rotation_deg: (t.rotation_deg + turn.degrees()).rem_euclid(360.0),
        ..*t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::{edit, import};

    fn near(a: P2, b: P2) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    fn panel(w: f64, h: f64) -> import::Imported {
        use crate::template::geom::{Item, Seg};
        let c = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        import::prepare(vec![Item::Outline {
            segs: (0..4).map(|i| Seg::Line(c[i], c[(i + 1) % 4])).collect(),
            closed: true,
        }])
    }

    #[test]
    fn a_turn_is_asked_only_when_the_trim_line_runs_the_other_way() {
        use crate::document::Orientation;
        let (portrait, landscape, square) =
            (panel(60.0, 100.0), panel(100.0, 60.0), panel(50.0, 50.0));
        let mut doc = edit::new_document(Default::default());
        let ask = |doc: &Document, imported: &Imported| {
            needs_turn(doc, imported, 0, DetectMode::Add, false)
        };
        doc.orientation = Orientation::Landscape;
        assert_eq!(ask(&doc, &portrait), Some(true));
        assert_eq!(ask(&doc, &landscape), None);
        assert_eq!(ask(&doc, &square), None);
        doc.orientation = Orientation::Portrait;
        assert_eq!(ask(&doc, &landscape), Some(false));
        assert_eq!(ask(&doc, &portrait), None);
        assert_eq!(ask(&doc, &square), None);
    }

    #[test]
    fn holes_added_to_a_trim_line_kept_turn_by_that_trim_line_not_the_page() {
        use crate::document::Orientation;
        use crate::template::detect::{Placed, Shapes};
        let mut doc = edit::new_document(Default::default());
        doc.orientation = Orientation::Portrait;
        // A landscape trim line on the portrait page.
        let found = Shapes {
            outline: Some(Placed::Rect {
                center: [150.0, 100.0],
                size: [296.0, 196.0],
                rotation: 0.0,
                radius: 0.0,
            }),
            groups: Vec::new(),
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        edit::add_detected(&mut doc, &found);
        assert!(edit::keeps_outline(&doc, DetectMode::Add));
        let (portrait, landscape) = (panel(60.0, 100.0), panel(100.0, 60.0));
        assert_eq!(
            needs_turn(&doc, &landscape, 0, DetectMode::Add, false),
            None
        );
        assert_eq!(
            needs_turn(&doc, &portrait, 0, DetectMode::Add, false),
            Some(true)
        );
        // Replacing the trim line: the page says which way it runs.
        assert_eq!(
            needs_turn(&doc, &landscape, 0, DetectMode::Replace, false),
            Some(false)
        );
    }

    #[test]
    fn detect_shapes_on_the_templates_own_drawing_asks_no_turn() {
        use crate::document::Orientation;
        let mut doc = edit::new_document(Default::default());
        doc.orientation = Orientation::Landscape;
        let mut on_reference = panel(60.0, 100.0);
        on_reference.in_place = true;
        // Read on the template's reference: the shapes go where it lies.
        let ask = |shown| needs_turn(&doc, &on_reference, 0, DetectMode::Add, shown);
        assert_eq!(ask(false), None);
        // Read on the drawing Import shapes shows: that one turns with them.
        assert_eq!(ask(true), Some(true));
    }

    #[test]
    fn only_the_reference_shown_by_the_import_turns() {
        let mut doc = edit::new_document(Default::default());
        let id = doc.alloc_id();
        let layer = crate::document::Layer::new(id, "ref".into(), "ref.png".into());
        edit::set_reference(&mut doc, layer);
        let before = edit::reference(&doc).unwrap().transform;
        let mut p = TurnPick::new(panel(60.0, 100.0), 0, DetectMode::Add, true, None);
        // The template's own reference: left as it is.
        show_turn(&mut doc, &p, Some([0.0, 0.0]), Turn::Clockwise);
        assert_eq!(edit::reference(&doc).unwrap().transform, before);
        // The one the import shows: turned from where it was, back again with no turn.
        p.original = Some(before);
        show_turn(&mut doc, &p, Some([50.0, 0.0]), Turn::Clockwise);
        let t = edit::reference(&doc).unwrap().transform;
        // A quarter turn clockwise (y down) around [50, 0].
        let [x, y] = before.center;
        assert!(near(t.center, [50.0 - y, x - 50.0]), "{t:?}");
        assert_eq!(
            t.rotation_deg,
            (before.rotation_deg + 90.0).rem_euclid(360.0)
        );
        show_turn(&mut doc, &p, Some([50.0, 0.0]), Turn::None);
        assert_eq!(edit::reference(&doc).unwrap().transform, before);
    }

    /// One frame of the turn bar over a 800 × 600 canvas, `events` its input.
    fn frame(
        ctx: &egui::Context,
        p: &mut TurnPick,
        doc: &mut Document,
        canvas: &mut CanvasState,
        events: Vec<egui::Event>,
        typing: bool,
    ) -> Option<ChoiceAct> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        canvas.rect = screen;
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let mut act = None;
        let mut out = ctx.run_ui(input, |ui| {
            act = turn_step(ui.ctx(), p, doc, canvas, typing)
        });
        out.textures_delta.clear();
        act
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn the_turn_bar_answers_keys_only_from_its_second_frame() {
        let ctx = egui::Context::default();
        let mut doc = edit::new_document(Default::default());
        let mut canvas = CanvasState::default();
        let new = || TurnPick::new(panel(60.0, 100.0), 0, DetectMode::Add, true, None);
        // The Enter that answered the trim line question opens this one: not its answer.
        let mut p = new();
        let enter = || vec![key(egui::Key::Enter)];
        assert_eq!(
            frame(&ctx, &mut p, &mut doc, &mut canvas, enter(), false),
            None
        );
        // Shown at once: the trim line drawn dotted, every turn brought into view.
        assert_eq!(canvas.proposed.len(), 1);
        assert!(p.revealed);
        // Not the Enter or Esc that ends typing in a field.
        for k in [egui::Key::Enter, egui::Key::Escape] {
            assert_eq!(
                frame(&ctx, &mut p, &mut doc, &mut canvas, vec![key(k)], true),
                None
            );
        }
        // Esc cancels; then nothing is proposed and the page is fitted.
        let esc = vec![key(egui::Key::Escape)];
        let act = frame(&ctx, &mut p, &mut doc, &mut canvas, esc, false);
        assert_eq!(act, Some(ChoiceAct::Cancel));
        assert!(canvas.proposed.is_empty() && canvas.fit_pending);
        // Enter goes on.
        let mut p = new();
        frame(&ctx, &mut p, &mut doc, &mut canvas, Vec::new(), false);
        let act = frame(&ctx, &mut p, &mut doc, &mut canvas, enter(), false);
        assert_eq!(act, Some(ChoiceAct::Next));
    }

    #[test]
    fn next_leaves_the_reference_at_the_turn_picked() {
        let mut doc = edit::new_document(Default::default());
        let id = doc.alloc_id();
        edit::set_reference(
            &mut doc,
            crate::document::Layer::new(id, "r".into(), "r.png".into()),
        );
        let original = edit::reference(&doc).unwrap().transform;
        let imported = panel(60.0, 100.0);
        let about = imported.middle(0).unwrap();
        let mut p = TurnPick::new(imported, 0, DetectMode::Add, true, Some(original));
        p.pick = Turn::Half;
        // Hovered last: another turn shown.
        show_turn(&mut doc, &p, Some(about), Turn::Clockwise);
        let turned = finish_turn(&mut doc, &p);
        let t = edit::reference(&doc).unwrap().transform;
        assert_eq!(t, turned_transform(&original, about, Turn::Half));
        assert_eq!(turned, p.imported.turned(0, Turn::Half));
    }

    #[test]
    fn a_turned_reference_shows_the_paths_where_turned_puts_them() {
        // A portrait 60 × 100 mm panel with a 10 mm hole near its top-left corner.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="120mm" viewBox="0 0 80 120"><rect x="10" y="10" width="60" height="100"/><circle cx="25" cy="30" r="5"/></svg>"#;
        let dir = std::env::temp_dir().join(format!("artwork-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("portrait.svg");
        std::fs::write(&path, svg).unwrap();
        let mut doc = edit::new_document(Default::default());
        let id = doc.alloc_id();
        let loaded = crate::template::reference::load(id, &path).unwrap();
        edit::set_reference(&mut doc, loaded.layer);
        let original = edit::reference(&doc).unwrap().transform;
        let read = import::on_reference(edit::reference(&doc).unwrap()).unwrap();
        let outline = read.candidates[0];
        let about = read.middle(outline).unwrap();
        for turn in Turn::ALL {
            edit::reference_mut(&mut doc).unwrap().transform =
                turned_transform(&original, about, turn);
            let again = import::on_reference(edit::reference(&doc).unwrap()).unwrap();
            let shown = again.shapes(outline, [0.0, 0.0]);
            let want = read.turned(outline, turn).shapes(outline, [0.0, 0.0]);
            let (a, b) = (shown.outline.unwrap(), want.outline.unwrap());
            assert!(near(a.dimensions_box(), b.dimensions_box()), "{turn:?}");
            assert!(near(a.center(), b.center()), "{turn:?}");
            let (a, b) = (shown.groups[0][0].center(), want.groups[0][0].center());
            assert!(near(a, b), "{turn:?} {a:?} {b:?}");
        }
    }
}
