//! The picture library on disk: every picture the assistant's service made, whichever project it
//! was for.
//!
//! How they are kept is in [`Store`].

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use image::ImageFormat;

use crate::files::image_store::{About, Store, new_id, seconds};
pub use crate::files::image_store::{AddError, date};
use crate::i18n::tr;

/// The kinds of pictures kept, with their files' extensions.
const FORMATS: [(ImageFormat, &str); 3] = [
    (ImageFormat::Png, "png"),
    (ImageFormat::Jpeg, "jpg"),
    (ImageFormat::WebP, "webp"),
];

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

/// The library in a folder: a [`Store`] with the details of pictures made.
pub struct Library(Store);

impl Deref for Library {
    type Target = Store;

    fn deref(&self) -> &Store {
        &self.0
    }
}

impl Library {
    pub fn new(folder: PathBuf) -> Self {
        Self(Store::new(folder, &FORMATS))
    }

    /// Keeps thumbnails in `folder`.
    pub fn with_thumbnails(mut self, folder: Option<PathBuf>) -> Self {
        self.0.thumbnails = folder;
        self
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
        let About {
            id,
            format,
            px,
            bytes,
        } = self.keep(data, &details, ids)?;
        Ok(Picture {
            id,
            details,
            format,
            px,
            bytes,
        })
    }

    /// The pictures, newest first, and how many can't be shown. Files that aren't the library's
    /// are left out; temporary ones that a crash left are removed.
    pub fn list(&self) -> Listing {
        let ids = match self.ids() {
            Ok(ids) => ids,
            Err(error) => {
                return Listing {
                    error: Some(error),
                    ..Listing::default()
                };
            }
        };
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

    fn picture(&self, id: String) -> Option<Picture> {
        let (about, path) = self.about(&id)?;
        Some(Picture {
            details: dated(self.read_details(&id).unwrap_or_default(), &path),
            id,
            format: about.format,
            px: about.px,
            bytes: about.bytes,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::image_store::is_id;
    use std::collections::BTreeSet;
    use std::fs::File;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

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
            let start = seconds / 86_400 * 86_400;
            assert_eq!(crate::files::image_store::day(expected), Some(start));
        }
        assert!(is_id(ID) && is_id(&new_id()));
        assert_ne!(new_id(), new_id());
    }
}
