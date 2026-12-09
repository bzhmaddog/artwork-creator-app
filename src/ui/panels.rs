//! Where the panels go: docked on the left or right of the window in any order, floating
//! over the canvas, or each in a window of its own (to put it on another screen). The
//! layout is kept between sessions.
//!
//! A panel is moved by dragging its title: onto a side to dock it there (a line shows
//! where it goes among the panels of that side), anywhere else to float it. Its menu (the
//! button at the right of its title) docks it, floats it, opens it in its own window or
//! hides it; View > Panels shows hidden panels again and resets the layout. The line
//! between two docked panels is dragged to share the side's height differently.
//!
//! The app draws the panels' contents; this module keeps the layout, draws the titles and
//! handles the drag.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, tr_noop, translate};

/// Key in eframe's storage.
const STORAGE_KEY: &str = "panel_layout";
/// The smallest height a docked panel's contents get, when the side is crowded.
const MIN_BODY: f32 = 60.0;
/// Height of the line between two docked panels, dragged to resize them.
const SPLITTER: f32 = 9.0;
/// Room between a docked panel's title and its contents.
const BODY_GAP: f32 = 6.0;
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
    Print,
    Variables,
    ColorsInUse,
    Layers,
    Properties,
    /// A panel saved in the layout by an older version and since removed (the
    /// Controller panel, whose template choice is now in the Template panel): its entry
    /// is dropped when the layout is read.
    #[serde(other)]
    Removed,
}

impl PanelId {
    /// In the order of the default layout and of View > Panels. On the left, the template
    /// editor's first (the others hidden while a template is edited, so that it shows
    /// Checklist, Template properties and Variables there), then the artwork editor's;
    /// Layers (Elements) and Properties on the right, in both.
    pub const ALL: [PanelId; 10] = [
        PanelId::TemplateCheck,
        PanelId::TemplateSettings,
        PanelId::Template,
        PanelId::Page,
        PanelId::View,
        PanelId::Print,
        PanelId::ColorsInUse,
        PanelId::Variables,
        PanelId::Layers,
        PanelId::Properties,
    ];

    pub fn title(self) -> &'static str {
        // While a template is edited, the Layers panel lists its elements.
        if self == PanelId::Layers && TEMPLATE_EDITING.load(Ordering::Relaxed) {
            return translate(tr_noop!("ELEMENTS_SECTION"));
        }
        translate(match self {
            PanelId::TemplateSettings => tr_noop!("TEMPLATE_PROPERTIES_TITLE"),
            PanelId::TemplateCheck => tr_noop!("TEMPLATE_CHECK_TITLE"),
            PanelId::Template => tr_noop!("TEMPLATE_SECTION"),
            PanelId::Page => tr_noop!("PAGE_SECTION"),
            PanelId::View => tr_noop!("VIEW_SECTION"),
            PanelId::Print => tr_noop!("PRINT_SECTION"),
            PanelId::Variables => tr_noop!("VARIABLES_SECTION"),
            PanelId::ColorsInUse => tr_noop!("COLORS_IN_USE_SECTION"),
            PanelId::Layers => tr_noop!("LAYERS_SECTION"),
            PanelId::Properties => tr_noop!("PROPERTIES_SECTION"),
            PanelId::Removed => return "",
        })
    }

    /// The narrowest width its contents fit in. The layer toolbar and the rows of
    /// Properties need 310 points, the template's settings 300.
    pub fn min_width(self) -> f32 {
        match self {
            PanelId::Layers | PanelId::Properties => 310.0,
            PanelId::TemplateSettings => 300.0,
            _ => 240.0,
        }
    }

    /// Whether it is folded in the default layout: those seldom needed at first.
    fn default_folded(self) -> bool {
        matches!(
            self,
            PanelId::TemplateSettings | PanelId::View | PanelId::Print | PanelId::ColorsInUse
        )
    }

    /// The side it is docked on in the default layout.
    fn default_side(self) -> Side {
        match self {
            PanelId::Layers | PanelId::Properties => Side::Right,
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
    /// Docked, the height its contents were given by dragging the line below it; `None`
    /// for the height they need.
    #[serde(default)]
    height: Option<f32>,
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
    /// The height each panel's contents would take without a limit.
    natural: HashMap<PanelId, f32>,
    /// Height of each side used by titles and spacing, besides the contents.
    overhead: [f32; 2],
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
    /// Each side's width that its contents were found to need, wider than the panels'
    /// minimum, with the panels docked there then.
    needed: [Option<(Vec<PanelId>, f32)>; 2],
}

/// A template is being edited: set by the app each frame, read by [`PanelId::title`].
static TEMPLATE_EDITING: AtomicBool = AtomicBool::new(false);

#[derive(Serialize, Deserialize)]
pub struct Layout {
    /// In order: docked panels are shown top to bottom in this order.
    entries: Vec<Entry>,
    #[serde(skip)]
    runtime: Runtime,
}

impl Default for Layout {
    /// Checklist and Template properties (shown only while a template is edited),
    /// Template, Page, View, Print, Colors in use (hidden while one is) and Variables on
    /// the left; Layers and Properties on the right. Template properties, View, Print and
    /// Colors in use folded.
    fn default() -> Self {
        Self {
            entries: PanelId::ALL
                .iter()
                .map(|&id| Entry {
                    id,
                    place: Place::Docked(id.default_side()),
                    open: true,
                    folded: id.default_folded(),
                    height: None,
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
        self.entry(id).place
    }

    pub fn is_open(&self, id: PanelId) -> bool {
        self.entry(id).open
    }

    /// Says whether a template is being edited, which renames some panels (see
    /// [`PanelId::title`]).
    pub fn set_template_editing(editing: bool) {
        TEMPLATE_EDITING.store(editing, Ordering::Relaxed);
    }

    /// Leaves out `ids` (shown again with an empty list), keeping whether they are open.
    pub fn set_hidden(&mut self, ids: &[PanelId]) {
        self.runtime.hidden = ids.to_vec();
    }

    /// The panel is shown: open and not left out.
    fn shown(&self, e: &Entry) -> bool {
        e.open && !self.runtime.hidden.contains(&e.id)
    }

    pub fn set_open(&mut self, id: PanelId, open: bool) {
        self.entry_mut(id).open = open;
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

    /// The panels shown on a side, top to bottom.
    pub fn docked(&self, side: Side) -> Vec<PanelId> {
        self.entries
            .iter()
            .filter(|e| self.shown(e) && e.place == Place::Docked(side))
            .map(|e| e.id)
            .collect()
    }

    /// The panels shown in `place` (floating or in their own window).
    fn shown_in(&self, place: Place) -> Vec<PanelId> {
        self.entries
            .iter()
            .filter(|e| self.shown(e) && e.place == place)
            .map(|e| e.id)
            .collect()
    }

    /// Puts a panel somewhere, and shows it.
    pub fn move_to(&mut self, id: PanelId, target: Target) {
        let i = self.entries.iter().position(|e| e.id == id).unwrap();
        let mut e = self.entries.remove(i);
        e.open = true;
        // The height it was given suits the panels it was with.
        if !matches!(target, Target::Dock(side, _) if e.place == Place::Docked(side)) {
            e.height = None;
        }
        match target {
            Target::Dock(side, before) => {
                e.place = Place::Docked(side);
                // Above `before`, or below the last panel of that side.
                let at = before
                    .and_then(|b| self.entries.iter().position(|x| x.id == b))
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

    /// Height of each docked panel's contents on a side `height` high, `None` for a
    /// folded one. A panel resized by dragging the line below it gets that height (no
    /// more than it needs). The others get the height they need when they all fit;
    /// otherwise the small ones still do, and the others share what is left equally and
    /// scroll.
    fn heights(&self, side: Side, height: f32, ids: &[PanelId]) -> Vec<(PanelId, Option<f32>)> {
        let unfolded: Vec<PanelId> = ids
            .iter()
            .copied()
            .filter(|&id| !self.is_folded(id))
            .collect();
        let available = (height - self.runtime.overhead[side.index()]).max(0.0);
        let natural: Vec<f32> = unfolded
            .iter()
            .map(|id| {
                self.runtime
                    .natural
                    .get(id)
                    .copied()
                    .unwrap_or(f32::INFINITY)
            })
            .collect();
        let set: Vec<Option<f32>> = unfolded.iter().map(|&id| self.entry(id).height).collect();
        let shares = share_set(&natural, &set, available, MIN_BODY);
        ids.iter()
            .map(|&id| {
                let h = unfolded.iter().position(|&u| u == id).map(|k| shares[k]);
                (id, h)
            })
            .collect()
    }

    /// The height a panel's contents took, unlimited, to lay out the next frame. Asks
    /// for another frame when it changed.
    fn set_natural(&mut self, ctx: &egui::Context, id: PanelId, height: f32) {
        let before = self.runtime.natural.insert(id, height);
        if before.is_none_or(|h| (h - height).abs() > 0.5) {
            ctx.request_repaint();
        }
    }

    /// The height a side used besides the panels' contents, measured after drawing it.
    fn set_overhead(&mut self, ctx: &egui::Context, side: Side, height: f32) {
        let o = &mut self.runtime.overhead[side.index()];
        if (*o - height).abs() > 0.5 {
            *o = height;
            ctx.request_repaint();
        }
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
    /// panel), its menu and, outside the sides, a button to hide it.
    fn header(&mut self, ui: &mut Ui, id: PanelId, kind: Header, panel_rect: Rect) {
        let multi = !ui.ctx().embed_viewports();
        ui.horizontal(|ui| {
            if kind == Header::Docked && id.folds() {
                let folded = self.is_folded(id);
                if fold_arrow(ui, folded).clicked() {
                    self.entry_mut(id).folded = !folded;
                }
            } else if kind == Header::Docked {
                // No arrow, its room kept: the title lines up with the others.
                ui.add_space(ui.spacing().icon_width);
            }
            let sense = if kind == Header::Window {
                Sense::hover()
            } else {
                Sense::click_and_drag()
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
            if kind != Header::Window {
                let r = r.on_hover_text(tr!("PANEL_DRAG_HINT"));
                // As on the sections inside the panels, a click on the title folds it.
                if kind == Header::Docked && id.folds() && r.clicked() {
                    let e = self.entry_mut(id);
                    e.folded = !e.folded;
                }
                if r.hovered() && !r.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                self.title_drag(ui, id, kind, &r, panel_rect);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if kind != Header::Docked && close_button(ui).clicked() {
                    self.set_open(id, false);
                }
                let menu = menu_button(ui);
                egui::Popup::menu(&menu).show(|ui| self.panel_menu(ui, id, multi));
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
            place != Place::Docked(Side::Left),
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
            let before = slots.iter().find(|(_, _, r)| r.center().y > p.y);
            let y = match (before, slots.last()) {
                (Some((_, _, r)), _) => r.top(),
                (None, Some((_, _, r))) => r.bottom(),
                (None, None) => zone.top(),
            };
            return Some((side, before.map(|(_, id, _)| *id), y));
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
            if last.docks[side.index()].is_none() {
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
    /// [`PanelId::scrolls_itself`]) fits in the height `ui` has, and returns the height
    /// it would take without a limit.
    fn contents(&mut self, ui: &mut Ui, id: PanelId) -> Option<f32>;

    /// Called on each frame of a panel's own window, e.g. for keyboard shortcuts.
    fn window_frame(&mut self, _ctx: &egui::Context) {}
}

impl PanelId {
    /// Whether it can be folded when docked: not the Checklist, whose checks must stay in
    /// sight while a template is edited.
    pub fn folds(self) -> bool {
        self != PanelId::TemplateCheck
    }

    /// Its contents have a part that scrolls (the layer list) and one that does not
    /// (the toolbar above it), so they are not put in a scroll area.
    pub fn scrolls_itself(self) -> bool {
        self == PanelId::Layers
    }
}

impl Layout {
    /// A panel's contents `height` high at most (all the height left when `None`). They
    /// scroll when taller.
    fn contents(&mut self, ui: &mut Ui, app: &mut dyn Contents, id: PanelId, height: Option<f32>) {
        let height = height.unwrap_or_else(|| ui.available_height());
        // The scroll bars, the panel's or the layer list's, take room beside the contents
        // while shown, instead of floating over their right edge (egui's default), where
        // they would cover the buttons at the right of the sections' and rows' headers.
        let floating = std::mem::replace(
            &mut ui.spacing_mut().scroll,
            egui::style::ScrollStyle::solid(),
        );
        let natural = if id.scrolls_itself() {
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_max_height(height);
                app.contents(ui, id)
            })
            .inner
            .unwrap_or(height)
        } else {
            egui::ScrollArea::vertical()
                .id_salt(("panel", id))
                .max_height(height)
                .show(ui, |ui| {
                    // egui rounds the area's edges to whole pixels, so its contents could
                    // stick out of it by part of a pixel; the side would then widen to
                    // fit them, on every frame, at a scale such as 1.04 (100 dpi).
                    let pixel = 1.0 / ui.pixels_per_point();
                    ui.set_width((ui.available_width() - pixel).max(0.0));
                    app.contents(ui, id);
                })
                .content_size
                .y
        };
        ui.spacing_mut().scroll = floating;
        self.set_natural(ui.ctx(), id, natural);
    }

    /// The panels docked on a side, top to bottom, sharing its height. Nothing when it
    /// has none.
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
                let top = ui.cursor().top();
                let width = ui.max_rect().width();
                let mut contents = 0.0;
                let heights = self.heights(side, ui.available_height(), &shown);
                for (k, &(id, height)) in heights.iter().enumerate() {
                    let start = ui.cursor().top();
                    if k > 0 {
                        let (above, above_height) = heights[k - 1];
                        self.splitter(ui, above_height.map(|h| (above, h)), (id, height));
                    }
                    // The panel's size is known once drawn: as wide as the side, and a
                    // guess at its height for the outline that follows a drag.
                    let guess =
                        Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 200.0));
                    self.header(ui, id, Header::Docked, guess);
                    if let Some(h) = height {
                        // Counted with the titles, not the contents.
                        ui.add_space(BODY_GAP);
                        let before = ui.cursor().top();
                        self.contents(ui, app, id, Some(h));
                        contents += ui.cursor().top() - before;
                    }
                    let rect =
                        Rect::from_x_y_ranges(ui.max_rect().x_range(), start..=ui.cursor().top());
                    self.set_slot(side, id, rect);
                    crate::ui::tour::mark(ui.ctx(), crate::ui::tour::Anchor::Panel(id), rect);
                }
                let used = ui.cursor().top() - top;
                self.set_overhead(ui.ctx(), side, used - contents);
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

    /// The line between two docked panels. Dragged, it resizes the panel above (and the
    /// one below, when it was resized too, so its bottom stays); double-clicked, the panel
    /// above gets the height it needs again. `above` is the panel above and its contents'
    /// height, `None` when folded: the line is then only a separator.
    fn splitter(
        &mut self,
        ui: &mut Ui,
        above: Option<(PanelId, f32)>,
        below: (PanelId, Option<f32>),
    ) {
        let sense = if above.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), SPLITTER), sense);
        let active = above.is_some() && (r.hovered() || r.dragged());
        let stroke = if active {
            ui.visuals().selection.stroke
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        ui.painter().hline(rect.x_range(), rect.center().y, stroke);
        let Some((above, shown)) = above else {
            return;
        };
        if active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let r = if r.dragged() {
            r
        } else {
            r.on_hover_text(tr!("PANEL_SPLITTER_HINT"))
        };
        if r.double_clicked() {
            self.entry_mut(above).height = None;
            ui.ctx().request_repaint();
        } else if r.dragged() {
            let mut h = (shown + r.drag_delta().y).max(MIN_BODY);
            // The panel below, resized too, gives or takes what the one above takes or
            // gives, so the panels further down stay.
            if let (b, Some(below_shown)) = below
                && self.entry(b).height.is_some()
            {
                let b_h = (below_shown - (h - shown)).max(MIN_BODY);
                h = shown + below_shown - b_h;
                self.entry_mut(b).height = Some(b_h);
            }
            self.entry_mut(above).height = Some(h);
            ui.ctx().request_repaint();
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
                self.header(ui, id, Header::Floating, rect);
                ui.separator();
                self.contents(ui, app, id, None);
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
                    self.header(ui, id, Header::Window, rect);
                    ui.separator();
                    self.contents(ui, app, id, None);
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

/// Heights for contents that would take `natural`, sharing `available`: all of it when
/// they fit, otherwise each one needing less than an equal share of what is left gets
/// what it needs, the others that share. Never below `min`.
pub fn share(natural: &[f32], available: f32, min: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..natural.len()).collect();
    order.sort_by(|&a, &b| natural[a].total_cmp(&natural[b]));
    let mut out = vec![0.0; natural.len()];
    let mut left = available;
    for (k, &i) in order.iter().enumerate() {
        let share = left / (order.len() - k) as f32;
        let h = natural[i].min(share);
        out[i] = h.max(min);
        left -= h;
    }
    out
}

/// Heights for contents that would take `natural`, sharing `available`, some of them
/// resized to `set`: those get it, top to bottom, no more than they need and leaving `min`
/// for each other one. The others share what is left as [`share`] does.
pub fn share_set(natural: &[f32], set: &[Option<f32>], available: f32, min: f32) -> Vec<f32> {
    let mut out = vec![0.0; natural.len()];
    let mut left = available;
    let mut pending = natural.len();
    for (i, s) in set.iter().enumerate() {
        if let Some(s) = *s {
            pending -= 1;
            let h = s.min(natural[i]).min(left - min * pending as f32).max(min);
            out[i] = h;
            left -= h;
        }
    }
    let free: Vec<usize> = (0..natural.len()).filter(|&i| set[i].is_none()).collect();
    let wanted: Vec<f32> = free.iter().map(|&i| natural[i]).collect();
    for (&i, h) in free.iter().zip(share(&wanted, left.max(0.0), min)) {
        out[i] = h;
    }
    out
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
fn fold_arrow(ui: &mut Ui, folded: bool) -> Response {
    let size = ui.spacing().icon_width;
    let (_, r) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let openness = if folded { 0.0 } else { 1.0 };
    egui::collapsing_header::paint_default_icon(ui, openness, &r);
    r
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
    fn small_panels_get_what_they_need_and_big_ones_share() {
        // All fit.
        assert_eq!(share(&[50.0, 100.0], 400.0, 10.0), vec![50.0, 100.0]);
        // 600 for three: 50 fits, the two others share 550.
        assert_eq!(
            share(&[500.0, 50.0, 900.0], 600.0, 10.0),
            vec![275.0, 50.0, 275.0]
        );
        // Never below the minimum.
        assert_eq!(share(&[500.0, 500.0], 40.0, 60.0), vec![60.0, 60.0]);
        // Unmeasured panels share equally.
        let inf = f32::INFINITY;
        assert_eq!(share(&[inf, inf], 300.0, 10.0), vec![150.0, 150.0]);
    }

    #[test]
    fn resized_panels_keep_their_height_and_the_others_share_the_rest() {
        let inf = f32::INFINITY;
        // Layers given 200, Properties the rest.
        assert_eq!(
            share_set(&[inf, inf], &[Some(200.0), None], 600.0, 60.0),
            vec![200.0, 400.0]
        );
        // No more than it needs.
        assert_eq!(
            share_set(&[120.0, inf], &[Some(300.0), None], 600.0, 60.0),
            vec![120.0, 480.0]
        );
        // Leaves the minimum to the others.
        assert_eq!(
            share_set(&[inf, inf, inf], &[Some(900.0), None, None], 600.0, 60.0),
            vec![480.0, 60.0, 60.0]
        );
        // None resized: as `share`.
        assert_eq!(
            share_set(&[50.0, inf], &[None, None], 400.0, 10.0),
            vec![50.0, 350.0]
        );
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
                PanelId::Print,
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
            PanelId::Print,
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
                PanelId::Print,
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
        // Below the last one.
        l.move_to(PanelId::Template, Target::Dock(Side::Right, None));
        assert_eq!(
            l.docked(Side::Right),
            [
                PanelId::Variables,
                PanelId::Layers,
                PanelId::Properties,
                PanelId::Template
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
                PanelId::Template
            ]
        );
        assert_eq!(
            l.docked(Side::Left),
            [
                PanelId::Page,
                PanelId::View,
                PanelId::Print,
                PanelId::ColorsInUse
            ]
        );
        // The left side can be emptied, and docked onto again.
        for id in [
            PanelId::Page,
            PanelId::View,
            PanelId::Print,
            PanelId::ColorsInUse,
        ] {
            l.move_to(id, Target::Window);
        }
        assert!(l.docked(Side::Left).is_empty());
        l.move_to(PanelId::Page, Target::Dock(Side::Left, None));
        assert_eq!(l.docked(Side::Left), [PanelId::Page]);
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
        assert_eq!(back.docked(Side::Left)[0], PanelId::Properties);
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
            old.docked(Side::Left)[..2],
            [PanelId::Template, PanelId::Properties]
        );
        assert_eq!(old.entries.len(), PanelId::ALL.len(), "Template added back");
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

    /// Labels standing for each panel's contents, many lines in Properties.
    struct Labels;

    impl Contents for Labels {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) -> Option<f32> {
            let lines = if id == PanelId::Properties { 60 } else { 2 };
            for k in 0..lines {
                ui.label(format!("{id:?} line {k}"));
            }
            // Layers stands for a long list of layers, filling the height it gets.
            if id.scrolls_itself() {
                ui.add_space(ui.available_height());
            }
            id.scrolls_itself().then_some(400.0)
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

    /// Labels, and in Template a line wider than the left side's minimum width.
    struct Wide;

    impl Contents for Wide {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) -> Option<f32> {
            if id == PanelId::Template {
                ui.add_sized([320.0, 14.0], egui::Label::new("wide"));
            }
            Labels.contents(ui, id)
        }
    }

    /// Properties `rows` labels high, keeping the width its contents had.
    struct Rows {
        rows: usize,
        width: f32,
    }

    impl Contents for Rows {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) -> Option<f32> {
            if id == PanelId::Properties {
                self.width = ui.max_rect().width();
                for _ in 0..self.rows {
                    ui.label("row");
                }
            }
            None
        }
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

    /// Labels, and in Template a line `more` points wider than it is given.
    struct Greedy {
        more: f32,
    }

    impl Contents for Greedy {
        fn contents(&mut self, ui: &mut Ui, id: PanelId) -> Option<f32> {
            if id == PanelId::Template {
                ui.add_sized(
                    [ui.available_width() + self.more, 14.0],
                    egui::Label::new("x"),
                );
            }
            Labels.contents(ui, id)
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

        // Template, to the middle of the window: it floats where it was dropped.
        let from = h.title(PanelId::Template);
        h.drag(from, pos2(450.0, 300.0));
        assert_eq!(h.layout.place(PanelId::Template), Place::Floating);
        let title = h.title(PanelId::Template);
        assert!(
            (title.y - 300.0).abs() < 20.0,
            "floats under the pointer: {title:?}"
        );

        // Dragged by its title, the floating panel follows, then docks on the left.
        let left_dock = h.find("Page line 0").unwrap();
        // On Page's title, above its middle.
        h.drag(title, pos2(left_dock.center().x, left_dock.top() - 8.0));
        assert_eq!(h.layout.docked(Side::Left)[0], PanelId::Template);
    }

    #[test]
    fn dragging_a_title_up_or_down_reorders_its_side() {
        use PanelId::*;
        let mut h = Harness::new(Layout::default());
        // Print, onto Page's title (the top half of Page): above it.
        let (from, to) = (h.title(Print), h.title(Page));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [Template, Print, Page, View, ColorsInUse, Variables]
        );
        // Template, below the last panel: at the bottom.
        let (from, to) = (h.title(Template), h.title(Variables) + vec2(0.0, 30.0));
        h.drag(from, to);
        assert_eq!(
            h.layout.docked(Side::Left),
            [Print, Page, View, ColorsInUse, Variables, Template]
        );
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

    #[test]
    fn a_crowded_side_shares_its_height_and_folds_from_titles() {
        let mut h = Harness::new(Layout::default());
        // Properties' 60 lines do not fit: it scrolls, its last line out of sight.
        assert!(h.find("Properties line 0").is_some());
        assert!(h.find("Properties line 59").is_none());
        let layers = h.find("Layers line 0").unwrap();
        assert!(layers.top() < 100.0, "Layers keeps its place: {layers:?}");
        // A click on a title folds the panel.
        let title = h.title(PanelId::Layers);
        h.pointer(title, None);
        h.pointer(title, Some(true));
        h.pointer(title, Some(false));
        assert!(h.layout.is_folded(PanelId::Layers));
        assert!(h.find("Layers line 0").is_none());
        assert!(h.find(PanelId::Layers.title()).is_some(), "the title stays");
    }

    #[test]
    fn dragging_the_line_between_docked_panels_resizes_them() {
        let mut h = Harness::new(Layout::default());
        let before = h.title(PanelId::Properties);
        // The line is just above Properties' title.
        let line = h.find(PanelId::Properties.title()).unwrap().center_top() - vec2(0.0, 7.0);
        h.drag(line, line - vec2(0.0, 100.0));
        assert!(h.layout.entry(PanelId::Layers).height.is_some());
        let after = h.title(PanelId::Properties);
        assert!(
            (before.y - after.y - 100.0).abs() < 2.0,
            "Properties moved up: {before:?} -> {after:?}"
        );
        // Kept in the layout.
        let json = serde_json::to_string(&h.layout).unwrap();
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(
            back.entry(PanelId::Layers).height,
            h.layout.entry(PanelId::Layers).height
        );
        // A double-click gives Layers the height it needs again.
        let line = h.find(PanelId::Properties.title()).unwrap().center_top() - vec2(0.0, 7.0);
        for _ in 0..2 {
            h.pointer(line, Some(true));
            h.pointer(line, Some(false));
        }
        assert_eq!(h.layout.entry(PanelId::Layers).height, None);
        // Docked elsewhere, it forgets the height it was given.
        h.layout.entry_mut(PanelId::Layers).height = Some(200.0);
        h.layout
            .move_to(PanelId::Layers, Target::Dock(Side::Left, None));
        assert_eq!(h.layout.entry(PanelId::Layers).height, None);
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
        assert_eq!(t(800.0, 600.0), Some((Side::Right, None)));
        // The left side has no panel this frame: its zone at the window's edge.
        assert_eq!(t(10.0, 400.0), Some((Side::Left, None)));
        assert_eq!(t(400.0, 400.0), None);
    }
}
