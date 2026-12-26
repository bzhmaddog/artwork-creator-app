//! The template editor's **Import shapes**: a template's shapes read from a drawing of
//! the panel, an SVG, a DXF or a PDF made of paths (as vendors and CAD programs export them),
//! rather than found on an image as **Detect shapes** does (see `template::detect`).
//!
//! The file's closed paths are read in mm (an SVG at its true size, a PDF's first page at
//! 72 points to the inch, a DXF at its header's units or those the user gave, see
//! `geom::read`); lines that don't close, text and images are left out, and a
//! path drawn twice (filled, then stroked) counts once. The largest paths are offered as
//! the outline (those no other path encloses, and those inside one that have holes of their
//! own or cover half of it, as a panel drawn in a frame or a bleed line does: never a
//! button's hole), the one
//! enclosing the most others first: the user confirms it. The paths inside it
//! are the holes; one inside a hole (a button's cap) and one smaller than 2.5 mm across
//! (text drawn as paths) are left out, as Detect shapes leaves them out. Each
//! is made what it draws exactly when it can be (a circle, a rectangle, rounded or not);
//! otherwise the ellipse or rounded rectangle that follows it closely, taken without
//! asking when it is within [EXACT_FIT_MM], else asked about against the path itself; a
//! path nothing follows stays as it is, curves and all. The holes are then grouped by
//! kind and size, as detected ones, and paths left as they are by shape (the same
//! corners and curves, moved, drawn from any corner either way round).

use std::path::Path;

use crate::document::P2;
use crate::i18n::tr;
use crate::template::detect::{self, Choice, Placed, Shapes};
use crate::template::geom::{self, Frame, Item, Made, Seg, V};

/// The files shapes can be imported from.
pub const EXTENSIONS: &[&str] = &["svg", "svgz", "pdf", "dxf"];
/// As [EXTENSIONS], with DWG when a converter is installed (see `template::dwg`).
pub const EXTENSIONS_WITH_DWG: &[&str] = &["svg", "svgz", "pdf", "dxf", "dwg"];
/// Largest file read: a panel's drawing is a few shapes.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Most paths offered as the outline.
const MAX_CANDIDATES: usize = 5;
/// Holes a path inside another needs to be offered as the outline: a panel drawn in a
/// frame or a bleed line has them, a button's hole (at most a cap inside it) doesn't.
const MIN_NESTED_OUTLINE_HOLES: usize = 2;
/// Share of the area of the path around it that a path inside another covers to be
/// offered as the outline without holes: a panel in its bleed line covers most of it, a
/// button's hole a sliver of its panel.
const MIN_NESTED_OUTLINE_AREA: f64 = 0.5;
/// Paths whose bounds are this close (mm), and areas within [SAME_AREA], are one path
/// drawn twice.
const SAME_PATH_MM: f64 = 0.01;
const SAME_AREA: f64 = 0.001;
/// A path smaller than this across (mm) is a speck, left out.
const MIN_SIZE_MM: f64 = 0.1;
/// A shape that follows a path this closely (mm) is what it draws: taken without asking.
pub const EXACT_FIT_MM: f32 = 0.02;
/// Points per Bezier when a path is drawn in short lines.
const CURVE_STEPS: usize = 16;
/// Millimeters per PDF point.
const MM_PER_PT: f64 = 25.4 / 72.0;

/// A drawing's closed paths, ready to be made shapes once its outline is chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    /// The closed paths, the largest first, in mm, y up.
    pub items: Vec<Item>,
    /// Each one's outline in short lines, closed (in mm, y up).
    rings: Vec<Vec<V>>,
    /// The paths offered as the outline, as indexes in `items`: those no other path
    /// encloses, and those inside one that have [MIN_NESTED_OUTLINE_HOLES] holes of their
    /// own or cover [MIN_NESTED_OUTLINE_AREA] of it (see [offered]); the one enclosing the
    /// most others first, then by size.
    pub candidates: Vec<usize>,
    /// Paths left out: lines that don't close, specks.
    pub ignored: usize,
    /// The paths are where they go on the page (read on the reference, see
    /// [on_reference]), y up: not moved to where the outline is put.
    pub in_place: bool,
}

/// Whether `layer`, the template's reference, is a drawing whose paths [on_reference]
/// reads: an SVG, a DXF, or a PDF that draws no image (a scan, which is read as an image).
pub fn is_drawing(layer: &crate::document::Layer) -> bool {
    let ext = layer
        .source
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    !layer.broken
        && (matches!(ext.as_str(), "svg" | "svgz" | "dxf") || ext == "pdf" && !layer.pdf_image)
}

/// The paths of reference `layer`'s file (see [is_drawing]) where the reference shows
/// them on the page, at its place, size and turn: for **Detect shapes** on a drawing.
pub fn on_reference(layer: &crate::document::Layer) -> Result<Imported, String> {
    // A DXF at its header's units: where its paths lie in its frame doesn't depend on
    // them (see `geom::dxf_frame`), and the reference's size is its layer's.
    let (items, size) = read_page(&layer.source, None)?;
    let m = layer.affine();
    let px = layer.size_px.map(f64::from);
    // From the file's top-left corner (y up) to the image's pixels, then to the page
    // (y down), then y up as items are.
    let to_page = |p: V| -> V {
        let pixel = [p[0] / size[0] * px[0], -p[1] / size[1] * px[1]];
        let q = m.apply([pixel[0] as f32, pixel[1] as f32]);
        [f64::from(q[0]), -f64::from(q[1])]
    };
    let dxf = (layer.source.extension()).is_some_and(|x| x.eq_ignore_ascii_case("dxf"));
    let items = if dxf {
        // Its arcs kept as arcs: the same map, exactly (it is affine).
        let s = [px[0] / size[0], px[1] / size[1]];
        let [a, b, c, d, e, f] = [m.a, m.b, m.c, m.d, m.e, m.f].map(f64::from);
        let to_page = [[a * s[0], -c * s[1], e], [-b * s[0], d * s[1], -f]];
        let moved = |i| geom::item_through(i, &to_page);
        items.into_iter().map(moved).collect()
    } else {
        mapped(items, to_page)
    };
    let mut imported = prepare(items);
    imported.in_place = true;
    Ok(imported)
}

/// `items` with their points moved by `f`: arcs as Beziers (an arc stretched is no
/// longer one), each made an arc again when it still is one.
fn mapped(items: Vec<Item>, f: impl Fn(V) -> V) -> Vec<Item> {
    let seg = |s: &Seg| -> Vec<Seg> {
        match *s {
            Seg::Line(a, b) => vec![Seg::Line(f(a), f(b))],
            _ => s
                .cubics()
                .into_iter()
                .map(|c| geom::cubic_seg(c.map(&f)))
                .collect(),
        }
    };
    items
        .into_iter()
        .filter_map(|item| match item {
            Item::Outline { segs, closed } => Some(Item::Outline {
                segs: segs.iter().flat_map(seg).collect(),
                closed,
            }),
            Item::Circle { c, r } => {
                let ring = Seg::Arc {
                    c,
                    r,
                    a0: 0.0,
                    sweep: std::f64::consts::TAU,
                };
                Some(Item::Outline {
                    segs: seg(&ring),
                    closed: true,
                })
            }
            Item::Point(_) => None,
        })
        .collect()
}

/// The paths of the SVG, PDF or DXF at `path`, in mm, y up; a DXF's at `units` mm per
/// drawing unit when given, else as its header says (`units` is ignored for the others).
pub fn read(path: &Path, units: Option<f64>) -> Result<Vec<Item>, String> {
    read_page(path, units).map(|(items, _)| items)
}

/// As [read], with the size of the SVG's canvas, the PDF's page or the DXF's frame (see
/// `geom::dxf_frame`; none, and no paths, for a DXF of stray marks only), in mm, the paths' 0 at its top-left corner (y up: those on it
/// are below 0).
fn read_page(path: &Path, units: Option<f64>) -> Result<(Vec<Item>, V), String> {
    let cannot = |e: &dyn std::fmt::Display| tr!("CANNOT_READ_FILE", path = path.display(), e = e);
    let ext = path
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "svg" | "svgz" => Ok((
            crate::template::svg::read(path, None)?,
            crate::template::svg::size_mm(path)?,
        )),
        "pdf" => {
            let size = std::fs::metadata(path).map_err(|e| cannot(&e))?.len();
            if size > MAX_FILE_BYTES {
                return Err(cannot(&"too large"));
            }
            let data = std::fs::read(path).map_err(|e| cannot(&e))?;
            pdf_items(data).map_err(|e| cannot(&e))
        }
        "dxf" => {
            let size = std::fs::metadata(path).map_err(|e| cannot(&e))?.len();
            if size > MAX_FILE_BYTES {
                return Err(cannot(&"too large"));
            }
            let (items, file) = geom::read_units(path, units)?;
            // Nothing but stray marks: no closed path either (said by the caller).
            let Some((lo, hi)) = geom::dxf_frame(&items, &file) else {
                return Ok((Vec::new(), [0.0; 2]));
            };
            // Moved only: arcs stay arcs.
            let to_corner = [[1.0, 0.0, -lo[0]], [0.0, 1.0, -hi[1]]];
            let items = items
                .into_iter()
                .map(|i| geom::item_through(i, &to_corner))
                .collect();
            Ok((items, [hi[0] - lo[0], hi[1] - lo[1]]))
        }
        _ => Err(cannot(&"?")),
    }
}

/// The paths the first page of PDF `data` draws (filled or stroked), in mm, y up from its
/// top-left corner, and the page's size in mm. Text and images are left out.
fn pdf_items(data: Vec<u8>) -> Result<(Vec<Item>, V), String> {
    use hayro::hayro_interpret::font::GlyphRun;
    use hayro::hayro_interpret::kurbo::{BezPath, PathEl, Point, Rect};
    use hayro::hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, InterpreterSettings, SoftMask, TransformExt, interpret_page,
    };
    /// Keeps the paths drawn, as pieces: closed ones, and open ones to join.
    #[derive(Default)]
    struct Paths {
        closed: Vec<Vec<Seg>>,
        open: Vec<Vec<Seg>>,
        /// The page's height, in points.
        height: f64,
    }
    impl Paths {
        fn end(&mut self, segs: &mut Vec<Seg>, closed: bool) {
            let segs = std::mem::take(segs);
            if segs.is_empty() {
                return;
            }
            if closed {
                self.closed.push(segs);
            } else {
                self.open.push(segs);
            }
        }
    }
    impl Device<'_> for Paths {
        fn draw_path(&mut self, path: &BezPath, props: DrawProps<'_>, mode: &DrawMode) {
            if matches!(mode, DrawMode::Invisible) {
                return;
            }
            let t = props.transform;
            let height = self.height;
            let at = |p: Point| -> V {
                let q = t * p;
                [q.x * MM_PER_PT, (q.y - height) * MM_PER_PT]
            };
            let near = |a: V, b: V| (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-6;
            let (mut start, mut cur) = ([0.0; 2], [0.0; 2]);
            let mut segs = Vec::new();
            for el in path.elements() {
                match *el {
                    PathEl::MoveTo(p) => {
                        let closed = segs.len() > 1 && near(cur, start);
                        self.end(&mut segs, closed);
                        start = at(p);
                        cur = start;
                    }
                    PathEl::LineTo(p) => {
                        let q = at(p);
                        if !near(cur, q) {
                            segs.push(Seg::Line(cur, q));
                        }
                        cur = q;
                    }
                    PathEl::QuadTo(c, p) => {
                        let (c, q) = (at(c), at(p));
                        let third = |a: V, b: V| {
                            [
                                a[0] + (b[0] - a[0]) * 2.0 / 3.0,
                                a[1] + (b[1] - a[1]) * 2.0 / 3.0,
                            ]
                        };
                        segs.push(geom::cubic_seg([cur, third(cur, c), third(q, c), q]));
                        cur = q;
                    }
                    PathEl::CurveTo(a, b, p) => {
                        let q = at(p);
                        segs.push(geom::cubic_seg([cur, at(a), at(b), q]));
                        cur = q;
                    }
                    PathEl::ClosePath => {
                        if !near(cur, start) {
                            segs.push(Seg::Line(cur, start));
                        }
                        cur = start;
                        self.end(&mut segs, true);
                    }
                }
            }
            let closed = segs.len() > 1 && near(cur, start);
            self.end(&mut segs, closed);
        }
        fn push_clip_path(&mut self, _: &ClipPath) {}
        fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode) {}
        fn draw_glyph_run(&mut self, _: &GlyphRun<'_, '_>, _: DrawProps<'_>, _: &DrawMode) {}
        fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
        fn pop_clip(&mut self) {}
        fn pop_transparency_group(&mut self) {}
    }
    let pdf = hayro::hayro_syntax::Pdf::new(data).map_err(|e| format!("{e:?}"))?;
    let page = pdf.pages().first().ok_or("no page")?;
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    // In points, y up from the page's bottom-left corner, turned as the page is shown.
    let mut context = Context::new(
        page.initial_transform(false).to_kurbo(),
        Rect::new(0.0, 0.0, w as f64, h as f64),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut paths = Paths {
        height: h as f64,
        ..Paths::default()
    };
    interpret_page(page, &mut context, &mut paths);
    let mut items: Vec<Item> = paths
        .closed
        .into_iter()
        .map(|segs| Item::Outline { segs, closed: true })
        .collect();
    items.extend(geom::join(paths.open));
    let size = [w as f64 * MM_PER_PT, h as f64 * MM_PER_PT];
    Ok((items, size))
}

/// The point at `t` along cubic Bezier `c`.
fn bezier(c: [V; 4], t: f64) -> V {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    [0, 1].map(|k| (0..4).map(|j| w[j] * c[j][k]).sum())
}

/// A closed item's outline in short lines, closed (the last point is the first).
fn ring(item: &Item) -> Vec<V> {
    let mut out: Vec<V> = match item {
        Item::Outline { segs, .. } => segs
            .iter()
            .flat_map(|s| match *s {
                Seg::Line(a, _) => vec![a],
                _ => s
                    .cubics()
                    .into_iter()
                    .flat_map(|c| {
                        (0..CURVE_STEPS).map(move |i| bezier(c, i as f64 / CURVE_STEPS as f64))
                    })
                    .collect(),
            })
            .collect(),
        Item::Circle { c, r } => (0..72)
            .map(|i| {
                let a = i as f64 / 72.0 * std::f64::consts::TAU;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect(),
        Item::Point(_) => Vec::new(),
    };
    if let Some(&first) = out.first() {
        out.push(first);
    }
    out
}

/// The area a closed ring encloses.
fn area(ring: &[V]) -> f64 {
    ring.windows(2)
        .map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

fn bounds(ring: &[V]) -> (V, V) {
    ring.iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        })
}

/// Whether `p` is inside closed ring `ring`.
fn contains_point(ring: &[V], p: V) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

/// Whether ring `inner` lies inside ring `outer`: in its bounds, and its points
/// (a few of them) inside it.
fn encloses(outer: &[V], inner: &[V]) -> bool {
    let (olo, ohi) = bounds(outer);
    let (ilo, ihi) = bounds(inner);
    let within = ilo[0] >= olo[0] && ilo[1] >= olo[1] && ihi[0] <= ohi[0] && ihi[1] <= ohi[1];
    let step = (inner.len() / 8).max(1);
    within
        && inner
            .iter()
            .step_by(step)
            .all(|p| contains_point(outer, *p))
}

/// The holes of path `outline` among `rings` (the largest first): the paths inside it,
/// but those smaller than [detect::MIN_HOLE_MM] across (text drawn as paths) and those
/// inside another hole; with how many paths were left out.
fn holes_of(rings: &[Vec<V>], outline: usize) -> (Vec<usize>, usize) {
    let outer = &rings[outline];
    let mut holes: Vec<usize> = Vec::new();
    let mut left_out = 0;
    for (i, ring) in rings.iter().enumerate() {
        if i == outline {
            continue;
        }
        let (lo, hi) = bounds(ring);
        let small = (hi[0] - lo[0]).max(hi[1] - lo[1]) < f64::from(detect::MIN_HOLE_MM);
        // The larger first: a path inside a hole kept is in that hole.
        if small || !encloses(outer, ring) || holes.iter().any(|&h| encloses(&rings[h], ring)) {
            left_out += 1;
            continue;
        }
        holes.push(i);
    }
    (holes, left_out)
}

/// The paths among `rings` (the largest first) that can be the outline, with how many
/// paths each encloses: those no other path encloses, and those inside one that have at
/// least [MIN_NESTED_OUTLINE_HOLES] holes of their own (see [holes_of]) or cover
/// [MIN_NESTED_OUTLINE_AREA] of the path right around them when that one can be the
/// outline, as a panel drawn in a frame or a bleed line does. A button's hole (at most a
/// cap inside it) can't be, nor its cap.
fn offered(rings: &[Vec<V>]) -> Vec<(usize, usize)> {
    let boxes: Vec<(V, V)> = rings.iter().map(|r| bounds(r)).collect();
    let small = |i: usize| {
        let (lo, hi) = boxes[i];
        (hi[0] - lo[0]).max(hi[1] - lo[1]) < f64::from(detect::MIN_HOLE_MM)
    };
    // Bounds first: most paths are far from each other.
    let inside = |outer: usize, inner: usize| {
        let ((olo, ohi), (ilo, ihi)) = (boxes[outer], boxes[inner]);
        outer != inner
            && ilo[0] >= olo[0]
            && ilo[1] >= olo[1]
            && ihi[0] <= ohi[0]
            && ihi[1] <= ohi[1]
            && encloses(&rings[outer], &rings[inner])
    };
    // Whether each path can be the outline: the larger first, the one around a path
    // known before it.
    let mut can_be = vec![false; rings.len()];
    let mut found = Vec::new();
    for i in 0..rings.len() {
        let within: Vec<usize> = (0..rings.len()).filter(|&j| inside(i, j)).collect();
        // The path right around it: the smallest of the larger ones enclosing it (only a
        // larger path, earlier, encloses it: two paths drawn almost alike aren't each
        // inside the other).
        if let Some(j) = (0..i).rev().find(|&j| inside(j, i)) {
            // Most of a path that can be the outline (a panel in its bleed line), not of
            // a hole (a button's cap).
            let covers = can_be[j] && area(&rings[i]) >= MIN_NESTED_OUTLINE_AREA * area(&rings[j]);
            // Its holes as [holes_of] finds them, the larger first.
            let mut holes: Vec<usize> = Vec::new();
            for &k in &within {
                if holes.len() >= MIN_NESTED_OUTLINE_HOLES {
                    break;
                }
                if !small(k) && !holes.iter().any(|&h| inside(h, k)) {
                    holes.push(k);
                }
            }
            if !covers && holes.len() < MIN_NESTED_OUTLINE_HOLES {
                continue;
            }
        }
        can_be[i] = true;
        found.push((i, within.len()));
    }
    found
}

/// The closed paths of `items` (see [read]), the largest first, with those offered as the
/// outline. Lines that don't close and specks are counted as left out; a path drawn twice
/// is kept once.
pub fn prepare(items: Vec<Item>) -> Imported {
    /// A path kept, with its ring, area and bounds.
    struct Kept {
        item: Item,
        ring: Vec<V>,
        area: f64,
        lo: V,
        hi: V,
    }
    let mut ignored = 0;
    let mut kept: Vec<Kept> = Vec::new();
    for item in items {
        match &item {
            Item::Point(_) => continue,
            Item::Outline { closed: false, .. } => {
                ignored += 1;
                continue;
            }
            _ => {}
        }
        let ring = ring(&item);
        let (lo, hi) = bounds(&ring);
        if ring.len() < 3 || (hi[0] - lo[0]).max(hi[1] - lo[1]) < MIN_SIZE_MM {
            ignored += 1;
            continue;
        }
        let a = area(&ring);
        let twice = kept.iter().any(|k| {
            let close = |p: V, q: V| {
                (p[0] - q[0]).abs() <= SAME_PATH_MM && (p[1] - q[1]).abs() <= SAME_PATH_MM
            };
            close(lo, k.lo)
                && close(hi, k.hi)
                && (a - k.area).abs() <= SAME_AREA * a.max(k.area) + 1e-6
        });
        if !twice {
            kept.push(Kept {
                item,
                ring,
                area: a,
                lo,
                hi,
            });
        }
    }
    kept.sort_by(|a, b| b.area.total_cmp(&a.area));
    let rings: Vec<Vec<V>> = kept.iter().map(|k| k.ring.clone()).collect();
    let mut candidates = offered(&rings);
    // The most enclosed first; the larger among those enclosing as many.
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    candidates.truncate(MAX_CANDIDATES);
    Imported {
        items: kept.into_iter().map(|k| k.item).collect(),
        rings,
        candidates: candidates.into_iter().map(|c| c.0).collect(),
        ignored,
        in_place: false,
    }
}

/// A rectangle of `size` turned `rotation` degrees, described turned as little as it can be
/// (at most 45°): a half turn is none, a quarter turn its sides swapped. A drawing's
/// rectangle drawn from any side, or turned by **Import shapes**, comes in unturned.
fn unturned(mut size: P2, rotation: f32) -> (P2, f32) {
    let mut r = rotation.rem_euclid(180.0);
    if r > 90.0 {
        r -= 180.0;
    }
    if r.abs() > 45.0 {
        r -= 90.0f32.copysign(r);
        size.swap(0, 1);
    }
    (size, r + 0.0)
}

/// A quarter turn of a drawing, as seen on the canvas: how **Import shapes** turns one
/// drawn the other way from the template's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    None,
    Clockwise,
    Half,
    Counterclockwise,
}

impl Turn {
    /// Every turn, in the order they are offered.
    pub const ALL: [Turn; 4] = [
        Turn::None,
        Turn::Clockwise,
        Turn::Half,
        Turn::Counterclockwise,
    ];

    /// Clockwise on the canvas, in degrees, as `Transform::rotation_deg` counts them.
    pub fn degrees(self) -> f32 {
        90.0 * f32::from(self.quarters())
    }

    /// Clockwise quarter turns.
    fn quarters(self) -> u8 {
        match self {
            Turn::None => 0,
            Turn::Clockwise => 1,
            Turn::Half => 2,
            Turn::Counterclockwise => 3,
        }
    }
}

/// `p` turned clockwise on the canvas (points y up) by `quarters` quarter turns around
/// `c`, exactly.
fn turn_point(p: V, c: V, quarters: u8) -> V {
    let (x, y) = (p[0] - c[0], p[1] - c[1]);
    let [x, y] = match quarters % 4 {
        0 => [x, y],
        1 => [y, -x],
        2 => [-x, -y],
        _ => [-y, x],
    };
    [c[0] + x, c[1] + y]
}

impl Imported {
    /// The frame placing the middle of path `outline`'s bounds at `at` on the page.
    fn frame(&self, outline: usize, at: P2) -> Frame {
        if self.in_place {
            return Frame { dx: 0.0, dy: 0.0 };
        }
        let (lo, hi) = bounds(&self.rings[outline]);
        Frame {
            dx: at[0] as f64 - (lo[0] + hi[0]) / 2.0,
            dy: at[1] as f64 + (lo[1] + hi[1]) / 2.0,
        }
    }

    /// The middle of path `i`'s bounds, on the page (y down) as read: where an
    /// [on_reference] drawing shows it.
    pub fn middle(&self, i: usize) -> Option<P2> {
        let (lo, hi) = bounds(self.rings.get(i)?);
        Some([
            ((lo[0] + hi[0]) / 2.0) as f32,
            (-(lo[1] + hi[1]) / 2.0) as f32,
        ])
    }

    /// The drawing turned by `turn` around the middle of path `about`'s bounds, its paths
    /// in the same order (indexes stay valid). Out of range: the same.
    pub fn turned(&self, about: usize, turn: Turn) -> Imported {
        let q = turn.quarters();
        let Some(ring) = self.rings.get(about).filter(|_| q != 0) else {
            return self.clone();
        };
        let (lo, hi) = bounds(ring);
        let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let f = |p: V| turn_point(p, c, q);
        let seg = |s: &Seg| match *s {
            Seg::Line(a, b) => Seg::Line(f(a), f(b)),
            Seg::Arc { c, r, a0, sweep } => Seg::Arc {
                c: f(c),
                r,
                a0: a0 - f64::from(q) * std::f64::consts::FRAC_PI_2,
                sweep,
            },
            Seg::Cubic(p) => Seg::Cubic(p.map(f)),
        };
        let items = (self.items.iter())
            .map(|item| match item {
                Item::Outline { segs, closed } => Item::Outline {
                    segs: segs.iter().map(seg).collect(),
                    closed: *closed,
                },
                Item::Circle { c, r } => Item::Circle { c: f(*c), r: *r },
                Item::Point(p) => Item::Point(f(*p)),
            })
            .collect();
        Imported {
            items,
            rings: (self.rings.iter())
                .map(|r| r.iter().map(|p| f(*p)).collect())
                .collect(),
            ..self.clone()
        }
    }

    /// Whether path `i`'s box is taller than wide (`Some(true)`) or wider than tall;
    /// None when square (within 1% of its longer side, for a drawing's rounding) or out
    /// of range.
    pub fn is_portrait(&self, i: usize) -> Option<bool> {
        let (lo, hi) = bounds(self.rings.get(i)?);
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        ((w - h).abs() > 0.01 * w.max(h)).then_some(h > w)
    }

    /// Path `outline` and the holes [Self::shapes] would take, in short lines, placed as
    /// it places them (`outline`'s middle at `at`), on the page (y down): what a preview
    /// draws.
    pub fn outlines(&self, outline: usize, at: P2) -> Vec<Vec<P2>> {
        if outline >= self.rings.len() {
            return Vec::new();
        }
        let frame = self.frame(outline, at);
        let (holes, _) = holes_of(&self.rings, outline);
        std::iter::once(outline)
            .chain(holes)
            .map(|i| self.rings[i].iter().map(|p| frame.page(*p)).collect())
            .collect()
    }

    /// Each path offered as the outline, as it would be made, placed where [Self::shapes]
    /// puts it once chosen (its middle at `at`): what the user chooses from.
    pub fn candidate_shapes(&self, at: P2) -> Vec<(usize, Placed)> {
        (self.candidates.iter())
            .filter_map(|&i| Some((i, self.fits(i, self.frame(i, at)).into_iter().next()?)))
            .collect()
    }

    /// The shapes, path `outline` (an index in `items`) the outline, placed with its
    /// middle at `at`: the holes are the paths inside it, but those inside another hole;
    /// those outside it are left out.
    pub fn shapes(&self, outline: usize, at: P2) -> Shapes {
        let mut shapes = Shapes {
            ignored: self.ignored,
            ..Shapes::default()
        };
        if outline >= self.rings.len() {
            return shapes;
        }
        let frame = self.frame(outline, at);
        let (holes, left_out) = holes_of(&self.rings, outline);
        shapes.ignored += left_out;
        let mut sure = Vec::new();
        let mut asked: Vec<Choice> = Vec::new();
        match self.fits(outline, frame) {
            mut one if one.len() == 1 => shapes.outline = one.pop(),
            options => asked.push(Choice {
                outline: true,
                options,
            }),
        }
        let mut asked_holes = Vec::new();
        for h in holes {
            match self.fits(h, frame) {
                mut one if one.len() == 1 => sure.extend(one.pop()),
                options => asked_holes.push(Choice {
                    outline: false,
                    options,
                }),
            }
        }
        // Top to bottom, then left to right, as the user reads them.
        let key = |c: &Choice| c.options.first().map_or([0.0; 2], Placed::center);
        asked_holes.sort_by(|a, b| {
            let (a, b) = (key(a), key(b));
            a[1].total_cmp(&b[1]).then(a[0].total_cmp(&b[0]))
        });
        asked.extend(asked_holes);
        shapes.choices = asked;
        shapes.groups = detect::group_exact(sure);
        shapes
    }

    /// What path `i` is made, placed by `frame`: one shape when it is sure (what it
    /// draws exactly, a shape following it within [EXACT_FIT_MM], or the path itself when
    /// nothing follows it), else the shapes following it closely, the closer first, and
    /// the path itself last, for the user to choose.
    fn fits(&self, i: usize, frame: Frame) -> Vec<Placed> {
        let Some(made) = self.items.get(i).and_then(|item| geom::make(item, frame)) else {
            return Vec::new();
        };
        let (shape, at) = match made {
            Made::Circle { center, diameter } => {
                return vec![Placed::Ellipse {
                    center,
                    size: [diameter, diameter],
                    rotation: 0.0,
                }];
            }
            Made::Rect {
                center,
                size,
                rotation,
                radius,
            } => {
                let (size, rotation) = unturned(size, rotation);
                return vec![Placed::Rect {
                    center,
                    size,
                    rotation,
                    radius,
                }];
            }
            Made::Path { shape, at } => (shape, at),
        };
        let path = Placed::Polygon {
            points: shape
                .points
                .iter()
                .map(|p| [p[0] + at[0], p[1] + at[1]])
                .collect(),
            handles: shape.handles.clone(),
        };
        let ring: Vec<P2> = self.rings[i].iter().map(|p| frame.page(*p)).collect();
        let ellipse = detect::ellipse_of(&ring);
        // A square with fully rounded corners is the circle already offered.
        let rect = detect::rounded_rect_of(&ring).filter(|r| {
            let round = matches!(r, Placed::Rect { size, radius, .. }
                if (size[0] - size[1]).abs() <= 0.03 * size[0].max(size[1])
                    && *radius >= 0.45 * size[0].min(size[1]));
            !(round && ellipse.as_ref().is_some_and(Placed::is_circle))
        });
        let worst = |p: &Placed| {
            ring.iter()
                .map(|q| p.edge_distance(*q))
                .fold(0.0f32, f32::max)
        };
        let mut fits: Vec<(f32, Placed)> = [ellipse, rect]
            .into_iter()
            .flatten()
            .map(|p| (worst(&p), p))
            .collect();
        fits.sort_by(|a, b| a.0.total_cmp(&b.0));
        match fits.first() {
            None => vec![path],
            Some((w, p)) if *w <= EXACT_FIT_MM => vec![p.clone()],
            Some(_) => fits.into_iter().map(|f| f.1).chain([path]).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel 200 × 100 mm: three holes Ø24, two Ø30 (one with a cap drawn inside), a
    /// rounded rectangle, a circle drawn by another tool's Beziers, a D-shaped hole, an
    /// ellipse, a rounded rectangle whose corners aren't quite round, a text and a line
    /// that doesn't close.
    const PANEL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">
  <rect x="0" y="0" width="200" height="100" fill="none" stroke="black"/>
  <circle cx="20" cy="20" r="12"/><circle cx="50" cy="20" r="12"/><circle cx="80" cy="20" r="12"/>
  <circle cx="120" cy="25" r="15"/><circle cx="160" cy="25" r="15"/>
  <circle cx="160" cy="25" r="5" fill="none" stroke="red"/>
  <rect x="20" y="60" width="40" height="20" rx="5"/>
  <path d="M 95 70 C 95 72.8 92.8 75 90 75 C 87.2 75 85 72.8 85 70 C 85 67.2 87.2 65 90 65 C 92.8 65 95 67.2 95 70 Z"/>
  <path d="M 120 60 L 130 60 A 10 10 0 0 1 130 80 L 120 80 Z"/>
  <ellipse cx="170" cy="70" rx="8" ry="7.5"/>
  <path d="M 104 86 L 126 86 C 127.6 86 130 88.4 130 90 L 130 92 C 130 93.6 127.6 96 126 96 L 104 96 C 102.4 96 100 93.6 100 92 L 100 90 C 100 88.4 102.4 86 104 86 Z"/>
  <text x="10" y="95">Panel</text>
  <line x1="0" y1="50" x2="10" y2="50" stroke="black"/>
</svg>"#;

    fn written(name: &str, data: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    fn sizes(shapes: &Shapes) -> Vec<(usize, String)> {
        shapes
            .groups
            .iter()
            .map(|g| (g.len(), crate::template::edit::describe_detected(&g[0])))
            .collect()
    }

    #[test]
    fn an_svg_panel_comes_as_its_outline_and_holes_grouped_by_size() {
        let path = written("panel.svg", PANEL.as_bytes());
        let imported = prepare(read(&path, None).unwrap());
        // The line that doesn't close.
        assert_eq!(imported.ignored, 1);
        let outline = imported.candidates[0];
        let shapes = imported.shapes(outline, [0.0, 0.0]);
        let Some(Placed::Rect { center, size, .. }) = shapes.outline else {
            panic!("{:?}", shapes.outline);
        };
        assert!(
            center[0].abs() < 1e-3 && center[1].abs() < 1e-3,
            "{center:?}"
        );
        assert!((size[0] - 200.0).abs() < 1e-3 && (size[1] - 100.0).abs() < 1e-3);
        let groups = sizes(&shapes);
        let has = |n: usize, text: &str| groups.iter().any(|(m, t)| *m == n && t == text);
        assert!(has(3, "Circle Ø24.0 mm"), "{groups:?}");
        assert!(has(2, "Circle Ø30.0 mm"), "{groups:?}");
        assert!(
            has(1, "Rounded rectangle 40.0 × 20.0 mm, corners 5.0 mm"),
            "{groups:?}"
        );
        // Not exact Beziers, yet within a hundredth of a millimeter of a circle.
        assert!(has(1, "Circle Ø10.0 mm"), "{groups:?}");
        // The D: no shape follows it, kept as drawn, its curve too.
        let d = shapes
            .groups
            .iter()
            .flatten()
            .find(|p| p.is_polygon())
            .unwrap();
        let Placed::Polygon { handles, .. } = d else {
            unreachable!()
        };
        assert!(handles.iter().flatten().any(|h| *h != [0.0, 0.0]), "{d:?}");
        assert!(has(1, "Ellipse 16.0 × 15.0 mm"), "{groups:?}");
        // The rectangle whose corners aren't round: asked about, against the path.
        assert_eq!(shapes.choices.len(), 1, "{:?}", shapes.choices);
        let options = &shapes.choices[0].options;
        assert!(
            matches!(options[0], Placed::Rect { size, .. } if size == [30.0, 10.0]),
            "{options:?}"
        );
        assert!(options.last().unwrap().is_polygon());
        // The cap inside a hole, and the line.
        assert_eq!(shapes.ignored, 2);
        // Placed where asked: the panel's top-left hole 80 mm left, 30 mm up of its middle.
        let shapes = imported.shapes(outline, [100.0, 50.0]);
        let first = shapes.groups.iter().flatten().any(|p| {
            let c = p.center();
            (c[0] - 20.0).abs() < 1e-3 && (c[1] - 20.0).abs() < 1e-3
        });
        assert!(first);
    }

    #[test]
    fn another_outline_takes_only_the_paths_inside_it() {
        let path = written("panel2.svg", PANEL.as_bytes());
        let imported = prepare(read(&path, None).unwrap());
        // A Ø30 hole as the outline (never offered: a hole): only its cap is inside it.
        let hole = (0..imported.items.len())
            .find(|&i| {
                imported
                    .shapes(i, [0.0; 2])
                    .outline
                    .as_ref()
                    .is_some_and(|o| o.is_circle() && (o.dimensions_box()[0] - 30.0).abs() < 1e-3)
            })
            .unwrap();
        let shapes = imported.shapes(hole, [0.0; 2]);
        assert_eq!(sizes(&shapes), vec![(1, "Circle Ø10.0 mm".to_owned())]);
    }

    /// A one-page PDF of `w` × `h` points drawing `content`.
    fn small_pdf(w: u32, h: u32, content: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 4 0 R >>"),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    #[test]
    fn a_pdf_of_paths_comes_in_mm_its_paths_drawn_twice_once() {
        // 72 × 36 points (25.4 × 12.7 mm), a circle of 10 points radius filled then
        // stroked, as PDF writers draw circles (four Beziers), and a text.
        let k = 10.0 * 0.552_284_7;
        let circle = format!(
            "46 18 m 46 {a} {b} 28 36 28 c {c} 28 26 {a} 26 18 c 26 {d} {c} 8 36 8 c {b} 8 46 {d} 46 18 c h",
            a = 18.0 + k,
            b = 36.0 + k,
            c = 36.0 - k,
            d = 18.0 - k
        );
        let content =
            format!("1 w 0 0 72 36 re S\n{circle} f\n{circle} S\nBT /F1 6 Tf 2 2 Td (A) Tj ET");
        let path = written("panel.pdf", &small_pdf(72, 36, &content));
        let imported = prepare(read(&path, None).unwrap());
        assert_eq!(imported.items.len(), 2, "{:?}", imported.items);
        let shapes = imported.shapes(imported.candidates[0], [0.0; 2]);
        let Some(Placed::Rect { size, .. }) = shapes.outline else {
            panic!("{:?}", shapes.outline);
        };
        assert!(
            (size[0] - 25.4).abs() < 1e-3 && (size[1] - 12.7).abs() < 1e-3,
            "{size:?}"
        );
        let groups = sizes(&shapes);
        assert_eq!(groups, vec![(1, "Circle Ø7.1 mm".to_owned())]);
        // Its exact size, 20 points, not rounded.
        let d = shapes.groups[0][0].dimensions_box()[0];
        assert!((d - 20.0 * 25.4 / 72.0).abs() < 1e-3, "{d}");
        // Right of the middle by 2.5 points, y down on the page.
        let c = shapes.groups[0][0].center();
        assert!(
            (c[0] - 0.0).abs() < 1e-3 && (c[1] - 0.0).abs() < 1e-3,
            "{c:?}"
        );
    }

    #[test]
    fn imported_shapes_are_added_as_detected_ones_around_the_outline_kept() {
        use crate::template::edit::{self, DetectMode};
        let path = written("panel3.svg", PANEL.as_bytes());
        let imported = prepare(read(&path, None).unwrap());
        let outline = imported.candidates[0];
        let mut doc = edit::new_document(Default::default());
        let at = edit::import_center(&doc, DetectMode::Add);
        let found = imported.shapes(outline, at);
        let resolved = found.resolve(&[], &[]);
        let added = edit::add_found(&mut doc, &resolved, DetectMode::Add);
        // The outline, 3 + 2 circles, the rounded rectangle, the circle Ø10, the D, the
        // ellipse and the rectangle asked about.
        assert_eq!(added.shapes, 11, "{added:?}");
        assert_eq!(added.elements, 7, "{added:?}");
        assert_eq!(added.ignored, 2);
        assert!(added.variables > 0);
        let (lo, hi) = edit::outline_bounds(&doc).unwrap();
        let middle = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        assert!((middle[0] - at[0]).abs() < 1e-3 && (middle[1] - at[1]).abs() < 1e-3);
        // Imported again, added: the template's outline kept, the holes placed on it.
        let at = edit::import_center(&doc, DetectMode::Add);
        assert!((at[0] - middle[0]).abs() < 1e-3 && (at[1] - middle[1]).abs() < 1e-3);
        let mut found = imported.shapes(outline, at);
        edit::drop_kept_outline(&doc, &mut found, DetectMode::Add);
        assert!(found.outline.is_none());
    }

    #[test]
    fn text_drawn_as_paths_and_guides_in_holes_are_left_out() {
        // A bleed line 5 mm around a 100 × 60 mm panel, two holes, guide circles in
        // them, and a letter drawn as a path.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="110mm" height="70mm" viewBox="0 0 110 70">
  <rect x="0" y="0" width="110" height="70" fill="none" stroke="red"/>
  <rect x="5" y="5" width="100" height="60" fill="none" stroke="black"/>
  <circle cx="30" cy="35" r="13"/><circle cx="30" cy="35" r="12" fill="none" stroke="gray"/>
  <circle cx="70" cy="35" r="13"/><circle cx="70" cy="35" r="12" fill="none" stroke="gray"/>
  <path d="M 50 55 L 51.5 55 L 51.5 57 L 50 57 Z"/>
</svg>"#;
        let path = written("bleed.svg", svg.as_bytes());
        let imported = prepare(read(&path, None).unwrap());
        // The bleed line encloses the most: offered first; the user picks the panel.
        let describe = |i: usize| {
            let o = imported.shapes(i, [0.0; 2]).outline;
            o.as_ref().map(crate::template::edit::describe_detected)
        };
        let first = describe(imported.candidates[0]);
        assert_eq!(first.as_deref(), Some("Rectangle 110.0 × 70.0 mm"));
        let panel = (imported.candidates.iter().copied())
            .find(|&i| describe(i).as_deref() == Some("Rectangle 100.0 × 60.0 mm"))
            .unwrap();
        let shapes = imported.shapes(panel, [0.0; 2]);
        assert_eq!(sizes(&shapes), vec![(2, "Circle Ø26.0 mm".to_owned())]);
        // The bleed line, the guide circles and the letter.
        assert_eq!(shapes.ignored, 4);
    }

    #[test]
    fn only_paths_that_can_be_the_panel_are_offered() {
        // A panel with eight holes of one size: none of them offered, nothing to ask.
        let holes: String = (0..8)
            .map(|i| format!(r#"<circle cx="{}" cy="50" r="14"/>"#, 20 + i * 30))
            .collect();
        let panel = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="260mm" height="100mm" viewBox="0 0 260 100">
  <rect x="0" y="0" width="260" height="100" fill="none" stroke="black"/>{holes}
</svg>"#
        );
        let imported = prepare(read(&written("many.svg", panel.as_bytes()), None).unwrap());
        assert_eq!(imported.items.len(), 9);
        assert_eq!(imported.candidates, vec![0]);
        // The same panel in a frame, and a button with its cap beside it: the frame and
        // the panel offered (its holes its own), not the button.
        let framed = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400mm" height="200mm" viewBox="-20 -20 400 200">
  <rect x="-20" y="-20" width="400" height="200" fill="none" stroke="black"/>
  <rect x="0" y="0" width="260" height="100" fill="none" stroke="black"/>{holes}
  <circle cx="320" cy="50" r="15"/><circle cx="320" cy="50" r="12" fill="none" stroke="gray"/>
</svg>"#
        );
        let imported = prepare(read(&written("framed.svg", framed.as_bytes()), None).unwrap());
        assert_eq!(imported.candidates, vec![0, 1]);
    }

    #[test]
    fn shapes_detected_on_a_drawing_lie_where_the_reference_shows_them() {
        // The panel 100 × 60 mm, a bleed line around it, a hole Ø26 30 mm from the left
        // of the 110 × 70 mm canvas, in the middle of its height.
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="110mm" height="70mm" viewBox="0 0 110 70">
  <rect x="0" y="0" width="110" height="70" fill="none" stroke="red"/>
  <rect x="5" y="5" width="100" height="60" fill="none" stroke="black"/>
  <circle cx="30" cy="35" r="13"/>
</svg>"#;
        let path = written("drawn.svg", svg.as_bytes());
        let mut layer = crate::template::reference::layer(1, &path).unwrap();
        assert!(is_drawing(&layer));
        let hole_at = |layer: &crate::document::Layer| {
            let imported = on_reference(layer).unwrap();
            let panel = (0..imported.items.len())
                .find(|&i| {
                    let s = imported.shapes(i, [0.0; 2]);
                    s.groups.iter().flatten().any(Placed::is_circle)
                })
                .unwrap();
            // Where it lies, not where `at` would put it.
            let shapes = imported.shapes(panel, [123.0, 456.0]);
            let hole = shapes.groups[0][0].clone();
            (hole.center(), hole.dimensions_box()[0])
        };
        // Centered on (0, 0), at its true size: 25 mm left of the middle.
        let (c, d) = hole_at(&layer);
        assert!((c[0] + 25.0).abs() < 0.01 && c[1].abs() < 0.01, "{c:?}");
        assert!((d - 26.0).abs() < 0.05, "{d}");
        // Moved, twice as large, a quarter turn clockwise: 50 mm above its middle.
        layer.transform.center = [200.0, 100.0];
        layer.transform.scale = layer.transform.scale.map(|s| s * 2.0);
        layer.transform.rotation_deg = 90.0;
        let (c, d) = hole_at(&layer);
        assert!(
            (c[0] - 200.0).abs() < 0.01 && (c[1] - 50.0).abs() < 0.01,
            "{c:?}"
        );
        assert!((d - 52.0).abs() < 0.1, "{d}");
    }

    #[test]
    fn a_pdf_drawing_is_read_where_its_page_is_shown() {
        // A 72 × 36 point page (25.4 × 12.7 mm), a square 2 points across centered at
        // 18 points from its left, 9 from its top: well inside a frame around the page.
        let content = "1 w 1 1 70 34 re S 17 26 2 2 re f 8 8 56 20 re S";
        let path = written("drawn.pdf", &small_pdf(72, 36, content));
        let layer = crate::template::reference::layer(1, &path).unwrap();
        assert!(is_drawing(&layer));
        let imported = on_reference(&layer).unwrap();
        // The outer frame offered; the inner frame, the second largest, isn't (its square
        // is too small to be a hole), but its shapes are inside it.
        assert_eq!(imported.candidates, vec![0]);
        let inner = 1;
        let o = imported.shapes(inner, [0.0; 2]).outline.unwrap();
        // The inner frame: 56 × 20 points, centered on the page, on (0, 0).
        let (c, s) = (o.center(), o.dimensions_box());
        assert!(c[0].abs() < 0.02 && c[1].abs() < 0.02, "{c:?}");
        assert!((s[0] - 56.0 * MM_PER_PT as f32).abs() < 0.02, "{s:?}");
    }

    #[test]
    fn circles_points_and_open_lines_are_sorted_out() {
        let open = Item::Outline {
            segs: vec![Seg::Line([0.0, 0.0], [50.0, 0.0])],
            closed: false,
        };
        let items = vec![
            Item::Circle {
                c: [0.0, 0.0],
                r: 50.0,
            },
            Item::Circle {
                c: [10.0, 0.0],
                r: 5.0,
            },
            Item::Point([1.0, 1.0]),
            open,
        ];
        let imported = prepare(items);
        // The open line left out; the point isn't a path.
        assert_eq!(imported.ignored, 1);
        // The small circle is inside the large one, without holes of its own: a hole.
        assert_eq!(imported.candidates, vec![0]);
        let options = imported.candidate_shapes([100.0, 100.0]);
        assert_eq!(options.len(), 1);
        // With its middle where asked, where it goes once chosen.
        assert!(options[0].1.is_circle());
        for (i, option) in &options {
            let c = option.center();
            assert!(
                (c[0] - 100.0).abs() < 0.01 && (c[1] - 100.0).abs() < 0.01,
                "{c:?}"
            );
            let chosen = imported.shapes(*i, [100.0, 100.0]).outline;
            assert_eq!(chosen.as_ref(), Some(option));
        }
        // Nothing to offer without a closed path; no shapes for a path that isn't there.
        assert!(prepare(Vec::new()).candidate_shapes([0.0; 2]).is_empty());
        let none = imported.shapes(99, [0.0; 2]);
        assert!(none.outline.is_none() && none.groups.is_empty() && none.choices.is_empty());
        assert_eq!(none.ignored, 1);
    }

    #[test]
    fn an_outline_not_quite_rounded_is_asked_about() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <path d="M 4 0 L 36 0 C 37.6 0 40 2.4 40 4 L 40 16 C 40 17.6 37.6 20 36 20 L 4 20 C 2.4 20 0 17.6 0 16 L 0 4 C 0 2.4 2.4 0 4 0 Z"/>
</svg>"#;
        let imported = prepare(read(&written("not-round.svg", svg.as_bytes()), None).unwrap());
        let shapes = imported.shapes(imported.candidates[0], [0.0; 2]);
        assert!(shapes.outline.is_none());
        let [choice] = &shapes.choices[..] else {
            panic!("{:?}", shapes.choices)
        };
        assert!(choice.outline);
        // The fits, then the path itself.
        assert!(choice.options.len() >= 2);
        assert!(matches!(
            choice.options.last(),
            Some(Placed::Polygon { .. })
        ));
    }

    #[test]
    fn a_pdf_s_open_lines_are_left_out() {
        let pdf = small_pdf(80, 40, "1 w 1 1 70 34 re S 5 5 m 30 5 l S");
        let imported = prepare(read(&written("open.pdf", &pdf), None).unwrap());
        assert_eq!(imported.candidates.len(), 1);
        assert_eq!(imported.ignored, 1);
    }

    #[test]
    fn a_file_of_another_kind_is_refused() {
        let path = written("panel.dwg", b"AC1032");
        assert!(read(&path, None).is_err());
    }

    fn rect_item(lo: V, hi: V) -> Item {
        let c = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        Item::Outline {
            segs: (0..4).map(|i| Seg::Line(c[i], c[(i + 1) % 4])).collect(),
            closed: true,
        }
    }

    #[test]
    fn a_panel_in_its_bleed_line_is_offered_whatever_its_holes() {
        // A 100 × 60 mm panel in a bleed line 5 mm around it, with one hole, then none.
        let bleed = rect_item([-5.0, -5.0], [105.0, 65.0]);
        let panel = rect_item([0.0, 0.0], [100.0, 60.0]);
        let hole = Item::Circle {
            c: [50.0, 30.0],
            r: 10.0,
        };
        let one = prepare(vec![bleed.clone(), panel.clone(), hole]);
        assert_eq!(one.candidates, vec![0, 1]);
        let none = prepare(vec![bleed, panel]);
        assert_eq!(none.candidates, vec![0, 1]);
    }

    #[test]
    fn a_panel_drawn_twice_a_little_apart_is_still_offered() {
        // The same 100 × 60 mm panel twice, the second with a corner cut a little: not
        // one path drawn twice, and each lies inside the other's bounds.
        let cut = Item::Outline {
            segs: vec![
                Seg::Line([0.0, 0.0], [100.0, 0.0]),
                Seg::Line([100.0, 0.0], [100.0, 50.0]),
                Seg::Line([100.0, 50.0], [90.0, 60.0]),
                Seg::Line([90.0, 60.0], [0.0, 60.0]),
                Seg::Line([0.0, 60.0], [0.0, 0.0]),
            ],
            closed: true,
        };
        let imported = prepare(vec![rect_item([0.0, 0.0], [100.0, 60.0]), cut]);
        assert_eq!(imported.items.len(), 2);
        assert!(
            imported.candidates.contains(&0),
            "{:?}",
            imported.candidates
        );
    }

    fn near_p(a: P2, b: P2) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    /// A portrait 60 × 100 mm panel (y up) with a 10 mm hole 15 mm from its left and
    /// 20 mm from its top.
    fn portrait_panel() -> Imported {
        prepare(vec![
            rect_item([0.0, 0.0], [60.0, 100.0]),
            Item::Circle {
                c: [15.0, 80.0],
                r: 5.0,
            },
        ])
    }

    #[test]
    fn a_drawing_turns_around_its_trim_line() {
        let read = portrait_panel();
        let outline = read.candidates[0];
        assert_eq!(read.is_portrait(outline), Some(true));
        for (turn, size, hole) in [
            (Turn::None, [60.0, 100.0], [-15.0, -30.0]),
            (Turn::Clockwise, [100.0, 60.0], [30.0, -15.0]),
            (Turn::Half, [60.0, 100.0], [15.0, 30.0]),
            (Turn::Counterclockwise, [100.0, 60.0], [-30.0, 15.0]),
        ] {
            let t = read.turned(outline, turn);
            assert_eq!(t.candidates, read.candidates);
            let found = t.shapes(outline, [0.0, 0.0]);
            let got = found.outline.as_ref().unwrap().dimensions_box();
            assert!(near_p(got, size), "{turn:?} {got:?}");
            // On the page, y down.
            let got = found.groups[0][0].center();
            assert!(near_p(got, hole), "{turn:?} {got:?}");
        }
        let turned = read.turned(outline, Turn::Clockwise);
        assert_eq!(turned.is_portrait(outline), Some(false));
    }

    #[test]
    fn a_square_trim_line_has_no_orientation() {
        let read = prepare(vec![rect_item([0.0, 0.0], [50.0, 50.0])]);
        assert_eq!(read.is_portrait(read.candidates[0]), None);
        assert_eq!(read.is_portrait(99), None);
        // Square but for a rounding (within 1% of its longer side): square still.
        let read = prepare(vec![rect_item([0.0, 0.0], [100.0, 100.5])]);
        assert_eq!(read.is_portrait(read.candidates[0]), None);
        let read = prepare(vec![rect_item([0.0, 0.0], [100.0, 102.0])]);
        assert_eq!(read.is_portrait(read.candidates[0]), Some(true));
    }

    #[test]
    fn the_outlines_shown_are_the_trim_line_and_its_holes_where_they_go() {
        let read = portrait_panel();
        let outline = read.candidates[0];
        let rings = read
            .turned(outline, Turn::Clockwise)
            .outlines(outline, [100.0, 50.0]);
        assert_eq!(rings.len(), 2);
        let b = crate::template::edit::bounds(rings[0].iter().copied()).unwrap();
        assert!(
            near_p(b.0, [50.0, 20.0]) && near_p(b.1, [150.0, 80.0]),
            "{b:?}"
        );
        let h = crate::template::edit::bounds(rings[1].iter().copied()).unwrap();
        assert!(
            near_p(
                [(h.0[0] + h.1[0]) / 2.0, (h.0[1] + h.1[1]) / 2.0],
                [130.0, 35.0]
            ),
            "{h:?}"
        );
    }

    const C16: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/drawings/C16.dxf"
    );

    /// The candidate of `imported` made a rectangle about `size` (mm) across.
    fn rect_candidate(imported: &Imported, size: P2) -> usize {
        (imported.candidates.iter().copied())
            .find(|&i| {
                matches!(imported.shapes(i, [0.0; 2]).outline,
                    Some(Placed::Rect { size: s, .. })
                        if (s[0] - size[0]).abs() < 0.1 && (s[1] - size[1]).abs() < 0.1)
            })
            .unwrap_or_else(|| panic!("no {size:?} in {:?}", imported.candidate_shapes([0.0; 2])))
    }

    #[test]
    fn the_c16_vendor_drawing_imports_its_panel() {
        let imported = prepare(read(Path::new(C16), Some(1.0)).unwrap());
        // The case first: it encloses the most.
        let first = imported.shapes(imported.candidates[0], [0.0; 2]).outline;
        assert!(
            matches!(first, Some(Placed::Rect { size, .. }) if (size[0] - 634.0).abs() < 0.01 && (size[1] - 460.0).abs() < 0.01),
            "{first:?}"
        );
        // The top plate, from lines and arcs joined: an exact rounded rectangle.
        let plate = rect_candidate(&imported, [293.19, 140.30]);
        let shapes = imported.shapes(plate, [0.0; 2]);
        let Some(Placed::Rect { radius, .. }) = shapes.outline else {
            panic!("{:?}", shapes.outline);
        };
        assert!((radius - 1.9).abs() < 1e-3, "{radius}");
        let groups = sizes(&shapes);
        assert_eq!(groups.len(), 3, "{groups:?}");
        let has = |n: usize, text: &str| groups.iter().any(|(m, t)| *m == n && t == text);
        assert!(has(15, "Circle Ø26.6 mm"), "{groups:?}");
        assert!(has(1, "Circle Ø29.0 mm"), "{groups:?}");
        assert!(has(4, "Circle Ø5.7 mm"), "{groups:?}");
        assert!(shapes.choices.is_empty(), "{:?}", shapes.choices);
    }

    #[test]
    fn a_dxf_drawing_is_read_where_its_reference_shows_it() {
        let mut layer = crate::template::reference::load_with_units(1, Path::new(C16), Some(1.0))
            .unwrap()
            .layer;
        assert!(is_drawing(&layer));
        layer.transform.center = [20.0, 30.0];
        // The plate's middle is 11.88 mm left of the frame's, 88.18 mm above it.
        let want = [20.0 - 11.8826, 30.0 - 88.1774];
        let plate_at = |layer: &crate::document::Layer, k: f32| {
            let imported = on_reference(layer).unwrap();
            let plate = rect_candidate(&imported, [293.19 * k, 140.30 * k]);
            imported.shapes(plate, [0.0; 2]).outline.unwrap().center()
        };
        let c = plate_at(&layer, 1.0);
        assert!(
            (c[0] - want[0]).abs() < 0.02 && (c[1] - want[1]).abs() < 0.02,
            "{c:?}"
        );
        // Mirrored: on the other side of the frame's middle.
        layer.transform.flip_x = true;
        let c = plate_at(&layer, 1.0);
        assert!(
            (c[0] - (20.0 + 11.8826)).abs() < 0.02 && (c[1] - want[1]).abs() < 0.02,
            "{c:?}"
        );
        layer.transform.flip_x = false;
        // Scaled twice as large by the user: still where the reference shows it.
        layer.transform.scale = layer.transform.scale.map(|s| s * 2.0);
        let c = plate_at(&layer, 2.0);
        let want = [20.0 - 2.0 * 11.8826, 30.0 - 2.0 * 88.1774];
        assert!(
            (c[0] - want[0]).abs() < 0.04 && (c[1] - want[1]).abs() < 0.04,
            "{c:?}"
        );
    }

    #[test]
    fn a_unitless_dxf_reference_with_a_stray_mark_is_read_where_it_shows() {
        // A 100 x 60 rectangle at x 200 and a 0.5 unit line at the origin, shown in mm:
        // the line is a stray mark however the file is read, so the rectangle is the
        // middle of the reference.
        let mut d = dxf::Drawing::new();
        d.header.version = dxf::enums::AcadVersion::R2000;
        d.header.default_drawing_units = dxf::enums::Units::Unitless;
        let mut pl = dxf::entities::LwPolyline::default();
        pl.set_is_closed(true);
        pl.vertices = [[200.0, 0.0], [300.0, 0.0], [300.0, 60.0], [200.0, 60.0]]
            .iter()
            .map(|p| dxf::LwPolylineVertex {
                x: p[0],
                y: p[1],
                ..Default::default()
            })
            .collect();
        d.add_entity(dxf::entities::Entity::new(
            dxf::entities::EntityType::LwPolyline(pl),
        ));
        let line = dxf::entities::Line::new(dxf::Point::origin(), dxf::Point::new(0.5, 0.0, 0.0));
        d.add_entity(dxf::entities::Entity::new(dxf::entities::EntityType::Line(
            line,
        )));
        let path = written("stray.dxf", b"");
        d.save_file(&path).unwrap();
        let layer = crate::template::reference::load_with_units(1, &path, Some(1.0))
            .unwrap()
            .layer;
        let imported = on_reference(&layer).unwrap();
        let rect = rect_candidate(&imported, [100.0, 60.0]);
        let c = imported.shapes(rect, [0.0; 2]).outline.unwrap().center();
        assert!(c[0].abs() < 0.02 && c[1].abs() < 0.02, "{c:?}");
    }
}
