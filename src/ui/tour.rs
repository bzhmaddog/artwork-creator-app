//! The guided tours: a card that goes through a first piece of work one step at a time,
//! each step outlining what to use where it is, with Back, Next (Skip for a step that
//! asks something, which goes on by itself once done) and End tour. The artwork editor's
//! tour is taken by itself the first time the app is used (see [Seen]); its last card
//! offers the template tour, which otherwise starts by itself the first time a new
//! template is made. Help > Guided tour takes the tour of the editor shown again.
//!
//! The rest of the window is shaded and can't be clicked meanwhile; what a step is about
//! stays clear and usable, so it can be done at once, and so do the menus, dialogs and
//! toasts, above the shade. The app opens and unfolds a panel a step is about (see
//! [Running::panel]) and the menu of a menu entry. The parts of the window say where they
//! were drawn each frame ([mark]); a step whose part isn't in the window (a panel in a
//! window of its own) shows its card in the middle of the window, over the shade.

use std::collections::HashMap;

use egui::{
    Color32, Context, Id, Label, LayerId, Order, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2,
    vec2,
};
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, tr_noop, translate};
use crate::ui::panels::PanelId;
use crate::ui::shortcuts::Command;
use crate::ui::tokens::{DIALOG_MARGIN, TEXT_GAP};

/// Where the tours already taken are kept with the app's preferences.
pub const STORAGE_KEY: &str = "tours_seen";

/// The width of the card's text.
const WIDTH: f32 = 320.0;
/// Room between the card and what it is about, and between it and the window's edges.
const GAP: f32 = 14.0;
/// Room between what a step is about and its outline.
const PADDING: f32 = 6.0;
/// How far the card's arrow reaches out of it, towards what it is about.
const ARROW: f32 = 11.0;
/// Half the width of the arrow's base.
const ARROW_HALF: f32 = 9.0;
/// The shade over the rest of the window: darker than egui's modal dialogs' (100), so
/// what the step is about stands out.
const SHADE: Color32 = Color32::from_black_alpha(170);

/// A part of the window a step is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anchor {
    MenuBar,
    Canvas,
    /// The toolbar of the Layers (Elements) panel.
    LayerTools,
    /// A docked or floating panel.
    Panel(PanelId),
    /// The Variables panel's Add a variable button.
    AddVariable,
    /// The value field of the last project variable (the one just added).
    VariableValue,
    /// The Layers panel's Shape button.
    AddShape,
    /// The Effects section of Properties, scrolled into view for the step.
    Effects,
    /// The Size row of Properties (its label and fields), scrolled into view for the
    /// step; the Properties panel while it isn't drawn.
    SizeField,
    /// A command's entry in a menu, which the tour opens for it (File, or Tools >
    /// Templates for New template); the menu bar while the menu isn't drawn.
    MenuEntry(Command),
    /// The Name and Description fields of Template properties, scrolled into view.
    TemplateName,
    /// **Choose...** in the Reference section of Template properties, scrolled into view.
    ChooseReference,
    /// The bar at the bottom of the canvas asking about the reference just chosen: fix its
    /// perspective, or straighten it.
    ReferenceQuestion,
    /// The reference on the canvas, while a question is asked about it: its card goes beside it.
    ReferencePicture,
    /// The Reference section of Template properties, scrolled into view.
    ReferenceSection,
    /// **Detect shapes** in the Elements toolbar.
    DetectShapes,
    /// The bar at the bottom of the canvas where Detect shapes asks which fits to use.
    DetectChoices,
    /// **Fit to trim line**, right of the page rows of Template properties.
    FitPage,
    /// The Available tab of the template manager, in its window.
    AvailableTemplates,
    /// The Available tab of the plugin manager, in its window.
    AvailablePlugins,
    /// The My templates tab of the template manager, in its window.
    MyTemplates,
    /// The start screen's Create new project button.
    CreateProject,
    /// The Installed tab of the plugin manager, in its window.
    InstalledPlugins,
}

/// Which tour it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tour {
    /// The artwork editor's: a first artwork made step by step.
    Artwork,
    /// A first template made from a sample reference.
    Template,
}

/// Which editor a step is shown in: the tour ends when the editor shown isn't the step's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    Artwork,
    Template,
}

/// The tours taken already, kept between sessions: each is taken by itself only once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub artwork: bool,
    pub template: bool,
}

impl Seen {
    /// Both taken: none starts by itself.
    pub const ALL: Seen = Seen {
        artwork: true,
        template: true,
    };

    /// Those counted as taken as a session starts: the ones `kept` from the sessions before;
    /// none when they start in `each_session` (the `tour-at-each-start` feature).
    pub fn at_start(kept: Option<Self>, each_session: bool) -> Self {
        kept.filter(|_| !each_session).unwrap_or_default()
    }

    pub fn has(self, tour: Tour) -> bool {
        match tour {
            Tour::Artwork => self.artwork,
            Tour::Template => self.template,
        }
    }

    pub fn set(&mut self, tour: Tour) {
        match tour {
            Tour::Artwork => self.artwork = true,
            Tour::Template => self.template = true,
        }
    }
}

/// The template the artwork editor's tour has the user pick: provided with the app.
pub const TEMPLATE_ID: &str = "vewlix-8-buttons";

/// Whether `entry` is the tour's template, provided with the app for it: listed only
/// while the artwork editor's tour is taken, and then alone.
pub fn is_tour_template(entry: &crate::template::TemplateEntry) -> bool {
    entry.id == TEMPLATE_ID && entry.origin == crate::template::Origin::Provided
}

/// The name and the description the template tour asks for, in the language in use.
pub fn asked_name() -> (&'static str, &'static str) {
    (
        tr!("TOUR_TEMPLATE_NAME_VALUE"),
        tr!("TOUR_TEMPLATE_DESCRIPTION_VALUE"),
    )
}

/// A field "Name it" asks to fill in, filled in by a click on its text on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Name,
    Description,
}

/// The `text` of "Name it", the name and the description it asks for as links: the one
/// clicked is to be filled in.
fn asked_text(ui: &mut egui::Ui, text: &str) -> Option<Asked> {
    let (name, description) = asked_name();
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        // One text, its parts following each other.
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.spacing_mut().interact_size.y = 0.0;
        let mut rest = text;
        while let Some((at, key, value, asked)) = [
            ("{name}", name, Asked::Name),
            ("{description}", description, Asked::Description),
        ]
        .into_iter()
        .filter_map(|(key, value, asked)| Some((rest.find(key)?, key, value, asked)))
        .min_by_key(|(at, ..)| *at)
        {
            ui.label(&rest[..at]);
            let link = ui.link(value).on_hover_text(tr!("TOUR_FILL_IN_HINT"));
            if link.clicked() {
                clicked = Some(asked);
            }
            rest = &rest[at + key.len()..];
        }
        ui.label(rest);
    });
    clicked
}

/// A card's `text`, laid out in the body style but for each "fx" word, drawn as the
/// fields' fx button looks under the pointer, so it is recognized there.
fn card_job(style: &egui::Style, text: &str) -> egui::text::LayoutJob {
    let body = egui::TextFormat {
        font_id: egui::TextStyle::Body.resolve(style),
        color: style.visuals.text_color(),
        ..Default::default()
    };
    let fx = crate::ui::variables::hovered_fx_format(style);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut job = egui::text::LayoutJob::default();
    let mut start = 0;
    for (i, _) in text.match_indices("fx") {
        let before = text[..i].chars().next_back();
        let after = text[i + 2..].chars().next();
        if before.is_some_and(word) || after.is_some_and(word) {
            continue;
        }
        job.append(&text[start..i], 0.0, body.clone());
        // Spaces inside the fill, as the button is wider than its text.
        job.append(" fx ", 0.0, fx.clone());
        start = i + 2;
    }
    job.append(&text[start..], 0.0, body);
    job
}

/// The folder the app ships the template tour's sample in (see [sample_reference]).
pub const SAMPLE_DIR: &str = "tour";
/// The template tour's sample reference: a fight stick panel ([SAMPLE_PANEL_MM]), turned and
/// seen at an angle, for the tour to fix its perspective.
pub const SAMPLE_FILE: &str = "detect_panel_generic.png";
/// The real width and height of the panel on it, in mm: filled in when its perspective is
/// fixed.
pub const SAMPLE_PANEL_MM: [f32; 2] = [326.0, 224.0];

/// The template tour's sample reference, shipped with the app (in [SAMPLE_DIR], found as
/// the provided templates are); `None` when it is missing.
pub fn sample_reference() -> Option<std::path::PathBuf> {
    crate::shipped_dir(SAMPLE_DIR)
        .map(|d| d.join(SAMPLE_FILE))
        .filter(|p| p.is_file())
}

/// Whether `path` is the template tour's sample reference, however it is written: a system file
/// dialog may give another path than [sample_reference] for the same file.
pub fn is_sample(path: &std::path::Path) -> bool {
    let real = |p: &std::path::Path| p.canonicalize().ok();
    sample_reference().is_some_and(|sample| real(&sample).is_some_and(|s| real(path) == Some(s)))
}

/// What a step asks the user to do; the app tells when it's done (see
/// [Running::goal]), and the tour goes on by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// The project uses the tour's template ([TEMPLATE_ID]).
    Template,
    /// A project variable was added.
    Variable,
    /// A project variable's value was changed.
    VariableValue,
    /// A layer was added.
    Layer,
    /// A field, color or text uses a project variable.
    Linked,
    /// A layer's position was linked to one of the template's holes, after snapping
    /// to it.
    Snapped,
    /// An effect was added to a layer.
    Effect,
    /// The project is saved, with no changes left.
    Saved,
    /// A PDF was exported.
    ExportedPdf,
    /// The template editor is open on a new template, not saved yet.
    NewTemplate,
    /// The template has the name and the description the step asks for
    /// ([asked_name]), case and surrounding spaces aside.
    Named,
    /// The template has a reference, and how its panel lies was measured: what is asked
    /// about it is.
    Reference,
    /// The reference's perspective isn't asked about, nor being fixed.
    PerspectiveAnswered,
    /// Whether to straighten the reference isn't asked.
    TiltAnswered,
    /// Detect shapes is over: its shapes added, or its choices asked.
    Detected,
    /// No detection running or waiting for choices, and a trim line.
    ShapesAdded,
    /// The page is the smallest one the trim line fits on, in the orientation it fits in.
    PageFits,
    /// The template is saved, with no changes left.
    TemplateSaved,
    /// The template manager is open (on its Available tab, during the tour).
    TemplateManagerOpen,
    /// The template manager is closed.
    TemplateManagerClosed,
    /// The plugin manager is open (on its Available tab, during the tour).
    PluginManagerOpen,
    /// The plugin manager is closed.
    PluginManagerClosed,
}

impl Goal {
    /// Whether **Skip** does what the step asks in the user's place (see the app's
    /// `tour_do`), so that the steps after it have what they are about; the others are
    /// only passed by: they open a window, or ask where to write a file.
    pub fn skip_does_it(self) -> bool {
        matches!(
            self,
            Self::Template
                | Self::Variable
                | Self::VariableValue
                | Self::Layer
                | Self::Linked
                | Self::Snapped
                | Self::Effect
                | Self::Named
        )
    }
}

/// What a step's card has besides Next, Back and End tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    None,
    /// A question in place of Finish: take the template tour, or not now.
    OfferTemplateTour,
    /// Shown only when asked for (the questions about a reference, the choices of Detect
    /// shapes, a manager's window the step before opened): its goal is already met otherwise, and Back passes it by.
    WhenAsked,
    /// Shown only when the tour starts at it (the template tour's intro, when it starts in
    /// the template editor): passed by otherwise, and not counted.
    OnlyAtStart,
}

/// A step: what it is about (`None`: the window as a whole), what it asks the user to
/// do, if anything, and what its card says; and what it is about and says instead while
/// another part is shown (the other tabs of its window).
#[derive(Clone, Copy)]
struct Step {
    editor: Editor,
    anchor: Option<Anchor>,
    goal: Option<Goal>,
    title: &'static str,
    text: &'static str,
    extra: Extra,
    asides: &'static [Aside],
}

/// What a step is about and says while `anchor` is drawn, in place of its own.
#[derive(Clone, Copy)]
struct Aside {
    anchor: Anchor,
    title: &'static str,
    text: &'static str,
}

/// A step of the artwork editor that only shows and tells.
const fn step(anchor: Option<Anchor>, title: &'static str, text: &'static str) -> Step {
    Step {
        editor: Editor::Artwork,
        anchor,
        goal: None,
        title,
        text,
        extra: Extra::None,
        asides: &[],
    }
}

/// A step of the artwork editor that asks the user to do `goal` with what `anchor` is.
const fn task(anchor: Anchor, goal: Goal, title: &'static str, text: &'static str) -> Step {
    Step {
        editor: Editor::Artwork,
        anchor: Some(anchor),
        goal: Some(goal),
        title,
        text,
        extra: Extra::None,
        asides: &[],
    }
}

impl Step {
    /// The same step, in the template editor.
    const fn in_template(mut self) -> Self {
        self.editor = Editor::Template;
        self
    }

    /// The same step, with `extra` on its card.
    const fn with(mut self, extra: Extra) -> Self {
        self.extra = extra;
        self
    }

    /// The same step, as each of `asides` says while its part is drawn.
    const fn or_on(mut self, asides: &'static [Aside]) -> Self {
        self.asides = asides;
        self
    }

    /// The step as shown this frame: as an aside says while its part is drawn.
    fn shown(&self, ctx: &Context) -> Self {
        match self.asides.iter().find(|a| drawn(ctx, a.anchor).is_some()) {
            Some(a) => Self {
                anchor: Some(a.anchor),
                title: a.title,
                text: a.text,
                ..*self
            },
            _ => *self,
        }
    }
}

/// The artwork editor's tour: a first artwork made step by step, on the template
/// provided for it ([TEMPLATE_ID]); its last card offers the template tour.
const ARTWORK: &[Step] = &[
    step(
        None,
        tr_noop!("TOUR_WELCOME_TITLE"),
        tr_noop!("TOUR_WELCOME"),
    ),
    // New project, then its template chosen in the window it opens: one step, so that
    // closing that window goes back to New project.
    task(
        Anchor::MenuEntry(Command::NewProject),
        Goal::Template,
        tr_noop!("TOUR_NEW_PROJECT_TITLE"),
        tr_noop!("TOUR_NEW_PROJECT"),
    )
    .or_on(&[
        Aside {
            anchor: Anchor::AvailableTemplates,
            title: tr_noop!("TOUR_PICK_TEMPLATE_TITLE"),
            text: tr_noop!("TOUR_PICK_TEMPLATE"),
        },
        Aside {
            anchor: Anchor::MyTemplates,
            title: tr_noop!("TOUR_PICK_TEMPLATE_TITLE"),
            text: tr_noop!("TOUR_PICK_TEMPLATE"),
        },
        // Before the first project: its button, under the window it opens.
        Aside {
            anchor: Anchor::CreateProject,
            title: tr_noop!("TOUR_NEW_PROJECT_TITLE"),
            text: tr_noop!("TOUR_CREATE_PROJECT"),
        },
    ]),
    task(
        Anchor::AddVariable,
        Goal::Variable,
        tr_noop!("TOUR_NEW_VARIABLE_TITLE"),
        tr_noop!("TOUR_NEW_VARIABLE"),
    ),
    task(
        Anchor::VariableValue,
        Goal::VariableValue,
        tr_noop!("TOUR_VARIABLE_VALUE_TITLE"),
        tr_noop!("TOUR_VARIABLE_VALUE"),
    ),
    task(
        Anchor::AddShape,
        Goal::Layer,
        tr_noop!("TOUR_ADD_SHAPE_TITLE"),
        tr_noop!("TOUR_ADD_SHAPE"),
    ),
    task(
        Anchor::SizeField,
        Goal::Linked,
        tr_noop!("TOUR_LINK_VARIABLE_TITLE"),
        tr_noop!("TOUR_LINK_VARIABLE"),
    ),
    task(
        Anchor::Canvas,
        Goal::Snapped,
        tr_noop!("TOUR_PLACE_SHAPE_TITLE"),
        tr_noop!("TOUR_PLACE_SHAPE"),
    ),
    task(
        Anchor::Effects,
        Goal::Effect,
        tr_noop!("TOUR_ADD_EFFECT_TITLE"),
        tr_noop!("TOUR_ADD_EFFECT"),
    ),
    task(
        Anchor::MenuEntry(Command::Save),
        Goal::Saved,
        tr_noop!("TOUR_SAVE_PROJECT_TITLE"),
        tr_noop!("TOUR_SAVE_PROJECT"),
    ),
    task(
        Anchor::MenuEntry(Command::Export),
        Goal::ExportedPdf,
        tr_noop!("TOUR_EXPORT_PDF_TITLE"),
        tr_noop!("TOUR_EXPORT_PDF"),
    ),
    task(
        Anchor::MenuEntry(Command::ManageTemplates),
        Goal::TemplateManagerOpen,
        tr_noop!("TOUR_MANAGE_TEMPLATES_TITLE"),
        tr_noop!("TOUR_MANAGE_TEMPLATES"),
    ),
    // Shown while the window the step before opened is: Back passes it by.
    task(
        Anchor::AvailableTemplates,
        Goal::TemplateManagerClosed,
        tr_noop!("TOUR_AVAILABLE_TEMPLATES_TITLE"),
        tr_noop!("TOUR_AVAILABLE_TEMPLATES"),
    )
    .with(Extra::WhenAsked)
    .or_on(&[Aside {
        anchor: Anchor::MyTemplates,
        title: tr_noop!("TOUR_MY_TEMPLATES_TITLE"),
        text: tr_noop!("TOUR_MY_TEMPLATES"),
    }]),
    task(
        Anchor::MenuEntry(Command::ManagePlugins),
        Goal::PluginManagerOpen,
        tr_noop!("TOUR_MANAGE_PLUGINS_TITLE"),
        tr_noop!("TOUR_MANAGE_PLUGINS"),
    ),
    task(
        Anchor::AvailablePlugins,
        Goal::PluginManagerClosed,
        tr_noop!("TOUR_AVAILABLE_PLUGINS_TITLE"),
        tr_noop!("TOUR_AVAILABLE_PLUGINS"),
    )
    .with(Extra::WhenAsked)
    .or_on(&[Aside {
        anchor: Anchor::InstalledPlugins,
        title: tr_noop!("TOUR_INSTALLED_PLUGINS_TITLE"),
        text: tr_noop!("TOUR_INSTALLED_PLUGINS"),
    }]),
    step(
        None,
        tr_noop!("TOUR_OFFER_TEMPLATE_TITLE"),
        tr_noop!("TOUR_OFFER_TEMPLATE"),
    )
    .with(Extra::OfferTemplateTour),
];

/// The template tour: a first template made from the sample reference. Its first step,
/// in the artwork editor, is taken only from the artwork tour's offer.
const TEMPLATE: &[Step] = &[
    task(
        Anchor::MenuEntry(Command::NewTemplate),
        Goal::NewTemplate,
        tr_noop!("TOUR_NEW_TEMPLATE_TITLE"),
        tr_noop!("TOUR_NEW_TEMPLATE"),
    ),
    step(
        None,
        tr_noop!("TOUR_TEMPLATE_INTRO_TITLE"),
        tr_noop!("TOUR_TEMPLATE_INTRO"),
    )
    .in_template()
    .with(Extra::OnlyAtStart),
    task(
        Anchor::TemplateName,
        Goal::Named,
        tr_noop!("TOUR_TEMPLATE_NAME_TITLE"),
        tr_noop!("TOUR_TEMPLATE_NAME"),
    )
    .in_template(),
    task(
        Anchor::ChooseReference,
        Goal::Reference,
        tr_noop!("TOUR_CHOOSE_REFERENCE_TITLE"),
        tr_noop!("TOUR_CHOOSE_REFERENCE"),
    )
    .in_template(),
    // The perspective first: declining it may ask about the tilt.
    task(
        Anchor::ReferenceQuestion,
        Goal::PerspectiveAnswered,
        tr_noop!("TOUR_FIX_PERSPECTIVE_TITLE"),
        tr_noop!("TOUR_FIX_PERSPECTIVE"),
    )
    .in_template()
    .with(Extra::WhenAsked),
    task(
        Anchor::ReferenceQuestion,
        Goal::TiltAnswered,
        tr_noop!("TOUR_STRAIGHTEN_TITLE"),
        tr_noop!("TOUR_STRAIGHTEN"),
    )
    .in_template()
    .with(Extra::WhenAsked),
    step(
        Some(Anchor::ReferenceSection),
        tr_noop!("TOUR_ADJUST_REFERENCE_TITLE"),
        tr_noop!("TOUR_ADJUST_REFERENCE"),
    )
    .in_template(),
    task(
        Anchor::DetectShapes,
        Goal::Detected,
        tr_noop!("TOUR_DETECT_SHAPES_TITLE"),
        tr_noop!("TOUR_DETECT_SHAPES"),
    )
    .in_template(),
    task(
        Anchor::DetectChoices,
        Goal::ShapesAdded,
        tr_noop!("TOUR_DETECT_CHOICES_TITLE"),
        tr_noop!("TOUR_DETECT_CHOICES"),
    )
    .in_template()
    .with(Extra::WhenAsked),
    step(
        Some(Anchor::Panel(PanelId::Layers)),
        tr_noop!("TOUR_ELEMENTS_TITLE"),
        tr_noop!("TOUR_ELEMENTS"),
    )
    .in_template(),
    step(
        Some(Anchor::Panel(PanelId::Variables)),
        tr_noop!("TOUR_TEMPLATE_VARIABLES_TITLE"),
        tr_noop!("TOUR_TEMPLATE_VARIABLES"),
    )
    .in_template(),
    task(
        Anchor::FitPage,
        Goal::PageFits,
        tr_noop!("TOUR_FIT_PAGE_TITLE"),
        tr_noop!("TOUR_FIT_PAGE"),
    )
    .in_template(),
    step(
        Some(Anchor::Panel(PanelId::TemplateCheck)),
        tr_noop!("TOUR_CHECKLIST_TITLE"),
        tr_noop!("TOUR_CHECKLIST"),
    )
    .in_template(),
    task(
        Anchor::MenuEntry(Command::Save),
        Goal::TemplateSaved,
        tr_noop!("TOUR_SAVE_TEMPLATE_TITLE"),
        tr_noop!("TOUR_SAVE_TEMPLATE"),
    )
    .in_template(),
    step(
        None,
        tr_noop!("TOUR_TEMPLATE_DONE_TITLE"),
        tr_noop!("TOUR_TEMPLATE_DONE"),
    )
    .in_template(),
];

impl Tour {
    fn steps(self) -> &'static [Step] {
        match self {
            Tour::Artwork => ARTWORK,
            Tour::Template => TEMPLATE,
        }
    }
}

/// A tour being taken, at one of its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    tour: Tour,
    step: usize,
    /// The step it started at: Back goes no further, and the steps are counted from it.
    first: usize,
    /// Come back to with Back: the step doesn't go on by itself while its goal is still
    /// met as before (see [Self::held]).
    held: bool,
    /// The furthest step it was at.
    furthest: usize,
}

impl Running {
    /// `tour`, from its first step.
    pub fn new(tour: Tour) -> Self {
        Self::at(tour, 0)
    }

    /// `tour`, from its first step shown in `editor` (the template tour from its intro in
    /// the template editor).
    pub fn in_editor(tour: Tour, editor: Editor) -> Self {
        let first = (tour.steps().iter())
            .position(|s| s.editor == editor)
            .unwrap_or(0);
        Self::at(tour, first)
    }

    fn at(tour: Tour, step: usize) -> Self {
        Self {
            tour,
            step,
            first: step,
            held: false,
            furthest: step,
        }
    }

    /// Whether the step was come back to with Back and its goal hasn't changed since: the
    /// app doesn't go on to the next step by itself meanwhile, so that the step is shown
    /// again. Its button still goes on.
    pub fn held(self) -> bool {
        self.held
    }

    /// The step's goal isn't met any more: it goes on by itself again once it is.
    pub fn release(&mut self) {
        self.held = false;
    }

    /// What Skip does in the user's place at this step, if anything: nothing once the step
    /// was passed (come back to with Back), its task being done already.
    pub fn skip_does(self) -> Option<Goal> {
        let first_time = self.step >= self.furthest;
        self.goal().filter(|g| first_time && g.skip_does_it())
    }

    pub fn tour(self) -> Tour {
        self.tour
    }

    /// Which step it is at, from 0.
    pub fn step(self) -> usize {
        self.step
    }

    /// The editor the step is shown in.
    pub fn editor(self) -> Option<Editor> {
        Some(self.tour.steps().get(self.step)?.editor)
    }

    /// What the step asks the user to do, if anything: once the app sees it done, it
    /// calls [Self::advance].
    pub fn goal(self) -> Option<Goal> {
        self.tour.steps().get(self.step)?.goal
    }

    /// The menu entry the step is about: the app opens its menu for it.
    pub fn menu_entry(self) -> Option<Command> {
        match self.tour.steps().get(self.step)?.anchor? {
            Anchor::MenuEntry(command) => Some(command),
            _ => None,
        }
    }

    /// Whether step `i` is part of this run: one shown only at the start is, only when
    /// the tour started at it.
    fn takes(self, i: usize) -> bool {
        self.tour.steps()[i].extra != Extra::OnlyAtStart || i == self.first
    }

    /// To the next step of this run (see [Self::takes]), the step's goal done or skipped.
    /// Not past the last.
    pub fn advance(&mut self) {
        let len = self.tour.steps().len();
        if let Some(next) = (self.step + 1..len).find(|&i| self.takes(i)) {
            self.step = next;
            self.furthest = self.furthest.max(next);
        }
        self.held = false;
    }

    /// The step Back goes to: the one before, past those shown only when asked or not
    /// part of this run, not before the first, nor in another editor.
    fn back_to(self) -> Option<usize> {
        let steps = self.tour.steps();
        let editor = steps.get(self.step)?.editor;
        let to = (self.first..self.step)
            .rev()
            .find(|&i| steps[i].extra != Extra::WhenAsked && self.takes(i))?;
        (steps[to].editor == editor).then_some(to)
    }

    /// Where the step is in this run, from 1, and how many steps the run has.
    fn position(self) -> (usize, usize) {
        let len = self.tour.steps().len();
        let n = (self.first..=self.step).filter(|&i| self.takes(i)).count();
        let count = (self.first..len).filter(|&i| self.takes(i)).count();
        (n, count)
    }

    /// The panel the step is about, or holding what it is about (the Layers panel for
    /// its toolbar), to open and unfold while the step is shown.
    pub fn panel(self) -> Option<PanelId> {
        match self.tour.steps().get(self.step)?.anchor? {
            Anchor::Panel(id) => Some(id),
            Anchor::LayerTools | Anchor::AddShape | Anchor::DetectShapes => Some(PanelId::Layers),
            Anchor::AddVariable | Anchor::VariableValue => Some(PanelId::Variables),
            Anchor::Effects | Anchor::SizeField => Some(PanelId::Properties),
            Anchor::TemplateName
            | Anchor::ChooseReference
            | Anchor::ReferenceSection
            | Anchor::FitPage => Some(PanelId::TemplateSettings),
            _ => None,
        }
    }
}

/// Where each part of the window was drawn, on which frame, and on which layer when it
/// floats over the others (a floating panel).
#[derive(Clone, Default)]
struct Anchors(HashMap<Anchor, (Rect, u64, Option<LayerId>)>);

fn anchors_id() -> Id {
    Id::unique("tour_anchors")
}

/// Says that `anchor` was drawn at `rect` this frame, for a step about it.
pub fn mark(ctx: &Context, anchor: Anchor, rect: Rect) {
    store(ctx, anchor, rect, None);
}

/// As [mark], for a part drawn on a layer of its own over the others (a floating panel),
/// raised above the shade while a step is about it.
pub fn mark_on(ctx: &Context, anchor: Anchor, rect: Rect, layer: LayerId) {
    store(ctx, anchor, rect, Some(layer));
}

fn store(ctx: &Context, anchor: Anchor, rect: Rect, layer: Option<LayerId>) {
    if !rect.is_positive() {
        return;
    }
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let anchors = d.get_temp_mut_or_default::<Anchors>(anchors_id());
        anchors.0.insert(anchor, (rect, frame, layer));
    });
}

/// As [mark], for a part of a panel that scrolls (a section of Properties): cut to what
/// is in sight, and scrolled into view (to the middle) once, when a step about it begins.
pub fn mark_scrolled(ui: &egui::Ui, anchor: Anchor, rect: Rect) {
    mark_scrolled_to(ui, anchor, rect, egui::Align::Center);
}

/// As [mark_scrolled], for a whole docked panel, whose side scrolls: its title goes to the
/// top.
pub fn mark_panel(ui: &egui::Ui, id: PanelId, rect: Rect) {
    mark_scrolled_to(ui, Anchor::Panel(id), rect, egui::Align::Min);
}

fn mark_scrolled_to(ui: &egui::Ui, anchor: Anchor, rect: Rect, align: egui::Align) {
    let ctx = ui.ctx();
    let id = current_id();
    if let Some(current) = ctx.data(|d| d.get_temp::<Current>(id))
        && current.anchor == Some(anchor)
        && !current.scrolled
    {
        ui.scroll_to_rect(rect, Some(align));
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                Current {
                    scrolled: true,
                    ..current
                },
            )
        });
    }
    mark(ctx, anchor, rect.intersect(ui.clip_rect()));
}

/// The step shown last, for [mark_scrolled]: what it is about, and whether that was
/// scrolled into view yet.
#[derive(Clone, Copy, PartialEq)]
struct Current {
    at: (Tour, usize),
    anchor: Option<Anchor>,
    scrolled: bool,
}

fn current_id() -> Id {
    Id::unique("tour_current_step")
}

/// Keeps which step is shown, for [mark_scrolled]; a new one is yet to be scrolled to.
fn set_current(ctx: &Context, running: Running, anchor: Option<Anchor>) {
    let at = (running.tour, running.step);
    ctx.data_mut(|d| {
        let current = d.get_temp::<Current>(current_id());
        if current.is_none_or(|c| c.at != at) {
            let scrolled = false;
            d.insert_temp(
                current_id(),
                Current {
                    at,
                    anchor,
                    scrolled,
                },
            );
        }
    });
}

/// Where `anchor` was drawn this frame, if it was, and its layer when it floats.
fn drawn(ctx: &Context, anchor: Anchor) -> Option<(Rect, Option<LayerId>)> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| {
        d.get_temp::<Anchors>(anchors_id())
            .and_then(|a| a.0.get(&anchor).copied())
    })
    .filter(|&(_, f, _)| f == frame)
    .map(|(rect, _, layer)| (rect, layer))
}

/// What was clicked on the card.
enum Clicked {
    Next,
    Back,
    End,
    TakeTemplateTour,
    FillIn(Asked),
}

/// What the app tells [show] about the frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Situation {
    /// A window of the app's is open (Export, a file browser...) or a dialog: the card
    /// steps aside, the tour going on.
    pub hidden: bool,
    /// What the step is about meanwhile, in place of its own (the canvas, while Detect
    /// shapes runs).
    pub instead: Option<Anchor>,
}

/// What came of [show].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The tour goes on.
    Going,
    /// Finished or ended.
    Over,
    /// The artwork tour's last card answered: take the template tour now.
    TakeTemplateTour,
    /// The text "Name it" asks for was clicked: fill in its field.
    FillIn(Asked),
}

/// The card of `running`'s step, over what the step is about, which it outlines.
/// Called once the window's parts are drawn, so they say where they are. Hidden, the
/// tour going on, as `situation` says.
pub fn show(ctx: &Context, running: &mut Running, situation: &Situation) -> Outcome {
    if situation.hidden {
        return Outcome::Going;
    }
    let steps = running.tour.steps();
    let Some(step) = steps.get(running.step) else {
        return Outcome::Over;
    };
    set_current(ctx, *running, step.anchor);
    let step = &step.shown(ctx);
    let drawn = situation.instead.or(step.anchor).and_then(|a| {
        drawn(ctx, a).or_else(|| match a {
            Anchor::MenuEntry(_) => drawn(ctx, Anchor::MenuBar),
            // A control not drawn: its panel (the panel is opened for the step).
            Anchor::SizeField => drawn(ctx, Anchor::Panel(PanelId::Properties)),
            Anchor::AddVariable | Anchor::VariableValue => {
                drawn(ctx, Anchor::Panel(PanelId::Variables))
            }
            Anchor::AddShape | Anchor::DetectShapes => drawn(ctx, Anchor::LayerTools),
            Anchor::TemplateName
            | Anchor::ChooseReference
            | Anchor::ReferenceSection
            | Anchor::FitPage => drawn(ctx, Anchor::Panel(PanelId::TemplateSettings)),
            Anchor::DetectChoices | Anchor::ReferenceQuestion => drawn(ctx, Anchor::Canvas),
            _ => None,
        })
    });
    let layer = drawn.and_then(|(_, layer)| layer);
    // With room around what it shows, clear of the shade too, as far as the window goes.
    let target = drawn.map(|(rect, _)| rect.expand(PADDING).intersect(ctx.content_rect()));
    // What the step is about, and the part of the window it is done in when larger.
    let clear = situation.instead.or(step.anchor).and_then(work_area);
    let hole = match (target, clear.and_then(|a| self::drawn(ctx, a))) {
        (Some(t), Some((area, _))) => Some(t.union(area).intersect(ctx.content_rect())),
        (t, _) => t,
    };
    shade(ctx, hole, layer);
    if let Some(rect) = target {
        outline(ctx, rect, layer);
    }
    let id = Id::unique("tour_card");
    // Its size as drawn last; a guess the first time.
    let size = ctx
        .memory(|m| m.area_rect(id))
        .map_or(vec2(WIDTH + 2.0 * f32::from(DIALOG_MARGIN), 180.0), |r| {
            r.size()
        });
    let picture = (step.anchor == Some(Anchor::ReferenceQuestion))
        .then(|| self::drawn(ctx, Anchor::ReferencePicture))
        .flatten()
        .map(|(rect, _)| rect.expand(PADDING));
    // What the card is beside, and its arrow points at.
    let (at, side, target) = match (picture, target) {
        (Some(picture), Some(bar)) => place_by_picture(ctx.content_rect(), picture, bar, size),
        _ => {
            let (at, side) = place(ctx.content_rect(), target, size);
            (at, side, target)
        }
    };
    let last = running.step + 1 == steps.len();
    let mut clicked = None;
    let shown = egui::Area::new(id)
        .order(above(ctx, layer))
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style())
                .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    clicked = card(ui, step, *running);
                });
        });
    if let (Some(target), Some(side)) = (target, side) {
        let r = shown.response;
        arrow(ctx, r.layer_id, r.rect, target, side);
    }
    match clicked {
        Some(Clicked::Next) if last => return Outcome::Over,
        Some(Clicked::Next) => running.advance(),
        Some(Clicked::Back) => {
            if let Some(to) = running.back_to() {
                running.step = to;
                running.held = true;
            }
        }
        Some(Clicked::End) => return Outcome::Over,
        Some(Clicked::TakeTemplateTour) => return Outcome::TakeTemplateTour,
        Some(Clicked::FillIn(asked)) => return Outcome::FillIn(asked),
        None => {}
    }
    Outcome::Going
}

/// The order the card (and the outline) is drawn at over `layer`, what the step is about
/// when it floats: Foreground, over the menus' entries; over a modal window (a manager the
/// step is about), Tooltip, as the window asks to be on top of Foreground every frame.
/// Tooltip still takes clicks.
fn above(ctx: &Context, layer: Option<LayerId>) -> Order {
    let modal = ctx.memory(|m| m.top_modal_layer());
    if layer.is_some() && modal == layer {
        Order::Tooltip
    } else {
        Order::Foreground
    }
}

/// The part of the window a step about `anchor` is done in, when larger than `anchor`:
/// kept clear of the shade with it. The canvas for the choices of Detect shapes, whose
/// shapes are shown there, and for the questions about the reference, compared and marked there.
fn work_area(anchor: Anchor) -> Option<Anchor> {
    match anchor {
        Anchor::DetectChoices | Anchor::ReferenceQuestion => Some(Anchor::Canvas),
        _ => None,
    }
}

/// The card's contents: how far the tour is (counted from the step it started at), the
/// step's title and text, and its buttons.
fn card(ui: &mut egui::Ui, step: &Step, running: Running) -> Option<Clicked> {
    let mut clicked = None;
    let (n, count) = running.position();
    ui.label(
        RichText::new(tr!("TOUR_STEP", n = n, count = count))
            .small()
            .weak(),
    );
    ui.label(RichText::new(translate(step.title)).strong().size(15.0));
    ui.add_space(TEXT_GAP);
    if step.goal == Some(Goal::Named) {
        clicked = asked_text(ui, translate(step.text)).map(Clicked::FillIn);
    } else {
        ui.add(Label::new(card_job(ui.style(), translate(step.text))).wrap());
    }
    let last = n == count;
    // The step before a last card that only closes the tour (not a question): its button
    // finishes the tour, there being nothing left to skip to, and it has no End tour.
    let steps = running.tour.steps();
    let finishes = n + 1 == count && steps.last().is_some_and(|s| s.extra == Extra::None);
    let back = running.back_to().is_some();
    crate::app::dialog_button_row(ui, |ui| {
        if step.extra == Extra::OfferTemplateTour {
            if ui.button(tr!("TOUR_TAKE_TEMPLATE_TOUR")).clicked() {
                clicked = Some(Clicked::TakeTemplateTour);
            }
            if ui.button(tr!("TOUR_NOT_NOW")).clicked() {
                clicked = Some(Clicked::End);
            }
        } else {
            // A step asking for something goes on by itself once it's done: its button
            // skips it.
            // The last card closes the tour: OK.
            let next = match (last, step.goal) {
                (true, _) => tr!("OK"),
                _ if finishes => tr!("TOUR_FINISH"),
                (false, Some(_)) => tr!("TOUR_SKIP"),
                (false, None) => tr!("TOUR_NEXT"),
            };
            let mut button = ui.button(next);
            if running.skip_does().is_some() {
                button = button.on_hover_text(tr!("TOUR_SKIP_HINT"));
            }
            if button.clicked() {
                clicked = Some(if finishes {
                    Clicked::End
                } else {
                    Clicked::Next
                });
            }
        }
        // Not from the last card: there is nothing left to go back for.
        if back && !last && ui.button(tr!("TOUR_BACK")).clicked() {
            clicked = Some(Clicked::Back);
        }
        if !last && !finishes {
            crate::app::at_left_edge(ui, |ui| {
                if ui.button(tr!("TOUR_END")).clicked() {
                    clicked = Some(Clicked::End);
                }
            });
        }
    });
    clicked
}

/// Shades the window but `hole` (all of it without one), over the panels and the
/// canvas, under the menus, dialogs and toasts; the shade takes the clicks, so only
/// what is in the hole can be used. `raise`, the layer of what is in the hole when it
/// floats, stays above it.
fn shade(ctx: &Context, hole: Option<Rect>, raise: Option<LayerId>) {
    let screen = ctx.content_rect();
    for (k, rect) in around(screen, hole).into_iter().enumerate() {
        if !rect.is_positive() {
            continue;
        }
        let id = Id::unique(("tour_shade", k));
        egui::Area::new(id)
            .order(Order::Middle)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0.0, SHADE);
            });
        ctx.move_to_top(LayerId::new(Order::Middle, id));
    }
    if let Some(layer) = raise {
        ctx.move_to_top(layer);
    }
}

/// The parts of `screen` around `hole`: above it, below it, left and right of it (some
/// empty when it touches an edge); all of it without one.
fn around(screen: Rect, hole: Option<Rect>) -> Vec<Rect> {
    let Some(h) = hole.map(|h| h.intersect(screen)) else {
        return vec![screen];
    };
    vec![
        Rect::from_min_max(screen.min, pos2(screen.right(), h.top())),
        Rect::from_min_max(pos2(screen.left(), h.bottom()), screen.max),
        Rect::from_min_max(pos2(screen.left(), h.top()), pos2(h.left(), h.bottom())),
        Rect::from_min_max(pos2(h.right(), h.top()), pos2(screen.right(), h.bottom())),
    ]
}

/// Outlines `rect`, inside its edge so the window's edge doesn't cut it, in the
/// selection color: on the shade's layer, above it, so the menus and popups opened from
/// what it outlines cover it; above `layer`, that of what it outlines, when that is a
/// menu or a popup.
fn outline(ctx: &Context, rect: Rect, layer: Option<LayerId>) {
    let order = match layer {
        Some(l) if l.order == Order::Foreground => above(ctx, layer),
        _ => Order::Middle,
    };
    let rect = rect.intersect(ctx.content_rect());
    let color = ctx.global_style().visuals.selection.bg_fill;
    let id = Id::unique("tour_outline");
    egui::Area::new(id)
        .order(order)
        .fixed_pos(rect.min)
        .constrain(false)
        .interactable(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            ui.painter().rect_stroke(
                rect,
                crate::ui::tokens::RADIUS,
                Stroke::new(crate::ui::tokens::STROKE_BOLD, color),
                egui::StrokeKind::Inside,
            );
        });
    ctx.move_to_top(LayerId::new(order, id));
}

/// [place] for a question about the reference, asked in `bar`: beside the `picture`, where
/// marks and a divider are dragged, never over it. Without room there, beside the bar, as far
/// from the picture's middle as the window goes. Also what the card is beside.
fn place_by_picture(
    screen: Rect,
    picture: Rect,
    bar: Rect,
    size: Vec2,
) -> (Pos2, Option<Side>, Option<Rect>) {
    let (at, side) = place(screen, Some(picture), size);
    if matches!(side, Some(Side::Right | Side::Left))
        && !Rect::from_min_size(at, size).intersects(bar)
    {
        return (at, side, Some(picture));
    }
    let (mut at, side) = place(screen, Some(bar), size);
    if side == Some(Side::Right) {
        at.x = screen.right() - GAP - size.x;
    }
    (at, side, Some(bar))
}

/// Where a card of `size` goes in `screen`: beside `target` on the first side with
/// room for it (right, left, below, above), centered on its middle as far as the window
/// lets it; inside it, at its bottom, when it leaves no room around it (the
/// canvas); in the middle of the window without a target.
fn place(screen: Rect, target: Option<Rect>, size: Vec2) -> (Pos2, Option<Side>) {
    let room = screen.shrink(GAP);
    let clamp = |p: Pos2| {
        pos2(
            p.x.min(room.right() - size.x).max(room.left()),
            p.y.min(room.bottom() - size.y).max(room.top()),
        )
    };
    let Some(t) = target else {
        return (clamp(screen.center() - size / 2.0), None);
    };
    let beside = |p, side| (clamp(p), Some(side));
    // Centered on the target's middle, so the arrow is in the middle of the card's edge,
    // unless the window's edge pushes the card aside.
    let middle = t.center() - size / 2.0;
    if t.right() + GAP + size.x <= room.right() {
        return beside(pos2(t.right() + GAP, middle.y), Side::Right);
    }
    if t.left() - GAP - size.x >= room.left() {
        return beside(pos2(t.left() - GAP - size.x, middle.y), Side::Left);
    }
    if t.bottom() + GAP + size.y <= room.bottom() {
        return beside(pos2(middle.x, t.bottom() + GAP), Side::Below);
    }
    if t.top() - GAP - size.y >= room.top() {
        return beside(pos2(middle.x, t.top() - GAP - size.y), Side::Above);
    }
    let inside = pos2(t.center().x - size.x / 2.0, t.bottom() - GAP - size.y);
    (clamp(inside), None)
}

/// Which side of what a step is about its card is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Right,
    Left,
    Below,
    Above,
}

/// The arrow from `card`, on `side` of `target`, to it: a triangle out of the card's
/// edge facing it, in the card's fill and border, pointing at the middle of `target`'s
/// facing edge as far as the card's rounded corners let it; its tip `ARROW` out, short
/// of `target` by what is left of `GAP`.
fn arrow_points(card: Rect, target: Rect, side: Side) -> [Pos2; 3] {
    let reach = ARROW_HALF + crate::ui::tokens::RADIUS * 2.0;
    let y = target.center().y.clamp(
        card.top() + reach,
        (card.bottom() - reach).max(card.top() + reach),
    );
    let x = target.center().x.clamp(
        card.left() + reach,
        (card.right() - reach).max(card.left() + reach),
    );
    match side {
        Side::Right => [
            pos2(card.left() - ARROW, y),
            pos2(card.left(), y - ARROW_HALF),
            pos2(card.left(), y + ARROW_HALF),
        ],
        Side::Left => [
            pos2(card.right() + ARROW, y),
            pos2(card.right(), y - ARROW_HALF),
            pos2(card.right(), y + ARROW_HALF),
        ],
        Side::Below => [
            pos2(x, card.top() - ARROW),
            pos2(x - ARROW_HALF, card.top()),
            pos2(x + ARROW_HALF, card.top()),
        ],
        Side::Above => [
            pos2(x, card.bottom() + ARROW),
            pos2(x - ARROW_HALF, card.bottom()),
            pos2(x + ARROW_HALF, card.bottom()),
        ],
    }
}

/// Draws the arrow of [arrow_points] on the card's layer: filled as the card, over its
/// border where they meet, the two sides out of it bordered as the card is.
fn arrow(ctx: &Context, layer: LayerId, card: Rect, target: Rect, side: Side) {
    let [tip, a, b] = arrow_points(card, target, side);
    let style = ctx.global_style();
    let fill = style.visuals.window_fill;
    let stroke = style.visuals.window_stroke;
    let painter = ctx.layer_painter(layer);
    // Its base a pixel into the card, so the card's border doesn't show across it.
    let inward = (card.center() - tip).normalized() * stroke.width.max(1.0);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, a + inward, b + inward],
        fill,
        Stroke::NONE,
    ));
    painter.line_segment([a, tip], stroke);
    painter.line_segment([tip, b], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 800.0));
    const CARD: Vec2 = vec2(340.0, 160.0);

    fn card_at(target: Option<Rect>) -> Rect {
        Rect::from_min_size(place(SCREEN, target, CARD).0, CARD)
    }

    #[test]
    fn the_arrow_points_from_the_card_to_what_it_is_about() {
        // A panel docked left, the card right of it: out of the card's left edge, at the
        // panel's middle height, its tip short of the panel.
        let panel = Rect::from_min_max(pos2(0.0, 30.0), pos2(280.0, 400.0));
        let (at, side) = place(SCREEN, Some(panel), CARD);
        assert_eq!(side, Some(Side::Right));
        let card = Rect::from_min_size(at, CARD);
        let [tip, a, b] = arrow_points(card, panel, Side::Right);
        assert!(tip.x > panel.right() && tip.x < card.left());
        assert_eq!((a.x, b.x), (card.left(), card.left()));
        // In the middle of the card's edge, the card being centered on the panel.
        assert_eq!(tip.y, card.center().y);
        // A panel high on the window: the card pushed down, the arrow up its edge.
        let high = Rect::from_min_max(pos2(0.0, 0.0), pos2(280.0, 60.0));
        let (at, _) = place(SCREEN, Some(high), CARD);
        let card = Rect::from_min_size(at, CARD);
        let [tip, ..] = arrow_points(card, high, Side::Right);
        assert!(tip.y < card.center().y && tip.y >= card.top());
        // The menu bar, the card below it: up out of its top edge.
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
        let (at, side) = place(SCREEN, Some(bar), CARD);
        assert_eq!(side, Some(Side::Below));
        let [tip, ..] = arrow_points(Rect::from_min_size(at, CARD), bar, Side::Below);
        assert!(tip.y > bar.bottom() && tip.y < at.y);
        // Inside the canvas, or without a target: no arrow.
        let canvas = Rect::from_min_max(pos2(200.0, 30.0), pos2(1000.0, 780.0));
        assert_eq!(place(SCREEN, Some(canvas), CARD).1, None);
        assert_eq!(place(SCREEN, None, CARD).1, None);
    }

    #[test]
    fn a_card_goes_beside_what_it_is_about_and_stays_in_the_window() {
        // A panel docked left: right of it, centered on its middle.
        let left = Rect::from_min_max(pos2(0.0, 30.0), pos2(280.0, 400.0));
        let card = card_at(Some(left));
        assert_eq!(card.left(), 280.0 + GAP);
        assert_eq!(card.center().y, left.center().y);
        // Docked right: left of it.
        let right = Rect::from_min_max(pos2(920.0, 30.0), pos2(1200.0, 400.0));
        assert_eq!(card_at(Some(right)).max.x, 920.0 - GAP);
        // The menu bar, across the window: below it.
        let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
        assert_eq!(card_at(Some(bar)).min.y, 24.0 + GAP);
        // The canvas, leaving no room around it: inside it, at its bottom.
        let canvas = Rect::from_min_max(pos2(200.0, 30.0), pos2(1000.0, 780.0));
        let card = card_at(Some(canvas));
        assert!(canvas.contains_rect(card), "{card:?}");
        assert_eq!(card.max.y, 780.0 - GAP);
        // No target: in the middle.
        assert_eq!(card_at(None).center(), SCREEN.center());
        // A panel low on the window: moved up into it.
        let low = Rect::from_min_max(pos2(0.0, 700.0), pos2(280.0, 790.0));
        let card = card_at(Some(low));
        assert!(SCREEN.shrink(GAP).contains_rect(card), "{card:?}");
    }

    #[test]
    fn the_card_of_a_question_about_the_reference_is_beside_the_picture() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(2560.0, 1290.0));
        let bar = Rect::from_min_max(pos2(632.0, 1134.0), pos2(1128.0, 1257.0));
        let size = vec2(346.0, 186.0);
        let picture = Rect::from_min_max(pos2(420.0, 280.0), pos2(1345.0, 950.0));
        let (at, side, beside) = place_by_picture(screen, picture, bar, size);
        assert!(side == Some(Side::Right) && beside == Some(picture));
        assert_eq!(at, pos2(1345.0 + GAP, picture.center().y - size.y / 2.0));
        // As wide as the window: by the bar, at the window's edge.
        let picture = Rect::from_min_max(pos2(200.0, 100.0), pos2(2400.0, 1100.0));
        let (at, side, beside) = place_by_picture(screen, picture, bar, size);
        assert!(side == Some(Side::Right) && beside == Some(bar));
        assert_eq!(at.x, 2560.0 - GAP - size.x);
        // Never over the bar.
        let picture = Rect::from_min_max(pos2(600.0, 1000.0), pos2(700.0, 1100.0));
        let (at, ..) = place_by_picture(screen, picture, bar, size);
        assert!(!Rect::from_min_size(at, size).intersects(bar));
    }

    #[test]
    fn the_tours_taken_start_again_only_when_built_to() {
        assert_eq!(Seen::at_start(Some(Seen::ALL), false), Seen::ALL);
        assert_eq!(Seen::at_start(Some(Seen::ALL), true), Seen::default());
        assert_eq!(Seen::at_start(None, false), Seen::default());
    }

    #[test]
    fn the_shade_covers_all_but_the_hole() {
        let hole = Rect::from_min_max(pos2(100.0, 50.0), pos2(400.0, 300.0));
        let parts = around(SCREEN, Some(hole));
        let area: f32 = parts.iter().map(|r| r.area()).sum();
        assert_eq!(area, SCREEN.area() - hole.area());
        assert!(parts.iter().all(|r| !r.intersects(hole.shrink(0.5))));
        assert_eq!(around(SCREEN, None), vec![SCREEN]);
    }

    #[test]
    fn a_step_about_a_control_opens_its_panel() {
        let at = |anchor| {
            let artwork = ARTWORK.iter().position(|s| s.anchor == Some(anchor));
            match artwork {
                Some(step) => Running::at(Tour::Artwork, step),
                None => Running::at(Tour::Template, at_anchor(TEMPLATE, anchor)),
            }
        };
        assert_eq!(at(Anchor::AddShape).panel(), Some(PanelId::Layers));
        assert_eq!(at(Anchor::AddVariable).panel(), Some(PanelId::Variables));
        assert_eq!(at(Anchor::SizeField).panel(), Some(PanelId::Properties));
        assert_eq!(at(Anchor::Canvas).panel(), None);
        assert_eq!(at(Anchor::DetectShapes).panel(), Some(PanelId::Layers));
        for anchor in [
            Anchor::TemplateName,
            Anchor::ChooseReference,
            Anchor::ReferenceSection,
            Anchor::FitPage,
        ] {
            assert_eq!(at(anchor).panel(), Some(PanelId::TemplateSettings));
        }
    }

    #[test]
    fn a_card_draws_its_fx_as_the_hovered_fx_button() {
        let style = egui::Style::default();
        let fx = crate::ui::variables::hovered_fx_format(&style);
        let job = card_job(&style, "Click the fx, not fxa or afx. fx");
        let highlighted: Vec<&str> = (job.sections.iter())
            .filter(|s| s.format == fx)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(highlighted, [" fx ", " fx "]);
        assert_eq!(job.text, "Click the  fx , not fxa or afx.  fx ");
    }

    #[test]
    fn a_step_tells_about_another_tab_while_it_is_shown() {
        let step = ARTWORK
            .iter()
            .find(|s| s.anchor == Some(Anchor::AvailableTemplates))
            .unwrap();
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 100.0));
        let shown = |anchor| {
            let mut shown = None;
            let mut out = ctx.run_ui(Default::default(), |ui| {
                mark(ui.ctx(), anchor, rect);
                shown = Some(step.shown(ui.ctx()));
            });
            out.textures_delta.clear();
            shown.unwrap()
        };
        let available = shown(Anchor::AvailableTemplates);
        assert_eq!(available.anchor, Some(Anchor::AvailableTemplates));
        assert_eq!(available.text, step.text);
        let installed = shown(Anchor::MyTemplates);
        assert_eq!(installed.anchor, Some(Anchor::MyTemplates));
        assert_eq!(installed.title, "TOUR_MY_TEMPLATES_TITLE");
        assert_eq!(installed.text, "TOUR_MY_TEMPLATES");
    }

    #[test]
    fn every_step_has_its_texts() {
        for tour in [Tour::Artwork, Tour::Template] {
            for s in tour.steps() {
                assert!(s.title.starts_with("TOUR_") && s.text.starts_with("TOUR_"));
                for a in s.asides {
                    assert!(a.title.starts_with("TOUR_") && a.text.starts_with("TOUR_"));
                }
            }
        }
    }

    /// The step of `steps` about `anchor`.
    fn at_anchor(steps: &[Step], anchor: Anchor) -> usize {
        steps.iter().position(|s| s.anchor == Some(anchor)).unwrap()
    }

    /// Clicks the button `text` of the card shown for `running`.
    fn click(ctx: &Context, running: &mut Running, text: &str) -> Outcome {
        let situation = &Situation::default();
        let mut on = Outcome::Going;
        let mut run = |events: Vec<egui::Event>, running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                events,
                ..Default::default()
            };
            let mut shapes = Vec::new();
            let mut out = ctx.run_ui(input, |ui| on = show(ui.ctx(), running, situation));
            out.textures_delta.clear();
            for c in out.shapes {
                if let egui::Shape::Text(t) = c.shape {
                    shapes.push((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0));
                }
            }
            shapes
        };
        run(vec![], running);
        let texts = run(vec![], running);
        let at = texts
            .iter()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("{text:?} not in {texts:?}"))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        run(vec![egui::Event::PointerMoved(at), button(true)], running);
        run(vec![button(false)], running);
        on
    }

    /// Draws a step's card in both themes to the PNG named by `TOUR_PREVIEW`, to look at
    /// it: `TOUR_PREVIEW=out.png cargo test tour_preview -- --ignored`.
    #[test]
    #[ignore]
    fn tour_preview() {
        let Ok(path) = std::env::var("TOUR_PREVIEW") else {
            return;
        };
        crate::ui::preview::render(&path, vec2(440.0, 260.0), |ui| {
            // A panel at the left, the card right of it, its arrow pointing at it.
            let panel = Rect::from_min_size(ui.max_rect().min, vec2(40.0, 120.0));
            ui.painter()
                .rect_filled(panel, 0.0, ui.visuals().faint_bg_color);
            ui.add_space(0.0);
            ui.horizontal(|ui| {
                ui.add_space(40.0 + GAP);
                let card = egui::Frame::window(ui.style())
                    .inner_margin(egui::Margin::same(DIALOG_MARGIN))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        let running = Running::at(Tour::Artwork, 5);
                        ui.vertical(|ui| card(ui, &ARTWORK[5], running));
                    })
                    .response
                    .rect;
                arrow(ui.ctx(), ui.layer_id(), card, panel, Side::Right);
            });
        });
    }

    #[test]
    fn next_and_back_go_through_the_steps_and_end_tour_ends_it() {
        let ctx = Context::default();
        let mut running = Running::new(Tour::Artwork);
        assert_eq!(click(&ctx, &mut running, tr!("TOUR_NEXT")), Outcome::Going);
        assert_eq!(click(&ctx, &mut running, tr!("TOUR_SKIP")), Outcome::Going);
        assert_eq!(running.step, 2);
        assert_eq!(click(&ctx, &mut running, tr!("TOUR_BACK")), Outcome::Going);
        assert_eq!(running.step, 1);
        assert_eq!(click(&ctx, &mut running, tr!("TOUR_END")), Outcome::Over);
        // The template tour's last card closes it.
        let mut running = Running::at(Tour::Template, TEMPLATE.len() - 1);
        assert_eq!(click(&ctx, &mut running, tr!("OK")), Outcome::Over);
    }

    #[test]
    fn the_step_before_the_last_card_finishes_the_tour() {
        let ctx = Context::default();
        // The texts of the card shown for `running`.
        let texts = |running: &mut Running| {
            let mut texts = Vec::new();
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(SCREEN),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    show(ui.ctx(), running, &Situation::default());
                });
                out.textures_delta.clear();
                texts = (out.shapes.into_iter())
                    .filter_map(|c| match c.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect();
            }
            texts
        };
        let has = |texts: &[String], key: &str| texts.iter().any(|t| t == translate(key));
        let save = at_anchor(TEMPLATE, Anchor::MenuEntry(Command::Save));
        assert_eq!(save, TEMPLATE.len() - 2, "the last card follows");
        let mut running = Running::in_editor(Tour::Template, Editor::Template);
        running.step = save;
        let on_save = texts(&mut running);
        assert!(has(&on_save, "TOUR_FINISH") && has(&on_save, "TOUR_BACK"));
        assert!(!has(&on_save, "TOUR_SKIP") && !has(&on_save, "TOUR_END"));
        assert_eq!(click(&ctx, &mut running, tr!("TOUR_FINISH")), Outcome::Over);
        // The last card: OK alone, no Back.
        let mut running = Running::in_editor(Tour::Template, Editor::Template);
        running.step = TEMPLATE.len() - 1;
        let last = texts(&mut running);
        assert!(has(&last, "OK"), "{last:?}");
        for key in ["TOUR_BACK", "TOUR_FINISH", "TOUR_END"] {
            assert!(!has(&last, key), "{key} in {last:?}");
        }
        assert_eq!(click(&ctx, &mut running, tr!("OK")), Outcome::Over);
        // The step before: Skip and End tour, as every other.
        let mut running = Running::at(Tour::Template, save - 2);
        let before = texts(&mut running);
        assert!(has(&before, "TOUR_SKIP") && has(&before, "TOUR_END"));
        // The artwork tour's last card is a question: the step before it keeps them too.
        let mut running = Running::at(Tour::Artwork, ARTWORK.len() - 2);
        let before_offer = texts(&mut running);
        assert!(has(&before_offer, "TOUR_END"), "{before_offer:?}");
    }

    #[test]
    fn the_artwork_tour_ends_offering_the_template_tour() {
        let ctx = Context::default();
        let last = ARTWORK.len() - 1;
        let mut running = Running::at(Tour::Artwork, last);
        let take = tr!("TOUR_TAKE_TEMPLATE_TOUR");
        assert_eq!(click(&ctx, &mut running, take), Outcome::TakeTemplateTour);
        assert_eq!(
            click(&ctx, &mut running, tr!("TOUR_NOT_NOW")),
            Outcome::Over
        );
    }

    #[test]
    fn the_artwork_tour_s_last_card_says_where_the_assistant_is() {
        for table in [
            include_str!("../../locales/en-US.json"),
            include_str!("../../locales/fr-FR.json"),
        ] {
            let table: serde_json::Value = serde_json::from_str(table).unwrap();
            let text = |key: &str| table[key].as_str().unwrap();
            let menus = ["MENU_VIEW", "MENU_PANELS", "ASSISTANT_SECTION"].map(text);
            let last = text(ARTWORK[ARTWORK.len() - 1].text);
            assert!(last.contains(&menus.join(" > ")), "{last}");
        }
    }

    #[test]
    fn the_template_tour_starts_in_the_template_editor_with_its_intro() {
        let mut running = Running::in_editor(Tour::Template, Editor::Template);
        assert_eq!(TEMPLATE[running.step].title, "TOUR_TEMPLATE_INTRO_TITLE");
        assert_eq!(running.goal(), None);
        // Counted from there, and no Back to the step in the artwork editor.
        assert_eq!(running.position(), (1, TEMPLATE.len() - 1));
        assert_eq!(running.back_to(), None);
        running.advance();
        assert_eq!(running.goal(), Some(Goal::Named));
        assert_eq!(running.back_to(), Some(1), "back to the intro");
        // From the artwork tour's offer: New template, then naming it, no intro.
        let mut from_offer = Running::new(Tour::Template);
        assert_eq!(from_offer.editor(), Some(Editor::Artwork));
        assert_eq!(from_offer.menu_entry(), Some(Command::NewTemplate));
        from_offer.advance();
        assert_eq!(from_offer.goal(), Some(Goal::Named));
        assert_eq!(from_offer.position(), (2, TEMPLATE.len() - 1));
        assert_eq!(from_offer.back_to(), None, "not back to the other editor");
        assert_eq!(Running::in_editor(Tour::Artwork, Editor::Artwork).step(), 0);
    }

    #[test]
    fn skip_does_a_step_s_task_only_the_first_time() {
        let mut running = Running::new(Tour::Artwork);
        assert_eq!(running.skip_does(), None, "nothing asked");
        running.advance();
        assert_eq!(running.skip_does(), Some(Goal::Template));
        running.advance();
        running.step = running.back_to().unwrap();
        assert_eq!(running.skip_does(), None, "come back to");
        running.advance();
        assert_eq!(running.skip_does(), Some(Goal::Variable));
        // A file to write is the user's to place.
        running.step = at_anchor(ARTWORK, Anchor::MenuEntry(Command::Save));
        running.furthest = running.step;
        assert_eq!(running.skip_does(), None);
    }

    #[test]
    fn back_passes_by_the_step_shown_only_when_asked() {
        // The step after the choices of Detect shapes.
        let elements = at_anchor(TEMPLATE, Anchor::Panel(PanelId::Layers));
        assert_eq!(elements, at_anchor(TEMPLATE, Anchor::DetectChoices) + 1);
        let mut running = Running::in_editor(Tour::Template, Editor::Template);
        running.step = elements;
        assert_eq!(
            running.back_to(),
            Some(at_anchor(TEMPLATE, Anchor::DetectShapes))
        );
    }

    #[test]
    fn the_canvas_stays_clear_while_detect_shapes_asks_for_the_fits() {
        let ctx = Context::default();
        let step = at_anchor(TEMPLATE, Anchor::DetectChoices);
        let mut running = Running::at(Tour::Template, step);
        let canvas = Rect::from_min_max(pos2(300.0, 30.0), pos2(900.0, 780.0));
        let bar = Rect::from_min_max(pos2(450.0, 700.0), pos2(750.0, 764.0));
        let frame = |running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx();
                mark(ctx, Anchor::Canvas, canvas);
                let layer = LayerId::new(Order::Middle, Id::unique("bar"));
                mark_on(ctx, Anchor::DetectChoices, bar, layer);
                assert_eq!(show(ctx, running, &Situation::default()), Outcome::Going);
            });
            out.textures_delta.clear();
        };
        frame(&mut running);
        frame(&mut running);
        // The shade around the canvas, none over it.
        let shades: Vec<Rect> = (0..4)
            .filter_map(|k| ctx.memory(|m| m.area_rect(Id::unique(("tour_shade", k)))))
            .collect();
        assert!(!shades.is_empty());
        for shade in &shades {
            assert!(
                !shade.intersects(canvas.shrink(1.0)),
                "{shade:?} over the canvas"
            );
        }
        // The outline on the bar, not the whole canvas.
        let outline = ctx
            .memory(|m| m.area_rect(Id::unique("tour_outline")))
            .unwrap();
        assert!(outline.width() < canvas.width(), "{outline:?}");
    }

    #[test]
    fn a_step_can_point_at_something_else_meanwhile() {
        let ctx = Context::default();
        let step = at_anchor(TEMPLATE, Anchor::DetectShapes);
        let mut running = Running::at(Tour::Template, step);
        let canvas = Rect::from_min_max(pos2(300.0, 30.0), pos2(900.0, 780.0));
        let situation = Situation {
            instead: Some(Anchor::Canvas),
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(SCREEN),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            mark(ui.ctx(), Anchor::Canvas, canvas);
            assert_eq!(show(ui.ctx(), &mut running, &situation), Outcome::Going);
        });
        out.textures_delta.clear();
        // The card inside the canvas, the canvas outlined.
        let card = ctx
            .memory(|m| m.area_rect(Id::unique("tour_card")))
            .unwrap();
        assert!(canvas.contains_rect(card), "{card:?}");
    }

    #[test]
    fn a_step_about_a_control_scrolls_to_it_outlines_it_and_points_at_it() {
        let ctx = Context::default();
        let effects = |s: &Step| s.anchor == Some(Anchor::Effects);
        let mut running = Running::at(Tour::Artwork, ARTWORK.iter().position(effects).unwrap());
        // A long panel at the left, Effects far down it, out of sight at first.
        let frame = |running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            };
            let mut at = Rect::NOTHING;
            let mut out = ctx.run_ui(input, |ui| {
                egui::Panel::left("panel").exact_size(300.0).show(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(2000.0);
                        let r = ui.label("Effects").rect;
                        mark_scrolled(ui, Anchor::Effects, r);
                        at = r;
                    });
                });
                show(ui.ctx(), running, &Situation::default());
            });
            out.textures_delta.clear();
            at
        };
        // The scroll is animated over a few frames.
        for _ in 0..60 {
            frame(&mut running);
        }
        // Scrolled into view, then drawn where it is: outlined, the card beside it.
        let at = frame(&mut running);
        assert!(SCREEN.contains_rect(at), "{at:?}");
        // Not scrolled to again once the user scrolls on.
        let current = ctx.data(|d| d.get_temp::<Current>(current_id())).unwrap();
        assert!(current.scrolled);
    }

    #[test]
    fn a_step_about_a_menu_entry_is_outlined_over_the_menu() {
        let ctx = Context::default();
        let save = |s: &Step| s.anchor == Some(Anchor::MenuEntry(Command::Save));
        let mut running = Running::at(Tour::Artwork, ARTWORK.iter().position(save).unwrap());
        let frame = |open: bool, running: &mut Running| {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let bar = Rect::from_min_max(pos2(0.0, 0.0), pos2(1200.0, 24.0));
                mark(ui.ctx(), Anchor::MenuBar, bar);
                if open {
                    let menu = LayerId::new(Order::Foreground, Id::unique("menu"));
                    let entry = Rect::from_min_size(pos2(0.0, 30.0), vec2(160.0, 20.0));
                    mark_on(ui.ctx(), Anchor::MenuEntry(Command::Save), entry, menu);
                }
                let shown = show(ui.ctx(), running, &Situation::default());
                assert_eq!(shown, Outcome::Going);
            });
            out.textures_delta.clear();
        };
        // The menu not open yet: the menu bar; open: its entry.
        frame(false, &mut running);
        frame(true, &mut running);
        let outline = LayerId::new(Order::Foreground, Id::unique("tour_outline"));
        assert!(ctx.memory(|m| m.layer_ids().any(|l| l == outline)));
        // Hidden while a window of the app's is open: shown again after.
        let input = egui::RawInput::default();
        let hidden = Situation {
            hidden: true,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            assert_eq!(show(ui.ctx(), &mut running, &hidden), Outcome::Going)
        });
    }

    #[test]
    fn the_arrow_leaves_each_side_of_the_card_toward_the_target() {
        let card = Rect::from_min_size(pos2(400.0, 300.0), CARD);
        let target = Rect::from_center_size(card.center(), vec2(10.0, 10.0));
        let [tip, ..] = arrow_points(card, target, Side::Left);
        assert!(tip.x > card.right());
        let [tip, ..] = arrow_points(card, target, Side::Above);
        assert!(tip.y > card.bottom());
    }
}
