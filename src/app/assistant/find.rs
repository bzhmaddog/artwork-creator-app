//! The images that the assistant finds: what its searches start from, and putting one in the
//! artwork. An image is read on a thread, which the request waits for.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::picture::{Decoded, Place, decode};
use super::*;
pub(super) use crate::assistant::find::Answer;
use crate::assistant::find::settings::Settings as FindSettings;
use crate::assistant::find::{Candidate, Places, SHEETS, Source, dpi, image as ready, lock};
use crate::assistant::tools::{At, Drawing, Filling, Find, PlaceImage};
use crate::document::shape::{Shape, ShapeKind};

/// An image being read, to be placed for the request that waits for it.
pub(super) struct Placing {
    /// The model's call, to answer.
    pub(super) call: String,
    shown: Shown,
    /// The [History::project] it is for.
    project: u64,
    /// What could be read when it was asked for.
    settings: FindSettings,
    read: Receiver<Result<Ready, String>>,
}

/// An image as its thread hands it over.
pub(super) enum Ready {
    Image(Box<Decoded>),
    Drawing(Drawing),
}

/// An image found that was placed, or is only offered, with others for its place.
pub(crate) struct Shown {
    pub(crate) id: u64,
    /// The layer it is in; none for an offer that wasn't taken.
    pub(crate) layer: Option<u64>,
    /// It wasn't placed for the user, who can add one as long as none is there.
    pub(crate) offer: bool,
    pub(crate) place: Place,
    /// All of it shows: it is fitted there, not cropped.
    pub(crate) whole: bool,
    /// What its layer is called.
    pub(crate) name: String,
    /// The one the model chose, those it offers, then the others found with it.
    pub(crate) images: Vec<Candidate>,
    /// How many of them are shown.
    pub(crate) visible: usize,
    /// Small copies of those shown, by their ids.
    thumbnails: HashMap<String, Thumbnail>,
    /// What the layer held with each image, by its id.
    put: Vec<(String, Held)>,
    /// The image that the model knows to be there.
    told: Option<String>,
}

/// How many images are shown at once.
pub(crate) const ROW: usize = 4;
/// The most small copies read at once.
const LOADING: usize = 4;

pub(crate) enum Thumbnail {
    Loading(Receiver<Option<ColorImage>>),
    Ready(egui::TextureHandle),
    Failed,
}

/// What tells that an image is in a layer.
enum Held {
    /// The layer has this very file.
    File(Arc<Vec<u8>>),
    /// The layer or group has shapes of the drawing's, these, and nothing else.
    Drawing(Vec<Drawn>),
}

/// A shape of a drawing. An undo gives numbers back, and another layer can then have its own: what
/// it is called or its outline tells it too, of which the user may change one.
struct Drawn {
    id: u64,
    name: String,
    kind: ShapeKind,
    size: P2,
    points: Vec<P2>,
}

impl Drawn {
    fn of(layer: &Layer) -> Option<Self> {
        let shape = layer.shape.as_ref()?;
        Some(Self {
            id: layer.id,
            name: layer.name.clone(),
            kind: shape.kind,
            size: shape.size,
            points: shape.points.clone(),
        })
    }

    fn is(&self, layer: &Layer) -> bool {
        let same = |shape: &Shape| {
            self.kind == shape.kind
                && (self.name == layer.name
                    || (self.size == shape.size && self.points == shape.points))
        };
        self.id == layer.id && layer.shape.as_deref().is_some_and(same)
    }
}

/// The layers of the node `id`, or that layer itself.
fn layers_in(doc: &Document, id: u64) -> Vec<&Layer> {
    let Some(path) = doc.path_of(id) else {
        return Vec::new();
    };
    let leaves = doc.leaves().into_iter();
    leaves
        .filter(|leaf| leaf.path.starts_with(&path))
        .map(|leaf| leaf.layer)
        .collect()
}

/// An image that the user puts where another is, being read.
pub(super) struct Using {
    /// The [Shown]'s and the image's.
    shown: u64,
    image: String,
    /// The [History::project] it is for.
    project: u64,
    read: Receiver<Result<Ready, String>>,
}

impl Shown {
    /// The image that is in the artwork now, by its place among `images`.
    pub(crate) fn in_use(&self, doc: &Document) -> Option<usize> {
        let id = self.layer?;
        let node = doc.node(id)?;
        let is_there = |held: &Held| match held {
            Held::File(data) => (node.as_layer())
                .and_then(|l| l.data.as_ref())
                .is_some_and(|d| Arc::ptr_eq(d, data)),
            Held::Drawing(drawn) => {
                let layers = layers_in(doc, id);
                !layers.is_empty() && layers.iter().all(|l| drawn.iter().any(|d| d.is(l)))
            }
        };
        // The last put first: one undone may have had the same numbers.
        let (image, _) = self.put.iter().rev().find(|(_, held)| is_there(held))?;
        self.images.iter().position(|c| c.id == *image)
    }

    /// The layer whose image would be replaced; none when one would be added.
    fn target(&self, doc: &Document) -> Option<u64> {
        self.layer
            .filter(|_| !self.offer || self.in_use(doc).is_some())
    }

    /// Why none of the others can be used now, if none can.
    pub(crate) fn use_off(
        &self,
        doc: &Document,
        running: bool,
        free: bool,
    ) -> Option<&'static str> {
        if running {
            return Some(tr!("ADD_PICTURE_OFF_ASSISTANT"));
        }
        match self.target(doc) {
            Some(id) if doc.node(id).is_none() => Some(tr!("USE_FOUND_IMAGE_OFF_DELETED")),
            Some(id) if tools::all_unlocked(doc, id).is_err() => {
                Some(tr!("USE_FOUND_IMAGE_OFF_LOCKED"))
            }
            // Another's, or with something of the user's in it: it isn't to be lost.
            Some(_) if self.in_use(doc).is_none() => Some(tr!("USE_FOUND_IMAGE_OFF_CHANGED")),
            _ if !free => Some(tr!("ADD_PICTURE_OFF_BUSY")),
            _ => None,
        }
    }

    /// What an image prints at there; None for a drawing.
    pub(crate) fn dpi(&self, doc: &Document, at: usize) -> Option<f32> {
        if self.in_use(doc) == Some(at) {
            return doc.layer(self.layer?)?.print_dpi();
        }
        let px = self.images[at].px?;
        Some(dpi(px, self.place.size, !self.whole))
    }

    pub(crate) fn thumbnail(&self, image: &str) -> Option<&Thumbnail> {
        self.thumbnails.get(image)
    }

    fn filling(&self) -> Filling {
        match (self.whole, self.place.is_covered()) {
            (true, _) => Filling::Whole,
            (false, true) => Filling::Covering,
            (false, false) => Filling::Cropped,
        }
    }

    /// The proportions that an image is to be cropped to, for the layer as it now is.
    fn crop(&self, doc: &Document) -> Option<P2> {
        let filling = self.filling();
        let layer = self.target(doc).and_then(|id| doc.layer(id));
        match layer.filter(|l| l.data.is_some()) {
            // It keeps its corners, whatever the image.
            Some(l) if l.transform.is_distorted() && filling != Filling::Whole => {
                Some(l.size_mm().map(f32::abs))
            }
            Some(l) if filling == Filling::Cropped => Some(l.size_mm().map(f32::abs)),
            _ => (filling == Filling::Cropped).then_some(self.place.size),
        }
    }

    /// Notes what the layer now holds: the image `image`.
    fn note(&mut self, doc: &Document, image: &str) {
        let held = match self.layer.and_then(|id| doc.node(id)) {
            Some(node) => match node.as_layer().and_then(|l| l.data.as_ref()) {
                Some(data) => Held::File(data.clone()),
                None => {
                    let layers = layers_in(doc, node.id()).into_iter();
                    Held::Drawing(layers.filter_map(Drawn::of).collect())
                }
            },
            None => return,
        };
        self.put.push((image.to_owned(), held));
    }
}

impl ArtworkApp {
    /// Where the images kept are.
    fn image_places(&self) -> Places {
        Places {
            found: self.pictures.found.clone(),
            generated: self.pictures.folder().map(Path::to_owned),
        }
    }

    /// Tells the conversation where it may look now.
    pub(super) fn update_find_settings(&self) {
        let mut finds = lock(&self.assistant.finds);
        if finds.settings != self.find_settings {
            finds.settings = self.find_settings.clone();
        }
    }

    /// The search that the model asks for; why not, for it, otherwise.
    pub(super) fn find_images(&self, ask: Find) -> Result<Search, String> {
        if ask.web {
            return Err(
                "the app can't search the web yet: use what is on the computer, and if \
                        nothing there fits, say so"
                    .into(),
            );
        }
        self.update_find_settings();
        Ok(Search {
            query: ask.query,
            size: self.place_at(ask.at)?.size,
            sees: self.assistant.settings.sees_images,
            places: self.image_places(),
            finds: self.assistant.finds.clone(),
        })
    }

    fn place_at(&self, at: At) -> Result<Place, String> {
        match at {
            At::Area(area) => self.picture_place(Some(area)),
            At::Panel | At::Layer(_) => self.picture_place(None),
        }
    }

    /// Whether the model may see the images in the folders, and can.
    fn sees_files(&self) -> bool {
        self.find_settings.look && self.assistant.settings.sees_images
    }

    /// The images that the model asks to see; why not, for it, otherwise.
    pub(super) fn look_at_images(&mut self, ids: &[String]) -> Result<LookAt, String> {
        self.update_find_settings();
        if !self.assistant.settings.sees_images {
            return Err("this model isn't shown images: go by their names".into());
        }
        let mut images: Vec<Candidate> = Vec::new();
        {
            let finds = lock(&self.assistant.finds);
            for id in ids {
                let image = finds.get(id)?;
                if !images.contains(image) {
                    images.push(image.clone());
                }
            }
        }
        let is_file = |c: &Candidate| matches!(c.source, Source::File(_));
        if !self.find_settings.look && images.iter().any(is_file) {
            return Err(
                "the user doesn't let you see the images in the folders: they can in Edit > \
                        Preferences, Assistant, under Finding images. Go by their names"
                    .into(),
            );
        }
        let State::Running(running) = &mut self.assistant.state else {
            return Err(assistant::STOPPED.into());
        };
        if running.sheets == SHEETS {
            return Err(format!(
                "{SHEETS} sheets at most for a message: choose among those seen, or ask the user"
            ));
        }
        running.sheets += 1;
        Ok(LookAt {
            images,
            places: self.image_places(),
            finds: self.assistant.finds.clone(),
        })
    }

    /// Starts to place an image found: None, and the request waits for it. One that the model may
    /// not see is only offered: what to tell it.
    pub(super) fn place_image(
        &mut self,
        ctx: &egui::Context,
        call: &Call,
        ask: PlaceImage,
    ) -> Result<Option<String>, String> {
        self.update_find_settings();
        let place = self.place_at(ask.at)?;
        let mut described = Vec::new();
        let images = {
            let finds = lock(&self.assistant.finds);
            for (id, text) in ask.descriptions {
                // Those of the user's own files aren't kept.
                if let Source::Kept(kept) = &finds.get(&id)?.source {
                    described.push((kept.clone(), text));
                }
            }
            let ids = std::iter::once(&ask.id).chain(&ask.others);
            ids.map(|id| finds.get(id).cloned())
                .collect::<Result<Vec<_>, _>>()?
        };
        let source = images[0].source.clone();
        let visible = images.len();
        let mut images = images;
        for other in lock(&self.assistant.finds).beside(&ask.id) {
            if images.iter().all(|c| c.id != other.id) {
                images.push(other);
            }
        }
        let mut shown = Shown {
            id: self.pictures.next_id(),
            layer: None,
            offer: false,
            place,
            whole: ask.whole,
            name: ask.name,
            images,
            visible,
            thumbnails: HashMap::new(),
            put: Vec::new(),
            told: None,
        };
        let places = self.image_places();
        if matches!(source, Source::File(_)) && !self.sees_files() {
            shown.offer = true;
            if let Some(entry) = self.assistant.entries.last_mut() {
                entry.found.push(shown);
            }
            return Ok(Some(
                "Not added: you can't see the images in the folders, or may not, and it would then be \
                 in the artwork. It is offered to the user in the chat, with the others: a click adds the \
                 one they choose. Say so"
                    .into(),
            ));
        }
        let finds = self.assistant.finds.clone();
        let (name, crop) = (shown.name.clone(), shown.crop(&self.doc));
        let read = read(ctx, name, (place, crop), source, places, finds, described);
        let placing = Placing {
            call: call.id.clone(),
            shown,
            project: self.history.project(),
            settings: self.find_settings.clone(),
            read,
        };
        if let State::Running(running) = &mut self.assistant.state {
            running.card = Some(Card::Placing(Box::new(placing)));
        }
        Ok(None)
    }

    /// Places the image that the request waits for, once it is read.
    pub(super) fn poll_images_found(&mut self, ctx: &egui::Context) {
        self.poll_image_used(ctx);
        let State::Running(running) = &mut self.assistant.state else {
            return;
        };
        let Some(Card::Placing(placing)) = &running.card else {
            return;
        };
        // Nothing changes before the recovery copy is on disk.
        if self.autosave.is_copying() {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        let read = match placing.read.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(read) => read,
            Err(TryRecvError::Disconnected) => Err(DAMAGED.to_owned()),
        };
        let Some(Card::Placing(placing)) = running.card.take() else {
            return;
        };
        let Placing {
            call,
            shown,
            project,
            settings,
            ..
        } = *placing;
        let allowed = self.still_allowed(&shown.images[0].source, &settings);
        let answer = read.and_then(|ready| {
            if project != self.history.project() {
                return Err("another project was opened".into());
            }
            if !allowed {
                return Err("the user no longer allows this image to be used".into());
            }
            self.add_found(ctx, shown, ready)
        });
        let answer = answer.map_err(|why| format!("The image isn't added: {why}"));
        self.assistant.results.push(Answered::new(&call, answer));
    }

    /// Whether an image asked for with `settings` may be placed with those of now.
    fn still_allowed(&self, source: &Source, settings: &FindSettings) -> bool {
        let Source::File(path) = source else {
            return true;
        };
        let now = &self.find_settings.folders;
        // Its thread followed the links; here the disk isn't read, as it may not answer.
        let none_removed = settings.folders.iter().all(|folder| now.contains(folder));
        self.sees_files() && (none_removed || now.iter().any(|folder| path.starts_with(folder)))
    }

    /// Adds an image found as a change of the request going on; what to tell the model.
    fn add_found(
        &mut self,
        ctx: &egui::Context,
        mut shown: Shown,
        ready: Ready,
    ) -> Result<String, String> {
        let place = shown.place;
        let before = self.before_change();
        let (elements, shapes) = (self.elements(), self.template_shapes());
        let mut cx = Context {
            doc: &mut self.doc,
            selected: &mut self.selected,
            elements: &elements,
            shapes: &shapes,
            fonts: &self.fonts,
        };
        let change = match ready {
            Ready::Image(decoded) => {
                let Decoded {
                    mut layer, color, ..
                } = *decoded;
                layer.fit_to(place.center, place.size, !shown.whole);
                let change = tools::add_picture(&mut cx, layer, place.is_covered())?;
                if let Some(layer) = change.layer.and_then(|id| self.doc.layer_mut(id)) {
                    Self::set_image_texture(ctx, layer, color);
                }
                change
            }
            Ready::Drawing(drawing) => {
                let name = shown.name.clone();
                tools::add_drawing(&mut cx, drawing, name, place.is_covered())?
            }
        };
        shown.layer = change.layer;
        let told = self.changed(ctx, before, change)?;
        let image = shown.images[0].id.clone();
        shown.note(&self.doc, &image);
        shown.told = Some(image);
        if let Some(entry) = self.assistant.entries.last_mut() {
            entry.found.push(shown);
        }
        Ok(told)
    }

    fn shown(&mut self, id: u64) -> Option<&mut Shown> {
        let entries = self.assistant.entries.iter_mut();
        entries.flat_map(|e| &mut e.found).find(|s| s.id == id)
    }

    /// Shows more of the images found with those of the [Shown] `id`.
    pub(super) fn show_more_images(&mut self, id: u64) {
        if let Some(shown) = self.shown(id) {
            shown.visible = (shown.visible + ROW).min(shown.images.len());
        }
    }

    /// The page that the image in use comes from, if it is one to open.
    pub(super) fn page_of_image(&mut self, id: u64) -> Option<String> {
        let doc = self.doc.clone();
        let shown = self.shown(id)?;
        shown.page(&doc).map(str::to_owned)
    }

    /// Puts the image `at` of the [Shown] `id` where the one in use is, or adds it when it is an
    /// offer, once a thread has read it. Of two asked for, the last one.
    pub(super) fn use_image(&mut self, ctx: &egui::Context, id: u64, at: usize) {
        self.update_find_settings();
        let (running, free) = (self.assistant_running(), self.project_free());
        let places = self.image_places();
        let finds = self.assistant.finds.clone();
        let project = self.history.project();
        let entries = self.assistant.entries.iter();
        let Some(shown) = entries.flat_map(|e| &e.found).find(|s| s.id == id) else {
            return;
        };
        let Some(image) = shown.images.get(at) else {
            return;
        };
        if shown.use_off(&self.doc, running, free).is_some() {
            return;
        }
        if shown.in_use(&self.doc) == Some(at) {
            // Asked for after another that is still read.
            self.assistant.using = None;
            return;
        }
        let place = (shown.place, shown.crop(&self.doc));
        let source = image.source.clone();
        let read = read(
            ctx,
            shown.name.clone(),
            place,
            source,
            places,
            finds,
            Vec::new(),
        );
        self.assistant.using = Some(Using {
            shown: id,
            image: image.id.clone(),
            project,
            read,
        });
    }

    /// The [Shown] and the image that the user waits for.
    pub(super) fn image_awaited(&self) -> Option<(u64, &str)> {
        let using = self.assistant.using.as_ref()?;
        Some((using.shown, &using.image))
    }

    /// Puts the image that the user asked for in its place, as a step of its own.
    fn poll_image_used(&mut self, ctx: &egui::Context) {
        let Some(using) = &self.assistant.using else {
            return;
        };
        let same = using.project == self.history.project();
        // Not in the middle of a drag, nor of what is typed.
        if same && (self.is_editing(ctx) || !self.project_free()) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let read = match using.read.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(read) => read,
            Err(TryRecvError::Disconnected) => Err(DAMAGED.to_owned()),
        };
        let Some(Using { shown, image, .. }) = self.assistant.using.take() else {
            return;
        };
        let used = if same {
            read.map_err(|why| {
                log::warn!("an image found can't be used: {why}");
                tr!("FOUND_IMAGE_UNREADABLE").to_owned()
            })
            .and_then(|ready| self.put_image(ctx, shown, &image, ready))
        } else {
            Err(tr!("PICTURE_NOT_ADDED_TEXT").to_owned())
        };
        let Err(why) = used else {
            return;
        };
        let name = self
            .shown(shown)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let title = tr!("PICTURE_NOT_ADDED_TITLE", name = name);
        self.picture_toast(shown, Intent::Warning, &title, &why);
    }

    fn put_image(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        image: &str,
        ready: Ready,
    ) -> Result<(), String> {
        let before = self.before_change();
        let entries = self.assistant.entries.iter_mut();
        let shown = entries.flat_map(|e| &mut e.found).find(|s| s.id == id);
        let shown = shown.ok_or_else(|| tr!("PICTURE_NOT_ADDED_TEXT").to_owned())?;
        // Deleted or locked meanwhile.
        if let Some(why) = shown.use_off(&self.doc, false, true) {
            return Err(why.to_owned());
        }
        let (place, filling) = (shown.place, shown.filling());
        let bottom = place.is_covered();
        let target = shown.target(&self.doc);
        let mut color = None;
        let done = match (target, ready) {
            (Some(layer), Ready::Image(decoded)) => {
                color = Some(decoded.color);
                let picture = decoded.layer;
                tools::swap_image(&mut self.doc, layer, picture, place.size, filling)
                    .map(|()| layer)
            }
            (Some(layer), Ready::Drawing(drawing)) => {
                tools::swap_drawing(&mut self.doc, layer, drawing).map(|()| layer)
            }
            (None, Ready::Image(decoded)) => {
                color = Some(decoded.color);
                let mut layer = decoded.layer;
                layer.fit_to(place.center, place.size, filling != Filling::Whole);
                Ok(tools::insert_picture(
                    &mut self.doc,
                    &mut self.selected,
                    layer,
                    bottom,
                ))
            }
            (None, Ready::Drawing(drawing)) => {
                let name = shown.name.clone();
                let selected = &mut self.selected;
                Ok(tools::insert_drawing(
                    &mut self.doc,
                    selected,
                    drawing,
                    name,
                    bottom,
                ))
            }
        };
        let layer = done.map_err(|why| {
            log::warn!("an image found can't be used: {why}");
            tr!("PICTURE_NOT_ADDED_TEXT").to_owned()
        })?;
        shown.layer = Some(layer);
        shown.note(&self.doc, image);
        if let (Some(layer), Some(color)) = (self.doc.layer_mut(layer), color) {
            Self::set_image_texture(ctx, layer, color);
        }
        self.settle_formulas(ctx, &before.0);
        self.dirty = true;
        // A step at once: none is recorded while the chat's box has the keyboard.
        self.history.update(&self.doc, true);
        Ok(())
    }

    /// What to tell the model of the images that the user put in place of others since it last
    /// knew, with ids only: titles aren't the user's words.
    pub(super) fn note_images_used(&mut self) -> Option<String> {
        let mut notes = Vec::new();
        for shown in self.assistant.entries.iter_mut().flat_map(|e| &mut e.found) {
            let Some(at) = shown.in_use(&self.doc) else {
                continue;
            };
            let now = shown.images[at].id.clone();
            if shown.told.as_ref() == Some(&now) {
                continue;
            }
            let layer = shown.layer.unwrap_or_default();
            notes.push(match &shown.told {
                Some(before) => {
                    format!("layer {layer} now has the image {now} instead of {before}")
                }
                None => format!("the image {now} was added as layer {layer}"),
            });
            shown.told = Some(now);
        }
        (!notes.is_empty()).then(|| {
            format!(
                "(Note from the app: chosen by the user, {}.)",
                notes.join("; ")
            )
        })
    }

    /// Reads the small copies of the images shown, a few at a time.
    pub(super) fn load_found_thumbnails(&mut self, ctx: &egui::Context) {
        if self.assistant.entries.iter().all(|e| e.found.is_empty()) {
            return;
        }
        self.update_find_settings();
        let (places, finds) = (self.image_places(), self.assistant.finds.clone());
        let mut loading = 0;
        let mut all: Vec<&mut Shown> =
            (self.assistant.entries.iter_mut().flat_map(|e| &mut e.found)).collect();
        for shown in &mut all {
            for (image, thumbnail) in &mut shown.thumbnails {
                let Thumbnail::Loading(read) = thumbnail else {
                    continue;
                };
                *thumbnail = match read.try_recv() {
                    Err(TryRecvError::Empty) => {
                        loading += 1;
                        continue;
                    }
                    Ok(Some(small)) => {
                        let name = format!("found-image-{image}");
                        let texture = ctx.load_texture(name, small, TextureOptions::LINEAR);
                        Thumbnail::Ready(texture)
                    }
                    _ => Thumbnail::Failed,
                };
            }
        }
        for shown in all.into_iter().rev() {
            for image in shown.images.iter().take(shown.visible) {
                if loading == LOADING {
                    return;
                }
                if shown.thumbnails.contains_key(&image.id) {
                    continue;
                }
                loading += 1;
                let (sender, read) = mpsc::channel();
                let thumbnail = Thumbnail::Loading(read);
                shown.thumbnails.insert(image.id.clone(), thumbnail);
                let (source, places) = (image.source.clone(), places.clone());
                let (finds, ctx) = (finds.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let small = places.small(&source, &finds).ok().map(|small| {
                        let size = [small.width() as usize, small.height() as usize];
                        ColorImage::from_rgba_unmultiplied(size, small.as_raw())
                    });
                    let _ = sender.send(small);
                    ctx.request_repaint();
                });
            }
        }
    }
}

impl Shown {
    /// The page of the image in use, or of the first one: only one that a browser opens.
    pub(crate) fn page(&self, doc: &Document) -> Option<&str> {
        let at = self.in_use(doc).unwrap_or(0);
        crate::files::found::web_page(self.images[at].page.as_deref()?)
    }
}

/// Said of a file that isn't what it should be.
const DAMAGED: &str = "its file is damaged, or of a kind the app can't read";

/// Reads the image `source` on a thread, for a layer called `name` in a place, cropped to these
/// proportions if any. `described` says what images fetched before show.
fn read(
    ctx: &egui::Context,
    name: String,
    (place, crop): (Place, Option<P2>),
    source: Source,
    places: Places,
    finds: SharedFinds,
    described: Vec<(String, String)>,
) -> Receiver<Result<Ready, String>> {
    let (sender, received) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(found) = places.found() {
            for (id, text) in described {
                found.describe(&id, &text);
            }
        }
        let make = || {
            let data = places.read(&source, &finds)?;
            if source.is_drawing() {
                let drawing = tools::read_drawing(&data, place.size, place.center)?;
                return Ok(Ready::Drawing(drawing));
            }
            let data = ready::for_artwork(data, crop)?;
            let decoded = decode(&name, Arc::new(data)).ok_or(DAMAGED)?;
            if let (Source::Kept(id), Some(found)) = (&source, places.found()) {
                found.used(id);
            }
            Ok(Ready::Image(Box::new(decoded)))
        };
        let made = catch_unwind(AssertUnwindSafe(make)).unwrap_or_else(|_| Err(DAMAGED.into()));
        let _ = sender.send(made);
        ctx.request_repaint();
    });
    received
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::atomic::AtomicUsize;

    use image::ImageFormat;
    use serde_json::{Value, json};

    use super::super::tests::*;
    use super::*;
    use crate::assistant::find::image::tests::{encoded, halves, photo};
    use crate::files::found::{Details, Found};
    use crate::files::pictures::{self, Library};

    /// A folder of the user's, one of images fetched and a library, all deleted with it.
    pub(in crate::app::assistant) struct Folders(pub(in crate::app::assistant) PathBuf);

    impl Folders {
        /// Has `w` use them, the model allowed to look.
        pub(in crate::app::assistant) fn new(w: &mut Window) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("assistant-finds-{}-{n}", std::process::id()));
            std::fs::create_dir_all(root.join("Arcade")).unwrap();
            w.app.pictures.set_folder(root.join("library"));
            w.app.pictures.found = Some(root.join("found"));
            w.app.find_settings.folders = vec![root.join("Arcade")];
            w.app.find_settings.look = true;
            Self(root)
        }

        pub(in crate::app::assistant) fn has(&self, name: &str, data: &[u8]) {
            std::fs::write(self.0.join("Arcade").join(name), data).unwrap();
        }

        pub(in crate::app::assistant) fn found(&self) -> Found {
            Found::new(self.0.join("found"))
        }
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    pub(in crate::app::assistant) fn finds(words: &str) -> Step {
        let input = json!({"words": words, "where": "computer", "area": "panel"});
        uses(&[(tools::FIND, input)])
    }

    pub(in crate::app::assistant) fn places(id: &str, area: Value, more: Value) -> Step {
        let mut input = json!({"id": id, "area": area, "name": "Koi"});
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        uses(&[(tools::PLACE, input)])
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        encoded(&halves(w, h), ImageFormat::Png)
    }

    /// Asks, with these steps, and waits for the end.
    fn done(w: &mut Window) {
        w.ask("A koi");
        w.until_done();
    }

    fn sheets(result: &CallResult) -> Vec<Arc<Vec<u8>>> {
        let jpeg = |c: &Content| match c {
            Content::Jpeg(data) => Some(data.clone()),
            Content::Text(_) => None,
        };
        result.content.iter().filter_map(jpeg).collect()
    }

    /// The results sent, one call at a time.
    fn results(w: &Window, count: usize) -> Vec<CallResult> {
        w.next_sent();
        (0..count)
            .map(|_| w.next_sent().results.remove(0))
            .collect()
    }

    #[test]
    fn an_image_is_placed_and_undone_with_the_request() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            finds("koi"),
            places("f1", json!("panel"), json!({"others": ["f2"]})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        folders.has("koi pond.png", &png(200, 300));
        folders.has("frog.png", &png(200, 300));
        done(&mut w);
        assert_eq!(w.app.doc.layers.len(), 2);
        let Some(Node::Layer(layer)) = w.app.doc.layers.first() else {
            panic!("not at the bottom");
        };
        assert!(layer.name == "Koi" && layer.texture.is_some());
        let shown = &w.last().found[0];
        assert_eq!(shown.layer, Some(layer.id));
        assert_eq!(shown.images.len(), 2);
        let results = results(&w, 3);
        let listed: Value = serde_json::from_str(&text_of(&results[1])).unwrap();
        let files = listed["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|f| f["file"] == "Arcade/koi.png"));
        let outside = folders.0.display().to_string();
        assert!(!text_of(&results[1]).contains(&outside));
        assert!(text_of(&results[2]).contains("DPI"));
        w.app.undo();
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
    }

    #[test]
    fn an_area_is_filled_and_cropped() {
        let area = json!([20, 30, 50, 50]);
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", area.clone(), json!({})),
            places("f1", area, json!({"whole": true})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(400, 100));
        done(&mut w);
        let images = w.images();
        let near = |a: [f32; 2], b: [f32; 2]| (0..2).all(|i| (a[i] - b[i]).abs() < 0.01);
        assert!(
            near(images[0].size_mm(), [50.0, 50.0]),
            "{:?}",
            images[0].size_mm()
        );
        assert_eq!(images[0].size_px, [100, 100]);
        assert!(near(images[1].size_mm(), [50.0, 12.5]));
        assert_eq!(images[1].size_px, [400, 100]);
        assert!(
            images
                .iter()
                .all(|l| near(l.transform.center, [45.0, 55.0]))
        );
        // Its own copy of the middle: the file is as it was.
        let left = images[0].pixmap.as_ref().unwrap().pixel(10, 50).unwrap();
        assert_eq!((left.red(), left.blue()), (255, 0));
        let file = folders.0.join("Arcade/koi.png");
        assert_eq!(std::fs::read(file).unwrap(), png(400, 100));
    }

    #[test]
    fn an_unseen_image_is_only_offered() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            uses(&[(tools::LOOK_AT, json!({"ids": ["f1"]}))]),
            places("f1", json!("panel"), json!({})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        w.app.find_settings.look = false;
        done(&mut w);
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
        assert_eq!(w.last().found.len(), 1);
        assert_eq!(w.last().found[0].layer, None);
        let results = results(&w, 3);
        assert!(results.iter().all(|r| sheets(r).is_empty()));
        assert!(text_of(&results[0]).contains("can't see the files"));
        assert!(results[1].error);
        assert!(!results[2].error && text_of(&results[2]).contains("offered"));
    }

    #[test]
    fn previews_hold_no_metadata() {
        let secret = |data: &[u8]| data.windows(12).any(|w| w == b"SECRET-PLACE");
        let mut w = Window::new(vec![vec![
            finds("koi"),
            uses(&[(tools::LOOK_AT, json!({"ids": ["f1", "f2"]}))]),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        let data = photo(&halves(300, 200), 6);
        assert!(secret(&data));
        folders.has("koi.jpg", &data);
        let details = Details {
            words: vec!["koi".into()],
            ..Details::default()
        };
        folders
            .found()
            .add(&photo(&halves(400, 200), 6), details)
            .unwrap();
        done(&mut w);
        let results = results(&w, 2);
        for result in &results {
            let sheets = sheets(result);
            assert_eq!(sheets.len(), 1, "{}", text_of(result));
            assert!(!secret(&sheets[0]));
        }
        // The one fetched is known as it is seen.
        assert!(text_of(&results[0]).contains("[200,400]"));
    }

    #[test]
    fn a_drawing_becomes_shapes() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!([20, 30, 60, 60]), json!({})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>\
                   <rect width='40' height='20' fill='#f00'/><circle cx='5' cy='5' r='5'/></svg>";
        folders.has("koi.svg", svg.as_bytes());
        done(&mut w);
        let Some(Node::Group(group)) = w.app.doc.layers.first() else {
            panic!("no group");
        };
        assert!(group.name == "Koi" && group.children.len() == 2);
        assert_eq!(w.last().found[0].layer, Some(group.id));
        let size = w.app.doc.leaves()[0]
            .layer
            .shape
            .as_ref()
            .unwrap()
            .geometry_size();
        assert!(
            (size[0] - 60.0).abs() < 0.1 && (size[1] - 30.0).abs() < 0.1,
            "{size:?}"
        );
        let mut ids: Vec<u64> = w.app.doc.leaves().iter().map(|l| l.layer.id).collect();
        ids.push(group.id);
        ids.sort();
        ids.dedup();
        assert!(ids.len() == 3 && ids[2] < w.app.doc.next_id);
    }

    #[test]
    fn an_id_unknown_is_refused() {
        let known = json!({"others": ["f7"]});
        let mut w = Window::new(vec![vec![
            places("f1", json!("panel"), json!({})),
            uses(&[(tools::LOOK_AT, json!({"ids": ["/etc/passwd"]}))]),
            finds("koi"),
            places("f1", json!("panel"), known),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        done(&mut w);
        assert!(w.app.doc.layers.is_empty() && w.last().found.is_empty());
        for (i, result) in results(&w, 4).iter().enumerate() {
            assert_eq!(result.error, i != 2, "{}", text_of(result));
        }
    }

    #[test]
    fn a_fifth_sheet_is_refused() {
        let look = || uses(&[(tools::LOOK_AT, json!({"ids": ["f1"]}))]);
        let mut w = Window::new(vec![vec![
            finds("koi"),
            look(),
            look(),
            look(),
            look(),
            look(),
            says("Done."),
            look(),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        done(&mut w);
        let errors: Vec<bool> = results(&w, 6).iter().map(|r| r.error).collect();
        assert_eq!(errors, [false, false, false, false, false, true]);
        // Another message, other sheets.
        done(&mut w);
        assert!(!results(&w, 1)[0].error);
    }

    #[test]
    fn a_folder_removed_is_no_longer_read() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            says("Done."),
            uses(&[(tools::LOOK_AT, json!({"ids": ["f1"]}))]),
            places("f1", json!("panel"), json!({})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        done(&mut w);
        results(&w, 1);
        w.app.find_settings.folders.clear();
        done(&mut w);
        let results = results(&w, 2);
        assert!(
            results
                .iter()
                .all(|r| r.error && text_of(r).contains("allows"))
        );
        assert!(w.app.doc.layers.is_empty());
    }

    #[test]
    fn another_project_doesnt_get_it() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!("panel"), json!({})),
            waits(),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        w.ask("A koi");
        w.until(is_placing);
        // Opened by another way than the assistant's own.
        w.app.history.reset(&w.app.doc);
        w.until(|app| !is_placing(app));
        assert!(w.app.doc.layers.is_empty() && w.last().found.is_empty());
        w.app.stop_assistant();
    }

    fn is_placing(app: &ArtworkApp) -> bool {
        matches!(&app.assistant.state, State::Running(running)
            if matches!(running.card, Some(Card::Placing(_))))
    }

    #[test]
    fn stop_while_reading_adds_nothing() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!("panel"), json!({})),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        w.ask("A koi");
        w.until(is_placing);
        w.app.stop_assistant();
        std::thread::sleep(Duration::from_millis(200));
        w.frames(5);
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
        assert!(w.last().found.is_empty());
    }

    #[test]
    fn what_was_fetched_and_generated_is_found_and_described() {
        let describe = json!({"descriptions": [{"id": "f1", "text": "A red koi from above"}]});
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!("panel"), describe),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        // Nothing of these needs the permission to look.
        w.app.find_settings = Default::default();
        let details = Details {
            words: vec!["koi".into()],
            site: "example.com".into(),
            page: "https://example.com/koi".into(),
            ..Details::default()
        };
        folders.found().add(&png(300, 200), details).unwrap();
        let made = pictures::Details {
            name: "Koi pond".into(),
            ..Default::default()
        };
        Library::new(folders.0.join("library"))
            .add(&png(200, 200), made)
            .unwrap();
        done(&mut w);
        let results = results(&w, 2);
        let listed: Value = serde_json::from_str(&text_of(&results[0])).unwrap();
        assert_eq!(listed["images"].as_array().unwrap().len(), 2);
        assert_eq!(listed["images"][0]["site"], "example.com");
        assert_eq!(sheets(&results[0]).len(), 1);
        assert_eq!(w.images().len(), 1);
        let page = w.last().found[0].images[0].page.clone();
        assert_eq!(page.as_deref(), Some("https://example.com/koi"));
        assert_eq!(
            folders.found().list()[0].details.description,
            "A red koi from above"
        );
    }

    #[test]
    fn a_model_that_sees_nothing_gets_no_sheet() {
        let web = json!({"words": "koi", "where": "web", "area": "panel"});
        let mut w = Window::new(vec![vec![
            finds("koi"),
            uses(&[(tools::LOOK_AT, json!({"ids": ["f1"]}))]),
            uses(&[(tools::FIND, web)]),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        w.app.assistant_settings.sees_images = false;
        folders.has("koi.png", &png(300, 200));
        done(&mut w);
        let results = results(&w, 3);
        assert!(results.iter().all(|r| sheets(r).is_empty()));
        assert!(results[1].error && results[2].error);
        assert!(text_of(&results[2]).contains("can't search the web"));
    }

    const AREA: [i32; 4] = [20, 30, 50, 50];

    /// One of these files is placed in [AREA] with `more`, all found together, by their dates.
    fn placed(files: &[(&str, Vec<u8>)], more: Value) -> (Window, Folders) {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!(AREA), more),
            says("Done."),
            says("Yes."),
            says("Yes."),
        ]]);
        let folders = Folders::new(&mut w);
        let now = SystemTime::now();
        for (i, (name, data)) in files.iter().enumerate() {
            folders.has(name, data);
            let file = std::fs::File::options()
                .write(true)
                .open(folders.0.join("Arcade").join(name));
            let age = Duration::from_secs(60 * (i as u64 + 1));
            file.unwrap().set_modified(now - age).unwrap();
        }
        done(&mut w);
        (w, folders)
    }

    fn three() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("koi 1.png", png(400, 100)),
            ("koi 2.png", png(100, 300)),
            ("koi 3.png", png(80, 80)),
        ]
    }

    impl Window {
        fn uses_image(&mut self, at: usize) {
            let (ctx, id) = (self.ctx.clone(), self.last().found[0].id);
            self.app.use_image(&ctx, id, at);
        }

        fn until_used(&mut self) {
            self.until(|app| app.assistant.using.is_none());
            self.frames(2);
        }

        fn in_use(&self) -> Option<usize> {
            self.last().found[0].in_use(&self.app.doc)
        }
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (0..2).all(|i| (a[i] - b[i]).abs() < 0.05)
    }

    #[test]
    fn use_swaps_in_the_same_layer() {
        let (mut w, _folders) = placed(&three(), json!({}));
        assert_eq!(w.in_use(), Some(0));
        let id = w.images()[0].id;
        let blur = serde_json::from_value(json!({"effect": "builtin.blur"})).unwrap();
        let layer = w.app.doc.layer_mut(id).unwrap();
        layer.effects = vec![blur];
        (layer.opacity, layer.transform.rotation_deg) = (0.5, 30.0);
        layer.transform.center = [100.0, 90.0];
        let before = layer.clone();
        w.frames(2);
        w.app.history.update(&w.app.doc, true);
        w.uses_image(1);
        w.until_used();
        assert_eq!(w.in_use(), Some(1));
        let after = w.images()[0];
        assert_eq!((after.id, after.size_px), (id, [100, 100]));
        assert!(after.texture.is_some() && after.name == "Koi");
        assert!(
            close(after.size_mm(), [50.0, 50.0]),
            "{:?}",
            after.size_mm()
        );
        assert_eq!(after.transform.center, [100.0, 90.0]);
        assert_eq!(after.transform.rotation_deg, 30.0);
        assert_eq!((after.opacity, after.effects.len()), (0.5, 1));
        assert_eq!(after.effects[0].effect, before.effects[0].effect);
    }

    #[test]
    fn a_layer_resized_stays_so() {
        for (more, sizes) in [
            (json!({}), [[50.0, 50.0], [50.0, 50.0], [50.0, 50.0]]),
            // Each as large as goes in the area, not in the one before.
            (
                json!({"whole": true}),
                [[50.0, 12.5], [50.0 / 3.0, 50.0], [50.0, 50.0]],
            ),
        ] {
            let (mut w, _folders) = placed(&three(), more);
            let layer = w.images()[0];
            assert!(close(layer.size_mm(), sizes[0]), "{:?}", layer.size_mm());
            let id = layer.id;
            for scale in &mut w.app.doc.layer_mut(id).unwrap().transform.scale {
                *scale *= 2.0;
            }
            for at in [1, 2, 0] {
                w.uses_image(at);
                w.until_used();
                let size = w.images()[0].size_mm();
                assert!(close(size, sizes[at].map(|mm| mm * 2.0)), "{at}: {size:?}");
            }
        }
    }

    #[test]
    fn a_turned_and_distorted_layer_keeps_its_corners() {
        for area in [json!(AREA), json!("panel")] {
            let mut w = Window::new(vec![vec![
                finds("koi"),
                places("f1", area, json!({})),
                says("Done."),
            ]]);
            let folders = Folders::new(&mut w);
            folders.has("koi 1.png", &png(400, 100));
            folders.has("koi 2.png", &png(100, 300));
            done(&mut w);
            let id = w.images()[0].id;
            let t = &mut w.app.doc.layer_mut(id).unwrap().transform;
            (t.rotation_deg, t.flip_x) = (25.0, true);
            t.distort = [[0.1, 0.0], [0.0, 0.2], [0.0, 0.0], [-0.1, 0.1]];
            let before = w.images()[0].corners();
            w.uses_image(1);
            w.until_used();
            assert_eq!(w.in_use(), Some(1));
            for (a, b) in w.images()[0].corners().into_iter().zip(before) {
                assert!(close(a, b), "{a:?} isn't {b:?}");
            }
        }
    }

    #[test]
    fn a_swap_is_one_undo_step() {
        let (mut w, _folders) = placed(&three(), json!({}));
        w.uses_image(2);
        w.until_used();
        assert_eq!(w.in_use(), Some(2));
        w.app.undo();
        w.frames(2);
        assert_eq!(w.in_use(), Some(0));
        w.app.redo();
        w.frames(2);
        assert_eq!(w.in_use(), Some(2));
        w.app.undo();
        w.app.undo();
        w.frames(2);
        assert!(w.app.doc.layers.is_empty() && w.in_use().is_none());
    }

    #[test]
    fn use_is_off_and_says_why() {
        let (mut w, _folders) = placed(&three(), json!({}));
        let id = w.images()[0].id;
        let off = |w: &Window| {
            let running = w.app.assistant_running();
            let shown = &w.app.assistant.entries[0].found[0];
            shown.use_off(&w.app.doc, running, w.app.project_free())
        };
        assert_eq!(off(&w), None);
        w.app.doc.layer_mut(id).unwrap().locked = true;
        assert_eq!(off(&w), Some(tr!("USE_FOUND_IMAGE_OFF_LOCKED")));
        w.uses_image(1);
        assert!(w.app.assistant.using.is_none());
        w.app.doc.layer_mut(id).unwrap().locked = false;
        // Locked while it is read.
        w.uses_image(1);
        w.app.doc.layer_mut(id).unwrap().locked = true;
        w.until_used();
        assert_eq!(w.in_use(), Some(0));
        w.app.doc.remove(id);
        assert_eq!(off(&w), Some(tr!("USE_FOUND_IMAGE_OFF_DELETED")));
        w.frames(1);
        let (free, held) = held(says("Yes."));
        let connect = w.app.assistant.connect.clone();
        drop((held, connect));
        w.ask("More");
        assert_eq!(off(&w), Some(tr!("ADD_PICTURE_OFF_ASSISTANT")));
        drop(free);
        w.until_done();
    }

    #[test]
    fn the_model_is_told_of_a_swap() {
        let (mut w, _folders) = placed(&three(), json!({}));
        for _ in 0..3 {
            w.next_sent();
        }
        let id = w.images()[0].id;
        w.uses_image(1);
        w.until_used();
        w.ask("Thanks");
        w.until_done();
        let said = w.next_sent().user.unwrap();
        let note = format!("layer {id} now has the image f2 instead of f1");
        assert!(
            said.starts_with("Thanks\n\n") && said.contains(&note),
            "{said}"
        );
        w.ask("Again");
        w.until_done();
        assert_eq!(w.next_sent().user.as_deref(), Some("Again"));
    }

    #[test]
    fn an_offer_is_added_by_the_click() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!(AREA), json!({})),
            says("Done."),
            says("Yes."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi 1.png", &png(400, 100));
        folders.has("koi 2.png", &png(100, 300));
        w.app.find_settings.look = false;
        done(&mut w);
        for _ in 0..3 {
            w.next_sent();
        }
        for _ in 0..2 {
            assert!(w.images().is_empty() && w.in_use().is_none());
            w.uses_image(1);
            w.until_used();
            let layer = w.images()[0];
            assert!(close(layer.size_mm(), [50.0, 50.0]) && layer.name == "Koi");
            assert_eq!((w.images().len(), w.in_use()), (1, Some(1)));
            // Taken back, it is offered again.
            w.app.undo();
            w.frames(2);
        }
        w.app.redo();
        w.frames(2);
        w.uses_image(0);
        w.until_used();
        assert_eq!((w.images().len(), w.in_use()), (1, Some(0)));
        w.ask("Thanks");
        w.until_done();
        let said = w.next_sent().user.unwrap();
        assert!(said.contains("the image f1 was added as layer"), "{said}");
    }

    #[test]
    fn two_quick_clicks_leave_the_last() {
        let (mut w, _folders) = placed(&three(), json!({}));
        w.uses_image(1);
        w.uses_image(2);
        w.until_used();
        std::thread::sleep(Duration::from_millis(100));
        w.frames(5);
        assert_eq!(w.in_use(), Some(2));
        w.app.undo();
        w.frames(1);
        assert_eq!(w.in_use(), Some(0));
        // The one there, after another: nothing changes.
        w.uses_image(1);
        w.uses_image(0);
        w.until_used();
        std::thread::sleep(Duration::from_millis(100));
        w.frames(5);
        assert_eq!(w.in_use(), Some(0));
    }

    #[test]
    fn a_drawing_and_an_image_take_each_others_place() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>\
                   <rect width='40' height='20' fill='#f00'/></svg>";
        let mut files = three();
        files.insert(1, ("koi.svg", svg.as_bytes().to_vec()));
        files.insert(2, ("koi b.svg", svg.as_bytes().to_vec()));
        let (mut w, _folders) = placed(&files, json!({}));
        let id = w.images()[0].id;
        w.app.doc.layer_mut(id).unwrap().opacity = 0.5;
        w.app.doc.layer_mut(id).unwrap().transform.center = [100.0, 90.0];
        for at in [1, 2, 0, 1, 3] {
            w.uses_image(at);
            w.until_used();
            assert_eq!(w.in_use(), Some(at));
            assert_eq!(w.app.doc.layers.len(), 1);
            let node = w.app.doc.node(id).unwrap();
            let drawn = matches!(node, Node::Group(_));
            assert_eq!(drawn, at == 1 || at == 2);
            let leaf = w.app.doc.leaves()[0].layer.clone();
            assert!(close(leaf.transform.center, [100.0, 90.0]));
            let size = match &leaf.shape {
                Some(shape) => shape.geometry_size(),
                None => leaf.size_mm(),
            };
            assert!(
                close(size, [50.0, if drawn { 25.0 } else { 50.0 }]),
                "{size:?}"
            );
        }
        w.app.undo();
        w.frames(1);
        assert_eq!(w.in_use(), Some(1));
    }

    /// A conversation for the preview: an image placed, or only offered.
    pub(in crate::app::assistant) fn previewed(look: bool) -> (Window, Folders) {
        let answer = "I added a koi on the left, under the title.";
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places(
                "f1",
                json!([20, 30, 90, 60]),
                json!({"others": ["f2", "f3", "f4"]}),
            ),
            says(answer),
        ]]);
        let folders = Folders::new(&mut w);
        w.app.assistant_settings.provider = Some(crate::assistant::settings::Provider::Claude);
        w.app.find_settings.look = look;
        for (i, size) in [600, 900, 500, 300, 700].into_iter().enumerate() {
            let name = format!("koi, seen from above on a black pond {i}.png");
            folders.has(&name, &png(size, 400 + 50 * i as u32));
        }
        let page = Details {
            words: vec!["koi".into()],
            description: "Koi, top view".into(),
            site: "example.com".into(),
            page: "https://example.com/koi".into(),
            ..Details::default()
        };
        if look {
            folders.found().add(&png(800, 500), page).unwrap();
        }
        done(&mut w);
        w.show_panel();
        (w, folders)
    }

    #[test]
    fn the_chat_shows_them_and_takes_the_click() {
        let mut files = three();
        files.extend([("koi 4.png", png(90, 90)), ("koi 5.png", png(95, 95))]);
        let (mut w, _folders) = placed(&files, json!({"others": ["f3", "f2"]}));
        w.show_panel();
        w.frames(3);
        w.until(|app| {
            let shown = &app.assistant.entries[0].found[0];
            shown.thumbnails.len() == 3
                && (shown.thumbnails.values()).all(|t| matches!(t, Thumbnail::Ready(_)))
        });
        w.frames(3);
        assert!(w.has("koi 1.png") && w.has(tr!("FOUND_IMAGE_IN_USE")));
        assert!(w.has(tr!("FOUND_IMAGE_FROM_FOLDERS")));
        w.click(tr!("MORE_FOUND_IMAGES"));
        assert_eq!(w.last().found[0].visible, 5);
        assert!(!w.has(tr!("MORE_FOUND_IMAGES")) && !w.has(tr!("OPEN_IMAGE_PAGE")));
        w.click(tr!("USE_FOUND_IMAGE"));
        w.until_used();
        assert_eq!(w.in_use(), Some(1));
        assert!(w.has("koi 3.png"));
    }

    #[test]
    fn use_leaves_a_layer_that_isnt_its_own() {
        let (mut w, _folders) = placed(&three(), json!({}));
        let id = w.images()[0].id;
        w.app.undo();
        w.frames(2);
        assert!(w.app.doc.layers.is_empty());
        let mine = decode("My own photo", Arc::new(png(77, 55))).unwrap().layer;
        let new = tools::insert_picture(&mut w.app.doc, &mut w.app.selected, mine, false);
        w.app.history.update(&w.app.doc, true);
        w.frames(2);
        // An undo gives its number back.
        assert_eq!(new, id);
        w.uses_image(1);
        w.until_used();
        assert_eq!(w.images()[0].size_px, [77, 55]);
        let running = w.app.assistant_running();
        let shown = &w.app.assistant.entries[0].found[0];
        let off = shown.use_off(&w.app.doc, running, w.app.project_free());
        assert_eq!(off, Some(tr!("USE_FOUND_IMAGE_OFF_CHANGED")));
    }

    #[test]
    fn an_undone_drawing_isnt_said_to_be_in_use() {
        let svg = |c: &str| {
            format!("<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><rect width='40' height='20' fill='{c}'/></svg>").into_bytes()
        };
        let mut files = three();
        files.insert(1, ("koi.svg", svg("#f00")));
        files.insert(2, ("koi b.svg", svg("#00f")));
        let (mut w, _folders) = placed(&files, json!({}));
        w.uses_image(1);
        w.until_used();
        assert_eq!(w.in_use(), Some(1));
        w.app.undo();
        w.frames(2);
        w.uses_image(2);
        w.until_used();
        assert_eq!(w.in_use(), Some(2));
    }

    #[test]
    fn no_path_is_told_of_a_deleted_image() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            says("Done."),
            uses(&[(tools::LOOK_AT, json!({"ids": ["f1"]}))]),
            places("f1", json!("panel"), json!({})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        let details = Details {
            words: vec!["koi".into()],
            ..Details::default()
        };
        folders.found().add(&png(300, 200), details).unwrap();
        done(&mut w);
        results(&w, 1);
        folders.found().clear().unwrap();
        done(&mut w);
        let root = folders.0.display().to_string();
        let told: Vec<String> = results(&w, 2).iter().map(text_of).collect();
        assert!(told.iter().all(|t| !t.contains(&root)), "{told:?}");
    }

    #[test]
    fn a_folder_removed_during_a_search_isnt_told() {
        let mut w = Window::new(vec![vec![says("Done.")]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        let query = crate::assistant::find::folders::Query {
            words: "koi".into(),
            ..Default::default()
        };
        let search = w
            .app
            .find_images(Find {
                web: false,
                at: At::Panel,
                query,
            })
            .unwrap();
        w.app.find_settings.folders.clear();
        w.frames(5);
        let (text, _) = search.run(&AtomicBool::new(false)).unwrap();
        assert!(!text.contains("koi.png"), "{text}");
    }

    #[test]
    fn a_model_that_cant_see_only_offers() {
        let mut w = Window::new(vec![vec![
            finds("koi"),
            places("f1", json!("panel"), json!({})),
            says("Done."),
        ]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        w.app.assistant_settings.sees_images = false;
        w.app.assistant_settings.images_tested = true;
        done(&mut w);
        assert!(w.app.doc.layers.is_empty() && w.last().found[0].offer);
    }

    #[test]
    fn a_swap_keeps_what_was_put_in_the_group() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><rect width='40' height='20' fill='#f00'/><circle cx='5' cy='5' r='5'/></svg>";
        let mut files = three();
        files.insert(0, ("koi 0.svg", svg.as_bytes().to_vec()));
        let (mut w, _folders) = placed(&files, json!({}));
        let gid = w.app.doc.layers[0].id();
        let mut mine = decode("Mine", Arc::new(png(77, 55))).unwrap().layer;
        mine.id = w.app.doc.alloc_id();
        mine.locked = true;
        let Some(Node::Group(g)) = w.app.doc.node_mut(gid) else {
            panic!()
        };
        g.children.push(Node::Layer(Box::new(mine)));
        w.app.history.update(&w.app.doc, true);
        w.uses_image(1);
        w.until_used();
        assert!(w.app.doc.leaves().iter().any(|l| l.layer.name == "Mine"));
    }

    #[test]
    fn a_drawing_edited_is_still_swapped() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'>\
                   <rect width='40' height='20' fill='#f00'/></svg>";
        let mut files = three();
        files.insert(0, ("koi 0.svg", svg.as_bytes().to_vec()));
        let edits: [fn(&mut Layer); 2] = [
            |layer| layer.name = "Fish".into(),
            |layer| layer.shape.as_mut().unwrap().size = [10.0, 10.0],
        ];
        for edit in edits {
            let (mut w, _folders) = placed(&files, json!({}));
            let id = w.app.doc.leaves()[0].layer.id;
            edit(w.app.doc.layer_mut(id).unwrap());
            w.frames(2);
            assert_eq!(w.in_use(), Some(0));
            w.uses_image(1);
            w.until_used();
            assert_eq!(w.in_use(), Some(1));
        }
    }

    #[test]
    fn a_folder_removed_while_looking_ends_it() {
        let mut w = Window::new(vec![vec![finds("koi"), says("Done.")]]);
        let folders = Folders::new(&mut w);
        folders.has("koi.png", &png(300, 200));
        done(&mut w);
        let images = vec![lock(&w.app.assistant.finds).get("f1").unwrap().clone()];
        for change in [
            (|s: &mut FindSettings| s.folders.clear()) as fn(&mut FindSettings),
            |s| s.look = false,
        ] {
            let kept = w.app.find_settings.clone();
            let look = LookAt {
                images: images.clone(),
                places: w.app.image_places(),
                finds: w.app.assistant.finds.clone(),
            };
            change(&mut w.app.find_settings);
            w.frames(2);
            assert!(look.run(&AtomicBool::new(false)).is_err());
            w.app.find_settings = kept;
            w.frames(2);
        }
    }
}
