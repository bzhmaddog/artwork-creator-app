//! Searching the folders that the user allows, by the names of files. They are only ever read, and
//! nothing outside of them is.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::words::{fold, score};
use crate::assistant::connector::POLL;
use crate::files::image_store::seconds;

/// The files searched, by their extensions: what the app adds as an image layer, and drawings.
const EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "svg"];
/// How long the sizes of the results may take to be read.
const SIZES: Duration = Duration::from_secs(3);

/// What is searched. Dates are in seconds since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Any of them; the newest files when empty.
    pub words: String,
    /// Only in folders with this in their path, as shown.
    pub folder: Option<String>,
    /// Only files of this extension.
    pub format: Option<String>,
    pub after: Option<u64>,
    pub before: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The files looked at in each folder allowed, and the time for all of them.
    pub files: usize,
    pub time: Duration,
    pub results: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            files: 100_000,
            time: Duration::from_secs(10),
            results: 50,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: PathBuf,
    /// Its path from the folder allowed, which starts it: all that the model is told.
    pub shown: String,
    /// None for a drawing, or what can't be read.
    pub px: Option<[u32; 2]>,
    pub bytes: u64,
    pub modified: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub files: Vec<File>,
    /// How many more there are.
    pub more: usize,
    /// The names of the folders that aren't there.
    pub missing: Vec<String>,
    /// Not everything was searched.
    pub partial: bool,
}

/// What one folder gave.
struct Walked {
    files: Vec<File>,
    missing: bool,
    partial: bool,
}

/// The files of `folders` that `query` asks for, the best matches first, then the newest. None once
/// `stop` is set. Each folder has a thread of its own, left behind if its drive hangs.
pub fn search(
    folders: &[PathBuf],
    query: &Query,
    limits: Limits,
    stop: &AtomicBool,
) -> Option<Results> {
    let until = Instant::now() + limits.time;
    let (send, received) = mpsc::channel();
    let ended = Arc::new(AtomicBool::new(false));
    // However this returns, the walks end.
    let _end = End(ended.clone());
    for (i, folder) in folders.iter().enumerate() {
        let (send, folder, query, ended) =
            (send.clone(), folder.clone(), query.clone(), ended.clone());
        std::thread::spawn(move || {
            let walked = walk(&folder, &query, limits.files, until, &ended);
            send.send((i, walked)).ok();
        });
    }
    let mut results = Results::default();
    let mut waited: Vec<usize> = (0..folders.len()).collect();
    while !waited.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        if let Ok((i, walked)) = received.recv_timeout(POLL) {
            waited.retain(|other| *other != i);
            results.files.extend(walked.files);
            results.partial |= walked.partial;
            if walked.missing {
                results.missing.push(name(&folders[i]));
            }
        } else if Instant::now() > until + 4 * POLL {
            results.partial = true;
            break;
        }
    }
    // Two folders can lead to the same files, by a link.
    let mut seen = HashSet::new();
    results.files.retain(|file| seen.insert(file.path.clone()));
    let rank = |file: &File| score(&query.words, &[&file.shown]);
    results.files.sort_by_cached_key(|file| {
        std::cmp::Reverse((rank(file), file.modified, file.shown.clone()))
    });
    results.more = results.files.len().saturating_sub(limits.results);
    results.files.truncate(limits.results);
    read_sizes(&mut results.files, stop)?;
    Some(results)
}

/// Set when it is dropped.
struct End(Arc<AtomicBool>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Whether `path` still is in one of `folders`, once its links are followed: to be asked just
/// before a file found earlier is read.
pub fn is_allowed(path: &Path, folders: &[PathBuf]) -> bool {
    let Ok(real) = path.canonicalize() else {
        return false;
    };
    let roots = folders
        .iter()
        .filter_map(|folder| folder.canonicalize().ok());
    roots.into_iter().any(|root| real.starts_with(root))
}

/// The name a folder goes by.
pub fn name(folder: &Path) -> String {
    let name = folder.file_name().map(|name| name.to_string_lossy());
    // A whole drive has none.
    name.map_or_else(|| "Drive".into(), |name| name.into_owned())
}

fn walk(folder: &Path, query: &Query, most: usize, until: Instant, ended: &AtomicBool) -> Walked {
    let mut walked = Walked {
        files: Vec::new(),
        missing: false,
        partial: false,
    };
    let Some(root) = folder.canonicalize().ok().filter(|root| root.is_dir()) else {
        walked.missing = true;
        return walked;
    };
    let mut seen = 0;
    let mut left = vec![(root.clone(), name(folder))];
    while let Some((dir, shown)) = left.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            // One the user can't read, or gone meanwhile.
            Err(_) => {
                walked.partial = true;
                continue;
            }
        };
        for entry in entries.flatten() {
            if ended.load(Ordering::Relaxed) || Instant::now() > until {
                walked.partial = true;
                return walked;
            }
            let (Ok(kind), Ok(file)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            if file.starts_with('.') || is_hidden(&entry) {
                continue;
            }
            let (path, shown) = (entry.path(), format!("{shown}/{file}"));
            if kind.is_dir() {
                left.push((path, shown));
                continue;
            }
            if seen == most {
                walked.partial = true;
                return walked;
            }
            seen += 1;
            // A link to a folder isn't followed: it could lead back up.
            let stays = || {
                path.canonicalize()
                    .is_ok_and(|p| p.is_file() && p.starts_with(&root))
            };
            if is_wanted(&shown, query)
                && (kind.is_file() || kind.is_symlink() && stays())
                && let Ok(about) = fs::metadata(&path)
            {
                let modified = about.modified().map_or(0, seconds);
                if query.after.is_none_or(|t| modified >= t)
                    && query.before.is_none_or(|t| modified < t)
                {
                    walked.files.push(File {
                        path,
                        shown,
                        px: None,
                        bytes: about.len(),
                        modified,
                    });
                }
            }
        }
    }
    walked
}

/// Whether the name of a file is what `query` asks for.
fn is_wanted(shown: &str, query: &Query) -> bool {
    let (folder, file) = shown.rsplit_once('/').unwrap_or(("", shown));
    let Some((_, extension)) = file.rsplit_once('.') else {
        return false;
    };
    let extension = extension.to_lowercase();
    let same = |a: &str, b: &str| a == b || [a, b].iter().all(|e| ["jpg", "jpeg"].contains(e));
    let format = query
        .format
        .as_deref()
        .map(|f| f.trim_start_matches('.').to_lowercase());
    EXTENSIONS.contains(&extension.as_str())
        && format.is_none_or(|format| same(&format, &extension))
        && (query.folder.as_deref())
            .is_none_or(|wanted| fold(folder).contains(fold(wanted).trim_matches('/')))
        && (query.words.trim().is_empty() || score(&query.words, &[shown]) > 0)
}

#[cfg(windows)]
fn is_hidden(entry: &fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    (entry.metadata()).is_ok_and(|about| about.file_attributes() & HIDDEN != 0)
}

#[cfg(not(windows))]
fn is_hidden(_: &fs::DirEntry) -> bool {
    false
}

/// Reads the pixels of `files` from their headers, those that can be in time. None when stopped.
fn read_sizes(files: &mut [File], stop: &AtomicBool) -> Option<()> {
    let paths: Vec<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
    let (send, received) = mpsc::channel();
    std::thread::spawn(move || {
        for (i, path) in paths.iter().enumerate() {
            if send.send((i, size(path))).is_err() {
                return;
            }
        }
    });
    let until = Instant::now() + SIZES;
    loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match received.recv_timeout(POLL) {
            Ok((i, px)) => files[i].px = px,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Some(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() > until {
            return Some(());
        }
    }
}

/// The pixels of an image as it is seen: a photo can be kept turned.
fn size(path: &Path) -> Option<[u32; 2]> {
    use image::ImageDecoder;
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format();
    let mut decoder = reader.ok()?.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let turned = decoder.orientation().is_ok_and(|o| o.to_exif() >= 5);
    Some(if turned { [h, w] } else { [w, h] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    /// A folder of the test's own holding `Arcade`, the one allowed, with `files` in it, each
    /// newer than the one before.
    fn temp(test: &str, files: &[&str]) -> (PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("artwork-folders-{test}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let root = dir.join("Arcade");
        fs::create_dir_all(&root).unwrap();
        for (i, file) in files.iter().enumerate() {
            put(&root.join(file), 1_000 * (i as u64 + 1));
        }
        (dir, root)
    }

    fn put(path: &Path, modified: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let is_png = path.extension().is_some_and(|e| e == "png");
        if is_png {
            image::RgbImage::new(4, 3).save(path).unwrap();
        } else {
            fs::write(path, b"x").unwrap();
        }
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(modified))
            .unwrap();
    }

    fn query(words: &str) -> Query {
        Query {
            words: words.into(),
            ..Query::default()
        }
    }

    fn found(root: &Path, query: &Query) -> Vec<String> {
        let results = all(&[root.to_owned()], query);
        results.files.into_iter().map(|file| file.shown).collect()
    }

    fn all(folders: &[PathBuf], query: &Query) -> Results {
        search(folders, query, Limits::default(), &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn files_are_found_by_name_and_folder() {
        let (dir, root) = temp("name", &["Fish/koi_01.png", "Fish/carp.jpg", "logo.svg"]);
        assert_eq!(found(&root, &query("KOÏ")), ["Arcade/Fish/koi_01.png"]);
        // Both words before one, though it is older.
        let both = ["Arcade/Fish/koi_01.png", "Arcade/Fish/carp.jpg"];
        assert_eq!(found(&root, &query("fish koi")), both);
        assert!(found(&root, &query("dragon")).is_empty());
        let koi = &all(&[root], &query("koi")).files[0];
        assert_eq!((koi.px, koi.modified), (Some([4, 3]), 1_000));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn hidden_ones_are_left_out_and_only_images_are_listed() {
        let files = [
            ".koi.png",
            ".git/koi.png",
            "koi.txt",
            "koi",
            "koi.PNG",
            "koi.svg",
        ];
        let (dir, root) = temp("hidden", &files);
        assert_eq!(
            found(&root, &query("")),
            ["Arcade/koi.svg", "Arcade/koi.PNG"]
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn format_dates_and_folder_narrow_it() {
        let (dir, root) = temp("narrow", &["A/1.jpg", "A/2.jpeg", "B/3.png", "A/4.png"]);
        let narrowed = |change: fn(&mut Query)| {
            let mut query = Query::default();
            change(&mut query);
            found(&root, &query)
        };
        let jpeg = narrowed(|q| q.format = Some("JPG".into()));
        assert_eq!(jpeg, ["Arcade/A/2.jpeg", "Arcade/A/1.jpg"]);
        let folder = narrowed(|q| q.folder = Some("arcade/b/".into()));
        assert_eq!(folder, ["Arcade/B/3.png"]);
        let dates = narrowed(|q| (q.after, q.before) = (Some(2_000), Some(4_000)));
        assert_eq!(dates, ["Arcade/B/3.png", "Arcade/A/2.jpeg"]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn no_words_gives_the_newest_first() {
        let (dir, root) = temp("newest", &["b.png", "c.png", "a.png"]);
        let newest = ["Arcade/a.png", "Arcade/c.png", "Arcade/b.png"];
        assert_eq!(found(&root, &query(" ")), newest);
        let limits = Limits {
            results: 1,
            ..Limits::default()
        };
        let stop = AtomicBool::new(false);
        let results = search(&[root], &query(""), limits, &stop).unwrap();
        assert_eq!((results.files.len(), results.more), (1, 2));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_missing_folder_is_told() {
        let (dir, root) = temp("missing", &["koi.png"]);
        let results = all(&[dir.join("Unplugged"), root], &query("koi"));
        assert_eq!(results.missing, ["Unplugged"]);
        assert_eq!(results.files.len(), 1);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn too_many_files_are_said_to_be() {
        let (dir, root) = temp("many", &["1.png", "2.png", "3.png", "4.png", "5.png"]);
        let stop = AtomicBool::new(false);
        for (files, partial) in [(3, true), (5, false)] {
            let limits = Limits {
                files,
                ..Limits::default()
            };
            let results = search(std::slice::from_ref(&root), &query(""), limits, &stop).unwrap();
            assert_eq!((results.files.len(), results.partial), (files, partial));
        }
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn stop_ends_a_walk() {
        let (dir, root) = temp("stop", &["koi.png"]);
        let stopped = AtomicBool::new(true);
        assert_eq!(
            search(&[root], &query(""), Limits::default(), &stopped),
            None
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn no_full_path_is_shown() {
        let (dir, root) = temp("shown", &["Fish/koi.png"]);
        let parent = dir.file_name().unwrap().to_str().unwrap();
        assert!(
            all(&[root], &query(""))
                .files
                .iter()
                .all(|f| !f.shown.contains(parent))
        );
        fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_isnt_followed() {
        use std::os::unix::fs::symlink;
        let (dir, root) = temp("link", &["koi.png"]);
        put(&dir.join("Private/koi_secret.png"), 9_000);
        symlink(dir.join("Private"), root.join("koi_folder")).unwrap();
        symlink(
            dir.join("Private/koi_secret.png"),
            root.join("koi_link.png"),
        )
        .unwrap();
        symlink(root.join("koi.png"), root.join("koi_inside.png")).unwrap();
        // Up to itself: it would never end.
        symlink(&root, root.join("koi_loop")).unwrap();
        let mut names = found(&root, &query("koi"));
        names.sort();
        assert_eq!(names, ["Arcade/koi.png", "Arcade/koi_inside.png"]);

        let folders = [root.clone()];
        assert!(is_allowed(&root.join("koi_inside.png"), &folders));
        for out in [
            "koi_link.png",
            "koi_folder/koi_secret.png",
            "../Private/koi_secret.png",
        ] {
            assert!(!is_allowed(&root.join(out), &folders), "{out}");
        }
        assert!(!is_allowed(&root.join("koi.png"), &[]));
        fs::remove_dir_all(dir).ok();
    }
}
