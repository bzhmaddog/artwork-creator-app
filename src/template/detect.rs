//! Finding a template's shapes on its reference image (a PNG or JPEG scan, photo or
//! drawing of the panel), for the template editor's **Detect shapes**.
//!
//! The image is checked first ([`Problem`]): large enough, sharp enough, two clear tones
//! (Otsu's threshold must split it well), and a panel standing clear of the image's edges.
//! Then it is split in two at that threshold. The background is the tone along the edges;
//! the panel is the largest region of the other tone. Two kinds of image are read:
//!
//! - **Silhouettes**: the panel is solid (a scan of the plate, a filled drawing): its
//!   outline is its edge, its holes the regions of background inside it.
//! - **Line drawings**: the panel is thin lines: its outline is the largest region the
//!   lines close, its holes the other closed regions inside it, both grown by the lines'
//!   width so the shapes run along the lines' middle.
//!
//! Each region is fitted with an ellipse (a circle when round) or a rectangle with rounded
//! corners, kept only when the fit covers it closely: text and odd shapes are counted, not
//! guessed. Holes are then grouped by kind and size, one element each.

use std::f32::consts::PI;

use image::GrayImage;

use crate::document::{Layer, P2};
use crate::i18n::tr;

/// The reference files shapes can be detected on.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg"];
/// Smallest width or height of an image, in pixels.
const MIN_SIDE: usize = 200;
/// Fewest pixels per mm: below this, small holes are a few pixels across.
const MIN_PX_PER_MM: f32 = 2.0;
/// How well the threshold must split the image's tones (Otsu's separability, 0 to 1).
const MIN_SEPARABILITY: f32 = 0.85;
/// Part of the pixels along the image's edges that must be background.
const MIN_BORDER_AGREEMENT: f32 = 0.9;
/// Smallest part of the image the panel must cover.
const MIN_PANEL_AREA: f32 = 0.1;
/// A panel filling at least this part of its box is solid (a silhouette), not lines.
const SOLID_FILL: f32 = 0.3;
/// Smallest hole kept, in mm across: smaller regions are text or dust.
const MIN_HOLE_MM: f32 = 2.5;
/// Pixels a fit may miss, as a part of the region's area, besides those along its edge.
const FIT_TOLERANCE: f32 = 0.06;
/// Holes whose sizes differ by less than this part (or 0.5 mm) are one group.
const GROUP_TOLERANCE: f32 = 0.05;

/// Why shapes can't be detected on an image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// Not an image file (a DXF, SVG or PDF reference), or not loaded.
    NotImage,
    /// Fewer than [MIN_SIDE] pixels wide or high.
    TooSmall,
    /// Fewer than [MIN_PX_PER_MM] pixels per mm at the reference's scale.
    LowResolution { px_per_mm: f32 },
    /// No threshold splits its tones clearly: a dim, blurred or unevenly lit photo.
    LowContrast,
    /// Its edges aren't one tone: the panel runs off the image, or the background isn't
    /// plain.
    Cropped,
    /// No region large enough to be the panel.
    NoPanel,
}

impl Problem {
    /// What it says to the user.
    pub fn text(self) -> String {
        match self {
            Problem::NotImage => tr!("DETECT_SHAPES_NOT_IMAGE").to_owned(),
            Problem::TooSmall => tr!("DETECT_SHAPES_TOO_SMALL", px = MIN_SIDE),
            Problem::LowResolution { px_per_mm } => tr!(
                "DETECT_SHAPES_LOW_RESOLUTION",
                found = format!("{px_per_mm:.1}"),
                min = MIN_PX_PER_MM
            ),
            Problem::LowContrast => tr!("DETECT_SHAPES_LOW_CONTRAST").to_owned(),
            Problem::Cropped => tr!("DETECT_SHAPES_CROPPED").to_owned(),
            Problem::NoPanel => tr!("DETECT_SHAPES_NO_PANEL").to_owned(),
        }
    }
}

/// A shape fitted to a region, in image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Width and height; equal for a circle.
    Ellipse { size: P2 },
    /// Width, height and corner radius.
    Rect { size: P2, radius: f32 },
}

/// A shape found: its center and fit, in image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub center: P2,
    pub fit: Fit,
}

/// What [detect] found on an image.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detection {
    /// The panel's outline, when it could be fitted.
    pub outline: Option<Found>,
    pub holes: Vec<Found>,
    /// Regions large enough to be holes that no shape fits closely.
    pub unrecognized: usize,
}

/// A shape found, on the page: center and size in mm, clockwise rotation in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placed {
    Ellipse {
        center: P2,
        size: P2,
        rotation: f32,
    },
    Rect {
        center: P2,
        size: P2,
        rotation: f32,
        radius: f32,
    },
}

impl Placed {
    fn size(&self) -> P2 {
        match self {
            Placed::Ellipse { size, .. } | Placed::Rect { size, .. } => *size,
        }
    }

    fn set_size(&mut self, s: P2) {
        match self {
            Placed::Ellipse { size, .. } | Placed::Rect { size, .. } => *size = s,
        }
    }

    /// A round ellipse.
    pub fn is_circle(&self) -> bool {
        matches!(self, Placed::Ellipse { size, .. } if size[0] == size[1])
    }
}

/// What [detect_layer] found on a reference, on the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shapes {
    pub outline: Option<Placed>,
    /// The holes, in groups of one kind and size (see [group]).
    pub groups: Vec<Vec<Placed>>,
    /// Regions large enough to be holes that no shape fits closely.
    pub unrecognized: usize,
}

/// Whether shapes can be detected on the reference `layer`: a PNG or JPEG, loaded.
pub fn can_detect(layer: &Layer) -> bool {
    let ext = layer
        .source
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    IMAGE_EXTENSIONS.contains(&ext.as_str()) && !layer.broken && layer.data.is_some()
}

/// The shapes on the reference `layer`, on the page; fails with what makes its image
/// unfit.
pub fn detect_layer(layer: &Layer) -> Result<Shapes, Problem> {
    if !can_detect(layer) {
        return Err(Problem::NotImage);
    }
    let data = layer.data.as_deref().ok_or(Problem::NotImage)?;
    let img = image::load_from_memory(data)
        .map_err(|_| Problem::NotImage)?
        .to_luma8();
    // The layer's pixels may be the image's at another size.
    let k = [
        layer.size_px[0] as f32 / img.width().max(1) as f32,
        layer.size_px[1] as f32 / img.height().max(1) as f32,
    ];
    let mm = [
        layer.transform.scale[0].abs() * k[0],
        layer.transform.scale[1].abs() * k[1],
    ];
    let px_per_mm = 1.0 / mm[0].max(mm[1]).max(1e-6);
    let found = detect(&img, px_per_mm)?;
    let m = layer.affine();
    let rotation = layer.transform.rotation_deg;
    let place = |f: &Found| {
        let center = m.apply([f.center[0] * k[0], f.center[1] * k[1]]);
        match f.fit {
            Fit::Ellipse { size } => {
                let size = [size[0] * mm[0], size[1] * mm[1]];
                // Round on the image, round on the page.
                let size = if size_close(size[0], size[1]) {
                    [(size[0] + size[1]) / 2.0; 2]
                } else {
                    size
                };
                Placed::Ellipse {
                    center,
                    size,
                    rotation,
                }
            }
            Fit::Rect { size, radius } => Placed::Rect {
                center,
                size: [size[0] * mm[0], size[1] * mm[1]],
                rotation,
                radius: radius * mm[0].min(mm[1]),
            },
        }
    };
    Ok(Shapes {
        outline: found.outline.as_ref().map(place),
        groups: group(found.holes.iter().map(place).collect()),
        unrecognized: found.unrecognized,
    })
}

/// Whether two lengths in mm are the same within [GROUP_TOLERANCE], or 0.5 mm.
fn size_close(a: f32, b: f32) -> bool {
    (a - b).abs() <= (GROUP_TOLERANCE * a.max(b)).max(0.5)
}

/// Holes in groups of the same kind (circle, ellipse or rectangle) and size, the largest
/// first; each hole of a group gets the group's average size (and corner radius).
pub fn group(mut holes: Vec<Placed>) -> Vec<Vec<Placed>> {
    let kind = |p: &Placed| match p {
        _ if p.is_circle() => 0,
        Placed::Ellipse { .. } => 1,
        Placed::Rect { .. } => 2,
    };
    let area = |p: &Placed| p.size()[0] * p.size()[1];
    holes.sort_by(|a, b| kind(a).cmp(&kind(b)).then(area(b).total_cmp(&area(a))));
    let mut groups: Vec<Vec<Placed>> = Vec::new();
    for h in holes {
        match groups.last_mut() {
            Some(g)
                if kind(&g[0]) == kind(&h)
                    && size_close(g[0].size()[0], h.size()[0])
                    && size_close(g[0].size()[1], h.size()[1]) =>
            {
                g.push(h)
            }
            _ => groups.push(vec![h]),
        }
    }
    for g in &mut groups {
        let n = g.len() as f32;
        let mean = |i: usize| g.iter().map(|p| p.size()[i]).sum::<f32>() / n;
        let size = [mean(0), mean(1)];
        let radius = g
            .iter()
            .map(|p| match p {
                Placed::Rect { radius, .. } => *radius,
                Placed::Ellipse { .. } => 0.0,
            })
            .sum::<f32>()
            / n;
        for p in g.iter_mut() {
            p.set_size(size);
            if let Placed::Rect { radius: r, .. } = p {
                *r = radius;
            }
        }
    }
    groups.sort_by(|a, b| area(&b[0]).total_cmp(&area(&a[0])));
    groups
}

/// A region of pixels of one tone, joined side by side.
#[derive(Clone, Copy, Debug)]
struct Region {
    /// Of the panel's tone.
    fg: bool,
    /// Its pixels.
    n: usize,
    /// Its box, in pixels (left, top, right, bottom, inclusive).
    bbox: [usize; 4],
    /// It reaches the image's edge.
    border: bool,
}

impl Region {
    fn box_area(&self) -> usize {
        (self.bbox[2] - self.bbox[0] + 1) * (self.bbox[3] - self.bbox[1] + 1)
    }

    /// Whether its box lies within `b`.
    fn within(&self, b: [usize; 4]) -> bool {
        self.bbox[0] >= b[0] && self.bbox[1] >= b[1] && self.bbox[2] <= b[2] && self.bbox[3] <= b[3]
    }
}

/// Otsu's threshold of the image's tones (pixels at or below it are dark) and how well it
/// splits them: the part of their variance it explains, 0 to 1.
fn otsu(px: &[u8]) -> (u8, f32) {
    let mut hist = [0u64; 256];
    for &v in px {
        hist[v as usize] += 1;
    }
    let total = px.len() as f64;
    let sum: f64 = (0..256).map(|i| i as f64 * hist[i] as f64).sum();
    let mean = sum / total;
    let var: f64 = (0..256)
        .map(|i| hist[i] as f64 * (i as f64 - mean).powi(2))
        .sum::<f64>()
        / total;
    let (mut best, mut best_t) = (0.0, 0u8);
    let (mut w0, mut sum0) = (0.0, 0.0);
    for (t, &count) in hist.iter().enumerate() {
        w0 += count as f64;
        sum0 += t as f64 * count as f64;
        let w1 = total - w0;
        if w0 == 0.0 || w1 == 0.0 {
            continue;
        }
        let (m0, m1) = (sum0 / w0, (sum - sum0) / w1);
        let between = w0 * w1 * (m0 - m1).powi(2) / (total * total);
        if between > best {
            best = between;
            best_t = t as u8;
        }
    }
    let separability = if var > 0.0 { best / var } else { 0.0 };
    (best_t, separability as f32)
}

/// Labels the regions of both tones of `fg`, joined by their sides: each pixel's region
/// index, and the regions.
fn regions(fg: &[bool], w: usize, h: usize) -> (Vec<u32>, Vec<Region>) {
    let mut label = vec![u32::MAX; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if label[start] != u32::MAX {
            continue;
        }
        let id = out.len() as u32;
        let tone = fg[start];
        let mut r = Region {
            fg: tone,
            n: 0,
            bbox: [usize::MAX, usize::MAX, 0, 0],
            border: false,
        };
        label[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            r.n += 1;
            r.bbox = [
                r.bbox[0].min(x),
                r.bbox[1].min(y),
                r.bbox[2].max(x),
                r.bbox[3].max(y),
            ];
            r.border |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            let mut visit = |j: usize| {
                if label[j] == u32::MAX && fg[j] == tone {
                    label[j] = id;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if y + 1 < h {
                visit(i + w);
            }
        }
        out.push(r);
    }
    (label, out)
}

/// The ellipse or rounded rectangle that best covers the pixels of box `b` for which
/// `inside` holds, with its center, in pixels; `None` when neither covers them closely.
fn fit(b: [usize; 4], inside: impl Fn(usize, usize) -> bool) -> Option<Found> {
    let (w, h) = ((b[2] - b[0] + 1) as f32, (b[3] - b[1] + 1) as f32);
    let center = [b[0] as f32 + w / 2.0, b[1] as f32 + h / 2.0];
    let mut n = 0usize;
    for y in b[1]..=b[3] {
        for x in b[0]..=b[2] {
            n += inside(x, y) as usize;
        }
    }
    // The corner radius of the rounded rectangle of this area.
    let radius = ((w * h - n as f32).max(0.0) / (4.0 - PI))
        .sqrt()
        .min(w.min(h) / 2.0);
    let (hw, hh) = (w / 2.0, h / 2.0);
    let in_ellipse = |dx: f32, dy: f32| (dx / hw).powi(2) + (dy / hh).powi(2) <= 1.0;
    let in_rect = |dx: f32, dy: f32| {
        let (qx, qy) = (dx - (hw - radius), dy - (hh - radius));
        qx <= 0.0 || qy <= 0.0 || qx * qx + qy * qy <= radius * radius
    };
    let (mut miss_ellipse, mut miss_rect) = (0usize, 0usize);
    for y in b[1]..=b[3] {
        for x in b[0]..=b[2] {
            let dx = (x as f32 + 0.5 - center[0]).abs();
            let dy = (y as f32 + 0.5 - center[1]).abs();
            let is = inside(x, y);
            miss_ellipse += (in_ellipse(dx, dy) != is) as usize;
            miss_rect += (in_rect(dx, dy) != is) as usize;
        }
    }
    // Pixels along the edge may fall either side.
    let tolerance = FIT_TOLERANCE * n as f32 + (w + h);
    // A square with fully rounded corners is a circle.
    let round = (w - h).abs() <= (0.03 * w.max(h)).max(1.5);
    let fit = if miss_ellipse <= miss_rect || (round && radius >= 0.4 * w.min(h)) {
        (miss_ellipse as f32 <= tolerance).then(|| {
            let size = if round { [(w + h) / 2.0; 2] } else { [w, h] };
            Fit::Ellipse { size }
        })
    } else {
        (miss_rect as f32 <= tolerance).then_some(Fit::Rect {
            size: [w, h],
            radius: if radius < 1.0 { 0.0 } else { radius },
        })
    };
    fit.map(|fit| Found { center, fit })
}

/// How many pixels of the panel's tone follow (`x`, `y`) going right: the width of a
/// line there.
fn run_right(fg: &[bool], w: usize, x: usize, y: usize) -> usize {
    (x..w).take_while(|&x| fg[y * w + x]).count()
}

/// Grows a fit by `d` pixels across (a line drawing's line width).
fn grow(mut f: Found, d: f32) -> Found {
    match &mut f.fit {
        Fit::Ellipse { size } => *size = [size[0] + d, size[1] + d],
        Fit::Rect { size, radius } => {
            *size = [size[0] + d, size[1] + d];
            if *radius > 0.0 {
                *radius += d / 2.0;
            }
        }
    }
    f
}

/// The shapes on a grayscale image at `px_per_mm`, in pixels; fails with what makes it
/// unfit (see the module's description).
pub fn detect(img: &GrayImage, px_per_mm: f32) -> Result<Detection, Problem> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w.min(h) < MIN_SIDE {
        return Err(Problem::TooSmall);
    }
    if px_per_mm < MIN_PX_PER_MM {
        return Err(Problem::LowResolution { px_per_mm });
    }
    let px = img.as_raw();
    let (t, separability) = otsu(px);
    if separability < MIN_SEPARABILITY {
        return Err(Problem::LowContrast);
    }
    // The background is the tone of most of the edges.
    let edge: Vec<usize> = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((1..h - 1).flat_map(|y| [y * w, y * w + w - 1]))
        .collect();
    let dark_edge = edge.iter().filter(|&&i| px[i] <= t).count();
    let bg_dark = dark_edge * 2 > edge.len();
    let agree = if bg_dark {
        dark_edge
    } else {
        edge.len() - dark_edge
    };
    if (agree as f32) < MIN_BORDER_AGREEMENT * edge.len() as f32 {
        return Err(Problem::Cropped);
    }
    let fg: Vec<bool> = px.iter().map(|&v| (v <= t) != bg_dark).collect();
    let (label, regions) = regions(&fg, w, h);
    let min_panel = (MIN_PANEL_AREA * (w * h) as f32) as usize;
    let panel = regions
        .iter()
        .filter(|r| r.fg)
        .max_by_key(|r| r.n)
        .filter(|r| r.box_area() >= min_panel)
        .ok_or(Problem::NoPanel)?;
    let solid = panel.n as f32 >= SOLID_FILL * panel.box_area() as f32;
    // Background regions the panel closes in: holes, and a drawing's inside.
    let mut closed: Vec<(usize, &Region)> = regions
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.fg && !r.border && r.within(panel.bbox))
        .collect();
    // In a drawing, the panel's inside is the largest closed region.
    let inside = if solid {
        None
    } else {
        closed.sort_by_key(|(_, r)| std::cmp::Reverse(r.n));
        let first = closed.first().copied();
        Some(
            first
                .filter(|(_, r)| r.box_area() >= min_panel)
                .ok_or(Problem::NoPanel)?,
        )
    };
    let outside = |i: usize| {
        let r = &regions[label[i] as usize];
        !r.fg && r.border
    };
    let line_width = |r: &Region| {
        let (x, y) = (r.bbox[2] + 1, (r.bbox[1] + r.bbox[3]) / 2);
        if solid || x >= w {
            0.0
        } else {
            run_right(&fg, w, x, y) as f32
        }
    };
    let mut out = Detection::default();
    let outline_box = inside.map_or(panel.bbox, |(_, r)| r.bbox);
    out.outline = fit(outline_box, |x, y| !outside(y * w + x));
    if let (Some(o), Some((_, r))) = (&mut out.outline, inside) {
        *o = grow(*o, line_width(r));
    }
    let min_hole = (MIN_HOLE_MM * px_per_mm).max(4.0) as usize;
    for (i, r) in closed {
        if inside.is_some_and(|(j, _)| j == i) {
            continue;
        }
        let b = r.bbox;
        if (b[2] - b[0] + 1).max(b[3] - b[1] + 1) < min_hole || !r.within(outline_box) {
            continue;
        }
        match fit(b, |x, y| label[y * w + x] == i as u32) {
            Some(f) => out.holes.push(grow(f, line_width(r))),
            None => out.unrecognized += 1,
        }
    }
    Ok(out)
}

/// A PNG of a dark plate with holes (see the tests' `plate`), for other modules' tests.
#[cfg(test)]
pub(crate) fn sample_plate_png() -> Vec<u8> {
    let mut png = Vec::new();
    tests::plate()
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: u8 = 20;
    const LIGHT: u8 = 235;

    /// A light image of `w` × `h`, dark where `paint` says.
    fn image(w: u32, h: u32, paint: impl Fn(f32, f32) -> bool) -> GrayImage {
        GrayImage::from_fn(w, h, |x, y| {
            let dark = paint(x as f32 + 0.5, y as f32 + 0.5);
            image::Luma([if dark { DARK } else { LIGHT }])
        })
    }

    fn in_circle(x: f32, y: f32, c: P2, d: f32) -> bool {
        (x - c[0]).powi(2) + (y - c[1]).powi(2) <= (d / 2.0).powi(2)
    }

    fn in_rect(x: f32, y: f32, b: [f32; 4]) -> bool {
        x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
    }

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// A dark plate (500 × 300 px, from 50, 50) with round holes of 60, 60 and 20 px and
    /// an 80 × 40 px slot, on white.
    pub(super) fn plate() -> GrayImage {
        image(600, 400, |x, y| {
            in_rect(x, y, [50.0, 50.0, 550.0, 350.0])
                && !in_circle(x, y, [150.0, 150.0], 60.0)
                && !in_circle(x, y, [300.0, 150.0], 60.0)
                && !in_circle(x, y, [450.0, 280.0], 20.0)
                && !in_rect(x, y, [160.0, 240.0, 240.0, 280.0])
        })
    }

    #[test]
    fn a_solid_plate_gives_its_outline_and_holes() {
        let found = detect(&plate(), 4.0).unwrap();
        let o = found.outline.unwrap();
        assert!(close(o.center[0], 300.0, 1.0) && close(o.center[1], 200.0, 1.0));
        match o.fit {
            Fit::Rect { size, radius } => {
                assert!(close(size[0], 500.0, 2.0) && close(size[1], 300.0, 2.0));
                assert_eq!(radius, 0.0);
            }
            f => panic!("{f:?}"),
        }
        assert_eq!(found.holes.len(), 4);
        assert_eq!(found.unrecognized, 0);
        let circles: Vec<_> = (found.holes.iter())
            .filter_map(|h| match h.fit {
                Fit::Ellipse { size } if size[0] == size[1] => Some((h.center, size[0])),
                _ => None,
            })
            .collect();
        assert_eq!(circles.len(), 3);
        assert!(circles.iter().any(|(c, d)| close(c[0], 300.0, 1.0)
            && close(c[1], 150.0, 1.0)
            && close(*d, 60.0, 2.0)));
        assert!(found.holes.iter().any(|h| matches!(h.fit,
            Fit::Rect { size, .. } if close(size[0], 80.0, 2.0) && close(size[1], 40.0, 2.0))));
    }

    #[test]
    fn a_light_plate_on_dark_is_read_the_same() {
        let mut img = plate();
        for p in img.pixels_mut() {
            p.0[0] = 255 - p.0[0];
        }
        let found = detect(&img, 4.0).unwrap();
        assert!(found.outline.is_some());
        assert_eq!(found.holes.len(), 4);
    }

    #[test]
    fn a_line_drawing_gives_shapes_along_its_lines() {
        // Lines 3 px wide: a 500 × 300 rectangle and a circle of 80 px, along their middle.
        let line = |x: f32, y: f32| {
            let outer = in_rect(x, y, [48.5, 48.5, 551.5, 351.5])
                && !in_rect(x, y, [51.5, 51.5, 548.5, 348.5]);
            let circle =
                in_circle(x, y, [200.0, 200.0], 83.0) && !in_circle(x, y, [200.0, 200.0], 77.0);
            outer || circle
        };
        let found = detect(&image(600, 400, line), 4.0).unwrap();
        match found.outline.unwrap().fit {
            Fit::Rect { size, .. } => {
                assert!(
                    close(size[0], 500.0, 3.0) && close(size[1], 300.0, 3.0),
                    "{size:?}"
                );
            }
            f => panic!("{f:?}"),
        }
        assert_eq!(found.holes.len(), 1);
        match found.holes[0].fit {
            Fit::Ellipse { size } => assert!(close(size[0], 80.0, 3.0), "{size:?}"),
            f => panic!("{f:?}"),
        }
    }

    #[test]
    fn text_and_dust_are_left_out() {
        // A ring-shaped "O" too small to be a hole, and a cross no shape fits.
        let img = image(600, 400, |x, y| {
            let o = in_circle(x, y, [100.0, 100.0], 6.0) && !in_circle(x, y, [100.0, 100.0], 3.0);
            let cross = in_rect(x, y, [280.0, 180.0, 320.0, 190.0])
                || in_rect(x, y, [295.0, 160.0, 305.0, 220.0]);
            in_rect(x, y, [50.0, 50.0, 550.0, 350.0]) && !o && !cross
        });
        let found = detect(&img, 4.0).unwrap();
        assert!(found.holes.is_empty());
        assert_eq!(found.unrecognized, 1);
    }

    #[test]
    fn unfit_images_are_refused_before_detecting() {
        assert_eq!(
            detect(&image(100, 100, |_, _| false), 4.0),
            Err(Problem::TooSmall)
        );
        assert_eq!(
            detect(&plate(), 1.0),
            Err(Problem::LowResolution { px_per_mm: 1.0 })
        );
        // A soft gradient: no two tones.
        let gradient = GrayImage::from_fn(400, 300, |x, _| image::Luma([(x * 255 / 400) as u8]));
        assert_eq!(detect(&gradient, 4.0), Err(Problem::LowContrast));
        // The plate runs off the image on the left and right.
        let cropped = image(600, 400, |x, y| in_rect(x, y, [0.0, 50.0, 600.0, 350.0]));
        assert_eq!(detect(&cropped, 4.0), Err(Problem::Cropped));
        // Only a speck.
        let speck = image(600, 400, |x, y| in_circle(x, y, [300.0, 200.0], 10.0));
        assert_eq!(detect(&speck, 4.0), Err(Problem::NoPanel));
    }

    /// Prints what is found on the image at `DETECT_IMAGE`, at `DETECT_PX_PER_MM` (8 by
    /// default), and how well its tones split: to try images while tuning.
    #[test]
    #[ignore]
    fn detect_preview() {
        let Ok(path) = std::env::var("DETECT_IMAGE") else {
            return;
        };
        let ppm: f32 = std::env::var("DETECT_PX_PER_MM")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8.0);
        let img = image::open(&path).unwrap().to_luma8();
        println!("separability {:.3}", otsu(img.as_raw()).1);
        match detect(&img, ppm) {
            Ok(d) => {
                let mm = |f: &Found| {
                    let s = match f.fit {
                        Fit::Ellipse { size } | Fit::Rect { size, .. } => size,
                    };
                    let kind = match f.fit {
                        Fit::Ellipse { .. } => "ellipse".to_owned(),
                        Fit::Rect { radius, .. } => format!("rect r={:.2}", radius / ppm),
                    };
                    format!(
                        "{kind} at ({:.2}, {:.2}) {:.2} x {:.2} mm",
                        f.center[0] / ppm,
                        f.center[1] / ppm,
                        s[0] / ppm,
                        s[1] / ppm
                    )
                };
                println!("outline: {:?}", d.outline.as_ref().map(mm));
                for h in &d.holes {
                    println!("hole: {}", mm(h));
                }
                println!("unrecognized: {}", d.unrecognized);
            }
            Err(p) => println!("{p:?}"),
        }
    }

    /// A reference layer of `png`, `size_px` on the page at `mm_per_px`, centered on
    /// (100, 100).
    fn reference(source: &str, png: Vec<u8>, size_px: [u32; 2], mm_per_px: f32) -> Layer {
        let mut l = Layer::new(1, "ref".into(), source.into());
        l.size_px = size_px;
        l.data = Some(std::sync::Arc::new(png));
        l.transform.center = [100.0, 100.0];
        l.transform.scale = [mm_per_px; 2];
        l
    }

    #[test]
    fn shapes_are_placed_where_the_reference_lies_on_the_page() {
        // The plate's 600 × 400 px image at 0.25 mm per pixel, or shown at twice its
        // pixels (a shrunk JPEG) at half that: the same place on the page.
        for (size_px, mm) in [([600, 400], 0.25), ([1200, 800], 0.125)] {
            let shapes =
                detect_layer(&reference("plate.png", sample_plate_png(), size_px, mm)).unwrap();
            match shapes.outline.unwrap() {
                Placed::Rect { center, size, .. } => {
                    assert!(close(center[0], 100.0, 0.3) && close(center[1], 100.0, 0.3));
                    assert!(close(size[0], 125.0, 0.5) && close(size[1], 75.0, 0.5));
                }
                p => panic!("{p:?}"),
            }
            // The 60 px holes: 15 mm, 25 mm above the middle, ±37.5 mm and 0 across.
            let big = &shapes.groups[0];
            assert_eq!(big.len(), 2);
            assert!(big.iter().all(Placed::is_circle));
            assert!(big.iter().all(|p| close(p.size()[0], 15.0, 0.5)));
            assert!(
                big.iter()
                    .any(|p| matches!(p, Placed::Ellipse { center, .. }
                if close(center[0], 100.0, 0.3) && close(center[1], 87.5, 0.3)))
            );
            assert_eq!(shapes.groups.len(), 3);
            assert_eq!(shapes.unrecognized, 0);
        }
    }

    #[test]
    fn only_png_and_jpeg_references_are_read() {
        let png = || sample_plate_png();
        assert!(can_detect(&reference("a.PNG", png(), [600, 400], 0.25)));
        assert!(can_detect(&reference("a.jpeg", png(), [600, 400], 0.25)));
        let dxf = reference("a.dxf", png(), [600, 400], 0.25);
        assert!(!can_detect(&dxf));
        assert_eq!(detect_layer(&dxf), Err(Problem::NotImage));
        let mut broken = reference("a.png", png(), [600, 400], 0.25);
        broken.broken = true;
        assert!(!can_detect(&broken));
        // Not an image after all.
        let junk = reference("a.png", b"not a png".to_vec(), [600, 400], 0.25);
        assert_eq!(detect_layer(&junk), Err(Problem::NotImage));
    }

    #[test]
    fn every_problem_says_what_to_do() {
        let problems = [
            Problem::NotImage,
            Problem::TooSmall,
            Problem::LowResolution { px_per_mm: 1.25 },
            Problem::LowContrast,
            Problem::Cropped,
            Problem::NoPanel,
        ];
        for p in problems {
            let text = p.text();
            assert!(text.len() > 20 && !text.contains('{'), "{p:?}: {text}");
        }
        assert!(
            Problem::LowResolution { px_per_mm: 1.25 }
                .text()
                .contains("1.2")
        );
        assert!(Problem::TooSmall.text().contains("200"));
    }

    #[test]
    fn ellipses_and_rounded_rectangles_are_told_from_circles() {
        let img = image(600, 400, |x, y| {
            let slot = |x: f32, y: f32| {
                // 120 × 60 px with corners of 15 px.
                let (dx, dy) = ((x - 200.0).abs() - 45.0, (y - 200.0).abs() - 15.0);
                dx <= 0.0 || dy <= 0.0 || dx * dx + dy * dy <= 225.0
            };
            let ellipse = ((x - 420.0) / 50.0).powi(2) + ((y - 200.0) / 25.0).powi(2) <= 1.0;
            in_rect(x, y, [50.0, 50.0, 550.0, 350.0])
                && !(in_rect(x, y, [140.0, 170.0, 260.0, 230.0]) && slot(x, y))
                && !ellipse
        });
        let found = detect(&img, 4.0).unwrap();
        assert_eq!(found.holes.len(), 2, "{found:?}");
        assert!(found.holes.iter().any(|h| matches!(h.fit,
            Fit::Rect { size, radius } if close(size[0], 120.0, 2.0) && close(radius, 15.0, 3.0))));
        assert!(found.holes.iter().any(|h| matches!(h.fit,
            Fit::Ellipse { size } if close(size[0], 100.0, 2.0) && close(size[1], 50.0, 2.0))));
        // An ellipse groups apart from circles, and keeps its size on the page.
        let e = Placed::Ellipse {
            center: [0.0; 2],
            size: [10.0, 5.0],
            rotation: 0.0,
        };
        assert!(!e.is_circle());
        assert_eq!(group(vec![e, e]).len(), 1);
    }

    #[test]
    fn holes_are_grouped_by_kind_and_size() {
        let c = |d: f32| Placed::Ellipse {
            center: [0.0; 2],
            size: [d, d],
            rotation: 0.0,
        };
        let r = Placed::Rect {
            center: [0.0; 2],
            size: [24.0, 13.0],
            rotation: 0.0,
            radius: 0.0,
        };
        let groups = group(vec![c(28.7), c(3.7), c(28.9), r, c(7.9), c(3.9), c(28.6)]);
        let sizes: Vec<(usize, f32)> = groups.iter().map(|g| (g.len(), g[0].size()[0])).collect();
        assert_eq!(sizes.len(), 4);
        assert_eq!(sizes[0].0, 3);
        assert!(close(sizes[0].1, 28.733, 0.01));
        assert!(groups[0].iter().all(|p| p.size() == groups[0][0].size()));
        assert_eq!(sizes[1], (1, 24.0));
        assert_eq!(sizes[2].0, 1);
        assert_eq!(sizes[3].0, 2);
    }
}
