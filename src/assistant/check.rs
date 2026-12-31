//! The artwork check: what would spoil the print of a finished artwork. It reads the
//! document and changes nothing.
//!
//! It judges what is printed: hidden layers are left out, as are those nothing shows of,
//! and a layer clipped to the one below counts only where that one shows. Texts are judged
//! by their letters, laid out anew: the box a layer keeps is that of the last frame drawn.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;

use crate::document::gradient::Ink;
use crate::document::{Document, Layer, Node, P2, shape, text};
use crate::render::{self, Cuts, Outlines, PlacedElement};

/// How far, in mm, something may reach over a cut line before it counts: less can't be
/// seen, and may only come from curves being cut in straight pieces.
const TOLERANCE_MM: f32 = 0.05;
/// Areas under this, in square mm, are nothing: what rounding leaves.
const MIN_AREA_MM2: f64 = 1e-3;
/// Largest coordinate worked with, in mm: past it, the layer is damaged.
const MAX_MM: f32 = 1e9;

/// Something wrong with a layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finding {
    /// The layer's id.
    pub layer: u64,
    pub kind: FindingKind,
}

/// What is wrong with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FindingKind {
    /// Letters of the text are over a hole.
    TextOverHole,
    /// The trim line cuts through the text.
    TextOverTrim,
    /// The image prints under the least resolution (see [`Layer::low_dpi`]): at this many DPI.
    LowResolution(f32),
    /// The image's file, or the text's font, wasn't found.
    Missing,
    /// The layer is entirely outside the trim line.
    OffPanel,
}

/// What is wrong with the artwork of `doc`, bottom layer first. `elements` are the
/// template's, placed on the page without the holes turned off
/// (see `render::placed_elements`); without a closed trim line, there is no panel to be off.
pub fn artwork(doc: &Document, elements: &[PlacedElement]) -> Vec<Finding> {
    let mut check = Check {
        doc,
        panel: Panel::new(elements),
        found: Vec::new(),
    };
    check.nodes(&doc.layers, None);
    check.found
}

/// Closed shapes in page mm, filled under the nonzero rule.
type Rings = Vec<Vec<P2>>;

/// Where the template cuts, give or take `TOLERANCE_MM`.
struct Panel {
    /// The panel's inside, a little smaller and a little larger; `None` without a closed
    /// trim line.
    trim: Option<(Rings, Rings)>,
    /// The holes, a little smaller.
    holes: Rings,
}

impl Panel {
    fn new(elements: &[PlacedElement]) -> Self {
        // A page of a damaged size places its template nowhere.
        let sound: Vec<PlacedElement> = elements
            .iter()
            .map(|e| {
                let mut e = e.clone();
                e.polylines.retain(|p| p.points.iter().all(is_sound));
                e
            })
            .collect();
        let cuts = |bleed_mm| {
            let cuts = Cuts {
                bleed_mm,
                ..Cuts::default()
            };
            render::cut_rings(&sound, cuts)
        };
        // Bleed grows the panel and shrinks the holes.
        let (larger, holes) = cuts(TOLERANCE_MM);
        let (smaller, _) = cuts(-TOLERANCE_MM);
        Self {
            trim: smaller.zip(larger).filter(|(s, _)| !is_nothing(s)),
            holes,
        }
    }
}

struct Check<'a> {
    doc: &'a Document,
    panel: Panel,
    found: Vec<Finding>,
}

impl Check<'_> {
    /// Checks the nodes of a list, which show only inside `clip`, if any.
    fn nodes(&mut self, nodes: &[Node], clip: Option<&Rings>) {
        for (base, clipped) in stacks(nodes) {
            self.node(base, clip);
            if clipped.is_empty() {
                continue;
            }
            let area = self.area(base, clip);
            if area.as_ref().is_some_and(|a| is_nothing(a)) {
                continue;
            }
            for node in clipped {
                self.node(node, area.as_ref().or(clip));
            }
        }
    }

    fn node(&mut self, node: &Node, clip: Option<&Rings>) {
        if !is_shown(node) {
            return;
        }
        match node {
            Node::Group(g) => self.nodes(&g.children, clip),
            Node::Layer(l) => self.layer(l, clip),
        }
    }

    fn layer(&mut self, layer: &Layer, clip: Option<&Rings>) {
        let mut add = |kind| {
            self.found.push(Finding {
                layer: layer.id,
                kind,
            });
        };
        if layer.broken {
            add(FindingKind::Missing);
            // A missing image draws nothing; a text is drawn with another font.
            if !layer.is_drawn() {
                return;
            }
        }
        if let Some(dpi) = layer.low_dpi()
            && layer.corners().iter().all(is_sound)
        {
            add(FindingKind::LowResolution(dpi));
        }
        if self.panel.trim.is_none() && self.panel.holes.is_empty() {
            return;
        }
        let layer = laid_out(layer, self.doc);
        let is_text = layer.text.is_some();
        // Its box first, which is quick: most layers are clear of every cut.
        let Some(frame) = frame(&layer) else { return };
        let trim = (self.panel.trim.as_ref()).filter(|(_, larger)| reaches_out(&frame, larger));
        let near_hole = is_text && overlaps(&frame, &self.panel.holes);
        if trim.is_none() && !near_hole {
            return;
        }
        let Some(own) = printed(&layer) else { return };
        let shown = cut(&own, clip);
        if near_hole && overlaps(&shown, &self.panel.holes) {
            add(FindingKind::TextOverHole);
        }
        // Moved off what it is clipped to, it shows nowhere: judged by where it is.
        let seen = if is_nothing(&shown) { &own } else { &shown };
        if let Some((smaller, larger)) = trim
            && !is_nothing(seen)
        {
            if !overlaps(seen, smaller) {
                add(FindingKind::OffPanel);
            } else if is_text && reaches_out(&shown, larger) {
                add(FindingKind::TextOverTrim);
            }
        }
    }

    /// Where a node shows, inside `clip`, if any; `None` if it can't be told.
    fn area(&self, node: &Node, clip: Option<&Rings>) -> Option<Rings> {
        if !is_shown(node) {
            return Some(Vec::new());
        }
        match node {
            // A missing image draws nothing.
            Node::Layer(l) if l.broken && !l.is_drawn() => Some(Vec::new()),
            Node::Layer(l) => Some(cut(&printed(&laid_out(l, self.doc))?, clip)),
            // What is clipped shows only where its base does.
            Node::Group(g) => {
                let areas = stacks(&g.children).map(|(base, _)| self.area(base, clip));
                Some(areas.collect::<Option<Vec<_>>>()?.concat())
            }
        }
    }
}

/// The nodes of a list, each with those clipped to it (see `Node::clip`).
fn stacks(nodes: &[Node]) -> impl Iterator<Item = (&Node, &[Node])> {
    let mut rest = nodes;
    std::iter::from_fn(move || {
        let (base, above) = rest.split_first()?;
        // One with nothing under it to be clipped to is drawn as it is.
        let count = if base.clip() {
            0
        } else {
            above.iter().take_while(|n| n.clip()).count()
        };
        let (clipped, next) = above.split_at(count);
        rest = next;
        Some((base, clipped))
    })
}

/// The node is drawn, as far as its own settings go.
fn is_shown(node: &Node) -> bool {
    let opacity = match node {
        Node::Group(g) => g.opacity,
        Node::Layer(l) => l.opacity,
    };
    node.visible() && opacity > 0.0
}

/// The layer with its box as its text or shape now needs it.
fn laid_out(layer: &Layer, doc: &Document) -> Layer {
    if layer.text.is_some() {
        return text::laid_out(layer, doc);
    }
    let mut layer = layer.clone();
    if layer.shape.is_some() {
        shape::layout(&mut layer, true);
    }
    layer
}

/// The layer's box on the page. What the effects of an image or a shape draw around it,
/// such as a glow, is part of it; a text is its letters. `None` for a damaged layer.
fn frame(layer: &Layer) -> Option<Rings> {
    let [w, h] = layer.size_px.map(|v| v as f32);
    let [x0, y0, x1, y1] = if layer.text.is_some() {
        [0.0, 0.0, w, h]
    } else {
        layer.shown_rect()
    };
    let map = layer.homography();
    let ring = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| map.apply(p));
    // Turned the same way round whether flipped or not, to add up with others.
    (ring.iter().all(is_sound)).then(|| simplified(&vec![ring.to_vec()]))
}

/// What shows of the layer on the page: what it draws, or its box when its effects draw around
/// it too, as only the box tells how far. A text is its letters. `None` for a damaged layer.
fn printed(layer: &Layer) -> Option<Rings> {
    let is_wider = (layer.fx.as_ref()).is_some_and(|fx| fx.pad.iter().any(|&pad| pad != 0.0));
    if is_wider && layer.text.is_none() {
        frame(layer)
    } else {
        drawn(layer)
    }
}

/// What the layer draws on the page: a text's letters, a shape, an image's box. `None` for
/// a damaged layer.
fn drawn(layer: &Layer) -> Option<Rings> {
    if !layer.is_drawn() {
        return frame(layer);
    }
    let all = render::outlines(layer)?;
    let sound = (all.fills.iter())
        .flat_map(|(path, _, _)| path.points())
        .all(|p| is_sound(&all.map.apply([p.x, p.y])));
    if !sound {
        return None;
    }
    let (painted, clip) = match all.clip {
        Some((path, painted, rule)) => (painted, Some((path, rule))),
        None => (0..0, None),
    };
    let rings = |fills| {
        render::clip_rings(&Outlines {
            fills,
            clip: None,
            map: all.map,
        })
    };
    let (mut inside, mut others) = (Vec::new(), Vec::new());
    for (i, fill) in all.fills.into_iter().enumerate() {
        // Without a color, it doesn't show.
        if matches!(fill.1, Ink::Solid([_, _, _, 0])) {
            continue;
        }
        if painted.contains(&i) {
            inside.push(fill);
        } else {
            others.push(fill);
        }
    }
    let mut out = rings(others);
    // Strokes painted in a shape stop at its outline.
    if let Some((path, rule)) = clip
        && !inside.is_empty()
    {
        let outline = rings(vec![(path, Ink::Solid([0, 0, 0, 255]), rule)]);
        out.extend(cut(&rings(inside), Some(&outline)));
    }
    Some(out)
}

/// A point fit to work with.
fn is_sound(p: &P2) -> bool {
    p.iter().all(|v| v.abs() <= MAX_MM)
}

fn simplified(rings: &Rings) -> Rings {
    let shapes = rings.simplify_shape(FillRule::NonZero);
    shapes.into_iter().flatten().collect()
}

/// The part of `rings` inside `clip`; all of it without one.
fn cut(rings: &Rings, clip: Option<&Rings>) -> Rings {
    match clip {
        Some(clip) => combined(rings, clip, OverlayRule::Intersect),
        None => rings.clone(),
    }
}

fn combined(a: &Rings, b: &Rings, rule: OverlayRule) -> Rings {
    let shapes = a.overlay(b, rule, FillRule::NonZero);
    shapes.into_iter().flatten().collect()
}

fn overlaps(a: &Rings, b: &Rings) -> bool {
    !is_nothing(&combined(a, b, OverlayRule::Intersect))
}

/// Some of `a` is outside `b`.
fn reaches_out(a: &Rings, b: &Rings) -> bool {
    !is_nothing(&combined(a, b, OverlayRule::Difference))
}

/// The area is too small to matter. Rings around empty space run the other way round than
/// those around a filled one, so theirs is taken off.
fn is_nothing(rings: &[Vec<P2>]) -> bool {
    let twice: f64 = (rings.iter())
        .filter_map(|ring| Some((ring, ring.first()?)))
        .map(|(ring, o)| {
            // From its own first point: far from the page's corner, the terms would be
            // much larger than their sum.
            let at = |p: &P2| [0, 1].map(|k| f64::from(p[k]) - f64::from(o[k]));
            let pairs = ring.windows(2).map(|w| (at(&w[0]), at(&w[1])));
            pairs.map(|(p, q)| p[0] * q[1] - p[1] * q[0]).sum::<f64>()
        })
        .sum();
    twice.abs() / 2.0 <= MIN_AREA_MM2
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::document::shape::ShapeKind;
    use crate::document::text::{BUILTIN_FAMILY, PathKind};
    use crate::document::{Group, paint};
    use crate::render::effects::cache::Processed;
    use crate::template::{self, ElementKind, Polyline};

    const PANEL: (P2, P2) = ([20.0, 20.0], [220.0, 120.0]);

    fn element(kind: ElementKind, (lo, hi): (P2, P2)) -> PlacedElement {
        PlacedElement {
            kind,
            polylines: vec![Polyline {
                points: vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]],
                closed: true,
            }],
            centers: Vec::new(),
        }
    }

    /// The panel, with a hole in it.
    fn with_hole(lo: P2, hi: P2) -> Vec<PlacedElement> {
        vec![
            element(ElementKind::Outline, PANEL),
            element(ElementKind::Holes, (lo, hi)),
        ]
    }

    fn panel() -> Vec<PlacedElement> {
        vec![element(ElementKind::Outline, PANEL)]
    }

    fn doc(layers: Vec<Layer>) -> Document {
        Document {
            layers: layers.into_iter().map(node).collect(),
            ..Default::default()
        }
    }

    fn node(layer: Layer) -> Node {
        Node::Layer(Box::new(layer))
    }

    fn group(id: u64, children: Vec<Node>) -> Group {
        Group {
            id,
            name: "Group".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: Default::default(),
            expanded: true,
            children,
            element: None,
        }
    }

    fn text(id: u64, content: &str, pt: f32, center: P2) -> Layer {
        let mut layer = text::new_layer(id, content, BUILTIN_FAMILY.into(), center);
        text::set_size_pt(&mut layer, pt);
        layer
    }

    /// An image of 300 DPI.
    fn image(id: u64, size_mm: P2, center: P2) -> Layer {
        let mut layer = Layer::new(id, "Image".into(), "image.png".into());
        layer.size_px = size_mm.map(|v| (v / 25.4 * 300.0).round() as u32);
        layer.transform.scale = [25.4 / 300.0; 2];
        layer.transform.center = center;
        layer
    }

    /// Corners of the box around the text's letters, on the page.
    fn letters(layer: &Layer) -> (P2, P2) {
        let o = text::outlines(&text::laid_out(layer, &Document::default())).unwrap();
        let points = render::clip_rings(&o).concat();
        points
            .iter()
            .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            })
    }

    fn kinds(doc: &Document, elements: &[PlacedElement]) -> Vec<(u64, FindingKind)> {
        let found = artwork(doc, elements);
        found.into_iter().map(|f| (f.layer, f.kind)).collect()
    }

    use FindingKind::*;

    #[test]
    fn a_text_over_a_hole_is_found_one_beside_it_is_not() {
        let layer = text(1, "H", 40.0, [100.0, 70.0]);
        let ([_, top], [right, bottom]) = letters(&layer);
        let doc = doc(vec![layer]);
        // The hole's left edge this far from the letter's right one.
        let at = |gap: f32| with_hole([right + gap, top], [right + 20.0, bottom]);
        assert_eq!(kinds(&doc, &at(0.5)), []);
        assert_eq!(kinds(&doc, &at(0.0)), [], "touching it");
        assert_eq!(kinds(&doc, &at(-0.03)), [], "too little to be seen");
        assert_eq!(kinds(&doc, &at(-0.1)), [(1, TextOverHole)]);
        // Lost in a hole larger than it.
        let hole = with_hole([80.0, 50.0], [120.0, 90.0]);
        assert_eq!(kinds(&doc, &hole), [(1, TextOverHole)]);
    }

    #[test]
    fn the_letters_count_not_the_box_around_them() {
        // A button inside the ring of the letter, and one its lower left corner has room for.
        let doc = |layer| doc(vec![layer]);
        let o = doc(text(1, "O", 200.0, [120.0, 70.0]));
        let (lo, hi) = letters(o.layer(1).unwrap());
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let button = |c: P2| with_hole([c[0] - 2.0, c[1] - 2.0], [c[0] + 2.0, c[1] + 2.0]);
        assert_eq!(kinds(&o, &button(c)), []);
        assert_eq!(kinds(&o, &button([lo[0] + 1.0, c[1]])), [(1, TextOverHole)]);
        assert_eq!(kinds(&o, &button([lo[0] + 2.0, lo[1] + 2.0])), []);
        // Turned a quarter, the letter is where its layer turns it.
        let mut turned = text(1, "I", 200.0, [120.0, 70.0]);
        let beside = button([120.0 + 20.0, 70.0]);
        assert_eq!(kinds(&doc(turned.clone()), &beside), []);
        turned.transform.rotation_deg = 90.0;
        assert_eq!(kinds(&doc(turned.clone()), &beside), [(1, TextOverHole)]);
        // Tilted until it is seen almost edge on, it no longer reaches there.
        turned.transform.tilt_x_deg = 80.0;
        assert_eq!(kinds(&doc(turned), &beside), []);
    }

    #[test]
    fn the_outline_of_a_text_counts_unless_it_has_no_color() {
        let mut layer = text(1, "H", 40.0, [100.0, 70.0]);
        let ([_, top], [right, bottom]) = letters(&layer);
        let hole = with_hole([right + 0.5, top], [right + 20.0, bottom]);
        let t = layer.text.as_mut().unwrap();
        (t.outline, t.outline_width) = (true, 0.1);
        assert_eq!(kinds(&doc(vec![layer.clone()]), &hole), [(1, TextOverHole)]);
        layer.text.as_mut().unwrap().outline_color[3] = 0;
        assert_eq!(kinds(&doc(vec![layer]), &hole), []);
    }

    #[test]
    fn a_text_is_checked_as_it_is_now_not_as_last_drawn() {
        // Laid out for one letter, then given a longer text.
        let mut layer = text(1, "I", 40.0, [100.0, 70.0]);
        layer = text::laid_out(&layer, &Document::default());
        let hole = with_hole([120.0, 60.0], [130.0, 80.0]);
        assert_eq!(kinds(&doc(vec![layer.clone()]), &hole), []);
        layer.text.as_mut().unwrap().content = "HHHHHHHHHH".into();
        assert_eq!(kinds(&doc(vec![layer]), &hole), [(1, TextOverHole)]);
    }

    #[test]
    fn a_text_along_a_shape_is_checked_where_the_shape_takes_it() {
        let line = shape::new_layer(1, ShapeKind::Line, [100.0, 70.0]);
        let mut layer = text(2, "HHH", 20.0, [40.0, 40.0]);
        let path = &mut layer.text.as_mut().unwrap().path;
        (path.kind, path.shape, path.position) = (PathKind::Shape, 1, 50.0);
        let mut doc = doc(vec![line, layer]);
        let hole = with_hole([95.0, 62.0], [105.0, 72.0]);
        assert_eq!(kinds(&doc, &hole), [(2, TextOverHole)]);
        doc.layer_mut(1).unwrap().transform.center[1] = 100.0;
        assert_eq!(kinds(&doc, &hole), []);
        // Its shape deleted, it stays where it is.
        doc.remove(1);
        assert_eq!(kinds(&doc, &hole), []);
    }

    #[test]
    fn a_text_across_the_trim_line_is_found_one_along_it_is_not() {
        let layer = text(1, "H", 40.0, [100.0, 70.0]);
        let (_, [right, _]) = letters(&layer);
        // The letter's right edge this far past the panel's.
        let past = |by: f32| {
            let mut layer = layer.clone();
            layer.transform.center[0] += PANEL.1[0] - right + by;
            kinds(&doc(vec![layer]), &panel())
        };
        assert_eq!(past(-0.5), []);
        assert_eq!(past(0.0), []);
        assert_eq!(past(0.03), []);
        assert_eq!(past(0.1), [(1, TextOverTrim)]);
        assert_eq!(past(50.0), [(1, OffPanel)], "off it, not across the line");
    }

    #[test]
    fn a_layer_off_the_panel_is_found_one_partly_on_it_is_not() {
        let at = |x: f32| kinds(&doc(vec![image(1, [40.0, 20.0], [x, 70.0])]), &panel());
        assert_eq!(at(300.0), [(1, OffPanel)]);
        assert_eq!(at(1e6), [(1, OffPanel)]);
        assert_eq!(at(240.0), [(1, OffPanel)], "side by side with it");
        assert_eq!(at(239.0), []);
        assert_eq!(at(100.0), []);
        // A background covers the panel and goes past it.
        let cover = doc(vec![image(1, [300.0, 200.0], [120.0, 70.0])]);
        assert_eq!(kinds(&cover, &panel()), []);
        // A shape is judged by what it draws: the panel's corner is in its box only.
        let mut disk = shape::new_layer(1, ShapeKind::Ellipse, [0.0, 0.0]);
        disk.shape.as_mut().unwrap().size = [50.0, 50.0];
        assert_eq!(kinds(&doc(vec![disk.clone()]), &panel()), [(1, OffPanel)]);
        disk.transform.center = [10.0, 10.0];
        assert_eq!(kinds(&doc(vec![disk]), &panel()), []);
    }

    #[test]
    fn paint_past_the_edge_of_its_canvas_is_not_drawn() {
        // Wholly left of the panel, or over its edge, with a stroke going on into the panel.
        let canvas = |right: f32| {
            let (lo, hi) = ([2.0, 60.0], [right, 80.0]);
            let mut layer = shape::new_canvas_layer(1, ShapeKind::Rectangle, lo, hi);
            let pen = paint::Pen::new(paint::Tool::Pencil, 2.0, [0, 0, 0, 255]);
            let stroke = [[10.0, 70.0, 1.0], [60.0, 70.0, 1.0]];
            assert!(shape::add_stroke(&mut layer, &stroke, &pen));
            kinds(&doc(vec![layer]), &panel())
        };
        assert_eq!(canvas(18.0), [(1, OffPanel)]);
        assert_eq!(canvas(30.0), []);
    }

    /// Effects that draw this far around their layer, in its pixels.
    fn effects(pad: f32) -> Option<Processed> {
        let texture = egui::ColorImage::filled([1, 1], egui::Color32::WHITE);
        let ctx = egui::Context::default();
        Some(Processed {
            texture: ctx.load_texture("fx", texture, Default::default()),
            key: 0,
            full: true,
            preview: Arc::new(tiny_skia::Pixmap::new(1, 1).unwrap()),
            pad: [pad; 4],
        })
    }

    #[test]
    fn what_effects_draw_around_an_image_is_part_of_it() {
        let mut layer = image(1, [40.0, 20.0], [250.0, 70.0]);
        // 10 mm from the panel, with a glow this wide.
        let mut glowing = |mm: f32| {
            layer.fx = effects(mm / 25.4 * 300.0);
            kinds(&doc(vec![layer.clone()]), &panel())
        };
        assert_eq!(glowing(5.0), [(1, OffPanel)]);
        assert_eq!(glowing(15.0), []);
    }

    /// Effects that draw nothing around a shape leave it its outline, where it is checked and
    /// where it is a base; those that do give it its box.
    #[test]
    fn effects_count_the_same_for_a_layer_and_for_what_is_clipped_to_it() {
        // The panel's corner, or the text, is in the box of the disk only.
        let disk = |center: P2, pad: f32| {
            let mut disk = shape::new_layer(1, ShapeKind::Ellipse, center);
            disk.shape.as_mut().unwrap().size = [50.0, 50.0];
            disk.fx = effects(pad);
            disk
        };
        let alone = |pad| kinds(&doc(vec![disk([0.0, 0.0], pad)]), &panel());
        assert_eq!(alone(0.0), [(1, OffPanel)]);
        assert_eq!(alone(1.0), []);
        let hole = with_hole([76.0, 46.0], [80.0, 50.0]);
        let clipped = |pad| {
            let mut words = text(2, "HHHH", 40.0, [80.0, 48.0]);
            words.clip = true;
            kinds(&doc(vec![disk([100.0, 70.0], pad), words]), &hole)
        };
        assert_eq!(clipped(0.0), []);
        assert_eq!(clipped(1.0), [(2, TextOverHole)]);
    }

    #[test]
    fn a_layer_drawing_nothing_is_not_off_the_panel() {
        let canvas = shape::new_canvas_layer(1, ShapeKind::Rectangle, [300.0; 2], [350.0; 2]);
        let blank = text(2, " ", 40.0, [300.0, 70.0]);
        assert_eq!(kinds(&doc(vec![canvas, blank]), &panel()), []);
    }

    #[test]
    fn an_image_under_150_dpi_is_found_one_at_150_is_not() {
        let at = |dpi: f32, turn: f32| {
            let mut layer = image(1, [40.0, 20.0], [101.3, 67.7]);
            layer.transform.scale = [25.4 / dpi; 2];
            layer.transform.rotation_deg = turn;
            // Without a template too.
            kinds(&doc(vec![layer]), &[])
        };
        for turn in [0.0, 33.0] {
            assert_eq!(at(150.0, turn), []);
            assert_eq!(at(300.0, turn), []);
            // As the layers panel says it.
            assert!(matches!(at(149.97, turn)[..], [(1, LowResolution(_))]));
            let found = at(149.0, turn);
            assert!(
                matches!(found[..], [(1, LowResolution(dpi))] if (dpi - 149.0).abs() < 0.1),
                "{found:?}"
            );
        }
    }

    #[test]
    fn a_missing_image_or_font_is_found() {
        let mut picture = image(1, [40.0, 20.0], [300.0, 70.0]);
        // Too few pixels and off the panel: nothing of it is drawn anyway.
        picture.transform.scale = [1.0; 2];
        let mut words = text(2, "H", 40.0, [300.0, 70.0]);
        let found = kinds(&doc(vec![picture.clone(), words.clone()]), &panel());
        assert!(!found.iter().any(|f| f.1 == Missing), "{found:?}");
        (picture.broken, words.broken) = (true, true);
        // The text is drawn all the same, with the built-in font.
        assert_eq!(
            kinds(&doc(vec![picture, words]), &panel()),
            [(1, Missing), (2, Missing), (2, OffPanel)]
        );
    }

    #[test]
    fn what_is_hidden_is_left_out() {
        let bad = || {
            let mut image = image(1, [40.0, 20.0], [300.0, 70.0]);
            image.broken = true;
            image
        };
        assert_eq!(kinds(&doc(vec![bad()]), &panel()), [(1, Missing)]);
        let mut hidden = bad();
        hidden.visible = false;
        let mut clear = bad();
        clear.opacity = 0.0;
        assert_eq!(kinds(&doc(vec![hidden, clear]), &panel()), []);
        // In a group, hidden or not.
        let in_group = |set: fn(&mut Group)| {
            let mut g = group(2, vec![node(bad())]);
            set(&mut g);
            let doc = Document {
                layers: vec![Node::Group(g)],
                ..Default::default()
            };
            kinds(&doc, &panel())
        };
        assert_eq!(in_group(|_| ()), [(1, Missing)]);
        assert_eq!(in_group(|g| g.visible = false), []);
        assert_eq!(in_group(|g| g.opacity = 0.0), []);
    }

    #[test]
    fn a_clipped_layer_counts_where_its_base_shows() {
        let words = text(2, "HHHHHHHH", 40.0, [120.0, 70.0]);
        let ([left, top], [right, bottom]) = letters(&words);
        let hole = with_hole([right - 10.0, top], [right, bottom]);
        let clipped = |mut base: Layer, visible: bool, grouped: bool| {
            let mut words = words.clone();
            words.clip = true;
            base.visible = visible;
            let base = if grouped {
                Node::Group(group(3, vec![node(base)]))
            } else {
                node(base)
            };
            let doc = Document {
                layers: vec![base, node(words)],
                ..Default::default()
            };
            kinds(&doc, &hole)
        };
        // The base ends before the hole, or goes over it.
        let base = |to: f32| image(1, [to - left, 40.0], [(left + to) / 2.0, 70.0]);
        for grouped in [false, true] {
            assert_eq!(clipped(base(right - 12.0), true, grouped), []);
            let over = clipped(base(right + 5.0), true, grouped);
            assert_eq!(over, [(2, TextOverHole)]);
            // With its base hidden, it isn't drawn.
            assert_eq!(clipped(base(right + 5.0), false, grouped), []);
        }
        // Mirrored, a base covers the same place.
        let mut mirrored = base(right + 5.0);
        mirrored.transform.flip_x = true;
        assert_eq!(clipped(mirrored, true, true), [(2, TextOverHole)]);
        // At the bottom, there is nothing to clip it to.
        let mut alone = words.clone();
        alone.clip = true;
        assert_eq!(kinds(&doc(vec![alone]), &hole), [(2, TextOverHole)]);
    }

    #[test]
    fn a_hole_turned_off_is_left_out() {
        let entries = template::scan(&template::tests::fixtures_dir());
        let entry = entries.iter().find(|e| e.id == "cosmox - T16").unwrap();
        let template = template::load(entry).unwrap();
        let holes = (template.elements.iter())
            .find(|e| e.kind == ElementKind::Holes)
            .unwrap();
        let mut doc = Document::default();
        let center = doc
            .template_affine(template.size_mm)
            .apply(holes.centers[0]);
        doc.layers.push(node(text(1, "H", 8.0, center)));
        let check = |doc: &Document| kinds(doc, &render::placed_elements(doc, &template));
        assert_eq!(check(&doc), [(1, TextOverHole)]);
        doc.holes_off.set(holes, Some(0), false);
        assert_eq!(check(&doc), []);
    }

    #[test]
    fn without_a_template_nothing_is_cut() {
        let far = doc(vec![
            text(1, "H", 40.0, [900.0, 70.0]),
            image(2, [40.0, 20.0], [900.0, 70.0]),
        ]);
        assert_eq!(kinds(&far, &[]), []);
        // Nor by a trim line left open.
        let mut open = panel();
        open[0].polylines[0].closed = false;
        assert_eq!(kinds(&far, &open), []);
        assert_eq!(kinds(&Document::default(), &panel()), []);
    }

    #[test]
    fn a_damaged_document_is_checked_without_a_crash() {
        let mut layers = Vec::new();
        for v in [f32::NAN, f32::INFINITY, 1e38, 0.0, -1.0] {
            for i in 0..4 {
                for base in [
                    text(1, "H", 40.0, [100.0, 70.0]),
                    image(2, [40.0, 20.0], [100.0, 70.0]),
                    shape::new_layer(3, ShapeKind::Rectangle, [100.0, 70.0]),
                ] {
                    let mut layer = base;
                    let t = &mut layer.transform;
                    match i {
                        0 => t.center[0] = v,
                        1 => t.scale[0] = v,
                        2 => t.rotation_deg = v,
                        _ => t.distort[2] = [v, v],
                    }
                    layers.push(layer.clone());
                    layer.clip = true;
                    layers.push(layer);
                }
            }
        }
        let mut empty = image(4, [40.0, 20.0], [100.0, 70.0]);
        empty.size_px = [0, 0];
        layers.push(empty);
        let doc = doc(layers);
        let mut elements = panel();
        artwork(&doc, &elements);
        elements[0].polylines[0].points[1] = [f32::NAN, f32::INFINITY];
        artwork(&doc, &elements);
    }

    /// As a cabinet's template has them: side by side, each cut out.
    #[test]
    fn several_panels_are_each_a_place_to_be() {
        let mut both = panel();
        both.extend([element(
            ElementKind::Outline,
            ([240.0, 20.0], [440.0, 120.0]),
        )]);
        let at = |x: f32| {
            let layers = vec![
                text(1, "H", 40.0, [x, 70.0]),
                image(2, [4.0, 4.0], [x, 70.0]),
            ];
            kinds(&doc(layers), &both)
        };
        assert_eq!(at(120.0), []);
        assert_eq!(at(340.0), []);
        assert_eq!(at(230.0), [(1, OffPanel), (2, OffPanel)], "between them");
        assert_eq!(at(240.0), [(1, TextOverTrim)]);
    }

    #[test]
    fn a_hole_counts_with_a_trim_line_left_open() {
        let mut open = with_hole([95.0, 60.0], [105.0, 80.0]);
        open[0].polylines[0].closed = false;
        let at = |x: f32| kinds(&doc(vec![text(1, "H", 40.0, [x, 70.0])]), &open);
        assert_eq!(at(100.0), [(1, TextOverHole)]);
        assert_eq!(at(220.0), [], "over the open line");
        assert_eq!(at(900.0), []);
    }

    /// A long text shows only inside its base.
    #[test]
    fn a_text_clipped_inside_the_trim_line_isnt_across_it() {
        let across = |base: Layer| {
            let mut words = text(2, "HHHHHHHH", 40.0, [PANEL.1[0], 70.0]);
            words.clip = true;
            kinds(&doc(vec![base, words]), &panel())
        };
        let right = PANEL.1[0];
        assert_eq!(across(image(1, [40.0, 40.0], [right - 21.0, 70.0])), []);
        let over = image(1, [40.0, 40.0], [right, 70.0]);
        assert_eq!(across(over.clone()), [(2, TextOverTrim)]);
        // A missing image draws nothing, nor what is clipped to it.
        let missing = Layer {
            broken: true,
            ..over
        };
        assert_eq!(across(missing), [(1, Missing)]);
    }
}
