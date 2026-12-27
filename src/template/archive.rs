//! Templates as zip files, to share them: an export holds every file the template needs
//! (`template.json`, its drawings and the template editor's reference) in a folder named
//! like the template's; an import is checked before the template is installed.

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::i18n::tr;
use crate::template::{self, TemplateEntry, TemplateFiles};

/// The extension of template archives.
pub const EXTENSION: &str = "zip";
/// The most an archive may hold once unpacked, and the most files: a template is far
/// smaller, so anything bigger is refused before it fills the disk.
const MAX_SIZE: u64 = 256 * 1024 * 1024;
const MAX_FILES: usize = 1000;

/// The files of `entry` an export holds: those a project keeps, and the template
/// editor's reference when there is one, without where a photo was taken.
pub fn files(entry: &TemplateEntry) -> Result<TemplateFiles, String> {
    read_files(entry, true)
}

/// The files of [files], the reference as it is on disk unless `clean`: without where its
/// photo was taken.
fn read_files(entry: &TemplateEntry, clean: bool) -> Result<TemplateFiles, String> {
    let mut files = TemplateFiles::read(entry)?;
    if let Some(reference) = &entry.config.reference
        && let Some(rel) = template::normal_path(&reference.file)
        && entry.folder.join(&rel).is_file()
        && !files.0.iter().any(|(n, _)| *n == reference.file)
    {
        let path = entry.folder.join(rel);
        let mut data = std::fs::read(&path)
            .map_err(|e| tr!("CANNOT_READ_FILE", path = path.display(), e = e))?;
        // Saved by an older app, or put there by hand: never shared with where it was taken.
        if clean {
            template::location::remove(&mut data);
        }
        files.0.push((reference.file.clone(), Arc::new(data)));
        files.0.sort_by(|a, b| a.0.cmp(&b.0));
    }
    Ok(files)
}

/// Writes `entry` into the zip file `path`, its files in a folder named as the
/// template's.
pub fn export(entry: &TemplateEntry, path: &Path) -> Result<(), String> {
    let bytes = export_bytes(entry)?;
    std::fs::write(path, bytes).map_err(|e| tr!("CANNOT_WRITE_FILE", path = path.display(), e = e))
}

/// The zip file [export] writes, in memory.
pub fn export_bytes(entry: &TemplateEntry) -> Result<Vec<u8>, String> {
    let files = files(entry)?;
    let cannot = |e: &dyn std::fmt::Display| e.to_string();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in &files.0 {
        zip.start_file(format!("{}/{name}", entry.id), deflated)
            .map_err(|e| cannot(&e))?;
        zip.write_all(data).map_err(|e| cannot(&e))?;
    }
    Ok(zip.finish().map_err(|e| cannot(&e))?.into_inner())
}

/// A template read from an archive and found valid, to install.
pub struct Imported {
    /// The folder name it had, to install it under.
    pub id: String,
    /// Its name, vendor and version, from its `template.json`.
    pub name: String,
    pub vendor: Option<String>,
    pub version: Option<String>,
    /// Its geometry, to compare it with an installed template.
    pub template: template::Template,
    /// The files it uses; anything else the archive held is left out.
    pub files: TemplateFiles,
    /// The repository it was downloaded from, written into its folder once installed
    /// (`source.json`); `None` for a zip the user imported.
    pub source: Option<template::repository::Source>,
    /// Installed read-only, into the installed templates folder (editing it makes a
    /// copy), rather than as one of the user's.
    pub read_only: bool,
    /// Downloaded from a repository. An editable copy loses its `source`, but keeps this:
    /// installed, its folder gets `imported.json`, to tell later whether it was edited
    /// (see [unchanged_since_import]).
    pub downloaded: bool,
    /// For an editable copy of a template from a repository: that repository's index
    /// address and the template's id there, written to `imported.json` so that the copy
    /// can be pushed back. Kept by [Imported::rename].
    pub copied_from: Option<(String, String)>,
}

impl Imported {
    /// Names it `name` in its `template.json` (written when it has none), and installs
    /// it under its vendor and that name.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let config_file = |(n, _): &&(String, Arc<Vec<u8>>)| n == template::CONFIG_FILE;
        // Only its name changes: what this version of the app doesn't read is kept.
        let mut config: serde_json::Value = match self.files.0.iter().find(config_file) {
            Some((_, data)) => serde_json::from_slice(data).map_err(|e| e.to_string())?,
            None => serde_json::Value::Object(serde_json::Map::new()),
        };
        if let Some(object) = config.as_object_mut() {
            object.insert("name".to_owned(), name.into());
        }
        let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? + "\n";
        self.files.0.retain(|(n, _)| n != template::CONFIG_FILE);
        self.files.0.push((
            template::CONFIG_FILE.to_owned(),
            Arc::new(json.into_bytes()),
        ));
        self.files.0.sort_by(|a, b| a.0.cmp(&b.0));
        self.name = name.to_owned();
        self.id = self.full_name();
        // Renamed, it is no longer the repository's template (`copied_from` stays).
        self.source = None;
        Ok(())
    }

    /// Its vendor and name ("Cosmox - T16"), or its name alone.
    pub fn full_name(&self) -> String {
        match &self.vendor {
            Some(v) => format!("{v} - {}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Reads the template in the zip file `path` and checks it as the template list does:
/// one that has errors (or that isn't a template) is refused, with what is wrong.
pub fn import(path: &Path) -> Result<Imported, String> {
    let not_template = || tr!("TEMPLATE_ARCHIVE_INVALID", path = path.display());
    let bytes =
        std::fs::read(path).map_err(|e| tr!("CANNOT_READ_FILE", path = path.display(), e = e))?;
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| not_template())?;
    if zip.len() > MAX_FILES {
        return Err(not_template());
    }
    let mut files: Vec<(Vec<String>, Arc<Vec<u8>>)> = Vec::new();
    let mut left = MAX_SIZE;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|_| not_template())?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().map_err(|_| not_template())?.replace('\\', "/");
        let parts: Vec<String> = name
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .map(str::to_owned)
            .collect();
        // What macOS adds when it zips a folder.
        if parts.iter().any(|p| p == "__MACOSX" || p == ".DS_Store") {
            continue;
        }
        if template::normal_path(&parts.join("/")).is_none() {
            return Err(not_template());
        }
        let mut data = Vec::new();
        (&mut file)
            .take(left + 1)
            .read_to_end(&mut data)
            .map_err(|_| not_template())?;
        if data.len() as u64 > left {
            return Err(not_template());
        }
        left -= data.len() as u64;
        files.push((parts, Arc::new(data)));
    }
    // Its files at the top of the archive, or in a folder of their own, as exported: the
    // one folder holding a template.json, whatever else the archive holds beside it.
    let config_at = |depth: usize| {
        files
            .iter()
            .filter(move |(p, _)| p.len() == depth && p[depth - 1] == template::CONFIG_FILE)
    };
    let top = if config_at(1).next().is_some() {
        None
    } else {
        let mut folders = config_at(2).map(|(p, _)| p[0].clone());
        match (folders.next(), folders.next()) {
            (Some(folder), None) => Some(folder),
            _ => None,
        }
    };
    let files = TemplateFiles(match &top {
        Some(top) => files
            .into_iter()
            .filter(|(p, _)| p.len() > 1 && p[0] == *top)
            .map(|(p, data)| (p[1..].join("/"), data))
            .collect(),
        None => files
            .into_iter()
            .map(|(p, data)| (p.join("/"), data))
            .collect(),
    });
    let id = top.unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    // Read and checked from a folder of its own, as installed templates are.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let staging = crate::files::scratch::dir()?
        .join(format!("import-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    let folder = staging.join("template");
    let checked = (|| {
        files.write_into(&folder)?;
        let entry = template::read_entry(&folder).ok_or_else(not_template)?;
        let errors: Vec<String> = crate::template::check::check_entry(&entry)
            .into_iter()
            .filter(|p| p.severity == crate::template::check::Severity::Error)
            .map(|p| p.text)
            .collect();
        if !errors.is_empty() {
            return Err(tr!(
                "TEMPLATE_ARCHIVE_NOT_VALID",
                path = path.display(),
                problems = errors.join("\n")
            ));
        }
        Ok(Imported {
            id,
            name: entry.name.clone(),
            vendor: entry.vendor.clone(),
            version: entry.version.clone(),
            template: template::load(&entry)?,
            files: self::files(&entry)?,
            source: None,
            read_only: false,
            downloaded: false,
            copied_from: None,
        })
    })()
    // Its errors name the archive, not the folder it was read from.
    .map_err(|e| e.replace(&folder.display().to_string(), &path.display().to_string()));
    let _ = std::fs::remove_dir_all(&staging);
    checked
}

/// Installs `imported` into `dir`, the user's templates folder, and returns its folder.
/// With `replace`, one of the user's templates, in place of it (its folder is
/// overwritten). Without, in a new folder named as the imported one was, unless that name is one of
/// `taken` (the installed templates'): " (2)" and so on is added then.
pub fn install(
    imported: &Imported,
    dir: &Path,
    replace: Option<&TemplateEntry>,
    taken: &[String],
) -> Result<std::path::PathBuf, String> {
    let folder = match replace {
        Some(e) => e.folder.clone(),
        None => dir.join(template::unique_folder_name(&imported.id, taken, dir)),
    };
    // Written beside it first, in a hidden folder (not listed as a template), and the
    // installed one moved aside until the new one is in its place: a failure leaves the
    // installed template as it was.
    let base = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let hidden = |what: &str| {
        dir.join(template::unique_folder_name(
            &format!(".{base} ({what})"),
            &[],
            dir,
        ))
    };
    let staging = hidden("import");
    let cannot = |e: std::io::Error| tr!("CANNOT_WRITE_FILE", path = folder.display(), e = e);
    let written = imported.files.write_into(&staging).and_then(|()| {
        let aside = folder.exists().then(|| hidden("replaced"));
        if let Some(aside) = &aside {
            std::fs::rename(&folder, aside).map_err(cannot)?;
        }
        if let Err(e) = std::fs::rename(&staging, &folder) {
            if let Some(aside) = &aside {
                let _ = std::fs::rename(aside, &folder);
            }
            return Err(cannot(e));
        }
        if let Some(aside) = aside {
            let _ = std::fs::remove_dir_all(aside);
        }
        Ok(())
    });
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    // Where it comes from, with its files as installed; a template replaced loses what
    // it said.
    match &imported.source {
        Some(source) => {
            let fingerprint = imported.files.fingerprint();
            template::repository::Source {
                fingerprint,
                ..source.clone()
            }
            .write(&folder)?;
        }
        None => {
            let _ = std::fs::remove_file(folder.join(template::repository::SOURCE_FILE));
        }
    }
    // An editable copy from a repository: its files as installed, to know later whether
    // they were edited. Not for one picked by hand, nor one installed with its source.
    if imported.downloaded && imported.source.is_none() {
        // Kept beside a version of the same template the user already has: a template of
        // its own, as only one of the user's is the version in the works, pushed there.
        let (repository, id) = (imported.copied_from.clone())
            .filter(|(repository, id)| !has_version_of(dir, &folder, repository, id))
            .unzip();
        ImportedMarker {
            fingerprint: Some(imported.files.fingerprint()),
            repository,
            id,
        }
        .write(&folder)?;
    } else {
        let _ = std::fs::remove_file(folder.join(IMPORTED_FILE));
    }
    Ok(folder)
}

/// The file in the folder of an editable copy downloaded from a repository that holds the
/// fingerprint of its files as installed. Not one of the template's files: neither
/// exported nor kept in projects.
pub const IMPORTED_FILE: &str = "imported.json";

/// The content of `imported.json`: the fingerprint of the files of an editable copy as
/// installed and, for a copy of a template from a repository, that repository's index
/// address and the template's id there (where a push goes by default). A marker from an
/// older version holds the fingerprint only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedMarker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl ImportedMarker {
    /// The `imported.json` of the template in `folder`, if it has one that reads.
    pub fn read(folder: &Path) -> Option<Self> {
        let data = std::fs::read(folder.join(IMPORTED_FILE)).ok()?;
        serde_json::from_slice(&data).ok()
    }

    /// Writes it into `folder`.
    pub fn write(&self, folder: &Path) -> Result<(), String> {
        let path = folder.join(IMPORTED_FILE);
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json)
            .map_err(|e| tr!("CANNOT_WRITE_FILE", path = path.display(), e = e))
    }

    /// The repository and id when both are set.
    pub fn source(&self) -> Option<(&str, &str)> {
        Some((self.repository.as_deref()?, self.id.as_deref()?))
    }
}

/// Which template of which repository `entry` is a version of: the repository's index
/// address and the template's id there, from its `imported.json` (one of the user's) or
/// its `source.json` (installed read-only). The versions of a template share it. `None`
/// for one never pushed nor installed from a repository, and for a provided one.
pub fn repository_id(entry: &TemplateEntry) -> Option<(String, String)> {
    let (repository, id) = match entry.origin {
        template::Origin::User => {
            let marker = ImportedMarker::read(&entry.folder)?;
            let (repository, id) = marker.source()?;
            (repository.to_owned(), id.to_owned())
        }
        template::Origin::Installed => {
            let source = template::repository::Source::read(&entry.folder)?;
            (source.repository, source.id)
        }
        _ => return None,
    };
    template::upload::is_valid_id(&id).then_some((repository, id))
}

/// Whether a template of the folder `dir` (the user's), other than the one in `but`, is a
/// version of the template `id` of `repository`.
fn has_version_of(dir: &Path, but: &Path, repository: &str, id: &str) -> bool {
    (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p != but)
        .filter_map(|p| ImportedMarker::read(&p))
        .any(|m| m.source() == Some((repository, id)))
}

/// Whether `entry` is an editable copy downloaded from a repository whose files are still
/// those it was installed with (`imported.json`). False for one edited since, and for
/// one without the file (the user's own, or installed before it was written).
pub fn unchanged_since_import(entry: &TemplateEntry) -> bool {
    let installed = ImportedMarker::read(&entry.folder).and_then(|m| m.fingerprint);
    // As they are too: an older app installed the reference with where it was taken.
    installed.is_some_and(|f| {
        [true, false]
            .into_iter()
            .any(|clean| read_files(entry, clean).is_ok_and(|now| now.fingerprint() == f))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = "http://127.0.0.1:8766/templates.json";

    /// The provided template, as an editable copy downloaded from `INDEX`.
    fn downloaded_copy() -> Imported {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = temp(&format!("marker-src-{n}"));
        let path = dir.join("t16.zip");
        export(&provided(), &path).unwrap();
        let mut imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        imported.downloaded = true;
        imported.copied_from = Some((INDEX.to_owned(), "acme-pad".to_owned()));
        imported
    }

    /// A folder of its own for each test.
    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn provided() -> TemplateEntry {
        template::tests::t16()
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn an_exported_template_imports_the_same() {
        let dir = temp("template-export");
        let entry = provided();
        let path = dir.join("t16.zip");
        export(&entry, &path).unwrap();
        let imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(imported.id, entry.id);
        assert_eq!(imported.full_name(), entry.full_name());
        assert_eq!(
            imported.files.fingerprint(),
            TemplateFiles::read(&entry).unwrap().fingerprint()
        );
    }

    #[test]
    fn fields_the_app_doesnt_know_are_exported_and_imported() {
        use template::tests::{t16_with_unknown_fields, unknown_fields, written_fields};
        let dir = temp("template-export-unknown");
        let entry = t16_with_unknown_fields(&dir.join("t16"));
        let path = dir.join("t16.zip");
        export(&entry, &path).unwrap();
        // Installed as it is, and as an editable copy (renamed).
        let user = dir.join("user");
        let imported = import(&path).unwrap();
        let as_is = install(&imported, &user, None, &[]).unwrap();
        let mut copy = import(&path).unwrap();
        copy.rename("T16 - imported").unwrap();
        let renamed = install(&copy, &user, None, &[]).unwrap();
        let (as_is, renamed) = (written_fields(&as_is), written_fields(&renamed));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(renamed["name"], "T16 - imported");
        for (key, value) in unknown_fields() {
            assert_eq!(as_is.get(&key), Some(&value), "{key}");
            assert_eq!(renamed.get(&key), Some(&value), "{key}");
        }
    }

    #[test]
    fn the_reference_is_exported_with_the_template() {
        let dir = temp("template-export-reference");
        let entry = provided();
        let folder = dir.join("with reference");
        TemplateFiles::read(&entry)
            .unwrap()
            .write_into(&folder)
            .unwrap();
        let mut config = entry.config.clone();
        config.reference = Some(template::ReferenceConfig {
            file: "reference.png".into(),
            center: [0.0, 0.0],
            size: [10.0, 10.0],
            rotation: 0.0,
            perspective: None,
            flip_x: false,
            flip_y: false,
            opacity: 1.0,
            visible: true,
        });
        template::write_config(&folder, &config).unwrap();
        // A photo that says where it was taken, whatever its name.
        let photo = template::location::located_jpeg();
        std::fs::write(folder.join("reference.png"), &photo).unwrap();
        std::fs::write(folder.join("notes.txt"), b"not part of it").unwrap();
        let entry = template::read_entry(&folder).unwrap();
        let path = dir.join("t16.zip");
        export(&entry, &path).unwrap();
        let imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<&str> = imported.files.0.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["reference.png", "template.json", "template.svg"]);
        let mut shared = imported.files.0[0].1.to_vec();
        assert!(shared != photo && !template::location::remove(&mut shared));
        assert_eq!(imported.id, "with reference");
    }

    #[test]
    fn files_at_the_top_of_the_archive_are_read_too() {
        let dir = temp("template-import-top");
        let entry = provided();
        let files = TemplateFiles::read(&entry).unwrap();
        let path = dir.join("My stick.zip");
        let list: Vec<(&str, &[u8])> = files
            .0
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice()))
            .collect();
        zip_of(&path, &list);
        let imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(imported.id, "My stick");
        assert_eq!(imported.files.fingerprint(), files.fingerprint());
    }

    #[test]
    fn the_folder_holding_template_json_is_read_whatever_is_beside_it() {
        let dir = temp("template-import-stray");
        let entry = provided();
        let files = TemplateFiles::read(&entry).unwrap();
        let in_folder: Vec<(String, &[u8])> = (files.0.iter())
            .map(|(n, d)| (format!("t16/{n}"), d.as_slice()))
            .chain([("README.txt".to_owned(), &b"read me"[..])])
            .collect();
        let stray = dir.join("stray.zip");
        let list: Vec<(&str, &[u8])> = in_folder.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        zip_of(&stray, &list);
        let dotted: Vec<(String, &[u8])> = (files.0.iter())
            .map(|(n, d)| (format!("./{n}"), d.as_slice()))
            .collect();
        let dot = dir.join("dot.zip");
        let list: Vec<(&str, &[u8])> = dotted.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        zip_of(&dot, &list);
        let (stray, dot) = (import(&stray), import(&dot));
        let _ = std::fs::remove_dir_all(&dir);
        let stray = stray.unwrap();
        assert_eq!(stray.id, "t16");
        assert_eq!(stray.files.fingerprint(), files.fingerprint());
        let dot = dot.unwrap();
        assert_eq!(dot.id, "dot");
        assert_eq!(dot.files.fingerprint(), files.fingerprint());
    }

    #[test]
    fn renaming_keeps_what_the_app_does_not_read() {
        let dir = temp("template-import-rename");
        let entry = provided();
        let path = dir.join("t16.zip");
        export(&entry, &path).unwrap();
        let mut imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let config = |i: &Imported| -> serde_json::Value {
            let (_, data) = (i.files.0.iter())
                .find(|(n, _)| n == template::CONFIG_FILE)
                .unwrap();
            serde_json::from_slice(data).unwrap()
        };
        let mut json = config(&imported);
        json["future"] = serde_json::json!({"kept": true});
        let data = serde_json::to_vec(&json).unwrap();
        for (n, d) in &mut imported.files.0 {
            if n == template::CONFIG_FILE {
                *d = Arc::new(data.clone());
            }
        }
        imported.rename("Copy of T16").unwrap();
        let renamed = config(&imported);
        assert_eq!(renamed["name"], "Copy of T16");
        assert_eq!(renamed["future"]["kept"], true);
        assert_eq!(renamed["elements"], json["elements"]);
    }

    #[test]
    fn what_is_not_a_valid_template_is_refused() {
        let dir = temp("template-import-refused");
        let not_zip = dir.join("not.zip");
        std::fs::write(&not_zip, b"not a zip").unwrap();
        let empty = dir.join("empty.zip");
        zip_of(&empty, &[("readme.txt", b"hello")]);
        let escaping = dir.join("escaping.zip");
        zip_of(&escaping, &[("../template.json", b"{}")]);
        // No version and no outline.
        let invalid = dir.join("invalid.zip");
        zip_of(
            &invalid,
            &[
                ("t/template.json", br#"{"name": "T", "elements": [{"kind": "holes", "id": "h"}]}"#),
                (
                    "t/template.svg",
                    br#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><g id="h"><circle cx="5" cy="5" r="2"/></g></svg>"#,
                ),
            ],
        );
        let results = [&not_zip, &empty, &escaping, &invalid].map(|p| import(p));
        let _ = std::fs::remove_dir_all(&dir);
        for r in &results {
            assert!(r.is_err());
        }
        let Err(e) = &results[3] else { unreachable!() };
        assert!(
            e.contains(&tr!("TEMPLATE_VERSION_REQUIRED").to_string()),
            "{e}"
        );
        assert!(!e.contains("artwork-creator-import"), "{e}");
    }

    #[test]
    fn a_dxf_file_outside_the_template_is_never_opened() {
        let dir = temp("template-import-dxf-outside");
        // A real drawing beside the archive, which a template must not reach: on
        // Windows, a network share named so would be connected to.
        let outside = dir.join("outside.dxf");
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/drawings/C16.dxf"
            ),
            &outside,
        )
        .unwrap();
        let names = [
            outside.display().to_string(),
            "../../outside.dxf".to_owned(),
        ];
        let mut results = Vec::new();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100"><g id="o"><rect x="10" y="10" width="80" height="80"/></g></svg>"#;
        for (i, name) in names.iter().enumerate() {
            let element = serde_json::json!({
                "name": "T", "version": "1.0",
                "elements": [{"kind": "outline", "id": "o"}, {"kind": "holes", "dxf": name}]
            });
            let top = serde_json::json!({"name": "T", "version": "1.0", "dxf": name});
            for (j, config) in [element, top].iter().enumerate() {
                let zip = dir.join(format!("t{i}{j}.zip"));
                let config = config.to_string();
                zip_of(
                    &zip,
                    &[
                        ("t/template.json", config.as_bytes()),
                        ("t/template.svg", svg),
                    ],
                );
                results.push((name.clone(), import(&zip)));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        for (name, r) in &results {
            let Err(e) = r else {
                panic!("{name} was imported")
            };
            assert!(e.contains(name.as_str()), "{e}");
        }
    }

    #[test]
    fn what_macos_adds_and_folders_are_skipped_and_too_many_files_refused() {
        let dir = temp("template-import-skipped");
        let entry = provided();
        let files = TemplateFiles::read(&entry).unwrap();
        let path = dir.join("mac.zip");
        {
            let mut zip = ZipWriter::new(std::fs::File::create(&path).unwrap());
            zip.add_directory("t16/", SimpleFileOptions::default())
                .unwrap();
            for (name, data) in &files.0 {
                zip.start_file(format!("t16/{name}"), SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            for junk in ["__MACOSX/t16/._template.svg", "t16/.DS_Store"] {
                zip.start_file(junk, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"junk").unwrap();
            }
            zip.finish().unwrap();
        }
        let many = dir.join("many.zip");
        let names: Vec<String> = (0..=MAX_FILES).map(|i| format!("f{i}")).collect();
        let list: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        zip_of(&many, &list);
        let imported = import(&path);
        let too_many = import(&many);
        // A file where the templates folder should be: nothing is installed.
        let not_dir = dir.join("not a folder");
        std::fs::write(&not_dir, b"").unwrap();
        let failed = imported
            .as_ref()
            .is_ok_and(|i| install(i, &not_dir, None, &[]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        let mut imported = imported.unwrap();
        assert_eq!(imported.id, "t16");
        assert_eq!(imported.files.fingerprint(), files.fingerprint());
        assert!(too_many.is_err());
        assert!(failed);
        imported.vendor = None;
        assert_eq!(imported.full_name(), imported.name);
    }

    #[test]
    fn an_import_goes_beside_the_installed_template_or_replaces_a_user_one() {
        let dir = temp("template-install");
        let provided_entry = provided();
        let path = dir.join("t16.zip");
        export(&provided_entry, &path).unwrap();
        let imported = import(&path).unwrap();
        let user = dir.join("user");
        std::fs::create_dir_all(&user).unwrap();
        let taken = vec![provided_entry.id.clone()];
        // Beside the provided one, under another folder name.
        let beside = install(&imported, &user, None, &taken).unwrap();
        // In place of a user template: its folder, what it had dropped.
        std::fs::write(beside.join("old.txt"), b"old").unwrap();
        let mut mine = template::read_entry(&beside).unwrap();
        mine.origin = template::Origin::User;
        let replaced = install(&imported, &user, Some(&mine), &taken).unwrap();
        let listed: Vec<String> = {
            let mut names: Vec<String> = std::fs::read_dir(&user)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        let old_left = replaced.join("old.txt").exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(beside, user.join("cosmox - T16 (2)"));
        assert_eq!(replaced, beside);
        assert!(!old_left);
        assert_eq!(listed, ["cosmox - T16 (2)"]);
    }

    #[test]
    fn an_editable_copy_from_a_repository_records_its_source() {
        let dir = temp("marker-source");
        let imported = downloaded_copy();
        let folder = install(&imported, &dir, None, &[]).unwrap();
        let marker = ImportedMarker::read(&folder);
        let renamed = {
            let mut i = downloaded_copy();
            i.rename("Copy").unwrap();
            i.copied_from
        };
        let _ = std::fs::remove_dir_all(&dir);
        let m = marker.unwrap();
        assert_eq!(m.source(), Some((INDEX, "acme-pad")));
        assert!(m.fingerprint.is_some());
        // Renaming keeps where it was copied from.
        assert_eq!(renamed, Some((INDEX.to_owned(), "acme-pad".to_owned())));
    }

    #[test]
    fn only_one_of_the_user_s_templates_is_the_version_in_the_works() {
        let dir = temp("marker-one");
        let first = install(&downloaded_copy(), &dir, None, &[]).unwrap();
        // Kept beside it: a template of its own, still told unchanged or edited.
        let second = install(&downloaded_copy(), &dir, None, &[]).unwrap();
        let mark = |folder: &Path| ImportedMarker::read(folder).unwrap();
        let (one, two) = (mark(&first), mark(&second));
        // Replaced, it stays that one.
        let mut entry = template::read_entry(&first).unwrap();
        entry.origin = template::Origin::User;
        std::fs::remove_dir_all(&second).unwrap();
        install(&downloaded_copy(), &dir, Some(&entry), &[]).unwrap();
        let again = mark(&first);
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(first, second);
        assert_eq!(one.source(), Some((INDEX, "acme-pad")));
        assert_eq!(two.source(), None);
        assert!(two.fingerprint.is_some());
        assert_eq!(again.source(), Some((INDEX, "acme-pad")));
    }

    #[test]
    fn an_old_marker_with_only_a_fingerprint_still_reads() {
        let dir = temp("marker-old");
        let imported = downloaded_copy();
        let folder = install(&imported, &dir, None, &[]).unwrap();
        let fingerprint = imported.files.fingerprint();
        std::fs::write(
            folder.join(IMPORTED_FILE),
            serde_json::json!({ "fingerprint": fingerprint }).to_string(),
        )
        .unwrap();
        let m = ImportedMarker::read(&folder).unwrap();
        let entry = template::read_entry(&folder).unwrap();
        let unchanged = unchanged_since_import(&entry);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(m.fingerprint.as_deref(), Some(fingerprint.as_str()));
        assert_eq!(m.source(), None);
        assert!(unchanged);
    }

    #[test]
    fn a_copy_installed_by_an_older_app_with_a_located_photo_is_unchanged() {
        let dir = temp("marker-located");
        let folder = install(&downloaded_copy(), &dir, None, &[]).unwrap();
        let mut config = template::read_entry(&folder).unwrap().config;
        config.reference = Some(template::ReferenceConfig {
            file: "reference.jpg".into(),
            center: [0.0, 0.0],
            size: [10.0, 10.0],
            rotation: 0.0,
            perspective: None,
            flip_x: false,
            flip_y: false,
            opacity: 1.0,
            visible: true,
        });
        template::write_config(&folder, &config).unwrap();
        let photo = template::location::located_jpeg();
        std::fs::write(folder.join("reference.jpg"), &photo).unwrap();
        let entry = template::read_entry(&folder).unwrap();
        // As it was fingerprinted then: with where it was taken.
        let mark = |clean| ImportedMarker {
            fingerprint: Some(read_files(&entry, clean).unwrap().fingerprint()),
            ..Default::default()
        };
        assert_ne!(mark(false), mark(true));
        let unchanged = [false, true].map(|clean| {
            mark(clean).write(&folder).unwrap();
            unchanged_since_import(&entry)
        });
        std::fs::write(folder.join("reference.jpg"), b"another").unwrap();
        let edited = !unchanged_since_import(&entry);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(unchanged, [true, true]);
        assert!(edited);
    }

    #[test]
    fn a_zip_picked_by_hand_writes_no_marker() {
        let dir = temp("marker-by-hand");
        let mut imported = downloaded_copy();
        (imported.downloaded, imported.copied_from) = (false, None);
        let folder = install(&imported, &dir, None, &[]).unwrap();
        let exists = folder.join(IMPORTED_FILE).exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!exists);
    }

    #[test]
    fn save_as_in_the_editor_does_not_copy_the_marker() {
        let dir = temp("marker-save-as");
        let imported = downloaded_copy();
        let folder = install(&imported, &dir, None, &[]).unwrap();
        let entry = template::read_entry(&folder).unwrap();
        // The editor's copy (`duplicate`) holds the template's files only.
        let copy = entry.duplicate(&dir, "Another", None, &[]).unwrap();
        let (had, has) = (
            folder.join(IMPORTED_FILE).exists(),
            copy.join(IMPORTED_FILE).exists(),
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(had && !has);
    }
}
