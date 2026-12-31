mod add;
mod assistant;
mod commands;
mod dialogs;
mod file;
mod load_job;
mod output;
mod panels;
mod picture_library;
mod preferences;
mod project_load;
mod project_template;
mod start_screen;
mod template_compare;
mod template_edit;
mod template_import;
mod template_perspective;
mod template_tilt;
mod template_turn;
mod template_version;
mod tour;
mod version_check;
pub(crate) use assistant::{Entry, FOUND_ROW, Of, Proposal, Shot, ShownImages, Stage, Thumbnail};
pub use dialogs::set_interaction;
pub(crate) use dialogs::{
    at_left_edge, button_width, danger_button, dialog, dialog_button_row, dialog_buttons,
    separated_button_row, text_width,
};
use dialogs::{menu_entry, orientation_picker, padded, panel_grid};
use file::modified_time;
use load_job::{LoadJob, Loaded};
use project_template::{OfferKind, checklist};
pub(crate) use project_template::{origin_mark, problem_color, problems_tooltip};
use template_edit::edited_name;

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use egui::{Color32, ColorImage, Key, TextureFilter, TextureOptions};

use crate::document::clipboard::Clipboard;
use crate::document::history::History;
use crate::document::shape::{self, ShapeKind};
use crate::document::text::{self, FontLibrary};
use crate::document::variables;
use crate::document::{self, Document, Layer, Node, Orientation, P2, PageSize, TemplateCopy};
use crate::export::{self, ExportSettings};
use crate::files::project;
use crate::files::recent::{self, RecentFiles};
use crate::i18n::{self, tr, tr_n, tr_noop, translate};
use crate::render::effects::cache::EffectCache;
use crate::render::{self, PlacedElement, Scene};
use crate::template::check::{Problem, Severity};
use crate::template::{self, ElementKind, Template, TemplateEntry};
use crate::ui::canvas::points;
use crate::ui::canvas::{self, CanvasState, REAL_SIZE_ZOOM};
use crate::ui::file_dialog::{self, FileBrowser, Filter, Purpose, Request};
use crate::ui::layers::{self, Edit, LayersPanel};
use crate::ui::panels::{PanelId, Side};
use crate::ui::shortcuts::{Command, Shortcuts};
use crate::ui::template_manager::ChoiceFor;
use crate::ui::toast::{Intent, Toast};
use crate::ui::variables as variables_ui;

/// Longest side of the on-screen texture. Exports always use the full-resolution image.
const MAX_TEXTURE_SIDE: u32 = 4096;
/// Longest side of the copy used to preview semi-transparent groups on screen.
const MAX_PREVIEW_SIDE: u32 = 2048;
/// Width of the preview in the Export window, in points; less for a page too tall for the
/// app's window.
const EXPORT_PREVIEW_WIDTH: f32 = 360.0;
/// What the app's window keeps clear of that preview, in points of its height: for the
/// Export window's title bar and margins, and some room around it.
const EXPORT_PREVIEW_CLEARANCE: f32 = 100.0;
/// Outline of the sheets over the export preview, apart from the template element colors.
const TILE_COLOR: Color32 = crate::ui::tokens::ACCENT;
/// How much the zoom buttons and keys zoom in or out at a time.
const ZOOM_STEP: f32 = 1.25;
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
const IMAGE_FILTERS: &[Filter] = &[Filter::new(tr_noop!("FILTER_IMAGES"), IMAGE_EXTENSIONS)];
/// SVG files, whose shapes are imported as path layers (see `svg`).
const SVG_EXTENSIONS: &[&str] = &["svg", "svgz"];
const SVG_FILTERS: &[Filter] = &[Filter::new(tr_noop!("FILTER_SVG"), SVG_EXTENSIONS)];
const REFERENCE_FILTERS: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_TEMPLATE_REFERENCE"),
    crate::template::reference::EXTENSIONS,
)];
/// [REFERENCE_FILTERS] with DWG, when a converter is installed (see `template::dwg`).
const REFERENCE_FILTERS_WITH_DWG: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_TEMPLATE_REFERENCE_WITH_DWG"),
    crate::template::reference::EXTENSIONS_WITH_DWG,
)];
/// The drawings Import shapes reads.
const SHAPES_FILTERS: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_TEMPLATE_SHAPES"),
    crate::template::import::EXTENSIONS,
)];
/// [SHAPES_FILTERS] with DWG, when a converter is installed (see `template::dwg`).
const SHAPES_FILTERS_WITH_DWG: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_TEMPLATE_SHAPES_WITH_DWG"),
    crate::template::import::EXTENSIONS_WITH_DWG,
)];

/// `filters`, or `with_dwg` when a DWG converter is installed: DWG files are offered
/// only when they can be read. Looked for each time a dialog opens, so that one installed
/// meanwhile is found.
fn with_dwg_if_readable(
    filters: &'static [Filter],
    with_dwg: &'static [Filter],
) -> &'static [Filter] {
    if crate::template::dwg::find().is_some() {
        with_dwg
    } else {
        filters
    }
}
const EXPORT_FILTERS: &[Filter] = &[Filter::new("PNG / PDF / SVG", &["png", "pdf", "svg"])];
/// Template archives, to import and export.
const TEMPLATE_ARCHIVE_FILTERS: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_TEMPLATE_ARCHIVE"),
    &[crate::template::archive::EXTENSION],
)];
/// Project files, to open and save.
const PROJECT_FILTERS: &[Filter] = &[Filter::new(
    tr_noop!("FILTER_ARTWORK_PROJECT"),
    &[project::EXTENSION],
)];

/// Background export thread; yields the written files or an error.
type ExportJob = JoinHandle<Result<Vec<PathBuf>, String>>;

/// The application: the open project, its template, and all UI state.
pub struct ArtworkApp {
    /// No project is open: `doc` is empty and nothing shows it (see `start_screen`).
    no_project: bool,
    doc: Document,
    templates: Vec<TemplateEntry>,
    /// The provided templates' folder, next to the executable.
    templates_dir: Option<PathBuf>,
    /// The user's templates folder, in the app's data folder.
    user_templates_dir: Option<PathBuf>,
    /// Duplicating, changing or deleting a template.
    template_dialog: Option<crate::ui::template::Dialog>,
    /// The installed template the Delete dialog is about, picked in the template manager;
    /// `None` for the template being edited, or the project's.
    delete_target: Option<String>,
    /// The installed template being exported, picked in the template manager; `None` for
    /// the template being edited, or the project's.
    export_target: Option<String>,
    /// A template being edited instead of the project.
    editing: Option<TemplateEditing>,
    /// Template editing was ended to close the window: close it, asking about the
    /// project first.
    quit_after_editing: bool,
    /// The template in use, loaded from the project's copy of it.
    template: Option<Template>,
    /// That copy, unpacked and read as an installed template is.
    template_entry: Option<TemplateEntry>,
    /// The fingerprint of the installed template of the same name, when there is one.
    installed_fingerprint: Option<String>,
    /// An installed version the user will decide about later: no popup for it, only a
    /// note in the Template panel.
    postponed_fingerprint: Option<String>,
    /// The folder of the new version of the project's template just made in the user's
    /// templates, offered to the project in place of its own until answered.
    offered_version: Option<String>,
    /// The new version of the project's template found in its repository.
    released: Option<template_version::Released>,
    /// Looking for one, from the project's opening until it's done.
    version_job: Option<template_version::VersionJob>,
    /// The links the version offered would break, by its fingerprint, while the popup
    /// about it is open.
    offer_links: Option<(String, Vec<String>)>,
    /// Look for new versions of templates in their repositories (not in the tests).
    online: bool,
    /// The installed template, loaded to compare it with the project's copy on the canvas.
    comparing: Option<(TemplateEntry, Template)>,
    /// An import of a template already installed, until the user chooses what to do.
    pending_import: Option<template_import::PendingImport>,
    /// One of the user's templates compared on the canvas with the repository's version,
    /// from the template manager, hidden meanwhile.
    template_compare: Option<template_compare::TemplateCompare>,
    /// Template archives dropped together, imported after the pending one.
    import_queue: Vec<template_import::Import>,
    canvas: CanvasState,
    layers_panel: LayersPanel,
    selected: Option<u64>,
    project_path: Option<PathBuf>,
    /// The document differs from the saved project; follows `history`.
    dirty: bool,
    history: History,
    /// The layer or group last cut or copied.
    clipboard: Clipboard,
    /// What linked fields were last set to, to tell when one is changed by hand.
    applied: variables::Applied,
    /// Recently opened or saved projects, for Project > Open Recent.
    recent: RecentFiles,
    /// The formats to export, chosen in the Export window and saved with the project, and the print settings, set in Preferences and kept with them (see
    /// `ExportSettings`).
    export_settings: ExportSettings,
    /// The export settings as last saved or opened with the project: their choices of
    /// what to export count as an unsaved change when they differ, without being undo
    /// steps.
    saved_export: ExportSettings,
    export_open: bool,
    export_job: Option<ExportJob>,
    /// Progress of the running export, shared with its thread.
    export_progress: export::Progress,
    export_started: Instant,
    /// The running job prints rather than exports: for its title and messages.
    job_prints: bool,
    /// The Print window is open.
    print_open: bool,
    /// The Export or Print window was just opened: it is put in the middle of the window
    /// when next drawn (see `output::output_window`).
    output_opened: bool,
    /// Something had the keyboard at the end of the last frame.
    was_typing: bool,
    /// Print was asked for: the system print dialog opens on the next frame, which has
    /// the window to put it over.
    #[cfg(windows)]
    print_pending: bool,
    /// The printers CUPS offers, asked for when the Print window opens.
    #[cfg(not(windows))]
    printers: Option<crate::export::printing::Printers>,
    /// The printer picked in the Print window, the number of copies and borderless.
    #[cfg(not(windows))]
    print_to: crate::export::printing::PrintTo,
    /// The papers that printer prints borderless, asked for when it is picked.
    #[cfg(not(windows))]
    borderless_papers: Option<crate::export::printing::BorderlessPapers>,
    /// Small render of the export shown in the Export window, with the hash of what it
    /// shows.
    export_preview: Option<(u64, egui::TextureHandle)>,
    /// Layer images with their effects applied, for the screen.
    effect_cache: EffectCache,
    /// Installed fonts, for text layers.
    fonts: FontLibrary,
    /// The outline grown by the bleed, which background layers fill (see `background`),
    /// with the hash of what it was made from.
    background_rings: (u64, Option<Vec<Vec<P2>>>),
    messages: Vec<String>,
    title: String,
    /// Native dialogs when the system has them, otherwise the built-in browser.
    native_dialogs: bool,
    browser: FileBrowser,
    /// A save or export waiting for the user to agree to replace existing files.
    overwrite: Option<Overwrite>,
    /// Modification times of the installed template's files, to notice a change.
    template_stamp: Vec<Option<SystemTime>>,
    last_template_check: Instant,
    /// Interface language: the system's or a chosen one.
    language: i18n::Preference,
    /// Where each panel is: docked on a side, floating or in its own window.
    panels: crate::ui::panels::Layout,
    /// Each command's keys.
    shortcuts: Shortcuts,
    /// The Keyboard shortcuts window, while open.
    shortcuts_editor: Option<crate::ui::shortcuts::Editor>,
    /// The AI assistant's provider and model.
    assistant_settings: crate::assistant::settings::Settings,
    /// The service that makes the assistant's pictures, and its model.
    picture_settings: crate::assistant::pictures::settings::Settings,
    /// Where the assistant may search for images.
    find_settings: crate::assistant::find::settings::Settings,
    /// Those being made.
    pictures: assistant::Pictures,
    /// The providers' keys; none without a data folder.
    assistant_keys: Option<Arc<crate::assistant::keys::Store>>,
    /// The conversation with it, and the request running.
    assistant: assistant::Assistant,
    /// Its panel was asked for: opened before the panels are next drawn.
    show_assistant: bool,
    /// Preferences was closed: its panel opens if it can be used from now on.
    assistant_closed: Option<preferences::Closed>,
    /// It can be used from now on: its panel opens once there is a place for it.
    assistant_ready: bool,
    /// Tools > Plugins > Manage plugins, while open.
    plugin_manager: Option<crate::ui::plugins::Manager>,
    /// Tools > Templates > Manage templates, while open.
    template_manager: Option<crate::ui::template_manager::Manager>,
    /// The picture library's window, while open.
    picture_library: Option<crate::ui::picture_library::Manager>,
    picture_export: picture_library::Export,
    /// A template being downloaded to install, its manager closed: installed once
    /// downloaded, or the manager takes it back when opened again.
    template_download: Option<crate::ui::template_manager::Job>,
    /// The push of a template to a local template repository going on, picked in the
    /// template manager (see `commands::PushJob`).
    template_push: Option<commands::PushJob>,
    /// The controllers database, suggested in the Template properties panel: loaded when
    /// the template manager opens or a template is edited.
    controllers: crate::template::controllers::Loader,
    /// The plugin manager was opened at the start for Python plugins waiting to be
    /// allowed (once).
    plugins_offered: bool,
    /// The plugins' generation (see `Registry::generation`) the project's plugin
    /// versions were last brought up to.
    plugin_generation: usize,
    /// Which new versions of the app to tell about (Edit > Preferences).
    update_channel: version_check::Channel,
    /// The mouse wheel down raises values of sliders and angles (Edit > Preferences).
    reverse_wheel: bool,
    /// The page sizes the lists offer, and Fit to trim line picks from (Edit >
    /// Preferences).
    page_presets: crate::document::PagePresets,
    /// Edit > Preferences, while open.
    preferences: Option<preferences::Preferences>,
    /// Looking for a newer version of the app, from the start (or a change of channel)
    /// until it's done.
    version_check: Option<JoinHandle<Option<String>>>,
    /// Looking for new plugin versions, from the start until it's done.
    plugin_check:
        Option<std::thread::JoinHandle<(crate::render::effects::repository::Catalog, usize)>>,
    /// New plugin versions found at startup, to ask about: the repositories' lists, and
    /// how many plugins have one.
    plugin_updates: Option<(crate::render::effects::repository::Catalog, usize)>,
    /// The toasts up, at the bottom right of the window.
    toasts: crate::ui::toast::Toasts,
    /// Closing to start again (the plugin manager's Restart); canceled with the close.
    restarting: bool,
    /// The project is about to be closed or replaced with unsaved changes: ask whether
    /// to save them first.
    confirm_leave: Option<Leave>,
    /// Help > About is open.
    about: bool,
    /// What to do once the project is saved (Save in the unsaved changes question, with
    /// a file still to choose).
    leave_after_save: Option<Leave>,
    /// The project being opened, read on a thread of its own: the one open stays until then.
    project_load: Option<project_load::ProjectLoad>,
    /// Closing is agreed: let the next close request through.
    closing: bool,
    /// Copies of the project with unsaved changes, for recovery after a crash.
    autosave: crate::files::recovery::Autosave,
    /// Copies left by runs that crashed, offered back one at a time.
    orphans: Vec<crate::files::recovery::Orphan>,
    /// When the project file was last written, for the status bar: by this run, or
    /// before it was opened.
    last_saved: Option<SystemTime>,
    /// The guided tour being taken (see `ui::tour`).
    tour: Option<crate::ui::tour::Running>,
    /// The tours taken already, each taken by itself the first time its editor shows.
    tours_seen: crate::ui::tour::Seen,
    /// The panel the tour's step opened or unfolded, and how it was, put back once the
    /// step is over.
    tour_revealed: Option<(PanelId, crate::ui::panels::WasShown)>,
    /// The project as the tour's step found it, to tell when what it asks is done.
    tour_baseline: Option<tour::Baseline>,
    /// A PDF was exported since the tour's step began.
    tour_exported_pdf: bool,
}

/// Labels of the rows of the Page and Template panels: the first column of
/// their grids is as wide as the widest, so that the fields line up within a panel and
/// from one to the next.
const PANEL_LABELS: [&str; 9] = [
    tr_noop!("OPACITY"),
    tr_noop!("LAYER_POSITION"),
    tr_noop!("LAYER_SIZE"),
    tr_noop!("LAYER_ROTATION"),
    tr_noop!("TEMPLATE_REFERENCE_ALIGN"),
    tr_noop!("TEMPLATE_REFERENCE_FLIP"),
    tr_noop!("TEMPLATE_REFERENCE_PERSPECTIVE"),
    tr_noop!("PAGE_ORIENTATION"),
    tr_noop!("PAGE_BACKGROUND"),
];

/// Where the print settings are kept with the app's preferences.
const PRINT_SETTINGS_KEY: &str = "print_settings";

/// A template being edited in the window (see `template::edit`), the project set aside
/// meanwhile.
struct TemplateEditing {
    /// Its folder in the user's templates; `None` until a new template or a copy is first
    /// saved, and for the project's own.
    id: Option<String>,
    /// The project's template it was opened from, which stays: it is copied into the user's
    /// templates when first saved (but `for_project`).
    copy_of: Option<TemplateEntry>,
    /// Edited for the project alone: saved into its own copy.
    for_project: bool,
    /// While edited for the project: the template as last saved, in a folder of its own.
    project_entry: Option<TemplateEntry>,
    /// Once saved, offered to the project when editing ends: a new version of its template.
    offer: bool,
    /// The copy is the next version of a template of a repository: that repository's index
    /// address and its id there, recorded when it is first saved.
    version_of: Option<(String, String)>,
    /// The project's template, when it is the one edited: the project takes the saved version.
    from: Option<String>,
    /// Its settings when editing began (they are in the edited document).
    config_before: template::TemplateConfig,
    /// The Template properties panel's form, and the settings it was last made from or
    /// changed to: made again when they change otherwise (Undo).
    form: Option<(
        Box<crate::ui::template::PropertiesForm>,
        template::TemplateConfig,
    )>,
    /// It was saved: the templates are read again when editing ends.
    saved: bool,
    /// The project, back when editing ends.
    project: Document,
    history: History,
    selected: Option<u64>,
    /// Ending was asked with unsaved changes: ask whether to save them first.
    confirm_end: bool,
    /// Detect shapes was asked while the template has shapes: ask whether to add to them
    /// or replace them.
    confirm_detect: bool,
    /// How many of the opened template's polygons could be simplified, while the dialog
    /// offering it is open (see `template_simplify_modal`); 0 otherwise.
    offer_simplify: usize,
    /// The template was opened with an outline of several shapes: the offer to simplify
    /// its polygons waits until the question which one is the outline is over.
    simplify_after_pick: bool,
    /// A reference chosen that doesn't say its real size: ask whether to import it.
    reference_to_import: Option<Box<Layer>>,
    /// The tilt of the panel on the reference just chosen, being measured.
    measuring_tilt: Option<template_tilt::TiltJob>,
    /// The panel on the reference just chosen is tilted: ask whether to straighten it.
    tilt_question: Option<template_tilt::TiltQuestion>,
    /// The reference's perspective being fixed.
    perspective: Option<Box<template_perspective::PerspectiveTool>>,
    /// Detect shapes found shapes that two fits suit about as well: ask which to use.
    detect_choices: Option<template_edit::DetectChoices>,
    /// Detect shapes running, on a thread of its own.
    detecting: Option<template_edit::DetectJob>,
    /// A DWG chosen as the reference or for Import shapes, converted on a thread of its
    /// own.
    converting: Option<template_edit::ConvertJob>,
    /// The template opened, being read on a thread of its own: the editor shows it once
    /// read.
    loading: Option<LoadJob<template_edit::ReadTemplate>>,
    /// The question whether to add to the template's shapes or replace them
    /// (`confirm_detect`) was asked by Import shapes: the answer opens its file dialog.
    import_asked: bool,
    /// Import shapes' file dialog is open: the drawing chosen is added to the template's
    /// shapes or replaces them, as answered (added when the template had none).
    import_mode: Option<crate::template::edit::DetectMode>,
    /// Import shapes asks which of the drawing's paths is the outline.
    import_outline: Option<template_edit::OutlinePick>,
    /// Import shapes asks how to turn the drawing, its trim line running the other way
    /// from the page.
    import_turn: Option<template_turn::TurnPick>,
    /// Import shapes shows the drawing it reads as the reference while it runs, the
    /// template having none: its layer id. Taken off when the import is canceled; once
    /// the shapes are added, `ask_keep_reference` asks whether to keep it. No undo step is
    /// recorded meanwhile, so the import and the answer are one.
    import_reference: Option<u64>,
    /// Import shapes is over: ask whether to keep the drawing shown as the reference.
    ask_keep_reference: bool,
    /// Import shapes asks the units of a DXF that doesn't say them before reading it.
    ask_units: Option<template_edit::UnitsAsk>,
    /// A DWG chosen, waiting for the converter to use, several being installed.
    ask_converter: Option<template_edit::ConverterAsk>,
    /// Center the panel asks which path of the drawing reference is the panel.
    center_pick: Option<template_edit::OutlinePick>,
    /// An outline group of several shapes (an older template's, or an SVG file's): which
    /// one is the outline.
    outline_pick: Option<template_edit::ShapeOutlinePick>,
    /// A new template: its name field in Template properties takes the focus.
    name_first: bool,
    /// Export was asked with unsaved changes, or before it was ever saved: ask to save
    /// it first.
    confirm_export: bool,
    /// The window closes once editing has ended.
    then_quit: bool,
    /// What the template diagnostic found, with the history key of the document it
    /// checked: checked again when it changes.
    check: Option<(String, Vec<Problem>)>,
    /// The template it was made from, compared with it on the canvas: its name as shown,
    /// and its lines.
    comparing: Option<(String, Template)>,
    /// When it was last saved: its `template.json`'s time for one of the user's
    /// templates; `None` for a new template or a copy not saved yet.
    last_saved: Option<SystemTime>,
    /// What saving it as it was opened gives (see `template_edit::saved_fingerprint`),
    /// for one of the user's templates: the first save that changes it without a new
    /// version asks whether to increase it. `None` for a new template or a copy, and
    /// once asked.
    opened_fingerprint: Option<String>,
    /// Saving asks whether to increase the version: what follows the save once answered.
    version_question: Option<template_edit::AfterSave>,
}

/// What ends the project in hand, once its unsaved changes are saved or let go.
#[derive(Clone, Debug, PartialEq)]
enum Leave {
    /// Closing the window.
    Close,
    /// Closing it though a picture paid for would be lost.
    CloseWithoutPicture,
    /// Project > Close: back to the start screen.
    CloseProject,
    /// Project > New.
    New,
    /// Project > Open: the dialog to choose a project.
    Open,
    /// Opening this project, from Open Recent.
    OpenPath(PathBuf),
    /// Recovering the first copy left by a crash.
    Recover,
}

/// A save or export held until the user agrees to replace existing files.
struct Overwrite {
    purpose: Purpose,
    /// Where to save or export, as `on_files` resolved it.
    path: PathBuf,
    /// The files that would be replaced.
    existing: Vec<PathBuf>,
}

/// What [ArtworkApp::new] finds on the computer and starts before making the app (see
/// [ArtworkApp::with]); the tests' (its default) has nothing and starts nothing.
#[derive(Default)]
struct Startup {
    templates_dir: Option<PathBuf>,
    user_templates_dir: Option<PathBuf>,
    templates: Vec<TemplateEntry>,
    version_check: Option<JoinHandle<Option<String>>>,
    plugin_check:
        Option<std::thread::JoinHandle<(crate::render::effects::repository::Catalog, usize)>>,
    /// The recovery copies' folder (see `files::recovery`).
    recovery: Option<PathBuf>,
    /// The recovery copies left by a session that didn't end.
    orphans: Vec<crate::files::recovery::Orphan>,
    native_dialogs: bool,
    /// The app's data folder, where the assistant's keys can be (not in the tests).
    data_dir: Option<PathBuf>,
    /// Look for new versions of the projects' templates.
    online: bool,
    /// Start without a project (the tests start with an empty one).
    no_project: bool,
    /// Take each editor's guided tour the first time it shows, unless taken already.
    tours: bool,
}

/// A new canvas' width and height, as a fraction of the page's.
const CANVAS_PAGE_FRACTION: f32 = 0.5;

impl ArtworkApp {
    /// `project` is an optional project file to open, e.g. from the command line.
    pub fn new(cc: &eframe::CreationContext<'_>, project: Option<PathBuf>) -> Self {
        set_interaction(&cc.egui_ctx);
        crate::ui::theme::detect_in_background(&cc.egui_ctx);
        i18n::set(i18n::Preference::load(cc.storage).language());
        crate::template::dwg::set_chosen(
            cc.storage
                .and_then(|s| eframe::get_value(s, preferences::DWG_CONVERTER_KEY))
                .flatten(),
        );
        crate::template::dwg::set_preferred(
            cc.storage
                .and_then(|s| eframe::get_value(s, preferences::DWG_PREFERRED_KEY))
                .flatten(),
        );
        let templates_dir = template::templates_dir();
        let user_templates_dir = template::user_templates_dir();
        let templates = template::scan_all(templates_dir.as_deref(), user_templates_dir.as_deref());
        let recovery = crate::files::recovery::root();
        let startup = Startup {
            templates_dir,
            user_templates_dir,
            templates,
            version_check: version_check::start(version_check::Channel::load(cc.storage)),
            plugin_check: crate::ui::plugins::check_updates(),
            orphans: (recovery.as_deref())
                .map(crate::files::recovery::orphans)
                .unwrap_or_default(),
            recovery,
            native_dialogs: file_dialog::native_available(),
            data_dir: crate::data_dir(),
            online: true,
            no_project: true,
            tours: true,
        };
        let mut app = Self::with(cc.storage, startup);
        log::info!("native file dialogs: {}", app.native_dialogs);
        if let Some(path) = project {
            app.open_project_path(&cc.egui_ctx, path);
        }
        app
    }

    /// The app as [Self::new] makes it, from the settings in `storage` and what
    /// `startup` found, but for what `new` does to the whole program (the language, the
    /// DWG converter, the interaction and theme) and the project it opens.
    fn with(storage: Option<&dyn eframe::Storage>, startup: Startup) -> Self {
        let Startup {
            templates_dir,
            user_templates_dir,
            templates,
            version_check,
            plugin_check,
            recovery,
            orphans,
            native_dialogs,
            data_dir,
            online,
            no_project,
            tours,
        } = startup;
        let language = i18n::Preference::load(storage);
        let update_channel = version_check::Channel::load(storage);
        let reverse_wheel = storage
            .and_then(|s| eframe::get_value(s, crate::ui::slider::REVERSED_KEY))
            .unwrap_or(false);
        let page_presets = storage
            .and_then(|s| eframe::get_value(s, crate::document::PagePresets::STORAGE_KEY))
            .unwrap_or_default();
        let assistant_keys =
            data_dir.map(|dir| Arc::new(crate::assistant::keys::Store::system(&dir)));
        let mut app = Self {
            no_project,
            doc: Document::default(),
            templates,
            templates_dir,
            user_templates_dir,
            template_dialog: None,
            delete_target: None,
            export_target: None,
            editing: None,
            quit_after_editing: false,
            template: None,
            template_entry: None,
            installed_fingerprint: None,
            postponed_fingerprint: None,
            offered_version: None,
            released: None,
            version_job: None,
            offer_links: None,
            online,
            comparing: None,
            pending_import: None,
            template_compare: None,
            import_queue: Vec::new(),
            canvas: CanvasState::load(storage),
            layers_panel: LayersPanel::default(),
            selected: None,
            project_path: None,
            dirty: false,
            history: History::new(&Document::default()),
            clipboard: Clipboard::default(),
            applied: variables::Applied::new(),
            recent: RecentFiles::load(storage),
            export_settings: storage
                .and_then(|s| eframe::get_value::<ExportSettings>(s, PRINT_SETTINGS_KEY))
                .unwrap_or_default()
                .with_choices_of(&ExportSettings::default()),
            saved_export: ExportSettings::default(),
            export_open: false,
            export_job: None,
            export_progress: export::Progress::default(),
            export_started: Instant::now(),
            job_prints: false,
            print_open: false,
            output_opened: false,
            was_typing: false,
            #[cfg(windows)]
            print_pending: false,
            #[cfg(not(windows))]
            printers: None,
            #[cfg(not(windows))]
            print_to: Default::default(),
            #[cfg(not(windows))]
            borderless_papers: None,
            export_preview: None,
            effect_cache: EffectCache::default(),
            fonts: FontLibrary::new(),
            background_rings: (0, None),
            messages: Vec::new(),
            title: String::new(),
            native_dialogs,
            browser: FileBrowser::default(),
            overwrite: None,
            template_stamp: Vec::new(),
            last_template_check: Instant::now(),
            language,
            panels: crate::ui::panels::Layout::load(storage),
            shortcuts: Shortcuts::load(storage),
            shortcuts_editor: None,
            assistant_settings: crate::assistant::settings::Settings::load(storage),
            picture_settings: crate::assistant::pictures::settings::Settings::load(storage),
            find_settings: crate::assistant::find::settings::Settings::load(storage),
            pictures: assistant::Pictures::new(assistant_keys.clone()),
            assistant: assistant::Assistant::new(assistant_keys.clone()),
            assistant_keys,
            show_assistant: false,
            assistant_closed: None,
            assistant_ready: false,
            plugin_manager: None,
            template_manager: None,
            picture_library: None,
            picture_export: Default::default(),
            template_download: None,
            template_push: None,
            controllers: Default::default(),
            plugins_offered: false,
            plugin_generation: crate::render::effects::registry().generation(),
            update_channel,
            reverse_wheel,
            page_presets,
            preferences: None,
            version_check,
            plugin_check,
            plugin_updates: None,
            toasts: Default::default(),
            restarting: false,
            confirm_leave: None,
            about: false,
            leave_after_save: None,
            project_load: None,
            closing: false,
            autosave: crate::files::recovery::Autosave::new(
                recovery,
                storage
                    .and_then(|s| eframe::get_value(s, crate::files::recovery::STORAGE_KEY))
                    .unwrap_or(crate::files::recovery::DEFAULT_INTERVAL),
            ),
            orphans,
            last_saved: None,
            tour: None,
            tour_revealed: None,
            tour_baseline: None,
            tour_exported_pdf: false,
            // The tours taken in earlier sessions: each starts by itself only once, unless
            // the app is built to start them in each session.
            tours_seen: if tours {
                let kept = storage.and_then(|s| eframe::get_value(s, crate::ui::tour::STORAGE_KEY));
                crate::ui::tour::Seen::at_start(kept, cfg!(feature = "tour-at-each-start"))
            } else {
                crate::ui::tour::Seen::ALL
            },
        };
        app.history.reset(&app.doc);
        app
    }

    // ---- Undo ----

    /// Steps the project back one change (Ctrl+Z).
    fn undo(&mut self) {
        // Import shapes showing its drawing as the reference: one step once answered.
        if self.import_reference_pending() {
            return;
        }
        let before = self.snapshot_info();
        if self.history.undo(&mut self.doc) {
            self.after_restore(before);
        }
    }

    /// Re-applies the last undone change.
    fn redo(&mut self) {
        if self.import_reference_pending() {
            return;
        }
        let before = self.snapshot_info();
        if self.history.redo(&mut self.doc) {
            self.after_restore(before);
        }
    }

    /// Template id, its copy's fingerprint and page size before an undo or redo, so
    /// `after_restore` knows what to refresh.
    fn snapshot_info(&self) -> (Option<String>, Option<String>, P2) {
        (
            self.doc.template.clone(),
            self.copy_fingerprint(),
            self.doc.page_mm(),
        )
    }

    /// The fingerprint of the project's copy of its template.
    fn copy_fingerprint(&self) -> Option<String> {
        self.doc
            .template_copy
            .as_ref()
            .map(|c| c.fingerprint.clone())
    }

    /// Brings the rest of the app in line with a document restored by undo or redo.
    fn after_restore(
        &mut self,
        (template, fingerprint, page): (Option<String>, Option<String>, P2),
    ) {
        // The restored fields were not changed by hand.
        self.applied.clear();
        // The template's variables come from the template loaded, not the step restored.
        if self.editing.is_none() {
            self.doc.template_variables = self
                .template_entry
                .as_ref()
                .map(|e| e.config.variables.clone())
                .unwrap_or_default();
        }
        if self.doc.template != template || self.copy_fingerprint() != fingerprint {
            self.load_template();
        }
        if self.doc.page_mm() != page {
            self.canvas.fit_pending = true;
        }
        if self
            .selected
            .is_some_and(|id| self.doc.path_of(id).is_none())
        {
            self.selected = None;
        }
        self.dirty = self.is_modified();
    }

    /// The project differs from the saved file: its document or its export settings.
    fn is_modified(&self) -> bool {
        if self.editing.is_some() {
            return self.history.is_modified();
        }
        self.history.is_modified() || !self.export_settings.same_choices(&self.saved_export)
    }

    // ---- Templates ----

    // ---- Template editing ----

    /// Panels with no use while a template is edited: its page is in its settings, and the
    /// assistant works on artworks.
    const HIDDEN_WHILE_EDITING: [PanelId; 5] = [
        PanelId::Template,
        PanelId::Page,
        PanelId::View,
        PanelId::ColorsInUse,
        PanelId::Assistant,
    ];

    /// Panels shown only while a template is edited.
    const ONLY_WHILE_EDITING: [PanelId; 2] = [PanelId::TemplateSettings, PanelId::TemplateCheck];

    /// What follows a change of the document in hand: nothing selected or being drawn,
    /// the panels that fit it, the page in view.
    fn after_switching_documents(&mut self) {
        let editing = self.editing.is_some();
        self.canvas.points = None;
        self.canvas.drawing = None;
        self.canvas.brushes.tool = None;
        self.canvas.eyedropper = false;
        self.canvas.corners = None;
        self.canvas.before_after = None;
        self.layers_panel.edit_points = None;
        self.layers_panel.template_mode = editing;
        // What Reset puts a template's shape back to: as opened.
        self.layers_panel.saved_shapes = if editing {
            layers::saved_shapes(&self.doc)
        } else {
            Default::default()
        };
        // And the reference's position.
        self.layers_panel.saved_reference = editing
            .then(|| layers::saved_reference(&self.doc))
            .flatten();
        self.comparing = None;
        self.applied.clear();
        self.canvas.fit_pending = true;
        self.dirty = self.is_modified();
    }

    /// The template's elements placed on the page.
    fn elements(&self) -> Vec<PlacedElement> {
        // The template being edited is the document itself.
        if self.editing.is_some() {
            return Vec::new();
        }
        self.template
            .as_ref()
            .map(|t| render::placed_elements(&self.doc, t))
            .unwrap_or_default()
    }

    /// Axis-aligned (center, size) of the placed outline on the page, or of the whole
    /// template if it has no outline.
    fn outline_bounds(elements: &[PlacedElement]) -> Option<(P2, P2)> {
        let has_outline = elements.iter().any(|e| e.kind == ElementKind::Outline);
        let mut pts = elements
            .iter()
            .filter(|e| !has_outline || e.kind == ElementKind::Outline)
            .flat_map(|e| &e.polylines)
            .flat_map(|p| &p.points);
        let first = *pts.next()?;
        let (min, max) = pts.fold((first, first), |(mn, mx), p| {
            (
                [mn[0].min(p[0]), mn[1].min(p[1])],
                [mx[0].max(p[0]), mx[1].max(p[1])],
            )
        });
        Some((
            [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0],
            [max[0] - min[0], max[1] - min[1]],
        ))
    }

    // ---- Images ----

    // ---- File dialogs ----

    // ---- Project files ----

    // ---- Export ----

    // ---- UI ----

    /// Brings the layers' on-screen images up to date with their effects.
    fn sync_effects(&mut self, ctx: &egui::Context) {
        // Quick, smaller results while a slider or value is being dragged.
        let quick = ctx.input(|i| i.pointer.any_down());
        self.sync_shapes(ctx, quick);
        // The assistant's calls come one after the other: once they are done.
        if !self.assistant_calls_waiting() {
            self.effect_cache.sync(ctx, &mut self.doc, quick);
        }
    }

    /// Lays out the shapes and texts again, `quick` or in full.
    fn sync_shapes(&mut self, ctx: &egui::Context, quick: bool) {
        // A scale given to a shape by its handles goes into its geometry once the drag
        // is over. Shapes first: texts can follow them.
        shape::sync(ctx, &mut self.doc, !quick);
        text::sync(ctx, &mut self.doc, &self.fonts);
    }

    /// Gives the document the template's points on the page, which layer positions can be
    /// linked to.
    fn place_template_points(&mut self) {
        self.doc.template_points = match (&self.template, &self.editing) {
            (Some(t), None) => {
                let m = self.doc.template_affine(t.size_mm);
                t.elements
                    .iter()
                    .flat_map(|e| e.points.iter().filter(|(id, _)| self.doc.point_on(e, id)))
                    .map(|(id, p)| (id.clone(), m.apply(*p)))
                    .collect()
            }
            _ => Vec::new(),
        };
    }

    /// Has the autosave do `save` with the project as it is, a toast saying what went wrong.
    fn autosave(
        &mut self,
        save: impl FnOnce(
            &mut crate::files::recovery::Autosave,
            crate::files::recovery::Project,
        ) -> Option<String>,
    ) {
        let project = crate::files::recovery::Project {
            doc: &self.doc,
            key: self.history.key(),
            export: &self.export_settings,
            path: self.project_path.as_deref(),
            name: self.project_name(),
            modified: self.dirty,
        };
        if let Some(e) = save(&mut self.autosave, project) {
            let title = tr!("AUTOSAVE_FAILED");
            let toast = Toast::new("autosave_failed", Intent::Error, title, &e);
            self.toasts.push(toast);
        }
    }

    // ---- Clipboard ----

    /// Window title: project name, with * when there are unsaved changes.
    fn update_title(&mut self, ctx: &egui::Context) {
        let name = match &self.editing {
            Some(_) => tr!("EDITING_TEMPLATE", name = edited_name(&self.doc)),
            None => self.project_name(),
        };
        let title = if self.on_start_screen() {
            "Artwork Creator".to_owned()
        } else {
            let mark = if self.dirty { "*" } else { "" };
            format!("{name}{mark} - Artwork Creator")
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl crate::ui::panels::Contents for ArtworkApp {
    fn title(&mut self, ui: &mut egui::Ui, id: PanelId) -> Option<bool> {
        self.panel_title(ui, id)
    }

    fn contents(&mut self, ui: &mut egui::Ui, id: PanelId) {
        // Nothing changes while the template opened is read, not even in a panel's own
        // window, which the progress window doesn't cover; nor while a question locks
        // the app, a template is chosen, templates are compared or the assistant works. Its
        // own panel stays, to stop it.
        if (self.app_locked() || self.project_locked()) && id != PanelId::Assistant {
            ui.disable();
        }
        self.panel_body(ui, id);
    }

    /// Shortcuts work while a panel's own window has the focus too.
    fn window_frame(&mut self, ctx: &egui::Context) {
        self.shortcuts(ctx);
    }
}

impl eframe::App for ArtworkApp {
    /// Keeps app settings between sessions (eframe also stores the theme and window).
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.recent.save(storage);
        self.language.save(storage);
        self.update_channel.save(storage);
        eframe::set_value(
            storage,
            crate::ui::slider::REVERSED_KEY,
            &self.reverse_wheel,
        );
        eframe::set_value(
            storage,
            crate::document::PagePresets::STORAGE_KEY,
            &self.page_presets,
        );
        eframe::set_value(
            storage,
            preferences::DWG_CONVERTER_KEY,
            &crate::template::dwg::chosen(),
        );
        eframe::set_value(
            storage,
            preferences::DWG_PREFERRED_KEY,
            &crate::template::dwg::preferred(),
        );
        self.panels.save(storage);
        self.shortcuts.save(storage);
        self.assistant_settings.save(storage);
        self.picture_settings.save(storage);
        self.find_settings.save(storage);
        self.save_settings(storage);
        eframe::set_value(
            storage,
            crate::files::recovery::STORAGE_KEY,
            &self.autosave.minutes,
        );
        eframe::set_value(storage, crate::ui::tour::STORAGE_KEY, &self.tours_seen);
    }

    /// Closing normally: nothing to recover, so the autosave copy goes.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.autosave.end();
        if self.restarting {
            let _ = crate::RESTART.set(self.project_path.clone());
        }
    }

    /// One frame: input, panels, canvas and dialogs, then an undo step if the project
    /// changed.
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        if std::mem::take(&mut self.print_pending) {
            self.choose_printer(frame);
        }
        let ctx = ui.ctx().clone();
        crate::ui::slider::set_reversed(&ctx, self.reverse_wheel);
        self.page_presets.set(&ctx);
        // A text field has the keyboard: the Enter or Esc that leaves it this frame is
        // its, not the bars' on the canvas. As the last frame ended: on Esc, egui takes
        // the keyboard from the field before this one starts.
        let typing = self.was_typing || ctx.egui_wants_keyboard_input();
        self.cancel_output_on_escape(&ctx, typing);
        // The display and print settings are saved as soon as they change, once
        // the button is let go (not at each step of a slider's drag): written only
        // when one differs from what is stored.
        if !ctx.input(|i| i.pointer.any_down())
            && let Some(storage) = frame.storage_mut()
        {
            self.save_settings(storage);
            storage.flush();
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        // Not into the template being read, which replaces what is shown meanwhile.
        if !dropped.is_empty() && !self.app_locked() {
            self.add_dropped(&ctx, dropped);
        }
        self.guard_close(&ctx);
        crate::ui::colors::publish(&ctx, &self.doc, &self.canvas.picked);
        self.place_template_points();
        variables_ui::publish(&ctx, &self.doc);
        self.shortcuts(&ctx);
        self.layers_panel.keys = self.shortcuts.texts(&ctx);
        self.canvas.keys = self.layers_panel.keys.clone();
        // Nor while another question is asked on the canvas.
        self.layers_panel.outline_coming =
            self.editing.is_some() && (self.has_outline() || self.shapes_busy());
        self.layers_panel.shapes_busy = self.editing.is_some() && self.shapes_busy();
        self.poll_export(&ctx);
        self.poll_detect(&ctx);
        self.poll_tilt(&ctx);
        self.poll_dwg_conversion(&ctx);
        self.poll_template_load(&ctx);
        self.poll_project_load(&ctx);
        self.poll_assistant(&ctx);
        self.poll_picture_export();
        self.watch_template(&ctx);
        self.rescan_on_focus(&ctx);
        // Undo, redo or a reload may have changed effects or images.
        self.sync_effects(&ctx);

        let elements = self.elements();

        let locked = self.app_locked();
        use crate::ui::tour::{self, Anchor};
        let seen_only = self.comparing_templates() || self.assistant_running();
        let menus = egui::Panel::top("menu_bar").show(ui, |ui| {
            if locked || seen_only {
                ui.disable();
            }
            self.menu_bar(ui)
        });
        tour::mark(&ctx, Anchor::MenuBar, menus.response.rect);
        if self.editing.is_some() {
            egui::Panel::top("template_bar")
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    if locked {
                        ui.disable();
                    }
                    self.template_bar(ui)
                });
        }
        let status = egui::Panel::bottom("status")
            .show(ui, |ui| self.status_bar(ui, &elements))
            .response
            .rect;
        // The panel the tour is about is opened before the panels are drawn.
        self.tour_reveal();
        self.open_assistant_once_ready(&ctx);
        if std::mem::take(&mut self.show_assistant) {
            self.panels.reveal(PanelId::Assistant);
            self.assistant.panel.focus = true;
        }
        // Taken out while drawn, as it draws the panels with the app's contents.
        let mut panels = std::mem::take(&mut self.panels);
        // Set here, not when editing starts: a panel's button may start it while the
        // layout is taken out.
        panels.set_hidden(self.hidden_panels());
        panels.set_template_editing(self.editing.is_some());
        panels.begin_frame(ui.available_rect_before_wrap());
        panels.show_dock(ui, Side::Left, self);
        panels.show_dock(ui, Side::Right, self);
        // Over the canvas, under the dialogs.
        panels.show_floating(&ctx, self);
        panels.show_windows(&ctx, self);
        self.panels = panels;

        // Show effect changes made in the layer panel on this frame's canvas.
        self.sync_effects(&ctx);

        // Settings may have moved the template this frame.
        let elements = self.elements();
        // Background layers stay on the outline grown by the bleed.
        if self.editing.is_none() {
            let rings = self.background_rings(&elements);
            crate::document::background::sync(&mut self.doc, rings.as_deref());
        }
        // The panel is cut along the outline and through every hole, whatever the export
        // prints there.
        self.canvas.cuts = render::Cuts {
            clip_to_outline: true,
            blank_holes: true,
            ..self.cuts()
        };
        // Edit points is turned on and off in Properties as well as on the canvas.
        let panel_points = self.layers_panel.edit_points;
        if panel_points != self.canvas.points.as_ref().map(|e| e.layer) {
            self.canvas.points = panel_points.map(canvas::PointEdit::new);
        }
        if let Some(i) = self.layers_panel.repick_point.take()
            && let Some(e) = self.canvas.points.as_mut()
        {
            e.selected = Some(i);
            e.segment = None;
        }
        // While comparing, the installed template right of the divider, the project's
        // copy, usually older, left of it; in the template editor, the source of the
        // template being edited left of it: before, then after.
        self.canvas.compare = match self.editing.as_ref().map(|e| &e.comparing) {
            // The canvas has one divider: that of the reference's fix.
            Some(_) if self.perspective_open() || self.tilt_asked() => None,
            None if self.pending_import.is_some() => self
                .pending_import
                .as_ref()
                .and_then(|p| p.compare(&self.doc)),
            None if self.template_compare.is_some() => {
                (self.template_compare.as_ref()).map(|c| c.on_canvas(&self.doc))
            }
            Some(Some((name, t))) => Some(canvas::Compare {
                elements: render::placed_elements(&self.doc, t),
                colors: canvas::element_colors(t),
                labels: [
                    tr!("COMPARE_SOURCE_LABEL", name = name),
                    tr!("COMPARE_EDITED_LABEL").to_owned(),
                ],
                on_left: true,
                own: None,
            }),
            Some(None) => None,
            None => self.compared_elements().map(|(elements, colors)| {
                let (project, installed) = self.template_versions();
                canvas::Compare {
                    elements,
                    colors,
                    labels: [
                        tr!("COMPARE_PROJECT_LABEL", version = project),
                        match self.offer() {
                            Some((OfferKind::Changed, _)) | None => {
                                tr!("COMPARE_CURRENT_LABEL", version = installed)
                            }
                            Some(_) => tr!("COMPARE_NEW_LABEL", version = installed),
                        },
                    ],
                    on_left: false,
                    own: None,
                }
            }),
        };
        // The project is behind the templates compared, or the assistant's for now.
        self.canvas.view_only = self.project_locked();
        let canvas = egui::CentralPanel::no_frame().show(ui, |ui| {
            // Seen, not acted on, while a question locks the app; but the corners
            // and the divider dragged to fix the reference.
            if locked && !self.perspective_open() && !self.tilt_asked() {
                ui.disable();
            }
            if self.shows_start_screen() {
                self.start_screen(ui);
                return;
            }
            self.dirty |= canvas::show(
                ui,
                &mut self.doc,
                &elements,
                &mut self.selected,
                &mut self.canvas,
            );
        });
        tour::mark(&ctx, Anchor::Canvas, canvas.response.rect);
        self.layers_panel.edit_points = self.canvas.points.as_ref().map(|e| e.layer);
        self.layers_panel.picked_point = self.canvas.points.as_ref().and_then(|e| e.selected);
        self.panels.drag_overlay(&ctx);

        // The preview both windows show, freed while neither is open.
        if self.export_open || self.print_open {
            self.update_export_preview(&ctx);
        } else {
            self.export_preview = None;
        }
        self.export_window(&ctx);
        self.print_window(&ctx);
        self.export_progress_window(&ctx);
        self.detect_progress_window(&ctx);
        self.dwg_progress_window(&ctx);
        self.template_load_window(&ctx);
        self.project_load_window(&ctx);
        // Under the file dialog it opens to choose the DWG converter.
        self.preferences_window(&ctx);
        if let Some((purpose, paths)) = self.browser.show(&ctx) {
            self.on_files(&ctx, purpose, paths, false);
        }
        // Colors saved from a picker become color variables.
        let mut saved = crate::ui::colors::take_saved(&ctx);
        if self.assistant_running() {
            saved.clear();
        }
        for var in saved {
            self.dirty |= crate::document::colors::save(&mut self.doc, var);
        }
        self.overwrite_modal(&ctx);
        self.message_modal(&ctx);
        self.about_modal(&ctx);
        self.template_differs_modal(&ctx);
        self.template_download_done(&ctx);
        self.template_push_done(&ctx);
        // Under the popup asking about a template it installs.
        self.templates_window(&ctx);
        self.next_import();
        self.import_modal(&ctx);
        self.template_dialog_modal(&ctx);
        self.link_position_modal(&ctx);
        self.compare_bar(&ctx, typing);
        self.import_compare_bar(&ctx, typing);
        self.source_compare_bar(&ctx, typing);
        self.template_compare_bar(&ctx, typing);
        self.close_modal(&ctx);
        self.template_end_modal(&ctx);
        self.template_detect_modal(&ctx);
        self.template_simplify_modal(&ctx);
        self.template_reference_size_modal(&ctx);
        self.template_keep_reference_modal(&ctx);
        self.template_units_modal(&ctx);
        self.dwg_converter_modal(&ctx);
        self.template_detect_choice_bar(&ctx, typing);
        self.template_import_outline_bar(&ctx, typing);
        self.template_center_pick_bar(&ctx, typing);
        self.template_tilt_bar(&ctx, typing);
        self.template_perspective_bar(&ctx, typing);
        self.template_import_turn_bar(&ctx, typing);
        self.template_outline_pick_bar(&ctx, typing);
        self.template_export_modal(&ctx);
        self.template_version_modal(&ctx);
        self.recovery_modal(&ctx);
        self.offer_plugins();
        self.plugin_updates(&ctx);
        self.app_update(&ctx);
        self.template_version_found(&ctx);
        self.shortcuts_window(&ctx);
        self.plugins_window(&ctx);
        self.picture_library_window(&ctx);
        if crate::render::effects::registry().generation() != self.plugin_generation
            && !self.assistant_running()
        {
            self.update_plugin_versions();
        }
        // Over the dialogs that may come first (a recovery copy, a message).
        self.tour_frame(&ctx);
        self.toasts(&ctx, status.right_top());
        self.was_typing = ctx.egui_wants_keyboard_input();

        // Record a step once the edit is over: no button held, no text being typed. A
        // shape scaled by a drag that just ended takes its new size first, so the drag
        // and that are one step.
        // While Import shapes shows a reference of its own, no step: the import and whether
        // the reference is kept are one. Nor while the user is asked whether to
        // straighten or correct the reference. What the assistant does is one step, recorded
        // when it ends.
        let finished = !ctx.input(|i| i.pointer.any_down())
            && !ctx.egui_wants_keyboard_input()
            && !self.import_reference_pending()
            && !self.tilt_asked()
            && !self.perspective_open()
            && !self.assistant_running();
        // Linked fields follow their variables, and linked colors their color variables,
        // before shapes and texts are laid out.
        variables::apply(&mut self.doc, &mut self.applied, &self.canvas.held_layers());
        crate::document::colors::apply(&mut self.doc);
        crate::document::text_links::apply(&mut self.doc);
        shape::sync(&ctx, &mut self.doc, !ctx.input(|i| i.pointer.any_down()));
        // Texts following a shape edited on the canvas go with it in the same step.
        text::sync(&ctx, &mut self.doc, &self.fonts);
        // A template's shapes take their element's look; its reference's image, rendered
        // when the template was opened, goes to the screen.
        if self.editing.is_some() {
            crate::template::edit::sync(&mut self.doc);
            let reference = crate::template::edit::reference_mut(&mut self.doc)
                .filter(|l| l.texture.is_none() && !l.broken && l.data.is_some());
            if let Some(l) = reference {
                if let Err(e) = Self::load_reference(&ctx, l) {
                    l.broken = true;
                    self.messages.push(e);
                }
                ctx.request_repaint();
            }
        }
        self.history.update(&self.doc, finished);
        self.dirty = self.is_modified() && !self.on_start_screen();
        self.update_title(&ctx);
        // Recovery copies are of the project, not of a template being edited.
        // Without a project, nothing is modified: the copy of the one closed goes.
        if self.editing.is_none() {
            self.autosave(|autosave, project| autosave.tick(&ctx, project, !finished));
        }
    }
}

#[cfg(test)]
mod tests;

/// The whole app in the tests: made with nothing found or started, and driven frame by
/// frame.
#[cfg(test)]
pub(super) mod testing {
    use super::{ArtworkApp, Startup};

    impl ArtworkApp {
        /// An app with no settings, no templates, no checks started and the built-in file
        /// dialogs (see [Startup]).
        pub(in crate::app) fn for_tests() -> Self {
            Self::with(None, Startup::default())
        }

        /// Opens the project at `path`, waiting until it is read.
        pub(in crate::app) fn open_project_now(
            &mut self,
            ctx: &egui::Context,
            path: std::path::PathBuf,
        ) {
            self.open_project_path(ctx, path);
            self.wait_for_project(ctx);
        }

        /// Waits until the project being opened is read.
        pub(in crate::app) fn wait_for_project(&mut self, ctx: &egui::Context) {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while self.project_load.is_some() {
                assert!(std::time::Instant::now() < end, "still opening");
                std::thread::sleep(std::time::Duration::from_millis(2));
                self.poll_project_load(ctx);
            }
        }
    }

    /// Runs `show` for a frame with `events`; the texts drawn and where.
    pub(in crate::app) fn frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        mut show: impl FnMut(&egui::Context),
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            // As a GPU's: a reference's texture can be larger than egui's default.
            max_texture_side: Some(8192),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| show(ui.ctx()));
        out.textures_delta.clear();
        (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect()
    }

    /// Two frames of `show` (the first sizes the windows); the texts the second drew.
    pub(in crate::app) fn settle(
        ctx: &egui::Context,
        mut show: impl FnMut(&egui::Context),
    ) -> Vec<(String, egui::Rect)> {
        frame(ctx, vec![], &mut show);
        frame(ctx, vec![], show)
    }

    /// Clicks `text` as `show` draws it, over two frames.
    pub(in crate::app) fn click(
        ctx: &egui::Context,
        text: &str,
        mut show: impl FnMut(&egui::Context),
    ) {
        let texts = settle(ctx, &mut show);
        let at = (texts.iter().find(|(t, _)| t == text))
            .unwrap_or_else(|| panic!("{text:?} not drawn in {texts:?}"))
            .1
            .center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(
            ctx,
            vec![egui::Event::PointerMoved(at), button(true)],
            &mut show,
        );
        frame(ctx, vec![button(false)], show);
    }

    /// A frame of `show` with Esc pressed.
    pub(in crate::app) fn escape(ctx: &egui::Context, show: impl FnMut(&egui::Context)) {
        let key = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        };
        frame(ctx, vec![key], show);
    }
}
