//! The pictures sent to a model: JPEG, several times smaller than PNG, as each round of a
//! request sends the earlier ones again.

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

/// Small texts stay readable.
pub const QUALITY: u8 = 90;

/// `picture` as JPEG, on white where it is transparent, which JPEG can't be.
pub fn jpeg(picture: &Pixmap) -> Result<Vec<u8>, String> {
    let mut page = Pixmap::new(picture.width(), picture.height()).ok_or("no picture")?;
    page.fill(Color::WHITE);
    page.draw_pixmap(
        0,
        0,
        picture.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    let rgb: Vec<u8> = (page.data().as_chunks::<4>().0.iter())
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, QUALITY)
        .encode(&rgb, page.width(), page.height(), ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_a_jpeg_on_white() {
        let mut picture = Pixmap::new(48, 32).unwrap();
        let half = tiny_skia::Rect::from_xywh(0.0, 0.0, 16.0, 32.0).unwrap();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(Color::from_rgba8(0, 0, 255, 128));
        picture.fill_rect(half, &paint, Transform::identity(), None);
        let data = jpeg(&picture).unwrap();
        assert_eq!(
            image::guess_format(&data).unwrap(),
            image::ImageFormat::Jpeg
        );
        let read = image::load_from_memory(&data).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), (48, 32));
        for (x, color) in [(6, [127, 127, 255]), (40, [255, 255, 255])] {
            let got = read.get_pixel(x, 16).0;
            let near = got
                .iter()
                .zip(color)
                .all(|(a, b): (&u8, u8)| a.abs_diff(b) <= 4);
            assert!(near, "{x}: {got:?}");
        }
    }
}
