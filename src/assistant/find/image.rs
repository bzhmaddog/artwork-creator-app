//! The images found, made ready: turned upright and cropped for the artwork, or drawn small for the
//! model, on numbered sheets.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage, imageops};

use crate::assistant::{picture, tools};
use crate::document::{Document, Orientation as Paper, P2, PageSize, shape};
use crate::render::{Scene, compose, downscale, premultiplied_pixmap};

/// Longest side of an image on a sheet, in pixels.
pub const SMALL_PX: u32 = 256;
/// The most images on a sheet, and in a row of it.
pub const ON_SHEET: usize = 24;
const COLUMNS: u32 = 6;
/// Between the images of a sheet, and the height of the band with a number.
const GAP: u32 = 4;
const BAND: u32 = 32;
/// The most memory an image may take once decoded.
const MAX_DECODED: u64 = 512 * 1024 * 1024;
/// Quality of a JPEG made from another.
const QUALITY: u8 = 95;
/// Less of an image than this isn't worth cropping.
const LEAST_CROP: f64 = 0.02;

/// The digits, each of five rows of three dots.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];
/// The side of a digit's dot, in pixels.
const DOT: u32 = 4;

/// An image's decoder, its format, and how it is to be turned.
fn decoder(data: &[u8]) -> Result<(impl ImageDecoder, ImageFormat, Orientation), String> {
    let reader = ImageReader::new(Cursor::new(data)).with_guessed_format();
    let reader = reader.map_err(|e| e.to_string())?;
    let format = reader
        .format()
        .ok_or("it isn't an image the app can read")?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    if decoder.total_bytes() > MAX_DECODED {
        return Err("it has too many pixels".into());
    }
    // What a file says wrongly of it leaves the image as it is.
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((decoder, format, turn))
}

/// The image of a file as it is meant to be seen; the first one of an animation.
pub fn upright(data: &[u8]) -> Result<DynamicImage, String> {
    let (decoder, _, turn) = decoder(data)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(turn);
    Ok(image)
}

/// The pixels of an image as it is meant to be seen, from its header.
#[cfg(test)]
pub fn size(data: &[u8]) -> Result<[u32; 2], String> {
    let (decoder, _, turn) = decoder(data)?;
    let (w, h) = decoder.dimensions();
    Ok(if turn.to_exif() >= 5 { [h, w] } else { [w, h] })
}

/// The file of an image for the artwork: upright and, for an area of this width and height, cropped
/// to its proportions around the middle. `data` itself when there is nothing to do.
pub fn for_artwork(data: Vec<u8>, area: Option<P2>) -> Result<Vec<u8>, String> {
    let (decoder, format, turn) = decoder(&data)?;
    let (w, h) = decoder.dimensions();
    let (w, h) = if turn.to_exif() >= 5 { (h, w) } else { (w, h) };
    let crop = area.and_then(|area| crop([w, h], area));
    if turn == Orientation::NoTransforms && crop.is_none() {
        drop(decoder);
        return Ok(data);
    }
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(turn);
    if let Some([w, h]) = crop {
        let (x, y) = ((image.width() - w) / 2, (image.height() - h) / 2);
        image = image.crop_imm(x, y, w, h);
    }
    let mut out = Vec::new();
    let written = if format == ImageFormat::Jpeg {
        let image = DynamicImage::from(image.into_rgb8());
        image.write_with_encoder(JpegEncoder::new_with_quality(&mut out, QUALITY))
    } else {
        image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
    };
    written.map_err(|e| e.to_string())?;
    Ok(out)
}

/// The part of an image of `px` with the proportions of `area`, if enough of it would go.
fn crop(px: [u32; 2], area: P2) -> Option<[u32; 2]> {
    let [w, h] = px.map(f64::from);
    let ratio = f64::from(area[0]) / f64::from(area[1]);
    let (cut_w, cut_h) = (w.min(h * ratio), h.min(w / ratio));
    if cut_w * cut_h > w * h * (1.0 - LEAST_CROP) {
        return None;
    }
    let whole = |v: f64, most: u32| (v.round() as u32).clamp(1, most);
    Some([whole(cut_w, px[0]), whole(cut_h, px[1])])
}

/// An image, small: only its pixels.
pub fn small(data: &[u8]) -> Result<RgbaImage, String> {
    let image = upright(data)?.into_rgba8();
    Ok(downscale(&image, SMALL_PX).into_owned())
}

/// An SVG file, small: only the shapes that it would add.
pub fn small_drawing(data: &[u8]) -> Result<RgbaImage, String> {
    const SIDE: f32 = 100.0;
    let drawing = tools::read_drawing(data, [SIDE; 2], [SIDE / 2.0; 2])?;
    let mut doc = Document {
        page: PageSize::Custom,
        custom_page_mm: [SIDE; 2],
        orientation: Paper::Portrait,
        layers: drawing.nodes,
        ..Document::default()
    };
    let dpi = SMALL_PX as f32 / SIDE * 25.4;
    shape::prepare_export(&mut doc, dpi);
    let scene = Scene::new(&doc, None, &[], Default::default(), Default::default());
    let drawn = compose(&scene, dpi, false)?;
    // Opaque: its page is white.
    RgbaImage::from_raw(drawn.width(), drawn.height(), drawn.data().to_vec())
        .ok_or_else(|| "it can't be drawn".into())
}

/// The images on one sheet, each under its number, as JPEG.
pub fn sheet(images: &[(usize, RgbaImage)]) -> Result<Vec<u8>, String> {
    let count = images.len().clamp(1, ON_SHEET) as u32;
    let columns = count.min(COLUMNS);
    let (cell_w, cell_h) = (SMALL_PX + GAP, SMALL_PX + BAND + GAP);
    let size = [
        columns * cell_w - GAP,
        count.div_ceil(columns) * cell_h - GAP,
    ];
    let mut page = RgbaImage::from_pixel(size[0], size[1], Rgba([255; 4]));
    for (i, (number, image)) in images.iter().take(ON_SHEET).enumerate() {
        let i = i as u32;
        let (left, top) = (i % columns * cell_w, i / columns * cell_h);
        let band = RgbaImage::from_pixel(SMALL_PX, BAND, Rgba([32, 32, 32, 255]));
        imageops::replace(&mut page, &band, left.into(), top.into());
        write_number(&mut page, *number, [left + 8, top + (BAND - 5 * DOT) / 2]);
        let image = downscale(image, SMALL_PX);
        let x = left + (SMALL_PX - image.width()) / 2;
        let y = top + BAND + (SMALL_PX - image.height()) / 2;
        imageops::overlay(&mut page, &*image, x.into(), y.into());
    }
    picture::jpeg(&premultiplied_pixmap(&page).ok_or("the sheet can't be drawn")?)
}

fn write_number(page: &mut RgbaImage, number: usize, at: [u32; 2]) {
    let dot = RgbaImage::from_pixel(DOT, DOT, Rgba([255; 4]));
    for (i, digit) in number.to_string().bytes().enumerate() {
        for (row, dots) in DIGITS[usize::from(digit - b'0')].iter().enumerate() {
            for column in (0..3).filter(|c| dots >> (2 - c) & 1 == 1) {
                let x = at[0] + (i as u32 * 4 + column) * DOT;
                let y = at[1] + row as u32 * DOT;
                imageops::replace(page, &dot, x.into(), y.into());
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use base64::Engine;

    /// `w` x `h` pixels, red in the left half and blue in the right one.
    pub fn halves(w: u32, h: u32) -> DynamicImage {
        let color = |x| if x < w / 2 { [255, 0, 0] } else { [0, 0, 255] };
        image::RgbImage::from_fn(w, h, |x, _| image::Rgb(color(x))).into()
    }

    pub fn encoded(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// A JPEG file with the EXIF data of a phone: its orientation, and the place, "SECRET-PLACE".
    pub fn photo(image: &DynamicImage, orientation: u8) -> Vec<u8> {
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        // 0x112, a short; 0x10e, the description, 13 bytes at 38.
        exif.extend([0x12, 1, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0]);
        exif.extend([0x0e, 1, 2, 0, 13, 0, 0, 0, 38, 0, 0, 0]);
        exif.extend([0; 4]);
        exif.extend(b"SECRET-PLACE\0");
        let jpeg = encoded(image, ImageFormat::Jpeg);
        let mut out = jpeg[..2].to_vec();
        out.extend([0xff, 0xe1]);
        out.extend((exif.len() as u16 + 2).to_be_bytes());
        out.extend(exif);
        out.extend(&jpeg[2..]);
        out
    }

    fn near(pixel: &Rgba<u8>, color: [u8; 3]) -> bool {
        (pixel.0.iter().zip(color)).all(|(a, b)| a.abs_diff(b) <= 24)
    }

    #[test]
    fn a_phone_photo_is_upright() {
        // Turned a quarter clockwise to be seen: its left is up.
        let data = photo(&halves(80, 40), 6);
        assert_eq!(size(&data), Ok([40, 80]));
        let made = for_artwork(data.clone(), None).unwrap();
        assert_eq!(image::guess_format(&made).unwrap(), ImageFormat::Jpeg);
        for image in [
            image::load_from_memory(&made).unwrap().into_rgba8(),
            small(&data).unwrap(),
        ] {
            assert_eq!(image.dimensions(), (40, 80));
            assert!(near(image.get_pixel(20, 10), [255, 0, 0]));
            assert!(near(image.get_pixel(20, 70), [0, 0, 255]));
        }
        // One that is upright stays the same file.
        let data = photo(&halves(80, 40), 1);
        assert_eq!(for_artwork(data.clone(), None).unwrap(), data);
    }

    #[test]
    fn the_middle_is_kept_when_cropped() {
        let data = encoded(&halves(400, 100), ImageFormat::Png);
        let made = for_artwork(data.clone(), Some([50.0, 50.0])).unwrap();
        let image = image::load_from_memory(&made).unwrap().into_rgba8();
        assert_eq!(image.dimensions(), (100, 100));
        assert!(near(image.get_pixel(49, 50), [255, 0, 0]));
        assert!(near(image.get_pixel(50, 50), [0, 0, 255]));
        // Not for so little.
        let area = Some([401.0, 99.0]);
        assert_eq!(for_artwork(data.clone(), area).unwrap(), data);
        let thin = for_artwork(data, Some([0.1, 500.0])).unwrap();
        assert_eq!(size(&thin), Ok([1, 100]));
    }

    #[test]
    fn the_first_frame_of_a_gif() {
        use image::codecs::gif::GifEncoder;
        let mut data = Vec::new();
        let frame = |c| image::Frame::new(RgbaImage::from_pixel(60, 30, Rgba(c)));
        GifEncoder::new(&mut data)
            .encode_frames([frame([255, 0, 0, 255]), frame([0, 0, 255, 255])])
            .unwrap();
        let made = for_artwork(data, Some([10.0, 10.0])).unwrap();
        let image = image::load_from_memory(&made).unwrap().into_rgba8();
        assert_eq!(image.dimensions(), (30, 30));
        assert!(near(image.get_pixel(15, 15), [255, 0, 0]));
    }

    #[test]
    fn a_cmyk_jpeg_keeps_its_colors() {
        // 16 x 16 pixels of red, as image editors write them: with Adobe's mark, inverted.
        let data = base64::engine::general_purpose::STANDARD
            .decode(include_str!("cmyk.txt").trim())
            .unwrap();
        for image in [
            small(&data).unwrap(),
            image::load_from_memory(&for_artwork(data.clone(), Some([1.0, 2.0])).unwrap())
                .unwrap()
                .into_rgba8(),
        ] {
            let pixel = image.get_pixel(4, 8);
            assert!(near(pixel, [255, 0, 0]), "{pixel:?}");
        }
    }

    #[test]
    fn what_isnt_an_image_is_refused() {
        for data in [&b""[..], b"<html></html>", &[0xff, 0xd8, 0xff, 0xe0]] {
            assert!(for_artwork(data.to_vec(), None).is_err());
            assert!(small(data).is_err());
        }
    }

    #[test]
    fn a_drawing_is_shown_by_its_shapes() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>\
                   <rect width='40' height='20' fill='#ff0000'/><text>Hi</text></svg>";
        let image = small_drawing(svg.as_bytes()).unwrap();
        assert_eq!(image.dimensions(), (256, 256));
        assert!(near(image.get_pixel(128, 128), [255, 0, 0]));
        assert!(near(image.get_pixel(5, 128), [255, 0, 0]));
        assert!(near(image.get_pixel(128, 20), [255, 255, 255]));
    }

    #[test]
    fn a_sheet_has_every_image_under_its_number() {
        let images: Vec<_> = (0..8)
            .map(|i| (i + 95, halves(600, 300).thumbnail(256, 256).into_rgba8()))
            .collect();
        let data = sheet(&images).unwrap();
        let page = image::load_from_memory(&data).unwrap().into_rgba8();
        assert_eq!(page.dimensions(), (6 * 260 - 4, 2 * 292 - 4));
        // The last one: its left half, and white above it.
        assert!(near(page.get_pixel(260 + 60, 292 + 32 + 128), [255, 0, 0]));
        assert!(near(
            page.get_pixel(260 + 60, 292 + 32 + 10),
            [255, 255, 255]
        ));
        // The 1 of 102: its foot.
        assert!(near(
            page.get_pixel(260 + 8 + 6, 292 + 6 + 18),
            [255, 255, 255]
        ));
        assert!(near(page.get_pixel(260 + 100, 292 + 6 + 18), [32, 32, 32]));
    }
}
