//! Templates as zip files, to share them: an export holds every file the template needs
//! (`template.json`, its drawings and the template editor's reference) in a folder named
//! like the template's; an import is checked before the template is installed.

use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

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
/// editor's reference when there is one.
pub fn files(entry: &TemplateEntry) -> Result<TemplateFiles, String> {
    let mut files = TemplateFiles::read(entry)?;
    if let Some(reference) = &entry.config.reference
        && let Some(rel) = template::normal_path(&reference.file)
        && entry.folder.join(&rel).is_file()
        && !files.0.iter().any(|(n, _)| *n == reference.file)
    {
        let path = entry.folder.join(rel);
        let data = std::fs::read(&path)
            .map_err(|e| tr!("CANNOT_READ_FILE", path = path.display(), e = e))?;
        files.0.push((reference.file.clone(), Arc::new(data)));
        files.0.sort_by(|a, b| a.0.cmp(&b.0));
    }
    Ok(files)
}

/// Writes `entry` into the zip file `path`, its files in a folder named as the
/// template's.
pub fn export(entry: &TemplateEntry, path: &Path) -> Result<(), String> {
    let files = files(entry)?;
    let cannot = |e: &dyn std::fmt::Display| tr!("CANNOT_WRITE_FILE", path = path.display(), e = e);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in &files.0 {
        zip.start_file(format!("{}/{name}", entry.id), deflated)
            .map_err(|e| cannot(&e))?;
        zip.write_all(data).map_err(|e| cannot(&e))?;
    }
    let bytes = zip.finish().map_err(|e| cannot(&e))?.into_inner();
    std::fs::write(path, bytes).map_err(|e| cannot(&e))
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
}

impl Imported {
    /// Names it `name` in its `template.json` (written when it has none), and installs
    /// it under its vendor and that name.
    pub fn rename(&mut self, name: &str) -> Result<(), String> {
        let config_file = |(n, _): &&(String, Arc<Vec<u8>>)| n == template::CONFIG_FILE;
        let mut config: template::TemplateConfig = match self.files.0.iter().find(config_file) {
            Some((_, data)) => serde_json::from_slice(data).map_err(|e| e.to_string())?,
            None => template::TemplateConfig::default(),
        };
        config.name = Some(name.to_owned());
        let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? + "\n";
        self.files.0.retain(|(n, _)| n != template::CONFIG_FILE);
        self.files.0.push((
            template::CONFIG_FILE.to_owned(),
            Arc::new(json.into_bytes()),
        ));
        self.files.0.sort_by(|a, b| a.0.cmp(&b.0));
        self.name = name.to_owned();
        self.id = self.full_name();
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
            .filter(|p| !p.is_empty())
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
    // Its files in a folder of their own, as exported, or at the top of the archive.
    let top = files.first().map(|(p, _)| p[0].clone());
    let in_folder = !files.is_empty()
        && files
            .iter()
            .all(|(p, _)| p.len() > 1 && Some(&p[0]) == top.as_ref());
    let id = match (in_folder, top) {
        (true, Some(top)) => top,
        _ => path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let skip = usize::from(in_folder);
    let files = TemplateFiles(
        files
            .into_iter()
            .map(|(p, data)| (p[skip..].join("/"), data))
            .collect(),
    );
    // Read and checked from a folder of its own, as installed templates are.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let staging = std::env::temp_dir().join(format!(
        "artwork-creator-import-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let folder = staging.join("template");
    let checked = (|| {
        files.write_into(&folder)?;
        let entry = template::read_entry(&folder).ok_or_else(not_template)?;
        let errors: Vec<String> = crate::template::check::check_entry(&entry)
            .into_iter()
            .filter(|p| p.severity == crate::template::check::Severity::Error)
            .map(|p| {
                p.text
                    .replace(&folder.display().to_string(), &path.display().to_string())
            })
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
        })
    })();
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
    // Written beside it first: a failed write leaves the installed template as it was.
    let name = folder
        .file_name()
        .map(|n| format!("{} (import)", n.to_string_lossy()))
        .unwrap_or_default();
    let staging = dir.join(template::unique_folder_name(&name, &[], dir));
    let written = imported.files.write_into(&staging).and_then(|()| {
        if folder.exists() {
            std::fs::remove_dir_all(&folder)
                .map_err(|e| tr!("CANNOT_DELETE_FOLDER", path = folder.display(), e = e))?;
        }
        std::fs::rename(&staging, &folder)
            .map_err(|e| tr!("CANNOT_WRITE_FILE", path = folder.display(), e = e))
    });
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for each test.
    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn provided() -> TemplateEntry {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
        template::scan(&dir)
            .into_iter()
            .find(|t| t.id == "cosmox - T16")
            .expect("provided T16 template")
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
            opacity: 1.0,
            visible: true,
        });
        template::write_config(&folder, &config).unwrap();
        std::fs::write(folder.join("reference.png"), b"png").unwrap();
        std::fs::write(folder.join("notes.txt"), b"not part of it").unwrap();
        let entry = template::read_entry(&folder).unwrap();
        let path = dir.join("t16.zip");
        export(&entry, &path).unwrap();
        let imported = import(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<&str> = imported.files.0.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["reference.png", "template.json", "template.svg"]);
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
}
