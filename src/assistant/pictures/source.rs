//! The picture sent to be changed: an image's file as it is, unless the services don't take it, it
//! is too large, or it says more than the picture (where a photo was taken, with what).

use std::borrow::Cow;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{ImageFormat, RgbaImage};

use super::Source;
use crate::assistant::picture::QUALITY;
use crate::render::downscale;

/// The largest file sent, in bytes: Google takes requests of 20 MB, in base64.
const MOST: usize = 12_000_000;
/// The longest side of a picture drawn again, in pixels.
const SIDE: u32 = 4096;

impl Source {
    /// What to send of an image's file. It can take long: not to be called on the UI thread.
    pub fn of(data: &[u8]) -> Result<Source, String> {
        Source::within(data, MOST)
    }

    fn within(data: &[u8], most: usize) -> Result<Source, String> {
        let format = image::guess_format(data).ok();
        let bare = match format {
            Some(ImageFormat::Png) => is_bare_png(data),
            Some(ImageFormat::Jpeg) => is_bare_jpeg(data),
            Some(ImageFormat::WebP) => is_bare_webp(data),
            _ => None,
        };
        match format {
            Some(format) if bare == Some(true) && data.len() <= most => Ok(Source {
                data: data.to_vec(),
                mime: format.to_mime_type(),
            }),
            _ => redrawn(data, most),
        }
    }
}

/// The picture as the app shows it, so not turned as its EXIF says, and nothing else of its file.
fn redrawn(data: &[u8], most: usize) -> Result<Source, String> {
    let img = image::load_from_memory(data).map_err(|e| e.to_string())?;
    let full = img.into_rgba8();
    let opaque = full.pixels().all(|p| p[3] == 255);
    // A large one is dropped before encoding: it can take hundreds of MB.
    let mut img = match downscale(&full, SIDE) {
        Cow::Borrowed(_) => full,
        Cow::Owned(small) => {
            drop(full);
            small
        }
    };
    loop {
        let source = encoded(&img, opaque)?;
        let side = img.width().max(img.height());
        if source.data.len() <= most || side == 1 {
            return Ok(source);
        }
        img = downscale(&img, side / 2).into_owned();
    }
}

/// As PNG, which keeps what is transparent, or JPEG, lighter.
fn encoded(img: &RgbaImage, opaque: bool) -> Result<Source, String> {
    let mut data = Vec::new();
    let format = if opaque {
        let rgb = image::DynamicImage::from(img.clone()).into_rgb8();
        rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut data, QUALITY))
            .map_err(|e| e.to_string())?;
        ImageFormat::Jpeg
    } else {
        img.write_with_encoder(PngEncoder::new(&mut data))
            .map_err(|e| e.to_string())?;
        ImageFormat::Png
    };
    Ok(Source {
        data,
        mime: format.to_mime_type(),
    })
}

// ---- Files that hold a picture and nothing more ----
//
// Only the parts known to be needed to show it are accepted: whatever else is there, known or not,
// or after its end, has it drawn again. None for a file cut short.

fn is_bare_png(data: &[u8]) -> Option<bool> {
    const NEEDED: [&[u8; 4]; 11] = [
        b"IHDR", b"PLTE", b"IDAT", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT", b"bKGD",
        b"pHYs",
    ];
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(*data.get(at..)?.first_chunk()?) as usize;
        let kind: &[u8; 4] = data.get(at + 4..)?.first_chunk()?;
        // With its checksum.
        at = at.checked_add(length)?.checked_add(12)?;
        if kind == b"IEND" {
            return Some(length == 0 && at == data.len());
        }
        if !NEEDED.contains(&kind) {
            return Some(false);
        }
    }
}

fn is_bare_jpeg(data: &[u8]) -> Option<bool> {
    let mut at = 2;
    loop {
        let &[start, marker] = data.get(at..)?.first_chunk()?;
        if start != 0xff {
            return Some(false);
        }
        // Its end.
        if marker == 0xd9 {
            return Some(at + 2 == data.len());
        }
        let length = u16::from_be_bytes(*data.get(at + 2..)?.first_chunk()?);
        let end = at + 2 + usize::from(length);
        let body = data.get(at + 4..end)?;
        let needed = match marker {
            // The tables, the frame and the scans.
            0xc0..=0xcf | 0xda | 0xdb | 0xdd => true,
            // Without a small copy of the picture, which can be of another one.
            0xe0 => body.starts_with(b"JFIF\0") && body.len() == 14,
            0xe2 => body.starts_with(b"ICC_PROFILE\0"),
            // No more than how its colors are stored: a longer one can say anything.
            0xee => body.starts_with(b"Adobe") && body.len() == 12,
            _ => false,
        };
        if !needed {
            return Some(false);
        }
        at = end;
        if marker == 0xda {
            // Its pixels, up to a marker other than those found among them.
            let among = |m: u8| m == 0 || (0xd0..=0xd7).contains(&m);
            at += (data.get(at..)?.windows(2)).position(|w| w[0] == 0xff && !among(w[1]))?;
        }
    }
}

fn is_bare_webp(data: &[u8]) -> Option<bool> {
    const NEEDED: [&[u8; 4]; 5] = [b"VP8 ", b"VP8L", b"VP8X", b"ALPH", b"ICCP"];
    let mut at = 12;
    while at < data.len() {
        let kind: &[u8; 4] = data.get(at..)?.first_chunk()?;
        if !NEEDED.contains(&kind) {
            return Some(false);
        }
        let length = u32::from_le_bytes(*data.get(at + 4..)?.first_chunk()?) as usize;
        at = at
            .checked_add(8)?
            .checked_add(length)?
            .checked_add(length % 2)?;
    }
    Some(at == data.len())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use image::{DynamicImage, Rgba};

    use super::*;
    use crate::template::location::located_jpeg;

    fn file(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let img = DynamicImage::from(img.clone());
        let img = match format {
            ImageFormat::Jpeg => img.into_rgb8().into(),
            _ => img,
        };
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// Pixels that don't compress, as opaque as `alpha`.
    fn noise(w: u32, h: u32, alpha: u8) -> RgbaImage {
        let mut seed = 1u32;
        RgbaImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = (seed >> 7).to_le_bytes();
            Rgba([a, b, c, alpha])
        })
    }

    fn read(source: &Source) -> RgbaImage {
        let format = image::guess_format(&source.data).unwrap();
        assert_eq!(format.to_mime_type(), source.mime);
        image::load_from_memory(&source.data).unwrap().to_rgba8()
    }

    /// `png` with a chunk before its end.
    fn with_chunk(png: &[u8], kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let (start, end) = png.split_at(png.len() - 12);
        let length = (body.len() as u32).to_be_bytes();
        // Its checksum isn't looked at.
        [start, &length, kind, body, &[0; 4], end].concat()
    }

    /// `jpeg` with a segment after its start.
    fn with_segment(jpeg: &[u8], marker: u8, body: &[u8]) -> Vec<u8> {
        let length = (body.len() as u16 + 2).to_be_bytes();
        [&jpeg[..2], &[0xff, marker], &length, body, &jpeg[2..]].concat()
    }

    #[test]
    fn a_picture_that_says_nothing_else_is_sent_as_it_is() {
        for (format, alpha) in [
            (ImageFormat::Png, 255),
            (ImageFormat::Png, 90),
            (ImageFormat::Jpeg, 255),
            (ImageFormat::WebP, 90),
        ] {
            let data = file(&noise(40, 30, alpha), format);
            let source = Source::of(&data).unwrap();
            assert!(source.data == data, "{format:?} drawn again");
            assert_eq!(source.mime, format.to_mime_type());
        }
        // How its colors are to be read says nothing of the user.
        let jpeg = file(&noise(40, 30, 255), ImageFormat::Jpeg);
        let jpeg = with_segment(&jpeg, 0xe2, b"ICC_PROFILE\0\x01\x01...");
        assert!(Source::of(&jpeg).unwrap().data == jpeg);
        let jpeg = with_segment(&jpeg, 0xee, b"Adobe\0\x64\x80\0\0\0\x01");
        assert!(Source::of(&jpeg).unwrap().data == jpeg);
    }

    #[test]
    fn a_large_source_is_made_smaller() {
        // Too heavy: no larger than 4,096 px, then halved until it is light enough.
        let png = file(&noise(300, 200, 90), ImageFormat::Png);
        assert!(png.len() > 200_000);
        let source = Source::within(&png, 100_000).unwrap();
        assert_eq!(read(&source).dimensions(), (150, 100));
        assert!(source.data.len() <= 100_000);
        let source = Source::within(&png, 20_000).unwrap();
        assert_eq!(read(&source).dimensions(), (75, 50));

        let bmp = file(&RgbaImage::new(5000, 50), ImageFormat::Bmp);
        assert_eq!(read(&Source::of(&bmp).unwrap()).dimensions(), (4096, 41));
        // One that needs no drawing keeps its size.
        let wide = file(&RgbaImage::new(5000, 50), ImageFormat::Png);
        assert!(Source::of(&wide).unwrap().data == wide);
    }

    #[test]
    fn other_kinds_are_drawn_again() {
        for format in [ImageFormat::Bmp, ImageFormat::Gif, ImageFormat::Tiff] {
            for alpha in [255, 0] {
                if (format, alpha) == (ImageFormat::Bmp, 0) {
                    continue;
                }
                let color = Rgba([200, 40, 90, alpha]);
                let data = file(&RgbaImage::from_pixel(40, 30, color), format);
                let source = Source::of(&data).unwrap();
                let kept = if alpha == 0 {
                    "image/png"
                } else {
                    "image/jpeg"
                };
                assert_eq!(source.mime, kept, "{format:?}");
                let drawn = read(&source);
                assert_eq!(drawn.dimensions(), (40, 30));
                let got = drawn.get_pixel(20, 15).0;
                assert_eq!(got[3], alpha);
                if alpha > 0 {
                    let near = got.iter().zip(color.0).all(|(a, b)| a.abs_diff(b) <= 6);
                    assert!(near, "{got:?}");
                }
            }
        }
    }

    #[test]
    fn what_a_photo_says_isnt_sent() {
        let (png, jpeg, webp) = (
            file(&noise(40, 30, 90), ImageFormat::Png),
            file(&noise(40, 30, 255), ImageFormat::Jpeg),
            file(&noise(40, 30, 90), ImageFormat::WebP),
        );
        const SECRET: &[u8] = b"Exif\0\0SECRET PLACE";
        let after = |data: &[u8]| [data, SECRET].concat();
        // A chunk more, counted in the file's size.
        let mut exif = [&webp[..], b"EXIF", &[20, 0, 0, 0], SECRET, b"."].concat();
        exif.truncate(webp.len() + 8 + 20);
        let size = (exif.len() as u32 - 8).to_le_bytes();
        exif[4..8].copy_from_slice(&size);
        let files = [
            with_chunk(&png, b"eXIf", SECRET),
            with_chunk(&png, b"tEXt", SECRET),
            with_chunk(&png, b"iTXt", SECRET),
            // Of a kind that no one knows.
            with_chunk(&png, b"prVt", SECRET),
            after(&png),
            with_segment(&jpeg, 0xe1, SECRET),
            with_segment(&jpeg, 0xed, SECRET),
            with_segment(&jpeg, 0xe2, SECRET),
            with_segment(&jpeg, 0xfe, SECRET),
            // Longer than Adobe's segment is.
            with_segment(
                &jpeg,
                0xee,
                &[b"Adobe\0\x64\x80\0\0\0\x01", SECRET].concat(),
            ),
            // The video of a phone's moving photo.
            after(&jpeg),
            exif,
            after(&webp),
        ];
        for (i, data) in files.iter().enumerate() {
            assert!(data.windows(6).any(|w| w == b"SECRET"));
            let source = Source::of(data).unwrap_or_else(|e| panic!("{i}: {e}"));
            assert!(!source.data.windows(6).any(|w| w == b"SECRET"), "{i}");
            assert_eq!(read(&source).dimensions(), (40, 30), "{i}");
        }
    }

    #[test]
    fn a_photo_is_sent_as_the_app_shows_it() {
        // Its EXIF says to turn it a quarter: the app doesn't, and the service would.
        let photo = located_jpeg();
        let source = Source::of(&photo).unwrap();
        assert!(!source.data.windows(4).any(|w| w == b"Exif"));
        assert_eq!(read(&source).dimensions(), (60, 40));
    }

    #[test]
    fn a_damaged_file_isnt_sent() {
        let mut png = file(&noise(40, 30, 90), ImageFormat::Png);
        png.truncate(60);
        assert!(Source::of(&png).is_err() && Source::of(b"?").is_err());
    }
}
