//! Help > Guided tour, the artwork tour taken by itself the first time the app is used,
//! and the template tour it offers, taken by itself the first time a new template is
//! made (see `ui::tour`).

use super::*;
use crate::document::variables::use_count;
use crate::ui::tour::{self, Asked, Editor, Goal, Outcome, Running, Situation, Tour};

/// The project as a tour's step found it: what its goal compares with.
pub(super) struct Baseline {
    /// The tour and step it is for.
    at: (Tour, usize),
    /// How many layers there were.
    layers: usize,
    /// The project variables' names and values.
    variables: Vec<(String, variables::Value)>,
    /// How many effects the layers had, all together.
    effects: usize,
}

/// The value the tour gives its variable when that step is skipped, as its card suggests.
const TOUR_LENGTH_MM: f32 = 32.0;

impl Baseline {
    fn new(at: (Tour, usize), doc: &Document) -> Self {
        Self {
            at,
            layers: layer_count(&doc.layers),
            variables: (doc.variables.iter())
                .map(|v| (v.name.clone(), v.value.clone()))
                .collect(),
            effects: effect_count(&doc.layers),
        }
    }
}

/// How many effects the layers of `nodes` have, groups' layers included.
fn effect_count(nodes: &[Node]) -> usize {
    (nodes.iter())
        .map(|n| match n {
            Node::Group(g) => effect_count(&g.children),
            Node::Layer(l) => l.effects.len(),
        })
        .sum()
}

/// How many layers `nodes` hold, groups' layers included.
fn layer_count(nodes: &[Node]) -> usize {
    (nodes.iter())
        .map(|n| match n {
            Node::Group(g) => layer_count(&g.children),
            Node::Layer(_) => 1,
        })
        .sum()
}

/// Whether the page of the template `doc` is the smallest one its trim line fits on, in
/// the orientation it fits in (what **Fit to trim line** picks, among the sizes
/// `presets` offers).
fn page_fits(doc: &Document, presets: crate::document::PagePresets) -> bool {
    use crate::template::edit;
    let Some((lo, hi)) = edit::outline_bounds(doc) else {
        return false;
    };
    let Some((page, orientation)) =
        PageSize::smallest_fitting([hi[0] - lo[0], hi[1] - lo[1]], presets)
    else {
        return false;
    };
    let setup = (edit::config(doc).and_then(|c| c.page.as_ref())).and_then(|p| p.setup().ok());
    setup.is_some_and(|s| s.size == Some(page) && s.orientation == Some(orientation))
}

impl ArtworkApp {
    /// The editor shown: the template editor while a template is edited.
    fn editor_shown(&self) -> Editor {
        if self.editing.is_some() {
            Editor::Template
        } else {
            Editor::Artwork
        }
    }

    /// Help > Guided tour: the tour of the editor shown, from its first step there (the
    /// template tour from naming the template).
    pub(super) fn start_tour(&mut self) {
        let tour = match self.editor_shown() {
            Editor::Artwork => Tour::Artwork,
            Editor::Template => Tour::Template,
        };
        self.take_tour(Running::in_editor(tour, self.editor_shown()));
    }

    /// Takes `running`'s tour, marked as seen.
    pub(super) fn take_tour(&mut self, running: Running) {
        self.tours_seen.set(running.tour());
        self.tour = Some(running);
    }

    /// A new template was started: the template tour, from naming it, the first time,
    /// unless it is being taken (its first step made it). It takes the place of the
    /// artwork tour, which ends as the template editor opens.
    pub(super) fn tour_after_new_template(&mut self) {
        let in_template_tour = self.tour.is_some_and(|t| t.tour() == Tour::Template);
        if !in_template_tour && !self.tours_seen.has(Tour::Template) {
            self.take_tour(Running::in_editor(Tour::Template, Editor::Template));
        }
    }

    /// Whether a new template is made in the template tour: taken, or started with it
    /// (see [Self::tour_after_new_template]).
    pub(super) fn new_template_in_tour(&self) -> bool {
        self.tour.is_some_and(|t| t.tour() == Tour::Template)
            || !self.tours_seen.has(Tour::Template)
    }

    /// The artwork tour's template, while that tour is taken: the only one offered then.
    /// `None` when it isn't installed.
    pub(super) fn tour_template(&self) -> Option<TemplateEntry> {
        self.tour.filter(|t| t.tour() == Tour::Artwork)?;
        let mut templates = self.templates.iter();
        templates.find(|t| tour::is_tour_template(t)).cloned()
    }

    /// The template tour's sample reference, while the tour's step asks to choose a
    /// reference: the file dialog offers it (see `pick_template_reference`).
    pub(super) fn tour_sample_offered(&self) -> Option<std::path::PathBuf> {
        let choosing = self.tour.is_some_and(|t| t.goal() == Some(Goal::Reference));
        choosing.then(tour::sample_reference).flatten()
    }

    /// Whether Detect shapes is running (its progress window open).
    pub(super) fn detecting(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.detecting.is_some())
    }

    /// A window of the app's is open (Export, Print, Preferences, a manager, the
    /// built-in file browser...) or a dialog: the tour steps aside meanwhile. Not for
    /// the progress window of Detect shapes, which the tour waits for.
    /// What the tour's step asks for, if a tour runs.
    pub(super) fn tour_goal(&self) -> Option<Goal> {
        self.tour.and_then(|t| t.goal())
    }

    fn tour_hidden(&self, ctx: &egui::Context) -> bool {
        // A manager the step is about: shown over it.
        let goal = self.tour_goal();
        let on_templates = goal == Some(Goal::TemplateManagerClosed)
            || (goal == Some(Goal::Template) && self.choosing_template());
        let on_plugins = goal == Some(Goal::PluginManagerClosed);
        if (on_templates && self.template_manager.is_some())
            || (on_plugins && self.plugin_manager.is_some())
        {
            // Not over Preferences, where its card says to add repositories, nor over the
            // Keyboard shortcuts window: the shade would raise the manager above them.
            // Nor over a comparison, which hides the manager.
            return self.preferences.is_some()
                || self.template_compare.is_some()
                || self.shortcuts_editor.is_some()
                || self.browser.is_open()
                || !self.messages.is_empty();
        }
        self.assistant_running()
            || self.export_open
            || self.print_open
            || self.preferences.is_some()
            || self.template_manager.is_some()
            || self.picture_library.is_some()
            || self.project_load.is_some()
            || self.plugin_manager.is_some()
            || self.shortcuts_editor.is_some()
            || self.browser.is_open()
            // Their bars and the canvas are used meanwhile, but by the steps about them.
            || (self.tilt_asked() && goal != Some(Goal::TiltAnswered))
            || (self.perspective_open() && goal != Some(Goal::PerspectiveAnswered))
            || (ctx.memory(|m| m.top_modal_layer()).is_some() && !self.detecting())
    }

    /// The menu entry the tour's step is about: its menu is kept open, but while the
    /// tour steps aside (that entry's window is open).
    pub(super) fn tour_menu_entry(&self, ctx: &egui::Context) -> Option<Command> {
        self.tour
            .and_then(|t| t.menu_entry())
            // Nor while its step goes on in the window it opened (New project's).
            .filter(|_| !self.tour_hidden(ctx) && !self.choosing_template())
            // The start screen has a button for it.
            .filter(|c| *c != Command::NewProject || !self.on_start_screen())
    }

    /// Nothing else asks for the user's attention: the tour can start by itself. Not
    /// while a template is read or asked about, nor over a message, a recovery copy
    /// offered back or another dialog.
    fn tour_can_start(&self, ctx: &egui::Context) -> bool {
        !self.app_locked()
            && self.messages.is_empty()
            && self.orphans.is_empty()
            && !self.shapes_busy()
            && !self.tour_hidden(ctx)
    }

    /// Opens and unfolds the panel the tour's step is about, and puts back the one the
    /// step before opened, once it is over.
    pub(super) fn tour_reveal(&mut self) {
        let wanted = self.tour.and_then(|t| t.panel());
        if let Some((id, was)) = self.tour_revealed
            && Some(id) != wanted
        {
            self.panels.restore(id, was);
            self.tour_revealed = None;
        }
        if let Some(id) = wanted
            && self.tour_revealed.is_none()
        {
            self.tour_revealed = Some((id, self.panels.reveal(id)));
        }
    }

    /// Whether what the tour's step asks for is done. Not while a field is typed in or
    /// the mouse button is held: the user is still at it.
    fn tour_goal_done(&mut self, ctx: &egui::Context, goal: Goal) -> bool {
        let busy = ctx.egui_wants_keyboard_input() || ctx.input(|i| i.pointer.any_down());
        if goal == Goal::Linked {
            let names: Vec<String> = self.doc.variables.iter().map(|v| v.name.clone()).collect();
            return names.iter().any(|n| use_count(&mut self.doc, n) > 0);
        }
        let Some(base) = &self.tour_baseline else {
            return false;
        };
        let doc = &self.doc;
        let editing = self.editing.as_ref();
        let has_trim_line = crate::template::edit::outline_bounds(doc).is_some();
        match goal {
            // Not while another is being chosen.
            Goal::Template => {
                doc.template.as_deref() == Some(tour::TEMPLATE_ID)
                    && self.template_manager.is_none()
            }
            // One added since the step began.
            Goal::Variable => (doc.variables.iter())
                .any(|v| base.variables.iter().all(|(name, _)| *name != v.name)),
            // One whose value changed since the step began, the field left (or one
            // added meanwhile, its value set).
            Goal::VariableValue => {
                !busy
                    && doc.variables.iter().any(|v| {
                        match base.variables.iter().find(|(name, _)| *name == v.name) {
                            Some((_, value)) => v.value != *value,
                            None => v.value != v.value.kind().new_value(),
                        }
                    })
            }
            Goal::Layer => layer_count(&doc.layers) > base.layers,
            Goal::Linked => unreachable!("answered above"),
            Goal::Snapped => variables::follows_template(doc),
            Goal::Effect => effect_count(&doc.layers) > base.effects,
            Goal::Saved => self.project_path.is_some() && !self.dirty,
            Goal::ExportedPdf => self.tour_exported_pdf,
            Goal::NewTemplate => editing.is_some_and(|e| e.id.is_none() && e.copy_of.is_none()),
            // As soon as both are typed: no Enter needed.
            Goal::Named => {
                let (name, description) = crate::ui::tour::asked_name();
                let is = |v: Option<&String>, asked: &str| {
                    v.is_some_and(|v| v.trim().to_lowercase() == asked.to_lowercase())
                };
                crate::template::edit::config(doc).is_some_and(|c| {
                    is(c.name.as_ref(), name) && is(c.description.as_ref(), description)
                })
            }
            // Once how it lies is measured: what is asked about it is, or won't be.
            Goal::Reference => {
                crate::template::edit::reference(doc).is_some()
                    && editing.is_some_and(|e| e.measuring_tilt.is_none())
            }
            Goal::PerspectiveAnswered => !self.perspective_open(),
            Goal::TiltAnswered => !self.tilt_asked(),
            Goal::Detected => editing.is_some_and(|e| {
                e.detecting.is_none()
                    && !e.confirm_detect
                    && (e.detect_choices.is_some() || has_trim_line)
            }),
            // Once nothing waits for the user's choices: met at once when Detect shapes
            // asked for none, or was skipped.
            Goal::ShapesAdded => !self.shapes_busy(),
            Goal::PageFits => page_fits(doc, self.page_presets),
            Goal::TemplateSaved => editing.is_some_and(|e| e.id.is_some()) && !self.dirty,
            Goal::TemplateManagerOpen => self.template_manager.is_some(),
            Goal::TemplateManagerClosed => self.template_manager.is_none(),
            Goal::PluginManagerOpen => self.plugin_manager.is_some(),
            Goal::PluginManagerClosed => self.plugin_manager.is_none(),
        }
    }

    /// Gives the template the name or the description the tour asks for.
    fn tour_fill_in(&mut self, ctx: &egui::Context, asked: Asked) {
        let Some(mut config) = crate::template::edit::config(&self.doc).cloned() else {
            return;
        };
        let (name, description) = tour::asked_name();
        match asked {
            Asked::Name => config.name = Some(name.into()),
            Asked::Description => config.description = Some(description.into()),
        }
        crate::template::edit::set_config(&mut self.doc, config);
        self.dirty = true;
        ctx.request_repaint();
    }

    /// Does what a step skipped asks (`goal`, see [Goal::skip_does_it]) in the user's
    /// place, for the steps after it. What the user made is kept: a template picked, a
    /// name typed.
    fn tour_do(&mut self, ctx: &egui::Context, goal: Goal) {
        match goal {
            Goal::Template => {
                self.close_template_manager();
                let empty = self.no_project || self.can_choose_template();
                if empty && let Some(copy) = self.installed(tour::TEMPLATE_ID).map(TemplateCopy::of)
                {
                    match copy {
                        Ok(copy) if self.no_project => {
                            self.start_project(tour::TEMPLATE_ID.to_owned(), copy);
                        }
                        Ok(copy) => self.give_template(tour::TEMPLATE_ID.to_owned(), copy),
                        Err(e) => self.messages.push(e),
                    }
                }
            }
            Goal::Variable => self.tour_add_variable(),
            Goal::VariableValue => {
                self.tour_variable();
                if let Some(v) = self.doc.variables.last_mut() {
                    v.value = variables::Value::Length(TOUR_LENGTH_MM);
                }
            }
            Goal::Layer => self.add_shape(ctx, ShapeKind::Ellipse),
            Goal::Linked => self.tour_link(ctx),
            Goal::Snapped => self.tour_place(ctx),
            Goal::Effect => {
                let registry = crate::render::effects::registry();
                let id = self.tour_layer(ctx);
                if let Some(effect) = registry.get("builtin.drop_shadow")
                    && let Some(layer) = self.doc.layer_mut(id)
                {
                    let effect = crate::render::effects::EffectInstance::new(effect);
                    layer.effects.push(effect.with_random_seeds());
                }
            }
            Goal::Named => {
                let config = crate::template::edit::config(&self.doc);
                let empty = |v: Option<&String>| v.is_none_or(|v| v.trim().is_empty());
                let (name, description) = (
                    empty(config.and_then(|c| c.name.as_ref())),
                    empty(config.and_then(|c| c.description.as_ref())),
                );
                if name {
                    self.tour_fill_in(ctx, Asked::Name);
                }
                if description {
                    self.tour_fill_in(ctx, Asked::Description);
                }
            }
            _ => return,
        }
        self.dirty = true;
        ctx.request_repaint();
    }

    /// Adds a length variable, as Add a variable does.
    fn tour_add_variable(&mut self) {
        let kind = variables::Kind::Length;
        self.doc.variables.push(variables::Variable {
            name: variables::new_name(&self.doc.all_variables(), kind),
            value: kind.new_value(),
            formula: None,
        });
    }

    /// The name of the variable the tour is about: the last one, a length; a new one
    /// if it isn't one, or was deleted.
    fn tour_variable(&mut self) -> String {
        let is_length = |v: &variables::Variable| {
            v.formula.is_none() && v.value.kind() == variables::Kind::Length
        };
        if !self.doc.variables.last().is_some_and(is_length) {
            self.tour_add_variable();
        }
        (self.doc.variables.last()).map_or_else(String::new, |v| v.name.clone())
    }

    /// The layer the tour is about: the selected one, as one just added is; a new shape
    /// if none is, or it can't be moved.
    fn tour_layer(&mut self, ctx: &egui::Context) -> u64 {
        let usable = |l: &&Layer| !l.locked && !crate::document::background::is_fixed(l);
        let selected = self.selected.and_then(|id| self.doc.layer(id));
        if let Some(layer) = selected.filter(usable) {
            return layer.id;
        }
        self.add_shape(ctx, ShapeKind::Ellipse);
        self.selected.unwrap_or_default()
    }

    /// Links the layer's size to the variable, its proportions kept.
    fn tour_link(&mut self, ctx: &egui::Context) {
        let name = self.tour_variable();
        let id = self.tour_layer(ctx);
        let vars = self.doc.all_variables();
        let Some(layer) = self.doc.layer_mut(id) else {
            return;
        };
        let size = match layer.shape.as_deref() {
            Some(s) => s.geometry_size(),
            None => [0, 1].map(|a| layer.size_px[a] as f32 * layer.transform.scale[a]),
        };
        let fields = [variables::Field::Width, variables::Field::Height];
        let before = fields.map(|f| layer.bindings.get(&f).cloned());
        layer.bindings.insert(variables::Field::Width, name);
        variables::link_aspect(&mut layer.bindings, before, size, &vars);
    }

    /// Puts the layer on the template's hole nearest to it, its position linked to it as
    /// **Link** does.
    fn tour_place(&mut self, ctx: &egui::Context) {
        let id = self.tour_layer(ctx);
        let Some(at) = self.doc.layer(id).map(|l| l.transform.center) else {
            return;
        };
        let holes: Vec<&String> = (self.template.iter().flat_map(|t| &t.elements))
            .filter(|e| e.kind == crate::template::ElementKind::Holes)
            .flat_map(|e| e.points.iter().map(|(id, _)| id))
            .collect();
        let far = |p: &P2| (p[0] - at[0]).hypot(p[1] - at[1]);
        let nearest = (self.doc.template_points.iter())
            .filter(|(id, _)| holes.contains(&id))
            .min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)))
            .cloned();
        let Some((hole, center)) = nearest else {
            return;
        };
        let [x, y] = variables::point_names(&hole);
        if let Some(layer) = self.doc.layer_mut(id) {
            layer.transform.center = center;
            layer.bindings.insert(variables::Field::X, x);
            layer.bindings.insert(variables::Field::Y, y);
        }
    }

    /// A new step's baseline, and on to the next step once its goal is done. While it
    /// waits, it looks again every so often: what it waits for (a value typed, a field
    /// left) may come with no frame after it.
    fn tour_progress(&mut self, ctx: &egui::Context) {
        let Some(running) = self.tour else {
            self.tour_baseline = None;
            return;
        };
        self.tour_begin_step(running);
        let Some(goal) = running.goal() else {
            return;
        };
        let done = self.tour_goal_done(ctx, goal);
        // Come back to with Back, its goal met already: shown until that changes (or its
        // button is clicked), not passed by at once.
        if running.held() {
            if !done && let Some(running) = &mut self.tour {
                running.release();
            }
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }
        if done {
            // A field the task was typed in (the template's description, met as it is
            // typed) is left: the keys aren't typed in it during the next step.
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            if let Some(running) = &mut self.tour {
                running.advance();
                let running = *running;
                // The next step's baseline now, before anything changes.
                self.tour_begin_step(running);
            }
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The baseline of `running`'s step, once, when it begins.
    fn tour_begin_step(&mut self, running: Running) {
        let at = (running.tour(), running.step());
        if self.tour_baseline.as_ref().is_none_or(|b| b.at != at) {
            self.tour_baseline = Some(Baseline::new(at, &self.doc));
            self.tour_exported_pdf = false;
        }
    }

    /// The tour's card, once the window's parts are drawn. It goes on once its step is
    /// done, and ends when the editor shown isn't its step's (once a step done has
    /// switched editors, as New template does). The artwork tour starts the first time it
    /// can, in the artwork editor.
    pub(super) fn tour_frame(&mut self, ctx: &egui::Context) {
        let shown = self.editor_shown();
        if self.tour.is_none()
            && shown == Editor::Artwork
            && !self.tours_seen.has(Tour::Artwork)
            && self.tour_can_start(ctx)
        {
            self.start_tour();
        }
        self.tour_progress(ctx);
        if self.tour.is_some_and(|t| t.editor() != Some(shown)) {
            self.tour = None;
        }
        let situation = Situation {
            hidden: self.tour_hidden(ctx),
            // While Detect shapes runs, its progress window in the middle of the window.
            instead: self.detecting().then_some(tour::Anchor::Canvas),
        };
        let Some(running) = &mut self.tour else {
            return;
        };
        let (step, goal, skip_does) = (running.step(), running.goal(), running.skip_does());
        match tour::show(ctx, running, &situation) {
            Outcome::Going => {}
            Outcome::Over => self.tour = None,
            Outcome::TakeTemplateTour => self.take_tour(Running::new(Tour::Template)),
            Outcome::FillIn(asked) => self.tour_fill_in(ctx, asked),
        }
        // A step waiting for a window to be closed, skipped: the window is closed, as its
        // task asked.
        // Any other task the app can do is done in the user's place.
        if self.tour.is_some_and(|t| t.step() > step) {
            if let Some(goal) = skip_does {
                self.tour_do(ctx, goal);
                // Its template missing, there is no project to go on with.
                if goal == Goal::Template && self.no_project {
                    self.tour = None;
                }
            }
            match goal {
                Some(Goal::TemplateManagerClosed) => self.close_template_manager(),
                Some(Goal::PluginManagerClosed) => self.plugin_manager = None,
                _ => {}
            }
        }
        // One about a question, left with Skip or Back: it ends unanswered.
        if matches!(goal, Some(Goal::PerspectiveAnswered | Goal::TiltAnswered))
            && self.tour.is_some_and(|t| t.step() != step)
        {
            self.drop_reference_questions();
        }
    }
}
