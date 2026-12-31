//! The template manager (Tools > Templates > Manage templates...). Its Available tab shows
//! the templates of a repository (the official one until removed, and those the user
//! added) as cards. Its My templates tab shows the user's own: those made here, imported or
//! installed from a repository, as cards with a preview drawn from each, the problems the
//! template check finds, and buttons to edit, show, export, delete each, compare it with a
//! version of the repository it comes from and push it to a local template repository
//! (`template::upload`). Both tabs show their cards as many to a
//! row as the window's width
//! allows, the latest first, with a
//! search box and Vendor and Model fields; selecting an available one shows it large
//! with its versions, to install. Installing downloads its zip and hands it to the app,
//! which imports it as a zip the user picked (asking first when it is installed already).
//! New project opens it to choose the project's template (`Manager::to_choose`), and so
//! does the Template panel of a project without one, from either tab: one downloaded for it
//! isn't installed.
//! Repositories are added and removed in Preferences (`ui::repositories::Editor`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::SystemTime;

use egui::Ui;

use crate::app::dialog;
use crate::i18n::tr;
use crate::render::effects::repository::Download;
use crate::render::effects::repository::version_parts;
use crate::template::archive::Imported;
use crate::template::check::Severity;
use crate::template::repository::{self, Entry, Index, Repositories, Version};
use crate::template::upload::{self, Target};
use crate::template::{ElementKind, Origin, Template, TemplateEntry};
use crate::ui::callout::{Tone, callout};
use crate::ui::layers::Tool;
use crate::ui::repositories;
use crate::ui::suggest::suggest_field;
use crate::ui::tokens::{
    BLOCK_GAP, DIALOG_MARGIN, DIALOG_ROW_GAP, HEADER_GAP, TABLE_COLUMN_GAP, TEXT_GAP,
};

/// Width of the window until resized, as a share of the app's window, within these
/// bounds.
const WINDOW_SHARE: f32 = 0.7;
const WINDOW_WIDTH: std::ops::RangeInclusive<f32> = 640.0..=1280.0;
/// Height of the tabs' contents until resized, as a share of the app's window, within
/// these bounds.
const BODY_SHARE: f32 = 0.65;
const BODY_HEIGHT: std::ops::RangeInclusive<f32> = 320.0..=720.0;
/// The smallest the window can be resized to: two cards wide, and its contents this high.
const MIN_WIDTH: f32 = 460.0;
const MIN_BODY: f32 = 240.0;
/// Room the window always leaves around it in the app's window; the height of what is
/// above and below its tabs' contents (title, tabs, margins), at most.
const WINDOW_ROOM: f32 = 16.0;
const CHROME_HEIGHT: f32 = 160.0 + HEADER_GAP;
/// The side of the resize grip, in the window's bottom right corner.
const GRIP: f32 = 12.0;
/// Where the size the window was resized to, and how far it was moved from the middle of
/// the app's window, are kept in the app's memory (saved with it).
const SIZE_KEY: &str = "template_manager_size";
const OFFSET_KEY: &str = "template_manager_offset";
/// Width of the drop-down of versions.
const VERSION_WIDTH: f32 = 130.0;
/// Width inside a card, for the tests that draw one alone.
#[cfg_attr(not(test), allow(dead_code))]
const CARD_WIDTH: f32 = 196.0;
/// The narrowest a card gets, frame included: as many as fit at this width go in a row,
/// widened to fill it (four in a window 860 points wide). With this much space between
/// them.
const CARD_MIN_WIDTH: f32 = 200.0;
const CARD_GAP: f32 = 10.0;
/// A card's inner margin.
const CARD_MARGIN: f32 = 8.0;
/// The width of the border of the card of the template the project uses.
const IN_USE_STROKE: f32 = 2.0;
/// Width of the Vendor and Model fields above the cards, and the narrowest the search
/// field beside them gets.
const PICK_WIDTH: f32 = 140.0;
const MIN_SEARCH_WIDTH: f32 = 120.0;
const LARGE_WIDTH: f32 = 400.0;
/// Height of a picture for its width: an A4 page in landscape, as most templates are.
const PICTURE_RATIO: f32 = 210.0 / 297.0;
/// Room left around a thumbnail or a preview inside its frame.
const PICTURE_PADDING: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Available,
    Mine,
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
pub(crate) enum Shown<T> {
    Loading,
    Ready(T),
    Missing,
}

enum Thumb {
    Loading(JoinHandle<Result<image::RgbaImage, String>>),
    Ready(egui::TextureHandle),
    Failed,
}

/// An installed template, as the Available tab tells whether a template is installed.
#[derive(Clone, Debug)]
struct Installed {
    /// Its vendor and name, lowercase.
    key: (String, String),
    version: Option<String>,
    origin: Origin,
    /// The template of a repository it is a version of (see `archive::repository_id`).
    of: Option<(String, String)>,
    /// The template itself, to preview it.
    template: TemplateEntry,
}

/// A template of a repository at a version: the repository's address, and both.
type Offered = (String, Entry, Version);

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
        result.map_err(|e| tr!("TEMPLATE_DOWNLOAD_FAILED", template = self.name, error = e))
    }
}

/// The question asked before comparing one of the user's templates with the repository's
/// (see `Manager::ask_compare`): with which version.
struct CompareDialog {
    /// The template's folder, and its name and version, as shown.
    folder: String,
    name: String,
    /// The repository's address, the template there, and the version picked.
    url: String,
    entry: Entry,
    version: String,
    /// That version being downloaded, once Compare is clicked.
    job: Option<Job>,
    /// Why it couldn't be, as shown.
    error: Option<String>,
}

/// The question asked before pushing a template (see `Manager::ask_push`): where to, and
/// as which id.
struct PushDialog {
    /// The template's folder.
    folder: String,
    /// The repositories to pick from, and the one picked.
    targets: Vec<Target>,
    target: usize,
    /// The id typed, or the source's when `fixed`.
    id: String,
    fixed: bool,
    /// The user said this is a version of the template the repository picked has as `id`:
    /// to say again for another repository or id.
    version_of: bool,
}

/// A push over the same or a later version, or one that can't be read, asked about first (see
/// `Manager::ask_replace`).
pub struct Replace {
    /// The template's folder name, the repository, and the id there.
    pub folder: String,
    pub target: Target,
    pub id: String,
    /// That becomes its source once pushed (see `Outcome::PushTo`).
    pub record: bool,
    /// The repository's version (`None`: it can't be read), and the one pushed.
    pub theirs: Option<String>,
    pub yours: String,
}

impl Replace {
    /// What the push would replace, said in the question.
    pub fn text(&self) -> String {
        match &self.theirs {
            Some(theirs) => tr!(
                "PUSH_TEMPLATE_NOT_NEWER",
                id = self.id,
                theirs = theirs,
                yours = self.yours
            ),
            None => tr!(
                "PUSH_TEMPLATE_VERSION_UNKNOWN",
                id = self.id,
                yours = self.yours
            ),
        }
    }
}

/// Width of the push dialog's fields, and the narrowest the dialog gets: its messages,
/// shown as the id is typed, don't resize it.
const PUSH_FIELD_WIDTH: f32 = 260.0;
const PUSH_WIDTH: f32 = 350.0;

/// What the window is open to choose a template for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceFor {
    /// A new project, created with it.
    NewProject,
    /// The project open, which has none.
    OpenProject,
}

impl ChoiceFor {
    /// The window's title.
    fn title(self) -> &'static str {
        match self {
            Self::NewProject => tr!("CHOOSE_TEMPLATE_TITLE"),
            Self::OpenProject => tr!("CHOOSE_PROJECT_TEMPLATE_TITLE"),
        }
    }

    /// The button choosing a template.
    fn button(self, ui: &mut Ui, enabled: bool) -> egui::Response {
        let (text, hint) = match self {
            Self::NewProject => (tr!("CREATE_PROJECT"), tr!("CREATE_PROJECT_HINT")),
            Self::OpenProject => (tr!("USE_TEMPLATE"), tr!("USE_TEMPLATE_HINT")),
        };
        ui.add_enabled(enabled, egui::Button::new(text))
            .on_hover_text(hint)
    }
}

/// The open window.
pub struct Manager {
    tab: Tab,
    /// Opened to choose a project's template: Create project, or Use template, takes the
    /// place of what the window does with a template, and one downloaded isn't installed.
    choosing: Option<ChoiceFor>,
    /// While choosing during the artwork tour: the tour's template, alone in the Available
    /// tab.
    tour_template: Option<TemplateEntry>,
    settings: Repositories,
    repos: Vec<Repo>,
    /// The address of the repository whose templates are shown, if picked.
    source: String,
    /// What the templates shown must contain.
    filter: String,
    /// The vendor and model the templates shown must have, if typed.
    vendor: String,
    model: String,
    /// The template whose page is shown, by id, in the repository shown.
    selected: Option<String>,
    /// The version picked on a template's page, by repository address and template id: one
    /// offered, or one installed that isn't (see `picked_install`); the latest that works
    /// here if none is.
    versions: BTreeMap<(String, String), String>,
    /// The thumbnails, by SHA-256.
    thumbs: HashMap<String, Thumb>,
    download: Option<Job>,
    /// Why installing a template, or creating a project with it, failed, as shown.
    download_error: Option<String>,
    /// The template whose download failed, for Retry.
    failed_download: Option<Offered>,
    /// The one being downloaded.
    downloading: Option<Offered>,
    /// Import template... was clicked under an error.
    import_clicked: bool,
    installed: Vec<Installed>,
    /// The user's templates, for the My templates tab.
    templates: Vec<TemplateEntry>,
    /// What the My templates tab's templates must contain, and the vendor and model they
    /// must have, if typed.
    mine_filter: String,
    mine_vendor: String,
    mine_model: String,
    /// When each installed template was last installed, updated or saved, by folder (see
    /// `changed`), read when they are listed: the latest are shown first.
    changed: HashMap<PathBuf, SystemTime>,
    /// The previews of the installed templates, by folder, read in the background the
    /// first time they are shown.
    previews: HashMap<std::path::PathBuf, Preview>,
    /// The folders of the installed templates whose version is verified (see
    /// `TemplateEntry::verified`), read when they are listed.
    verified: std::collections::HashSet<std::path::PathBuf>,
    /// Which template of which repository each installed template is a version of, by
    /// folder (see `archive::repository_id`), read when they are listed: those of the same
    /// one share a card.
    ids: HashMap<PathBuf, (String, String)>,
    /// The button clicked on an installed template's card, with the template's folder.
    card: Option<(CardAction, String)>,
    /// The local repositories that take pushes (see `upload::targets`), and the
    /// background job asking for them again.
    push_targets: Vec<Target>,
    probing: Option<JoinHandle<Vec<Target>>>,
    /// The repositories `probing` asks: asked again after it if they changed meanwhile.
    probed: Vec<String>,
    push_dialog: Option<PushDialog>,
    replace: Option<Replace>,
    compare: Option<CompareDialog>,
    /// The push the dialog asked for, until a frame with no other outcome gives it.
    pending_push: Option<Outcome>,
    /// The template being pushed, by folder: its card shows a spinner, and no other
    /// push starts.
    pub pushing: Option<String>,
    /// The shortcuts of Import template... and New template, shown in their buttons'
    /// tooltips.
    pub import_key: Option<String>,
    pub new_key: Option<String>,
    /// The template the open project uses, by folder: its card's border is in the
    /// selection color.
    pub in_use: Option<String>,
    /// Where each card's buttons were drawn last, with the template's folder: for the
    /// tests, as the icons have no text to find them by.
    #[cfg_attr(not(test), allow(dead_code))]
    card_buttons: Vec<(String, CardAction, egui::Rect)>,
    /// Where the resize grip was drawn last, for the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    grip: egui::Rect,
    /// Where the Available tab's refresh button was drawn last, for the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    refresh_button: egui::Rect,
}

/// A button of an installed template's card.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CardAction {
    Edit,
    Compare,
    OpenFolder,
    Export,
    Push,
    Delete,
    /// The project's template, while choosing it.
    Choose,
}

/// What became of the window this frame.
pub enum Outcome {
    Open,
    Closed,
    /// Install this template, downloaded and checked; the window stays open.
    Install(Box<Imported>),
    /// The project's template is the installed one of this folder: the window was opened to
    /// choose it (`Manager::to_choose`), and closes once the project has it.
    Choose(String),
    /// The same, with this template, downloaded and checked, not installed.
    ChooseDownloaded(Box<Imported>),
    /// Import a template from a zip file (as Import template... does); the window stays
    /// open.
    Import,
    /// Start a new template in the template editor (as New template does); the window
    /// closes.
    New,
    /// Edit the user's template of this folder in the template editor; the window closes.
    Edit(String),
    /// Show the installed template of this folder in the file manager; the window stays
    /// open.
    OpenFolder(String),
    /// Export the installed template of this folder into a zip file; the window stays
    /// open.
    Export(String),
    /// Delete the installed template of this folder, once the user confirms; the window
    /// stays open.
    Delete(String),
    /// Compare the user's template of this folder with the repository's version downloaded
    /// (not installed); the window stays open, hidden meanwhile.
    Compare(String, Box<Imported>),
    /// Push the user's template of this folder to a local template repository: at once
    /// to its source, else after asking where (`Manager::ask_push`); the window stays
    /// open.
    Push(String),
    /// Push the user's template of `folder` to `target` as `id`, as the push dialog
    /// asked; `record`: that target and id become its source once pushed, if it has none;
    /// `replace`: also over the same or a later version, else asked first.
    PushTo {
        folder: String,
        target: Box<Target>,
        id: String,
        record: bool,
        replace: bool,
    },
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
        m.probe();
        m
    }

    /// The window to choose the template of a project. With `tour`, the artwork tour's
    /// template, it is alone in the Available tab, and no repository is read.
    pub fn to_choose(
        templates: &[TemplateEntry],
        choice: ChoiceFor,
        tour: Option<TemplateEntry>,
    ) -> Self {
        let mut m = if tour.is_some() {
            let mut m = Self::with(Repositories::default());
            m.set_templates(templates);
            m
        } else {
            Self::new(templates)
        };
        m.choosing = Some(choice);
        m.tour_template = tour;
        m
    }

    /// What it was opened to choose the template of, if it was.
    pub fn choosing(&self) -> Option<ChoiceFor> {
        self.choosing
    }

    /// Shows `error` under the tabs: why the template chosen can't be used.
    pub fn show_error(&mut self, error: String) {
        self.download_error = Some(error);
        self.failed_download = None;
    }

    /// Shows the My templates tab, for a template just added there.
    pub fn show_mine(&mut self) {
        self.tab = Tab::Mine;
    }

    /// The window with these repositories, none downloaded.
    fn with(settings: Repositories) -> Self {
        Self {
            tab: Tab::Available,
            choosing: None,
            tour_template: None,
            settings,
            repos: Vec::new(),
            source: String::new(),
            filter: String::new(),
            vendor: String::new(),
            model: String::new(),
            selected: None,
            versions: BTreeMap::new(),
            thumbs: HashMap::new(),
            download: None,
            download_error: None,
            failed_download: None,
            downloading: None,
            import_clicked: false,
            installed: Vec::new(),
            templates: Vec::new(),
            mine_filter: String::new(),
            mine_vendor: String::new(),
            mine_model: String::new(),
            changed: HashMap::new(),
            previews: HashMap::new(),
            verified: Default::default(),
            ids: HashMap::new(),
            card: None,
            push_targets: Vec::new(),
            probing: None,
            probed: Vec::new(),
            push_dialog: None,
            replace: None,
            compare: None,
            pending_push: None,
            pushing: None,
            import_key: None,
            new_key: None,
            in_use: None,
            card_buttons: Vec::new(),
            grip: egui::Rect::NOTHING,
            refresh_button: egui::Rect::NOTHING,
        }
    }

    /// The templates installed, listed again: the user's for the My templates tab, all of
    /// them for the Available tab to tell which are installed.
    pub fn set_templates(&mut self, templates: &[TemplateEntry]) {
        // Listed again: the previews of those whose files changed (or that are gone) are
        // read again; the others are kept.
        self.templates = (templates.iter())
            .filter(|t| t.origin == Origin::User)
            .cloned()
            .collect();
        let changed: HashMap<PathBuf, SystemTime> = (self.templates.iter())
            .filter_map(|t| Some((t.folder.clone(), changed(&t.folder)?)))
            .collect();
        let old = std::mem::take(&mut self.changed);
        (self.previews).retain(|folder, _| {
            changed
                .get(folder)
                .is_some_and(|now| old.get(folder) == Some(now))
        });
        self.changed = changed;
        self.verified = (self.templates.iter())
            .filter(|t| t.verified())
            .map(|t| t.folder.clone())
            .collect();
        self.read_ids();
        self.set_installed(templates);
    }

    /// Reads which template of a repository each installed one is a version of.
    fn read_ids(&mut self) {
        self.ids = (self.templates.iter())
            .filter_map(|t| {
                let of = crate::template::archive::repository_id(t)?;
                Some((t.folder.clone(), of))
            })
            .collect();
    }

    /// The templates installed, for the Available tab to tell which are.
    fn set_installed(&mut self, templates: &[TemplateEntry]) {
        let lower = |s: &str| s.trim().to_lowercase();
        self.installed = (templates.iter())
            .filter(|t| t.origin != Origin::Project)
            .map(|t| Installed {
                key: (
                    lower(t.vendor.as_deref().unwrap_or_default()),
                    lower(&t.name),
                ),
                version: t.version.clone(),
                origin: t.origin,
                of: crate::template::archive::repository_id(t),
                template: t.clone(),
            })
            .collect();
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let mut close = false;
        self.update_downloads(ctx);
        let mut outcome = self.finished_download();
        let mut import = false;
        let mut new = false;
        self.card_buttons.clear();
        let [width, body] = window_size(ctx, SIZE_KEY);
        let offset_id = egui::Id::unique(OFFSET_KEY);
        let offset = ctx
            .data_mut(|d| d.get_persisted::<egui::Vec2>(offset_id))
            .unwrap_or_default();
        let mut modal = dialog(ctx, "templates");
        modal.area = modal.area.anchor(egui::Align2::CENTER_CENTER, offset);
        let mut moved = offset;
        let response = modal.show(ctx, |ui| {
            ui.set_width(width);
            let title = (self.choosing).map_or(tr!("TEMPLATES_TITLE"), ChoiceFor::title);
            close = repositories::title_bar(ui, title);
            moved = move_by_title(ui, offset);
            ui.add_space(TEXT_GAP);
            ui.horizontal(|ui| {
                let available = tr!("TEMPLATES_AVAILABLE_TAB");
                ui.selectable_value(&mut self.tab, Tab::Available, available);
                let mine = tr!("MY_TEMPLATES_TAB");
                ui.selectable_value(&mut self.tab, Tab::Mine, mine);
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
                    let hint = crate::ui::shortcuts::with_key(
                        tr!("NEW_TEMPLATE_HINT"),
                        self.new_key.as_ref(),
                    );
                    // Not while a project is being made: it would leave it for the template
                    // editor.
                    if self.choosing.is_none()
                        && ui.button(tr!("NEW_TEMPLATE")).on_hover_text(hint).clicked()
                    {
                        new = true;
                    }
                });
            });
            repositories::header_line(ui);
            let shown = ui.allocate_ui(egui::vec2(width, body), |ui| {
                ui.set_min_size(egui::vec2(width, body));
                match self.tab {
                    Tab::Mine => self.mine_tab(ui),
                    Tab::Available => self.available(ui),
                }
            });
            // The guided tour's step about the Available tab points at it, and tells about
            // the other tab while it is shown.
            let anchor = match self.tab {
                Tab::Available => crate::ui::tour::Anchor::AvailableTemplates,
                Tab::Mine => crate::ui::tour::Anchor::MyTemplates,
            };
            crate::ui::tour::mark_on(ctx, anchor, shown.response.rect, ui.layer_id());
            if let Some(text) = &self.download_error {
                ui.add_space(BLOCK_GAP);
                callout(ui, Tone::Warning, text);
                if let Some((url, entry, version)) = self.failed_download.clone()
                    && self.retry_or_import(ui)
                {
                    self.install(&url, &entry, version);
                }
            }
            import |= std::mem::take(&mut self.import_clicked);
            self.grip = resize_grip(ui, [width, body], SIZE_KEY);
        });
        // Above the window: shown after it.
        if let Some(push) = self.push_dialog(ctx).or_else(|| self.replace_dialog(ctx)) {
            self.pending_push = Some(push);
        }
        keep_inside(ctx, response.response.rect, [offset, moved], offset_id);
        if import && matches!(outcome, Outcome::Open) {
            outcome = Outcome::Import;
        }
        if new && matches!(outcome, Outcome::Open) {
            outcome = Outcome::New;
        }
        // Beside another outcome (a download that ended), the push waits for the next frame.
        if matches!(outcome, Outcome::Open) {
            if let Some(push) = self.pending_push.take() {
                outcome = push;
            }
        } else if self.pending_push.is_some() {
            ctx.request_repaint();
        }
        // The same for a comparison whose download is over.
        let free = matches!(outcome, Outcome::Open);
        if let Some(compare) = self.compare_dialog(ctx, free) {
            outcome = compare;
        }
        if let Some((action, id)) = self.card.take()
            && matches!(outcome, Outcome::Open)
        {
            outcome = match action {
                CardAction::Edit => Outcome::Edit(id),
                CardAction::Compare => {
                    self.ask_compare(&id);
                    Outcome::Open
                }
                CardAction::OpenFolder => Outcome::OpenFolder(id),
                CardAction::Export => Outcome::Export(id),
                CardAction::Push => Outcome::Push(id),
                CardAction::Delete => Outcome::Delete(id),
                CardAction::Choose => Outcome::Choose(id),
            };
        }
        // A click beside the window (on the menu bar, say) doesn't give up a choice under way.
        let beside = self.choosing.is_some() && response.backdrop_response.clicked();
        if close || (response.should_close() && !beside) {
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
        if self.probing.as_ref().is_some_and(|h| h.is_finished()) {
            let found = self.probing.take().unwrap().join();
            self.push_targets = found.unwrap_or_default();
            // A repository added or removed meanwhile: asked again.
            let repos = &self.repos;
            (self.push_targets).retain(|t| repos.iter().any(|r| r.url == t.index_url));
            if !self.probed.iter().eq(self.repos.iter().map(|r| &r.url)) {
                self.probe();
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
        let busy = self.download.is_some()
            || self.compare.as_ref().is_some_and(|d| d.job.is_some())
            || self.probing.is_some()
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
        let downloaded = self.downloading.take();
        match self.download.take().unwrap().join() {
            Ok(imported) if self.choosing.is_some() => {
                return Outcome::ChooseDownloaded(Box::new(imported));
            }
            Ok(imported) => return Outcome::Install(Box::new(imported)),
            Err(e) => {
                self.download_error = Some(e);
                self.failed_download = downloaded;
            }
        }
        Outcome::Open
    }

    /// Under an error of a download: Retry, and Import template..., which needs no network.
    /// Returns whether Retry was clicked.
    fn retry_or_import(&mut self, ui: &mut Ui) -> bool {
        ui.add_space(TEXT_GAP);
        ui.horizontal(|ui| {
            let retry = ui.button(tr!("RETRY_DOWNLOAD")).clicked();
            let import = ui.button(tr!("IMPORT_TEMPLATE"));
            self.import_clicked |= import.on_hover_text(tr!("IMPORT_TEMPLATE_HINT")).clicked();
            retry
        })
        .inner
    }

    /// The repositories were changed in Preferences, over this window: lists those of now.
    pub fn repositories_changed(&mut self) {
        self.settings.reload();
        let urls = self.settings.list();
        self.repos.retain(|r| urls.contains(&r.url));
        for url in urls {
            if !self.repos.iter().any(|r| r.url == url) {
                self.repos.push(Repo {
                    index: Fetch::start(&url),
                    url,
                });
            }
        }
        if !self.source.is_empty() && !self.repos.iter().any(|r| r.url == self.source) {
            self.selected = None;
        }
        // One removed is no push target any more; its server may still be one by its other
        // name, and one added may be one.
        let repos = &self.repos;
        (self.push_targets).retain(|t| repos.iter().any(|r| r.url == t.index_url));
        self.probe();
    }

    /// Asks in the background which of the repositories are local ones that take pushes
    /// (see `upload::targets`), unless it is being asked already.
    fn probe(&mut self) {
        if self.probing.is_some() {
            return;
        }
        let urls: Vec<String> = self.repos.iter().map(|r| r.url.clone()).collect();
        self.probed = urls.clone();
        self.probing = Some(std::thread::spawn(move || upload::targets(&urls)));
    }

    /// The local repositories that take pushes, as last asked.
    pub fn push_targets(&self) -> &[Target] {
        &self.push_targets
    }

    /// Asks where to push the user's template of `folder`: to one of `targets`, as `id`
    /// (its source's, which can't be changed) or else as the id typed in, suggested from
    /// its vendor and name.
    pub fn ask_push(&mut self, folder: String, targets: Vec<Target>, id: Option<String>) {
        let fixed = id.is_some();
        let id = id.unwrap_or_else(|| {
            (self.templates.iter().find(|t| t.id == folder))
                .map(|t| upload::suggested_id(t.vendor.as_deref(), &t.name))
                .unwrap_or_default()
        });
        self.push_dialog = Some(PushDialog {
            folder,
            targets,
            target: 0,
            id,
            fixed,
            version_of: false,
        });
    }

    /// Asks whether to push over the same or a later version of the template, or one that
    /// can't be read.
    pub fn ask_replace(&mut self, push: Replace) {
        self.replace = Some(push);
    }

    /// The question of [Self::ask_replace], while open. Returns the push agreed to.
    fn replace_dialog(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        let r = self.replace.as_ref()?;
        let response = dialog(ctx, "push_template_replace").show(ctx, |ui| {
            ui.set_max_width(PUSH_WIDTH);
            ui.strong(match &r.theirs {
                Some(theirs) => tr!("PUSH_TEMPLATE_REPLACE_TITLE", theirs = theirs),
                None => tr!("PUSH_TEMPLATE_REPLACE_UNKNOWN_TITLE", id = r.id),
            });
            ui.add_space(TEXT_GAP);
            callout(ui, Tone::Warning, &r.text());
            crate::app::dialog_buttons(ui, tr!("PUSH_TEMPLATE_REPLACE"), true)
        });
        let (replace, cancel) = response.inner;
        if replace {
            let r = self.replace.take()?;
            return Some(Outcome::PushTo {
                folder: r.folder,
                target: Box::new(r.target),
                id: r.id,
                record: r.record,
                replace: true,
            });
        }
        if cancel || response.should_close() {
            self.replace = None;
        }
        None
    }

    /// The template of a repository that the user's template `t` is a version of, with that
    /// repository's address, when it can be compared with it: the repository is listed and
    /// offers a version. A local one stands in for the one it is published as, when that one
    /// isn't listed or doesn't have the template yet.
    fn in_repository(&self, t: &TemplateEntry) -> Option<(&str, &Entry)> {
        let (repository, id) = self.ids.get(&t.folder)?;
        let local = |url: &str| {
            (self.push_targets.iter()).any(|p| p.published == *repository && p.index_url == url)
        };
        let find = |wanted: &dyn Fn(&str) -> bool| {
            self.repos.iter().filter(|r| wanted(&r.url)).find_map(|r| {
                let Fetch::Ready(index) = &r.index else {
                    return None;
                };
                (index.templates.iter())
                    .find(|e| e.id == *id && !e.offered().is_empty())
                    .map(|e| (r.url.as_str(), e))
            })
        };
        find(&|url| url == repository).or_else(|| find(&local))
    }

    /// Asks which version of the repository to compare the user's template of `folder` with,
    /// the latest picked.
    fn ask_compare(&mut self, folder: &str) {
        let Some(t) = self.templates.iter().find(|t| t.id == folder) else {
            return;
        };
        let Some((url, entry)) = self.in_repository(t) else {
            return;
        };
        let Some(latest) = entry.offered().first().map(|v| v.version.clone()) else {
            return;
        };
        self.compare = Some(CompareDialog {
            folder: folder.to_owned(),
            name: name_and_version(t),
            url: url.to_owned(),
            entry: entry.clone(),
            version: latest,
            job: None,
            error: None,
        });
    }

    /// The question of [Self::ask_compare], while open: Compare downloads the version
    /// picked, a spinner meanwhile. Returns the comparison once it is downloaded, if it can
    /// be given this frame (`free`).
    fn compare_dialog(&mut self, ctx: &egui::Context, free: bool) -> Option<Outcome> {
        let d = self.compare.as_mut()?;
        if free && d.job.as_ref().is_some_and(Job::is_finished) {
            match d.job.take()?.join() {
                Ok(imported) => {
                    let d = self.compare.take()?;
                    return Some(Outcome::Compare(d.folder, Box::new(imported)));
                }
                Err(e) => d.error = Some(e),
            }
        }
        let offered: Vec<String> = (d.entry.offered().iter())
            .map(|v| v.version.clone())
            .collect();
        let shown = |i: usize, v: &str| match i {
            0 => tr!("COMPARE_LATEST_VERSION", version = v),
            _ => v.to_owned(),
        };
        let response = dialog(ctx, "compare_template").show(ctx, |ui| {
            ui.set_min_width(PUSH_WIDTH);
            ui.set_max_width(PUSH_WIDTH);
            ui.strong(tr!("COMPARE_TEMPLATE_TITLE", name = d.name));
            ui.add_space(BLOCK_GAP);
            ui.horizontal(|ui| {
                ui.label(tr!("COMPARE_REPOSITORY_VERSION"));
                ui.add_enabled_ui(d.job.is_none(), |ui| {
                    let picked = offered.iter().position(|v| *v == d.version).unwrap_or(0);
                    egui::ComboBox::from_id_salt("compare_template_version")
                        .width(VERSION_WIDTH)
                        .selected_text(shown(picked, &d.version))
                        .show_ui(ui, |ui| {
                            for (i, v) in offered.iter().enumerate() {
                                ui.selectable_value(&mut d.version, v.clone(), shown(i, v));
                            }
                        });
                });
                if d.job.is_some() {
                    ui.spinner();
                }
            });
            if let Some(error) = &d.error {
                ui.add_space(BLOCK_GAP);
                callout(ui, Tone::Warning, error);
            }
            crate::app::dialog_buttons(ui, tr!("COMPARE_TEMPLATES"), d.job.is_none())
        });
        let (compare, cancel) = response.inner;
        if compare && let Some(v) = (d.entry.offered().into_iter()).find(|v| v.version == d.version)
        {
            d.error = None;
            let (url, entry, v) = (d.url.clone(), d.entry.clone(), v.clone());
            d.job = Some(Job {
                name: entry.full_name(),
                handle: std::thread::spawn(move || repository::download(&url, &entry, &v)),
            });
            ctx.request_repaint();
        } else if cancel || response.should_close() {
            self.compare = None;
        }
        None
    }

    /// After a push to `target`: its index downloaded again, as its templates changed, and
    /// the push targets asked for again.
    pub fn pushed_to(&mut self, target: &Target) {
        if let Some(r) = self.repos.iter_mut().find(|r| r.url == target.index_url)
            && !matches!(r.index, Fetch::Loading(_))
        {
            r.index = Fetch::start(&r.url);
        }
        self.probe();
        // It may have its source from now on.
        self.read_ids();
    }

    /// The push dialog, while open: the repository (a drop-down when there are several),
    /// the folder id (fixed to a source's, else typed in, checked against the
    /// repository's rule), then Push and Cancel. An id the repository has is only for a
    /// version of that template: another of the user's that is one already refuses it, else
    /// the user says so first.
    /// Returns the push asked for.
    fn push_dialog(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        let d = self.push_dialog.as_mut()?;
        let (templates, ids) = (&self.templates, &self.ids);
        // The user's template that is that one already.
        let mine = |target: &Target, id: &str, folder: &str| {
            (templates.iter())
                .filter(|t| t.origin == Origin::User && t.id != folder)
                .find(|t| {
                    ids.get(&t.folder).is_some_and(|(repository, i)| {
                        i == id && [&target.published, &target.index_url].contains(&repository)
                    })
                })
                .map(name_and_version)
        };
        let response = dialog(ctx, "push_template").show(ctx, |ui| {
            ui.set_min_width(PUSH_WIDTH);
            ui.strong(tr!("PUSH_TEMPLATE_DIALOG_TITLE"));
            ui.add_space(BLOCK_GAP);
            egui::Grid::new("push_template")
                .num_columns(2)
                .spacing([TABLE_COLUMN_GAP, DIALOG_ROW_GAP])
                .show(ui, |ui| {
                    ui.label(tr!("PUSH_TEMPLATE_TARGET"));
                    if d.targets.len() > 1 {
                        let shown = (d.targets.get(d.target)).map_or("", Target::shown);
                        egui::ComboBox::from_id_salt("push_template_target")
                            .width(PUSH_FIELD_WIDTH)
                            .selected_text(shown.to_owned())
                            .show_ui(ui, |ui| {
                                for (i, t) in d.targets.iter().enumerate() {
                                    let pick = ui.selectable_value(&mut d.target, i, t.shown());
                                    // Said of the other repository's template.
                                    if pick.changed() {
                                        d.version_of = false;
                                    }
                                }
                            });
                    } else {
                        ui.label(d.targets.first().map_or("", Target::shown));
                    }
                    ui.end_row();
                    ui.label(tr!("PUSH_TEMPLATE_ID"));
                    if d.fixed {
                        ui.label(&d.id);
                    } else {
                        let field =
                            egui::TextEdit::singleline(&mut d.id).desired_width(PUSH_FIELD_WIDTH);
                        if ui.add(field).changed() {
                            d.version_of = false;
                        }
                    }
                    ui.end_row();
                });
            let valid = upload::is_valid_id(&d.id);
            let target = d.targets.get(d.target);
            let mut can = valid && target.is_some();
            let error = ui.visuals().error_fg_color;
            // Its message, under the fields.
            if !valid || target.is_some_and(|t| t.templates.contains(&d.id)) {
                ui.add_space(BLOCK_GAP);
            }
            if !valid {
                ui.colored_label(error, tr!("PUSH_TEMPLATE_ID_INVALID"));
            } else if target.is_some_and(|t| t.templates.contains(&d.id)) {
                let mine = target.and_then(|t| mine(t, &d.id, &d.folder));
                if d.fixed {
                    ui.weak(tr!("PUSH_TEMPLATE_REPLACES"));
                } else if let Some(name) = mine {
                    can = false;
                    ui.colored_label(error, tr!("PUSH_TEMPLATE_ID_MINE", name = name));
                } else {
                    ui.weak(tr!("PUSH_TEMPLATE_ID_TAKEN"));
                    ui.checkbox(&mut d.version_of, tr!("PUSH_TEMPLATE_VERSION_OF"));
                    can = d.version_of;
                }
            }
            crate::app::dialog_buttons(ui, tr!("PUSH_TEMPLATE"), can)
        });
        let (push, cancel) = response.inner;
        if push {
            let d = self.push_dialog.take()?;
            let target = d.targets.get(d.target)?.clone();
            return Some(Outcome::PushTo {
                folder: d.folder,
                target: Box::new(target),
                id: d.id,
                record: !d.fixed,
                replace: false,
            });
        }
        if cancel || response.should_close() {
            self.push_dialog = None;
        }
        None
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

    /// The installed template to show for the version picked of `entry`, of the repository
    /// at `url`, when that version is installed but not offered; yours before a provided one.
    fn picked_install(&self, url: &str, entry: &Entry) -> Option<TemplateEntry> {
        let want = self.versions.get(&(url.to_owned(), entry.id.clone()))?;
        if entry.offered().iter().any(|v| v.version == *want) {
            return None;
        }
        (self.installed_of(url, entry).into_iter())
            .filter(|i| i.version.as_ref() == Some(want))
            .min_by_key(|i| origin_rank(i.origin))
            .map(|i| i.template.clone())
    }

    /// The installed templates that are a version of `entry`, of the repository at `url`:
    /// those installed or made from it, and the provided ones of the same vendor and
    /// name; one of yours of that name may be anything.
    fn installed_of(&self, url: &str, entry: &Entry) -> Vec<&Installed> {
        // A local one's templates are recorded with the address it is published at.
        let is_here = |repository: &str| {
            repository == url
                || (upload::matching(&self.push_targets, repository).iter())
                    .any(|t| t.index_url == url)
        };
        let lower = |s: &str| s.trim().to_lowercase();
        let key = (
            lower(entry.vendor.as_deref().unwrap_or_default()),
            lower(&entry.name),
        );
        (self.installed.iter())
            .filter(|i| {
                (i.of.as_ref()).is_some_and(|(r, id)| *id == entry.id && is_here(r))
                    || (i.origin != Origin::User && i.key == key)
            })
            .collect()
    }

    /// The installed versions of `entry`, of the repository at `url` (see `installed_of`),
    /// the latest first (one without a version last), each with where it is installed:
    /// yours, then provided.
    fn installs(&self, url: &str, entry: &Entry) -> Vec<(Option<String>, Vec<Origin>)> {
        let mut found: Vec<(Option<String>, Vec<Origin>)> = Vec::new();
        for i in self.installed_of(url, entry) {
            match found.iter_mut().find(|(v, _)| *v == i.version) {
                Some((_, origins)) if origins.contains(&i.origin) => {}
                Some((_, origins)) => origins.push(i.origin),
                None => found.push((i.version.clone(), vec![i.origin])),
            }
        }
        for (_, origins) in &mut found {
            origins.sort_by_key(|o| origin_rank(*o));
        }
        found.sort_by_key(|(v, _)| std::cmp::Reverse(v.as_deref().and_then(version_parts)));
        found
    }

    /// The My templates tab: the user's templates that match the search and the Vendor and Model fields, as cards (see `card_rows`), one for
    /// all the versions of a template of a repository (shown when any matches), the
    /// latest installed, updated or saved first, each with a preview of its page and
    /// elements, and its version.
    fn mine_tab(&mut self, ui: &mut Ui) {
        let pairs: Vec<_> = (self.templates.iter())
            .map(|t| (t.vendor.clone(), t.config.model.clone()))
            .collect();
        ui.horizontal(|ui| {
            search_field(ui, &mut self.mine_filter);
            vendor_model_fields(
                ui,
                "mine",
                &mut self.mine_vendor,
                &mut self.mine_model,
                &pairs,
            );
        });
        ui.add_space(BLOCK_GAP);
        let filter = self.mine_filter.trim().to_lowercase();
        let matches = |t: &TemplateEntry| {
            let (vendor, model) = (t.vendor.as_deref(), t.config.model.as_deref());
            let description = t.config.description.as_deref();
            let found = [
                Some(t.id.as_str()),
                Some(&t.name),
                vendor,
                model,
                description,
            ]
            .iter()
            .any(|s| s.unwrap_or_default().to_lowercase().contains(&filter));
            found && picked_by(vendor, model, &self.mine_vendor, &self.mine_model)
        };
        let mut shown = self.groups();
        shown.retain(|group| group.iter().any(matches));
        if shown.is_empty() {
            let text = match (self.templates.is_empty(), self.choosing.is_some()) {
                (true, false) => tr!("NO_TEMPLATES_OF_YOURS"),
                (true, true) => tr!("NO_TEMPLATES_OF_YOURS_TO_CHOOSE"),
                (false, _) => tr!("NO_TEMPLATES_OF_YOURS_MATCH"),
            };
            callout(ui, Tone::Info, text);
            return;
        }
        // The latest first; those of the same time (or none) by name.
        let latest =
            |g: &[TemplateEntry]| g.iter().filter_map(|t| self.changed.get(&t.folder)).max();
        shown.sort_by(|a, b| {
            (latest(b).cmp(&latest(a)))
                .then_with(|| a[0].name.to_lowercase().cmp(&b[0].name.to_lowercase()))
        });
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (columns, width) = card_rows(ui, CARD_MIN_WIDTH);
                for row in shown.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        for versions in row {
                            if let Some(clicked) = self.installed_card(ui, versions, width) {
                                self.card = Some(clicked);
                            }
                        }
                    });
                }
            });
    }

    /// The user's templates, the versions of one template of a repository together, the
    /// latest first.
    fn groups(&self) -> Vec<Vec<TemplateEntry>> {
        let mut groups: Vec<Vec<TemplateEntry>> = Vec::new();
        for t in &self.templates {
            let of = self.ids.get(&t.folder);
            let same =
                |g: &&mut Vec<TemplateEntry>| of.is_some() && self.ids.get(&g[0].folder) == of;
            match groups.iter_mut().find(same) {
                Some(group) => group.push(t.clone()),
                None => groups.push(vec![t.clone()]),
            }
        }
        for group in &mut groups {
            group.sort_by_key(|t| std::cmp::Reverse(repository::version_parts_of(t)));
        }
        groups
    }

    /// The card of an installed template, or of the `versions` of one, the latest first,
    /// `width` wide inside: the preview, name, vendor and model, and description of the
    /// latest, then a row for each version (see `version_row`). A template alone has the
    /// mark of its problems after its name, told on hover; the versions of one have theirs in their rows. The border is in the selection
    /// color when the project uses one of them. Returns the button clicked and its
    /// template's folder.
    fn installed_card(
        &mut self,
        ui: &mut Ui,
        versions: &[TemplateEntry],
        width: f32,
    ) -> Option<(CardAction, String)> {
        let mut clicked = None;
        let t = versions.first()?;
        let alone = versions.len() == 1;
        let in_use = versions
            .iter()
            .any(|t| self.in_use.as_deref() == Some(t.id.as_str()));
        let mut frame = card_frame(ui);
        // The template the project uses.
        if in_use {
            mark_card(ui, &mut frame);
        }
        frame.show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                template_preview(ui, t, self.preview(t), width);
                ui.add_space(TEXT_GAP);
                let name = egui::RichText::new(&t.name).strong();
                if alone {
                    self.marked(ui, t, name);
                } else {
                    // As high as a name with its marks.
                    ui.add(egui::Button::new(name).frame(false).truncate());
                }
                let description = t.config.description.as_deref().unwrap_or_default();
                about(
                    ui,
                    t.vendor.as_deref(),
                    t.config.model.as_deref(),
                    description,
                );
                for t in versions {
                    if let Some(action) = self.version_row(ui, t, alone) {
                        clicked = Some((action, t.id.clone()));
                    }
                }
            });
        });
        clicked
    }

    /// `text` (the name of `t`, or its version among others), the mark of its problems after
    /// it. Told on hover: whether the project uses it, and its problems.
    fn marked(&self, ui: &mut Ui, t: &TemplateEntry, text: egui::RichText) {
        let problems = &t.problems;
        let button = if problems.is_empty() {
            egui::Button::new(text)
        } else {
            let worst = if crate::template::check::has_errors(problems) {
                Severity::Error
            } else {
                Severity::Warning
            };
            let color = crate::app::problem_color(ui, worst);
            egui::Button::new((text, crate::ui::callout::warning_mark(color)))
        };
        let response = ui.add(button.frame(false).truncate());
        let in_use = self.in_use.as_deref() == Some(t.id.as_str());
        if in_use || !problems.is_empty() {
            response.on_hover_ui(|ui| {
                if in_use {
                    ui.label(tr!("TEMPLATE_IN_USE_HINT"));
                }
                if !problems.is_empty() {
                    crate::app::problems_tooltip(ui, problems);
                }
            });
        }
    }

    /// A version's row on its card: its version (with its marks when it isn't `alone` on
    /// the card, in bold for the one the project uses), and at the right its icon buttons:
    /// Edit, Compare (when a repository listed has it, see `in_repository`), Open folder, Push
    /// to repository (while a push target answers; a spinner while it is pushed), Export and
    /// Delete, each told on hover.
    /// While choosing a project's template, the button choosing it alone in their place.
    /// Returns the one clicked.
    fn version_row(&mut self, ui: &mut Ui, t: &TemplateEntry, alone: bool) -> Option<CardAction> {
        let mut action = None;
        let verified = self.verified.contains(&t.folder);
        let compared = self.in_repository(t).is_some();
        let mut drawn = Vec::new();
        // Push to repository: while a push target answers, enabled while no push goes on;
        // `Some(None)`: this one is being pushed.
        let push = (!self.push_targets.is_empty()).then(|| match self.pushing.as_deref() {
            Some(id) if id == t.id => None,
            other => Some(other.is_none()),
        });
        // One icon high, its version centered beside its buttons.
        let row = egui::vec2(ui.available_width(), crate::ui::tokens::ICON_TOOL);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        // With all its buttons, everything closer: they just fit in the narrowest card.
        let crowded = push.is_some() && compared && self.choosing.is_none();
        ui.allocate_ui_with_layout(row, layout, |ui| {
            if crowded {
                ui.spacing_mut().item_spacing.x = TEXT_GAP;
            }
            let version = t.version.as_deref();
            if alone {
                if let Some(v) = version {
                    ui.weak(v);
                }
            } else {
                let mut text = egui::RichText::new(version.unwrap_or("?"));
                if self.in_use.as_deref() == Some(t.id.as_str()) {
                    text = text.strong();
                }
                self.marked(ui, t, text);
            }
            // Among other versions, after the marks, or beside many buttons on a narrow card: no
            // room for its word.
            if verified {
                let buttons = 4 + usize::from(push.is_some()) + usize::from(compared);
                let taken = buttons as f32 * (crate::ui::tokens::ICON_TOOL + 2.0);
                let room = ui.available_width() - taken;
                let word = alone && self.choosing.is_none() && verified_width(ui) <= room;
                verified_check(ui, word);
            }
            // Its buttons at the right, Delete... last.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(choice) = self.choosing {
                    // One at a time: not while another is downloaded for it.
                    let r = choice.button(ui, self.download.is_none());
                    drawn.push((CardAction::Choose, r.rect));
                    if r.clicked() {
                        action = Some(CardAction::Choose);
                    }
                    return;
                }
                ui.spacing_mut().item_spacing.x = if crowded { 0.0 } else { 2.0 };
                let mut buttons = vec![
                    Some((
                        Tool::Delete,
                        true,
                        tr!("DELETE_TEMPLATE_HINT"),
                        CardAction::Delete,
                    )),
                    Some((
                        Tool::Export,
                        true,
                        tr!("EXPORT_TEMPLATE_HINT"),
                        CardAction::Export,
                    )),
                ];
                // None: the spinner of the push going on.
                if let Some(push) = push {
                    let tip = tr!("PUSH_TEMPLATE_HINT");
                    buttons.push(push.map(|on| (Tool::Push, on, tip, CardAction::Push)));
                }
                buttons.push(Some((
                    Tool::OpenFolder,
                    true,
                    tr!("OPEN_TEMPLATE_FOLDER_HINT"),
                    CardAction::OpenFolder,
                )));
                if compared {
                    let tip = tr!("COMPARE_WITH_REPOSITORY_HINT");
                    buttons.push(Some((Tool::Compare, true, tip, CardAction::Compare)));
                }
                buttons.push(Some((
                    Tool::Pencil,
                    true,
                    tr!("EDIT_TEMPLATE_HINT"),
                    CardAction::Edit,
                )));
                for button in buttons {
                    let Some((tool, enabled, tip, act)) = button else {
                        let side = egui::Vec2::splat(crate::ui::tokens::ICON_TOOL);
                        ui.add_sized(side, egui::Spinner::new());
                        continue;
                    };
                    let r = crate::ui::layers::tool_icon(ui, tool, enabled, tip);
                    drawn.push((act, r.rect));
                    if enabled && r.clicked() {
                        action = Some(act);
                    }
                }
            });
        });
        (self.card_buttons).extend(drawn.into_iter().map(|(a, r)| (t.id.clone(), a, r)));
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
        if let Some(t) = self.tour_template.clone() {
            let (_, width) = card_rows(ui, CARD_MIN_WIDTH);
            if let Some(clicked) = self.installed_card(ui, &[t], width) {
                self.card = Some(clicked);
            }
            return;
        }
        let Some(current) = self.source().map(|r| r.url.clone()) else {
            callout(ui, Tone::Info, tr!("NO_TEMPLATES_WITHOUT_REPOSITORIES"));
            return;
        };
        // The search and the Vendor and Model fields beside the drop-down, or under it when
        // the window is too narrow for them.
        let mut beside = false;
        ui.horizontal(|ui| {
            let repos = self.repos.iter().map(|r| (r.url.as_str(), &r.index));
            if let Some(url) = repositories::source_picker(ui, "template_source", repos, &current) {
                self.source = url;
                self.selected = None;
            }
            // Downloads the list shown again (not while it is being downloaded).
            let loading = (self.source()).is_some_and(|r| matches!(r.index, Fetch::Loading(_)));
            let tip = tr!("REFRESH_TEMPLATES_HINT");
            let refresh = crate::ui::layers::field_icon(ui, Tool::Refresh, !loading, tip);
            self.refresh_button = refresh.rect;
            // The push targets are asked for again too.
            if refresh.clicked() && !loading {
                if let Some(r) = self.repos.iter_mut().find(|r| r.url == current) {
                    r.index = Fetch::start(&current);
                }
                self.probe();
            }
            if self.selected.is_none() {
                beside = ui.available_width() >= filters_width(ui);
                if beside {
                    self.available_filters(ui);
                }
            } else if ui.button(tr!("ALL_TEMPLATES")).clicked() {
                self.selected = None;
            }
        });
        if self.selected.is_none() && !beside {
            ui.horizontal(|ui| self.available_filters(ui));
        }
        ui.add_space(BLOCK_GAP);
        let Some(r) = self.source() else { return };
        let index = match &r.index {
            Fetch::Loading(_) => {
                ui.spinner();
                return;
            }
            Fetch::Failed(e) => {
                let text = tr!("TEMPLATE_REPOSITORY_INVALID", url = r.url, error = e);
                callout(ui, Tone::Warning, &text);
                if self.retry_or_import(ui)
                    && let Some(r) = self.repos.iter_mut().find(|r| r.url == current)
                {
                    r.index = Fetch::start(&current);
                }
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

    /// The Available tab's search field and Vendor and Model fields, suggesting the vendors
    /// and models of the repository shown.
    fn available_filters(&mut self, ui: &mut Ui) {
        let pairs: Vec<_> = (self.source().and_then(|r| match &r.index {
            Fetch::Ready(index) => Some(index),
            _ => None,
        }))
        .map(|index| {
            (index.templates.iter())
                .map(|t| (t.vendor.clone(), t.model.clone()))
                .collect()
        })
        .unwrap_or_default();
        search_field(ui, &mut self.filter);
        vendor_model_fields(ui, "available", &mut self.vendor, &mut self.model, &pairs);
    }

    /// The templates of `index` (at `url`) that match the search and the Vendor and Model
    /// fields, as cards (see `card_rows`), the latest released first.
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
            .filter(|t| {
                picked_by(
                    t.vendor.as_deref(),
                    t.model.as_deref(),
                    &self.vendor,
                    &self.model,
                )
            })
            .collect();
        if shown.is_empty() {
            callout(ui, Tone::Info, tr!("NO_AVAILABLE_TEMPLATES"));
            return;
        }
        // The latest released first (dates as `2026-12-05` sort as text); those released
        // the same day by name.
        let released = |t: &Entry| t.versions.iter().map(|v| v.released.clone()).max();
        shown.sort_by(|a, b| {
            (released(b).cmp(&released(a)))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let mut open = None;
        egui::ScrollArea::vertical()
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (columns, width) = card_rows(ui, CARD_MIN_WIDTH);
                for row in shown.chunks(columns) {
                    ui.horizontal_top(|ui| {
                        for t in row {
                            if self.card(ui, url, t, width).clicked() {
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

    /// A template's card, `width` wide inside: its thumbnail, name, vendor and model,
    /// description and latest version. "In My templates" at the right of its name when any
    /// version is there, away from the latest, which may not be: its page tells which are. When
    /// the name leaves no room for it, a person alone, told on hover.
    fn card(&mut self, ui: &mut Ui, url: &str, t: &Entry, width: f32) -> egui::Response {
        let mine = (self.installs(url, t).iter()).any(|(_, o)| o.contains(&Origin::User));
        // Where the person alone was drawn.
        let mut person = None;
        let version = self.picked(url, t).cloned();
        let thumb = (version.as_ref())
            .and_then(|v| v.thumbnail.as_ref())
            .map_or(Shown::Missing, |d| self.thumb(d));
        let response = card_frame(ui).show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                picture(ui, &thumb, width, PICTURE_RATIO);
                ui.add_space(TEXT_GAP);
                let name = egui::Label::new(egui::RichText::new(&t.name).strong()).truncate();
                if mine {
                    let mark = tr!("IN_MY_TEMPLATES_MARK");
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let wide = |text: &str| {
                        let color = egui::Color32::PLACEHOLDER;
                        let galley =
                            (ui.painter()).layout_no_wrap(text.to_owned(), font.clone(), color);
                        galley.size().x
                    };
                    let room = wide(&t.name) + wide(mark) + ui.spacing().item_spacing.x <= width;
                    let row = egui::vec2(width, ui.text_style_height(&egui::TextStyle::Body));
                    let right = egui::Layout::right_to_left(egui::Align::Center);
                    ui.allocate_ui_with_layout(row, right, |ui| {
                        if room {
                            ui.weak(mark);
                        } else {
                            // No higher than the name.
                            ui.spacing_mut().button_padding.y = 0.0;
                            ui.spacing_mut().interact_size.y = 0.0;
                            let icon = crate::app::origin_mark(ui, Origin::User);
                            let icon = egui::Button::new(icon).frame(false);
                            person = Some(ui.add(icon.sense(egui::Sense::hover())).rect);
                        }
                        // The name in the room left, from the left.
                        let left = egui::Layout::left_to_right(egui::Align::Center);
                        ui.with_layout(left, |ui| ui.add(name));
                    });
                } else {
                    ui.add(name);
                }
                about(ui, t.vendor.as_deref(), t.model.as_deref(), &t.description);
                ui.horizontal(|ui| {
                    if let Some(v) = &version {
                        ui.weak(&v.version);
                        if v.verified {
                            verified_mark(ui);
                        }
                    }
                });
            });
        });
        let response = ui.interact(
            response.response.rect,
            ui.scope_id().with(&t.id),
            egui::Sense::click(),
        );
        let response = card_hover(ui, response);
        // The card takes the pointer: it tells what the person means.
        let over = ui.ctx().pointer_hover_pos();
        match person.zip(over) {
            Some((person, at)) if person.contains(at) => {
                response.on_hover_text(tr!("IN_MY_TEMPLATES_MARK"))
            }
            _ => response,
        }
    }

    /// A template's page: its thumbnail large, what it is, the version to install, and
    /// what changed in each version. A version installed but not offered can be picked too:
    /// its preview is shown in place of the thumbnail, with nothing to install.
    fn page(&mut self, ui: &mut Ui, url: &str, t: &Entry) {
        let local = self.picked_install(url, t);
        let picked = (self.picked(url, t).cloned()).filter(|_| local.is_none());
        let installs = self.installs(url, t);
        // The versions offered, and those installed that aren't, the latest first.
        let mut rows: Vec<(Option<&str>, Option<&Version>)> = (t.offered().into_iter())
            .map(|v| (Some(v.version.as_str()), Some(v)))
            .collect();
        for (version, _) in &installs {
            if rows.iter().all(|(v, _)| *v != version.as_deref()) {
                rows.push((version.as_deref(), None));
            }
        }
        rows.sort_by_key(|(v, _)| std::cmp::Reverse(v.and_then(version_parts)));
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
                    match &local {
                        Some(local) => {
                            template_preview(ui, local, self.preview(local), LARGE_WIDTH);
                        }
                        None => picture(ui, &thumb, LARGE_WIDTH, PICTURE_RATIO),
                    }
                    ui.add_space(f32::from(DIALOG_MARGIN));
                    ui.vertical(|ui| {
                        ui.heading(t.full_name());
                        if !t.description.is_empty() {
                            ui.label(&t.description);
                        }
                        ui.add_space(BLOCK_GAP);
                        egui::Grid::new("template_page")
                            .num_columns(2)
                            .spacing([TABLE_COLUMN_GAP, DIALOG_ROW_GAP])
                            .show(ui, |ui| {
                                if let Some(model) = &t.model {
                                    ui.label(tr!("TEMPLATE_MODEL"));
                                    ui.label(model);
                                    ui.end_row();
                                }
                                ui.label(tr!("TEMPLATE_VERSION_LABEL"));
                                let shown = match &local {
                                    Some(local) => local.version.clone(),
                                    None => picked.as_ref().map(|v| v.version.clone()),
                                };
                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt("template_version")
                                        .width(VERSION_WIDTH)
                                        .selected_text(shown.clone().unwrap_or_default())
                                        .show_ui(ui, |ui| {
                                            for v in rows.iter().filter_map(|(v, _)| *v) {
                                                let on = shown.as_deref() == Some(v);
                                                if ui.selectable_label(on, v).clicked() {
                                                    pick = Some(v.to_owned());
                                                }
                                            }
                                        });
                                    if picked.as_ref().is_some_and(|v| v.verified) {
                                        verified_mark(ui);
                                    }
                                    if let Some((_, origins)) =
                                        installs.iter().find(|(v, _)| *v == shown)
                                    {
                                        installed_badge(ui, origins);
                                    }
                                });
                                ui.end_row();
                            });
                        ui.add_space(BLOCK_GAP);
                        if self.download.is_some() {
                            ui.spinner();
                        } else if let Some(choice) = self.choosing {
                            // One installed that isn't offered can be chosen too.
                            install = choice
                                .button(ui, picked.is_some() || local.is_some())
                                .clicked();
                        } else {
                            install = ui
                                .add_enabled(
                                    picked.is_some(),
                                    egui::Button::new(tr!("ADD_TO_MY_TEMPLATES")),
                                )
                                .on_hover_text(tr!("ADD_TO_MY_TEMPLATES_HINT"))
                                .on_disabled_hover_text(tr!("TEMPLATE_VERSION_NOT_OFFERED_HINT"))
                                .clicked();
                        }
                    });
                });
                ui.add_space(BLOCK_GAP);
                ui.strong(tr!("TEMPLATE_VERSIONS"));
                ui.add_space(TEXT_GAP);
                for &(version, offered) in &rows {
                    ui.horizontal(|ui| {
                        ui.strong(version.unwrap_or(tr!("TEMPLATE_VERSION_UNKNOWN")));
                        if let Some(v) = offered {
                            if !v.released.is_empty() {
                                ui.weak(&v.released);
                            }
                            if v.verified {
                                verified_mark(ui);
                            }
                        }
                        if let Some((_, origins)) =
                            installs.iter().find(|(v, _)| v.as_deref() == version)
                        {
                            installed_badge(ui, origins);
                        }
                    });
                    if let Some(v) = offered
                        && !v.changes.is_empty()
                    {
                        ui.label(&v.changes);
                    }
                    ui.add_space(BLOCK_GAP);
                }
            });
        if let Some(version) = pick {
            self.versions
                .insert((url.to_owned(), t.id.clone()), version);
        }
        if install && let Some(v) = picked {
            self.install(url, t, v);
        } else if install && let Some(local) = local {
            self.card = Some((CardAction::Choose, local.id));
        }
    }

    /// Downloads `t` at `v`, of the repository at `url`, in the background.
    fn install(&mut self, url: &str, t: &Entry, v: Version) {
        self.download_error = None;
        self.failed_download = None;
        self.downloading = Some((url.to_owned(), t.clone(), v.clone()));
        let (url, entry) = (url.to_owned(), t.clone());
        let handle = std::thread::spawn(move || repository::download(&url, &entry, &v));
        self.download = Some(Job {
            name: t.full_name(),
            handle,
        });
    }
}

/// The width of the window's contents and the height of its tabs' contents: as resized
/// last (see `resize_grip`), else a share of the app's window; within the bounds, and
/// never more than the app's window holds.
pub(crate) fn window_size(ctx: &egui::Context, key: &str) -> [f32; 2] {
    let app = ctx.content_rect().size();
    let resized = ctx.data_mut(|d| d.get_persisted::<egui::Vec2>(egui::Id::unique(key)));
    let size = resized.unwrap_or_else(|| {
        let (w_min, w_max) = WINDOW_WIDTH.into_inner();
        let (h_min, h_max) = BODY_HEIGHT.into_inner();
        egui::vec2(
            (app.x * WINDOW_SHARE).clamp(w_min, w_max),
            (app.y * BODY_SHARE).clamp(h_min, h_max),
        )
    });
    let margin = 2.0 * f32::from(DIALOG_MARGIN);
    // The smallest wins over what the app's window holds: a tiny app window cuts it.
    let width = size.x.min(app.x - WINDOW_ROOM - margin).max(MIN_WIDTH);
    let body = (size.y.min(app.y - WINDOW_ROOM - CHROME_HEIGHT)).max(MIN_BODY);
    [width, body]
}

/// Dragging the window's title bar (above, in `ui`; not its close button) moves the
/// window from `offset`, how far its middle is from the app's window's; a double click
/// centers it again. Returns where it goes.
pub(crate) fn move_by_title(ui: &mut Ui, offset: egui::Vec2) -> egui::Vec2 {
    let mut bar = ui.min_rect();
    // Not over the close button, at its right.
    bar.max.x -= bar.height() + ui.spacing().item_spacing.x;
    let response = ui.interact(
        bar,
        ui.scope_id().with("move_window"),
        egui::Sense::click_and_drag(),
    );
    if response.double_clicked() {
        return egui::Vec2::ZERO;
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        return offset + response.drag_delta();
    }
    offset
}

/// Keeps the window moved from `offset` to `moved`, and drawn in `rect`, inside the app's.
pub(crate) fn keep_inside(
    ctx: &egui::Context,
    rect: egui::Rect,
    [offset, moved]: [egui::Vec2; 2],
    offset_id: egui::Id,
) {
    // Wherever it was dragged. Not a centered one, which its size limits keep in (and which
    // egui hasn't placed yet when it first opens).
    let rect = rect.translate(moved - offset);
    let app = ctx.content_rect();
    let mut kept = moved;
    if moved != egui::Vec2::ZERO {
        kept.x += (app.left() - rect.left()).max(0.0) - (rect.right() - app.right()).max(0.0);
        kept.y += (app.top() - rect.top()).max(0.0) - (rect.bottom() - app.bottom()).max(0.0);
    }
    if kept != offset {
        ctx.data_mut(|d| d.insert_persisted(offset_id, kept));
    }
}

/// The grip in the bottom right corner of the window, in its margin: dragging it resizes
/// the window from `size` (its contents' width and its tabs' height), kept for the next
/// time it opens. The window stays centered, so it grows by twice the drag. Returns
/// where it is.
pub(crate) fn resize_grip(ui: &mut Ui, size: [f32; 2], key: &str) -> egui::Rect {
    let margin = f32::from(DIALOG_MARGIN);
    // The window frame's inner corner, a little in from its edge.
    let corner = ui.min_rect().right_bottom() + egui::vec2(margin, margin) - egui::vec2(3.0, 3.0);
    let rect = egui::Rect::from_min_max(corner - egui::vec2(GRIP, GRIP), corner);
    let response = ui
        .interact(rect, ui.scope_id().with("resize_grip"), egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        let resized = egui::vec2(size[0], size[1]) + 2.0 * response.drag_delta();
        let id = egui::Id::unique(key);
        ui.ctx().data_mut(|d| d.insert_persisted(id, resized));
    }
    // Diagonal strokes in the corner, as egui's resizable windows have.
    let color = ui.style().interact(&response).fg_stroke.color;
    let stroke = egui::Stroke::new(1.0, color);
    let mut w = 2.0;
    while w <= GRIP {
        let (a, b) = (corner - egui::vec2(w, 0.0), corner - egui::vec2(0.0, w));
        ui.painter().line_segment([a, b], stroke);
        w += 4.0;
    }
    rect
}

/// The width the search field (at its narrowest) and the Vendor and Model fields take in a
/// row, with the search field's own margin (egui's 4 points each side, not in its desired
/// width).
fn filters_width(ui: &Ui) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    MIN_SEARCH_WIDTH + 8.0 + 2.0 * (PICK_WIDTH + gap)
}

/// The search field of a tab, as wide as the row leaves beside the Vendor and Model fields,
/// `MIN_SEARCH_WIDTH` at least.
fn search_field(ui: &mut Ui, filter: &mut String) {
    let width =
        (ui.available_width() - (filters_width(ui) - MIN_SEARCH_WIDTH)).max(MIN_SEARCH_WIDTH);
    ui.add(
        egui::TextEdit::singleline(filter)
            .hint_text(tr!("FILTER_TEMPLATES_HINT"))
            .desired_width(width),
    );
}

/// The Vendor and Model fields of a tab (`tab` names it, to tell their widgets apart),
/// `PICK_WIDTH` wide each, completing what is typed
/// (see `suggest::suggest_field`): with the vendors of `templates` (their vendor and
/// model), and with the models of the vendor typed, or of all when none is.
fn vendor_model_fields(
    ui: &mut Ui,
    tab: &str,
    vendor: &mut String,
    model: &mut String,
    templates: &[(Option<String>, Option<String>)],
) {
    let starting = |values: &[String], typed: &str| -> Vec<String> {
        let typed = typed.to_lowercase();
        (values.iter())
            .filter(|v| v.to_lowercase().starts_with(&typed))
            .cloned()
            .collect()
    };
    let vendors = distinct(templates.iter().filter_map(|(v, _)| v.as_deref()));
    suggest_field(
        ui,
        &format!("{tab}_vendor"),
        vendor,
        tr!("TEMPLATE_VENDOR"),
        PICK_WIDTH,
        |typed| starting(&vendors, typed),
        || Ok(vendors.clone()),
    )
    .on_hover_text(tr!("FILTER_VENDOR_HINT"));
    let models = distinct(
        (templates.iter())
            .filter(|(v, _)| picked_by(v.as_deref(), None, vendor, ""))
            .filter_map(|(_, m)| m.as_deref()),
    );
    suggest_field(
        ui,
        &format!("{tab}_model"),
        model,
        tr!("TEMPLATE_MODEL"),
        PICK_WIDTH,
        |typed| starting(&models, typed),
        || Ok(models.clone()),
    )
    .on_hover_text(tr!("FILTER_MODEL_HINT"));
}

/// `values` once each (in any case, the first spelling kept), sorted in any case; blank
/// ones left out.
fn distinct<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in values.map(str::trim).filter(|v| !v.is_empty()) {
        if !out.iter().any(|o| o.to_lowercase() == v.to_lowercase()) {
            out.push(v.to_owned());
        }
    }
    out.sort_by_key(|v| v.to_lowercase());
    out
}

/// Whether a template of `vendor` and `model` passes the Vendor and Model fields holding
/// `want_vendor` and `want_model`: each blank, or the same in any case.
fn picked_by(
    vendor: Option<&str>,
    model: Option<&str>,
    want_vendor: &str,
    want_model: &str,
) -> bool {
    let same = |have: Option<&str>, want: &str| {
        let want = want.trim().to_lowercase();
        want.is_empty() || have.is_some_and(|h| h.trim().to_lowercase() == want)
    };
    same(vendor, want_vendor) && same(model, want_model)
}

/// A template's name and version, to tell which of several it is ("T16 1.3").
pub fn name_and_version(t: &TemplateEntry) -> String {
    match &t.version {
        Some(v) => format!("{} {v}", t.name),
        None => t.name.clone(),
    }
}

/// When the template in `folder` was last installed, updated or saved: the latest time
/// a file in it (or in a folder in it) was written. Its preview is read again once it
/// changes.
fn changed(folder: &Path) -> Option<SystemTime> {
    let mut latest = None;
    let mut folders = vec![folder.to_path_buf()];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                folders.push(entry.path());
            } else if let Ok(t) = meta.modified() {
                latest = latest.max(Some(t));
            }
        }
    }
    latest
}

/// Sets `ui` up for rows of cards across it, `CARD_GAP` apart: as many as fit at
/// `min_width`, two at least (narrower then, in a narrow app window). Returns how many go in a row, and the width inside
/// each card.
pub(crate) fn card_rows(ui: &mut Ui, min_width: f32) -> (usize, f32) {
    ui.spacing_mut().item_spacing = egui::vec2(CARD_GAP, CARD_GAP);
    let columns = ((ui.available_width() + CARD_GAP) / (min_width + CARD_GAP))
        .floor()
        .max(2.0);
    let outer = (ui.available_width() - CARD_GAP * (columns - 1.0)) / columns;
    // The card's frame: its inner margin and its stroke, each side.
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke.width;
    (
        columns as usize,
        (outer - 2.0 * (CARD_MARGIN + stroke)).floor(),
    )
}

/// A card's frame.
pub(crate) fn card_frame(ui: &Ui) -> egui::Frame {
    egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(CARD_MARGIN as i8))
}

/// Marks a card as the one in use or selected: its border in the selection color, thicker, its
/// margin as much thinner, so that it is as large as the others.
pub(crate) fn mark_card(ui: &Ui, frame: &mut egui::Frame) {
    let stroke = egui::Stroke::new(IN_USE_STROKE, ui.visuals().selection.bg_fill);
    let thicker = (IN_USE_STROKE - frame.stroke.width) as i8;
    *frame = (frame.stroke(stroke)).inner_margin(egui::Margin::same(CARD_MARGIN as i8 - thicker));
}

/// A card that a click acts on, outlined under the pointer.
pub(crate) fn card_hover(ui: &Ui, response: egui::Response) -> egui::Response {
    if response.hovered() {
        let stroke = ui.visuals().widgets.hovered.bg_stroke;
        let radius = ui.visuals().widgets.hovered.corner_radius;
        (ui.painter()).rect_stroke(response.rect, radius, stroke, egui::StrokeKind::Inside);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A card's vendor and model ("Cosmox · T16") and its description, weak, each on one line
/// cut short (told in full on hover); a line missing is left blank, so that the cards of a
/// row line up.
fn about(ui: &mut Ui, vendor: Option<&str>, model: Option<&str>, description: &str) {
    let maker = [vendor, model]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    for text in [maker.as_str(), description.trim()] {
        let text = if text.is_empty() { " " } else { text };
        ui.add(egui::Label::new(egui::RichText::new(text).weak()).truncate());
    }
}

/// A thumbnail fitted, with some padding, in a page-shaped frame `width` wide, white once
/// shown; the frame alone, a spinner in it while it is downloaded, empty when there is none or it can't be had.
pub(crate) fn picture(ui: &mut Ui, thumb: &Shown<egui::TextureHandle>, width: f32, ratio: f32) {
    let size = egui::vec2(width, width * ratio);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    // Shown: white around it, as around an installed template's preview.
    let fill = match thumb {
        Shown::Ready(_) => egui::Color32::WHITE,
        _ => ui.visuals().extreme_bg_color,
    };
    ui.painter().rect_filled(rect, 3.0, fill);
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

/// A spinner in the middle of `rect`. Only painted, not a widget: the ids of the buttons
/// after it stay the same once it is gone, or a click on one at that moment would be lost.
fn spinner(ui: &Ui, rect: egui::Rect) {
    let spinner = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
    egui::Spinner::new().paint_at(ui, spinner);
}

/// The preview of the installed template `t`, `width` wide in a white page-shaped frame:
/// its page in white with a gray edge, and its elements' shapes in their colors centered on it as a project
/// places them, holes first, the outline on top (as the repository's thumbnails are
/// drawn); optional holes a new project leaves out aren't drawn. A spinner in the frame while `template` is read, the frame alone if it can't be.
fn template_preview(ui: &mut Ui, t: &TemplateEntry, template: Shown<&Template>, width: f32) {
    let size = egui::vec2(width, width * PICTURE_RATIO);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let template = match template {
        Shown::Ready(template) => template,
        Shown::Loading => {
            painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
            return spinner(ui, rect);
        }
        Shown::Missing => {
            painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
            return;
        }
    };
    // Shown: white around the page too, as a sheet of paper.
    painter.rect_filled(rect, 3.0, egui::Color32::WHITE);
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
    let mut elements: Vec<_> = (template.elements.iter().zip(colors))
        .filter(|(e, _)| e.on_by_default())
        .collect();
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

/// The badge of an installed version: the marks of where it is installed (`origins`: yours
/// or provided), told on hover, and "In My templates" (or that it is provided, when it is
/// only that).
fn installed_badge(ui: &mut Ui, origins: &[Origin]) -> egui::Response {
    let mut atoms = egui::Atoms::default();
    for o in origins {
        atoms.push_right(crate::app::origin_mark(ui, *o));
    }
    let text = if origins.contains(&Origin::User) {
        tr!("IN_MY_TEMPLATES_MARK")
    } else {
        tr!("TEMPLATE_PROVIDED_MARK")
    };
    atoms.push_right(egui::RichText::new(text).small());
    let fill = ui.visuals().widgets.inactive.weak_bg_fill;
    let badge = egui::Button::new(atoms)
        .small()
        // Higher than the marks.
        .min_size(egui::vec2(0.0, crate::ui::tokens::ICON_ROW))
        .fill(fill)
        .stroke(egui::Stroke::NONE)
        .wrap_mode(egui::TextWrapMode::Extend)
        .sense(egui::Sense::hover());
    ui.add(badge).on_hover_ui(|ui| {
        for o in origins {
            ui.label(origin_hint(*o));
        }
    })
}

/// The order the origins of a version are shown in: yours, then provided.
fn origin_rank(origin: Origin) -> u8 {
    match origin {
        Origin::User => 0,
        _ => 1,
    }
}

/// What an installed template's origin means, told on hover.
fn origin_hint(origin: Origin) -> &'static str {
    match origin {
        Origin::User => tr!("TEMPLATE_USER_HINT"),
        _ => tr!("TEMPLATE_PROVIDED_HINT"),
    }
}

/// The mark of a version printed and checked on the controller: a check and "Verified",
/// in the tip color, saying on hover what it means.
pub fn verified_mark(ui: &mut Ui) -> egui::Response {
    verified_check(ui, true)
}

/// The width of [`verified_mark`], with the gap after it.
fn verified_width(ui: &Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let word = tr!("TEMPLATE_VERIFIED").to_owned();
    let word = (ui.painter()).layout_no_wrap(word, font, egui::Color32::PLACEHOLDER);
    let check = ui.text_style_height(&egui::TextStyle::Body);
    check + 2.0 + word.size().x + ui.spacing().item_spacing.x
}

/// [`verified_mark`], its word left out unless `word`: the check alone, told on hover.
fn verified_check(ui: &mut Ui, word: bool) -> egui::Response {
    let color = crate::ui::tokens::tip(ui.visuals());
    let size = ui.text_style_height(&egui::TextStyle::Body);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
        crate::ui::icon::Grid::mark(ui.painter(), rect, color).line(&crate::ui::icon::CHECK);
        if word {
            ui.label(egui::RichText::new(tr!("TEMPLATE_VERIFIED")).color(color));
        }
    })
    .response
    .on_hover_ui(|ui| {
        if !word {
            ui.strong(tr!("TEMPLATE_VERIFIED"));
        }
        ui.label(tr!("TEMPLATE_VERIFIED_HINT"));
    })
}

#[cfg(test)]
impl Manager {
    /// The window for the app's tests: no repositories, nothing downloaded.
    pub fn for_tests(templates: &[TemplateEntry]) -> Self {
        let mut m = Self::with(Repositories::read_from(None));
        m.set_templates(templates);
        m
    }

    /// The same, opened to choose the template of a new project, on its My templates tab.
    pub fn for_tests_to_choose(templates: &[TemplateEntry]) -> Self {
        let mut m = Self::for_tests(templates);
        m.choosing = Some(ChoiceFor::NewProject);
        m.tab = Tab::Mine;
        m
    }
}

// After the code the translation check reads (it stops at the first test attribute).
#[cfg(test)]
impl Manager {
    /// Whether it shows its Available tab.
    pub fn on_available(&self) -> bool {
        self.tab == Tab::Available
    }

    /// The error shown under the tabs.
    pub fn error(&self) -> Option<&str> {
        self.download_error.as_deref()
    }

    /// A download going on, for a test: `imported` once it is over.
    pub fn downloads(&mut self, imported: Imported) {
        self.download = Some(Job {
            name: imported.full_name(),
            handle: std::thread::spawn(move || Ok(imported)),
        });
    }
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
            picture(ui, &Shown::Ready(t), CARD_WIDTH, PICTURE_RATIO);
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
        // Two cards: the provided T16, which the project uses, and one of the user's with
        // a problem.
        let mut mine = t16.clone();
        mine.id = "my stick".into();
        mine.origin = Origin::User;
        mine.name = "My stick".into();
        mine.problems = vec![crate::template::check::Problem {
            severity: Severity::Warning,
            text: "A warning".into(),
            layer: None,
            item: crate::template::check::Item::Outline,
        }];
        let mut m = Manager::with(Repositories::read_from(None));
        m.in_use = Some(t16.id.clone());
        (m.previews).insert(t16.folder.clone(), Preview::Ready(template.clone()));
        let m = std::cell::RefCell::new(m);
        crate::ui::preview::render(&path, egui::vec2(660.0, 520.0), |ui| {
            ui.horizontal(|ui| {
                template_preview(ui, &t16, Shown::Ready(&template), CARD_WIDTH);
                template_preview(ui, &t16, Shown::Loading, CARD_WIDTH);
            });
            for origin in [Origin::Provided, Origin::Project, Origin::User] {
                let mark = crate::app::origin_mark(ui, origin);
                ui.add(egui::Button::new((mark, egui::RichText::new("T16").strong())).frame(false));
            }
            ui.horizontal_top(|ui| {
                let mut m = m.borrow_mut();
                m.installed_card(ui, std::slice::from_ref(&t16), CARD_WIDTH);
                m.installed_card(ui, std::slice::from_ref(&mine), CARD_WIDTH);
            });
        });
    }

    #[test]
    fn a_preview_leaves_out_optional_holes_off_by_default() {
        let t16 = crate::template::tests::t16();
        let mut template = crate::template::load(&t16).unwrap();
        // The shapes drawn, for the template as it is.
        let drawn = |template: &Template| {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(Default::default(), |ui| {
                template_preview(ui, &t16, Shown::Ready(template), CARD_WIDTH);
            });
            out.textures_delta.clear();
            (out.shapes.iter())
                .filter(|s| matches!(s.shape, egui::Shape::Path(_)))
                .count()
        };
        let all = drawn(&template);
        let holes = (template.elements.iter())
            .position(|e| e.kind == ElementKind::Holes)
            .unwrap();
        let shapes = template.elements[holes].polylines.len();
        assert!(shapes > 0);
        template.elements[holes].optional = true;
        assert_eq!(drawn(&template), all, "optional, on by default");
        template.elements[holes].off_by_default = true;
        assert_eq!(drawn(&template), all - shapes);
    }

    /// The My templates tab for the tests: the T16 the project uses and others, one with a
    /// problem.
    fn tab_scene() -> Manager {
        let mut t16 = crate::template::tests::t16();
        t16.origin = Origin::User;
        let template = crate::template::load(&t16).unwrap();
        let mut m = Manager::with(Repositories::read_from(None));
        let made = |id: &str, vendor: Option<&str>, model: Option<&str>, description: &str| {
            let mut t = t16.clone();
            t.id = id.into();
            t.name = id.into();
            t.origin = Origin::User;
            t.vendor = vendor.map(Into::into);
            t.config.model = model.map(Into::into);
            t.config.description = Some(description.into()).filter(|d: &String| !d.is_empty());
            t
        };
        let mut mine = made(
            "Mine",
            Some("Cosmox"),
            Some("T16"),
            "My own T16, with a bigger hole for the lever",
        );
        mine.problems = vec![crate::template::check::Problem {
            severity: Severity::Warning,
            text: "A warning".into(),
            layer: None,
            item: crate::template::check::Item::Outline,
        }];
        let templates = vec![
            t16.clone(),
            mine,
            made(
                "Hitbox v2",
                Some("Hit Box"),
                Some("Hitbox"),
                "Leverless, all buttons",
            ),
            made("Snack", Some("Snack Box"), Some("Micro"), ""),
            made("Plain", None, None, "No vendor"),
        ];
        m.tab = Tab::Mine;
        m.set_templates(&templates);
        m.in_use = Some(t16.id.clone());
        for t in &templates {
            (m.previews).insert(t.folder.clone(), Preview::Ready(template.clone()));
        }
        m
    }

    /// Draws the My templates tab with a few templates, to look at it:
    /// `TEMPLATE_TAB=out.png cargo test my_templates_tab_image -- --ignored`.
    #[test]
    #[ignore]
    fn my_templates_tab_image() {
        let Ok(path) = std::env::var("TEMPLATE_TAB") else {
            return;
        };
        let mut m = tab_scene();
        // Three versions of a template, one of them verified and one with a problem.
        for (i, version) in ["1.3", "1.2"].into_iter().enumerate() {
            let mut t = m.templates[i].clone();
            t.id = format!("version {version}");
            t.name = "T16".into();
            t.folder = format!("/nowhere/{version}").into();
            t.version = Some(version.into());
            let template = crate::template::load(&m.templates[0]).unwrap();
            (m.previews).insert(t.folder.clone(), Preview::Ready(template));
            m.verified.insert(t.folder.clone());
            (m.ids).insert(t.folder.clone(), ("a".into(), "cosmox-t16".into()));
            m.templates.push(t);
        }
        let problems = m.templates[1].problems.clone();
        m.templates.last_mut().unwrap().problems = problems;
        m.push_targets = vec![push_target(1, &[])];
        let m = std::cell::RefCell::new(m);
        // As wide as the window was, then narrower and wider.
        let widths = [860.0, 640.0, 1280.0, 380.0];
        crate::ui::preview::render(&path, egui::vec2(1300.0, 2000.0), |ui| {
            for width in widths {
                // Each its own ids: drawn in one frame, they would clash.
                ui.push_id(width as u32, |ui| {
                    ui.allocate_ui(egui::vec2(width, 480.0), |ui| {
                        ui.set_width(width);
                        m.borrow_mut().mine_tab(ui);
                    });
                });
            }
        });
    }

    #[test]
    fn a_cards_name_tells_its_problems_and_use() {
        let mut m = tab_scene();
        let ctx = egui::Context::default();
        // Tooltips at once: the frames here have no clock.
        ctx.all_styles_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
        for _ in 0..3 {
            frame(&ctx, &mut m, Vec::new());
        }
        let hover = |m: &mut Manager, name: &str| {
            let (_, texts) = frame(&ctx, m, Vec::new());
            let at = find(&texts, name).unwrap().center();
            frame(&ctx, m, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, m, Vec::new());
            frame(&ctx, m, Vec::new()).1
        };
        let texts = hover(&mut m, "Mine");
        assert!(find(&texts, "A warning").is_some(), "{texts:?}");
        assert!(find(&texts, tr!("TEMPLATE_IN_USE_HINT")).is_none());
        let texts = hover(&mut m, "T16");
        assert!(
            find(&texts, tr!("TEMPLATE_IN_USE_HINT")).is_some(),
            "{texts:?}"
        );
        // The latest first, those of the same time by name; the vendor field narrows them.
        m.mine_vendor = "hit box".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "Hitbox v2").is_some() && find(&texts, "Snack").is_none());
    }

    #[test]
    fn a_provided_template_isn_t_listed_but_counts_as_installed() {
        let mut m = Manager::with(Repositories::read_from(None));
        m.set_templates(&[crate::template::tests::t16()]);
        assert!(m.templates.is_empty());
        assert_eq!(m.installed.len(), 1);
        m.tab = Tab::Mine;
        let ctx = egui::Context::default();
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATES_OF_YOURS")).is_some());
    }

    #[test]
    fn previews_are_kept_while_their_files_are_unchanged() {
        let mut t16 = crate::template::tests::t16();
        t16.origin = Origin::User;
        let template = crate::template::load(&t16).unwrap();
        let mut m = Manager::with(Repositories::read_from(None));
        m.set_templates(std::slice::from_ref(&t16));
        (m.previews).insert(t16.folder.clone(), Preview::Ready(template));
        // Listed again (the app's window got the focus back): kept.
        m.set_templates(std::slice::from_ref(&t16));
        assert!(m.previews.contains_key(&t16.folder));
        // Gone from the list: dropped.
        m.set_templates(&[]);
        assert!(m.previews.is_empty());
        assert!(changed(&t16.folder).is_some());
    }

    #[test]
    fn the_window_is_resized_by_its_grip_and_keeps_its_size() {
        let mut m = Manager::with(Repositories::read_from(None));
        let ctx = egui::Context::default();
        // Placed once it has been laid out.
        for _ in 0..3 {
            frame(&ctx, &mut m, Vec::new());
        }
        let before = window_size(&ctx, SIZE_KEY);
        let start = m.grip.center();
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let end = start + egui::vec2(-40.0, 30.0);
        frame(&ctx, &mut m, vec![egui::Event::PointerMoved(start)]);
        frame(&ctx, &mut m, vec![press(start, true)]);
        frame(&ctx, &mut m, vec![egui::Event::PointerMoved(end)]);
        frame(&ctx, &mut m, vec![press(end, false)]);
        // Centered, it changes by twice the drag: narrower and higher.
        let after = window_size(&ctx, SIZE_KEY);
        assert_eq!([after[0], after[1]], [before[0] - 80.0, before[1] + 60.0]);
        // Drawn at that size: the grip followed the pointer.
        for _ in 0..2 {
            frame(&ctx, &mut m, Vec::new());
        }
        assert!(
            (m.grip.center() - end).length() < 1.0,
            "{:?} {end:?}",
            m.grip.center()
        );
        // Never smaller than two cards, nor larger than the app's window.
        ctx.data_mut(|d| {
            d.insert_persisted(egui::Id::unique(SIZE_KEY), egui::vec2(10.0, 10_000.0))
        });
        frame(&ctx, &mut m, Vec::new());
        let [w, h] = window_size(&ctx, SIZE_KEY);
        assert_eq!(w, MIN_WIDTH);
        assert!(h < 800.0);
    }

    #[test]
    fn the_window_is_moved_by_its_title_bar_and_stays_in_the_app() {
        let mut m = Manager::with(Repositories::read_from(None));
        let ctx = egui::Context::default();
        // Placed by its size of the frame before: settled after a few.
        for _ in 0..6 {
            frame(&ctx, &mut m, Vec::new());
        }
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let title = find(&texts, tr!("TEMPLATES_TITLE")).unwrap();
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let drag = |m: &mut Manager, from: egui::Pos2, by: egui::Vec2| {
            frame(&ctx, m, vec![egui::Event::PointerMoved(from)]);
            frame(&ctx, m, vec![press(from, true)]);
            frame(&ctx, m, vec![egui::Event::PointerMoved(from + by)]);
            frame(&ctx, m, vec![press(from + by, false)]);
            for _ in 0..2 {
                frame(&ctx, m, Vec::new());
            }
        };
        let grip = m.grip;
        drag(&mut m, title.center(), egui::vec2(-20.0, 15.0));
        assert!((m.grip.center() - (grip.center() + egui::vec2(-20.0, 15.0))).length() < 1.0);
        // Never out of the app's window, however far it is dragged.
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let title = find(&texts, tr!("TEMPLATES_TITLE")).unwrap();
        drag(&mut m, title.center(), egui::vec2(5000.0, 5000.0));
        assert!(
            m.grip.max.x <= 1000.0 && m.grip.max.y <= 800.0,
            "{:?}",
            m.grip
        );
        // A double click centers it again.
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let at = find(&texts, tr!("TEMPLATES_TITLE")).unwrap().center();
        frame(&ctx, &mut m, vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            frame(&ctx, &mut m, vec![press(at, true)]);
            frame(&ctx, &mut m, vec![press(at, false)]);
        }
        for _ in 0..4 {
            frame(&ctx, &mut m, Vec::new());
        }
        assert!((m.grip.center() - grip.center()).length() < 1.0);
    }

    #[test]
    fn the_vendor_and_model_fields_narrow_the_templates_shown() {
        assert!(picked_by(Some("Cosmox"), Some("T16"), "", ""));
        assert!(picked_by(Some("Cosmox"), Some("T16"), " cosmox ", "t16"));
        assert!(!picked_by(Some("Cosmox"), Some("T16"), "Cos", ""));
        assert!(!picked_by(None, Some("T16"), "Cosmox", ""));
        assert!(!picked_by(Some("Cosmox"), None, "", "T16"));
        assert_eq!(distinct(["b", "A", "a", " ", "B "].into_iter()), ["A", "b"]);
        // In the My templates tab, one vendor's templates only.
        let mut m = Manager::with(Repositories::read_from(None));
        m.tab = Tab::Mine;
        let mut t16 = crate::template::tests::t16();
        t16.origin = Origin::User;
        let mut other = t16.clone();
        other.id = "other".into();
        other.name = "Other".into();
        other.vendor = Some("Hit Box".into());
        m.set_templates(&[t16, other]);
        let ctx = egui::Context::default();
        wait(&ctx, &mut m, |_, m| {
            (m.previews.values()).all(|p| matches!(p, Preview::Ready(_))) && !m.previews.is_empty()
        });
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "T16").is_some() && find(&texts, "Other").is_some());
        m.mine_vendor = "hit box".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "T16").is_none() && find(&texts, "Other").is_some());
    }

    #[test]
    fn the_my_templates_tab_shows_each_template_with_its_preview() {
        let mut m = Manager::with(Repositories::read_from(None));
        assert_eq!(m.tab, Tab::Available);
        m.tab = Tab::Mine;
        let mut t16 = crate::template::tests::t16();
        t16.origin = Origin::User;
        let mut mine = crate::template::tests::t16();
        mine.id = "my stick".into();
        mine.origin = Origin::User;
        mine.name = "My stick".into();
        let mut project = crate::template::tests::t16();
        project.origin = Origin::Project;
        project.name = "Project's own".into();
        m.set_templates(&[t16, mine, project]);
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
        // Each icon button asks the app for its action on its card's template. The mark on the template the project uses isn't a
        // button.
        m.in_use = Some("cosmox - T16".into());
        frame(&ctx, &mut m, Vec::new());
        let buttons = m.card_buttons.clone();
        assert_eq!(buttons.len(), 8, "four on each card");
        let mut asked = Vec::new();
        for (id, action, rect) in buttons {
            let outcome = click(&ctx, &mut m, rect.center());
            let expected = match action {
                CardAction::Edit => matches!(&outcome, Outcome::Edit(i) if *i == id),
                CardAction::OpenFolder => matches!(&outcome, Outcome::OpenFolder(i) if *i == id),
                CardAction::Export => matches!(&outcome, Outcome::Export(i) if *i == id),
                CardAction::Delete => matches!(&outcome, Outcome::Delete(i) if *i == id),
                CardAction::Push => matches!(&outcome, Outcome::Push(i) if *i == id),
                // Only for one of a repository.
                CardAction::Compare => false,
                CardAction::Choose => matches!(&outcome, Outcome::Choose(i) if *i == id),
            };
            if expected {
                asked.push((id, action));
            } else {
                assert!(matches!(outcome, Outcome::Open), "{id} {action:?}");
            }
        }
        assert_eq!(asked.len(), 8, "{asked:?}");
        // New template, at the top.
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let new = find(&texts, tr!("NEW_TEMPLATE")).unwrap();
        assert!(matches!(click(&ctx, &mut m, new.center()), Outcome::New));
        // The search leaves out what doesn't match.
        m.mine_filter = "stick".into();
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
                (true, false) => picture(ui, &Shown::Loading, CARD_WIDTH, PICTURE_RATIO),
                (false, false) => picture(ui, &Shown::Missing, CARD_WIDTH, PICTURE_RATIO),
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
        assert!(m.installed.iter().all(|i| i.of.is_none()));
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
        let install = find(&texts, tr!("ADD_TO_MY_TEMPLATES")).unwrap();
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
        assert_eq!(
            imported.copied_from,
            Some((url.clone(), "cosmox-t16".to_owned()))
        );
        // Opened to choose a new project's template, the page's button creates it with the
        // same download, given to create the project with, not to install.
        m.choosing = Some(ChoiceFor::NewProject);
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("ADD_TO_MY_TEMPLATES")).is_none());
        let create = find(&texts, tr!("CREATE_PROJECT")).unwrap();
        click(&ctx, &mut m, create.center());
        let outcome = wait(&ctx, &mut m, |o, m| {
            !matches!(o, Outcome::Open) || m.download_error.is_some()
        });
        assert!(m.download_error.is_none(), "{:?}", m.download_error);
        assert!(matches!(outcome, Outcome::ChooseDownloaded(i) if i.id == "cosmox-t16"));
    }

    /// Draws the window as New project opens it (its My templates tab, then an Available
    /// tab whose list can't be read), to look at it:
    /// `CHOOSE_TEMPLATE=out.png cargo test choose_template_image -- --ignored`.
    #[test]
    #[ignore]
    fn choose_template_image() {
        let Ok(path) = std::env::var("CHOOSE_TEMPLATE") else {
            return;
        };
        let mut m = tab_scene();
        (m.choosing, m.in_use) = (Some(ChoiceFor::NewProject), None);
        for t in &m.templates {
            m.verified.insert(t.folder.clone());
        }
        m.repos.push(Repo {
            index: Fetch::Failed("no network".into()),
            url: "https://example.com/templates.json".into(),
        });
        let m = std::cell::RefCell::new(m);
        crate::ui::preview::render(&path, egui::vec2(900.0, 1000.0), |ui| {
            for width in [860.0, 440.0] {
                ui.push_id(width as u32, |ui| {
                    ui.allocate_ui(egui::vec2(width, 400.0), |ui| {
                        ui.set_width(width);
                        m.borrow_mut().mine_tab(ui);
                    });
                });
            }
            m.borrow_mut().available(ui);
        });
    }

    #[test]
    fn choosing_a_project_s_template_shows_only_create_project_on_each_card() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        m.choosing = Some(ChoiceFor::NewProject);
        m.push_targets = vec![push_target(1, &[])];
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("CHOOSE_TEMPLATE_TITLE")).is_some());
        assert!(find(&texts, tr!("NEW_TEMPLATE")).is_none());
        assert!(find(&texts, tr!("IMPORT_TEMPLATE")).is_some());
        let buttons = m.card_buttons.clone();
        assert_eq!(buttons.len(), 1);
        assert_eq!(buttons[0].1, CardAction::Choose);
        let outcome = click(&ctx, &mut m, buttons[0].2.center());
        assert!(matches!(outcome, Outcome::Choose(id) if id == "acme pad"));
        // Without any of the user's: what else to do, New template not being there.
        m.set_templates(&[]);
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATES_OF_YOURS_TO_CHOOSE")).is_some());
    }

    #[test]
    fn the_tour_s_template_is_alone_and_needs_no_repository() {
        let ctx = egui::Context::default();
        let t16 = crate::template::tests::t16();
        let mut m = Manager::to_choose(&[], ChoiceFor::NewProject, Some(t16.clone()));
        assert!(m.repos.is_empty() && m.on_available());
        wait(&ctx, &mut m, |_, m| {
            (m.previews.values()).all(|p| matches!(p, Preview::Ready(_))) && !m.previews.is_empty()
        });
        frame(&ctx, &mut m, Vec::new());
        let buttons = m.card_buttons.clone();
        assert_eq!(buttons.len(), 1);
        let outcome = click(&ctx, &mut m, buttons[0].2.center());
        assert!(matches!(outcome, Outcome::Choose(id) if id == t16.id));
    }

    #[test]
    fn a_failed_download_offers_to_retry_or_to_import() {
        let ctx = egui::Context::default();
        let mut m = Manager::with(Repositories::read_from(None));
        // Nothing answers there.
        let url = "http://127.0.0.1:9/templates.json".to_owned();
        m.repos.push(Repo {
            index: Fetch::Failed("no network".into()),
            url: url.clone(),
        });
        // The list itself.
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let retry = find(&texts, tr!("RETRY_DOWNLOAD")).unwrap();
        click(&ctx, &mut m, retry.center());
        assert!(matches!(m.repos[0].index, Fetch::Loading(_)));
        // A template of it.
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": "T16", "vendor": "Cosmox",
                "description": "", "versions": [{"version": "1.0",
                    "file": {"url": "t16.zip", "sha256": "0".repeat(64), "size": 1}}]}]
        });
        let index = repository::parse(&index.to_string(), &url).unwrap();
        let entry = index.templates[0].clone();
        m.repos[0].index = Fetch::Ready(index);
        m.install(&url, &entry, entry.versions[0].clone());
        wait(&ctx, &mut m, |_, m| m.download_error.is_some());
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        // Under the error: the other one is at the top of the window.
        let import = (texts.iter().rev())
            .find(|(t, _)| t == tr!("IMPORT_TEMPLATE"))
            .unwrap();
        assert!(matches!(
            click(&ctx, &mut m, import.1.center()),
            Outcome::Import
        ));
        let retry = find(&texts, tr!("RETRY_DOWNLOAD")).unwrap();
        click(&ctx, &mut m, retry.center());
        assert!(m.download.is_some() && m.download_error.is_none());
    }

    #[test]
    fn the_refresh_button_downloads_the_repository_s_list_again() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-refresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": "T16", "vendor": "Cosmox",
                "description": "", "versions": [{"version": "1.0",
                    "file": {"url": "t16.zip", "sha256": "0".repeat(64), "size": 1}}]}]
        });
        let listing =
            r#"{"format": 1, "published": "https://example.com/t.json", "templates": []}"#;
        let base = serve(vec![
            ("templates.json", index.to_string().into_bytes()),
            ("api/upload", listing.as_bytes().to_vec()),
        ]);
        let url = format!("{base}templates.json");
        let mut settings = Repositories::read_from(Some(dir.join("repos.json")));
        settings.remove(repository::OFFICIAL);
        let mut m = Manager::with(settings);
        m.tab = Tab::Available;
        // The list as it was read before the template was added to it.
        let old = r#"{"format": 1, "name": "Local", "templates": []}"#;
        m.repos.push(Repo {
            index: Fetch::Ready(repository::parse(old, &url).unwrap()),
            url: url.clone(),
        });
        let ctx = egui::Context::default();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "T16").is_none());
        // The window is placed once its size is known: the button too.
        frame(&ctx, &mut m, Vec::new());
        let refresh = m.refresh_button.center();
        click(&ctx, &mut m, refresh);
        assert!(matches!(m.repos[0].index, Fetch::Loading(_)));
        // The push targets are asked for again too.
        assert!(m.probing.is_some());
        wait(&ctx, &mut m, |_, m| {
            matches!(m.repos[0].index, Fetch::Ready(_)) && m.probing.is_none()
        });
        assert_eq!(m.push_targets().len(), 1);
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let _ = std::fs::remove_dir_all(&dir);
        assert!(find(&texts, "T16").is_some());
    }

    /// A push target at `port` holding `templates`, published at the official address.
    fn push_target(port: u16, templates: &[&str]) -> upload::Target {
        upload::Target {
            index_url: format!("http://127.0.0.1:{port}/templates.json"),
            api: format!("http://127.0.0.1:{port}/api/upload"),
            published: repository::OFFICIAL.to_owned(),
            templates: templates.iter().map(|t| t.to_string()).collect(),
        }
    }

    /// The window on its My templates tab with one ("Acme Pad", folder "acme pad"), its
    /// preview read.
    fn push_scene(ctx: &egui::Context) -> Manager {
        let mut m = Manager::with(Repositories::read_from(None));
        let mut mine = crate::template::tests::t16();
        mine.id = "acme pad".into();
        mine.origin = Origin::User;
        mine.vendor = Some("Acme".into());
        mine.name = "Pad".into();
        m.tab = Tab::Mine;
        m.set_templates(&[crate::template::tests::t16(), mine]);
        wait(ctx, &mut m, |_, m| {
            (m.previews.values()).all(|p| matches!(p, Preview::Ready(_))) && !m.previews.is_empty()
        });
        m
    }

    fn pushes(m: &Manager) -> Vec<String> {
        (m.card_buttons.iter())
            .filter(|(_, a, _)| *a == CardAction::Push)
            .map(|(id, _, _)| id.clone())
            .collect()
    }

    #[test]
    fn the_push_button_shows_only_with_a_target() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        frame(&ctx, &mut m, Vec::new());
        assert!(pushes(&m).is_empty(), "no push target");
        m.push_targets = vec![push_target(1, &[])];
        frame(&ctx, &mut m, Vec::new());
        assert_eq!(pushes(&m), vec!["acme pad".to_owned()]);
    }

    #[test]
    fn clicking_push_gives_its_outcome() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        m.push_targets = vec![push_target(1, &[])];
        frame(&ctx, &mut m, Vec::new());
        let (_, _, rect) = (m.card_buttons.iter())
            .find(|(_, a, _)| *a == CardAction::Push)
            .cloned()
            .unwrap();
        let outcome = click(&ctx, &mut m, rect.center());
        assert!(matches!(&outcome, Outcome::Push(id) if id == "acme pad"));
        // While a push goes on, its card shows a spinner, and no other push starts.
        m.pushing = Some("acme pad".into());
        frame(&ctx, &mut m, Vec::new());
        assert!(pushes(&m).is_empty());
    }

    /// The window on its My templates tab with a version of `cosmox-t16`, of a repository
    /// that offers two others, served from `base` (empty: not served).
    fn compare_scene(ctx: &egui::Context, base: &str, zip: &[u8]) -> Manager {
        let d = listed(String::new(), zip);
        let file = serde_json::json!({"url": "t16.zip", "sha256": d.sha256, "size": d.size});
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": "T16", "vendor": "Cosmox",
                "versions": [{"version": "1.0", "file": file}, {"version": "1.1", "file": file}]}]
        });
        let url = format!("{base}templates.json");
        let mut m = push_scene(ctx);
        m.repos.push(Repo {
            index: Fetch::Ready(repository::parse(&index.to_string(), &url).unwrap()),
            url: url.clone(),
        });
        let folder = m.templates[0].folder.clone();
        m.ids.insert(folder, (url, "cosmox-t16".into()));
        m
    }

    fn compare_button(m: &Manager) -> Option<egui::Rect> {
        (m.card_buttons.iter())
            .find(|(_, a, _)| *a == CardAction::Compare)
            .map(|(_, _, r)| *r)
    }

    #[test]
    fn a_template_of_a_repository_is_compared_with_the_version_picked() {
        let dir = crate::files::scratch::dir().unwrap();
        let path = dir.join("compare-t16.zip");
        crate::template::archive::export(&crate::template::tests::t16(), &path).unwrap();
        let zip = std::fs::read(&path).unwrap();
        let base = serve(vec![("t16.zip", zip.clone())]);
        let ctx = egui::Context::default();
        let mut m = compare_scene(&ctx, &base, &zip);
        frame(&ctx, &mut m, Vec::new());
        let button = compare_button(&m).expect("its button");
        click(&ctx, &mut m, button.center());
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let latest = tr!("COMPARE_LATEST_VERSION", version = "1.1");
        assert!(find(&texts, &latest).is_some(), "{texts:?}");
        m.compare.as_mut().unwrap().version = "1.0".into();
        let compare = find(&texts, tr!("COMPARE_TEMPLATES")).unwrap();
        click(&ctx, &mut m, compare.center());
        let outcome = wait(&ctx, &mut m, |o, _| !matches!(o, Outcome::Open));
        assert!(matches!(outcome, Outcome::Compare(id, _) if id == "acme pad"));
        assert!(m.compare.is_none());
    }

    #[test]
    fn a_failed_comparison_is_told_and_can_be_canceled() {
        let ctx = egui::Context::default();
        // Nothing answers there.
        let mut m = compare_scene(&ctx, "http://127.0.0.1:1/", b"unique to this test");
        m.ask_compare("acme pad");
        for _ in 0..2 {
            frame(&ctx, &mut m, Vec::new());
        }
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let compare = find(&texts, tr!("COMPARE_TEMPLATES")).unwrap();
        click(&ctx, &mut m, compare.center());
        wait(&ctx, &mut m, |_, m| {
            m.compare.as_ref().is_some_and(|d| d.error.is_some())
        });
        for _ in 0..2 {
            frame(&ctx, &mut m, Vec::new());
        }
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let cancel = find(&texts, tr!("CANCEL")).unwrap();
        click(&ctx, &mut m, cancel.center());
        assert!(m.compare.is_none());
    }

    #[test]
    fn only_a_template_a_listed_repository_offers_can_be_compared() {
        let ctx = egui::Context::default();
        let mut m = compare_scene(&ctx, "http://127.0.0.1:1/", b"zip");
        let mine = m.templates[0].clone();
        assert!(m.in_repository(&mine).is_some());
        // Known by the address its local server publishes at, not listed itself.
        let of = |url: &str| (url.to_owned(), "cosmox-t16".to_owned());
        m.ids.insert(mine.folder.clone(), of(repository::OFFICIAL));
        assert!(m.in_repository(&mine).is_none());
        m.push_targets = vec![push_target(1, &["cosmox-t16"])];
        assert!(m.in_repository(&mine).is_some());
        // Not one without a repository.
        m.ids.clear();
        frame(&ctx, &mut m, Vec::new());
        assert!(m.in_repository(&mine).is_none() && compare_button(&m).is_none());
    }

    /// A template of the Available tab named `name`, one of the user's too.
    fn card_scene(name: &str) -> (Manager, Entry) {
        let d = listed(String::new(), b"zip");
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": name, "vendor": "Cosmox",
                "versions": [{"version": "1.0",
                    "file": {"url": "t16.zip", "sha256": d.sha256, "size": d.size}}]}]
        });
        let url = "http://127.0.0.1:1/templates.json";
        let entry = repository::parse(&index.to_string(), url)
            .unwrap()
            .templates[0]
            .clone();
        let mut m = Manager::with(Repositories::read_from(None));
        let mut mine = crate::template::tests::t16();
        mine.origin = Origin::User;
        m.set_installed(&[mine]);
        m.installed[0].of = Some((url.into(), "cosmox-t16".into()));
        (m, entry)
    }

    #[test]
    fn a_card_says_in_my_templates_or_shows_the_person_alone_beside_a_long_name() {
        let ctx = egui::Context::default();
        let said = |name: &str| {
            let (mut m, entry) = card_scene(name);
            let mut out = ctx.run_ui(Default::default(), |ui| {
                m.card(ui, "http://127.0.0.1:1/templates.json", &entry, CARD_WIDTH);
            });
            out.textures_delta.clear();
            (out.shapes.iter()).any(|s| match &s.shape {
                egui::Shape::Text(t) => t.galley.text() == tr!("IN_MY_TEMPLATES_MARK"),
                _ => false,
            })
        };
        assert!(said("T16"));
        assert!(!said("A controller with quite a long name"));
    }

    /// Draws two cards of the Available tab, to look at their mark:
    /// `AVAILABLE_CARDS=out.png cargo test available_cards_image -- --ignored`.
    #[test]
    #[ignore]
    fn available_cards_image() {
        let Ok(path) = std::env::var("AVAILABLE_CARDS") else {
            return;
        };
        let scenes = ["T16", "A controller with quite a long name"].map(card_scene);
        let scenes = std::cell::RefCell::new(scenes);
        crate::ui::preview::render(&path, egui::vec2(460.0, 240.0), |ui| {
            ui.horizontal_top(|ui| {
                for (m, entry) in scenes.borrow_mut().iter_mut() {
                    ui.push_id(entry.name.clone(), |ui| {
                        m.card(ui, "http://127.0.0.1:1/templates.json", entry, CARD_WIDTH);
                    });
                }
            });
        });
    }

    /// Draws a card with all its buttons and the question of Compare, to look at them:
    /// `COMPARE_DIALOG=out.png cargo test compare_dialog_image -- --ignored`.
    #[test]
    #[ignore]
    fn compare_dialog_image() {
        let Ok(path) = std::env::var("COMPARE_DIALOG") else {
            return;
        };
        let mut m = compare_scene(&egui::Context::default(), "http://127.0.0.1:1/", b"zip");
        m.push_targets = vec![push_target(1, &[])];
        let mine = m.templates[0].clone();
        m.verified.insert(mine.folder.clone());
        let m = std::cell::RefCell::new(m);
        crate::ui::preview::render(&path, egui::vec2(260.0, 260.0), |ui| {
            let mut m = m.borrow_mut();
            m.installed_card(
                ui,
                std::slice::from_ref(&mine),
                CARD_MIN_WIDTH - 2.0 * CARD_MARGIN,
            );
        });
        m.borrow_mut().ask_compare("acme pad");
        // A card as wide as they usually are.
        let wide = path.replace(".png", "-wide.png");
        crate::ui::preview::render(&wide, egui::vec2(300.0, 300.0), |ui| {
            let mut m = m.borrow_mut();
            m.installed_card(ui, std::slice::from_ref(&mine), 250.0);
        });
        let path = path.replace(".png", "-dialog.png");
        crate::ui::preview::render(&path, egui::vec2(420.0, 200.0), |ui| {
            m.borrow_mut().compare_dialog(ui.ctx(), true);
        });
    }

    #[test]
    fn the_dialog_suggests_an_id_and_checks_it() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        m.ask_push("acme pad".into(), vec![push_target(1, &[])], None);
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("PUSH_TEMPLATE_DIALOG_TITLE")).is_some());
        assert!(find(&texts, "acme-pad").is_some(), "the suggested id");
        assert!(find(&texts, tr!("PUSH_TEMPLATE_ID_INVALID")).is_none());
        // An id against the rule: said, and Push does nothing.
        m.push_dialog.as_mut().unwrap().id = "Bad Id".into();
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("PUSH_TEMPLATE_ID_INVALID")).is_some());
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        assert!(matches!(click(&ctx, &mut m, push.center()), Outcome::Open));
        assert!(m.push_dialog.is_some());
        // A valid one: pushed there, its source to be recorded.
        m.push_dialog.as_mut().unwrap().id = "acme-pad-2".into();
        // Centered again, once lower without the message.
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        let outcome = click(&ctx, &mut m, push.center());
        let Outcome::PushTo {
            folder,
            target,
            id,
            record,
            replace,
        } = outcome
        else {
            panic!("not pushed");
        };
        assert_eq!(
            (folder.as_str(), id.as_str(), record),
            ("acme pad", "acme-pad-2", true)
        );
        assert!(
            !replace,
            "an earlier version is never put over a later one unasked"
        );
        assert_eq!(target.index_url, push_target(1, &[]).index_url);
        assert!(m.push_dialog.is_none());
    }

    #[test]
    fn a_push_asked_for_as_a_download_ends_comes_next() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        m.ask_push("acme pad".into(), vec![push_target(1, &[])], None);
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        // The download ends in the frame of the click.
        let imported = || {
            let dir =
                std::env::temp_dir().join(format!("artwork-push-download-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let zip = dir.join("t16.zip");
            crate::template::archive::export(&crate::template::tests::t16(), &zip).unwrap();
            let read = crate::template::archive::import(&zip).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            read
        };
        let done = imported();
        let handle = std::thread::spawn(move || Ok(done));
        while !handle.is_finished() {
            std::thread::yield_now();
        }
        let press = |pressed| egui::Event::PointerButton {
            pos: push.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&ctx, &mut m, vec![egui::Event::PointerMoved(push.center())]);
        frame(&ctx, &mut m, vec![press(true)]);
        m.download = Some(Job {
            name: "T16".into(),
            handle,
        });
        let (outcome, _) = frame(&ctx, &mut m, vec![press(false)]);
        assert!(matches!(outcome, Outcome::Install(_)));
        assert!(m.push_dialog.is_none());
        let (outcome, _) = frame(&ctx, &mut m, Vec::new());
        assert!(matches!(&outcome, Outcome::PushTo { id, .. } if id == "acme-pad"));
        let (outcome, _) = frame(&ctx, &mut m, Vec::new());
        assert!(matches!(outcome, Outcome::Open), "pushed once");
    }

    #[test]
    fn an_id_the_repository_has_is_only_for_a_version_of_it() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        let target = push_target(1, &["acme-pad"]);
        m.ask_push("acme pad".into(), vec![target.clone()], None);
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("PUSH_TEMPLATE_ID_TAKEN")).is_some());
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        assert!(matches!(click(&ctx, &mut m, push.center()), Outcome::Open));
        // Said to be a version of it: pushed there.
        let tick = find(&texts, tr!("PUSH_TEMPLATE_VERSION_OF")).unwrap();
        click(&ctx, &mut m, tick.center());
        let push = click(&ctx, &mut m, push.center());
        assert!(matches!(push, Outcome::PushTo { id, .. } if id == "acme-pad"));
        // Another of the user's is that one: refused, whatever is ticked.
        let mut other = m.templates[0].clone();
        other.id = "other".into();
        other.name = "Other".into();
        other.origin = Origin::User;
        other.version = Some("1.3".into());
        other.folder = "/nowhere/other".into();
        (m.ids).insert(
            other.folder.clone(),
            (target.published.clone(), "acme-pad".into()),
        );
        m.templates.push(other);
        m.ask_push("acme pad".into(), vec![target], None);
        m.push_dialog.as_mut().unwrap().version_of = true;
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(
            texts.iter().any(|(t, _)| t.contains("Other 1.3")),
            "{texts:?}"
        );
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        assert!(matches!(click(&ctx, &mut m, push.center()), Outcome::Open));
    }

    #[test]
    fn another_repository_picked_asks_again_whether_it_is_a_version() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        let targets = vec![push_target(1, &["acme-pad"]), push_target(2, &["acme-pad"])];
        let shown = |i: usize| targets[i].shown().to_owned();
        m.ask_push("acme pad".into(), targets.clone(), None);
        m.push_dialog.as_mut().unwrap().version_of = true;
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        click(&ctx, &mut m, find(&texts, &shown(0)).unwrap().center());
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        click(&ctx, &mut m, find(&texts, &shown(1)).unwrap().center());
        let d = m.push_dialog.as_ref().unwrap();
        assert_eq!((d.target, d.version_of), (1, false));
    }

    #[test]
    fn a_template_installed_from_a_local_server_is_known_by_its_published_address() {
        let mut m = Manager::with(Repositories::read_from(None));
        let target = push_target(1, &["acme-pad"]);
        let hash = "0".repeat(64);
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "acme-pad", "name": "Renamed since", "vendor": "Acme",
                "versions": [{"version": "1.1",
                    "file": {"url": "pad.zip", "sha256": hash, "size": 1}}]}]
        });
        let index = repository::parse(&index.to_string(), &target.index_url).unwrap();
        let entry = &index.templates[0];
        m.installed = vec![Installed {
            template: crate::template::tests::t16(),
            key: ("acme".into(), "pad".into()),
            version: Some("1.0".into()),
            origin: Origin::Provided,
            of: Some((target.published.clone(), "acme-pad".into())),
        }];
        assert!(m.installs(&target.index_url, entry).is_empty());
        m.push_targets = vec![target.clone()];
        let found = vec![(Some("1.0".to_owned()), vec![Origin::Provided])];
        assert_eq!(m.installs(&target.index_url, entry), found);
        // Another repository's template of that id isn't it.
        assert!(m.installs("https://other.example/t.json", entry).is_empty());
    }

    /// The Available tab of a repository with a template, "Pad", at 1.9 and 1.10.
    fn available_scene() -> (Manager, &'static str) {
        let url = "https://example.com/t.json";
        let file = serde_json::json!({"url": "pad.zip", "sha256": "0".repeat(64), "size": 1});
        let index = serde_json::json!({
            "format": 1, "name": "Some",
            "templates": [{"id": "acme-pad", "name": "Pad", "vendor": "Acme",
                "versions": [{"version": "1.10", "verified": true, "file": file},
                    {"version": "1.9", "changes": "Larger", "file": file}]}]
        });
        let mut settings = Repositories::read_from(None);
        settings.remove(repository::OFFICIAL);
        let mut m = Manager::with(settings);
        m.tab = Tab::Available;
        m.repos.push(Repo {
            url: url.into(),
            index: Fetch::Ready(repository::parse(&index.to_string(), url).unwrap()),
        });
        (m, url)
    }

    fn install_of(version: &str, origin: Origin, of: Option<&str>) -> Installed {
        let mut template = crate::template::tests::t16();
        template.version = Some(version.into());
        template.origin = origin;
        Installed {
            key: ("acme".into(), "pad".into()),
            version: Some(version.into()),
            origin,
            of: of.map(|url| (url.to_owned(), "acme-pad".to_owned())),
            template,
        }
    }

    #[test]
    fn an_installed_version_not_offered_is_picked_to_see_its_preview() {
        let (mut m, url) = available_scene();
        let ctx = egui::Context::default();
        m.installed = vec![
            install_of("1.11", Origin::Provided, Some(url)),
            install_of("1.11", Origin::User, Some(url)),
        ];
        m.selected = Some("acme-pad".into());
        let entry = match &m.repos[0].index {
            Fetch::Ready(index) => index.templates[0].clone(),
            _ => unreachable!(),
        };
        // The latest offered by default, not the later one installed.
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(m.picked_install(url, &entry).is_none() && m.previews.is_empty());
        // Both are in the drop-down.
        let label = find(&texts, tr!("TEMPLATE_VERSION_LABEL")).unwrap();
        let shown = (texts.iter())
            .find(|(t, r)| t == "1.10" && (r.center().y - label.center().y).abs() < 4.0)
            .expect("the version picked")
            .1;
        click(&ctx, &mut m, shown.center());
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        let item = (texts.iter())
            .find(|(t, r)| t == "1.11" && r.left() > label.right())
            .expect("the installed version, in the list")
            .1;
        click(&ctx, &mut m, item.center());
        // Yours is shown, by its preview, with nothing to install.
        let local = m.picked_install(url, &entry).expect("the installed one");
        assert_eq!(local.origin, Origin::User);
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(m.previews.contains_key(&local.folder));
        let install = find(&texts, tr!("ADD_TO_MY_TEMPLATES")).unwrap();
        click(&ctx, &mut m, install.center());
        assert!(m.download.is_none());
        // Not installed any more: the latest offered again.
        m.installed.clear();
        assert!(m.picked_install(url, &entry).is_none());
        assert_eq!(m.picked(url, &entry).unwrap().version, "1.10");
    }

    #[test]
    fn installed_versions_have_a_badge_yours_or_provided() {
        let (mut m, url) = available_scene();
        let ctx = egui::Context::default();
        let texts = |m: &mut Manager| {
            frame(&ctx, m, Vec::new());
            frame(&ctx, m, Vec::new()).1
        };
        // How many badges.
        let badges = |texts: &[(String, egui::Rect)]| {
            let mark = tr!("IN_MY_TEMPLATES_MARK");
            texts.iter().filter(|(t, _)| t == mark).count()
        };
        m.installed = vec![
            install_of("1.2", Origin::Provided, None),
            install_of("1.9", Origin::Provided, Some(url)),
            install_of("1.9", Origin::User, Some(url)),
            install_of("1.10", Origin::User, Some(url)),
            // One of the user's that isn't known to be a version of it doesn't count.
            install_of("1.11", Origin::User, None),
        ];
        // The card has the latest version offered only, and says that some are installed on
        // the row of its name, not of that version.
        let shown = texts(&mut m);
        let latest = find(&shown, "1.10").unwrap();
        assert!(find(&shown, "1.9").is_none());
        assert_eq!(badges(&shown), 1);
        let name = find(&shown, "Pad").unwrap();
        let mark = (shown.iter())
            .rfind(|(t, _)| t == tr!("IN_MY_TEMPLATES_MARK"))
            .unwrap()
            .1;
        assert!((mark.center().y - name.center().y).abs() < 2.0 && mark.left() > name.right());
        assert!(mark.bottom() < latest.top());
        // None is.
        let installed = std::mem::take(&mut m.installed);
        assert_eq!(badges(&texts(&mut m)), 0);
        m.installed = installed;
        let entry = match &m.repos[0].index {
            Fetch::Ready(index) => index.templates[0].clone(),
            _ => unreachable!(),
        };
        let version = |v: &str| Some(v.to_owned());
        assert_eq!(
            m.installs(url, &entry),
            [
                (version("1.10"), vec![Origin::User]),
                (version("1.9"), vec![Origin::User, Origin::Provided]),
                (version("1.2"), vec![Origin::Provided]),
            ]
        );
        // Its page: the version picked, then each installed, 1.2 not offered any more.
        m.selected = Some("acme-pad".into());
        let shown = texts(&mut m);
        assert!(find(&shown, "1.2").is_some(), "{shown:?}");
        assert_eq!(badges(&shown), 3, "{shown:?}");
        assert!(find(&shown, tr!("TEMPLATE_PROVIDED_MARK")).is_some());
    }

    /// Draws the Available tab's cards and a template's page, to look at them:
    /// `TEMPLATE_AVAILABLE=out.png cargo test available_tab_image -- --ignored`.
    #[test]
    #[ignore]
    fn available_tab_image() {
        let Ok(path) = std::env::var("TEMPLATE_AVAILABLE") else {
            return;
        };
        let (mut m, url) = available_scene();
        m.installed = vec![
            install_of("1.2", Origin::Provided, None),
            install_of("1.9", Origin::Provided, Some(url)),
            install_of("1.9", Origin::User, Some(url)),
        ];
        let m = std::cell::RefCell::new(m);
        crate::ui::preview::render(&path, egui::vec2(880.0, 900.0), |ui| {
            for (i, page) in [None, Some("acme-pad".to_owned())].into_iter().enumerate() {
                ui.push_id(i, |ui| {
                    ui.allocate_ui(egui::vec2(860.0, 500.0), |ui| {
                        ui.set_width(860.0);
                        let mut m = m.borrow_mut();
                        m.selected = page;
                        m.available(ui);
                    });
                });
            }
        });
    }

    #[test]
    fn a_push_over_the_same_or_a_later_version_is_asked_about() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        let ask = |m: &mut Manager| {
            m.ask_replace(Replace {
                folder: "acme pad".into(),
                target: push_target(1, &["acme-pad"]),
                id: "acme-pad".into(),
                record: false,
                theirs: Some("1.3".into()),
                yours: "1.2".into(),
            });
            frame(&ctx, m, Vec::new());
            frame(&ctx, m, Vec::new()).1
        };
        let texts = ask(&mut m);
        let cancel = find(&texts, tr!("CANCEL")).unwrap();
        assert!(matches!(
            click(&ctx, &mut m, cancel.center()),
            Outcome::Open
        ));
        assert!(m.replace.is_none());
        let texts = ask(&mut m);
        let replace = find(&texts, tr!("PUSH_TEMPLATE_REPLACE")).unwrap();
        let push = click(&ctx, &mut m, replace.center());
        assert!(matches!(push, Outcome::PushTo { replace: true, .. }));
    }

    #[test]
    fn the_versions_of_a_template_share_a_card() {
        let t16 = crate::template::tests::t16();
        let made = |id: &str, version: &str| {
            let mut t = t16.clone();
            t.id = id.into();
            t.folder = format!("/nowhere/{id}").into();
            t.origin = Origin::User;
            t.version = Some(version.into());
            t
        };
        let mut m = Manager::with(Repositories::read_from(None));
        m.templates = vec![
            made("older", "1.9"),
            made("alone", "1.2"),
            made("mine", "1.10"),
            made("elsewhere", "1.0"),
        ];
        for (id, repository) in [("older", "a"), ("mine", "a"), ("elsewhere", "b")] {
            let of = (repository.to_owned(), "cosmox-t16".to_owned());
            m.ids.insert(format!("/nowhere/{id}").into(), of);
        }
        let ids: Vec<Vec<String>> = (m.groups().iter())
            .map(|g| g.iter().map(|t| t.id.clone()).collect())
            .collect();
        // The latest first; one without an id, or of another repository, by itself.
        assert_eq!(
            ids,
            [vec!["mine", "older"], vec!["alone"], vec!["elsewhere"]]
        );
        // Each version has its buttons.
        m.tab = Tab::Mine;
        let ctx = egui::Context::default();
        frame(&ctx, &mut m, Vec::new());
        let edits: Vec<&str> = (m.card_buttons.iter())
            .filter(|(_, a, _)| *a == CardAction::Edit)
            .map(|(id, _, _)| id.as_str())
            .collect();
        assert!(edits.contains(&"mine") && edits.contains(&"older"));
    }

    #[test]
    fn a_known_id_says_it_replaces() {
        let ctx = egui::Context::default();
        let mut m = push_scene(&ctx);
        // The id of a source, fixed: pushed there, nothing recorded.
        m.ask_push(
            "acme pad".into(),
            vec![push_target(1, &[]), push_target(2, &["cosmox-t16"])],
            Some("cosmox-t16".into()),
        );
        m.push_dialog.as_mut().unwrap().target = 1;
        frame(&ctx, &mut m, Vec::new());
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, "cosmox-t16").is_some());
        assert!(find(&texts, tr!("PUSH_TEMPLATE_REPLACES")).is_some());
        let push = find(&texts, tr!("PUSH_TEMPLATE")).unwrap();
        let Outcome::PushTo {
            id, target, record, ..
        } = click(&ctx, &mut m, push.center())
        else {
            panic!("not pushed");
        };
        assert_eq!((id.as_str(), record), ("cosmox-t16", false));
        assert_eq!(target.index_url, push_target(2, &[]).index_url);
    }

    #[test]
    fn repositories_changed_in_preferences_are_listed_here_too() {
        let dir =
            std::env::temp_dir().join(format!("artwork-template-repos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index = serde_json::json!({"format": 1, "name": "Local", "templates": []});
        let listing =
            r#"{"format": 1, "published": "https://example.com/t.json", "templates": []}"#;
        let base = serve(vec![
            ("templates.json", index.to_string().into_bytes()),
            ("api/upload", listing.as_bytes().to_vec()),
        ]);
        let ok = format!("{base}templates.json");
        let file = dir.join("repos.json");
        let mut settings = Repositories::read_from(Some(file.clone()));
        settings.remove(repository::OFFICIAL);
        settings.save();
        let mut m = Manager::with(Repositories::read_from(Some(file)));
        let ctx = egui::Context::default();
        // The first frame only sizes the window.
        frame(&ctx, &mut m, Vec::new());
        // One added: its index is read, and it takes pushes.
        settings.add(&ok);
        settings.save();
        m.repositories_changed();
        wait(&ctx, &mut m, |_, m| {
            m.probing.is_none() && matches!(m.repos[0].index, Fetch::Ready(_))
        });
        assert_eq!(m.repos.len(), 1);
        assert_eq!(m.push_targets().len(), 1);
        // Removed: forgotten, with the template shown from it.
        m.source = ok.clone();
        m.selected = Some("cosmox-t16".into());
        settings.remove(&ok);
        settings.save();
        m.repositories_changed();
        assert!(m.repos.is_empty() && m.selected.is_none());
        assert!(m.push_targets().is_empty(), "no push target any more");
        wait(&ctx, &mut m, |_, m| m.probing.is_none());
        assert!(m.push_targets().is_empty());
        // The tabs say what they lack.
        m.tab = Tab::Available;
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATES_WITHOUT_REPOSITORIES")).is_some());
        m.tab = Tab::Mine;
        let (_, texts) = frame(&ctx, &mut m, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATES_OF_YOURS")).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
