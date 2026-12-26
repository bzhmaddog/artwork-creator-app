//! How far the panel on a template's reference is tilted (a plate laid a little askew on
//! the scanner), for the template editor's **Straighten**, and the reference's pixels
//! turned upright for **Detect shapes**, which fits upright shapes.

use std::io::Cursor;
use std::sync::Arc;

use image::GrayAlphaImage;

use super::detect::{Problem, placement};
use crate::document::{Layer, P2};

/// The largest tilt taken for a panel laid askew, in degrees: turned further, it is meant
/// to be.
pub const MAX_TILT_DEG: f32 = 10.0;
/// The smallest tilt worth asking about, in degrees: about 1 mm across 300 mm.
pub const MIN_ASKED_DEG: f32 = 0.2;
/// Under this, in degrees, the panel is straight.
pub const STRAIGHT_DEG: f32 = 0.05;
/// How far apart the angles of edges that agree may be, in degrees.
const AGREE_DEG: f32 = 0.3;
/// The part of the long straight edges, by length, that must agree.
const AGREE_SHARE: f32 = 0.75;
/// The shortest edge that counts, as a part of the shape's larger side.
const MIN_EDGE: f32 = 0.15;
/// How far an edge may stray from a straight line, as a part of the shape's larger side.
const STRAY: f32 = 0.002;
/// The part of an edge left out at each end, where a rounded corner may begin.
const EDGE_ENDS: f32 = 0.1;
/// Points the outline is measured by, evenly spaced.
const SAMPLES: usize = 2000;

/// How far the panel on the reference `layer` is turned from the nearest quarter turn on
/// the page, in degrees, clockwise; none when it has no long straight edges that agree, or
/// is turned by more than [MAX_TILT_DEG]. Fails when no panel is found.
pub fn panel_tilt(layer: &Layer) -> Result<Option<f32>, Problem> {
    Ok(tilt_of(&panel_ring(layer)?))
}

/// The edge of the panel on the reference `layer`, on the page, as found.
pub(super) fn panel_ring(layer: &Layer) -> Result<Vec<P2>, Problem> {
    let data = (layer.data.as_deref())
        .filter(|_| !layer.broken)
        .ok_or(Problem::Unreadable)?;
    shapes_detect::outline_points(data, &placement(layer))
}

/// `deg` from the nearest quarter turn, -45 to 45.
fn past_quarter(deg: f32) -> f32 {
    deg - (deg / 90.0).round() * 90.0
}

/// [panel_tilt] of the closed outline `ring`.
pub(super) fn tilt_of(ring: &[P2]) -> Option<f32> {
    let (lo, hi) = super::edit::bounds(ring.iter().copied())?;
    let side = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let points = evenly_spaced(ring)?;
    let edges: Vec<(f32, f32)> = straight_edges(&points, side * STRAY)
        .into_iter()
        .map(|(a, b)| (distance(points[a], points[b]), &points[a..=b]))
        .filter(|(length, _)| *length >= side * MIN_EDGE)
        .map(|(length, edge)| (length, past_quarter(angle_of(edge))))
        .collect();
    let total: f32 = edges.iter().map(|e| e.0).sum();
    let agreeing = |with: f32| {
        (edges.iter()).filter(move |(_, deg)| past_quarter(deg - with).abs() <= AGREE_DEG)
    };
    let length = |with: f32| agreeing(with).map(|e| e.0).sum::<f32>();
    let (_, main) = *(edges.iter()).max_by(|a, b| length(a.1).total_cmp(&length(b.1)))?;
    let agreed = length(main);
    if agreeing(main).count() < 2 || agreed < side || agreed < total * AGREE_SHARE {
        return None;
    }
    let off: f32 = (agreeing(main))
        .map(|(length, deg)| length * past_quarter(deg - main))
        .sum();
    let tilt = past_quarter(main + off / agreed);
    (tilt.abs() <= MAX_TILT_DEG).then_some(tilt)
}

fn distance(a: P2, b: P2) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// [SAMPLES] points evenly spaced along the closed outline `ring`, from its point
/// farthest from its middle (a corner, when it has some), which ends them too.
pub(super) fn evenly_spaced(ring: &[P2]) -> Option<Vec<P2>> {
    let n = ring.len() as f32;
    let middle = [0, 1].map(|i| ring.iter().map(|p| p[i]).sum::<f32>() / n);
    let start = (0..ring.len())
        .max_by(|&a, &b| distance(ring[a], middle).total_cmp(&distance(ring[b], middle)))?;
    let at = |i: usize| ring[(start + i) % ring.len()];
    let length: f32 = (0..ring.len()).map(|i| distance(at(i), at(i + 1))).sum();
    if length <= 0.0 || !length.is_finite() {
        return None;
    }
    let step = length / SAMPLES as f32;
    let mut points = Vec::with_capacity(SAMPLES + 2);
    // How far along the current side the next point is.
    let mut next = 0.0;
    for i in 0..ring.len() {
        let (a, b) = (at(i), at(i + 1));
        let side = distance(a, b);
        while next < side {
            let t = next / side;
            points.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            next += step;
        }
        next -= side;
    }
    points.push(at(0));
    Some(points)
}

/// The straight edges of the closed line `points`, each by its first and last points,
/// split where the line strays more than `stray` from them.
fn straight_edges(points: &[P2], stray: f32) -> Vec<(usize, usize)> {
    let mut edges = Vec::new();
    let mut left = vec![(0, points.len() - 1)];
    while let Some((a, b)) = left.pop() {
        let (p, q) = (points[a], points[b]);
        let length = distance(p, q);
        let off = |r: P2| {
            if length < 1e-6 {
                return distance(p, r);
            }
            ((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])).abs() / length
        };
        let farthest = (a + 1..b)
            .map(|i| (i, off(points[i])))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        match farthest {
            Some((i, d)) if d > stray => left.extend([(a, i), (i, b)]),
            _ => edges.push((a, b)),
        }
    }
    edges
}

/// The angle in degrees of the line closest to `edge`, but its ends (see [EDGE_ENDS]).
fn angle_of(edge: &[P2]) -> f32 {
    let ends = (edge.len() as f32 * EDGE_ENDS) as usize;
    line_of(&edge[ends..edge.len() - ends]).1.to_degrees() as f32
}

/// The line closest to `points`: their middle, and its angle in radians.
pub(super) fn line_of(points: &[P2]) -> ([f64; 2], f64) {
    let n = points.len() as f64;
    let middle = [0, 1].map(|i| points.iter().map(|p| f64::from(p[i])).sum::<f64>() / n);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (f64::from(p[0]) - middle[0], f64::from(p[1]) - middle[1]);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    (middle, (2.0 * xy).atan2(xx - yy) / 2.0)
}

/// The reference `layer` with its pixels turned and mirrored as it is, so that it lies at a
/// quarter turn, not mirrored, and shows the same on the page; none when it already does, or
/// when its image can't be read. Turned from a quarter turn by more than [MAX_TILT_DEG], it
/// keeps its turn. What the turn uncovers is as
/// the image's edge there, or transparent when the image has transparent parts.
pub fn straightened(layer: &Layer) -> Option<Layer> {
    let turn = match past_quarter(layer.transform.rotation_deg) {
        t if t.abs() < 0.001 || t.abs() > MAX_TILT_DEG => 0.0,
        t => t,
    };
    if turn == 0.0 && !layer.transform.flip_x && !layer.transform.flip_y {
        return None;
    }
    let mut img = image::load_from_memory(layer.data.as_deref()?).ok()?;
    // No larger than detection reads it.
    let max = shapes_detect::MAX_DETECT_SIDE;
    if img.width().max(img.height()) > max {
        img = img.thumbnail(max, max);
    }
    let img = img.to_luma_alpha8();
    let (w, h) = (img.width() as f32, img.height() as f32);
    let t = &layer.transform;
    let mm = [
        t.scale[0].abs() * layer.size_px[0] as f32 / w,
        t.scale[1].abs() * layer.size_px[1] as f32 / h,
    ];
    let px = mm[0].min(mm[1]);
    if !(px.is_finite() && px > 0.0) {
        return None;
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let size = [w * mm[0], h * mm[1]];
    let out = [
        size[0] * cos + size[1] * sin.abs(),
        size[0] * sin.abs() + size[1] * cos,
    ]
    // A hair under a whole number of pixels more: rounding, not a pixel.
    .map(|v| (v / px - 0.01).ceil() as u32);
    let flip = [t.flip_x, t.flip_y].map(|f| if f { -1.0 } else { 1.0 });
    let see_through = img.pixels().any(|p| p.0[1] < 255);
    let turned = GrayAlphaImage::from_fn(out[0], out[1], |x, y| {
        // From the middle, in mm, turned back.
        let x = (x as f32 + 0.5 - out[0] as f32 / 2.0) * px;
        let y = (y as f32 + 0.5 - out[1] as f32 / 2.0) * px;
        let at = [
            (x * cos + y * sin) * flip[0] / mm[0] + w / 2.0,
            (y * cos - x * sin) * flip[1] / mm[1] + h / 2.0,
        ];
        image::LumaA(pixel_at(&img, at, see_through))
    });
    let mut png = Vec::new();
    if see_through {
        turned.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
    } else {
        image::DynamicImage::ImageLumaA8(turned)
            .to_luma8()
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
    }
    .ok()?;
    let mut l = layer.clone();
    l.data = Some(Arc::new(png));
    l.size_px = out;
    l.transform.scale = [px; 2];
    l.transform.rotation_deg -= turn;
    (l.transform.flip_x, l.transform.flip_y) = (false, false);
    Some(l)
}

/// The tone and opacity of `img` at `at`, between its pixels. Past its edges: transparent
/// when `see_through`, else as the edge.
fn pixel_at(img: &GrayAlphaImage, at: P2, see_through: bool) -> [u8; 2] {
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let (x, y) = (at[0] - 0.5, at[1] - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    // A transparent pixel's tone doesn't count.
    let (mut tone, mut opacity) = (0.0, 0.0);
    for (dx, dy, part) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (x, y) = (x0 as i64 + dx, y0 as i64 + dy);
        if see_through && !(0..w).contains(&x) || see_through && !(0..h).contains(&y) {
            continue;
        }
        let p = img.get_pixel(x.clamp(0, w - 1) as u32, y.clamp(0, h - 1) as u32);
        let a = part * f32::from(p.0[1]);
        tone += a * f32::from(p.0[0]);
        opacity += a;
    }
    if opacity <= 0.0 {
        return [0, 0];
    }
    [(tone / opacity).round() as u8, opacity.round() as u8]
}

/// A PNG of a dark plate, 500 × 300 px with a 60 px hole 150 px left of its middle and
/// 80 px above, tilted by `deg` clockwise about the middle of a white 700 × 520 px image.
#[cfg(test)]
pub(crate) fn tilted_plate_png(deg: f32) -> Vec<u8> {
    let (sin, cos) = deg.to_radians().sin_cos();
    let dark = |x: f32, y: f32| {
        let (x, y) = (x - 350.0, y - 260.0);
        let (x, y) = (x * cos + y * sin, y * cos - x * sin);
        x.abs() <= 250.0 && y.abs() <= 150.0 && (x + 150.0).hypot(y + 80.0) > 30.0
    };
    // Each pixel the average of 16 points, as a scan's edges are.
    let img = image::GrayImage::from_fn(700, 520, |x, y| {
        let n = (0..16)
            .filter(|i| {
                let at = |v: u32, i: u32| v as f32 + (i as f32 + 0.5) / 4.0;
                dark(at(x, i % 4), at(y, i / 4))
            })
            .count();
        image::Luma([(235 - n * 13) as u8])
    });
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::detect::{Placed, detect_layer};

    /// A reference of [tilted_plate_png] at 0.25 mm per pixel, centered on (100, 100).
    fn plate(deg: f32) -> Layer {
        let mut l = Layer::new(1, "ref".into(), "plate.png".into());
        l.size_px = [700, 520];
        l.data = Some(Arc::new(tilted_plate_png(deg)));
        l.transform.center = [100.0, 100.0];
        l.transform.scale = [0.25; 2];
        l
    }

    /// The outline through `corners`, turned by `deg` clockwise.
    fn turned(corners: &[P2], deg: f32) -> Vec<P2> {
        let (sin, cos) = deg.to_radians().sin_cos();
        (corners.iter())
            .map(|p| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos])
            .collect()
    }

    #[test]
    fn a_plates_tilt_is_measured_either_way() {
        for deg in [0.0, 0.2, 1.2, -3.0, 9.5] {
            let tilt = panel_tilt(&plate(deg)).unwrap().unwrap();
            assert!((tilt - deg).abs() < 0.05, "{deg}: {tilt}");
        }
        assert_eq!(panel_tilt(&plate(14.0)), Ok(None), "meant to be turned");
    }

    #[test]
    fn the_tilt_is_the_one_on_the_page() {
        let mut l = plate(1.5);
        for (rotation, expected) in [(90.0, 1.5), (-180.0, 1.5), (-1.5, 0.0), (89.0, 0.5)] {
            l.transform.rotation_deg = rotation;
            let tilt = panel_tilt(&l).unwrap().unwrap();
            assert!((tilt - expected).abs() < 0.05, "{rotation}: {tilt}");
        }
    }

    #[test]
    fn only_long_edges_that_agree_give_a_tilt() {
        let circle: Vec<P2> = (0..720)
            .map(|i| (i as f32 / 2.0).to_radians().sin_cos())
            .map(|(s, c)| [c * 150.0, s * 150.0])
            .collect();
        assert_eq!(tilt_of(&circle), None);
        // Two sides level, two slanted.
        let slanted = [[0.0, 0.0], [200.0, 0.0], [214.0, 200.0], [14.0, 200.0]];
        assert_eq!(tilt_of(&slanted), None);
        let triangle = [[0.0, 0.0], [200.0, 0.0], [100.0, 180.0]];
        assert_eq!(tilt_of(&triangle), None);
        assert_eq!(tilt_of(&[]), None);
        assert_eq!(tilt_of(&[[1.0, 1.0]; 4]), None);
        // A notched panel, its corner cut: the other edges agree.
        let notched = [
            [0.0, 0.0],
            [270.0, 0.0],
            [300.0, 30.0],
            [300.0, 200.0],
            [180.0, 200.0],
            [180.0, 180.0],
            [120.0, 180.0],
            [120.0, 200.0],
            [0.0, 200.0],
        ];
        let tilt = tilt_of(&turned(&notched, -2.0)).unwrap();
        assert!((tilt + 2.0).abs() < 0.02, "{tilt}");
    }

    #[test]
    fn no_panel_or_no_image_gives_no_tilt() {
        let mut l = plate(1.0);
        l.broken = true;
        assert_eq!(panel_tilt(&l), Err(Problem::Unreadable));
        let mut l = plate(1.0);
        l.data = Some(Arc::new(b"not a png".to_vec()));
        assert_eq!(panel_tilt(&l), Err(Problem::Unreadable));
        l.transform.rotation_deg = -1.0;
        assert!(straightened(&l).is_none());
    }

    /// The outline and hole found on `l` are upright, at the plate's sizes and places,
    /// the reference being at a quarter turn or not (`quarter`).
    fn assert_true(l: &Layer, quarter: bool) {
        let found = detect_layer(l).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 0.3;
        let Some(Placed::Rect {
            center,
            size,
            rotation,
            ..
        }) = found.outline
        else {
            panic!("{found:?}");
        };
        // Within two pixels.
        let size_near = |a: f32, b: f32| (a - b).abs() < 0.5;
        assert!(
            size_near(size[0], 125.0) && size_near(size[1], 75.0),
            "{size:?}"
        );
        assert!(near(center[0], 100.0) && near(center[1], 100.0));
        assert!((rotation - if quarter { 90.0 } else { 0.0 }).abs() < 0.001);
        let hole = &found.groups[0][0];
        assert!(hole.is_circle() && near(hole.size()[0], 15.0), "{hole:?}");
        // 37.5 mm left of the middle and 20 mm above, or that turned a quarter.
        let at = if quarter { [120.0, 62.5] } else { [62.5, 80.0] };
        let c = hole.center();
        assert!(near(c[0], at[0]) && near(c[1], at[1]), "{c:?}");
    }

    #[test]
    fn shapes_on_a_straightened_reference_are_upright_and_true() {
        let mut l = plate(3.0);
        l.transform.rotation_deg = -3.0;
        assert_true(&l, false);
        l.transform.rotation_deg = 87.0;
        assert_true(&l, true);
    }

    #[test]
    fn stretched_or_transparent_images_are_straightened_too() {
        // Half as many pixels down as across, each twice as high.
        let img = image::load_from_memory(&tilted_plate_png(-2.0)).unwrap();
        let png = |img: image::DynamicImage| {
            let mut png = Vec::new();
            img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            Some(Arc::new(png))
        };
        let mut l = plate(0.0);
        l.transform.rotation_deg = 2.0;
        l.size_px = [700, 260];
        l.transform.scale = [0.25, 0.5];
        l.data = png(img.resize_exact(700, 260, image::imageops::FilterType::Triangle));
        assert_true(&l, false);
        // White made transparent: its tone doesn't count.
        let mut la = img.to_luma_alpha8();
        la.pixels_mut().for_each(|p| {
            let dark = 235 - p.0[0];
            p.0 = [27, (u32::from(dark) * 255 / 208) as u8];
        });
        let mut l = plate(0.0);
        l.transform.rotation_deg = 2.0;
        l.data = png(la.into());
        assert_true(&l, false);
    }

    #[test]
    fn a_flipped_reference_is_straightened_as_it_shows() {
        let mut l = plate(3.0);
        l.transform.flip_x = true;
        let tilt = panel_tilt(&l).unwrap().unwrap();
        assert!((tilt + 3.0).abs() < 0.05, "{tilt}");
        l.transform.rotation_deg = 3.0;
        let s = straightened(&l).unwrap();
        assert!(panel_tilt(&s).unwrap().unwrap().abs() < 0.05);
        // The hole left of the middle shows right of it.
        let c = detect_layer(&l).unwrap().groups[0][0].center();
        assert!(
            (c[0] - 137.5).abs() < 0.3 && (c[1] - 80.0).abs() < 0.3,
            "{c:?}"
        );
    }

    #[test]
    fn a_mirrored_reference_is_read_as_it_shows() {
        // Whether it is turned a little, not at all, or on purpose.
        for (rotation, at) in [(0.0, [137.5, 80.0]), (90.0, [120.0, 137.5])] {
            let mut l = plate(0.0);
            l.transform.flip_x = true;
            l.transform.rotation_deg = rotation;
            let s = straightened(&l).unwrap();
            assert_eq!(s.size_px, [700, 520]);
            assert!(!s.transform.flip_x);
            assert_eq!(s.transform.rotation_deg, rotation);
            let c = detect_layer(&l).unwrap().groups[0][0].center();
            assert!(
                (c[0] - at[0]).abs() < 0.3 && (c[1] - at[1]).abs() < 0.3,
                "{c:?}"
            );
        }
        let mut l = plate(0.0);
        l.transform.flip_y = true;
        l.transform.rotation_deg = 30.0;
        let s = straightened(&l).unwrap();
        assert_eq!(
            (s.transform.rotation_deg, s.transform.flip_y),
            (30.0, false)
        );
    }

    #[test]
    fn a_reference_at_a_quarter_turn_or_turned_on_purpose_is_read_as_it_is() {
        let mut l = plate(0.0);
        for deg in [0.0, 90.0, -180.0, 30.0] {
            l.transform.rotation_deg = deg;
            assert!(straightened(&l).is_none(), "{deg}");
        }
    }
}
