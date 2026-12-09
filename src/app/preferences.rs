//! Edit > Preferences: the app's own settings, kept between sessions and not with any
//! project: the theme, the language, how often unsaved changes are autosaved, which new
//! versions to tell about, the mouse wheel's direction on values, the keyboard shortcuts
//! (their own window) and the DWG
//! converter. A change takes effect at once; the window's cross closes it.

use super::*;
use crate::template::dwg;
use crate::ui::callout::{Tone, callout};

/// Where the DWG converter chosen is kept with the app's preferences: its path, or
/// nothing to find one (see `template::dwg::find`).
pub(super) const DWG_CONVERTER_KEY: &str = "dwg_converter";
/// Where the kind of DWG converter preferred is kept with the app's preferences: its
/// `Converter::id`, or nothing for dwg2dxf first.
pub(super) const DWG_PREFERRED_KEY: &str = "dwg_preferred_converter";

/// The window's width.
const WIDTH: f32 = 460.0;
/// The drop-downs' width: their names run longer than a panel's.
const CHOICE_WIDTH: f32 = 260.0;

/// The labels of the window's grid, which sizes its first column to the widest.
const LABELS: [&str; 9] = [
    tr_noop!("PREFERENCES_THEME"),
    tr_noop!("PREFERENCES_LANGUAGE"),
    tr_noop!("PREFERENCES_AUTOSAVE"),
    tr_noop!("PREFERENCES_UPDATE_CHANNEL"),
    tr_noop!("PREFERENCES_MOUSE_WHEEL"),
    tr_noop!("PREFERENCES_PAGE_SIZES"),
    tr_noop!("PREFERENCES_KEYBOARD_SHORTCUTS"),
    tr_noop!("PREFERENCES_DWG_CONVERTER"),
    tr_noop!("PREFERENCES_DWG_PREFERRED"),
];

/// The open window: what it says about the DWG converter, looked at when it opens and
/// when the converter is changed (not each frame: looking reads folders).
pub(super) struct Preferences {
    dwg: DwgStatus,
}

impl Preferences {
    pub(super) fn new() -> Self {
        Self {
            dwg: DwgStatus::now(),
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
    pub language: &'a mut i18n::Preference,
    pub autosave: &'a mut u32,
    pub channel: &'a mut version_check::Channel,
    /// The mouse wheel down raises values (see `ui::slider`).
    pub reverse_wheel: &'a mut bool,
    /// The page sizes the lists offer, and Fit to trim line picks from.
    pub page_presets: &'a mut crate::document::PagePresets,
    /// The Keyboard shortcuts command's key, shown in its button's tooltip.
    pub shortcuts_key: Option<&'a String>,
}

/// What was clicked in the window.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Clicked {
    pub close: bool,
    pub channel: bool,
    pub shortcuts: bool,
    pub choose_converter: bool,
    pub find_converter: bool,
    /// The kind of converter now preferred (its `Converter::id`), when changed.
    pub preferred: Option<&'static str>,
}

impl ArtworkApp {
    /// Opens Edit > Preferences.
    pub(super) fn open_preferences(&mut self) {
        self.preferences = Some(Preferences::new());
    }

    /// The Preferences window, while open. Hidden while a file dialog of the app's own
    /// (the built-in browser) chooses the DWG converter, so as not to cover it.
    pub(super) fn preferences_window(&mut self, ctx: &egui::Context) {
        let Some(prefs) = &self.preferences else {
            return;
        };
        if self.browser.is_open() {
            return;
        }
        let keys = self.shortcuts.texts(ctx);
        let mut settings = Settings {
            language: &mut self.language,
            autosave: &mut self.autosave.minutes,
            channel: &mut self.update_channel,
            reverse_wheel: &mut self.reverse_wheel,
            page_presets: &mut self.page_presets,
            shortcuts_key: keys.get(&Command::KeyboardShortcuts),
        };
        let response =
            dialog(ctx, "preferences").show(ctx, |ui| body(ui, &mut settings, &prefs.dwg));
        let close = response.should_close();
        let clicked = response.inner;
        // A change of channel looks again right away.
        if clicked.channel {
            self.version_check = version_check::start(self.update_channel);
        }
        if clicked.close || close {
            self.preferences = None;
        }
        if clicked.shortcuts {
            self.preferences = None;
            self.open_shortcuts();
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

/// The window's contents: its title, the settings' grid and the DWG converter.
pub(super) fn body(ui: &mut egui::Ui, settings: &mut Settings, dwg: &DwgStatus) -> Clicked {
    let mut clicked = Clicked::default();
    ui.set_width(WIDTH);
    clicked.close = crate::ui::title_bar(ui, tr!("PREFERENCES_TITLE"));
    ui.separator();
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
    ui.separator();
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
        ui.add_space(4.0);
        let path = chosen.display();
        callout(
            ui,
            Tone::Warning,
            &tr!("DWG_CONVERTER_CHOSEN_MISSING", path = path),
        );
    }
    if dwg.using.is_none() {
        ui.add_space(4.0);
        callout(ui, Tone::Info, tr!("DWG_CONVERTER_NONE"));
    }
    clicked
}

/// A two-column grid of labels and controls, its labels' column as wide as the widest of
/// [LABELS], so that the window's grids line up.
fn grid(ui: &egui::Ui) -> egui::Grid {
    let width = LABELS
        .iter()
        .map(|k| text_width(ui, translate(k), egui::TextStyle::Body))
        .fold(0.0, f32::max);
    egui::Grid::new(ui.next_auto_id())
        .num_columns(2)
        .spacing([
            crate::ui::tokens::COLUMN_GAP,
            crate::ui::tokens::PANEL_ROW_GAP,
        ])
        .min_col_width(width.ceil())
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

    struct Values {
        language: i18n::Preference,
        autosave: u32,
        channel: version_check::Channel,
        reverse_wheel: bool,
        page_presets: crate::document::PagePresets,
    }

    impl Values {
        fn new() -> Self {
            Self {
                language: i18n::Preference::English,
                autosave: 2,
                channel: version_check::Channel::Stable,
                reverse_wheel: false,
                page_presets: crate::document::PagePresets::Metric,
            }
        }

        fn body(&mut self, ui: &mut egui::Ui, dwg: &DwgStatus) -> Clicked {
            let mut settings = Settings {
                language: &mut self.language,
                autosave: &mut self.autosave,
                channel: &mut self.channel,
                reverse_wheel: &mut self.reverse_wheel,
                page_presets: &mut self.page_presets,
                shortcuts_key: None,
            };
            body(ui, &mut settings, dwg)
        }
    }

    fn found() -> DwgStatus {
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
            tr!("PREFERENCES_DWG_CONVERTER"),
            "LibreDWG dwg2dxf (found automatically)",
            "/usr/bin/dwg2dxf",
        ] {
            assert!(drawn.contains(&text), "{text:?} not in {drawn:?}");
        }
        let channel = drawn.contains(&tr!("UPDATE_CHANNEL_STABLE"));
        assert_eq!(channel, version_check::looks_for_updates());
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
        let texts = frame(&ctx, vec![], |ui| {
            values.body(ui, &chosen);
        });
        assert!(texts.iter().any(|(t, _)| t == "LibreDWG dwg2dxf (chosen)"));
        for (text, expected) in [
            (
                tr!("CHOOSE_DWG_CONVERTER"),
                Clicked {
                    choose_converter: true,
                    ..Default::default()
                },
            ),
            (
                tr!("FIND_DWG_CONVERTER"),
                Clicked {
                    find_converter: true,
                    ..Default::default()
                },
            ),
            (
                tr!("CHANGE_KEYBOARD_SHORTCUTS"),
                Clicked {
                    shortcuts: true,
                    ..Default::default()
                },
            ),
        ] {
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
        fn choose_opens_a_file_dialog_and_hides_the_window_meanwhile() {
            i18n::set(i18n::Language::English);
            let _settings = lock();
            let ctx = egui::Context::default();
            let mut app = ArtworkApp::for_tests();
            app.open_preferences();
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
