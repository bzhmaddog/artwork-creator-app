//! Where a photo was taken, removed from a template's reference: a template is made to be
//! shared, and a phone writes its position in every photo. Only that is removed, in place:
//! the image isn't encoded again, and its resolution and orientation stay.
//!
//! Read: a JPEG, a PNG, a TIFF (not a BigTIFF), and the JPEGs in a PDF. The position is in
//! the EXIF's GPS directory, may be repeated in the XMP and in a phone's short video after
//! the image, and named (city, country) in the XMP and the IPTC.

/// The EXIF tag pointing at the GPS directory.
const GPS: u16 = 0x8825;
/// The tags of a TIFF holding the XMP, the IPTC, and Photoshop's blocks, with an IPTC too.
const XMP: u16 = 700;
const IPTC: [u16; 2] = [33723, 34377];
/// The most directories followed in a TIFF: a damaged one may loop.
const MAX_DIRECTORIES: usize = 256;
/// What an XMP naming a place holds, of EXIF, Photoshop and IPTC.
const PLACES: [&[u8]; 7] = [
    b"GPS",
    b"photoshop:City",
    b"photoshop:State",
    b"photoshop:Country",
    b"Iptc4xmpCore:Location",
    b"Iptc4xmpCore:CountryCode",
    b"Iptc4xmpExt:Location",
];
/// The IPTC's fields naming a place: city, part of it, state, country's code and name.
const IPTC_PLACES: [u8; 5] = [90, 92, 95, 100, 101];
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Removes from the file `data` where its photo was taken. Whether it said so.
pub fn remove(data: &mut Vec<u8>) -> bool {
    if data.starts_with(PNG_SIGNATURE) {
        return in_png(data);
    }
    if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        return in_tiff(data);
    }
    if data.starts_with(&[0xff, 0xd8]) {
        // Each reads all of it: a photo may hold others, after it.
        let (exif, xmp) = (in_exif_blocks(data), in_xmp(data));
        let (iptc, video) = (in_jpeg_iptc(data), in_video(data));
        return exif || xmp || iptc || video;
    }
    // Anywhere near its start, as readers take it.
    if find(&data[..data.len().min(1024)], b"%PDF-", 0).is_some() {
        let (exif, xmp) = (in_exif_blocks(data), in_xmp(data));
        return exif || xmp;
    }
    false
}

/// Where `what` is in `data`, from `from`.
fn find(data: &[u8], what: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    // By its first byte first: these files are large.
    while let Some(i) = data.get(at..)?.iter().position(|b| *b == what[0]) {
        at += i;
        if data[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The EXIF blocks of a JPEG, wherever it is in `data`.
fn in_exif_blocks(data: &mut [u8]) -> bool {
    const START: &[u8] = b"Exif\0\0";
    let (mut found, mut from) = (false, 0);
    while let Some(at) = find(data, START, from) {
        from = at + START.len();
        // A block is under 64 KB, its length before it.
        let length = at.checked_sub(2).map_or(0, |i| {
            usize::from(u16::from_be_bytes([data[i], data[i + 1]]))
        });
        let end = (at + length.saturating_sub(2)).min(data.len());
        if end > from {
            found |= in_tiff(&mut data[from..end]);
        }
    }
    found
}

/// The XMP packets of `data`: one naming a place is blanked whole, its length kept.
fn in_xmp(data: &mut [u8]) -> bool {
    const END: &[u8] = b"</x:xmpmeta>";
    let (mut found, mut from) = (false, 0);
    while let Some(start) = find(data, b"<x:xmpmeta", from) {
        let Some(end) = find(data, END, start).map(|e| e + END.len()) else {
            break;
        };
        from = end;
        let packet = &mut data[start..end];
        if PLACES.iter().any(|p| find(packet, p, 0).is_some()) {
            packet.fill(b' ');
            found = true;
        }
    }
    found
}

/// The IPTC blocks of a JPEG, in its segments before the image.
fn in_jpeg_iptc(data: &mut [u8]) -> bool {
    let (mut found, mut at) = (false, 2);
    while let Some(&[0xff, marker, a, b]) = data.get(at..at + 4) {
        let end = at + 2 + usize::from(u16::from_be_bytes([a, b]));
        // The image itself, or a length past the end.
        if marker == 0xda || end > data.len() || end < at + 4 {
            break;
        }
        if marker == 0xed {
            found |= in_iptc(&mut data[at + 4..end]);
        }
        at = end;
    }
    found
}

/// The fields of an IPTC block naming a place, blanked.
fn in_iptc(data: &mut [u8]) -> bool {
    let (mut found, mut from) = (false, 0);
    while let Some(at) = find(data, &[0x1c, 2], from) {
        from = at + 2;
        let Some(&[field, a, b]) = data.get(at + 2..at + 5) else {
            break;
        };
        let end = at + 5 + usize::from(u16::from_be_bytes([a, b]));
        if IPTC_PLACES.contains(&field)
            && let Some(value) = data.get_mut(at + 5..end)
            && value.iter().any(|b| *b != b' ')
        {
            value.fill(b' ');
            found = true;
        }
    }
    found
}

/// The position in the short video some phones put after the image: "+48.85+002.35/".
fn in_video(data: &mut [u8]) -> bool {
    let (mut found, mut from) = (false, 0);
    while let Some(at) = find(data, b"\xa9xyz", from) {
        from = at + 4;
        // Its length and language, then the text.
        let Some(&[a, b, _, _, sign, digit]) = data.get(at + 4..at + 10) else {
            break;
        };
        let end = at + 8 + usize::from(u16::from_be_bytes([a, b]));
        if matches!(sign, b'+' | b'-')
            && digit.is_ascii_digit()
            && let Some(text) = data.get_mut(at + 8..end)
            && text.iter().all(|c| c.is_ascii_graphic() || *c == 0)
        {
            text.fill(b' ');
            found = true;
        }
    }
    found
}

/// A TIFF's numbers, in its byte order.
#[derive(Clone, Copy)]
struct Order {
    little: bool,
}

impl Order {
    fn short(self, data: &[u8], at: usize) -> Option<u16> {
        let b = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn long(self, data: &[u8], at: usize) -> Option<usize> {
        let b = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let v = if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        };
        usize::try_from(v).ok()
    }

    /// The bytes the directory entry at `at` points at; none when it holds its value itself,
    /// or when they aren't all in `data`.
    fn value(self, data: &[u8], at: usize) -> Option<std::ops::Range<usize>> {
        let unit = match self.short(data, at + 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        let length = self.long(data, at + 4)?.checked_mul(unit)?;
        let start = self.long(data, at + 8)?;
        let end = start.checked_add(length)?;
        (length > 4 && end <= data.len()).then_some(start..end)
    }
}

/// The TIFF `data`, an image or an EXIF block: the GPS directory of each of its own is
/// erased, and what pointed at it; its XMP and IPTC as in other files.
fn in_tiff(data: &mut [u8]) -> bool {
    let order = match data.get(..4) {
        Some(b"II*\0") => Order { little: true },
        Some(b"MM\0*") => Order { little: false },
        _ => return false,
    };
    let mut found = false;
    let mut next = order.long(data, 4);
    for _ in 0..MAX_DIRECTORIES {
        let Some(at) = next.filter(|at| *at != 0) else {
            break;
        };
        let Some(mut count) = order.short(data, at).map(usize::from) else {
            break;
        };
        // With the place of the next directory, after its entries.
        if at + 2 + count * 12 + 4 > data.len() {
            break;
        }
        let mut i = 0;
        while i < count {
            let entry = at + 2 + i * 12;
            let tag = order.short(data, entry).unwrap_or(0);
            if tag == GPS {
                if let Some(gps) = order.long(data, entry + 8) {
                    erase_gps(data, order, gps);
                }
                // The entries after it, and the next directory's place, move up.
                let end = at + 2 + count * 12 + 4;
                data.copy_within(entry + 12..end, entry);
                data[end - 12..end].fill(0);
                count -= 1;
                let n = count as u16;
                let bytes = if order.little {
                    n.to_le_bytes()
                } else {
                    n.to_be_bytes()
                };
                data[at..at + 2].copy_from_slice(&bytes);
                found = true;
                continue;
            }
            if let Some(value) = order.value(data, entry) {
                if tag == XMP {
                    found |= in_xmp(&mut data[value]);
                } else if IPTC.contains(&tag) {
                    found |= in_iptc(&mut data[value]);
                }
            }
            i += 1;
        }
        next = order.long(data, at + 2 + count * 12);
    }
    found
}

/// Erases the GPS directory at `at` and the values it points at; nothing when what is there
/// isn't one, in a damaged file.
fn erase_gps(data: &mut [u8], order: Order, at: usize) {
    let Some(count) = order.short(data, at).map(usize::from) else {
        return;
    };
    let end = at + 2 + count * 12;
    let entries = || (0..count).map(|i| at + 2 + i * 12);
    // Its tags go up to 31.
    if end > data.len() || !entries().all(|e| order.short(data, e).is_some_and(|tag| tag <= 31)) {
        return;
    }
    let values: Vec<_> = entries().filter_map(|e| order.value(data, e)).collect();
    for value in values {
        // Its longest is a short text.
        if value.len() <= 1024 {
            data[value].fill(0);
        }
    }
    data[at..end].fill(0);
}

/// Whether a PNG's text named `name` says where: a converter writes each of the EXIF's and
/// XMP's values as a text of its own ("exif:GPSLatitude", "photoshop:City").
fn names_place(name: &[u8]) -> bool {
    let name = String::from_utf8_lossy(name).to_lowercase();
    let last = name.rsplit(':').next().unwrap_or_default();
    ["gps", "latitude", "longitude"]
        .iter()
        .any(|w| name.contains(w))
        || ["city", "state", "province", "country", "location"]
            .iter()
            .any(|w| last.starts_with(w))
}

/// A PNG's EXIF and texts. A text named after a place, or a compressed one that may hold the
/// position, is left out whole.
fn in_png(data: &mut Vec<u8>) -> bool {
    let mut out = data[..PNG_SIGNATURE.len()].to_vec();
    let (mut found, mut at) = (false, out.len());
    while let Some(length) = (Order { little: false }).long(data, at) {
        // Its length, its kind, what it holds, its checksum.
        let Some(end) = at.checked_add(12 + length).filter(|end| *end <= data.len()) else {
            break;
        };
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().expect("four bytes");
        let body = &mut data[at + 8..end - 4];
        let texts = matches!(&kind, b"iTXt" | b"tEXt" | b"zTXt");
        let is_xmp = body.starts_with(b"XML:com.adobe.xmp\0");
        let named = body.split(|b| *b == 0).next().is_some_and(names_place);
        // Or compressed: an XMP saying so after its name, or a block as ImageMagick writes it.
        let left_out = texts
            && (named
                || is_xmp && (&kind == b"zTXt" || body.get(18) == Some(&1))
                || body.starts_with(b"Raw profile type "));
        let changed = match &kind {
            b"eXIf" => in_tiff(body),
            _ if left_out => true,
            _ if texts && is_xmp => in_xmp(body),
            _ => false,
        };
        found |= changed;
        if !left_out {
            let from = out.len();
            out.extend_from_slice(&data[at..end]);
            if changed {
                let checksum = crc32(&out[from + 4..out.len() - 4]).to_be_bytes();
                let len = out.len();
                out[len - 4..].copy_from_slice(&checksum);
            }
        }
        at = end;
    }
    if found {
        out.extend_from_slice(&data[at..]);
        *data = out;
    }
    found
}

/// A PNG chunk's checksum.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(u32::MAX, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            if c & 1 == 1 {
                c >> 1 ^ 0xedb8_8320
            } else {
                c >> 1
            }
        })
    })
}

/// A photo as a phone takes it, for tests: a JPEG turned a quarter by its EXIF, 254 DPI,
/// taken at 48° 51' N.
#[cfg(test)]
pub fn located_jpeg() -> Vec<u8> {
    use image::ImageEncoder;
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
    encoder.set_exif_metadata(tests::exif(true)).unwrap();
    let pixels: Vec<u8> = (0..60 * 40 * 3).map(|i| (i * 7 % 251) as u8).collect();
    encoder
        .write_image(&pixels, 60, 40, image::ExtendedColorType::Rgb8)
        .unwrap();
    jpeg
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The latitude in [exif]: 48/1, 51/1, 0/1.
    fn latitude(little: bool) -> Vec<u8> {
        let long = |v: u32| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        [48, 1, 51, 1, 0, 1].into_iter().flat_map(long).collect()
    }

    /// An EXIF block: an orientation (6), a resolution of 254 DPI, a GPS directory between
    /// them, then a second directory.
    pub(super) fn exif(little: bool) -> Vec<u8> {
        let short = |v: u16| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let long = |v: u32| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let mut out = Vec::new();
        out.extend(if little { *b"II*\0" } else { *b"MM\0*" });
        out.extend(long(8));
        let entry = |out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]| {
            out.extend(short(tag));
            out.extend(short(kind));
            out.extend(long(count));
            out.extend(value);
        };
        let first = |v: u16| {
            let [a, b] = short(v);
            [a, b, 0, 0]
        };
        // At 8: five entries, to 74. The resolution at 74, the GPS at 82, its latitude at 112,
        // the second directory at 136.
        out.extend(short(5));
        entry(&mut out, 0x0112, 3, 1, first(6));
        entry(&mut out, 0x011a, 5, 1, long(74));
        entry(&mut out, 0x011b, 5, 1, long(74));
        entry(&mut out, GPS, 4, 1, long(82));
        entry(&mut out, 0xa001, 3, 1, first(1));
        out.extend(long(136));
        out.extend(long(254));
        out.extend(long(1));
        out.extend(short(2));
        entry(&mut out, 1, 2, 2, *b"N\0\0\0");
        entry(&mut out, 2, 5, 3, long(112));
        out.extend(long(0));
        assert_eq!(out.len(), 112);
        out.extend(latitude(little));
        out.extend(short(1));
        entry(&mut out, 0x0103, 3, 1, first(6));
        out.extend(long(0));
        out
    }

    fn has(data: &[u8], what: &[u8]) -> bool {
        find(data, what, 0).is_some()
    }

    #[test]
    fn the_gps_directory_goes_and_the_rest_of_the_exif_stays() {
        for little in [true, false] {
            let mut data = exif(little);
            let length = data.len();
            assert!(remove(&mut data));
            assert_eq!(data.len(), length);
            assert!(!has(&data, &latitude(little)));
            let order = Order { little };
            assert_eq!(order.short(&data, 8), Some(4));
            let tags: Vec<_> = (0..4).map(|i| order.short(&data, 10 + i * 12)).collect();
            assert_eq!(tags, [0x0112, 0x011a, 0x011b, 0xa001].map(Some));
            assert_eq!(order.long(&data, 74), Some(254));
            // The second directory still follows.
            assert_eq!(order.long(&data, 58), Some(136));
            assert!(!remove(&mut data), "nothing more to remove");
        }
    }

    #[test]
    fn a_photo_loses_where_it_was_taken_and_nothing_else() {
        let before = located_jpeg();
        let mut data = before.clone();
        // A place named in the XMP and the IPTC, a video after the image, its position in it.
        let xmp = b"<x:xmpmeta><a exif:GPSLatitude=\"48,51N\"/></x:xmpmeta>";
        let iptc = b"Photoshop 3.0\0\x1c\x02\x5a\0\x05Paris\x1c\x02\x05\0\x05Panel";
        for (marker, body) in [(0xe1, &xmp[..]), (0xed, &iptc[..])] {
            let mut segment = vec![0xff, marker];
            segment.extend((body.len() as u16 + 2).to_be_bytes());
            segment.extend(body);
            data.splice(2..2, segment);
        }
        data.extend(b"\xa9xyz\0\x0f\x15\xc7+48.85+002.35/\0");
        let length = data.len();
        assert!(remove(&mut data));
        assert_eq!(data.len(), length);
        let gone = [&latitude(true)[..], b"GPS", b"48,51", b"Paris", b"+48.85"];
        for (i, gone) in gone.into_iter().enumerate() {
            assert!(!has(&data, gone), "number {i} is still there");
        }
        assert!(has(&data, b"Panel"), "its title stays");
        let pixels = |d: &[u8]| image::load_from_memory(d).unwrap().into_rgb8();
        assert!(pixels(&data) == pixels(&before));
        assert!(!remove(&mut data));
    }

    #[test]
    fn a_png_loses_it_and_still_reads() {
        let mut png = Vec::new();
        image::RgbImage::from_fn(9, 7, |x, y| image::Rgb([x as u8 * 20, y as u8 * 30, 5]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let pixels = image::load_from_memory(&png).unwrap();
        assert!(!remove(&mut png.clone()));
        let xmp = b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta>exif:GPSLatitude</x:xmpmeta>";
        let raw = b"Raw profile type exif\0\0packed";
        let exif = exif(false);
        for (kind, body) in [
            (b"eXIf", &exif[..]),
            (b"iTXt", &xmp[..]),
            (b"zTXt", &raw[..]),
            (b"tEXt", b"exif:GPSLatitude\x0048/1, 51/1, 0/1"),
            (b"tEXt", b"photoshop:City\0Paris"),
            (b"tEXt", b"Velocity\0kept"),
        ] {
            let mut chunk = (body.len() as u32).to_be_bytes().to_vec();
            chunk.extend(kind);
            chunk.extend(body);
            chunk.extend(crc32(&chunk[4..]).to_be_bytes());
            // After the header.
            png.splice(33..33, chunk);
        }
        assert!(remove(&mut png));
        for gone in [
            &latitude(false)[..],
            b"GPS",
            b"Raw profile",
            b"48/1",
            b"Paris",
        ] {
            assert!(!has(&png, gone));
        }
        // Its checksums are right: the reader checks them.
        assert!(has(&png, b"Velocity"));
        assert!(has(&png, b"eXIf") && image::load_from_memory(&png).unwrap() == pixels);
        assert!(!remove(&mut png));
    }

    #[test]
    fn a_photo_in_a_pdf_loses_it_too() {
        let mut pdf = b"%PDF-1.4\nstream\n".to_vec();
        pdf.extend(located_jpeg());
        pdf.extend(b"\nendstream");
        let length = pdf.len();
        assert!(remove(&mut pdf));
        assert!(pdf.len() == length && !has(&pdf, &latitude(true)));
    }

    #[test]
    fn damaged_or_other_files_are_left_alone() {
        for data in [
            &b""[..],
            b"II*\0",
            b"<svg/>",
            PNG_SIGNATURE,
            b"\xff\xd8\xff\xe1",
            b"%PDF-",
        ] {
            let mut same = data.to_vec();
            assert!(!remove(&mut same));
            assert_eq!(same, data);
        }
        // Cut anywhere, or with any byte changed: no panic.
        let whole = [exif(true), located_jpeg()];
        for data in &whole {
            for i in 0..data.len().min(400) {
                remove(&mut data[..i].to_vec());
                let mut changed = data.clone();
                changed[i] = 0xff;
                remove(&mut changed);
            }
        }
    }

    #[test]
    #[ignore = "cleans $LOCATED_PHOTO into $CLEANED_PHOTO"]
    fn clean_a_photo() {
        let (Ok(from), Ok(to)) = (
            std::env::var("LOCATED_PHOTO"),
            std::env::var("CLEANED_PHOTO"),
        ) else {
            return;
        };
        let mut data = std::fs::read(from).unwrap();
        assert!(remove(&mut data));
        std::fs::write(to, data).unwrap();
    }
}
