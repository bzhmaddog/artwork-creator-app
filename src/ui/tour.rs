//! The guided tours: a card that goes through the main parts of the window one at a
//! time, each outlined where it is, with Back, Next and End tour. One tour for the
//! artwork editor, one for the template editor, each taken by itself the first time
//! that editor is shown (see [Seen]) and again from Help > Guided tour.
//!
//! The rest of the window is shaded and can't be clicked meanwhile; what a step is about
//! stays clear and usable, so it can be tried at once, and so do the menus, dialogs and
//! toasts, above the shade. The app opens and unfolds a panel a step is about (see
//! [Running::panel]). The parts of the window say where they were drawn each frame
//! ([mark]); a step whose part isn't in the window (a panel in a window of its own)
//! shows its card in the middle of the window, over the shade.

use std::collections::HashMap;

use egui::{
    Color32, Context, Id, Label, LayerId, Order, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2,
    vec2,
};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, tr_noop, translate};
use crate::ui::panels::PanelId;
use crate::ui::shortcuts::Command;
use crate::ui::tokens::DIALOG_MARGIN;

/// Where the tours already taken are kept with the app's preferences.
pub const STORAGE_KEY: &str = "tours_seen";

/// The width of the card's text.
const WIDTH: f32 = 320.0;
/// Room between the card and what it is about, and between it and the window's edges.
const GAP: f32 = 14.0;
/// Room between what a step is about and its outline.
const PADDING: f32 = 6.0;
/// How far the card's arrow reaches out of it, towards what it is about.
const ARROW: f32 = 11.0;
/// Half the width of the arrow's base.
const ARROW_HALF: f32 = 9.0;
/// The shade over the rest of the window: darker than egui's modal dialogs' (100), so
/// what the step is about stands out.
const SHADE: Color32 = Color32::from_black_alpha(170);

/// A part of the window a step is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    MenuBar,
    /// The bar saying which template is edited, with Back to project.
    TemplateBar,
    Canvas,
    /// The tool bar at the canvas' top left.
    CanvasTools,
    /// The toolbar of the Layers (Elements) panel.
    LayerTools,
    /// A docked or floating panel.
    Panel(PanelId),
    /// The template field of the Template panel.
    TemplatePicker,
    /// The Variables panel's Add a variable button.
    AddVariable,
    /// The value field of the last project variable (the one just added).
    VariableValue,
    /// The Layers panel's Shape button.
    AddShape,
    /// The Effects section of Properties, scrolled into view for the step.
    Effects,
    /// The Size row of Properties (its label and fields), scrolled into view for the
    /// step; the Properties panel while it isn't drawn.
    SizeField,
    /// A command's entry in the File menu, which the tour opens for it; the menu bar
    /// while the menu isn't drawn.
    MenuEntry(Command),
}

/// Which editor a tour shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tour {
    Artwork,
    Template,
}

/// The tours taken already, kept between sessions: each is taken by itself only once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub artwork: bool,
    pub template: bool,
}

impl Seen {
    /// Both taken: none starts by itself.
    pub const ALL: Seen = Seen {
        artwork: true,
        template: true,
    };

    pub fn has(self, tour: Tour) -> bool {
        match tour {
            Tour::Artwork => self.artwork,
            Tour::Template => self.template,
        }
    }

    pub fn set(&mut self, tour: Tour) {
        match tour {
            Tour::Artwork => self.artwork = true,
            Tour::Template => self.template = true,
        }
    }
}

/// The template the artwork editor's tour has the user pick: provided with the app.
pub const TEMPLATE_ID: &str = "vewlix-8-buttons";

/// Whether `entry` is the tour's template, provided with the app for it: listed only
/// while the artwork editor's tour is taken, and then alone.
pub fn is_tour_template(entry: &crate::template::TemplateEntry) -> bool {
    entry.id == TEMPLATE_ID && entry.origin == crate::template::Origin::Provided
}

/// What a step asks the user to do; the app tells when it's done (see
/// [Running::goal]), and the tour goes on by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// The project uses the tour's template ([TEMPLATE_ID]).
    Template,
    /// A project variable was added.
    Variable,
    /// A project variable's value was changed.
    VariableValue,
    /// A layer was added.
    Layer,
    /// A field, color or text uses a project variable.
    Linked,
    /// A layer's position was linked to one of the template's holes, after snapping
    /// to it.
    Snapped,
    /// An effect was added to a layer.
    Effect,
    /// The project is saved, with no changes left.
    Saved,
    /// A PDF was exported.
    ExportedPdf,
}

/// A step: what it is about (`None`: the window as a whole), what it asks the user to
/// do, if anything, and what its card says.
struct Step {
    anchor: Option<Anchor>,
    goal: Option<Goal>,
    title: &'static str,
    text: &'static str,
}

/// A step that only shows and tells.
const fn step(anchor: Option<Anchor>, title: &'static str, text: &'static str) -> Step {
    Step {
        anchor,
        goal: None,
        title,
        text,
    }
}

/// A step that asks the user to do `goal` with what `anchor` is.
const fn task(anchor: Anchor, goal: Goal, title: &'static str, text: &'static str) -> Step {
    Step {
        anchor: Some(anchor),
        goal: Some(goal),
        title,
        text,
    }
}

/// The artwork editor's tour: a first artwork made step by step, on the template
/// provided for it ([TEMPLATE_ID]).
const ARTWORK: &[Step] = &[
    step(
        None,
        tr_noop!("TOUR_WELCOME_TITLE"),
        tr_noop!("TOUR_WELCOME"),
    ),
    task(
        Anchor::TemplatePicker,
        Goal::Template,
        tr_noop!("TOUR_PICK_TEMPLATE_TITLE"),
        tr_noop!("TOUR_PICK_TEMPLATE"),
    ),
    task(
        Anchor::AddVariable,
        Goal::Variable,
        tr_noop!("TOUR_NEW_VARIABLE_TITLE"),
        tr_noop!("TOUR_NEW_VARIABLE"),
    ),
    task(
        Anchor::VariableValue,
        Goal::VariableValue,
        tr_noop!("TOUR_VARIABLE_VALUE_TITLE"),
        tr_noop!("TOUR_VARIABLE_VALUE"),
    ),
    task(
        Anchor::AddShape,
        Goal::Layer,
        tr_noop!("TOUR_ADD_SHAPE_TITLE"),
        tr_noop!("TOUR_ADD_SHAPE"),
    ),
    task(
        Anchor::SizeField,
        Goal::Linked,
        tr_noop!("TOUR_LINK_VARIABLE_TITLE"),
        tr_noop!("TOUR_LINK_VARIABLE"),
    ),
    task(
        Anchor::Canvas,
        Goal::Snapped,
        tr_noop!("TOUR_PLACE_SHAPE_TITLE"),
        tr_noop!("TOUR_PLACE_SHAPE"),
    ),
    task(
        Anchor::Effects,
        Goal::Effect,
        tr_noop!("TOUR_ADD_EFFECT_TITLE"),
        tr_noop!("TOUR_ADD_EFFECT"),
    ),
    task(
        Anchor::MenuEntry(Command::Save),
        Goal::Saved,
        tr_noop!("TOUR_SAVE_PROJECT_TITLE"),
        tr_noop!("TOUR_SAVE_PROJECT"),
    ),
    task(
        Anchor::MenuEntry(Command::Export),
        Goal::ExportedPdf,
        tr_noop!("TOUR_EXPORT_PDF_TITLE"),
        tr_noop!("TOUR_EXPORT_PDF"),
    ),
    step(None, tr_noop!("TOUR_DONE_TITLE"), tr_noop!("TOUR_DONE")),
];

/// The template editor's tour.
const TEMPLATE: &[Step] = &[
    step(
        None,
        tr_noop!("TOUR_TEMPLATE_EDITOR_TITLE"),
        tr_noop!("TOUR_TEMPLATE_EDITOR"),
    ),
    step(
        Some(Anchor::TemplateBar),
        tr_noop!("TOUR_TEMPLATE_BAR_TITLE"),
        tr_noop!("TOUR_TEMPLATE_BAR"),
    ),
    step(
        Some(Anchor::Panel(PanelId::TemplateSettings)),
        tr_noop!("TOUR_TEMPLATE_PROPERTIES_TITLE"),
        tr_noop!("TOUR_TEMPLATE_PROPERTIES"),
    ),
    step(
        Some(Anchor::LayerTools),
        tr_noop!("TOUR_ADD_ELEMENTS_TITLE"),
        tr_noop!("TOUR_ADD_ELEMENTS"),
    ),
    step(
        Some(Anchor::Panel(PanelId::Layers)),
        tr_noop!("TOUR_ELEMENTS_TITLE"),
        tr_noop!("TOUR_ELEMENTS"),
    ),
    step(
        Some(Anchor::Panel(PanelId::Properties)),
        tr_noop!("TOUR_PROPERTIES_TITLE"),
        tr_noop!("TOUR_SHAPE_PROPERTIES"),
    ),
    step(
        Some(Anchor::CanvasTools),
        tr_noop!("TOUR_TOOLS_TITLE"),
        tr_noop!("TOUR_TEMPLATE_TOOLS"),
    ),
    step(
        Some(Anchor::Panel(PanelId::TemplateCheck)),
        tr_noop!("TOUR_CHECKLIST_TITLE"),
        tr_noop!("TOUR_CHECKLIST"),
    ),
    step(
        Some(Anchor::MenuEntry(Command::Save)),
        tr_noop!("TOUR_SAVE_TEMPLATE_TITLE"),
        tr_noop!("TOUR_SAVE_TEMPLATE"),
    ),
];

impl Tour {
    fn steps(self) -> &'static [Step] {
        match self {
            Tour::Artwork => ARTWORK,
            Tour::Template => TEMPLATE,
        }
    }
}

/// A tour being taken, at one of its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    tour: Tour,
    step: usize,
}

impl Running {
    /// `tour`, from its first step.
    pub fn new(tour: Tour) -> Self {
        Self { tour, step: 0 }
    }

    pub fn tour(self) -> Tour {
        self.tour
    }

    /// Which step it is at, from 0.
    pub fn step(self) -> usize {
        self.step
    }

    /// What the step asks the user to do, if anything: once the app sees it done, it
    /// calls [Self::advance].
    pub fn goal(self) -> Option<Goal> {
        self.tour.steps().get(self.step)?.goal
    }

    /// The File menu entry the step is about: the app opens the menu for it.
    pub fn menu_entry(self) -> Option<Command> {
        match self.tour.steps().get(self.step)?.anchor? {
            Anchor::MenuEntry(command) => Some(command),
            _ => None,
        }
    }

    /// To the next step, the step's goal done. Not past the last.
    pub fn advance(&mut self) {
        self.step = (self.step + 1).min(self.tour.steps().len() - 1);
    }

    /// The panel the step is about, or holding what it is about (the Layers panel for
    /// its toolbar), to open and unfold while the step is shown.
    pub fn panel(self) -> Option<PanelId> {
        match self.tour.steps().get(self.step)?.anchor? {
            Anchor::Panel(id) => Some(id),
            Anchor::LayerTools | Anchor::AddShape => Some(PanelId::Layers),
            Anchor::TemplatePicker => Some(PanelId::Template),
            Anchor::AddVariable | Anchor::VariableValue => Some(PanelId::Variables),
            Anchor::Effects | Anchor::SizeField => Some(PanelId::Properties),
            _ => None,
        }
    }
}

/// Where each part of the window was drawn, on which frame, and on which layer when it
/// floats over the others (a floating panel).
#[derive(Clone, Default)]
struct Anchors(HashMap<Anchor, (Rect, u64, Option<LayerId>)>);

fn anchors_id() -> Id {
    Id::unique("tour_anchors")
}

/// Says that `anchor` was drawn at `rect` this frame, for a step about it.
pub fn mark(ctx: &Context, anchor: Anchor, rect: Rect) {
    store(ctx, anchor, rect, None);
}

/// As [mark], for a part drawn on a layer of its own over the others (a floating panel),
/// raised above the shade while a step is about it.
pub fn mark_on(ctx: &Context, anchor: Anchor, rect: Rect, layer: LayerId) {
    store(ctx, anchor, rect, Some(layer));
}

fn store(ctx: &Context, anchor: Anchor, rect: Rect, layer: Option<LayerId>) {
    if !rect.is_positive() {
        return;
    }
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let anchors = d.get_temp_mut_or_default::<Anchors>(anchors_id());
        anchors.0.insert(anchor, (rect, frame, layer));
    });
}

/// As [mark], for a part of a panel that scrolls (a section of Properties): cut to what
/// is in sight, and scrolled into view (to the middle) once, when a step about it begins.
pub fn mark_scrolled(ui: &egui::Ui, anchor: Anchor, rect: Rect) {
    let ctx = ui.ctx();
    let id = current_id();
    if let Some(current) = ctx.data(|d| d.get_temp::<Current>(id))
        && current.anchor == Some(anchor)
        && !current.scrolled
    {
        ui.scroll_to_rect(rect, Some(egui::Align::Center));
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                Current {
                    scrolled: true,
                    ..current
                },
            )
        });
    }
    mark(ctx, anchor, rect.intersect(ui.clip_rect()));
}

/// The step shown last, for [mark_scrolled]: what it is about, and whether that was
/// scrolled into view yet.
#[derive(Clone, Copy, PartialEq)]
struct Current {
    at: (Tour, usize),
    anchor: Option<Anchor>,
    scrolled: bool,
}

fn current_id() -> Id {
    Id::unique("tour_current_step")
}

/// Keeps which step is shown, for [mark_scrolled]; a new one is yet to be scrolled to.
fn set_current(ctx: &Context, running: Running, anchor: Option<Anchor>) {
    let at = (running.tour, running.step);
    ctx.data_mut(|d| {
        let current = d.get_temp::<Current>(current_id());
        if current.is_none_or(|c| c.at != at) {
            let scrolled = false;
            d.insert_temp(
                current_id(),
                Current {
                    at,
                    anchor,
                    scrolled,
                },
            );
        }
    });
}

/// Where `anchor` was drawn this frame, if it was, and its layer when it floats.
fn drawn(ctx: &Context, anchor: Anchor) -> Option<(Rect, Option<LayerId>)> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| {
        d.get_temp::<Anchors>(anchors_id())
            .and_then(|a| a.0.get(&anchor).copied())
    })
    .filter(|&(_, f, _)| f == frame)
    .map(|(rect, _, layer)| (rect, layer))
}

/// What was clicked on the card.
enum Clicked {
    Next,
    Back,
    End,
}

/// The card of `running`'s step, over what the step is about, which it outlines.
/// Called once the window's parts are drawn, so they say where they are. False once the
/// tour is over: finished or ended. Hidden, the tour going on, while a modal dialog is
/// open, or when `hidden` (a window of the app's is: Export, a file browser...).
pub fn show(ctx: &Context, running: &mut Running, hidden: bool) -> bool {
    if hidden || ctx.memory(|m| m.top_modal_layer()).is_some() {
        return true;
    }
    let steps = running.tour.steps();
    let Some(step) = steps.get(running.step) else {
        return false;
    };
    set_current(ctx, *running, step.anchor);
    let drawn = step.anchor.and_then(|a| {
        drawn(ctx, a).or_else(|| match a {
            Anchor::MenuEntry(_) => drawn(ctx, Anchor::MenuBar),
            // A control not drawn: its panel (the panel is opened for the step).
            Anchor::SizeField => drawn(ctx, Anchor::Panel(PanelId::Properties)),
            Anchor::TemplatePicker => drawn(ctx, Anchor::Panel(PanelId::Template)),
            Anchor::AddVariable | Anchor::VariableValue => {
                drawn(ctx, Anchor::Panel(PanelId::Variables))
            }
            Anchor::AddShape => drawn(ctx, Anchor::LayerTools),
            _ => None,
        })
    });
    let layer = drawn.and_then(|(_, layer)| layer);
    // With room around what it shows, clear of the shade too, as far as the window goes.
    let target = drawn.map(|(rect, _)| rect.expand(PADDING).intersect(ctx.content_rect()));
    shade(ctx, target, layer);
    if let Some(rect) = target {
        outline(ctx, rect, layer);
    }
    let id = Id::unique("tour_card");
    // Its size as drawn last; a guess the first time.
    let size = ctx
        .memory(|m| m.area_rect(id))
        .map_or(vec2(WIDTH + 2.0 * f32::from(DIALOG_MARGIN), 180.0), |r| {
            r.size()
        });
    let (at, side) = place(ctx.content_rect(), target, size);
    let last = running.step + 1 == steps.len();
    let mut clicked = None;
    let shown = egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style())
                .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    clicked = card(ui, step, running.step, steps.len());
                });
        });
    if let (Some(target), Some(side)) = (target, side) {
        let r = shown.response;
        arrow(ctx, r.layer_id, r.rect, target, side);
    }
    match clicked {
        Some(Clicked::Next) if last => return false,
        Some(Clicked::Next) => running.step += 1,
        Some(Clicked::Back) => running.step = running.step.saturating_sub(1),
        Some(Clicked::End) => return false,
        None => {}
    }
    true
}

/// The card's contents: how far the tour is, the step's title and text, and its buttons.
fn card(ui: &mut egui::Ui, step: &Step, index: usize, count: usize) -> Option<Clicked> {
    let mut clicked = None;
    let n = index + 1;
    ui.label(
        RichText::new(tr!("TOUR_STEP", n = n, count = count))
            .small()
            .weak(),
    );
    ui.label(RichText::new(translate(step.title)).strong().size(15.0));
    ui.add_space(2.0);
    ui.add(Label::new(translate(step.text)).wrap());
    ui.add_space(10.0);
    let last = n == count;
    crate::app::dialog_button_row(ui, |ui| {
        // A step asking for something goes on by itself once it's done: its button
        // skips it.
        let next = match (last, step.goal) {
            (true, _) => tr!("TOUR_FINISH"),
            (false, Some(_)) => tr!("TOUR_SKIP"),
            (false, None) => tr!("TOUR_NEXT"),
        };
        if ui.button(next).clicked() {
            clicked = Some(Clicked::Next);
        }
        if index > 0 && ui.button(tr!("TOUR_BACK")).clicked() {
            clicked = Some(Clicked::Back);
        }
        if !last {
            crate::app::at_left_edge(ui, |ui| {
                if ui.button(tr!("TOUR_END")).clicked() {
                    clicked = Some(Clicked::End);
                }
            });
        }
    });
    clicked
}

/// Shades the window but `hole` (all of it without one), over the panels and the
/// canvas, under the menus, dialogs and toasts; the shade takes the clicks, so only
/// what is in the hole can be used. `raise`, the layer of what is in the hole when it
/// floats, stays above it.
fn shade(ctx: &Context, hole: Option<Rect>, raise: Option<LayerId>) {
    let screen = ctx.content_rect();
    for (k, rect) in around(screen, hole).into_iter().enumerate() {
        if !rect.is_positive() {
            continue;
        }
        let id = Id::unique(("tour_shade", k));
        egui::Area::new(id)
            .order(Order::Middle)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0.0, SHADE);
            });
        ctx.move_to_top(LayerId::new(Order::Middle, id));
    }
    if let Some(layer) = raise {
        ctx.move_to_top(layer);
    }
}

/// The parts of `screen` around `hole`: above it, below it, left and right of it (some
/// empty when it touches an edge); all of it without one.
fn around(screen: Rect, hole: Option<Rect>) -> Vec<Rect> {
    let Some(h) = hole.map(|h| h.intersect(screen)) else {
        return vec![screen];
    };
    vec![
        Rect::from_min_max(screen.min, pos2(screen.right(), h.top())),
        Rect::from_min_max(pos2(screen.left(), h.bottom()), screen.max),
        Rect::from_min_max(pos2(screen.left(), h.top()), pos2(h.left(), h.bottom())),
        Rect::from_min_max(pos2(h.right(), h.top()), pos2(screen.right(), h.bottom())),
    ]
}

/// Outlines `rect`, inside its edge so the window's edge doesn't cut it, in the
/// selection color: on the shade's layer, above it, so the menus and popups opened from
/// what it outlines cover it; above `layer`, that of what it outlines, when that is a
/// menu or a popup.
fn outline(ctx: &Context, rect: Rect, layer: Option<LayerId>) {
    let order = match layer {
        Some(l) if l.order == Order::Foreground => Order::Foreground,
        _ => Order::Middle,
    };
    let rect = rect.intersect(ctx.content_rect());
    let color = ctx.global_style().visuals.selection.bg_fill;
    let id = Id::unique("tour_outline");
    egui::Area::new(id)
        .order(order)
        .fixed_pos(rect.min)
        .constrain(false)
        .interactable(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            ui.painter().rect_stroke(
                rect,
                crate::ui::tokens::RADIUS,
                Stroke::new(crate::ui::tokens::STROKE_BOLD, color),
                egui::StrokeKind::Inside,
            );
        });
    ctx.move_to_top(LayerId::new(order, id));
}

/// Where a card of `size` goes in `screen`: beside `target` on the first side with
/// room for it (right, left, below, above), centered on its middle as far as the window
/// lets it; inside it, at its bottom, when it leaves no room around it (the
/// canvas); in the middle of the window without a target.
fn place(screen: Rect, target: Option<Rect>, size: Vec2) -> (Pos2, Option<Side>) {
    let room = screen.shrink(GAP);
    let clamp = |p: Pos2| {
        pos2(
            p.x.min(room.right() - size.x).max(room.left()),
            p.y.min(room.bottom() - size.y).max(room.top()),
        )
    };
    let Some(t) = target else {
        return (clamp(screen.center() - size / 2.0), None);
    };
    let beside = |p, side| (clamp(p), Some(side));
    // Centered on the target's middle, so the arrow is in the middle of the card's edge,
    // unless the window's edge pushes the card aside.
    let middle = t.center() - size / 2.0;
    if t.right() + GAP + size.x <= room.right() {
        return beside(pos2(t.right() + GAP, middle.y), Side::Right);
    }
    if t.left() - GAP - size.x >= room.left() {
        return beside(pos2(t.left() - GAP - size.x, middle.y), Side::Left);
    }
    if t.bottom() + GAP + size.y <= room.bottom() {
        return beside(pos2(middle.x, t.bottom() + GAP), Side::Below);
    }
    if t.top() - GAP - size.y >= room.top() {
        return beside(pos2(middle.x, t.top() - GAP - size.y), Side::Above);
    }
    let inside = pos2(t.center().x - size.x / 2.0, t.bottom() - GAP - size.y);
    (clamp(inside), None)
}

/// Which side of what a step is about its card is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Right,
    Left,
    Below,
    Above,
}

/// The arrow from `card`, on `side` of `target`, to it: a triangle out of the card's
/// edge facing it, in the card's fill and border, pointing at the middle of `target`'s
/// facing edge as far as the card's rounded corners let it; its tip `ARROW` out, short
/// of `target` by what is left of `GAP`.
fn arrow_points(card: Rect, target: Rect, side: Side) -> [Pos2; 3] {
    let reach = ARROW_HALF + crate::ui::tokens::RADIUS * 2.0;
    let y = target.center().y.clamp(
        card.top() + reach,
        (card.bottom() - reach).max(card.top() + reach),
    );
    let x = target.center().x.clamp(
        card.left() + reach,
        (card.right() - reach).max(card.left() + reach),
    );
    match side {
        Side::Right => [
            pos2(card.left() - ARROW, y),
            pos2(card.left(), y - ARROW_HALF),
            pos2(card.left(), y + ARROW_HALF),
        ],
        Side::Left => [
            pos2(card.right() + ARROW, y),
            pos2(card.right(), y - ARROW_HALF),
            pos2(card.right(), y + ARROW_HALF),
        ],
        Side::Below => [
            pos2(x, card.top() - ARROW),
            pos2(x - ARROW_HALF, card.top()),
            pos2(x + ARROW_HALF, card.top()),
        ],
        Side::Above => [
            pos2(x, card.bottom() + ARROW),
            pos2(x - ARROW_HALF, card.bottom()),
            pos2(x + ARROW_HALF, card.bottom()),
        ],
    }
}

/// Draws the arrow of [arrow_points] on the card's layer: filled as the card, over its
/// border where they meet, the two sides out of it bordered as the card is.
fn arrow(ctx: &Context, layer: LayerId, card: Rect, target: Rect, side: Side) {
    let [tip, a, b] = arrow_points(card, target, side);
    let style = ctx.global_style();
    let fill = style.visuals.window_fill;
    let stroke = style.visuals.window_stroke;
    let painter = ctx.layer_painter(layer);
    // Its base a pixel into the card, so the card's border doesn't show across it.
    let inward = (card.center() - tip).normalized() * stroke.width.max(1.0);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, a + inward, b + inward],
        fill,
        Stroke::NONE,
    ));
    painter.line_segment([a, tip], stroke);
    painter.line_segment([tip, b], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0));
    const CARD: Vec2 = vec2(340.0, 160.0);

    fn card_at(target: Option<Rect>) -> Rect {
        Rect::from_min_size(place(SCREEN, target, CARD).0, CARD)
    }

    #[test]
    fn the_arrow_points_from_the_card_to_what_it_is_about() {
        // A panel docked left, the card right of it: out of the card's left edge, at the
        // panel's middle height, its tip short of the panel.
        let panel = Rect::from_min_max(pos2(0.0, 30.0), pos2(280.0, 400.0));
        let (at, side) = place(SCREEN, Some(panel), CARD);
        assert_eq!(side, Some(Side::Right));
        let card = Rect::from_min_size(at, CARD);
        let [tip, a, b] = arrow_points(card, panel, Side::Right);
        assert!(tip.x > panel.right() && tip.x < card.left());
        assert_eq!((a.x, b.x), (card.left(), card.left()));
        // In the middle of the card's edge, the card being centered on the panel.
        assert_eq!(tip.y, card.center().y);
        // A panel high on the window: the card pushed down, the arrow up its edge.
        let high = Rect::from_min_max(pos2(0.0, 0.0), pos2(280.0, 60.0));
        let (at, _) = place(SCREEN, Some(high), CARD);
        let card = Rect::from_min_size(at, CARD);
        let [tip, ..] = arrow_points(card, high, Side::Right);
        assert!(tip.y < card.center().y && tip.y >= card.top());
        // The menu bar, the card below it: up out of its top edge.
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
        let (at, side) = place(SCREEN, Some(bar), CARD);
        assert_eq!(side, Some(Side::Below));
        let [tip, ..] = arrow_points(Rect::from_min_size(at, CARD), bar, Side::Below);
        assert!(tip.y > bar.bottom() && tip.y < at.y);
        // Inside the canvas, or without a target: no arrow.
        let canvas = Rect::from_min_max(pos2(200.0, 30.0), pos2(1000.0, 780.0));
        assert_eq!(place(SCREEN, Some(canvas), CARD).1, None);
        assert_eq!(place(SCREEN, None, CARD).1, None);
    }

    #[test]
    fn a_card_goes_beside_what_it_is_about_and_stays_in_the_window() {
        // A panel docked left: right of it, centered on its middle.
        let left = Rect::from_min_max(pos2(0.0, 30.0), pos2(280.0, 400.0));
        let card = card_at(Some(left));
        assert_eq!(card.left(), 280.0 + GAP);
        assert_eq!(card.center().y, left.center().y);
        // Docked right: left of it.
        let right = Rect::from_min_max(pos2(920.0, 30.0), pos2(1200.0, 400.0));
        assert_eq!(card_at(Some(right)).max.x, 920.0 - GAP);
        // The menu bar, across the window: below it.
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
        assert_eq!(card_at(Some(bar)).min.y, 24.0 + GAP);
        // The canvas, leaving no room around it: inside it, at its bottom.
        let canvas = Rect::from_min_max(pos2(200.0, 30.0), pos2(1000.0, 780.0));
        let card = card_at(Some(canvas));
        assert!(canvas.contains_rect(card), "{card:?}");
        assert_eq!(card.max.y, 780.0 - GAP);
        // No target: in the middle.
        assert_eq!(card_at(None).center(), SCREEN.center());
        // A panel low on the window: moved up into it.
        let low = Rect::from_min_max(pos2(0.0, 700.0), pos2(280.0, 790.0));
        let card = card_at(Some(low));
        assert!(SCREEN.shrink(GAP).contains_rect(card), "{card:?}");
    }

    #[test]
    fn the_shade_covers_all_but_the_hole() {
        let hole = Rect::from_min_max(pos2(100.0, 50.0), pos2(400.0, 300.0));
        let parts = around(SCREEN, Some(hole));
        let area: f32 = parts.iter().map(|r| r.area()).sum();
        assert_eq!(area, SCREEN.area() - hole.area());
        assert!(parts.iter().all(|r| !r.intersects(hole.shrink(0.5))));
        assert_eq!(around(SCREEN, None), vec![SCREEN]);
    }

    #[test]
    fn a_step_about_a_control_opens_its_panel() {
        let at = |anchor| Running {
            tour: Tour::Artwork,
            step: ARTWORK
                .iter()
                .position(|s| s.anchor == Some(anchor))
                .unwrap(),
        };
        assert_eq!(at(Anchor::AddShape).panel(), Some(PanelId::Layers));
        assert_eq!(at(Anchor::AddVariable).panel(), Some(PanelId::Variables));
        assert_eq!(at(Anchor::TemplatePicker).panel(), Some(PanelId::Template));
        assert_eq!(at(Anchor::SizeField).panel(), Some(PanelId::Properties));
        assert_eq!(at(Anchor::Canvas).panel(), None);
    }

    #[test]
    fn every_step_has_its_texts() {
        for tour in [Tour::Artwork, Tour::Template] {
            for s in tour.steps() {
                assert!(s.title.starts_with("TOUR_") && s.text.starts_with("TOUR_"));
            }
        }
    }

    /// Clicks the button `text` of the card shown for `running`.
    fn click(ctx: &Context, running: &mut Running, text: &str) -> bool {
        let mut on = true;
        let mut run = |events: Vec<egui::Event>, running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                events,
                ..Default::default()
            };
            let mut shapes = Vec::new();
            let mut out = ctx.run_ui(input, |ui| on = show(ui.ctx(), running, false));
            out.textures_delta.clear();
            for c in out.shapes {
                if let egui::Shape::Text(t) = c.shape {
                    shapes.push((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0));
                }
            }
            shapes
        };
        run(vec![], running);
        let texts = run(vec![], running);
        let at = texts
            .iter()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("{text:?} not in {texts:?}"))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run(vec![egui::Event::PointerMoved(at), button(true)], running);
        run(vec![button(false)], running);
        on
    }

    /// Draws a step's card in both themes to the PNG named by `TOUR_PREVIEW`, to look at
    /// it: `TOUR_PREVIEW=out.png cargo test tour_preview -- --ignored`.
    #[test]
    #[ignore]
    fn tour_preview() {
        let Ok(path) = std::env::var("TOUR_PREVIEW") else {
            return;
        };
        crate::ui::preview::render(&path, vec2(440.0, 260.0), |ui| {
            // A panel at the left, the card right of it, its arrow pointing at it.
            let panel = Rect::from_min_size(ui.max_rect().min, vec2(40.0, 120.0));
            ui.painter()
                .rect_filled(panel, 0.0, ui.visuals().faint_bg_color);
            ui.add_space(0.0);
            ui.horizontal(|ui| {
                ui.add_space(40.0 + GAP);
                let card = egui::Frame::window(ui.style())
                    .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        ui.vertical(|ui| card(ui, &ARTWORK[5], 5, ARTWORK.len()));
                    })
                    .response
                    .rect;
                arrow(ui.ctx(), ui.layer_id(), card, panel, Side::Right);
            });
        });
    }

    #[test]
    fn next_and_back_go_through_the_steps_and_end_tour_ends_it() {
        let ctx = Context::default();
        let mut running = Running::new(Tour::Template);
        assert!(click(&ctx, &mut running, tr!("TOUR_NEXT")));
        assert!(click(&ctx, &mut running, tr!("TOUR_NEXT")));
        assert_eq!(running.step, 2);
        assert!(click(&ctx, &mut running, tr!("TOUR_BACK")));
        assert_eq!(running.step, 1);
        assert!(!click(&ctx, &mut running, tr!("TOUR_END")));
        // The last step finishes it.
        let mut running = Running {
            tour: Tour::Template,
            step: TEMPLATE.len() - 1,
        };
        assert!(!click(&ctx, &mut running, tr!("TOUR_FINISH")));
    }

    #[test]
    fn a_step_about_a_control_scrolls_to_it_outlines_it_and_points_at_it() {
        let ctx = Context::default();
        let effects = |s: &Step| s.anchor == Some(Anchor::Effects);
        let mut running = Running {
            tour: Tour::Artwork,
            step: ARTWORK.iter().position(effects).unwrap(),
        };
        // A long panel at the left, Effects far down it, out of sight at first.
        let frame = |running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            };
            let mut at = Rect::NOTHING;
            let mut out = ctx.run_ui(input, |ui| {
                egui::Panel::left("panel").exact_size(300.0).show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(2000.0);
                        let r = ui.label("Effects").rect;
                        mark_scrolled(ui, Anchor::Effects, r);
                        at = r;
                    });
                });
                show(ui.ctx(), running, false);
            });
            out.textures_delta.clear();
            at
        };
        // The scroll is animated over a few frames.
        for _ in 0..60 {
            frame(&mut running);
        }
        // Scrolled into view, then drawn where it is: outlined, the card beside it.
        let at = frame(&mut running);
        assert!(SCREEN.contains_rect(at), "{at:?}");
        // Not scrolled to again once the user scrolls on.
        let current = ctx.data(|d| d.get_temp::<Current>(current_id())).unwrap();
        assert!(current.scrolled);
    }

    #[test]
    fn a_step_about_a_menu_entry_is_outlined_over_the_menu() {
        let ctx = Context::default();
        let save = |s: &Step| s.anchor == Some(Anchor::MenuEntry(Command::Save));
        let mut running = Running {
            tour: Tour::Artwork,
            step: ARTWORK.iter().position(save).unwrap(),
        };
        let frame = |open: bool, running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
                mark(ui.ctx(), Anchor::MenuBar, bar);
                if open {
                    let menu = LayerId::new(Order::Foreground, Id::unique("menu"));
                    let entry = Rect::from_min_size(pos2(0.0, 30.0), vec2(160.0, 20.0));
                    mark_on(ui.ctx(), Anchor::MenuEntry(Command::Save), entry, menu);
                }
                assert!(show(ui.ctx(), running, false));
            });
            out.textures_delta.clear();
        };
        // The menu not open yet: the menu bar; open: its entry.
        frame(false, &mut running);
        frame(true, &mut running);
        let outline = LayerId::new(Order::Foreground, Id::unique("tour_outline"));
        assert!(ctx.memory(|m| m.layer_ids().any(|l| l == outline)));
        // Hidden while a window of the app's is open: shown again after.
        let input = egui::RawInput::default();
        let _ = ctx.run_ui(input, |ui| assert!(show(ui.ctx(), &mut running, true)));
    }

    #[test]
    fn the_arrow_leaves_each_side_of_the_card_toward_the_target() {
        let card = Rect::from_min_size(pos2(400.0, 300.0), CARD);
        let target = Rect::from_center_size(card.center(), vec2(10.0, 10.0));
        let [tip, ..] = arrow_points(card, target, Side::Left);
        assert!(tip.x > card.right());
        let [tip, ..] = arrow_points(card, target, Side::Above);
        assert!(tip.y > card.bottom());
    }
}
