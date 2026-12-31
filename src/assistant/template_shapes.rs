//! The template's shapes as the assistant knows them: the trim line and the holes, each with a key
//! that it names it by. The app gives a layer their outline itself (see [`outline`]): no
//! coordinate goes through the model.

use std::collections::BTreeMap;

use crate::document::background;
use crate::document::shape::{Shape, ShapeKind};
use crate::document::variables::{self, Bindings, Field};
use crate::document::{Document, P2};
use crate::export::marks;
use crate::i18n::translate;
use crate::render;
use crate::template::{ElementKind, Polyline, Template};

/// How far from round a shape drawn as a circle may be, in mm: circles are kept as short lines.
const ROUND_MM: f32 = 0.1;
/// Fewest points of a circle: a square's or an octagon's are as far from its center.
const ROUND_POINTS: usize = 16;

/// A shape of the template, on the page.
#[derive(Clone, Debug)]
pub struct TemplateShape {
    /// What the model names it by: `t` and its number among all those of the template, so that
    /// turning a hole off doesn't change the others'.
    pub key: String,
    pub kind: ElementKind,
    /// Its element's name, and its own there, as the app shows them.
    pub element: String,
    pub name: String,
    /// In page mm.
    pub line: Polyline,
    /// Its id in the template and its center, which a layer's position can be linked to (see
    /// `Document::template_points`); None without an id.
    pub point: Option<(String, P2)>,
    /// The formulas of the template that its width and height follow, when it is round or an
    /// ellipse: another shape's corners would stretch with its size.
    pub size: [Option<String>; 2],
}

/// The shapes of `template` that the project has, where `render::placed_elements` puts them.
/// `links` are the template's own, by shape id (see `TemplateConfig::bindings`).
pub fn placed(
    doc: &Document,
    template: &Template,
    links: &BTreeMap<String, Bindings>,
) -> Vec<TemplateShape> {
    let elements = render::placed_elements(doc, template);
    let place = doc.template_affine(template.size_mm);
    let mut number = 0;
    let mut out = Vec::new();
    for (e, placed) in template.elements.iter().zip(elements) {
        // It has only those that are on, in their order.
        let mut lines = placed.polylines.into_iter();
        for i in 0..e.polylines.len() {
            number += 1;
            if !doc.element_on(e) || doc.holes_off.leaves_out_hole(e, i) {
                continue;
            }
            let Some(line) = lines.next() else { break };
            let mut shape = TemplateShape {
                key: format!("t{number}"),
                kind: e.kind,
                element: translate(&e.name).to_owned(),
                name: match e.kind {
                    ElementKind::Outline => e.names.get(i).cloned().flatten().unwrap_or_default(),
                    ElementKind::Holes => e.hole_name(i),
                },
                line,
                point: (e.ids.get(i).and_then(Option::as_ref))
                    .and_then(|id| e.points.iter().find(|(named, _)| named == id))
                    .map(|(id, at)| (id.clone(), place.apply(*at))),
                size: [None, None],
            };
            let id = e.ids.get(i).and_then(Option::as_ref);
            if let Some(links) = id.and_then(|id| links.get(id)) {
                shape.size = shape.size_links(doc, links);
            }
            out.push(shape);
        }
    }
    out
}

impl TemplateShape {
    /// The corners of the box around it, if it has any point.
    pub fn bounds(&self) -> Option<(P2, P2)> {
        marks::bounds([&self.line])
    }

    /// The center and diameter of a circle.
    pub fn circle(&self) -> Option<(P2, f32)> {
        let points = &self.line.points;
        if !self.line.closed || points.len() < ROUND_POINTS {
            return None;
        }
        let (lo, hi) = self.bounds()?;
        let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let diameter = ((hi[0] - lo[0]) + (hi[1] - lo[1])) / 2.0;
        let off = |p: &P2| (p[0] - center[0]).hypot(p[1] - center[1]) - diameter / 2.0;
        (points.iter().all(|p| off(p).abs() <= ROUND_MM)).then_some((center, diameter))
    }

    /// Whether it is an ellipse, not turned: a circle too.
    fn is_ellipse(&self) -> bool {
        let points = &self.line.points;
        if !self.line.closed || points.len() < ROUND_POINTS {
            return false;
        }
        let Some((lo, hi)) = self.bounds() else {
            return false;
        };
        let half = [0, 1].map(|k| ((hi[k] - lo[k]) / 2.0).max(1e-3));
        let off = |p: &P2| {
            let [x, y] = [0, 1].map(|k| (p[k] - (lo[k] + hi[k]) / 2.0) / half[k]);
            (x.hypot(y) - 1.0) * half[0].min(half[1])
        };
        points.iter().all(|p| off(p).abs() <= ROUND_MM)
    }

    /// What its width and height follow in the template, those of `links` that give its size.
    fn size_links(&self, doc: &Document, links: &Bindings) -> [Option<String>; 2] {
        let Some((lo, hi)) = self.bounds().filter(|_| self.is_ellipse()) else {
            return [None, None];
        };
        let (width, height) = (links.get(&Field::Width), links.get(&Field::Height));
        // Either is the diameter of a circle.
        let formulas = match self.circle() {
            Some(_) => [width.or(height), height.or(width)],
            None => [width, height],
        };
        [0, 1].map(|k| {
            let value = variables::template_length(doc, formulas[k]?)?;
            let is_its = (value - (hi[k] - lo[k])).abs() <= 2.0 * ROUND_MM;
            is_its.then(|| formulas[k].cloned()).flatten()
        })
    }

    /// The radii of its rounded corners, the smallest first, and how many corners are sharp.
    pub fn corners(&self) -> (Vec<f32>, usize) {
        if !self.line.closed || self.circle().is_some() {
            return (Vec::new(), 0);
        }
        let corners = sharpened(&self.line.points);
        let mut radii: Vec<f32> = corners.iter().map(|c| c.1).filter(|r| *r > 0.0).collect();
        radii.sort_by(f32::total_cmp);
        radii.dedup_by(|a, b| (*a - *b).abs() < SAME_RADIUS_MM);
        let points: Vec<P2> = corners.iter().map(|c| c.0).collect();
        let turns = turns(&points);
        let sharp = corners
            .iter()
            .zip(turns)
            .filter(|(c, t)| c.1 == 0.0 && t.abs() >= CORNER);
        (radii, sharp.count())
    }

    /// Its outline, `margin` mm larger all around (smaller below 0), or why there is none. With
    /// `same`, each corner keeps its radius if it can; otherwise the outline is as far everywhere,
    /// which changes them by the margin.
    pub fn outline(&self, margin: f32, same: bool) -> Result<Outline, String> {
        if !self.line.closed || self.line.points.len() < 3 {
            return Err("it is an open line, with no inside".into());
        }
        let gone = || format!("nothing is left of it with a margin of {margin} mm");
        if let Some((center, diameter)) = self.circle() {
            let across = diameter + 2.0 * margin;
            if across < 0.1 {
                return Err(gone());
            }
            let mut shape = Shape::new(ShapeKind::Ellipse);
            shape.size = [across; 2];
            return Ok(Outline {
                shape,
                at: center,
                note: None,
            });
        }
        let mut note = None;
        if same && margin != 0.0 {
            if let Some(shape) = with_its_corners(&self.line.points, margin) {
                return Ok(Outline {
                    shape,
                    at: [0.0; 2],
                    note: None,
                });
            }
            note = Some(
                "It couldn't keep the radii of the template's corners with this margin: the outline \
                 is parallel instead"
                    .to_owned(),
            );
        }
        let mut rings = marks::offset(std::slice::from_ref(&self.line.points), margin);
        rings.retain(|ring| ring.len() > 2);
        if rings.is_empty() {
            return Err(gone());
        }
        let (radii, _) = self.corners();
        if let (None, Some(least)) = (&note, radii.first())
            && margin + least <= 0.0
        {
            note = Some(format!(
                "The template's corners of up to {:.2} mm are sharp here, the margin being larger: \
                 \"corners\": \"same\" keeps their radius",
                -margin
            ));
        }
        let mut shape = background::geometry(&rings);
        if rings.len() == 1 {
            shape.kind = ShapeKind::Polygon;
            shape.contours.clear();
        }
        Ok(Outline {
            shape,
            at: [0.0; 2],
            note,
        })
    }
}

/// An outline taken from the template.
#[derive(Debug)]
pub struct Outline {
    /// Without a look of its own.
    pub shape: Shape,
    /// Where the origin of its frame is on the page.
    pub at: P2,
    /// What the model is told of it, if anything.
    pub note: Option<String>,
}

/// Radii as near as this are the same, in mm.
const SAME_RADIUS_MM: f32 = 0.05;
/// How far a corner turns at least, and a rounded one at most, in radians: more is a round end.
const CORNER: f32 = std::f32::consts::PI / 6.0;
const ROUND_END: f32 = std::f32::consts::PI * 5.0 / 6.0;
/// Less than this isn't a turn, in radians.
const STRAIGHT: f32 = 0.002;
/// How different the short lines of one arc may be in length.
const UNEVEN: f32 = 1.6;

fn minus(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: P2, b: P2) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: P2, b: P2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(a: P2) -> f32 {
    a[0].hypot(a[1])
}

/// How much a closed line turns at each of its points, in radians, signed by the way.
fn turns(points: &[P2]) -> Vec<f32> {
    let n = points.len();
    (0..n)
        .map(|i| {
            let into = minus(points[i], points[(i + n - 1) % n]);
            let out = minus(points[(i + 1) % n], points[i]);
            cross(into, out).atan2(dot(into, out))
        })
        .collect()
}

/// The points of a closed line, each corner rounded by an arc (kept as short lines) made the point
/// where its sides meet, with its radius; 0 for the other points.
fn sharpened(line: &[P2]) -> Vec<(P2, f32)> {
    let mut points = line.to_vec();
    points.dedup_by(|a, b| length(minus(*a, *b)) < 1e-3);
    while points.len() > 1 && length(minus(points[0], points[points.len() - 1])) < 1e-3 {
        points.pop();
    }
    let n = points.len();
    if n < 3 {
        return points.into_iter().map(|p| (p, 0.0)).collect();
    }
    // From the end of the longest side, which is in no arc.
    let side = |i: usize| length(minus(points[(i + 1) % n], points[i % n]));
    let longest = (0..n).max_by(|&a, &b| side(a).total_cmp(&side(b)));
    let start = longest.map_or(0, |i| i + 1) % n;
    points.rotate_left(start);
    let turns = turns(&points);
    let side = |i: usize| length(minus(points[(i + 1) % n], points[i % n]));
    let in_arc = |i: usize| (STRAIGHT..CORNER).contains(&turns[i].abs());
    let even = |a: f32, b: f32| a.max(b) <= UNEVEN * a.min(b);

    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        // The points of an arc from here: they turn the same way, evenly apart.
        let mut last = i;
        while last + 1 < n
            && in_arc(last)
            && in_arc(last + 1)
            && turns[last + 1] * turns[i] > 0.0
            && (last == i || even(side(last), side(last - 1)))
        {
            last += 1;
        }
        let turned: f32 = turns[i..=last].iter().map(|t| t.abs()).sum();
        let corner = (last >= i + 2 && (CORNER..=ROUND_END).contains(&turned))
            .then(|| {
                // Where the sides before and after it meet, as far from both its ends.
                let (a, b) = (points[i], points[last]);
                let into = minus(a, points[(i + n - 1) % n]);
                let out = minus(points[(last + 1) % n], b);
                let k = cross(minus(b, a), out) / cross(into, out);
                let vertex = [a[0] + into[0] * k, a[1] + into[1] * k];
                let (before, after) = (length(minus(vertex, a)), length(minus(vertex, b)));
                let radius = (before + after) / 2.0 / (turned / 2.0).tan();
                (k > 0.0 && dot(minus(b, vertex), out) > 0.0 && even(before, after))
                    .then_some((vertex, radius))
            })
            .flatten();
        match corner {
            Some(corner) => {
                out.push(corner);
                i = last + 1;
            }
            None => {
                out.push((points[i], 0.0));
                i += 1;
            }
        }
    }
    out
}

/// The outline of a closed line, each side moved outward by `margin` (inward below 0) and each
/// corner with the radius it had; None when a side or a part would go.
fn with_its_corners(line: &[P2], margin: f32) -> Option<Shape> {
    let corners = sharpened(line);
    let n = corners.len();
    if n < 3 {
        return None;
    }
    let old = |i: usize| corners[i % n].0;
    let area = |at: &dyn Fn(usize) -> P2| (0..n).map(|i| cross(at(i), at(i + 1))).sum::<f32>();
    let way = area(&old).signum();
    // The unit vector out of the side after point `i`.
    let outward = |i: usize| {
        let d = minus(old(i + 1), old(i));
        let l = length(d).max(1e-6);
        [d[1] / l * way, -d[0] / l * way]
    };
    let mut points = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (outward(i + n - 1), outward(i));
        let k = 1.0 + dot(a, b);
        if k < 0.05 {
            return None;
        }
        let p = old(i);
        points.push([0, 1].map(|axis| p[axis] + margin * (a[axis] + b[axis]) / k));
    }
    let new = |i: usize| points[i % n];
    let turned_back =
        (0..n).any(|i| dot(minus(new(i + 1), new(i)), minus(old(i + 1), old(i))) <= 0.0);
    let crosses = |i: usize, j: usize| {
        let (a, b, c, d) = (new(i), new(i + 1), new(j), new(j + 1));
        let side = |p: P2, q: P2, r: P2| cross(minus(q, p), minus(r, p));
        // Two on one line but apart, as the tops on both sides of a notch, don't.
        let meet = |axis: usize| {
            a[axis].min(b[axis]) <= c[axis].max(d[axis])
                && c[axis].min(d[axis]) <= a[axis].max(b[axis])
        };
        meet(0)
            && meet(1)
            && side(a, b, c) * side(a, b, d) <= 0.0
            && side(c, d, a) * side(c, d, b) <= 0.0
    };
    let apart = |i: usize, j: usize| j > i + 1 && (j + 1) % n != i;
    if turned_back
        || area(&new) * way <= 0.0
        || (0..n).any(|i| (i..n).any(|j| apart(i, j) && crosses(i, j)))
    {
        return None;
    }
    let mut shape = Shape::new(ShapeKind::Polygon);
    shape.points = points;
    let radii = corners.iter().map(|c| c.1).enumerate();
    let radii: Vec<(usize, f32)> = radii.filter(|(_, r)| *r > 0.0).collect();
    shape.round_corners(&radii);
    Some(shape)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::template;

    /// The guided tour's template: a trim line, a lever's hole and eight buttons.
    fn vewlix() -> Template {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
        let entries = template::scan(&dir);
        let entry = entries.iter().find(|e| e.id == "vewlix-8-buttons");
        template::load(entry.unwrap()).unwrap()
    }

    #[test]
    fn a_hole_turned_off_leaves_the_others_their_keys() {
        let (mut doc, template) = (Document::default(), vewlix());
        let keys = |doc: &Document| -> Vec<String> {
            let shapes = placed(doc, &template, &BTreeMap::new());
            // Each is where the app shows it.
            let shown = render::placed_elements(doc, &template);
            let shown = shown.iter().flat_map(|e| &e.polylines);
            assert!(
                shapes
                    .iter()
                    .map(|s| &s.line.points)
                    .eq(shown.map(|l| &l.points))
            );
            shapes.into_iter().map(|s| s.key).collect()
        };
        let all: Vec<String> = (1..=10).map(|n| format!("t{n}")).collect();
        assert_eq!(keys(&doc), all);
        let buttons = template.elements.iter().find(|e| e.polylines.len() == 8);
        doc.holes_off.set(buttons.unwrap(), Some(0), false);
        let left: Vec<String> = all.into_iter().filter(|key| key != "t3").collect();
        assert_eq!(keys(&doc), left);
    }

    #[test]
    fn round_shapes_know_what_sizes_them() {
        let template = vewlix();
        let mut doc = Document::default();
        let across = |i: usize| {
            let shapes = placed(&Document::default(), &template, &BTreeMap::new());
            let (lo, hi) = shapes[i].bounds().unwrap();
            hi[0] - lo[0]
        };
        let links = |id: &str, field, formula: &str| {
            (id.to_owned(), Bindings::from([(field, formula.to_owned())]))
        };
        let id = |e: usize, i: usize| template.elements[e].ids[i].clone().unwrap();
        let (lever, button, panel) = (across(1), across(2), across(0));
        let links = BTreeMap::from([
            links(&id(0, 0), Field::Width, "panel"),
            links("lever-1", Field::Width, "lever"),
            // Not its size: another version's.
            links("action-buttons-1", Field::Width, "button + 5"),
            links("action-buttons-2", Field::Height, "button"),
        ]);
        let length = |name: &str, v: f32| variables::Variable {
            name: name.into(),
            value: variables::Value::Length(v),
            formula: None,
        };
        doc.template_variables = vec![
            length("panel", panel),
            length("lever", lever),
            length("button", button),
        ];
        let sizes = |doc: &Document| -> Vec<[Option<String>; 2]> {
            let shapes = placed(doc, &template, &links);
            shapes.into_iter().take(4).map(|s| s.size).collect()
        };
        let both = |name: &str| [Some(name.to_owned()), Some(name.to_owned())];
        let none = [None, None];
        let expected = [none.clone(), both("lever"), none.clone(), both("button")];
        assert_eq!(sizes(&doc), expected);
        // Hidden by a variable of the project, it can't be followed.
        doc.variables = vec![length("lever", lever)];
        assert_eq!(sizes(&doc)[1], none);
    }

    #[test]
    fn an_ellipse_follows_each_side_and_a_frame_neither() {
        let doc = Document {
            template_variables: vec![variables::Variable {
                name: "wide".into(),
                value: variables::Value::Length(40.0),
                formula: None,
            }],
            ..Document::default()
        };
        let links = Bindings::from([(Field::Width, "wide".to_owned())]);
        let of = |turn: f32, points: usize| {
            let point = |i: usize| {
                let (y, x) = (i as f32 * std::f32::consts::TAU / points as f32).sin_cos();
                let (x, y) = (20.0 * x, 10.0 * y);
                let (s, c) = turn.sin_cos();
                [x * c - y * s, x * s + y * c]
            };
            TemplateShape {
                key: "t1".into(),
                kind: ElementKind::Holes,
                element: String::new(),
                name: String::new(),
                line: Polyline {
                    points: (0..points).map(point).collect(),
                    closed: true,
                },
                point: None,
                size: [None, None],
            }
        };
        let wide = [Some("wide".to_owned()), None];
        assert_eq!(of(0.0, 64).size_links(&doc, &links), wide);
        assert_eq!(of(0.4, 64).size_links(&doc, &links), [None, None]);
        assert_eq!(of(0.0, 4).size_links(&doc, &links), [None, None]);
    }

    #[test]
    fn shapes_have_their_names_and_circles_are_found() {
        let shapes = placed(&Document::default(), &vewlix(), &BTreeMap::new());
        assert_eq!(shapes[0].kind, ElementKind::Outline);
        assert!(shapes[0].circle().is_none() && shapes[0].name.is_empty());
        assert_eq!(shapes[1].element, "Lever");
        let (id, at) = shapes[1].point.as_ref().unwrap();
        assert_eq!(id, "lever-1");
        let center = shapes[1].circle().unwrap().0;
        assert!((at[0] - center[0]).abs() < 0.05 && (at[1] - center[1]).abs() < 0.05);
        assert!((shapes[1].circle().unwrap().1 - 24.0).abs() < 0.1);
        assert_eq!(shapes[2].element, "Action buttons");
        assert!(!shapes[2].name.is_empty());
        assert!(shapes[1..].iter().all(|s| s.circle().is_some()));
    }

    #[test]
    fn a_margin_can_split_a_shape() {
        // Two squares joined by a bar 2 mm high.
        let points = vec![
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 9.0],
            [40.0, 9.0],
            [40.0, 0.0],
            [60.0, 0.0],
            [60.0, 20.0],
            [40.0, 20.0],
            [40.0, 11.0],
            [20.0, 11.0],
            [20.0, 20.0],
            [0.0, 20.0],
        ];
        let shape = TemplateShape {
            key: "t1".into(),
            kind: ElementKind::Holes,
            element: "Holes".into(),
            name: String::new(),
            line: Polyline {
                points,
                closed: true,
            },
            point: None,
            size: [None, None],
        };
        let split = shape.outline(-3.0, true).unwrap();
        assert!(split.note.is_some());
        let split = split.shape;
        assert_eq!((split.kind, split.contours.len()), (ShapeKind::Path, 2));
        let whole = shape.outline(0.0, true).unwrap().shape;
        assert_eq!(
            (whole.kind, whole.points),
            (ShapeKind::Polygon, shape.line.points.clone())
        );
        assert!(shape.outline(-50.0, true).is_err());
    }
}
