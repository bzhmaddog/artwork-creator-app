//! The template editor's reference: a DXF, SVG, PNG, JPEG or PDF file the template's shapes are
//! drawn over, shown at its true size as an image layer below every element. Only the
//! editor shows it (see `template::edit`).

use std::path::Path;
use std::sync::Arc;

use crate::document::{Layer, P2};
use crate::i18n::tr;

/// The files a reference can be.
pub const EXTENSIONS: &[&str] = &["dxf", "svg", "png", "jpg", "jpeg", "pdf"];
/// As [EXTENSIONS], with DWG when a converter is installed (see `template::dwg`).
pub const EXTENSIONS_WITH_DWG: &[&str] = &["dxf", "dwg", "svg", "png", "jpg", "jpeg", "pdf"];
/// Pixels per mm the drawings (DXF, SVG, PDF) are rendered at, unless that makes them
/// larger than `MAX_SIDE`.
const PX_PER_MM: f64 = 10.0;
/// Largest width or height of a rendered drawing, in pixels.
const MAX_SIDE: f64 = 4096.0;
/// Width of a DXF's lines, in mm.
const DXF_LINE_MM: f64 = 0.3;

/// What a reference file looks like: PNG bytes, its pixel size, and its size in mm.
struct Rendered {
    png: Vec<u8>,
    size_px: [u32; 2],
    size_mm: P2,
    /// Its size is a guess: an image that doesn't say its resolution, taken at 96 DPI.
    guessed: bool,
    /// A PDF whose page draws an image (a scan): shapes can be detected on it.
    pdf_image: bool,
}

/// A reference loaded by [load]: its layer, and whether its size is a guess (an image
/// that doesn't say its resolution, taken at 96 DPI): the user should then set it.
pub struct Loaded {
    pub layer: Layer,
    pub size_guessed: bool,
}

/// The reference layer of the file at `path`, at its true size, centered on (0, 0). Its
/// image is in its `data`, as a PNG, to be loaded as any image layer's.
pub fn layer(id: u64, path: &Path) -> Result<Layer, String> {
    load(id, path).map(|l| l.layer)
}

/// As [layer], saying also whether its size is a guess.
pub fn load(id: u64, path: &Path) -> Result<Loaded, String> {
    load_with_units(id, path, None)
}

/// As [load], a DXF read at `units` mm per drawing unit when given (its size then no
/// guess), else as its header says. `units` is ignored for other files.
pub fn load_with_units(id: u64, path: &Path, units: Option<f64>) -> Result<Loaded, String> {
    let r = render(path, units)?;
    // A DXF converted from a DWG is named after the DWG: the file the user chose.
    let file = crate::template::dwg::converted_from(path).unwrap_or_else(|| {
        path.file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let mut l = Layer::new(
        id,
        tr!("REFERENCE_LAYER_NAME", file = file),
        path.to_owned(),
    );
    l.size_px = r.size_px;
    l.data = Some(Arc::new(r.png));
    l.pdf_image = r.pdf_image;
    l.transform.center = [0.0, 0.0];
    l.transform.scale = [
        r.size_mm[0] / r.size_px[0] as f32,
        r.size_mm[1] / r.size_px[1] as f32,
    ];
    Ok(Loaded {
        layer: l,
        size_guessed: r.guessed,
    })
}

/// The sizes the file at `path` may truly have in mm, as [load] places it: its true size,
/// or the guess for an image that doesn't say its resolution; for a DXF whose units are
/// in doubt (see `template::geom::units_doubt`), in inches then in millimeters (its frame lies the same in any units: see
/// `template::geom::dxf_frame`). Empty if it can't be read.
pub fn file_sizes_mm(path: &Path) -> Vec<P2> {
    let Ok(r) = render(path, None) else {
        return Vec::new();
    };
    let doubt = (path.extension()).is_some_and(|x| x.eq_ignore_ascii_case("dxf"))
        && crate::template::geom::units_guess(path).is_some();
    let mut sizes = vec![r.size_mm];
    if doubt {
        sizes.push(r.size_mm.map(|v| v / 25.4));
    }
    sizes
}

fn render(path: &Path, units: Option<f64>) -> Result<Rendered, String> {
    let fail = |e: &dyn std::fmt::Display| tr!("CANNOT_OPEN_FILE", path = path.display(), e = e);
    let data = std::fs::read(path).map_err(|e| fail(&e))?;
    let ext = path
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => png(data).map_err(|e| fail(&e)),
        "jpg" | "jpeg" => jpeg(&data).map_err(|e| fail(&e)),
        "svg" => svg(&data).map_err(|e| fail(&e)),
        "pdf" => pdf(data).map_err(|e| fail(&e)),
        "dxf" => dxf(path, units).map_err(|e| fail(&e)),
        _ => Err(fail(&"?")),
    }
}

/// Pixels per mm for a drawing of `size` mm: `PX_PER_MM`, less for a large one.
fn px_per_mm(size: [f64; 2]) -> f64 {
    PX_PER_MM.min(MAX_SIDE / size[0].max(size[1]).max(1.0))
}

/// The file as it is; its size from its resolution, 96 DPI when it says none.
fn png(data: Vec<u8>) -> Result<Rendered, String> {
    let decoder = ::png::Decoder::new(std::io::Cursor::new(&data));
    let reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let size_px = [info.width, info.height];
    let mm_per_px = match info.pixel_dims {
        Some(d) if d.unit == ::png::Unit::Meter && d.xppu > 0 && d.yppu > 0 => {
            Some([1000.0 / d.xppu as f32, 1000.0 / d.yppu as f32])
        }
        _ => None,
    };
    let guessed = mm_per_px.is_none();
    let mm_per_px = mm_per_px.unwrap_or([25.4 / 96.0; 2]);
    Ok(Rendered {
        size_mm: [
            size_px[0] as f32 * mm_per_px[0],
            size_px[1] as f32 * mm_per_px[1],
        ],
        size_px,
        png: data,
        guessed,
        pdf_image: false,
    })
}

/// Decoded, turned as its EXIF orientation says (a phone's photo comes upright), and
/// made a PNG (no larger than `MAX_SIDE`); its size from its resolution, the JFIF header's
/// or else the EXIF's, 96 DPI when neither says. The JFIF header holds whole numbers, so a
/// resolution per centimeter is often rounded there (86 for 86.9): when the EXIF's is
/// within that rounding, it is the same resolution, more precise, and wins.
fn jpeg(data: &[u8]) -> Result<Rendered, String> {
    use image::ImageDecoder;
    use image::metadata::Orientation;
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(data))
        .map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let exif = decoder.exif_metadata().ok().flatten();
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let exif_dpi = exif.as_deref().and_then(exif_dpi);
    let dpi = match (jfif_dpi(data), exif_dpi) {
        (Some((j, step)), Some(e)) if (0..2).all(|i| (j[i] - e[i]).abs() < step) => Some(e),
        (Some((j, _)), _) => Some(j),
        (None, e) => e,
    };
    let guessed = dpi.is_none();
    let dpi = dpi.unwrap_or([96.0; 2]);
    // Turned a quarter, its columns are its rows.
    let turned = matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let [dx, dy] = if turned { [dpi[1], dpi[0]] } else { dpi };
    let size_mm = [
        img.width() as f32 * 25.4 / dx,
        img.height() as f32 * 25.4 / dy,
    ];
    if img.width().max(img.height()) as f64 > MAX_SIDE {
        let side = MAX_SIDE as u32;
        img = img.resize(side, side, image::imageops::FilterType::Triangle);
    }
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(Rendered {
        png,
        size_px: [img.width(), img.height()],
        size_mm,
        guessed,
        pdf_image: false,
    })
}

/// The resolution a JPEG's JFIF header gives, in dots per inch (x, y), and the step of its
/// whole numbers in dots per inch (1, or 2.54 for a resolution per centimeter); `None`
/// when it has none, or gives only the pixels' proportions.
fn jfif_dpi(data: &[u8]) -> Option<([f32; 2], f32)> {
    let mut i = 2;
    // Its segments, up to the image data.
    while i + 4 <= data.len() && data[i] == 0xFF {
        let marker = data[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        let segment = data.get(i + 4..i + 2 + len)?;
        if marker == 0xE0 && segment.len() >= 12 && segment.starts_with(b"JFIF\0") {
            let per_inch = match segment[7] {
                1 => 1.0,
                2 => 2.54,
                _ => return None,
            };
            let x = u16::from_be_bytes([segment[8], segment[9]]) as f32;
            let y = u16::from_be_bytes([segment[10], segment[11]]) as f32;
            return (x > 0.0 && y > 0.0).then_some(([x * per_inch, y * per_inch], per_inch));
        }
        i += 2 + len;
    }
    None
}

/// The resolution an EXIF block (its TIFF data) gives, in dots per inch (x, y): its
/// first directory's XResolution and YResolution, in inches or centimeters as its
/// ResolutionUnit says (inches when it doesn't).
fn exif_dpi(tiff: &[u8]) -> Option<[f32; 2]> {
    let little = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b = [*tiff.get(at)?, *tiff.get(at + 1)?];
        Some(if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let (mut x, mut y, mut per_inch) = (None, None, 1.0);
    for k in 0..u16_at(ifd)? as usize {
        let entry = ifd + 2 + 12 * k;
        let rational = || -> Option<f32> {
            let at = u32_at(entry + 8)? as usize;
            let (num, den) = (u32_at(at)?, u32_at(at + 4)?);
            (num > 0 && den > 0).then(|| num as f32 / den as f32)
        };
        match u16_at(entry)? {
            0x011A => x = rational(),
            0x011B => y = rational(),
            // ResolutionUnit: 2 inches, 3 centimeters.
            0x0128 if u16_at(entry + 8)? == 3 => per_inch = 2.54,
            _ => {}
        }
    }
    Some([x? * per_inch, y? * per_inch])
}

/// Rendered with resvg; its size as the SVG says (CSS pixels, 96 to the inch, without
/// units).
fn svg(data: &[u8]) -> Result<Rendered, String> {
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let mm = [
        size.width() as f64 * 25.4 / 96.0,
        size.height() as f64 * 25.4 / 96.0,
    ];
    let k = px_per_mm(mm);
    let px = size_px(mm, k);
    let mut pixmap = tiny_skia::Pixmap::new(px[0], px[1]).ok_or("empty")?;
    let s = (k * 25.4 / 96.0) as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(s, s),
        &mut pixmap.as_mut(),
    );
    encode(pixmap, mm, !svg_has_real_size(data))
}

/// The first page, rendered with hayro on white paper; its size in points (72 to the
/// inch).
fn pdf(data: Vec<u8>) -> Result<Rendered, String> {
    use hayro::hayro_interpret::InterpreterSettings;
    let pdf = hayro::hayro_syntax::Pdf::new(data).map_err(|e| format!("{e:?}"))?;
    let page = pdf.pages().first().ok_or("no page")?;
    let pdf_image = draws_image(page);
    let (w, h) = page.render_dimensions();
    let mm = [w as f64 * 25.4 / 72.0, h as f64 * 25.4 / 72.0];
    let k = (px_per_mm(mm) * 25.4 / 72.0) as f32;
    // On white, as the page is shown: unpainted, it is paper, not a cutout (a scan
    // placed with margins would otherwise be taken as the panel when centering).
    let settings = hayro::PixmapSettings {
        x_scale: k,
        y_scale: k,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let rendered = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &settings,
    );
    let px = [rendered.width() as u32, rendered.height() as u32];
    let rgba = rendered.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::Alpha);
    let img = image::RgbaImage::from_raw(px[0], px[1], rgba).ok_or("empty")?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(Rendered {
        png,
        size_px: px,
        size_mm: [mm[0] as f32, mm[1] as f32],
        guessed: false,
        pdf_image,
    })
}

/// Whether `page` draws an image (a scan, a photo), not only paths and text.
fn draws_image(page: &hayro::hayro_syntax::page::Page<'_>) -> bool {
    use hayro::hayro_interpret::font::GlyphRun;
    use hayro::hayro_interpret::kurbo::{Affine, BezPath, Rect};
    use hayro::hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
    };
    /// Draws nothing; notes an image drawn.
    struct Spy(bool);
    impl Device<'_> for Spy {
        fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
        fn push_clip_path(&mut self, _: &ClipPath) {}
        fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'_>>, _: BlendMode) {}
        fn draw_glyph_run(&mut self, _: &GlyphRun<'_, '_>, _: DrawProps<'_>, _: &DrawMode) {}
        fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {
            self.0 = true;
        }
        fn pop_clip(&mut self) {}
        fn pop_transparency_group(&mut self) {}
    }
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        Affine::IDENTITY,
        Rect::new(0.0, 0.0, w as f64, h as f64),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut spy = Spy(false);
    interpret_page(page, &mut context, &mut spy);
    spy.0
}

/// Its lines drawn in black on white paper, as a PDF is shown (transparent, they would be
/// black on a dark canvas), in its frame (see `template::geom::dxf_frame`), at
/// `units` mm per drawing unit when given, else as its header says.
fn dxf(path: &Path, units: Option<f64>) -> Result<Rendered, String> {
    let items = crate::template::geom::read(path, units)?;
    // A drawing without units is taken in inches (see `template::mm_per_unit`): a guess,
    // unless the units were given.
    let guessed = units.is_none()
        && dxf::Drawing::load_file(path)
            .is_ok_and(|d| d.header.default_drawing_units == dxf::enums::Units::Unitless);
    let (lo, hi) = crate::template::geom::dxf_frame(path, &items, units).ok_or("empty")?;
    let mm = [hi[0] - lo[0], hi[1] - lo[1]];
    let k = px_per_mm(mm);
    let px = size_px(mm, k);
    let mut pixmap = tiny_skia::Pixmap::new(px[0], px[1]).ok_or("empty")?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let paint = tiny_skia::Paint {
        anti_alias: true,
        ..Default::default()
    };
    let stroke = tiny_skia::Stroke {
        width: ((DXF_LINE_MM * k) as f32).max(1.0),
        ..Default::default()
    };
    // Items are y up.
    let at = |[x, y]: [f64; 2]| (((x - lo[0]) * k) as f32, ((hi[1] - y) * k) as f32);
    for (points, closed) in crate::template::item_paths(&items) {
        let mut pb = tiny_skia::PathBuilder::new();
        for (i, p) in points.iter().enumerate() {
            let (x, y) = at(*p);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if closed {
            pb.close();
        }
        if let Some(path) = pb.finish() {
            pixmap.stroke_path(
                &path,
                &paint,
                &stroke,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }
    encode(pixmap, mm, guessed)
}

/// Pixels for `mm` at `k` pixels per mm, at least one.
fn size_px(mm: [f64; 2], k: f64) -> [u32; 2] {
    mm.map(|v| ((v * k).round() as u32).max(1))
}

fn encode(pixmap: tiny_skia::Pixmap, mm: [f64; 2], guessed: bool) -> Result<Rendered, String> {
    let size_px = [pixmap.width(), pixmap.height()];
    let png = pixmap.encode_png().map_err(|e| e.to_string())?;
    Ok(Rendered {
        png,
        size_px,
        size_mm: [mm[0] as f32, mm[1] as f32],
        guessed,
        pdf_image: false,
    })
}

/// Whether an SVG says its size in real units: a `width` and a `height` in mm, cm, in,
/// pt, pc or Q on its root. Without them (pixels, no unit, a percentage, or only a
/// `viewBox`), it is sized at 96 CSS pixels to the inch, a guess.
fn svg_has_real_size(data: &[u8]) -> bool {
    let unzipped;
    let data = if data.starts_with(&[0x1f, 0x8b]) {
        match usvg::decompress_svgz(data) {
            Ok(d) => {
                unzipped = d;
                &unzipped[..]
            }
            Err(_) => return false,
        }
    } else {
        data
    };
    let Ok(text) = std::str::from_utf8(data) else {
        return false;
    };
    let Ok(doc) = usvg::roxmltree::Document::parse(text) else {
        return false;
    };
    let root = doc.root_element();
    let real = |name: &str| {
        root.attribute(name).is_some_and(|v| {
            let unit = v.trim().trim_start_matches(|c: char| {
                c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')
            });
            let number = &v.trim()[..v.trim().len() - unit.len()];
            number.parse::<f64>().is_ok_and(|n| n > 0.0)
                && matches!(
                    unit.trim().to_ascii_lowercase().as_str(),
                    "mm" | "cm" | "in" | "pt" | "pc" | "q"
                )
        })
    };
    real("width") && real("height")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_come_at_their_true_size() {
        let dir = std::env::temp_dir().join(format!("artwork-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("r.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50"><rect x="10" y="10" width="80" height="30" fill="red"/></svg>"#,
        )
        .unwrap();
        let l = layer(1, &svg).unwrap();
        let [w, h] = l.size_mm();
        assert!(
            (w - 100.0).abs() < 0.2 && (h - 50.0).abs() < 0.2,
            "{w} x {h}"
        );
        assert_eq!(l.size_px, [1000, 500]);
        assert!(image::load_from_memory(l.data.as_ref().unwrap()).is_ok());

        let dxf = crate::template::tests::fixture()
            .sources
            .iter()
            .find(|s| s.path.extension().is_some_and(|x| x == "dxf"))
            .map(|s| s.path.clone())
            .unwrap();
        let l = layer(2, &dxf).unwrap();
        assert!(l.size_mm()[0] > 10.0);
        assert!(image::load_from_memory(l.data.as_ref().unwrap()).is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A JPEG of `w` x `h` pixels, at `density` in its JFIF header if given, with `exif`
    /// (TIFF data) if given.
    fn small_jpeg(
        w: u32,
        h: u32,
        density: Option<image::codecs::jpeg::PixelDensity>,
        exif: Option<Vec<u8>>,
    ) -> Vec<u8> {
        use image::ImageEncoder;
        use image::codecs::jpeg::{JpegEncoder, PixelDensity, PixelDensityUnit};
        let img = image::RgbImage::from_fn(w, h, |x, _| image::Rgb([(x % 256) as u8, 0, 0]));
        let mut out = Vec::new();
        let mut encoder = JpegEncoder::new(&mut out);
        encoder.set_pixel_density(match density {
            Some(d) => d,
            None => PixelDensity {
                density: (1, 1),
                unit: PixelDensityUnit::PixelAspectRatio,
            },
        });
        if let Some(exif) = exif {
            encoder.set_exif_metadata(exif).unwrap();
        }
        encoder
            .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        out
    }

    /// Little-endian EXIF data with one directory: an orientation, and a resolution of
    /// `num` / `den` per centimeter.
    fn exif(orientation: u16, num: u32, den: u32) -> Vec<u8> {
        let mut t = b"II*\0".to_vec();
        t.extend(8u32.to_le_bytes());
        t.extend(4u16.to_le_bytes());
        // Entries (12 bytes each) from 10, then 4 for the next directory: values at 62.
        let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, value: u32| {
            t.extend(tag.to_le_bytes());
            t.extend(kind.to_le_bytes());
            t.extend(1u32.to_le_bytes());
            t.extend(value.to_le_bytes());
        };
        entry(&mut t, 0x0112, 3, orientation as u32);
        entry(&mut t, 0x011A, 5, 62);
        entry(&mut t, 0x011B, 5, 70);
        entry(&mut t, 0x0128, 3, 3);
        t.extend(0u32.to_le_bytes());
        for _ in 0..2 {
            t.extend(num.to_le_bytes());
            t.extend(den.to_le_bytes());
        }
        t
    }

    #[test]
    fn a_jpeg_comes_at_its_resolution_and_upright() {
        use image::codecs::jpeg::{PixelDensity, PixelDensityUnit};
        let dir =
            std::env::temp_dir().join(format!("artwork-reference-jpg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let size = |data: Vec<u8>, name: &str| {
            let path = dir.join(name);
            std::fs::write(&path, data).unwrap();
            let l = layer(1, &path).unwrap();
            assert!(image::load_from_memory(l.data.as_ref().unwrap()).is_ok());
            (l.size_mm(), l.size_px)
        };
        let near = |[w, h]: P2, [ew, eh]: P2| (w - ew).abs() < 0.1 && (h - eh).abs() < 0.1;
        // 200 DPI in its JFIF header: 400 x 200 px are 50.8 x 25.4 mm.
        let (mm, px) = size(
            small_jpeg(400, 200, Some(PixelDensity::dpi(200)), None),
            "a.jpg",
        );
        assert!(near(mm, [50.8, 25.4]), "{mm:?}");
        assert_eq!(px, [400, 200]);
        assert!(!load(1, &dir.join("a.jpg")).unwrap().size_guessed);
        // No resolution: 96 DPI, a guess.
        let (mm, _) = size(small_jpeg(96, 48, None, None), "b.jpeg");
        assert!(near(mm, [25.4, 12.7]), "{mm:?}");
        assert!(load(1, &dir.join("b.jpeg")).unwrap().size_guessed);
        // Its EXIF's, 40 per cm (101.6 DPI), turned a quarter (6: 90° clockwise).
        let (mm, px) = size(small_jpeg(400, 200, None, Some(exif(6, 40, 1))), "c.JPG");
        assert_eq!(px, [200, 400]);
        assert!(near(mm, [50.0, 100.0]), "{mm:?}");
        // 86 per cm in its JFIF header, rounded from its EXIF's 86.9: 869 px are 100 mm,
        // not 101 mm.
        let per_cm = PixelDensity {
            density: (86, 86),
            unit: PixelDensityUnit::Centimeters,
        };
        let (mm, _) = size(
            small_jpeg(869, 869, Some(per_cm), Some(exif(1, 869, 10))),
            "d.jpg",
        );
        assert!(near(mm, [100.0, 100.0]), "{mm:?}");
        // A JFIF header and an EXIF that disagree: the JFIF header's.
        let (mm, _) = size(
            small_jpeg(400, 200, Some(PixelDensity::dpi(200)), Some(exif(1, 40, 1))),
            "e.jpg",
        );
        assert!(near(mm, [50.8, 25.4]), "{mm:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_png_without_resolution_is_a_guess() {
        let dir =
            std::env::temp_dir().join(format!("artwork-reference-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = |name: &str, per_meter: Option<u32>| {
            let path = dir.join(name);
            let mut out = Vec::new();
            {
                let mut e = ::png::Encoder::new(&mut out, 100, 50);
                e.set_color(::png::ColorType::Grayscale);
                e.set_pixel_dims(per_meter.map(|p| ::png::PixelDimensions {
                    xppu: p,
                    yppu: p,
                    unit: ::png::Unit::Meter,
                }));
                let mut w = e.write_header().unwrap();
                w.write_image_data(&[128; 100 * 50]).unwrap();
            }
            std::fs::write(&path, out).unwrap();
            load(1, &path).unwrap()
        };
        // 10 px per mm: 10 x 5 mm, known.
        let known = png("a.png", Some(10_000));
        assert!(!known.size_guessed);
        let [w, h] = known.layer.size_mm();
        assert!(
            (w - 10.0).abs() < 0.01 && (h - 5.0).abs() < 0.01,
            "{w} x {h}"
        );
        // None: 96 DPI, a guess.
        assert!(png("b.png", None).size_guessed);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_svg_or_dxf_without_real_units_is_a_guess() {
        let size = |attrs: &str| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {attrs}/>"#);
            svg_has_real_size(svg.as_bytes())
        };
        assert!(size(r#"width="10mm" height="5mm""#));
        assert!(size(r#"width=" 2.5in " height="1.2cm""#));
        assert!(size(r#"width="72pt" height="6pc""#));
        // Pixels, no unit, a percentage, only one, or only a viewBox: a guess.
        assert!(!size(r#"width="100px" height="50px""#));
        assert!(!size(r#"width="100" height="50""#));
        assert!(!size(r#"width="100%" height="100%""#));
        assert!(!size(r#"width="10mm""#));
        assert!(!size(r#"viewBox="0 0 100 50""#));

        // A DXF without units is taken in inches: a guess.
        let dxf = crate::template::tests::fixture()
            .sources
            .iter()
            .find(|s| s.path.extension().is_some_and(|x| x == "dxf"))
            .map(|s| s.path.clone())
            .unwrap();
        let units = dxf::Drawing::load_file(&dxf)
            .unwrap()
            .header
            .default_drawing_units;
        let guessed = load(1, &dxf).unwrap().size_guessed;
        assert_eq!(guessed, units == dxf::enums::Units::Unitless, "{units:?}");
    }

    /// A one-page PDF of `w` x `h` points drawing `content`, offsets and all.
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
    fn a_pdf_comes_at_its_page_size() {
        let dir =
            std::env::temp_dir().join(format!("artwork-reference-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("r.pdf");
        // 100 x 50 mm.
        std::fs::write(&pdf, small_pdf(283, 142, SQUARE)).unwrap();
        let l = layer(1, &pdf).unwrap();
        let [w, h] = l.size_mm();
        assert!(
            (w - 99.8).abs() < 0.3 && (h - 50.1).abs() < 0.3,
            "{w} x {h}"
        );
        let img = image::load_from_memory(l.data.as_ref().unwrap())
            .unwrap()
            .to_rgba8();
        // The square is drawn: some pixel is opaque black.
        assert!(img.pixels().any(|p| p.0 == [0, 0, 0, 255]));
        // Paths only: no image to detect shapes on.
        assert!(!l.pdf_image);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A black square, as a path.
    const SQUARE: &str = "0 0 0 rg 10 10 50 50 re f";

    #[test]
    fn the_panel_on_a_pdf_is_found_on_its_white_page() {
        let dir = std::env::temp_dir().join(format!(
            "artwork-reference-pdf-center-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("page.pdf");
        // A white page (as an exported drawing or a scan fills it), a black square off its
        // middle: from 20 to 100 pt across, 30 to 130 pt up from the bottom of 142.
        let content = "1 1 1 rg 0 0 283 142 re f 0 0 0 rg 20 30 80 100 re f";
        std::fs::write(&pdf, small_pdf(283, 142, content)).unwrap();
        let l = layer(1, &pdf).unwrap();
        let c = crate::template::detect::panel_center(&l).unwrap();
        // The page centered on (0, 0): its middle 141.5 pt across and 71 pt down.
        let mm = |pt: f32| pt * 25.4 / 72.0;
        let expected = [mm(60.0 - 141.5), mm(62.0 - 71.0)];
        assert!(
            (c[0] - expected[0]).abs() < 0.3 && (c[1] - expected[1]).abs() < 0.3,
            "{c:?} instead of {expected:?}"
        );
        // A scan placed with margins, nothing painted around it: an 8 × 4 px light image,
        // 240 × 120 pt from (20, 10) pt, a dark block on its pixels 1 to 4 across and 1
        // to 2 down (50 to 170 pt across, 42 to 102 pt down).
        let light = "E6".repeat(8);
        let row = format!("E6{}{}", "14".repeat(4), "E6".repeat(3));
        let hex = format!("{light}{row}{row}{light}");
        let content =
            format!("q 240 0 0 120 20 10 cm BI /W 8 /H 4 /CS /G /BPC 8 /F /AHx ID {hex}> EI Q");
        std::fs::write(&pdf, small_pdf(283, 142, &content)).unwrap();
        let l = layer(1, &pdf).unwrap();
        let c = crate::template::detect::panel_center(&l).unwrap();
        let expected = [mm(110.0 - 141.5), mm(72.0 - 71.0)];
        assert!(
            (c[0] - expected[0]).abs() < 0.3 && (c[1] - expected[1]).abs() < 0.3,
            "{c:?} instead of {expected:?}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_pdf_drawing_an_image_says_so() {
        let dir = std::env::temp_dir().join(format!(
            "artwork-reference-pdf-image-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("scan.pdf");
        // A 2 x 2 gray image, inline, over the page.
        let image = "q 283 0 0 142 0 0 cm BI /W 2 /H 2 /CS /G /BPC 8 /F /AHx ID 00FFFF00> EI Q";
        std::fs::write(&pdf, small_pdf(283, 142, image)).unwrap();
        let l = layer(1, &pdf).unwrap();
        assert!(l.pdf_image);
        assert!(crate::template::detect::can_detect(&l));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_dxf_reference_is_shown_at_its_frame_and_the_units_given() {
        let c16 = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/drawings/C16.dxf"
        ));
        let mm = |l: &Loaded| {
            [
                l.layer.size_px[0] as f32 * l.layer.transform.scale[0],
                l.layer.size_px[1] as f32 * l.layer.transform.scale[1],
            ]
        };
        let given = load_with_units(1, c16, Some(1.0)).unwrap();
        assert!(!given.size_guessed);
        let size = mm(&given);
        assert!(
            (size[0] - 635.27).abs() < 0.05 && (size[1] - 461.27).abs() < 0.05,
            "{size:?}"
        );
        let guessed = load(1, c16).unwrap();
        assert!(guessed.size_guessed);
        let inches = mm(&guessed);
        assert!((inches[0] / size[0] - 25.4).abs() < 0.01, "{inches:?}");
    }

    #[test]
    fn a_dxf_reference_is_drawn_on_white_paper() {
        let c16 = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/drawings/C16.dxf"
        ));
        let png = dxf(c16, Some(1.0)).unwrap().png;
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        // A corner, off the drawing's lines: opaque white, not see-through.
        assert_eq!(img.get_pixel(1, 1).0, [255, 255, 255, 255]);
    }
}
