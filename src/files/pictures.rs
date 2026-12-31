//! The picture library on disk: every picture the assistant's service made, whichever project it
//! was for.
//!
//! A picture is two files in one folder: `<id>.png` (or `.jpg`, `.webp`), as the service sent
//! it, and `<id>.json`, its details. The details' file is made first, empty and never over
//! another, so that two windows can't take the same id; then the picture is written, then its
//! details. So an interrupted write leaves an id without a picture, which isn't listed, or a
//! picture without details, which is.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Cursor, ErrorKind, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::{ImageFormat, ImageReader, RgbaImage};

use crate::files::scratch;
use crate::i18n::tr;
use crate::render::downscale;

/// The kinds of pictures kept, with their files' extensions.
const FORMATS: [(ImageFormat, &str); 3] = [
    (ImageFormat::Png, "png"),
    (ImageFormat::Jpeg, "jpg"),
    (ImageFormat::WebP, "webp"),
];

/// How many ids are tried before giving up: another one taken is unlikely already.
const TRIES: usize = 16;

/// The longest side of a thumbnail, in pixels: a card's, on a dense screen.
const THUMBNAIL_PX: u32 = 400;

/// How long a temporary file is left before it is taken for what a crash left.
const LEFTOVER: Duration = Duration::from_secs(24 * 3600);

/// Held while a whole picture is decoded: an 8K one takes hundreds of MB.
static DECODING: Mutex<()> = Mutex::new(());

/// The library's folder: in the app's data folder.
pub fn root() -> Option<PathBuf> {
    // The tests keep theirs apart from the user's.
    if cfg!(test) {
        let dir = format!("artwork-creator-test-pictures-{}", std::process::id());
        return Some(std::env::temp_dir().join(dir));
    }
    crate::data_dir().map(|d| d.join("pictures"))
}

/// Where the small copies of the pictures of the library in `folder` are kept, to list them.
pub fn thumbnails(folder: &Path) -> Option<PathBuf> {
    // Each test's library has its own: reading one removes those of pictures it doesn't have.
    if cfg!(test) {
        return Some(folder.with_added_extension("thumbnails"));
    }
    crate::cache_dir().map(|d| d.join("pictures"))
}

/// What the library's folder holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    /// Newest first.
    pub pictures: Vec<Picture>,
    /// How many of its pictures can't be shown.
    pub unreadable: usize,
    /// Why the folder couldn't be read: then nothing is known of what it holds.
    pub error: Option<String>,
}

/// What is told of a picture. Fields missing from its file are empty.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Details {
    pub name: String,
    pub prompt: String,
    /// The service and its model, by their saved ids.
    pub service: String,
    pub model: String,
    /// When it was made, in seconds since 1970.
    pub made: u64,
    /// The name of the project it was made for.
    pub project: String,
}

/// A picture of the library, without its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub id: String,
    pub details: Details,
    pub format: ImageFormat,
    pub px: [u32; 2],
    /// The size of its file.
    pub bytes: u64,
}

/// Why a picture wasn't added.
#[derive(Clone, Debug, PartialEq)]
pub enum AddError {
    /// It isn't a picture the library can keep.
    NotAPicture,
    /// The folder can't be written: what the user is told.
    Disk(String),
}

/// The library in a folder, which may not exist yet. It holds nothing in memory: what other
/// windows add or delete is seen at once.
pub struct Library {
    folder: PathBuf,
    /// Where thumbnails are kept, if they are.
    thumbnails: Option<PathBuf>,
}

impl Library {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            thumbnails: None,
        }
    }

    /// Keeps thumbnails in `folder`.
    pub fn with_thumbnails(mut self, folder: Option<PathBuf>) -> Self {
        self.thumbnails = folder;
        self
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keeps `data`, a picture as received.
    pub fn add(&self, data: &[u8], details: Details) -> Result<Picture, AddError> {
        self.add_as(data, details, new_id)
    }

    /// [`Self::add`] under the first free id of `ids`.
    fn add_as(
        &self,
        data: &[u8],
        details: Details,
        ids: impl FnMut() -> String,
    ) -> Result<Picture, AddError> {
        let (format, extension, px) = header(Cursor::new(data)).ok_or(AddError::NotAPicture)?;
        let id = self.reserve(ids).map_err(AddError::Disk)?;
        self.store(&id, data, extension, &details)
            .map_err(AddError::Disk)?;
        Ok(Picture {
            id,
            details,
            format,
            px,
            bytes: data.len() as u64,
        })
    }

    /// Writes the files of `id`, which is reserved. The picture is paid for: once it is written, it
    /// is kept even if its details can't be.
    fn store(
        &self,
        id: &str,
        data: &[u8],
        extension: &str,
        details: &Details,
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

    /// The pictures, newest first, and how many can't be shown. Files that aren't the library's
    /// are left out; temporary ones that a crash left are removed.
    pub fn list(&self) -> Listing {
        let cannot_read = |e: io::Error| Listing {
            error: Some(tr!("CANNOT_READ_FILE", path = self.folder.display(), e = e)),
            ..Listing::default()
        };
        let entries = match fs::read_dir(&self.folder).and_then(Iterator::collect) {
            Ok(entries) => entries,
            // Not there before the first picture.
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::<fs::DirEntry>::new(),
            Err(e) => return cannot_read(e),
        };
        let mut ids = BTreeSet::new();
        for entry in entries {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.ends_with(".tmp") {
                remove_leftover(&entry.path(), name);
            } else if let Some(id) = Path::new(name).file_stem().and_then(|s| s.to_str())
                && is_id(id)
            {
                ids.insert(id.to_owned());
            }
        }
        let mut listing = Listing::default();
        for id in ids {
            match self.picture(id.clone()) {
                Some(picture) => listing.pictures.push(picture),
                // Without a picture file, one is being written or was interrupted.
                None if self.find(&id).is_ok() => listing.unreadable += 1,
                None => {}
            }
        }
        listing
            .pictures
            .sort_by(|a, b| (b.details.made, &b.id).cmp(&(a.details.made, &a.id)));
        self.remove_orphan_thumbnails();
        listing
    }

    /// Removes the thumbnails of pictures deleted outside the app.
    fn remove_orphan_thumbnails(&self) {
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
            let full = image::load_from_memory(&data).ok()?.into_rgba8();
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

    fn picture(&self, id: String) -> Option<Picture> {
        let path = self.find(&id).ok()?;
        let file = File::open(&path).ok()?;
        let bytes = file.metadata().ok()?.len();
        let (format, _, px) = header(BufReader::new(file))?;
        Some(Picture {
            details: dated(self.read_details(&id).unwrap_or_default(), &path),
            id,
            format,
            px,
            bytes,
        })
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

    pub fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let picture = self.find(id).map_err(|e| {
            tr!(
                "CANNOT_WRITE_FILE",
                path = self.folder.join(id).display(),
                e = e
            )
        })?;
        // Read before they are replaced: details that can't be read now aren't lost.
        let details = self.read_details(id).map_err(|e| {
            tr!(
                "CANNOT_READ_FILE",
                path = self.details_file(id).display(),
                e = e
            )
        })?;
        let details = Details {
            name: name.to_owned(),
            ..dated(details, &picture)
        };
        self.write_details(id, &details)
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
        let pictures = FORMATS.map(|(_, extension)| self.file(id, extension));
        let removed = pictures
            .into_iter()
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
    fn find(&self, id: &str) -> io::Result<PathBuf> {
        FORMATS
            .iter()
            .filter(|_| is_id(id))
            .map(|(_, extension)| self.file(id, extension))
            .find(|file| fs::symlink_metadata(file).is_ok_and(|m| m.is_file()))
            .ok_or_else(|| ErrorKind::NotFound.into())
    }

    /// The details of `id`, empty when they are missing or damaged. An error when they may be there
    /// but can't be read, or are a link, which could lead out of the folder.
    fn read_details(&self, id: &str) -> io::Result<Details> {
        let file = self.details_file(id);
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Details::default()),
            Err(e) => return Err(e),
            Ok(m) if !m.is_file() => return Err(ErrorKind::InvalidData.into()),
            Ok(_) => {}
        }
        Ok(serde_json::from_slice(&fs::read(&file)?).unwrap_or_default())
    }

    fn write_details(&self, id: &str, details: &Details) -> Result<(), String> {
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

    fn details_file(&self, id: &str) -> PathBuf {
        self.file(id, "json")
    }

    fn file(&self, id: &str, extension: &str) -> PathBuf {
        self.folder.join(format!("{id}.{extension}"))
    }
}

/// Removes the temporary file `path`, named `name`, if it is one of the library's that a crash
/// left: a recent one may be being written.
fn remove_leftover(path: &Path, name: &str) {
    // Only of the form `Library::write` gives: `<id>.<extension>.<16 hex digits>.tmp`.
    let parts: Vec<&str> = name.split('.').collect();
    let ours = matches!(parts[..], [id, extension, random, "tmp"]
        if is_id(id)
            && (extension == "json" || FORMATS.iter().any(|(_, e)| *e == extension))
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

/// `details` with when `picture`, its file, was written if they don't say when it was made.
fn dated(mut details: Details, picture: &Path) -> Details {
    if details.made == 0 {
        details.made = fs::metadata(picture)
            .and_then(|m| m.modified())
            .map_or(0, seconds);
    }
    details
}

/// The format, extension and pixels of a picture the library keeps, from its header alone.
fn header(data: impl BufRead + Seek) -> Option<(ImageFormat, &'static str, [u32; 2])> {
    let reader = ImageReader::new(data).with_guessed_format().ok()?;
    let (format, extension) = FORMATS
        .into_iter()
        .find(|(format, _)| reader.format() == Some(*format))?;
    Some((format, extension, reader.into_dimensions().ok()?.into()))
}

/// Today's date (UTC) and a random part, as in `2026-12-31-0123456789abcdef`.
fn new_id() -> String {
    let today = date(seconds(SystemTime::now()));
    format!("{today}-{:016x}", scratch::random())
}

/// Whether `id` has the form of [`new_id`], and so can't lead out of the folder.
fn is_id(id: &str) -> bool {
    let form = "dddd-dd-dd-xxxxxxxxxxxxxxxx";
    id.len() == form.len()
        && id.bytes().zip(form.bytes()).all(|(c, form)| match form {
            b'd' => c.is_ascii_digit(),
            b'x' => matches!(c, b'0'..=b'9' | b'a'..=b'f'),
            _ => c == form,
        })
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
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

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "2026-12-31-0123456789abcdef";
    const OTHER_ID: &str = "2026-12-31-fedcba9876543210";

    /// A folder of the test's own; the library is in `pictures` inside it, not made yet.
    fn temp(name: &str) -> (PathBuf, Library) {
        let dir =
            std::env::temp_dir().join(format!("artwork-pictures-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        let library = Library::new(dir.join("pictures"));
        (dir, library)
    }

    fn picture(format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 90]))
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    fn png() -> Vec<u8> {
        picture(ImageFormat::Png)
    }

    fn details(name: &str, made: u64) -> Details {
        Details {
            name: name.into(),
            prompt: "Neon city at night".into(),
            service: "google".into(),
            model: "gemini-nano-banana-3".into(),
            made,
            project: "Stick".into(),
        }
    }

    fn names(library: &Library) -> Vec<String> {
        library
            .list()
            .pictures
            .into_iter()
            .map(|p| p.details.name)
            .collect()
    }

    /// The names of the files in the library's folder.
    fn files(library: &Library) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(&library.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        files
    }

    #[test]
    fn a_picture_is_kept_as_it_came() {
        let (dir, library) = temp("kept");
        assert!(library.list().pictures.is_empty());
        for (format, extension) in FORMATS {
            let data = picture(format);
            let added = library.add(&data, details("City", 7)).unwrap();
            assert!(is_id(&added.id), "{}", added.id);
            assert_eq!(added.details, details("City", 7));
            assert_eq!((added.format, added.px), (format, [4, 3]));
            assert_eq!(added.bytes, data.len() as u64);
            assert_eq!(library.read(&added.id).unwrap(), data);
            assert_eq!(library.list().pictures, std::slice::from_ref(&added));
            let id = &added.id;
            assert_eq!(
                files(&library).into_iter().collect::<BTreeSet<_>>(),
                BTreeSet::from([format!("{id}.{extension}"), format!("{id}.json")])
            );
            library.delete(&[added.id]).unwrap();
            assert!(files(&library).is_empty());
        }
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn what_isnt_a_picture_is_told_apart() {
        let (dir, library) = temp("not-a-picture");
        for data in [
            &b""[..],
            b"<html>",
            &png()[..12],
            &picture(ImageFormat::Gif),
        ] {
            let e = library.add(data, details("City", 7)).unwrap_err();
            assert_eq!(e, AddError::NotAPicture);
        }
        assert!(!library.folder.exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_newest_picture_is_first() {
        let (dir, library) = temp("order");
        for (name, made) in [("b", 20), ("c", 30), ("a", 10)] {
            library.add(&png(), details(name, made)).unwrap();
        }
        assert_eq!(names(&library), ["c", "b", "a"]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_image_without_details_is_still_listed() {
        let (dir, library) = temp("no-details");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        fs::remove_file(library.folder.join(format!("{id}.json"))).unwrap();
        let written = UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        File::options()
            .write(true)
            .open(library.folder.join(format!("{id}.png")))
            .unwrap()
            .set_modified(written)
            .unwrap();
        let expected = Details {
            made: 1_000_000,
            ..Details::default()
        };
        let listed = library.list().pictures;
        assert_eq!(listed.len(), 1);
        assert_eq!((&listed[0].id, listed[0].px), (&id, [4, 3]));
        assert_eq!(listed[0].details, expected);
        // Renamed, it has details again.
        library.rename(&id, "Found").unwrap();
        let name = "Found".to_owned();
        assert_eq!(
            library.list().pictures[0].details,
            Details { name, ..expected }
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn damaged_details_and_other_files_are_skipped() {
        let (dir, library) = temp("damaged");
        library.add(&png(), details("City", 7)).unwrap();
        let id = library.add(&png(), details("Damaged", 8)).unwrap().id;
        let put = |name: &str, data: &[u8]| fs::write(library.folder.join(name), data).unwrap();
        put(&format!("{id}.json"), b"{\"name\": ");
        // Not the library's.
        put("notes.txt", b"mine");
        put("holiday.png", &png());
        // Damaged, and what interrupted writes leave.
        put(&format!("{ID}.png"), b"not a picture");
        put(&format!("{OTHER_ID}.json"), b"");
        put(&format!("{OTHER_ID}.png.tmp"), &png());
        let mut listed = names(&library);
        listed.sort();
        assert_eq!(listed, ["", "City"]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn what_cant_be_shown_is_counted() {
        let (dir, library) = temp("counted");
        library.add(&png(), details("City", 7)).unwrap();
        let put = |name: &str, data: &[u8]| fs::write(library.folder.join(name), data).unwrap();
        // Damaged: counted. What an interrupted write leaves and other files aren't.
        put(&format!("{ID}.png"), b"not a picture");
        put(&format!("{OTHER_ID}.json"), b"");
        put("holiday.png", b"not a picture");
        let listing = library.list();
        assert_eq!((listing.pictures.len(), listing.unreadable), (1, 1));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn old_temporary_files_are_removed() {
        let (dir, library) = temp("old-temporary");
        fs::create_dir_all(&library.folder).unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(25 * 3600);
        let put = |name: String, age: Option<SystemTime>| {
            let path = library.folder.join(name);
            let file = File::create(path).unwrap();
            if let Some(age) = age {
                file.set_modified(age).unwrap();
            }
        };
        put(format!("{ID}.png.0123456789abcdef.tmp"), Some(old));
        put(format!("{OTHER_ID}.png.0123456789abcdef.tmp"), None);
        // Not of the form the library writes.
        let mut expected = vec![
            "mine.tmp".to_owned(),
            format!("{ID}.tmp"),
            format!("{ID}.png.tmp"),
            format!("{ID}.mine.0123456789abcdef.tmp"),
            format!("{ID}.png.0123.tmp"),
            format!("{ID}.png.0123456789abcdeg.tmp"),
            format!("{ID}.png.copy.0123456789abcdef.tmp"),
        ];
        for name in &expected {
            put(name.clone(), Some(old));
        }
        library.list();
        expected.push(format!("{OTHER_ID}.png.0123456789abcdef.tmp"));
        expected.sort();
        assert_eq!(files(&library), expected);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_thumbnail_is_kept_made_again_when_damaged_and_goes_with_its_picture() {
        let (dir, library) = temp("thumbnail");
        let kept = dir.join("cache");
        let library = library.with_thumbnails(Some(kept.clone()));
        let mut data = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(1000, 500, image::Rgb([200, 30, 90]))
            .write_to(&mut data, ImageFormat::Png)
            .unwrap();
        let id = library.add(data.get_ref(), details("City", 7)).unwrap().id;
        let file = kept.join(format!("{id}.png"));
        assert_eq!(library.thumbnail(&id).unwrap().dimensions(), (400, 200));
        assert!(file.is_file());
        // From the cache, without the picture being decoded again.
        image::RgbaImage::new(3, 2).save(&file).unwrap();
        assert_eq!(library.thumbnail(&id).unwrap().dimensions(), (3, 2));
        fs::write(&file, b"cut short").unwrap();
        assert_eq!(library.thumbnail(&id).unwrap().dimensions(), (400, 200));
        assert_eq!(image::image_dimensions(&file).unwrap(), (400, 200));
        library.delete(std::slice::from_ref(&id)).unwrap();
        assert!(!file.exists() && library.thumbnail(&id).is_none());
        assert!(library.thumbnail("../x").is_none());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_folder_that_cant_be_read_is_an_error_not_an_empty_library() {
        let (dir, library) = temp("unread");
        // Missing: empty.
        assert_eq!(library.list(), Listing::default());
        // A file where the folder should be.
        fs::write(&library.folder, b"").unwrap();
        let e = library.list().error.expect("told nothing");
        let path = library.folder.display().to_string();
        assert!(e.contains(&path), "{e}");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn thumbnails_of_pictures_that_are_gone_are_removed() {
        let (dir, library) = temp("orphans");
        let kept = dir.join("cache");
        let library = library.with_thumbnails(Some(kept.clone()));
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        library.thumbnail(&id).unwrap();
        let put = |name: &str| fs::write(kept.join(name), png()).unwrap();
        let orphan = format!("{ID}.png");
        put(&orphan);
        // Not of the library's form.
        put("holiday.png");
        put(&format!("{OTHER_ID}.jpg"));
        // Kept while the list can't be read.
        let aside = dir.join("aside");
        fs::rename(&library.folder, &aside).unwrap();
        fs::write(&library.folder, b"").unwrap();
        library.list();
        assert!(kept.join(&orphan).exists());
        fs::remove_file(&library.folder).unwrap();
        fs::rename(&aside, &library.folder).unwrap();
        library.list();
        let mut left: Vec<String> = fs::read_dir(&kept)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let mut expected = [
            format!("{OTHER_ID}.jpg"),
            format!("{id}.png"),
            "holiday.png".into(),
        ];
        expected.sort();
        assert_eq!(left, expected);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_thumbnail_goes_with_its_picture_even_when_its_details_stay() {
        let (dir, library) = temp("half-deleted");
        let kept = dir.join("cache");
        let library = library.with_thumbnails(Some(kept.clone()));
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        library.thumbnail(&id).unwrap();
        // A folder can't be removed as a file.
        let json = library.folder.join(format!("{id}.json"));
        fs::remove_file(&json).unwrap();
        fs::create_dir(&json).unwrap();
        assert!(library.delete(std::slice::from_ref(&id)).is_err());
        assert!(library.read(&id).is_err());
        assert!(!kept.join(format!("{id}.png")).exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn details_of_another_version_are_read() {
        let (dir, library) = temp("version");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        let json = r#"{"name": "Later", "made": 9, "seed": 12}"#;
        fs::write(library.folder.join(format!("{id}.json")), json).unwrap();
        let read = &library.list().pictures[0].details;
        assert_eq!((read.name.as_str(), read.made), ("Later", 9));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn renaming_changes_only_the_name() {
        let (dir, library) = temp("rename");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        library.rename(&id, "Neon").unwrap();
        assert_eq!(library.list().pictures[0].details, details("Neon", 7));
        assert_eq!(library.read(&id).unwrap(), png());
        // One deleted by another window doesn't come back as details alone.
        library.delete(std::slice::from_ref(&id)).unwrap();
        assert!(library.rename(&id, "Back").is_err());
        assert!(files(&library).is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn two_libraries_on_one_folder_see_each_others() {
        let (dir, a) = temp("two");
        let b = Library::new(a.folder.clone());
        let first = a.add(&png(), details("first", 1)).unwrap();
        let second = b.add(&png(), details("second", 2)).unwrap();
        assert_eq!(a.list().pictures, [second.clone(), first.clone()]);
        assert_eq!(b.list(), a.list());
        b.delete(std::slice::from_ref(&first.id)).unwrap();
        assert_eq!(a.list().pictures, [second]);
        // Deleted by the other window meanwhile: it is gone, as asked.
        a.delete(&[first.id]).unwrap();
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_id_already_taken_is_left_alone() {
        let (dir, library) = temp("taken");
        // Taken by a window that hasn't written its picture yet.
        fs::create_dir_all(&library.folder).unwrap();
        fs::write(library.folder.join(format!("{ID}.json")), b"").unwrap();
        let mut ids = [ID, OTHER_ID].into_iter().map(str::to_owned);
        let added = library
            .add_as(&png(), details("City", 7), || ids.next().unwrap())
            .unwrap();
        assert_eq!(added.id, OTHER_ID);
        // It gives up in the end.
        let e = library.add_as(&png(), details("City", 7), || ID.to_owned());
        assert!(matches!(e, Err(AddError::Disk(_))));
        assert_eq!(
            fs::read(library.folder.join(format!("{ID}.json"))).unwrap(),
            b""
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_id_cant_leave_the_folder() {
        let (dir, library) = temp("leave");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        let outside = dir.join("x.png");
        fs::write(&outside, png()).unwrap();
        fs::write(dir.join("x.json"), b"{}").unwrap();
        let absolute = dir.join("x").to_str().unwrap().to_owned();
        let up = format!("../pictures/{id}");
        for bad in [
            "../x",
            "..\\x",
            "..",
            "",
            "x",
            &absolute,
            &up,
            &format!("{id}.png"),
        ] {
            assert!(library.read(bad).is_err(), "{bad}");
            assert!(library.rename(bad, "y").is_err(), "{bad}");
            assert!(library.delete(&[bad.to_owned()]).is_err(), "{bad}");
        }
        assert_eq!(fs::read(&outside).unwrap(), png());
        assert_eq!(fs::read(dir.join("x.json")).unwrap(), b"{}");
        assert_eq!(names(&library), ["City"]);
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_isnt_followed() {
        let (dir, library) = temp("link");
        fs::create_dir_all(&library.folder).unwrap();
        let outside = dir.join("x.png");
        fs::write(&outside, png()).unwrap();
        let link = library.folder.join(format!("{ID}.png"));
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(library.list().pictures.is_empty());
        assert!(library.read(ID).is_err());
        library.delete(&[ID.to_owned()]).unwrap();
        assert!(fs::symlink_metadata(&link).is_err());
        assert_eq!(fs::read(&outside).unwrap(), png());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn deleting_goes_on_past_what_cant_be_deleted() {
        let (dir, library) = temp("delete");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        // A folder can't be removed as a file.
        fs::create_dir(library.folder.join(format!("{ID}.png"))).unwrap();
        let ids = ["../x", ID, &id].map(str::to_owned);
        let e = library.delete(&ids).unwrap_err();
        assert_eq!(e.lines().count(), 2, "{e}");
        assert!(e.contains(ID) && !e.contains(&id), "{e}");
        assert_eq!(files(&library), [format!("{ID}.png")]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_folder_that_cant_be_written_says_so() {
        let (dir, library) = temp("folder");
        // A file where the folder should be.
        fs::write(&library.folder, b"").unwrap();
        let e = library.add(&png(), details("City", 7)).unwrap_err();
        let path = library.folder.display().to_string();
        assert!(
            matches!(&e, AddError::Disk(e) if e.contains(&path)),
            "{e:?}"
        );
        assert!(library.list().pictures.is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_failed_write_leaves_nothing() {
        let (dir, library) = temp("failed");
        // A folder in the way of the picture.
        let name = format!("{ID}.png");
        fs::create_dir_all(library.folder.join(&name)).unwrap();
        let e = library.add_as(&png(), details("City", 7), || ID.to_owned());
        assert!(
            matches!(&e, Err(AddError::Disk(e)) if e.contains(ID)),
            "{e:?}"
        );
        assert_eq!(files(&library), [name]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_picture_is_kept_when_its_details_cant_be_written() {
        let (dir, library) = temp("details-failed");
        // A folder in the way of the details.
        let in_the_way = library.folder.join(format!("{ID}.json"));
        fs::create_dir_all(&in_the_way).unwrap();
        library
            .store(ID, &png(), "png", &details("City", 7))
            .unwrap();
        assert_eq!(library.read(ID).unwrap(), png());
        assert_eq!(library.list().pictures.len(), 1);
        assert_eq!(files(&library), [format!("{ID}.json"), format!("{ID}.png")]);
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn renaming_doesnt_lose_details_that_cant_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, library) = temp("unreadable");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        let file = library.folder.join(format!("{id}.json"));
        let allow = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        // The system's administrator reads it all the same.
        if fs::read(&file).is_err() {
            assert_eq!(library.list().pictures.len(), 1);
            let e = library.rename(&id, "Neon").unwrap_err();
            assert!(e.contains(&id), "{e}");
            allow(0o600);
            assert_eq!(library.list().pictures[0].details, details("City", 7));
        }
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_isnt_followed_for_details() {
        let (dir, library) = temp("details-link");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        let outside = dir.join("x.json");
        let json = r#"{"name": "Outside", "made": 9}"#;
        fs::write(&outside, json).unwrap();
        let link = library.folder.join(format!("{id}.json"));
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(names(&library), [""]);
        assert!(library.rename(&id, "Neon").is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), json);
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_isnt_written_through() {
        let (dir, library) = temp("temporary-link");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        let outside = dir.join("x.json");
        fs::write(&outside, "mine").unwrap();
        let link = library.folder.join(format!("{id}.json.tmp"));
        std::os::unix::fs::symlink(&outside, link).unwrap();
        library.rename(&id, "Neon").unwrap();
        assert_eq!(fs::read_to_string(&outside).unwrap(), "mine");
        assert_eq!(names(&library), ["Neon"]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_temporary_file_is_never_shared() {
        let (dir, library) = temp("temporary");
        let id = library.add(&png(), details("City", 7)).unwrap().id;
        // Another window's, or one that a crash left: opening it for writing would fail.
        let theirs = format!("{id}.json.tmp");
        fs::create_dir(library.folder.join(&theirs)).unwrap();
        library.rename(&id, "Neon").unwrap();
        assert_eq!(names(&library), ["Neon"]);
        assert_eq!(
            files(&library),
            [format!("{id}.json"), theirs, format!("{id}.png")]
        );
        // One under a name of this library's own isn't listed either.
        fs::write(
            library.folder.join(format!("{OTHER_ID}.png.0123.tmp")),
            png(),
        )
        .unwrap();
        assert_eq!(names(&library), ["Neon"]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_id_starts_with_the_date() {
        for (seconds, expected) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_798_675_199, "2026-12-30"),
            (1_798_675_200, "2026-12-31"),
            (4_107_542_400, "2100-03-01"),
        ] {
            assert_eq!(date(seconds), expected);
        }
        assert!(is_id(ID) && is_id(&new_id()));
        assert_ne!(new_id(), new_id());
    }
}
