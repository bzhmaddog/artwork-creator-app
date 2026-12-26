//! **Fix perspective**: a reference photographed at an angle, redrawn as seen from straight
//! above, by four points on it that make a rectangle (the panel's corners, or the centers of
//! four of its holes) and that rectangle's real size. The template
//! keeps the photo as it is, and what corrects it ([Perspective]): the corrected image is
//! drawn again from the photo when the template is opened.

use std::io::Cursor;
use std::sync::Arc;

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use super::tilt::{evenly_spaced, line_of};
use crate::document::{Homography, Layer, P2};

/// The largest side of a corrected image, in pixels: as a reference's when loaded.
const MAX_SIDE: f64 = 4096.0;
/// The farthest part of the photo kept, by how small it shows next to the corners' middle: a
/// quarter as large, stretched four times to correct it.
const FARTHEST: f64 = 0.25;
/// The part of a side left out at each end when its line is fitted: a rounded corner.
const SIDE_ENDS: f64 = 0.1;
/// The least and most the panel's sides are from parallel (see [skew]) for its perspective to be
/// offered to be fixed, in degrees. The least is about 1.3 mm across 300 mm: scans are within
/// 0.15, and up to 0.3 the panel's tilt is clear, so that one or the other is asked about. Past
/// the most, the panel is made that way.
const OFFERED_DEG: std::ops::RangeInclusive<f32> = 0.25..=20.0;
/// The least a lens bends the panel's sides (see [Lens]) for that alone to tell a photo, whose
/// perspective is offered to be fixed: a scan's aren't bent.
const PHOTO_BENT: f64 = 0.004;
/// The smallest hole a corner goes to the center of, as a part of the image's larger side: a
/// photo's size is a guess, so specks on the panel may be found as holes.
const SMALLEST_HOLE: f32 = 0.008;
/// The strongest bending of straight lines by a lens that is corrected, either way (see
/// [Lens]): a phone's is about 0.015.
const MOST_BENT: f64 = 0.06;
/// The bending is corrected when the panel's sides are then this much straighter: their
/// points' squared distances from a line, as a part of what they were. A phone's photos are at
/// 0.3 to 0.8, scans at 1.
const STRAIGHTER: f64 = 0.85;
/// The part of a side left out at each end when its bending is measured: less than for its line
/// ([SIDE_ENDS]), as it is bent the most there.
const BOW_ENDS: f64 = 0.07;
/// How far from its line a side's point counts, as a part of its length: past it, a notch.
const BOW_REACH: f64 = 0.004;
/// How far from a side its points may be, as a part of its length.
const SIDE_REACH: f64 = 0.06;

/// What corrects a photo taken at an angle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Perspective {
    /// The rectangle's corners on the photo, as parts of its width and height: the ones shown
    /// top left, top right, bottom right then bottom left once corrected (so a photo of the
    /// back, mirrored, has them the other way around).
    pub corners: [P2; 4],
    /// The rectangle's real width and height in mm.
    pub size: P2,
    /// How much the photo's lens bends straight lines (see [Lens]), which is corrected first.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lens: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// How a photo's lens bends straight lines: a point at `r` from the photo's middle, 1 at its
/// corners, would be at `r + bend * r^3` without it. Above 0, straight lines bulge outward, as a
/// phone's wide lens makes them.
#[derive(Clone, Copy)]
struct Lens {
    middle: [f64; 2],
    radius: f64,
    bend: f64,
}

impl Lens {
    fn new(photo: [u32; 2], bend: f64) -> Self {
        let middle = photo.map(|v| f64::from(v) / 2.0);
        Self {
            middle,
            radius: middle[0].hypot(middle[1]),
            bend,
        }
    }

    fn scaled(&self, p: [f64; 2], k: f64) -> [f64; 2] {
        [0, 1].map(|i| self.middle[i] + (p[i] - self.middle[i]) * k)
    }

    fn away(&self, p: [f64; 2]) -> f64 {
        (p[0] - self.middle[0]).hypot(p[1] - self.middle[1]) / self.radius
    }

    /// Where the photo's point `p` would be without the lens' bending.
    fn straight(&self, p: [f64; 2]) -> [f64; 2] {
        self.scaled(p, 1.0 + self.bend * self.away(p).powi(2))
    }

    /// The photo's point that would be at `p` without it.
    fn bent(&self, p: [f64; 2]) -> [f64; 2] {
        // Far outside the photo, as at its reach: only its edge is drawn there.
        let to = self.away(p);
        if self.bend == 0.0 || to < 1e-9 {
            return p;
        }
        let aim = to.min(1.5);
        let mut r = aim;
        for _ in 0..4 {
            r -= (r + self.bend * r.powi(3) - aim) / (1.0 + 3.0 * self.bend * r * r);
        }
        self.scaled(p, r / aim)
    }
}

/// Which way the corners `q` turn, 1 or -1; none when they make no convex shape.
fn turning(q: &[P2; 4]) -> Option<f64> {
    let q = q.map(|p| p.map(f64::from));
    let mut sign = 0.0;
    for i in 0..4 {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let cross = u[0] * v[1] - u[1] * v[0];
        // Under about half a degree, three corners are in line.
        let least = 0.01 * u[0].hypot(u[1]) * v[0].hypot(v[1]);
        if !cross.is_finite() || cross.abs() <= least || cross * sign < 0.0 {
            return None;
        }
        sign = cross.signum();
    }
    Some(sign)
}

/// Whether a panel can have these corners on the page: top left, top right, bottom right
/// then bottom left, convex.
pub fn are_corners(q: &[P2; 4]) -> bool {
    turning(q) == Some(1.0)
}

/// Where the corrected image's pixels are.
struct Plan {
    px_per_mm: f64,
    size_px: [u32; 2],
    /// The panel's top-left corner, in pixels.
    panel: [f64; 2],
    /// From the corrected image's pixels to the photo's, its lens' bending corrected.
    to_photo: Homography,
    lens: Lens,
}

/// The plan of the image `p` corrects a photo of `photo` pixels into; none when it can't be.
/// The same for the same photo, always: a template saves the size of the whole image.
fn plan(photo: [u32; 2], p: &Perspective) -> Option<Plan> {
    let [w, h] = p.size.map(f64::from);
    let on_photo = p
        .corners
        .map(|c| [c[0] * photo[0] as f32, c[1] * photo[1] as f32]);
    turning(&on_photo)?;
    let bend = f64::from(p.lens);
    if !(-MOST_BENT..=MOST_BENT).contains(&bend) {
        return None;
    }
    let lens = Lens::new(photo, bend);
    let on_photo = on_photo.map(|c| lens.straight(c.map(f64::from)).map(|v| v as f32));
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let to_photo = Homography::unit_square_to(on_photo);
    let back = to_photo.inverse()?.m;
    let depth = |[x, y]: [f64; 2]| back[6] * x + back[7] * y + back[8];
    let middle = on_photo.iter().fold([0.0; 2], |m, c| {
        [m[0] + f64::from(c[0]) / 4.0, m[1] + f64::from(c[1]) / 4.0]
    });
    // The whole photo, but what is so far away that it would be stretched over the rest.
    let near = depth(middle);
    let far = |p| depth(p) / near - FARTHEST;
    let [pw, ph] = photo.map(f64::from);
    // Its corners, and the middles of its sides, which are bent.
    let around = [
        [0.0, 0.0],
        [0.5, 0.0],
        [1.0, 0.0],
        [1.0, 0.5],
        [1.0, 1.0],
        [0.5, 1.0],
    ];
    let around = around.into_iter().chain([[0.0, 1.0], [0.0, 0.5]]);
    let around: Vec<_> = (around.map(|[x, y]| lens.straight([x * pw, y * ph]))).collect();
    let (mut lo, mut hi) = ([0.0_f64; 2], [w, h]);
    let mut reach = |p: [f64; 2]| {
        let d = depth(p);
        let at = [
            (back[0] * p[0] + back[1] * p[1] + back[2]) / d * w,
            (back[3] * p[0] + back[4] * p[1] + back[5]) / d * h,
        ];
        for i in 0..2 {
            lo[i] = lo[i].min(at[i]);
            hi[i] = hi[i].max(at[i]);
        }
    };
    for i in 0..around.len() {
        let (p, q) = (around[i], around[(i + 1) % around.len()]);
        let (a, b) = (far(p), far(q));
        if a >= 0.0 {
            reach(p);
        }
        // Where the photo's edge goes too far.
        if (a >= 0.0) != (b >= 0.0) {
            let t = a / (a - b);
            reach([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    // As sharp as the photo where it is sharpest.
    let side = |a: usize, b: usize| {
        let (a, b) = (on_photo[a], on_photo[b]);
        f64::from((a[0] - b[0]).hypot(a[1] - b[1]))
    };
    let px_per_mm = (side(0, 1).max(side(3, 2)) / w).max(side(1, 2).max(side(0, 3)) / h);
    let px_per_mm = px_per_mm.min(MAX_SIDE / (hi[0] - lo[0]).max(hi[1] - lo[1]));
    let size_px = [0, 1].map(|i| ((hi[i] - lo[i]) * px_per_mm).round().max(1.0) as u32);
    let panel = lo.map(|v| -v * px_per_mm);
    let to_unit = Homography {
        m: [
            1.0 / (w * px_per_mm),
            0.0,
            -panel[0] / (w * px_per_mm),
            0.0,
            1.0 / (h * px_per_mm),
            -panel[1] / (h * px_per_mm),
            0.0,
            0.0,
            1.0,
        ],
    };
    Some(Plan {
        px_per_mm,
        size_px,
        panel,
        to_photo: to_unit.then(to_photo),
        lens,
    })
}

/// The photo `img` as `plan` says, its rows shared between the processor's cores. Past the
/// photo's edges, as at its edge.
fn redrawn(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let [w, h] = plan.size_px;
    let mut out = RgbaImage::new(w, h);
    let m = plan.to_photo.m;
    let last = [img.width() - 1, img.height() - 1];
    let pixel = |x: u32, y: u32| -> [u8; 4] {
        let (x, y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let d = (m[6] * x + m[7] * y + m[8]).max(1e-9);
        let at = plan.lens.bent([
            (m[0] * x + m[1] * y + m[2]) / d,
            (m[3] * x + m[4] * y + m[5]) / d,
        ]);
        let at = [0, 1].map(|i| (at[i] - 0.5).clamp(0.0, f64::from(last[i])));
        let [x0, y0] = at.map(|v| v as u32);
        let (x1, y1) = ((x0 + 1).min(last[0]), (y0 + 1).min(last[1]));
        let (fx, fy) = (at[0] - f64::from(x0), at[1] - f64::from(y0));
        let [a, b, c, d] =
            [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| img.get_pixel(x, y).0);
        std::array::from_fn(|i| {
            let [a, b, c, d] = [a, b, c, d].map(|p| f64::from(p[i]));
            let (top, bottom) = (a + (b - a) * fx, c + (d - c) * fx);
            (top + (bottom - top) * fy).round() as u8
        })
    };
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let rows = (h as usize).div_ceil(cores);
    let row_bytes = w as usize * 4;
    std::thread::scope(|s| {
        for (part, bytes) in out.chunks_mut(rows * row_bytes).enumerate() {
            s.spawn(move || {
                for (row, bytes) in bytes.chunks_exact_mut(row_bytes).enumerate() {
                    let y = (part * rows + row) as u32;
                    for (x, to) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        *to = pixel(x as u32, y);
                    }
                }
            });
        }
    });
    out
}

/// The reference `layer` with the photo of its file corrected by `p`, upright, its panel's
/// middle where `middle` says on the page; none when it can't be.
fn rebuilt_at(layer: &Layer, p: Perspective, middle: P2) -> Option<Layer> {
    let photo = layer.photo.as_ref().or(layer.data.as_ref())?;
    let img = image::load_from_memory(photo).ok()?;
    let plan = plan([img.width(), img.height()], &p)?;
    let see_through = img.color().has_alpha();
    let out = redrawn(&img.into_rgba8(), &plan);
    let mut png = Vec::new();
    let mut to = Cursor::new(&mut png);
    if see_through {
        out.write_to(&mut to, image::ImageFormat::Png)
    } else {
        image::DynamicImage::ImageRgba8(out)
            .to_rgb8()
            .write_to(&mut to, image::ImageFormat::Png)
    }
    .ok()?;
    let mm = 1.0 / plan.px_per_mm;
    let mut l = layer.clone();
    l.photo = Some(photo.clone());
    l.perspective = Some(p);
    l.data = Some(Arc::new(png));
    l.size_px = plan.size_px;
    // Drawn from the image it had.
    (l.pixmap, l.preview, l.texture, l.fx) = (None, None, None, None);
    l.transform.scale = [mm as f32; 2];
    l.transform.rotation_deg = 0.0;
    (l.transform.flip_x, l.transform.flip_y) = (false, false);
    l.transform.center = [0, 1].map(|i| {
        let off = f64::from(plan.size_px[i]) / 2.0 - plan.panel[i];
        (f64::from(middle[i]) + off * mm - f64::from(p.size[i]) / 2.0) as f32
    });
    Some(l)
}

/// The `corrected` reference as it lies over the photo it was made from, to compare them: its
/// rectangle, of `size` mm, as large as the photo shows it at `corners`, in the same place.
pub fn over_photo(corrected: &Layer, corners: &[P2; 4], size: P2) -> Layer {
    let [w, h] = shown_size(corners);
    let k = (w * h / (size[0] * size[1])).sqrt();
    let middle = [0, 1].map(|i| corners.iter().map(|c| c[i]).sum::<f32>() / 4.0);
    let mut l = corrected.clone();
    let t = &mut l.transform;
    t.scale = t.scale.map(|v| v * k);
    t.center = [0, 1].map(|i| middle[i] + (t.center[i] - middle[i]) * k);
    l
}

/// The reference `layer` as its file gives it, corrected by `p`, as saved in its template.
pub fn rebuilt(layer: &Layer, p: Perspective) -> Option<Layer> {
    rebuilt_at(layer, p, layer.transform.center)
}

/// The reference `layer` corrected so that the panel whose corners it shows at `corners` on
/// the page (see [are_corners]) is `size` mm, upright, its middle staying where it is. A
/// reference corrected before is corrected further, from its photo.
pub fn corrected(layer: &Layer, corners: [P2; 4], size: P2) -> Option<Layer> {
    if !are_corners(&corners) {
        return None;
    }
    let to_image = layer.homography().inverse()?;
    // Where each is on the photo, and what is known of its lens.
    let on_image = corners.map(|c| to_image.apply(c));
    let (on_photo, [w, h], lens) = match &layer.perspective {
        Some(p) => {
            let size = photo_size(layer)?;
            let plan = plan(size, p)?;
            let on_photo = on_image.map(|c| {
                let c = plan.to_photo.apply(c).map(f64::from);
                plan.lens.bent(c).map(|v| v as f32)
            });
            (on_photo, size, p.lens)
        }
        None => {
            let ring = super::tilt::panel_ring(layer).unwrap_or_default();
            let bend = photo_ring(layer, &ring).map_or(0.0, |r| bend_of(&r, layer.size_px));
            (on_image, layer.size_px, bend as f32)
        }
    };
    let p = Perspective {
        corners: on_photo.map(|[x, y]| [x / w as f32, y / h as f32]),
        size,
        lens,
    };
    let middle = [0, 1].map(|i| corners.iter().map(|c| c[i]).sum::<f32>() / 4.0);
    rebuilt_at(layer, p, middle)
}

/// The pixel size of the photo of a corrected reference.
fn photo_size(layer: &Layer) -> Option<[u32; 2]> {
    let photo = layer.photo.as_deref()?;
    let reader = image::ImageReader::new(Cursor::new(photo)).with_guessed_format();
    reader.ok()?.into_dimensions().ok().map(<[u32; 2]>::from)
}

/// The size in mm of a corrected reference at which its panel has the real size given;
/// none for another.
pub fn true_size_mm(layer: &Layer) -> Option<P2> {
    let plan = plan(photo_size(layer)?, layer.perspective.as_ref()?)?;
    Some(plan.size_px.map(|v| (f64::from(v) / plan.px_per_mm) as f32))
}

/// Where the rectangle the reference `layer` was corrected by shows on the page, its corners in
/// the order [are_corners] takes, and its real size between them; none when it wasn't
/// corrected.
pub fn last_marks(layer: &Layer) -> Option<([P2; 4], P2)> {
    let p = layer.perspective.as_ref()?;
    let plan = plan(photo_size(layer)?, p)?;
    let [w, h] = p.size.map(|v| f64::from(v) * plan.px_per_mm);
    let [x, y] = plan.panel;
    let to_page = layer.homography();
    let mut q = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
        .map(|c| to_page.apply(c.map(|v| v as f32)));
    let mut size = p.size;
    // Mirrored or turned since.
    if turning(&q) == Some(-1.0) {
        q.swap(1, 3);
        size.swap(0, 1);
    }
    let first = (0..4).min_by(|a, b| (q[*a][0] + q[*a][1]).total_cmp(&(q[*b][0] + q[*b][1])))?;
    q.rotate_left(first);
    if first % 2 == 1 {
        size.swap(0, 1);
    }
    Some((q, size))
}

/// The size in mm of the panel with these corners on the page, as if it weren't seen at an
/// angle: the mean of its opposite sides.
pub fn shown_size(q: &[P2; 4]) -> P2 {
    let side = |a: usize, b: usize| (q[a][0] - q[b][0]).hypot(q[a][1] - q[b][1]);
    [
        (side(0, 1) + side(3, 2)) / 2.0,
        (side(1, 2) + side(0, 3)) / 2.0,
    ]
}

/// How far from parallel the panel's opposite sides are, in degrees: the larger of the two
/// pairs', 0 for one seen from straight above.
fn skew(q: &[P2; 4]) -> f32 {
    let angle = |a: usize, b: usize| (q[b][1] - q[a][1]).atan2(q[b][0] - q[a][0]).to_degrees();
    let apart = |a: f32, b: f32| ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs();
    apart(angle(0, 1), angle(3, 2)).max(apart(angle(1, 2), angle(0, 3)))
}

/// The corners of the panel found on the reference `layer`, on the page: where its four
/// sides would meet were its corners not rounded. None when no panel with four sides is
/// found.
pub fn panel_corners(layer: &Layer) -> Option<[P2; 4]> {
    corners_on(layer, &super::tilt::panel_ring(layer).ok()?)
}

/// The panel's edge `ring`, on the page, in pixels of the image of `layer`.
fn photo_ring(layer: &Layer, ring: &[P2]) -> Option<Vec<P2>> {
    let to_image = layer.homography().inverse()?;
    Some(ring.iter().map(|p| to_image.apply(*p)).collect())
}

/// The corners of the panel of edge `ring` on `layer`, on the page: where its sides meet
/// without the lens' bending, which would put them a little inside. A corrected reference has
/// none left.
fn corners_on(layer: &Layer, ring: &[P2]) -> Option<[P2; 4]> {
    if layer.perspective.is_some() {
        return corners_of(ring);
    }
    let (to_page, to_image) = (layer.homography(), layer.homography().inverse()?);
    let on_image = photo_ring(layer, ring)?;
    let lens = Lens::new(layer.size_px, bend_of(&on_image, layer.size_px));
    let page = |p: [f64; 2]| to_page.apply(p.map(|v| v as f32));
    let straight: Vec<P2> = (on_image.iter())
        .map(|p| page(lens.straight(p.map(f64::from))))
        .collect();
    let q = corners_of(&straight)?;
    Some(q.map(|c| page(lens.bent(to_image.apply(c).map(f64::from)))))
}

/// How much the lens of a photo of `photo` pixels bends straight lines (see [Lens]), by the four
/// sides of the panel of edge `ring` on it: what makes them straightest. 0 when it has no four
/// sides, or when that makes them hardly straighter: they aren't bent, or not by a lens.
fn bend_of(ring: &[P2], photo: [u32; 2]) -> f64 {
    let (Some(q), Some(points)) = (corners_of(ring), evenly_spaced(ring)) else {
        return 0.0;
    };
    let sides = [0, 1, 2, 3].map(|i| along_side(&points, q[i], q[(i + 1) % 4], BOW_ENDS));
    let straight = |side: &[P2], bend: f64| -> Vec<P2> {
        let lens = Lens::new(photo, bend);
        (side.iter())
            .map(|p| lens.straight(p.map(f64::from)).map(|v| v as f32))
            .collect()
    };
    let bow = |sides: &[Vec<P2>; 4], bend: f64| -> f64 {
        sides
            .iter()
            .map(|side| squares(&straight(side, bend)).0)
            .sum()
    };
    // Coarsely, then around the best.
    let (mut best, mut step) = (0.0, MOST_BENT / 12.0);
    for _ in 0..4 {
        let around = (-12..=12).map(|i| (best + f64::from(i) * step).clamp(-MOST_BENT, MOST_BENT));
        best = around
            .min_by(|a, b| bow(&sides, *a).total_cmp(&bow(&sides, *b)))
            .unwrap_or(0.0);
        step /= 8.0;
    }
    // How much straighter, without the notches: they stay as far whatever the bending.
    let sides = sides.map(|side| {
        let (_, on) = squares(&straight(&side, best));
        (side.into_iter().zip(on))
            .filter_map(|(p, on)| on.then_some(p))
            .collect::<Vec<_>>()
    });
    // At the end of what is looked for, it is something else.
    if best.abs() < MOST_BENT * 0.99 && bow(&sides, best) < bow(&sides, 0.0) * STRAIGHTER {
        best
    } else {
        0.0
    }
}

/// How bent a side of points `points` is: their squared distances from the line closest to them,
/// those of a notch counting as at [BOW_REACH]; and which ones aren't a notch's.
fn squares(points: &[P2]) -> (f64, Vec<bool>) {
    let mut on = vec![true; points.len()];
    let (Some(a), Some(b)) = (points.first(), points.last()) else {
        return (0.0, on);
    };
    let reach = f64::from((a[0] - b[0]).hypot(a[1] - b[1])) * BOW_REACH;
    let mut sum = 0.0;
    for _ in 0..3 {
        let kept: Vec<P2> = (points.iter().zip(&on))
            .filter_map(|(p, on)| on.then_some(*p))
            .collect();
        if kept.len() < points.len() / 2 {
            break;
        }
        let (at, angle) = line_of(&kept);
        let (sin, cos) = angle.sin_cos();
        let off =
            |p: &P2| ((f64::from(p[1]) - at[1]) * cos - (f64::from(p[0]) - at[0]) * sin).abs();
        sum = points.iter().map(|p| off(p).min(reach).powi(2)).sum();
        on = points.iter().map(|p| off(p) < reach).collect();
    }
    (sum, on)
}

/// The holes found on the reference `layer`, each by its center on the page and how far from it
/// a point is still in it: a corner dropped there goes to the center. None when no panel is
/// found.
pub fn holes(layer: &Layer) -> Vec<(P2, f32)> {
    use super::detect::Placed;
    let Ok(shapes) = super::detect::detect_layer_with(layer, &Default::default()) else {
        return Vec::new();
    };
    let hole = |p: &Placed| {
        let [w, h] = p.size();
        (p.center(), w.min(h) / 2.0)
    };
    let choices = shapes
        .choices
        .iter()
        .map(|c| hole(&c.options[c.default_pick()]));
    let [w, h] = layer.size_mm();
    let least = w.max(h) * SMALLEST_HOLE / 2.0;
    (shapes.groups.iter().flatten().map(hole))
        .chain(choices)
        .filter(|(_, reach)| *reach >= least)
        .collect()
}

/// What a reference just chosen may be asked about: how its panel lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lie {
    /// Its tilt, when clear (see `tilt::panel_tilt`).
    pub tilt: Option<f32>,
    /// Its corners on the page, when it is seen at an angle, or bent by a camera's lens.
    pub at_an_angle: Option<[P2; 4]>,
}

/// How the panel on the reference `layer` lies; nothing when none is found.
pub fn panel_lie(layer: &Layer) -> Lie {
    super::tilt::panel_ring(layer).map_or_else(|_| Lie::default(), |ring| lie_of(layer, &ring))
}

/// [panel_lie] of the panel of edge `ring`, on the page.
fn lie_of(layer: &Layer, ring: &[P2]) -> Lie {
    let bend = photo_ring(layer, ring).map_or(0.0, |r| bend_of(&r, layer.size_px));
    let photo = layer.perspective.is_none() && bend.abs() >= PHOTO_BENT;
    let offered = |q: &[P2; 4]| {
        let skew = skew(q);
        OFFERED_DEG.contains(&skew) || photo && skew < *OFFERED_DEG.end()
    };
    Lie {
        tilt: super::tilt::tilt_of(ring),
        at_an_angle: corners_on(layer, ring).filter(offered),
    }
}

/// [panel_corners] of the closed outline `ring`.
fn corners_of(ring: &[P2]) -> Option<[P2; 4]> {
    let points = evenly_spaced(ring)?;
    // The points farthest toward each corner, then the lines of the sides between them.
    let toward = |x: f32, y: f32| {
        let along = |p: &P2| p[0] * x + p[1] * y;
        (points.iter().copied()).max_by(|a, b| along(a).total_cmp(&along(b)))
    };
    let mut q = [
        toward(-1.0, -1.0)?,
        toward(1.0, -1.0)?,
        toward(1.0, 1.0)?,
        toward(-1.0, 1.0)?,
    ];
    // Again from the corners found, which the first ones, on the rounding, fall short of.
    for _ in 0..2 {
        let mut lines = [([0.0; 2], 0.0); 4];
        for (i, line) in lines.iter_mut().enumerate() {
            *line = side_line(&points, q[i], q[(i + 1) % 4])?;
        }
        for i in 0..4 {
            q[i] = crossing(lines[(i + 3) % 4], lines[i])?;
        }
    }
    are_corners(&q).then_some(q)
}

/// Those of `points` along the side from `a` to `b`, but the part `ends` of it at each end.
fn along_side(points: &[P2], a: P2, b: P2, ends: f64) -> Vec<P2> {
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    let u = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    (points.iter().copied())
        .filter(|p| {
            let d = [f64::from(p[0]) - a[0], f64::from(p[1]) - a[1]];
            let (along, off) = (d[0] * u[0] + d[1] * u[1], d[1] * u[0] - d[0] * u[1]);
            (ends..=1.0 - ends).contains(&(along / length)) && off.abs() <= SIDE_REACH * length
        })
        .collect()
}

/// The line closest to those of `points` along the side from `a` to `b`, but its ends, by a
/// point and its angle; the points of a notch in the side are left out. None when most of the
/// side isn't there.
fn side_line(points: &[P2], a: P2, b: P2) -> Option<([f64; 2], f64)> {
    let near = along_side(points, a, b, SIDE_ENDS);
    let (from, to) = (a, b);
    let (a, b) = (a.map(f64::from), b.map(f64::from));
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    let u = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    // Spread over at least half of the side.
    let span = |ps: &[P2]| {
        let along = |p: &P2| f64::from(p[0]) * u[0] + f64::from(p[1]) * u[1];
        let (lo, hi) =
            (ps.iter().map(along)).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        hi - lo
    };
    if near.len() < 20 || span(&near) < length / 2.0 {
        return None;
    }
    let off_line = |(at, angle): ([f64; 2], f64), p: &P2| {
        let (sin, cos) = angle.sin_cos();
        ((f64::from(p[1]) - at[1]) * cos - (f64::from(p[0]) - at[0]) * sin).abs()
    };
    // Without the walls of a deep notch, what is left is straight: the side. They start on it,
    // and those of a wide notch, most of the side, would pull the line into it. Otherwise (a
    // shallow notch, whose bottom is left too, or an arched side), all of them, as below.
    let along = along_side(&running_along(points, u), from, to, SIDE_ENDS);
    if along.len() >= 20 && span(&along) >= length / 2.0 {
        // But for the rounding of its corners.
        let line = line_of(&along);
        let reach = length * BOW_REACH / 2.0;
        let on: Vec<P2> = (along.iter().copied())
            .filter(|p| off_line(line, p) <= reach)
            .collect();
        if on.len() * 10 >= along.len() * 9 {
            return Some(line_of(&on));
        }
    }
    let mut kept = near.clone();
    for _ in 0..4 {
        let line = line_of(&kept);
        let off = |p: &P2| off_line(line, p);
        let mut offs: Vec<f64> = near.iter().map(off).collect();
        offs.sort_by(f64::total_cmp);
        let most = (offs[offs.len() / 2] * 3.0).max(length * 1e-4);
        kept = near.iter().copied().filter(|p| off(p) <= most).collect();
    }
    Some(line_of(&kept))
}

/// Those of `points`, a closed line's, where it runs more along `u` than across it.
fn running_along(points: &[P2], u: [f64; 2]) -> Vec<P2> {
    // Its last point is its first again. Over a few points: an edge followed pixel by pixel
    // isn't smooth.
    let n = points.len().saturating_sub(1).max(1);
    (0..n)
        .filter(|i| {
            let (p, q) = (points[(i + n - 3 % n) % n], points[(i + 3) % n]);
            let d = [f64::from(q[0] - p[0]), f64::from(q[1] - p[1])];
            (d[0] * u[0] + d[1] * u[1]).abs() > (d[1] * u[0] - d[0] * u[1]).abs()
        })
        .map(|i| points[i])
        .collect()
}

/// Where two lines, each by a point and its angle, meet.
fn crossing((p, a): ([f64; 2], f64), (q, b): ([f64; 2], f64)) -> Option<P2> {
    let (u, v) = ([a.cos(), a.sin()], [b.cos(), b.sin()]);
    let cross = u[0] * v[1] - u[1] * v[0];
    if cross.abs() < 0.1 {
        return None;
    }
    let t = ((q[0] - p[0]) * v[1] - (q[1] - p[1]) * v[0]) / cross;
    Some([(p[0] + u[0] * t) as f32, (p[1] + u[1] * t) as f32])
}

/// The photo of a panel's back, 295 x 195.5 mm, taken by hand (its metadata removed), as a
/// reference at its guessed size.
#[cfg(test)]
pub fn panel_photo() -> Layer {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/photos/panel-perspective.jpg"
    );
    super::reference::layer(1, std::path::Path::new(path)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::detect::detect_layer;

    fn near(a: P2, b: P2, most: f32) -> bool {
        (a[0] - b[0]).abs() <= most && (a[1] - b[1]).abs() <= most
    }

    #[test]
    fn a_straight_panels_arched_or_notched_side_doesnt_look_seen_at_an_angle() {
        let arched = |rise: f32| -> Vec<P2> {
            (0..=60)
                .map(|i| {
                    let t = i as f32 / 30.0 - 1.0;
                    [150.0 + 150.0 * t, -rise * (1.0 - t * t)]
                })
                .chain([[300.0, 200.0], [0.0, 200.0]])
                .collect()
        };
        let notched = |from: f32, to: f32, deep: f32| -> Vec<P2> {
            vec![
                [0.0, 0.0],
                [from, 0.0],
                [from, deep],
                [to, deep],
                [to, 0.0],
                [300.0, 0.0],
                [300.0, 200.0],
                [0.0, 200.0],
            ]
        };
        let rings = [
            arched(5.0),
            arched(8.0),
            arched(12.0),
            notched(100.0, 200.0, 2.0),
            notched(100.0, 200.0, 3.0),
            notched(75.0, 225.0, 3.0),
            notched(60.0, 240.0, 2.0),
        ];
        for ring in rings {
            let q = corners_of(&ring).unwrap();
            assert!(skew(&q) < *OFFERED_DEG.start() / 2.0, "{} {q:?}", skew(&q));
        }
    }

    #[test]
    fn a_wide_notch_doesnt_move_the_panels_corners() {
        // Its top side is mostly a notch, whose walls start on it.
        let ring = [
            [5.0, 0.0],
            [55.0, 0.0],
            [55.0, 40.0],
            [250.0, 40.0],
            [250.0, 0.0],
            [295.0, 0.0],
            [300.0, 5.0],
            [300.0, 195.0],
            [295.0, 200.0],
            [5.0, 200.0],
            [0.0, 195.0],
            [0.0, 5.0],
        ];
        // Turned a little, as a photo's.
        let (sin, cos) = 3.0_f32.to_radians().sin_cos();
        let turn = |[x, y]: P2| [x * cos - y * sin, x * sin + y * cos];
        let q = corners_of(&ring.map(turn)).unwrap();
        let expected = [[0.0, 0.0], [300.0, 0.0], [300.0, 200.0], [0.0, 200.0]].map(turn);
        for (a, b) in q.iter().zip(expected) {
            assert!(near(*a, b, 0.1), "{q:?} {expected:?}");
        }
    }

    #[test]
    fn the_panels_corners_are_where_its_sides_meet() {
        // Seen at an angle, its corners cut, a notch in its top side.
        let ring = [
            [20.0, 11.0],
            [100.0, 12.6],
            [100.0, 16.0],
            [130.0, 16.6],
            [130.0, 13.2],
            [290.0, 16.4],
            [300.0, 26.6],
            [310.0, 190.0],
            [300.0, 200.0],
            [10.0, 206.0],
            [0.0, 196.0],
            [10.0, 20.8],
        ];
        let q = corners_of(&ring).unwrap();
        let (top, bottom) = (
            [[20.0, 11.0], [290.0, 16.4]],
            [[10.0, 206.0], [300.0, 200.0]],
        );
        let y = |s: [P2; 2], x: f32| {
            s[0][1] + (x - s[0][0]) * (s[1][1] - s[0][1]) / (s[1][0] - s[0][0])
        };
        assert!((q[0][1] - y(top, q[0][0])).abs() < 0.05, "{q:?}");
        assert!((q[1][1] - y(top, q[1][0])).abs() < 0.05, "{q:?}");
        assert!((q[2][1] - y(bottom, q[2][0])).abs() < 0.05, "{q:?}");
        assert!(q[0][0] > 9.0 && q[0][0] < 12.0 && q[2][0] > 309.0, "{q:?}");
        // No four sides.
        let circle: Vec<P2> = (0..360)
            .map(|i| (i as f32).to_radians().sin_cos())
            .map(|(s, c)| [c * 100.0, s * 100.0])
            .collect();
        assert_eq!(corners_of(&circle), None);
        assert_eq!(corners_of(&[]), None);
    }

    #[test]
    fn only_a_panel_seen_at_an_angle_is_offered_to_be_fixed() {
        let photo = panel_photo();
        let q = panel_lie(&photo).at_an_angle.unwrap();
        assert!((skew(&q) - 1.7).abs() < 0.2, "{}", skew(&q));
        // Not once corrected, nor a scan, laid askew or not.
        let flat = corrected(&photo, q, [295.0, 195.5]).unwrap();
        assert_eq!(panel_lie(&flat).at_an_angle, None);
        for deg in [0.0, 1.2, -6.0] {
            let mut scan = Layer::new(1, "r".into(), "r.png".into());
            scan.size_px = [700, 520];
            scan.transform.scale = [0.25; 2];
            scan.data = Some(Arc::new(super::super::tilt::tilted_plate_png(deg)));
            let lie = panel_lie(&scan);
            assert_eq!(lie.at_an_angle, None, "{deg}");
            assert!((lie.tilt.unwrap() - deg).abs() < 0.05);
        }
        // Slanted sides across the end of a turn.
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert_eq!(skew(&square), 0.0);
        assert!((skew(&square.map(|[x, y]| [-x, -y])) - 0.0).abs() < 1e-3);
    }

    #[test]
    fn a_photo_hardly_at_an_angle_is_told_by_its_lens() {
        // Taken from nearly straight above, the panel turned by 2 degrees: too bent for its tilt
        // to be clear.
        let (sin, cos) = 2.0_f64.to_radians().sin_cos();
        let corners = [
            [-1750.0, -1160.0],
            [1750.0, -1160.0],
            [1750.0, 1160.0],
            [-1750.0, 1160.0],
        ]
        .map(|[x, y]: [f64; 2]| [2000.0 + x * cos - y * sin, 1500.0 + x * sin + y * cos]);
        let ring = |bend: f64| -> Vec<P2> {
            let lens = Lens::new([4000, 3000], bend);
            (0..400)
                .map(|i| {
                    let (a, b) = (corners[i / 100], corners[(i / 100 + 1) % 4]);
                    let t = (i % 100) as f64 / 100.0;
                    lens.bent([0, 1].map(|j| a[j] + (b[j] - a[j]) * t))
                        .map(|v| v as f32)
                })
                .collect()
        };
        let mut layer = Layer::new(1, "r".into(), "r.jpg".into());
        layer.size_px = [4000, 3000];
        let photo = lie_of(&layer, &ring(0.014));
        assert!(photo.at_an_angle.is_some());
        // A scan laid as askew: only its tilt.
        let scan = lie_of(&layer, &ring(0.0));
        assert_eq!(scan.at_an_angle, None);
        assert!((scan.tilt.unwrap() - 2.0).abs() < 0.05);
    }

    #[test]
    fn a_photo_is_corrected_to_the_panels_real_size() {
        let mut photo = panel_photo();
        photo.transform.center = [200.0, 150.0];
        let q = panel_corners(&photo).unwrap();
        let real = [295.0, 195.5];
        let flat = corrected(&photo, q, real).unwrap();
        // Its panel found where it was, straight, at its real size.
        let r = panel_corners(&flat).unwrap();
        let middle = |q: [P2; 4]| [0, 1].map(|i| q.iter().map(|c| c[i]).sum::<f32>() / 4.0);
        assert!(near(middle(r), middle(q), 0.3), "{r:?}");
        for (i, [x, y]) in [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
            .iter()
            .enumerate()
        {
            let m = middle(q);
            let at = [m[0] + x * real[0], m[1] + y * real[1]];
            assert!(near(r[i], at, 0.4), "{i}: {:?} {at:?}", r[i]);
        }
        let shapes = detect_layer(&flat).unwrap();
        let outline = shapes.outline.unwrap().size();
        assert!(near(outline, real, 1.0), "{outline:?}");
        assert_eq!(
            shapes.groups.iter().flatten().count() + shapes.choices.len(),
            31
        );
        assert_eq!(
            true_size_mm(&flat).map(|s| near(s, flat.size_mm(), 0.01)),
            Some(true)
        );
        assert_eq!(true_size_mm(&photo), None);
    }

    /// The centers of the panel's 31 holes in mm, as a flatbed scan of it (225 DPI) has them.
    const SCANNED: [P2; 31] = [
        [-88.0, -88.2],
        [-20.1, -88.2],
        [20.1, -88.2],
        [-122.0, -88.1],
        [-71.0, -88.1],
        [122.1, -88.1],
        [138.0, -88.1],
        [-138.1, -88.1],
        [-105.1, -88.1],
        [96.1, -81.1],
        [-2.4, -69.7],
        [54.0, -68.6],
        [-28.6, -49.9],
        [-61.4, -49.1],
        [-94.1, -45.8],
        [94.0, -37.6],
        [61.2, -37.0],
        [1.6, -36.9],
        [31.6, -23.4],
        [-25.6, -17.3],
        [-58.5, -16.5],
        [-91.2, -13.2],
        [4.3, -4.2],
        [-138.2, 0.1],
        [138.1, 0.1],
        [-22.1, 15.4],
        [47.9, 27.7],
        [16.3, 36.1],
        [-138.1, 88.1],
        [138.0, 88.2],
        [0.0, 88.3],
    ];

    #[test]
    fn a_corrected_photo_has_its_holes_where_a_scan_has_them() {
        let photo = panel_photo();
        // How far each hole is from the scan's, both around their middle: on average, at most.
        let off = |found: Vec<(P2, f32)>, scale: f32| {
            assert_eq!(found.len(), SCANNED.len());
            let middle = |ps: &[P2]| [0, 1].map(|i| ps.iter().map(|p| p[i]).sum::<f32>() / 31.0);
            let found: Vec<P2> = found.iter().map(|(c, _)| c.map(|v| v * scale)).collect();
            let (m, n) = (middle(&found), middle(&SCANNED));
            let offs = SCANNED.map(|s| {
                let away = |p: &P2| (p[0] - m[0] - s[0] + n[0]).hypot(p[1] - m[1] - s[1] + n[1]);
                found.iter().map(away).fold(f32::MAX, f32::min)
            });
            let most = offs.iter().copied().fold(0.0, f32::max);
            (offs.iter().sum::<f32>() / 31.0, most)
        };
        let q = panel_corners(&photo).unwrap();
        let flat = corrected(&photo, q, [295.0, 195.5]).unwrap();
        let (mean, most) = off(holes(&flat), 1.0);
        assert!(mean < 0.35 && most < 0.8, "{mean} {most}");
        // As it was taken, brought to the panel's width: about twice as far.
        let (raw, raw_most) = off(holes(&photo), 295.0 / shown_size(&q)[0]);
        assert!(raw > 1.8 * mean && raw_most > 2.0, "{raw} {raw_most}");
    }

    #[test]
    fn four_holes_correct_a_photo_as_the_panels_corners_do() {
        let photo = panel_photo();
        let q = panel_corners(&photo).unwrap();
        // The holes nearest the panel's corners, on the photo and once corrected.
        let nearest = |l: &Layer, q: [P2; 4]| {
            let holes = holes(l);
            assert_eq!(holes.len(), 31);
            q.map(|c| {
                let away = |h: &&(P2, f32)| (h.0[0] - c[0]).hypot(h.0[1] - c[1]);
                holes
                    .iter()
                    .min_by(|a, b| away(a).total_cmp(&away(b)))
                    .unwrap()
                    .0
            })
        };
        let flat = corrected(&photo, q, [295.0, 195.5]).unwrap();
        let real = shown_size(&nearest(&flat, panel_corners(&flat).unwrap()));
        assert!(real[0] < 285.0 && real[1] < 185.0, "{real:?}");
        let by_holes = corrected(&photo, nearest(&photo, q), real).unwrap();
        let size = shown_size(&panel_corners(&by_holes).unwrap());
        assert!(near(size, [295.0, 195.5], 0.8), "{size:?}");
    }

    #[test]
    fn a_lens_bending_is_undone_both_ways() {
        for bend in [-0.05, 0.0, 0.015, 0.05] {
            let lens = Lens::new([4000, 3000], bend);
            for p in [
                [0.0, 0.0],
                [2000.0, 1500.0],
                [3900.0, 200.0],
                [1200.0, 2999.0],
            ] {
                let q = lens.straight(lens.bent(p));
                assert!(
                    (q[0] - p[0]).abs() < 0.01 && (q[1] - p[1]).abs() < 0.01,
                    "{q:?}"
                );
            }
        }
    }

    #[test]
    fn the_panels_bent_sides_tell_the_lens_bending() {
        // A panel's sides, a notch in one, as a lens would bend them.
        let corners = [
            [500.0, 450.0],
            [1700.0, 440.0],
            [1700.0, 480.0],
            [2100.0, 477.0],
            [2100.0, 437.0],
            [3500.0, 425.0],
            [3560.0, 2600.0],
            [430.0, 2570.0],
        ];
        for bend in [0.015, -0.02, 0.0] {
            let lens = Lens::new([4000, 3000], bend);
            let ring: Vec<P2> = (0..corners.len())
                .flat_map(|i| {
                    let (a, b): ([f64; 2], [f64; 2]) = (corners[i], corners[(i + 1) % 8]);
                    (0..100)
                        .map(move |k| [0, 1].map(|j| a[j] + (b[j] - a[j]) * f64::from(k) / 100.0))
                })
                .map(|p| lens.bent(p).map(|v| v as f32))
                .collect();
            let found = bend_of(&ring, [4000, 3000]);
            assert!((found - bend).abs() < 0.001, "{bend}: {found}");
        }
        // One side truly curved, the others straight: no lens does that.
        let curved: Vec<P2> = (0..=100)
            .map(|i| i as f32 / 100.0)
            .map(|t| {
                [
                    500.0 + 3000.0 * t,
                    500.0 - 60.0 * (1.0 - (2.0 * t - 1.0).powi(2)),
                ]
            })
            .chain([[3500.0, 2500.0], [500.0, 2500.0]])
            .collect();
        assert_eq!(bend_of(&curved, [4000, 3000]), 0.0);
        assert_eq!(bend_of(&[], [4000, 3000]), 0.0);
    }

    #[test]
    fn a_photos_bent_sides_are_corrected_straighter() {
        let photo = panel_photo();
        let q = panel_corners(&photo).unwrap();
        let flat = corrected(&photo, q, [295.0, 195.5]).unwrap();
        let p = flat.perspective.unwrap();
        assert!((0.005..0.02).contains(&p.lens), "{}", p.lens);
        let bow = |p: Perspective| {
            let l = rebuilt(&photo, p).unwrap();
            let ring = super::super::tilt::panel_ring(&l).unwrap();
            let (q, points) = (corners_of(&ring).unwrap(), evenly_spaced(&ring).unwrap());
            (0..4)
                .map(|i| squares(&along_side(&points, q[i], q[(i + 1) % 4], BOW_ENDS)).0)
                .sum::<f64>()
        };
        let (bent, straight) = (bow(Perspective { lens: 0.0, ..p }), bow(p));
        assert!(straight < bent * STRAIGHTER, "{bent} {straight}");
        // Corrected again: the photo's lens is the same.
        let again = corrected(&flat, panel_corners(&flat).unwrap(), [295.0, 195.5]).unwrap();
        assert_eq!(again.perspective.unwrap().lens, p.lens);
        // A template edited by hand.
        assert!(rebuilt(&photo, Perspective { lens: 5.0, ..p }).is_none());
        assert!(
            rebuilt(
                &photo,
                Perspective {
                    lens: f32::NAN,
                    ..p
                }
            )
            .is_none()
        );
    }

    #[test]
    fn the_corrected_photo_lies_over_the_photo_to_compare_them() {
        let photo = panel_photo();
        let at = panel_corners(&photo).unwrap();
        let size = [295.0, 195.5];
        let over = over_photo(&corrected(&photo, at, size).unwrap(), &at, size);
        // Much larger than it really is, as the photo: its corners near the photo's.
        let q = panel_corners(&over).unwrap();
        let width = shown_size(&at)[0];
        assert!(width > 400.0);
        for (a, b) in at.iter().zip(q) {
            let off = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!(off < width * 0.03, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_small_rectangle_keeps_the_whole_photo() {
        let mut layer = Layer::new(1, "r".into(), "r.png".into());
        layer.size_px = [700, 520];
        layer.data = Some(Arc::new(super::super::tilt::tilted_plate_png(0.0)));
        // 70 x 52 pixels of the 700 x 520, seen straight: 1 mm each.
        let small = [[0.8, 0.1], [0.9, 0.1], [0.9, 0.2], [0.8, 0.2]];
        let p = Perspective {
            corners: small,
            size: [70.0, 52.0],
            lens: 0.0,
        };
        let l = rebuilt(&layer, p).unwrap();
        assert!(near(l.size_mm(), [700.0, 520.0], 1.5), "{:?}", l.size_mm());
    }

    #[test]
    fn a_corrected_photo_corrected_again_is_drawn_from_the_photo() {
        let photo = panel_photo();
        let q = panel_corners(&photo).unwrap();
        // First badly, then by its panel's corners again.
        let mut bad = q;
        bad[1] = [q[1][0] - 12.0, q[1][1] + 9.0];
        let first = corrected(&photo, bad, [280.0, 200.0]).unwrap();
        let again = corrected(&first, panel_corners(&first).unwrap(), [295.0, 195.5]).unwrap();
        let once = corrected(&photo, q, [295.0, 195.5]).unwrap();
        assert!(Arc::ptr_eq(
            again.photo.as_ref().unwrap(),
            photo.data.as_ref().unwrap()
        ));
        let (a, b) = (again.perspective.unwrap(), once.perspective.unwrap());
        for i in 0..4 {
            // Within 3 pixels of the 2000: its sides are a little bowed.
            assert!(near(a.corners[i], b.corners[i], 0.0015), "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_mirrored_photo_is_corrected_as_it_shows() {
        let mut photo = panel_photo();
        photo.transform.flip_x = true;
        photo.transform.rotation_deg = 2.0;
        let flat = corrected(&photo, panel_corners(&photo).unwrap(), [295.0, 195.5]).unwrap();
        assert_eq!(flat.transform.rotation_deg, 0.0);
        assert!(!flat.transform.flip_x);
        // The rectangular cutout, at the top right of the back: at the top left.
        let shapes = detect_layer(&flat).unwrap();
        let middle = shapes.outline.unwrap().center();
        let cutout = (shapes
            .groups
            .iter()
            .flatten()
            .map(|p| (p.center(), p.size())))
        .chain(shapes.choices.iter().map(|c| {
            let p = &c.options[c.default_pick()];
            (p.center(), p.size())
        }))
        .find(|(_, s)| s[0] > s[1] * 1.5)
        .unwrap()
        .0;
        assert!(cutout[0] < middle[0] && cutout[1] < middle[1], "{cutout:?}");
    }

    #[test]
    fn corners_that_cross_or_line_up_correct_nothing() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!(are_corners(&square));
        let [a, b, c, d] = square;
        for q in [
            [a, c, b, d],
            [b, a, d, c],
            [a, b, [5.0, 0.0], d],
            [a, a, c, d],
            [a; 4],
        ] {
            assert!(!are_corners(&q), "{q:?}");
        }
        let mut layer = Layer::new(1, "r".into(), "r.png".into());
        layer.size_px = [700, 520];
        layer.data = Some(Arc::new(super::super::tilt::tilted_plate_png(0.0)));
        assert!(corrected(&layer, [a, c, b, d], [10.0, 10.0]).is_none());
        // As a template edited by hand may say.
        for (corners, size) in [
            ([a, a, c, d], [10.0, 10.0]),
            (square, [0.0, 10.0]),
            (square, [f32::INFINITY, 1.0]),
        ] {
            assert!(
                rebuilt(
                    &layer,
                    Perspective {
                        corners,
                        size,
                        lens: 0.0
                    }
                )
                .is_none()
            );
        }
        // Seen from very low: still an image, no larger than the others.
        let low = Perspective {
            corners: [[0.45, 0.1], [0.55, 0.1], [1.0, 0.9], [0.0, 0.9]],
            size: [100.0, 100.0],
            lens: 0.0,
        };
        let l = rebuilt(&layer, low).unwrap();
        assert!(
            l.size_px.iter().all(|&v| v > 0 && f64::from(v) <= MAX_SIDE),
            "{:?}",
            l.size_px
        );
    }
}
