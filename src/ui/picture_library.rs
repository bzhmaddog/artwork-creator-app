//! Tools > Picture library: every picture the assistant's service made and every image it found, to
//! search, rename, export and delete them, or add one to the artwork. Modal, laid out as the
//! template manager is.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use egui::{Align, Layout, RichText, Ui};
use image::ImageFormat;

use crate::app::{danger_button, dialog, dialog_button_row};
use crate::assistant::pictures::Service;
use crate::files::found::{Found, Kept};
use crate::files::pictures::{Library, Picture, date};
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
    Add(Item),
    Export(Item),
    Report(Picture),
    /// The page an image found is on.
    OpenPage(String),
    /// The folder of the pictures generated, or of the images found.
    OpenFolder(PathBuf),
    /// Something couldn't be done: what the user is told.
    Error(String),
}

/// An image of the library: one that a service made, or one found.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Generated(Picture),
    Found(Kept),
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Generated(picture) => &picture.id,
            Item::Found(kept) => &kept.id,
        }
    }

    /// The name it is shown by.
    pub fn name(&self) -> Cow<'_, str> {
        let name = match self {
            Item::Generated(picture) => Cow::Borrowed(picture.details.name.trim()),
            Item::Found(kept) => Cow::Owned(kept.details.title()),
        };
        if name.is_empty() {
            Cow::Borrowed(tr!("PICTURE_UNTITLED"))
        } else {
            name
        }
    }

    pub fn format(&self) -> ImageFormat {
        match self {
            Item::Generated(picture) => picture.format,
            Item::Found(kept) => kept.format,
        }
    }

    fn px(&self) -> [u32; 2] {
        match self {
            Item::Generated(picture) => picture.px,
            Item::Found(kept) => kept.px,
        }
    }

    fn bytes(&self) -> u64 {
        match self {
            Item::Generated(picture) => picture.bytes,
            Item::Found(kept) => kept.bytes,
        }
    }

    /// When it was made or found, in seconds since 1970.
    fn since(&self) -> u64 {
        match self {
            Item::Generated(picture) => picture.details.made,
            Item::Found(kept) => kept.details.came,
        }
    }

    /// Whether `search` is in what is told of it. Asked of each every frame: nothing is copied.
    fn matches(&self, search: &str) -> bool {
        let search: String = lowercase(search.trim()).collect();
        let has = |text: &str| contains_lowercase(text, &search);
        search.is_empty()
            || match self {
                Item::Generated(picture) => has(&self.name()) || has(&picture.details.prompt),
                Item::Found(kept) => {
                    let d = &kept.details;
                    has(&d.description) || has(&d.site) || d.words.iter().any(|words| has(words))
                }
            }
    }
}

/// Which images are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Generated,
    Found,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Filter::All => tr!("SHOW_ALL_PICTURES"),
            Filter::Generated => tr!("SHOW_GENERATED_PICTURES"),
            Filter::Found => tr!("SHOW_FOUND_IMAGES"),
        }
    }

    fn has(self, item: &Item) -> bool {
        match self {
            Filter::All => true,
            Filter::Generated => matches!(item, Item::Generated(_)),
            Filter::Found => matches!(item, Item::Found(_)),
        }
    }
}

/// What the library holds.
#[derive(Clone, Debug, Default)]
struct Held {
    /// The newest first.
    items: Vec<Item>,
    /// How many of the pictures generated can't be shown, and why their folder can't be read.
    unreadable: usize,
    error: Option<String>,
}

/// The two folders, read together.
#[derive(Clone, Default)]
struct Stores {
    /// None without a data folder.
    library: Option<Arc<Library>>,
    found: Option<Arc<Found>>,
}

impl Stores {
    fn list(&self) -> Held {
        let listing = self.library.as_ref().map(|l| l.list()).unwrap_or_default();
        let found = self.found.as_ref().map(|f| f.list()).unwrap_or_default();
        let mut items: Vec<Item> = (listing.pictures.into_iter().map(Item::Generated))
            .chain(found.into_iter().map(Item::Found))
            .collect();
        items.sort_by(|a, b| (b.since(), b.id()).cmp(&(a.since(), a.id())));
        Held {
            items,
            unreadable: listing.unreadable,
            error: listing.error,
        }
    }

    fn thumbnail(&self, id: &str, found: bool) -> Option<image::RgbaImage> {
        if found {
            self.found.as_ref()?.thumbnail(id)
        } else {
            self.library.as_ref()?.thumbnail(id)
        }
    }

    /// Deletes `items`; why some couldn't be.
    fn delete(&self, items: &[Item]) -> Option<String> {
        let (mut generated, mut found) = (Vec::new(), Vec::new());
        for item in items {
            match item {
                Item::Generated(picture) => generated.push(picture.id.clone()),
                Item::Found(kept) => found.push(kept.id.clone()),
            }
        }
        let errors = [
            self.library
                .as_ref()
                .and_then(|l| l.delete(&generated).err()),
            self.found.as_ref().and_then(|f| f.delete(&found).err()),
        ];
        let errors: Vec<String> = errors.into_iter().flatten().collect();
        (!errors.is_empty()).then(|| errors.join("\n"))
    }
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
    items: Vec<Item>,
    /// They are all the images found.
    all_found: bool,
    /// Just asked: Cancel takes the focus.
    new: bool,
}

pub struct Manager {
    stores: Stores,
    /// The library being read; None once it is.
    listing: Option<Receiver<Held>>,
    /// It changed while being read: read again.
    stale: bool,
    /// Shared, to draw from while the window changes.
    listed: Option<Arc<Held>>,
    thumbs: HashMap<String, Thumb>,
    search: String,
    filter: Filter,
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
    pub fn new(ctx: &egui::Context, library: Option<Library>, found: Option<Found>) -> Self {
        let mut manager = Self {
            stores: Stores {
                library: library.map(Arc::new),
                found: found.map(Arc::new),
            },
            listing: None,
            stale: false,
            listed: None,
            thumbs: HashMap::new(),
            search: String::new(),
            filter: Filter::default(),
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

    /// Reads the library again, on a thread: it opens every picture.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if self.listing.is_some() {
            self.stale = true;
            return;
        }
        let stores = self.stores.clone();
        let (sender, received) = mpsc::channel();
        self.listing = Some(received);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(stores.list());
            ctx.request_repaint();
        });
    }

    fn update(&mut self, ctx: &egui::Context) {
        match self.listing.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(read) => {
                self.listing = None;
                if let Ok(listing) = read {
                    let ids: BTreeSet<&str> = listing.items.iter().map(Item::id).collect();
                    self.selected.retain(|id| ids.contains(id.as_str()));
                    self.thumbs.retain(|id, _| ids.contains(id.as_str()));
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
        let Some(listed) = &self.listed else {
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
            let found = (listed.items.iter()).any(|i| i.id() == id && Filter::Found.has(i));
            let (stores, id, ctx) = (self.stores.clone(), id.clone(), ctx.clone());
            std::thread::spawn(move || {
                let image = stores.thumbnail(&id, found).map(|small| {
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

    /// The images of `listed` that the filter and the search leave, in the order picked.
    fn shown<'a>(&self, listed: &'a Held) -> Vec<&'a Item> {
        let mut shown: Vec<&Item> = (listed.items.iter())
            .filter(|item| self.filter.has(item) && item.matches(&self.search))
            .collect();
        match self.sort {
            Sort::Newest => {}
            Sort::Oldest => shown.reverse(),
            Sort::Name => shown.sort_by_cached_key(|item| item.name().to_lowercase()),
        }
        shown
    }

    /// Those selected among the images shown: what a search or the filter hides isn't acted on.
    fn picked<'a>(&self, shown: &[&'a Item]) -> Vec<&'a Item> {
        let selected = shown.iter().filter(|p| self.selected.contains(p.id()));
        selected.copied().collect()
    }

    fn click(&mut self, id: &str, shown: &[&Item], modifiers: egui::Modifiers) {
        let at = |id: &str| shown.iter().position(|p| p.id() == id);
        let from = self.anchor.as_deref().and_then(at);
        match (from, at(id)) {
            (Some(from), Some(to)) if modifiers.shift => {
                let range = &shown[from.min(to)..=from.max(to)];
                self.selected = range.iter().map(|p| p.id().to_owned()).collect();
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

    /// Starts typing the name of the picture selected, if one is; an image found has none.
    pub fn rename_selected(&mut self) {
        let Some(listed) = self.listed.clone() else {
            return;
        };
        if let [Item::Generated(picture)] = &self.picked(&self.shown(&listed))[..] {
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
            self.deleting = Some(Deleting {
                items: picked.into_iter().cloned().collect(),
                all_found: false,
                new: true,
            });
        }
    }

    /// Asks whether to delete all the images found, those that the search hides too.
    fn ask_delete_found(&mut self) {
        let Some(listed) = &self.listed else {
            return;
        };
        let found = listed.items.iter().filter(|i| Filter::Found.has(i));
        self.deleting = Some(Deleting {
            items: found.cloned().collect(),
            all_found: true,
            new: true,
        });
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
        let unreadable = listed.unreadable;
        if listed.items.is_empty() {
            let top = ui.cursor().top();
            match (&listed.error, &self.stores.library) {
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
        self.filters(ui, &listed);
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
                    self.cards(ui, &listed, &shown, wanted);
                });
                ui.add_space(BLOCK_GAP);
                self.bottom_row(ui, unreadable, outcome);
            });
            column(ui, PANE_WIDTH, &mut |ui| {
                self.pane(ui, &shown, add_off, wanted, outcome)
            });
        });
    }

    /// Open folder, with how many files can't be shown when some can't; for the images found, a
    /// button to delete them all.
    fn bottom_row(&mut self, ui: &mut Ui, unreadable: usize, outcome: &mut Outcome) {
        let found = self.filter == Filter::Found;
        let folder = if found {
            self.stores.found.as_ref().map(|f| f.folder())
        } else {
            self.stores.library.as_ref().map(|l| l.folder())
        };
        let Some(folder) = folder.map(Path::to_owned) else {
            return;
        };
        let top = ui.cursor().top();
        let mut open = |ui: &mut Ui| {
            if ui.button(tr!("OPEN_PICTURES_FOLDER")).clicked() {
                *outcome = Outcome::OpenFolder(folder.clone());
            }
        };
        if found {
            let any = (self.listed.iter()).any(|l| l.items.iter().any(|i| Filter::Found.has(i)));
            let mut delete = false;
            ui.horizontal(|ui| {
                open(ui);
                let button = danger_button(tr!("DELETE_ALL_FOUND_IMAGES"));
                delete = ui.add_enabled(any, button).clicked();
            });
            if delete {
                self.ask_delete_found();
            }
        } else if unreadable > 0 {
            let text = tr_n!("PICTURES_UNREADABLE", unreadable);
            callout_with(ui, Tone::Warning, &text, open);
        } else {
            open(ui);
        }
        // For the next frame: the room left above it.
        self.bottom = ui.cursor().top() - top;
    }

    /// The search, which images, the order, and how much those take.
    fn filters(&mut self, ui: &mut Ui, listed: &Held) {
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
        });
        ui.horizontal(|ui| {
            for filter in [Filter::All, Filter::Generated, Filter::Found] {
                ui.selectable_value(&mut self.filter, filter, filter.label());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (mut count, mut bytes) = (0, 0);
                for item in listed.items.iter().filter(|i| self.filter.has(i)) {
                    count += 1;
                    bytes += item.bytes();
                }
                let count = tr_n!("PICTURE_COUNT", count);
                ui.weak(tr!("PICTURE_TOTAL", count = count, size = size_text(bytes)));
            });
        });
    }

    fn cards(&mut self, ui: &mut Ui, listed: &Held, shown: &[&Item], wanted: &mut Vec<String>) {
        if let Some(e) = &listed.error
            && self.filter != Filter::Found
        {
            callout(ui, Tone::Error, e);
            ui.add_space(BLOCK_GAP);
            if shown.is_empty() {
                return;
            }
        }
        if shown.is_empty() {
            let any = listed.items.iter().any(|i| self.filter.has(i));
            let why = match self.filter {
                Filter::Generated if !any => tr!("NO_PICTURES"),
                Filter::Found if !any => tr!("NO_FOUND_IMAGES"),
                _ => tr!("NO_PICTURES_MATCH"),
            };
            callout(ui, Tone::Info, why);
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
                                clicked = Some(picture.id().to_owned());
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
    fn card(&self, ui: &mut Ui, picture: &Item, width: f32, wanted: &mut Vec<String>) -> bool {
        let selected = self.selected.contains(picture.id());
        let mut frame = templates::card_frame(ui);
        if selected {
            templates::mark_card(ui, &mut frame);
        }
        let response = frame.show(ui, |ui| {
            ui.set_width(width);
            ui.vertical(|ui| {
                let thumb = self.thumb(picture.id());
                templates::picture(ui, &thumb, width, PICTURE_RATIO);
                ui.add_space(TEXT_GAP);
                let text = RichText::new(picture.name()).strong();
                ui.add(egui::Label::new(text).truncate());
            });
        });
        let rect = response.response.rect;
        if ui.is_rect_visible(rect) {
            wanted.push(picture.id().to_owned());
        }
        let id = ui.scope_id().with(picture.id());
        let response = ui.interact(rect, id, egui::Sense::click());
        templates::card_hover(ui, response).clicked()
    }

    /// What is told of the picture selected, and what can be done with it.
    fn pane(
        &mut self,
        ui: &mut Ui,
        shown: &[&Item],
        add_off: Option<&str>,
        wanted: &mut Vec<String>,
        outcome: &mut Outcome,
    ) {
        let picked = self.picked(shown);
        // Gone, or another one picked.
        if let Some(renaming) = &self.renaming
            && !matches!(&picked[..], [p] if p.id() == renaming.id)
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
        wanted.insert(0, picture.id().to_owned());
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

    fn details(&mut self, ui: &mut Ui, picture: &Item, outcome: &mut Outcome) {
        let thumb = self.thumb(picture.id());
        templates::picture(ui, &thumb, ui.available_width(), PANE_RATIO);
        ui.add_space(TEXT_GAP);
        if self.renaming.is_some() {
            if let Some(e) = self.rename_field(ui) {
                *outcome = Outcome::Error(e);
            }
        } else {
            ui.add(egui::Label::new(RichText::new(picture.name()).strong()).wrap());
        }
        let [w, h] = picture.px();
        let format = picture.format().extensions_str()[0].to_uppercase();
        let size = size_text(picture.bytes());
        ui.weak(tr!(
            "PICTURE_DIMENSIONS",
            w = w,
            h = h,
            format = format,
            size = size
        ));
        let day = Some(picture.since()).filter(|&since| since > 0).map(date);
        let details = match picture {
            Item::Generated(picture) => &picture.details,
            Item::Found(kept) => {
                let d = &kept.details;
                if !d.site.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr!("FOUND_IMAGE_FROM_SITE", site = d.site)).weak(),
                        )
                        .wrap(),
                    );
                }
                if let Some(day) = day {
                    ui.weak(tr!("FOUND_IMAGE_SINCE", day = day));
                }
                if d.used > 0 {
                    ui.weak(tr!("FOUND_IMAGE_LAST_USED", day = date(d.used)));
                }
                if !d.words.is_empty() {
                    ui.add_space(TEXT_GAP);
                    let words = tr!("FOUND_IMAGE_WORDS", words = d.words.join(", "));
                    ui.add(egui::Label::new(words).wrap());
                }
                return;
            }
        };
        let service = Service::from_id(&details.service)
            .map_or_else(|| details.service.clone(), |s| s.name().to_owned());
        let origin: Vec<String> = [Some(service), day]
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
        picture: &Item,
        add_off: Option<&str>,
        outcome: &mut Outcome,
    ) {
        let add = egui::Button::new(tr!("ADD_PICTURE_TO_ARTWORK"));
        let add = ui.add_enabled(add_off.is_none(), add);
        if add.clicked() {
            *outcome = Outcome::Add(picture.clone());
        }
        if let Some(why) = add_off {
            add.on_disabled_hover_text(why);
        }
        ui.horizontal_wrapped(|ui| {
            let picture = match picture {
                Item::Generated(picture) => picture,
                Item::Found(kept) => {
                    let page = kept.details.web_page();
                    let button = egui::Button::new(tr!("OPEN_IMAGE_PAGE"));
                    if ui.add_enabled(page.is_some(), button).clicked()
                        && let Some(page) = page
                    {
                        *outcome = Outcome::OpenPage(page.to_owned());
                    }
                    return;
                }
            };
            if ui.button(tr!("RENAME_PICTURE")).clicked() {
                self.rename_selected();
            }
            let prompt = &picture.details.prompt;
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
        // Only what a service made is its own to answer for.
        let Item::Generated(picture) = picture else {
            return;
        };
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
        let picture = listed.items.iter_mut().find_map(|item| match item {
            Item::Generated(picture) if picture.id == id => Some(picture),
            _ => None,
        })?;
        if text.is_empty() || text == picture.details.name {
            return None;
        }
        if let Err(e) = self.stores.library.as_ref()?.rename(&id, text) {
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
            let question = match &deleting.items[..] {
                all if deleting.all_found => {
                    let count = tr_n!("PICTURE_COUNT", all.len());
                    let size = size_text(all.iter().map(Item::bytes).sum());
                    tr!("CONFIRM_DELETE_FOUND_IMAGES", count = count, size = size)
                }
                [one] if has_name(one) => {
                    tr!("CONFIRM_DELETE_NAMED_PICTURE", name = one.name())
                }
                several => tr_n!("CONFIRM_DELETE_PICTURES", several.len()).to_string(),
            };
            ui.strong(question);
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
        let deleting = self.deleting.take()?;
        let error = match &self.stores.found {
            // Those that can't be shown too.
            Some(found) if deleting.all_found => found.clear().err(),
            _ => self.stores.delete(&deleting.items),
        };
        self.refresh(ctx);
        error
    }
}

/// Whether `item` has a name of its own.
fn has_name(item: &Item) -> bool {
    match item {
        Item::Generated(picture) => !picture.details.name.trim().is_empty(),
        Item::Found(kept) => !kept.details.title().is_empty(),
    }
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
    use crate::files::found;
    use crate::files::pictures::Details;
    use crate::i18n::Language;

    impl Manager {
        /// Waits for the library to be read, and for the thumbnails of `ids` to be.
        fn load_now(&mut self, ctx: &egui::Context, ids: &[String]) {
            while self.is_busy() || ids.iter().any(|id| !self.thumbs.contains_key(id)) {
                self.update(ctx);
                if self.listed.as_ref().is_some_and(|l| l.items.is_empty()) {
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
        let kept = Found::new(folder.join("found"));
        let found_ids: Vec<String> = ["Koi seen from above", "", "A dragon's head in ink"]
            .iter()
            .enumerate()
            .map(|(i, description)| {
                let mut data = std::io::Cursor::new(Vec::new());
                image::RgbImage::from_fn(500, 300 + 100 * i as u32, |x, y| {
                    image::Rgb([(i * 90) as u8, (x / 2) as u8, (y / 2) as u8])
                })
                .write_to(&mut data, ImageFormat::Png)
                .unwrap();
                let details = found::Details {
                    words: vec!["koi pond".into(), "carp top view".into()],
                    description: (*description).into(),
                    page: "https://ponds.example/koi".into(),
                    site: "ponds.example".into(),
                    ..Default::default()
                };
                kept.add(data.get_ref(), details).unwrap().id
            })
            .collect();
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
                ("all", 1, false, false),
                ("found", 1, false, false),
                ("delete-found", 0, true, false),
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
                        let with_found = matches!(scene, "all" | "found" | "delete-found");
                        let found = with_found.then(|| Found::new(folder.join("found")));
                        let mut manager = Manager::new(ui.ctx(), Some(library), found);
                        let mut ids = ids.clone();
                        if with_found {
                            ids.splice(0..0, found_ids.iter().cloned());
                        }
                        if with_found && scene != "all" {
                            manager.filter = Filter::Found;
                            ids.clone_from(&found_ids);
                        }
                        manager.load_now(ui.ctx(), &ids);
                        manager.selected = ids.iter().take(selected).cloned().collect();
                        if scene == "delete-found" {
                            manager.ask_delete_found();
                        } else if delete {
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
        let mut manager = Manager::new(&ctx, None, None);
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
        let mut manager = Manager::new(&ctx, None, None);
        manager.thumbs.insert("gone".into(), Thumb::Failed);
        // Read again, without it.
        let (sender, received) = mpsc::channel();
        manager.listing = Some(received);
        sender.send(Held::default()).unwrap();
        manager.update(&ctx);
        assert!(manager.thumbs.is_empty());
    }

    fn generated(details: Details) -> Item {
        Item::Generated(Picture {
            id: String::new(),
            details,
            format: ImageFormat::Png,
            px: [1, 1],
            bytes: 1,
        })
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
            assert_eq!(
                generated(details.clone()).matches(search),
                expected,
                "{search}"
            );
        }
        // A sigma ending a word has a lowercase of its own.
        for (name, search) in [("ΟΔΟΣ", "ΟΔΟΣ"), ("οδος", "ΟΔΟΣ"), ("ΟΔΟΣ", "οδος")]
        {
            let details = Details {
                name: name.into(),
                ..Details::default()
            };
            assert!(generated(details).matches(search), "{search} in {name}");
        }
    }
}
