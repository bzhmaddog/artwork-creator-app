//! Finding a template's shapes on its reference image (a PNG, JPEG or TIFF scan, photo or
//! drawing of the panel), for the template editor's **Detect shapes**: the reference
//! layer's image and where it lies on the page, given to the `shapes-detect` crate, which
//! finds the shapes (see its documentation for how), and its problems and progress in the
//! app's words.

use crate::document::{Layer, P2};
use crate::i18n::tr;

pub use crate::export::Progress;
pub use shapes_detect::{
    Choice, Dim, IMAGE_EXTENSIONS, MIN_HOLE_MM, Placed, Problem, Shapes, ellipse_of, group_exact,
    rounded_rect_of,
};

/// Whether shapes can be detected on the reference `layer`: an image [reads_as_image],
/// or a drawing whose paths are read (an SVG, a DXF, a PDF of paths: see
/// `template::import::is_drawing`).
pub fn can_detect(layer: &Layer) -> bool {
    reads_as_image(layer) || crate::template::import::is_drawing(layer)
}

/// Whether shapes are detected on the reference `layer`'s image ([detect_layer]): a PNG,
/// JPEG or TIFF, or a PDF drawing an image (a scan; its page as rendered is read), loaded.
pub fn reads_as_image(layer: &Layer) -> bool {
    let ext = layer
        .source
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // A TIFF is made a PNG when loaded: the crate, which doesn't read TIFFs, is given that.
    let image = IMAGE_EXTENSIONS.contains(&ext.as_str())
        || matches!(ext.as_str(), "tif" | "tiff")
        || (ext == "pdf" && layer.pdf_image);
    image && !layer.broken && layer.data.is_some()
}

/// Where the reference `layer`'s pixels lie on the page.
pub(super) fn placement(layer: &Layer) -> shapes_detect::Placement {
    let m = layer.affine();
    shapes_detect::Placement {
        size_px: Some(layer.size_px),
        mm_per_px: layer.transform.scale.map(f32::abs),
        to_page: shapes_detect::Affine {
            a: m.a,
            b: m.b,
            c: m.c,
            d: m.d,
            e: m.e,
            f: m.f,
        },
        rotation_deg: layer.transform.rotation_deg,
    }
}

/// The shapes on the reference `layer`, on the page; fails with what makes its image
/// unfit. Says how far it is in `progress`, and stops (with [Problem::Canceled]) once it
/// is canceled there: it runs on a thread of its own. A reference turned a little (a scan
/// straightened) is read as turned: its shapes are upright.
pub fn detect_layer_with(layer: &Layer, progress: &Progress) -> Result<Shapes, Problem> {
    if !reads_as_image(layer) {
        return Err(Problem::NotImage);
    }
    let straightened = super::tilt::straightened(layer);
    let layer = straightened.as_ref().unwrap_or(layer);
    let data = layer.data.as_deref().ok_or(Problem::NotImage)?;
    shapes_detect::detect_with(
        data,
        &placement(layer),
        &shapes_detect::Options::default(),
        progress,
    )
}

/// The middle of the panel on the reference `layer`, on the page: the middle of the box
/// of the panel found as [detect_layer_with] finds it (a drawing's outer line, a scan's
/// plate), wherever it lies in the image. Read from any loaded reference: an image, or a
/// drawing as rendered.
pub fn panel_center(layer: &Layer) -> Result<P2, Problem> {
    let data = (layer.data.as_deref())
        .filter(|_| !layer.broken)
        .ok_or(Problem::Unreadable)?;
    shapes_detect::panel_center(data, &placement(layer))
}

/// Detection's steps shown by their names in the user's language.
impl shapes_detect::Progress for Progress {
    fn set(&self, step: shapes_detect::Step, fraction: f32) {
        let stage = match step {
            shapes_detect::Step::Reading => tr!("DETECT_STEP_READING"),
            shapes_detect::Step::Regions => tr!("DETECT_STEP_REGIONS"),
            shapes_detect::Step::Fitting => tr!("DETECT_STEP_FITTING"),
        };
        Progress::set(self, stage, fraction);
    }

    fn is_canceled(&self) -> bool {
        Progress::is_canceled(self)
    }
}

/// What a [Problem] says to the user.
pub trait ProblemText {
    /// What it says to the user.
    fn text(self) -> String;
}

impl ProblemText for Problem {
    fn text(self) -> String {
        match self {
            Problem::NotImage => tr!("DETECT_SHAPES_NOT_IMAGE").to_owned(),
            Problem::TooSmall => tr!("REFERENCE_IMAGE_TOO_SMALL", px = shapes_detect::MIN_SIDE),
            Problem::LowResolution { px_per_mm } => tr!(
                "REFERENCE_IMAGE_LOW_RESOLUTION",
                found = format!("{px_per_mm:.1}"),
                min = shapes_detect::MIN_PX_PER_MM
            ),
            Problem::LowContrast => tr!("REFERENCE_IMAGE_LOW_CONTRAST").to_owned(),
            Problem::Cropped => tr!("REFERENCE_IMAGE_CROPPED").to_owned(),
            Problem::NoPanel => tr!("REFERENCE_IMAGE_NO_PANEL").to_owned(),
            Problem::Unreadable => tr!("REFERENCE_IMAGE_UNREADABLE").to_owned(),
            Problem::Canceled => tr!("DETECT_SHAPES_CANCELED").to_owned(),
        }
    }
}

// For tests; here, after the code, as the translation keys' scan stops at the first
// test item.

/// [detect_layer_with], without progress.
#[cfg(test)]
pub fn detect_layer(layer: &Layer) -> Result<Shapes, Problem> {
    detect_layer_with(layer, &Progress::default())
}

/// A PNG of a dark plate with holes (see `shapes_detect::sample_plate_png`), for other
/// modules' tests.
#[cfg(test)]
pub(crate) fn sample_plate_png() -> Vec<u8> {
    shapes_detect::sample_plate_png()
}

#[cfg(test)]
mod tests {
    use image::GrayImage;

    use super::*;

    fn in_rect(x: f32, y: f32, b: [f32; 4]) -> bool {
        x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3]
    }

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// The kind of a shape: 0 for a circle, 1 for an ellipse, 2 for a rectangle.
    fn kind(p: &Placed) -> u8 {
        match p {
            _ if p.is_circle() => 0,
            Placed::Ellipse { .. } => 1,
            Placed::Rect { .. } => 2,
            Placed::Polygon { .. } => 3,
        }
    }

    #[test]
    fn each_problem_says_what_it_is() {
        let texts: Vec<String> = [
            Problem::NotImage,
            Problem::TooSmall,
            Problem::LowResolution { px_per_mm: 1.25 },
            Problem::LowContrast,
            Problem::Cropped,
            Problem::NoPanel,
            Problem::Unreadable,
            Problem::Canceled,
        ]
        .into_iter()
        .map(ProblemText::text)
        .collect();
        // Only the numbers, not the wording: it depends on the language.
        assert!(texts[1].contains("200"), "{}", texts[1]);
        assert!(
            texts[2].contains("1.2") && texts[2].contains('2'),
            "{}",
            texts[2]
        );
        // Each its own text.
        for (i, t) in texts.iter().enumerate() {
            assert!(!t.is_empty() && !texts[..i].contains(t), "{t}");
        }
    }

    #[test]
    fn a_near_round_ellipse_may_be_a_circle() {
        // An ellipse 72 × 78 px on a plate at 10 px/mm: 7.2 × 7.8 mm.
        let img = GrayImage::from_fn(600, 400, |x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let e = ((x - 300.0) / 36.0).powi(2) + ((y - 200.0) / 39.0).powi(2) <= 1.0;
            let dark = in_rect(x, y, [50.0, 50.0, 550.0, 350.0]) && !e;
            image::Luma([if dark { 20 } else { 235 }])
        });
        let mut layer = crate::document::Layer::new(1, "r".into(), "r.png".into());
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(png));
        layer.transform.scale = [0.1; 2];
        let shapes = detect_layer(&layer).unwrap();
        assert_eq!(shapes.choices.len(), 1, "{shapes:?}");
        // The ellipse, then the circle: no rounded rectangle about as close, which a hole
        // this round would also be.
        let kinds: Vec<u8> = shapes.choices[0].options.iter().map(kind).collect();
        assert_eq!(kinds, [1, 0]);
        let circle = shapes.choices[0]
            .options
            .iter()
            .find(|p| p.is_circle())
            .unwrap();
        assert!(close(circle.size()[0], 7.5, 0.15), "{circle:?}");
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
    fn a_large_image_is_reduced_first_and_gives_the_same_shapes() {
        // 4800 × 3200 px, reduced to 4096 across: the plate's shapes, at the same sizes.
        let png = shapes_detect::plate_png(8.0);
        let large = detect_layer(&reference("plate.png", png, [4800, 3200], 0.25 / 8.0));
        let small = detect_layer(&reference(
            "plate.png",
            sample_plate_png(),
            [600, 400],
            0.25,
        ));
        let (large, small) = (large.unwrap(), small.unwrap());
        let sizes = |s: &Shapes| {
            let mut v: Vec<P2> = s.groups.iter().flatten().map(Placed::size).collect();
            v.sort_by(|a, b| a[0].total_cmp(&b[0]));
            v
        };
        assert_eq!(sizes(&large).len(), sizes(&small).len());
        for (a, b) in sizes(&large).iter().zip(sizes(&small)) {
            assert!(
                close(a[0], b[0], 0.3) && close(a[1], b[1], 0.3),
                "{a:?} {b:?}"
            );
        }
        assert!(close(large.outline.unwrap().size()[0], 125.0, 0.3));
    }

    #[test]
    fn detection_says_how_far_it_is_and_stops_when_canceled() {
        let layer = reference("plate.png", sample_plate_png(), [600, 400], 0.25);
        let progress = Progress::default();
        assert!(detect_layer_with(&layer, &progress).is_ok());
        let (fraction, stage) = progress.get();
        assert!(fraction > 0.9, "{fraction}");
        assert_eq!(stage, tr!("DETECT_STEP_FITTING"));
        progress.cancel();
        assert_eq!(detect_layer_with(&layer, &progress), Err(Problem::Canceled));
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
    fn shapes_are_found_on_a_tiff_reference() {
        let dir = std::env::temp_dir().join(format!("artwork-detect-tiff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plate.tif");
        image::load_from_memory(&sample_plate_png())
            .unwrap()
            .save_with_format(&path, image::ImageFormat::Tiff)
            .unwrap();
        let mut layer = crate::template::reference::layer(1, &path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        layer.transform.scale = [0.25; 2];
        let shapes = detect_layer(&layer).unwrap();
        assert!(close(shapes.outline.unwrap().size()[0], 125.0, 0.5));
        assert_eq!(shapes.groups.len(), 3);
    }

    #[test]
    fn png_jpeg_tiff_and_pdf_references_are_read_and_svg_dxf_as_drawings() {
        let png = || sample_plate_png();
        assert!(can_detect(&reference("a.tif", png(), [600, 400], 0.25)));
        assert!(can_detect(&reference("a.TIFF", png(), [600, 400], 0.25)));
        assert!(can_detect(&reference("a.PNG", png(), [600, 400], 0.25)));
        assert!(can_detect(&reference("a.jpeg", png(), [600, 400], 0.25)));
        // A DXF's paths, as an SVG's.
        let dxf = reference("a.dxf", png(), [600, 400], 0.25);
        assert!(can_detect(&dxf) && !reads_as_image(&dxf));
        // A PDF's image only when it draws one; its paths otherwise (see
        // `template::import`), as an SVG's.
        let mut pdf = reference("a.pdf", png(), [600, 400], 0.25);
        assert!(can_detect(&pdf) && !reads_as_image(&pdf));
        assert_eq!(detect_layer(&pdf), Err(Problem::NotImage));
        let svg = reference("a.svg", png(), [600, 400], 0.25);
        assert!(can_detect(&svg) && !reads_as_image(&svg));
        pdf.pdf_image = true;
        assert!(can_detect(&pdf) && reads_as_image(&pdf));
        assert!(detect_layer(&pdf).is_ok());
        assert_eq!(detect_layer(&dxf), Err(Problem::NotImage));
        let mut broken = reference("a.png", png(), [600, 400], 0.25);
        broken.broken = true;
        assert!(!can_detect(&broken));
        // Not an image after all.
        let junk = reference("a.png", b"not a png".to_vec(), [600, 400], 0.25);
        assert_eq!(detect_layer(&junk), Err(Problem::NotImage));
    }

    #[test]
    fn the_panel_is_centered_by_its_box_wherever_it_lies_in_the_image() {
        // A dark square on white, left of the image's middle: 600 × 400 px at 0.25 mm,
        // the image's middle at (100, 100) mm.
        let img = GrayImage::from_fn(600, 400, |x, y| {
            let inside = (50..250).contains(&x) && (100..300).contains(&y);
            image::Luma([if inside { 20 } else { 235 }])
        });
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let layer = reference("a.png", png, [600, 400], 0.25);
        let c = panel_center(&layer).unwrap();
        assert!(
            (c[0] - 62.5).abs() < 0.01 && (c[1] - 100.0).abs() < 0.01,
            "{c:?}"
        );
        // Turned a quarter about its middle: the square is above it.
        let mut turned = layer.clone();
        turned.transform.rotation_deg = 90.0;
        let c = panel_center(&turned).unwrap();
        assert!(
            (c[0] - 100.0).abs() < 0.01 && (c[1] - 62.5).abs() < 0.01,
            "{c:?}"
        );
        // One tone: nothing to center.
        let mut flat = Vec::new();
        GrayImage::from_pixel(600, 400, image::Luma([200]))
            .write_to(
                &mut std::io::Cursor::new(&mut flat),
                image::ImageFormat::Png,
            )
            .unwrap();
        let flat = reference("b.png", flat, [600, 400], 0.25);
        assert_eq!(panel_center(&flat), Err(Problem::LowContrast));
        // Missing or not an image: it can't be read, rather than no panel on it.
        let mut broken = layer.clone();
        broken.broken = true;
        assert_eq!(panel_center(&broken), Err(Problem::Unreadable));
        let junk = reference("a.png", b"not a png".to_vec(), [600, 400], 0.25);
        assert_eq!(panel_center(&junk), Err(Problem::Unreadable));
    }
}
