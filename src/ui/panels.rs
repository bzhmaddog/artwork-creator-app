//! Where the panels go: docked on the left or right of the window in any order, floating
//! over the canvas, or each in a window of its own (to put it on another screen). The
//! layout is kept between sessions.
//!
//! A panel is moved by dragging its title: onto a side to dock it there (a line shows
//! where it goes among the panels of that side), anywhere else to float it. Its menu (the
//! button at the right of its title) docks it, floats it, opens it in its own window or
//! hides it; View > Panels shows hidden panels again and resets the layout. A docked panel
//! is folded or takes the height its contents need, and the side scrolls as a whole, but for
//! Properties, the Checklist and Template, which stay in place above or below what scrolls
//! ([`PanelId::is_static`]); the last two can't be moved ([`PanelId::is_fixed`]).
//!
//! The app draws the panels' contents; this module keeps the layout, draws the titles and
//! handles the drag.

use std::cell::Cell;
use std::collections::HashMap;

use egui::{Color32, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, tr_noop, translate};

/// Key in eframe's storage.
const STORAGE_KEY: &str = "panel_layout";
/// The most a static panel takes of its side's height, title included, beside others.
const MAX_STATIC_SHARE: f32 = 0.5;
/// About the height of a docked panel's title and the line beside it, until it is drawn.
const TITLE_GUESS: f32 = 60.0;
/// Height of the line between two docked panels.
const SEPARATOR: f32 = 9.0;
/// How near the top or bottom of a side a dragged panel scrolls it, and by how much a
/// frame.
const DRAG_SCROLL_ZONE: f32 = 24.0;
const DRAG_SCROLL_STEP: f32 = 8.0;
/// Room between a docked panel's title and its contents.
const BODY_GAP: f32 = crate::ui::tokens::HEADER_GAP;
/// Width of the zone at an empty side that a panel is dropped on to dock it there.
const EDGE_ZONE: f32 = 48.0;
/// Size of a panel floated for the first time.
const FLOAT_SIZE: Vec2 = vec2(320.0, 420.0);
/// The most of the window's width a side takes, dragged or made wide by its contents.
const MAX_SHARE: f32 = 0.4;

/// The panels, each with its title and contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanelId {
    /// The settings of the template being edited: only shown while one is.
    TemplateSettings,
    /// What makes the template being edited invalid: only shown while one is.
    TemplateCheck,
    Template,
    Page,
    View,
    Variables,
    ColorsInUse,
    Layers,
    /// The chat with the AI assistant.
    Assistant,
    Properties,
    /// A panel saved in the layout by an older version and since removed (the
    /// Controller panel, whose template choice is now in the Template panel; the Print
    /// panel, whose settings are in Preferences): its entry is dropped when the layout is
    /// read.
    #[serde(other)]
    Removed,
}

impl PanelId {
    /// In the order of the default layout and of View > Panels. On the left, the template
    /// editor's first (the others hidden while a template is edited, so that it shows
    /// Checklist, Template properties and Variables there), then the artwork editor's;
    /// Layers (Elements) and Properties on the right, in both, with the Assistant between them
    /// once it is shown.
    pub const ALL: [PanelId; 10] = [
        PanelId::TemplateCheck,
        PanelId::TemplateSettings,
        PanelId::Template,
        PanelId::Page,
        PanelId::View,
        PanelId::ColorsInUse,
        PanelId::Variables,
        PanelId::Layers,
        PanelId::Assistant,
        PanelId::Properties,
    ];

    pub fn title(self) -> &'static str {
        // While a template is edited, the Layers panel lists its elements.
        if self == PanelId::Layers && TEMPLATE_EDITING.get() {
            return translate(tr_noop!("ELEMENTS_SECTION"));
        }
        translate(match self {
            PanelId::TemplateSettings => tr_noop!("TEMPLATE_PROPERTIES_TITLE"),
            PanelId::TemplateCheck => tr_noop!("TEMPLATE_CHECK_TITLE"),
            PanelId::Template => tr_noop!("TEMPLATE_SECTION"),
            PanelId::Page => tr_noop!("PAGE_SECTION"),
            PanelId::View => tr_noop!("VIEW_SECTION"),
            PanelId::Variables => tr_noop!("VARIABLES_SECTION"),
            PanelId::ColorsInUse => tr_noop!("COLORS_IN_USE_SECTION"),
            PanelId::Layers => tr_noop!("LAYERS_SECTION"),
            PanelId::Assistant => tr_noop!("ASSISTANT_SECTION"),
            PanelId::Properties => tr_noop!("PROPERTIES_SECTION"),
            PanelId::Removed => return "",
        })
    }

    /// The narrowest width its contents fit in. The layer toolbar and the rows of
    /// Properties need 310 points, the template's settings 300.
    pub fn min_width(self) -> f32 {
        match self {
            PanelId::Layers | PanelId::Assistant | PanelId::Properties => 310.0,
            PanelId::TemplateSettings => 300.0,
            _ => 240.0,
        }
    }

    /// Whether it is shown in the default layout.
    fn default_open(self) -> bool {
        self != PanelId::Assistant
    }

    /// Whether it is folded in the default layout: those seldom needed at first.
    fn default_folded(self) -> bool {
        matches!(
            self,
            PanelId::TemplateSettings | PanelId::View | PanelId::ColorsInUse
        )
    }

    /// The side it is docked on in the default layout.
    fn default_side(self) -> Side {
        match self {
            PanelId::Layers | PanelId::Assistant | PanelId::Properties => Side::Right,
            _ => Side::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Left, Side::Right];

    fn other(self) -> Self {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// Width of the side panel before the user resizes it.
    pub fn default_width(self) -> f32 {
        match self {
            Side::Left => 240.0,
            Side::Right => 320.0,
        }
    }
}

/// Where a panel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Docked(Side),
    /// Over the canvas, in the app's window.
    Floating,
    /// In a window of its own.
    Window,
}

/// Whether a panel was open and folded before the guided tour showed it (see
/// [Layout::reveal]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WasShown {
    open: bool,
    folded: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    id: PanelId,
    place: Place,
    /// Shown, or hidden from View > Panels or its menu.
    open: bool,
    /// Docked, only its title shows.
    folded: bool,
    /// Where it floats over the canvas: x, y, width, height.
    float_rect: Option<[f32; 4]>,
    /// Where its own window is on the screen, frame included.
    window_rect: Option<[f32; 4]>,
}

/// What a dragged panel is dropped on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A side, above the given panel docked there, or below the last one.
    Dock(Side, Option<PanelId>),
    /// Over the canvas, its top-left corner there.
    Float(Pos2),
    /// A window of its own.
    Window,
}

/// What a panel's title does in each place.
#[derive(Clone, Copy, PartialEq)]
pub enum Header {
    /// Folds the panel; dragging it moves the panel to another place.
    Docked,
    /// Dragging it moves the floating panel; dropped on a side, it docks there.
    Floating,
    /// Its own window: only the menu moves it.
    Window,
}

/// A panel being dragged by its title.
#[derive(Clone, Copy, Debug)]
struct Drag {
    id: PanelId,
    /// From the panel's top-left corner to the pointer.
    grab: Vec2,
    /// The panel's size when the drag started, for the outline that follows the pointer.
    size: Vec2,
    from: Place,
}

/// What was measured this frame, to lay out the next one.
struct Frame {
    /// The area the side panels and the canvas share.
    area: Rect,
    /// Each side panel, when shown.
    docks: [Option<Rect>; 2],
    /// Each docked panel, title and contents, top to bottom.
    slots: Vec<(Side, PanelId, Rect)>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            area: Rect::NOTHING,
            docks: [None; 2],
            slots: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Runtime {
    this: Frame,
    last: Frame,
    drag: Option<Drag>,
    /// Floating panels to put at a place on the next frame.
    move_to: HashMap<PanelId, Pos2>,
    /// The rectangle each own window was opened with. The window is then left where
    /// the user puts it: a changed position would move it back.
    spawn: HashMap<PanelId, [f32; 4]>,
    /// Panels left out for now, whether open or not (those that have no use while a
    /// template is edited).
    hidden: Vec<PanelId>,
    /// A template is being edited.
    editing: bool,
    /// Each side's width that its contents were found to need, wider than the panels'
    /// minimum, with the panels docked there then.
    needed: [Option<(Vec<PanelId>, f32)>; 2],
    /// The height each static panel's contents would take without a limit, and its title's.
    natural: HashMap<PanelId, (f32, f32)>,
    /// The height of each side's static panels' titles, and of the lines beside them.
    overhead: [f32; 2],
}

thread_local! {
    /// A template is being edited: set by the app each frame, read by [`PanelId::title`].
    /// Of the UI thread's: tests running at the same time each have their own.
    static TEMPLATE_EDITING: Cell<bool> = const { Cell::new(false) };
}

#[derive(Serialize, Deserialize)]
pub struct Layout {
    /// In order: docked panels are shown top to bottom in this order.
    entries: Vec<Entry>,
    #[serde(skip)]
    runtime: Runtime,
}

impl Default for Layout {
    /// Checklist and Template properties (shown only while a template is edited),
    /// Template, Page, View, Colors in use (hidden while one is) and Variables on the left;
    /// Layers and Properties on the right, the Assistant between them hidden. Template
    /// properties, View and Colors in use folded.
    fn default() -> Self {
        Self {
            entries: PanelId::ALL
                .iter()
                .map(|&id| Entry {
                    id,
                    place: Place::Docked(id.default_side()),
                    open: id.default_open(),
                    folded: id.default_folded(),
                    float_rect: None,
                    window_rect: None,
                })
                .collect(),
            // Until a template is edited.
            runtime: Runtime {
                hidden: vec![PanelId::TemplateSettings, PanelId::TemplateCheck],
                ..Runtime::default()
            },
        }
    }
}

impl Layout {
    /// The layout saved by a previous session, or the default one.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let mut layout: Self = storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default();
        layout.normalize();
        layout
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, self);
    }

    /// Each panel once, those a newer version added in their default place, those it
    /// removed left out.
    fn normalize(&mut self) {
        let mut seen = Vec::new();
        self.entries.retain(|e| {
            let new = e.id != PanelId::Removed && !seen.contains(&e.id);
            seen.push(e.id);
            new
        });
        for (k, e) in Layout::default().entries.into_iter().enumerate() {
            if seen.contains(&e.id) {
                continue;
            }
            // Below the panel before it in the default layout, when that one is where the
            // new one goes; otherwise last.
            let at = k
                .checked_sub(1)
                .and_then(|p| {
                    self.entries
                        .iter()
                        .position(|x| x.id == PanelId::ALL[p] && x.place == e.place)
                })
                .map_or(self.entries.len(), |i| i + 1);
            self.entries.insert(at, e);
        }
        // Moved or hidden in an earlier version.
        for e in &mut self.entries {
            if e.id.is_fixed() {
                e.place = Place::Docked(e.id.default_side());
                e.open = true;
            }
        }
    }

    pub fn reset(&mut self) {
        let runtime = std::mem::take(&mut self.runtime);
        *self = Self {
            runtime,
            ..Self::default()
        };
        self.runtime.spawn.clear();
        self.runtime.move_to.clear();
    }

    fn entry(&self, id: PanelId) -> &Entry {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .expect("every panel has an entry")
    }

    fn entry_mut(&mut self, id: PanelId) -> &mut Entry {
        self.entries
            .iter_mut()
            .find(|e| e.id == id)
            .expect("every panel has an entry")
    }

    fn place(&self, id: PanelId) -> Place {
        self.place_of(self.entry(id))
    }

    /// Where a panel is shown: docked on a side it isn't allowed on for now, on the other
    /// one, its own kept for when it is allowed there again.
    fn place_of(&self, e: &Entry) -> Place {
        match e.place {
            Place::Docked(side) if !self.allows(e.id, side) => Place::Docked(side.other()),
            place => place,
        }
    }

    /// Whether panel `id` may be docked on `side`: while a template is edited, Properties
    /// not on the left, with the Checklist and the template's own properties.
    fn allows(&self, id: PanelId, side: Side) -> bool {
        !(self.runtime.editing && id == PanelId::Properties && side == Side::Left)
    }

    pub fn is_open(&self, id: PanelId) -> bool {
        self.entry(id).open
    }

    /// Says whether a template is being edited, which renames some panels (see
    /// [`PanelId::title`]) and keeps Properties out of the left side ([`Self::allows`]).
    pub fn set_template_editing(&mut self, editing: bool) {
        self.runtime.editing = editing;
        TEMPLATE_EDITING.set(editing);
    }

    /// Leaves out `ids` (shown again with an empty list), keeping whether they are open.
    pub fn set_hidden(&mut self, ids: &[PanelId]) {
        self.runtime.hidden = ids.to_vec();
    }

    /// The panel is shown: open and not left out.
    fn shown(&self, e: &Entry) -> bool {
        e.open && !self.runtime.hidden.contains(&e.id)
    }

    /// Shows or hides panel `id` (a fixed one stays shown).
    pub fn set_open(&mut self, id: PanelId, open: bool) {
        self.entry_mut(id).open = open || id.is_fixed();
    }

    /// Whether panel `id` is folded (one that can't fold never is).
    pub fn is_folded(&self, id: PanelId) -> bool {
        id.folds() && self.entry(id).folded
    }

    /// Opens panel `id` and unfolds it, for the guided tour to show it; how it was, to
    /// put it back with [Self::restore].
    pub fn reveal(&mut self, id: PanelId) -> WasShown {
        let e = self.entry_mut(id);
        let was = WasShown {
            open: e.open,
            folded: e.folded,
        };
        e.open = true;
        e.folded = false;
        was
    }

    /// Puts panel `id` back as it was before [Self::reveal].
    pub fn restore(&mut self, id: PanelId, was: WasShown) {
        let e = self.entry_mut(id);
        e.open = was.open;
        e.folded = was.folded;
    }

    /// The panels shown on a side, top to bottom. The static ones are at the top when they
    /// come before the others, otherwise at the bottom: the others scroll together. The
    /// fixed one is always first.
    pub fn docked(&self, side: Side) -> Vec<PanelId> {
        let mut ids = self.shown_in(Place::Docked(side));
        // One from the other side goes last.
        let moved = |id: PanelId| self.entry(id).place != Place::Docked(side);
        ids.sort_by_key(|&id| (!id.is_fixed(), moved(id)));
        let top = ids.iter().take_while(|id| id.is_static()).count();
        // Stable: each kind keeps its order.
        ids[top..].sort_by_key(|id| id.is_static());
        ids
    }

    /// Puts the entries in the order the panels are shown in (see [`Self::docked`]). One
    /// shown on the other side for now keeps its place in its own.
    fn order_as_shown(&mut self) {
        for side in Side::BOTH {
            let mut shown = self.docked(side);
            shown.retain(|&id| self.entry(id).place == Place::Docked(side));
            let at: Vec<_> = (0..self.entries.len())
                .filter(|&i| shown.contains(&self.entries[i].id))
                .collect();
            for (k, id) in shown.iter().enumerate() {
                let i = self.entries.iter().position(|e| e.id == *id).unwrap();
                self.entries.swap(at[k], i);
            }
        }
    }

    /// The panels shown in `place`, in the order of the entries.
    fn shown_in(&self, place: Place) -> Vec<PanelId> {
        self.entries
            .iter()
            .filter(|e| self.shown(e) && self.place_of(e) == place)
            .map(|e| e.id)
            .collect()
    }

    /// Puts a panel somewhere, and shows it. Not a fixed one, nor on a side it isn't
    /// allowed on.
    pub fn move_to(&mut self, id: PanelId, target: Target) {
        let refused = matches!(target, Target::Dock(side, _) if !self.allows(id, side));
        if id.is_fixed() || refused {
            return;
        }
        self.order_as_shown();
        let i = self.entries.iter().position(|e| e.id == id).unwrap();
        let mut e = self.entries.remove(i);
        e.open = true;
        match target {
            Target::Dock(side, before) => {
                e.place = Place::Docked(side);
                // Above `before`, or below the last panel of that side: also when `before`
                // is from the other side, shown last on this one for now.
                let at = before
                    .and_then(|b| {
                        self.entries
                            .iter()
                            .position(|x| x.id == b && x.place == Place::Docked(side))
                    })
                    .or_else(|| {
                        self.entries
                            .iter()
                            .rposition(|x| x.place == Place::Docked(side))
                            .map(|k| k + 1)
                    })
                    .unwrap_or(self.entries.len());
                self.entries.insert(at, e);
            }
            Target::Float(pos) => {
                e.place = Place::Floating;
                let size = e.float_rect.map_or(FLOAT_SIZE, |r| vec2(r[2], r[3]));
                e.float_rect = Some([pos.x, pos.y, size.x, size.y]);
                self.runtime.move_to.insert(id, pos);
                self.entries.insert(i, e);
            }
            Target::Window => {
                e.place = Place::Window;
                self.runtime.spawn.remove(&id);
                self.entries.insert(i, e);
            }
        }
    }

    /// Starts a frame: what was measured on the last one is used to lay out this one.
    /// `area` is what the side panels and the canvas share.
    pub fn begin_frame(&mut self, area: Rect) {
        let r = &mut self.runtime;
        r.last = std::mem::take(&mut r.this);
        r.this.area = area;
    }

    /// Notes where a side panel was drawn, for drops.
    fn set_dock_rect(&mut self, side: Side, rect: Rect) {
        self.runtime.this.docks[side.index()] = Some(rect);
    }

    /// Notes where a docked panel was drawn, for drops.
    fn set_slot(&mut self, side: Side, id: PanelId, rect: Rect) {
        self.runtime.this.slots.push((side, id, rect));
    }

    /// The floating panel's rectangle to show it at: where it was dragged or dropped,
    /// once (`true`), or where it was last.
    fn float_rect(&mut self, id: PanelId) -> (Rect, bool) {
        let size = self
            .entry(id)
            .float_rect
            .map_or(FLOAT_SIZE, |r| vec2(r[2], r[3]));
        if let Some(p) = self.runtime.move_to.remove(&id) {
            return (Rect::from_min_size(p, size), true);
        }
        let rect = self.entry(id).float_rect.map_or_else(
            || {
                let area = self.runtime.last.area;
                Rect::from_center_size(area.center(), size)
            },
            |r| Rect::from_min_size(pos2(r[0], r[1]), size),
        );
        (rect, false)
    }

    /// Where a floating panel was shown, kept for the next session.
    fn set_float_rect(&mut self, id: PanelId, rect: Rect) {
        self.entry_mut(id).float_rect = Some([rect.min.x, rect.min.y, rect.width(), rect.height()]);
    }

    /// The position and size to open a panel's own window with. They stay the same
    /// while it is open, so the window is not moved back.
    fn window_spawn(&mut self, id: PanelId) -> (Option<Pos2>, Vec2) {
        let saved = self.entry(id).window_rect;
        let fallback = self.entry(id).float_rect;
        let r = *self.runtime.spawn.entry(id).or_insert_with(|| {
            saved
                .or(fallback)
                .unwrap_or([f32::NAN, f32::NAN, FLOAT_SIZE.x, FLOAT_SIZE.y])
        });
        let pos = (r[0].is_finite() && r[1].is_finite()).then(|| pos2(r[0], r[1]));
        (pos, vec2(r[2], r[3]))
    }

    /// Where the user put a panel's own window, kept for the next session.
    fn set_window_rect(&mut self, id: PanelId, outer: Option<Rect>, inner_size: Option<Vec2>) {
        let e = self.entry_mut(id);
        let old = e
            .window_rect
            .unwrap_or([f32::NAN, f32::NAN, FLOAT_SIZE.x, FLOAT_SIZE.y]);
        let pos = outer.map_or([old[0], old[1]], |r| [r.min.x, r.min.y]);
        let size = inner_size.map_or([old[2], old[3]], |s| [s.x, s.y]);
        e.window_rect = Some([pos[0], pos[1], size[0], size[1]]);
    }

    /// The panel's title row: a fold arrow when docked, the title (dragged to move the
    /// panel), its menu and, outside the sides, a button to hide it. After the arrow, a fixed
    /// panel may have a title of its own (see [`Contents::title`]).
    fn header(
        &mut self,
        ui: &mut Ui,
        app: &mut dyn Contents,
        id: PanelId,
        kind: Header,
        panel_rect: Rect,
    ) {
        let multi = !ui.ctx().embed_viewports();
        ui.horizontal(|ui| {
            if kind == Header::Docked && id.folds() {
                let folded = self.is_folded(id);
                if fold_arrow(ui, folded).clicked() {
                    self.entry_mut(id).folded = !folded;
                }
            }
            if id.is_fixed()
                && let Some(clicked) = app.title(ui, id)
            {
                if clicked && id.folds() {
                    let e = self.entry_mut(id);
                    e.folded = !e.folded;
                }
                return;
            }
            let movable = kind != Header::Window && !id.is_fixed();
            let folds = kind == Header::Docked && id.folds();
            let sense = match (movable, folds) {
                (true, _) => Sense::click_and_drag(),
                (false, true) => Sense::click(),
                (false, false) => Sense::hover(),
            };
            let right = 2.0 * (ICON + ui.spacing().item_spacing.x);
            let width = (ui.available_width() - right).max(0.0);
            let title = egui::RichText::new(id.title()).heading();
            let galley = egui::WidgetText::from(title).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                width,
                egui::TextStyle::Heading,
            );
            let (rect, r) = ui.allocate_exact_size(vec2(width, galley.size().y), sense);
            ui.painter()
                .galley(rect.left_top(), galley, ui.visuals().text_color());
            // As on the sections inside the panels, a click on the title folds it.
            if folds && r.clicked() {
                let e = self.entry_mut(id);
                e.folded = !e.folded;
            }
            if movable {
                let r = r.on_hover_text(tr!("PANEL_DRAG_HINT"));
                if r.hovered() && !r.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                self.title_drag(ui, id, kind, &r, panel_rect);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kind != Header::Docked && close_button(ui).clicked() {
                    self.set_open(id, false);
                }
                // Nothing to choose for a fixed panel.
                if !id.is_fixed() {
                    let menu = menu_button(ui);
                    egui::Popup::menu(&menu).show(|ui| self.panel_menu(ui, id, multi));
                }
            });
        });
    }

    /// Dock left / Dock right / Float / Own window / Hide.
    fn panel_menu(&mut self, ui: &mut Ui, id: PanelId, multi: bool) {
        let place = self.place(id);
        let item = |ui: &mut Ui, enabled: bool, key: &str| {
            ui.add_enabled(enabled, egui::Button::new(translate(key)))
                .clicked()
        };
        let mut target = None;
        if item(
            ui,
            place != Place::Docked(Side::Left) && self.allows(id, Side::Left),
            tr_noop!("DOCK_PANEL_LEFT"),
        ) {
            target = Some(Target::Dock(Side::Left, None));
        }
        if item(
            ui,
            place != Place::Docked(Side::Right),
            tr_noop!("DOCK_PANEL_RIGHT"),
        ) {
            target = Some(Target::Dock(Side::Right, None));
        }
        if item(ui, place != Place::Floating, tr_noop!("FLOAT_PANEL")) {
            let area = self.runtime.last.area;
            let size = self
                .entry(id)
                .float_rect
                .map_or(FLOAT_SIZE, |r| vec2(r[2], r[3]));
            target = Some(Target::Float(area.center() - size / 2.0));
        }
        // Only where the platform can open more windows.
        if multi && item(ui, place != Place::Window, tr_noop!("PANEL_OWN_WINDOW")) {
            target = Some(Target::Window);
        }
        ui.separator();
        if item(ui, true, tr_noop!("HIDE_PANEL")) {
            self.set_open(id, false);
        }
        if let Some(t) = target {
            self.move_to(id, t);
            ui.ctx().request_repaint();
        }
    }

    /// Starts, follows and ends a drag of a panel's title.
    fn title_drag(&mut self, ui: &Ui, id: PanelId, kind: Header, r: &Response, panel_rect: Rect) {
        let ctx = ui.ctx();
        // From where the button was pressed: the drag starts once the pointer has moved.
        if r.drag_started()
            && let Some(p) = ctx.input(|i| i.pointer.press_origin())
        {
            self.runtime.drag = Some(Drag {
                id,
                grab: p - panel_rect.min,
                size: panel_rect.size(),
                from: self.place(id),
            });
        }
        let Some(drag) = self.runtime.drag.filter(|d| d.id == id) else {
            return;
        };
        if r.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            // A floating panel moves with the pointer.
            if kind == Header::Floating
                && let Some(p) = ctx.pointer_interact_pos()
            {
                self.runtime.move_to.insert(id, p - drag.grab);
            }
        }
    }

    /// Where a panel dropped at `p` goes: a side when over it (or over the zone at an
    /// empty side's edge), above the panel whose middle is below `p`.
    pub fn drop_target(&self, p: Pos2) -> Option<(Side, Option<PanelId>, f32)> {
        let last = &self.runtime.last;
        for side in Side::BOTH {
            let zone = last.docks[side.index()].unwrap_or_else(|| edge_zone(last.area, side));
            if !zone.contains(p) {
                continue;
            }
            let slots: Vec<_> = last.slots.iter().filter(|(s, ..)| *s == side).collect();
            let top = slots.iter().take_while(|(_, id, _)| id.is_static()).count();
            let (above, rest) = slots.split_at(top);
            let end = rest.iter().take_while(|(_, id, _)| !id.is_static()).count();
            let (scrolled, below) = rest.split_at(end);
            // The part of the side that scrolls, between the static panels.
            let mut view = zone;
            if let Some((_, _, r)) = above.last() {
                view.min.y = r.bottom().min(zone.bottom());
            }
            if let Some((_, _, r)) = below.first() {
                view.max.y = r.top().max(view.top());
            }
            let under = |slots: &[&(Side, PanelId, Rect)]| {
                let slot = slots.iter().find(|(_, _, r)| r.center().y > p.y);
                slot.map(|(_, id, r)| (*id, r.top()))
            };
            let first = |slots: &[&(Side, PanelId, Rect)]| slots.first().map(|(_, id, _)| *id);
            let bottom =
                |slots: &[&(Side, PanelId, Rect)]| slots.last().map(|(_, _, r)| r.bottom());
            let (before, y) = if self.runtime.drag.is_some_and(|d| d.id.is_static()) {
                // With the static panels above the others or those below, whichever is
                // nearer.
                let shown = scrolled
                    .iter()
                    .fold(Rect::NOTHING, |a, (_, _, r)| a.union(*r))
                    .intersect(view);
                if scrolled.is_empty() || p.y < shown.center().y {
                    // Below the fixed panel.
                    let fixed = above.iter().take_while(|(_, id, _)| id.is_fixed()).count();
                    under(&above[fixed..])
                        .map_or((first(scrolled), view.top()), |(id, y)| (Some(id), y))
                } else {
                    let end = bottom(below).or(bottom(scrolled)).unwrap_or(view.top());
                    under(below).map_or((None, end), |(id, y)| (Some(id), y))
                }
            } else if p.y < view.top() {
                (first(rest), view.top())
            } else {
                // In sight, on a side scrolled past it.
                under(scrolled).filter(|_| p.y < view.bottom()).map_or_else(
                    || (first(below), bottom(scrolled).unwrap_or(view.top())),
                    |(id, y)| (Some(id), y),
                )
            };
            return Some((side, before, y.clamp(zone.top(), zone.bottom())));
        }
        None
    }

    /// While a panel is dragged: the drop zones, the line where it would be docked or
    /// the outline of where it would float. Drops it when the button is released. Call
    /// once a frame, after the panels.
    pub fn drag_overlay(&mut self, ctx: &egui::Context) {
        let Some(drag) = self.runtime.drag else {
            return;
        };
        let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let target = self.drop_target(p);
        // Over a side it can't be docked on, it stays where it is.
        let refused = target.is_some_and(|(side, ..)| !self.allows(drag.id, side));
        if refused {
            ctx.set_cursor_icon(egui::CursorIcon::NotAllowed);
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("panel_drop"),
        ));
        let visuals = ctx.global_style().visuals.clone();
        let accent = visuals.selection.stroke.color;
        let fill = accent.gamma_multiply(0.15);
        let last = &self.runtime.last;
        // Zones at the sides with no panel.
        for side in Side::BOTH {
            if last.docks[side.index()].is_none() && self.allows(drag.id, side) {
                let zone = edge_zone(last.area, side);
                let over = target.is_some_and(|t| t.0 == side);
                painter.rect_filled(
                    zone,
                    0.0,
                    if over { fill } else { fill.gamma_multiply(0.5) },
                );
                painter.rect_stroke(
                    zone,
                    0.0,
                    Stroke::new(1.0, accent),
                    egui::StrokeKind::Inside,
                );
            }
        }
        match target {
            _ if refused => {}
            Some((side, _, y)) => {
                let zone = last.docks[side.index()].unwrap_or_else(|| edge_zone(last.area, side));
                painter.rect_filled(zone, 0.0, fill);
                painter.hline(zone.x_range(), y, Stroke::new(3.0, accent));
            }
            // A docked panel would float here.
            None if drag.from != Place::Floating => {
                let rect = Rect::from_min_size(p - drag.grab, drag.size.min(FLOAT_SIZE));
                painter.rect_filled(rect, 4.0, fill);
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(crate::ui::tokens::STROKE, accent),
                    egui::StrokeKind::Inside,
                );
            }
            None => {}
        }
        if ctx.input(|i| !i.pointer.primary_down()) {
            self.runtime.drag = None;
            match target {
                _ if refused => {}
                Some((side, before, _)) => {
                    if before != Some(drag.id) {
                        self.move_to(drag.id, Target::Dock(side, before));
                    }
                }
                None if drag.from != Place::Floating => {
                    self.move_to(drag.id, Target::Float(p - drag.grab));
                }
                None => {}
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint();
        }
    }
}

/// What the app puts in the panels.
pub trait Contents {
    /// Draws a panel's contents. A panel that scrolls on its own (see
    /// [`PanelId::scrolls_itself`]) fits in the height `ui` has, unlimited when docked.
    fn contents(&mut self, ui: &mut Ui, id: PanelId);

    /// Draws a fixed panel's own title, with its buttons, in the row `ui`: whether it was
    /// clicked, to fold the panel; `None`, drawing nothing, for the usual title.
    fn title(&mut self, _ui: &mut Ui, _id: PanelId) -> Option<bool> {
        None
    }

    /// Called on each frame of a panel's own window, e.g. for keyboard shortcuts.
    fn window_frame(&mut self, _ctx: &egui::Context) {}
}

impl PanelId {
    /// Whether it can be folded when docked: not the Checklist, whose checks must stay in
    /// sight while a template is edited.
    pub fn folds(self) -> bool {
        self != PanelId::TemplateCheck
    }

    /// Always shown at the top of the left side, not to be dragged, put elsewhere nor
    /// hidden: the Checklist, whose errors must not be missed, and Template, whose title is
    /// the project's template (never both: one is for the template editor, the other for
    /// projects). Its title has no menu, and View > Panels leaves it out.
    pub fn is_fixed(self) -> bool {
        matches!(self, PanelId::TemplateCheck | PanelId::Template)
    }

    /// Docked, it stays in place, out of what scrolls, to stay in sight: Properties, about
    /// the element selected in the list or on the canvas, and the fixed ones, about the
    /// template. Its contents scroll on their own when there is no room for them.
    pub fn is_static(self) -> bool {
        self == PanelId::Properties || self.is_fixed()
    }

    /// Outside the sides, its contents have a part that scrolls (the layer list, the
    /// conversation) and one that does not (the toolbar above it, the box under it), so they are
    /// not put in a scroll area.
    pub fn scrolls_itself(self) -> bool {
        matches!(self, PanelId::Layers | PanelId::Assistant)
    }
}

impl Layout {
    /// The contents of a panel floating or in its own window, in the height left there.
    /// They scroll when taller.
    fn contents(&mut self, ui: &mut Ui, app: &mut dyn Contents, id: PanelId) {
        solid_scroll_bars(ui);
        if id.scrolls_itself() {
            app.contents(ui, id);
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("panel", id))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    app.contents(ui, id);
                });
        }
    }

    /// The panels docked on a side, top to bottom, each folded or as high as its contents:
    /// the side scrolls when they don't fit. Nothing when it has none.
    pub fn show_dock(&mut self, ui: &mut Ui, side: Side, app: &mut dyn Contents) {
        let shown = self.docked(side);
        if shown.is_empty() {
            return;
        }
        // The ids keep the widths the side panels had before panels could move.
        let panel = match side {
            Side::Left => egui::Panel::left("settings"),
            Side::Right => egui::Panel::right("layers"),
        };
        // Not narrower than the contents need: they would stick out of it, and leave
        // a gap between the panel and the canvas while it is dragged narrower.
        let needed = match &self.runtime.needed[side.index()] {
            Some((panels, width)) if *panels == shown => *width,
            _ => 0.0,
        };
        // Whatever makes the contents stick out, the side never takes over the window
        // (nor stays that wide from an earlier run).
        let min_width = shown.iter().map(|id| id.min_width()).fold(0.0, f32::max);
        let max_width = (ui.ctx().content_rect().width() * MAX_SHARE).max(min_width);
        let min_width = needed.clamp(min_width, max_width);
        let response = panel
            .resizable(true)
            .default_size(side.default_width())
            .min_size(min_width)
            .max_size(max_width)
            .show(ui, |ui| {
                let width = ui.max_rect().width();
                solid_scroll_bars(ui);
                self.dock_contents(ui, side, app, &shown);
                // The contents stuck out of the panel by more than a pixel.
                ui.min_rect().width() > width + 1.0 / ui.pixels_per_point()
            });
        if response.inner {
            // In whole pixels, so that rounding doesn't widen it a little more each time (less a
            // hair, or a width of 250.00002 pixels would round up to 251).
            let ppp = ui.pixels_per_point();
            let width = (response.response.rect.width() * ppp - 1e-3).ceil() / ppp;
            self.runtime.needed[side.index()] = Some((shown, width));
        }
        self.set_dock_rect(side, response.response.rect);
    }

    /// The panels docked on a side: those that scroll together, and the static ones above
    /// and below them.
    fn dock_contents(
        &mut self,
        ui: &mut Ui,
        side: Side,
        app: &mut dyn Contents,
        shown: &[PanelId],
    ) {
        let i = side.index();
        let (fixed, scrolled): (Vec<PanelId>, Vec<_>) = shown.iter().partition(|id| id.is_static());
        // The height of the static panels' contents, then of what scrolls, from what the
        // static ones needed on the last frame.
        let share = |r: &Runtime, total: f32| {
            let needs = fixed.iter().map(|id| {
                let unknown = (f32::INFINITY, TITLE_GUESS);
                r.natural.get(id).copied().unwrap_or(unknown)
            });
            let drawn = fixed.iter().all(|id| r.natural.contains_key(id));
            let available = if drawn {
                total - r.overhead[i]
            } else {
                total - TITLE_GUESS * fixed.len() as f32
            };
            if scrolled.is_empty() {
                let needs: Vec<f32> = needs.map(|(body, _)| body).collect();
                return share(&needs, available);
            }
            let mut heights: Vec<f32> = needs
                .map(|(body, title)| {
                    let most = (total * MAX_STATIC_SHARE - title).floor();
                    body.min(most).max(0.0)
                })
                .collect();
            heights.push((available - heights.iter().sum::<f32>()).max(0.0));
            heights
        };
        let start = ui.cursor().top();
        let total = ui.available_height();
        let heights = share(&self.runtime, total);
        let mut contents = 0.0;
        let mut k = 0;
        while k < shown.len() {
            if k > 0 {
                separator(ui);
            }
            let id = shown[k];
            if let Some(f) = fixed.iter().position(|x| *x == id) {
                let top = ui.cursor().top();
                let (natural, height) = self.docked_panel(ui, app, side, id, Some(heights[f]));
                let title = ui.cursor().top() - top - height;
                self.runtime.natural.insert(id, (natural, title));
                contents += height;
                k += 1;
                continue;
            }
            // All the height left, so the static panels below are at the bottom of the side.
            let height = if k + scrolled.len() == shown.len() {
                ui.available_height()
            } else {
                heights[fixed.len()]
            };
            let out = egui::ScrollArea::vertical()
                .id_salt("side")
                .max_height(height.max(0.0))
                .min_scrolled_height(0.0)
                .auto_shrink(false)
                .show(ui, |ui| {
                    inside_whole_pixels(ui);
                    for (n, &id) in scrolled.iter().enumerate() {
                        if n > 0 {
                            separator(ui);
                        }
                        self.docked_panel(ui, app, side, id, None);
                    }
                    self.scroll_while_dragging(ui);
                });
            contents += out.inner_rect.height();
            k += scrolled.len();
        }
        self.runtime.overhead[i] = ui.cursor().top() - start - contents;
        // Shared again on the next frame when what they need changed.
        let after = share(&self.runtime, total);
        if !fixed.is_empty() && heights.iter().zip(&after).any(|(a, b)| (a - b).abs() > 0.5) {
            ui.ctx().request_repaint();
        }
    }

    /// A docked panel: its title and, unless folded, its contents, as high as they need, or
    /// scrolling in `height` for a static one. The height they need and the one they got.
    fn docked_panel(
        &mut self,
        ui: &mut Ui,
        app: &mut dyn Contents,
        side: Side,
        id: PanelId,
        height: Option<f32>,
    ) -> (f32, f32) {
        let start = ui.cursor().top();
        // The panel's size is known once drawn: as wide as the side, and a guess at its
        // height for the outline that follows a drag.
        let guess = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 200.0));
        self.header(ui, app, id, Header::Docked, guess);
        let mut heights = (0.0, 0.0);
        if !self.is_folded(id) {
            ui.add_space(BODY_GAP);
            if let Some(height) = height {
                let out = egui::ScrollArea::vertical()
                    .id_salt(("panel", id))
                    .max_height(height)
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        inside_whole_pixels(ui);
                        app.contents(ui, id);
                    });
                // The area shrinks to its contents, but `inner_rect` is as before that.
                let natural = out.content_size.y;
                heights = (natural, out.inner_rect.height().min(natural));
            } else {
                ui.push_id(("panel", id), |ui| {
                    // Inside a scroll area egui still gives the height in sight: it would
                    // scroll on its own in what is left of it.
                    if id.scrolls_itself() {
                        ui.set_max_height(f32::INFINITY);
                    }
                    app.contents(ui, id);
                });
            }
        }
        let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), start..=ui.cursor().top());
        self.set_slot(side, id, rect);
        if id.is_static() {
            crate::ui::tour::mark(ui.ctx(), crate::ui::tour::Anchor::Panel(id), rect);
        } else {
            crate::ui::tour::mark_panel(ui, id, rect);
        }
        heights
    }

    /// Scrolls a side while a panel is dragged near its top or bottom, to drop it among
    /// the panels out of sight.
    fn scroll_while_dragging(&self, ui: &Ui) {
        let view = ui.clip_rect();
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        if self.runtime.drag.is_none() || !view.contains(p) {
            return;
        }
        if p.y < view.top() + DRAG_SCROLL_ZONE {
            ui.scroll_with_delta(vec2(0.0, DRAG_SCROLL_STEP));
        } else if p.y > view.bottom() - DRAG_SCROLL_ZONE {
            ui.scroll_with_delta(vec2(0.0, -DRAG_SCROLL_STEP));
        }
    }

    /// The panels floating over the canvas.
    pub fn show_floating(&mut self, ctx: &egui::Context, app: &mut dyn Contents) {
        for id in self.shown_in(Place::Floating) {
            let (rect, moved) = self.float_rect(id);
            let mut window = egui::Window::new(id.title())
                .id(Id::unique(("floating_panel", id)))
                .title_bar(false)
                .movable(false)
                .resizable(true)
                .min_width(id.min_width())
                .min_height(80.0)
                .default_rect(rect);
            if moved {
                window = window.current_pos(rect.min);
            }
            let shown = window.show(ctx, |ui| {
                let rect = ui.max_rect();
                self.header(ui, app, id, Header::Floating, rect);
                ui.separator();
                self.contents(ui, app, id);
            });
            if let Some(shown) = shown {
                // Kept above the tour's shade while it is about this panel.
                let anchor = crate::ui::tour::Anchor::Panel(id);
                let layer = shown.response.layer_id;
                crate::ui::tour::mark_on(ctx, anchor, shown.response.rect, layer);
                self.set_float_rect(id, shown.response.rect);
            }
        }
    }

    /// The panels in windows of their own. Closing one hides it.
    pub fn show_windows(&mut self, ctx: &egui::Context, app: &mut dyn Contents) {
        for id in self.shown_in(Place::Window) {
            let (pos, size) = self.window_spawn(id);
            let mut builder = egui::ViewportBuilder::default()
                .with_title(format!("{} - Artwork Creator", id.title()))
                .with_inner_size(size)
                .with_min_inner_size([id.min_width(), 120.0]);
            if let Some(pos) = pos {
                builder = builder.with_position(pos);
            }
            let viewport = egui::ViewportId::from_hash_of(("panel_window", id));
            ctx.show_viewport_immediate(viewport, builder, |ui, _class| {
                let ctx = ui.ctx().clone();
                app.window_frame(&ctx);
                egui::CentralPanel::default().show(ui, |ui| {
                    let rect = ui.max_rect();
                    self.header(ui, app, id, Header::Window, rect);
                    ui.separator();
                    self.contents(ui, app, id);
                });
                let (outer, inner, close) = ctx.input(|i| {
                    let v = i.viewport();
                    (
                        v.outer_rect,
                        v.inner_rect.map(|r| r.size()),
                        v.close_requested(),
                    )
                });
                self.set_window_rect(id, outer, inner);
                if close {
                    self.set_open(id, false);
                }
            });
        }
    }
}

/// The scroll bars take room beside the contents while shown, instead of floating over
/// their right edge (egui's default), where they would cover the buttons at the right of
/// the sections' and rows' headers.
fn solid_scroll_bars(ui: &mut Ui) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
}

/// Heights for contents that need `needs`, sharing `available`: what they need when there is
/// room; otherwise the small ones get it, and the others share the rest evenly.
fn share(needs: &[f32], available: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..needs.len()).collect();
    order.sort_by(|&a, &b| needs[a].total_cmp(&needs[b]));
    let mut left = available.max(0.0);
    let mut heights = vec![0.0; needs.len()];
    for (k, &i) in order.iter().enumerate() {
        let even = (left / (needs.len() - k) as f32).floor();
        heights[i] = needs[i].min(even);
        left -= heights[i];
    }
    heights
}

/// Keeps the contents of a side's scroll area inside it: egui rounds the area's edges to
/// whole pixels, so they could stick out of it by part of a pixel; the side would then widen
/// to fit them, on every frame, at a scale such as 1.04 (100 dpi).
fn inside_whole_pixels(ui: &mut Ui) {
    let pixel = 1.0 / ui.pixels_per_point();
    ui.set_width((ui.available_width() - pixel).max(0.0));
}

/// The line between two docked panels.
fn separator(ui: &mut Ui) {
    let size = vec2(ui.available_width(), SEPARATOR);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

/// The zone at the edge of `area` a panel is dropped on to dock it on an empty side.
fn edge_zone(area: Rect, side: Side) -> Rect {
    match side {
        Side::Left => Rect::from_min_max(area.min, pos2(area.left() + EDGE_ZONE, area.bottom())),
        Side::Right => Rect::from_min_max(pos2(area.right() - EDGE_ZONE, area.top()), area.max),
    }
}

const ICON: f32 = crate::ui::tokens::ICON_PANEL;

/// A small flat button, its icon drawn by `paint` in the given color.
fn icon_button(
    ui: &mut Ui,
    tip: &str,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> Response {
    crate::ui::layers::flat_button(ui, vec2(ICON, ICON), true, tip, |p, rect, c| {
        paint(p, rect, c);
    })
}

/// The panel's menu button: three lines (Lucide's menu).
pub(crate) fn menu_button(ui: &mut Ui) -> Response {
    icon_button(ui, tr!("PANEL_MENU_HINT"), |p, r, c| {
        let g = crate::ui::icon::Grid::icon(p, r, c);
        for y in [6.0, 12.0, 18.0] {
            g.line(&[(4.0, y), (20.0, y)]);
        }
    })
}

/// The button hiding a floating panel: a cross.
fn close_button(ui: &mut Ui) -> Response {
    cross_button(ui, tr!("HIDE_PANEL"))
}

/// A cross, to close what it is in, with `tip` as its tooltip.
pub(crate) fn cross_button(ui: &mut Ui, tip: &str) -> Response {
    icon_button(ui, tip, |p, r, c| {
        let g = crate::ui::icon::Grid::icon(p, r, c);
        g.line(&[(6.0, 6.0), (18.0, 18.0)]);
        g.line(&[(18.0, 6.0), (6.0, 18.0)]);
    })
}

/// The arrow folding a docked panel, as on the sections inside the panels.
pub(crate) fn fold_arrow(ui: &mut Ui, folded: bool) -> Response {
    let size = ui.spacing().icon_width;
    let (_, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let openness = if folded { 0.0 } else { 1.0 };
    egui::collapsing_header::paint_default_icon(ui, openness, &r);
    r
}

#[cfg(test)]
impl Layout {
    /// The width of a side as drawn last, for the app's tests.
    pub fn docked_width(&self, side: Side) -> f32 {
        self.runtime.this.docks[side.index()].map_or(0.0, |r| r.width())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checklist_does_not_fold() {
        let mut layout = Layout::default();
        layout.entry_mut(PanelId::TemplateCheck).folded = true;
        layout.entry_mut(PanelId::Layers).folded = true;
        assert!(!layout.is_folded(PanelId::TemplateCheck));
        assert!(layout.is_folded(PanelId::Layers));
    }

    #[test]
    fn default_layout_has_settings_left_and_layers_right() {
        let mut l = Layout::default();
        // The artwork editor.
        l.set_hidden(&[PanelId::TemplateSettings, PanelId::TemplateCheck]);
        assert_eq!(
            l.docked(Side::Left),
            [
                PanelId::Template,
                PanelId::Page,
                PanelId::View,
                PanelId::ColorsInUse,
                PanelId::Variables,
            ]
        );
        assert_eq!(
            l.docked(Side::Right),
            [PanelId::Layers, PanelId::Properties]
        );
        // The template editor.
        let editing = [
            PanelId::Template,
            PanelId::Page,
            PanelId::View,
            PanelId::ColorsInUse,
        ];
        l.set_hidden(&editing);
        assert_eq!(
            l.docked(Side::Left),
            [
                PanelId::TemplateCheck,
                PanelId::TemplateSettings,
                PanelId::Variables,
            ]
        );
        assert_eq!(
            l.docked(Side::Right),
            [PanelId::Layers, PanelId::Properties]
        );
        // Folded: those seldom needed at first.
        let folded: Vec<PanelId> = (PanelId::ALL.into_iter())
            .filter(|&id| l.is_folded(id))
            .collect();
        assert_eq!(
            folded,
            [
                PanelId::TemplateSettings,
                PanelId::View,
                PanelId::ColorsInUse,
            ]
        );
    }

    #[test]
    fn panels_move_between_sides_in_any_order() {
        let mut l = Layout::default();
        l.move_to(
            PanelId::Variables,
            Target::Dock(Side::Right, Some(PanelId::Layers)),
        );
        assert_eq!(
            l.docked(Side::Right),
            [PanelId::Variables, PanelId::Layers, PanelId::Properties]
        );
        // Below the last one that scrolls: Properties stays at the bottom.
        l.move_to(PanelId::Page, Target::Dock(Side::Right, None));
        assert_eq!(
            l.docked(Side::Right),
            [
                PanelId::Variables,
                PanelId::Layers,
                PanelId::Page,
                PanelId::Properties
            ]
        );
        // Within a side.
        l.move_to(
            PanelId::Properties,
            Target::Dock(Side::Right, Some(PanelId::Variables)),
        );
        assert_eq!(
            l.docked(Side::Right),
            [
                PanelId::Properties,
                PanelId::Variables,
                PanelId::Layers,
                PanelId::Page
            ]
        );
        assert_eq!(
            l.docked(Side::Left),
            [PanelId::Template, PanelId::View, PanelId::ColorsInUse]
        );
        // The left side can be emptied but for Template, and docked onto again.
        for id in [PanelId::Template, PanelId::View, PanelId::ColorsInUse] {
            l.move_to(id, Target::Window);
        }
        assert_eq!(l.docked(Side::Left), [PanelId::Template]);
        l.move_to(PanelId::Page, Target::Dock(Side::Left, None));
        assert_eq!(l.docked(Side::Left), [PanelId::Template, PanelId::Page]);
    }

    #[test]
    fn floating_and_hidden_panels_leave_the_sides() {
        let mut l = Layout::default();
        l.move_to(PanelId::Layers, Target::Float(pos2(100.0, 50.0)));
        assert_eq!(l.place(PanelId::Layers), Place::Floating);
        assert_eq!(l.docked(Side::Right), [PanelId::Properties]);
        let (rect, once) = l.float_rect(PanelId::Layers);
        assert!(once);
        assert_eq!(rect.min, pos2(100.0, 50.0));
        assert_eq!(l.float_rect(PanelId::Layers).0.min, pos2(100.0, 50.0));

        l.set_open(PanelId::Properties, false);
        assert!(l.docked(Side::Right).is_empty());
        // Shown again where it was.
        l.set_open(PanelId::Properties, true);
        assert_eq!(l.docked(Side::Right), [PanelId::Properties]);
        // Moving a hidden panel shows it.
        l.set_open(PanelId::Page, false);
        l.move_to(PanelId::Page, Target::Window);
        assert!(l.is_open(PanelId::Page));
        assert_eq!(l.shown_in(Place::Window), [PanelId::Page]);
    }

    #[test]
    fn saved_layout_comes_back_with_missing_panels_added() {
        let mut l = Layout::default();
        l.move_to(
            PanelId::Properties,
            Target::Dock(Side::Left, Some(PanelId::Template)),
        );
        let json = serde_json::to_string(&l).unwrap();
        let mut back: Layout = serde_json::from_str(&json).unwrap();
        back.normalize();
        // As the artwork editor shows it.
        back.set_hidden(&[PanelId::TemplateSettings, PanelId::TemplateCheck]);
        assert_eq!(
            back.docked(Side::Left)[..2],
            [PanelId::Template, PanelId::Properties]
        );
        // A layout saved before a panel existed gets it in its default place.
        back.entries.retain(|e| e.id != PanelId::ColorsInUse);
        back.normalize();
        assert_eq!(back.entries.len(), PanelId::ALL.len());
        // A panel since removed is left out, the others keep their places.
        let old = json.replacen("\"Template\"", "\"Controller\"", 1);
        let mut old: Layout = serde_json::from_str(&old).unwrap();
        old.normalize();
        old.set_hidden(&[PanelId::TemplateSettings, PanelId::TemplateCheck]);
        assert!(old.entries.iter().all(|e| e.id != PanelId::Removed));
        // Template added back below the panel before it in the default layout (Template
        // properties, hidden here), so above Properties.
        assert_eq!(
            old.shown_in(Place::Docked(Side::Left))[..2],
            [PanelId::Template, PanelId::Properties]
        );
        assert_eq!(old.entries.len(), PanelId::ALL.len(), "Template added back");
        // As the Print panel.
        let printed = json.replacen(
            "\"entries\":[",
            "\"entries\":[{\"id\":\"Print\",\"place\":\"Floating\",\"open\":true,\"folded\":false,\
             \"float_rect\":null,\"window_rect\":null},",
            1,
        );
        assert_ne!(printed, json);
        let mut printed: Layout = serde_json::from_str(&printed).unwrap();
        printed.normalize();
        assert_eq!(printed.entries.len(), PanelId::ALL.len());
        assert!(printed.shown_in(Place::Floating).is_empty());
        assert_eq!(back.place(PanelId::ColorsInUse), Place::Docked(Side::Left));
        // A new panel goes below the one before it in the default layout.
        let mut l = Layout::default();
        l.entries.retain(|e| e.id != PanelId::View);
        l.normalize();
        assert_eq!(
            l.docked(Side::Left)[..3],
            [PanelId::Template, PanelId::Page, PanelId::View]
        );
    }

    #[test]
    fn the_assistant_is_hidden_until_it_is_asked_for() {
        let new = Layout::default();
        // Saved before there was one.
        let mut old = Layout::default();
        old.entries.retain(|e| e.id != PanelId::Assistant);
        old.normalize();
        for mut l in [new, old] {
            assert!(!l.is_open(PanelId::Assistant));
            l.reveal(PanelId::Assistant);
            assert!(l.is_open(PanelId::Assistant));
            assert_eq!(
                l.docked(Side::Right),
                [PanelId::Layers, PanelId::Assistant, PanelId::Properties]
            );
        }
    }

    /// Labels standing for each panel's contents, many lines in Properties.
    struct Labels;

    impl Contents for Labels {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) {
            let lines = if id == PanelId::Properties { 60 } else { 2 };
            for k in 0..lines {
                ui.label(format!("{id:?} line {k}"));
            }
        }
    }

    /// A window with the panels in it, run frame by frame with pointer events.
    struct Harness {
        ctx: egui::Context,
        layout: Layout,
        time: f64,
    }

    impl Harness {
        fn new(layout: Layout) -> Self {
            let mut h = Self {
                ctx: egui::Context::default(),
                layout,
                time: 0.0,
            };
            for _ in 0..3 {
                h.frame(vec![]);
            }
            h
        }

        /// Runs one frame; returns where each text was drawn.
        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let layout = &mut self.layout;
            let mut out = self.ctx.run_ui(input, |ui| {
                layout.begin_frame(ui.available_rect_before_wrap());
                layout.show_dock(ui, Side::Left, &mut Labels);
                layout.show_dock(ui, Side::Right, &mut Labels);
                layout.show_floating(ui.ctx(), &mut Labels);
                egui::CentralPanel::no_frame().show(ui, |_| {});
                layout.drag_overlay(ui.ctx());
            });
            out.textures_delta.clear();
            out.shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        Rect::from_min_size(t.pos, t.galley.size()),
                    )),
                    _ => None,
                })
                .collect()
        }

        fn find(&mut self, text: &str) -> Option<Rect> {
            let texts = self.frame(vec![]);
            texts.into_iter().find(|(t, _)| t == text).map(|(_, r)| r)
        }

        fn title(&mut self, id: PanelId) -> Pos2 {
            self.find(id.title()).expect("title shown").left_center() + vec2(10.0, 0.0)
        }

        fn pointer(&mut self, p: Pos2, pressed: Option<bool>) {
            let mut events = vec![egui::Event::PointerMoved(p)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            self.frame(events);
        }

        /// Drags from `from` to `to` in steps, then releases.
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.pointer(from, None);
            self.pointer(from, Some(true));
            for k in 1..=10 {
                self.pointer(from + (to - from) * (k as f32 / 10.0), None);
            }
            self.pointer(to, Some(false));
            for _ in 0..3 {
                self.frame(vec![]);
            }
        }
    }

    /// Labels, and in Page a line wider than the left side's minimum width.
    struct Wide;

    impl Contents for Wide {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) {
            if id == PanelId::Page {
                ui.add_sized([320.0, 14.0], egui::Label::new("wide"));
            }
            Labels.contents(ui, id);
        }
    }

    /// Properties `rows` labels high, keeping the width its contents had.
    struct Rows {
        rows: usize,
        width: f32,
    }

    impl Contents for Rows {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) {
            if id == PanelId::Properties {
                self.width = ui.max_rect().width();
                for _ in 0..self.rows {
                    ui.label("row");
                }
            }
        }
    }

    /// Notes the height the layer list is given.
    struct ListHeight(f32);

    impl Contents for ListHeight {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) {
            if id == PanelId::Layers {
                self.0 = ui.available_height();
            }
            ui.label("contents");
        }
    }

    #[test]
    fn a_docked_layer_list_has_no_height_limit() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let height = |layout: &mut Layout| {
            let mut app = ListHeight(0.0);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                layout.begin_frame(ui.available_rect_before_wrap());
                layout.show_dock(ui, Side::Right, &mut app);
                layout.show_floating(ui.ctx(), &mut app);
            });
            out.textures_delta.clear();
            app.0
        };
        assert_eq!(height(&mut layout), f32::INFINITY);
        layout.move_to(PanelId::Layers, Target::Float(pos2(100.0, 50.0)));
        assert!(height(&mut layout).is_finite());
    }

    #[test]
    fn scroll_bar_takes_room_beside_the_contents() {
        // The contents' width, with `rows` rows in Properties.
        let width = |rows| {
            let ctx = egui::Context::default();
            let mut layout = Layout::default();
            let mut app = Rows { rows, width: 0.0 };
            for k in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                    time: Some(k as f64 * 0.02),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    layout.begin_frame(ui.available_rect_before_wrap());
                    layout.show_dock(ui, Side::Right, &mut app);
                });
                out.textures_delta.clear();
            }
            app.width
        };
        let bar = egui::style::ScrollStyle::solid().bar_width;
        // Narrower by the bar (at least) when it scrolls, so the bar covers nothing.
        let (short, tall) = (width(1), width(200));
        assert!(short - tall >= bar, "{short} {tall} {bar}");
    }

    /// Labels, and in Page a line `more` points wider than it is given.
    struct Greedy {
        more: f32,
    }

    impl Contents for Greedy {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) {
            if id == PanelId::Page {
                ui.add_sized(
                    [ui.available_width() + self.more, 14.0],
                    egui::Label::new("x"),
                );
            }
            Labels.contents(ui, id);
        }
    }

    /// The left side's width on each of `frames` frames, at `scale` pixels per point,
    /// in a window 1000 points wide.
    fn left_widths(scale: f32, app: &mut dyn Contents, frames: usize) -> Vec<f32> {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let viewport = egui::ViewportInfo {
            native_pixels_per_point: Some(scale),
            ..Default::default()
        };
        (0..frames)
            .map(|k| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                    time: Some(k as f64 * 0.02),
                    viewports: std::iter::once((egui::ViewportId::ROOT, viewport.clone()))
                        .collect(),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    layout.begin_frame(ui.available_rect_before_wrap());
                    layout.show_dock(ui, Side::Left, app);
                    layout.show_dock(ui, Side::Right, &mut Labels);
                });
                out.textures_delta.clear();
                layout.runtime.this.docks[Side::Left.index()]
                    .expect("left side drawn")
                    .width()
            })
            .collect()
    }

    #[test]
    fn side_settles_at_any_scale() {
        // 100 dpi (1.04) made the side a pixel wider on every frame, until it filled the
        // window: the contents' scroll area, rounded to whole pixels, stuck out of it.
        for scale in [1.0, 100.0 / 96.0, 1.1, 1.25, 1.33, 1.5, 1.75, 2.0] {
            let widths = left_widths(scale, &mut Labels, 120);
            let settled = widths[60];
            assert!(
                widths[60..].iter().all(|&w| w == settled),
                "{scale}: {:?}",
                &widths[55..70]
            );
            assert!(settled < 260.0, "{scale}: {settled}");
        }
    }

    #[test]
    fn side_never_takes_over_the_window() {
        // Contents that always want more than they get: the side stops at 40% of the
        // window.
        for scale in [1.0, 100.0 / 96.0, 1.5] {
            let widths = left_widths(scale, &mut Greedy { more: 5.0 }, 200);
            let last = *widths.last().expect("frames");
            assert!(last <= 1000.0 * MAX_SHARE + 1.0, "{scale}: {last}");
        }
    }

    #[test]
    fn side_stays_as_wide_as_its_contents_need() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let mut time = 0.0;
        // One frame with `events`: the left side's background (its visible part), and
        // where the canvas starts.
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut canvas = Rect::NOTHING;
            let mut out = ctx.run_ui(input, |ui| {
                layout.begin_frame(ui.available_rect_before_wrap());
                layout.show_dock(ui, Side::Left, &mut Wide);
                layout.show_dock(ui, Side::Right, &mut Labels);
                egui::CentralPanel::no_frame().show(ui, |ui| canvas = ui.max_rect());
            });
            out.textures_delta.clear();
            let fill = out
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    egui::Shape::Rect(r) if r.rect.left() < 1.0 && r.rect.height() > 600.0 => {
                        Some(r.rect.intersect(c.clip_rect))
                    }
                    _ => None,
                })
                .expect("left side drawn");
            (fill, canvas)
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let (fill, _) = frame(vec![]);
        // Its right edge dragged far to the left: it stops where the contents need, and
        // its background reaches the canvas all along.
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let from = pos2(fill.right() + 1.0, 300.0);
        frame(vec![egui::Event::PointerMoved(from)]);
        frame(vec![button(from, true)]);
        for x in [300.0, 200.0, 100.0, 60.0] {
            let (fill, canvas) = frame(vec![egui::Event::PointerMoved(pos2(x, 300.0))]);
            assert!(fill.right() >= 320.0, "{x}: {fill:?}");
            assert!(
                canvas.left() - fill.right() <= 1.0,
                "{x}: {fill:?} {canvas:?}"
            );
        }
        frame(vec![button(pos2(60.0, 300.0), false)]);
    }

    #[test]
    fn dragging_a_title_docks_reorders_and_floats_panels() {
        let mut h = Harness::new(Layout::default());
        // Variables, from the left onto the top half of Layers: above it, on the right.
        let from = h.title(PanelId::Variables);
        let layers = h.title(PanelId::Layers);
        h.drag(from, layers + vec2(40.0, -2.0));
        assert_eq!(
            h.layout.docked(Side::Right),
            [PanelId::Variables, PanelId::Layers, PanelId::Properties]
        );
        assert!(
            h.find("Variables line 0").unwrap().left() > 500.0,
            "drawn on the right"
        );

        // Page, to the middle of the window: it floats where it was dropped.
        let from = h.title(PanelId::Page);
        h.drag(from, pos2(450.0, 300.0));
        assert_eq!(h.layout.place(PanelId::Page), Place::Floating);
        let title = h.title(PanelId::Page);
        assert!(
            (title.y - 300.0).abs() < 20.0,
            "floats under the pointer: {title:?}"
        );

        // Dragged by its title, the floating panel follows, then docks on the left.
        // On View's title, above its middle.
        let view = h.title(PanelId::View);
        h.drag(title, view + vec2(40.0, -2.0));
        assert_eq!(
            h.layout.docked(Side::Left)[..3],
            [PanelId::Template, PanelId::Page, PanelId::View]
        );
    }

    #[test]
    fn dragging_a_title_up_or_down_reorders_its_side() {
        use PanelId::*;
        let mut h = Harness::new(Layout::default());
        // View, onto Page's title (the top half of Page): above it.
        let (from, to) = (h.title(View), h.title(Page));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [Template, View, Page, ColorsInUse, Variables]
        );
        // Page, below the last panel: at the bottom.
        let (from, to) = (h.title(Page), h.title(Variables) + vec2(0.0, 30.0));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [Template, View, ColorsInUse, Variables, Page]
        );
        // Template stays at the top.
        let (from, to) = (h.title(Template), h.title(Variables) + vec2(0.0, 30.0));
        h.drag(from, to);
        assert_eq!(h.layout.docked(Side::Left)[0], Template);
        // Properties, onto Layers' title: above it.
        let (from, to) = (h.title(Properties), h.title(Layers));
        h.drag(from, to);
        assert_eq!(h.layout.docked(Side::Right), [Properties, Layers]);
    }

    #[test]
    fn an_emptied_side_takes_panels_dropped_at_its_edge() {
        let mut layout = Layout::default();
        for id in [PanelId::Layers, PanelId::Properties] {
            layout.move_to(id, Target::Dock(Side::Left, None));
        }
        let mut h = Harness::new(layout);
        assert!(h.layout.docked(Side::Right).is_empty());
        let from = h.title(PanelId::Page);
        h.drag(from, pos2(990.0, 350.0));
        assert_eq!(h.layout.docked(Side::Right), [PanelId::Page]);
        assert!(h.find("Page line 0").unwrap().left() > 600.0);
    }

    /// Every panel on the left, unfolded: too many to fit beside Properties.
    fn crowded() -> Harness {
        let mut layout = Layout::default();
        for id in [PanelId::Layers, PanelId::Properties] {
            layout.move_to(id, Target::Dock(Side::Left, None));
        }
        for e in &mut layout.entries {
            e.folded = false;
        }
        Harness::new(layout)
    }

    #[test]
    fn a_click_on_a_title_folds_its_panel() {
        let mut h = Harness::new(Layout::default());
        let title = h.title(PanelId::Layers);
        for _ in 0..2 {
            let folded = h.layout.is_folded(PanelId::Layers);
            h.pointer(title, Some(true));
            h.pointer(title, Some(false));
            assert_eq!(h.layout.is_folded(PanelId::Layers), !folded);
            assert_eq!(h.find("Layers line 0").is_some(), folded);
            assert!(h.find(PanelId::Layers.title()).is_some(), "the title stays");
        }
    }

    #[test]
    fn a_crowded_side_scrolls_but_for_properties() {
        let mut h = crowded();
        let wheel = |h: &mut Harness, at: Pos2| {
            h.pointer(at, None);
            for _ in 0..60 {
                h.frame(vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -100.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                }]);
            }
        };
        // Properties gets half the side, its 60 lines cut.
        let properties = h.title(PanelId::Properties);
        assert!((properties.y - 360.0).abs() < 20.0, "{properties:?}");
        assert!(h.find("Properties line 0").is_some());
        assert!(h.find("Properties line 59").is_none());
        // The wheel over the others scrolls them together, titles included.
        let page = h.title(PanelId::Page);
        wheel(&mut h, page);
        assert!(h.find("Layers line 0").is_some());
        let after = h.find(PanelId::Page.title());
        let template = h.title(PanelId::Template);
        assert!(after.is_none_or(|r| r.bottom() < template.y), "{after:?}");
        assert_eq!(h.title(PanelId::Properties), properties, "stays in place");
        assert!(h.find("Properties line 0").is_some());
        // Over Properties, it scrolls its contents under its title.
        wheel(&mut h, properties + vec2(0.0, 100.0));
        assert!(h.find("Properties line 59").is_some());
        assert_eq!(h.title(PanelId::Properties), properties);
    }

    #[test]
    fn properties_takes_what_it_needs_up_to_half_its_side() {
        // Room to spare beside Layers: still half the side, at its bottom.
        let mut h = Harness::new(Layout::default());
        let title = h.title(PanelId::Properties);
        assert!((title.y - 360.0).abs() < 20.0, "{title:?}");
        assert!(h.find("Properties line 59").is_none());
        // Folded, its title alone is at the bottom.
        h.layout.entry_mut(PanelId::Properties).folded = true;
        h.frame(vec![]);
        h.frame(vec![]);
        let title = h.title(PanelId::Properties);
        assert!((650.0..700.0).contains(&title.y), "{title:?}");
        // With no other panel on its side, it has all of it.
        h.layout.entry_mut(PanelId::Properties).folded = false;
        h.layout.set_open(PanelId::Layers, false);
        for _ in 0..3 {
            h.frame(vec![]);
        }
        assert!(h.title(PanelId::Properties).y < 50.0);
        assert!(h.find("Properties line 25").is_some());
    }

    #[test]
    fn properties_stays_in_its_side_when_its_contents_shrink() {
        let ctx = egui::Context::default();
        let mut layout = Layout::default();
        let mut app = Rows {
            rows: 200,
            width: 0.0,
        };
        for k in 0..12 {
            // A smaller selection halfway: in sight on every frame.
            if k == 6 {
                app.rows = 3;
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                time: Some(k as f64 * 0.02),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                layout.begin_frame(ui.available_rect_before_wrap());
                layout.show_dock(ui, Side::Right, &mut app);
            });
            out.textures_delta.clear();
            let (_, _, r) = layout.runtime.this.slots[1];
            assert!(r.bottom() <= 700.0, "frame {k}: {r:?}");
        }
        let (_, _, r) = layout.runtime.this.slots[1];
        assert!(
            r.top() > 550.0 && r.bottom() > 680.0,
            "at the bottom: {r:?}"
        );
    }

    #[test]
    fn small_contents_get_what_they_need_and_big_ones_share_the_rest() {
        assert_eq!(share(&[300.0, 200.0], 660.0), [300.0, 200.0]);
        assert_eq!(share(&[900.0, 200.0], 660.0), [460.0, 200.0]);
        assert_eq!(share(&[900.0, 900.0], 660.0), [330.0, 330.0]);
        assert_eq!(
            share(&[900.0, 60.0, f32::INFINITY], 660.0),
            [300.0, 60.0, 300.0]
        );
        assert_eq!(share(&[100.0], -5.0), [0.0]);
        assert!(share(&[], 660.0).is_empty());
    }

    #[test]
    fn the_checklist_stays_at_the_top_of_the_left_side() {
        use PanelId::*;
        // The template editor.
        let editing = [Template, Page, View, ColorsInUse];
        let mut l = Layout::default();
        l.set_hidden(&editing);
        let order = [TemplateCheck, TemplateSettings, Variables];
        assert_eq!(l.docked(Side::Left), order);
        // Neither moved, hidden nor dragged.
        l.move_to(TemplateCheck, Target::Dock(Side::Right, None));
        l.move_to(TemplateCheck, Target::Float(pos2(300.0, 300.0)));
        l.set_open(TemplateCheck, false);
        assert_eq!(l.docked(Side::Left), order);
        let mut h = Harness::new(l);
        let (from, to) = (h.title(TemplateCheck), h.title(Layers));
        h.drag(from, to);
        h.drag(from, pos2(450.0, 300.0));
        assert_eq!(h.layout.docked(Side::Left), order);
        assert_eq!(h.layout.place(TemplateCheck), Place::Docked(Side::Left));
        // Panels dropped on it go below it: those that scroll, and Properties.
        let (from, to) = (h.title(Variables), h.title(TemplateCheck));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [TemplateCheck, Variables, TemplateSettings]
        );
        let (from, to) = (h.title(Properties), h.title(TemplateCheck));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [TemplateCheck, Properties, Variables, TemplateSettings]
        );
        assert!(h.title(TemplateCheck).y < h.title(Properties).y);
        // Its title, without an arrow, starts where the others' arrows do.
        let mut left = |id: PanelId| h.find(id.title()).unwrap().left();
        let indent = left(Variables) - left(TemplateCheck);
        assert!(indent > 10.0, "{indent}");
        // Its title has no menu.
        let menu = pos2(
            h.layout.runtime.last.docks[0].unwrap().right() - 18.0,
            h.title(TemplateCheck).y,
        );
        h.pointer(menu, None);
        h.pointer(menu, Some(true));
        h.pointer(menu, Some(false));
        h.frame(vec![]);
        assert!(h.find(tr!("HIDE_PANEL")).is_none());
        // Where the others have theirs.
        let menu = pos2(menu.x, h.title(PanelId::Variables).y);
        h.pointer(menu, None);
        h.pointer(menu, Some(true));
        h.pointer(menu, Some(false));
        h.frame(vec![]);
        assert!(h.find(tr!("HIDE_PANEL")).is_some());
        // Moved in an earlier version, it is back in its place.
        let mut old = Layout::default();
        old.set_hidden(&editing);
        old.entry_mut(TemplateCheck).place = Place::Floating;
        old.entry_mut(TemplateCheck).open = false;
        old.normalize();
        assert_eq!(old.docked(Side::Left), order);
    }

    #[test]
    fn properties_stays_out_of_the_left_side_while_a_template_is_edited() {
        use PanelId::*;
        let edited = |l: &mut Layout, editing: bool| {
            l.set_template_editing(editing);
            l.set_hidden(if editing {
                &[Template, Page, View, ColorsInUse]
            } else {
                &[TemplateSettings, TemplateCheck]
            });
        };
        let left = [TemplateCheck, TemplateSettings, Variables];
        // On the left in the artwork editor: at the bottom right in the template editor.
        let mut l = Layout::default();
        l.move_to(Properties, Target::Dock(Side::Left, Some(Template)));
        edited(&mut l, true);
        assert_eq!(l.docked(Side::Left), left);
        assert_eq!(l.docked(Side::Right), [Layers, Properties]);
        // And back once done.
        edited(&mut l, false);
        assert_eq!(l.docked(Side::Left)[..2], [Template, Properties]);
        assert_eq!(l.docked(Side::Right), [Layers]);
        // Also when other panels are moved meanwhile, one of them above it.
        edited(&mut l, true);
        l.move_to(Variables, Target::Float(pos2(100.0, 50.0)));
        l.move_to(
            TemplateSettings,
            Target::Dock(Side::Right, Some(Properties)),
        );
        assert_eq!(
            l.docked(Side::Right),
            [Layers, TemplateSettings, Properties]
        );
        edited(&mut l, false);
        assert_eq!(l.docked(Side::Left)[..2], [Template, Properties]);
        // Neither the menu nor a drag docks it there.
        let mut l = Layout::default();
        edited(&mut l, true);
        l.move_to(Properties, Target::Dock(Side::Left, None));
        assert_eq!(l.docked(Side::Right), [Layers, Properties]);
        let mut h = Harness::new(l);
        let (from, to) = (h.title(Properties), h.title(Variables));
        h.drag(from, to);
        assert_eq!(h.layout.docked(Side::Left), left);
        assert_eq!(h.layout.docked(Side::Right), [Layers, Properties]);
        // It still floats, and the artwork editor takes it on the left.
        h.drag(from, pos2(450.0, 300.0));
        assert_eq!(h.layout.place(Properties), Place::Floating);
        edited(&mut h.layout, false);
        h.layout.move_to(Properties, Target::Dock(Side::Left, None));
        assert_eq!(h.layout.place(Properties), Place::Docked(Side::Left));
    }

    #[test]
    fn the_static_panel_is_at_the_top_or_the_bottom_of_its_side() {
        use PanelId::*;
        let mut l = Layout::default();
        // Docked below Properties: Properties stays at the bottom.
        l.move_to(Page, Target::Dock(Side::Right, None));
        assert_eq!(l.docked(Side::Right), [Layers, Page, Properties]);
        l.move_to(View, Target::Dock(Side::Right, Some(Properties)));
        assert_eq!(l.docked(Side::Right), [Layers, Page, View, Properties]);
        // Put first, it stays at the top.
        l.move_to(Properties, Target::Dock(Side::Right, Some(Layers)));
        l.move_to(Variables, Target::Dock(Side::Right, Some(Layers)));
        assert_eq!(
            l.docked(Side::Right),
            [Properties, Variables, Layers, Page, View]
        );
        // Drawn there, and back below the others when dropped over their lower half.
        let mut h = Harness::new(l);
        assert!(h.title(Properties).y < h.title(Variables).y);
        let from = h.title(Properties);
        h.drag(from, pos2(from.x, 690.0));
        assert_eq!(
            h.layout.docked(Side::Right),
            [Variables, Layers, Page, View, Properties]
        );
        assert!(h.title(Properties).y > h.title(Variables).y);
    }

    #[test]
    fn a_panel_dragged_to_the_edge_scrolls_its_side() {
        let mut h = crowded();
        // Page, held at the bottom of what scrolls: its last panel comes in sight.
        assert!(h.find("Layers line 0").is_none());
        let from = h.title(PanelId::Page);
        let to = h.title(PanelId::Properties) - vec2(0.0, 30.0);
        h.pointer(from, None);
        h.pointer(from, Some(true));
        for _ in 0..200 {
            h.pointer(to, None);
        }
        assert!(h.find("Layers line 0").is_some());
        // Dropped over Properties: above it, below the others.
        let over = h.title(PanelId::Properties) + vec2(0.0, 100.0);
        h.pointer(over, None);
        h.pointer(over, Some(false));
        let left = h.layout.docked(Side::Left);
        assert_eq!(
            left[left.len() - 3..],
            [PanelId::Layers, PanelId::Page, PanelId::Properties]
        );
    }

    #[test]
    fn a_layout_saved_with_panel_heights_still_opens() {
        let json = serde_json::to_string(&Layout::default()).unwrap();
        let old = json.replace("\"folded\"", "\"height\":200.0,\"folded\"");
        assert_ne!(old, json);
        let back: Layout = serde_json::from_str(&old).unwrap();
        assert_eq!(back.docked(Side::Right).len(), 2);
    }

    /// Draws docked panels, one of them folded, and a floating one, to look at them:
    /// `PANELS_PREVIEW=out.png cargo test panels_preview -- --ignored`.
    #[test]
    #[ignore]
    fn panels_preview() {
        let Ok(path) = std::env::var("PANELS_PREVIEW") else {
            return;
        };
        let mut layout = Layout::default();
        layout.move_to(PanelId::Properties, Target::Float(pos2(300.0, 120.0)));
        layout.entry_mut(PanelId::Template).folded = true;
        // Kept between the passes the preview runs: heights are measured on the first.
        let layout = std::cell::RefCell::new(layout);
        crate::ui::preview::render(&path, vec2(900.0, 520.0), |ui| {
            let layout = &mut *layout.borrow_mut();
            layout.begin_frame(ui.max_rect());
            layout.show_dock(ui, Side::Left, &mut Labels);
            layout.show_dock(ui, Side::Right, &mut Labels);
            layout.show_floating(ui.ctx(), &mut Labels);
        });
    }

    #[test]
    fn drops_land_above_the_panel_under_the_pointer() {
        let mut l = Layout::default();
        let area = Rect::from_min_max(pos2(0.0, 20.0), pos2(1000.0, 700.0));
        l.begin_frame(area);
        l.set_dock_rect(
            Side::Right,
            Rect::from_min_max(pos2(680.0, 20.0), pos2(1000.0, 700.0)),
        );
        let right = |y0: f32, y1: f32| Rect::from_x_y_ranges(680.0..=1000.0, y0..=y1);
        l.set_slot(Side::Right, PanelId::Layers, right(20.0, 300.0));
        l.set_slot(Side::Right, PanelId::Properties, right(300.0, 700.0));
        l.begin_frame(area);
        let t = |x, y| l.drop_target(pos2(x, y)).map(|(s, b, _)| (s, b));
        assert_eq!(t(800.0, 100.0), Some((Side::Right, Some(PanelId::Layers))));
        assert_eq!(
            t(800.0, 200.0),
            Some((Side::Right, Some(PanelId::Properties)))
        );
        // Over Properties, which stays at the bottom: above it.
        assert_eq!(
            t(800.0, 600.0),
            Some((Side::Right, Some(PanelId::Properties)))
        );
        // The left side has no panel this frame: its zone at the window's edge.
        assert_eq!(t(10.0, 400.0), Some((Side::Left, None)));
        assert_eq!(t(400.0, 400.0), None);
    }
}
