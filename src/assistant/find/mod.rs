//! Finding images: those on the computer, for now. What is found gets an id for the whole
//! conversation, which is all that the model gives back: never a path nor an address.
//!
//! The names of files and what is known of images come from others: they are given to the model as
//! JSON texts, never as a part of what the app says.

pub mod folders;
pub mod image;
pub mod settings;
pub mod words;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use ::image::RgbaImage;
use serde_json::{Value, json};

use super::STOPPED;
use super::connector::POLL;
use super::values::cut;
use crate::document::P2;
use crate::files::found::Found;
use crate::files::image_store::date;
use crate::files::pictures::{Library, thumbnails};
use folders::{Limits, Query};
use settings::Settings;

/// The most images fetched, and pictures generated, that a search gives.
const MOST: usize = image::ON_SHEET / 2;
/// The most sheets of the user's own images for one message.
pub const SHEETS: usize = 4;
/// Longest title and description told, in characters.
const TITLE: usize = 200;
/// Largest file read.
const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Where an image is.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Fetched before, by its id among those (see [Found]).
    Kept(String),
    /// Made by a picture service, by its id in the library.
    Generated(String),
    /// In one of the folders that the user allows.
    File(PathBuf),
}

impl Source {
    /// It becomes shapes, not an image layer.
    pub fn is_drawing(&self) -> bool {
        let Source::File(path) = self else {
            return false;
        };
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    }
}

/// An image found.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// "f1", "f2"... in the conversation.
    pub id: String,
    pub source: Source,
    pub title: String,
    /// None for a drawing, or when it isn't known.
    pub px: Option<[u32; 2]>,
    /// The page it comes from.
    pub page: Option<String>,
    /// The site it comes from; empty for one of the computer.
    pub site: String,
}

/// What the conversation found, and where it may look now: shared with its thread.
#[derive(Default)]
pub struct Finds {
    /// Those of now: a folder removed in Preferences is no longer read, whatever was asked before.
    pub settings: Settings,
    all: Vec<Candidate>,
    /// What each search gave, by place in `all`.
    searches: Vec<Vec<usize>>,
}

pub type SharedFinds = Arc<Mutex<Finds>>;

/// The conversation's finds, even if a thread panicked with them.
pub fn lock(finds: &SharedFinds) -> MutexGuard<'_, Finds> {
    finds.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Finds {
    /// Starts a search, for what is then added.
    fn new_search(&mut self) {
        self.searches.push(Vec::new());
    }

    /// Adds an image to the last search, its id given here; the number of that id. One found before
    /// keeps it.
    fn add(&mut self, mut candidate: Candidate) -> usize {
        let known = self.all.iter().position(|c| c.source == candidate.source);
        let at = known.unwrap_or(self.all.len());
        candidate.id = format!("f{}", at + 1);
        if at == self.all.len() {
            self.all.push(candidate);
        } else {
            self.all[at] = candidate;
        }
        if let Some(search) = self.searches.last_mut()
            && !search.contains(&at)
        {
            search.push(at);
        }
        at + 1
    }

    pub fn get(&self, id: &str) -> Result<&Candidate, String> {
        let found = self.all.iter().find(|c| c.id == id);
        found.ok_or_else(|| {
            let id = json!(cut(id, 60));
            format!("there is no image {id}: the ids are those that find_images gave")
        })
    }

    /// The images that the last search to find `id` gave with it, in its order.
    pub fn beside(&self, id: &str) -> Vec<Candidate> {
        let holds = |search: &&Vec<usize>| search.iter().any(|at| self.all[*at].id == id);
        let search = self.searches.iter().rev().find(holds);
        let others = search.into_iter().flatten().map(|at| &self.all[*at]);
        others.filter(|c| c.id != id).cloned().collect()
    }
}

/// Where the images kept are.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// The folder of those fetched.
    pub found: Option<PathBuf>,
    /// The library's folder.
    pub generated: Option<PathBuf>,
}

impl Places {
    pub fn found(&self) -> Option<Found> {
        self.found.clone().map(Found::new)
    }

    fn library(&self) -> Option<Library> {
        let folder = self.generated.clone()?;
        let small = thumbnails(&folder);
        Some(Library::new(folder).with_thumbnails(small))
    }

    /// The file of an image, if it may still be read; else why, for the model: never where it is.
    pub fn read(&self, source: &Source, finds: &SharedFinds) -> Result<Vec<u8>, String> {
        let gone = || "it isn't on the computer anymore".to_owned();
        match source {
            Source::Kept(id) => self.found().ok_or_else(gone)?.read(id).map_err(|_| gone()),
            Source::Generated(id) => self
                .library()
                .ok_or_else(gone)?
                .read(id)
                .map_err(|_| gone()),
            Source::File(path) => {
                let allowed = lock(finds).settings.folders.clone();
                let Ok(about) = fs::metadata(path) else {
                    return Err(gone());
                };
                if !folders::is_allowed(path, &allowed) {
                    return Err("the user no longer allows its folder to be read".into());
                }
                if about.len() > MAX_FILE_BYTES {
                    return Err("its file is too large".into());
                }
                fs::read(path).map_err(|e| format!("its file can't be read: {}", e.kind()))
            }
        }
    }

    /// A small copy of an image.
    pub fn small(&self, source: &Source, finds: &SharedFinds) -> Result<RgbaImage, String> {
        let kept = match source {
            Source::Kept(id) => self.found().and_then(|found| found.thumbnail(id)),
            Source::Generated(id) => self.library().and_then(|library| library.thumbnail(id)),
            Source::File(_) => None,
        };
        if let Some(small) = kept {
            return Ok(small);
        }
        let data = self.read(source, finds)?;
        if source.is_drawing() {
            image::small_drawing(&data)
        } else {
            image::small(&data)
        }
    }
}

/// A result for the model: what it reads, and a sheet of images.
pub type Answer = (String, Option<Vec<u8>>);

/// A search on the computer.
pub struct Search {
    pub query: Query,
    /// The place it is for, in mm.
    pub size: P2,
    /// The model sees images.
    pub sees: bool,
    pub places: Places,
    pub finds: SharedFinds,
}

impl Search {
    /// What is found, for the model. It takes time, until `stop` is set: not for the UI thread.
    pub fn run(&self, stop: &AtomicBool) -> Result<Answer, String> {
        let settings = lock(&self.finds).settings.clone();
        let mut images = self.kept();
        images.extend(self.generated());
        let mut files = folders::search(&settings.folders, &self.query, Limits::default(), stop)
            .ok_or(STOPPED)?;
        let mut shown = Vec::new();
        let mut found = Vec::new();
        let mut listed = Vec::new();
        {
            let mut finds = lock(&self.finds);
            finds.new_search();
            for (candidate, mut about) in images {
                let source = candidate.source.clone();
                about["dpi_there"] = json!(candidate.px.map(|px| self.dpi(px)));
                let number = finds.add(candidate);
                about["id"] = json!(format!("f{number}"));
                shown.push((number, source));
                found.push(about);
            }
        }
        let sheet = self.sheet(&shown, stop)?;
        // Asked last: what was removed meanwhile isn't told.
        let now = lock(&self.finds).settings.clone();
        if now.folders != settings.folders {
            files
                .files
                .retain(|f| folders::is_allowed(&f.path, &now.folders));
            files.missing.clear();
        }
        {
            let mut finds = lock(&self.finds);
            for file in &files.files {
                let source = Source::File(file.path.clone());
                let name = file.shown.rsplit('/').next().unwrap_or_default();
                let drawing = source.is_drawing();
                let number = finds.add(Candidate {
                    id: String::new(),
                    source,
                    title: name.to_owned(),
                    px: file.px,
                    page: None,
                    site: String::new(),
                });
                let mut about = json!({"id": format!("f{number}"), "file": file.shown,
                    "kb": file.bytes.div_ceil(1000), "date": date(file.modified)});
                if drawing {
                    about["drawing"] = json!(true);
                } else {
                    about["px"] = json!(file.px);
                    about["dpi_there"] = json!(file.px.map(|px| self.dpi(px)));
                }
                listed.push(about);
            }
        }
        let mut answer = json!({"images": found, "files": listed});
        if files.more > 0 {
            answer["more_files"] = json!(files.more);
        }
        if !files.missing.is_empty() {
            answer["folders_not_there"] = json!(files.missing);
        }
        let mut notes = Vec::new();
        if files.partial {
            notes.push("Not everything in the folders was searched: name a folder.");
        }
        if now.folders.is_empty() {
            notes.push(
                "The user allows no folder to be searched: they are added in Edit > Preferences, \
                 Assistant, under Finding images.",
            );
        } else if !listed.is_empty() {
            notes.push(if now.look && self.sees {
                "look_at_images shows the files."
            } else {
                "You can't see the files: go by their names. place_image only offers them to the user \
                 in the chat."
            });
        }
        if sheet.is_some() {
            notes.push("The images are shown below, each under the number of its id.");
        }
        answer["notes"] = json!(notes);
        Ok((answer.to_string(), sheet))
    }

    /// What an image of this size prints at, covering the place.
    fn dpi(&self, px: [u32; 2]) -> u32 {
        dpi(px, self.size, true).round() as u32
    }

    /// Whether one of this extension and date is asked for. They are in no folder.
    fn takes(&self, format: ::image::ImageFormat, at: u64) -> bool {
        let Query {
            folder,
            format: wanted,
            after,
            before,
            ..
        } = &self.query;
        let is = |wanted: &String| {
            let wanted = wanted.trim_start_matches('.').to_lowercase();
            format.extensions_str().contains(&wanted.as_str())
        };
        folder.is_none()
            && wanted.as_ref().is_none_or(is)
            && after.is_none_or(|t| at >= t)
            && before.is_none_or(|t| at < t)
    }

    fn kept(&self) -> Vec<(Candidate, Value)> {
        let Some(found) = self.places.found() else {
            return Vec::new();
        };
        let words = self.query.words.trim();
        let all = match words {
            "" => found.list(),
            words => found.search(words),
        };
        all.into_iter()
            .filter(|kept| self.takes(kept.format, kept.details.came))
            .take(MOST)
            .map(|kept| {
                let d = kept.details;
                let title = cut(&d.title(), TITLE).to_string();
                let about = json!({"kind": "found before", "shows": title, "site": d.site,
                    "px": kept.px});
                let candidate = Candidate {
                    id: String::new(),
                    source: Source::Kept(kept.id),
                    title,
                    px: Some(kept.px),
                    page: Some(d.page).filter(|page| !page.is_empty()),
                    site: d.site,
                };
                (candidate, about)
            })
            .collect()
    }

    fn generated(&self) -> Vec<(Candidate, Value)> {
        let Some(library) = self.places.library() else {
            return Vec::new();
        };
        let words = self.query.words.trim();
        let mut all: Vec<_> = (library.list().pictures.into_iter())
            .filter(|p| self.takes(p.format, p.details.made))
            .map(|p| {
                (
                    words::score(words, &[&p.details.name, &p.details.prompt]),
                    p,
                )
            })
            .filter(|(score, _)| words.is_empty() || *score > 0)
            .collect();
        // The newest first among those as good.
        all.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        all.into_iter()
            .take(MOST)
            .map(|(_, picture)| {
                let d = picture.details;
                let about = json!({"kind": "generated", "name": cut(&d.name, TITLE).to_string(),
                    "shows": cut(&d.prompt, TITLE).to_string(), "px": picture.px});
                let candidate = Candidate {
                    id: String::new(),
                    source: Source::Generated(picture.id),
                    title: d.name,
                    px: Some(picture.px),
                    page: None,
                    site: String::new(),
                };
                (candidate, about)
            })
            .collect()
    }

    /// The images on a sheet, if the model sees them and one can be drawn.
    fn sheet(
        &self,
        images: &[(usize, Source)],
        stop: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, String> {
        if !self.sees {
            return Ok(None);
        }
        let mut small = Vec::new();
        for (number, source) in images {
            if stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            if let Ok(image) = self.places.small(source, &self.finds) {
                small.push((*number, image));
            }
        }
        if small.is_empty() {
            return Ok(None);
        }
        image::sheet(&small).map(Some)
    }
}

/// What an image of `px` prints at in a place of `size` mm, which it covers or is fitted in.
pub fn dpi(px: [u32; 2], size: P2, covers: bool) -> f32 {
    let [across, down] = [0, 1].map(|i| px[i] as f32 / (size[i] / 25.4));
    if covers {
        across.min(down)
    } else {
        across.max(down)
    }
}

/// Images that the model asks to see.
pub struct LookAt {
    pub images: Vec<Candidate>,
    pub places: Places,
    pub finds: SharedFinds,
}

impl LookAt {
    /// Their sheet. As [Search::run]; a drive that hangs holds up only a thread left behind.
    pub fn run(self, stop: &AtomicBool) -> Result<Answer, String> {
        let (send, received) = mpsc::channel();
        let Self {
            images,
            places,
            finds,
        } = self;
        let ids: Vec<String> = images.iter().map(|c| c.id.clone()).collect();
        let files = (images.iter()).any(|c| matches!(c.source, Source::File(_)));
        let (asked, last) = (lock(&finds).settings.clone(), finds.clone());
        std::thread::spawn(move || {
            for candidate in images {
                let file = matches!(candidate.source, Source::File(_));
                let small = if file && !lock(&finds).settings.look {
                    Err("the user no longer lets you see it".to_owned())
                } else {
                    places.small(&candidate.source, &finds)
                };
                if send.send(small).is_err() {
                    return;
                }
            }
        });
        let mut small = Vec::new();
        let mut failed = Vec::new();
        for id in &ids {
            let image = loop {
                if stop.load(Ordering::Relaxed) {
                    return Err(STOPPED.into());
                }
                match received.recv_timeout(POLL) {
                    Ok(image) => break image,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    // It panicked: a file that a decoder doesn't stand.
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        break Err("it can't be read".into());
                    }
                }
            };
            match image {
                Ok(image) => small.push((id[1..].parse().unwrap_or_default(), image)),
                Err(why) => failed.push(format!("{id} can't be shown: {}", cut(&why, 200))),
            }
        }
        if small.is_empty() {
            return Err(failed.join("\n"));
        }
        let sheet = image::sheet(&small)?;
        let now = lock(&last).settings.clone();
        let removed = asked.folders.iter().any(|f| !now.folders.contains(f));
        if files && (removed || !now.look) {
            return Err("the user changed what you may see meanwhile: search again".into());
        }
        failed.insert(0, "Shown below, each under the number of its id".into());
        Ok((failed.join("\n"), Some(sheet)))
    }
}
