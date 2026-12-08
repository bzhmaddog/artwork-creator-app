//! Template geometry as editable shapes, for the template editor: a template's outlines
//! (from its SVG, see `template::svg`, or the DXF files of older templates) read as
//! circles, rectangles (rounded or not) and paths whose arcs stay curves, and shape
//! layers turned back into circles and outlines of lines, arcs and Beziers, which
//! `template::svg` writes.
//!
//! Items are in mm, y up, as DXF has them. The editor's page is in mm, y down.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::path::Path;

use dxf::entities::{EntityType, Spline};

use crate::document::shape::{self, Shape, ShapeKind};
use crate::document::{Layer, P2};
use crate::i18n::tr;

/// A point in DXF mm, y up.
pub type V = [f64; 2];

/// Ends closer than this (mm) are the same point.
const TOLERANCE: f64 = 0.01;

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k]
}
fn len(a: V) -> f64 {
    a[0].hypot(a[1])
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: V, b: V) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn near(a: V, b: V, tol: f64) -> bool {
    len(sub(a, b)) <= tol
}
fn polar(c: V, r: f64, a: f64) -> V {
    [c[0] + r * a.cos(), c[1] + r * a.sin()]
}

/// A piece of an outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(V, V),
    /// Around `c`, from angle `a0` (radians), turning `sweep` (counter-clockwise when
    /// positive).
    Arc {
        c: V,
        r: f64,
        a0: f64,
        sweep: f64,
    },
    Cubic([V; 4]),
}

impl Seg {
    pub fn start(&self) -> V {
        match *self {
            Seg::Line(a, _) => a,
            Seg::Arc { c, r, a0, .. } => polar(c, r, a0),
            Seg::Cubic(p) => p[0],
        }
    }

    pub fn end(&self) -> V {
        match *self {
            Seg::Line(_, b) => b,
            Seg::Arc { c, r, a0, sweep } => polar(c, r, a0 + sweep),
            Seg::Cubic(p) => p[3],
        }
    }

    fn reversed(&self) -> Seg {
        match *self {
            Seg::Line(a, b) => Seg::Line(b, a),
            Seg::Arc { c, r, a0, sweep } => Seg::Arc {
                c,
                r,
                a0: a0 + sweep,
                sweep: -sweep,
            },
            Seg::Cubic([a, b, c, d]) => Seg::Cubic([d, c, b, a]),
        }
    }

    /// The arc from `a` to `b` of a polyline vertex's bulge (the tangent of a quarter of
    /// its angle, counter-clockwise when positive), or the line when it has none.
    pub fn bulged(a: V, b: V, bulge: f64) -> Seg {
        let chord = len(sub(b, a));
        if bulge.abs() < 1e-9 || chord < 1e-12 {
            return Seg::Line(a, b);
        }
        let sweep = 4.0 * bulge.atan();
        let r = chord / (2.0 * (sweep / 2.0).sin()).abs();
        // The center is on the chord's left for a counter-clockwise arc under a half turn.
        let mid = mul(add(a, b), 0.5);
        let d = mul(sub(b, a), 1.0 / chord);
        let off = (chord / 2.0) / (sweep / 2.0).tan();
        let c = add(mid, mul([-d[1], d[0]], off));
        let a0 = (a[1] - c[1]).atan2(a[0] - c[0]);
        Seg::Arc { c, r, a0, sweep }
    }

    /// The same curve as cubic Beziers: one for a line or a cubic, one per quarter turn
    /// of an arc.
    pub fn cubics(&self) -> Vec<[V; 4]> {
        match *self {
            Seg::Line(a, b) => vec![[a, a, b, b]],
            Seg::Cubic(p) => vec![p],
            Seg::Arc { c, r, a0, sweep } => {
                let n = (sweep.abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0) as usize;
                let d = sweep / n as f64;
                let k = 4.0 / 3.0 * (d / 4.0).tan() * r;
                (0..n)
                    .map(|i| {
                        let (s, e) = (a0 + d * i as f64, a0 + d * (i + 1) as f64);
                        let (p0, p3) = (polar(c, r, s), polar(c, r, e));
                        [
                            p0,
                            add(p0, mul([-s.sin(), s.cos()], k)),
                            sub(p3, mul([-e.sin(), e.cos()], k)),
                            p3,
                        ]
                    })
                    .collect()
            }
        }
    }

    /// Points along it, for its bounds.
    fn samples(&self) -> Vec<V> {
        match *self {
            Seg::Line(a, b) => vec![a, b],
            Seg::Arc { c, r, a0, sweep } => (0..=16)
                .map(|i| polar(c, r, a0 + sweep * i as f64 / 16.0))
                .collect(),
            Seg::Cubic(p) => p.to_vec(),
        }
    }
}

/// What a template's file holds, as the editor makes shapes of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Circle {
        c: V,
        r: f64,
    },
    /// Pieces joined end to end, in order.
    Outline {
        segs: Vec<Seg>,
        closed: bool,
    },
    Point(V),
}

impl Item {
    fn samples(&self) -> Vec<V> {
        match self {
            Item::Circle { c, r } => vec![sub(*c, [*r, *r]), add(*c, [*r, *r])],
            Item::Outline { segs, .. } => segs.iter().flat_map(Seg::samples).collect(),
            Item::Point(p) => vec![*p],
        }
    }
}

/// The smallest and largest corners of `points`.
fn bounds(points: &[V]) -> Option<(V, V)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1])],
            [hi[0].max(p[0]), hi[1].max(p[1])],
        )
    }))
}

/// Points along a B-spline of `degree` (de Boor's algorithm), 16 per span; rational
/// weights are left out.
pub fn spline_points(degree: usize, knots: &[f64], ctrl: &[V]) -> Vec<V> {
    let n = ctrl.len();
    if n == 0 || knots.len() < n + degree + 1 || degree == 0 {
        return ctrl.to_vec();
    }
    let (lo, hi) = (knots[degree], knots[n]);
    if hi <= lo {
        return ctrl.to_vec();
    }
    let at = |t: f64| -> V {
        // The span holding t.
        let mut k = degree;
        while k < n - 1 && knots[k + 1] <= t {
            k += 1;
        }
        let mut d: Vec<V> = (0..=degree).map(|j| ctrl[j + k - degree]).collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let i = j + k - degree;
                let den = knots[i + degree + 1 - r] - knots[i];
                let a = if den.abs() < 1e-12 {
                    0.0
                } else {
                    (t - knots[i]) / den
                };
                d[j] = add(mul(d[j - 1], 1.0 - a), mul(d[j], a));
            }
        }
        d[degree]
    };
    let steps = 16 * (n - degree);
    (0..=steps)
        .map(|i| at(lo + (hi - lo) * i as f64 / steps as f64))
        .collect()
}

/// The control points of a spline that is one cubic Bezier (degree 3, four control
/// points, knots 0 0 0 0 1 1 1 1 or the like), as written for a curve.
fn spline_cubic(s: &Spline) -> Option<[V; 4]> {
    let k = &s.knot_values;
    (s.degree_of_curve == 3
        && s.control_points.len() == 4
        && k.len() == 8
        && k[..4].iter().all(|&v| v == k[0])
        && k[4..].iter().all(|&v| v == k[7])
        && k[7] > k[0])
        .then(|| {
            let p = |i: usize| [s.control_points[i].x, s.control_points[i].y];
            [p(0), p(1), p(2), p(3)]
        })
}

/// A 2D affine map: `[x, y]` goes to `[m[0][0] x + m[0][1] y + m[0][2],
/// m[1][0] x + m[1][1] y + m[1][2]]`.
pub(crate) type Affine = [[f64; 3]; 2];

const IDENTITY: Affine = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
/// x the other way: an entity's own plane seen from its back (its extrusion along -Z).
const MIRROR_X: Affine = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
/// Blocks inside blocks are read this deep, no further: a block may insert itself.
const MAX_BLOCK_DEPTH: u8 = 16;
/// Most entities read from one file, blocks expanded: a panel's drawing is a few hundred.
const MAX_ENTITIES: usize = 200_000;

fn apply(m: &Affine, p: V) -> V {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2],
    ]
}

/// `a` after `b`.
fn compose(a: &Affine, b: &Affine) -> Affine {
    let mut out = [[0.0; 3]; 2];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = a[i][0] * b[0][j] + a[i][1] * b[1][j] + if j == 2 { a[i][2] } else { 0.0 };
        }
    }
    out
}

/// When `m` keeps shapes (turns, moves, scales evenly, maybe mirrors): its scale, and
/// whether it mirrors.
fn similarity(m: &Affine) -> Option<(f64, bool)> {
    let (a, b) = ([m[0][0], m[1][0]], [m[0][1], m[1][1]]);
    let (la, lb) = (len(a), len(b));
    // Within a millionth: a reference's transform is kept in f32.
    let fits = la > 0.0 && (la - lb).abs() <= 1e-6 * la && dot(a, b).abs() <= 1e-6 * la * lb;
    fits.then(|| (la, cross(a, b) < 0.0))
}

/// The pieces of an ellipse around `c`, its major axis `major` (from the center), its
/// minor axis `ratio` times as long, counter-clockwise from parameter `t0` to `t1`
/// (radians): one cubic Bezier per quarter turn at most.
fn ellipse_segs(c: V, major: V, ratio: f64, t0: f64, t1: f64) -> Vec<Seg> {
    let minor = mul([-major[1], major[0]], ratio);
    let m: Affine = [[major[0], minor[0], c[0]], [major[1], minor[1], c[1]]];
    let unit = Seg::Arc {
        c: [0.0, 0.0],
        r: 1.0,
        a0: t0,
        sweep: t1 - t0,
    };
    unit.cubics()
        .into_iter()
        .map(|p| Seg::Cubic(p.map(|q| apply(&m, q))))
        .collect()
}

/// `s` moved by `m`: an arc stays an arc when `m` keeps shapes, else is drawn in
/// Beziers.
fn seg_through(s: &Seg, m: &Affine) -> Vec<Seg> {
    match *s {
        Seg::Line(a, b) => vec![Seg::Line(apply(m, a), apply(m, b))],
        Seg::Cubic(p) => vec![Seg::Cubic(p.map(|q| apply(m, q)))],
        Seg::Arc { c, r, a0, sweep } => match similarity(m) {
            Some((k, mirrored)) => {
                let d = [a0.cos(), a0.sin()];
                let d = [
                    m[0][0] * d[0] + m[0][1] * d[1],
                    m[1][0] * d[0] + m[1][1] * d[1],
                ];
                vec![Seg::Arc {
                    c: apply(m, c),
                    r: r * k,
                    a0: d[1].atan2(d[0]),
                    sweep: if mirrored { -sweep } else { sweep },
                }]
            }
            None => s
                .cubics()
                .into_iter()
                .map(|p| Seg::Cubic(p.map(|q| apply(m, q))))
                .collect(),
        },
    }
}

/// `item` moved by `m`: a circle stays a circle when `m` keeps shapes, else is a
/// closed outline (an ellipse).
pub(crate) fn item_through(item: Item, m: &Affine) -> Item {
    match item {
        Item::Point(p) => Item::Point(apply(m, p)),
        Item::Circle { c, r } => match similarity(m) {
            Some((k, _)) => Item::Circle {
                c: apply(m, c),
                r: r * k,
            },
            None => Item::Outline {
                segs: seg_through(
                    &Seg::Arc {
                        c,
                        r,
                        a0: 0.0,
                        sweep: TAU,
                    },
                    m,
                ),
                closed: true,
            },
        },
        Item::Outline { segs, closed } => Item::Outline {
            segs: segs.iter().flat_map(|s| seg_through(s, m)).collect(),
            closed,
        },
    }
}

/// Whether `e` lies in its own plane (an arc, a circle, a 2D polyline, an insert) seen
/// from its back: its extrusion along -Z, its x running the world's other way.
fn seen_from_back(e: &EntityType) -> bool {
    match e {
        EntityType::Circle(c) => c.normal.z < 0.0,
        EntityType::Arc(a) => a.normal.z < 0.0,
        EntityType::LwPolyline(p) => p.extrusion_direction.z < 0.0,
        // A 3D polyline's vertices are the world's already.
        EntityType::Polyline(p) => p.normal.z < 0.0 && p.flags & 8 == 0,
        EntityType::Insert(i) => i.extrusion_direction.z < 0.0,
        _ => false,
    }
}

/// What a DXF's entities draw, blocks expanded: closed items, and open pieces to join.
struct DxfReader<'a> {
    blocks: std::collections::HashMap<String, &'a dxf::Block>,
    items: Vec<Item>,
    pieces: Vec<Vec<Seg>>,
    /// Entities read so far, against [MAX_ENTITIES].
    count: usize,
}

impl<'a> DxfReader<'a> {
    fn item(&mut self, item: Item, m: &Affine) {
        self.items.push(item_through(item, m));
    }

    fn piece(&mut self, segs: Vec<Seg>, m: &Affine) {
        self.pieces
            .push(segs.iter().flat_map(|s| seg_through(s, m)).collect());
    }

    /// Reads `entities`, moved by `m`, `depth` blocks deep.
    fn read(
        &mut self,
        entities: impl Iterator<Item = &'a dxf::entities::Entity>,
        m: &Affine,
        depth: u8,
    ) {
        let poly = |verts: &[(V, f64)], closed: bool| -> Vec<Seg> {
            let mut segs: Vec<Seg> = verts
                .windows(2)
                .map(|w| Seg::bulged(w[0].0, w[1].0, w[0].1))
                .collect();
            if closed
                && let (Some(first), Some(last)) = (verts.first(), verts.last())
                && verts.len() > 1
                && !near(first.0, last.0, 1e-9)
            {
                segs.push(Seg::bulged(last.0, first.0, last.1));
            }
            segs
        };
        for entity in entities {
            if self.count >= MAX_ENTITIES {
                return;
            }
            self.count += 1;
            // Drawn on its plane's back (as a CAD program mirroring a part writes it):
            // its coordinates there run with x the other way.
            let back;
            let m = if seen_from_back(&entity.specific) {
                back = compose(m, &MIRROR_X);
                &back
            } else {
                m
            };
            match &entity.specific {
                EntityType::ModelPoint(p) => {
                    self.item(Item::Point([p.location.x, p.location.y]), m)
                }
                EntityType::Circle(c) => self.item(
                    Item::Circle {
                        c: [c.center.x, c.center.y],
                        r: c.radius,
                    },
                    m,
                ),
                EntityType::Line(l) => {
                    self.piece(vec![Seg::Line([l.p1.x, l.p1.y], [l.p2.x, l.p2.y])], m)
                }
                EntityType::Arc(a) => {
                    let (s, mut e) = (a.start_angle.to_radians(), a.end_angle.to_radians());
                    if e <= s {
                        e += TAU;
                    }
                    self.piece(
                        vec![Seg::Arc {
                            c: [a.center.x, a.center.y],
                            r: a.radius,
                            a0: s,
                            sweep: e - s,
                        }],
                        m,
                    );
                }
                EntityType::Ellipse(e) => {
                    let (t0, mut t1) = (e.start_parameter, e.end_parameter);
                    if t1 <= t0 {
                        t1 += TAU;
                    }
                    let (c, major) = ([e.center.x, e.center.y], [e.major_axis.x, e.major_axis.y]);
                    let full = (t1 - t0 - TAU).abs() < 1e-9;
                    if full && (e.minor_axis_ratio - 1.0).abs() < 1e-9 {
                        self.item(Item::Circle { c, r: len(major) }, m);
                    } else {
                        // Its center and axes are the world's, but it turns clockwise
                        // seen from its normal's back: its minor axis the other side.
                        let ratio = if e.normal.z < 0.0 {
                            -e.minor_axis_ratio
                        } else {
                            e.minor_axis_ratio
                        };
                        let segs = ellipse_segs(c, major, ratio, t0, t1);
                        if full {
                            self.item(Item::Outline { segs, closed: true }, m);
                        } else {
                            self.piece(segs, m);
                        }
                    }
                }
                EntityType::LwPolyline(pl) => {
                    let verts: Vec<_> = pl.vertices.iter().map(|v| ([v.x, v.y], v.bulge)).collect();
                    let segs = poly(&verts, pl.is_closed());
                    if pl.is_closed() {
                        self.item(Item::Outline { segs, closed: true }, m);
                    } else {
                        self.piece(segs, m);
                    }
                }
                EntityType::Polyline(pl) => {
                    if pl.flags & (16 | 64) != 0 {
                        continue;
                    }
                    let verts: Vec<_> = pl
                        .vertices()
                        .map(|v| ([v.location.x, v.location.y], v.bulge))
                        .collect();
                    let segs = poly(&verts, pl.is_closed());
                    if pl.is_closed() {
                        self.item(Item::Outline { segs, closed: true }, m);
                    } else {
                        self.piece(segs, m);
                    }
                }
                EntityType::Spline(s) => match spline_cubic(s) {
                    Some(c) => self.piece(vec![Seg::Cubic(c)], m),
                    None => {
                        let ctrl: Vec<V> = s.control_points.iter().map(|p| [p.x, p.y]).collect();
                        let pts =
                            spline_points(s.degree_of_curve.max(1) as usize, &s.knot_values, &ctrl);
                        let segs: Vec<Seg> =
                            pts.windows(2).map(|w| Seg::Line(w[0], w[1])).collect();
                        if s.is_closed() {
                            self.item(Item::Outline { segs, closed: true }, m);
                        } else {
                            self.piece(segs, m);
                        }
                    }
                },
                EntityType::Insert(ins) => {
                    let name = ins.name.to_uppercase();
                    let Some(block) = self.blocks.get(name.as_str()).copied() else {
                        continue;
                    };
                    if depth >= MAX_BLOCK_DEPTH {
                        continue;
                    }
                    let (s, c) = ins.rotation.to_radians().sin_cos();
                    let (sx, sy) = (ins.x_scale_factor, ins.y_scale_factor);
                    let b = [block.base_point.x, block.base_point.y];
                    for col in 0..ins.column_count.max(1) {
                        for row in 0..ins.row_count.max(1) {
                            // Each copy counts, so that copies of an empty block stop too.
                            if self.count >= MAX_ENTITIES {
                                return;
                            }
                            self.count += 1;
                            // Columns and rows run along the insert's turned axes.
                            let off = [
                                col as f64 * ins.column_spacing,
                                row as f64 * ins.row_spacing,
                            ];
                            let at = [
                                ins.location.x + c * off[0] - s * off[1],
                                ins.location.y + s * off[0] + c * off[1],
                            ];
                            let local: Affine = [
                                [c * sx, -s * sy, at[0] - (c * sx * b[0] - s * sy * b[1])],
                                [s * sx, c * sy, at[1] - (s * sx * b[0] + c * sy * b[1])],
                            ];
                            self.read(block.entities.iter(), &compose(m, &local), depth + 1);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// What a DXF file draws in model space, blocks expanded (as each INSERT places them), in
/// mm (`units` is mm per drawing unit when `template.json` sets it), its open pieces
/// joined into outlines where their ends meet.
pub fn read(path: &Path, units: Option<f64>) -> Result<Vec<Item>, String> {
    let drawing = load(path)?;
    let k = units.unwrap_or_else(|| crate::template::mm_per_unit(&drawing));
    Ok(items_of(&drawing, k))
}

/// As [read], with what [dxf_frame] needs to know of the file's units, the file loaded
/// once.
pub fn read_units(path: &Path, units: Option<f64>) -> Result<(Vec<Item>, DxfUnits), String> {
    let drawing = load(path)?;
    let header = crate::template::mm_per_unit(&drawing);
    let k = units.unwrap_or(header);
    let items = items_of(&drawing, k);
    let doubt = says_inches(&drawing).and_then(|says| {
        let inches;
        let at = if k == 25.4 {
            &items
        } else {
            inches = items_of(&drawing, 25.4);
            &inches
        };
        doubt_of(says, at)
    });
    let file = DxfUnits {
        header,
        unitless: drawing.header.default_drawing_units == dxf::enums::Units::Unitless,
        read_at: k,
        doubt,
    };
    Ok((items, file))
}

fn load(path: &Path) -> Result<dxf::Drawing, String> {
    dxf::Drawing::load_file(path).map_err(|e| tr!("CANNOT_READ_FILE", path = path.display(), e = e))
}

/// What `drawing` draws (see [read]), at `k` mm per drawing unit.
fn items_of(drawing: &dxf::Drawing, k: f64) -> Vec<Item> {
    let mut reader = DxfReader {
        // Block names are read in any case, as CAD programs do.
        blocks: drawing
            .blocks()
            .map(|b| (b.name.to_uppercase(), b))
            .collect(),
        items: Vec::new(),
        pieces: Vec::new(),
        count: 0,
    };
    reader.read(
        drawing.entities().filter(|e| !e.common.is_in_paper_space),
        &IDENTITY,
        0,
    );
    let DxfReader {
        mut items,
        mut pieces,
        ..
    } = reader;
    pieces.retain(|p| !p.is_empty());
    items.extend(join(pieces));
    // To mm.
    let scale = |p: &mut V| *p = mul(*p, k);
    for item in &mut items {
        match item {
            Item::Point(p) => scale(p),
            Item::Circle { c, r } => {
                scale(c);
                *r *= k;
            }
            Item::Outline { segs, .. } => {
                for s in segs {
                    match s {
                        Seg::Line(a, b) => {
                            scale(a);
                            scale(b);
                        }
                        Seg::Arc { c, r, .. } => {
                            scale(c);
                            *r *= k;
                        }
                        Seg::Cubic(p) => p.iter_mut().for_each(scale),
                    }
                }
            }
        }
    }
    items
}

/// Joins pieces whose ends meet into outlines, closed when they come back to their
/// start.
pub fn join(mut open: Vec<Vec<Seg>>) -> Vec<Item> {
    let tol = TOLERANCE;
    let mut out = Vec::new();
    while let Some(mut path) = open.pop() {
        loop {
            let (start, end) = (path[0].start(), path[path.len() - 1].end());
            if near(start, end, tol) && (path.len() > 1 || !matches!(path[0], Seg::Line(..))) {
                out.push(Item::Outline {
                    segs: path,
                    closed: true,
                });
                break;
            }
            let found = open.iter().position(|q| {
                let (qs, qe) = (q[0].start(), q[q.len() - 1].end());
                near(end, qs, tol)
                    || near(end, qe, tol)
                    || near(start, qs, tol)
                    || near(start, qe, tol)
            });
            let Some(i) = found else {
                out.push(Item::Outline {
                    segs: path,
                    closed: false,
                });
                break;
            };
            let q = open.swap_remove(i);
            let rev = |q: Vec<Seg>| -> Vec<Seg> { q.iter().rev().map(Seg::reversed).collect() };
            let (qs, qe) = (q[0].start(), q[q.len() - 1].end());
            if near(end, qs, tol) {
                path.extend(q);
            } else if near(end, qe, tol) {
                path.extend(rev(q));
            } else if near(start, qe, tol) {
                let mut q = q;
                q.extend(path);
                path = q;
            } else {
                let mut q = rev(q);
                q.extend(path);
                path = q;
            }
        }
    }
    out
}

/// Open pieces smaller than this across (mm) that touch nothing else are stray marks
/// (as an exporter leaves at the origin, one per layer): out of a drawing's frame.
const STRAY_MM: f64 = 2.5;
/// A drawing's frame is grown on each side by this much of its larger side.
const FRAME_MARGIN: f64 = 0.001;
/// A unitless DXF wider or taller than this in inches (mm) is guessed to be in mm.
const LARGEST_IN_INCHES_MM: f64 = 1000.0;

/// The frame of a DXF, its `items` and `file` its units (both from [read_units]): their
/// bounds, leaving out
/// stray marks (open pieces and points touching no other item), grown on each side by
/// [FRAME_MARGIN] of its larger side. None when nothing is left. Stray marks are those
/// under [STRAY_MM] at the file's own units (its header's, or for a file whose units are
/// in doubt the guess of [units_doubt]), whatever units it is read at: the frame then
/// lies the same in any units, so a reference shown at the units answered and the import
/// reading it agree.
pub fn dxf_frame(items: &[Item], file: &DxfUnits) -> Option<(V, V)> {
    let own = file.doubt.map_or(file.header, |d| d.guess);
    frame_with(items, file.read_at / own)
}

/// [dxf_frame], its items `k` times as large as at the units stray marks are
/// measured in: marks under [STRAY_MM] across, touching within [TOLERANCE], at those.
fn frame_with(items: &[Item], k: f64) -> Option<(V, V)> {
    let (stray, tol) = (STRAY_MM * k, TOLERANCE * k);
    // Points too: a mark of no size.
    let small = |i: &Item| {
        matches!(i, Item::Outline { closed: false, .. } | Item::Point(_))
            && items_bounds(std::slice::from_ref(i))
                .is_some_and(|(lo, hi)| (hi[0] - lo[0]).max(hi[1] - lo[1]) < stray)
    };
    let (marks, kept): (Vec<&Item>, Vec<&Item>) = items.iter().partition(|i| small(i));
    let boxes: Vec<(V, V)> = kept
        .iter()
        .filter_map(|i| items_bounds(std::iter::once(*i)))
        .collect();
    let touches = |(lo, hi): (V, V)| {
        boxes.iter().any(|(l, h)| {
            lo[0] <= h[0] + tol && l[0] <= hi[0] + tol && lo[1] <= h[1] + tol && l[1] <= hi[1] + tol
        })
    };
    let marks = marks
        .into_iter()
        .filter(|i| items_bounds(std::iter::once(*i)).is_some_and(touches));
    let (lo, hi) = items_bounds(kept.into_iter().chain(marks))?;
    let pad = FRAME_MARGIN * (hi[0] - lo[0]).max(hi[1] - lo[1]);
    Some(([lo[0] - pad, lo[1] - pad], [hi[0] + pad, hi[1] + pad]))
}

/// A DXF whose units are to be asked about: see [units_doubt].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitsDoubt {
    /// The mm per unit guessed: inches (25.4), or millimeters (1).
    pub guess: f64,
    /// Whether its header says inches (else it says no units).
    pub says_inches: bool,
    /// Its size in mm read in inches.
    pub size: V,
}

/// What a DXF says of its units, and whether they are in doubt: see [read_units].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DxfUnits {
    /// The mm per drawing unit its header says (inches when it says none).
    pub header: f64,
    /// Whether its header says no units.
    pub unitless: bool,
    /// The mm per drawing unit its items were read at.
    pub read_at: f64,
    /// Its units' doubt, when they are in doubt (see [units_doubt]).
    pub doubt: Option<UnitsDoubt>,
}

/// Whether the units of the DXF at `path` are in doubt, and the guess. One that doesn't
/// say them is guessed in inches, unless in inches it would be wider or taller than
/// [LARGEST_IN_INCHES_MM] (then in millimeters). One that says inches but would be that
/// large in them was drawn in millimeters in a drawing set to inches (as a DWG made from
/// an imperial template often is): millimeters guessed. None when its units aren't in
/// doubt, or it can't be read.
pub fn units_doubt(path: &Path) -> Option<UnitsDoubt> {
    let drawing = load(path).ok()?;
    let says = says_inches(&drawing)?;
    doubt_of(says, &items_of(&drawing, 25.4))
}

/// Whether `drawing`'s header says inches (true) or no units (false); None for any other
/// units, never in doubt.
fn says_inches(drawing: &dxf::Drawing) -> Option<bool> {
    match drawing.header.default_drawing_units {
        dxf::enums::Units::Unitless => Some(false),
        dxf::enums::Units::Inches => Some(true),
        _ => None,
    }
}

/// [units_doubt] for a DXF whose header says inches or not (`says_inches`), its items
/// `inches` read in inches.
fn doubt_of(says_inches: bool, inches: &[Item]) -> Option<UnitsDoubt> {
    // Inches only when the frame shown in inches (its stray marks under 2.5 mm, as
    // `dxf_frame` finds them then) is no larger: in millimeters, fewer marks are stray
    // and the frame is smaller still.
    let (lo, hi) = frame_with(inches, 1.0).unwrap_or_default();
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let large = size[0].max(size[1]) > LARGEST_IN_INCHES_MM;
    match (says_inches, large) {
        (false, _) => Some(UnitsDoubt {
            guess: if large { 1.0 } else { 25.4 },
            says_inches: false,
            size,
        }),
        (true, true) => Some(UnitsDoubt {
            guess: 1.0,
            says_inches: true,
            size,
        }),
        (true, false) => None,
    }
}

/// A shape as the editor makes it: what it is, and where, on the page (mm, y down).
#[derive(Clone, Debug, PartialEq)]
pub enum Made {
    /// A circle's center and diameter.
    Circle { center: P2, diameter: f32 },
    /// A rectangle's center, size, clockwise rotation (degrees) and corner radius.
    Rect {
        center: P2,
        size: P2,
        rotation: f32,
        radius: f32,
    },
    /// An outline: its shape (points in its frame) and where its frame's origin is.
    Path { shape: Box<Shape>, at: P2 },
}

/// How DXF mm (y up) are placed on the editor's page (y down): `[x, y]` goes to
/// `[x + dx, dy - y]`.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub dx: f64,
    pub dy: f64,
}

impl Frame {
    pub fn page(&self, p: V) -> P2 {
        [(p[0] + self.dx) as f32, (self.dy - p[1]) as f32]
    }

    /// The frame putting the top-left of `bounds` at `margin` mm from the page's corner.
    pub fn for_bounds(bounds: (V, V), margin: f64) -> Self {
        let (lo, hi) = bounds;
        Self {
            dx: margin - lo[0],
            dy: margin + hi[1],
        }
    }
}

/// The bounds of all the items, in DXF mm; points count only without anything else.
pub fn items_bounds<'a>(items: impl IntoIterator<Item = &'a Item>) -> Option<(V, V)> {
    let items: Vec<&Item> = items.into_iter().collect();
    let lines: Vec<V> = items
        .iter()
        .filter(|i| !matches!(i, Item::Point(_)))
        .flat_map(|i| i.samples())
        .collect();
    bounds(&lines).or_else(|| bounds(&items.iter().flat_map(|i| i.samples()).collect::<Vec<_>>()))
}

/// What the editor makes of an item: a circle, a rectangle or a path. Points are left
/// out.
pub fn make(item: &Item, frame: Frame) -> Option<Made> {
    match item {
        Item::Point(_) => None,
        Item::Circle { c, r } => Some(Made::Circle {
            center: frame.page(*c),
            diameter: (2.0 * r) as f32,
        }),
        Item::Outline { segs, closed } => {
            if *closed && let Some((c, r)) = circle(segs) {
                return Some(Made::Circle {
                    center: frame.page(c),
                    diameter: (2.0 * r) as f32,
                });
            }
            if *closed && let Some(rect) = rectangle(segs, frame) {
                return Some(rect);
            }
            Some(path(segs, *closed, frame))
        }
    }
}

/// The circle a closed outline draws, if it is one: arcs of one center and radius
/// going once around (as CAD often draws a circle in two halves).
fn circle(segs: &[Seg]) -> Option<(V, f64)> {
    let Seg::Arc { c, r, .. } = segs.first()? else {
        return polygon_circle(segs);
    };
    let mut turn = 0.0;
    for s in segs {
        let Seg::Arc {
            c: c2,
            r: r2,
            sweep,
            ..
        } = s
        else {
            return None;
        };
        if !near(*c, *c2, 1e-3) || (r - r2).abs() > 1e-3 {
            return None;
        }
        turn += sweep;
    }
    ((turn.abs() - TAU).abs() < 1e-3).then_some((*c, *r))
}

/// The circle a closed outline of many short lines stands for, if all its corners are
/// as far from their middle (as some CAD exports write circles: 60 sides for the
/// Cosmox T16's buttons).
fn polygon_circle(segs: &[Seg]) -> Option<(V, f64)> {
    if segs.len() < 12 || !segs.iter().all(|s| matches!(s, Seg::Line(..))) {
        return None;
    }
    let pts: Vec<V> = segs.iter().map(Seg::start).collect();
    let c = mul(
        pts.iter().fold([0.0, 0.0], |a, p| add(a, *p)),
        1.0 / pts.len() as f64,
    );
    let radii: Vec<f64> = pts.iter().map(|p| len(sub(*p, c))).collect();
    let r = radii.iter().sum::<f64>() / radii.len() as f64;
    // Within 1% of the radius (and no more than 0.05 mm).
    let tol = (r * 0.01).min(0.05);
    (r > 0.0 && radii.iter().all(|x| (x - r).abs() <= tol)).then_some((c, r))
}

/// The rectangle a closed outline draws, if it is one: four sides at right angles, or
/// four sides joined by quarter-circle corners of one radius.
fn rectangle(segs: &[Seg], frame: Frame) -> Option<Made> {
    let lines_at: Vec<usize> = (0..segs.len())
        .filter(|&i| matches!(segs[i], Seg::Line(..)))
        .collect();
    let (sides, radius, centers): (Vec<Seg>, f64, Vec<V>) = match segs.len() {
        4 if lines_at.len() == 4 => (segs.to_vec(), 0.0, segs.iter().map(Seg::start).collect()),
        8 if lines_at.len() == 4 => {
            // Lines and arcs taking turns, from a line.
            let first = lines_at[0];
            let ring: Vec<Seg> = (0..8).map(|i| segs[(first + i) % 8]).collect();
            let mut r0 = None;
            let mut centers = Vec::new();
            for (i, s) in ring.iter().enumerate() {
                match (i % 2, s) {
                    (0, Seg::Line(..)) => {}
                    (1, Seg::Arc { c, r, sweep, .. }) => {
                        if (sweep.abs() - FRAC_PI_2).abs() > 1e-3 {
                            return None;
                        }
                        let r0 = *r0.get_or_insert(*r);
                        if (r - r0).abs() > 1e-3 {
                            return None;
                        }
                        centers.push(*c);
                    }
                    _ => return None,
                }
            }
            let sides = ring.iter().step_by(2).copied().collect();
            (sides, r0?, centers)
        }
        _ => return None,
    };
    let dirs: Vec<V> = sides.iter().map(|s| sub(s.end(), s.start())).collect();
    let lens: Vec<f64> = dirs.iter().map(|d| len(*d)).collect();
    let tol = 1e-3 * lens.iter().cloned().fold(1.0, f64::max);
    for i in 0..4 {
        let (a, b) = (dirs[i], dirs[(i + 1) % 4]);
        if lens[i] < 1e-9 && radius == 0.0 {
            return None;
        }
        if dot(a, b).abs() > tol * (lens[i] + lens[(i + 1) % 4]) {
            return None;
        }
    }
    if (lens[0] - lens[2]).abs() > tol || (lens[1] - lens[3]).abs() > tol {
        return None;
    }
    let center = mul(
        centers.iter().fold([0.0, 0.0], |acc, p| add(acc, *p)),
        1.0 / centers.len() as f64,
    );
    let angle = dirs[0][1].atan2(dirs[0][0]);
    Some(Made::Rect {
        center: frame.page(center),
        size: [
            (lens[0] + 2.0 * radius) as f32,
            (lens[1] + 2.0 * radius) as f32,
        ],
        // Counter-clockwise, y up, is clockwise on the page, y down, the other way.
        rotation: normalize_degrees(-angle.to_degrees()) as f32,
        radius: radius as f32,
    })
}

fn normalize_degrees(mut d: f64) -> f64 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    // -0 shows as -0.0.
    if d.abs() < 1e-9 { 0.0 } else { d }
}

/// A polygon (closed) or polyline (open) through the outline's points, its curves
/// as Bezier handles; the frame's origin in the middle of its bounds.
fn path(segs: &[Seg], closed: bool, frame: Frame) -> Made {
    let cubics: Vec<[P2; 4]> = segs
        .iter()
        .flat_map(Seg::cubics)
        .map(|c| c.map(|p| frame.page(p)))
        .collect();
    let all: Vec<V> = cubics
        .iter()
        .flatten()
        .map(|p| [p[0] as f64, p[1] as f64])
        .collect();
    let (lo, hi) = bounds(&all).unwrap_or(([0.0; 2], [0.0; 2]));
    let at = [
        ((lo[0] + hi[0]) / 2.0) as f32,
        ((lo[1] + hi[1]) / 2.0) as f32,
    ];
    let rel = |p: P2| [p[0] - at[0], p[1] - at[1]];
    let mut points: Vec<P2> = cubics.iter().map(|c| rel(c[0])).collect();
    let n = cubics.len();
    let mut handles = vec![[[0.0f32; 2]; 2]; n + 1];
    for (i, c) in cubics.iter().enumerate() {
        handles[i][1] = [c[1][0] - c[0][0], c[1][1] - c[0][1]];
        handles[(i + 1) % if closed { n } else { n + 1 }][0] =
            [c[2][0] - c[3][0], c[2][1] - c[3][1]];
    }
    if closed {
        handles.truncate(n);
    } else if let Some(last) = cubics.last() {
        points.push(rel(last[3]));
    }
    let mut shape = Shape::new(if closed {
        ShapeKind::Polygon
    } else {
        ShapeKind::Polyline
    });
    shape.points = points;
    shape.handles = if handles.iter().flatten().all(|h| *h == [0.0, 0.0]) {
        Vec::new()
    } else {
        handles
    };
    Made::Path {
        shape: Box::new(shape),
        at,
    }
}

// ---- Writing ----

/// A page point (mm, y down) as an item's (y up).
fn item_point(p: P2) -> V {
    [p[0] as f64, -(p[1] as f64)]
}

/// The arc a cubic Bezier draws, if it is one (as written for an arc): its center,
/// radius, start angle and sweep.
fn cubic_arc(c: [V; 4]) -> Option<Seg> {
    let (t0, t1) = (sub(c[1], c[0]), sub(c[3], c[2]));
    let (l0, l1) = (len(t0), len(t1));
    if l0 < 1e-9 || l1 < 1e-9 {
        return None;
    }
    let theta = cross(t0, t1).atan2(dot(t0, t1));
    if theta.abs() < 1e-6 || theta.abs() > PI / 2.0 + 1e-6 {
        return None;
    }
    let chord = len(sub(c[3], c[0]));
    let r = chord / (2.0 * (theta.abs() / 2.0).sin());
    let k = 4.0 / 3.0 * (theta.abs() / 4.0).tan() * r;
    let tol = 1e-3 * r.max(1.0);
    if (l0 - k).abs() > tol || (l1 - k).abs() > tol {
        return None;
    }
    // The center is on the left of the start's tangent for a counter-clockwise turn.
    let d = mul(t0, 1.0 / l0);
    let n = if theta > 0.0 {
        [-d[1], d[0]]
    } else {
        [d[1], -d[0]]
    };
    let center = add(c[0], mul(n, r));
    if (len(sub(c[3], center)) - r).abs() > tol {
        return None;
    }
    let a0 = (c[0][1] - center[1]).atan2(c[0][0] - center[0]);
    Some(Seg::Arc {
        c: center,
        r,
        a0,
        sweep: theta,
    })
}

/// A cubic Bezier as a segment: a line when straight, an arc when it is one.
pub fn cubic_seg(c: [V; 4]) -> Seg {
    if near(c[1], c[0], 1e-9) && near(c[2], c[3], 1e-9) {
        Seg::Line(c[0], c[3])
    } else {
        cubic_arc(c).unwrap_or(Seg::Cubic(c))
    }
}

/// A segment from a cubic on the page.
fn page_seg(c: [P2; 4]) -> Seg {
    cubic_seg(c.map(item_point))
}

/// A closed outline of `segs`.
fn closed(segs: Vec<Seg>) -> Vec<Item> {
    vec![Item::Outline { segs, closed: true }]
}

/// A shape layer as items, where it is on the page: a circle, or outlines of lines, arcs
/// and Beziers.
pub fn layer_items(layer: &Layer) -> Vec<Item> {
    let Some(s) = layer.shape.as_deref() else {
        return Vec::new();
    };
    let distorted = layer.transform.is_distorted();
    let at = |p: P2| shape::to_page(layer, p);
    if distorted {
        // Not a similarity any more: its curves, cut in short lines.
        return flattened(layer);
    }
    match s.kind {
        ShapeKind::Ellipse => {
            let (Some(c), Some(x), Some(y)) = (
                at([0.0, 0.0]),
                at([s.size[0] / 2.0, 0.0]),
                at([0.0, s.size[1] / 2.0]),
            ) else {
                return Vec::new();
            };
            let (c, x, y) = (item_point(c), item_point(x), item_point(y));
            let (rx, ry) = (len(sub(x, c)), len(sub(y, c)));
            // Equal within what f32 page points keep.
            if (rx - ry).abs() < 1e-4 * rx.max(1.0) {
                return vec![Item::Circle { c, r: rx }];
            }
            // An ellipse: four quarter arcs as Beziers, written as splines.
            let k = 4.0 / 3.0 * (PI / 8.0).tan();
            let (a, b) = (sub(x, c), sub(y, c));
            let p = |u: f64, v: f64| add(c, add(mul(a, u), mul(b, v)));
            let quads = [
                [p(1.0, 0.0), p(1.0, k), p(k, 1.0), p(0.0, 1.0)],
                [p(0.0, 1.0), p(-k, 1.0), p(-1.0, k), p(-1.0, 0.0)],
                [p(-1.0, 0.0), p(-1.0, -k), p(-k, -1.0), p(0.0, -1.0)],
                [p(0.0, -1.0), p(k, -1.0), p(1.0, -k), p(1.0, 0.0)],
            ];
            let segs: Vec<Seg> = quads.into_iter().map(Seg::Cubic).collect();
            closed(segs)
        }
        ShapeKind::Rectangle => {
            let [w, h] = [s.size[0] / 2.0, s.size[1] / 2.0];
            let r = s.corner_radius.clamp(0.0, w.min(h));
            let corners = [[-w, -h], [w, -h], [w, h], [-w, h]];
            let page: Option<Vec<V>> = corners.iter().map(|&p| at(p).map(item_point)).collect();
            let Some(page) = page else {
                return Vec::new();
            };
            if r <= 0.0 {
                let segs: Vec<Seg> = (0..4)
                    .map(|i| Seg::Line(page[i], page[(i + 1) % 4]))
                    .collect();
                return closed(segs);
            }
            // Sides shortened by the radius, joined by quarter arcs (as cubics, read
            // back as arcs).
            let mut segs = Vec::new();
            let pts: Option<Vec<V>> = [
                [-w + r, -h],
                [w - r, -h],
                [w, -h + r],
                [w, h - r],
                [w - r, h],
                [-w + r, h],
                [-w, h - r],
                [-w, -h + r],
            ]
            .iter()
            .map(|&p| at(p).map(item_point))
            .collect();
            let Some(pts) = pts else {
                return Vec::new();
            };
            let k = 4.0 / 3.0 * (PI / 8.0).tan() as f32 * r;
            let handle = |p: P2, d: P2| at([p[0] + d[0], p[1] + d[1]]).map(item_point);
            let frame_pts = [
                [-w + r, -h],
                [w - r, -h],
                [w, -h + r],
                [w, h - r],
                [w - r, h],
                [-w + r, h],
                [-w, h - r],
                [-w, -h + r],
            ];
            // Out of each side's end, along the side; into the next side's start.
            let out_dir = [[k, 0.0], [0.0, k], [-k, 0.0], [0.0, -k]];
            for i in 0..4 {
                let (a, b) = (2 * i, 2 * i + 1);
                segs.push(Seg::Line(pts[a], pts[b]));
                let next = (b + 1) % 8;
                let d = out_dir[i];
                let nd = out_dir[(i + 1) % 4];
                let (Some(h1), Some(h2)) = (
                    handle(frame_pts[b], d),
                    handle(frame_pts[next], [-nd[0], -nd[1]]),
                ) else {
                    return Vec::new();
                };
                let c = [pts[b], h1, h2, pts[next]];
                segs.push(cubic_arc(c).unwrap_or(Seg::Cubic(c)));
            }
            closed(segs)
        }
        k if k.has_points() => {
            let mut out = Vec::new();
            let mut seg = 0;
            for (range, closed) in s.contours() {
                let count = if closed {
                    range.len()
                } else {
                    range.len().saturating_sub(1)
                };
                let segs: Option<Vec<Seg>> = (seg..seg + count)
                    .map(|i| {
                        let c = s.segment(i)?;
                        let c: Option<Vec<P2>> = c.iter().map(|&p| at(p)).collect();
                        let c = c?;
                        Some(page_seg([c[0], c[1], c[2], c[3]]))
                    })
                    .collect();
                seg += count;
                if let Some(segs) = segs {
                    out.push(Item::Outline { segs, closed });
                }
            }
            out
        }
        // Regular polygons and stars: their corners.
        _ => flattened(layer),
    }
}

/// The layer's outline cut in short lines.
fn flattened(layer: &Layer) -> Vec<Item> {
    let Some(s) = layer.shape.as_deref() else {
        return Vec::new();
    };
    let closed = s.kind.closed();
    let curves: Vec<Vec<P2>> = if s.kind.has_points() {
        // One polyline per contour, its segments' curves end to end.
        let mut out = Vec::new();
        let mut seg = 0;
        let curves = shape::page_curves(layer, 16);
        for (range, closed) in s.contours() {
            let count = if closed {
                range.len()
            } else {
                range.len().saturating_sub(1)
            };
            let mut pts: Vec<P2> = Vec::new();
            for c in curves.iter().skip(seg).take(count) {
                let skip = usize::from(!pts.is_empty());
                pts.extend(c.iter().skip(skip));
            }
            seg += count;
            out.push(pts);
        }
        out
    } else {
        shape::page_outline(layer)
            .map(|(pts, _)| vec![pts])
            .unwrap_or_default()
    };
    curves
        .into_iter()
        .filter(|pts| pts.len() > 1)
        .map(|pts| {
            let pts: Vec<V> = pts.into_iter().map(item_point).collect();
            let mut segs: Vec<Seg> = pts.windows(2).map(|w| Seg::Line(w[0], w[1])).collect();
            if closed
                && let (Some(a), Some(b)) = (pts.last(), pts.first())
                && !near(*a, *b, 1e-9)
            {
                segs.push(Seg::Line(*a, *b));
            }
            Item::Outline { segs, closed }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame { dx: 0.0, dy: 0.0 }
    }

    #[test]
    fn bulge_makes_the_arc_it_says() {
        // A half circle counter-clockwise from (1, 0) to (-1, 0) around the origin.
        let s = Seg::bulged([1.0, 0.0], [-1.0, 0.0], 1.0);
        let Seg::Arc { c, r, sweep, .. } = s else {
            panic!("{s:?}");
        };
        assert!(near(c, [0.0, 0.0], 1e-9) && (r - 1.0).abs() < 1e-9);
        assert!((sweep - PI).abs() < 1e-9);
        assert!(near(s.end(), [-1.0, 0.0], 1e-9));
    }

    #[test]
    fn circles_drawn_in_halves_are_circles() {
        // A polyline of two vertices, each bulging a half turn.
        let segs = vec![
            Seg::bulged([10.0, 0.0], [-10.0, 0.0], 1.0),
            Seg::bulged([-10.0, 0.0], [10.0, 0.0], 1.0),
        ];
        let made = make(&Item::Outline { segs, closed: true }, frame());
        let Some(Made::Circle { center, diameter }) = made else {
            panic!("{made:?}");
        };
        assert!(center[0].abs() < 1e-6 && center[1].abs() < 1e-6);
        assert_eq!(diameter, 20.0);
    }

    #[test]
    fn many_sided_polygons_on_a_circle_are_circles() {
        let n = 60;
        let p = |i: usize| polar([5.0, 7.0], 12.0, TAU * i as f64 / n as f64);
        let segs: Vec<Seg> = (0..n).map(|i| Seg::Line(p(i), p((i + 1) % n))).collect();
        let (c, r) = circle(&segs).unwrap();
        assert!(near(c, [5.0, 7.0], 1e-9) && (r - 12.0).abs() < 1e-9);
        // A square is no circle.
        let sq: Vec<Seg> = (0..4)
            .map(|i| {
                let q = |i: usize| polar([0.0, 0.0], 1.0, TAU * i as f64 / 4.0);
                Seg::Line(q(i), q((i + 1) % 4))
            })
            .collect();
        assert_eq!(circle(&sq), None);
    }

    #[test]
    fn a_rectangle_keeps_the_turn_it_was_saved_with() {
        // 40 × 20 turned 60° (counter-clockwise, y up), drawn from its long side, as a
        // template's file saves one: read back as it was, not as another description.
        let (s, c) = (60f64.to_radians().sin(), 60f64.to_radians().cos());
        let at = |x: f64, y: f64| [x * c - y * s, x * s + y * c];
        let p = [at(0.0, 0.0), at(40.0, 0.0), at(40.0, 20.0), at(0.0, 20.0)];
        let segs: Vec<Seg> = (0..4).map(|i| Seg::Line(p[i], p[(i + 1) % 4])).collect();
        let Some(Made::Rect { size, rotation, .. }) = rectangle(&segs, frame()) else {
            panic!();
        };
        assert!(
            (size[0] - 40.0).abs() < 1e-4 && (size[1] - 20.0).abs() < 1e-4,
            "{size:?}"
        );
        assert!((rotation + 60.0).abs() < 1e-4, "{rotation}");
    }

    #[test]
    fn rectangles_are_recognized_rounded_or_not() {
        let sq = |a: V, b: V| Seg::Line(a, b);
        let plain = vec![
            sq([0.0, 0.0], [40.0, 0.0]),
            sq([40.0, 0.0], [40.0, 20.0]),
            sq([40.0, 20.0], [0.0, 20.0]),
            sq([0.0, 20.0], [0.0, 0.0]),
        ];
        let Some(Made::Rect {
            size,
            radius,
            rotation,
            center,
        }) = rectangle(&plain, frame())
        else {
            panic!();
        };
        assert_eq!((size, radius, rotation), ([40.0, 20.0], 0.0, 0.0));
        assert_eq!(center, [20.0, -10.0]);
        // Rounded by 5, from a polyline with bulges as CAD writes it.
        let b = (FRAC_PI_2 / 4.0).tan();
        let verts = [
            ([5.0, 0.0], 0.0),
            ([35.0, 0.0], b),
            ([40.0, 5.0], 0.0),
            ([40.0, 15.0], b),
            ([35.0, 20.0], 0.0),
            ([5.0, 20.0], b),
            ([0.0, 15.0], 0.0),
            ([0.0, 5.0], b),
        ];
        let segs: Vec<Seg> = (0..8)
            .map(|i| Seg::bulged(verts[i].0, verts[(i + 1) % 8].0, verts[i].1))
            .collect();
        let Some(Made::Rect { size, radius, .. }) = rectangle(&segs, frame()) else {
            panic!();
        };
        assert_eq!(size, [40.0, 20.0]);
        assert!((radius - 5.0).abs() < 1e-4);
    }

    #[test]
    fn arcs_written_as_cubics_are_read_back_as_arcs() {
        let arc = Seg::Arc {
            c: [3.0, 4.0],
            r: 12.0,
            a0: 0.3,
            sweep: -1.2,
        };
        let c = arc.cubics();
        assert_eq!(c.len(), 1);
        let Some(Seg::Arc {
            c: center,
            r,
            sweep,
            ..
        }) = cubic_arc(c[0])
        else {
            panic!();
        };
        assert!(near(center, [3.0, 4.0], 1e-6), "{center:?}");
        assert!((r - 12.0).abs() < 1e-6 && (sweep + 1.2).abs() < 1e-6);
        // A cubic that is no arc stays one.
        assert_eq!(
            cubic_arc([[0.0, 0.0], [1.0, 3.0], [2.0, -3.0], [3.0, 0.0]]),
            None
        );
    }

    #[test]
    fn pieces_join_whichever_way_they_run() {
        // A square drawn as four lines, two of them the other way round.
        let items = join(vec![
            vec![Seg::Line([0.0, 0.0], [10.0, 0.0])],
            vec![Seg::Line([10.0, 10.0], [10.0, 0.0])],
            vec![Seg::Line([10.0, 10.0], [0.0, 10.0])],
            vec![Seg::Line([0.0, 0.0], [0.0, 10.0])],
        ]);
        assert_eq!(items.len(), 1);
        let Item::Outline { segs, closed } = &items[0] else {
            panic!();
        };
        assert!(*closed);
        assert_eq!(segs.len(), 4);
        for w in segs.windows(2) {
            assert!(near(w[0].end(), w[1].start(), 1e-9));
        }
        assert!(matches!(rectangle(segs, frame()), Some(Made::Rect { .. })));
    }

    #[test]
    fn splines_are_evaluated() {
        // A degree-1 spline is its control polygon.
        let pts = spline_points(1, &[0.0, 0.0, 1.0, 1.0], &[[0.0, 0.0], [4.0, 2.0]]);
        assert!(near(pts[0], [0.0, 0.0], 1e-9) && near(*pts.last().unwrap(), [4.0, 2.0], 1e-9));
        // A Bezier's ends are its first and last control points.
        let pts = spline_points(
            3,
            &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            &[[0.0, 0.0], [1.0, 2.0], [3.0, 2.0], [4.0, 0.0]],
        );
        assert!(near(*pts.last().unwrap(), [4.0, 0.0], 1e-9));
        assert!(near(pts[8], [2.0, 1.5], 1e-9), "{:?}", pts[8]);
    }

    // ---- DXF drawings: blocks, ellipses, paper space ----

    use dxf::entities::{
        Circle as DxfCircle, Ellipse, Entity, Insert, Line as DxfLine, LwPolyline,
    };
    use dxf::{Block, LwPolylineVertex, Point as DxfPoint, Vector as DxfVector};

    /// A DXF in mm, R2000, made by `build`, saved under the temp folder as `name`.
    fn dxf_file(name: &str, build: impl FnOnce(&mut dxf::Drawing)) -> std::path::PathBuf {
        let mut d = dxf::Drawing::new();
        d.header.version = dxf::enums::AcadVersion::R2000;
        d.header.default_drawing_units = dxf::enums::Units::Millimeters;
        build(&mut d);
        let dir = std::env::temp_dir().join(format!("artwork-geom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        d.save_file(&path).unwrap();
        path
    }

    fn circle_entity(c: V, r: f64) -> Entity {
        Entity::new(EntityType::Circle(DxfCircle::new(
            DxfPoint::new(c[0], c[1], 0.0),
            r,
        )))
    }

    fn rect_entity(lo: V, w: f64, h: f64) -> Entity {
        let mut pl = LwPolyline::default();
        pl.set_is_closed(true);
        pl.vertices = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]]
            .iter()
            .map(|p| LwPolylineVertex {
                x: lo[0] + p[0],
                y: lo[1] + p[1],
                ..Default::default()
            })
            .collect();
        Entity::new(EntityType::LwPolyline(pl))
    }

    fn block(name: &str, base: V, entities: Vec<Entity>) -> Block {
        Block {
            name: name.into(),
            base_point: DxfPoint::new(base[0], base[1], 0.0),
            entities,
            ..Default::default()
        }
    }

    fn insert(name: &str, at: V, scale: V, rotation: f64) -> Insert {
        Insert {
            name: name.into(),
            location: DxfPoint::new(at[0], at[1], 0.0),
            x_scale_factor: scale[0],
            y_scale_factor: scale[1],
            rotation,
            ..Default::default()
        }
    }

    fn circles_of(items: &[Item]) -> Vec<(V, f64)> {
        let mut out: Vec<(V, f64)> = items
            .iter()
            .filter_map(|i| match i {
                Item::Circle { c, r } => Some((*c, *r)),
                _ => None,
            })
            .collect();
        out.sort_by(|a, b| (a.0[0], a.0[1]).partial_cmp(&(b.0[0], b.0[1])).unwrap());
        out
    }

    fn outlines_of(items: &[Item]) -> Vec<(bool, (V, V))> {
        items
            .iter()
            .filter_map(|i| match i {
                Item::Outline { closed, .. } => {
                    Some((*closed, items_bounds(std::slice::from_ref(i)).unwrap()))
                }
                _ => None,
            })
            .collect()
    }

    fn near_v(a: V, b: V) -> bool {
        near(a, b, 0.01)
    }

    #[test]
    fn a_block_is_read_where_each_insert_places_it() {
        let path = dxf_file("block.dxf", |d| {
            d.add_block(block(
                "B",
                [5.0, 5.0],
                vec![
                    circle_entity([5.0, 5.0], 2.0),
                    rect_entity([5.0, 5.0], 4.0, 2.0),
                ],
            ));
            for i in [
                insert("B", [100.0, 0.0], [1.0, 1.0], 0.0),
                insert("B", [0.0, 100.0], [2.0, 2.0], 90.0),
            ] {
                d.add_entity(Entity::new(EntityType::Insert(i)));
            }
        });
        let items = read(&path, None).unwrap();
        let circles = circles_of(&items);
        assert_eq!(circles.len(), 2, "{items:?}");
        assert!(near_v(circles[0].0, [0.0, 100.0]) && (circles[0].1 - 4.0).abs() < 1e-9);
        assert!(near_v(circles[1].0, [100.0, 0.0]) && (circles[1].1 - 2.0).abs() < 1e-9);
        let rects = outlines_of(&items);
        assert_eq!(rects.len(), 2);
        assert!(rects.iter().all(|(closed, _)| *closed));
        assert!(
            rects
                .iter()
                .any(|(_, (lo, hi))| near_v(*lo, [100.0, 0.0]) && near_v(*hi, [104.0, 2.0]))
        );
        assert!(
            rects
                .iter()
                .any(|(_, (lo, hi))| near_v(*lo, [-4.0, 100.0]) && near_v(*hi, [0.0, 108.0]))
        );
    }

    #[test]
    fn nested_and_arrayed_inserts_are_expanded() {
        let path = dxf_file("nested.dxf", |d| {
            d.add_block(block(
                "Inner",
                [0.0, 0.0],
                vec![circle_entity([0.0, 0.0], 1.0)],
            ));
            let inner = insert("Inner", [10.0, 0.0], [1.0, 1.0], 0.0);
            d.add_block(block(
                "Outer",
                [0.0, 0.0],
                vec![Entity::new(EntityType::Insert(inner))],
            ));
            let mut outer = insert("Outer", [0.0, 0.0], [1.0, 1.0], 0.0);
            outer.column_count = 2;
            outer.row_count = 3;
            outer.column_spacing = 50.0;
            outer.row_spacing = 20.0;
            d.add_entity(Entity::new(EntityType::Insert(outer)));
        });
        let circles = circles_of(&read(&path, None).unwrap());
        let mut want = vec![];
        for i in 0..2 {
            for j in 0..3 {
                want.push([10.0 + 50.0 * i as f64, 20.0 * j as f64]);
            }
        }
        assert_eq!(circles.len(), 6, "{circles:?}");
        for w in want {
            assert!(
                circles.iter().any(|(c, _)| near_v(*c, w)),
                "{w:?} in {circles:?}"
            );
        }
    }

    #[test]
    fn a_block_that_inserts_itself_stops() {
        let path = dxf_file("loop.dxf", |d| {
            let me = insert("Loop", [1.0, 0.0], [1.0, 1.0], 0.0);
            d.add_block(block(
                "Loop",
                [0.0, 0.0],
                vec![
                    circle_entity([0.0, 0.0], 1.0),
                    Entity::new(EntityType::Insert(me)),
                ],
            ));
            d.add_entity(Entity::new(EntityType::Insert(insert(
                "Loop",
                [0.0, 0.0],
                [1.0, 1.0],
                0.0,
            ))));
        });
        let items = read(&path, None).unwrap();
        let n = circles_of(&items).len();
        assert!((1..=17).contains(&n), "{n}");
    }

    #[test]
    fn a_mirrored_or_unevenly_scaled_circle_becomes_an_ellipse_outline() {
        let path = dxf_file("mirror.dxf", |d| {
            d.add_block(block(
                "C",
                [0.0, 0.0],
                vec![circle_entity([5.0, 0.0], 10.0)],
            ));
            d.add_entity(Entity::new(EntityType::Insert(insert(
                "C",
                [0.0, 0.0],
                [-1.0, 1.0],
                0.0,
            ))));
            d.add_entity(Entity::new(EntityType::Insert(insert(
                "C",
                [0.0, 100.0],
                [2.0, 1.0],
                0.0,
            ))));
        });
        let items = read(&path, None).unwrap();
        let circles = circles_of(&items);
        assert_eq!(circles.len(), 1, "{items:?}");
        assert!(near_v(circles[0].0, [-5.0, 0.0]) && (circles[0].1 - 10.0).abs() < 1e-9);
        let outlines = outlines_of(&items);
        assert_eq!(outlines.len(), 1);
        let (closed, (lo, hi)) = outlines[0];
        assert!(closed);
        assert!(
            near_v(lo, [-10.0, 90.0]) && near_v(hi, [30.0, 110.0]),
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn a_mirrored_arc_keeps_its_side() {
        // A quarter arc r 10 around the origin from 0° to 90°, mirrored in x: from
        // (-10, 0) to (0, 10), bulging to the upper left.
        let path = dxf_file("arc.dxf", |d| {
            let arc = dxf::entities::Arc::new(DxfPoint::origin(), 10.0, 0.0, 90.0);
            d.add_block(block(
                "A",
                [0.0, 0.0],
                vec![Entity::new(EntityType::Arc(arc))],
            ));
            d.add_entity(Entity::new(EntityType::Insert(insert(
                "A",
                [0.0, 0.0],
                [-1.0, 1.0],
                0.0,
            ))));
        });
        let items = read(&path, None).unwrap();
        let [
            Item::Outline {
                segs,
                closed: false,
            },
        ] = items.as_slice()
        else {
            panic!("{items:?}");
        };
        let ends = [segs[0].start(), segs[segs.len() - 1].end()];
        assert!(
            ends.iter().any(|p| near_v(*p, [-10.0, 0.0]))
                && ends.iter().any(|p| near_v(*p, [0.0, 10.0]))
        );
        let (lo, hi) = items_bounds(&items).unwrap();
        assert!(
            near_v(lo, [-10.0, 0.0]) && near_v(hi, [0.0, 10.0]),
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn ellipses_are_read() {
        let ellipse = |major: V, ratio: f64, t: (f64, f64)| {
            let e = Ellipse {
                center: DxfPoint::origin(),
                major_axis: DxfVector::new(major[0], major[1], 0.0),
                normal: DxfVector::z_axis(),
                minor_axis_ratio: ratio,
                start_parameter: t.0,
                end_parameter: t.1,
            };
            Entity::new(EntityType::Ellipse(e))
        };
        let round = dxf_file("round.dxf", |d| {
            d.add_entity(ellipse([10.0, 0.0], 1.0, (0.0, TAU)));
        });
        let items = read(&round, None).unwrap();
        let circles = circles_of(&items);
        assert_eq!(circles.len(), 1, "{items:?}");
        assert!((circles[0].1 - 10.0).abs() < 1e-9);

        let tall = dxf_file("tall.dxf", |d| {
            d.add_entity(ellipse([0.0, 20.0], 0.5, (0.0, TAU)));
        });
        let outlines = outlines_of(&read(&tall, None).unwrap());
        assert_eq!(outlines.len(), 1);
        let (closed, (lo, hi)) = outlines[0];
        assert!(
            closed && near_v(lo, [-10.0, -20.0]) && near_v(hi, [10.0, 20.0]),
            "{lo:?} {hi:?}"
        );

        // Half of it, closed by a line between its ends.
        let half = dxf_file("half.dxf", |d| {
            d.add_entity(ellipse([0.0, 20.0], 0.5, (0.0, PI)));
            let line = DxfLine::new(
                DxfPoint::new(0.0, -20.0, 0.0),
                DxfPoint::new(0.0, 20.0, 0.0),
            );
            d.add_entity(Entity::new(EntityType::Line(line)));
        });
        let outlines = outlines_of(&read(&half, None).unwrap());
        assert_eq!(outlines.len(), 1, "{outlines:?}");
        let (closed, (lo, hi)) = outlines[0];
        assert!(
            closed && near_v(lo, [-10.0, -20.0]) && near_v(hi, [0.0, 20.0]),
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn paper_space_entities_are_left_out() {
        let path = dxf_file("paper.dxf", |d| {
            d.add_entity(circle_entity([0.0, 0.0], 1.0));
            let mut on_paper = circle_entity([50.0, 0.0], 1.0);
            on_paper.common.is_in_paper_space = true;
            d.add_entity(on_paper);
        });
        let circles = circles_of(&read(&path, None).unwrap());
        assert_eq!(circles.len(), 1);
        assert!(near_v(circles[0].0, [0.0, 0.0]));
    }

    /// The frame of the DXF at `path` read at `units` (see [dxf_frame]).
    fn frame_of(path: &Path, units: Option<f64>) -> Option<(V, V)> {
        let (items, file) = read_units(path, units).unwrap();
        dxf_frame(&items, &file)
    }

    /// The units guessed for the DXF at `path`, when in doubt (see [units_doubt]).
    fn guess(path: &Path) -> Option<f64> {
        units_doubt(path).map(|d| d.guess)
    }

    const C16: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/drawings/C16.dxf"
    );

    #[test]
    fn stray_marks_are_left_out_of_a_drawings_frame() {
        let (lo, hi) = frame_of(Path::new(C16), Some(1.0)).unwrap();
        // 634 x 460, grown by 0.634 on each side.
        assert!((hi[0] - lo[0] - 635.268).abs() < 0.01, "{lo:?} {hi:?}");
        assert!((hi[1] - lo[1] - 461.268).abs() < 0.01, "{lo:?} {hi:?}");
    }

    #[test]
    fn a_short_line_that_touches_the_drawing_is_kept_in_its_frame() {
        let path = dxf_file("tick.dxf", |d| {
            d.add_entity(rect_entity([0.0, 0.0], 10.0, 10.0));
            let line = DxfLine::new(
                DxfPoint::new(10.0, 10.0, 0.0),
                DxfPoint::new(12.0, 10.0, 0.0),
            );
            d.add_entity(Entity::new(EntityType::Line(line)));
        });
        let (lo, hi) = frame_of(&path, None).unwrap();
        let pad = 0.012;
        assert!(
            near_v(lo, [-pad, -pad]) && near_v(hi, [12.0 + pad, 10.0 + pad]),
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn a_drawing_of_stray_marks_only_has_no_frame() {
        let path = dxf_file("strays.dxf", |d| {
            let line = DxfLine::new(DxfPoint::origin(), DxfPoint::new(2.0, 0.0, 0.0));
            d.add_entity(Entity::new(EntityType::Line(line)));
        });
        assert_eq!(frame_of(&path, None), None);
    }

    #[test]
    fn a_unitless_drawing_is_guessed_from_its_size() {
        assert_eq!(guess(Path::new(C16)), Some(1.0));
        let small = dxf_file("small-unitless.dxf", |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([0.0, 0.0], 10.0, 5.0));
        });
        assert_eq!(guess(&small), Some(25.4));
        let in_mm = dxf_file("in-mm.dxf", |d| {
            d.add_entity(rect_entity([0.0, 0.0], 10.0, 5.0));
        });
        assert_eq!(guess(&in_mm), None);
        // Read at any units, the doubt found is the same.
        for units in [None, Some(1.0), Some(25.4)] {
            let (_, file) = read_units(Path::new(C16), units).unwrap();
            assert_eq!(file.doubt, units_doubt(Path::new(C16)), "{units:?}");
            assert!(file.unitless);
        }
        let (_, file) = read_units(&in_mm, None).unwrap();
        assert_eq!((file.header, file.unitless, file.doubt), (1.0, false, None));
        assert_eq!(file.read_at, 1.0);
        assert_eq!(read_units(&in_mm, Some(25.4)).unwrap().1.read_at, 25.4);
    }

    #[test]
    fn a_drawing_that_says_inches_but_would_be_huge_in_them_is_in_doubt() {
        let in_inches = |name: &str, side: f64| {
            dxf_file(name, |d| {
                d.header.default_drawing_units = dxf::enums::Units::Inches;
                d.add_entity(rect_entity([0.0, 0.0], side, side / 2.0));
            })
        };
        // A 30 x 15 in panel: as it says.
        assert_eq!(units_doubt(&in_inches("inches-panel.dxf", 30.0)), None);
        // 300 x 150 "in" (7.6 m): a 300 x 150 mm panel in a drawing set to inches.
        let doubt = units_doubt(&in_inches("inches-huge.dxf", 300.0)).unwrap();
        assert_eq!(doubt.guess, 1.0);
        assert!(doubt.says_inches);
        let [w, h] = doubt.size;
        assert!(
            (w - 7620.0).abs() < 20.0 && (h - 3810.0).abs() < 20.0,
            "{w} {h}"
        );
        // A unitless one says nothing.
        let small = dxf_file("unitless-doubt.dxf", |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([0.0, 0.0], 10.0, 5.0));
        });
        let doubt = units_doubt(&small).unwrap();
        assert_eq!((doubt.guess, doubt.says_inches), (25.4, false));
    }

    /// A unitless drawing: a closed 100 x 60 rectangle at x 200, and a line `stray` units
    /// long at the origin.
    fn unitless_with_stray(name: &str, stray: f64) -> std::path::PathBuf {
        dxf_file(name, |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([200.0, 0.0], 100.0, 60.0));
            let line = DxfLine::new(DxfPoint::origin(), DxfPoint::new(stray, 0.0, 0.0));
            d.add_entity(Entity::new(EntityType::Line(line)));
        })
    }

    #[test]
    fn entities_drawn_on_their_planes_back_are_mirrored() {
        let back = DxfVector::new(0.0, 0.0, -1.0);
        let path = dxf_file("back.dxf", |d| {
            // A circle at (10, 5) in its plane: at (-10, 5) in the world.
            let mut c = DxfCircle::new(DxfPoint::new(10.0, 5.0, 0.0), 2.0);
            c.normal = back.clone();
            d.add_entity(Entity::new(EntityType::Circle(c)));
            // A block of a circle at its origin, inserted at (100, 0): at (-100, 0).
            d.add_block(block(
                "Dot",
                [0.0, 0.0],
                vec![circle_entity([0.0, 0.0], 1.0)],
            ));
            let mut ins = insert("Dot", [100.0, 0.0], [1.0, 1.0], 0.0);
            ins.extrusion_direction = back.clone();
            d.add_entity(Entity::new(EntityType::Insert(ins)));
            // A quarter ellipse from its major axis's end: clockwise seen from the front.
            let mut e = Ellipse {
                center: DxfPoint::new(0.0, 50.0, 0.0),
                major_axis: DxfVector::new(10.0, 0.0, 0.0),
                minor_axis_ratio: 0.5,
                start_parameter: 0.0,
                end_parameter: std::f64::consts::FRAC_PI_2,
                ..Default::default()
            };
            e.normal = back.clone();
            d.add_entity(Entity::new(EntityType::Ellipse(e)));
        });
        let items = read(&path, None).unwrap();
        let circles = circles_of(&items);
        assert!(
            circles
                .iter()
                .any(|(c, r)| near_v(*c, [-10.0, 5.0]) && (r - 2.0).abs() < 1e-9),
            "{circles:?}"
        );
        assert!(
            circles
                .iter()
                .any(|(c, r)| near_v(*c, [-100.0, 0.0]) && (r - 1.0).abs() < 1e-9),
            "{circles:?}"
        );
        let quarter = items
            .iter()
            .find_map(|i| match i {
                Item::Outline {
                    segs,
                    closed: false,
                } => Some(segs),
                _ => None,
            })
            .expect("the quarter ellipse");
        let ends = [quarter[0].start(), quarter[quarter.len() - 1].end()];
        assert!(
            near_v(ends[0], [10.0, 50.0]) && near_v(ends[1], [0.0, 45.0]),
            "{ends:?}"
        );
    }

    #[test]
    fn block_names_are_read_in_any_case() {
        let path = dxf_file("case.dxf", |d| {
            d.add_block(block(
                "Hole_M3",
                [0.0, 0.0],
                vec![circle_entity([0.0, 0.0], 1.5)],
            ));
            let ins = insert("HOLE_M3", [20.0, 10.0], [1.0, 1.0], 0.0);
            d.add_entity(Entity::new(EntityType::Insert(ins)));
        });
        assert_eq!(circles_of(&read(&path, None).unwrap()).len(), 1);
    }

    #[test]
    fn a_point_away_from_the_drawing_is_a_stray_mark() {
        let path = dxf_file("point.dxf", |d| {
            d.add_entity(rect_entity([200.0, 0.0], 100.0, 60.0));
            let p = dxf::entities::ModelPoint::new(DxfPoint::origin());
            d.add_entity(Entity::new(EntityType::ModelPoint(p)));
        });
        let (lo, _) = frame_of(&path, None).unwrap();
        assert!(lo[0] > 199.0, "{lo:?}");
    }

    #[test]
    fn a_mark_touching_the_drawing_is_kept_in_any_units() {
        // A line 0.005 units from the rectangle: touching it in any units it is read at.
        let path = dxf_file("near.dxf", |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([200.0, 0.0], 100.0, 60.0));
            let line = DxfLine::new(
                DxfPoint::new(199.0, 0.0, 0.0),
                DxfPoint::new(199.995, 0.0, 0.0),
            );
            d.add_entity(Entity::new(EntityType::Line(line)));
        });
        for u in [1.0, 25.4] {
            let (lo, _) = frame_of(&path, Some(u)).unwrap();
            assert!(lo[0] < 199.0 * u, "{u}: {lo:?}");
        }
    }

    #[test]
    fn the_units_guess_agrees_with_the_frame_shown() {
        // A 30-unit panel far from a 1-unit line: in inches the line is 25.4 mm, no stray
        // mark, and the frame 13.5 m wide; in millimeters it is one. Millimeters guessed,
        // and shown without it.
        let path = dxf_file("guess-frame.dxf", |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([500.0, 0.0], 30.0, 20.0));
            let line = DxfLine::new(DxfPoint::origin(), DxfPoint::new(1.0, 0.0, 0.0));
            d.add_entity(Entity::new(EntityType::Line(line)));
        });
        assert_eq!(guess(&path), Some(1.0));
        let (lo, hi) = frame_of(&path, Some(1.0)).unwrap();
        assert!(hi[0] - lo[0] < 31.0, "{lo:?} {hi:?}");
        // Small and alone: inches, and the frame shown in inches under a meter.
        let small = dxf_file("guess-small.dxf", |d| {
            d.header.default_drawing_units = dxf::enums::Units::Unitless;
            d.add_entity(rect_entity([0.0, 0.0], 10.0, 5.0));
        });
        assert_eq!(guess(&small), Some(25.4));
        let (lo, hi) = frame_of(&small, Some(25.4)).unwrap();
        assert!(hi[0] - lo[0] < 1000.0, "{lo:?} {hi:?}");
    }

    #[test]
    fn a_drawings_frame_is_the_same_in_any_units() {
        for stray in [0.5, 2.0, 50.0] {
            let path = unitless_with_stray(&format!("frame-{stray}.dxf"), stray);
            let frame = |u| frame_of(&path, Some(u)).unwrap();
            let ((lo, hi), (li, hi_in)) = (frame(1.0), frame(25.4));
            let scaled = |p: V| mul(p, 25.4);
            assert!(
                near(scaled(lo), li, 1e-6) && near(scaled(hi), hi_in, 1e-6),
                "{stray}: {lo:?} {hi:?} vs {li:?} {hi_in:?}"
            );
        }
    }

    #[test]
    fn an_array_of_empty_blocks_stops_at_the_entity_budget() {
        // 30000 x 30000 copies of a block holding 30000 x 30000 copies of an empty one.
        let path = dxf_file("arrays.dxf", |d| {
            d.add_block(block("Empty", [0.0, 0.0], vec![]));
            let mut inner = insert("Empty", [0.0, 0.0], [1.0, 1.0], 0.0);
            (inner.column_count, inner.row_count) = (30000, 30000);
            d.add_block(block(
                "Grid",
                [0.0, 0.0],
                vec![Entity::new(EntityType::Insert(inner))],
            ));
            let mut outer = insert("Grid", [0.0, 0.0], [1.0, 1.0], 0.0);
            (outer.column_count, outer.row_count) = (30000, 30000);
            d.add_entity(Entity::new(EntityType::Insert(outer)));
        });
        assert!(read(&path, None).unwrap().is_empty());
    }
}
