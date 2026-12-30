//! Templates in the app's UI: the dialogs deleting the one edited and naming a copy,
//! and the form of its settings (its `template.json`) in the Template properties panel.
//! The project's template is edited for the project alone, unless the user picks one of
//! their templates: the original, or a copy.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Rect, Ui};

use crate::app::{dialog, dialog_button_row};
use crate::document::{CUSTOM_PAGE_RANGE_MM, Orientation, P2, PageSize};
use crate::i18n::tr;
use crate::template::controllers::Database;
use crate::template::{PageConfig, PageSizeConfig, TemplateConfig};
use crate::ui::suggest::suggest_field;
use crate::ui::tokens::{BLOCK_GAP, COLUMN_GAP, PANEL_ROW_GAP, TEXT_GAP};

/// Width of the dialogs' fields.
const FIELD_WIDTH: f32 = 220.0;

/// A dialog about templates, open over the window.
pub enum Dialog {
    /// Asks before deleting the user template being edited.
    Delete {
        /// As shown.
        name: String,
        /// The open project uses it: said that it keeps its copy.
        in_use: bool,
    },
    /// Asks where the changes to the project's template go.
    Edit {
        /// The template's name, as shown.
        name: String,
        /// A copy's, as the user may change it.
        copy: String,
        /// The user's own template the project's comes from, by name and version.
        original: Option<String>,
        /// For a template of a repository: its next version.
        version: Option<NextVersion>,
        /// The one picked.
        choice: EditChoice,
        /// A local repository takes pushes: what pushing a copy does is said too. Asked in
        /// the background as the dialog opens, so it may come after.
        pushes: Arc<AtomicBool>,
    },
}

/// Where the changes to the project's template go, as the Edit dialog offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditChoice {
    /// Into the project alone.
    Project,
    /// Into the user's own template.
    Original,
    /// Into the next version of the same template.
    Version,
    /// Into a template of its own.
    Other,
}

/// The next version of a template of a repository, as the Edit dialog offers it.
pub struct NextVersion {
    /// The template's name and the version after its own ("T16 1.3").
    pub name: String,
    /// The user's template that is a version of it already, by folder, and its name and
    /// version: opened rather than making a second one.
    pub mine: Option<(String, String)>,
}

/// What a copy of a template is.
#[derive(Clone, Debug, PartialEq)]
pub enum CopyAs {
    /// The next version of the same template: its name and its id in the repository kept.
    NextVersion,
    /// A template of its own, of this name.
    Other(String),
}

/// What the user decided in a dialog.
pub enum Outcome {
    /// Still open.
    Open,
    /// Closed without doing anything.
    Canceled,
    /// Delete the template being edited; the project, if it uses it, keeps its copy.
    Delete,
    /// Edit the project's template for the project alone.
    EditForProject,
    /// Edit the user's template the project's comes from.
    EditOriginal,
    /// Edit a copy of the template.
    EditCopy(CopyAs),
    /// Edit the user's template of this folder instead.
    EditMine(String),
}

impl Dialog {
    /// Shows the dialog and returns what was decided.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        match self {
            Dialog::Delete { name, in_use } => delete_dialog(ctx, name, *in_use),
            Dialog::Edit {
                name,
                copy,
                original,
                version,
                choice,
                pushes,
            } => edit_dialog(
                ctx,
                name,
                copy,
                original.as_deref(),
                version.as_ref(),
                choice,
                pushes.load(Ordering::Relaxed),
            ),
        }
    }
}

/// Suggestions as the suggestion fields take them.
fn owned(names: Vec<&str>) -> Vec<String> {
    names.into_iter().map(str::to_owned).collect()
}

/// `text` trimmed, `None` when nothing is left.
fn non_empty(text: &str) -> Option<String> {
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// A text field of the dialogs' width (or less, in a narrow panel), with a hint shown
/// while it is empty.
fn text_field(ui: &mut Ui, text: &mut String, hint: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(FIELD_WIDTH.min(ui.available_width())),
    )
}

/// The description's field: a box of a few lines, the text wrapped in it, as wide as
/// [text_field]. A description is one line (a template repository refuses others), so a
/// line break typed or pasted becomes a space.
fn description_field(ui: &mut Ui, text: &mut String) -> egui::Response {
    let response = ui.add(
        egui::TextEdit::multiline(text)
            .hint_text(tr!("TEMPLATE_DESCRIPTION_HINT"))
            .desired_rows(3)
            .desired_width(FIELD_WIDTH.min(ui.available_width())),
    );
    if text.contains(['\r', '\n']) {
        *text = one_line(text);
    }
    response
}

/// `text` with each line break a space (one char for one, so the cursor stays put).
fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// A one-line label cut to `max_width` with "…"; while the mouse is over a text too
/// long, it scrolls to its end and back, marquee style, easing in and out.
fn marquee_label(ui: &mut Ui, text: &str, max_width: f32) -> egui::Response {
    const SPEED: f64 = 120.0; // average points per second
    const DELAY: f64 = 0.5; // seconds before the first move
    const HOLD: f64 = 2.0; // seconds held at each end
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let full = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), color);
    let width = full.size().x.min(max_width.max(0.0));
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, full.size().y), egui::Sense::hover());
    let start_id = response.id.with("marquee_start");
    if full.size().x > width && response.hovered() {
        let now = ui.input(|i| i.time);
        let start = ui.data_mut(|d| *d.get_temp_mut_or(start_id, now));
        let overflow = (full.size().x - width) as f64;
        let travel = (overflow / SPEED).max(0.3);
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let t = (now - start - DELAY).max(0.0) % (2.0 * (travel + HOLD));
        let offset = if t < travel {
            ease(t / travel) * overflow
        } else if t < travel + HOLD {
            overflow
        } else if t < 2.0 * travel + HOLD {
            (1.0 - ease((t - travel - HOLD) / travel)) * overflow
        } else {
            0.0
        };
        ui.painter().with_clip_rect(rect).galley(
            rect.min - egui::vec2(offset as f32, 0.0),
            full,
            color,
        );
        ui.ctx().request_repaint();
    } else {
        ui.data_mut(|d| d.remove::<f64>(start_id));
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(rect.min, galley, color);
    }
    response
}

fn delete_dialog(ctx: &egui::Context, name: &str, in_use: bool) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = dialog(ctx, "delete_template").show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.strong(tr!("CONFIRM_DELETE_TEMPLATE", name = name));
        ui.add_space(TEXT_GAP);
        crate::ui::callout::callout(
            ui,
            crate::ui::callout::Tone::Warning,
            tr!("DELETE_TEMPLATE_WARNING"),
        );
        if in_use {
            ui.add_space(BLOCK_GAP);
            ui.label(tr!("DELETE_TEMPLATE_IN_USE"));
        }
        dialog_button_row(ui, |ui| {
            if ui
                .add(crate::app::danger_button(tr!("DELETE_TEMPLATE_BUTTON")))
                .clicked()
            {
                outcome = Outcome::Delete;
            }
            if ui.button(tr!("CANCEL")).clicked() {
                outcome = Outcome::Canceled;
            }
        });
    });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Canceled;
    }
    outcome
}

/// Asks where the changes to the project's template `name` go: into the project alone, into
/// the user's `original`, into its next `version` (or the user's own, opened instead) or
/// into another template, named here (`copy`, proposed). What pushing a copy does is said only
/// when a local repository takes `pushes`.
fn edit_dialog(
    ctx: &egui::Context,
    name: &str,
    copy: &mut String,
    original: Option<&str>,
    version: Option<&NextVersion>,
    choice: &mut EditChoice,
    pushes: bool,
) -> Outcome {
    let mut outcome = Outcome::Open;
    let response = dialog(ctx, "edit_template").show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.strong(tr!("EDIT_TEMPLATE_TITLE", name = name));
        ui.add_space(TEXT_GAP);
        ui.label(tr!("EDIT_TEMPLATE_QUESTION"));
        // Each choice, with what it means set in under it.
        let mut row = |ui: &mut Ui, value: EditChoice, label: &str, about: &str| {
            ui.add_space(BLOCK_GAP);
            ui.radio_value(choice, value, label);
            ui.indent(label, |ui| ui.weak(about));
        };
        row(
            ui,
            EditChoice::Project,
            tr!("EDIT_TEMPLATE_FOR_PROJECT"),
            tr!("EDIT_TEMPLATE_FOR_PROJECT_INFO"),
        );
        if let Some(original) = original {
            let label = tr!("EDIT_TEMPLATE_ORIGINAL", name = original);
            let about = tr!("EDIT_TEMPLATE_ORIGINAL_INFO");
            row(ui, EditChoice::Original, &label, about);
        }
        let with_push = |about: &str, push: &str| match pushes {
            true => format!("{about} {push}"),
            false => about.to_owned(),
        };
        let mine = version.and_then(|v| v.mine.as_ref());
        if let Some(v) = version {
            let (label, about) = match mine {
                Some((_, mine)) => (
                    tr!("EDIT_TEMPLATE_COPY_MINE", name = mine),
                    tr!("EDIT_TEMPLATE_COPY_MINE_INFO").to_owned(),
                ),
                None => (
                    tr!("EDIT_TEMPLATE_COPY_VERSION", name = v.name),
                    with_push(
                        tr!("EDIT_TEMPLATE_COPY_VERSION_INFO"),
                        tr!("EDIT_TEMPLATE_COPY_VERSION_PUSH"),
                    ),
                ),
            };
            row(ui, EditChoice::Version, &label, &about);
        }
        row(
            ui,
            EditChoice::Other,
            tr!("EDIT_TEMPLATE_COPY_OTHER"),
            &with_push(
                tr!("EDIT_TEMPLATE_COPY_OTHER_INFO"),
                tr!("EDIT_TEMPLATE_COPY_OTHER_PUSH"),
            ),
        );
        let mut enter = false;
        // Only another template takes another name.
        if *choice == EditChoice::Other {
            ui.add_space(BLOCK_GAP);
            ui.horizontal(|ui| {
                ui.label(tr!("TEMPLATE_NAME"));
                let field = text_field(ui, copy, "");
                enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                // Typed over at once.
                if ui.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
            });
        }
        let can = *choice != EditChoice::Other || non_empty(copy).is_some();
        let button = match (*choice, mine) {
            (EditChoice::Version, Some(_)) => tr!("EDIT_TEMPLATE_COPY_MINE_BUTTON"),
            (EditChoice::Version | EditChoice::Other, _) => tr!("EDIT_TEMPLATE_COPY_BUTTON"),
            _ => tr!("EDIT_TEMPLATE_BUTTON"),
        };
        let (ok, cancel) = crate::app::dialog_buttons(ui, button, can);
        if ok || (enter && can) {
            outcome = match (*choice, mine) {
                (EditChoice::Project, _) => Outcome::EditForProject,
                (EditChoice::Original, _) => Outcome::EditOriginal,
                (EditChoice::Version, Some((id, _))) => Outcome::EditMine(id.clone()),
                (EditChoice::Version, None) => Outcome::EditCopy(CopyAs::NextVersion),
                (EditChoice::Other, _) => match non_empty(copy) {
                    Some(name) => Outcome::EditCopy(CopyAs::Other(name)),
                    None => Outcome::Open,
                },
            };
        } else if cancel {
            outcome = Outcome::Canceled;
        }
    });
    if response.should_close() && matches!(outcome, Outcome::Open) {
        outcome = Outcome::Canceled;
    }
    outcome
}

/// The settings of the template being edited, as changed in the Template properties
/// panel.
pub struct PropertiesForm {
    /// Its settings as read: what the form doesn't show is kept.
    config: TemplateConfig,
    vendor: String,
    model: String,
    name: String,
    description: String,
    version: String,
    /// Printed and checked on the controller, at this version: cleared when the version
    /// is changed.
    verified: bool,
    /// The page it is made for; `None` leaves the project's as it is.
    page: Option<PageSize>,
    /// For a custom page: width and height as given, in mm.
    custom_mm: P2,
    /// `None` leaves the project's, or follows a custom size's.
    orientation: Option<Orientation>,
    /// A page setting the form can't show (an unknown name): kept unless changed.
    page_error: Option<String>,
    /// The name field takes the focus when next shown (a new template, to be named).
    pub focus_name: bool,
    /// Width and height of the template's trim line, in mm, for **Fit to trim line**;
    /// `None` while it has none. Set before each `show`.
    pub trim_size: Option<P2>,
    /// Where **Fit to trim line** was last drawn.
    fit_button: Rect,
}

impl PropertiesForm {
    pub fn new(config: &TemplateConfig) -> Self {
        let config = config.clone();
        let page_cfg = config.page.clone().unwrap_or_default();
        let (page, page_error) = match page_cfg.setup() {
            Ok(setup) => (setup.size, None),
            Err(value) => (None, Some(value)),
        };
        let custom_mm = match &page_cfg.size {
            Some(PageSizeConfig::Mm(mm)) => *mm,
            _ => [250.0, 400.0],
        };
        let orientation = match page_cfg.orientation.as_deref().map(str::trim) {
            Some(o) if o.eq_ignore_ascii_case("landscape") => Some(Orientation::Landscape),
            Some(o) if o.eq_ignore_ascii_case("portrait") => Some(Orientation::Portrait),
            _ => None,
        };
        Self {
            vendor: config.vendor.clone().unwrap_or_default(),
            model: config.model.clone().unwrap_or_default(),
            name: config.name.clone().unwrap_or_default(),
            description: config.description.clone().unwrap_or_default(),
            version: config.version.clone().unwrap_or_default(),
            verified: config.verified,
            page,
            custom_mm,
            orientation,
            page_error,
            focus_name: false,
            trim_size: None,
            fit_button: Rect::NOTHING,
            config,
        }
    }

    /// The template's settings with the form's.
    fn config(&self) -> TemplateConfig {
        let mut config = self.config.clone();
        config.vendor = non_empty(&self.vendor);
        config.model = non_empty(&self.model);
        config.name = non_empty(&self.name);
        config.description = non_empty(&self.description);
        config.version = non_empty(&self.version);
        config.verified = self.verified;
        if self.page_error.is_none() {
            let size = self.page.map(|p| match p {
                PageSize::Custom => PageSizeConfig::Mm(self.custom_mm),
                p => PageSizeConfig::Named(format!("{p:?}")),
            });
            let orientation = self.orientation.map(|o| match o {
                Orientation::Landscape => "landscape".to_owned(),
                Orientation::Portrait => "portrait".to_owned(),
            });
            config.page = (size.is_some() || orientation.is_some())
                .then_some(PageConfig { size, orientation });
        }
        config
    }

    /// **Fit to trim line**, an icon button: picks the smallest page the trim line fits on,
    /// and the orientation it fits in. Grayed out without a trim line, or with one larger
    /// than every page offered (its tooltip says why).
    fn fit_to_trim_line_button(&mut self, ui: &mut Ui) {
        let presets = crate::document::PagePresets::of(ui.ctx());
        let fit = (self.trim_size).map(|size| PageSize::smallest_fitting(size, presets));
        let tip = match fit {
            None => tr!("FIT_PAGE_NO_TRIM_LINE_HINT"),
            Some(None) => tr!("FIT_PAGE_TRIM_LINE_TOO_LARGE_HINT"),
            Some(Some(_)) => tr!("FIT_PAGE_TO_TRIM_LINE_HINT"),
        };
        let side = crate::ui::tokens::ICON_TOOL;
        let enabled = matches!(fit, Some(Some(_)));
        let r = crate::ui::layers::flat_button(
            ui,
            egui::vec2(side, side),
            enabled,
            tip,
            |p, rect, c| {
                draw_fit_page(p, rect, c);
            },
        );
        self.fit_button = r.rect;
        // The template tour's step fitting the page points here.
        crate::ui::tour::mark_scrolled(ui, crate::ui::tour::Anchor::FitPage, r.rect);
        if r.clicked()
            && let Some(Some((page, orientation))) = fit
        {
            self.page = Some(page);
            self.orientation = Some(orientation);
        }
    }

    /// The page rows of the grid: the page size and orientation, and **Fit to trim line**
    /// right of them, centered on both rows.
    fn page_rows(&mut self, ui: &mut Ui) {
        // Level with the drop-down, the first of its lines.
        let line = ui.spacing().interact_size.y;
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(line);
            ui.add_space((line - ui.text_style_height(&egui::TextStyle::Body)) / 2.0);
            ui.add(egui::Label::new(tr!("PAGE_SECTION")).extend());
        });
        if let Some(value) = self.page_error.clone() {
            ui.vertical(|ui| {
                crate::ui::callout::callout_small(
                    ui,
                    crate::ui::callout::Tone::Warning,
                    &tr!("TEMPLATE_PAGE_NOT_UNDERSTOOD", value = value),
                );
                ui.add_space(BLOCK_GAP);
                if ui.button(tr!("TEMPLATE_PAGE_RESET")).clicked() {
                    self.page_error = None;
                }
            });
            ui.end_row();
            return;
        }
        // From the top of its cell: the grid would center the first line in the rows' height,
        // leaving a gap above.
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                // Room left for the button after the field.
                let reserved = crate::ui::tokens::ICON_TOOL + ui.spacing().item_spacing.x;
                let width = FIELD_WIDTH.min(ui.available_width() - reserved).max(0.0);
                ui.vertical(|ui| {
                    let custom = self.custom_mm;
                    let label = |p: Option<PageSize>| match p {
                        Some(p) => p.label(custom),
                        None => tr!("TEMPLATE_PAGE_NOT_SET").to_owned(),
                    };
                    egui::ComboBox::from_id_salt("template_page")
                        .width(width)
                        .selected_text(label(self.page))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.page, None, label(None));
                            let presets = crate::document::PagePresets::of(ui.ctx());
                            let current = self.page.unwrap_or(PageSize::Custom);
                            for p in PageSize::offered(presets, current) {
                                ui.selectable_value(&mut self.page, Some(p), label(Some(p)));
                            }
                        });
                    if self.page == Some(PageSize::Custom) {
                        ui.horizontal(|ui| {
                            for (i, prefix) in [tr!("PAGE_CUSTOM_WIDTH"), tr!("PAGE_CUSTOM_HEIGHT")]
                                .into_iter()
                                .enumerate()
                            {
                                crate::ui::layers::prefixed(ui, prefix, |ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.custom_mm[i])
                                            .range(CUSTOM_PAGE_RANGE_MM)
                                            .speed(1.0)
                                            .fixed_decimals(1),
                                    )
                                });
                            }
                            crate::ui::layers::unit(ui, "mm");
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.orientation, None, tr!("TEMPLATE_PAGE_NOT_SET"));
                        ui.radio_value(
                            &mut self.orientation,
                            Some(Orientation::Landscape),
                            tr!("PAGE_LANDSCAPE"),
                        );
                        ui.radio_value(
                            &mut self.orientation,
                            Some(Orientation::Portrait),
                            tr!("PAGE_PORTRAIT"),
                        );
                    });
                });
                self.fit_to_trim_line_button(ui);
            });
        });
        ui.end_row();
    }
}

impl PropertiesForm {
    /// The form's rows. `compare` is whether the template is being compared with its
    /// source, `None` when the source isn't installed; `compare_hint` the Compare
    /// button's tooltip. The vendor and model fields suggest those of `controllers`
    /// while typed, once it is loaded. Returns the settings when they were changed, and
    /// whether Compare was clicked.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        compare: Option<bool>,
        compare_hint: &str,
        controllers: Option<&Database>,
    ) -> (Option<TemplateConfig>, bool) {
        let mut compare_clicked = false;
        let before = self.config();
        use crate::ui::callout::field_error;
        // What is wrong with the name, description and version, shown under each.
        let name_error = non_empty(&self.name)
            .is_none()
            .then(|| tr!("TEMPLATE_NAME_REQUIRED").to_owned());
        let description_error = non_empty(&self.description)
            .is_none()
            .then(|| tr!("TEMPLATE_DESCRIPTION_REQUIRED").to_owned());
        let version_error = match non_empty(&self.version) {
            None => Some(tr!("TEMPLATE_VERSION_REQUIRED").to_owned()),
            Some(v) if !crate::template::is_valid_version(&v) => {
                Some(tr!("TEMPLATE_VERSION_INVALID", version = v))
            }
            Some(_) => None,
        };
        egui::Grid::new("template_properties_grid")
            .num_columns(2)
            .spacing([COLUMN_GAP, PANEL_ROW_GAP])
            .show(ui, |ui| {
                // A field's width, taken in its own cell (the label's is narrower).
                let width = |ui: &Ui| FIELD_WIDTH.min(ui.available_width());
                // A model's names: those of the vendor typed, if the database knows it.
                let vendor = self.vendor.clone();
                let models = |text: &str| {
                    controllers.map_or_else(Vec::new, |db| owned(db.models(&vendor, text)))
                };
                ui.label(tr!("TEMPLATE_NAME"));
                let name = field_error(ui, name_error.as_deref(), |ui| {
                    text_field(ui, &mut self.name, "")
                });
                if std::mem::take(&mut self.focus_name) {
                    name.request_focus();
                }
                ui.end_row();
                ui.label(tr!("TEMPLATE_VENDOR"));
                let hint = tr!("TEMPLATE_VENDOR_HINT");
                let w = width(ui);
                suggest_field(
                    ui,
                    "template_vendor",
                    &mut self.vendor,
                    hint,
                    w,
                    |text| controllers.map_or_else(Vec::new, |db| owned(db.vendors(text))),
                    || Ok(controllers.map_or_else(Vec::new, |db| owned(db.all_vendors()))),
                );
                ui.end_row();
                ui.label(tr!("TEMPLATE_MODEL"));
                let hint = tr!("TEMPLATE_MODEL_HINT");
                let w = width(ui);
                let all_models =
                    || Ok(controllers.map_or_else(Vec::new, |db| owned(db.all_models(&vendor))));
                suggest_field(
                    ui,
                    "template_model",
                    &mut self.model,
                    hint,
                    w,
                    models,
                    all_models,
                );
                ui.end_row();
                // At the top of its box of a few lines, level with its first line.
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    // The field's inner margin (egui's 2 points) above its text.
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(tr!("TEMPLATE_DESCRIPTION")).extend());
                });
                let description = field_error(ui, description_error.as_deref(), |ui| {
                    description_field(ui, &mut self.description)
                        .on_hover_text(tr!("TEMPLATE_DESCRIPTION_TOOLTIP"))
                });
                // The template tour's step naming the template points at both fields.
                let fields = name.rect.union(description.rect);
                crate::ui::tour::mark_scrolled(ui, crate::ui::tour::Anchor::TemplateName, fields);
                ui.end_row();
                ui.label(tr!("TEMPLATE_VERSION"));
                let version = field_error(ui, version_error.as_deref(), |ui| {
                    text_field(ui, &mut self.version, tr!("TEMPLATE_VERSION_HINT"))
                });
                // Verified at the version it had: another version isn't, until checked.
                if version.changed() {
                    self.verified = false;
                }
                ui.end_row();
                ui.label(tr!("TEMPLATE_VERIFIED"));
                ui.checkbox(&mut self.verified, tr!("TEMPLATE_VERIFIED_CHECKBOX"))
                    .on_hover_text(tr!("TEMPLATE_VERIFIED_FORM_HINT"));
                ui.end_row();
                // A copy: the template it was made from, kept as it is.
                if let Some(source) = &self.config.source {
                    ui.label(tr!("TEMPLATE_SOURCE"));
                    ui.horizontal(|ui| {
                        // Room left for the Compare button next to the label.
                        let button = ui.painter().layout_no_wrap(
                            tr!("COMPARE_TEMPLATE_SOURCE_BUTTON").to_owned(),
                            egui::TextStyle::Button.resolve(ui.style()),
                            egui::Color32::PLACEHOLDER,
                        );
                        let spacing = ui.spacing();
                        let reserved = button.size().x
                            + 2.0 * spacing.button_padding.x
                            + spacing.item_spacing.x;
                        marquee_label(ui, &source.describe(), ui.available_width() - reserved)
                            .on_hover_text(tr!("TEMPLATE_SOURCE_HINT"));
                        compare_clicked = ui
                            .add_enabled(
                                compare.is_some(),
                                egui::Button::new(tr!("COMPARE_TEMPLATE_SOURCE_BUTTON"))
                                    .selected(compare == Some(true)),
                            )
                            .on_hover_text(compare_hint)
                            .on_disabled_hover_text(tr!("COMPARE_TEMPLATE_SOURCE_NONE_HINT"))
                            .clicked();
                    });
                    ui.end_row();
                }
                self.page_rows(ui);
            });
        let after = self.config();
        ((after != before).then_some(after), compare_clicked)
    }
}

/// The **Fit to trim line** icon in `rect`, in color `c`: a small square in the corner of a
/// large one, open at its top right where an arrow points out of it.
pub fn draw_fit_page(p: &egui::Painter, rect: Rect, c: egui::Color32) {
    let g = crate::ui::icon::Grid::icon(p, rect, c);
    g.line(&[(14.0, 2.0), (2.0, 2.0), (2.0, 9.0)]);
    g.line(&[(10.0, 22.0), (22.0, 22.0), (22.0, 10.0)]);
    g.rect((2.0, 12.0), (10.0, 20.0), 0.0, g.stroke());
    g.line(&[(12.5, 11.5), (20.0, 4.0)]);
    g.line(&[(14.5, 4.0), (20.0, 4.0), (20.0, 9.5)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_the_project_s_template_is_for_the_project_unless_told_otherwise() {
        let ctx = egui::Context::default();
        let mut dialog = Dialog::Edit {
            name: "Cosmox - T16".into(),
            copy: "Copy of T16".into(),
            original: Some("T16 1.2".into()),
            version: None,
            choice: EditChoice::Project,
            pushes: Default::default(),
        };
        assert!(find(&ctx, &mut dialog, tr!("TEMPLATE_NAME")).is_none());
        let button = tr!("EDIT_TEMPLATE_BUTTON");
        let outcome = click(&ctx, &mut dialog, button);
        assert!(matches!(outcome, Outcome::EditForProject));
        // One of the user's own can be changed itself.
        let original = tr!("EDIT_TEMPLATE_ORIGINAL", name = "T16 1.2");
        click(&ctx, &mut dialog, &original);
        let outcome = click(&ctx, &mut dialog, button);
        assert!(matches!(outcome, Outcome::EditOriginal));
        // Not one of a repository.
        let Dialog::Edit { original: of, .. } = &mut dialog else {
            unreachable!()
        };
        *of = None;
        assert!(find(&ctx, &mut dialog, &original).is_none());
    }

    /// The dialog's texts and where they are drawn, once `events` are handled, and what
    /// was decided.
    fn frame(
        ctx: &egui::Context,
        dialog: &mut Dialog,
        events: Vec<egui::Event>,
    ) -> (Outcome, Vec<(String, Rect)>) {
        let mut outcome = Outcome::Open;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| outcome = dialog.show(ui.ctx()));
        out.textures_delta.clear();
        let texts = (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect();
        (outcome, texts)
    }

    /// Where `text` is drawn in `dialog`, once laid out.
    fn find(ctx: &egui::Context, dialog: &mut Dialog, text: &str) -> Option<Rect> {
        frame(ctx, dialog, Vec::new());
        let (_, texts) = frame(ctx, dialog, Vec::new());
        texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// Clicks `text` in `dialog`.
    fn click(ctx: &egui::Context, dialog: &mut Dialog, text: &str) -> Outcome {
        let pos = find(ctx, dialog, text).expect(text).center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, dialog, vec![egui::Event::PointerMoved(pos)]);
        frame(ctx, dialog, vec![press(true)]);
        frame(ctx, dialog, vec![press(false)]).0
    }

    #[test]
    fn a_repository_s_template_is_copied_as_its_next_version_or_another_template() {
        let ctx = egui::Context::default();
        let mut dialog = Dialog::Edit {
            name: "Cosmox - T16".into(),
            copy: "Copy of T16".into(),
            original: None,
            version: Some(NextVersion {
                name: "T16 1.3".into(),
                mine: None,
            }),
            choice: EditChoice::Version,
            pushes: Default::default(),
        };
        let button = tr!("EDIT_TEMPLATE_COPY_BUTTON");
        // What a choice means is under it, set in.
        let other = find(&ctx, &mut dialog, tr!("EDIT_TEMPLATE_COPY_OTHER")).unwrap();
        let info = find(&ctx, &mut dialog, tr!("EDIT_TEMPLATE_COPY_OTHER_INFO")).unwrap();
        assert!(info.top() >= other.bottom(), "{other:?} {info:?}");
        // Pushing is told about only once a local repository takes pushes.
        let pushed = format!(
            "{} {}",
            tr!("EDIT_TEMPLATE_COPY_OTHER_INFO"),
            tr!("EDIT_TEMPLATE_COPY_OTHER_PUSH")
        );
        assert!(find(&ctx, &mut dialog, &pushed).is_none());
        let Dialog::Edit { pushes, .. } = &dialog else {
            unreachable!()
        };
        pushes.store(true, Ordering::Relaxed);
        assert!(find(&ctx, &mut dialog, &pushed).is_some());
        // The next version keeps its name: none is asked.
        assert!(find(&ctx, &mut dialog, tr!("TEMPLATE_NAME")).is_none());
        let outcome = click(&ctx, &mut dialog, button);
        assert!(matches!(outcome, Outcome::EditCopy(CopyAs::NextVersion)));
        // Another template needs one.
        click(&ctx, &mut dialog, tr!("EDIT_TEMPLATE_COPY_OTHER"));
        assert!(find(&ctx, &mut dialog, tr!("TEMPLATE_NAME")).is_some());
        let outcome = click(&ctx, &mut dialog, button);
        assert!(
            matches!(&outcome, Outcome::EditCopy(CopyAs::Other(name)) if name == "Copy of T16")
        );
    }

    #[test]
    fn deleting_the_project_s_template_says_it_keeps_its_copy() {
        let ctx = egui::Context::default();
        let mut dialog = Dialog::Delete {
            name: "Cosmox - T16".into(),
            in_use: true,
        };
        assert!(find(&ctx, &mut dialog, tr!("DELETE_TEMPLATE_IN_USE")).is_some());
        let outcome = click(&ctx, &mut dialog, tr!("CANCEL"));
        assert!(matches!(outcome, Outcome::Canceled));
        let outcome = click(&ctx, &mut dialog, tr!("DELETE_TEMPLATE_BUTTON"));
        assert!(matches!(outcome, Outcome::Delete));
    }

    fn config(json: &str) -> TemplateConfig {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn form_keeps_what_it_does_not_show() {
        let json = r#"{ "name": "T16", "model": "T16", "units": "inch", "dxf": "a.dxf",
            "page": { "size": "A4", "orientation": "landscape" } }"#;
        let form = PropertiesForm::new(&config(json));
        assert_eq!(form.config(), serde_json::from_str(json).unwrap());
    }

    #[test]
    fn form_writes_custom_page() {
        let mut form = PropertiesForm::new(&config(r#"{ "name": "X" }"#));
        form.page = Some(PageSize::Custom);
        form.custom_mm = [300.0, 200.0];
        form.vendor = "  ".into();
        form.model = " Fighting Stick Alpha ".into();
        form.version = " 1.1 ".into();
        form.description = " 16-button arcade controller ".into();
        let config = form.config();
        assert_eq!(config.vendor, None);
        assert_eq!(config.model.as_deref(), Some("Fighting Stick Alpha"));
        assert_eq!(
            config.description.as_deref(),
            Some("16-button arcade controller")
        );
        assert_eq!(config.version.as_deref(), Some("1.1"));
        assert_eq!(
            config.page.unwrap().size,
            Some(PageSizeConfig::Mm([300.0, 200.0]))
        );
    }

    #[test]
    fn changing_the_version_unticks_verified() {
        let ctx = egui::Context::default();
        let mut form = PropertiesForm::new(&config(
            r#"{ "name": "X", "description": "D", "version": "1.0", "verified": true }"#,
        ));
        assert!(form.config().verified);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        // A frame with `events`: the settings changed, and where "1.0" is drawn.
        let run = |form: &mut PropertiesForm, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut changed = None;
            let mut out = ctx.run_ui(input, |ui| changed = form.show(ui, None, "", None).0);
            out.textures_delta.clear();
            let at = (out.shapes.iter()).find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "1.0" => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()).center())
                }
                _ => None,
            });
            (changed, at)
        };
        let (_, at) = run(&mut form, Vec::new());
        let at = at.expect("the version field");
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(&mut form, vec![egui::Event::PointerMoved(at), button(true)]);
        run(&mut form, vec![button(false)]);
        let (changed, _) = run(&mut form, vec![egui::Event::Text("1".into())]);
        let changed = changed.expect("the version typed");
        assert_ne!(changed.version.as_deref(), Some("1.0"));
        assert!(!changed.verified);
    }

    #[test]
    fn fit_to_trim_line_picks_the_page() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        // A frame with `events`: the settings changed.
        let run = |form: &mut PropertiesForm, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut changed = None;
            let mut out = ctx.run_ui(input, |ui| changed = form.show(ui, None, "", None).0);
            out.textures_delta.clear();
            (changed, form.fit_button.center())
        };
        let click = |form: &mut PropertiesForm| {
            let (_, at) = run(form, Vec::new());
            assert!(form.fit_button.is_positive(), "the Fit to trim line button");
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            run(form, vec![egui::Event::PointerMoved(at), button(true)]);
            run(form, vec![button(false)]).0
        };
        let json = r#"{ "name": "X", "page": { "size": "A2", "orientation": "portrait" } }"#;
        // Without a trim line, grayed out.
        let mut form = PropertiesForm::new(&config(json));
        assert_eq!(click(&mut form), None);
        // The page Fit picks (A4, or Legal in a region using Letter: see the document's
        // tests), set.
        form.trim_size = Some([280.0, 200.0]);
        let both = crate::document::PagePresets::Both;
        both.set(&ctx);
        let page = click(&mut form).expect("a new page").page.unwrap();
        let (fit, _) = PageSize::smallest_fitting([280.0, 200.0], both).unwrap();
        assert!(matches!(fit, PageSize::A4 | PageSize::Legal));
        assert_eq!(page.size, Some(PageSizeConfig::Named(format!("{fit:?}"))));
        assert_eq!(page.orientation.as_deref(), Some("landscape"));
        // Larger than every page: grayed out.
        let mut form = PropertiesForm::new(&config(json));
        form.trim_size = Some([700.0, 100.0]);
        assert_eq!(click(&mut form), None);
    }

    #[test]
    fn the_page_rows_show_custom_sizes_and_a_page_not_understood() {
        let ctx = egui::Context::default();
        let texts = |form: &mut PropertiesForm| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let _ = form.show(ui, None, "", None);
            });
            out.textures_delta.clear();
            (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let custom = r#"{ "name": "X", "page": { "size": [150, 90] } }"#;
        let mut form = PropertiesForm::new(&config(custom));
        assert_eq!(form.page, Some(PageSize::Custom));
        let shown = texts(&mut form);
        assert!(shown.iter().any(|t| t == "mm"), "{shown:?}");
        assert!(
            form.fit_button.is_positive(),
            "the button next to the fields"
        );
        let odd = r#"{ "name": "X", "page": { "size": "B7" } }"#;
        let mut form = PropertiesForm::new(&config(odd));
        assert!(form.page_error.is_some());
        let shown = texts(&mut form);
        assert!(shown.iter().any(|t| t.contains("B7")), "{shown:?}");
        assert!(!form.fit_button.is_positive(), "no button with the message");
    }

    #[test]
    fn a_description_stays_one_line() {
        assert_eq!(
            one_line("16-button\narcade\r\ncontroller"),
            "16-button arcade  controller"
        );
        let mut form = PropertiesForm::new(&config(r#"{ "name": "X" }"#));
        form.description = one_line("Arcade\ncontroller ");
        assert_eq!(
            form.config().description.as_deref(),
            Some("Arcade controller")
        );
    }

    #[test]
    fn enter_in_the_description_field_types_a_space_and_stays_in_it() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut focused = false;
        let mut frame = |events: Vec<egui::Event>, text: &mut String| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let r = description_field(ui, text);
                if !focused {
                    r.request_focus();
                    focused = true;
                }
            });
            out.textures_delta.clear();
        };
        frame(vec![], &mut text);
        frame(vec![egui::Event::Text("Arcade stick".into())], &mut text);
        assert!(ctx.egui_wants_keyboard_input());
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        };
        frame(vec![enter], &mut text);
        frame(vec![egui::Event::Text("controller".into())], &mut text);
        // A description is one line: the line break is a space.
        assert_eq!(text, "Arcade stick controller");
        assert!(ctx.egui_wants_keyboard_input(), "still typing in it");
    }

    #[test]
    fn form_keeps_a_page_it_does_not_understand() {
        let json = r#"{ "page": { "size": "B5" } }"#;
        let form = PropertiesForm::new(&config(json));
        assert!(form.page_error.is_some());
        assert_eq!(form.config().page, config(json).page);
    }
}

#[cfg(test)]
mod previews {
    use super::*;

    /// Draws the template dialogs and the settings form, to look at them:
    /// `TEMPLATE_DIALOGS_PREVIEW=out cargo test template_dialogs_preview -- --ignored`
    /// writes out-properties.png, out-delete.png and out-edit-copy.png.
    #[test]
    #[ignore]
    fn template_dialogs_preview() {
        let Ok(base) = std::env::var("TEMPLATE_DIALOGS_PREVIEW") else {
            return;
        };
        let config: TemplateConfig = serde_json::from_str(
            r#"{ "vendor": "Cosmox", "name": "T16 copy", "version": "1.0b",
                 "source": { "name": "T16", "vendor": "Cosmox", "version": "1.1" },
                 "page": { "size": "A4", "orientation": "landscape" } }"#,
        )
        .unwrap();
        let dialogs = [(
            "delete",
            Dialog::Delete {
                name: "Cosmox - T16".into(),
                in_use: true,
            },
        )];
        let dialogs = dialogs.into_iter().chain([(
            "edit-copy",
            Dialog::Edit {
                name: "Cosmox - T16".into(),
                copy: "Copy of T16".into(),
                original: Some("T16 1.2".into()),
                version: None,
                choice: EditChoice::Other,
                pushes: Default::default(),
            },
        )]);
        let of_a_repository = |mine: Option<(String, String)>| Dialog::Edit {
            name: "Cosmox - T16".into(),
            copy: "Copy of T16".into(),
            original: None,
            version: Some(NextVersion {
                name: "T16 1.3".into(),
                mine,
            }),
            choice: EditChoice::Version,
            pushes: Default::default(),
        };
        let dialogs = dialogs.chain([
            ("edit-version", of_a_repository(None)),
            (
                "edit-mine",
                of_a_repository(Some(("Cosmox - T16".into(), "T16 1.3".into()))),
            ),
        ]);
        for (name, dialog) in dialogs {
            let dialog = std::cell::RefCell::new(dialog);
            crate::ui::preview::render(
                &format!("{base}-{name}.png"),
                egui::vec2(560.0, 480.0),
                |ui| {
                    dialog.borrow_mut().show(ui.ctx());
                },
            );
        }
        // The panel's form, as wide as the panel is at least.
        let form = std::cell::RefCell::new(PropertiesForm::new(&config));
        crate::ui::preview::render(
            &format!("{base}-properties.png"),
            egui::vec2(320.0, 330.0),
            |ui| {
                ui.set_width(300.0);
                form.borrow_mut().show(ui, Some(false), "", None);
            },
        );
    }
}
