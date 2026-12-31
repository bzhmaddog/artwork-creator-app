//! Tools > Picture library: every picture the assistant's service made, to find, rename, export
//! and delete them, or add one to the artwork. Modal, laid out as the template manager is.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use egui::{Align, Layout, RichText, Ui};

use crate::app::{danger_button, dialog, dialog_button_row};
use crate::assistant::pictures::Service;
use crate::files::pictures::{Details, Library, Listing, Picture, date};
use crate::i18n::{tr, tr_n};
use crate::ui::callout::{Tone, callout, callout_with};
use crate::ui::repositories::{header_line, title_bar};
use crate::ui::template_manager::{self as templates, Shown};
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};

/// Where its size and place are kept in the app's memory.
const SIZE_KEY: &str = "picture_library_size";
const OFFSET_KEY: &str = "picture_library_offset";
/// Width of the pane telling about the picture selected.
const PANE_WIDTH: f32 = 220.0;
/// The least width of a card: smaller than a template's, as more are looked through.
const CARD_MIN_WIDTH: f32 = 120.0;
/// Height of a card's picture for its width.
const PICTURE_RATIO: f32 = 0.75;
/// Flatter in the pane, to leave room for what is told.
const PANE_RATIO: f32 = 0.6;
/// The most thumbnails read at once; one only of them decodes a whole picture at a time.
const LOADING: usize = 4;
/// The most textures kept of cards out of sight.
const KEPT: usize = 100;

/// What the window asks of the app.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open,
    Closed,
    Add(Picture),
    Export(Picture),
    Report(Picture),
    OpenFolder,
    /// Something couldn't be done: what the user is told.
    Error(String),
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Newest,
    Oldest,
    Name,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Newest => tr!("SORT_NEWEST"),
            Sort::Oldest => tr!("SORT_OLDEST"),
            Sort::Name => tr!("SORT_NAME"),
        }
    }
}

enum Thumb {
    Loading(Receiver<Option<egui::ColorImage>>),
    Ready(egui::TextureHandle),
    Failed,
}

/// The name being typed in place of a picture's.
struct Renaming {
    id: String,
    text: String,
    /// Just started: the field takes the focus, its text selected.
    new: bool,
}

/// The question asked before deleting.
struct Deleting {
    ids: Vec<String>,
    /// The one picture's, when it has a name.
    name: Option<String>,
    /// Just asked: Cancel takes the focus.
    new: bool,
}

pub struct Manager {
    /// None without a data folder.
    library: Option<Arc<Library>>,
    /// The library being read; None once it is.
    listing: Option<Receiver<Listing>>,
    /// It changed while being read: read again.
    stale: bool,
    /// Shared, to draw from while the window changes.
    listed: Option<Arc<Listing>>,
    thumbs: HashMap<String, Thumb>,
    search: String,
    sort: Sort,
    selected: BTreeSet<String>,
    /// Where a Shift+click selects from.
    anchor: Option<String>,
    renaming: Option<Renaming>,
    deleting: Option<Deleting>,
    /// The heights of the row under the cards and of the pane's buttons, as last drawn.
    bottom: f32,
    actions: f32,
    /// The height of a row of cards, to skip those out of sight.
    row: f32,
}

impl Manager {
    pub fn new(ctx: &egui::Context, library: Option<Library>) -> Self {
        let mut manager = Self {
            library: library.map(Arc::new),
            listing: None,
            stale: false,
            listed: None,
            thumbs: HashMap::new(),
            search: String::new(),
            sort: Sort::default(),
            selected: BTreeSet::new(),
            anchor: None,
            renaming: None,
            deleting: None,
            bottom: 0.0,
            actions: 0.0,
            row: 0.0,
        };
        manager.refresh(ctx);
        manager
    }

    pub fn library(&self) -> Option<Arc<Library>> {
        self.library.clone()
    }

    /// Reads the library again, on a thread: it opens every picture.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if self.listing.is_some() {
            self.stale = true;
            return;
        }
        let Some(library) = self.library.clone() else {
            self.listed = Some(Arc::default());
            return;
        };
        let (sender, received) = mpsc::channel();
        self.listing = Some(received);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(library.list());
            ctx.request_repaint();
        });
    }

    fn update(&mut self, ctx: &egui::Context) {
        match self.listing.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(read) => {
                self.listing = None;
                if let Ok(listing) = read {
                    let ids: BTreeSet<&String> = listing.pictures.iter().map(|p| &p.id).collect();
                    self.selected.retain(|id| ids.contains(id));
                    self.thumbs.retain(|id, _| ids.contains(id));
                    self.listed = Some(Arc::new(listing));
                }
                if std::mem::take(&mut self.stale) {
                    self.refresh(ctx);
                }
            }
        }
        for (id, thumb) in &mut self.thumbs {
            let Thumb::Loading(made) = thumb else {
                continue;
            };
            *thumb = match made.try_recv() {
                Err(TryRecvError::Empty) => continue,
                Ok(Some(image)) => {
                    let name = format!("picture-thumbnail-{id}");
                    Thumb::Ready(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
                }
                _ => Thumb::Failed,
            };
        }
        if self.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    pub fn is_busy(&self) -> bool {
        self.listing.is_some() || self.thumbs.values().any(|t| matches!(t, Thumb::Loading(_)))
    }

    /// Reads the thumbnails of the cards in sight that aren't yet, a few at a time.
    fn load(&mut self, ctx: &egui::Context, wanted: &[String]) {
        let Some(library) = &self.library else {
            return;
        };
        let loading = |t: &&Thumb| matches!(t, Thumb::Loading(_));
        let mut free = LOADING.saturating_sub(self.thumbs.values().filter(loading).count());
        for id in wanted {
            if free == 0 {
                return;
            }
            if self.thumbs.contains_key(id) {
                continue;
            }
            free -= 1;
            let (sender, made) = mpsc::channel();
            self.thumbs.insert(id.clone(), Thumb::Loading(made));
            let (library, id, ctx) = (library.clone(), id.clone(), ctx.clone());
            std::thread::spawn(move || {
                let image = library.thumbnail(&id).map(|small| {
                    let size = [small.width() as usize, small.height() as usize];
                    egui::ColorImage::from_rgba_unmultiplied(size, small.as_raw())
                });
                let _ = sender.send(image);
                ctx.request_repaint();
            });
        }
    }

    /// Forgets textures of cards out of sight, beyond those kept.
    fn trim(&mut self, wanted: &[String]) {
        let wanted: BTreeSet<&String> = wanted.iter().collect();
        // Those being read stay: their threads are counted.
        let out: Vec<String> = self
            .thumbs
            .iter()
            .filter(|(id, t)| !wanted.contains(id) && !matches!(t, Thumb::Loading(_)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in out.iter().skip(KEPT) {
            self.thumbs.remove(id);
        }
    }

    fn thumb(&self, id: &str) -> Shown<egui::TextureHandle> {
        match self.thumbs.get(id) {
            Some(Thumb::Ready(t)) => Shown::Ready(t.clone()),
            Some(Thumb::Failed) => Shown::Missing,
            _ => Shown::Loading,
        }
    }

    /// The pictures of `listed` that the search finds, in the order picked.
    fn shown<'a>(&self, listed: &'a Listing) -> Vec<&'a Picture> {
        let mut shown: Vec<&Picture> = (listed.pictures.iter())
            .filter(|p| found(&p.details, &self.search))
            .collect();
        match self.sort {
            Sort::Newest => {}
            Sort::Oldest => shown.reverse(),
            Sort::Name => shown.sort_by_cached_key(|p| name(&p.details).to_lowercase()),
        }
        shown
    }

    /// Those selected among the pictures shown: what a search hides isn't acted on.
    fn picked<'a>(&self, shown: &[&'a Picture]) -> Vec<&'a Picture> {
        let selected = shown.iter().filter(|p| self.selected.contains(&p.id));
        selected.copied().collect()
    }

    fn click(&mut self, id: &str, shown: &[&Picture], modifiers: egui::Modifiers) {
        let at = |id: &str| shown.iter().position(|p| p.id == id);
        let from = self.anchor.as_deref().and_then(at);
        match (from, at(id)) {
            (Some(from), Some(to)) if modifiers.shift => {
                let range = &shown[from.min(to)..=from.max(to)];
                self.selected = range.iter().map(|p| p.id.clone()).collect();
                return;
            }
            _ if modifiers.command => {
                if !self.selected.remove(id) {
                    self.selected.insert(id.to_owned());
                }
            }
            _ => self.selected = BTreeSet::from([id.to_owned()]),
        }
        self.anchor = Some(id.to_owned());
    }

    /// Starts typing the name of the picture selected, if one is.
    pub fn rename_selected(&mut self) {
        let Some(listed) = self.listed.clone() else {
            return;
        };
        if let [picture] = &self.picked(&self.shown(&listed))[..] {
            self.renaming = Some(Renaming {
                id: picture.id.clone(),
                text: picture.details.name.clone(),
                new: true,
            });
        }
    }

    /// Asks whether to delete the pictures selected.
    pub fn ask_delete(&mut self) {
        let Some(listed) = self.listed.clone() else {
            return;
        };
        let picked = self.picked(&self.shown(&listed));
        if !picked.is_empty() && self.deleting.is_none() {
            let name = match &picked[..] {
                [picture] => Some(picture.details.name.trim().to_owned()),
                _ => None,
            };
            self.deleting = Some(Deleting {
                name: name.filter(|n| !n.is_empty()),
                ids: picked.iter().map(|p| p.id.clone()).collect(),
                new: true,
            });
        }
    }

    /// The window; `add_off` says why no picture can be added to the artwork, if none can.
    pub fn show(&mut self, ctx: &egui::Context, add_off: Option<&str>) -> Outcome {
        self.update(ctx);
        let mut outcome = Outcome::Open;
        let [width, body] = templates::window_size(ctx, SIZE_KEY);
        let offset_id = egui::Id::unique(OFFSET_KEY);
        let offset = ctx
            .data_mut(|d| d.get_persisted::<egui::Vec2>(offset_id))
            .unwrap_or_default();
        let mut modal = dialog(ctx, "picture_library");
        modal.area = modal.area.anchor(egui::Align2::CENTER_CENTER, offset);
        let mut moved = offset;
        let mut close = false;
        let mut wanted = Vec::new();
        let response = modal.show(ctx, |ui| {
            ui.set_width(width);
            close = title_bar(ui, tr!("PICTURE_LIBRARY_TITLE"));
            moved = templates::move_by_title(ui, offset);
            header_line(ui);
            ui.allocate_ui(egui::vec2(width, body), |ui| {
                ui.set_min_size(egui::vec2(width, body));
                self.contents(ui, add_off, &mut wanted, &mut outcome);
            });
            templates::resize_grip(ui, [width, body], SIZE_KEY);
        });
        templates::keep_inside(ctx, response.response.rect, [offset, moved], offset_id);
        self.load(ctx, &wanted);
        self.trim(&wanted);
        // Above the window: shown after it.
        let asked = self.deleting.is_some();
        if let Some(e) = self.delete_question(ctx) {
            outcome = Outcome::Error(e);
        }
        if (close || (!asked && response.should_close())) && outcome == Outcome::Open {
            outcome = Outcome::Closed;
        }
        outcome
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        add_off: Option<&str>,
        wanted: &mut Vec<String>,
        outcome: &mut Outcome,
    ) {
        let height = ui.available_height();
        let Some(listed) = self.listed.clone() else {
            ui.centered_and_justified(|ui| ui.spinner());
            return;
        };
        let (count, unreadable) = (listed.pictures.len(), listed.unreadable);
        let bytes: u64 = listed.pictures.iter().map(|p| p.bytes).sum();
        if count == 0 {
            let top = ui.cursor().top();
            match (&listed.error, &self.library) {
                (Some(e), _) => callout(ui, Tone::Error, e),
                (None, Some(_)) => callout(ui, Tone::Info, tr!("NO_PICTURES")),
                (None, None) => callout(ui, Tone::Info, tr!("PICTURES_NO_FOLDER")),
            };
            // At the bottom, as under the cards.
            let room = height - (ui.cursor().top() - top) - self.bottom;
            ui.add_space(room.max(BLOCK_GAP));
            self.bottom_row(ui, unreadable, outcome);
            return;
        }
        let top = ui.cursor().top();
        self.filters(ui, count, bytes);
        // Once a frame, after the search and the order.
        let shown = self.shown(&listed);
        ui.add_space(BLOCK_GAP);
        let rest = height - (ui.cursor().top() - top);
        let left = ui.available_width() - PANE_WIDTH - ui.spacing().item_spacing.x;
        ui.horizontal_top(|ui| {
            let column = |ui: &mut Ui, width: f32, add: &mut dyn FnMut(&mut Ui)| {
                let size = egui::vec2(width, rest);
                ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                    ui.set_min_size(size);
                    add(ui);
                });
            };
            column(ui, left, &mut |ui| {
                let cards = rest - self.bottom - BLOCK_GAP;
                let size = egui::vec2(left, cards);
                ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                    ui.set_min_size(size);
                    self.cards(ui, &shown, wanted);
                });
                ui.add_space(BLOCK_GAP);
                self.bottom_row(ui, unreadable, outcome);
            });
            column(ui, PANE_WIDTH, &mut |ui| {
                self.pane(ui, &shown, add_off, wanted, outcome)
            });
        });
    }

    /// Open folder, with how many files can't be shown when some can't.
    fn bottom_row(&mut self, ui: &mut Ui, unreadable: usize, outcome: &mut Outcome) {
        if self.library.is_none() {
            return;
        }
        let top = ui.cursor().top();
        let mut open = |ui: &mut Ui| {
            if ui.button(tr!("OPEN_PICTURES_FOLDER")).clicked() {
                *outcome = Outcome::OpenFolder;
            }
        };
        if unreadable > 0 {
            let text = tr_n!("PICTURES_UNREADABLE", unreadable);
            callout_with(ui, Tone::Warning, &text, open);
        } else {
            open(ui);
        }
        // For the next frame: the room left above it.
        self.bottom = ui.cursor().top() - top;
    }

    /// The search, the order, and how much the library holds.
    fn filters(&mut self, ui: &mut Ui, count: usize, bytes: u64) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(tr!("SEARCH_PICTURES_HINT"))
                    .desired_width(200.0),
            );
            ui.label(tr!("SORT_PICTURES"));
            egui::ComboBox::from_id_salt("picture_sort")
                .selected_text(self.sort.label())
                .show_ui(ui, |ui| {
                    for sort in [Sort::Newest, Sort::Oldest, Sort::Name] {
                        ui.selectable_value(&mut self.sort, sort, sort.label());
                    }
                });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = tr_n!("PICTURE_COUNT", count);
                ui.weak(tr!("PICTURE_TOTAL", count = count, size = size_text(bytes)));
            });
        });
    }

    fn cards(&mut self, ui: &mut Ui, shown: &[&Picture], wanted: &mut Vec<String>) {
        if shown.is_empty() {
            callout(ui, Tone::Info, tr!("NO_PICTURES_MATCH"));
            return;
        }
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("picture_cards")
            .max_height(ui.available_height())
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (columns, width) = templates::card_rows(ui, CARD_MIN_WIDTH);
                for row in shown.chunks(columns) {
                    // One out of sight only takes its room: all rows are as high.
                    let size = egui::vec2(ui.available_width(), self.row);
                    let room = egui::Rect::from_min_size(ui.cursor().min, size);
                    if self.row > 0.0 && !ui.is_rect_visible(room) {
                        ui.allocate_exact_size(size, egui::Sense::hover());
                        continue;
                    }
                    let drawn = ui.horizontal_top(|ui| {
                        for picture in row {
                            if self.card(ui, picture, width, wanted) {
                                clicked = Some(picture.id.clone());
                            }
                        }
                    });
                    self.row = drawn.response.rect.height();
                }
            });
        if let Some(id) = clicked {
            let modifiers = ui.input(|i| i.modifiers);
            self.click(&id, shown, modifiers);
        }
    }

    /// A picture's card, `width` wide inside; whether it was clicked.
    fn card(&self, ui: &mut Ui, picture: &Picture, width: f32, wanted: &mut Vec<String>) -> bool {
        let selected = self.selected.contains(&picture.id);
        let mut frame = templates::card_frame(ui);
        if selected {
            templates::mark_card(ui, &mut frame);
        }
        let response = frame.show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                let thumb = self.thumb(&picture.id);
                templates::picture(ui, &thumb, width, PICTURE_RATIO);
                ui.add_space(TEXT_GAP);
                let text = RichText::new(name(&picture.details)).strong();
                ui.add(egui::Label::new(text).truncate());
            });
        });
        let rect = response.response.rect;
        if ui.is_rect_visible(rect) {
            wanted.push(picture.id.clone());
        }
        let id = ui.scope_id().with(&picture.id);
        let response = ui.interact(rect, id, egui::Sense::click());
        templates::card_hover(ui, response).clicked()
    }

    /// What is told of the picture selected, and what can be done with it.
    fn pane(
        &mut self,
        ui: &mut Ui,
        shown: &[&Picture],
        add_off: Option<&str>,
        wanted: &mut Vec<String>,
        outcome: &mut Outcome,
    ) {
        let picked = self.picked(shown);
        // Gone, or another one picked.
        if let Some(renaming) = &self.renaming
            && !matches!(&picked[..], [p] if p.id == renaming.id)
        {
            self.renaming = None;
        }
        let picture = match &picked[..] {
            [] => {
                ui.weak(tr!("SELECT_PICTURE"));
                return;
            }
            [picture] => picture,
            several => {
                ui.strong(tr_n!("PICTURES_SELECTED", several.len()));
                ui.add_space(BLOCK_GAP);
                if ui.add(danger_button(tr!("DELETE_PICTURE"))).clicked() {
                    self.ask_delete();
                }
                return;
            }
        };
        wanted.insert(0, picture.id.clone());
        // The buttons stay in sight, under what is told, which scrolls in a low window.
        let room = ui.available_height() - self.actions - BLOCK_GAP;
        egui::ScrollArea::vertical()
            .id_salt("picture_details")
            .max_height(room)
            .min_scrolled_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| self.details(ui, picture, outcome));
        ui.add_space(BLOCK_GAP);
        let top = ui.cursor().top();
        self.actions_of(ui, picture, add_off, outcome);
        self.actions = ui.cursor().top() - top;
    }

    fn details(&mut self, ui: &mut Ui, picture: &Picture, outcome: &mut Outcome) {
        let details = &picture.details;
        let thumb = self.thumb(&picture.id);
        templates::picture(ui, &thumb, ui.available_width(), PANE_RATIO);
        ui.add_space(TEXT_GAP);
        if self.renaming.is_some() {
            if let Some(e) = self.rename_field(ui) {
                *outcome = Outcome::Error(e);
            }
        } else {
            ui.add(egui::Label::new(RichText::new(name(details)).strong()).wrap());
        }
        let [w, h] = picture.px;
        let format = picture.format.extensions_str()[0].to_uppercase();
        let size = size_text(picture.bytes);
        ui.weak(tr!(
            "PICTURE_DIMENSIONS",
            w = w,
            h = h,
            format = format,
            size = size
        ));
        let service = Service::from_id(&details.service)
            .map_or_else(|| details.service.clone(), |s| s.name().to_owned());
        let made = Some(details.made).filter(|&m| m > 0).map(date);
        let origin: Vec<String> = [Some(service), made]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();
        ui.weak(origin.join(", "));
        if !details.prompt.is_empty() {
            ui.add_space(TEXT_GAP);
            ui.add(egui::Label::new(&details.prompt).wrap());
        }
    }

    fn actions_of(
        &mut self,
        ui: &mut Ui,
        picture: &Picture,
        add_off: Option<&str>,
        outcome: &mut Outcome,
    ) {
        let prompt = &picture.details.prompt;
        let add = egui::Button::new(tr!("ADD_PICTURE_TO_ARTWORK"));
        let add = ui.add_enabled(add_off.is_none(), add);
        if add.clicked() {
            *outcome = Outcome::Add(picture.clone());
        }
        if let Some(why) = add_off {
            add.on_disabled_hover_text(why);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("RENAME_PICTURE")).clicked() {
                self.rename_selected();
            }
            let copy = egui::Button::new(tr!("COPY_PROMPT"));
            if ui.add_enabled(!prompt.is_empty(), copy).clicked() {
                ui.ctx().copy_text(prompt.clone());
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("EXPORT_PICTURE")).clicked() {
                *outcome = Outcome::Export(picture.clone());
            }
            if ui.add(danger_button(tr!("DELETE_PICTURE"))).clicked() {
                self.ask_delete();
            }
        });
        let report = ui.button(tr!("REPORT_PICTURE"));
        if report
            .on_hover_text(tr!("REPORT_ASSISTANT_CONTENT_HINT"))
            .clicked()
        {
            *outcome = Outcome::Report(picture.clone());
        }
    }

    /// The name typed, kept on Enter or a click elsewhere, not on Esc; why it couldn't be.
    fn rename_field(&mut self, ui: &mut Ui) -> Option<String> {
        let renaming = self.renaming.as_mut()?;
        let id = egui::Id::unique("picture_rename");
        let first = std::mem::take(&mut renaming.new);
        let field = egui::TextEdit::singleline(&mut renaming.text)
            .id(id)
            .desired_width(f32::INFINITY);
        let response = ui.add(field);
        if first {
            response.request_focus();
            let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(renaming.text.chars().count()),
            );
            edit.cursor.set_char_range(Some(all));
            edit.store(ui.ctx(), id);
            return None;
        }
        // Esc leaves the field, not the window.
        ui.memory_mut(|m| {
            let filter = egui::EventFilter {
                escape: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            m.set_focus_lock_filter(id, filter);
        });
        let escape =
            |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        if response.has_focus() && ui.input_mut(escape) {
            response.surrender_focus();
            self.renaming = None;
            return None;
        }
        if !response.lost_focus() {
            return None;
        }
        let Renaming { id, text, .. } = self.renaming.take()?;
        let text = text.trim();
        let listed = Arc::make_mut(self.listed.as_mut()?);
        let picture = listed.pictures.iter_mut().find(|p| p.id == id)?;
        if text.is_empty() || text == picture.details.name {
            return None;
        }
        if let Err(e) = self.library.as_ref()?.rename(&id, text) {
            return Some(e);
        }
        picture.details.name = text.to_owned();
        let ctx = ui.ctx().clone();
        self.refresh(&ctx);
        None
    }

    /// The question asked before deleting; why some couldn't be.
    fn delete_question(&mut self, ctx: &egui::Context) -> Option<String> {
        let deleting = self.deleting.as_mut()?;
        let first = std::mem::take(&mut deleting.new);
        let (mut delete, mut cancel) = (false, false);
        let response = dialog(ctx, "delete_pictures").show(ctx, |ui| {
            ui.set_max_width(420.0);
            match &deleting.name {
                Some(name) => ui.strong(tr!("CONFIRM_DELETE_NAMED_PICTURE", name = name)),
                None => ui.strong(tr_n!("CONFIRM_DELETE_PICTURES", deleting.ids.len())),
            };
            ui.add_space(TEXT_GAP);
            callout(ui, Tone::Warning, tr!("DELETE_PICTURES_WARNING"));
            dialog_button_row(ui, |ui| {
                delete = ui.add(danger_button(tr!("DELETE_PICTURE"))).clicked();
                let button = ui.button(tr!("CANCEL"));
                if first {
                    button.request_focus();
                }
                cancel = button.clicked();
            });
        });
        if !delete {
            if cancel || response.should_close() {
                self.deleting = None;
            }
            return None;
        }
        let ids = self.deleting.take()?.ids;
        let error = self.library.as_ref()?.delete(&ids).err();
        self.refresh(ctx);
        error
    }
}

/// Whether `search` is in the name or the description.
fn found(details: &Details, search: &str) -> bool {
    let search: String = lowercase(search.trim()).collect();
    search.is_empty()
        || [name(details), &details.prompt]
            .iter()
            .any(|s| contains_lowercase(s, &search))
}

/// Whether `lower`, in lowercase, is in `text` whatever its case, without copying it: this is
/// asked of every picture each frame.
fn contains_lowercase(text: &str, lower: &str) -> bool {
    text.char_indices().any(|(at, _)| {
        let mut rest = lowercase(&text[at..]);
        lower.chars().all(|c| rest.next() == Some(c))
    })
}

/// `text` in lowercase, letter by letter, with one sigma wherever it is in a word.
fn lowercase(text: &str) -> impl Iterator<Item = char> {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
}

/// The name a picture is shown by.
pub fn name(details: &Details) -> &str {
    match details.name.trim() {
        "" => tr!("PICTURE_UNTITLED"),
        name => name,
    }
}

/// A file's size in MB, with a decimal for a small one.
fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    let size = if mb < 10.0 {
        format!("{mb:.1}")
    } else {
        format!("{mb:.0}")
    };
    tr!("SIZE_MB", n = size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    impl Manager {
        /// Waits for the library to be read, and for the thumbnails of `ids` to be.
        fn load_now(&mut self, ctx: &egui::Context, ids: &[String]) {
            while self.is_busy() || ids.iter().any(|id| !self.thumbs.contains_key(id)) {
                self.update(ctx);
                if self.listed.as_ref().is_some_and(|l| l.pictures.is_empty()) {
                    return;
                }
                if self.listed.is_some() {
                    self.load(ctx, ids);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Draws the window at the smallest app window's size, to look at it:
    /// `PICTURES_PREVIEW=dir cargo test picture_library_image -- --ignored`.
    #[test]
    #[ignore]
    fn picture_library_image() {
        use std::cell::RefCell;
        let Ok(dir) = std::env::var("PICTURES_PREVIEW") else {
            return;
        };
        let folder = std::env::temp_dir().join(format!("artwork-preview-{}", std::process::id()));
        let full = Library::new(folder.join("full"));
        let names = [
            "Neon city",
            "Neon city with a very long name that is cut",
            "Dragon",
            "Koi",
            "Lightning",
            "Skyline",
            "Galaxy",
            "Forest",
        ];
        for (i, title) in names.iter().enumerate() {
            let (w, h) = if i % 3 == 2 { (300, 500) } else { (640, 400) };
            let mut data = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_fn(w, h, |x, y| {
                image::Rgb([(x / 3) as u8, (i * 30) as u8, (y / 2) as u8])
            })
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
            let details = Details {
                name: (*title).into(),
                prompt: "Neon city at night, rain on the streets, long reflections, no text".into(),
                service: "google".into(),
                made: 1_798_675_200 - i as u64 * 86_400,
                ..Details::default()
            };
            full.add(data.get_ref(), details).unwrap();
        }
        let damaged = folder.join("full/2026-12-31-0123456789abcdef.png");
        std::fs::write(damaged, b"?").unwrap();
        // A file where the folder should be.
        std::fs::write(folder.join("unreadable"), b"").unwrap();
        let ids: Vec<String> = full.list().pictures.into_iter().map(|p| p.id).collect();
        for (language, code) in [(Language::English, "en"), (Language::French, "fr")] {
            crate::i18n::set(language);
            for (scene, selected, delete, off) in [
                ("empty", 0, false, false),
                ("full", 1, false, false),
                ("off", 1, false, true),
                ("several", 3, false, false),
                ("delete", 2, true, false),
                ("delete-one", 1, true, false),
                ("unreadable", 0, false, false),
            ] {
                // One window for each theme's context.
                let windows: RefCell<HashMap<bool, Manager>> = RefCell::default();
                let path = format!("{dir}/pictures-{scene}-{code}.png");
                crate::ui::preview::render(&path, egui::vec2(900.0, 600.0), |ui| {
                    // The dialogs fade in: drawn at once here.
                    ui.ctx().all_styles_mut(|s| s.animation_time = 0.0);
                    let mut windows = windows.borrow_mut();
                    let manager = windows.entry(ui.visuals().dark_mode).or_insert_with(|| {
                        let name = match scene {
                            "empty" | "unreadable" => scene,
                            _ => "full",
                        };
                        let library = Library::new(folder.join(name));
                        let mut manager = Manager::new(ui.ctx(), Some(library));
                        manager.load_now(ui.ctx(), &ids);
                        manager.selected = ids.iter().take(selected).cloned().collect();
                        if delete {
                            manager.ask_delete();
                        }
                        manager
                    });
                    let why = off.then(|| tr!("ADD_PICTURE_OFF_NO_PROJECT"));
                    manager.show(ui.ctx(), why);
                });
            }
        }
        crate::i18n::set(Language::English);
        std::fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn only_so_many_textures_are_kept_out_of_sight() {
        let ctx = egui::Context::default();
        let mut manager = Manager::new(&ctx, None);
        let ids: Vec<String> = (0..KEPT + 50).map(|i| i.to_string()).collect();
        for id in &ids {
            manager.thumbs.insert(id.clone(), Thumb::Failed);
        }
        let in_sight = &ids[..10];
        manager.trim(in_sight);
        assert_eq!(manager.thumbs.len(), KEPT + 10);
        assert!(in_sight.iter().all(|id| manager.thumbs.contains_key(id)));
    }

    #[test]
    fn a_picture_that_is_gone_loses_its_texture() {
        let ctx = egui::Context::default();
        let mut manager = Manager::new(&ctx, None);
        manager.thumbs.insert("gone".into(), Thumb::Failed);
        // Read again, without it.
        let (sender, received) = mpsc::channel();
        manager.listing = Some(received);
        sender.send(Listing::default()).unwrap();
        manager.update(&ctx);
        assert!(manager.thumbs.is_empty());
    }

    #[test]
    fn search_finds_names_and_prompts() {
        let details = Details {
            name: "Koi pond".into(),
            prompt: "Neon city at night".into(),
            service: "google".into(),
            ..Details::default()
        };
        for (search, expected) in [
            ("", true),
            ("koi", true),
            (" NEON ", true),
            ("at night", true),
            ("google", false),
            ("dragon", false),
        ] {
            assert_eq!(found(&details, search), expected, "{search}");
        }
        // A sigma ending a word has a lowercase of its own.
        for (name, search) in [("ΟΔΟΣ", "ΟΔΟΣ"), ("οδος", "ΟΔΟΣ"), ("ΟΔΟΣ", "οδος")]
        {
            let details = Details {
                name: name.into(),
                ..Details::default()
            };
            assert!(found(&details, search), "{search} in {name}");
        }
    }
}
