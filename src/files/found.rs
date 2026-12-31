//! The images that the assistant fetched, kept with what they were found by: they are then found
//! again on the computer. They can go at any time, a project having a copy of its own.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image::ImageFormat;
use sha2::{Digest, Sha256};

use crate::assistant::find::words;
use crate::files::image_store::{About, AddError, Store, new_id, seconds};

/// The kinds of images kept: those the app adds as layers.
const FORMATS: [(ImageFormat, &str); 5] = [
    (ImageFormat::Png, "png"),
    (ImageFormat::Jpeg, "jpg"),
    (ImageFormat::WebP, "webp"),
    (ImageFormat::Bmp, "bmp"),
    (ImageFormat::Gif, "gif"),
];

/// Their folder: in the app's cache folder.
pub fn root() -> Option<PathBuf> {
    // The tests keep theirs apart from the user's.
    if cfg!(test) {
        let dir = format!("artwork-creator-test-found-{}", std::process::id());
        return Some(std::env::temp_dir().join(dir));
    }
    crate::cache_dir().map(|d| d.join("found"))
}

/// What is known of an image. Fields missing from its file are empty.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Details {
    /// What was searched when it was found, each once.
    pub words: Vec<String>,
    /// What the model saw in it.
    pub description: String,
    /// The page it is on, its own address, and the name of the site.
    pub page: String,
    pub address: String,
    pub site: String,
    /// Of its file: the same image isn't kept twice.
    pub sha256: String,
    /// When it came and was last used, in seconds since 1970.
    pub came: u64,
    pub used: u64,
}

/// An image kept, without its content.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub id: String,
    pub details: Details,
    pub format: ImageFormat,
    pub px: [u32; 2],
    /// The size of its file.
    pub bytes: u64,
}

/// The images fetched, in a folder that other windows may use too.
pub struct Found {
    store: Store,
    /// The most bytes they may take, if there is a limit.
    limit: Option<u64>,
}

impl Deref for Found {
    type Target = Store;

    fn deref(&self) -> &Store {
        &self.store
    }
}

impl Details {
    /// What an image is shown as: what it shows, else what found it, else its site.
    pub fn title(&self) -> String {
        match (self.description.trim(), &self.words[..]) {
            ("", []) => self.site.clone(),
            ("", words) => words.join(", "),
            (text, _) => text.to_owned(),
        }
    }

    /// The page it is on, if a browser opens it.
    pub fn web_page(&self) -> Option<&str> {
        web_page(&self.page)
    }
}

/// `page` if it is one that a browser opens: it comes from the web, and could be anything.
pub fn web_page(page: &str) -> Option<&str> {
    let web = ["https://", "http://"].iter().any(|s| page.starts_with(s));
    web.then_some(page)
}

impl Found {
    pub fn new(folder: PathBuf) -> Self {
        let thumbnails = folder.with_added_extension("thumbnails");
        let mut store = Store::new(folder, &FORMATS);
        store.thumbnails = Some(thumbnails);
        Self { store, limit: None }
    }

    /// Images go at each addition for all to take `bytes` at most: see [`Self::trim`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "nothing is fetched before the search on the web")
    )]
    pub fn with_limit(mut self, bytes: u64) -> Self {
        self.limit = Some(bytes);
        self
    }

    /// Keeps `data`, an image as received; one kept already gets the new words.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "nothing is fetched before the search on the web")
    )]
    pub fn add(&self, data: &[u8], mut details: Details) -> Result<Kept, AddError> {
        let now = seconds(SystemTime::now());
        details.sha256 = (Sha256::digest(data).iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        details.used = now;
        let same = |kept: &Kept| kept.details.sha256 == details.sha256;
        if let Some(mut kept) = self.list().into_iter().find(same) {
            for words in details.words {
                if !kept.details.words.contains(&words) {
                    kept.details.words.push(words);
                }
            }
            kept.details.used = now;
            self.write_details(&kept.id, &kept.details)
                .map_err(AddError::Disk)?;
            return Ok(kept);
        }
        details.came = now;
        let about = self.keep(data, &details, new_id)?;
        if let Some(limit) = self.limit {
            self.trim(limit);
        }
        Ok(kept(about, details))
    }

    /// Those with any of `words` in what is known of them, the best matches first, then the last
    /// used.
    pub fn search(&self, words: &str) -> Vec<Kept> {
        let mut found: Vec<(usize, Kept)> = (self.list().into_iter())
            .filter_map(|kept| {
                let d = &kept.details;
                let mut texts: Vec<&str> = d.words.iter().map(String::as_str).collect();
                texts.extend([d.description.as_str(), &d.site]);
                let score = words::score(words, &texts);
                (score > 0).then_some((score, kept))
            })
            .collect();
        // Listed by when they were last used, which a stable sort keeps.
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.into_iter().map(|(_, kept)| kept).collect()
    }

    /// Every image that can be read, the last used first.
    pub fn list(&self) -> Vec<Kept> {
        let ids = self.ids().unwrap_or_else(|e| {
            log::warn!("{e}");
            Default::default()
        });
        let mut all: Vec<Kept> = (ids.iter())
            .filter_map(|id| {
                let (about, path) = self.about(id)?;
                Some(kept(about, self.details(id, &path)))
            })
            .collect();
        all.sort_by(|a, b| (b.details.used, &b.id).cmp(&(a.details.used, &a.id)));
        self.remove_orphan_thumbnails();
        all
    }

    /// The details of `id`, dated by its file `path` when they are lost.
    fn details(&self, id: &str, path: &Path) -> Details {
        let mut details: Details = self.read_details(id).unwrap_or_default();
        if details.came == 0 {
            let written = std::fs::metadata(path).and_then(|m| m.modified());
            details.came = written.map_or(0, seconds);
            details.used = details.used.max(details.came);
        }
        details
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Details)) {
        let Some((_, path)) = self.about(id) else {
            return;
        };
        let mut details = self.details(id, &path);
        change(&mut details);
        if let Err(e) = self.write_details(id, &details) {
            log::warn!("{e}");
        }
    }

    /// Says what `id` shows, for it to be found by that.
    pub fn describe(&self, id: &str, text: &str) {
        self.change(id, |details| details.description = text.to_owned());
    }

    /// Notes that `id` is used now: it is kept longer than others.
    pub fn used(&self, id: &str) {
        self.change(id, |details| details.used = seconds(SystemTime::now()));
    }

    /// Deletes images until they take `limit` bytes at most: those too large by themselves, then
    /// those unused for longest.
    pub fn trim(&self, limit: u64) {
        let (mut gone, mut left): (Vec<Kept>, Vec<Kept>) =
            (self.list().into_iter()).partition(|kept| kept.bytes > limit);
        let mut total: u64 = left.iter().map(|kept| kept.bytes).sum();
        while total > limit
            && let Some(oldest) = left.pop()
        {
            total -= oldest.bytes;
            gone.push(oldest);
        }
        let ids: Vec<String> = gone.into_iter().map(|kept| kept.id).collect();
        if let Err(e) = self.delete(&ids) {
            log::warn!("{e}");
        }
    }

    /// Deletes them all.
    pub fn clear(&self) -> Result<(), String> {
        let ids: Vec<String> = self.ids()?.into_iter().collect();
        self.delete(&ids)
    }
}

fn kept(about: About, details: Details) -> Kept {
    Kept {
        id: about.id,
        details,
        format: about.format,
        px: about.px,
        bytes: about.bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Cursor;

    fn temp(name: &str) -> (PathBuf, Found) {
        let dir = std::env::temp_dir().join(format!("artwork-found-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap();
        let found = Found::new(dir.join("found"));
        (dir, found)
    }

    /// An image unlike those of another `shade`, all as large in bytes.
    fn bmp(shade: u8) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 3, image::Rgb([shade, 30, 90]))
            .write_to(&mut out, ImageFormat::Bmp)
            .unwrap();
        out.into_inner()
    }

    fn searched(words: &str) -> Details {
        Details {
            words: vec![words.into()],
            ..Details::default()
        }
    }

    fn ids(found: Vec<Kept>) -> Vec<String> {
        found.into_iter().map(|kept| kept.id).collect()
    }

    /// Sets when `id` was last used.
    fn set_used(found: &Found, id: &str, used: u64) {
        found.change(id, |details| details.used = used);
    }

    #[test]
    fn an_image_is_found_by_its_words_description_and_site() {
        let (dir, found) = temp("search");
        let a = found.add(&bmp(1), searched("carp")).unwrap().id;
        found.describe(&a, "A koi fish seen from above");
        let b = found.add(&bmp(2), searched("Koï")).unwrap().id;
        let site = Details {
            site: "ponds.example".into(),
            ..searched("water")
        };
        let c = found.add(&bmp(3), site).unwrap().id;
        for (id, used) in [(&a, 1), (&b, 2), (&c, 3)] {
            set_used(&found, id, used);
        }
        // The last used first, among equals.
        assert_eq!(ids(found.search("KOI")), [b.clone(), a.clone()]);
        assert_eq!(ids(found.search("fish koï")), [a, b]);
        assert_eq!(ids(found.search("ponds")), [c]);
        assert!(found.search("dragon").is_empty() && found.search("").is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_same_image_is_kept_once() {
        let (dir, found) = temp("once");
        let first = found.add(&bmp(1), searched("koi")).unwrap();
        found.describe(&first.id, "Red");
        for _ in 0..2 {
            let again = found.add(&bmp(1), searched("carp")).unwrap();
            assert_eq!(again.id, first.id);
        }
        let listed = found.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].details.words, ["koi", "carp"]);
        assert_eq!(listed[0].details.description, "Red");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_unused_go_first() {
        let (dir, found) = temp("trim");
        let kept: Vec<Kept> = (0..3)
            .map(|i| found.add(&bmp(i), searched("koi")).unwrap())
            .collect();
        for (kept, used) in kept.iter().zip([20, 10, 30]) {
            set_used(&found, &kept.id, used);
        }
        let size = kept[0].bytes;
        found.trim(3 * size);
        assert_eq!(found.list().len(), 3);
        found.trim(3 * size - 10);
        assert_eq!(ids(found.list()), [kept[2].id.clone(), kept[0].id.clone()]);
        // One too large by itself doesn't push the others out.
        let mut large = Cursor::new(Vec::new());
        image::RgbImage::new(40, 30)
            .write_to(&mut large, ImageFormat::Bmp)
            .unwrap();
        found.add(large.get_ref(), searched("koi")).unwrap();
        found.trim(2 * size);
        assert_eq!(found.list().len(), 2);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_limit_is_applied_after_each_addition() {
        let (dir, found) = temp("limit");
        let size = bmp(0).len() as u64;
        let found = found.with_limit(2 * size);
        let first = found.add(&bmp(0), searched("koi")).unwrap().id;
        let second = found.add(&bmp(1), searched("koi")).unwrap().id;
        assert_eq!(found.list().len(), 2);
        set_used(&found, &first, 20);
        set_used(&found, &second, 10);
        let third = found.add(&bmp(2), searched("koi")).unwrap().id;
        assert_eq!(ids(found.list()), [third.clone(), first.clone()]);
        // One kept already adds nothing.
        found.add(&bmp(0), searched("carp")).unwrap();
        assert_eq!(found.list().len(), 2);
        assert!(found.read(&second).is_err() && found.read(&third).is_ok());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn only_a_web_page_is_opened() {
        for (page, opens) in [
            ("https://example.com/koi", true),
            ("http://example.com", true),
            ("file:///etc/passwd", false),
            ("javascript:alert(1)", false),
            ("", false),
        ] {
            assert_eq!(web_page(page).is_some(), opens, "{page}");
        }
    }

    #[test]
    fn two_windows_share_the_folder() {
        let (dir, a) = temp("two");
        let b = Found::new(a.folder.clone());
        let id = a.add(&bmp(1), searched("koi")).unwrap().id;
        assert_eq!(b.list(), a.list());
        assert!(b.thumbnail(&id).is_some());
        b.clear().unwrap();
        assert!(a.read(&id).is_err() && a.thumbnail(&id).is_none());
        // Nothing of it comes back.
        a.describe(&id, "Gone");
        a.used(&id);
        a.trim(0);
        assert!(a.list().is_empty() && fs::read_dir(&a.folder).unwrap().next().is_none());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_folder_that_cant_be_written_says_so() {
        let (dir, found) = temp("folder");
        // A file where the folder should be.
        fs::write(&found.folder, b"").unwrap();
        let e = found.add(&bmp(1), searched("koi")).unwrap_err();
        assert!(matches!(e, AddError::Disk(_)));
        assert!(found.list().is_empty() && found.clear().is_err());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn damaged_details_dont_hide_an_image() {
        let (dir, found) = temp("damaged");
        let id = found.add(&bmp(1), searched("koi")).unwrap().id;
        fs::write(found.folder.join(format!("{id}.json")), b"{\"words\": ").unwrap();
        let listed = found.list();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].details.came > 0 && listed[0].details.words.is_empty());
        // It can be described again.
        found.describe(&id, "koi");
        assert_eq!(ids(found.search("koi")), [id]);
        fs::remove_dir_all(dir).ok();
    }
}
