//! Icons and small toggles of the layer list, and the tool icons used across the
//! app.

use super::*;
use crate::ui::icon::Grid;

/// Color of a toggle icon: follows hover, faded when off, dimmer when `dim`.
pub(super) fn icon_color(ui: &Ui, r: &Response, on: bool, dim: bool) -> Color32 {
    let c = ui.style().interact(r).fg_stroke.color;
    let c = if on { c } else { c.gamma_multiply(0.35) };
    if dim { c.gamma_multiply(0.45) } else { c }
}

/// An eye that toggles `visible`. `dim` grays it out when a parent group is hidden.
pub(crate) fn eye_toggle(ui: &mut Ui, visible: &mut bool, dim: bool) -> Response {
    eye_toggle_with(ui, visible, dim, tr!("SHOW_LAYER"), tr!("HIDE_LAYER"))
}

/// [`eye_toggle`] with its own tooltips: `show` while hidden, `hide` while visible.
pub(crate) fn eye_toggle_with(
    ui: &mut Ui,
    visible: &mut bool,
    dim: bool,
    show: &str,
    hide: &str,
) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::click());
    if r.clicked() {
        *visible = !*visible;
        r.mark_changed();
    }
    let c = icon_color(ui, &r, *visible, dim);
    let g = Grid::icon(ui.painter(), rect, c);
    let s = g.stroke();
    if *visible {
        // Lucide's eye: the lids, then the iris.
        g.cubic([(2.0, 12.0), (6.0, 4.5), (18.0, 4.5), (22.0, 12.0)], s);
        g.cubic([(2.0, 12.0), (6.0, 19.5), (18.0, 19.5), (22.0, 12.0)], s);
        g.circle((12.0, 12.0), 3.0, s);
    } else {
        // Closed (Lucide's eye-closed): the lower lid with lashes.
        g.cubic([(2.0, 8.0), (6.0, 17.3), (18.0, 17.3), (22.0, 8.0)], s);
        for (a, b) in [
            ((4.0, 15.0), (5.7, 13.0)),
            ((9.0, 18.0), (9.7, 14.8)),
            ((15.0, 18.0), (14.3, 14.8)),
            ((20.0, 15.0), (18.3, 13.0)),
        ] {
            g.line(&[a, b]);
        }
    }
    r.on_hover_text(if *visible { hide } else { show })
}

/// A padlock that toggles `locked`.
pub(crate) fn lock_toggle(ui: &mut Ui, locked: &mut bool, dim: bool) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::click());
    if r.clicked() {
        *locked = !*locked;
        r.mark_changed();
    }
    let c = icon_color(ui, &r, *locked, dim);
    paint_lock(ui.painter(), rect, *locked, c);
    r.on_hover_text(if *locked {
        tr!("UNLOCK_LAYER")
    } else {
        tr!("LOCK_LAYER")
    })
}

/// A padlock in the square `rect` (Lucide's lock and lock-open): closed and its body
/// filled when `locked`.
pub(crate) fn paint_lock(p: &egui::Painter, rect: Rect, locked: bool, c: Color32) {
    let g = Grid::icon(p, rect, c);
    if locked {
        g.rect_fill((3.0, 11.0), (21.0, 22.0), 2.0, c);
    } else {
        g.rect((3.0, 11.0), (21.0, 22.0), 2.0, g.stroke());
    }
    // The shackle, its right end out of the body when unlocked.
    let end = if locked { 360.0 } else { 348.0 };
    let mut shackle = vec![(7.0, 11.0)];
    shackle.extend(g.arc_points((12.0, 7.0), 5.0, 180.0, end));
    if locked {
        shackle.push((17.0, 11.0));
    }
    g.line(&shackle);
}

/// An error mark: a red disc with a white exclamation point, as tall as the row.
pub(crate) fn error_mark(ui: &mut Ui, tip: &str) -> Response {
    // As tall as the row, to be seen at once.
    let size = ui.spacing().interact_size.y.max(ICON);
    let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let g = Grid::mark(ui.painter(), rect, ui.visuals().error_fg_color);
    g.disc((12.0, 12.0), 10.0, g.color);
    let ink = g.sign(Color32::WHITE);
    g.path(&[(12.0, 6.5), (12.0, 13.5)], false, 0.0, ink);
    g.dot((12.0, 17.5), ink);
    r.on_hover_text(tip)
}

/// Padlock button keeping a layer's width and height in proportion.
pub(crate) fn aspect_lock(ui: &mut Ui, free_aspect: &mut bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::click());
    if r.clicked() {
        *free_aspect = !*free_aspect;
    }
    let locked = !*free_aspect;
    if ui.is_rect_visible(rect) {
        if r.hovered() {
            let bg = ui.style().interact(&r).weak_bg_fill;
            ui.painter().rect_filled(rect, 3.0, bg);
        }
        // Full strength when locked, faint when width and height are free.
        let c = icon_color(ui, &r, locked, false);
        paint_lock(ui.painter(), rect, locked, c);
    }
    r.on_hover_text(if locked {
        tr!("ASPECT_RATIO_LOCKED")
    } else {
        tr!("ASPECT_RATIO_UNLOCKED")
    })
}

/// Square thumbnail of a layer: the middle of the image, cropped to fill the square.
/// `image_uv` is the part of the texture holding the image, without margins drawn by
/// effects. Returns where it is.
pub(super) fn thumbnail(
    ui: &mut Ui,
    tex: Option<egui::TextureId>,
    size_px: [u32; 2],
    image_uv: [f32; 4],
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(THUMB, THUMB), Sense::hover());
    let radius = 3.0;
    if let Some(tex) = tex {
        let [w, h] = size_px.map(|v| v.max(1) as f32);
        // Fraction of the image kept along each axis.
        let (kx, ky) = if w > h { (h / w, 1.0) } else { (1.0, w / h) };
        let [u0, v0, u1, v1] = image_uv;
        let uv = Rect::from_center_size(
            pos2((u0 + u1) / 2.0, (v0 + v1) / 2.0),
            vec2(kx * (u1 - u0), ky * (v1 - v0)),
        );
        egui::Image::new((tex, rect.size()))
            .uv(uv)
            .corner_radius(radius)
            .paint_at(ui, rect);
    }
    let border = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter()
        .rect_stroke(rect, radius, border, StrokeKind::Inside);
    rect
}

/// Folder icon shown in place of a group's thumbnail, filled. Returns where it is.
pub(crate) fn folder_icon(ui: &mut Ui) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(THUMB, THUMB), Sense::hover());
    let c = ui
        .visuals()
        .widgets
        .inactive
        .fg_stroke
        .color
        .gamma_multiply(0.7);
    let g = Grid::mark(ui.painter(), rect, c);
    g.rect_fill((2.0, 4.0), (10.5, 9.0), 1.5, c);
    g.rect_fill((2.0, 6.5), (22.0, 20.0), 2.0, c);
    rect
}

/// Bent arrow before a clipped node's thumbnail, pointing down to the layer it is
/// clipped to (Lucide's corner-right-down).
pub(crate) fn clip_mark(ui: &mut Ui) {
    let (rect, r) = ui.allocate_exact_size(vec2(ICON * 0.8, ICON), Sense::hover());
    r.on_hover_text(tr!("CLIPPED_TO_LAYER_BELOW"));
    let c = ui.visuals().widgets.inactive.fg_stroke.color;
    let g = Grid::mark(ui.painter(), rect, c);
    g.rounded(&[(4.0, 4.0), (15.0, 4.0), (15.0, 20.0)], 4.0);
    g.line(&[(10.0, 15.0), (15.0, 20.0), (20.0, 15.0)]);
}

/// Triangle that opens or closes a group in the list.
pub(crate) fn expander(ui: &mut Ui, expanded: &mut bool) {
    let (rect, r) = ui.allocate_exact_size(vec2(ICON * 0.8, ICON), Sense::click());
    if r.clicked() {
        *expanded = !*expanded;
    }
    let c = ui.style().interact(&r).fg_stroke.color;
    let g = Grid::mark(ui.painter(), rect, c);
    if *expanded {
        g.fill(&[(5.0, 8.5), (19.0, 8.5), (12.0, 16.5)], c);
    } else {
        g.fill(&[(8.5, 5.0), (16.5, 12.0), (8.5, 19.0)], c);
    }
}

/// Icons of the toolbar above the layer list.
#[derive(Clone, Copy)]
pub enum Tool {
    Add,
    /// A template's holes group: a folder with a plus, as Group (an element is a group).
    AddElement,
    /// A template's outline: a panel's edge, a rounded rectangle drawn bold, its holes
    /// left out.
    AddOutline,
    AddImage,
    AddText,
    AddShape,
    AddCanvas,
    Group,
    Ungroup,
    Duplicate,
    Delete,
    Top,
    Up,
    Down,
    Bottom,
    /// Back to the defaults: a circular arrow, turning left.
    Reset,
    /// Selecting and moving layers: an arrow pointer.
    Select,
    /// Painting even lines: a pencil.
    Pencil,
    /// The brush of a kind: a round brush, a calligraphy nib, a marker, a spray can, a
    /// flat bristle brush.
    Brush(crate::document::paint::BrushKind),
    /// Cutting painted strokes: an eraser.
    Eraser,
    /// Picking a color on the canvas: a pipette.
    Eyedropper,
    /// Emptying a shape of its paint: a frame with a stroke in it, crossed out.
    ClearPaint,
    /// Setting a scale by a known length: a ruler.
    Measure,
    /// Measuring a distance: a line between two end ticks, an arrowhead at each end.
    MeasureDistance,
    /// Measuring a diameter: a circle crossed by its diameter (Ø).
    MeasureDiameter,
    /// Finding shapes on an image: the magic wand (as for a new random result).
    DetectShapes,
    /// Importing shapes from a drawing: an arrow going into a sheet, its corner folded (as
    /// Lucide's file-input).
    ImportShapes,
    Align(Align),
    /// Centering the panel on a reference: a rounded panel, ticks from its sides pointing
    /// at a dot at its middle.
    CenterPanel,
    /// Straightening a reference: a tilted panel over a level line.
    Straighten,
    /// Mirroring left to right: two triangles facing each other across a dashed line (as
    /// Lucide's flip-horizontal-2).
    FlipH,
    /// Mirroring top to bottom: [Tool::FlipH] turned.
    FlipV,
    /// Fixing a reference's perspective: a panel seen at an angle, its corners marked.
    Perspective,
    /// Showing a folder in the file manager: a folder.
    OpenFolder,
    /// Exporting into a file: an arrow going up out of an open tray (Lucide's upload).
    Export,
    /// Pushing to a template repository: Export's tray, an arrow going down into it.
    Push,
    /// Comparing two versions: a frame split by a divider that sticks out of it, as the one
    /// dragged on the canvas.
    Compare,
    /// Pasting: a clipboard, its clip at the top.
    Paste,
    /// Downloading a list again: two arrows chasing each other round a circle (Lucide's
    /// refresh-cw).
    Refresh,
}

pub(super) const TOOL: f32 = crate::ui::tokens::ICON_TOOL;

/// A flat icon button of the layer toolbar; returns whether it was clicked.
pub fn tool_button(ui: &mut Ui, tool: Tool, enabled: bool, tip: &str) -> bool {
    let r = tool_icon(ui, tool, enabled, tip);
    enabled && r.clicked()
}

/// A flat icon button of the layer toolbar, e.g. to open a menu from it.
pub fn tool_icon(ui: &mut Ui, tool: Tool, enabled: bool, tip: &str) -> Response {
    let back = ui.visuals().panel_fill;
    flat_button(ui, vec2(TOOL, TOOL), enabled, tip, |p, rect, c| {
        draw_tool(p, rect, tool, c, back);
    })
}

/// [tool_icon] the height of a field (`interact_size.y`), for a row of fields: a tool
/// button is taller, and a horizontal row grows down for it, so it would sit low.
pub fn field_icon(ui: &mut Ui, tool: Tool, enabled: bool, tip: &str) -> Response {
    let back = ui.visuals().panel_fill;
    let side = ui.spacing().interact_size.y;
    flat_button(ui, vec2(side, side), enabled, tip, |p, rect, c| {
        draw_tool(p, rect, tool, c, back);
    })
}

/// A flat button of `size`, its icon drawn by `paint` in the color to use: nothing
/// behind it until hovered or pressed, faded when not `enabled` (then it can't be
/// clicked), `tip` as its tooltip. The app's icon buttons are all made with it.
pub fn flat_button(
    ui: &mut Ui,
    size: egui::Vec2,
    enabled: bool,
    tip: &str,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let r = r.on_hover_text(tip);
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let visuals = ui.style().interact(&r);
    let p = ui.painter();
    if enabled && (r.hovered() || r.is_pointer_button_down_on()) {
        p.rect_filled(rect, crate::ui::tokens::RADIUS, visuals.weak_bg_fill);
    }
    let c = if enabled {
        visuals.fg_stroke.color
    } else {
        ui.visuals()
            .widgets
            .noninteractive
            .fg_stroke
            .color
            .gamma_multiply(0.4)
    };
    paint(p, rect, c);
    r
}

/// A menu entry with `tool`'s icon before `label`; `selected` stands out. Returns its
/// response, clicked when picked.
/// It is as wide as the widest of `labels`, the entries of its menu, so they line up.
pub fn icon_entry(
    ui: &mut Ui,
    tool: Tool,
    label: &str,
    labels: &[&str],
    selected: bool,
) -> Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let layout = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_owned(), font.clone(), Color32::PLACEHOLDER)
    };
    let text = layout(label);
    let widest = labels
        .iter()
        .map(|l| layout(l).size().x)
        .fold(text.size().x, f32::max);
    let width = TOOL + 6.0 + widest + 10.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width, TOOL), Sense::click());
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let visuals = ui.visuals();
    let p = ui.painter();
    let fg = if selected {
        p.rect_filled(rect, crate::ui::tokens::RADIUS, visuals.selection.bg_fill);
        visuals.selection.stroke.color
    } else {
        if r.hovered() {
            p.rect_filled(
                rect,
                crate::ui::tokens::RADIUS,
                visuals.widgets.hovered.weak_bg_fill,
            );
        }
        visuals.text_color()
    };
    let back = if selected {
        visuals.selection.bg_fill
    } else {
        visuals.panel_fill
    };
    draw_tool(
        p,
        Rect::from_min_size(rect.min, vec2(TOOL, TOOL)),
        tool,
        fg,
        back,
    );
    p.galley(
        egui::pos2(
            rect.min.x + TOOL + 6.0,
            rect.center().y - text.size().y / 2.0,
        ),
        text,
        fg,
    );
    r
}

/// Draws `tool`'s icon in `rect`, in color `c`; parts cut out of it show `back`. Laid
/// out on the icon grid (`ui::icon`), most after Lucide's icon of the same action.
pub fn draw_tool(p: &egui::Painter, rect: Rect, tool: Tool, c: Color32, back: Color32) {
    use crate::document::paint::BrushKind;
    let g = Grid::icon(p, rect, c);
    let s = g.stroke();
    // Lucide's folder.
    let folder = || {
        g.closed(
            &[
                (2.0, 3.0),
                (9.0, 3.0),
                (11.0, 6.0),
                (22.0, 6.0),
                (22.0, 21.0),
                (2.0, 21.0),
            ],
            2.0,
        );
    };
    match tool {
        Tool::Add => {
            g.line(&[(5.0, 12.0), (19.0, 12.0)]);
            g.line(&[(12.0, 5.0), (12.0, 19.0)]);
        }
        Tool::AddImage => {
            // A framed picture: a sun over a hill (Lucide's image).
            g.rect((3.0, 4.0), (21.0, 20.0), 2.0, s);
            g.circle((8.5, 9.5), 1.75, s);
            g.rounded(&[(21.0, 15.0), (16.0, 10.0), (5.0, 20.0)], 1.0);
        }
        Tool::AddText => {
            // A capital T, bold, next to a text cursor.
            let bold = g.bold();
            g.path(&[(2.5, 5.0), (14.5, 5.0)], false, 0.0, bold);
            g.path(&[(8.5, 5.0), (8.5, 19.0)], false, 0.0, bold);
            g.line(&[(19.0, 4.0), (19.0, 20.0)]);
            g.line(&[(16.5, 4.0), (21.5, 4.0)]);
            g.line(&[(16.5, 20.0), (21.5, 20.0)]);
        }
        Tool::AddShape => {
            // A square behind a circle.
            g.rect((2.0, 2.0), (13.0, 13.0), 2.0, s);
            g.disc((15.0, 15.0), 8.0, back);
            g.circle((15.0, 15.0), 6.5, s);
        }
        Tool::AddCanvas => {
            // A frame with a painted wave across it.
            g.rect((2.0, 4.0), (22.0, 20.0), 2.0, s);
            let wave: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let x = 6.0 + 12.0 * i as f32 / 16.0;
                    let a = (x - 6.0) / 12.0 * std::f32::consts::TAU;
                    (x, 12.0 - 2.5 * a.sin())
                })
                .collect();
            g.line(&wave);
        }
        Tool::AddOutline => {
            // A trim line: a rounded panel, bold.
            g.rect((2.0, 5.0), (22.0, 19.0), 4.0, g.bold());
        }
        // An element is a group of the template's shapes: the same folder with a plus
        // (Lucide's folder-plus).
        Tool::Group | Tool::AddElement => {
            folder();
            g.line(&[(8.0, 13.5), (16.0, 13.5)]);
            g.line(&[(12.0, 9.5), (12.0, 17.5)]);
        }
        Tool::Ungroup => {
            folder();
            g.line(&[(8.0, 13.5), (16.0, 13.5)]);
        }
        Tool::Duplicate => {
            // Lucide's copy: a sheet in front of another.
            g.rounded(
                &[
                    (8.0, 16.0),
                    (2.0, 16.0),
                    (2.0, 2.0),
                    (16.0, 2.0),
                    (16.0, 8.0),
                ],
                2.0,
            );
            g.rect((8.0, 8.0), (22.0, 22.0), 2.0, s);
        }
        Tool::Delete => {
            // Lucide's trash-2: the lid, its handle, the bin and its ribs.
            g.line(&[(3.0, 6.0), (21.0, 6.0)]);
            g.rounded(&[(5.0, 6.0), (5.0, 22.0), (19.0, 22.0), (19.0, 6.0)], 2.0);
            g.rounded(&[(8.0, 6.0), (8.0, 2.0), (16.0, 2.0), (16.0, 6.0)], 2.0);
            g.line(&[(10.0, 11.0), (10.0, 17.0)]);
            g.line(&[(14.0, 11.0), (14.0, 17.0)]);
        }
        Tool::Top => {
            g.line(&[(5.0, 6.0), (19.0, 6.0)]);
            g.line(&[(6.0, 18.0), (12.0, 12.0), (18.0, 18.0)]);
        }
        Tool::Up => g.line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]),
        Tool::Down => g.line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Tool::Bottom => {
            g.line(&[(5.0, 18.0), (19.0, 18.0)]);
            g.line(&[(6.0, 6.0), (12.0, 12.0), (18.0, 6.0)]);
        }
        Tool::Reset => {
            // Lucide's rotate-ccw: most of a circle, from its left round the bottom to
            // the top and back down to the left, where the arrowhead's corner is.
            let mut arc = g.arc_points((12.0, 12.0), 9.0, 180.0, -135.0);
            arc.push((3.0, 8.0));
            g.line(&arc);
            g.line(&[(3.0, 3.0), (3.0, 8.0), (8.0, 8.0)]);
        }
        Tool::Select => {
            // Lucide's mouse-pointer-2.
            g.closed(&[(2.5, 2.5), (22.5, 10.7), (13.7, 13.7), (10.7, 22.5)], 1.0);
        }
        Tool::Pencil => {
            // Lucide's pencil: the body on the diagonal, the sharpened end at the bottom
            // left, a band near the rounded top.
            let mut body = vec![diag(0.7, 0.0), diag(5.2, -2.1), diag(24.0, -2.1)];
            body.extend(cap(&g, 24.0, 2.1));
            body.extend([diag(24.0, 2.1), diag(5.2, 2.1)]);
            g.closed(&body, 0.5);
            g.line(&[diag(20.0, -2.1), diag(20.0, 2.1)]);
        }
        Tool::Brush(BrushKind::Round) => {
            // Lucide's brush: a handle, then the round tuft of bristles at the bottom left.
            let mut handle = vec![(10.0, 17.0), (21.4, 5.6)];
            handle.extend(g.arc_points((19.9, 4.1), 2.12, 45.0, -135.0));
            handle.push((7.0, 14.0));
            g.line(&handle);
            g.line(&[(11.0, 10.0), (14.0, 13.0)]);
            let mut tuft = g.arc_points((6.5, 17.5), 3.5, 90.0, -180.0);
            tuft.extend([(2.7, 19.2), (3.0, 21.0)]);
            g.closed(&tuft, 0.8);
        }
        Tool::Brush(BrushKind::Calligraphy) => {
            // Lucide's pen-tool, turned to point to the bottom left: the nib, its slit
            // and breather hole, then the holder.
            g.closed(&[(15.0, 2.5), (12.5, 5.0), (18.5, 11.0), (21.0, 8.5)], 1.0);
            g.rounded(
                &[
                    (18.0, 11.0),
                    (16.6, 17.9),
                    (3.2, 22.0),
                    (2.0, 20.8),
                    (5.4, 8.1),
                    (13.0, 6.0),
                ],
                1.0,
            );
            g.line(&[(2.3, 21.7), (9.6, 14.4)]);
            g.circle((11.0, 13.0), 2.0, s);
        }
        Tool::Brush(BrushKind::Marker) => {
            // Lucide's highlighter: the chisel tip at the bottom left, then the body.
            g.rounded(
                &[
                    (9.0, 11.0),
                    (3.0, 17.0),
                    (3.0, 20.0),
                    (12.0, 20.0),
                    (15.0, 17.0),
                ],
                1.0,
            );
            g.rounded(&[(22.0, 12.0), (16.0, 18.0), (8.0, 10.0), (14.0, 4.0)], 2.0);
        }
        Tool::Brush(BrushKind::Spray) => {
            // Lucide's spray-can: dots sprayed to the top left of the can and its nozzle.
            for d in [
                (3.0, 3.0),
                (7.0, 5.0),
                (11.0, 7.0),
                (3.0, 7.0),
                (7.0, 9.0),
                (3.0, 11.0),
            ] {
                g.dot(d, s);
            }
            g.rect((15.0, 5.0), (19.0, 9.0), 0.5, s);
            g.closed(
                &[
                    (15.0, 9.0),
                    (19.0, 9.0),
                    (21.0, 11.0),
                    (21.0, 22.0),
                    (13.0, 22.0),
                    (13.0, 11.0),
                ],
                1.0,
            );
            g.line(&[(13.0, 14.5), (21.0, 12.5)]);
            g.line(&[(13.0, 19.0), (21.0, 17.0)]);
        }
        Tool::Brush(BrushKind::Bristle) => {
            // Lucide's paintbrush: the handle and its flat ferrule, then the bristles
            // spreading at the bottom left.
            let mut handle = vec![
                (14.0, 7.0),
                (11.0, 4.0),
                (8.0, 7.0),
                (17.0, 16.0),
                (20.0, 13.0),
                (17.0, 10.0),
                (21.4, 5.6),
            ];
            handle.extend(g.arc_points((19.9, 4.1), 2.12, 45.0, -135.0));
            g.closed(&handle, 1.5);
            g.rounded(
                &[
                    (9.0, 8.0),
                    (6.0, 11.0),
                    (2.0, 12.0),
                    (10.0, 22.0),
                    (13.5, 19.0),
                    (16.0, 15.0),
                ],
                2.0,
            );
            g.line(&[(14.5, 17.5), (4.5, 15.0)]);
        }
        Tool::Eraser => {
            // Lucide's eraser: a block on the diagonal, its rubber end at the bottom left,
            // on the line it rubs out.
            g.rounded(
                &[
                    (22.0, 21.0),
                    (7.0, 21.0),
                    (2.0, 16.0),
                    (14.0, 4.0),
                    (22.0, 12.0),
                    (13.0, 21.0),
                ],
                1.5,
            );
            g.line(&[(5.0, 13.0), (13.0, 21.0)]);
        }
        Tool::Eyedropper => {
            // Lucide's pipette: the tube down to the tip at the bottom left, the collar,
            // then the bulb.
            g.line(&[(2.0, 22.0), (3.0, 21.0), (6.0, 21.0), (15.0, 12.0)]);
            g.line(&[(3.0, 21.0), (3.0, 18.0), (12.0, 9.0)]);
            let mut bulb = vec![(15.0, 6.0)];
            bulb.extend(g.arc_points((19.9, 4.1), 2.12, 225.0, 405.0));
            bulb.push((18.0, 9.0));
            bulb.extend(g.arc_points((16.9, 10.9), 2.12, -45.0, 135.0));
            bulb.extend(g.arc_points((13.1, 7.1), 2.12, 135.0, 315.0));
            bulb.push((15.0, 6.0));
            g.line(&bulb);
        }
        Tool::ClearPaint => {
            // A frame with a painted wave in it, a cross over its bottom right corner.
            g.rect((2.0, 3.0), (20.0, 17.0), 2.0, s);
            g.rounded(&[(5.0, 13.0), (8.5, 8.0), (12.0, 11.5), (16.0, 6.5)], 1.5);
            g.disc((18.5, 18.5), 5.5, back);
            g.line(&[(15.5, 15.5), (21.5, 21.5)]);
            g.line(&[(21.5, 15.5), (15.5, 21.5)]);
        }
        Tool::Measure => {
            // A ruler across, its ticks along its top edge, long and short in turn.
            g.rect((2.0, 8.0), (22.0, 16.0), 1.5, s);
            for (i, x) in [6.0f32, 9.0, 12.0, 15.0, 18.0].into_iter().enumerate() {
                let len = if i % 2 == 0 { 4.0 } else { 2.5 };
                g.line(&[(x, 8.0), (x, 8.0 + len)]);
            }
        }
        Tool::MeasureDistance => {
            // |<->|
            g.line(&[(3.0, 7.0), (3.0, 17.0)]);
            g.line(&[(21.0, 7.0), (21.0, 17.0)]);
            g.line(&[(4.5, 12.0), (19.5, 12.0)]);
            g.line(&[(8.0, 8.5), (4.5, 12.0), (8.0, 15.5)]);
            g.line(&[(16.0, 8.5), (19.5, 12.0), (16.0, 15.5)]);
        }
        Tool::MeasureDiameter => {
            // A circle crossed by its diameter, its ends past the edge: Ø.
            g.circle((12.0, 12.0), 7.5, s);
            g.line(&[(3.0, 21.0), (21.0, 3.0)]);
        }
        Tool::DetectShapes => wand(&g),
        Tool::OpenFolder => {
            // Lucide's folder-open, as tall as the closed one: the back, then the front
            // tipped open.
            g.rounded(
                &[
                    (20.0, 10.0),
                    (20.0, 6.0),
                    (11.0, 6.0),
                    (9.0, 3.0),
                    (2.0, 3.0),
                    (2.0, 21.0),
                    (18.5, 21.0),
                    (22.0, 10.0),
                    (8.5, 10.0),
                    (6.0, 16.0),
                ],
                1.5,
            );
        }
        Tool::Export => {
            // Lucide's upload: an arrow going up out of an open tray.
            g.rounded(&[(21.0, 15.0), (21.0, 21.0), (3.0, 21.0), (3.0, 15.0)], 2.0);
            g.line(&[(17.0, 8.0), (12.0, 3.0), (7.0, 8.0)]);
            g.line(&[(12.0, 3.0), (12.0, 15.0)]);
        }
        Tool::Push => {
            // Export's tray, an arrow going down into it.
            g.rounded(&[(21.0, 15.0), (21.0, 21.0), (3.0, 21.0), (3.0, 15.0)], 2.0);
            g.line(&[(7.0, 12.0), (12.0, 17.0), (17.0, 12.0)]);
            g.line(&[(12.0, 17.0), (12.0, 3.0)]);
        }
        Tool::Compare => {
            // The frame's two halves, open towards the divider between them.
            g.rounded(&[(8.0, 5.0), (3.0, 5.0), (3.0, 19.0), (8.0, 19.0)], 2.0);
            g.rounded(&[(16.0, 5.0), (21.0, 5.0), (21.0, 19.0), (16.0, 19.0)], 2.0);
            g.line(&[(12.0, 2.0), (12.0, 22.0)]);
        }
        Tool::Paste => {
            // Lucide's clipboard: the board, its clip at the top.
            g.rounded(
                &[
                    (16.0, 4.0),
                    (20.0, 4.0),
                    (20.0, 22.0),
                    (4.0, 22.0),
                    (4.0, 4.0),
                    (8.0, 4.0),
                ],
                2.0,
            );
            g.rect((8.0, 2.0), (16.0, 6.0), 1.0, s);
        }
        Tool::Refresh => {
            // Lucide's refresh-cw: from the left over the top to the top right, an arrow
            // there pointing down; from the right under the bottom to the bottom left, an
            // arrow there pointing up.
            let mut top = g.arc_points((12.0, 12.0), 9.0, 180.0, 315.0);
            top.push((21.0, 8.0));
            g.line(&top);
            g.line(&[(21.0, 3.0), (21.0, 8.0), (16.0, 8.0)]);
            let mut bottom = g.arc_points((12.0, 12.0), 9.0, 0.0, 135.0);
            bottom.push((3.0, 16.0));
            g.line(&bottom);
            g.line(&[(8.0, 16.0), (3.0, 16.0), (3.0, 21.0)]);
        }
        Tool::ImportShapes => {
            // Lucide's file-input: an arrow going into a sheet from the left, through the
            // gap in its left side; the sheet's top right corner folded.
            g.rounded(
                &[
                    (4.0, 8.0),
                    (4.0, 2.0),
                    (15.0, 2.0),
                    (20.0, 7.0),
                    (20.0, 22.0),
                    (4.0, 22.0),
                ],
                2.0,
            );
            g.rounded(&[(14.0, 2.0), (14.0, 8.0), (20.0, 8.0)], 2.0);
            g.line(&[(2.0, 15.0), (12.0, 15.0)]);
            g.line(&[(9.0, 12.0), (12.0, 15.0), (9.0, 18.0)]);
        }
        Tool::CenterPanel => {
            // A rounded panel, ticks from the middle of its sides pointing at a dot at
            // its middle.
            g.rect((2.0, 5.0), (22.0, 19.0), 3.0, s);
            g.line(&[(2.0, 12.0), (7.0, 12.0)]);
            g.line(&[(22.0, 12.0), (17.0, 12.0)]);
            g.line(&[(12.0, 5.0), (12.0, 8.5)]);
            g.line(&[(12.0, 19.0), (12.0, 15.5)]);
            g.disc((12.0, 12.0), 1.75, c);
        }
        Tool::FlipH | Tool::FlipV => {
            // Drawn left to right, then swapped for top to bottom.
            let vertical = matches!(tool, Tool::FlipV);
            let pt = |x: f32, y: f32| if vertical { (y, x) } else { (x, y) };
            g.closed(&[pt(3.0, 6.0), pt(8.5, 12.0), pt(3.0, 18.0)], 0.5);
            g.closed(&[pt(21.0, 6.0), pt(15.5, 12.0), pt(21.0, 18.0)], 0.5);
            for y in [2.0, 8.0, 14.0, 20.0] {
                g.line(&[pt(12.0, y), pt(12.0, y + 2.0)]);
            }
        }
        Tool::Perspective => {
            let q = [(7.0, 5.0), (17.0, 5.0), (21.0, 19.0), (3.0, 19.0)];
            g.closed(&q, 0.5);
            for p in q {
                g.disc(p, 2.25, c);
            }
        }
        Tool::Straighten => {
            // A tilted panel, its low corner touching a level line.
            g.closed(&[(3.5, 7.0), (18.0, 3.0), (20.5, 13.0), (6.0, 17.0)], 1.5);
            g.line(&[(2.0, 21.0), (22.0, 21.0)]);
        }
        Tool::Align(a) => {
            // A guide line and two filled bars of different lengths lined up against
            // it, the drawing centered as the middle ones are. Drawn for horizontal
            // alignment, then swapped for vertical.
            let (vertical, pos) = match a {
                Align::Left => (false, -1.0),
                Align::CenterX => (false, 0.0),
                Align::Right => (false, 1.0),
                Align::Top => (true, -1.0),
                Align::CenterY => (true, 0.0),
                Align::Bottom => (true, 1.0),
            };
            let pt = |x: f32, y: f32| if vertical { (y, x) } else { (x, y) };
            // From the guide to the end of the long bar: a gap and the bar, 17 units.
            let (gap, long, short) = (2.0, 15.0, 9.0);
            let guide = 12.0 + pos * (gap + long) / 2.0;
            g.line(&[pt(guide, 2.0), pt(guide, 22.0)]);
            for (y, len) in [(8.25, long), (15.75, short)] {
                let x0 = match pos {
                    p if p < 0.0 => guide + gap,
                    p if p > 0.0 => guide - gap - len,
                    _ => 12.0 - len / 2.0,
                };
                let (a, b) = (pt(x0, y - 2.0), pt(x0 + len, y + 2.0));
                g.rect_fill(a, b, 1.0, c);
            }
        }
    }
}

/// The point `t` units along the diagonal from the grid's bottom left corner to its
/// top right, `w` units across it (to the bottom right): to draw tools held at 45°.
fn diag(t: f32, w: f32) -> (f32, f32) {
    let k = std::f32::consts::FRAC_1_SQRT_2;
    (2.0 + k * (t + w), 22.0 + k * (w - t))
}

/// The rounded end of a tool held on the diagonal (see [diag]), `w` units wide around
/// the point `t` along it: from its left side over the top to its right side.
fn cap(g: &Grid, t: f32, w: f32) -> Vec<(f32, f32)> {
    g.arc_points(diag(t, 0.0), w, 225.0, 405.0)
}

/// A magic wand: the wand from the bottom left, a four-pointed star at its tip and two
/// sparkles (Lucide's wand-sparkles). Detect shapes and a new random result.
pub(crate) fn wand(g: &Grid) {
    g.path(&[(2.0, 22.0), (12.0, 12.0)], false, 0.0, g.bold());
    // The star's sharp tips stick out past its points: it is set in from the corner.
    let (sx, sy) = (15.5, 8.5);
    let n = crate::ui::effects::WAND_STAR_POINTS;
    let star: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / n as f32;
            let r = if i % 2 == 0 { 5.0 } else { 1.4 };
            (sx + r * a.sin(), sy - r * a.cos())
        })
        .collect();
    g.closed(&star, 0.0);
    for (x, y, r) in [(5.0, 7.0, 2.0), (18.0, 18.0, 2.0)] {
        g.line(&[(x - r, y), (x + r, y)]);
        g.line(&[(x, y - r), (x, y + r)]);
    }
}
