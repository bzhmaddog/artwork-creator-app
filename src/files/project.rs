//! Project files: `.artwork` zip archives holding `project.json`, every image and font
//! the project uses and its copy of its template, so a project can be moved, backed up or
//! shared on its own.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::document::{Document, Layer};
use crate::export::ExportSettings;
use crate::i18n::tr;

/// Extension of project archives.
pub const EXTENSION: &str = "artwork";
/// The project description inside an archive.
const JSON_ENTRY: &str = "project.json";
/// Folder of the images inside an archive.
const IMAGE_DIR: &str = "images/";
/// Folder of the text layers' fonts inside an archive.
const FONT_DIR: &str = "fonts/";
/// Folder of the project's copy of its template inside an archive.
const TEMPLATE_DIR: &str = "template/";

/// The project format's number, saved with each project. Raise it with a change that an
/// older app would lose on saving, misread or fail to open (a new field of the document,
/// a new kind of layer): the older app then says so on opening the project. Not needed
/// twice between two releases.
///
/// 1: `format` and `app_version` themselves, and the template's holes turned off.
/// 2: the repository the template comes from, its fingerprint when the project took it,
/// and the version of it refused.
const FORMAT: u64 = 2;

/// A project read from its file.
pub struct Loaded {
    pub doc: Document,
    pub export: ExportSettings,
    /// The version of the app that saved it, when its format is newer than this app's:
    /// what this app doesn't know in it was left out ("?" when it isn't told).
    pub newer: Option<String>,
}

/// The file has the project extension.
pub fn is_archive(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// Loads a project archive, with its export settings. Images come back in each layer's
/// `data`, with `source` set to their name inside the archive.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let bytes =
        std::fs::read(path).map_err(|e| tr!("CANNOT_READ_FILE", path = path.display(), e = e))?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err(tr!("NOT_A_PROJECT_ARCHIVE", path = path.display()));
    }
    let invalid =
        |e: &dyn std::fmt::Display| tr!("INVALID_PROJECT_FILE_AT", path = path.display(), e = e);
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| invalid(&e))?;
    let json = read_entry(&mut zip, JSON_ENTRY).map_err(|e| invalid(&e))?;
    let text = String::from_utf8(json).map_err(|e| invalid(&e))?;
    let newer = newer_app(&text);
    let mut doc = Document::from_json(&text).map_err(|e| match &newer {
        Some(version) => tr!(
            "NEWER_PROJECT_NOT_OPENED",
            path = path.display(),
            version = version,
            e = e
        ),
        None => e,
    })?;
    let export = export_of(&text);
    // The template's files, those named by `template_copy`'s fingerprint: an archive
    // saved before projects kept them has none, and the template installed is used.
    if let Some(copy) = &mut doc.template_copy {
        let names: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .filter(|n| n.starts_with(TEMPLATE_DIR) && !n.ends_with('/'))
            .collect();
        let mut files = Vec::new();
        for name in names {
            let data = read_entry(&mut zip, &name).map_err(|e| invalid(&e))?;
            files.push((name[TEMPLATE_DIR.len()..].to_owned(), Arc::new(data)));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        copy.files = crate::template::TemplateFiles(files);
    }

    // Each image is read once, even when several layers use it.
    let mut images: HashMap<String, Option<Arc<Vec<u8>>>> = HashMap::new();
    doc.for_each_layer_mut(|layer| {
        let name = layer.source.to_string_lossy().replace('\\', "/");
        if !name.starts_with(IMAGE_DIR) && !name.starts_with(FONT_DIR) {
            return;
        }
        layer.data = images
            .entry(name)
            .or_insert_with_key(|name| read_entry(&mut zip, name).ok().map(Arc::new))
            .clone();
    });
    // Pattern tiles.
    doc.for_each_pattern_mut(|p| {
        let name = p.source.to_string_lossy().replace('\\', "/");
        if name.starts_with(IMAGE_DIR) {
            p.data = images
                .entry(name)
                .or_insert_with_key(|name| read_entry(&mut zip, name).ok().map(Arc::new))
                .clone();
        }
    });
    // A text's fallback fonts.
    doc.for_each_layer_mut(|layer| {
        for f in layer.text.iter_mut().flat_map(|t| &mut t.fallbacks) {
            let name = f.source.to_string_lossy().replace('\\', "/");
            if name.starts_with(FONT_DIR) {
                f.data = images
                    .entry(name)
                    .or_insert_with_key(|name| read_entry(&mut zip, name).ok().map(Arc::new))
                    .clone();
            }
        }
    });
    Ok(Loaded { doc, export, newer })
}

/// The version of the app that saved a project's JSON, if its format is newer than this
/// app's ("?" when it isn't told).
fn newer_app(json: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Saved {
        format: u64,
        app_version: Option<serde_json::Value>,
    }
    let saved = serde_json::from_str::<Saved>(json).ok()?;
    (saved.format > FORMAT).then(|| {
        (saved.app_version.as_ref())
            .and_then(|v| semver::Version::parse(v.as_str()?).ok())
            .map_or_else(|| "?".to_owned(), |v| v.to_string())
    })
}

/// The choices of what to export saved in a project's JSON, in the defaults (only the
/// choices count, see `ExportSettings::with_choices_of`): the defaults when there are
/// none (projects saved before they were) or they can't be read. Older projects also
/// saved print settings: those are left out.
fn export_of(json: &str) -> ExportSettings {
    #[derive(serde::Deserialize)]
    struct Saved {
        export: ExportSettings,
    }
    serde_json::from_str::<Saved>(json)
        .map(|s| s.export)
        .unwrap_or_default()
}

/// A project's JSON with its format, the app's version and its choices of what to export
/// added, beside the document's fields. The print settings are the app's, not the
/// project's.
fn with_file_fields(json: &str, export: &ExportSettings) -> Result<String, String> {
    #[derive(serde::Serialize)]
    struct Choices {
        png: bool,
        pdf: bool,
        svg: bool,
    }
    let choices = Choices {
        png: export.png,
        pdf: export.pdf,
        svg: export.svg,
    };
    let mut value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(map) = value.as_object_mut() {
        map.insert("format".into(), FORMAT.into());
        map.insert("app_version".into(), env!("CARGO_PKG_VERSION").into());
        map.insert(
            "export".into(),
            serde_json::to_value(choices).map_err(|e| e.to_string())?,
        );
    }
    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
}

fn read_entry(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<Vec<u8>, String> {
    let mut entry = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut out = Vec::new();
    entry
        .read_to_end(&mut out)
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(out)
}

/// Saves the project as an archive holding everything it shows: its images, pattern
/// tiles and fonts, and its template's files. A project is self-contained: nothing in it
/// is read from elsewhere. So saving fails, writing nothing, while a layer's image or a
/// pattern's tile is missing (from a project saved by an older app that linked to it):
/// the error names those layers. Fonts whose license forbids embedding them, and fonts
/// not found here, are saved by their family only, looked up where the project opens.
/// Writes to a temporary file first, so a failed save leaves an existing project
/// untouched.
pub fn save(doc: &Document, export: &ExportSettings, path: &Path) -> Result<(), String> {
    let contents = contents(doc, export)?;
    if !contents.missing.is_empty() {
        return Err(tr!(
            "PROJECT_NOT_SAVED_MISSING_IMAGES",
            path = path.display(),
            layers = contents.missing.join("\n")
        ));
    }
    contents.write(path)
}

/// [`save`] for the autosave copy (see `files::recovery`): saved even with images
/// missing, which it shows missing as the project did; the user's work comes first.
pub fn save_copy(doc: &Document, export: &ExportSettings, path: &Path) -> Result<(), String> {
    contents(doc, export)?.write(path)
}

/// What a project archive holds.
struct Contents {
    json: String,
    images: Vec<(String, Arc<Vec<u8>>)>,
    template: Vec<(String, Arc<Vec<u8>>)>,
    /// The layers whose image or pattern tile is missing, by name.
    missing: Vec<String>,
}

impl Contents {
    fn write(&self, path: &Path) -> Result<(), String> {
        write_safely(path, |tmp| {
            write_archive(tmp, &self.json, &self.images, &self.template)
        })
    }
}

fn contents(doc: &Document, export: &ExportSettings) -> Result<Contents, String> {
    let mut doc = doc.clone();
    let mut images: Vec<(String, Arc<Vec<u8>>)> = Vec::new();
    let mut missing = Vec::new();
    let add = |images: &mut Vec<(String, Arc<Vec<u8>>)>, data: &Arc<Vec<u8>>, name: String| {
        if !images.iter().any(|(n, _)| *n == name) {
            images.push((name.clone(), data.clone()));
        }
        PathBuf::from(name)
    };
    let pattern = |images: &mut Vec<_>, p: &mut crate::document::pattern::Pattern| {
        let data = p.data.clone()?;
        p.source = add(images, &data, entry_name(&data, &p.source, false));
        Some(())
    };
    if let Some(p) = &mut doc.background_pattern
        && pattern(&mut images, p).is_none()
    {
        missing.push(tr!("BACKGROUND_LAYER_NAME").to_owned());
    }
    doc.for_each_layer_mut(|layer| {
        for f in fallbacks_to_save(layer) {
            let Some(data) = f.data.clone() else { continue };
            f.source = add(&mut images, &data, entry_name(&data, &f.source, true));
        }
        // Every tile saved, even after a missing one (the autosave copy saves the rest).
        let tiles: Vec<_> = layer
            .patterns_mut()
            .map(|p| pattern(&mut images, p))
            .collect();
        if tiles.contains(&None) {
            missing.push(layer.name.clone());
        }
        if !font_to_save(layer) {
            return;
        }
        match layer.data.clone() {
            Some(data) => {
                let name = entry_name(&data, &layer.source, layer.text.is_some());
                layer.source = add(&mut images, &data, name);
            }
            None => {
                if !missing.contains(&layer.name) {
                    missing.push(layer.name.clone());
                }
            }
        }
    });
    let json = serde_json::to_string(&doc).map_err(|e| e.to_string())?;
    let json = with_file_fields(&json, export)?;
    let template: Vec<(String, Arc<Vec<u8>>)> = doc
        .template_copy
        .iter()
        .flat_map(|c| &c.files.0)
        .map(|(name, data)| (format!("{TEMPLATE_DIR}{name}"), data.clone()))
        .collect();
    Ok(Contents {
        json,
        images,
        template,
        missing,
    })
}

/// Writes through a temporary file renamed over `path`, so a failed save leaves an
/// existing file untouched.
pub(crate) fn write_safely(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = write(&tmp).and_then(|()| std::fs::rename(&tmp, path).map_err(|e| e.to_string()));
    if let Err(e) = result {
        std::fs::remove_file(&tmp).ok();
        return Err(tr!("CANNOT_WRITE_FILE", path = path.display(), e = e));
    }
    Ok(())
}

/// Writes an archive: the project's JSON, its images and fonts, and its template's files
/// (compressed: DXF is text).
fn write_archive(
    path: &Path,
    json: &str,
    images: &[(String, Arc<Vec<u8>>)],
    template: &[(String, Arc<Vec<u8>>)],
) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // Images are already compressed: storing them as they are is faster and as small.
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(images.iter().any(|(_, d)| d.len() >= u32::MAX as usize));
    zip.start_file(JSON_ENTRY, deflated)
        .map_err(|e| e.to_string())?;
    zip.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    for (name, data) in images {
        zip.start_file(name, stored).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    for (name, data) in template {
        zip.start_file(name, deflated).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    let mut out = zip.finish().map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())?;
    let file = out.into_inner().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())
}

/// False for a shape layer, which has no file, and for a text layer whose font file is
/// not saved with the project: not loaded, the built-in font, or one whose license
/// forbids embedding it. Its `source` is cleared (no path to read in the project); the font
/// is looked up by family where the project opens.
fn font_to_save(layer: &mut Layer) -> bool {
    if layer.shape.is_some() {
        return false;
    }
    let Some(text) = &layer.text else {
        return true;
    };
    let save = layer.data.as_ref().is_some_and(|d| {
        text.family != crate::document::text::BUILTIN_FAMILY
            && crate::document::text::embeddable(d, text.font_index)
    });
    if !save {
        layer.source = PathBuf::new();
    }
    save
}

/// A text layer's fallback fonts whose file is saved with the project: loaded, not built
/// in, and embeddable. The others have their `source` cleared (no path to read in the
/// project); they are looked up by family where the project opens.
fn fallbacks_to_save(layer: &mut Layer) -> Vec<&mut crate::document::text::FallbackFont> {
    let Some(text) = &mut layer.text else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in &mut text.fallbacks {
        let save = !f.is_builtin()
            && f.data
                .as_ref()
                .is_some_and(|d| crate::document::text::embeddable(d, f.index));
        if save {
            out.push(f);
        } else {
            f.source = PathBuf::new();
        }
    }
    out
}

/// Name of an image or font inside the archive: identical files share one entry. The
/// extension comes from the data, or else from the original file name.
fn entry_name(data: &[u8], source: &Path, font: bool) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    if font {
        let ext = match data.get(..4) {
            Some(b"OTTO") => "otf",
            Some(b"ttcf") => "ttc",
            _ => "ttf",
        };
        return format!("{FONT_DIR}{:016x}.{ext}", h.finish());
    }
    let ext = image::guess_format(data)
        .ok()
        .and_then(|f| f.extensions_str().first().copied())
        .map(str::to_owned)
        .or_else(|| {
            source
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
        })
        .unwrap_or_else(|| "bin".into());
    format!("{IMAGE_DIR}{:016x}.{ext}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Node;

    fn png(rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(4, 3, image::Rgb(rgb));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn layer(id: u64, name: &str, data: Option<&Arc<Vec<u8>>>) -> Node {
        let mut l = Layer::new(id, name.into(), format!("/elsewhere/{name}.png").into());
        l.data = data.cloned();
        Node::Layer(Box::new(l))
    }

    #[test]
    fn shapes_are_saved_without_files() {
        use crate::document::shape::{self, ShapeKind};
        let dir = std::env::temp_dir().join(format!("artwork-shapes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = Document::default();
        let mut l = shape::new_layer(1, ShapeKind::Polygon, [50.0, 50.0]);
        l.shape.as_mut().unwrap().stroke_width = 2.0;
        let want = l.shape.clone();
        doc.layers.push(Node::Layer(Box::new(l)));
        let path = dir.join("s.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        let back = load(&path).unwrap().doc;
        let l = back.layer(1).unwrap();
        assert_eq!(l.shape, want);
        assert!(l.source.as_os_str().is_empty() && l.data.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pattern_images_go_in_the_archive() {
        use crate::document::shape::{self, ShapeKind};
        let dir = std::env::temp_dir().join(format!("artwork-patterns-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tile = Arc::new(png([10, 200, 30]));
        let pattern = |angle_deg| crate::document::pattern::Pattern {
            source: "/elsewhere/tile.png".into(),
            size: 7.0,
            angle_deg,
            offset: [1.0, 2.0],
            data: Some(tile.clone()),
            tile: None,
        };
        let mut doc = Document {
            background_pattern: Some(pattern(0.0)),
            ..Default::default()
        };
        let mut l = shape::new_layer(1, ShapeKind::Rectangle, [50.0, 50.0]);
        l.shape.as_mut().unwrap().fill_pattern = Some(pattern(30.0));
        doc.layers.push(Node::Layer(Box::new(l)));
        let path = dir.join("p.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        let mut back = load(&path).unwrap().doc;
        let mut found = Vec::new();
        back.for_each_pattern_mut(|p| {
            assert_eq!(p.data.as_deref(), Some(&*tile), "its image");
            assert!(p.source.starts_with(IMAGE_DIR.trim_end_matches('/')));
            p.load().unwrap();
            found.push((p.size, p.angle_deg, p.offset));
        });
        assert_eq!(found, [(7.0, 0.0, [1.0, 2.0]), (7.0, 30.0, [1.0, 2.0])]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn archive_holds_text_fonts_but_not_the_built_in_one() {
        use crate::document::text::{self, BUILTIN_FAMILY};
        let dir = std::env::temp_dir().join(format!("artwork-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let hack = Arc::new(epaint_default_fonts::HACK_REGULAR.to_vec());
        let mut doc = Document::default();
        let mut a = text::new_layer(1, "Hello", "Hack".into(), [50.0, 50.0]);
        a.data = Some(hack.clone());
        a.source = "/usr/share/fonts/Hack-Regular.ttf".into();
        let mut b = text::new_layer(2, "Built in", BUILTIN_FAMILY.into(), [50.0, 80.0]);
        b.data = Some(Arc::new(epaint_default_fonts::UBUNTU_LIGHT.to_vec()));
        // Fallback fonts: one from the system, saved; one built in, not saved.
        b.text.as_mut().unwrap().fallbacks = vec![
            text::FallbackFont {
                family: "Hack".into(),
                source: "/usr/share/fonts/Hack-Regular.ttf".into(),
                data: Some(hack.clone()),
                ..Default::default()
            },
            text::FallbackFont {
                family: text::EMOJI_FAMILY.into(),
                data: Some(Arc::new(epaint_default_fonts::NOTO_EMOJI_REGULAR.to_vec())),
                ..Default::default()
            },
        ];
        doc.layers.push(Node::Layer(Box::new(a)));
        doc.layers.push(Node::Layer(Box::new(b)));

        let path = dir.join("t.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        let back = load(&path).unwrap().doc;
        let a = back.layer(1).unwrap();
        assert_eq!(a.data.as_deref(), Some(hack.as_ref()), "font read back");
        assert!(a.source.to_string_lossy().starts_with(FONT_DIR));
        assert_eq!(a.text.as_ref().unwrap().content, "Hello");
        let b = back.layer(2).unwrap();
        assert!(
            b.data.is_none() && b.source.as_os_str().is_empty(),
            "not stored"
        );
        let fb = &b.text.as_ref().unwrap().fallbacks;
        assert_eq!(fb.len(), 2);
        assert_eq!(
            fb[0].data.as_deref(),
            Some(hack.as_ref()),
            "fallback read back"
        );
        assert_eq!(fb[0].source, a.source, "same font file, stored once");
        assert!(fb[1].data.is_none() && fb[1].source.as_os_str().is_empty());
        assert_eq!(fb[1].family, text::EMOJI_FAMILY);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_project_missing_an_image_is_not_saved_but_its_autosave_copy_is() {
        let dir = std::env::temp_dir().join(format!("artwork-missing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let red = Arc::new(png([255, 0, 0]));
        let tile = |data: Option<&Arc<Vec<u8>>>| crate::document::pattern::Pattern {
            source: "images/tile.png".into(),
            size: 10.0,
            angle_deg: 0.0,
            offset: [0.0; 2],
            data: data.cloned(),
            tile: None,
        };
        let mut patterned = crate::document::shape::new_layer(
            3,
            crate::document::shape::ShapeKind::Rectangle,
            [50.0, 50.0],
        );
        patterned.name = "patterned".into();
        patterned.shape.as_mut().unwrap().fill_pattern = Some(tile(None));
        let doc = Document {
            layers: vec![
                layer(1, "red", Some(&red)),
                layer(2, "lost", None),
                Node::Layer(Box::new(patterned)),
            ],
            background_pattern: Some(tile(None)),
            next_id: 4,
            ..Default::default()
        };
        let path = dir.join("p.artwork");
        std::fs::write(&path, b"the project before").unwrap();
        let error = save(&doc, &ExportSettings::default(), &path).unwrap_err();
        for name in ["lost", "patterned", tr!("BACKGROUND_LAYER_NAME").as_ref()] {
            assert!(error.contains(name), "{name} in {error}");
        }
        assert!(!error.contains("red"), "{error}");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"the project before",
            "untouched"
        );
        assert!(!dir.join("p.artwork.tmp").exists());

        // The autosave copy keeps the user's work: the rest saved, the missing named.
        save_copy(&doc, &ExportSettings::default(), &path).unwrap();
        let back = load(&path).unwrap().doc;
        assert_eq!(back.layer(1).unwrap().data.as_deref(), Some(&*red));
        let lost = back.layer(2).unwrap();
        assert!(lost.data.is_none());
        assert_eq!(lost.source, Path::new("/elsewhere/lost.png"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn archive_holds_the_images_and_opens_on_its_own() {
        let dir = std::env::temp_dir().join(format!("artwork-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let red = Arc::new(png([255, 0, 0]));
        let blue = Arc::new(png([0, 0, 255]));
        let doc = Document {
            // Two layers share the red image.
            layers: vec![
                layer(1, "red", Some(&red)),
                layer(2, "red copy", Some(&red)),
                layer(3, "blue", Some(&blue)),
            ],
            next_id: 4,
            ..Default::default()
        };
        let path = dir.join("p.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        assert!(!dir.join("p.artwork.tmp").exists());

        let mut zip = ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        names.sort();
        assert_eq!(names.len(), 3, "project.json and two images: {names:?}");
        assert!(
            names
                .iter()
                .all(|n| n == JSON_ENTRY || (n.starts_with(IMAGE_DIR) && n.ends_with(".png")))
        );
        assert!(zip.by_name(JSON_ENTRY).is_ok());

        let back = load(&path).unwrap().doc;
        let data = |id| back.layer(id).unwrap().data.clone();
        assert_eq!(data(1).as_deref(), Some(&*red));
        assert!(
            Arc::ptr_eq(&data(1).unwrap(), &data(2).unwrap()),
            "read once"
        );
        assert_eq!(data(3).as_deref(), Some(&*blue));
        assert_eq!(back.next_id, 4);

        // Saving again over the same file works too.
        save(&back, &ExportSettings::default(), &path).unwrap();
        assert_eq!(
            load(&path).unwrap().doc.layer(3).unwrap().data.as_deref(),
            Some(&*blue)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn archive_keeps_the_template() {
        let dir = std::env::temp_dir().join(format!("artwork-archive-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let installed = crate::template::tests::fixture();
        let copy = crate::document::TemplateCopy::of(&installed).unwrap();
        let doc = Document {
            template: Some(installed.id.clone()),
            template_copy: Some(copy.clone()),
            ..Default::default()
        };
        // An archive carries the files: the same fingerprint once read back.
        let path = dir.join("p.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        let back = load(&path).unwrap().doc.template_copy.unwrap();
        assert_eq!(back.fingerprint, copy.fingerprint);
        assert_eq!(back.files.fingerprint(), copy.fingerprint);
        assert_eq!(back.files.0.len(), copy.files.0.len());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn where_the_template_comes_from_is_saved() {
        use crate::document::{RepositoryTemplate, TemplateCopy};
        let dir = std::env::temp_dir().join(format!("artwork-tpl-from-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let installed = crate::template::tests::fixture();
        let mut copy = TemplateCopy::of(&installed).unwrap();
        assert_eq!(copy.taken_fingerprint.as_ref(), Some(&copy.fingerprint));
        assert_eq!(copy.repository, None);
        copy.repository = Some(RepositoryTemplate {
            url: "https://example.com/templates.json".into(),
            id: "test-stick".into(),
        });
        copy.refused_fingerprints = vec!["refused".into()];
        let doc = Document {
            template: Some(installed.id.clone()),
            template_copy: Some(copy.clone()),
            ..Default::default()
        };
        let path = dir.join("p.artwork");
        save(&doc, &ExportSettings::default(), &path).unwrap();
        let back = load(&path).unwrap().doc.template_copy.unwrap();
        assert_eq!(back.taken_fingerprint, copy.taken_fingerprint);
        assert_eq!(back.repository, copy.repository);
        assert_eq!(back.refused_fingerprints, copy.refused_fingerprints);
        // A project saved before they were recorded opens without them.
        let old: TemplateCopy =
            serde_json::from_str(r#"{ "version": "1.0", "fingerprint": "f" }"#).unwrap();
        assert_eq!(old.fingerprint, "f");
        assert_eq!(old.taken_fingerprint, None);
        assert_eq!(old.repository, None);
        assert!(old.refused_fingerprints.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn what_to_export_is_saved_with_the_project_not_the_print_settings() {
        use crate::document::PageSize;
        let dir = std::env::temp_dir().join(format!("artwork-export-set-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let choices = ExportSettings {
            png: false,
            ..Default::default()
        };
        // The print settings are the app's: not saved, the defaults once read back.
        let export = ExportSettings {
            dpi: 600,
            print_lines: [false, true],
            crop_marks: true,
            bleed_mm: 3.0,
            tile: true,
            sheet: PageSize::Letter,
            tile_offset_mm: [12.5, -4.0],
            ..choices.clone()
        };
        let doc = Document::default();
        let path = dir.join("e.artwork");
        save(&doc, &export, &path).unwrap();
        let back = load(&path).unwrap().export;
        assert_eq!(back, choices);
        // Projects saved before export settings were get the defaults.
        assert_eq!(export_of(r#"{"layers":[]}"#), ExportSettings::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn json_projects_are_refused() {
        let dir = std::env::temp_dir().join(format!("artwork-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.artwork.json");
        std::fs::write(&path, r#"{"layers":[]}"#).unwrap();
        assert!(!is_archive(&path));
        let Err(err) = load(&path) else {
            panic!("a linked JSON project should not load");
        };
        assert!(err.contains("not an Artwork Creator project"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn damaged_archive_is_reported() {
        let dir = std::env::temp_dir().join(format!("artwork-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.artwork");
        std::fs::write(&path, b"PK\x03\x04 not really a zip").unwrap();
        let Err(err) = load(&path) else {
            panic!("a damaged archive should not load");
        };
        assert!(err.contains("Invalid project file"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn entry_names_follow_the_image_format() {
        let p = png([1, 2, 3]);
        let name = entry_name(&p, Path::new("photo.JPG"), false);
        assert!(
            name.starts_with(IMAGE_DIR) && name.ends_with(".png"),
            "{name}"
        );
        assert_eq!(
            name,
            entry_name(&p, Path::new("other.png"), false),
            "same data, same entry"
        );
        assert!(entry_name(b"???", Path::new("x.WEBP"), false).ends_with(".webp"));
    }

    #[test]
    fn a_project_of_a_newer_format_says_which_app_saved_it() {
        let path =
            std::env::temp_dir().join(format!("artwork-format-{}.artwork", std::process::id()));
        // Saved by this app: its version is in the file, and nothing is newer.
        let json = contents(&Document::default(), &ExportSettings::default())
            .unwrap()
            .json;
        let saved: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(saved["format"], FORMAT);
        assert_eq!(saved["app_version"], env!("CARGO_PKG_VERSION"));
        let newer = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut v = saved.clone();
            change(&mut v);
            write_archive(&path, &v.to_string(), &[], &[]).unwrap();
            load(&path).map(|l| l.newer)
        };
        assert_eq!(newer(&|_| {}), Ok(None));
        // A later app with the same format: nothing to say.
        assert_eq!(newer(&|v| v["app_version"] = "99.0.0".into()), Ok(None));
        // Before the format was saved.
        let old = |v: &mut serde_json::Value| {
            v.as_object_mut().unwrap().remove("format");
        };
        assert_eq!(newer(&old), Ok(None));
        let next = |v: &mut serde_json::Value| {
            v["format"] = (FORMAT + 1).into();
            v["app_version"] = "99.0.0".into();
        };
        assert_eq!(newer(&next), Ok(Some("99.0.0".into())));
        let untold = |v: &mut serde_json::Value| {
            v["format"] = (FORMAT + 1).into();
            v["app_version"] = 3.into();
        };
        assert_eq!(newer(&untold), Ok(Some("?".into())));
        // One this app can't read says it too.
        let unreadable = |v: &mut serde_json::Value| {
            next(v);
            v["layers"] = "elsewhere".into();
        };
        let err = newer(&unreadable).unwrap_err();
        assert!(err.contains("99.0.0"), "{err}");
        std::fs::remove_file(&path).ok();
    }
}
