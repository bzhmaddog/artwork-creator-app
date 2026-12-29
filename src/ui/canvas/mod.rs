//! The artwork canvas: pan/zoom camera, page, layers, template elements and selection gizmo.

pub mod points;
pub mod text;

mod before_after;
mod corners;
mod drag;
mod draw;
mod handles;
mod measure;
pub(crate) use measure::diameter_mark;
mod navigate;
mod reference_tiles;
mod rulers;
mod snap;
mod tools;
pub use draw::element_colors;
use draw::paint;
use handles::{
    Hot, corners_of, edge_axis, edge_handles, group_box, group_rotate_handle, handles,
    layer_to_select, len, rotate_vec, topmost_hit,
};
pub use rulers::clear_guides;
use rulers::{
    guide_at, guide_cursor, guide_dialog, guide_line, guide_targets, paint_rulers, ruler_input,
};
use snap::{Bounds, item_boxes, item_line, snap_axis, snap_points};
pub(crate) use snap::{Guides, guides, nearest_snap};
pub use tools::{TOOLS, active_tool, can_paint, clear_paint, has_paint};
use tools::{
    canvas_frames, eyedropper_input, paint_brush, paint_dropper_sample, paint_input, template_bar,
    tool_bar,
};

use egui::epaint::Vertex;
use egui::{
    Color32, CursorIcon, Event, Key, Mesh, MouseWheelUnit, PointerButton, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Vec2, pos2, vec2,
};

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::document::{Affine, Document, Guide, Homography, Layer, Node, P2, Transform, is_convex};
use crate::i18n::tr;
use crate::render::{self, SceneNode};
use crate::render::{Cuts, PlacedElement};
use crate::template::ElementKind;
pub use crate::ui::canvas::points::{Drawing, PointEdit};
use crate::ui::layers;
pub use before_after::BeforeAfter;
pub use corners::Corners;
pub use measure::{Mark, Measure, MeasureKind, length_field, parse_length, shape_label_rect};

/// Screen points per mm when the page is shown at real size on a 96 DPI screen.
pub const REAL_SIZE_ZOOM: f32 = 96.0 / 25.4;
/// Screen points per mm at the farthest zoom: 30 %.
const MIN_ZOOM: f32 = 0.3 * REAL_SIZE_ZOOM;
/// Screen points per mm at the closest zoom: about 21000 %, a hundredth of a mm 8 points
/// across (shapes are drawn sharp at any zoom in the template editor).
const MAX_ZOOM: f32 = 800.0;
const HANDLE_RADIUS: f32 = 6.0;
const ROTATE_HANDLE_OFFSET: f32 = 26.0;
/// Smallest width or height an edge drag can squash a layer to.
const MIN_STRETCH_MM: f32 = 0.5;
/// Grid cells per side when drawing a distorted layer, so the preview is close to a
/// true perspective (a single textured quad bends along its diagonal).
const WARP_GRID: usize = 16;
/// Color of the selection and of the anchor an image snapped to: crimson, apart from
/// the template elements' default colors (magenta, blue, orange, green).
const ACCENT: Color32 = crate::ui::tokens::ACCENT;
/// Color of the safe-area guide, apart from the template element colors.
const SAFE_AREA_COLOR: Color32 = crate::ui::tokens::SAFE_AREA;
const BLEED_LINE_COLOR: Color32 = crate::ui::tokens::BLEED_LINE;
/// Longest side of the offscreen render of a semi-transparent group.
const MAX_GROUP_PREVIEW_SIDE: f32 = 2048.0;
/// How close (screen points) an image's center or corner must come to an anchor to snap.
const SNAP_RADIUS: f32 = 10.0;
/// Shortest straight side of the outline that layers snap to, in mm.
const MIN_GUIDE_SIDE_MM: f32 = 2.0;
/// Half the size of the cross marking an anchor, in screen points.
const ANCHOR_MARK: f32 = 5.0;
/// Width of the rulers along the canvas' top and left edges, in screen points.
const RULER: f32 = 20.0;
/// Shortest distance between two numbered marks on a ruler, in screen points.
const RULER_LABEL_SPACING: f32 = 50.0;
/// How close (screen points) the pointer must come to a guide to grab it.
const GUIDE_GRAB: f32 = 4.0;
/// Color of the guides: cyan, apart from the template element colors and the accent.
const GUIDE_COLOR: Color32 = crate::ui::tokens::GUIDE;

/// Maps page mm to the screen: zoom and pan.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Screen points per mm.
    pub zoom: f32,
    /// Screen offset of the page's top-left corner from the canvas' top-left corner.
    pub pan: Vec2,
    /// The farthest zoom out: [MIN_ZOOM], or the zoom last fitted below it (a page or what
    /// is revealed too large for it), so a view fitted there can be zoomed in and back out.
    pub floor: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 2.0,
            pan: Vec2::ZERO,
            floor: MIN_ZOOM,
        }
    }
}

/// Draws shapes proposed but not added yet (see [`CanvasState::proposed`]): dotted in the
/// accent color over a wider line of the background's, to stand out on any image.
fn paint_proposed(
    painter: &egui::Painter,
    rings: &[Vec<P2>],
    cam: Camera,
    rect: Rect,
    look: &points::Look,
) {
    for ring in rings {
        let mut pts: Vec<Pos2> = ring.iter().map(|&p| cam.to_screen(rect, p)).collect();
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
        painter.add(Shape::line(pts.clone(), Stroke::new(4.0, look.background)));
        painter.extend(Shape::dashed_line(
            &pts,
            Stroke::new(2.0, look.accent),
            5.0,
            4.0,
        ));
    }
}

impl CanvasState {
    /// Where the tool bar over the canvas' top left was last drawn, on screen.
    pub(crate) fn bar_rect(&self) -> Rect {
        self.bar_rect
    }

    /// Brings the page area from `lo` to `hi` (mm) into view, the zoom kept unless it must
    /// change: left as it is when it is already in sight (clear of the canvas' edges),
    /// moved to the middle when it fits at this zoom, else zoomed out to fit it (as
    /// [Self::reveal] frames it).
    pub fn bring_into_view(&mut self, lo: P2, hi: P2) {
        let rect = self.rect;
        let margin = 40.0;
        let view = rect.shrink(margin);
        if !view.is_positive() {
            return;
        }
        let shown = Rect::from_two_pos(
            self.camera.to_screen(rect, lo),
            self.camera.to_screen(rect, hi),
        );
        if view.contains_rect(shown) {
            return;
        }
        if shown.width() <= view.width() && shown.height() <= view.height() {
            self.camera.pan += view.center() - shown.center();
            return;
        }
        self.reveal(lo, hi, 0.0);
    }

    /// Frames the page area from `lo` to `hi` (mm) for something the user is asked about,
    /// clear of `bottom` points along the canvas' bottom edge (a bar over it): centered,
    /// zoomed in close: it fills about half the view (with up to `MAX_ROOM_MM` around it,
    /// `MIN_FRAME_MM` across at the least), so even a small hole is seen large, and a
    /// spread of holes or the outline fits whole.
    pub fn reveal(&mut self, lo: P2, hi: P2, bottom: f32) {
        /// The most room shown around what is revealed, on each axis in all, in mm.
        const MAX_ROOM_MM: f32 = 20.0;
        /// The smallest width and height shown, in mm.
        const MIN_FRAME_MM: f32 = 12.0;
        let rect = self.rect;
        let margin = 40.0;
        let view = Rect::from_min_max(
            rect.min + vec2(margin, margin),
            rect.max - vec2(margin, margin + bottom),
        );
        if !view.is_positive() {
            return;
        }
        let shape = vec2(hi[0] - lo[0], hi[1] - lo[1]);
        let room = shape.max_elem().min(MAX_ROOM_MM);
        let size = (shape + vec2(room, room)).max(vec2(MIN_FRAME_MM, MIN_FRAME_MM));
        let fit = (view.width() / size.x).min(view.height() / size.y);
        // Below the farthest zoom if needed, so what is revealed shows whole.
        self.camera.zoom = fit.min(MAX_ZOOM);
        self.camera.floor = MIN_ZOOM.min(self.camera.zoom);
        let middle = vec2((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
        self.camera.pan = view.center() - rect.min - middle * self.camera.zoom;
    }
}

impl Camera {
    /// Page mm to a screen position.
    pub fn to_screen(self, rect: Rect, p: P2) -> Pos2 {
        rect.min + self.pan + vec2(p[0], p[1]) * self.zoom
    }

    /// Page mm to screen points, as an affine map.
    pub fn affine(self, rect: Rect) -> Affine {
        let o = rect.min + self.pan;
        Affine::scale(self.zoom, self.zoom).then(Affine::translate(o.x, o.y))
    }

    /// Screen position to page mm.
    pub fn to_mm(self, rect: Rect, s: Pos2) -> P2 {
        let v = (s - rect.min - self.pan) / self.zoom;
        [v.x, v.y]
    }

    /// Zooms by `factor`, keeping the point under `anchor` fixed.
    pub fn zoom_at(&mut self, rect: Rect, anchor: Pos2, factor: f32) {
        let mm = self.to_mm(rect, anchor);
        // A view fitted below the farthest zoom can zoom in and back out to the fit, not
        // further out.
        let floor = self.floor.min(MIN_ZOOM);
        self.zoom = (self.zoom * factor).clamp(floor.min(self.zoom), MAX_ZOOM);
        self.pan = anchor - rect.min - vec2(mm[0], mm[1]) * self.zoom;
    }

    /// Zooms and centers so the whole page fits, with a margin: below the farthest zoom
    /// for a page too large for it.
    pub fn fit(&mut self, rect: Rect, page: P2) {
        let margin = 0.92;
        self.zoom = (rect.width() / page[0])
            .min(rect.height() / page[1])
            .min(MAX_ZOOM)
            * margin;
        self.floor = MIN_ZOOM.min(self.zoom);
        self.pan = (rect.size() - vec2(page[0], page[1]) * self.zoom) / 2.0;
    }
}

/// What a drag on the canvas does.
#[derive(Clone, Copy, PartialEq)]
enum DragKind {
    Move,
    Scale,
    Rotate,
    /// Moves one corner on its own (perspective distortion).
    Distort(usize),
    /// Stretches along one image axis from the middle of an edge: top, right, bottom, left.
    Stretch(usize),
    /// Turns the layer in 3D (Ctrl+drag on it): up and down tilt its top, left and right
    /// its sides.
    Tilt,
    /// Turns a group's layers around this point (page mm), its middle.
    RotateGroup(P2),
}

/// Degrees of 3D tilt per screen pixel dragged.
const TILT_DEG_PER_PX: f32 = 0.5;

/// Middles of the image edges in unit-square coordinates: top, right, bottom, left.
const EDGE_MIDS: [P2; 4] = [[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]];

/// A drag in progress on the canvas.
struct Drag {
    kind: DragKind,
    /// Layers being moved with their starting placement. Scale and rotate use only one.
    layers: Vec<(u64, Transform)>,
    start_mouse: P2,
    /// Moving a layer whose position is linked: it stays linked until released. Released
    /// within `LINK_HOLD_RADIUS` of where it started (`held`), it goes back; farther, it
    /// is unlinked.
    linked: bool,
    /// The linked layer is within `LINK_HOLD_RADIUS` of where it started.
    held: bool,
    /// The other items' boxes that moving, resizing or stretching snaps to, when
    /// snapping to them is on.
    items: Vec<Bounds>,
}

/// How far a layer whose position is linked can be dragged and released without
/// unlinking it, in screen points.
const LINK_HOLD_RADIUS: f32 = 40.0;

/// A semi-transparent group rendered offscreen, so that its children blend with each
/// other first and the group's opacity applies once, as in the export.
struct GroupPreview {
    key: u64,
    texture: egui::TextureHandle,
    /// Page area covered by the texture: min and max corners in mm.
    rect_mm: (P2, P2),
}

/// What the template cuts away, rendered over the page: paper covering it, and
/// hatching over that.
struct CutPreview {
    key: u64,
    texture: egui::TextureHandle,
    hatch: egui::TextureHandle,
}

/// The cut preview's hatching, in pixels of its texture: from one line to the next
/// along the diagonal, and a line's width. The texture follows the zoom in powers of
/// two, so on screen they are between one and two thirds of that.
const HATCH_PERIOD: f32 = 14.0;
const HATCH_WIDTH: f32 = 2.5;
/// The hatching's color, straight RGBA: shows over paper and over artwork alike.
const HATCH_COLOR: [u8; 4] = [120, 120, 120, 200];

/// Canvas state that lasts across frames: view, drag, display options and caches.
pub struct CanvasState {
    /// Current view.
    pub camera: Camera,
    /// Re-fit the page on the next frame.
    pub fit_pending: bool,
    /// Draw the template's lines at all.
    pub show_template: bool,
    /// Per template element, in the template's order: lines shown, and their color
    /// (the element's own, set when the template is loaded).
    pub element_show: Vec<bool>,
    pub element_color: Vec<Color32>,
    /// Cover and hatch what is cut out of the panel: outside the outline, inside the
    /// holes.
    pub preview_cuts: bool,
    /// What is cut out of the panel, whatever the export prints there; set by the app.
    pub cuts: Cuts,
    /// The cut preview shows the bleed: the holes shrunk and the outline grown by it.
    /// Off, it follows the cut lines themselves. The export always uses the bleed.
    pub preview_bleed: bool,
    /// Show the safe area's dashed guide, when the project has one.
    pub preview_safe_area: bool,
    /// Opacity of the cut preview: below 1, what will be cut stays faintly visible.
    pub cut_opacity: f32,
    cut_preview: Option<CutPreview>,
    /// The safe area's width inside the cut lines, in mm; 0 shows no guide.
    pub safe_margin_mm: f32,
    /// The safe-area guide's rings in page mm, and the key they were made for.
    safe_area: Option<(u64, Vec<Vec<P2>>)>,
    /// The bleed line's rings in page mm, and the key they were made for.
    bleed_line: Option<(u64, Vec<Vec<P2>>)>,
    /// Mouse position on the page, for the status bar.
    pub cursor_mm: Option<P2>,
    /// Image centers, corners and edge middles snap to the centers of the template's
    /// shapes while dragged. Holding Alt turns it off for the drag.
    pub snap_to_centers: bool,
    /// The center the dragged image snapped to this frame, in page mm, to highlight it.
    snapped: Option<P2>,
    /// A layer just dropped on a template point: the app offers to link its position
    /// to it, and takes this.
    pub link_offer: Option<LinkOffer>,
    /// Edges and centers of layers snap to the page's and the template outline's edges
    /// while moved or resized. Holding Alt turns it off for the drag.
    pub snap_to_edges: bool,
    /// The guides the dragged layer snapped to this frame: a vertical line's x and a
    /// horizontal line's y, in page mm, to show them.
    snapped_guides: [Option<f32>; 2],
    /// For each of those lines, the other item it belongs to, if any: the line is then
    /// drawn between the two.
    snapped_items: [Option<Bounds>; 2],
    /// Show rulers along the canvas' top and left edges; guides are dragged out of them.
    pub show_rulers: bool,
    /// Show the project's guides. Hidden guides are neither snapped to nor moved.
    pub show_guides: bool,
    /// Edges and centers of layers snap to the guides while moved or resized, and a
    /// dragged guide snaps to the layers, the page and the outline. Holding Alt turns it
    /// off for the drag.
    pub snap_to_guides: bool,
    /// Edges and centers of layers snap to those of the other visible layers and
    /// groups while moved or resized. Holding Alt turns it off for the drag.
    pub snap_to_items: bool,
    /// The guides can't be moved, deleted or edited on the canvas.
    pub lock_guides: bool,
    /// The guide being dragged: its index in `Document::guides`.
    guide_drag: Option<usize>,
    /// The guide under the pointer, to highlight it.
    guide_hover: Option<usize>,
    /// The guide whose position is being typed, after a double click on it.
    pub guide_edit: Option<GuideEdit>,
    /// Another version of the template, shown left of a divider to compare it with the
    /// project's (right of it); set by the app.
    pub compare: Option<Compare>,
    /// Where the divider stands, as a fraction of the canvas' width.
    compare_split: f32,
    /// The other version's cut preview, safe-area guide and bleed line, kept apart from
    /// the project's.
    compare_cut_preview: Option<CutPreview>,
    compare_safe_area: Option<(u64, Vec<Vec<P2>>)>,
    compare_bleed_line: Option<(u64, Vec<Vec<P2>>)>,
    /// Where the canvas is on screen, rulers left out.
    pub(crate) rect: Rect,
    /// Where the canvas is on screen, rulers included.
    full_rect: Rect,
    /// Where the tool bar over the canvas' top left was last drawn, on screen: what is
    /// shown over the canvas (the scale's label) keeps out of it.
    bar_rect: Rect,
    drag: Option<Drag>,
    /// A left drag that started off the page, on nothing it grabs, pans the view.
    panning: bool,
    /// Typing in a text layer on the canvas, after a double click on it.
    pub typing: Option<text::Typing>,
    /// Editing the points of a line, polyline or polygon, after a double click on it.
    pub points: Option<PointEdit>,
    /// A line, polyline or polygon being drawn point by point, after picking it in the
    /// Shape menu.
    pub drawing: Option<Drawing>,
    /// The template reference's scale being set by a known length (see `measure`).
    pub measure: Option<Measure>,
    /// The corners of the panel on the reference while its perspective is fixed: nothing
    /// else is done on the canvas then. Set by the app.
    pub corners: Option<Corners>,
    /// The reference compared with it straightened or corrected, before that is answered:
    /// nothing else is done on the canvas then. Set by the app.
    pub before_after: Option<BeforeAfter>,
    /// Seen, moved around and compared, but nothing on it can be changed.
    pub view_only: bool,
    /// What Scale measures: the sub-tool picked last.
    pub measure_kind: MeasureKind,
    /// Shapes proposed but not added yet (Detect shapes' choices), as closed rings on the
    /// page in mm: drawn dotted over everything. Set by the app.
    pub proposed: Vec<Vec<P2>>,
    /// The template's hole pointed at in the Template panel, drawn as `proposed` is. Set
    /// by the panel in each frame, and drawn once.
    pub pointed: Option<Vec<P2>>,
    /// The paint tool picked last and its settings; painting in the selected closed
    /// shape replaces selecting and moving. The tool is kept while no such shape is
    /// selected, and in hand again once one is (see [`active_tool`]).
    pub brushes: crate::document::paint::Brushes,
    /// The eyedropper is in hand: a click on the canvas takes the artwork's color there
    /// (see [`eyedropper_input`]). The paint tool picked last is kept.
    pub eyedropper: bool,
    /// The colors added with the eyedropper (Ctrl+click), last first: first among the
    /// colors in use, in the Colors in use panel and in every color picker.
    pub picked: Vec<[u8; 4]>,
    /// Where the eyedropper was on the page last, and the color there.
    dropper_sample: Option<(P2, Option<[u8; 4]>)>,
    /// The selection's handle under the pointer, or being dragged, drawn highlighted.
    hot: Option<Hot>,
    /// Each command's shortcut as text, for the tool bar's tooltips; set by the app.
    pub keys: HashMap<crate::ui::shortcuts::Command, String>,
    /// The stroke being painted: x, y on the page (mm) and the pen's pressure.
    painting: Vec<[f32; 3]>,
    /// The pen's pressure during the stroke, when the system reports one.
    pen_pressure: Option<f32>,
    /// The stroke being painted, drawn as it will be.
    paint_preview: Option<egui::TextureHandle>,
    group_previews: HashMap<u64, GroupPreview>,
    /// The template's reference, a drawing, drawn sharp at the zoom.
    reference_tiles: reference_tiles::ReferenceTiles,
    /// The page background's gradient drawn small, with what it was drawn from.
    background: Option<(u64, egui::TextureHandle)>,
}

impl Default for CanvasState {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            fit_pending: true,
            show_template: true,
            element_show: Vec::new(),
            element_color: Vec::new(),
            preview_cuts: true,
            cuts: Cuts::default(),
            preview_bleed: true,
            preview_safe_area: true,
            cut_opacity: 0.8,
            cut_preview: None,
            safe_margin_mm: 0.0,
            safe_area: None,
            bleed_line: None,
            cursor_mm: None,
            snap_to_centers: true,
            snapped: None,
            link_offer: None,
            snap_to_edges: true,
            snapped_guides: [None; 2],
            snapped_items: [None; 2],
            show_rulers: true,
            show_guides: true,
            snap_to_guides: true,
            snap_to_items: true,
            lock_guides: false,
            guide_drag: None,
            guide_hover: None,
            guide_edit: None,
            compare: None,
            compare_split: 0.5,
            compare_cut_preview: None,
            compare_safe_area: None,
            compare_bleed_line: None,
            rect: Rect::NOTHING,
            full_rect: Rect::NOTHING,
            bar_rect: Rect::NOTHING,
            drag: None,
            panning: false,
            typing: None,
            points: None,
            drawing: None,
            measure: None,
            corners: None,
            before_after: None,
            view_only: false,
            measure_kind: MeasureKind::Distance,
            proposed: Vec::new(),
            pointed: None,
            group_previews: HashMap::new(),
            reference_tiles: Default::default(),
            background: None,
            brushes: Default::default(),
            eyedropper: false,
            picked: Vec::new(),
            dropper_sample: None,
            hot: None,
            keys: HashMap::new(),
            painting: Vec::new(),
            paint_preview: None,
            pen_pressure: None,
        }
    }
}

/// A layer dropped on a template shape's center, whose position can be linked to it.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkOffer {
    pub layer: u64,
    /// The shape's id in the template.
    pub point: String,
    /// The layer's center less the shape's, in mm.
    pub offset: P2,
}

/// Another version of the template, compared with the project's on the canvas.
pub struct Compare {
    /// Its elements, placed on the page.
    pub elements: Vec<PlacedElement>,
    /// Their line colors, set in that template (see `element_colors`).
    pub colors: Vec<Color32>,
    /// What each side shows, written at the top of the canvas: left, then right.
    pub labels: [String; 2],
    /// It is shown left of the divider (else right): the older version left, the newer
    /// right.
    pub on_left: bool,
    /// What the other side shows instead of the project's template, with its colors:
    /// an installed template compared with one being imported.
    pub own: Option<(Vec<PlacedElement>, Vec<Color32>)>,
}

/// The guide whose position is being typed: its index in `Document::guides`, and the
/// value typed so far, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuideEdit {
    pub index: usize,
    pub at: f32,
    /// Give the field the keyboard focus on the next frame.
    focus: bool,
}

/// The View panel's display settings, kept with the app's preferences (not the
/// project): whether the canvas shows the template's lines, how it previews the cuts,
/// the bleed and the safe area, and whether it shows the rulers and the guides.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Previews {
    template: bool,
    cuts: bool,
    cut_opacity: f32,
    bleed: bool,
    safe_area: bool,
    safe_margin_mm: f32,
    rulers: bool,
    guides: bool,
}

impl Default for Previews {
    fn default() -> Self {
        let s = CanvasState::default();
        Self {
            template: s.show_template,
            cuts: s.preview_cuts,
            cut_opacity: s.cut_opacity,
            bleed: s.preview_bleed,
            safe_area: s.preview_safe_area,
            safe_margin_mm: s.safe_margin_mm,
            rulers: s.show_rulers,
            guides: s.show_guides,
        }
    }
}

/// Where they are kept.
const PREVIEWS_KEY: &str = "canvas_previews";

impl CanvasState {
    /// The layers whose linked position a drag holds until it is released:
    /// [`crate::document::variables::apply`] leaves them alone.
    pub fn held_layers(&self) -> Vec<u64> {
        match &self.drag {
            Some(d) if d.linked => d.layers.iter().map(|(id, _)| *id).collect(),
            _ => Vec::new(),
        }
    }

    /// The canvas with the display settings saved by a previous session.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let p: Previews = storage
            .and_then(|s| eframe::get_value(s, PREVIEWS_KEY))
            .unwrap_or_default();
        Self {
            show_template: p.template,
            preview_cuts: p.cuts,
            cut_opacity: p.cut_opacity.clamp(0.0, 1.0),
            preview_bleed: p.bleed,
            preview_safe_area: p.safe_area,
            safe_margin_mm: p
                .safe_margin_mm
                .clamp(0.0, crate::export::marks::MAX_MARGIN_MM),
            show_rulers: p.rulers,
            show_guides: p.guides,
            ..Default::default()
        }
    }

    /// Keeps its display settings for the next session.
    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let p = Previews {
            template: self.show_template,
            cuts: self.preview_cuts,
            cut_opacity: self.cut_opacity,
            bleed: self.preview_bleed,
            safe_area: self.preview_safe_area,
            safe_margin_mm: self.safe_margin_mm,
            rulers: self.show_rulers,
            guides: self.show_guides,
        };
        eframe::set_value(storage, PREVIEWS_KEY, &p);
    }

    /// `p` (page mm) if it is well inside the visible part of the canvas, otherwise the
    /// middle of the view: where to put something new so that it can be seen.
    pub fn in_view(&self, p: P2) -> P2 {
        if !self.rect.is_positive() {
            return p;
        }
        let inner = self.rect.shrink2(self.rect.size() * 0.1);
        if inner.contains(self.camera.to_screen(self.rect, p)) {
            p
        } else {
            self.camera.to_mm(self.rect, self.rect.center())
        }
    }

    /// Shows the whole of the box from `lo` to `hi` (page mm), clear of the bottom `below`
    /// screen points of the canvas; the view stays when it shows it already.
    pub fn show_box(&mut self, lo: P2, hi: P2, below: f32) {
        let mut room = self.rect;
        room.max.y -= below.min(room.height() / 2.0);
        let shown = |p| room.contains(self.camera.to_screen(self.rect, p));
        if !room.is_positive() || shown(lo) && shown(hi) {
            return;
        }
        let room = room.shrink(16.0);
        let size = vec2(hi[0] - lo[0], hi[1] - lo[1]).max(vec2(1.0, 1.0));
        let zoom = (room.width() / size.x).min(room.height() / size.y);
        // Below the farthest zoom if needed, as [Self::reveal].
        self.camera.zoom = zoom.min(MAX_ZOOM);
        self.camera.floor = MIN_ZOOM.min(self.camera.zoom);
        let middle = vec2(lo[0] + hi[0], lo[1] + hi[1]) / 2.0;
        self.camera.pan = room.center() - self.rect.min - middle * self.camera.zoom;
        self.fit_pending = false;
    }

    /// Starts typing in a text layer on the canvas, all of its text selected.
    pub fn type_in(&mut self, layer: &Layer) {
        let n = layer.text.as_ref().map_or(0, |t| t.content.chars().count());
        text::begin(&mut self.typing, layer.id, 0, n);
    }

    /// Zooms around the center of the canvas (toolbar buttons).
    pub fn zoom_centered(&mut self, factor: f32) {
        if self.rect.is_positive() {
            self.camera.zoom_at(self.rect, self.rect.center(), factor);
        }
    }

    /// Sets an absolute zoom around the center of the canvas.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom_centered(zoom / self.camera.zoom);
    }
}

/// Draws the canvas and handles its input. Returns true if the document changed.
pub fn show(
    ui: &mut egui::Ui,
    doc: &mut Document,
    elements: &[PlacedElement],
    selected: &mut Option<u64>,
    state: &mut CanvasState,
) -> bool {
    // The rulers take a band along the top and left edges.
    let full = ui.available_rect_before_wrap();
    let rect = if state.show_rulers {
        Rect::from_min_max(full.min + vec2(RULER, RULER), full.max)
    } else {
        full
    };
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let mut changed = false;
    // The cursor as the panels and windows drawn so far left it: the canvas' own only
    // show over the canvas itself (see the end).
    let cursor_before = ui.ctx().output(|o| o.cursor_icon);

    navigate::fit(state, doc.page_mm(), full, rect);
    let on_divider = navigate::divider(ui, state, rect);

    // Only when no window, dialog or popup covers the canvas under the pointer.
    let hover = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|_| ui.rect_contains_pointer(rect));
    state.cursor_mm = hover.map(|p| state.camera.to_mm(rect, p));
    if let Some(pos) = hover {
        navigate::wheel(ui, &mut state.camera, rect, pos);
    }
    // Space pans, except while typing, where it is a space.
    let space = state.typing.is_none() && ui.input(|i| i.key_down(Key::Space));
    let panning_now = navigate::pan(ui, state, &response, space, hover);

    let f = drag::Frame::new(ui, doc, elements, state, rect);
    let cam = f.cam;
    let mut snapped = drag::Snapped::default();
    if state.show_rulers
        && state.guide_drag.is_none()
        && state.corners.is_none()
        && state.before_after.is_none()
        && !state.view_only
    {
        changed |= ruler_input(ui, doc, state, full, rect);
    }

    // A paint tool takes the left button: it paints or erases in the selected closed
    // shape instead of selecting. Esc goes back to selecting. Without one to paint in,
    // the tool waits for the next one.
    if (state.eyedropper || active_tool(doc, *selected, &state.brushes).is_some())
        && !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|i| i.key_pressed(Key::Escape))
    {
        state.brushes.tool = None;
        state.eyedropper = false;
    }
    let active = active_tool(doc, *selected, &state.brushes)
        .filter(|_| !state.eyedropper && !state.view_only);
    if active.is_none() {
        state.painting.clear();
    }
    let paint_tool = active.filter(|_| !space);
    if let Some(tool) = paint_tool {
        state.typing = None;
        state.drawing = None;
        state.points = None;
        changed |= paint_input(ui, doc, *selected, state, cam, rect, &response, tool);
    }
    // The eyedropper takes the left button too.
    let dropper = state.eyedropper && !space && doc.edited_template.is_none() && !state.view_only;
    if dropper {
        state.typing = None;
        state.drawing = None;
        state.points = None;
        eyedropper_input(ui, doc, state, cam, rect, &response);
    } else {
        state.dropper_sample = None;
    }

    // Setting the reference's scale takes the left clicks, and Esc.
    let measuring =
        !space && measure::input(ui, doc, &mut state.measure, cam, rect, &response, hover);
    // So do the corners of the panel, for its perspective.
    let cornering = corners::input(ui, &mut state.corners, cam, rect, &response, hover, space)
        || state.before_after.is_some()
        || state.view_only;
    let measuring = measuring || cornering;
    if measuring {
        state.typing = None;
        state.drawing = None;
        state.points = None;
    }

    // Typing on the canvas takes the clicks and drags on its text.
    let on_handle = hover.is_some_and(|p| f.handle_at(doc, *selected, p).is_some());
    let typing = text::input(
        ui,
        doc,
        *selected,
        &mut state.typing,
        cam,
        rect,
        &response,
        on_handle,
    );

    // Drawing a shape takes the left clicks; its points are edited once it is done.
    let keys = points::Keys {
        shift: f.shift,
        alt: f.alt,
        anchors: &f.anchors,
        snap_reach: f.snap_reach,
    };
    let drawn = points::draw_input(
        ui,
        doc,
        selected,
        &mut state.drawing,
        cam,
        rect,
        &response,
        keys,
    );
    if state.drawing.is_some() {
        state.points = None;
    }
    let mut points = points::input(
        ui,
        doc,
        *selected,
        &mut state.points,
        cam,
        rect,
        &response,
        keys,
    );
    points.took |= drawn.took;
    points.changed |= drawn.changed;
    points.snapped = points.snapped.or(drawn.snapped);
    changed |= points.changed;
    snapped.anchor = points.snapped;

    if !space && !typing.took && !points.took && paint_tool.is_none() && !dropper && !measuring {
        drag::press_input(ui, doc, selected, state, &response, &f);
    }
    changed |= text::field(ui, doc, &mut state.typing, cam, rect);
    if !cornering {
        changed |= drag::guide_input(ui, doc, state, &f, &mut snapped);
    }
    // The guide under the pointer, or the one dragged, is highlighted.
    state.guide_hover = state.guide_drag.or_else(|| {
        hover
            .filter(|_| !cornering)
            .filter(|_| {
                state.drag.is_none() && paint_tool.is_none() && !dropper && state.drawing.is_none()
            })
            .filter(|&p| !space && !points.over_handle && f.handle_at(doc, *selected, p).is_none())
            .and_then(|p| f.guide_under(doc, p))
    });

    drag::hold_linked(ui, doc, state, &f);
    if let Some(d) = &state.drag {
        changed |= drag::update(ui, doc, d, &response, &f, &mut snapped);
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            drag::release(doc, state);
            snapped = drag::Snapped::default();
        }
    } else if let Some(p) = hover
        && !space
        && !dropper
        && !panning_now
        && !typing.over_text
        && !points.took
        && !points.over_handle
        && !measuring
    {
        drag::hover_cursor(ui, doc, *selected, state.guide_hover, &f, p);
        state.hot = f.hot_at(doc, *selected, p);
    } else if state.drag.is_none() {
        state.hot = None;
    }

    state.snapped = snapped.anchor;
    state.snapped_guides = snapped.guides;
    state.snapped_items = snapped.items;
    paint(ui, doc, elements, *selected, state, rect, f.distorting);
    // The template editor has nothing to paint or pick colors for: its own tools instead.
    let paintable = can_paint(doc, *selected);
    if cornering {
        // No other tool meanwhile.
    } else if doc.edited_template.is_some() {
        template_bar(ui, doc, state, rect);
    } else if tool_bar(ui, state, rect, paintable, has_paint(doc, *selected)) && paintable {
        changed |= clear_paint(doc, *selected);
    }
    if dropper {
        paint_dropper_sample(ui, state, rect, hover);
    }
    text::paint(ui, doc, &state.typing, cam, rect);
    let painter = ui.painter_at(rect);
    let look = points::Look {
        accent: ACCENT,
        background: ui.visuals().extreme_bg_color,
    };
    points::paint(&painter, doc, &state.points, cam, rect, &look);
    points::paint_drawing(&painter, doc, &state.drawing, cam, rect, hover, keys, &look);
    measure::paint(ui, &state.measure, cam, rect, state.bar_rect, hover);
    corners::paint(&painter, &state.corners, cam, rect);
    before_after::paint(ui, &painter, state, rect);
    paint_proposed(&painter, &state.proposed, cam, rect, &look);
    paint_proposed(&painter, state.pointed.take().as_slice(), cam, rect, &look);
    // Outside the canvas, or over its tool bar, a window or a popup, even during a drag
    // that started on it: the cursor of what is there.
    if !ui.rect_contains_pointer(rect) {
        ui.ctx().output_mut(|o| o.cursor_icon = cursor_before);
    }
    if let Some(g) = state.guide_drag.and_then(|i| doc.guides.get(i)) {
        ui.ctx().set_cursor_icon(guide_cursor(g.vertical));
    }
    if on_divider {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if state.show_rulers {
        paint_rulers(ui, state, doc.page_mm(), full, rect);
    }
    changed |= guide_dialog(ui.ctx(), doc, state);
    changed |= measure::dialog(ui.ctx(), doc, &mut state.measure, cam, rect, state.bar_rect);
    changed
}

/// Half the width of the zone where the comparison's divider is grabbed, in screen
/// points.
const DIVIDER_GRAB: f32 = 6.0;

/// Half the size of the square around the divider's handle (a circle of radius 12)
/// where a press grabs the divider, in screen points.
const HANDLE_DEAD_ZONE: f32 = 24.0;

// For the widget gallery; here, after the code, as the translation keys' scan stops at the
// first test item.
#[cfg(test)]
pub use measure::paint_length_label;

#[cfg(test)]
mod tests;
