//! Help > Guided tour, and the tours taken by themselves the first time each editor
//! shows (see `ui::tour`).

use super::*;
use crate::document::variables::use_count;
use crate::ui::tour::{self, Goal, Running, Tour};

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

impl ArtworkApp {
    /// The tour of the editor shown: the template editor's while a template is edited.
    fn tour_shown(&self) -> Tour {
        if self.editing.is_some() {
            Tour::Template
        } else {
            Tour::Artwork
        }
    }

    /// Help > Guided tour: the tour of the editor shown, from its first step.
    pub(super) fn start_tour(&mut self) {
        let shown = self.tour_shown();
        self.tours_seen.set(shown);
        self.tour = Some(Running::new(shown));
    }

    /// The templates the lists offer (the Template panel, the template manager, the
    /// question asked before deleting one): only the tour's template while the artwork
    /// editor's tour is taken (all of them when it isn't installed), the others otherwise.
    /// A project using it still finds it, in [Self::templates].
    pub(super) fn listed_templates(&self) -> Vec<TemplateEntry> {
        let touring = self.tour.is_some_and(|t| t.tour() == Tour::Artwork);
        let has = self.templates.iter().any(tour::is_tour_template);
        (self.templates.iter())
            .filter(|t| match (touring && has, tour::is_tour_template(t)) {
                (true, tour_template) => tour_template,
                (false, tour_template) => !tour_template,
            })
            .cloned()
            .collect()
    }

    /// A window of the app's is open (Export, Print, Preferences, a manager, the
    /// built-in file browser...): the tour steps aside meanwhile, as for a dialog.
    fn tour_hidden(&self, ctx: &egui::Context) -> bool {
        self.export_open
            || self.print_open
            || self.preferences.is_some()
            || self.template_manager.is_some()
            || self.plugin_manager.is_some()
            || self.shortcuts_editor.is_some()
            || self.browser.is_open()
            || ctx.memory(|m| m.top_modal_layer()).is_some()
    }

    /// The tour's step is about an entry of the File menu: the menu is kept open, but
    /// while the tour steps aside (that entry's window is open).
    pub(super) fn tour_opens_file_menu(&self, ctx: &egui::Context) -> bool {
        self.tour.and_then(|t| t.menu_entry()).is_some() && !self.tour_hidden(ctx)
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
        match goal {
            Goal::Template => doc.template.as_deref() == Some(tour::TEMPLATE_ID),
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
        if self.tour_goal_done(ctx, goal) {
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

    /// The tour's card, once the window's parts are drawn. The tour of an editor no longer
    /// shown ends; the tour of the one shown starts the first time it can.
    pub(super) fn tour_frame(&mut self, ctx: &egui::Context) {
        let shown = self.tour_shown();
        if self.tour.is_some_and(|t| t.tour() != shown) {
            self.tour = None;
        }
        if self.tour.is_none() && !self.tours_seen.has(shown) && self.tour_can_start(ctx) {
            self.start_tour();
        }
        self.tour_progress(ctx);
        let hidden = self.tour_hidden(ctx);
        if let Some(running) = &mut self.tour
            && !tour::show(ctx, running, hidden)
        {
            self.tour = None;
        }
    }
}
