//! File dialogs. Native dialogs (via `rfd`) are used where the system provides them.
//! On Linux systems without an xdg-desktop-portal or zenity, such as WSLg, a built-in
//! browser is shown instead.

use std::path::{Path, PathBuf};

use egui::{Key, RichText};

use crate::i18n::{tr, translate};

/// What the dialog was opened for; returned with the chosen paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    AddImages,
    /// SVG files whose shapes are added as path layers.
    ImportSvg,
    /// An SVG file whose shape (or one of its shapes, picked) is the template's outline.
    OutlineSvg,
    /// The template's reference: a drawing, photo or PDF to draw it over.
    TemplateReference,
    /// A drawing (SVG, PDF or DXF) whose shapes are imported into the template.
    TemplateShapes,
    /// The image of a pattern fill.
    Pattern(crate::document::pattern::Target),
    OpenProject,
    SaveProject,
    Export,
    /// A template archive to install.
    ImportTemplate,
    /// Where to write the project's template as an archive.
    ExportTemplate,
    /// The DWG converter, chosen in Preferences.
    DwgConverter,
    /// A folder that the assistant may search for images.
    SearchedFolder,
    /// Where to save a picture made for the assistant that the library can't keep.
    SavePicture,
    /// Where to copy a picture of the library.
    ExportPicture,
}

/// A file type offered by a dialog.
#[derive(Clone, Copy, Debug)]
pub struct Filter {
    /// Translation key of the label, e.g. `FILTER_IMAGES`, marked with `tr_noop!` and
    /// translated when shown.
    pub name: &'static str,
    /// Lower-case extensions without dots. Empty means any file.
    pub extensions: &'static [&'static str],
}

impl Filter {
    pub const fn new(name: &'static str, extensions: &'static [&'static str]) -> Self {
        Self { name, extensions }
    }

    /// The path's extension is one of this filter's (any path if it has none).
    fn matches(&self, path: &Path) -> bool {
        self.extensions.is_empty()
            || path.extension().is_some_and(|x| {
                self.extensions
                    .contains(&x.to_string_lossy().to_lowercase().as_str())
            })
    }

    /// Label with its extensions, e.g. "Images (*.png, *.jpg)".
    fn label(&self) -> String {
        if self.extensions.is_empty() {
            tr!("FILTER_ALL_MATCHING_FILES", name = translate(self.name))
        } else {
            format!(
                "{} (*.{})",
                translate(self.name),
                self.extensions.join(", *.")
            )
        }
    }
}

/// What to ask the user for; used by both the native and the built-in dialog.
pub struct Request {
    /// Passed back with the result.
    pub purpose: Purpose,
    /// Dialog title.
    pub title: &'static str,
    /// Ask for a new file name instead of picking existing files.
    pub save: bool,
    /// Allow picking several files.
    pub multiple: bool,
    /// File types to choose from, the default first. When saving, the chosen file gets
    /// the extension of the selected type in the built-in browser; native dialogs may
    /// leave it out, so check the extension of the result.
    pub filters: &'static [Filter],
    /// Suggested file name when saving.
    pub default_name: String,
}

impl Request {
    /// A folder is asked for, not files.
    fn is_folder(&self) -> bool {
        self.purpose == Purpose::SearchedFolder
    }
}

/// True when native dialogs can work. Can be forced with
/// `ARTWORK_FILE_DIALOG=builtin` or `ARTWORK_FILE_DIALOG=native`.
pub fn native_available() -> bool {
    match std::env::var("ARTWORK_FILE_DIALOG").as_deref() {
        Ok("builtin") => return false,
        Ok("native") => return true,
        _ => {}
    }
    if !cfg!(target_os = "linux") {
        return true;
    }
    // rfd talks to xdg-desktop-portal over D-Bus and falls back to zenity.
    let on_path = |bin: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(bin).is_file()))
    };
    let mut data_dirs: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
        .split(':')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if let Some(home) = std::env::var_os("HOME") {
        data_dirs.push(Path::new(&home).join(".local/share"));
    }
    let portal = data_dirs.iter().any(|d| {
        d.join("dbus-1/services/org.freedesktop.portal.Desktop.service")
            .is_file()
    });
    portal || on_path("zenity")
}

/// Shows a native dialog and returns the result immediately.
///
/// With `offer`, a file to pick (the guided tour's sample), it opens in that file's
/// folder; a native dialog can't be kept there.
pub fn native(req: &Request, offer: Option<&Path>) -> Vec<PathBuf> {
    let mut d = rfd::FileDialog::new().set_title(req.title);
    if let Some(folder) = offer.and_then(Path::parent) {
        d = d.set_directory(folder);
    }
    for f in req.filters.iter().filter(|f| !f.extensions.is_empty()) {
        d = d.add_filter(translate(f.name), f.extensions);
    }
    if req.is_folder() {
        d.pick_folder().into_iter().collect()
    } else if req.save {
        d.set_file_name(&req.default_name)
            .save_file()
            .into_iter()
            .collect()
    } else if req.multiple {
        d.pick_files().unwrap_or_default()
    } else {
        d.pick_file().into_iter().collect()
    }
}

/// A file or folder listed in the built-in browser.
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

/// In-app file browser.
pub struct FileBrowser {
    request: Option<Request>,
    dir: PathBuf,
    path_text: String,
    entries: Vec<Entry>,
    selected: Vec<PathBuf>,
    file_name: String,
    /// Index of the selected file type in the request's filters.
    filter: usize,
    error: Option<String>,
    /// The folder visited before one the browser was kept in (see [FileBrowser::open_offering]):
    /// gone back to once it closes. Set while it is kept there.
    kept_from: Option<PathBuf>,
}

impl Default for FileBrowser {
    fn default() -> Self {
        let dir = std::env::current_dir()
            .ok()
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        Self {
            request: None,
            path_text: dir.display().to_string(),
            dir,
            entries: Vec::new(),
            selected: Vec::new(),
            file_name: String::new(),
            filter: 0,
            error: None,
            kept_from: None,
        }
    }
}

/// Shortcuts in the browser's side bar: home folders, the current folder and the Windows
/// drives under /mnt.
fn places() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        out.push((tr!("PLACE_HOME").to_owned(), home.clone()));
        for (sub, label) in [
            ("Desktop", tr!("PLACE_DESKTOP")),
            ("Documents", tr!("PLACE_DOCUMENTS")),
            ("Pictures", tr!("PLACE_PICTURES")),
            ("Downloads", tr!("PLACE_DOWNLOADS")),
        ] {
            let p = home.join(sub);
            if p.is_dir() {
                out.push((label.to_owned(), p));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        out.push((tr!("PLACE_CURRENT_FOLDER").to_owned(), cwd));
    }
    // Windows drives inside WSL.
    if let Ok(read) = std::fs::read_dir("/mnt") {
        let mut drives: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.len() == 1) && p.is_dir())
            .collect();
        drives.sort();
        for d in drives {
            let letter = d
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_uppercase();
            out.push((format!("Windows {letter}:"), d));
        }
    }
    out
}

impl FileBrowser {
    /// The browser is waiting for the user.
    pub fn is_open(&self) -> bool {
        self.request.is_some()
    }

    /// Shows the browser for a request, in the last folder visited.
    pub fn open(&mut self, req: Request) {
        self.file_name = req.default_name.clone();
        // The type of the suggested name, or the first one.
        let suggested = Path::new(&req.default_name);
        self.filter = req
            .filters
            .iter()
            .position(|f| !f.extensions.is_empty() && f.matches(suggested))
            .unwrap_or(0);
        self.selected.clear();
        self.request = Some(req);
        let dir = self.dir.clone();
        self.navigate(dir);
    }

    /// Shows the browser for a request, kept in the folder of `offer` with it selected:
    /// no other folder can be gone to (the guided tour's sample). The last folder visited
    /// is the one before, for the next time.
    pub fn open_offering(&mut self, req: Request, offer: &Path) {
        let Some(folder) = offer.parent() else {
            return self.open(req);
        };
        let before = self.dir.clone();
        self.open(req);
        self.navigate(folder.to_path_buf());
        if self.dir == folder {
            self.kept_from = Some(before);
            self.selected = vec![offer.to_path_buf()];
            self.file_name = (offer.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
    }

    /// Closes the browser; one kept in a folder goes back to the one before.
    pub fn close(&mut self) {
        self.request = None;
        if let Some(dir) = self.kept_from.take() {
            self.dir = dir;
        }
    }

    /// The selected file type, if the request has any.
    fn current_filter(&self) -> Option<Filter> {
        let filters = self.request.as_ref()?.filters;
        filters.get(self.filter).or(filters.first()).copied()
    }

    /// Switches the file type; when saving, the file name's extension follows.
    fn set_filter(&mut self, index: usize) {
        self.filter = index;
        if let (Some(f), Some(req)) = (self.current_filter(), &self.request)
            && req.save
            && let Some(ext) = f.extensions.first()
        {
            let name = Path::new(self.file_name.trim());
            // Swap an extension of another offered type, keep any other one.
            let other = req
                .filters
                .iter()
                .any(|g| !g.extensions.is_empty() && g.matches(name))
                && !f.matches(name);
            if other {
                self.file_name = name.with_extension(ext).to_string_lossy().into_owned();
            }
        }
        let dir = self.dir.clone();
        self.navigate(dir);
    }

    /// The path to save to: the typed name, with the selected type's extension added
    /// unless it already has it.
    fn save_path(&self) -> PathBuf {
        let name = self.file_name.trim();
        let path = self.dir.join(name);
        match self.current_filter() {
            Some(f) if !f.matches(&path) => match f.extensions.first() {
                Some(ext) => self.dir.join(format!("{name}.{ext}")),
                None => path,
            },
            _ => path,
        }
    }

    /// Lists a folder: subfolders first, then files matching the request's extensions.
    /// Hidden files are skipped.
    fn navigate(&mut self, dir: PathBuf) {
        let filter = self.current_filter();
        let folders_only = self.request.as_ref().is_some_and(Request::is_folder);
        match std::fs::read_dir(&dir) {
            Ok(read) => {
                let mut entries: Vec<Entry> = read
                    .flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') {
                            return None;
                        }
                        let path = e.path();
                        let is_dir = path.is_dir();
                        let ext_ok = !folders_only && filter.is_none_or(|f| f.matches(&path));
                        (is_dir || ext_ok).then_some(Entry { name, path, is_dir })
                    })
                    .collect();
                entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                self.entries = entries;
                self.path_text = dir.display().to_string();
                self.dir = dir;
                self.selected.clear();
                self.error = None;
            }
            Err(e) => self.error = Some(tr!("CANNOT_OPEN_FILE", path = dir.display(), e = e)),
        }
    }

    /// Shows the browser if open, in its own OS window when the platform allows it.
    /// Returns the purpose and chosen paths when the user confirms.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<(Purpose, Vec<PathBuf>)> {
        let req = self.request.as_ref()?;
        let (title, purpose) = (req.title, req.purpose);
        let viewport = egui::ViewportId::from_hash_of("file_browser");
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([760.0, 500.0])
            .with_min_inner_size([520.0, 340.0]);
        let separate = !ctx.embed_viewports();

        let action = ctx.show_viewport_immediate(viewport, builder, |ui, class| {
            let closed = ui.input(|i| i.viewport().close_requested());
            let action = if class == egui::ViewportClass::EmbeddedWindow {
                self.contents(ui)
            } else {
                egui::CentralPanel::default()
                    .show(ui, |ui| self.contents(ui))
                    .inner
            };
            if closed { Action::Cancel } else { action }
        });

        // Like a native dialog, block the main window while the browser is open: an
        // invisible modal dims it and catches clicks, which bring the browser to the front.
        if separate {
            let blocker = egui::Modal::new(egui::Id::unique("file_browser_blocker"))
                .frame(egui::Frame::NONE)
                .show(ctx, |_| {});
            if blocker.backdrop_response.clicked() {
                ctx.send_viewport_cmd_to(viewport, egui::ViewportCommand::Focus);
            }
        }

        match action {
            Action::None => None,
            Action::Cancel => {
                self.close();
                None
            }
            Action::Confirm(paths) => {
                self.close();
                Some((purpose, paths))
            }
        }
    }

    /// The browser's widgets.
    fn contents(&mut self, ui: &mut egui::Ui) -> Action {
        let Some(req) = self.request.as_ref() else {
            return Action::Cancel;
        };
        let (save, multiple, folder) = (req.save, req.multiple, req.is_folder());
        let filters = req.filters;
        let mut pick_filter = None;
        let mut go_to: Option<PathBuf> = None;
        let mut confirm = false;
        let mut cancel = ui.input(|i| i.key_pressed(Key::Escape));

        // Kept in a folder: no way to another.
        let kept = self.kept_from.is_some();
        ui.add_enabled_ui(!kept, |ui| {
            ui.horizontal(|ui| {
                if ui.button(tr!("GO_TO_PARENT_FOLDER")).clicked()
                    && let Some(parent) = self.dir.parent()
                {
                    go_to = Some(parent.to_path_buf());
                }
                let path =
                    egui::TextEdit::singleline(&mut self.path_text).desired_width(f32::INFINITY);
                let r = ui.add(path);
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    go_to = Some(PathBuf::from(self.path_text.trim()));
                }
            });
        });
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ui.separator();

        // Buttons pinned to the bottom; the file list takes the rest.
        egui::Panel::bottom("file_browser_buttons").show(ui, |ui| {
            ui.add_space(crate::ui::tokens::BLOCK_GAP);
            ui.horizontal(|ui| {
                if save {
                    ui.label(tr!("FILE_NAME"));
                    let r = ui
                        .add(egui::TextEdit::singleline(&mut self.file_name).desired_width(260.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        confirm = !self.file_name.trim().is_empty();
                    }
                } else if multiple {
                    crate::ui::callout::callout_small(
                        ui,
                        crate::ui::callout::Tone::Tip,
                        tr!("SELECT_SEVERAL_FILES_HINT"),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok_label = match (folder, save) {
                        (true, _) => tr!("CHOOSE_THIS_FOLDER"),
                        (_, true) => tr!("SAVE"),
                        _ => tr!("OPEN_FILE"),
                    };
                    let can = if folder {
                        true
                    } else if save {
                        !self.file_name.trim().is_empty()
                    } else {
                        !self.selected.is_empty()
                    };
                    if ui.add_enabled(can, egui::Button::new(ok_label)).clicked() {
                        confirm = true;
                    }
                    if ui.button(tr!("CANCEL")).clicked() {
                        cancel = true;
                    }
                });
            });
            if folder {
                return;
            }
            // File type: a choice when there are several.
            ui.horizontal(|ui| {
                ui.label(tr!("FILE_TYPE"));
                match filters {
                    [] => {
                        ui.weak(tr!("FILTER_ALL_FILES"));
                    }
                    [only] => {
                        ui.weak(only.label());
                    }
                    _ => {
                        let current = filters.get(self.filter).map(Filter::label);
                        egui::ComboBox::from_id_salt("file_type")
                            .width(260.0)
                            .selected_text(current.unwrap_or_default())
                            .show_ui(ui, |ui| {
                                for (i, f) in filters.iter().enumerate() {
                                    if ui.selectable_label(i == self.filter, f.label()).clicked() {
                                        pick_filter = Some(i);
                                    }
                                }
                            });
                    }
                }
            });
        });

        let list_height = ui.available_height().max(80.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(140.0);
                ui.add_enabled_ui(!kept, |ui| {
                    for (label, path) in places() {
                        if ui.selectable_label(self.dir == path, label).clicked() {
                            go_to = Some(path);
                        }
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("files")
                .max_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_height(list_height);
                    // One entry per row, full width.
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        if self.entries.is_empty() {
                            ui.weak(match folder {
                                true => tr!("NO_FOLDERS_INSIDE"),
                                false => tr!("NO_MATCHING_FILES"),
                            });
                        }
                        for e in &self.entries {
                            let is_sel = self.selected.contains(&e.path);
                            let text = if e.is_dir {
                                RichText::new(format!("{}/", e.name)).strong()
                            } else {
                                RichText::new(&e.name)
                            };
                            let r = ui.selectable_label(is_sel, text);
                            if r.double_clicked() {
                                if e.is_dir {
                                    go_to = Some(e.path.clone());
                                } else {
                                    self.selected = vec![e.path.clone()];
                                    self.file_name = e.name.clone();
                                    confirm = true;
                                }
                            } else if r.clicked() && !e.is_dir {
                                let add = multiple
                                    && ui.input(|i| i.modifiers.command || i.modifiers.shift);
                                if add {
                                    if is_sel {
                                        self.selected.retain(|p| p != &e.path);
                                    } else {
                                        self.selected.push(e.path.clone());
                                    }
                                } else {
                                    self.selected = vec![e.path.clone()];
                                }
                                self.file_name = e.name.clone();
                            }
                        }
                    });
                });
        });

        if let Some(i) = pick_filter {
            self.set_filter(i);
        }
        if let Some(dir) = go_to.filter(|_| !kept) {
            self.navigate(dir);
        }
        if cancel {
            Action::Cancel
        } else if confirm {
            Action::Confirm(if folder {
                vec![self.dir.clone()]
            } else if save {
                vec![self.save_path()]
            } else {
                std::mem::take(&mut self.selected)
            })
        } else {
            Action::None
        }
    }
}

/// What the user did in the browser this frame.
enum Action {
    None,
    Cancel,
    Confirm(Vec<PathBuf>),
}

/// Shows `folder` in the system's file manager.
pub fn open_folder(folder: &Path) -> Result<(), String> {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program)
        .arg(folder)
        .spawn()
        .map_err(|e| tr!("CANNOT_OPEN_FOLDER", path = folder.display(), e = e))?;
    // Reaped once the file manager is started (or Explorer exits).
    std::thread::spawn(move || child.wait());
    Ok(())
}

// After the code the translation check reads (it stops at the first test attribute).
#[cfg(test)]
impl FileBrowser {
    /// The file offered while the browser is kept in its folder (see
    /// [Self::open_offering]), still selected.
    pub fn offered(&self) -> Option<&Path> {
        self.kept_from.as_ref()?;
        self.selected.first().map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGES: &[Filter] = &[Filter::new("Images", &["png", "jpg"])];
    const FORMATS: &[Filter] = &[
        Filter::new("Archive", &["artwork"]),
        Filter::new("Zip", &["zip"]),
    ];

    fn save_request(default_name: &str) -> Request {
        Request {
            purpose: Purpose::SaveProject,
            title: "t",
            save: true,
            multiple: false,
            filters: FORMATS,
            default_name: default_name.into(),
        }
    }

    #[test]
    fn save_type_sets_the_extension() {
        let dir = std::env::temp_dir();
        let mut fb = FileBrowser {
            dir: dir.clone(),
            ..Default::default()
        };
        fb.open(save_request("stick.artwork"));
        assert_eq!(fb.filter, 0);
        // Switching type swaps the extension of the name.
        fb.set_filter(1);
        assert_eq!(fb.file_name, "stick.zip");
        assert_eq!(fb.save_path(), dir.join("stick.zip"));
        // A name typed without extension gets the selected type's.
        fb.file_name = "new one".into();
        assert_eq!(fb.save_path(), dir.join("new one.zip"));
        fb.set_filter(0);
        assert_eq!(fb.save_path(), dir.join("new one.artwork"));
        // The suggested name's extension picks the starting type.
        fb.open(save_request("old.zip"));
        assert_eq!(fb.filter, 1);
    }

    #[test]
    fn browser_lists_dirs_first_and_filters_extensions() {
        let dir = std::env::temp_dir().join(format!("artwork-fd-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in ["b.png", "a.JPG", "notes.txt", ".hidden.png"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let mut fb = FileBrowser {
            dir: dir.clone(),
            ..Default::default()
        };
        fb.open(Request {
            purpose: Purpose::AddImages,
            title: "t",
            save: false,
            multiple: true,
            filters: IMAGES,
            default_name: String::new(),
        });
        let names: Vec<&str> = fb.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.JPG", "b.png"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_folder_asked_for_is_the_one_shown() {
        let dir = std::env::temp_dir().join(format!("artwork-fd-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        let mut fb = FileBrowser {
            dir: dir.clone(),
            ..Default::default()
        };
        fb.open(Request {
            purpose: Purpose::SearchedFolder,
            title: "t",
            save: false,
            multiple: false,
            filters: &[],
            default_name: String::new(),
        });
        let names: Vec<&str> = fb.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub"]);
        let ctx = egui::Context::default();
        let mut action = Action::None;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760.0, 500.0),
                )),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| action = fb.contents(ui));
            out.textures_delta.clear();
            let choose = tr!("CHOOSE_THIS_FOLDER");
            out.shapes.into_iter().find_map(|c| match c.shape {
                egui::Shape::Text(t) if t.galley.text() == choose => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        frame(vec![]);
        let pos = frame(vec![]).expect("the button isn't shown");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        frame(vec![button(false)]);
        assert!(matches!(action, Action::Confirm(paths) if paths == [dir.clone()]));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_offered_is_selected_in_its_folder_and_no_other_folder_can_be_reached() {
        let dir = std::env::temp_dir().join(format!("artwork-fd-offer-{}", std::process::id()));
        let folder = dir.join("tour");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let offer = folder.join("sample.png");
        std::fs::write(&offer, b"x").unwrap();
        let mut fb = FileBrowser {
            dir: dir.clone(),
            ..Default::default()
        };
        let request = || Request {
            purpose: Purpose::TemplateReference,
            title: "t",
            save: false,
            multiple: false,
            filters: IMAGES,
            default_name: String::new(),
        };
        fb.open_offering(request(), &offer);
        assert_eq!(fb.dir, folder);
        assert_eq!(fb.offered(), Some(offer.as_path()));
        // Double-clicking a folder, or Parent folder: still there.
        let ctx = egui::Context::default();
        let frame = |fb: &mut FileBrowser, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760.0, 500.0),
                )),
                events,
                ..Default::default()
            };
            let mut action = Action::None;
            let mut out = ctx.run_ui(input, |ui| action = fb.contents(ui));
            out.textures_delta.clear();
            let texts: Vec<(String, egui::Pos2)> = (out.shapes.into_iter())
                .filter_map(|c| match c.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0))
                    }
                    _ => None,
                })
                .collect();
            (action, texts)
        };
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let (_, texts) = frame(&mut fb, vec![]);
        let at = |text: &str| texts.iter().find(|(t, _)| t == text).unwrap().1;
        for target in [at("sub/"), at(tr!("GO_TO_PARENT_FOLDER"))] {
            for _ in 0..2 {
                frame(
                    &mut fb,
                    vec![egui::Event::PointerMoved(target), press(target, true)],
                );
                frame(&mut fb, vec![press(target, false)]);
            }
            assert_eq!(fb.dir, folder);
        }
        // Opened: the file offered; the browser back in the folder visited before.
        let (_, texts) = frame(&mut fb, vec![]);
        let open = texts.iter().find(|(t, _)| t == tr!("OPEN_FILE")).unwrap().1;
        frame(
            &mut fb,
            vec![egui::Event::PointerMoved(open), press(open, true)],
        );
        let (action, _) = frame(&mut fb, vec![press(open, false)]);
        let Action::Confirm(paths) = action else {
            panic!("not opened");
        };
        assert_eq!(paths, [offer]);
        fb.close();
        assert_eq!(fb.dir, dir);
        assert!(fb.kept_from.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
