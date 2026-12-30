//! Layer list, its toolbar and the selected layer's or group's properties.

pub(crate) mod icons;
mod ops;
mod properties;
mod reference;
mod shape_properties;
mod text_properties;
pub(crate) use icons::paint_lock;
use icons::{
    TOOL, aspect_lock, clip_mark, error_mark, expander, eye_toggle, folder_icon, lock_toggle,
    thumbnail,
};
pub use icons::{Tool, field_icon, flat_button, icon_entry, tool_button, tool_icon};
pub use ops::copy_base;
use ops::name_mut;
pub use ops::{
    align, can_clip, can_step, delete, drop_allowed, drop_node, duplicate, flip_group,
    give_fresh_ids, group, group_middle, insertion_path, is_random_name, layers_bounds,
    linked_axes, movable_layers, move_step, move_to_end, name_copy, nudge, random_name,
    rotate_group, step_selection, toggle_clip, turned_about, ungroup,
};
use properties::{StyleIcon, choice, mm_field, mm_value, prop_grid, style_toggle, wide_row};
pub use properties::{field_frames, prefixed, prefixed_icon, properties_panel, section, unit};
pub use reference::reference_section;
use shape_properties::{shape_section, shape_size};
use text_properties::text_section;

use egui::collapsing_header::CollapsingState;
use egui::{
    Button, Color32, DragAndDrop, DragValue, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use std::collections::HashMap;

use crate::document::colors::ColorField;
use crate::document::shape::{self, Cap, DashStyle, Join, ShapeKind};
use crate::document::text::{self, FontLibrary, PathKind, TextAlign};
use crate::document::variables::{self, Field};
use crate::document::{BlendMode, Document, Group, Layer, Node, P2};
use crate::i18n::{tr, tr_noop, translate};
use crate::template::ElementKind;
use crate::ui::effects as effects_ui;
use crate::ui::shortcuts::Command;
use crate::ui::tokens::{BLOCK_GAP, COLUMN_GAP, PANEL_ROW_GAP};
use crate::ui::variables as variables_ui;

/// Width of one nesting level in the layer list.
const INDENT: f32 = crate::ui::tokens::LAYER_INDENT;
/// How near the line between two rows of the layer list Alt+click clips, in points.
const CLIP_BAND: f32 = 4.0;
const THUMB: f32 = crate::ui::tokens::THUMB;
const ICON: f32 = crate::ui::tokens::ICON_ROW;
/// Image layers printed below this resolution, in DPI, are flagged: they may look blurry.
const MIN_PRINT_DPI: f32 = 150.0;

/// State of the layers panel that lasts across frames.
#[derive(Default)]
pub struct LayersPanel {
    /// The layer whose pattern fill is to get an image: the app opens the file dialog.
    pub pick_pattern: Option<u64>,
    /// The angle in a group's "Rotate by" field, in degrees clockwise.
    pub group_turn_deg: f32,
    /// Width and height can be changed separately in Properties.
    pub free_aspect: bool,
    /// What the Align buttons line up with.
    pub align_to: AlignTo,
    /// Open the selected text layer's sections, for a new text layer.
    pub show_text: bool,
    /// Typed in the font list to narrow it.
    pub font_filter: String,
    /// Kind of shape added last, added again by the shortcut.
    pub shape_kind: ShapeKind,
    /// Kind of canvas (a closed shape to paint in) added last, added again by the
    /// shortcut.
    pub canvas_kind: ShapeKind,
    /// The shape layer whose points are being edited on the canvas.
    pub edit_points: Option<u64>,
    /// The point picked on the canvas while they are; set by the app.
    pub picked_point: Option<usize>,
    /// The point the canvas should pick, once Properties changed its corner (and with it
    /// the points' numbers); taken by the app.
    pub repick_point: Option<usize>,
    /// Something was cut or copied, for the rows' Paste entry; set by the app.
    pub can_paste: bool,
    /// Effects were copied, for Paste effects; set by the app.
    pub can_paste_effects: bool,
    /// Each command's shortcut as text, for tooltips and menus; set by the app.
    pub keys: HashMap<Command, String>,
    /// A template is edited: only shapes are added, into its elements.
    pub template_mode: bool,
    /// The edited template's outline is on its way (a shape to pick among an SVG file's,
    /// a polygon waiting for its first point): Outline is grayed out as when it has one.
    /// Set by the app.
    pub outline_coming: bool,
    /// The layer list was clicked last: Up and Down step through its rows.
    pub list_focused: bool,
    /// Scroll the list to the selected row, chosen with the keyboard.
    pub scroll_to_selected: bool,
    /// The list was scrolled out of sight with the side it is docked on, when last drawn.
    pub list_out_of_sight: bool,
    /// The selection the list last showed: in the template editor, a new one (picked on
    /// the canvas, say) opens the groups around it and scrolls to it.
    pub shown_selection: Option<u64>,
    /// In the template editor, each shape as the template was last saved (or opened),
    /// by layer id: Reset puts a shape back to it. Set by the app.
    pub saved_shapes: HashMap<u64, SavedShape>,
    /// Detect shapes or Import shapes is running or asking: Center the panel waits. Set
    /// by the app.
    pub shapes_busy: bool,
    /// In the template editor, the reference as the template was last saved (or opened):
    /// the reference section's Reset puts its position back to it. Set by the app.
    pub saved_reference: Option<SavedReference>,
    /// The row whose name is being typed in the list, and the name typed.
    pub renaming: Option<Renaming>,
}

/// A row's name being typed in the list (double-click or F2).
#[derive(Clone, Debug)]
pub struct Renaming {
    pub id: u64,
    pub text: String,
    /// Just started: the field takes the focus, its text selected.
    pub new: bool,
}

impl LayersPanel {
    /// Starts typing the name of `id` in the list.
    pub fn rename(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            self.renaming = Some(Renaming {
                id,
                text: String::new(),
                new: true,
            });
            self.scroll_to_selected = true;
        }
    }
}

/// A template shape's place and size as last saved: what Reset puts back.
#[derive(Clone, Debug)]
pub struct SavedShape {
    pub transform: crate::document::Transform,
    pub shape: crate::document::shape::Shape,
}

/// The template's reference as last saved: its layer (saving keeps its id, a file
/// chosen since has another), and where it was.
#[derive(Clone, Debug)]
pub struct SavedReference {
    pub id: u64,
    pub center: P2,
}

/// The template's reference of `doc` as it is, for [LayersPanel::saved_reference].
pub fn saved_reference(doc: &Document) -> Option<SavedReference> {
    crate::template::edit::reference(doc).map(|l| SavedReference {
        id: l.id,
        center: l.transform.center,
    })
}

/// The template's shapes of `doc` as they are, for [LayersPanel::saved_shapes].
pub fn saved_shapes(doc: &Document) -> HashMap<u64, SavedShape> {
    doc.leaves()
        .iter()
        .filter_map(|l| {
            let shape = l.layer.shape.as_deref()?.clone();
            Some((
                l.layer.id,
                SavedShape {
                    transform: l.layer.transform,
                    shape,
                },
            ))
        })
        .collect()
}

impl LayersPanel {
    /// A tooltip followed by its command's shortcut.
    fn hint(&self, text: &str, command: Command) -> String {
        crate::ui::shortcuts::with_key(text, self.keys.get(&command))
    }
}

/// What the Align buttons line the selection up with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlignTo {
    #[default]
    Page,
    Template,
}

/// An edge or center line to align to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    CenterX,
    Right,
    Top,
    CenterY,
    Bottom,
}

impl Align {
    pub const ALL: [Align; 6] = [
        Align::Left,
        Align::CenterX,
        Align::Right,
        Align::Top,
        Align::CenterY,
        Align::Bottom,
    ];

    /// Tooltip of its button.
    fn tip(self) -> &'static str {
        match self {
            Align::Left => tr!("ALIGN_LEFT"),
            Align::CenterX => tr!("ALIGN_CENTER_HORIZONTALLY"),
            Align::Right => tr!("ALIGN_RIGHT"),
            Align::Top => tr!("ALIGN_TOP"),
            Align::CenterY => tr!("ALIGN_CENTER_VERTICALLY"),
            Align::Bottom => tr!("ALIGN_BOTTOM"),
        }
    }
}

/// What happened in the panel this frame, for the app to act on.
#[derive(Default)]
pub struct LayersOutput {
    /// The document was modified.
    pub changed: bool,
    /// The Add button was clicked: open the image dialog.
    pub add_images: bool,
    /// The Text button was clicked: add a text layer.
    pub add_text: bool,
    /// A kind was picked from the Shape button's menu: add a shape layer.
    pub add_shape: Option<ShapeKind>,
    /// A kind was picked from the Canvas button's menu: add a closed shape to paint in.
    pub add_canvas: Option<ShapeKind>,
    /// Background was picked from the Shape button's menu: add a background layer.
    pub add_background: bool,
    /// Cut, Copy or Paste was picked in a row's menu, that row now selected.
    pub edit: Option<Edit>,
    /// Copy was picked in an effect's menu: the selected layer's effects, all of them
    /// (`Some(None)`) or the one at that index in its stack.
    pub copy_effects: Option<Option<usize>>,
    /// The Holes group button was clicked: add a holes group to the template.
    pub add_holes_group: bool,
    /// A shape kind was picked from the Outline button's menu: add the outline,
    /// a shape of that kind.
    pub add_outline: Option<ShapeKind>,
    /// The Reference section's Choose button was clicked: choose the template's reference
    /// file.
    pub choose_reference: bool,
    /// Set scale... was clicked in the reference's Properties: measure a known length on
    /// it.
    pub scale_reference: bool,
    /// Detect shapes was clicked (in the Elements panel's toolbar): add the shapes found on the
    /// reference.
    pub detect_shapes: bool,
    /// Import shapes was clicked (in the Elements panel's toolbar): read them from a drawing.
    pub import_shapes: bool,
    /// Center the panel was clicked in the Reference section: move the reference so the
    /// panel on it is in the middle of the page.
    pub center_panel: bool,
    /// Straighten was clicked in the Reference section: turn the reference so that the
    /// panel on it is upright.
    pub straighten_reference: bool,
    /// Fix perspective was clicked in the Reference section: correct a photo taken at an
    /// angle by its panel's corners.
    pub fix_perspective: bool,
    /// A row was clicked in the list, selecting it: the template editor brings its
    /// element into view (as when the arrow keys reach it, see `step_selection`).
    pub picked: Option<u64>,
}

/// Clipboard commands, which the app carries out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    /// The effects of the selected layer.
    CopyEffects,
    /// Adds the effects copied to the selected layer's.
    PasteEffects,
}

/// Drag-and-drop payload in the layer list: the id of the dragged node.
struct DraggedNode(u64);

/// Where a dragged node goes, relative to a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropTarget {
    /// Just above the row in the list (higher in the stack).
    Above(u64),
    /// Just below the row in the list.
    Below(u64),
    /// Top of the group's children.
    Into(u64),
}

// ---- Layer operations, shared with keyboard shortcuts ----

// ---- Icons ----

// ---- Property grids ----

// ---- Panel ----

/// One row of the layer list.
struct Row {
    path: Vec<usize>,
    id: u64,
    depth: usize,
    /// A parent group is hidden / locked.
    parent_hidden: bool,
    parent_locked: bool,
}

/// Rows of the layer list, top of the stack first, skipping collapsed groups' children
/// and a template's reference, which has a panel of its own.
fn rows(doc: &Document) -> Vec<Row> {
    fn walk(nodes: &[Node], path: &mut Vec<usize>, hidden: bool, locked: bool, out: &mut Vec<Row>) {
        for (i, n) in nodes.iter().enumerate().rev() {
            path.push(i);
            out.push(Row {
                path: path.clone(),
                id: n.id(),
                depth: path.len() - 1,
                parent_hidden: hidden,
                parent_locked: locked,
            });
            if let Node::Group(g) = n
                && g.expanded
            {
                walk(
                    &g.children,
                    path,
                    hidden || !g.visible,
                    locked || g.locked,
                    out,
                );
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(&doc.layers, &mut Vec::new(), false, false, &mut out);
    out.retain(|r| !crate::template::edit::is_reference(doc, r.id));
    out
}

/// The field a row's name is typed in, in place of the name: Enter or a click elsewhere
/// keeps the name typed (unless empty), Esc keeps the old one. True when `name` changed.
fn rename_field(ui: &mut Ui, rn: &mut Renaming, name: &mut String, stop: &mut bool) -> bool {
    let id = egui::Id::unique(("layer_rename", rn.id));
    let first = std::mem::take(&mut rn.new);
    if first {
        rn.text = name.clone();
    }
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let r = ui.add_sized(
        size,
        egui::TextEdit::singleline(&mut rn.text)
            .id(id)
            .margin(vec2(2.0, 1.0)),
    );
    if first {
        r.request_focus();
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(rn.text.chars().count()),
            )));
        edit.store(ui.ctx(), id);
        return false;
    }
    // Esc stays with the field, so that nothing else (ending a comparison) takes it, and
    // so do the arrow keys, which move the cursor rather than the focus.
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            egui::EventFilter {
                escape: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    if r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        r.surrender_focus();
        *stop = true;
        return false;
    }
    if r.has_focus() {
        return false;
    }
    *stop = true;
    let typed = rn.text.trim();
    if r.lost_focus() && !typed.is_empty() && typed != name.as_str() {
        *name = typed.to_owned();
        return true;
    }
    false
}

/// The Layers panel: the list of layers and groups, and its toolbar.
pub fn show(
    ui: &mut Ui,
    doc: &mut Document,
    selected: &mut Option<u64>,
    state: &mut LayersPanel,
) -> LayersOutput {
    let mut out = LayersOutput::default();
    let before = *selected;
    if state.template_mode && *selected != state.shown_selection {
        state.shown_selection = *selected;
        // Not a change to the document: as when a group is opened by hand.
        reveal(doc, *selected);
        // Not from another panel of the side, scrolled past the list.
        state.scroll_to_selected |= selected.is_some() && !state.list_out_of_sight;
    }
    let sel = selected.filter(|&id| doc.path_of(id).is_some());
    let has = sel.is_some();
    let is_group = sel.and_then(|id| doc.node(id)?.as_group()).is_some();

    // Toolbar above the list, always in sight however long the list, unless the side the
    // panel is docked on scrolls.
    let tools = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let id = sel.unwrap_or(0);
        // One button per kind of layer, so each says what it adds.
        // A template is made of shapes, in its elements.
        if state.template_mode {
            // A template has one outline: a single shape, its menu the kinds it can be.
            let has_outline = state.outline_coming
                || doc
                    .layers
                    .iter()
                    .any(|n| n.element().is_some_and(|t| t.kind == ElementKind::Outline));
            let tip = if has_outline {
                tr!("TEMPLATE_HAS_OUTLINE")
            } else {
                tr!("ADD_OUTLINE_HINT")
            };
            let button = tool_icon(ui, Tool::AddOutline, !has_outline, tip);
            if !has_outline {
                egui::Popup::menu(&button).show(|ui| {
                    if let Some(shape) =
                        shape_entries(ui, &ShapeKind::TEMPLATE, state.shape_kind, None)
                    {
                        out.add_outline = Some(shape);
                        ui.close();
                    }
                });
            }
            // Add shape: a hole, into the holes group selected, else at the top of the
            // list; once there is an outline for it to be in. Only closed kinds.
            let can_add = crate::template::edit::outline_layer(doc).is_some();
            let tip = match (can_add, state.keys.get(&Command::AddShape)) {
                (false, _) => tr!("ADD_SHAPE_NEEDS_OUTLINE").to_owned(),
                (true, Some(s)) => tr!("ADD_TEMPLATE_SHAPE_WITH_SHORTCUT", shortcut = s),
                (true, None) => tr!("ADD_TEMPLATE_SHAPE").to_owned(),
            };
            let button = tool_icon(ui, Tool::AddShape, can_add, &tip);
            if can_add {
                egui::Popup::menu(&button).show(|ui| {
                    let key = state.keys.get(&Command::AddShape);
                    if let Some(kind) =
                        shape_entries(ui, &ShapeKind::TEMPLATE, state.shape_kind, key)
                    {
                        out.add_shape = Some(kind);
                        ui.close();
                    }
                });
            }
            // Holes go at the top of the list; a group of them is named and colored
            // apart.
            out.add_holes_group |=
                tool_button(ui, Tool::AddElement, true, tr!("ADD_HOLES_GROUP_HINT"));
            // Then, apart, the tools that make shapes from a drawing.
            ui.separator();
            // Shapes found on the reference, an image or a drawing (not a DXF).
            let reference = crate::template::edit::reference(doc);
            let can_detect = reference.is_some_and(crate::template::detect::can_detect);
            let tip = if can_detect {
                state.hint(tr!("DETECT_TEMPLATE_SHAPES"), Command::DetectShapes)
                    + "\n"
                    + tr!("DETECT_TEMPLATE_SHAPES_HINT")
            } else if reference.is_some_and(|r| r.broken) {
                tr!("REFERENCE_IMAGE_UNREADABLE").to_owned()
            } else if reference.is_some() {
                tr!("DETECT_SHAPES_NOT_IMAGE").to_owned()
            } else {
                tr!("NO_TEMPLATE_REFERENCE").to_owned()
            };
            let detect = tool_icon(ui, Tool::DetectShapes, can_detect, &tip);
            // The template tour's step detecting the shapes points here.
            crate::ui::tour::mark_scrolled(ui, crate::ui::tour::Anchor::DetectShapes, detect.rect);
            out.detect_shapes |= can_detect && detect.clicked();
            // Shapes read from a drawing: needs no reference.
            let tip = state.hint(tr!("IMPORT_TEMPLATE_SHAPES"), Command::ImportShapes)
                + "\n"
                + tr!("IMPORT_TEMPLATE_SHAPES_HINT");
            out.import_shapes |= tool_button(ui, Tool::ImportShapes, true, &tip);
        } else {
            let hint = state.hint(tr!("ADD_IMAGE_LAYERS"), Command::AddImages);
            if tool_button(ui, Tool::AddImage, true, &hint) {
                out.add_images = true;
            }
            let hint = state.hint(tr!("ADD_TEXT_LAYER"), Command::AddText);
            if tool_button(ui, Tool::AddText, true, &hint) {
                out.add_text = true;
            }
        }
        // In a template, holes are added with the button above, beside Outline.
        if !state.template_mode {
            let hint = match state.keys.get(&Command::AddShape) {
                Some(s) => tr!("ADD_SHAPE_LAYER_WITH_SHORTCUT", shortcut = s),
                None => tr!("ADD_SHAPE_LAYER").to_owned(),
            };
            let button = tool_icon(ui, Tool::AddShape, true, &hint);
            // The guided tour's step adding a shape points here.
            crate::ui::tour::mark_scrolled(ui, crate::ui::tour::Anchor::AddShape, button.rect);
            egui::Popup::menu(&button).show(|ui| {
                let key = state.keys.get(&Command::AddShape);
                if let Some(kind) = shape_entries(ui, &ShapeKind::ALL, state.shape_kind, key) {
                    out.add_shape = Some(kind);
                    ui.close();
                }
                let mut b = Button::new(tr!("ADD_BACKGROUND_LAYER"));
                if let Some(s) = state.keys.get(&Command::AddBackground) {
                    b = b.shortcut_text(s.as_str());
                }
                if ui
                    .add(b)
                    .on_hover_text(tr!("ADD_BACKGROUND_LAYER_HINT"))
                    .clicked()
                {
                    out.add_background = true;
                    ui.close();
                }
            });
        }
        // A template has no canvases, groups or stacking order: only shapes in its
        // elements.
        if !state.template_mode {
            let hint = match state.keys.get(&Command::AddCanvas) {
                Some(s) => tr!("ADD_CANVAS_LAYER_WITH_SHORTCUT", shortcut = s),
                None => tr!("ADD_CANVAS_LAYER").to_owned(),
            };
            let button = tool_icon(ui, Tool::AddCanvas, true, &hint);
            egui::Popup::menu(&button).show(|ui| {
                // Only a closed shape has an inside to paint in.
                for kind in ShapeKind::ALL.into_iter().filter(|k| k.closed()) {
                    let mut b = Button::new(translate(kind.name_key()));
                    if kind == state.canvas_kind
                        && let Some(s) = state.keys.get(&Command::AddCanvas)
                    {
                        b = b.shortcut_text(s.as_str());
                    }
                    if ui.add(b).clicked() {
                        out.add_canvas = Some(kind);
                        ui.close();
                    }
                }
            });
            ui.add_space(6.0);
            let hint = state.hint(tr!("ADD_GROUP"), Command::Group);
            if tool_button(ui, Tool::Group, true, &hint) {
                out.changed |= group(doc, selected);
            }
            let hint = state.hint(tr!("UNGROUP_LAYERS"), Command::Ungroup);
            if tool_button(ui, Tool::Ungroup, is_group, &hint) {
                out.changed |= ungroup(doc, selected);
            }
            let hint = state.hint(tr!("DUPLICATE_LAYER"), Command::Duplicate);
            if tool_button(ui, Tool::Duplicate, has, &hint) {
                out.changed |= duplicate(doc, selected);
            }
            ui.add_space(6.0);
            if tool_button(ui, Tool::Top, has, tr!("MOVE_LAYER_TO_TOP")) {
                out.changed |= move_to_end(doc, id, true);
            }
            if tool_button(
                ui,
                Tool::Up,
                has && can_step(doc, id, true),
                tr!("MOVE_LAYER_UP"),
            ) {
                out.changed |= move_step(doc, id, true);
            }
            if tool_button(
                ui,
                Tool::Down,
                has && can_step(doc, id, false),
                tr!("MOVE_LAYER_DOWN"),
            ) {
                out.changed |= move_step(doc, id, false);
            }
            if tool_button(ui, Tool::Bottom, has, tr!("MOVE_LAYER_TO_BOTTOM")) {
                out.changed |= move_to_end(doc, id, false);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hint = state.hint(tr!("DELETE_LAYER"), Command::Delete);
            if tool_button(ui, Tool::Delete, has, &hint) {
                out.changed |= delete(doc, selected);
            }
        });
    });
    use crate::ui::tour::{Anchor, mark_scrolled};
    mark_scrolled(ui, Anchor::LayerTools, tools.response.rect);
    ui.separator();

    // Layer list, top of the stack first.
    let mut pending_drop = None;
    let mut pending_duplicate = None;
    let mut start_renaming = None;
    let mut stop_renaming = false;
    let mut pending_edit = None;
    let mut pending_clip = None;
    // The list takes the rest of the panel's height; docked, it has no limit, and scrolls
    // with its side.
    let scrolls = ui.available_height().is_finite();
    let mut scroll_side_to = None;
    let list = egui::ScrollArea::vertical()
        .id_salt("layer_list")
        .vscroll(scrolls)
        .max_height(ui.available_height().max(TOOL))
        .show(ui, |ui| {
            let all_rows = rows(doc);
            if all_rows.is_empty() {
                let text = if state.template_mode {
                    tr!("NO_ELEMENTS_YET")
                } else {
                    tr!("NO_LAYERS_YET")
                };
                crate::ui::callout::callout(ui, crate::ui::callout::Tone::Info, text);
            }
            let full = ui.max_rect();
            let broken_links = variables::broken_links_by_node(doc);
            for (k, row) in all_rows.iter().enumerate() {
                // The row below, when it is the node right under this one in the same
                // list: Alt+click between them clips this one to it.
                let sibling_below = all_rows.get(k + 1).filter(|b| {
                    b.path.len() == row.path.len()
                        && b.path[..b.path.len() - 1] == row.path[..row.path.len() - 1]
                        && b.path.last().map(|i| i + 1) == row.path.last().copied()
                });
                let can_clip_row = !state.template_mode && row.path.last().is_some_and(|&i| i > 0);
                let clipped = doc.node_at(&row.path).is_some_and(Node::clip);
                // Copy and paste effects: layers only, and not a template's.
                let takes_effects =
                    !state.template_mode && crate::document::clipboard::takes_effects(doc, row.id);
                let has_effects =
                    takes_effects && doc.layer(row.id).is_some_and(|l| !l.effects.is_empty());
                let Some(node) = doc.node_at_mut(&row.path) else {
                    continue;
                };
                // Room for the selection background, painted once the row's size is known.
                let background = ui.painter().add(egui::Shape::Noop);
                let r = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.add_space(row.depth as f32 * INDENT);
                    match node {
                        Node::Group(g) => expander(ui, &mut g.expanded),
                        Node::Layer(_) => {
                            ui.add_space(ICON * 0.8);
                        }
                    }
                    if node.clip() && row.path.last().is_some_and(|&i| i > 0) {
                        clip_mark(ui);
                    }
                    let (visible, locked) = match node {
                        Node::Group(g) => (&mut g.visible, &mut g.locked),
                        Node::Layer(l) => (&mut l.visible, &mut l.locked),
                    };
                    out.changed |= eye_toggle(ui, visible, row.parent_hidden).changed();
                    out.changed |= lock_toggle(ui, locked, row.parent_locked).changed();
                    // In a template, a shape in no element: an error, until moved into one.
                    let orphan = state.template_mode && row.depth == 0 && node.element().is_none();
                    if orphan {
                        error_mark(ui, tr!("TEMPLATE_ORPHAN_SHAPE"));
                    }
                    let thumb = match &*node {
                        Node::Group(_) => folder_icon(ui),
                        Node::Layer(l) => {
                            let tex = l.shown_texture().map(|t| t.id());
                            thumbnail(ui, tex, l.size_px, l.image_uv())
                        }
                    };
                    // Visible image layers that will print too low to be sharp.
                    let low_dpi = node
                        .as_layer()
                        .filter(|l| l.visible && !row.parent_hidden)
                        .and_then(Layer::print_dpi)
                        .filter(|&d| d < MIN_PRINT_DPI);
                    if let Some(dpi) = low_dpi {
                        crate::ui::callout::warning_icon(ui, ui.visuals().warn_fg_color)
                            .on_hover_text(tr!(
                                "LAYER_LOW_RESOLUTION",
                                dpi = format!("{dpi:.0}"),
                                min = format!("{MIN_PRINT_DPI:.0}")
                            ));
                    }
                    let broken = node.as_layer().filter(|l| l.broken);
                    let missing = broken.map(|l| l.source.display().to_string());
                    let name = name_mut(node);
                    if let Some(rn) = state.renaming.as_mut().filter(|rn| rn.id == row.id) {
                        out.changed |= rename_field(ui, rn, name, &mut stop_renaming);
                    } else {
                        let mut text = RichText::new(name.as_str());
                        if missing.is_some() || orphan {
                            text = text.color(ui.visuals().error_fg_color);
                        }
                        if row.parent_hidden {
                            text = text.weak();
                        }
                        let label = name.clone();
                        // The name takes the rest of the row, so short names are as easy to
                        // click (and drag) as long ones. No frame of its own: the whole row
                        // shows hover and selection. A double-click or F2 renames it in place.
                        // Linked to variables that no longer exist (a group: inside it): a
                        // badge at the right end of the row, after the name.
                        let gone = broken_links.get(&row.id);
                        let badge = if gone.is_some() {
                            ui.spacing().interact_size.y + ui.spacing().item_spacing.x
                        } else {
                            0.0
                        };
                        let size = vec2(ui.available_width() - badge, ui.spacing().interact_size.y);
                        let (name_rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
                        // The thumbnail is clicked and dragged as the name is.
                        let thumb_id = ui.scope_id().with(("layer_thumb", row.id));
                        let r = r.union(ui.interact(thumb, thumb_id, Sense::click_and_drag()));
                        if let Some(gone) = gone {
                            variables_ui::broken_links_badge(ui, gone);
                        }
                        if ui.is_rect_visible(name_rect) {
                            let color = if *selected == Some(row.id) {
                                ui.visuals().selection.stroke.color
                            } else {
                                ui.visuals().text_color()
                            };
                            let galley = egui::WidgetText::from(text).into_galley(
                                ui,
                                Some(egui::TextWrapMode::Truncate),
                                name_rect.width(),
                                egui::TextStyle::Button,
                            );
                            let pos = egui::pos2(
                                name_rect.left(),
                                name_rect.center().y - galley.size().y / 2.0,
                            );
                            ui.painter().galley(pos, galley, color);
                        }
                        r.dnd_set_drag_payload(DraggedNode(row.id));
                        r.context_menu(|ui| {
                            let entry = |key: &str, c: Command| {
                                let b = Button::new(translate(key));
                                match state.keys.get(&c) {
                                    Some(s) => b.shortcut_text(s.as_str()),
                                    None => b,
                                }
                            };
                            for (edit, key, c, enabled) in [
                                (Edit::Cut, tr_noop!("CUT_LAYER"), Command::Cut, true),
                                (Edit::Copy, tr_noop!("COPY_LAYER"), Command::Copy, true),
                                (
                                    Edit::Paste,
                                    tr_noop!("PASTE_LAYER"),
                                    Command::Paste,
                                    state.can_paste,
                                ),
                            ] {
                                if ui.add_enabled(enabled, entry(key, c)).clicked() {
                                    pending_edit = Some((row.id, edit));
                                }
                            }
                            if takes_effects {
                                ui.separator();
                                for (edit, key, c, enabled) in [
                                    (
                                        Edit::CopyEffects,
                                        tr_noop!("COPY_EFFECTS"),
                                        Command::CopyEffects,
                                        has_effects,
                                    ),
                                    (
                                        Edit::PasteEffects,
                                        tr_noop!("PASTE_EFFECTS"),
                                        Command::PasteEffects,
                                        state.can_paste_effects,
                                    ),
                                ] {
                                    if ui.add_enabled(enabled, entry(key, c)).clicked() {
                                        pending_edit = Some((row.id, edit));
                                    }
                                }
                                ui.separator();
                            }
                            if ui
                                .add(entry(tr_noop!("DUPLICATE_LAYER"), Command::Duplicate))
                                .clicked()
                            {
                                pending_duplicate = Some(row.id);
                            }
                            if ui
                                .add(entry(tr_noop!("RENAME_LAYER"), Command::Rename))
                                .clicked()
                            {
                                *selected = Some(row.id);
                                start_renaming = Some(row.id);
                            }
                            // A template has no stacking order to clip with.
                            if !state.template_mode {
                                let clip = entry(tr_noop!("CLIP_TO_LAYER_BELOW"), Command::Clip)
                                    .selected(clipped);
                                if ui
                                    .add_enabled(clipped || can_clip_row, clip)
                                    .on_hover_text(tr!("CLIP_TO_LAYER_BELOW_HINT"))
                                    .clicked()
                                {
                                    pending_clip = Some(row.id);
                                }
                            }
                        });
                        if r.dragged()
                            && let Some(p) = ui.ctx().pointer_interact_pos()
                        {
                            // The name follows the pointer while dragging.
                            egui::Area::new(egui::Id::unique(("layer-drag", row.id)))
                                .order(egui::Order::Tooltip)
                                .interactable(false)
                                .fixed_pos(p + vec2(12.0, 4.0))
                                .show(ui.ctx(), |ui| {
                                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(label));
                                });
                        }
                        let r = match &missing {
                            Some(path) => r.on_hover_text(tr!("LAYER_FILE_MISSING", path = path)),
                            None => r,
                        };
                        if r.clicked() {
                            *selected = Some(row.id);
                        }
                        if r.double_clicked() {
                            *selected = Some(row.id);
                            start_renaming = Some(row.id);
                        }
                    }
                });

                // Drop target: upper/lower part of the row, or the middle of a group row.
                let rect = Rect::from_x_y_ranges(full.x_range(), r.response.rect.y_range());
                if state.scroll_to_selected && *selected == Some(row.id) {
                    if scrolls {
                        ui.scroll_to_rect(rect, None);
                    } else {
                        scroll_side_to = Some(rect);
                    }
                    state.scroll_to_selected = false;
                }
                // The whole row, not only the name, shows the selection and the hover.
                let fill = if *selected == Some(row.id) {
                    Some(ui.visuals().selection.bg_fill)
                } else if ui.rect_contains_pointer(rect)
                    && DragAndDrop::payload::<DraggedNode>(ui.ctx()).is_none()
                {
                    Some(ui.visuals().widgets.hovered.weak_bg_fill)
                } else {
                    None
                };
                if let Some(fill) = fill {
                    ui.painter().set(
                        background,
                        egui::epaint::RectShape::filled(rect.expand2(vec2(0.0, 1.0)), 2.0, fill),
                    );
                }
                // Alt over the line between this row and the layer right under it: a mark
                // on the line, and a click clips this one to that layer (or unclips it).
                if !state.template_mode
                    && sibling_below.is_some()
                    && let Some(p) = ui.ctx().pointer_hover_pos()
                    && ui.input(|i| i.modifiers.alt)
                    && (p.y - rect.bottom()).abs() <= CLIP_BAND
                    && rect.x_range().contains(p.x)
                    && DragAndDrop::payload::<DraggedNode>(ui.ctx()).is_none()
                {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Alias);
                    let left = rect.left() + row.depth as f32 * INDENT;
                    let stroke = Stroke::new(1.0, ui.visuals().selection.stroke.color);
                    ui.painter().add(egui::Shape::dashed_line(
                        &[
                            egui::pos2(left, rect.bottom()),
                            egui::pos2(rect.right(), rect.bottom()),
                        ],
                        stroke,
                        4.0,
                        3.0,
                    ));
                    if ui.input(|i| i.pointer.primary_clicked()) {
                        pending_clip = Some(row.id);
                    }
                }
                let hover = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p));
                if let (Some(p), Some(dragged)) =
                    (hover, DragAndDrop::payload::<DraggedNode>(ui.ctx()))
                    && dragged.0 != row.id
                    && !doc.is_within(row.id, dragged.0)
                {
                    let t = (p.y - rect.top()) / rect.height().max(1.0);
                    let target = match doc.node_at(&row.path) {
                        Some(Node::Group(g)) => {
                            if t < 0.25 {
                                DropTarget::Above(row.id)
                            } else if t > 0.75 && !g.expanded {
                                DropTarget::Below(row.id)
                            } else {
                                DropTarget::Into(row.id)
                            }
                        }
                        _ if t < 0.5 => DropTarget::Above(row.id),
                        _ => DropTarget::Below(row.id),
                    };
                    // Nowhere to go: no mark, nothing dropped.
                    let target = Some(target)
                        .filter(|&t| drop_allowed(doc, dragged.0, t, state.template_mode));
                    let accent = ui.visuals().selection.stroke.color;
                    let stroke = Stroke::new(2.0, accent);
                    let left = rect.left() + row.depth as f32 * INDENT;
                    let painter = ui.painter();
                    match target {
                        Some(DropTarget::Above(_)) => {
                            painter.hline(left..=rect.right(), rect.top(), stroke);
                        }
                        Some(DropTarget::Below(_)) => {
                            painter.hline(left..=rect.right(), rect.bottom(), stroke);
                        }
                        Some(DropTarget::Into(_)) => {
                            painter.rect_stroke(rect, 2.0, stroke, StrokeKind::Inside);
                        }
                        None => {}
                    }
                    if ui.input(|i| i.pointer.any_released()) {
                        DragAndDrop::clear_payload(ui.ctx());
                        pending_drop = target.map(|t| (dragged.0, t));
                    }
                }
            }
        });
    // Asked for out of the list: a scroll area takes what is asked inside it, even when it
    // doesn't scroll, and the side would not get it.
    if let Some(rect) = scroll_side_to {
        ui.scroll_to_rect(rect, None);
    }
    let mut list_rect = list.inner_rect;
    if !scrolls {
        // As high as its rows: `inner_rect` is as before the area shrinks to them, so it
        // would cover the panels below.
        list_rect.max.y = list_rect.min.y + list.content_size.y;
    }
    let in_sight = list_rect.intersect(ui.clip_rect());
    state.list_out_of_sight = !in_sight.is_positive();
    if *selected != before {
        out.picked = *selected;
    }
    // A press in the list gives it the arrow keys, a press anywhere else takes them back.
    if let Some(p) = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin())) {
        state.list_focused = p.is_some_and(|p| in_sight.contains(p));
    }
    if stop_renaming {
        state.renaming = None;
    }
    if let Some(id) = start_renaming {
        state.rename(Some(id));
    }
    // A row renamed that is gone (deleted, undone) or not in the list (the template's
    // reference, a row of a collapsed group): nothing to type.
    if state
        .renaming
        .as_ref()
        .is_some_and(|rn| !rows(doc).iter().any(|r| r.id == rn.id))
    {
        state.renaming = None;
    }
    if let Some((id, target)) = pending_drop {
        out.changed |= drop_node(doc, id, target);
    }
    if let Some(id) = pending_duplicate {
        *selected = Some(id);
        out.changed |= duplicate(doc, selected);
    }
    if let Some(id) = pending_clip {
        out.changed |= toggle_clip(doc, Some(id));
    }
    if let Some((id, edit)) = pending_edit {
        *selected = Some(id);
        out.edit = Some(edit);
    }

    out
}

/// Opens the groups holding `id`, so its row is in the list.
fn reveal(doc: &mut Document, id: Option<u64>) {
    let Some(path) = id.and_then(|id| doc.path_of(id)) else {
        return;
    };
    for end in 1..path.len() {
        if let Some(Node::Group(g)) = doc.node_at_mut(&path[..end]) {
            g.expanded = true;
        }
    }
}

/// The entries of an Add shape menu: each of `kinds` (all, or a template's: see
/// `ShapeKind::TEMPLATE`), a separator, then a path from an SVG file (a dialog asks for it); `current` (the kind added last) shows `key`, the
/// shortcut adding it again. Returns the kind clicked.
pub fn shape_entries(
    ui: &mut Ui,
    kinds: &[ShapeKind],
    current: ShapeKind,
    key: Option<&String>,
) -> Option<ShapeKind> {
    let mut picked = None;
    let entry = |kind: ShapeKind, text: &str| {
        let mut b = Button::new(text);
        if kind == current
            && let Some(s) = key
        {
            b = b.shortcut_text(s.as_str());
        }
        b
    };
    for &kind in kinds {
        if ui.add(entry(kind, translate(kind.name_key()))).clicked() {
            picked = Some(kind);
        }
    }
    ui.separator();
    if ui
        .add(entry(ShapeKind::Path, tr!("ADD_PATH_FROM_SVG")))
        .on_hover_text(tr!("ADD_PATH_FROM_SVG_HINT"))
        .clicked()
    {
        picked = Some(ShapeKind::Path);
    }
    picked
}

// For the widget gallery; here, after the code, as the translation keys' scan stops at the
// first test item.
#[cfg(test)]
pub use shape_properties::{corner_icon, diameter_icon};

#[cfg(test)]
/// The layer panel's own small widgets, one of each kind, for the widget gallery
/// (`ui::gallery`).
pub(crate) fn sample_widgets(ui: &mut egui::Ui) {
    use crate::document::paint::BrushKind;
    use crate::document::text::TextAlign;
    ui.horizontal(|ui| {
        let (mut on, mut off) = (true, false);
        icons::eye_toggle(ui, &mut on, false);
        icons::eye_toggle(ui, &mut off, false);
        icons::lock_toggle(ui, &mut on, false);
        icons::lock_toggle(ui, &mut off, false);
        icons::expander(ui, &mut on);
        icons::expander(ui, &mut off);
        icons::folder_icon(ui);
        icons::clip_mark(ui);
        icons::error_mark(ui, "error");
        icons::aspect_lock(ui, &mut off);
        icons::aspect_lock(ui, &mut on);
    });
    ui.horizontal_wrapped(|ui| {
        let tools = [
            Tool::Add,
            Tool::AddElement,
            Tool::AddOutline,
            Tool::AddImage,
            Tool::AddText,
            Tool::AddShape,
            Tool::AddCanvas,
            Tool::Group,
            Tool::Ungroup,
            Tool::Duplicate,
            Tool::Delete,
            Tool::Top,
            Tool::Up,
            Tool::Down,
            Tool::Bottom,
            Tool::Reset,
            Tool::Select,
            Tool::Pencil,
            Tool::Eraser,
            Tool::Eyedropper,
            Tool::ClearPaint,
        ];
        let more = BrushKind::ALL
            .map(Tool::Brush)
            .into_iter()
            .chain(Align::ALL.map(Tool::Align));
        for tool in tools.into_iter().chain(more) {
            tool_icon(ui, tool, true, "");
        }
        tool_icon(ui, Tool::Delete, false, "");
    });
    ui.horizontal(|ui| {
        style_toggle(ui, true, StyleIcon::Bold, "");
        style_toggle(ui, false, StyleIcon::Italic, "");
        for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
            style_toggle(ui, align == TextAlign::Left, StyleIcon::Align(align), "");
        }
    });
}

#[cfg(test)]
mod tests;
