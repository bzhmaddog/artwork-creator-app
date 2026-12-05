//! The template manager (Tools > Templates > Manage templates...). Its Installed tab shows
//! the templates installed, as cards with a preview drawn from each. Its Available tab shows
//! the templates of a repository (the official one until removed, and those the user
//! added) as cards, grouped by vendor, with a search box; selecting one shows it large
//! with its versions, to install. Installing downloads its zip and hands it to the app,
//! which imports it as a zip the user picked (asking first when it is installed already).
//! Its Repositories tab adds and removes repositories.

use std::collections::{BTreeMap, HashMap};
use std::thread::JoinHandle;

use egui::Ui;

use crate::app::dialog;
use crate::i18n::tr;
use crate::render::effects::repository::Download;
use crate::template::archive::Imported;
use crate::template::repository::{self, Entry, Index, Repositories, Source, Version};
use crate::template::{ElementKind, Origin, Template, TemplateEntry};
use crate::ui::callout::{Tone, callout};
use crate::ui::repositories;

/// Width of the window.
const WINDOW_WIDTH: f32 = 860.0;
/// Height of the tabs' contents, as a share of the app's window, within these bounds.
const BODY_SHARE: f32 = 0.65;
const BODY_HEIGHT: std::ops::RangeInclusive<f32> = 320.0..=720.0;
/// Width of the drop-down of versions.
const VERSION_WIDTH: f32 = 130.0;
/// Width of a card, and of the picture in a template's page.
const CARD_WIDTH: f32 = 196.0;
const LARGE_WIDTH: f32 = 400.0;
/// Height of a picture for its width: an A4 page in landscape, as most templates are.
const PICTURE_RATIO: f32 = 210.0 / 297.0;
/// Room left around a thumbnail or a preview inside its frame.
const PICTURE_PADDING: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Installed,
    Available,
    Repositories,
}

/// The preview of an installed template: its geometry being read, read, or unreadable.
enum Preview {
    Loading(JoinHandle<Result<Template, String>>),
    Ready(Template),
    Failed,
}

type Fetch = repositories::Fetch<Index>;

/// A repository of the window.
struct Repo {
    url: String,
    index: Fetch,
}

/// A thumbnail: being downloaded, shown, or not to be had.
/// What a card's picture shows: a spinner while it is read, it once read, the frame
/// alone when there is none or it can't be read.
enum Shown<T> {
    Loading,
    Ready(T),
    Missing,
}

enum Thumb {
    Loading(JoinHandle<Result<image::RgbaImage, String>>),
    Ready(egui::TextureHandle),
    Failed,
}

/// An installed template, as the Available tab tells whether a template is installed:
/// one installed read-only or provided. The user's templates (an editable copy among them)
/// are theirs, not the repository's.
#[derive(Clone, Debug)]
struct Installed {
    /// Its vendor and name, lowercase.
    key: (String, String),
    version: Option<String>,
    source: Option<Source>,
}

/// A template being downloaded, with its name. The app keeps it while the window is
/// closed, so that the template is still installed (see `Manager::take_download`).
pub struct Job {
    name: String,
    handle: JoinHandle<Result<Imported, String>>,
}

impl Job {
    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    /// The template downloaded and checked, or why it couldn't be: the text to show.
    pub fn join(self) -> Result<Imported, String> {
        let result = (self.handle.join()).unwrap_or_else(|_| Err("stopped".into()));
        result.map_err(|e| tr!("TEMPLATE_INSTALL_FAILED", template = self.name, error = e))
    }
}

/// The open window.
pub struct Manager {
    tab: Tab,
    settings: Repositories,
    repos: Vec<Repo>,
    /// The address typed in, of a repository to add.
    new_repo: String,
    /// The index of the repository being added, being downloaded.
    adding: Option<(String, JoinHandle<Result<Index, String>>)>,
    /// Why the repository typed in could not be added.
    add_error: Option<String>,
    /// The address of the repository whose templates are shown, if picked.
    source: String,
    /// What the templates shown must contain.
    filter: String,
    /// The template whose page is shown, by id, in the repository shown.
    selected: Option<String>,
    /// The version picked to install, by repository address and template id; the latest
    /// that works here if none is.
    versions: BTreeMap<(String, String), String>,
    /// The thumbnails, by SHA-256.
    thumbs: HashMap<String, Thumb>,
    download: Option<Job>,
    /// Why installing a template failed, as shown.
    download_error: Option<String>,
    installed: Vec<Installed>,
    /// The templates installed (provided, read-only and yours), for the Installed tab.
    templates: Vec<TemplateEntry>,
    /// What the Installed tab's templates must contain.
    installed_filter: String,
    /// The previews of the installed templates, by folder, read in the background the
    /// first time they are shown.
    previews: HashMap<std::path::PathBuf, Preview>,
    /// The folders of the installed templates whose version is verified (see
    /// `TemplateEntry::verified`), read when they are listed.
    verified: std::collections::HashSet<std::path::PathBuf>,
    /// The template whose Delete... was clicked, by folder.
    delete: Option<String>,
    /// The template whose Export... was clicked, by folder.
    export: Option<String>,
    /// The shortcut of Import template..., shown in its button's tooltip.
    pub import_key: Option<String>,
}

/// A button of an installed template's card.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CardAction {
    Export,
    Delete,
}

/// What became of the window this frame.
pub enum Outcome {
    Open,
    Closed,
    /// Install this template, downloaded and checked; the window stays open.
    Install(Box<Imported>),
    /// Import a template from a zip file (as Import template... does); the window stays
    /// open.
    Import,
    /// Export the installed template of this folder into a zip file; the window stays
    /// open.
    Export(String),
    /// Delete the installed template of this folder, once the user confirms; the window
    /// stays open.
    Delete(String),
}

impl Manager {
    /// The window, downloading the repositories' indexes; `templates` are those
    /// installed.
    pub fn new(templates: &[TemplateEntry]) -> Self {
        let mut m = Self::with(Repositories::read());
        m.repos = (m.settings.list().into_iter())
            .map(|url| Repo {
                index: Fetch::start(&url),
                url,
            })
            .collect();
        m.set_templates(templates);
        m
    }

    /// The window with these repositories, none downloaded.
    fn with(settings: Repositories) -> Self {
        Self {
            tab: Tab::Installed,
            settings,
            repos: Vec::new(),
            new_repo: String::new(),
            adding: None,
            add_error: None,
            source: String::new(),
            filter: String::new(),
            selected: None,
            versions: BTreeMap::new(),
            thumbs: HashMap::new(),
            download: None,
            download_error: None,
            installed: Vec::new(),
            templates: Vec::new(),
            installed_filter: String::new(),
            previews: HashMap::new(),
            verified: Default::default(),
            delete: None,
            export: None,
            import_key: None,
        }
    }

    /// The templates installed, listed again.
    pub fn set_templates(&mut self, templates: &[TemplateEntry]) {
        // Listed again: their previews are read again too, as they may have changed.
        self.templates = (templates.iter())
            .filter(|t| t.origin != Origin::Project)
            .cloned()
            .collect();
        self.previews.clear();
        self.verified = (self.templates.iter())
            .filter(|t| t.verified())
            .map(|t| t.folder.clone())
            .collect();
        let lower = |s: &str| s.trim().to_lowercase();
        self.installed = (templates.iter())
            .filter(|t| matches!(t.origin, Origin::Installed | Origin::Provided))
            .map(|t| Installed {
                key: (
                    lower(t.vendor.as_deref().unwrap_or_default()),
                    lower(&t.name),
                ),
                version: t.version.clone(),
                source: (t.origin == Origin::Installed)
                    .then(|| Source::read(&t.folder))
                    .flatten(),
            })
            .collect();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut close = false;
        self.update_downloads(ctx);
        let mut outcome = self.finished_download();
        let mut import = false;
        let response = dialog(ctx, "templates").show(ctx, |ui| {
            ui.set_width(WINDOW_WIDTH);
            close = repositories::title_bar(ui, tr!("TEMPLATES_TITLE"));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let installed = tr!("TEMPLATES_INSTALLED_TAB");
                ui.selectable_value(&mut self.tab, Tab::Installed, installed);
                let available = tr!("TEMPLATES_AVAILABLE_TAB");
                ui.selectable_value(&mut self.tab, Tab::Available, available);
                let repositories = tr!("TEMPLATE_REPOSITORIES");
                ui.selectable_value(&mut self.tab, Tab::Repositories, repositories);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = crate::ui::shortcuts::with_key(
                        tr!("IMPORT_TEMPLATE_HINT"),
                        self.import_key.as_ref(),
                    );
                    if ui
                        .button(tr!("IMPORT_TEMPLATE"))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        import = true;
                    }
                });
            });
            ui.separator();
            let (min, max) = BODY_HEIGHT.into_inner();
            let body = (ctx.content_rect().height() * BODY_SHARE).clamp(min, max);
            ui.allocate_ui(egui::vec2(WINDOW_WIDTH, body), |ui| {
                ui.set_min_size(egui::vec2(WINDOW_WIDTH, body));
                match self.tab {
                    Tab::Installed => self.installed_tab(ui),
                    Tab::Available => self.available(ui),
                    Tab::Repositories => self.repositories(ui),
                }
            });
            if let Some(text) = &self.download_error {
                ui.add_space(4.0);
                callout(ui, Tone::Warning, text);
            }
        });
        if import && matches!(outcome, Outcome::Open) {
            outcome = Outcome::Import;
        }
        if let Some(id) = self.export.take()
            && matches!(outcome, Outcome::Open)
        {
            outcome = Outcome::Export(id);
        }
        if let Some(id) = self.delete.take()
            && matches!(outcome, Outcome::Open)
        {
            outcome = Outcome::Delete(id);
        }
        if close || response.should_close() {
            outcome = match outcome {
                Outcome::Open => Outcome::Closed,
                other => other,
            };
        }
        outcome
    }

    /// Takes the results of the downloads that finished, and asks for a repaint while
    /// some go on.
    fn update_downloads(&mut self, ctx: &egui::Context) {
        for r in &mut self.repos {
            r.index.update();
        }
        if self.adding.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (url, handle) = self.adding.take().unwrap();
            match handle.join().unwrap_or_else(|_| Err("stopped".into())) {
                Ok(index) => {
                    self.settings.add(&url);
                    self.settings.save();
                    self.repos.push(Repo {
                        url,
                        index: Fetch::Ready(index),
                    });
                    self.new_repo.clear();
                }
                Err(e) => {
                    let text = tr!("TEMPLATE_REPOSITORY_INVALID", url = url, error = e);
                    self.add_error = Some(text);
                }
            }
        }
        for preview in self.previews.values_mut() {
            if let Preview::Loading(h) = preview
                && h.is_finished()
            {
                let Preview::Loading(h) = std::mem::replace(preview, Preview::Failed) else {
                    unreachable!()
                };
                if let Ok(Ok(template)) = h.join() {
                    *preview = Preview::Ready(template);
                }
            }
        }
        for thumb in self.thumbs.values_mut() {
            if let Thumb::Loading(h) = thumb
                && h.is_finished()
            {
                let Thumb::Loading(h) = std::mem::replace(thumb, Thumb::Failed) else {
                    unreachable!()
                };
                if let Ok(Ok(img)) = h.join() {
                    let size = [img.width() as usize, img.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let options = egui::TextureOptions::LINEAR;
                    *thumb = Thumb::Ready(ctx.load_texture("template-thumbnail", color, options));
                }
            }
        }
        let busy = self.adding.is_some()
            || self.download.is_some()
            || self
                .repos
                .iter()
                .any(|r| matches!(r.index, Fetch::Loading(_)))
            || self.thumbs.values().any(|t| matches!(t, Thumb::Loading(_)))
            || (self.previews.values()).any(|p| matches!(p, Preview::Loading(_)));
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    /// The template downloaded, to install, once its download is over.
    fn finished_download(&mut self) -> Outcome {
        if !self
            .download
            .as_ref()
            .is_some_and(|j| j.handle.is_finished())
        {
            return Outcome::Open;
        }
        match self.download.take().unwrap().join() {
            Ok(imported) => return Outcome::Install(Box::new(imported)),
            Err(e) => self.download_error = Some(e),
        }
        Outcome::Open
    }

    /// The download going on, for the app to finish once the window is closed.
    pub fn take_download(&mut self) -> Option<Job> {
        self.download.take()
    }

    /// A download started before the window was closed, still going on: shown again.
    pub fn resume_download(&mut self, job: Job) {
        self.download = Some(job);
    }

    /// The thumbnail `d`, downloaded in the background the first time it is asked for.
    fn thumb(&mut self, d: &Download) -> Shown<egui::TextureHandle> {
        let key = d.sha256.to_ascii_lowercase();
        let thumb = self.thumbs.entry(key).or_insert_with(|| {
            let d = d.clone();
            Thumb::Loading(std::thread::spawn(move || repository::thumbnail(&d)))
        });
        match thumb {
            Thumb::Loading(_) => Shown::Loading,
            Thumb::Ready(t) => Shown::Ready(t.clone()),
            Thumb::Failed => Shown::Missing,
        }
    }

    /// The repository whose templates are shown: the one picked, else the official one,
    /// else the first.
    fn source(&self) -> Option<&Repo> {
        let find = |url: &str| self.repos.iter().find(|r| r.url == url);
        find(&self.source)
            .or_else(|| find(repository::OFFICIAL))
            .or(self.repos.first())
    }

    /// The version of `entry`, of the repository at `url`, to install: the one picked
    /// if still offered, else the latest offered.
    fn picked<'a>(&self, url: &str, entry: &'a Entry) -> Option<&'a Version> {
        let offered = entry.offered();
        let key = (url.to_owned(), entry.id.clone());
        let picked = self.versions.get(&key);
        (picked.and_then(|want| offered.iter().find(|v| v.version == *want)))
            .or(offered.first())
            .copied()
    }

    /// The installed version of `entry`, of the repository at `url`: the template
    /// installed from it, else one of the same vendor and name. `None` if none is
    /// installed; `Some(None)` if one is, without a version.
    fn installed_version(&self, url: &str, entry: &Entry) -> Option<Option<String>> {
        let from_here = (self.installed.iter())
            .find(|i| (i.source.as_ref()).is_some_and(|s| s.repository == url && s.id == entry.id));
        let lower = |s: &str| s.trim().to_lowercase();
        let key = (
            lower(entry.vendor.as_deref().unwrap_or_default()),
            lower(&entry.name),
        );
        let same_name = || self.installed.iter().find(|i| i.key == key);
        from_here.or_else(same_name).map(|i| i.version.clone())
    }

    /// The Installed tab: the templates installed (provided, read-only and yours) that
    /// match the search, as cards grouped by vendor (those without one first), each with
    /// a preview of its page and elements, its origin and its version.
    fn installed_tab(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.installed_filter)
                .hint_text(tr!("FILTER_TEMPLATES_HINT"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        let filter = self.installed_filter.trim().to_lowercase();
        let mut shown: Vec<TemplateEntry> = (self.templates.iter())
            .filter(|t| {
                let vendor = t.vendor.as_deref().unwrap_or_default();
                [t.id.as_str(), &t.name, vendor]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&filter))
            })
            .cloned()
            .collect();
        if shown.is_empty() {
            callout(ui, Tone::Info, tr!("NO_INSTALLED_TEMPLATES"));
            return;
        }
        let lower = |s: Option<&str>| s.map(str::to_lowercase);
        shown.sort_by_key(|t| (lower(t.vendor.as_deref()), t.name.to_lowercase()));
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for group in
                    shown.chunk_by(|a, b| lower(a.vendor.as_deref()) == lower(b.vendor.as_deref()))
                {
                    if let Some(vendor) = &group[0].vendor {
                        ui.add_space(4.0);
                        ui.strong(vendor);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                        for t in group {
                            match self.installed_card(ui, t) {
                                Some(CardAction::Export) => self.export = Some(t.id.clone()),
                                Some(CardAction::Delete) => self.delete = Some(t.id.clone()),
                                None => {}
                            }
                        }
                    });
                }
            });
    }

    /// An installed template's card: its preview, name, origin and version (its origin
    /// told in full on hover), and Export... and Delete... at the right. Returns the one
    /// clicked.
    fn installed_card(&mut self, ui: &mut Ui, t: &TemplateEntry) -> Option<CardAction> {
        let mut action = None;
        let verified = self.verified.contains(&t.folder);
        let preview = self.preview(t);
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let hint = match t.origin {
            Origin::User => tr!("TEMPLATE_USER_HINT"),
            Origin::Installed => tr!("TEMPLATE_READ_ONLY_HINT"),
            _ => tr!("TEMPLATE_PROVIDED_HINT"),
        };
        frame.show(ui, |ui| {
            ui.set_width(CARD_WIDTH);
            ui.vertical(|ui| {
                template_preview(ui, t, preview, CARD_WIDTH);
                ui.add_space(4.0);
                // Its name after the mark of its origin, as the template list shows it.
                let mark = crate::app::origin_mark(ui, Some(t.origin));
                let name = egui::RichText::new(&t.name).strong();
                ui.add(egui::Button::new((mark, name)).frame(false).truncate())
                    .on_hover_text(hint);
                ui.horizontal(|ui| {
                    if let Some(v) = &t.version {
                        ui.weak(v);
                    }
                    if verified {
                        verified_mark(ui);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // Not one provided with the app: the app never changes those.
                        let delete = egui::Button::new(tr!("DELETE_TEMPLATE_ELLIPSIS")).small();
                        if ui
                            .add_enabled(t.can_be_deleted(), delete)
                            .on_hover_text(tr!("DELETE_TEMPLATE_HINT"))
                            .on_disabled_hover_text(tr!("PROVIDED_TEMPLATE_NOT_DELETABLE_HINT"))
                            .clicked()
                        {
                            action = Some(CardAction::Delete);
                        }
                        if ui
                            .small_button(tr!("EXPORT_TEMPLATE_ELLIPSIS"))
                            .on_hover_text(tr!("EXPORT_TEMPLATE_HINT"))
                            .clicked()
                        {
                            action = Some(CardAction::Export);
                        }
                    });
                });
            });
        });
        action
    }

    /// The geometry of `t` for its preview, read in the background the first time it is
    /// asked for.
    fn preview(&mut self, t: &TemplateEntry) -> Shown<&Template> {
        let preview = self.previews.entry(t.folder.clone()).or_insert_with(|| {
            let entry = t.clone();
            Preview::Loading(std::thread::spawn(move || crate::template::load(&entry)))
        });
        match preview {
            Preview::Loading(_) => Shown::Loading,
            Preview::Ready(template) => Shown::Ready(template),
            Preview::Failed => Shown::Missing,
        }
    }

    /// The Available tab: the templates of the repository picked.
    fn available(&mut self, ui: &mut Ui) {
        let Some(current) = self.source().map(|r| r.url.clone()) else {
            callout(ui, Tone::Info, tr!("NO_TEMPLATE_REPOSITORIES"));
            return;
        };
        ui.horizontal(|ui| {
            let repos = self.repos.iter().map(|r| (r.url.as_str(), &r.index));
            if let Some(url) = repositories::source_picker(ui, "template_source", repos, &current) {
                self.source = url;
                self.selected = None;
            }
            if self.selected.is_none() {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text(tr!("FILTER_TEMPLATES_HINT"))
                        .desired_width(f32::INFINITY),
                );
            } else if ui.button(tr!("ALL_TEMPLATES")).clicked() {
                self.selected = None;
            }
        });
        ui.add_space(4.0);
        let Some(r) = self.source() else { return };
        let index = match &r.index {
            Fetch::Loading(_) => {
                ui.spinner();
                return;
            }
            Fetch::Failed(e) => {
                let text = tr!("TEMPLATE_REPOSITORY_INVALID", url = r.url, error = e);
                callout(ui, Tone::Warning, &text);
                return;
            }
            Fetch::Ready(index) => index.clone(),
        };
        if let Some(saved) = &index.saved {
            let text = tr!("TEMPLATE_REPOSITORY_SAVED");
            repositories::saved_note(ui, saved, text, &r.url);
        }
        let selected =
            (self.selected.as_ref()).and_then(|id| index.templates.iter().find(|t| t.id == *id));
        match selected {
            Some(entry) => self.page(ui, &current, entry),
            None => self.cards(ui, &current, &index),
        }
    }

    /// The templates of `index` (at `url`) that match the search, as cards grouped by
    /// vendor (those without one first), in the order of their names.
    fn cards(&mut self, ui: &mut Ui, url: &str, index: &Index) {
        let filter = self.filter.trim().to_lowercase();
        let mut shown: Vec<&Entry> = (index.templates.iter())
            .filter(|t| !t.offered().is_empty())
            .filter(|t| {
                let vendor = t.vendor.as_deref().unwrap_or_default();
                let model = t.model.as_deref().unwrap_or_default();
                [t.id.as_str(), &t.name, vendor, model, &t.description]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&filter))
            })
            .collect();
        if shown.is_empty() {
            callout(ui, Tone::Info, tr!("NO_AVAILABLE_TEMPLATES"));
            return;
        }
        let lower = |s: Option<&str>| s.map(str::to_lowercase);
        shown.sort_by_key(|t| (lower(t.vendor.as_deref()), t.name.to_lowercase()));
        let mut open = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for group in
                    shown.chunk_by(|a, b| lower(a.vendor.as_deref()) == lower(b.vendor.as_deref()))
                {
                    if let Some(vendor) = &group[0].vendor {
                        ui.add_space(4.0);
                        ui.strong(vendor);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                        for t in group {
                            if self.card(ui, url, t).clicked() {
                                open = Some(t.id.clone());
                            }
                        }
                    });
                }
            });
        if open.is_some() {
            self.selected = open;
        }
    }

    /// A template's card: its thumbnail, name, description and latest version.
    fn card(&mut self, ui: &mut Ui, url: &str, t: &Entry) -> egui::Response {
        let version = self.picked(url, t).cloned();
        let installed = self.installed_version(url, t);
        let thumb = (version.as_ref())
            .and_then(|v| v.thumbnail.as_ref())
            .map_or(Shown::Missing, |d| self.thumb(d));
        let frame = egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(8));
        let response = frame.show(ui, |ui| {
            ui.set_width(CARD_WIDTH);
            ui.vertical(|ui| {
                picture(ui, &thumb, CARD_WIDTH);
                ui.add_space(4.0);
                ui.add(egui::Label::new(egui::RichText::new(&t.name).strong()).truncate());
                let description = egui::RichText::new(&t.description).weak();
                ui.add(egui::Label::new(description).truncate());
                ui.horizontal(|ui| {
                    if let Some(v) = &version {
                        ui.weak(&v.version);
                        if v.verified {
                            verified_mark(ui);
                        }
                    }
                    if installed.is_some() {
                        ui.weak(tr!("TEMPLATE_INSTALLED_MARK"));
                    }
                });
            });
        });
        let response = ui.interact(
            response.response.rect,
            ui.scope_id().with(&t.id),
            egui::Sense::click(),
        );
        if response.hovered() {
            let stroke = ui.visuals().widgets.hovered.bg_stroke;
            let radius = ui.visuals().widgets.hovered.corner_radius;
            (ui.painter()).rect_stroke(response.rect, radius, stroke, egui::StrokeKind::Inside);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// A template's page: its thumbnail large, what it is, the version to install, and
    /// what changed in each version.
    fn page(&mut self, ui: &mut Ui, url: &str, t: &Entry) {
        let picked = self.picked(url, t).cloned();
        let installed = self.installed_version(url, t);
        let thumb = (picked.as_ref())
            .and_then(|v| v.thumbnail.as_ref())
            .map_or(Shown::Missing, |d| self.thumb(d));
        let mut pick = None;
        let mut install = false;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    picture(ui, &thumb, LARGE_WIDTH);
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.heading(t.full_name());
                        if !t.description.is_empty() {
                            ui.label(&t.description);
                        }
                        ui.add_space(8.0);
                        egui::Grid::new("template_page")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                if let Some(model) = &t.model {
                                    ui.label(tr!("TEMPLATE_MODEL"));
                                    ui.label(model);
                                    ui.end_row();
                                }
                                ui.label(tr!("TEMPLATE_VERSION_LABEL"));
                                let shown = picked.as_ref().map(|v| v.version.clone());
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("template_version")
                                        .width(VERSION_WIDTH)
                                        .selected_text(shown.clone().unwrap_or_default())
                                        .show_ui(ui, |ui| {
                                            for v in t.offered() {
                                                let on = shown.as_deref() == Some(&v.version);
                                                if ui.selectable_label(on, &v.version).clicked() {
                                                    pick = Some(v.version.clone());
                                                }
                                            }
                                        });
                                    if picked.as_ref().is_some_and(|v| v.verified) {
                                        verified_mark(ui);
                                    }
                                });
                                ui.end_row();
                                if let Some(installed) = &installed {
                                    ui.label(tr!("TEMPLATE_INSTALLED_VERSION"));
                                    ui.label(installed.clone().unwrap_or_else(|| {
                                        tr!("TEMPLATE_VERSION_UNKNOWN").to_owned()
                                    }));
                                    ui.end_row();
                                }
                            });
                        ui.add_space(8.0);
                        if self.download.is_some() {
                            ui.spinner();
                        } else {
                            install = ui
                                .add_enabled(
                                    picked.is_some(),
                                    egui::Button::new(tr!("INSTALL_TEMPLATE")),
                                )
                                .on_hover_text(tr!("INSTALL_TEMPLATE_HINT"))
                                .clicked();
                        }
                    });
                });
                ui.add_space(12.0);
                ui.strong(tr!("TEMPLATE_VERSIONS"));
                ui.add_space(4.0);
                for v in t.offered() {
                    ui.horizontal(|ui| {
                        ui.strong(&v.version);
                        if !v.released.is_empty() {
                            ui.weak(&v.released);
                        }
                        if v.verified {
                            verified_mark(ui);
                        }
                    });
                    if !v.changes.is_empty() {
                        ui.label(&v.changes);
                    }
                    ui.add_space(4.0);
                }
            });
        if let Some(version) = pick {
            self.versions
                .insert((url.to_owned(), t.id.clone()), version);
        }
        if install && let Some(v) = picked {
            self.install(url, t, v);
        }
    }

    /// Downloads `t` at `v`, of the repository at `url`, in the background.
    fn install(&mut self, url: &str, t: &Entry, v: Version) {
        self.download_error = None;
        let (url, entry) = (url.to_owned(), t.clone());
        let handle = std::thread::spawn(move || repository::download(&url, &entry, &v));
        self.download = Some(Job {
            name: t.full_name(),
            handle,
        });
    }

    /// Adds the repository typed in, once its index is read.
    fn add_repository(&mut self) {
        let url = self.new_repo.trim().to_owned();
        self.add_error = None;
        if url.is_empty() {
            return;
        }
        if self.repos.iter().any(|r| r.url == url) {
            self.add_error = Some(tr!("REPOSITORY_ALREADY_ADDED").to_owned());
            return;
        }
        let fetch = url.clone();
        self.adding = Some((url, std::thread::spawn(move || repository::fetch(&fetch))));
    }

    /// The Repositories tab: the repositories, to add or remove.
    fn repositories(&mut self, ui: &mut Ui) {
        let texts = repositories::Texts {
            hint: tr!("TEMPLATE_REPOSITORY_URL_HINT"),
            empty: tr!("NO_TEMPLATE_REPOSITORIES"),
            name: tr!("REPOSITORY_NAME"),
            status: tr!("REPOSITORY_TEMPLATES"),
        };
        let repos: Vec<_> = (self.repos.iter())
            .map(|r| (r.url.as_str(), &r.index))
            .collect();
        let error = self.add_error.as_deref();
        let adding = self.adding.is_some();
        let action = repositories::tab(
            ui,
            "template_repositories",
            &mut self.new_repo,
            adding,
            error,
            &repos,
            &texts,
        );
        let remove = match action {
            repositories::Action::Add => {
                self.add_repository();
                None
            }
            repositories::Action::Remove(i) => Some(i),
            repositories::Action::None => None,
        };
        if let Some(i) = remove {
            // Its templates stay installed.
            let r = self.repos.remove(i);
            self.settings.remove(&r.url);
            self.settings.save();
            if self.source == r.url {
                self.selected = None;
            }
        }
    }
}

/// A thumbnail fitted, with some padding, in a page-shaped frame `width` wide; the frame
/// alone, a spinner in it while it is downloaded, empty when there is none or it can't be had.
fn picture(ui: &mut Ui, thumb: &Shown<egui::TextureHandle>, width: f32) {
    let size = egui::vec2(width, width * PICTURE_RATIO);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let visuals = ui.visuals();
    ui.painter()
        .rect_filled(rect, 3.0, visuals.extreme_bg_color);
    match thumb {
        Shown::Ready(t) => {
            let room = rect.shrink(PICTURE_PADDING);
            let fitted =
                egui::Rect::from_center_size(room.center(), fit(t.size_vec2(), room.size()));
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(t.id(), fitted, uv, egui::Color32::WHITE);
        }
        Shown::Loading => spinner(ui, rect),
        Shown::Missing => {}
    }
}

/// A spinner in the middle of `rect`.
fn spinner(ui: &mut Ui, rect: egui::Rect) {
    let spinner = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
    ui.put(spinner, egui::Spinner::new());
}

/// The preview of the installed template `t`, `width` wide in a page-shaped frame: its
/// page in white, and its elements' shapes in their colors centered on it as a project
/// places them, holes first, the outline on top (as the repository's thumbnails are
/// drawn). A spinner in the frame while `template` is read, the frame alone if it can't be.
fn template_preview(ui: &mut Ui, t: &TemplateEntry, template: Shown<&Template>, width: f32) {
    let size = egui::vec2(width, width * PICTURE_RATIO);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let template = match template {
        Shown::Ready(template) => template,
        Shown::Loading => return spinner(ui, rect),
        Shown::Missing => return,
    };
    let page = page_mm(t, template);
    let room = rect.shrink(PICTURE_PADDING);
    let fitted = fit(egui::vec2(page[0], page[1]), room.size());
    let page_rect = egui::Rect::from_center_size(room.center(), fitted);
    let scale = fitted.x / page[0].max(1.0);
    painter.rect(
        page_rect,
        0.0,
        egui::Color32::WHITE,
        egui::Stroke::new(1.0, egui::Color32::from_gray(0xd0)),
        egui::StrokeKind::Inside,
    );
    // The template centered on the page, as a project places it.
    let origin =
        page_rect.center() - egui::vec2(template.size_mm[0], template.size_mm[1]) * scale / 2.0;
    let colors = crate::ui::canvas::element_colors(template);
    let mut elements: Vec<_> = template.elements.iter().zip(colors).collect();
    elements.sort_by_key(|(e, _)| e.kind == ElementKind::Outline);
    for (e, color) in elements {
        let stroke = egui::Stroke::new(1.0, color);
        for poly in &e.polylines {
            let points: Vec<egui::Pos2> = (poly.points.iter())
                .map(|p| origin + egui::vec2(p[0], p[1]) * scale)
                .collect();
            painter.add(if poly.closed {
                egui::Shape::closed_line(points, stroke)
            } else {
                egui::Shape::line(points, stroke)
            });
        }
    }
}

/// The page of `t`, in mm, as its `template.json` sets it (A4 in landscape by default,
/// as a new project's); one as large as the template if it sets none that holds it.
fn page_mm(t: &TemplateEntry, template: &Template) -> [f32; 2] {
    let [w, h] = (t.page.size)
        .and_then(|s| s.portrait_mm())
        .or(t.page.custom_mm)
        .unwrap_or([210.0, 297.0]);
    let [w, h] = match t.page.orientation.unwrap_or_default() {
        crate::document::Orientation::Portrait => [w, h],
        crate::document::Orientation::Landscape => [h, w],
    };
    [w.max(template.size_mm[0]), h.max(template.size_mm[1])]
}

/// `image` scaled to fit in `room`, its proportions kept.
fn fit(image: egui::Vec2, room: egui::Vec2) -> egui::Vec2 {
    if image.x <= 0.0 || image.y <= 0.0 {
        return room;
    }
    image * (room.x / image.x).min(room.y / image.y)
}

/// The mark of a version printed and checked on the controller: a check and "Verified",
/// in the tip color, saying on hover what it means.
pub fn verified_mark(ui: &mut Ui) -> egui::Response {
    let color = crate::ui::tokens::tip(ui.visuals());
    let size = ui.text_style_height(&egui::TextStyle::Body);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        let p = |x: f32, y: f32| rect.min + egui::vec2(x, y) * size;
        let stroke = egui::Stroke::new(crate::ui::tokens::STROKE, color);
        (ui.painter()).line(vec![p(0.2, 0.55), p(0.42, 0.76), p(0.82, 0.28)], stroke);
        ui.label(egui::RichText::new(tr!("TEMPLATE_VERIFIED")).color(color));
    })
    .response
    .on_hover_text(tr!("TEMPLATE_VERIFIED_HINT"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::effects::repository::{listed, serve};

    /// Runs one frame of the window; returns what it gave and where each text is.
    fn frame(
        ctx: &egui::Context,
        m: &mut Manager,
        events: Vec<egui::Event>,
    ) -> (Outcome, Vec<(String, egui::Rect)>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        let mut outcome = Outcome::Open;
        let mut out = ctx.run_ui(input, |ui| outcome = m.show(ui.ctx()));
        out.textures_delta.clear();
        let texts = (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect();
        (outcome, texts)
    }

    /// A click at `pos`, over three frames; what the last gave.
    fn click(ctx: &egui::Context, m: &mut Manager, pos: egui::Pos2) -> Outcome {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, m, vec![egui::Event::PointerMoved(pos)]);
        frame(ctx, m, vec![press(true)]);
        frame(ctx, m, vec![press(false)]).0
    }

    /// Frames until `done`, or panics after a while.
    fn wait(
        ctx: &egui::Context,
        m: &mut Manager,
        mut done: impl FnMut(&Outcome, &Manager) -> bool,
    ) -> Outcome {
        for _ in 0..500 {
            let (outcome, _) = frame(ctx, m, Vec::new());
            if done(&outcome, m) {
                return outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never done");
    }

    #[test]
    fn a_thumbnail_is_fitted_in_its_frame_with_room_around_it() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let square = egui::ColorImage::filled([100, 100], egui::Color32::WHITE);
            let t = ui.ctx().load_texture("thumb", square, Default::default());
            picture(ui, &Shown::Ready(t), CARD_WIDTH);
        });
        out.textures_delta.clear();
        let frame = (out.shapes.iter())
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) => Some(r.rect),
                _ => None,
            })
            .expect("the frame");
        let image = (out.shapes.iter())
            .find_map(|c| match &c.shape {
                egui::Shape::Mesh(m) => Some(m.calc_bounds()),
                _ => None,
            })
            .expect("the thumbnail");
        // A square in a landscape frame: as high as the frame less the padding, centered.
        let high = frame.height() - 2.0 * PICTURE_PADDING;
        assert!(
            (image.height() - high).abs() < 0.01,
            "{image:?} in {frame:?}"
        );
        assert!((image.width() - high).abs() < 0.01);
        assert!((image.center() - frame.center()).length() < 0.01);
    }

    fn find(texts: &[(String, egui::Rect)], text: &str) -> Option<egui::Rect> {
        texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// Draws an installed template's preview, to look at it:
    /// `TEMPLATE_PREVIEW=out.png cargo test template_preview_image -- --ignored`.
    #[test]
    #[ignore]
    fn template_preview_image() {
        let Ok(path) = std::env::var("TEMPLATE_PREVIEW") else {
            return;
        };
        let t16 = crate::template::tests::t16();
        let template = crate::template::load(&t16).unwrap();
        crate::ui::preview::render(&path, egui::vec2(440.0, 260.0), |ui| {
            ui.horizontal(|ui| {
                template_preview(ui, &t16, Shown::Ready(&template), CARD_WIDTH);
                template_preview(ui, &t16, Shown::Loading, CARD_WIDTH);
            });
            for origin in [Origin::Provided, Origin::Installed, Origin::User] {
                let mark = crate::app::origin_mark(ui, Some(origin));
                ui.add(egui::Button::new((mark, egui::RichText::new("T16").strong())).frame(false));
            }
        });
    }

    #[test]
    fn the_installed_tab_shows_each_template_with_its_preview() {
        let mut m = Manager::with(Repositories::read_from(None));
        assert_eq!(m.tab, Tab::Installed);
        let mut mine = crate::template::tests::t16();
        mine.origin = Origin::User;
        mine.name = "My stick".into();
        let mut project = crate::template::tests::t16();
        project.origin = Origin::Project;
        project.name = "Project's own".into();
        m.set_templates(&[crate::template::tests::t16(), mine, project]);
        let ctx = egui::Context::default();
        wait(&ctx, &mut m, |_, m| {
            // Both are read from the T16's folder here.
            (m.previews.values()).all(|p| matches!(p, Preview::Ready(_))) && !m.previews.is_empty()
        });
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "Cosmox").is_some());
        assert!(find(&texts, "T16").is_some());
        assert!(find(&texts, "My stick").is_some());
        // Not the project's own copy: it isn't installed.
        assert!(find(&texts, "Project's own").is_none());
        // Delete... asks the app to delete the user's; the provided one's does nothing.
        let deletes: Vec<_> = (texts.iter())
            .filter(|(t, _)| t == tr!("DELETE_TEMPLATE_ELLIPSIS"))
            .map(|(_, r)| *r)
            .collect();
        assert_eq!(deletes.len(), 2, "one on each card");
        let outcomes: Vec<_> = (deletes.iter())
            .map(|r| click(&ctx, &mut m, r.center()))
            .collect();
        let asked = (outcomes.iter())
            .filter(|o| matches!(o, Outcome::Delete(id) if id == "cosmox - T16"))
            .count();
        assert_eq!(asked, 1, "only the user's");
        // Export... asks the app to export it.
        let export = find(&texts, tr!("EXPORT_TEMPLATE_ELLIPSIS")).unwrap();
        assert!(
            matches!(click(&ctx, &mut m, export.center()), Outcome::Export(id) if id == "cosmox - T16")
        );
        // The search leaves out what doesn't match.
        m.installed_filter = "stick".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "T16").is_none());
        assert!(find(&texts, "My stick").is_some());
    }

    #[test]
    fn a_missing_picture_leaves_its_frame_empty() {
        let ctx = egui::Context::default();
        let t16 = crate::template::tests::t16();
        let count = |shown: bool, preview: bool| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| match (shown, preview) {
                (true, true) => template_preview(ui, &t16, Shown::Loading, CARD_WIDTH),
                (false, true) => template_preview(ui, &t16, Shown::Missing, CARD_WIDTH),
                (true, false) => picture(ui, &Shown::Loading, CARD_WIDTH),
                (false, false) => picture(ui, &Shown::Missing, CARD_WIDTH),
            });
            out.textures_delta.clear();
            out.shapes.len()
        };
        // The frame alone, without the spinner that says it is coming.
        assert!(count(false, true) < count(true, true));
        assert!(count(false, false) < count(true, false));
    }

    #[test]
    fn templates_are_shown_as_cards_opened_and_installed() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-manager-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip = dir.join("t16.zip");
        crate::template::archive::export(&crate::template::tests::t16(), &zip).unwrap();
        let zip = std::fs::read(&zip).unwrap();
        let d = listed(String::new(), &zip);
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": "T16", "vendor": "Cosmox",
                "description": "16-button arcade controller",
                "versions": [{"version": "1.0", "changes": "First release", "verified": true,
                    "file": {"url": "t16.zip", "sha256": d.sha256, "size": d.size}}]}]
        });
        let base = serve(vec![
            ("templates.json", index.to_string().into_bytes()),
            ("t16.zip", zip),
        ]);
        let url = format!("{base}templates.json");
        let mut settings = Repositories::read_from(Some(dir.join("repos.json")));
        settings.remove(repository::OFFICIAL);
        let mut m = Manager::with(settings);
        m.tab = Tab::Available;
        m.repos.push(Repo {
            index: Fetch::start(&url),
            url: url.clone(),
        });
        // One of the user's (an editable copy) isn't the repository's: not installed.
        let mut mine = crate::template::tests::t16();
        mine.origin = Origin::User;
        m.set_templates(&[mine]);
        assert!(m.installed.is_empty());
        // The T16 installed already, by its vendor and name.
        m.set_templates(&[crate::template::tests::t16()]);
        let ctx = egui::Context::default();
        wait(&ctx, &mut m, |_, m| {
            matches!(m.repos[0].index, Fetch::Ready(_))
        });
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        // Import template... at the top asks for a zip.
        let import = find(&texts, tr!("IMPORT_TEMPLATE")).unwrap();
        assert!(matches!(
            click(&ctx, &mut m, import.center()),
            Outcome::Import
        ));
        assert!(find(&texts, "Cosmox").is_some());
        assert!(find(&texts, tr!("TEMPLATE_INSTALLED_MARK")).is_some());
        // The version is verified: the card says so.
        assert!(find(&texts, tr!("TEMPLATE_VERIFIED")).is_some());
        // Searching for something else hides it.
        m.filter = "nothing like it".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "T16").is_none());
        m.filter = "arcade".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let card = find(&texts, "T16").unwrap();
        click(&ctx, &mut m, card.center());
        assert_eq!(m.selected.as_deref(), Some("cosmox-t16"));
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "Cosmox - T16").is_some());
        assert!(find(&texts, "First release").is_some());
        let install = find(&texts, tr!("INSTALL_TEMPLATE")).unwrap();
        click(&ctx, &mut m, install.center());
        // Closing the window hands the download to the app; opening it again gives it back.
        let job = m.take_download().expect("not downloading");
        assert!(m.take_download().is_none());
        m.resume_download(job);
        let outcome = wait(&ctx, &mut m, |o, m| {
            !matches!(o, Outcome::Open) || m.download_error.is_some()
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(m.download_error.is_none(), "{:?}", m.download_error);
        let Outcome::Install(imported) = outcome else {
            panic!("not installed")
        };
        assert_eq!(imported.id, "cosmox-t16");
        let source = imported.source.unwrap();
        assert_eq!(source.repository, url);
        assert!(source.verified);
    }
    #[test]
    fn the_repositories_tab_lines_up_its_remove_buttons() {
        let index = serde_json::json!({"format": 1, "name": "Local", "templates": []});
        let base = serve(vec![("templates.json", index.to_string().into_bytes())]);
        let ok = format!("{base}templates.json");
        let bad = format!("{base}gone.json");
        let mut m = Manager::with(Repositories::read_from(None));
        m.repos.clear();
        m.tab = Tab::Repositories;
        for url in [bad, ok] {
            m.repos.push(Repo {
                index: Fetch::start(&url),
                url,
            });
        }
        let ctx = egui::Context::default();
        wait(&ctx, &mut m, |_, m| {
            m.repos
                .iter()
                .all(|r| !matches!(r.index, Fetch::Loading(_)))
        });
        let mut first = None;
        for _ in 0..4 {
            let (_, texts) = frame(&ctx, &mut m, Vec::new());
            let removes: Vec<_> = (texts.iter())
                .filter(|(t, _)| t == tr!("REMOVE_REPOSITORY"))
                .map(|(_, r)| r.left())
                .collect();
            assert_eq!(removes.len(), 2);
            assert_eq!(removes[0], removes[1]);
            let failed = find(&texts, tr!("REPOSITORY_STATUS_FAILED")).unwrap();
            assert!(failed.right() < removes[0]);
            // The same place from one frame to the next.
            assert_eq!(*first.get_or_insert(removes[0]), removes[0]);
        }
    }

    #[test]
    fn repositories_are_added_once_refused_when_unreadable_and_removed() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-repos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index = serde_json::json!({"format": 1, "name": "Local", "templates": []});
        let base = serve(vec![("templates.json", index.to_string().into_bytes())]);
        let ok = format!("{base}templates.json");
        let file = dir.join("repos.json");
        let mut settings = Repositories::read_from(Some(file.clone()));
        settings.remove(repository::OFFICIAL);
        let mut m = Manager::with(settings);
        m.repos.clear();
        m.tab = Tab::Repositories;
        let ctx = egui::Context::default();
        // The first frame only sizes the window.
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATE_REPOSITORIES")).is_some());
        // Add reads the index first, then keeps the repository, saved.
        let add = find(&texts, tr!("ADD_REPOSITORY")).unwrap();
        m.new_repo = format!(" {ok} ");
        click(&ctx, &mut m, add.center());
        wait(&ctx, &mut m, |_, m| m.adding.is_none());
        assert_eq!(m.repos.len(), 1);
        assert!(m.new_repo.is_empty() && m.add_error.is_none());
        assert!(std::fs::read_to_string(&file).unwrap().contains(&ok));
        // The same one again is refused at once.
        m.new_repo = ok.clone();
        click(&ctx, &mut m, add.center());
        assert_eq!(
            m.add_error.as_deref(),
            Some(tr!("REPOSITORY_ALREADY_ADDED"))
        );
        assert!(m.adding.is_none());
        // One whose index can't be read isn't kept.
        m.new_repo = format!("{base}gone.json");
        click(&ctx, &mut m, add.center());
        wait(&ctx, &mut m, |_, m| m.adding.is_none());
        assert_eq!(m.repos.len(), 1);
        assert!(m.add_error.is_some());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, m.add_error.as_deref().unwrap()).is_some());
        // Remove forgets it, and the template shown from it.
        m.source = ok.clone();
        m.selected = Some("cosmox-t16".into());
        let remove = find(&texts, tr!("REMOVE_REPOSITORY")).unwrap();
        click(&ctx, &mut m, remove.center());
        assert!(m.repos.is_empty() && m.selected.is_none());
        assert!(!std::fs::read_to_string(&file).unwrap().contains(&ok));
        // The other tabs say what they lack.
        m.tab = Tab::Available;
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATE_REPOSITORIES")).is_some());
        m.tab = Tab::Installed;
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_INSTALLED_TEMPLATES")).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
