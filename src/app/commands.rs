//! The menu bar, keyboard shortcuts and the commands they run.

use super::assistant::SAVE_PICTURE_TOAST;
use super::*;

/// The key of the toast saying new plugin versions were found.
const PLUGIN_UPDATES_TOAST: &str = "plugin_updates";
/// The key of the toast saying a newer version of the app is out.
const APP_UPDATE_TOAST: &str = "app_update";

use crate::template::archive::ImportedMarker;
use crate::template::upload::{self, Pushed, Target};
use crate::ui::tour::{self, Anchor};

/// Opens the menu of the menu bar's button `button`, if it isn't: for the tour's step about
/// one of its entries. It shows from the next frame.
/// The entries of the Tools menu the tour's steps are about: in Templates, but
/// Manage plugins, in Plugins.
fn in_tools(command: Command) -> bool {
    matches!(
        command,
        Command::ManageTemplates | Command::NewTemplate | Command::ManagePlugins
    )
}

fn keep_menu_open(ctx: &egui::Context, button: &egui::Response) {
    let id = egui::Popup::default_response_id(button);
    if !egui::Popup::is_id_open(ctx, id) {
        egui::Popup::open_id(ctx, id);
    }
}

/// Opens the submenu of `button`, an entry of the menu `ui` draws: for the tour's step
/// about one of its entries. It shows from the next frame.
fn keep_submenu_open(ui: &egui::Ui, button: &egui::Response) {
    use egui::containers::menu::{MenuState, SubMenu};
    let id = SubMenu::id_from_widget_id(button.id);
    // Marked shown too: egui drops an open item whose submenu looks closed for a frame
    // (as when another submenu of the menu was open on the step before).
    MenuState::mark_shown(ui.ctx(), id);
    MenuState::from_ui(ui, |state, _| state.open_item = Some(id));
}

impl ArtworkApp {
    /// Project, Edit and View menus.
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            let project = ui.menu_button(tr!("MENU_PROJECT"), |ui| {
                let ctx = ui.ctx().clone();
                let keys = self.shortcuts.texts(&ctx);
                // While a template is edited, only Save (it) and Quit; Save only when the
                // template check finds no errors.
                let editing = self.editing.is_some();
                let start = self.on_start_screen();
                let check_fails = editing && self.edited_check_fails();
                let item = |ui: &mut egui::Ui, label: &str, c: Command| {
                    let can = (!editing || Self::works_while_editing(c))
                        && (!start || Self::works_without_project(c));
                    ui.add_enabled(can, menu_entry(label, keys.get(&c)))
                        .clicked()
                };
                let new = menu_entry(tr!("NEW_PROJECT"), keys.get(&Command::NewProject));
                let new = ui.add_enabled(!editing, new);
                let entry = Anchor::MenuEntry(Command::NewProject);
                tour::mark_on(&ctx, entry, new.rect, ui.layer_id());
                if new.clicked() {
                    self.run_command(&ctx, Command::NewProject);
                }
                if item(ui, tr!("OPEN_PROJECT"), Command::OpenProject) {
                    self.leave(&ctx, Leave::Open);
                }
                ui.add_enabled_ui(!editing && !self.recent.paths().is_empty(), |ui| {
                    ui.menu_button(tr!("MENU_OPEN_RECENT"), |ui| self.recent_menu(ui));
                });
                let save = ui.add_enabled(
                    !check_fails && !start,
                    menu_entry(tr!("SAVE"), keys.get(&Command::Save)),
                );
                let save = if check_fails {
                    save.on_disabled_hover_text(tr!("TEMPLATE_SAVE_CHECK_FAILS"))
                } else {
                    save
                };
                tour::mark_on(
                    &ctx,
                    Anchor::MenuEntry(Command::Save),
                    save.rect,
                    ui.layer_id(),
                );
                if save.clicked() {
                    self.run_command(&ctx, Command::Save);
                }
                if item(ui, tr!("SAVE_PROJECT_AS"), Command::SaveAs) {
                    self.save_project(&ctx, true);
                }
                if item(ui, tr!("CLOSE_PROJECT"), Command::CloseProject) {
                    self.leave(&ctx, Leave::CloseProject);
                }
                ui.separator();
                // While a template is edited, Export... exports it as a zip.
                let export = if editing {
                    tr!("EXPORT_TEMPLATE")
                } else {
                    tr!("EXPORT")
                };
                // Nor exported, as it can't be saved, while the check finds errors.
                let export = ui.add_enabled(
                    !check_fails && !start,
                    menu_entry(export, keys.get(&Command::Export)),
                );
                let export = if check_fails {
                    export.on_disabled_hover_text(tr!("TEMPLATE_EXPORT_CHECK_FAILS"))
                } else {
                    export
                };
                let entry = Anchor::MenuEntry(Command::Export);
                tour::mark_on(&ctx, entry, export.rect, ui.layer_id());
                if export.clicked() {
                    self.run_command(&ctx, Command::Export);
                }
                if item(ui, tr!("PRINT"), Command::Print) {
                    self.open_print();
                }
                ui.separator();
                if item(ui, tr!("QUIT"), Command::Quit) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            // The tour's step about one of its entries keeps it open.
            let tour_entry = self.tour_menu_entry(ui.ctx());
            if tour_entry.is_some_and(|c| !in_tools(c)) {
                keep_menu_open(ui.ctx(), &project.response);
            }
            ui.menu_button(tr!("MENU_EDIT"), |ui| {
                let ctx = ui.ctx().clone();
                let keys = self.shortcuts.texts(&ctx);
                let undo = menu_entry(tr!("UNDO"), keys.get(&Command::Undo));
                if ui.add_enabled(self.history.can_undo(), undo).clicked() {
                    self.undo();
                }
                let redo = menu_entry(tr!("REDO"), keys.get(&Command::Redo));
                if ui.add_enabled(self.history.can_redo(), redo).clicked() {
                    self.redo();
                }
                ui.separator();
                let has = self.selected.is_some();
                let entry =
                    |key: &'static str, c: Command| menu_entry(translate(key), keys.get(&c));
                if ui
                    .add_enabled(has, entry(tr_noop!("CUT_LAYER"), Command::Cut))
                    .clicked()
                {
                    self.edit(&ctx, Edit::Cut);
                }
                if ui
                    .add_enabled(has, entry(tr_noop!("COPY_LAYER"), Command::Copy))
                    .clicked()
                {
                    self.edit(&ctx, Edit::Copy);
                }
                let paste = entry(tr_noop!("PASTE_LAYER"), Command::Paste);
                if ui
                    .add_enabled(
                        self.clipboard.has_content() && !self.on_start_screen(),
                        paste,
                    )
                    .clicked()
                {
                    self.edit(&ctx, Edit::Paste);
                }
                // Not in the template editor, whose layers have no effects.
                if self.editing.is_none() {
                    ui.separator();
                    let copy = entry(tr_noop!("COPY_EFFECTS"), Command::CopyEffects);
                    if ui.add_enabled(self.has_effects(), copy).clicked() {
                        self.edit(&ctx, Edit::CopyEffects);
                    }
                    let paste = entry(tr_noop!("PASTE_EFFECTS"), Command::PasteEffects);
                    if ui.add_enabled(self.can_paste_effects(), paste).clicked() {
                        self.edit(&ctx, Edit::PasteEffects);
                    }
                    ui.separator();
                }
                let duplicate = entry(tr_noop!("DUPLICATE_LAYER"), Command::Duplicate);
                if ui.add_enabled(has, duplicate).clicked() {
                    self.dirty |= layers::duplicate(&mut self.doc, &mut self.selected);
                }
                let rename = entry(tr_noop!("RENAME_LAYER"), Command::Rename);
                // The template's reference has no row in the list to type its name in.
                let listed = self
                    .selected
                    .is_some_and(|id| !crate::template::edit::is_reference(&self.doc, id));
                if ui.add_enabled(has && listed, rename).clicked() {
                    self.layers_panel.rename(self.selected);
                }
                if ui
                    .add_enabled(has, entry(tr_noop!("DELETE_LAYER"), Command::Delete))
                    .clicked()
                {
                    self.dirty |= layers::delete(&mut self.doc, &mut self.selected);
                }
                ui.separator();
                let c = Command::Preferences;
                if ui.add(menu_entry(c.label(), keys.get(&c))).clicked() {
                    self.open_preferences();
                }
            });
            // No panel is shown on the start screen.
            ui.add_enabled_ui(!self.on_start_screen(), |ui| {
                ui.menu_button(tr!("MENU_VIEW"), |ui| {
                    ui.menu_button(tr!("MENU_PANELS"), |ui| self.panels_menu(ui));
                });
            });
            let tools = ui.menu_button(tr!("MENU_TOOLS"), |ui| {
                // Not in the template editor: none of their entries works there (its own
                // panels have Delete and Compare).
                if self.editing.is_none() {
                    let templates = ui.menu_button(tr!("MENU_TEMPLATES"), |ui| {
                        let keys = self.shortcuts.texts(ui.ctx());
                        // Not while an import waits for the user's choice, nor under the
                        // template manager.
                        let free = self.can_start_template_editing();
                        for (command, can) in [
                            (Command::ManageTemplates, true),
                            (Command::NewTemplate, free),
                            (
                                Command::EditTemplate,
                                free && self.current_entry().is_some(),
                            ),
                            (Command::DeleteTemplate, self.template_to_delete().is_some()),
                        ] {
                            let entry = menu_entry(command.label(), keys.get(&command));
                            let entry = ui.add_enabled(can, entry);
                            let anchor = Anchor::MenuEntry(command);
                            tour::mark_on(ui.ctx(), anchor, entry.rect, ui.layer_id());
                            if entry.clicked() {
                                self.run_command(ui.ctx(), command);
                                ui.close();
                            }
                        }
                    });
                    // The tour's steps about an entry of a submenu keep it open.
                    let plugins_entry = tour_entry == Some(Command::ManagePlugins);
                    if tour_entry.is_some_and(in_tools) && !plugins_entry {
                        keep_submenu_open(ui, &templates.response);
                    }
                    let plugins = ui.menu_button(tr!("MENU_PLUGINS"), |ui| {
                        let keys = self.shortcuts.texts(ui.ctx());
                        let c = Command::ManagePlugins;
                        let entry = ui.add(menu_entry(c.label(), keys.get(&c)));
                        tour::mark_on(ui.ctx(), Anchor::MenuEntry(c), entry.rect, ui.layer_id());
                        if entry.clicked() {
                            self.run_command(ui.ctx(), c);
                            ui.close();
                        }
                    });
                    if plugins_entry {
                        keep_submenu_open(ui, &plugins.response);
                    }
                    ui.separator();
                }
                let keys = self.shortcuts.texts(ui.ctx());
                let c = Command::PictureLibrary;
                if ui.add(menu_entry(c.label(), keys.get(&c))).clicked() {
                    self.run_command(ui.ctx(), c);
                    ui.close();
                }
            });
            if tour_entry.is_some_and(in_tools) {
                keep_menu_open(ui.ctx(), &tools.response);
            }
            ui.menu_button(tr!("MENU_HELP"), |ui| {
                let keys = self.shortcuts.texts(ui.ctx());
                let entry = menu_entry(tr!("MENU_ABOUT"), keys.get(&Command::About));
                if ui.add(entry).clicked() {
                    self.about = true;
                }
                let entry = menu_entry(tr!("MENU_TOUR"), keys.get(&Command::Tour));
                if ui.add(entry).clicked() {
                    self.run_command(ui.ctx(), Command::Tour);
                    ui.close();
                }
            });
        });
    }

    /// View > Panels: each panel shown or hidden, but for the fixed one, and the
    /// default layout.
    pub(super) fn panels_menu(&mut self, ui: &mut egui::Ui) {
        for id in PanelId::ALL {
            if id.is_fixed() || self.hidden_panels().contains(&id) {
                continue;
            }
            let mut open = self.panels.is_open(id);
            let mut shown = ui.checkbox(&mut open, id.title());
            if id == PanelId::Assistant
                && let Some(key) = self.shortcuts.text(ui.ctx(), Command::Assistant)
            {
                shown = shown.on_hover_text(key);
            }
            if shown.changed() {
                self.panels.set_open(id, open);
            }
        }
        ui.separator();
        if ui.button(tr!("RESET_PANEL_LAYOUT")).clicked() {
            self.panels.reset();
            ui.close();
        }
    }

    /// Keyboard shortcuts. Only the Project ones work while a text field has focus. Off
    /// while the Keyboard shortcuts window is open, which takes the keys.
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.shortcuts_editor.is_some() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        for command in self.shortcuts.pressed(ctx, typing) {
            if self.picture_library.is_some() {
                self.picture_library_command(ctx, command);
            } else {
                self.run_command(ctx, command);
            }
        }
        // Nothing to act on while the template opened is read, or a question locks it.
        // Nor while no project is open, its template is chosen or templates are compared.
        if typing || self.app_locked() || self.on_start_screen() || self.project_locked() {
            return;
        }
        // Nor behind the picture library's window.
        if self.picture_library.is_some() {
            return;
        }
        // egui turns Ctrl+X, C and V (and their Windows alternatives) into events.
        let edits: Vec<_> = ctx.input_mut(|i| {
            let mut edits = Vec::new();
            i.events.retain(|e| {
                match e {
                    egui::Event::Cut => edits.push((Edit::Cut, None)),
                    egui::Event::Copy => edits.push((Edit::Copy, None)),
                    egui::Event::Paste(text) => edits.push((Edit::Paste, Some(text.clone()))),
                    _ => return true,
                }
                false
            });
            edits
        });
        for (edit, text) in edits {
            match text {
                Some(text) => self.paste(&text),
                None => self.edit(ctx, edit),
            }
        }
        // The arrow keys nudge; they cannot be changed.
        let arrows = ctx.input(|i| {
            let Some(step) = crate::ui::shortcuts::nudge_step(i.modifiers) else {
                return [0.0, 0.0];
            };
            let mut d = [0.0f32, 0.0];
            for (key, v) in [
                (Key::ArrowLeft, [-step, 0.0]),
                (Key::ArrowRight, [step, 0.0]),
                (Key::ArrowUp, [0.0, -step]),
                (Key::ArrowDown, [0.0, step]),
            ] {
                if i.key_pressed(key) {
                    d = [d[0] + v[0], d[1] + v[1]];
                }
            }
            d
        });
        // While Detect shapes asks which fit to use, they move the shape asked about.
        if arrows != [0.0, 0.0] && self.nudge_detect_choice(arrows) {
            ctx.request_repaint();
            return;
        }
        // The layer list clicked last: Up and Down select the row above or below.
        let mut arrows = arrows;
        if self.layers_panel.list_focused && !self.point_picked() && arrows[1] != 0.0 {
            if layers::step_selection(&self.doc, &mut self.selected, arrows[1] > 0.0) {
                self.layers_panel.scroll_to_selected = true;
                // As a click on the row: its element brought into view.
                if let Some(id) = self.selected {
                    self.reveal_element(id);
                }
            }
            arrows[1] = 0.0;
        }
        if arrows != [0.0, 0.0] {
            self.dirty |= if self.point_picked() {
                points::nudge_selected(&self.canvas.points, &mut self.doc, arrows)
            } else {
                // A position linked to a variable stays where its formula puts it.
                let linked = layers::linked_axes(&self.doc, self.selected);
                let d = [0, 1].map(|k| if linked[k] { 0.0 } else { arrows[k] });
                d != [0.0, 0.0] && layers::nudge(&mut self.doc, self.selected, d)
            };
        }
    }

    /// While a shape's points are edited, Delete and the arrow keys act on the point or
    /// the segment picked last (Delete leaves a segment as it is).
    pub(super) fn point_picked(&self) -> bool {
        self.canvas
            .points
            .as_ref()
            .is_some_and(|e| e.selected.is_some() || e.segment.is_some())
    }

    /// The template has shapes with a center to snap to: closed ones.
    pub(super) fn has_centers(&self) -> bool {
        self.template
            .as_ref()
            .is_some_and(|t| t.elements.iter().any(|e| !e.centers.is_empty()))
    }

    /// The command does something while a template is edited.
    pub(super) fn works_while_editing(command: Command) -> bool {
        !matches!(
            command,
            Command::NewProject
                | Command::OpenProject
                | Command::SaveAs
                | Command::CloseProject
                | Command::Print
                | Command::AddImages
                | Command::AddText
                | Command::AddCanvas
                | Command::AddBackground
                | Command::Group
                | Command::Ungroup
                | Command::Clip
                | Command::CopyEffects
                | Command::PasteEffects
                | Command::ShowTemplate
                | Command::PreviewCuts
                | Command::PreviewBleed
                | Command::PreviewSafeArea
                | Command::SnapToCenters
                | Command::Assistant
                | Command::NewTemplate
                | Command::ImportTemplate
                | Command::ManageTemplates
                | Command::EditTemplate
                | Command::ExportTemplate
                | Command::PencilTool
                | Command::BrushTool
                | Command::EraserTool
                | Command::EyedropperTool
                | Command::ClearPaint
        )
    }

    /// Does what a shortcut's command does.
    pub(super) fn run_command(&mut self, ctx: &egui::Context, command: Command) {
        // While the template opened is read, nothing but Quit: what is shown meanwhile is
        // replaced once it is read. Nor while a question locks the app (see
        // [Self::app_locked]).
        if self.app_locked() && command != Command::Quit {
            return;
        }
        // While templates are compared, only what moves the view. So too while the assistant
        // works, but for its panel.
        let working = self.assistant_running();
        if (self.comparing_templates() || working)
            && !matches!(
                command,
                Command::ZoomIn
                    | Command::ZoomOut
                    | Command::FitPage
                    | Command::RealSize
                    | Command::Quit
            )
            // The library only shows: adding to the artwork is off in it.
            && !(working && matches!(command, Command::Assistant | Command::PictureLibrary))
        {
            return;
        }
        // While a project's template is chosen, only what its window offers.
        if self.choosing_template() && !matches!(command, Command::ImportTemplate | Command::Quit) {
            return;
        }
        if self.on_start_screen() && !Self::works_without_project(command) {
            return;
        }
        // While a template is edited: Save saves it; the commands about the project, its
        // template, images, texts and paint do nothing.
        if self.editing.is_some() {
            // Not saved while the template check finds errors (Project > Save is disabled):
            // said, with what is wrong in sight.
            if command == Command::Save {
                if self.edited_check_fails() {
                    self.toasts.push(Toast::new(
                        "template_not_saved",
                        Intent::Error,
                        tr!("TEMPLATE_NOT_SAVED"),
                        tr!("TEMPLATE_SAVE_CHECK_FAILS"),
                    ));
                } else {
                    self.save_template_edit();
                }
                return;
            }
            if matches!(command, Command::Export | Command::ExportTemplate) {
                self.export_edited_template(ctx);
                return;
            }
            if !Self::works_while_editing(command) {
                return;
            }
        }
        // New template from the template manager's shortcut: as its button, it closes the
        // window first.
        if command == Command::NewTemplate && self.template_manager.is_some() {
            self.close_template_manager();
        }
        // While an import waits for the user's choice, or the template manager is open, no
        // template is made or edited.
        if !self.can_start_template_editing()
            && matches!(command, Command::NewTemplate | Command::EditTemplate)
        {
            return;
        }
        match command {
            Command::NewProject => self.leave(ctx, Leave::New),
            Command::OpenProject => self.leave(ctx, Leave::Open),
            Command::Save => self.save_project(ctx, false),
            Command::SaveAs => self.save_project(ctx, true),
            Command::CloseProject => self.leave(ctx, Leave::CloseProject),
            Command::Export => self.open_export(),
            Command::Print => self.open_print(),
            // The app's window, also from a panel's own window.
            Command::Quit => {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close)
            }
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::Duplicate => {
                self.dirty |= layers::duplicate(&mut self.doc, &mut self.selected);
            }
            Command::CopyEffects => self.edit(ctx, Edit::CopyEffects),
            Command::PasteEffects => self.edit(ctx, Edit::PasteEffects),
            Command::Rename => self.layers_panel.rename(self.selected),
            Command::Delete if self.skip_detect_choice() => ctx.request_repaint(),
            Command::Delete => {
                self.dirty |= if self.point_picked() {
                    points::delete_selected(&mut self.canvas.points, &mut self.doc)
                } else {
                    layers::delete(&mut self.doc, &mut self.selected)
                };
            }
            Command::AddImages => self.pick_images(ctx),
            Command::AddText => self.add_text(ctx),
            Command::AddShape => self.add_shape(ctx, self.layers_panel.shape_kind),
            Command::AddCanvas => self.add_canvas(ctx, self.layers_panel.canvas_kind),
            Command::AddBackground => self.add_background(),
            Command::Group => self.dirty |= layers::group(&mut self.doc, &mut self.selected),
            Command::Ungroup => {
                self.dirty |= layers::ungroup(&mut self.doc, &mut self.selected);
            }
            Command::Clip => self.dirty |= layers::toggle_clip(&mut self.doc, self.selected),
            Command::ZoomIn => self.canvas.zoom_centered(ZOOM_STEP),
            Command::ZoomOut => self.canvas.zoom_centered(1.0 / ZOOM_STEP),
            Command::FitPage => self.canvas.fit_pending = true,
            Command::RealSize => self.canvas.set_zoom(REAL_SIZE_ZOOM),
            Command::ShowTemplate => self.canvas.show_template ^= true,
            Command::PreviewCuts => self.canvas.preview_cuts ^= true,
            Command::PreviewBleed => self.canvas.preview_bleed ^= true,
            Command::PreviewSafeArea => self.canvas.preview_safe_area ^= true,
            Command::SnapToCenters => {
                if self.has_centers() {
                    self.canvas.snap_to_centers ^= true;
                }
            }
            Command::SnapToEdges => self.canvas.snap_to_edges ^= true,
            Command::SnapToGuides => self.canvas.snap_to_guides ^= true,
            Command::SnapToItems => self.canvas.snap_to_items ^= true,
            Command::ShowRulers => self.canvas.show_rulers ^= true,
            Command::ShowGuides => self.canvas.show_guides ^= true,
            Command::LockGuides => self.canvas.lock_guides ^= true,
            Command::ClearGuides => self.dirty |= canvas::clear_guides(&mut self.doc),
            Command::Assistant => self.show_assistant = true,
            Command::KeyboardShortcuts => self.open_shortcuts(),
            Command::Preferences => self.open_preferences(),
            Command::NewTemplate => self.new_template(),
            Command::ImportTemplate => self.pick_template_archive(ctx),
            Command::EditTemplate => self.edit_template(),
            Command::ExportTemplate => self.ask_export_template(ctx),
            Command::DeleteTemplate => self.ask_delete_template(),
            Command::OpenTemplateFolder => self.open_template_folder(),
            Command::CompareTemplateSource => self.toggle_source_compare(),
            Command::ChooseReference => self.pick_template_reference(ctx),
            Command::ScaleReference => self.scale_template_reference(),
            Command::DetectShapes => self.detect_template_shapes(ctx),
            Command::ImportShapes => self.pick_template_shapes(ctx),
            Command::About => self.about = true,
            Command::Tour => self.start_tour(),
            Command::SelectTool => {
                self.canvas.brushes.tool = None;
                self.canvas.eyedropper = false;
                // As the template editor's Select button: stops setting the scale.
                self.canvas.measure = None;
            }
            Command::EyedropperTool => self.canvas.eyedropper = true,
            Command::ClearPaint => self.dirty |= canvas::clear_paint(&mut self.doc, self.selected),
            // Already open: it stays as it is, with its download going on, and shows again
            // after a comparison.
            Command::ManageTemplates if self.template_manager.is_some() => {
                self.template_compare = None;
            }
            Command::ManageTemplates => {
                // Listed again: templates may have been added or removed outside the app.
                self.rescan_templates();
                let mut manager = crate::ui::template_manager::Manager::new(&self.templates);
                // A download started before it was closed is shown again.
                if let Some(job) = self.template_download.take() {
                    manager.resume_download(job);
                }
                self.template_manager = Some(manager);
            }
            Command::PictureLibrary => self.open_picture_library(ctx),
            Command::ManagePlugins => {
                let mut manager = crate::ui::plugins::Manager::new(None);
                // The guided tour opens it to present the plugins to install.
                if self.tour_goal() == Some(tour::Goal::PluginManagerOpen) {
                    manager.open_available();
                }
                self.plugin_manager = Some(manager);
            }
            // Only while a canvas is selected, to paint in.
            Command::PencilTool | Command::BrushTool | Command::EraserTool => {
                if canvas::can_paint(&self.doc, self.selected) {
                    self.canvas.eyedropper = false;
                    self.canvas.brushes.tool = canvas::TOOLS
                        .iter()
                        .find(|(c, _)| *c == command)
                        .and_then(|(_, t)| *t);
                }
            }
            // Handled as clipboard events and arrow keys.
            Command::Cut | Command::Copy | Command::Paste | Command::Nudge => {}
        }
    }

    pub(super) fn open_shortcuts(&mut self) {
        self.shortcuts_editor = Some(crate::ui::shortcuts::Editor::new(&self.shortcuts));
    }

    /// Opens the plugin manager at the start when Python plugins wait to be allowed,
    /// after the recovery questions.
    pub(super) fn offer_plugins(&mut self) {
        if self.plugins_offered
            || !self.orphans.is_empty()
            || self.confirm_leave.is_some()
            || self.leave_after_save.is_some()
        {
            return;
        }
        self.plugins_offered = true;
        if !crate::render::effects::registry().pending().is_empty() {
            self.plugin_manager = Some(crate::ui::plugins::Manager::new(None));
        }
    }

    /// New plugin versions found at startup: a toast says so, its Review opening the
    /// plugin manager on its Installed tab, the new versions highlighted. A plugin manager
    /// already open just shows them. Waits for `offer_plugins`, which may open one.
    pub(super) fn plugin_updates(&mut self, ctx: &egui::Context) {
        let Some(check) = &self.plugin_check else {
            return;
        };
        if !check.is_finished() || !self.plugins_offered {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        let check = self.plugin_check.take().unwrap();
        let (catalog, n) = check.join().unwrap_or_default();
        if n == 0 {
            return;
        }
        if let Some(manager) = &mut self.plugin_manager {
            manager.set_catalog(catalog);
            return;
        }
        self.plugin_updates = Some((catalog, n));
        let text = tr_n!("PLUGIN_UPDATES_TEXT", n);
        let title = tr!("PLUGIN_UPDATES_TITLE");
        let toast = Toast::new(PLUGIN_UPDATES_TOAST, Intent::Info, title, &text);
        self.toasts.push(toast.action(tr!("REVIEW_PLUGIN_UPDATES")));
    }

    /// A newer version of the app found at startup: a toast says so, its Download button
    /// opening the download page.
    pub(super) fn app_update(&mut self, ctx: &egui::Context) {
        let Some(check) = &self.version_check else {
            return;
        };
        if !check.is_finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
            return;
        }
        let check = self.version_check.take().unwrap();
        if let Some(version) = check.join().ok().flatten() {
            let text = tr!("APP_UPDATE_TEXT", version = version);
            let toast = Toast::new(
                APP_UPDATE_TOAST,
                Intent::Info,
                tr!("APP_UPDATE_TITLE"),
                &text,
            );
            self.toasts.push(toast.action(tr!("DOWNLOAD_APP_UPDATE")));
        }
    }

    /// The toasts, their bottom right corner at `corner`, and what their buttons do.
    pub(super) fn toasts(&mut self, ctx: &egui::Context, corner: egui::Pos2) {
        for (key, _) in self.toasts.show(ctx, corner) {
            if key == APP_UPDATE_TOAST {
                ctx.open_url(egui::OpenUrl::new_tab(version_check::DOWNLOAD_PAGE));
            }
            if key == template_version::TOAST {
                self.review_template_version();
            }
            if key == SAVE_PICTURE_TOAST {
                self.pick_picture_file(ctx);
            }
            if key == PLUGIN_UPDATES_TOAST
                && let Some((catalog, _)) = self.plugin_updates.take()
            {
                // One opened since keeps what it is doing.
                match &mut self.plugin_manager {
                    Some(manager) => manager.set_catalog(catalog),
                    None => {
                        let manager = crate::ui::plugins::Manager::new(Some(catalog));
                        self.plugin_manager = Some(manager);
                    }
                }
            }
        }
        if !self.toasts.is_up(PLUGIN_UPDATES_TOAST) {
            self.plugin_updates = None;
        }
        self.forget_unsaved_picture();
    }

    /// The plugin manager, while open.
    pub(super) fn plugins_window(&mut self, ctx: &egui::Context) {
        let Some(manager) = &mut self.plugin_manager else {
            return;
        };
        match manager.show(ctx) {
            crate::ui::plugins::Outcome::Open => {}
            crate::ui::plugins::Outcome::Closed => self.plugin_manager = None,
            crate::ui::plugins::Outcome::Restart => {
                // Closed as by the window's close button: unsaved changes are asked
                // about first, and canceling that cancels the restart.
                self.plugin_manager = None;
                self.restarting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            crate::ui::plugins::Outcome::Error(e) => self.messages.push(e),
        }
    }

    /// The template manager, while open; hidden while a template it imports is asked about
    /// or compared, and while a message or the built-in file browser is shown.
    pub(super) fn templates_window(&mut self, ctx: &egui::Context) {
        // A modal shown after it opened can appear under it: it steps aside for them.
        if self.browser.is_open()
            || self.template_dialog.is_some()
            || self.pending_import.is_some()
            || self.template_compare.is_some()
            || !self.messages.is_empty()
        {
            return;
        }
        // The project it was opened for has a template now (Redo, another project opened).
        if self.choosing_for() == Some(ChoiceFor::OpenProject) && !self.can_choose_template() {
            self.close_template_manager();
        }
        let mut keys = if self.template_manager.is_some() {
            self.controllers.start(ctx);
            self.shortcuts.texts(ctx)
        } else {
            Default::default()
        };
        let Some(manager) = &mut self.template_manager else {
            return;
        };
        manager.import_key = keys.remove(&Command::ImportTemplate);
        manager.new_key = keys.remove(&Command::NewTemplate);
        // Not while choosing one: for a new project, or the one open, which has none.
        manager.in_use = (self.doc.template.clone()).filter(|_| manager.choosing().is_none());
        manager.pushing = self.template_push.as_ref().map(|j| j.name.clone());
        match manager.show(ctx) {
            crate::ui::template_manager::Outcome::Open => {}
            crate::ui::template_manager::Outcome::Closed => self.close_template_manager(),
            crate::ui::template_manager::Outcome::New => {
                self.close_template_manager();
                self.new_template();
            }
            crate::ui::template_manager::Outcome::Edit(id) => {
                // Gone since it was listed (removed in another program): listed again,
                // the window left open.
                if self.installed(&id).is_some() {
                    self.close_template_manager();
                    self.edit_installed(id);
                } else {
                    self.rescan_templates();
                }
            }
            crate::ui::template_manager::Outcome::OpenFolder(id) => {
                if let Some(entry) = self.installed(&id)
                    && let Err(e) = crate::ui::file_dialog::open_folder(&entry.folder)
                {
                    self.messages.push(e);
                }
            }
            crate::ui::template_manager::Outcome::Install(imported) => {
                self.import_downloaded(*imported);
            }
            crate::ui::template_manager::Outcome::Choose(id) => {
                // Gone since it was listed: as for Edit.
                match self.installed(&id).map(TemplateCopy::of) {
                    Some(copy) => self.use_chosen_template(id, copy),
                    None => self.rescan_templates(),
                }
            }
            crate::ui::template_manager::Outcome::ChooseDownloaded(imported) => {
                let copy = TemplateCopy::of_download(&imported);
                self.use_chosen_template(imported.id, copy);
            }
            crate::ui::template_manager::Outcome::Import => self.pick_template_archive(ctx),
            crate::ui::template_manager::Outcome::Export(id) => self.ask_export_installed(ctx, id),
            crate::ui::template_manager::Outcome::Delete(id) => self.ask_delete_installed(id),
            crate::ui::template_manager::Outcome::Compare(id, imported) => {
                self.compare_with_repository(&id, *imported);
            }
            crate::ui::template_manager::Outcome::Push(id) => self.ask_push(id),
            crate::ui::template_manager::Outcome::PushTo {
                folder,
                target,
                id,
                record,
                replace,
            } => self.start_push(&folder, *target, id, (record, replace)),
        }
    }

    /// Closes the template manager. A download going on is finished by the app
    /// (`template_download_done`), but one of a template being chosen: it is canceled with it.
    pub(super) fn close_template_manager(&mut self) {
        self.template_compare = None;
        if let Some(mut manager) = self.template_manager.take()
            && manager.choosing().is_none()
        {
            self.template_download = manager.take_download();
        }
    }

    /// What the template manager is open to choose the template of, if it is.
    pub(super) fn choosing_for(&self) -> Option<ChoiceFor> {
        (self.template_manager.as_ref()).and_then(|m| m.choosing())
    }

    /// Whether the template manager is open to choose a project's template.
    pub(super) fn choosing_template(&self) -> bool {
        self.choosing_for().is_some()
    }

    /// Whether templates are compared on the canvas, the project behind them (not the
    /// template edited with its source, which is edited meanwhile).
    pub(super) fn comparing_templates(&self) -> bool {
        self.editing.is_none()
            && (self.template_compare.is_some()
                || (self.pending_import.as_ref()).is_some_and(|p| p.is_comparing())
                || (self.comparing.is_some() && self.offer().is_some()))
    }

    /// The project can be seen but not changed: its panels, the canvas, shortcuts and files
    /// dropped do nothing to it while a template is chosen, templates are compared or the
    /// assistant works on it.
    pub(super) fn project_locked(&self) -> bool {
        self.choosing_template() || self.comparing_templates() || self.assistant_running()
    }

    /// The Keyboard shortcuts window, while open. OK uses the shortcuts it shows.
    pub(super) fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.shortcuts_editor else {
            return;
        };
        match editor.show(ctx) {
            crate::ui::shortcuts::Outcome::Open => {}
            crate::ui::shortcuts::Outcome::Apply(s) => {
                self.shortcuts = s;
                self.shortcuts_editor = None;
            }
            crate::ui::shortcuts::Outcome::Cancel => self.shortcuts_editor = None,
        }
    }
}

/// What a push of one of the user's templates takes (see [push_plan]).
pub(super) enum PushPlan {
    /// Not pushed: why, the text to show.
    Refused(String),
    /// Pushed at once to its source: that target, as that id.
    Now(Target, String),
    /// Asked first: which of these targets, as the id given (the source's) or else typed
    /// in.
    Ask(Vec<Target>, Option<String>),
}

/// How `entry` is pushed to one of `targets`: refused while it has errors; at once
/// when its source (`imported.json`) matches one target; else asked, among the targets
/// its source matches with its id, or among them all.
pub(super) fn push_plan(entry: &TemplateEntry, targets: &[Target]) -> PushPlan {
    if template::check::has_errors(&entry.problems) {
        let errors: Vec<&str> = (entry.problems.iter())
            .filter(|p| p.severity == template::check::Severity::Error)
            .map(|p| p.text.as_str())
            .collect();
        let text = tr!("TEMPLATE_PUSH_HAS_ERRORS", problems = errors.join("\n"));
        return PushPlan::Refused(text.to_owned());
    }
    let marker = ImportedMarker::read(&entry.folder);
    // A recorded id the repository would refuse is no source: the dialog asks.
    let source =
        (marker.as_ref().and_then(|m| m.source())).filter(|(_, id)| upload::is_valid_id(id));
    if let Some((repository, id)) = source {
        match upload::matching(targets, repository).as_slice() {
            [] => {}
            [one] => return PushPlan::Now((*one).clone(), id.to_owned()),
            several => {
                let several = several.iter().map(|t| (*t).clone()).collect();
                return PushPlan::Ask(several, Some(id.to_owned()));
            }
        }
    }
    PushPlan::Ask(targets.to_vec(), None)
}

/// A push going on: the template's folder name and folder, where it goes and as which
/// id, and whether that becomes its source once pushed.
pub(super) struct PushJob {
    name: String,
    folder: PathBuf,
    target: Target,
    id: String,
    /// The version pushed.
    version: Option<String>,
    record: bool,
    handle: std::thread::JoinHandle<Result<PushResult, String>>,
}

/// How a push ended, when it didn't fail.
enum PushResult {
    Pushed(Pushed),
    /// Not pushed: the repository has this version, the same or a later one, or one that
    /// can't be read (`None`).
    NotOlder(Option<String>),
}

/// The version of `id` that `target` has, when pushing `version` over it is asked about
/// first: the same, a later one, or `Some(None)` when it can't be read. Read now: it may
/// have changed since the template manager opened.
fn replaced_version(target: &Target, id: &str, version: Option<&str>) -> Option<Option<String>> {
    match template::repository::fetch(&target.index_url) {
        Ok(index) => template::repository::not_older(&index, id, version).map(Some),
        Err(e) => {
            log::warn!("{}: {e}", target.index_url);
            let listed = upload::probe(&target.index_url).map(|t| t.templates);
            let held = listed.as_ref().unwrap_or(&target.templates);
            held.iter().any(|t| t == id).then_some(None)
        }
    }
}

/// The result of a push: once pushed, where to is recorded in the template's
/// `imported.json` when `record` (its fingerprint kept, if it has one), unless it has a
/// source already, such as one whose server isn't running; a failed push leaves the file
/// as it was. Also gives why the record couldn't be written, if so.
pub(super) fn recorded(
    folder: &Path,
    target: &Target,
    id: &str,
    record: bool,
    result: Result<Pushed, String>,
) -> Result<(Pushed, Option<String>), String> {
    let pushed = result?;
    if !record {
        return Ok((pushed, None));
    }
    let old = ImportedMarker::read(folder).unwrap_or_default();
    if old.source().is_some_and(|(_, id)| upload::is_valid_id(id)) {
        return Ok((pushed, None));
    }
    let marker = ImportedMarker {
        fingerprint: old.fingerprint,
        repository: Some(target.published.clone()),
        id: Some(id.to_owned()),
    };
    Ok((pushed, marker.write(folder).err()))
}

/// The title and text of the toast saying `pushed` is done: where to, created or
/// replaced; then the repository's problems and warnings, and the files left out, if
/// any.
pub(super) fn push_message(pushed: &Pushed) -> (String, String) {
    let title = if pushed.created {
        tr!("TEMPLATE_PUSHED_CREATED", id = pushed.id)
    } else {
        tr!("TEMPLATE_PUSHED_REPLACED", id = pushed.id)
    };
    let mut lines = Vec::new();
    if !pushed.problems.is_empty() {
        let list = pushed.problems.join(", ");
        lines.push(tr!("TEMPLATE_PUSH_PROBLEMS", list = list).to_owned());
    }
    if !pushed.warnings.is_empty() {
        let list = pushed.warnings.join(", ");
        lines.push(tr!("TEMPLATE_PUSH_WARNINGS", list = list).to_owned());
    }
    if !pushed.ignored.is_empty() {
        let list = pushed.ignored.join(", ");
        lines.push(tr!("TEMPLATE_PUSH_IGNORED", list = list).to_owned());
    }
    (title.to_owned(), lines.join("\n"))
}

impl ArtworkApp {
    /// Pushes the user's template `id`, picked in the template manager (see
    /// [push_plan]): refused with errors, at once to its source, else after asking where.
    fn ask_push(&mut self, id: String) {
        let (Some(entry), Some(manager)) = (self.installed(&id), &self.template_manager) else {
            return;
        };
        match push_plan(entry, manager.push_targets()) {
            PushPlan::Refused(text) => self.push_failed(&text),
            PushPlan::Now(target, as_id) => self.start_push(&id, target, as_id, (false, false)),
            PushPlan::Ask(targets, as_id) => {
                if let Some(manager) = &mut self.template_manager {
                    manager.ask_push(id, targets, as_id);
                }
            }
        }
    }

    /// Pushes the user's template `name` (its folder name) to `target` as `id`, in the
    /// background (see `template_push_done`); `record`: that becomes its source. Unless
    /// `replace`, not over the same or a later version, or one that can't be read: asked
    /// first (see `Manager::ask_replace`).
    fn start_push(
        &mut self,
        name: &str,
        target: Target,
        id: String,
        (record, replace): (bool, bool),
    ) {
        if self.template_push.is_some() {
            return;
        }
        let Some(entry) = self.installed(name).cloned() else {
            return;
        };
        let folder = entry.folder.clone();
        let (to, as_id) = (target.clone(), id.clone());
        let version = entry.version.clone();
        let handle = std::thread::spawn(move || {
            if !replace
                && let Some(theirs) = replaced_version(&to, &as_id, entry.version.as_deref())
            {
                return Ok(PushResult::NotOlder(theirs));
            }
            let zip = template::archive::export_bytes(&entry)?;
            upload::push(&to, &as_id, zip).map(PushResult::Pushed)
        });
        self.template_push = Some(PushJob {
            name: name.to_owned(),
            folder,
            target,
            id,
            version,
            record,
            handle,
        });
    }

    /// Tells why a template was not pushed, in an error toast.
    fn push_failed(&mut self, e: &str) {
        let title = tr!("TEMPLATE_NOT_PUSHED_TITLE");
        (self.toasts).push(Toast::new("template_not_pushed", Intent::Error, title, e));
    }

    /// Once the push going on is over: tells how it went (see [push_message]), records
    /// the template's source when asked (see [recorded]), and downloads the target's
    /// index again in the template manager.
    pub(super) fn template_push_done(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.template_push else {
            return;
        };
        if !job.handle.is_finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        let job = self.template_push.take().unwrap();
        let result = (job.handle.join()).unwrap_or_else(|_| Err("stopped".into()));
        let result = match result {
            Ok(PushResult::NotOlder(theirs)) => {
                let yours = job.version.unwrap_or_else(|| "?".to_owned());
                let push = crate::ui::template_manager::Replace {
                    folder: job.name,
                    target: job.target,
                    id: job.id,
                    record: job.record,
                    theirs,
                    yours,
                };
                match &mut self.template_manager {
                    Some(manager) => manager.ask_replace(push),
                    // Closed meanwhile: said, not asked over what the user does now.
                    None => self.push_failed(&push.text()),
                }
                return;
            }
            Ok(PushResult::Pushed(pushed)) => Ok(pushed),
            Err(e) => Err(e),
        };
        match recorded(&job.folder, &job.target, &job.id, job.record, result) {
            Ok((pushed, error)) => {
                let (title, text) = push_message(&pushed);
                let intent = if pushed.problems.is_empty() && pushed.warnings.is_empty() {
                    Intent::Success
                } else {
                    Intent::Warning
                };
                (self.toasts).push(Toast::new("template_pushed", intent, &title, &text));
                if let Some(e) = error {
                    self.messages.push(e);
                }
                if let Some(manager) = &mut self.template_manager {
                    manager.pushed_to(&job.target);
                    // It may be a version of the repository's template from now on.
                    manager.set_templates(&self.templates);
                }
            }
            Err(e) => self.push_failed(&e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::check::{Item, Problem, Severity};

    fn target(port: u16, published: &str) -> Target {
        Target {
            index_url: format!("http://127.0.0.1:{port}/templates.json"),
            api: format!("http://127.0.0.1:{port}/api/upload"),
            published: published.to_owned(),
            templates: Vec::new(),
        }
    }

    const PUBLISHED: &str = "https://example.com/templates.json";

    /// One of the user's templates in a folder of its own, with `marker` as its
    /// `imported.json` if any.
    fn mine(name: &str, marker: Option<&ImportedMarker>) -> TemplateEntry {
        let dir = std::env::temp_dir().join(format!("artwork-push-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(m) = marker {
            m.write(&dir).unwrap();
        }
        let mut t = crate::template::tests::t16();
        t.origin = crate::template::Origin::User;
        t.folder = dir;
        t
    }

    fn sourced(id: &str) -> ImportedMarker {
        ImportedMarker {
            fingerprint: Some("f".into()),
            repository: Some(PUBLISHED.into()),
            id: Some(id.into()),
        }
    }

    fn pushed() -> Pushed {
        Pushed {
            id: "acme-pad".into(),
            created: true,
            problems: Vec::new(),
            warnings: Vec::new(),
            ignored: Vec::new(),
        }
    }

    #[test]
    fn a_template_with_errors_is_not_pushed() {
        let mut t = mine("errors", None);
        t.problems.push(Problem {
            severity: Severity::Error,
            text: "No outline".into(),
            layer: None,
            item: Item::default(),
        });
        let targets = [target(1, PUBLISHED)];
        let PushPlan::Refused(text) = push_plan(&t, &targets) else {
            panic!("not refused");
        };
        assert!(text.contains("No outline"), "{text}");
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn a_source_with_one_target_is_pushed_at_once() {
        let t = mine("one-target", Some(&sourced("cosmox-t16")));
        let targets = [
            target(1, PUBLISHED),
            target(2, "https://other.example/t.json"),
        ];
        let PushPlan::Now(to, id) = push_plan(&t, &targets) else {
            panic!("not pushed at once");
        };
        assert_eq!(
            (to.index_url.as_str(), id.as_str()),
            (targets[0].index_url.as_str(), "cosmox-t16")
        );
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn a_source_with_an_invalid_id_is_no_source() {
        let t = mine("bad-source-id", Some(&sourced("Not A Valid Id")));
        let targets = [target(1, PUBLISHED)];
        let PushPlan::Ask(offered, id) = push_plan(&t, &targets) else {
            panic!("not asked");
        };
        assert_eq!((offered.len(), id), (1, None));
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn a_source_with_several_targets_asks_which_with_its_id() {
        let t = mine("several-targets", Some(&sourced("cosmox-t16")));
        let targets = [
            target(1, PUBLISHED),
            target(2, "https://other.example/t.json"),
            target(3, PUBLISHED),
        ];
        let PushPlan::Ask(to, id) = push_plan(&t, &targets) else {
            panic!("not asked");
        };
        let ports: Vec<_> = to.iter().map(|t| t.index_url.clone()).collect();
        assert_eq!(
            ports,
            vec![targets[0].index_url.clone(), targets[2].index_url.clone()]
        );
        assert_eq!(id.as_deref(), Some("cosmox-t16"));
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn without_a_matching_source_every_target_is_offered() {
        let targets = [
            target(1, "https://other.example/t.json"),
            target(2, PUBLISHED),
        ];
        let none = mine("no-source", None);
        let elsewhere = ImportedMarker {
            repository: Some("https://elsewhere.example/t.json".into()),
            ..sourced("x")
        };
        let other = mine("other-source", Some(&elsewhere));
        for t in [none, other] {
            let PushPlan::Ask(to, id) = push_plan(&t, &targets) else {
                panic!("not asked");
            };
            assert_eq!(to.len(), 2);
            assert_eq!(id, None);
            let _ = std::fs::remove_dir_all(&t.folder);
        }
    }

    #[test]
    fn a_push_without_a_source_records_the_target() {
        let to = target(1, PUBLISHED);
        // Without imported.json: one is written, without a fingerprint.
        let t = mine("record-new", None);
        assert!(recorded(&t.folder, &to, "acme-pad", true, Ok(pushed())).is_ok());
        let m = ImportedMarker::read(&t.folder).unwrap();
        assert_eq!(m.source(), Some((PUBLISHED, "acme-pad")));
        assert_eq!(m.fingerprint, None);
        let _ = std::fs::remove_dir_all(&t.folder);
        // With one: its fingerprint is kept.
        let old = ImportedMarker {
            fingerprint: Some("abc".into()),
            ..Default::default()
        };
        let t = mine("record-old", Some(&old));
        assert!(recorded(&t.folder, &to, "acme-pad", true, Ok(pushed())).is_ok());
        let m = ImportedMarker::read(&t.folder).unwrap();
        assert_eq!(m.source(), Some((PUBLISHED, "acme-pad")));
        assert_eq!(m.fingerprint.as_deref(), Some("abc"));
        let _ = std::fs::remove_dir_all(&t.folder);
        // With a source, of a repository not running: kept.
        let old = sourced("cosmox-t16");
        let t = mine("record-sourced", Some(&old));
        let elsewhere = target(2, "https://other.example/t.json");
        assert!(recorded(&t.folder, &elsewhere, "test-t16", true, Ok(pushed())).is_ok());
        assert_eq!(ImportedMarker::read(&t.folder), Some(old));
        let _ = std::fs::remove_dir_all(&t.folder);
        // A push to the source's id doesn't write it.
        let t = mine("record-none", None);
        assert!(recorded(&t.folder, &to, "acme-pad", false, Ok(pushed())).is_ok());
        assert_eq!(ImportedMarker::read(&t.folder), None);
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn a_push_over_a_version_that_cannot_be_read_is_asked_about() {
        // Nothing answers at this port: neither the index nor the list of templates.
        let mut to = target(1, PUBLISHED);
        to.templates = vec!["acme-pad".into()];
        assert_eq!(replaced_version(&to, "acme-pad", Some("1.2")), Some(None));
        // Nothing to replace.
        assert_eq!(replaced_version(&to, "acme-new", Some("1.2")), None);
    }

    #[test]
    fn a_failed_push_leaves_imported_json_as_it_was() {
        let to = target(1, PUBLISHED);
        let t = mine("failed-none", None);
        assert!(recorded(&t.folder, &to, "acme-pad", true, Err("stopped".into())).is_err());
        assert!(
            !t.folder
                .join(crate::template::archive::IMPORTED_FILE)
                .exists()
        );
        let _ = std::fs::remove_dir_all(&t.folder);
        let old = ImportedMarker {
            fingerprint: Some("abc".into()),
            ..Default::default()
        };
        let t = mine("failed-old", Some(&old));
        assert!(recorded(&t.folder, &to, "acme-pad", true, Err("stopped".into())).is_err());
        assert_eq!(ImportedMarker::read(&t.folder), Some(old));
        let _ = std::fs::remove_dir_all(&t.folder);
    }

    #[test]
    fn the_push_message_says_what_the_repository_found() {
        let mut p = pushed();
        assert_eq!(
            push_message(&p).0,
            tr!("TEMPLATE_PUSHED_CREATED", id = "acme-pad")
        );
        assert!(push_message(&p).1.is_empty());
        p.created = false;
        p.warnings = vec!["changed since 1.0".into()];
        p.ignored = vec!["notes.txt".into()];
        let (title, text) = push_message(&p);
        assert_eq!(title, tr!("TEMPLATE_PUSHED_REPLACED", id = "acme-pad"));
        assert!(
            text.contains("changed since 1.0") && text.contains("notes.txt"),
            "{text}"
        );
    }
}
