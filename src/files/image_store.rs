//! Images kept in a folder with their details, for the picture library and the images found.
//!
//! An image is two files: `<id>.png` (or another of the store's formats), as it came, and
//! `<id>.json`, its details. The details' file is made first, empty and never over another, so
//! that two windows can't take the same id; then the image is written, then its details. So an
//! interrupted write leaves an id without an image, which isn't listed, or an image without
//! details, which is.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Cursor, ErrorKind, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::{ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::assistant::find::image::upright;
use crate::files::scratch;
use crate::i18n::tr;
use crate::render::downscale;

/// How many ids are tried before giving up: another one taken is unlikely already.
const TRIES: usize = 16;

/// The longest side of a thumbnail, in pixels: a card's, on a dense screen.
const THUMBNAIL_PX: u32 = 400;

/// How long a temporary file is left before it is taken for what a crash left.
const LEFTOVER: Duration = Duration::from_secs(24 * 3600);

/// Held while a whole picture is decoded: an 8K one takes hundreds of MB.
static DECODING: Mutex<()> = Mutex::new(());

/// The kinds of images a store keeps, with their files' extensions.
pub type Formats = &'static [(ImageFormat, &'static str)];

/// Why an image wasn't added.
#[derive(Clone, Debug, PartialEq)]
pub enum AddError {
    /// It isn't an image the store can keep.
    NotAPicture,
    /// The folder can't be written: what the user is told.
    Disk(String),
}

/// What a file tells of its image.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub id: String,
    pub format: ImageFormat,
    pub px: [u32; 2],
    /// The size of its file.
    pub bytes: u64,
}

/// The images in a folder, which may not exist yet. It holds nothing in memory: what other
/// windows add or delete is seen at once.
pub struct Store {
    pub(super) folder: PathBuf,
    /// Where thumbnails are kept, if they are.
    pub(super) thumbnails: Option<PathBuf>,
    formats: Formats,
}

impl Store {
    pub fn new(folder: PathBuf, formats: Formats) -> Self {
        Self {
            folder,
            thumbnails: None,
            formats,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps `data`, an image as received, under the first free id of `ids`.
    pub(super) fn keep(
        &self,
        data: &[u8],
        details: &impl Serialize,
        ids: impl FnMut() -> String,
    ) -> Result<About, AddError> {
        let (format, extension, px) = self
            .header(Cursor::new(data))
            .ok_or(AddError::NotAPicture)?;
        let id = self.reserve(ids).map_err(AddError::Disk)?;
        self.store(&id, data, extension, details)
            .map_err(AddError::Disk)?;
        Ok(About {
            id,
            format,
            px,
            bytes: data.len() as u64,
        })
    }

    /// Writes the files of `id`, which is reserved. Once the image is written, it is kept even if
    /// its details can't be: it may be paid for.
    pub(super) fn store(
        &self,
        id: &str,
        data: &[u8],
        extension: &str,
        details: &impl Serialize,
    ) -> Result<(), String> {
        self.write(&self.file(id, extension), data)
            .inspect_err(|_| drop(fs::remove_file(self.details_file(id))))?;
        if let Err(e) = self.write_details(id, details) {
            log::warn!("a picture is kept without its details: {e}");
        }
        Ok(())
    }

    /// Takes an id no window has, by making its details' file.
    fn reserve(&self, mut ids: impl FnMut() -> String) -> Result<String, String> {
        let cannot_write = |path: &Path, e| tr!("CANNOT_WRITE_FILE", path = path.display(), e = e);
        fs::create_dir_all(&self.folder).map_err(|e| cannot_write(&self.folder, e))?;
        let mut tries = 1;
        loop {
            let id = ids();
            let file = self.details_file(&id);
            match File::create_new(&file) {
                Ok(_) => return Ok(id),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tries < TRIES => tries += 1,
                Err(e) => return Err(cannot_write(&file, e)),
            }
        }
    }

    /// The ids in the folder, those without an image included. Files that aren't the store's are
    /// left out; temporary ones that a crash left are removed.
    pub(super) fn ids(&self) -> Result<BTreeSet<String>, String> {
        let entries = match fs::read_dir(&self.folder).and_then(Iterator::collect) {
            Ok(entries) => entries,
            // Not there before the first picture.
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::<fs::DirEntry>::new(),
            Err(e) => return Err(tr!("CANNOT_READ_FILE", path = self.folder.display(), e = e)),
        };
        let mut ids = BTreeSet::new();
        for entry in entries {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.ends_with(".tmp") {
                self.remove_leftover(&entry.path(), name);
            } else if let Some(id) = Path::new(name).file_stem().and_then(|s| s.to_str())
                && is_id(id)
            {
                ids.insert(id.to_owned());
            }
        }
        Ok(ids)
    }

    /// What the file of `id` tells, from its header alone, and where it is.
    pub(super) fn about(&self, id: &str) -> Option<(About, PathBuf)> {
        let path = self.find(id).ok()?;
        let file = File::open(&path).ok()?;
        let bytes = file.metadata().ok()?.len();
        let (format, _, px) = self.header(BufReader::new(file))?;
        let id = id.to_owned();
        Some((
            About {
                id,
                format,
                px,
                bytes,
            },
            path,
        ))
    }

    /// Removes the thumbnails of pictures deleted outside the app.
    pub(super) fn remove_orphan_thumbnails(&self) {
        let Some(Ok(entries)) = self.thumbnails.as_ref().map(fs::read_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let id = name.to_str().and_then(|n| n.strip_suffix(".png"));
            // Asked now: another window may have added one since the folder was read.
            if id.is_some_and(|id| is_id(id) && self.find(id).is_err())
                && let Err(e) = fs::remove_file(entry.path())
            {
                log::warn!("{}: {e}", entry.path().display());
            }
        }
    }

    /// A small copy of the picture `id`, from the thumbnails kept or made from it and then kept.
    /// It can take long: not to be called on the UI thread.
    pub fn thumbnail(&self, id: &str) -> Option<RgbaImage> {
        let kept = self.thumbnail_file(id);
        // A damaged one is made again.
        if let Some(small) = kept.as_ref().and_then(|file| image::open(file).ok()) {
            return Some(small.into_rgba8());
        }
        let small = {
            let _one = DECODING.lock().unwrap_or_else(PoisonError::into_inner);
            let data = self.read(id).ok()?;
            let full = upright(&data).ok()?.into_rgba8();
            downscale(&full, THUMBNAIL_PX).into_owned()
        };
        if let Some(file) = kept {
            let written = fs::create_dir_all(file.parent()?)
                .map_err(image::ImageError::IoError)
                .and_then(|()| small.save(&file));
            if let Err(e) = written {
                log::warn!("{}: {e}", file.display());
            }
            // Deleted meanwhile: nothing of it stays.
            if self.find(id).is_err() {
                fs::remove_file(&file).ok();
            }
        }
        Some(small)
    }

    fn thumbnail_file(&self, id: &str) -> Option<PathBuf> {
        let folder = self.thumbnails.as_ref().filter(|_| is_id(id))?;
        Some(folder.join(format!("{id}.png")))
    }

    /// The picture's file, as it was received.
    pub fn read(&self, id: &str) -> Result<Vec<u8>, String> {
        self.find(id).and_then(fs::read).map_err(|e| {
            tr!(
                "CANNOT_READ_FILE",
                path = self.folder.join(id).display(),
                e = e
            )
        })
    }

    /// Deletes the pictures for good, all those that can be: the error names the others, one to a
    /// line. One that is already gone isn't an error.
    pub fn delete(&self, ids: &[String]) -> Result<(), String> {
        let errors: Vec<String> = ids
            .iter()
            .filter_map(|id| self.delete_one(id).err())
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("\n"))
        }
    }

    fn delete_one(&self, id: &str) -> Result<(), String> {
        let cannot_delete =
            |path: &Path, e: io::Error| tr!("CANNOT_DELETE_FILE", path = path.display(), e = e);
        if !is_id(id) {
            let e = ErrorKind::NotFound.into();
            return Err(cannot_delete(&self.folder.join(id), e));
        }
        // The details last: a picture that stays keeps them. A link is removed, not what it
        // leads to.
        let pictures = (self.formats.iter()).map(|(_, extension)| self.file(id, extension));
        let removed = pictures
            .chain([self.details_file(id)])
            .try_for_each(|file| match fs::remove_file(&file) {
                Err(e) if e.kind() != ErrorKind::NotFound => Err(cannot_delete(&file, e)),
                _ => Ok(()),
            });
        // Whenever the picture is gone, even if its details stay.
        if self.find(id).is_err()
            && let Some(Err(e)) = self.thumbnail_file(id).map(fs::remove_file)
            && e.kind() != ErrorKind::NotFound
        {
            log::warn!("a thumbnail stays: {e}");
        }
        removed
    }

    /// The file of the picture `id`: a real one, not a link, which could lead out of the folder.
    pub(super) fn find(&self, id: &str) -> io::Result<PathBuf> {
        self.formats
            .iter()
            .filter(|_| is_id(id))
            .map(|(_, extension)| self.file(id, extension))
            .find(|file| fs::symlink_metadata(file).is_ok_and(|m| m.is_file()))
            .ok_or_else(|| ErrorKind::NotFound.into())
    }

    /// The details of `id`, empty when they are missing or damaged. An error when they may be there
    /// but can't be read, or are a link, which could lead out of the folder.
    pub(super) fn read_details<D: DeserializeOwned + Default>(&self, id: &str) -> io::Result<D> {
        let file = self.details_file(id);
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(D::default()),
            Err(e) => return Err(e),
            Ok(m) if !m.is_file() => return Err(ErrorKind::InvalidData.into()),
            Ok(_) => {}
        }
        Ok(serde_json::from_slice(&fs::read(&file)?).unwrap_or_default())
    }

    pub(super) fn write_details(&self, id: &str, details: &impl Serialize) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(details).map_err(|e| e.to_string())?;
        self.write(&self.details_file(id), &json)
    }

    /// Writes `data` to a temporary file renamed over `file`, as `project::write_safely` does. The
    /// temporary file is new, under a name of its own: never a link, nor another window's.
    fn write(&self, file: &Path, data: &[u8]) -> Result<(), String> {
        let tmp = file.with_added_extension(format!("{:016x}.tmp", scratch::random()));
        let written = File::create_new(&tmp).and_then(|mut out| {
            let written = out.write_all(data).and_then(|()| out.sync_all());
            // Windows doesn't rename a file still open.
            drop(out);
            written
                .and_then(|()| fs::rename(&tmp, file))
                .inspect_err(|_| drop(fs::remove_file(&tmp)))
        });
        written.map_err(|e| tr!("CANNOT_WRITE_FILE", path = file.display(), e = e))?;
        // The rename is in the folder, which only Unix can sync. The file is written anyway.
        if cfg!(unix) {
            File::open(&self.folder).and_then(|f| f.sync_all()).ok();
        }
        Ok(())
    }

    pub(super) fn details_file(&self, id: &str) -> PathBuf {
        self.file(id, "json")
    }

    fn file(&self, id: &str, extension: &str) -> PathBuf {
        self.folder.join(format!("{id}.{extension}"))
    }

    /// Removes the temporary file `path`, named `name`, if it is one of the store's that a crash
    /// left: a recent one may be being written.
    fn remove_leftover(&self, path: &Path, name: &str) {
        // Only of the form `Store::write` gives: `<id>.<extension>.<16 hex digits>.tmp`.
        let parts: Vec<&str> = name.split('.').collect();
        let ours = matches!(parts[..], [id, extension, random, "tmp"]
            if is_id(id)
                && (extension == "json" || self.formats.iter().any(|(_, e)| *e == extension))
                && random.len() == 16
                && random.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        let old = fs::symlink_metadata(path)
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFTOVER));
        if ours
            && old
            && let Err(e) = fs::remove_file(path)
        {
            log::warn!("{}: {e}", path.display());
        }
    }

    /// The format, extension and pixels of an image the store keeps, from its header alone.
    fn header(&self, data: impl BufRead + Seek) -> Option<(ImageFormat, &'static str, [u32; 2])> {
        let reader = ImageReader::new(data).with_guessed_format().ok()?;
        let (format, extension) =
            (self.formats.iter().copied()).find(|(format, _)| reader.format() == Some(*format))?;
        // As it is seen: a photo can be kept turned.
        let mut decoder = reader.into_decoder().ok()?;
        let (w, h) = decoder.dimensions();
        let turned = decoder.orientation().is_ok_and(|o| o.to_exif() >= 5);
        Some((format, extension, if turned { [h, w] } else { [w, h] }))
    }
}

/// Today's date (UTC) and a random part, as in `2026-12-31-0123456789abcdef`.
pub(super) fn new_id() -> String {
    let today = date(seconds(SystemTime::now()));
    format!("{today}-{:016x}", scratch::random())
}

/// Whether `id` has the form of [`new_id`], and so can't lead out of the folder.
pub(super) fn is_id(id: &str) -> bool {
    let form = "dddd-dd-dd-xxxxxxxxxxxxxxxx";
    id.len() == form.len()
        && id.bytes().zip(form.bytes()).all(|(c, form)| match form {
            b'd' => c.is_ascii_digit(),
            b'x' => matches!(c, b'0'..=b'9' | b'a'..=b'f'),
            _ => c == form,
        })
}

pub fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// When the day `text`, as `2026-12-31`, starts, in seconds since 1970; None if there is no such day.
pub fn day(text: &str) -> Option<u64> {
    let mut parts = text.splitn(3, '-').map(|part| part.parse::<u64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // As in [date]: from March 1 of year 0.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    let start = (days - 719_468) * 86_400;
    // A day past the end of its month is one of the next.
    let same = date(start).split('-').next_back()?.parse() == Ok(day);
    same.then_some(start)
}

/// The day of a time in seconds since 1970, as `2026-12-31`.
pub fn date(seconds: u64) -> String {
    // Years are counted from March 1 of year 0, so that a leap day ends one; they repeat every
    // 400 years, 146,097 days.
    let days = seconds / 86_400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    // From March, months run 31, 30, 31, 30, 31 days, over and over.
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    format!("{:04}-{month:02}-{day:02}", era * 400 + year + next)
}
