//! Edit > Preferences: the app's own settings, kept between sessions and not with any
//! project: the theme, the language, how often unsaved changes are autosaved, which new
//! versions to tell about, the mouse wheel's direction on values, the keyboard shortcuts
//! (their own window), how every project is printed, the AI assistant's provider and picture
//! service, the DWG converter and the template and plugin repositories, in tabs. A change
//! takes effect at once; the window's cross closes it.

mod assistant;
mod finding;
mod keys;
mod pictures;

pub(super) use assistant::{Closed, what_is_sent};

use super::*;
use crate::assistant::settings::Provider;
use crate::render::effects::plugin;
use crate::template::dwg;
use crate::template::repository::Repositories;
use crate::ui::callout::{Tone, callout};
use crate::ui::repositories::{Editor, Store};
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};

/// Where the DWG converter chosen is kept with the app's preferences: its path, or
/// nothing to find one (see `template::dwg::find`).
pub(super) const DWG_CONVERTER_KEY: &str = "dwg_converter";
/// Where the kind of DWG converter preferred is kept with the app's preferences: its
/// `Converter::id`, or nothing for dwg2dxf first.
pub(super) const DWG_PREFERRED_KEY: &str = "dwg_preferred_converter";

/// The window's width: room for the repositories' table.
const WIDTH: f32 = 640.0;
/// The least height of its tabs, so that it changes little from one to another; the height
/// of the repositories' tabs, their tables scrolling inside.
const MIN_HEIGHT: f32 = 340.0;
/// The height kept for the rest of the app's window beside what a tab scrolls: Preferences'
/// title, tabs and margins, and some room around it.
const TAB_CLEARANCE: f32 = 130.0;
/// The drop-downs' width: their names run longer than a panel's.
const CHOICE_WIDTH: f32 = 260.0;

/// The labels of the window's grids, which size their first column to the widest.
const LABELS: [&str; 23] = [
    tr_noop!("PREFERENCES_THEME"),
    tr_noop!("PREFERENCES_LANGUAGE"),
    tr_noop!("PREFERENCES_AUTOSAVE"),
    tr_noop!("PREFERENCES_UPDATE_CHANNEL"),
    tr_noop!("PREFERENCES_MOUSE_WHEEL"),
    tr_noop!("PREFERENCES_PAGE_SIZES"),
    tr_noop!("PREFERENCES_KEYBOARD_SHORTCUTS"),
    tr_noop!("EXPORT_RESOLUTION"),
    tr_noop!("EXPORT_PRINT_LINES"),
    tr_noop!("EXPORT_MIRROR"),
    tr_noop!("EXPORT_LEAVE_BLANK"),
    tr_noop!("BLEED"),
    tr_noop!("EXPORT_MARKS"),
    tr_noop!("EXPORT_SPLIT"),
    tr_noop!("PREFERENCES_ASSISTANT_PROVIDER"),
    tr_noop!("PREFERENCES_ASSISTANT_ADDRESS"),
    tr_noop!("PREFERENCES_ASSISTANT_KEY"),
    tr_noop!("PREFERENCES_ASSISTANT_MODEL"),
    tr_noop!("PREFERENCES_PICTURE_SERVICE"),
    tr_noop!("PREFERENCES_SEARCHED_FOLDERS"),
    tr_noop!("PREFERENCES_FOUND_IMAGES_SPACE"),
    tr_noop!("PREFERENCES_DWG_CONVERTER"),
    tr_noop!("PREFERENCES_DWG_PREFERRED"),
];

/// The open window: what it says about the DWG converter, looked at when it opens and
/// when the converter is changed (not each frame: looking reads folders), the assistant's
/// tab and the repositories.
pub(super) struct Preferences {
    pub(super) tab: Tab,
    dwg: DwgStatus,
    assistant: assistant::Setup,
    template_repositories: Editor<Repositories>,
    plugin_repositories: Editor<plugin::Settings>,
}

/// The window's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    General,
    Printing,
    Assistant,
    Dwg,
    TemplateRepositories,
    PluginRepositories,
}

impl Preferences {
    /// `keys` and `settings` are the assistant's.
    pub(super) fn new(
        keys: Option<Arc<crate::assistant::keys::Store>>,
        settings: crate::assistant::settings::Settings,
    ) -> Self {
        Self {
            tab: Tab::default(),
            dwg: DwgStatus::now(),
            assistant: assistant::Setup::new(keys, settings),
            template_repositories: Editor::new(Repositories::read()),
            plugin_repositories: Editor::new(plugin::Settings::read()),
        }
    }
}

/// The DWG converter: the one chosen, if any, and the one used.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DwgStatus {
    /// The program chosen in Preferences, if any.
    chosen: Option<PathBuf>,
    /// The program chosen is a converter, still there.
    chosen_works: bool,
    /// The converter DWG files are converted with.
    using: Option<dwg::Converter>,
    /// The converters installed, the preferred one first.
    installed: Vec<dwg::Converter>,
}

impl DwgStatus {
    fn now() -> Self {
        let chosen = dwg::chosen();
        Self {
            chosen_works: chosen.as_deref().and_then(dwg::converter_at).is_some(),
            chosen,
            using: dwg::find(),
            installed: dwg::all_installed(),
        }
    }
}

/// The settings the window changes, but the theme, which is the context's.
pub(super) struct Settings<'a> {
    /// The tab shown.
    pub tab: &'a mut Tab,
    pub language: &'a mut i18n::Preference,
    pub autosave: &'a mut u32,
    pub channel: &'a mut version_check::Channel,
    /// The mouse wheel down raises values (see `ui::slider`).
    pub reverse_wheel: &'a mut bool,
    /// The page sizes the lists offer, and Fit to trim line picks from.
    pub page_presets: &'a mut crate::document::PagePresets,
    /// How every project is printed (not what of it is exported, which is the project's).
    pub print: &'a mut ExportSettings,
    /// The assistant's provider and model, and what its tab shows of them.
    pub assistant: &'a mut crate::assistant::settings::Settings,
    pub assistant_setup: &'a mut assistant::Setup,
    /// The service that makes its pictures.
    pub pictures: &'a mut crate::assistant::pictures::settings::Settings,
    /// Where it may search for images.
    pub finding: &'a mut crate::assistant::find::settings::Settings,
    /// What the button to the assistant's panel tells of it, where the panel can be shown.
    pub assistant_panel: Option<String>,
    pub template_repositories: &'a mut Editor<Repositories>,
    pub plugin_repositories: &'a mut Editor<plugin::Settings>,
    /// The Keyboard shortcuts command's key, shown in its button's tooltip.
    pub shortcuts_key: Option<&'a String>,
}

/// What was clicked in the window.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Clicked {
    pub close: bool,
    pub channel: bool,
    pub shortcuts: bool,
    /// The assistant's panel is to be shown.
    pub assistant: bool,
    /// A folder for the assistant to search is to be chosen.
    pub add_folder: bool,
    pub choose_converter: bool,
    pub find_converter: bool,
    /// The kind of converter now preferred (its `Converter::id`), when changed.
    pub preferred: Option<&'static str>,
    /// A template or plugin repository was added or removed.
    pub template_repositories: bool,
    pub plugin_repositories: bool,
}

impl ArtworkApp {
    /// Opens Edit > Preferences. Already open, it stays as it is: a repository may be
    /// being added.
    pub(super) fn open_preferences(&mut self) {
        if self.preferences.is_none() {
            let (keys, settings) = (&self.assistant_keys, &self.assistant_settings);
            self.preferences = Some(Preferences::new(keys.clone(), settings.clone()));
        }
    }

    /// The Preferences window, while open. Hidden while a file dialog of the app's own
    /// (the built-in browser) chooses the DWG converter, so as not to cover it.
    pub(super) fn preferences_window(&mut self, ctx: &egui::Context) {
        let has_assistant = self.has_assistant_panel();
        let Some(prefs) = &mut self.preferences else {
            return;
        };
        if self.browser.is_open() {
            return;
        }
        let keys = self.shortcuts.texts(ctx);
        let assistant_panel = has_assistant.then(|| {
            let key = keys.get(&Command::Assistant);
            crate::ui::shortcuts::with_key(tr!("SHOW_ASSISTANT"), key)
        });
        let mut settings = Settings {
            tab: &mut prefs.tab,
            language: &mut self.language,
            autosave: &mut self.autosave.minutes,
            channel: &mut self.update_channel,
            reverse_wheel: &mut self.reverse_wheel,
            page_presets: &mut self.page_presets,
            print: &mut self.export_settings,
            assistant: &mut self.assistant_settings,
            assistant_setup: &mut prefs.assistant,
            pictures: &mut self.picture_settings,
            finding: &mut self.find_settings,
            assistant_panel,
            template_repositories: &mut prefs.template_repositories,
            plugin_repositories: &mut prefs.plugin_repositories,
            shortcuts_key: keys.get(&Command::KeyboardShortcuts),
        };
        let response =
            dialog(ctx, "preferences").show(ctx, |ui| body(ui, &mut settings, &prefs.dwg));
        let close = response.should_close();
        let clicked = response.inner;
        // A request going on would send it again.
        let removed = prefs.assistant.take_removed();
        let used = self.assistant.provider().map(Provider::id);
        if removed.is_some() && removed == used {
            self.stop_assistant();
        }
        // A change of channel looks again right away.
        if clicked.channel {
            self.version_check = version_check::start(self.update_channel);
        }
        // A manager open meanwhile lists them too.
        if clicked.template_repositories
            && let Some(manager) = &mut self.template_manager
        {
            manager.repositories_changed();
        }
        if clicked.plugin_repositories
            && let Some(manager) = &mut self.plugin_manager
        {
            manager.repositories_changed();
        }
        if clicked.close || close || clicked.shortcuts || clicked.assistant {
            self.close_preferences(ctx);
        }
        if clicked.shortcuts {
            self.open_shortcuts();
        }
        if clicked.assistant {
            self.assistant_closed = None;
            self.show_assistant = true;
        }
        if clicked.find_converter {
            self.set_dwg_converter(None);
        }
        if let Some(id) = clicked.preferred {
            dwg::set_preferred(Some(id.to_owned()));
            if let Some(prefs) = &mut self.preferences {
                prefs.dwg = DwgStatus::now();
            }
        }
        if clicked.add_folder {
            self.request_file(
                ctx,
                Request {
                    purpose: Purpose::SearchedFolder,
                    title: tr!("CHOOSE_SEARCHED_FOLDER_DIALOG_TITLE"),
                    save: false,
                    multiple: false,
                    filters: &[],
                    default_name: String::new(),
                },
            );
        }
        if clicked.choose_converter {
            self.request_file(
                ctx,
                Request {
                    purpose: Purpose::DwgConverter,
                    title: tr!("CHOOSE_DWG_CONVERTER_DIALOG_TITLE"),
                    save: false,
                    multiple: false,
                    filters: PROGRAM_FILTERS,
                    default_name: String::new(),
                },
            );
        }
    }

    /// Closes the window. The assistant's panel opens if it has just been set up there (see
    /// [Self::open_assistant_once_ready]).
    fn close_preferences(&mut self, ctx: &egui::Context) {
        let Some(prefs) = self.preferences.take() else {
            return;
        };
        for field in [assistant::key_field(), pictures::key_field()] {
            keys::forget_typed(ctx, field);
        }
        // Its button pressed with the keyboard would still have it when the panel opens.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        if let Some(closed) = prefs.assistant.close(&self.assistant_settings) {
            self.assistant_closed = Some(closed.since(self.assistant_closed.take()));
        }
    }

    /// The program chosen as the DWG converter, in the dialog Preferences opens: used
    /// from now on when it is one (told by its name), else refused with a message.
    pub(super) fn choose_dwg_converter(&mut self, path: PathBuf) {
        if dwg::converter_at(&path).is_some() {
            self.set_dwg_converter(Some(path));
        } else {
            let file = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            self.messages
                .push(tr!("DWG_CONVERTER_NOT_RECOGNIZED", file = file));
        }
    }

    /// Uses `path` as the DWG converter, or (`None`) the one found on this computer.
    fn set_dwg_converter(&mut self, path: Option<PathBuf>) {
        dwg::set_chosen(path);
        if let Some(prefs) = &mut self.preferences {
            prefs.dwg = DwgStatus::now();
        }
    }
}

/// The programs a DWG converter can be: on Windows `.exe` files, elsewhere any file
/// (programs have no extension).
#[cfg(windows)]
const PROGRAM_FILTERS: &[Filter] = &[Filter::new(tr_noop!("FILTER_PROGRAMS"), &["exe"])];
#[cfg(not(windows))]
const PROGRAM_FILTERS: &[Filter] = &[Filter::new(tr_noop!("FILTER_PROGRAMS"), &[])];

/// The window's contents: its title, its tabs and the settings of the one shown.
pub(super) fn body(ui: &mut egui::Ui, settings: &mut Settings, dwg: &DwgStatus) -> Clicked {
    let mut clicked = Clicked::default();
    ui.set_width(WIDTH);
    // Whichever tab is shown: one being added is kept once read.
    clicked.template_repositories = settings.template_repositories.update(ui.ctx());
    clicked.plugin_repositories = settings.plugin_repositories.update(ui.ctx());
    (settings.assistant_setup).update(ui.ctx(), settings.assistant, settings.pictures);
    clicked.close = crate::ui::title_bar(ui, tr!("PREFERENCES_TITLE"));
    ui.add_space(TEXT_GAP);
    ui.horizontal(|ui| {
        for (tab, name) in [
            (Tab::General, tr!("PREFERENCES_GENERAL_TAB")),
            (Tab::Printing, tr!("PREFERENCES_PRINTING_TAB")),
            (Tab::Assistant, tr!("PREFERENCES_ASSISTANT_TAB")),
            (Tab::Dwg, tr!("PREFERENCES_DWG_TAB")),
            (
                Tab::TemplateRepositories,
                tr!("PREFERENCES_TEMPLATE_REPOSITORIES_TAB"),
            ),
            (
                Tab::PluginRepositories,
                tr!("PREFERENCES_PLUGIN_REPOSITORIES_TAB"),
            ),
        ] {
            ui.selectable_value(settings.tab, tab, name);
        }
    });
    crate::ui::header_line(ui);
    ui.vertical(|ui| {
        ui.set_min_height(MIN_HEIGHT);
        match settings.tab {
            Tab::General => general(ui, settings, &mut clicked),
            Tab::Printing => printing(ui, settings.print, *settings.page_presets),
            Tab::Assistant => {
                let panel = settings.assistant_panel.as_deref();
                let setup = &mut *settings.assistant_setup;
                let (assistant, pictures) = (&mut *settings.assistant, &mut *settings.pictures);
                let finding = &mut *settings.finding;
                // Set up and tested, it is taller than a small window of the app's.
                crate::ui::panels::solid_scroll_bars(ui);
                let height = ui.ctx().content_rect().height() - TAB_CLEARANCE;
                let shown = ui.allocate_ui(egui::vec2(WIDTH, height), |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let open = assistant::show(ui, setup, assistant, pictures, panel);
                            ui.add_space(BLOCK_GAP);
                            (open, finding::show(ui, finding, assistant))
                        })
                        .inner
                });
                (clicked.assistant, clicked.add_folder) = shown.inner;
            }
            Tab::Dwg => dwg_files(ui, dwg, &mut clicked),
            Tab::TemplateRepositories => {
                clicked.template_repositories |= repositories(ui, settings.template_repositories);
            }
            Tab::PluginRepositories => {
                clicked.plugin_repositories |= repositories(ui, settings.plugin_repositories);
            }
        }
    });
    clicked
}

/// The Template repositories and Plugin repositories tabs; whether one was removed.
fn repositories<S: Store>(ui: &mut egui::Ui, editor: &mut Editor<S>) -> bool {
    ui.allocate_ui(egui::vec2(WIDTH, MIN_HEIGHT), |ui| editor.show(ui))
        .inner
}

/// The General tab.
fn general(ui: &mut egui::Ui, settings: &mut Settings, clicked: &mut Clicked) {
    grid(ui).show(ui, |ui| {
        ui.label(tr!("PREFERENCES_THEME"));
        let mut theme = ui.ctx().options(|o| o.theme_preference);
        let hint =
            |t| (t == egui::ThemePreference::System).then(|| tr!("FOLLOW_SYSTEM_THEME_HINT"));
        if choice(
            ui,
            "theme",
            &mut theme,
            &crate::ui::theme::CHOICES,
            crate::ui::theme::label,
            hint,
        ) {
            ui.ctx().set_theme(theme);
        }
        ui.end_row();

        ui.label(tr!("PREFERENCES_LANGUAGE"));
        let hint = |l| (l == i18n::Preference::System).then(|| tr!("FOLLOW_SYSTEM_LANGUAGE_HINT"));
        if choice(
            ui,
            "language",
            settings.language,
            &i18n::choices(),
            i18n::label,
            hint,
        ) {
            i18n::set(settings.language.language());
            ui.ctx().request_repaint();
        }
        ui.end_row();

        ui.label(tr!("PREFERENCES_AUTOSAVE"))
            .on_hover_text(tr!("AUTOSAVE_HINT"));
        let intervals = crate::files::recovery::INTERVALS;
        choice_owned(
            ui,
            "autosave",
            settings.autosave,
            &intervals,
            autosave_label,
            |_| None,
        );
        ui.end_row();

        if version_check::looks_for_updates() {
            ui.label(tr!("PREFERENCES_UPDATE_CHANNEL"))
                .on_hover_text(tr!("UPDATE_CHANNEL_HINT"));
            let all = version_check::Channel::ALL;
            clicked.channel = choice(
                ui,
                "channel",
                settings.channel,
                &all,
                |c| c.label(),
                |_| None,
            );
            ui.end_row();
        }

        ui.label(tr!("PREFERENCES_MOUSE_WHEEL"));
        if ui
            .checkbox(settings.reverse_wheel, tr!("REVERSE_WHEEL"))
            .on_hover_text(tr!("REVERSE_WHEEL_HINT"))
            .changed()
        {
            crate::ui::slider::set_reversed(ui.ctx(), *settings.reverse_wheel);
        }
        ui.end_row();

        ui.label(tr!("PREFERENCES_PAGE_SIZES"))
            .on_hover_text(tr!("PAGE_SIZES_HINT"));
        let all = crate::document::PagePresets::ALL;
        if choice(
            ui,
            "page_sizes",
            settings.page_presets,
            &all,
            |p| p.label(),
            |_| None,
        ) {
            settings.page_presets.set(ui.ctx());
        }
        ui.end_row();

        ui.label(tr!("PREFERENCES_KEYBOARD_SHORTCUTS"));
        let tip = crate::ui::shortcuts::with_key(
            tr!("CHANGE_KEYBOARD_SHORTCUTS_HINT"),
            settings.shortcuts_key,
        );
        clicked.shortcuts = ui
            .button(tr!("CHANGE_KEYBOARD_SHORTCUTS"))
            .on_hover_text(tip)
            .clicked();
        ui.end_row();
    });
}

/// The Printing tab: how every project is exported and printed (resolution, bleed, marks,
/// split over sheets).
fn printing(ui: &mut egui::Ui, s: &mut ExportSettings, page_presets: crate::document::PagePresets) {
    grid(ui).show(ui, |ui| {
        ui.label(tr!("EXPORT_RESOLUTION"))
            .on_hover_text(tr!("EXPORT_RESOLUTION_HINT"));
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut s.dpi).range(72..=1200))
                .on_hover_text(tr!("EXPORT_RESOLUTION_HINT"));
            crate::ui::layers::unit(ui, "DPI");
        });
        ui.end_row();
        ui.label(tr!("EXPORT_PRINT_LINES"));
        ui.horizontal(|ui| {
            for k in ElementKind::ALL {
                ui.checkbox(&mut s.print_lines[k.index()], translate(k.label()));
            }
        });
        ui.end_row();
        ui.label(tr!("EXPORT_MIRROR"))
            .on_hover_text(tr!("EXPORT_MIRROR_HINT"));
        ui.vertical(|ui| {
            ui.checkbox(&mut s.mirror, tr!("EXPORT_MIRROR_HORIZONTALLY"))
                .on_hover_text(tr!("EXPORT_MIRROR_HINT"));
            ui.checkbox(&mut s.mirror_vertical, tr!("EXPORT_MIRROR_VERTICALLY"))
                .on_hover_text(tr!("EXPORT_MIRROR_HINT"));
        });
        ui.end_row();
        ui.label(tr!("EXPORT_LEAVE_BLANK"));
        ui.vertical(|ui| {
            ui.checkbox(
                &mut s.cuts.clip_to_outline,
                tr!("EXPORT_BLANK_OUTSIDE_OUTLINE"),
            );
            ui.checkbox(&mut s.cuts.blank_holes, tr!("EXPORT_BLANK_INSIDE_HOLES"));
        });
        ui.end_row();
        ui.label(tr!("BLEED")).on_hover_text(tr!("BLEED_HINT"));
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut s.bleed_mm)
                    .range(0.0..=crate::export::marks::MAX_MARGIN_MM)
                    .speed(0.1)
                    .fixed_decimals(1),
            )
            .on_hover_text(tr!("BLEED_HINT"));
            crate::ui::layers::unit(ui, "mm");
        });
        ui.end_row();
        ui.label(tr!("EXPORT_MARKS"));
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.crop_marks, tr!("EXPORT_CROP_MARKS"))
                .on_hover_text(tr!("EXPORT_CROP_MARKS_HINT"));
            ui.checkbox(&mut s.registration_marks, tr!("EXPORT_REGISTRATION_MARKS"))
                .on_hover_text(tr!("EXPORT_REGISTRATION_MARKS_HINT"));
        });
        ui.end_row();
        ui.label(tr!("EXPORT_SPLIT"))
            .on_hover_text(tr!("EXPORT_TILE_HINT"));
        ui.checkbox(&mut s.tile, tr!("EXPORT_TILE"))
            .on_hover_text(tr!("EXPORT_TILE_HINT"));
        ui.end_row();
    });
    if s.tile {
        // As far below its row as the other rows are from each other.
        ui.add_space(crate::ui::tokens::DIALOG_ROW_GAP - ui.spacing().item_spacing.y);
        ui.indent("tiling", |ui| {
            grid_in(ui, ui.spacing().indent).show(ui, |ui| {
                ui.label(tr!("EXPORT_SHEET"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("sheet")
                        .selected_text(s.sheet.label([0.0; 2]))
                        .show_ui(ui, |ui| {
                            for p in PageSize::offered(page_presets, s.sheet)
                                .into_iter()
                                .filter(|p| p.portrait_mm().is_some())
                            {
                                ui.selectable_value(&mut s.sheet, p, p.label([0.0; 2]));
                            }
                        });
                });
                ui.end_row();
                ui.label(tr!("PAGE_ORIENTATION"));
                orientation_picker(ui, "sheet-orientation", &mut s.sheet_orientation);
                ui.end_row();
                fn mm(v: &mut f32) -> egui::DragValue<'_> {
                    egui::DragValue::new(v)
                        .range(0.0..=50.0)
                        .speed(0.2)
                        .fixed_decimals(1)
                }
                ui.label(tr!("EXPORT_SHEET_MARGIN"))
                    .on_hover_text(tr!("EXPORT_SHEET_MARGIN_HINT"));
                ui.horizontal(|ui| {
                    ui.add(mm(&mut s.sheet_margin_mm))
                        .on_hover_text(tr!("EXPORT_SHEET_MARGIN_HINT"));
                    crate::ui::layers::unit(ui, "mm");
                });
                ui.end_row();
                ui.label(tr!("EXPORT_TILE_OVERLAP"))
                    .on_hover_text(tr!("EXPORT_TILE_OVERLAP_HINT"));
                ui.horizontal(|ui| {
                    ui.add(mm(&mut s.tile_overlap_mm))
                        .on_hover_text(tr!("EXPORT_TILE_OVERLAP_HINT"));
                    crate::ui::layers::unit(ui, "mm");
                });
                ui.end_row();
                ui.label(tr!("EXPORT_TILE_POSITION"))
                    .on_hover_text(tr!("EXPORT_TILE_POSITION_HINT"));
                ui.horizontal(|ui| {
                    for (v, prefix) in s.tile_offset_mm.iter_mut().zip(["x ", "y "]) {
                        crate::ui::layers::prefixed(ui, prefix, |ui| {
                            ui.add(egui::DragValue::new(v).speed(0.5).fixed_decimals(1))
                        })
                        .on_hover_text(tr!("EXPORT_TILE_POSITION_HINT"));
                    }
                    crate::ui::layers::unit(ui, "mm");
                    if ui
                        .add_enabled(
                            s.tile_offset_mm != [0.0, 0.0],
                            egui::Button::new(tr!("EXPORT_TILE_CENTER")).small(),
                        )
                        .clicked()
                    {
                        s.tile_offset_mm = [0.0, 0.0];
                    }
                });
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut s.tile_marks, tr!("EXPORT_TILE_MARKS"))
                    .on_hover_text(tr!("EXPORT_TILE_MARKS_HINT"));
                ui.end_row();
            })
        });
    }
}

/// The DWG files tab: the converter used.
fn dwg_files(ui: &mut egui::Ui, dwg: &DwgStatus, clicked: &mut Clicked) {
    grid(ui).show(ui, |ui| {
        ui.label(tr!("PREFERENCES_DWG_CONVERTER"))
            .on_hover_text(tr!("DWG_CONVERSION_WHY"));
        ui.vertical(|ui| {
            match &dwg.using {
                Some(c) => {
                    let used_chosen = dwg.chosen_works;
                    ui.label(if used_chosen {
                        tr!("DWG_CONVERTER_CHOSEN", name = c.name())
                    } else {
                        tr!("DWG_CONVERTER_FOUND", name = c.name())
                    });
                    ui.weak(c.path().display().to_string());
                }
                None => {
                    ui.label(tr!("DWG_CONVERTER_NOT_FOUND"));
                }
            }
            ui.horizontal(|ui| {
                clicked.choose_converter = ui
                    .button(tr!("CHOOSE_DWG_CONVERTER"))
                    .on_hover_text(tr!("CHOOSE_DWG_CONVERTER_HINT"))
                    .clicked();
                clicked.find_converter = ui
                    .add_enabled(
                        dwg.chosen.is_some(),
                        egui::Button::new(tr!("FIND_DWG_CONVERTER")),
                    )
                    .on_hover_text(tr!("FIND_DWG_CONVERTER_HINT"))
                    .clicked();
            });
        });
        ui.end_row();
        // Which to pick first when a DWG asks, when there is a choice.
        if dwg.installed.len() > 1 {
            ui.label(tr!("PREFERENCES_DWG_PREFERRED"))
                .on_hover_text(tr!("PREFERENCES_DWG_PREFERRED_HINT"));
            let mut pick = 0;
            let all: Vec<usize> = (0..dwg.installed.len()).collect();
            let name = |i: usize| dwg.installed[i].name();
            if choice(ui, "dwg_preferred", &mut pick, &all, name, |_| None) && pick != 0 {
                clicked.preferred = Some(dwg.installed[pick].id());
            }
            ui.end_row();
        }
    });
    if let Some(chosen) = dwg.chosen.as_ref().filter(|_| !dwg.chosen_works) {
        ui.add_space(BLOCK_GAP);
        let path = chosen.display();
        callout(
            ui,
            Tone::Warning,
            &tr!("DWG_CONVERTER_CHOSEN_MISSING", path = path),
        );
    }
    if dwg.using.is_none() {
        ui.add_space(BLOCK_GAP);
        callout(ui, Tone::Info, tr!("DWG_CONVERTER_NONE"));
    }
}

/// A two-column grid of labels and controls, its labels' column as wide as the widest of
/// [LABELS], so that the window's grids line up.
fn grid(ui: &egui::Ui) -> egui::Grid {
    grid_in(ui, 0.0)
}

/// [grid] for settings indented by `indent` under a row: its labels' column is narrower by
/// it, so its controls line up with the other ones.
fn grid_in(ui: &egui::Ui, indent: f32) -> egui::Grid {
    let width = LABELS
        .iter()
        .map(|k| text_width(ui, translate(k), egui::TextStyle::Body))
        .fold(0.0, f32::max);
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([
            crate::ui::tokens::COLUMN_GAP,
            crate::ui::tokens::DIALOG_ROW_GAP,
        ])
        .min_col_width(width.ceil() - indent)
}

/// How often Autosave keeps a copy, as Preferences says it.
fn autosave_label(minutes: u32) -> String {
    if minutes == 0 {
        tr!("AUTOSAVE_OFF").to_owned()
    } else {
        tr_n!("AUTOSAVE_EVERY", minutes)
    }
}

/// A drop-down of `all`, each by its `name`, with `hint` as its tooltip when it has
/// one; whether another was chosen.
fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> &'static str,
    hint: impl Fn(T) -> Option<&'static str>,
) -> bool {
    choice_owned(ui, id, value, all, |v| name(v).to_owned(), hint)
}

/// As [choice], with names made for it.
fn choice_owned<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> String,
    hint: impl Fn(T) -> Option<&'static str>,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(("preferences", id))
        .width(CHOICE_WIDTH)
        .selected_text(name(*value))
        .show_ui(ui, |ui| {
            for &v in all {
                let mut entry = ui.selectable_value(value, v, name(v));
                if let Some(h) = hint(v) {
                    entry = entry.on_hover_text(h);
                }
                changed |= entry.changed();
            }
        });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `ui` for a frame with `events`; the texts drawn and where.
    fn frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        mut ui: impl FnMut(&mut egui::Ui),
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |root| {
            egui::CentralPanel::default().show(root, |panel| ui(panel));
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            if let egui::Shape::Text(t) = &clipped.shape {
                let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                texts.push((t.galley.text().to_owned(), rect));
            }
        }
        texts
    }

    /// Clicks at `at`, over two frames.
    fn click(ctx: &egui::Context, at: egui::Pos2, mut ui: impl FnMut(&mut egui::Ui)) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(
            ctx,
            vec![egui::Event::PointerMoved(at), button(true)],
            &mut ui,
        );
        frame(ctx, vec![button(false)], &mut ui);
    }

    /// Where `text` was drawn.
    fn at(texts: &[(String, egui::Rect)], text: &str) -> egui::Pos2 {
        texts
            .iter()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("{text:?} not drawn in {texts:?}"))
            .1
            .center()
    }

    pub(super) struct Values {
        pub(super) tab: Tab,
        print: ExportSettings,
        language: i18n::Preference,
        autosave: u32,
        channel: version_check::Channel,
        reverse_wheel: bool,
        page_presets: crate::document::PagePresets,
        pub(super) assistant: crate::assistant::settings::Settings,
        pub(super) assistant_setup: assistant::Setup,
        pub(super) pictures: crate::assistant::pictures::settings::Settings,
        pub(super) finding: crate::assistant::find::settings::Settings,
        template_repositories: Editor<Repositories>,
        plugin_repositories: Editor<plugin::Settings>,
    }

    impl Values {
        pub(super) fn new() -> Self {
            Self {
                tab: Tab::General,
                print: ExportSettings::default(),
                language: i18n::Preference::English,
                autosave: 2,
                channel: version_check::Channel::Stable,
                reverse_wheel: false,
                page_presets: crate::document::PagePresets::Metric,
                assistant: Default::default(),
                assistant_setup: assistant::Setup::new(None, Default::default()),
                pictures: Default::default(),
                finding: Default::default(),
                template_repositories: Editor::new(Repositories::read_from(None)),
                plugin_repositories: Editor::new(plugin::Settings::read_from(None)),
            }
        }

        pub(super) fn body(&mut self, ui: &mut egui::Ui, dwg: &DwgStatus) -> Clicked {
            let mut settings = Settings {
                tab: &mut self.tab,
                print: &mut self.print,
                language: &mut self.language,
                autosave: &mut self.autosave,
                channel: &mut self.channel,
                reverse_wheel: &mut self.reverse_wheel,
                page_presets: &mut self.page_presets,
                assistant: &mut self.assistant,
                assistant_setup: &mut self.assistant_setup,
                pictures: &mut self.pictures,
                finding: &mut self.finding,
                assistant_panel: Some(tr!("SHOW_ASSISTANT").to_owned()),
                template_repositories: &mut self.template_repositories,
                plugin_repositories: &mut self.plugin_repositories,
                shortcuts_key: None,
            };
            body(ui, &mut settings, dwg)
        }
    }

    pub(super) fn found() -> DwgStatus {
        DwgStatus {
            chosen: None,
            chosen_works: false,
            using: Some(dwg::Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"))),
            installed: vec![dwg::Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"))],
        }
    }

    #[test]
    fn the_settings_are_shown_with_their_values() {
        i18n::set(i18n::Language::English);
        let ctx = egui::Context::default();
        let mut values = Values::new();
        let texts = frame(&ctx, vec![], |ui| {
            values.body(ui, &found());
        });
        let drawn: Vec<_> = texts.iter().map(|(t, _)| t.as_str()).collect();
        for text in [
            tr!("PREFERENCES_TITLE"),
            tr!("PREFERENCES_THEME"),
            tr!("PREFERENCES_LANGUAGE"),
            "English (US)",
            tr!("PREFERENCES_AUTOSAVE"),
            "Every 2 minutes",
            tr!("PREFERENCES_PAGE_SIZES"),
            tr!("PAGE_SIZES_METRIC"),
            tr!("PREFERENCES_KEYBOARD_SHORTCUTS"),
            tr!("PREFERENCES_PRINTING_TAB"),
        ] {
            assert!(drawn.contains(&text), "{text:?} not in {drawn:?}");
        }
        let channel = drawn.contains(&tr!("UPDATE_CHANNEL_STABLE"));
        assert_eq!(channel, version_check::looks_for_updates());
        assert!(!drawn.contains(&tr!("PREFERENCES_DWG_CONVERTER")));
        // The converter's tab, picked.
        click(&ctx, at(&texts, tr!("PREFERENCES_DWG_TAB")), |ui| {
            values.body(ui, &found());
        });
        assert_eq!(values.tab, Tab::Dwg);
        let texts = frame(&ctx, vec![], |ui| {
            values.body(ui, &found());
        });
        let drawn: Vec<_> = texts.iter().map(|(t, _)| t.as_str()).collect();
        for text in [
            tr!("PREFERENCES_DWG_CONVERTER"),
            "LibreDWG dwg2dxf (found automatically)",
            "/usr/bin/dwg2dxf",
        ] {
            assert!(drawn.contains(&text), "{text:?} not in {drawn:?}");
        }
        assert!(!drawn.contains(&tr!("PREFERENCES_THEME")));
        // Nothing to say about the converter.
        assert!(!drawn.contains(&tr!("DWG_CONVERTER_NONE")));
    }

    #[test]
    fn its_buttons_say_what_was_clicked() {
        i18n::set(i18n::Language::English);
        let ctx = egui::Context::default();
        let mut values = Values::new();
        let chosen = DwgStatus {
            chosen: Some(PathBuf::from("/opt/dwg2dxf")),
            chosen_works: true,
            using: Some(dwg::Converter::LibreDwg(PathBuf::from("/opt/dwg2dxf"))),
            installed: Vec::new(),
        };
        for (tab, text, expected) in [
            (
                Tab::Dwg,
                tr!("CHOOSE_DWG_CONVERTER"),
                Clicked {
                    choose_converter: true,
                    ..Default::default()
                },
            ),
            (
                Tab::Dwg,
                tr!("FIND_DWG_CONVERTER"),
                Clicked {
                    find_converter: true,
                    ..Default::default()
                },
            ),
            (
                Tab::General,
                tr!("CHANGE_KEYBOARD_SHORTCUTS"),
                Clicked {
                    shortcuts: true,
                    ..Default::default()
                },
            ),
        ] {
            values.tab = tab;
            let texts = frame(&ctx, vec![], |ui| {
                values.body(ui, &chosen);
            });
            let said = texts.iter().any(|(t, _)| t == "LibreDWG dwg2dxf (chosen)");
            assert_eq!(said, tab == Tab::Dwg);
            let mut clicked = Clicked::default();
            click(&ctx, at(&texts, text), |ui| {
                let c = values.body(ui, &chosen);
                clicked.choose_converter |= c.choose_converter;
                clicked.find_converter |= c.find_converter;
                clicked.shortcuts |= c.shortcuts;
            });
            assert_eq!(clicked, expected, "{text}");
        }
    }

    #[test]
    fn a_converter_chosen_but_gone_and_none_found_are_said() {
        i18n::set(i18n::Language::English);
        let ctx = egui::Context::default();
        let mut values = Values::new();
        values.tab = Tab::Dwg;
        let gone = DwgStatus {
            chosen: Some(PathBuf::from("/gone/dwg2dxf")),
            chosen_works: false,
            using: None,
            installed: Vec::new(),
        };
        let texts = frame(&ctx, vec![], |ui| {
            values.body(ui, &gone);
        });
        let all: String = texts
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(all.contains(tr!("DWG_CONVERTER_NOT_FOUND")), "{all}");
        assert!(all.contains("/gone/dwg2dxf"), "{all}");
    }

    #[test]
    fn the_preferred_converter_is_offered_only_with_a_choice() {
        i18n::set(i18n::Language::English);
        let ctx = egui::Context::default();
        let mut values = Values::new();
        values.tab = Tab::Dwg;
        // One installed: nothing to prefer.
        let texts = frame(&ctx, vec![], |ui| {
            values.body(ui, &found());
        });
        assert!(
            !texts
                .iter()
                .any(|(t, _)| t == tr!("PREFERENCES_DWG_PREFERRED"))
        );
        // Both: the first (the preferred one) shown; picking the other says so.
        let libre = dwg::Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"));
        let oda = dwg::Converter::Oda(PathBuf::from("/usr/bin/ODAFileConverter"));
        let both = DwgStatus {
            installed: vec![libre.clone(), oda],
            ..found()
        };
        let mut clicked = Clicked::default();
        let mut run = |events, clicked: &mut Clicked| {
            frame(&ctx, events, |ui| {
                let c = values.body(ui, &both);
                clicked.preferred = clicked.preferred.or(c.preferred);
            })
        };
        let texts = run(vec![], &mut clicked);
        assert!(
            texts
                .iter()
                .any(|(t, _)| t == tr!("PREFERENCES_DWG_PREFERRED"))
        );
        // The drop-down shows dwg2dxf, preferred; its list offers the ODA File Converter.
        let shown: Vec<_> = texts.iter().filter(|(t, _)| t == libre.name()).collect();
        assert!(!shown.is_empty(), "{texts:?}");
        let pos = shown.last().unwrap().1.center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run(
            vec![egui::Event::PointerMoved(pos), press(true)],
            &mut clicked,
        );
        run(vec![press(false)], &mut clicked);
        // The list is drawn from the next frame.
        let texts = run(vec![], &mut clicked);
        let item = at(&texts, "ODA File Converter");
        let press = |pressed| egui::Event::PointerButton {
            pos: item,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run(
            vec![egui::Event::PointerMoved(item), press(true)],
            &mut clicked,
        );
        run(vec![press(false)], &mut clicked);
        assert_eq!(clicked.preferred, Some("oda"));
    }

    /// `PREFERENCES_PREVIEW=out.png cargo test preferences_preview -- --ignored` draws the
    /// repositories' tabs in both themes.
    #[test]
    #[ignore]
    fn preferences_preview() {
        let Ok(path) = std::env::var("PREFERENCES_PREVIEW") else {
            return;
        };
        for (tab, suffix) in [
            (Tab::TemplateRepositories, "-templates.png"),
            (Tab::PluginRepositories, "-plugins.png"),
        ] {
            let path = path.replace(".png", suffix);
            let values = std::cell::RefCell::new(Values::new());
            values.borrow_mut().tab = tab;
            crate::ui::preview::render(&path, egui::vec2(700.0, 480.0), |ui| {
                dialog(ui.ctx(), "preferences")
                    .show(ui.ctx(), |ui| values.borrow_mut().body(ui, &found()));
            });
        }
    }

    #[test]
    fn the_window_keeps_its_size_while_the_repositories_load() {
        use crate::render::effects::repository::serve;
        let long = "A very long repository name ".repeat(6);
        for name in ["Some community templates", long.trim()] {
            let index = serde_json::json!({"format": 1, "name": name, "templates": []});
            let base = serve(vec![("t.json", index.to_string().into_bytes())]);
            // Kept nowhere: without a file, changes stay in memory.
            let mut store = Repositories::read_from(None);
            store.remove(crate::template::repository::OFFICIAL);
            store.add(&format!("{base}t.json"));
            store.add(&format!("{base}gone.json"));
            let mut values = Values::new();
            values.template_repositories = Editor::new(store);
            let ctx = egui::Context::default();
            let show = |values: &mut Values| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 800.0),
                    )),
                    ..Default::default()
                };
                let mut rect = egui::Rect::NOTHING;
                let mut out = ctx.run_ui(input, |ui| {
                    let modal = dialog(ui.ctx(), "preferences");
                    let shown = modal.show(ui.ctx(), |ui| values.body(ui, &found()));
                    rect = shown.response.rect;
                });
                out.textures_delta.clear();
                let drawn = |text: &str| {
                    out.shapes.iter().any(|c| match &c.shape {
                        egui::Shape::Text(t) => t.galley.text() == text,
                        _ => false,
                    })
                };
                let table = drawn(tr!("REPOSITORY_ADDRESS"));
                (
                    rect,
                    table,
                    drawn(tr!("REPOSITORY_STATUS_FAILED")) && drawn(name),
                )
            };
            // Placed on the General tab, then switched.
            (0..3).for_each(|_| _ = show(&mut values));
            let (before, ..) = show(&mut values);
            values.tab = Tab::TemplateRepositories;
            let mut after_loading = 0;
            for _ in 0..500 {
                let (rect, table, loaded) = show(&mut values);
                assert_eq!(rect, before);
                assert!(table, "the table is drawn in each frame");
                after_loading += usize::from(loaded);
                if after_loading == 5 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(after_loading, 5, "never loaded");
        }
    }

    #[test]
    fn autosave_intervals_read_naturally() {
        i18n::set(i18n::Language::English);
        assert_eq!(autosave_label(0), tr!("AUTOSAVE_OFF"));
        assert_eq!(autosave_label(1), "Every minute");
        assert_eq!(autosave_label(30), "Every 30 minutes");
    }

    /// The window as the app shows it, while the converter chosen is the program's.
    mod in_the_app {
        use super::super::*;
        use crate::app::testing::{click, escape, settle};
        use crate::ui::shortcuts::Command;

        fn lock() -> std::sync::MutexGuard<'static, ()> {
            (dwg::SETTINGS_LOCK.lock()).unwrap_or_else(|e| e.into_inner())
        }

        #[test]
        fn its_command_opens_it_and_escape_closes_it() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            app.run_command(&ctx, Command::Preferences);
            let texts = settle(&ctx, |ctx| app.preferences_window(ctx));
            assert!(texts.iter().any(|(t, _)| t == tr!("PREFERENCES_TITLE")));
            escape(&ctx, |ctx| app.preferences_window(ctx));
            assert!(app.preferences.is_none());
        }

        #[test]
        fn change_opens_the_keyboard_shortcuts_in_its_place() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            app.open_preferences();
            click(&ctx, tr!("CHANGE_KEYBOARD_SHORTCUTS"), |ctx| {
                app.preferences_window(ctx)
            });
            assert!(app.preferences.is_none());
            assert!(app.shortcuts_editor.is_some());
        }

        #[test]
        fn the_printing_tab_sets_how_every_project_is_printed() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let ctx = egui::Context::default();
            set_interaction(&ctx);
            let mut app = ArtworkApp::for_tests();
            app.open_preferences();
            let left = |texts: &[(String, egui::Rect)], want: &str| {
                let found = texts.iter().find(|(t, _)| t == want);
                found.map(|(_, r)| r.left())
            };
            let go = |app: &mut ArtworkApp, text: &str| {
                click(&ctx, text, |ctx| app.preferences_window(ctx));
                settle(&ctx, |ctx| app.preferences_window(ctx))
            };
            let texts = go(&mut app, tr!("PREFERENCES_PRINTING_TAB"));
            assert!(left(&texts, tr!("BLEED")).is_some());
            assert!(left(&texts, tr!("PREFERENCES_THEME")).is_none());
            go(&mut app, translate(ElementKind::Outline.label()));
            assert_eq!(app.export_settings.print_lines, [false, true]);
            // The sheets' settings show once the page is split, lined up with the others.
            assert!(left(&texts, tr!("EXPORT_TILE_OVERLAP")).is_none());
            let texts = go(&mut app, tr!("EXPORT_TILE"));
            assert!(app.export_settings.tile);
            assert!(left(&texts, tr!("EXPORT_TILE_OVERLAP")).is_some());
            let split = left(&texts, tr!("EXPORT_TILE")).unwrap();
            let marks = left(&texts, tr!("EXPORT_TILE_MARKS")).unwrap();
            assert!((split - marks).abs() <= 1.0, "{split} {marks}");
            // And as far apart as the other rows.
            let top = |want: &str| texts.iter().find(|(t, _)| t == want).unwrap().1.top();
            let row = top(tr!("EXPORT_SPLIT")) - top(tr!("EXPORT_MARKS"));
            let nested = top(tr!("EXPORT_SHEET")) - top(tr!("EXPORT_SPLIT"));
            assert!((row - nested).abs() <= 1.0, "{row} {nested}");
            assert!(!app.is_modified(), "not the project's");
        }

        /// Preferences open on `tab`, their repositories kept in `dir`: none at first.
        fn with_repositories(app: &mut ArtworkApp, dir: &std::path::Path, tab: Tab) {
            let mut templates = Repositories::read_from(Some(dir.join("templates.json")));
            templates.remove(crate::template::repository::OFFICIAL);
            templates.save();
            let mut plugins = plugin::Settings::read_from(Some(dir.join("plugins.json")));
            plugins.remove_repository(crate::render::effects::repository::OFFICIAL);
            plugins.save();
            app.open_preferences();
            let prefs = app.preferences.as_mut().unwrap();
            prefs.tab = tab;
            prefs.template_repositories = Editor::new(templates);
            prefs.plugin_repositories = Editor::new(plugins);
        }

        #[test]
        fn the_repositories_have_a_tab_for_each_kind() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let dir =
                std::env::temp_dir().join(format!("artwork-prefs-repos-{}", std::process::id()));
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            with_repositories(&mut app, &dir, Tab::General);
            let mut go = |text: &str| {
                click(&ctx, text, |ctx| app.preferences_window(ctx));
                let texts = settle(&ctx, |ctx| app.preferences_window(ctx));
                move |want: &str| texts.iter().any(|(t, _)| t == want)
            };
            let has = go(tr!("PREFERENCES_TEMPLATE_REPOSITORIES_TAB"));
            assert!(has(tr!("TEMPLATE_REPOSITORIES_INTRO")));
            assert!(has(tr!("NO_TEMPLATE_REPOSITORIES")) && has(tr!("ADD_REPOSITORY")));
            assert!(!has(tr!("PREFERENCES_THEME")));
            let has = go(tr!("PREFERENCES_PLUGIN_REPOSITORIES_TAB"));
            assert!(has(tr!("PLUGIN_REPOSITORIES_INTRO")) && has(tr!("NO_REPOSITORIES")));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn choose_opens_a_file_dialog_and_hides_the_window_meanwhile() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            app.open_preferences();
            app.preferences.as_mut().unwrap().tab = Tab::Dwg;
            click(&ctx, tr!("CHOOSE_DWG_CONVERTER"), |ctx| {
                app.preferences_window(ctx)
            });
            assert!(app.browser.is_open());
            let texts = settle(&ctx, |ctx| app.preferences_window(ctx));
            assert!(!texts.iter().any(|(t, _)| t == tr!("PREFERENCES_TITLE")));
            assert!(app.preferences.is_some(), "still open, under the dialog");
        }

        #[test]
        fn a_program_chosen_is_used_when_it_is_a_converter_until_found_again() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let before = dwg::chosen();
            let dir = std::env::temp_dir()
                .join(format!("artwork-prefs-converter-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let (other, converter) = (dir.join("notes"), dir.join("dwg2dxf"));
            std::fs::write(&other, "").unwrap();
            std::fs::write(&converter, "").unwrap();
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            app.open_preferences();
            app.preferences.as_mut().unwrap().tab = Tab::Dwg;
            // Not a converter: refused, said so.
            app.on_files(&ctx, Purpose::DwgConverter, vec![other], true);
            let refused = tr!("DWG_CONVERTER_NOT_RECOGNIZED", file = "notes");
            assert_eq!(app.messages.last(), Some(&refused));
            assert_eq!(dwg::chosen(), before);
            // A converter: used, and the window says so.
            app.on_files(&ctx, Purpose::DwgConverter, vec![converter.clone()], true);
            let chosen = dwg::chosen();
            let shown = app.preferences.as_ref().map(|p| p.dwg.clone());
            let texts = settle(&ctx, |ctx| app.preferences_window(ctx));
            // Find automatically: forgotten.
            click(&ctx, tr!("FIND_DWG_CONVERTER"), |ctx| {
                app.preferences_window(ctx)
            });
            let after = dwg::chosen();
            dwg::set_chosen(before);
            let _ = std::fs::remove_dir_all(&dir);
            assert_eq!(chosen.as_ref(), Some(&converter));
            let shown = shown.unwrap();
            assert!(shown.chosen_works);
            assert_eq!(shown.using, Some(dwg::Converter::LibreDwg(converter)));
            assert!(texts.iter().any(|(t, _)| t == "LibreDWG dwg2dxf (chosen)"));
            assert_eq!(after, None);
            assert_eq!(app.preferences.map(|p| p.dwg.chosen), Some(None));
        }
    }
}
