//! Template repositories: an index of templates on the web (`templates.json`, published by
//! a templates repository on GitHub Pages), each template with its versions and, per
//! version, a zip to install and a thumbnail. The template manager's Available tab lists
//! them; installing one goes through the template import (`archive::import`).
//!
//! The index (format 1):
//!
//! ```json
//! {"format": 1, "name": "...", "templates": [{
//!     "id": "cosmox-t16", "name": "T16", "vendor": "Cosmox", "model": "T16",
//!     "description": "16-button arcade controller", "latest": "1.2",
//!     "versions": [{"version": "1.2", "released": "2026-12-05", "changes": "...",
//!         "verified": true, "engines": {"app": ">=0.24.0"},
//!         "thumbnail": {"url": "https://...", "sha256": "...", "size": 24000},
//!         "file": {"url": "https://.../cosmox-t16.zip", "sha256": "...", "size": 6789}}]
//! }]}
//! ```
//!
//! It is read as plugin lists are (`render::effects::repository`): other fields are
//! ignored, and a template or a version this app can't read is left out, the rest kept.
//! A version is offered if this app meets its `engines.app` (Cargo's syntax), and if it
//! is not later than `latest`. An address may be relative to the index's (`files/x.zip`):
//! a repository's preview (`make serve`) lists its files so.

use std::path::{Path, PathBuf};

use semver::VersionReq;
use serde::{Deserialize, Serialize};

use crate::render::effects::repository::{
    self as plugins, Download, check_file, get_file, get_text, readable, template_scheme,
    version_parts,
};

/// The official templates repository, always listed until removed: its index as the
/// templates repository publishes it on GitHub Pages.
pub const OFFICIAL: &str = "https://bzhmaddog.github.io/artwork-creator-templates/templates.json";

/// The format of the index this app reads.
const FORMAT: u32 = 1;
/// Longest index read.
const MAX_INDEX: u64 = 4 << 20;
/// Largest thumbnail and zip downloaded: a template is far smaller.
const MAX_THUMBNAIL: u64 = 4 << 20;
const MAX_ZIP: u64 = 64 << 20;
/// The file an installed template's folder gets, saying where it was installed from.
pub const SOURCE_FILE: &str = "source.json";

/// A repository's index of templates.
#[derive(Clone, Debug, Deserialize)]
pub struct Index {
    pub format: u32,
    pub name: String,
    #[serde(deserialize_with = "readable")]
    pub templates: Vec<Entry>,
    /// Read from the copy saved when it last loaded, the repository being out of reach.
    #[serde(skip)]
    pub saved: Option<crate::render::effects::repository::Saved>,
}

/// A template of an index.
#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    /// Its folder name in the repository, which never changes.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub vendor: Option<String>,
    /// The controller model it fits, as `template.json` names it.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub description: String,
    /// The newest version released: none later is offered.
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(deserialize_with = "readable")]
    pub versions: Vec<Version>,
}

/// A version of a template.
#[derive(Clone, Debug, Deserialize)]
pub struct Version {
    pub version: String,
    /// When it was released (`2026-12-05`).
    #[serde(default)]
    pub released: String,
    /// What changed in it.
    #[serde(default)]
    pub changes: String,
    /// It was printed and checked on the controller: it fits. Not verified when absent.
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub engines: Engines,
    /// A picture of it; one that can't be read is left out, the version kept.
    #[serde(default, deserialize_with = "lenient_download")]
    pub thumbnail: Option<Download>,
    /// Its zip.
    pub file: Download,
}

/// What a version needs.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Engines {
    /// The versions of the app it works in (Cargo's syntax): all if absent.
    #[serde(default)]
    pub app: Option<String>,
}

/// A download that reads, else none (logged).
fn lenient_download<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Download>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v)
        .map_err(|e| log::warn!("template index: thumbnail left out, unreadable: {e}"))
        .ok())
}

impl Entry {
    /// Its vendor and name ("Cosmox - T16"), or its name alone, as installed templates
    /// are shown.
    pub fn full_name(&self) -> String {
        match &self.vendor {
            Some(v) => format!("{v} - {}", self.name),
            None => self.name.clone(),
        }
    }

    /// The versions offered here, the newest first: those this app meets the needs of,
    /// up to `latest`.
    pub fn offered(&self) -> Vec<&Version> {
        let latest = self.latest.as_deref().and_then(version_parts);
        let mut out: Vec<&Version> = (self.versions.iter())
            .filter(|v| v.works_here())
            .filter(|v| {
                let parts = version_parts(&v.version);
                latest.as_ref().is_none_or(|l| parts.as_ref() <= Some(l))
            })
            .collect();
        out.sort_by_key(|v| std::cmp::Reverse(version_parts(&v.version)));
        out
    }
}

/// The version of `entry` as numbers, to tell which of two is the later.
pub fn version_parts_of(entry: &super::TemplateEntry) -> Option<Vec<u64>> {
    version_parts(entry.version.as_deref()?)
}

/// The latest version of the template `id` in `index`, if it has any.
fn latest_of(index: &Index, id: &str) -> Option<String> {
    let entry = index.templates.iter().find(|t| t.id == id)?;
    (entry.versions.iter())
        .max_by_key(|v| version_parts(&v.version))
        .map(|v| v.version.clone())
}

/// The version of the template `id` in the repository whose index is `index`, when
/// pushing `version` over it wouldn't be a step up: the same or a later one. `None`
/// without one, or when it can't be told.
pub fn not_older(index: &Index, id: &str, version: Option<&str>) -> Option<String> {
    let theirs = latest_of(index, id)?;
    (version.and_then(version_parts) <= version_parts(&theirs)).then_some(theirs)
}

impl Version {
    /// Whether this app meets its `engines.app`.
    pub fn works_here(&self) -> bool {
        let app = semver::Version::parse(env!("CARGO_PKG_VERSION")).ok();
        match (self.engines.app.as_deref(), app) {
            (None, _) => true,
            (Some(req), Some(app)) => VersionReq::parse(req).is_ok_and(|r| r.matches(&app)),
            (Some(_), None) => false,
        }
    }
}

/// `url` read from the index at `base`: itself if absolute, else relative to the
/// index's folder (`files/x.zip`) or its site (`/files/x.zip`).
fn resolve(base: &str, url: &str) -> String {
    if url.contains("://") {
        return url.to_owned();
    }
    if let Some(path) = url.strip_prefix('/') {
        let site = base.find("://").map_or(base.len(), |i| {
            let rest = &base[i + 3..];
            i + 3 + rest.find('/').unwrap_or(rest.len())
        });
        return format!("{}/{path}", &base[..site]);
    }
    let folder = base.rfind('/').map_or(base, |i| &base[..=i]);
    format!("{folder}{url}")
}

/// Whether `id` can name a template of a repository: lowercase letters, digits and
/// hyphens.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Reads the index at `url` (`json`), checking it: what is wrong with it, otherwise. A
/// template or a version that is wrong, or that this app can't read, is left out
/// (logged); a template left without versions too.
pub fn parse(json: &str, url: &str) -> Result<Index, String> {
    let mut index: Index = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if index.format != FORMAT {
        return Err(format!(
            "format {} not supported (this app reads format {FORMAT})",
            index.format
        ));
    }
    if index.name.trim().is_empty() {
        return Err("the repository has no name".into());
    }
    let mut ids = std::collections::BTreeSet::new();
    index.templates.retain_mut(|t| {
        let r = check_entry(t, url).and_then(|()| {
            (ids.insert(t.id.clone()))
                .then_some(())
                .ok_or_else(|| "listed twice".to_owned())
        });
        r.map_err(|e| log::warn!("template index: template \"{}\" left out: {e}", t.id))
            .is_ok()
    });
    Ok(index)
}

/// Checks a template of the index at `url`, its addresses made absolute, leaving out its
/// versions that are wrong (logged); an error if it is wrong itself, or has no version
/// left.
fn check_entry(t: &mut Entry, url: &str) -> Result<(), String> {
    if !is_id(&t.id) || t.name.trim().is_empty() {
        return Err("no id or no name".into());
    }
    if (t.latest.as_deref()).is_some_and(|l| version_parts(l).is_none()) {
        return Err("latest is not a version number".into());
    }
    let id = t.id.clone();
    t.versions.retain_mut(|v| {
        (check_version(v, url))
            .map_err(|e| log::warn!("template index: {id} {} left out: {e}", v.version))
            .is_ok()
    });
    if t.versions.is_empty() {
        return Err("no version this app can read".into());
    }
    Ok(())
}

/// Refuses a file on this machine (`http://127.0.0.1` or `http://localhost`) listed by an
/// index that isn't: a remote index would have the app send requests to local servers.
/// Debug builds (`debug`) allow it, to test with.
fn check_local_file(index: &str, file: &str, debug: bool) -> Result<(), String> {
    if debug || !plugins::is_loopback_http(file) || plugins::is_loopback_http(index) {
        Ok(())
    } else {
        Err(format!("{file} is on this machine, its index isn't"))
    }
}

/// What is wrong with a version of the index at `url`, if anything; its addresses made
/// absolute.
fn check_version(v: &mut Version, url: &str) -> Result<(), String> {
    if version_parts(&v.version).is_none() {
        return Err("not a version number".into());
    }
    if let Some(req) = &v.engines.app {
        VersionReq::parse(req).map_err(|e| format!("not a version requirement: {e}"))?;
    }
    v.file.url = resolve(url, &v.file.url);
    check_local_file(url, &v.file.url, cfg!(debug_assertions))?;
    let safe = check_file(&v.file, template_scheme)?;
    let zip = Path::new(v.file.file_name()).extension();
    if !safe || !zip.is_some_and(|e| e.eq_ignore_ascii_case(super::archive::EXTENSION)) {
        return Err(format!("{}: not a template archive name", v.file.url));
    }
    if v.file.size > MAX_ZIP {
        return Err(format!("{}: too large", v.file.url));
    }
    if let Some(thumb) = &mut v.thumbnail {
        thumb.url = resolve(url, &thumb.url);
        let local = check_local_file(url, &thumb.url, cfg!(debug_assertions));
        if let Err(e) = local
            .and_then(|()| check_file(thumb, template_scheme))
            .and_then(|_| {
                (thumb.size <= MAX_THUMBNAIL)
                    .then_some(())
                    .ok_or_else(|| "too large".to_owned())
            })
        {
            log::warn!("template index: {} thumbnail left out: {e}", v.version);
            v.thumbnail = None;
        }
    }
    Ok(())
}

/// Downloads and checks the index at `url`.
pub fn fetch(url: &str) -> Result<Index, String> {
    let url = url.trim();
    parse(&get_text(url, MAX_INDEX, template_scheme)?, url)
}

/// The index at `url` as [`fetch`] reads it, else the copy saved when it last loaded
/// (see [`plugins::get_list`]).
pub fn fetch_or_saved(url: &str) -> Result<Index, String> {
    let url = url.trim();
    let (mut index, saved) =
        plugins::get_list(url, MAX_INDEX, template_scheme, |text| parse(text, url))?;
    index.saved = saved;
    Ok(index)
}

/// Where downloaded thumbnails and zips are kept, by their SHA-256.
fn cache_dir() -> Option<PathBuf> {
    crate::cache_dir().map(|d| d.join("templates"))
}

/// The bytes of `d`, from the cache when it holds them (checked again), else downloaded,
/// checked and kept in the cache, as `<sha256>.<extension>`.
fn cached(d: &Download) -> Result<(Vec<u8>, Option<PathBuf>), String> {
    let ext = Path::new(d.file_name())
        .extension()
        .map(|e| e.to_string_lossy());
    let name = format!(
        "{}.{}",
        d.sha256.to_ascii_lowercase(),
        ext.unwrap_or_default()
    );
    let path = cache_dir().map(|dir| dir.join(name));
    if let Some(path) = &path
        && let Ok(data) = std::fs::read(path)
        && plugins::check_data(&data, d).is_ok()
    {
        return Ok((data, Some(path.clone())));
    }
    let data = get_file(d, template_scheme)?;
    let kept = path.filter(|path| {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, &data));
        written
            .map_err(|e| log::warn!("{}: {e}", path.display()))
            .is_ok()
    });
    Ok((data, kept))
}

/// A version's thumbnail, decoded.
pub fn thumbnail(d: &Download) -> Result<image::RgbaImage, String> {
    let (data, _) = cached(d)?;
    Ok(image::load_from_memory(&data)
        .map_err(|e| e.to_string())?
        .to_rgba8())
}

/// Downloads the zip of `entry` at `version`, from the index at `url`, and reads it
/// as an import does (`archive::import`): the template, checked, to install, with where
/// it comes from.
pub fn download(
    url: &str,
    entry: &Entry,
    version: &Version,
) -> Result<super::archive::Imported, String> {
    let (data, path) = cached(&version.file)?;
    // Without a cache, read from a file of its own.
    let temp = crate::files::scratch::dir()?.join(format!("download-{}", version.file.sha256));
    let path = match path {
        Some(path) => path,
        None => {
            std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
            let path = temp.join(version.file.file_name());
            std::fs::write(&path, &data).map_err(|e| e.to_string())?;
            path
        }
    };
    let imported = super::archive::import(&path);
    let _ = std::fs::remove_dir_all(&temp);
    let mut imported = imported?;
    // Installed under its id, the same on every computer, whatever the zip's name.
    imported.id = entry.id.clone();
    imported.source = Some(Source {
        repository: super::upload::published(url),
        id: entry.id.clone(),
        version: version.version.clone(),
        fingerprint: String::new(),
        verified: version.verified,
    });
    Ok(imported)
}

/// Where an installed template comes from: its `source.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// The address of the index it was installed from; for a local server of a repository,
    /// the address that is published at (see `upload::published`).
    pub repository: String,
    /// Its id there.
    pub id: String,
    pub version: String,
    /// `TemplateFiles::fingerprint` of its files as installed: they changed since if it
    /// differs.
    pub fingerprint: String,
    /// The repository said the version installed was verified (printed and checked on the
    /// controller) when it was installed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verified: bool,
}

impl Source {
    /// The `source.json` of the template in `folder`, if it has one that reads.
    pub fn read(folder: &Path) -> Option<Self> {
        let data = std::fs::read(folder.join(SOURCE_FILE)).ok()?;
        serde_json::from_slice(&data).ok()
    }

    /// Writes it into `folder`.
    pub fn write(&self, folder: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())? + "\n";
        let path = folder.join(SOURCE_FILE);
        std::fs::write(&path, json)
            .map_err(|e| crate::i18n::tr!("CANNOT_WRITE_FILE", path = path.display(), e = e))
    }
}

/// The template repositories the user lists, kept in `template-repositories.json` in the
/// app's data folder.
#[derive(Debug, Default)]
pub struct Repositories {
    /// Where they are saved; `None`: not saved.
    file: Option<PathBuf>,
    saved: SavedRepositories,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SavedRepositories {
    /// Addresses of indexes; `None`: never changed, the official one only.
    repositories: Option<Vec<String>>,
}

impl Repositories {
    /// The user's, from the data folder (the official one only if it can't be read).
    pub fn read() -> Self {
        Self::read_from(crate::data_dir().map(|d| d.join("template-repositories.json")))
    }

    pub(crate) fn read_from(file: Option<PathBuf>) -> Self {
        let saved = file.as_deref().and_then(Self::load).unwrap_or_default();
        Self { file, saved }
    }

    /// What `file` holds, if it can be read.
    fn load(file: &Path) -> Option<SavedRepositories> {
        let data = std::fs::read(file).ok()?;
        serde_json::from_slice(&data).ok()
    }

    /// Reads them again from their file, which something else may have written since;
    /// kept as they are if it can't be read, so that saving them loses nothing.
    pub fn reload(&mut self) {
        if let Some(saved) = self.file.as_deref().and_then(Self::load) {
            self.saved = saved;
        }
    }

    /// The addresses, in the order added: the official one until removed.
    pub fn list(&self) -> Vec<String> {
        match &self.saved.repositories {
            Some(list) => list.clone(),
            None => vec![OFFICIAL.to_owned()],
        }
    }

    pub fn add(&mut self, url: &str) {
        let mut list = self.list();
        if !list.iter().any(|r| r == url) {
            list.push(url.to_owned());
        }
        self.saved.repositories = Some(list);
    }

    pub fn remove(&mut self, url: &str) {
        let mut list = self.list();
        list.retain(|r| r != url);
        self.saved.repositories = Some(list);
    }

    /// Writes them to their file; an error is logged.
    pub fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let result = (file.parent().map_or(Ok(()), std::fs::create_dir_all)).and_then(|()| {
            let json = serde_json::to_vec_pretty(&self.saved).unwrap_or_default();
            std::fs::write(file, json)
        });
        if let Err(e) = result {
            log::warn!("cannot save {}: {e}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::effects::repository::{listed, serve};

    const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn version(v: &str, file: &str) -> serde_json::Value {
        serde_json::json!({
            "version": v, "released": "2026-11-30", "changes": "First",
            "thumbnail": {"url": "thumbnails/t.jpg", "sha256": SHA, "size": 10},
            "file": {"url": file, "sha256": SHA, "size": 10}
        })
    }

    #[test]
    fn a_push_is_a_step_up_only_over_earlier_versions() {
        let index = serde_json::json!({ "format": 1, "name": "T", "templates": [
            { "id": "pad", "name": "Pad", "versions": [version("1.9", "a.zip"), version("1.10", "b.zip")] }
        ] });
        let index = parse(&index.to_string(), "https://example.com/templates.json").unwrap();
        let over = |id: &str, version| not_older(&index, id, version);
        assert_eq!(over("pad", Some("1.11")), None);
        assert_eq!(over("pad", Some("1.10")), Some("1.10".into()));
        assert_eq!(over("pad", Some("1.9")), Some("1.10".into()));
        assert_eq!(over("pad", None), Some("1.10".into()));
        assert_eq!(over("other", Some("1.0")), None);
    }

    #[test]
    fn a_version_is_verified_only_when_the_index_says_so() {
        let mut checked = version("1.1", "files/a.zip");
        checked["verified"] = true.into();
        let json = serde_json::json!({
            "format": 1, "name": "Test",
            "templates": [{"id": "a", "name": "A", "latest": "1.1",
                "versions": [version("1.0", "files/a.zip"), checked]}]
        });
        let index = parse(&json.to_string(), "http://127.0.0.1/templates.json").unwrap();
        let verified: Vec<(&str, bool)> = (index.templates[0].offered().iter())
            .map(|v| (v.version.as_str(), v.verified))
            .collect();
        assert_eq!(verified, [("1.1", true), ("1.0", false)]);
        // source.json says so only when it was.
        let mut source = Source {
            repository: "https://example.com/templates.json".into(),
            id: "a".into(),
            version: "1.0".into(),
            fingerprint: String::new(),
            verified: false,
        };
        assert!(!serde_json::to_string(&source).unwrap().contains("verified"));
        source.verified = true;
        let json = serde_json::to_string(&source).unwrap();
        assert!(serde_json::from_str::<Source>(&json).unwrap().verified);
    }

    #[test]
    fn relative_addresses_are_read_from_the_index_s() {
        let base = "http://127.0.0.1:8766/sub/templates.json";
        assert_eq!(
            resolve(base, "files/a.zip"),
            "http://127.0.0.1:8766/sub/files/a.zip"
        );
        assert_eq!(
            resolve(base, "/files/a.zip"),
            "http://127.0.0.1:8766/files/a.zip"
        );
        assert_eq!(resolve(base, "https://x.org/a.zip"), "https://x.org/a.zip");
    }

    #[test]
    fn only_a_local_index_lists_local_files() {
        let local = "http://127.0.0.1:8766/templates.json";
        let remote = "https://example.com/templates.json";
        let file = "http://localhost:8766/t16.zip";
        assert!(check_local_file(local, file, false).is_ok());
        assert!(check_local_file(remote, file, false).is_err());
        assert!(check_local_file(remote, file, true).is_ok());
        assert!(check_local_file(remote, "https://example.com/t16.zip", false).is_ok());
        assert!(check_local_file(local, "https://example.com/t16.zip", false).is_ok());
    }

    #[test]
    fn what_can_t_be_read_is_left_out_the_rest_kept() {
        let mut bad_thumb = version("1.1", "files/a.zip");
        bad_thumb["thumbnail"]["sha256"] = "nope".into();
        let mut newer_app = version("1.2", "files/a.zip");
        newer_app["engines"] = serde_json::json!({"app": ">=999.0.0"});
        let json = serde_json::json!({
            "format": 1, "name": "Test", "extra": true,
            "templates": [
                {"id": "a", "name": "A", "vendor": "V", "latest": "1.2",
                 "versions": [version("1.0", "files/a.zip"), bad_thumb, newer_app,
                              version("1.3", "files/a.zip"), version("x", "files/a.zip")]},
                {"id": "Bad Id", "name": "B", "versions": [version("1.0", "b.zip")]},
                {"id": "c", "name": "C", "versions": [version("1.0", "c.exe")]},
                {"id": "a", "name": "A again", "versions": [version("1.0", "a.zip")]},
                "not a template"
            ]
        });
        let index = parse(&json.to_string(), "http://127.0.0.1/templates.json").unwrap();
        assert_eq!(index.templates.len(), 1);
        let a = &index.templates[0];
        assert_eq!(a.full_name(), "V - A");
        // "x" is no version; 1.2 needs a later app; 1.3 is later than latest.
        let offered: Vec<&str> = a.offered().iter().map(|v| v.version.as_str()).collect();
        assert_eq!(offered, ["1.1", "1.0"]);
        assert_eq!(a.versions[0].file.url, "http://127.0.0.1/files/a.zip");
        assert!(a.versions[0].thumbnail.is_some());
        assert!(a.versions[1].thumbnail.is_none());
        let other = serde_json::json!({"format": 2, "name": "Test", "templates": []});
        assert!(parse(&other.to_string(), "https://x.org/t.json").is_err());
        // An index without a name is refused; a template whose latest is no version is
        // left out.
        let unnamed = serde_json::json!({"format": 1, "name": " ", "templates": []});
        assert!(parse(&unnamed.to_string(), "https://x.org/t.json").is_err());
        let bad_latest = serde_json::json!({"format": 1, "name": "Test", "templates": [
            {"id": "d", "name": "D", "latest": "x", "versions": [version("1.0", "d.zip")]}
        ]});
        let index = parse(&bad_latest.to_string(), "https://x.org/t.json").unwrap();
        assert!(index.templates.is_empty());
    }

    #[test]
    fn repositories_are_saved_the_official_one_until_removed() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-repos-{}", std::process::id()));
        let file = dir.join("template-repositories.json");
        let mut repos = Repositories::read_from(Some(file.clone()));
        assert_eq!(repos.list(), [OFFICIAL]);
        repos.add("http://127.0.0.1:8766/templates.json");
        repos.add("http://127.0.0.1:8766/templates.json");
        repos.remove(OFFICIAL);
        repos.save();
        let mut read = Repositories::read_from(Some(file.clone()));
        assert_eq!(read.list(), ["http://127.0.0.1:8766/templates.json"]);
        // A file that can't be read any more changes nothing.
        std::fs::write(&file, "{").unwrap();
        read.reload();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read.list(), ["http://127.0.0.1:8766/templates.json"]);
    }

    #[test]
    fn a_template_is_downloaded_checked_and_installed_with_its_source() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip = dir.join("t16.zip");
        crate::template::archive::export(&crate::template::tests::t16(), &zip).unwrap();
        let zip = std::fs::read(&zip).unwrap();
        let mut thumb = Vec::new();
        image::RgbaImage::new(4, 3)
            .write_to(
                &mut std::io::Cursor::new(&mut thumb),
                image::ImageFormat::Png,
            )
            .unwrap();
        let (zip_d, thumb_d) = (listed(String::new(), &zip), listed(String::new(), &thumb));
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": "T16", "vendor": "Cosmox", "model": "T16", "latest": "1.0",
                "versions": [{"version": "1.0",
                    "thumbnail": {"url": "thumbnails/t16.png", "sha256": thumb_d.sha256, "size": thumb_d.size},
                    "file": {"url": "files/cosmox-t16-1.0.zip", "sha256": zip_d.sha256, "size": zip_d.size}}]}]
        });
        let base = serve(vec![
            ("templates.json", index.to_string().into_bytes()),
            ("files/cosmox-t16-1.0.zip", zip.clone()),
            ("thumbnails/t16.png", thumb),
        ]);
        let url = format!("{base}templates.json");
        let index = fetch(&url).unwrap();
        let entry = &index.templates[0];
        assert_eq!(entry.model.as_deref(), Some("T16"));
        let v = entry.offered()[0];
        let picture = thumbnail(v.thumbnail.as_ref().unwrap()).unwrap();
        assert_eq!(picture.dimensions(), (4, 3));
        let imported = download(&url, entry, v).unwrap();
        assert_eq!(imported.id, "cosmox-t16");
        let folder = crate::template::archive::install(&imported, &dir, None, &[]).unwrap();
        let source = Source::read(&folder).unwrap();
        // Another file than the one listed is refused.
        let mut wrong = v.clone();
        wrong.file.sha256 = SHA.into();
        let refused = download(&url, entry, &wrong);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(folder.file_name().unwrap(), "cosmox-t16");
        assert_eq!(
            (source.repository.as_str(), source.id.as_str()),
            (url.as_str(), "cosmox-t16")
        );
        assert_eq!(source.version, "1.0");
        assert_eq!(source.fingerprint, imported.files.fingerprint());
        assert!(refused.is_err());
    }
}
