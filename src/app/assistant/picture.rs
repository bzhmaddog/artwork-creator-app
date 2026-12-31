//! The pictures that the assistant proposes: the card the user answers, the thread that makes the
//! one accepted, and its layer.
//!
//! What is being made is paid for. It is kept in the app, not in the request or the conversation,
//! which can end before it comes: it then goes in the library alone.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::UNIX_EPOCH;

use super::*;
use crate::assistant::pictures::settings::Settings as PictureSettings;
use crate::assistant::pictures::{self, Model, Offer, Request as Order, Service, Source};
use crate::assistant::tools::At;
use crate::document::Transform;
use crate::files::pictures::{AddError, Details, Library, root};
use crate::template::is_device;

/// Asks a service for a picture (see [pictures::make]), its key read first. Called on a thread.
type Make = Arc<dyn Fn(Service, &Order) -> Result<Vec<u8>, Failure> + Send + Sync>;

/// The toasts about the pictures that came, one for each, and the one offering to save a picture
/// that can't be kept.
const PICTURE_TOAST: &str = "picture";
pub(in crate::app) const SAVE_PICTURE_TOAST: &str = "save_picture";
/// Longest side of the picture shown in the conversation, in pixels.
const THUMBNAIL_PX: u32 = 640;

/// The pictures being made, whatever became of the requests they were for.
pub(in crate::app) struct Pictures {
    make: Make,
    /// The library's folder, if there is one.
    library: Option<PathBuf>,
    /// The folder of the images found, if there is one.
    pub(in crate::app) found: Option<PathBuf>,
    making: Vec<Making>,
    /// Those written nowhere, neither in the library nor in a saved project, until they are or the
    /// user lets them go. They can be in the artwork.
    unsaved: Vec<Unsaved>,
    /// The id of the one that the user was last asked a file for.
    chosen: Option<u64>,
    /// It, while it is written there.
    saving: Option<Saving>,
    /// One on its way to the artwork.
    adding: Option<Adding>,
    last_id: u64,
}

/// A picture made earlier, read for the user to have it in the artwork.
struct Adding {
    /// What its toast is about.
    id: u64,
    name: String,
    /// None to cover the panel, where it then is.
    place: Option<Place>,
    /// The [History::project] it is for.
    project: u64,
    read: Receiver<Result<Decoded, String>>,
}

struct Saving {
    /// Its [Unsaved]'s.
    id: u64,
    done: Receiver<Result<(), String>>,
}

struct Making {
    /// Its [Shot]'s.
    id: u64,
    name: String,
    place: Place,
    /// The layer whose place it takes.
    replaces: Option<u64>,
    /// A transparent background was wanted, from a model that can't make one.
    opaque: bool,
    made: Receiver<Result<Received, Failure>>,
}

struct Unsaved {
    /// Its [Shot]'s.
    id: u64,
    name: String,
    data: Arc<Vec<u8>>,
    /// Why it isn't in the library.
    why: String,
    /// The toast that offers to save it is up, or was just closed.
    offered: bool,
}

/// A picture that came, as its thread hands it over.
struct Received {
    data: Arc<Vec<u8>>,
    /// Whether it is in the library.
    kept: Result<(), AddError>,
    /// None when it can't be read.
    decoded: Option<Decoded>,
}

pub(super) struct Decoded {
    /// Without an id, a place or a texture.
    pub(super) layer: Layer,
    pub(super) color: ColorImage,
    thumbnail: ColorImage,
}

/// What a request waits for before it goes on.
pub(super) enum Card {
    /// The user's answer.
    Proposed(Box<Proposal>),
    /// The picture of the [Shot] `id`, for the call `call`.
    Making { call: String, id: u64 },
    /// An image found that is read.
    Placing(Box<find::Placing>),
}

/// A picture proposed: what the card shows, and what is sent if it is accepted.
pub(crate) struct Proposal {
    /// The model's call, to answer.
    call: String,
    pub(crate) name: String,
    pub(crate) prompt: String,
    pub(crate) place: Place,
    /// The picture to change, if it isn't a new one.
    pub(crate) original: Option<Original>,
    /// A transparent background is wanted.
    pub(crate) transparent: bool,
    /// The service and the model of the settings, as last read.
    chosen: Option<(Service, &'static Model)>,
    /// Those that would make it; none once no service is chosen.
    pub(crate) with: Option<(Service, &'static Model)>,
    pub(crate) offers: Vec<Offer>,
    /// The offer picked.
    pub(crate) picked: usize,
}

/// The picture of a layer, to be changed: what is sent of the artwork, and nothing else.
pub(crate) struct Original {
    /// The layer's id and name.
    id: u64,
    pub(crate) name: String,
    /// Its image's file.
    data: Arc<Vec<u8>>,
    /// That image, without the layer's effects.
    pub(crate) thumbnail: Option<egui::TextureHandle>,
    size_px: [u32; 2],
    transform: Transform,
}

/// Where a picture goes on the page, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) of: Of,
    pub(super) center: P2,
    pub(crate) size: P2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Of {
    /// The panel and its bleed.
    Panel,
    /// The page, without a trim line.
    Page,
    Area,
    /// A layer's place, as large as the layer prints.
    Layer,
}

/// A picture that the user accepted, as the conversation shows it.
pub(crate) struct Shot {
    pub(crate) id: u64,
    pub(crate) name: String,
    place: Place,
    service: Service,
    model: &'static str,
    pub(crate) stage: Stage,
}

pub(crate) enum Stage {
    Making,
    Made {
        thumbnail: egui::TextureHandle,
        data: Arc<Vec<u8>>,
    },
    Failed(Failure),
}

impl Shot {
    /// It has a layer in `doc`, with the very file that came.
    pub(crate) fn is_in(&self, doc: &Document) -> bool {
        let Stage::Made { data, .. } = &self.stage else {
            return false;
        };
        holds(doc, data)
    }
}

/// A layer of `doc` has this very file.
fn holds(doc: &Document, data: &Arc<Vec<u8>>) -> bool {
    let mut leaves = doc.leaves().into_iter();
    leaves.any(|l| (l.layer.data.as_ref()).is_some_and(|d| Arc::ptr_eq(d, data)))
}

impl Place {
    /// It is covered, not fitted in.
    pub(super) fn is_covered(self) -> bool {
        matches!(self.of, Of::Panel | Of::Page)
    }

    fn of_layer(layer: &Layer) -> Self {
        let corners = layer.corners();
        let side = |a: usize, b: usize| {
            let ([ax, ay], [bx, by]) = (corners[a], corners[b]);
            (ax - bx).hypot(ay - by)
        };
        Self {
            of: Of::Layer,
            center: [0, 1].map(|i| corners.iter().map(|c| c[i]).sum::<f32>() / 4.0),
            size: [side(0, 1).max(side(3, 2)), side(0, 3).max(side(1, 2))],
        }
    }

    /// Itself, unless it is too small.
    fn checked(self) -> Result<Self, String> {
        let [w, h] = self.size;
        if w < 1.0 || h < 1.0 {
            return Err(format!("{w} x {h} mm is too small for a picture"));
        }
        Ok(self)
    }
}

impl Original {
    fn of(layer: &Layer) -> Option<Self> {
        Some(Self {
            id: layer.id,
            name: layer.name.clone(),
            data: layer.data.clone()?,
            thumbnail: layer.texture.clone(),
            size_px: layer.size_px,
            transform: layer.transform,
        })
    }

    /// The sizes `model` offers for a picture to take its place.
    fn offers(&self, model: &Model) -> Vec<Offer> {
        let [w, h] = self.size_px.map(|px| px.max(1) as f32);
        pictures::offers_for(model, w / h, |px| {
            let mut layer = Layer::new(0, String::new(), PathBuf::new());
            layer.size_px = px;
            layer.transform = self.transform.for_image(self.size_px, px);
            layer.print_dpi().unwrap_or_default()
        })
    }
}

impl Proposal {
    fn new(
        call: String,
        ask: Ask,
        place: Place,
        original: Option<Original>,
        settings: &PictureSettings,
    ) -> Self {
        let mut proposal = Self {
            call,
            name: ask.name,
            prompt: ask.prompt,
            place,
            original,
            transparent: ask.transparent,
            chosen: None,
            with: None,
            offers: Vec::new(),
            picked: 0,
        };
        proposal.read(settings, None);
        proposal
    }

    /// Follows the service and the model of `settings`, and where the panel now is; whether any
    /// changed.
    fn read(&mut self, settings: &PictureSettings, panel: Option<Place>) -> bool {
        let moved = panel.is_some_and(|now| now != self.place);
        if let Some(now) = panel.filter(|_| moved) {
            self.place = now;
            // The same sizes, which print otherwise.
            self.offers = self.all_offers();
        }
        let chosen = settings.service.map(|s| (s, s.model(&settings.model)));
        let id = |of: Option<(Service, &Model)>| of.map(|(service, model)| (service, model.id));
        if id(chosen) == id(self.chosen) {
            return moved;
        }
        self.chosen = chosen;
        self.make_with(chosen);
        true
    }

    fn make_with(&mut self, with: Option<(Service, &'static Model)>) {
        self.with = with;
        self.offers = self.all_offers();
        self.picked = pictures::best(&self.offers);
    }

    fn all_offers(&self) -> Vec<Offer> {
        self.with
            .map_or_else(Vec::new, |(_, model)| match &self.original {
                Some(original) => original.offers(model),
                None => pictures::offers(model, self.place.size, self.place.is_covered()),
            })
    }

    /// The model that can make the background wanted, when the one chosen can't.
    pub(crate) fn capable_model(&self) -> Option<&'static Model> {
        let (service, model) = self.with?;
        if !self.transparent || model.transparent {
            return None;
        }
        service.models().iter().find(|m| m.transparent)
    }

    /// Has this picture made with another model of the service.
    pub(crate) fn use_model(&mut self, model: &'static Model) {
        self.make_with(self.with.map(|(service, _)| (service, model)));
    }

    pub(crate) fn offer(&self) -> Option<&Offer> {
        self.offers.get(self.picked)
    }

    pub(crate) fn can_generate(&self) -> bool {
        self.order().is_some()
    }

    /// What is sent, as the card shows it, but for the [Original], which takes long to make ready.
    fn order(&self) -> Option<(Service, Order)> {
        let (service, model) = self.with?;
        let offer = self.offer()?;
        if self.prompt.trim().is_empty() {
            return None;
        }
        let order = Order {
            model: model.id,
            prompt: self.prompt.clone(),
            size: offer.size,
            transparent: self.transparent && model.transparent,
            source: None,
        };
        Some((service, order))
    }
}

impl Pictures {
    /// Without `keys`, no key is read, so nothing is asked.
    pub(in crate::app) fn new(keys: Option<Arc<Store>>) -> Self {
        let make: Make = Arc::new(move |service, order| {
            let key = pictures::read_key(service, keys.as_deref())?;
            // No stop: it is paid for.
            pictures::make(service, order, &key, None)
        });
        Self {
            make,
            library: root(),
            found: crate::files::found::root(),
            making: Vec::new(),
            unsaved: Vec::new(),
            chosen: None,
            saving: None,
            adding: None,
            last_id: 0,
        }
    }

    /// Closing the app now, the project not saved, would lose a picture paid for.
    pub(in crate::app) fn would_be_lost(&self) -> bool {
        self.is_making() || !self.unsaved.is_empty()
    }

    /// The name of the picture that [ArtworkApp::pick_picture_file] is about.
    pub(in crate::app) fn unsaved_name(&self) -> Option<&str> {
        self.to_save().map(|at| self.unsaved[at].name.as_str())
    }

    /// Which of those unsaved to ask a file for: the one offered, or else the first.
    fn to_save(&self) -> Option<usize> {
        let offered = self.unsaved.iter().position(|p| p.offered);
        offered.or((!self.unsaved.is_empty()).then_some(0))
    }

    pub(in crate::app) fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// The picture that a file was last asked for is saved.
    pub(in crate::app) fn chosen_is_saved(&self) -> bool {
        !self.unsaved.iter().any(|p| Some(p.id) == self.chosen)
    }

    /// The project `doc` was saved, with the pictures it holds.
    pub(in crate::app) fn project_saved(&mut self, doc: &Document) {
        self.unsaved.retain(|p| !holds(doc, &p.data));
    }

    pub(super) fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// The library's folder, if there is one.
    pub(in crate::app) fn folder(&self) -> Option<&Path> {
        self.library.as_deref()
    }

    /// One is on its way to the artwork: no other is taken meanwhile.
    pub(in crate::app) fn is_adding(&self) -> bool {
        self.adding.is_some()
    }

    pub(in crate::app) fn is_making(&self) -> bool {
        !self.making.is_empty()
    }

    /// Asks for a picture, once, on a thread which keeps it in the library before anything else.
    fn start(
        &mut self,
        ctx: &egui::Context,
        shot: &Shot,
        opaque: bool,
        mut order: Order,
        original: Option<(u64, Arc<Vec<u8>>)>,
        project: String,
    ) {
        let (sender, made) = mpsc::channel();
        self.making.push(Making {
            id: shot.id,
            name: shot.name.clone(),
            place: shot.place,
            replaces: original.as_ref().map(|(id, _)| *id),
            opaque,
            made,
        });
        let (make, library) = (self.make.clone(), self.library.clone());
        let (service, ctx) = (shot.service, ctx.clone());
        let mut details = Details {
            name: shot.name.clone(),
            prompt: order.prompt.clone(),
            service: service.id().to_owned(),
            model: order.model.to_owned(),
            made: 0,
            project,
        };
        std::thread::spawn(move || {
            let source = original.map(|(_, data)| source(&data)).transpose();
            let made = source.and_then(|source| {
                order.source = source;
                make(service, &order)
            });
            let received = made.map(|data| {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                details.made = now.map_or(0, |d| d.as_secs());
                let name = details.name.clone();
                let kept = stored(|| keep(library, &data, details));
                let data = Arc::new(data);
                Received {
                    kept,
                    decoded: decode(&name, data.clone()),
                    data,
                }
            });
            let _ = sender.send(received);
            ctx.request_repaint();
        });
    }
}

/// What to send of a layer's image, or why nothing can be: then nothing is asked.
fn source(data: &[u8]) -> Result<Source, Failure> {
    let source =
        catch_unwind(|| Source::of(data)).unwrap_or_else(|_| Err("reading it panicked".into()));
    source.map_err(|e| {
        log::warn!("the picture to change can't be read: {e}");
        Failure::Other(tr!("PICTURE_TO_CHANGE_UNREADABLE").to_owned())
    })
}

fn keep(library: Option<PathBuf>, data: &[u8], details: Details) -> Result<(), AddError> {
    let folder = library.ok_or_else(|| AddError::Disk(tr!("PICTURES_NO_FOLDER").to_owned()))?;
    Library::new(folder).add(data, details).map(|_| ())
}

/// What `keep` gives: whatever goes wrong in it, the picture is paid for and must come.
fn stored(keep: impl FnOnce() -> Result<(), AddError>) -> Result<(), AddError> {
    catch_unwind(AssertUnwindSafe(keep))
        .unwrap_or_else(|_| Err(AddError::Disk(tr!("PICTURE_STORE_FAILED").to_owned())))
}

/// The layer of a picture's file, or None when it isn't a picture that can be read.
pub(super) fn decode(name: &str, data: Arc<Vec<u8>>) -> Option<Decoded> {
    let decode = || {
        let mut layer = Layer::new(0, name.to_owned(), PathBuf::from(name));
        layer.data = Some(data);
        let color = ArtworkApp::decode_image(&mut layer).ok()?;
        let preview = layer.preview.as_ref()?;
        let (w, h) = (preview.width(), preview.height());
        let preview = image::RgbaImage::from_raw(w, h, preview.data().to_vec())?;
        let small = render::downscale(&preview, THUMBNAIL_PX);
        let size = [small.width() as usize, small.height() as usize];
        Some(Decoded {
            thumbnail: ColorImage::from_rgba_premultiplied(size, small.as_raw()),
            layer,
            color,
        })
    };
    // Whatever a service sent, its picture is accounted for.
    catch_unwind(AssertUnwindSafe(decode)).ok().flatten()
}

/// A file's name for the picture `name`, one that every system takes: some stop at 255 bytes, and
/// Windows refuses some characters, dots and spaces at the end, and the names of its devices.
pub(in crate::app) fn file_name(name: &str, extension: Option<&str>) -> String {
    const LONGEST: usize = 200;
    let extension = extension.unwrap_or("png");
    let refused = |c: char| c.is_control() || "/\\:*?\"<>|".contains(c);
    let name = name.replace(refused, "-");
    // Room for the dot, and for what is put before a device's name.
    let cut = name
        .trim()
        .floor_char_boundary(LONGEST - extension.len() - 2);
    let name = name.trim()[..cut].trim_end_matches(['.', ' ']);
    match name {
        "" => format!("{}.{extension}", tr!("PICTURE_UNTITLED")),
        name if is_device(name) => format!("_{name}.{extension}"),
        name => format!("{name}.{extension}"),
    }
}

impl ArtworkApp {
    /// Shows the card of a picture that the model proposes; why not, for the model, otherwise.
    pub(super) fn propose_picture(&mut self, call: &Call, ask: Ask) -> Result<(), String> {
        if self.picture_settings.service.is_none() {
            return Err(
                "pictures need a picture service, and none is set: the user chooses one in \
                        Edit > Preferences, Assistant, under Pictures. Say so, and offer shapes, \
                        gradients and effects instead"
                    .into(),
            );
        }
        let (place, original) = match ask.at {
            At::Panel => (self.picture_place(None)?, None),
            At::Area(area) => (self.picture_place(Some(area))?, None),
            At::Layer(id) => {
                let layer = self.doc.layer(id).ok_or("there is no such layer")?;
                let original = Original::of(layer).ok_or("its image is missing")?;
                (Place::of_layer(layer).checked()?, Some(original))
            }
        };
        let State::Running(running) = &mut self.assistant.state else {
            return Err(assistant::STOPPED.into());
        };
        let proposal = Proposal::new(
            call.id.clone(),
            ask,
            place,
            original,
            &self.picture_settings,
        );
        running.card = Some(Card::Proposed(Box::new(proposal)));
        // Nothing goes on before it is answered.
        self.panels.reveal(PanelId::Assistant);
        self.assistant.panel.show_end();
        Ok(())
    }

    /// Where a picture for `area` goes: left, top, width and height, or else the whole panel.
    pub(super) fn picture_place(&self, area: Option<[f32; 4]>) -> Result<Place, String> {
        let page = self.doc.page_mm();
        let place = |of, [x, y, w, h]: [f32; 4]| Place {
            of,
            center: [x + w / 2.0, y + h / 2.0],
            size: [w, h],
        };
        let place = match (area, render::trim_box(self.elements().iter())) {
            (Some(area), _) => place(Of::Area, area),
            (None, None) => place(Of::Page, [0.0, 0.0, page[0], page[1]]),
            (None, Some((lo, hi))) => {
                let bleed = self.cuts().bleed_mm;
                let size = [0, 1].map(|i| hi[i] - lo[i] + 2.0 * bleed);
                place(Of::Panel, [lo[0] - bleed, lo[1] - bleed, size[0], size[1]])
            }
        };
        place.checked()
    }

    /// The card waiting for the user's answer.
    pub(super) fn picture_card(&mut self) -> Option<&mut Box<Proposal>> {
        match &mut self.assistant.state {
            State::Running(Running {
                card: Some(Card::Proposed(proposal)),
                ..
            }) => Some(proposal),
            _ => None,
        }
    }

    /// The assistant waits for the user to answer a card.
    pub(in crate::app) fn assistant_awaits_answer(&self) -> bool {
        matches!(&self.assistant.state, State::Running(running)
            if matches!(running.card, Some(Card::Proposed(_))))
    }

    /// Has the card follow the settings, which can change while it is shown; whether they did.
    pub(super) fn update_picture_card(&mut self) -> bool {
        let Some(covers) = self.picture_card().map(|c| c.place.is_covered()) else {
            return false;
        };
        let panel = covers.then(|| self.picture_place(None).ok()).flatten();
        let settings = self.picture_settings.clone();
        self.picture_card()
            .is_some_and(|card| card.read(&settings, panel))
    }

    /// The user accepted the card: asks for its picture, once.
    pub(super) fn generate_picture(&mut self, ctx: &egui::Context) {
        // Other settings, other prices: they are shown first.
        if self.update_picture_card() {
            return;
        }
        let project = self.project_name();
        let (State::Running(running), Some(entry)) =
            (&mut self.assistant.state, self.assistant.entries.last_mut())
        else {
            return;
        };
        let Some(Card::Proposed(card)) = &mut running.card else {
            return;
        };
        let Some((service, order)) = card.order() else {
            return;
        };
        let shot = Shot {
            id: self.pictures.next_id(),
            name: card.name.clone(),
            place: card.place,
            service,
            model: order.model,
            stage: Stage::Making,
        };
        let opaque = card.transparent && !order.transparent;
        let original = card.original.as_ref().map(|o| (o.id, o.data.clone()));
        // Before it starts: a second click finds no card.
        running.card = Some(Card::Making {
            call: card.call.clone(),
            id: shot.id,
        });
        self.pictures
            .start(ctx, &shot, opaque, order, original, project);
        entry.pictures.push(shot);
    }

    /// The user refused the card: the request goes on without its picture.
    pub(super) fn cancel_picture(&mut self) {
        if self.assistant_awaits_answer() {
            let why = "The user doesn't want this picture: go on without it";
            self.answer_card(Err(why.into()));
        }
    }

    /// Gives the model the result of the call that the request waits for.
    pub(super) fn answer_card(&mut self, result: Result<String, String>) {
        let State::Running(running) = &mut self.assistant.state else {
            return;
        };
        let call = match running.card.take() {
            Some(Card::Proposed(proposal)) => proposal.call,
            Some(Card::Making { call, .. }) => call,
            Some(Card::Placing(placing)) => placing.call,
            None => return,
        };
        self.assistant.results.push(Answered::new(&call, result));
    }

    /// Takes the pictures that have come.
    pub(super) fn poll_pictures(&mut self, ctx: &egui::Context) {
        self.picture_read(ctx);
        self.picture_saved();
        // Nothing changes before the recovery copy is on disk.
        if self.pictures.is_making() && self.autosave.is_copying() {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        let mut come = Vec::new();
        for making in std::mem::take(&mut self.pictures.making) {
            let made = match making.made.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.pictures.making.push(making);
                    continue;
                }
                Ok(made) => made,
                // Its thread died, maybe after it had asked.
                Err(TryRecvError::Disconnected) => {
                    Err(Failure::MaybeBilled(tr!("ASSISTANT_ANSWER_CUT").to_owned()))
                }
            };
            come.push((making, made));
        }
        if !come.is_empty() {
            // Stored by its thread before it came.
            self.refresh_picture_library(ctx);
        }
        for (making, made) in come {
            self.picture_made(ctx, &making, made);
        }
        self.offer_unsaved();
    }

    /// Adds a picture to the artwork if its request still waits for it, and says what became of it.
    fn picture_made(
        &mut self,
        ctx: &egui::Context,
        making: &Making,
        made: Result<Received, Failure>,
    ) {
        let waited = matches!(&self.assistant.state, State::Running(running)
            if matches!(running.card, Some(Card::Making { id, .. }) if id == making.id));
        let name = &making.name;
        let mut unkept = None;
        let made = made.and_then(
            |Received {
                 data,
                 kept,
                 decoded,
             }| {
                let damaged = match kept {
                    Ok(()) => tr!("PICTURE_DAMAGED_IN_LIBRARY"),
                    Err(_) => tr!("ASSISTANT_PICTURE_DAMAGED"),
                };
                // Paid for even if it can't be read: it can be of a kind that the app doesn't know.
                unkept = match kept {
                    _ if data.is_empty() => None,
                    Ok(()) => None,
                    Err(AddError::Disk(why)) => Some((data.clone(), why)),
                    Err(AddError::NotAPicture) => {
                        Some((data.clone(), tr!("PICTURE_KIND_NOT_KEPT").to_owned()))
                    }
                };
                let decoded = decoded.ok_or_else(|| Failure::Other(damaged.to_owned()))?;
                Ok((data, decoded))
            },
        );
        let mut added = false;
        let (stage, answer) = match made {
            Err(failure) => {
                let why = failure.text();
                let (title, told) = if matches!(failure, Failure::MaybeBilled(_)) {
                    (
                        tr!("PICTURE_NOT_RECEIVED_TITLE", name = name),
                        format!(
                            "{why} Tell the user to look at the service's usage page first. Don't \
                             propose it again by yourself: only if the user then asks for it"
                        ),
                    )
                } else {
                    (
                        tr!("PICTURE_NOT_MADE_TITLE", name = name),
                        format!(
                            "There is no picture: {why} Don't ask for it again unless the user \
                             wants it"
                        ),
                    )
                };
                if !waited {
                    self.picture_toast(making.id, Intent::Warning, &title, &why);
                }
                (Stage::Failed(failure), Err(told))
            }
            Ok((data, decoded)) => {
                let texture = format!("assistant-picture-{}", making.id);
                let thumbnail =
                    ctx.load_texture(texture, decoded.thumbnail, TextureOptions::LINEAR);
                let placed = if waited {
                    self.place_picture(ctx, making, decoded.layer, decoded.color)
                } else {
                    Err(assistant::STOPPED.into())
                };
                added = placed.is_ok();
                let answer = placed.map(|text| match making.opaque {
                    true => format!("{text}\nIts background is opaque: this model makes no other"),
                    false => text,
                });
                (Stage::Made { thumbnail, data }, answer)
            }
        };
        match unkept {
            Some((data, why)) => {
                if added {
                    let title = tr!("PICTURE_NOT_KEPT_TITLE", name = name);
                    self.picture_toast(making.id, Intent::Warning, &title, &why);
                }
                self.pictures.unsaved.push(Unsaved {
                    id: making.id,
                    name: name.clone(),
                    data,
                    why,
                    offered: false,
                });
            }
            None if !added && matches!(stage, Stage::Made { .. }) => {
                let title = tr!("PICTURE_ONLY_IN_LIBRARY_TITLE", name = name);
                let text = tr!("PICTURE_ONLY_IN_LIBRARY_TEXT");
                self.picture_toast(making.id, Intent::Info, &title, text);
            }
            None => {}
        }
        // Gone with its conversation, maybe.
        if let Some(shot) = self.shot(making.id) {
            shot.stage = stage;
        }
        if waited {
            self.answer_card(answer);
        }
    }

    /// Says something of the picture `id`, beside what is said of others.
    pub(super) fn picture_toast(&mut self, id: u64, intent: Intent, title: &str, text: &str) {
        let toast = Toast::new(PICTURE_TOAST, intent, title, text);
        self.toasts.push(toast.about(id));
    }

    fn shot(&mut self, id: u64) -> Option<&mut Shot> {
        let entries = self.assistant.entries.iter_mut();
        entries.flat_map(|e| &mut e.pictures).find(|s| s.id == id)
    }

    /// Adds the picture of `making` as a change of the request going on; what to tell the model.
    fn place_picture(
        &mut self,
        ctx: &egui::Context,
        making: &Making,
        mut layer: Layer,
        color: ColorImage,
    ) -> Result<String, String> {
        let place = making.place;
        let before = self.before_change();
        let (elements, shapes) = (self.elements(), self.template_shapes());
        let mut cx = Context {
            doc: &mut self.doc,
            selected: &mut self.selected,
            elements: &elements,
            shapes: &shapes,
            fonts: &self.fonts,
        };
        let change = match making.replaces {
            Some(id) => tools::replace_picture(&mut cx, id, layer)?,
            None => {
                layer.fit_to(place.center, place.size, place.is_covered());
                tools::add_picture(&mut cx, layer, place.is_covered())?
            }
        };
        if let Some(layer) = change.layer.and_then(|id| self.doc.layer_mut(id)) {
            Self::set_image_texture(ctx, layer, color);
        }
        self.changed(ctx, before, change)
    }

    /// Adds a picture of the conversation to the artwork, as the user asks.
    pub(super) fn add_picture(&mut self, ctx: &egui::Context, id: u64) {
        let Some(shot) = self.shot(id) else {
            return;
        };
        let Stage::Made { data, .. } = &shot.stage else {
            return;
        };
        let (name, data, place) = (shot.name.clone(), data.clone(), shot.place);
        let area = (!place.is_covered()).then_some(place);
        self.add_picture_from(ctx, name, area, move || Ok(data));
    }

    /// Adds a picture made earlier to the artwork, once a thread has had it from `read`: fitted in
    /// `area`, or else covering the panel. One at a time.
    pub(in crate::app) fn add_picture_from(
        &mut self,
        ctx: &egui::Context,
        name: String,
        area: Option<Place>,
        read: impl FnOnce() -> Result<Arc<Vec<u8>>, String> + Send + 'static,
    ) {
        if self.pictures.is_adding() || !self.project_free() {
            return;
        }
        let (sender, received) = mpsc::channel();
        self.pictures.adding = Some(Adding {
            id: self.pictures.next_id(),
            name: name.clone(),
            place: area,
            project: self.history.project(),
            read: received,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let damaged = || tr!("ASSISTANT_PICTURE_DAMAGED").to_owned();
            let read = catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Err(damaged()));
            let decoded = read.and_then(|data| decode(&name, data).ok_or_else(damaged));
            let _ = sender.send(decoded);
            ctx.request_repaint();
        });
    }

    /// The user drags or types something of the project: not in the chat's box, which changes
    /// nothing of it.
    pub(super) fn is_editing(&self, ctx: &egui::Context) -> bool {
        let chat = self.assistant.panel.box_id;
        let typing = ctx.egui_wants_keyboard_input()
            && (chat.is_none() || ctx.memory(|m| m.focused()) != chat);
        typing || ctx.input(|i| i.pointer.any_down())
    }

    /// Adds the picture that was being read, if the project is still the one it was for and can be
    /// changed; else says that it isn't added.
    fn picture_read(&mut self, ctx: &egui::Context) {
        // Not in the middle of a drag, nor of what is typed: it would be part of that step.
        if self.pictures.is_adding() && self.is_editing(ctx) {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let read = match self.pictures.adding.as_ref().map(|a| a.read.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(read)) => read,
            Some(Err(TryRecvError::Disconnected)) => {
                Err(tr!("ASSISTANT_PICTURE_DAMAGED").to_owned())
            }
        };
        let Some(adding) = self.pictures.adding.take() else {
            return;
        };
        // The library may have been opened again meanwhile: it holds nothing of the project.
        let free = adding.project == self.history.project() && self.project_free_behind_library();
        let ready = read.and_then(|decoded| {
            if !free {
                return Err(tr!("PICTURE_NOT_ADDED_TEXT").to_owned());
            }
            let place = adding.place.map_or_else(|| self.picture_place(None), Ok)?;
            Ok((decoded, place))
        });
        let (
            Decoded {
                mut layer, color, ..
            },
            place,
        ) = match ready {
            Ok(ready) => ready,
            Err(why) => {
                let title = tr!("PICTURE_NOT_ADDED_TITLE", name = adding.name);
                self.picture_toast(adding.id, Intent::Warning, &title, &why);
                return;
            }
        };
        let covers = place.is_covered();
        layer.fit_to(place.center, place.size, covers);
        let id = tools::insert_picture(&mut self.doc, &mut self.selected, layer, covers);
        if let Some(layer) = self.doc.layer_mut(id) {
            Self::set_image_texture(ctx, layer, color);
        }
        self.dirty = true;
        // A step at once: none is recorded while the chat's box has the keyboard.
        self.history.update(&self.doc, true);
    }

    /// The page to report a picture of the conversation.
    pub(super) fn picture_report(&mut self, id: u64) -> Option<String> {
        let shot = self.shot(id)?;
        Some(report::picture_page(Some(shot.service), shot.model))
    }

    /// The page to report a picture of the library.
    pub(in crate::app) fn library_report(details: &Details) -> String {
        report::picture_page(Service::from_id(&details.service), &details.model)
    }

    /// Offers to save, one at a time, the pictures that are nowhere else. The offer goes while the
    /// artwork holds its picture, and while the question asked on closing is about them.
    fn offer_unsaved(&mut self) {
        // The project is put aside while a template is edited.
        let doc = self.editing.as_ref().map_or(&self.doc, |e| &e.project);
        let question = Some(Leave::CloseWithoutPicture);
        let asked = self.confirm_leave == question || self.leave_after_save == question;
        let unsaved = &mut self.pictures.unsaved;
        for picture in unsaved.iter_mut().filter(|p| p.offered) {
            picture.offered = !asked && !holds(doc, &picture.data);
        }
        if unsaved.iter().any(|p| p.offered) {
            return;
        }
        self.toasts.remove(SAVE_PICTURE_TOAST);
        if asked || self.pictures.saving.is_some() {
            return;
        }
        let Some(picture) = unsaved.iter_mut().find(|p| !holds(doc, &p.data)) else {
            return;
        };
        picture.offered = true;
        // The offer says it too.
        self.toasts.remove_about(PICTURE_TOAST, picture.id);
        let title = tr!("PICTURE_NOT_KEPT_TITLE", name = picture.name);
        let text = format!("{}\n{}", picture.why, tr!("PICTURE_NOT_KEPT_TEXT"));
        // Of those that stay until they are closed.
        let toast = Toast::new(SAVE_PICTURE_TOAST, Intent::Error, &title, text.trim());
        self.toasts.push(toast.action(tr!("SAVE_PICTURE_AS")));
    }

    /// Asks where to save the picture offered, or else the first that is saved nowhere.
    pub(in crate::app) fn pick_picture_file(&mut self, ctx: &egui::Context) {
        let Some(at) = self.pictures.to_save() else {
            return;
        };
        let picture = &mut self.pictures.unsaved[at];
        // Offered again until it is saved.
        picture.offered = false;
        if self.browser.is_open() {
            return;
        }
        self.pictures.chosen = Some(picture.id);
        let format = image::guess_format(&picture.data).ok();
        let extension = format.and_then(|f| f.extensions_str().first().copied());
        let default_name = file_name(&picture.name, extension);
        self.request_file(
            ctx,
            Request {
                purpose: Purpose::SavePicture,
                title: tr!("SAVE_PICTURE_DIALOG_TITLE"),
                save: true,
                multiple: false,
                filters: IMAGE_FILTERS,
                default_name,
            },
        );
    }

    /// Lets go of the picture offered once its toast is closed.
    pub(in crate::app) fn forget_unsaved_picture(&mut self) {
        let asked =
            self.browser.is_open() || self.overwrite.is_some() || self.pictures.saving.is_some();
        let closed = !self.toasts.is_up(SAVE_PICTURE_TOAST);
        if closed && !asked {
            self.pictures.unsaved.retain(|p| !p.offered);
        }
    }

    /// Writes the picture chosen to `path`, on a thread. It counts as lost until it is there.
    pub(in crate::app) fn save_picture(&mut self, ctx: &egui::Context, path: PathBuf) {
        let chosen = self.pictures.chosen;
        let mut unsaved = self.pictures.unsaved.iter_mut();
        let Some(picture) = unsaved.find(|p| Some(p.id) == chosen) else {
            return;
        };
        if self.pictures.saving.is_some() {
            return;
        }
        picture.offered = false;
        self.toasts.remove(SAVE_PICTURE_TOAST);
        let (sender, done) = mpsc::channel();
        let (data, ctx) = (picture.data.clone(), ctx.clone());
        self.pictures.saving = Some(Saving {
            id: picture.id,
            done,
        });
        std::thread::spawn(move || {
            let write = |tmp: &Path| std::fs::write(tmp, &*data).map_err(|e| e.to_string());
            let _ = sender.send(project::write_safely(&path, write));
            ctx.request_repaint();
        });
    }

    /// Lets go of the picture once it is saved; it is offered again if it couldn't be.
    fn picture_saved(&mut self) {
        let done = match self.pictures.saving.as_ref().map(|s| s.done.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(done)) => done,
            Some(Err(TryRecvError::Disconnected)) => Err(tr!("PICTURE_SAVE_FAILED").to_owned()),
        };
        let Some(saving) = self.pictures.saving.take() else {
            return;
        };
        match done {
            Ok(()) => self.pictures.unsaved.retain(|p| p.id != saving.id),
            Err(e) => self.messages.push(e),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use serde_json::json;

    use super::super::tests::*;
    use super::*;
    use crate::app::testing;
    use crate::assistant::pictures::Size;

    impl Pictures {
        /// Keeps the pictures in `folder`.
        pub(in crate::app) fn set_folder(&mut self, folder: PathBuf) {
            self.library = Some(folder);
        }
    }

    /// What a picture was asked with.
    pub(in crate::app::assistant) struct Asked {
        service: Service,
        pub(in crate::app::assistant) model: &'static str,
        pub(in crate::app::assistant) prompt: String,
        size: Size,
        transparent: bool,
        /// The file sent to be changed, and its type.
        source: Option<(Vec<u8>, &'static str)>,
    }

    /// Stands in for the services, which cost money: it makes what it is given, once it is.
    pub(in crate::app::assistant) struct Maker {
        pub(in crate::app::assistant) asked: Receiver<Asked>,
        give: Sender<Result<Vec<u8>, Failure>>,
        library: PathBuf,
    }

    impl Maker {
        /// Has `w` use it, for Google, with a library of its own.
        pub(in crate::app::assistant) fn new(w: &mut Window) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let library =
                std::env::temp_dir().join(format!("assistant-pictures-{}-{n}", std::process::id()));
            let (asking, asked) = mpsc::channel();
            let (give, given) = mpsc::channel::<Result<Vec<u8>, Failure>>();
            let given = Mutex::new(given);
            w.app.pictures.make = Arc::new(move |service, order| {
                let _ = asking.send(Asked {
                    service,
                    model: order.model,
                    prompt: order.prompt.clone(),
                    size: order.size,
                    transparent: order.transparent,
                    source: (order.source.as_ref()).map(|s| (s.data.clone(), s.mime)),
                });
                given.lock().unwrap().recv().expect("never given")
            });
            w.app.pictures.library = Some(library.clone());
            w.app.picture_settings.choose(Some(Service::Google));
            Self {
                asked,
                give,
                library,
            }
        }

        pub(in crate::app::assistant) fn give(&self, made: Result<Vec<u8>, Failure>) {
            self.give.send(made).unwrap();
        }

        fn next(&self) -> Asked {
            let asked = self.asked.recv_timeout(Duration::from_secs(20));
            asked.expect("nothing asked")
        }

        fn kept(&self) -> Vec<Details> {
            let pictures = Library::new(self.library.clone()).list().pictures;
            pictures.into_iter().map(|p| p.details).collect()
        }
    }

    impl Drop for Maker {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.library).ok();
        }
    }

    pub(in crate::app::assistant) fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 90, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    /// The model proposes a picture for `area`.
    pub(in crate::app::assistant) fn proposes(area: serde_json::Value) -> Step {
        uses(&[picture(area, false)])
    }

    fn picture(area: serde_json::Value, transparent: bool) -> (&'static str, serde_json::Value) {
        let input = json!({"prompt": "A city at night", "name": "City", "area": area,
            "transparent": transparent});
        (tools::PICTURE, input)
    }

    /// The model proposes to change the picture of the layer `id`.
    pub(in crate::app::assistant) fn changes(id: u64) -> Step {
        let input = json!({"layer": id, "prompt": "Make it night", "name": "By night"});
        uses(&[(tools::CHANGE_PICTURE, input)])
    }

    impl Window {
        /// Has a layer of the image `data`, 100 mm wide, of this id, before anything is asked.
        pub(in crate::app::assistant) fn has_photo(&mut self, id: u64, data: Vec<u8>) {
            let mut layer = Layer::new(id, "Photo".into(), "photo.png".into());
            layer.data = Some(Arc::new(data));
            ArtworkApp::load_image(&self.ctx, &mut layer).unwrap();
            let [w, h] = layer.size_px.map(|px| px as f32);
            layer.fit_to([120.0, 100.0], [100.0, 100.0 * h / w], false);
            self.app.doc.layers.push(Node::Layer(Box::new(layer)));
            self.app.doc.next_id = self.app.doc.next_id.max(id + 1);
            self.app.history.reset(&self.app.doc);
            self.frames(1);
        }

        /// Asks, and waits for the card.
        pub(in crate::app::assistant) fn until_card(&mut self) {
            self.ask("A picture");
            self.until(|app| app.assistant_awaits_answer() || !app.assistant_running());
            assert!(self.app.assistant_awaits_answer(), "no card");
        }

        pub(in crate::app::assistant) fn generate(&mut self) {
            let ctx = self.ctx.clone();
            self.app.generate_picture(&ctx);
        }

        fn until_made(&mut self) {
            self.until(|app| !app.pictures.is_making());
            self.frames(2);
        }

        pub(in crate::app::assistant) fn until_done(&mut self) {
            self.until(|app| !app.assistant_running());
            self.frames(2);
        }

        fn drawn(&mut self) -> String {
            let app = &mut self.app;
            let drawn = testing::settle(&self.ctx, |ctx| Self::draw(app, ctx, false));
            let texts: Vec<String> = drawn.into_iter().map(|(text, _)| text).collect();
            texts.join("\n")
        }

        /// What is drawn with the pointer on the line that starts with `start`.
        fn hovered(&mut self, start: &str) -> String {
            self.ctx.all_styles_mut(|s| {
                s.interaction.tooltip_delay = 0.0;
                s.interaction.show_tooltips_only_when_still = false;
            });
            let app = &mut self.app;
            let mut show = |ctx: &egui::Context| Self::draw(app, ctx, false);
            let drawn = testing::settle(&self.ctx, &mut show);
            let line = drawn.iter().find(|(text, _)| text.starts_with(start));
            let at = line.expect("the line is drawn").1.center();
            testing::frame(&self.ctx, vec![egui::Event::PointerMoved(at)], &mut show);
            let drawn = testing::settle(&self.ctx, show);
            let texts: Vec<String> = drawn.into_iter().map(|(text, _)| text).collect();
            texts.join("\n")
        }

        fn press(&mut self, text: &str) {
            let app = &mut self.app;
            testing::click(&self.ctx, text, |ctx| Self::draw(app, ctx, false));
            self.frames(1);
        }

        fn asks_to_close(&mut self) {
            let mut input = egui::RawInput::default();
            let root = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            root.events.push(egui::ViewportEvent::Close);
            let app = &mut self.app;
            let mut out = self.ctx.run_ui(input, |ui| app.guard_close(ui.ctx()));
            out.textures_delta.clear();
        }

        /// The result of the last call, as the model got it.
        pub(in crate::app::assistant) fn told(&self) -> (bool, String) {
            let mut results = Vec::new();
            while results.is_empty() {
                results = self.next_sent().results;
            }
            let last = results.last().unwrap();
            (last.error, text_of(last))
        }

        pub(in crate::app::assistant) fn images(&self) -> Vec<&Layer> {
            let leaves = self.app.doc.leaves().into_iter().map(|l| l.layer);
            leaves.filter(|l| l.data.is_some()).collect()
        }
    }

    #[test]
    fn nothing_is_asked_before_generate() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.frames(5);
        assert!(maker.asked.try_recv().is_err() && !w.app.pictures.is_making());
        assert!(w.app.assistant_awaits_answer() && w.app.assistant_running());
        w.generate();
        assert!(!w.app.assistant_awaits_answer() && w.app.pictures.is_making());
        let asked = maker.next();
        let best = pictures::offers(&Service::Google.models()[0], w.app.doc.page_mm(), true);
        assert_eq!(asked.size, best[pictures::best(&best)].size);
        assert_eq!(asked.prompt, "A city at night");
        maker.give(Ok(png(64, 48)));
        w.until_done();
        assert!(maker.asked.try_recv().is_err());
    }

    #[test]
    fn the_library_opened_meanwhile_holds_no_request() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        let ctx = w.ctx.clone();
        w.app.run_command(&ctx, Command::PictureLibrary);
        assert!(w.app.picture_library.is_some());
        let drawn = w.drawn();
        assert!(drawn.contains(tr!("PICTURE_LIBRARY_TITLE")), "{drawn}");
        let why = w.app.library_add_off();
        assert_eq!(why, Some(tr!("ADD_PICTURE_OFF_ASSISTANT")));
        // The card is answered and its picture placed, the window still open.
        w.generate();
        maker.give(Ok(png(64, 48)));
        w.until_done();
        assert_eq!(w.images().len(), 1);
    }

    #[test]
    fn typing_in_the_chat_box_doesnt_hold_add_to_artwork() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        maker.give(Ok(png(64, 48)));
        w.until_done();
        w.app.undo();
        w.app.panels.reveal(PanelId::Assistant);
        w.app.assistant.panel.focus = true;
        w.frames(3);
        assert!(w.ctx.egui_wants_keyboard_input(), "the box has no focus");
        let (ctx, id) = (w.ctx.clone(), w.last().pictures[0].id);
        w.app.add_picture(&ctx, id);
        w.until(|app| !app.doc.layers.is_empty());
        // A step of its own, though the box still has the keyboard.
        assert!(w.ctx.egui_wants_keyboard_input() && w.app.history.can_undo());
    }

    #[test]
    fn a_picture_becomes_a_layer_in_the_requests_step() {
        let mut w = Window::new(vec![vec![
            uses(&[
                square("#ff0000"),
                picture(json!("panel"), false),
                square("#00ff00"),
            ]),
            says("Done."),
        ]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        // What comes after waits.
        assert_eq!(w.app.doc.layers.len(), 1);
        w.generate();
        w.frames(3);
        assert_eq!(w.app.doc.layers.len(), 1);
        // Not of the size asked for.
        maker.give(Ok(png(594, 420)));
        w.until_done();
        assert_eq!(w.app.doc.layers.len(), 3);
        let Some(Node::Layer(layer)) = w.app.doc.layers.first() else {
            panic!("not at the bottom");
        };
        assert!(layer.name == "City" && layer.texture.is_some());
        assert_eq!(layer.size_px, [594, 420]);
        let [width, height] = layer.size_mm();
        assert!(width >= 296.9 && height >= 209.9, "{width} x {height}");
        w.next_sent();
        let results = w.next_sent().results;
        assert_eq!(results.len(), 3);
        let told = text_of(&results[1]);
        assert!(!results[1].error);
        assert!(
            told.contains("594 x 420 px") && told.contains("51 DPI"),
            "{told}"
        );
        assert_eq!(w.last().changes.len(), 3);
        assert_eq!(w.last().step, Some(w.app.history.step()));
        let kept = maker.kept();
        assert_eq!(
            (&*kept[0].name, &*kept[0].prompt),
            ("City", "A city at night")
        );
        assert_eq!((&*kept[0].service, kept[0].made > 0), ("google", true));

        assert!(w.last().pictures[0].is_in(&w.app.doc));
        w.app.undo();
        w.frames(2);
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
        assert_eq!(maker.kept().len(), 1);
        // The conversation still has it.
        let shot = &w.last().pictures[0];
        assert!(!shot.is_in(&w.app.doc));
        let (ctx, id) = (w.ctx.clone(), shot.id);
        w.app.add_picture(&ctx, id);
        // Once, however often it is asked.
        w.app.add_picture(&ctx, id);
        w.until(|app| !app.doc.layers.is_empty());
        w.frames(5);
        assert!(w.images().len() == 1 && w.app.dirty && w.app.history.can_undo());
        assert!(w.last().pictures[0].is_in(&w.app.doc));
    }

    #[test]
    fn a_picture_for_an_area_is_fitted_in_it_above_the_selection() {
        let area = json!([20, 30, 100, 50]);
        let step = uses(&[square("#ff0000"), picture(area, true)]);
        let mut w = Window::new(vec![vec![step, says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        assert!(maker.next().transparent);
        maker.give(Ok(png(100, 100)));
        w.until_done();
        let Some(Node::Layer(layer)) = w.app.doc.layers.get(1) else {
            panic!("not above");
        };
        assert_eq!(layer.transform.center, [70.0, 55.0]);
        let [width, height] = layer.size_mm();
        assert!((width - 50.0).abs() < 0.01 && (height - 50.0).abs() < 0.01);
    }

    #[test]
    fn a_picture_for_the_panel_covers_its_bleed() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let _maker = Maker::new(&mut w);
        w.app.templates = template::scan(&crate::template::tests::fixtures_dir());
        w.app.take_template(Some("cosmox - T16".into()));
        w.app.use_template_page();
        w.app.export_settings.bleed_mm = 3.0;
        w.frames(2);
        w.until_card();
        let (lo, hi) = render::trim_box(w.app.elements().iter()).unwrap();
        let bleed = w.app.cuts().bleed_mm;
        let place = w.app.picture_card().unwrap().place;
        assert!(bleed > 0.0 && place.of == Of::Panel);
        for i in 0..2 {
            assert!((place.size[i] - (hi[i] - lo[i] + 2.0 * bleed)).abs() < 0.01);
            assert!((place.center[i] - (hi[i] + lo[i]) / 2.0).abs() < 0.01);
        }
    }

    #[test]
    fn the_old_picture_is_hidden_below_the_new() {
        let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
        let maker = Maker::new(&mut w);
        let photo = png(60, 40);
        w.has_photo(7, photo.clone());
        w.until_card();
        w.frames(3);
        // Nothing leaves before Generate.
        assert!(maker.asked.try_recv().is_err() && w.app.doc.layers.len() == 1);
        w.generate();
        let asked = maker.next();
        assert_eq!(asked.prompt, "Make it night");
        assert!(asked.source == Some((photo, "image/png")));
        assert!(!asked.transparent);
        maker.give(Ok(png(120, 80)));
        w.until_done();

        let layers: Vec<&Layer> = (w.app.doc.layers.iter())
            .filter_map(Node::as_layer)
            .collect();
        let [old, new] = layers[..] else {
            panic!("{} layers", layers.len());
        };
        assert!(old.id == 7 && !old.visible);
        assert!(new.name == "By night" && new.visible && new.texture.is_some());
        assert_eq!(new.size_px, [120, 80]);
        assert_eq!(new.transform.center, [120.0, 100.0]);
        assert!((new.size_mm()[0] - 100.0).abs() < 0.01);
        assert_eq!(w.app.selected, Some(new.id));
        let (error, told) = {
            w.next_sent();
            w.told()
        };
        assert!(!error && told.contains("120 x 80 px"), "{told}");
        assert_eq!(maker.kept()[0].name, "By night");
        assert!(w.last().pictures[0].is_in(&w.app.doc));
        assert_eq!(w.last().changes.len(), 1);
        // One step.
        w.app.undo();
        w.frames(2);
        assert_eq!(w.app.doc.layers.len(), 1);
        assert!(w.app.doc.layer(7).unwrap().visible && !w.app.history.can_undo());
        // Added again, it goes where the layer is.
        let (ctx, id) = (w.ctx.clone(), w.last().pictures[0].id);
        w.app.add_picture(&ctx, id);
        w.until(|app| app.doc.layers.len() == 2);
        let added = w.images()[1];
        let [x, y] = added.transform.center;
        assert!((x - 120.0).abs() < 0.01 && (y - 100.0).abs() < 0.01);
        assert!((added.size_mm()[0] - 100.0).abs() < 0.01);
    }

    #[test]
    fn the_size_asked_follows_the_picture_to_change() {
        let asked = |change: fn(&mut Layer)| {
            let mut w = Window::new(vec![vec![changes(7), waits()]]);
            let _maker = Maker::new(&mut w);
            w.has_photo(7, png(60, 40));
            change(w.app.doc.layer_mut(7).unwrap());
            w.frames(1);
            w.until_card();
            let card = w.app.picture_card().unwrap();
            let offer = *card.offer().unwrap();
            (card.place.size, offer.size, offer.dpi)
        };
        let size = |size| Size::Google { ratio: "3:2", size };
        // 100 mm wide: 1248 px are enough.
        let (mm, offer, dpi) = asked(|_| {});
        assert_eq!(offer, size("1K"));
        assert!((mm[0] - 100.0).abs() < 0.01 && (mm[1] - 66.67).abs() < 0.01);
        assert!((dpi - 1248.0 / 100.0 * 25.4).abs() < 0.5, "{dpi}");
        // Turned, it is as large.
        let turned = asked(|l| l.transform.rotation_deg = 90.0);
        assert_eq!(turned.1, size("1K"));
        assert!((turned.0[0] - 100.0).abs() < 0.01 && (turned.2 - dpi).abs() < 0.5);
        // Stretched or distorted, what counts is where its pixels are the largest.
        let stretched = asked(|l| l.transform.scale[1] *= 4.0);
        assert_eq!(stretched.1, size("2K"));
        assert!(stretched.2 < dpi / 1.5, "{}", stretched.2);
        let distorted = asked(|l| l.transform.distort[1] = [2.0, 0.0]);
        assert_eq!(distorted.1, size("2K"));
        assert!((distorted.0[0] - 300.0).abs() < 0.1, "{:?}", distorted.0);
    }

    #[test]
    fn a_picture_with_clear_parts_is_asked_for_as_one() {
        let mut clear = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(60, 40, image::Rgba([9, 9, 9, 0]))
            .write_to(&mut clear, image::ImageFormat::Png)
            .unwrap();
        let clear = clear.into_inner();
        let [able, unable] = Service::Google.models() else {
            panic!("other models");
        };
        for model in [able, unable] {
            let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
            let maker = Maker::new(&mut w);
            w.app.picture_settings.model = model.id.into();
            w.has_photo(7, clear.clone());
            w.until_card();
            let card = w.app.picture_card().unwrap();
            assert_eq!(card.capable_model().is_some(), model.id == unable.id);
            w.generate();
            assert_eq!(maker.next().transparent, model.transparent);
            maker.give(Ok(png(60, 40)));
            w.until_done();
            w.next_sent();
            assert_eq!(w.told().1.contains("opaque"), !model.transparent);
        }
    }

    #[test]
    fn a_photo_to_change_says_nothing_of_where_it_was_taken() {
        let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.has_photo(7, crate::template::location::located_jpeg());
        w.until_card();
        w.generate();
        let (sent, mime) = maker.next().source.unwrap();
        assert_eq!(mime, "image/jpeg");
        assert!(!sent.windows(4).any(|w| w == b"Exif"));
        // As the app shows it.
        let sent = image::load_from_memory(&sent).unwrap();
        assert_eq!([sent.width(), sent.height()], w.images()[0].size_px);
        maker.give(Ok(png(60, 40)));
        w.until_done();
    }

    #[test]
    fn a_picture_that_cant_be_read_isnt_sent() {
        let mut w = Window::new(vec![vec![changes(7), says("Sorry.")]]);
        let maker = Maker::new(&mut w);
        w.has_photo(7, png(60, 40));
        w.app.doc.layer_mut(7).unwrap().data = Some(Arc::new(b"?".to_vec()));
        w.until_card();
        w.generate();
        w.until_done();
        assert!(maker.asked.try_recv().is_err() && !w.app.pictures.would_be_lost());
        w.next_sent();
        assert!(w.told().0);
    }

    #[test]
    fn a_picture_whose_layer_is_gone_goes_to_the_library() {
        let mut w = Window::new(vec![vec![changes(7), says("Sorry.")]]);
        let maker = Maker::new(&mut w);
        w.has_photo(7, png(60, 40));
        w.until_card();
        w.generate();
        w.app.doc.layers.clear();
        maker.give(Ok(png(60, 40)));
        w.until_done();
        assert!(w.app.doc.layers.is_empty() && maker.kept().len() == 1);
        let said = tr!("PICTURE_ONLY_IN_LIBRARY_TITLE", name = "By night");
        assert!(w.drawn().contains(&said));
        w.next_sent();
        assert!(w.told().0);
    }

    #[test]
    fn a_layer_that_cant_be_changed_gets_no_card() {
        let mut w = Window::new(vec![vec![changes(7), changes(8), says("Sorry.")]]);
        let _maker = Maker::new(&mut w);
        w.has_photo(7, png(60, 40));
        w.app.doc.layer_mut(7).unwrap().locked = true;
        w.request("Make it night");
        assert!(w.last().pictures.is_empty());
        w.next_sent();
        assert!(w.told().1.contains("locked"));
        assert!(w.told().1.contains("no layer 8"));
    }

    #[test]
    fn a_canceled_card_lets_the_request_go_on() {
        let step = uses(&[picture(json!("panel"), false), square("#ff0000")]);
        let mut w = Window::new(vec![vec![step, says("Without it.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.app.cancel_picture();
        w.until_done();
        assert!(maker.asked.try_recv().is_err());
        assert_eq!(
            (w.app.doc.layers.len(), &*w.last().answer),
            (1, "Without it.")
        );
        w.next_sent();
        let results = w.next_sent().results;
        assert!(results[0].error && text_of(&results[0]).contains("doesn't want"));
        assert!(!results[1].error);
    }

    #[test]
    fn a_failure_is_told_and_not_tried_again() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Sorry.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        maker.give(Err(Failure::Credit));
        w.until_done();
        maker.next();
        assert!(maker.asked.try_recv().is_err());
        let (error, told) = w.told();
        assert!(error && told.contains(&Failure::Credit.text()), "{told}");
        assert!(told.contains("unless the user"), "{told}");
        assert!(matches!(
            w.last().pictures[0].stage,
            Stage::Failed(Failure::Credit)
        ));
        assert!(w.app.doc.layers.is_empty() && maker.kept().is_empty());
    }

    #[test]
    fn a_thread_that_dies_ends_the_wait() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Sorry.")]]);
        let _maker = Maker::new(&mut w);
        w.app.pictures.make = Arc::new(|_, _| panic!("a panic that the test wants"));
        w.until_card();
        w.generate();
        w.until_done();
        assert!(w.told().0 && !w.app.pictures.would_be_lost());
        // Nobody knows how far it went.
        assert!(matches!(
            w.last().pictures[0].stage,
            Stage::Failed(Failure::MaybeBilled(_))
        ));
    }

    #[test]
    fn a_stopped_picture_goes_to_the_library_only() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Fine.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        w.frames(2);
        assert!(w.app.pictures.is_making() && !w.app.assistant_running());
        maker.give(Ok(png(64, 48)));
        w.until_made();
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
        assert_eq!(maker.kept().len(), 1);
        let said = tr!("PICTURE_ONLY_IN_LIBRARY_TITLE", name = "City");
        assert!(w.drawn().contains(&said));
        assert!(matches!(w.last().pictures[0].stage, Stage::Made { .. }));
        w.request("Go on");
        assert_eq!(w.told(), (true, assistant::STOPPED.to_owned()));
    }

    #[test]
    fn a_later_request_doesnt_get_it() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        w.ask("Something else");
        maker.give(Ok(png(64, 48)));
        w.until_made();
        assert!(w.app.assistant_running() && w.app.doc.layers.is_empty());
        assert_eq!(maker.kept().len(), 1);
    }

    #[test]
    fn another_project_doesnt_get_it() {
        let conversation = || vec![proposes(json!("panel")), waits()];
        let mut w = Window::new(vec![conversation(), conversation()]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        maker.next();
        let ctx = w.ctx.clone();
        w.app.leave_now(&ctx, Leave::CloseProject);
        w.app.no_project = false;
        // Its own request waits for a picture too.
        w.until_card();
        maker.give(Ok(png(64, 48)));
        w.until_made();
        assert!(w.app.doc.layers.is_empty() && w.app.assistant_awaits_answer());
        assert_eq!(maker.kept().len(), 1);
        let said = tr!("PICTURE_ONLY_IN_LIBRARY_TITLE", name = "City");
        assert!(w.drawn().contains(&said));
    }

    #[test]
    fn a_new_conversation_or_no_provider_doesnt_lose_it() {
        let ends: [fn(&mut ArtworkApp); 2] = [
            |app| app.new_conversation(),
            |app| app.assistant_settings.provider = None,
        ];
        for end in ends {
            let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
            let maker = Maker::new(&mut w);
            w.until_card();
            w.generate();
            end(&mut w.app);
            w.frames(2);
            assert!(!w.app.assistant_running());
            maker.give(Ok(png(64, 48)));
            w.until_made();
            assert!(w.app.doc.layers.is_empty());
            assert_eq!(maker.kept().len(), 1);
        }
    }

    /// Has `maker`'s library be where nothing can be written.
    fn no_room(w: &mut Window, maker: &Maker) {
        std::fs::write(&maker.library, "a file").unwrap();
        w.app.pictures.library = Some(maker.library.join("pictures"));
    }

    #[test]
    fn a_picture_that_cant_be_stored_is_still_placed() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        maker.give(Ok(png(64, 48)));
        w.until_done();
        assert_eq!(w.images().len(), 1);
        assert!(!w.told().0);
        let said = tr!("PICTURE_NOT_KEPT_TITLE", name = "City");
        assert!(w.drawn().contains(&said));
        // It is in the artwork, which isn't saved.
        assert!(!w.app.toasts.is_up(SAVE_PICTURE_TOAST) && w.app.pictures.would_be_lost());
        std::fs::remove_file(&maker.library).unwrap();
    }

    /// A window with a picture in its artwork that the library couldn't keep.
    pub(in crate::app::assistant) fn placed_unkept() -> (Window, Maker) {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        maker.give(Ok(png(64, 48)));
        w.until_done();
        assert_eq!(w.images().len(), 1);
        // No longer needed: what is saved goes beside it.
        std::fs::remove_file(&maker.library).unwrap();
        (w, maker)
    }

    fn is_offered(w: &mut Window) -> bool {
        w.frames(2);
        w.app.toasts.is_up(SAVE_PICTURE_TOAST)
    }

    #[test]
    fn a_picture_not_kept_is_offered_while_it_isnt_in_the_artwork() {
        let (mut w, _maker) = placed_unkept();
        assert!(!is_offered(&mut w));
        w.app.undo();
        assert!(is_offered(&mut w));
        // Said once.
        let said = tr!("PICTURE_NOT_KEPT_TITLE", name = "City");
        assert_eq!(w.drawn().matches(&said).count(), 1);
        w.app.redo();
        assert!(!is_offered(&mut w) && w.images().len() == 1);
        w.app.doc.layers.clear();
        assert!(is_offered(&mut w));
        w.asks_to_close();
        assert_eq!(w.app.confirm_leave, Some(Leave::Close));
        w.press(tr!("CLOSE_WITHOUT_SAVING"));
        assert_eq!(w.app.confirm_leave, Some(Leave::CloseWithoutPicture));
        assert!(!w.app.closing);
    }

    #[test]
    fn another_project_brings_back_the_offer() {
        let (mut w, _maker) = placed_unkept();
        w.app.leave_now(&w.ctx.clone(), Leave::CloseProject);
        assert!(is_offered(&mut w) && w.app.pictures.would_be_lost());
    }

    #[test]
    fn a_template_edited_meanwhile_isnt_another_project() {
        let (mut w, _maker) = placed_unkept();
        w.app.new_template();
        assert!(w.app.editing.is_some());
        assert!(!is_offered(&mut w) && w.app.pictures.would_be_lost());
    }

    #[test]
    fn closing_without_saving_offers_to_save_the_picture() {
        let (mut w, maker) = placed_unkept();
        w.asks_to_close();
        w.press(tr!("CLOSE_WITHOUT_SAVING"));
        w.frames(2);
        let question = tr!("QUIT_UNSAVED_PICTURE", name = "City");
        let drawn = w.drawn();
        assert!(drawn.contains(&question), "{drawn}");
        assert!(!drawn.contains(tr!("WAIT_FOR_PICTURE")), "{drawn}");

        // Canceled: the app stays.
        w.app.restarting = true;
        w.press(tr!("CANCEL"));
        assert!(w.app.confirm_leave.is_none() && !w.app.closing && !w.app.restarting);
        assert!(w.app.pictures.would_be_lost());

        // No file chosen: it stays too.
        w.app.leave_now(&w.ctx.clone(), Leave::Close);
        w.frames(1);
        w.press(tr!("SAVE_PICTURE_AS"));
        assert!(w.app.browser.is_open() && w.app.confirm_leave.is_none());
        w.asks_to_close();
        assert!(w.app.confirm_leave.is_none(), "two questions");
        w.app.browser.close();
        w.frames(2);
        assert!(!w.app.closing && w.app.leave_after_save.is_none());
        assert!(w.app.pictures.would_be_lost());

        // Saved: it closes.
        w.app.leave_now(&w.ctx.clone(), Leave::Close);
        w.frames(1);
        w.press(tr!("SAVE_PICTURE_AS"));
        w.app.browser.close();
        let path = maker.library.with_extension("png");
        let ctx = w.ctx.clone();
        w.app
            .on_files(&ctx, Purpose::SavePicture, vec![path.clone()], true);
        w.until(|app| app.closing);
        assert_eq!(std::fs::read(&path).unwrap(), png(64, 48));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn each_picture_saved_nowhere_is_asked_about_on_closing() {
        let mut w = Window::new(vec![]);
        for id in [1, 2] {
            w.app.pictures.unsaved.push(Unsaved {
                id,
                name: format!("City {id}"),
                data: Arc::new(png(4, 4)),
                why: "No room.".into(),
                offered: false,
            });
        }
        let ctx = w.ctx.clone();
        w.app.leave_now(&ctx, Leave::Close);
        w.frames(1);
        w.press(tr!("SAVE_PICTURE_AS"));
        w.app.browser.close();
        let path = std::env::temp_dir().join(format!("artwork-city-{}.png", std::process::id()));
        w.app
            .on_files(&ctx, Purpose::SavePicture, vec![path.clone()], true);
        w.until(|app| app.confirm_leave.is_some());
        std::fs::remove_file(path).unwrap();
        assert!(!w.app.closing);
        let question = tr!("QUIT_UNSAVED_PICTURE", name = "City 2");
        assert!(w.drawn().contains(&question));
    }

    #[test]
    fn the_offer_and_the_question_arent_up_together() {
        let (mut w, _maker) = placed_unkept();
        w.app.undo();
        assert!(is_offered(&mut w) && !w.app.dirty);
        w.asks_to_close();
        assert_eq!(w.app.confirm_leave, Some(Leave::CloseWithoutPicture));
        assert!(!is_offered(&mut w));
        w.press(tr!("CANCEL"));
        assert!(is_offered(&mut w) && w.app.pictures.would_be_lost());
        w.asks_to_close();
        w.press(tr!("QUIT_ANYWAY"));
        assert!(w.app.closing);
    }

    #[test]
    fn a_picture_in_a_saved_project_isnt_lost() {
        let (mut w, maker) = placed_unkept();
        let path = maker.library.with_extension("artwork");
        w.app.save_to(path.clone());
        assert!(path.exists() && !w.app.pictures.would_be_lost());
        w.frames(2);
        w.asks_to_close();
        assert!(w.app.confirm_leave.is_none());
        w.app.undo();
        assert!(!is_offered(&mut w));
        std::fs::remove_file(&path).unwrap();

        // Undone before the project is saved, it isn't in it.
        let (mut w, _maker) = placed_unkept();
        w.app.undo();
        w.app.save_to(path.clone());
        assert!(is_offered(&mut w) && w.app.pictures.would_be_lost());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn two_pictures_that_end_together_are_both_told() {
        let mut w = Window::new(vec![vec![
            proposes(json!("panel")),
            proposes(json!("panel")),
            waits(),
        ]]);
        let maker = Maker::new(&mut w);
        for _ in 0..2 {
            w.until_card();
            w.generate();
            maker.next();
            w.app.stop_assistant();
        }
        maker.give(Ok(png(64, 48)));
        maker.give(Err(Failure::Credit));
        w.until_made();
        let drawn = w.drawn();
        for said in [
            tr!("PICTURE_ONLY_IN_LIBRARY_TITLE", name = "City"),
            tr!("PICTURE_NOT_MADE_TITLE", name = "City"),
        ] {
            assert!(drawn.contains(&said), "{said}: {drawn}");
        }
    }

    #[test]
    fn a_picture_that_may_be_billed_is_told_as_such() {
        let lost = || Err(Failure::MaybeBilled("timeout".into()));
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Sorry.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        maker.give(lost());
        w.until_done();
        let (error, told) = w.told();
        assert!(error && told.contains("usage page"), "{told}");
        assert!(told.contains("Don't propose it again"), "{told}");
        assert!(!told.contains("There is no picture"), "{told}");

        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        maker.give(lost());
        w.until_made();
        let drawn = w.drawn();
        assert!(!drawn.contains(&tr!("PICTURE_NOT_MADE_TITLE", name = "City")));
        assert!(drawn.contains(&tr!("PICTURE_NOT_RECEIVED_TITLE", name = "City")));
    }

    #[test]
    fn a_picture_that_is_nowhere_is_offered_to_save() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        let made = png(64, 48);
        maker.give(Ok(made.clone()));
        w.until_made();
        assert!(w.app.pictures.would_be_lost());
        w.press(tr!("SAVE_PICTURE_AS"));
        assert!(w.app.browser.is_open());
        // Not lost with the dialog.
        w.frames(3);
        assert!(w.app.toasts.is_up(SAVE_PICTURE_TOAST) && w.app.pictures.would_be_lost());
        let path = maker.library.with_extension("png");
        let ctx = w.ctx.clone();
        w.app
            .on_files(&ctx, Purpose::SavePicture, vec![path.clone()], true);
        w.until(|app| !app.pictures.would_be_lost());
        assert_eq!(std::fs::read(&path).unwrap(), made);
        assert!(!w.app.toasts.is_up(SAVE_PICTURE_TOAST) && !w.app.pictures.would_be_lost());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(&maker.library).unwrap();
    }

    #[test]
    fn a_picture_that_couldnt_be_saved_is_offered_again() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        let made = png(64, 48);
        maker.give(Ok(made.clone()));
        w.until_made();
        w.press(tr!("SAVE_PICTURE_AS"));
        // In a folder that is a file.
        let (ctx, path) = (w.ctx.clone(), maker.library.join("city.png"));
        w.app
            .on_files(&ctx, Purpose::SavePicture, vec![path.clone()], true);
        assert!(w.app.pictures.saving.is_some());
        w.until(|app| app.pictures.saving.is_none());
        w.frames(2);
        assert!(!path.exists() && w.app.pictures.would_be_lost());
        assert_eq!(*w.app.pictures.unsaved[0].data, made);
        assert!(w.app.toasts.is_up(SAVE_PICTURE_TOAST));
        std::fs::remove_file(&maker.library).unwrap();
    }

    #[test]
    fn a_picture_is_kept_when_storing_it_panics() {
        let kept = stored(|| panic!("a panic that the test wants"));
        assert!(matches!(kept, Err(AddError::Disk(_))));
    }

    #[test]
    fn a_picture_offered_is_let_go_with_its_toast() {
        let mut w = Window::new(vec![]);
        w.app.pictures.unsaved.push(Unsaved {
            id: 1,
            name: "City".into(),
            data: Arc::new(png(4, 4)),
            why: "No room.".into(),
            offered: false,
        });
        w.frames(3);
        assert!(w.app.pictures.would_be_lost() && w.app.toasts.is_up(SAVE_PICTURE_TOAST));
        w.app.toasts.remove(SAVE_PICTURE_TOAST);
        w.frames(1);
        assert!(!w.app.pictures.would_be_lost());
    }

    #[test]
    fn a_damaged_picture_is_told_and_kept_out() {
        let mut cut = png(64, 48);
        cut.truncate(60);
        for bytes in [b"<html>Sorry</html>".to_vec(), Vec::new(), cut] {
            let (empty, in_library) = (bytes.is_empty(), bytes.starts_with(b"\x89PNG"));
            let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Sorry.")]]);
            let maker = Maker::new(&mut w);
            w.until_card();
            w.generate();
            maker.give(Ok(bytes));
            w.until_done();
            // Its file is said to be there when it is.
            let damaged = if in_library {
                tr!("PICTURE_DAMAGED_IN_LIBRARY")
            } else {
                tr!("ASSISTANT_PICTURE_DAMAGED")
            };
            let (error, told) = w.told();
            assert!(error && told.contains(damaged), "{told}");
            assert!(matches!(&w.last().pictures[0].stage,
                Stage::Failed(Failure::Other(why)) if why == damaged));
            assert!(w.app.doc.layers.is_empty());
            // Paid for all the same, and maybe of a kind that the app can't read.
            assert_eq!(w.app.pictures.would_be_lost(), !(empty || in_library));
        }
    }

    #[test]
    fn a_damaged_picture_isnt_lost_without_a_library() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        let mut cut = png(64, 48);
        cut.truncate(60);
        maker.give(Ok(cut.clone()));
        w.until_made();
        assert!(w.app.toasts.is_up(SAVE_PICTURE_TOAST));
        assert_eq!(*w.app.pictures.unsaved[0].data, cut);
        std::fs::remove_file(&maker.library).unwrap();
    }

    #[test]
    fn why_a_picture_isnt_kept_is_always_said() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        // Read by the app, not taken by the library.
        let mut bmp = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(8, 8)
            .write_to(&mut bmp, image::ImageFormat::Bmp)
            .unwrap();
        maker.give(Ok(bmp.into_inner()));
        w.until_made();
        assert_eq!(w.app.pictures.unsaved[0].why, tr!("PICTURE_KIND_NOT_KEPT"));
    }

    /// Adds a picture to the artwork that is read once let to.
    fn adds_once_let(w: &mut Window) -> Sender<()> {
        let (free, wait) = mpsc::channel();
        let ctx = w.ctx.clone();
        w.app.add_picture_from(&ctx, "City".into(), None, move || {
            wait.recv_timeout(Duration::from_secs(5)).ok();
            Ok(Arc::new(png(64, 48)))
        });
        free
    }

    #[test]
    fn a_picture_is_added_only_to_the_project_it_was_asked_for() {
        let mut w = Window::new(vec![vec![waits()]]);
        let free = adds_once_let(&mut w);
        w.frames(2);
        assert!(w.app.pictures.is_adding() && w.app.doc.layers.is_empty());
        free.send(()).unwrap();
        w.until(|app| !app.pictures.is_adding());
        assert_eq!(w.images().len(), 1);
        w.app.undo();

        let not_added = tr!("PICTURE_NOT_ADDED_TITLE", name = "City");
        let free = adds_once_let(&mut w);
        w.app.leave_now(&w.ctx.clone(), Leave::CloseProject);
        w.app.no_project = false;
        free.send(()).unwrap();
        w.until(|app| !app.pictures.is_adding());
        assert!(w.app.doc.layers.is_empty() && w.drawn().contains(&not_added));

        // The project is the assistant's by then.
        w.app.toasts.remove(PICTURE_TOAST);
        let free = adds_once_let(&mut w);
        w.ask("Something else");
        free.send(()).unwrap();
        w.until(|app| !app.pictures.is_adding());
        assert!(w.app.doc.layers.is_empty() && w.drawn().contains(&not_added));
    }

    #[test]
    fn a_picture_isnt_added_in_the_middle_of_something() {
        let button = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(600.0, 450.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for typing in [true, false] {
            let mut w = Window::new(vec![]);
            let free = adds_once_let(&mut w);
            if typing {
                w.typing = true;
                w.frames(2);
            } else {
                w.input([
                    egui::Event::PointerMoved(egui::pos2(600.0, 450.0)),
                    button(true),
                ]);
            }
            free.send(()).unwrap();
            // Long enough for it to be read.
            for _ in 0..50 {
                w.frames(1);
                std::thread::sleep(Duration::from_millis(4));
            }
            assert!(w.app.pictures.is_adding() && w.app.doc.layers.is_empty());
            if typing {
                w.typing = false;
                w.ctx.memory_mut(|m| m.stop_text_input());
            } else {
                w.input([button(false)]);
            }
            w.until(|app| !app.pictures.is_adding());
            assert_eq!(w.images().len(), 1);
        }
    }

    #[test]
    fn a_picture_that_cant_be_read_isnt_added() {
        let mut w = Window::new(vec![]);
        let ctx = w.ctx.clone();
        type Read = fn() -> Result<Arc<Vec<u8>>, String>;
        let reads: [Read; 3] = [
            || Err("It is gone.".into()),
            || Ok(Arc::new(b"?".to_vec())),
            || panic!("a panic that the test wants"),
        ];
        let said = [
            "It is gone.",
            tr!("ASSISTANT_PICTURE_DAMAGED"),
            tr!("ASSISTANT_PICTURE_DAMAGED"),
        ];
        for (read, why) in reads.into_iter().zip(said) {
            w.app.add_picture_from(&ctx, "City".into(), None, read);
            w.until(|app| !app.pictures.is_adding());
            assert!(w.app.doc.layers.is_empty() && w.drawn().contains(why));
            w.app.toasts.remove(PICTURE_TOAST);
        }
    }

    #[test]
    fn a_picture_added_is_offered_again_once_undone() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        no_room(&mut w, &maker);
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        maker.give(Ok(png(64, 48)));
        w.until_made();
        assert!(w.app.toasts.is_up(SAVE_PICTURE_TOAST) && w.app.pictures.would_be_lost());
        let (ctx, id) = (w.ctx.clone(), w.last().pictures[0].id);
        w.app.add_picture(&ctx, id);
        w.until(|app| !app.doc.layers.is_empty());
        assert!(!is_offered(&mut w));
        w.app.undo();
        assert!(is_offered(&mut w));
        w.asks_to_close();
        assert_eq!(w.app.confirm_leave, Some(Leave::CloseWithoutPicture));
        std::fs::remove_file(&maker.library).unwrap();
    }

    #[test]
    fn the_card_follows_the_bleed() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let _maker = Maker::new(&mut w);
        w.app.templates = template::scan(&crate::template::tests::fixtures_dir());
        w.app.take_template(Some("cosmox - T16".into()));
        w.app.use_template_page();
        w.app.export_settings.bleed_mm = 0.0;
        w.frames(2);
        w.until_card();
        let card = w.app.picture_card().unwrap();
        card.picked = 0;
        let (size, dpi) = (card.place.size, card.offers[0].dpi);
        w.app.export_settings.bleed_mm = 5.0;
        w.frames(1);
        let card = w.app.picture_card().unwrap();
        assert!((card.place.size[0] - size[0] - 10.0).abs() < 0.01);
        assert!(card.offers[0].dpi < dpi);
        // What the user picked stays.
        assert_eq!(card.picked, 0);
    }

    #[test]
    fn without_a_service_the_model_is_told() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("No.")]]);
        let maker = Maker::new(&mut w);
        w.app.picture_settings.choose(None);
        w.request("A picture");
        let (error, told) = w.told();
        assert!(error && told.contains("Preferences"), "{told}");
        assert!(maker.asked.try_recv().is_err());
    }

    #[test]
    fn the_card_follows_the_settings() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.app.picture_settings.choose(None);
        // Not drawn yet: nothing is sent all the same.
        w.generate();
        w.frames(2);
        w.generate();
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
        assert!(!w.app.picture_card().unwrap().can_generate());
        w.app.picture_settings.choose(Some(Service::Google));
        w.frames(1);
        // Another model, another price: shown before it is agreed to.
        let other = Service::Google.models()[1].id;
        w.app.picture_settings.model = other.into();
        w.generate();
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
        w.generate();
        assert_eq!(maker.next().model, other);
        maker.give(Ok(png(64, 48)));
        w.until_done();
    }

    #[test]
    fn an_opaque_background_is_told_or_another_model_used() {
        let [able, unable] = Service::Google.models() else {
            panic!("other models");
        };
        assert!(able.transparent && !unable.transparent);
        for another in [false, true] {
            let step = uses(&[picture(json!([10, 10, 50, 50]), true)]);
            let mut w = Window::new(vec![vec![step, says("Done.")]]);
            let maker = Maker::new(&mut w);
            w.app.picture_settings.model = unable.id.into();
            w.until_card();
            let card = w.app.picture_card().unwrap();
            assert_eq!(card.capable_model().map(|m| m.id), Some(able.id));
            if another {
                card.use_model(able);
                assert!(card.capable_model().is_none());
                w.frames(3);
            }
            w.generate();
            let asked = maker.next();
            assert_eq!(asked.transparent, another);
            assert_eq!(asked.model, if another { able.id } else { unable.id });
            maker.give(Ok(png(64, 48)));
            w.until_done();
            assert_eq!(w.told().1.contains("opaque"), !another);
            // For this picture only.
            assert_eq!(w.app.picture_settings.model, unable.id);
        }
    }

    #[test]
    fn an_unknown_price_says_so() {
        for (area, price) in [
            (
                json!([10, 10, 60, 40]),
                tr!("PICTURE_PRICE", price = "0.04"),
            ),
            (json!([10, 10, 80, 50]), tr!("PICTURE_PRICE_UNKNOWN").into()),
        ] {
            let step = uses(&[picture(area, false)]);
            let mut w = Window::new(vec![vec![step, says("Done.")]]);
            let maker = Maker::new(&mut w);
            w.app.picture_settings.choose(Some(Service::OpenAi));
            w.until_card();
            let drawn = w.drawn();
            assert!(drawn.contains(&price), "{drawn}");
            assert!(
                drawn.contains("1.6 MP") || drawn.contains("1.5 MP"),
                "{drawn}"
            );
            assert!(
                drawn.contains("to OpenAI (gpt-image-2.6-sunburst)"),
                "{drawn}"
            );
            let offer = *w.app.picture_card().unwrap().offer().unwrap();
            w.generate();
            assert_eq!(maker.next().size, offer.size);
            maker.give(Ok(png(64, 48)));
            w.until_done();
            assert_eq!(maker.kept()[0].service, "openai");
        }
    }

    #[test]
    fn openai_bills_the_picture_sent_on_top() {
        // In 3:2, as 1536x1024, or not.
        for (service, size, price) in [
            (
                Service::OpenAi,
                [60, 40],
                Some("about $0.04, plus the picture sent"),
            ),
            (Service::OpenAi, [80, 50], None),
            (Service::Google, [60, 40], Some("about $0.03")),
        ] {
            let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
            let _maker = Maker::new(&mut w);
            w.app.picture_settings.choose(Some(service));
            w.has_photo(7, png(size[0], size[1]));
            w.until_card();
            let drawn = w.drawn();
            let price = price.unwrap_or(tr!("PICTURE_PRICE_UNKNOWN"));
            let ends = |line: &str| line.starts_with("Prints at") && line.ends_with(price);
            assert!(drawn.lines().any(ends), "{drawn}");
        }
    }

    #[test]
    fn the_billed_picture_is_explained_on_the_price() {
        for (service, billed) in [(Service::OpenAi, true), (Service::Google, false)] {
            let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
            let _maker = Maker::new(&mut w);
            w.app.picture_settings.choose(Some(service));
            w.has_photo(7, png(60, 40));
            w.until_card();
            let hint = tr!("PICTURE_SENT_BILLED_HINT", name = service.name());
            assert_eq!(w.hovered("Prints at").contains(&hint), billed);
        }
    }

    #[test]
    fn another_service_is_shown_before_it_is_agreed_to() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.app.picture_settings.choose(Some(Service::OpenAi));
        w.generate();
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
        w.generate();
        let asked = maker.next();
        assert_eq!(asked.service, Service::OpenAi);
        assert_eq!(asked.model, Service::OpenAi.models()[0].id);
        assert!(matches!(asked.size, Size::Pixels(_)), "{:?}", asked.size);
        maker.give(Ok(png(64, 48)));
        w.until_done();
        assert!(maker.asked.try_recv().is_err());
    }

    #[test]
    fn an_empty_prompt_isnt_sent() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.app.picture_card().unwrap().prompt = " \n".into();
        w.generate();
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
    }

    #[test]
    fn closing_waits_for_a_picture_unless_told() {
        let generating = || {
            let step = uses(&[square("#ff0000"), picture(json!("panel"), false)]);
            let mut w = Window::new(vec![vec![step, waits()]]);
            let maker = Maker::new(&mut w);
            w.until_card();
            w.generate();
            (w, maker)
        };
        let (mut w, maker) = generating();
        w.asks_to_close();
        // The project's changes first, then the picture: one question at a time.
        assert_eq!(w.app.confirm_leave, Some(Leave::Close));
        w.press(tr!("CLOSE_WITHOUT_SAVING"));
        assert_eq!(w.app.confirm_leave, Some(Leave::CloseWithoutPicture));
        assert!(!w.app.closing && !w.drawn().contains(tr!("CLOSE_WITHOUT_SAVING")));
        w.app.restarting = true;
        w.press(tr!("WAIT_FOR_PICTURE"));
        assert!(w.app.confirm_leave.is_none() && !w.app.closing && !w.app.restarting);
        assert!(w.app.pictures.is_making());

        w.app.undo();
        w.frames(1);
        assert!(!w.app.dirty);
        w.asks_to_close();
        assert_eq!(w.app.confirm_leave, Some(Leave::CloseWithoutPicture));
        w.press(tr!("QUIT_ANYWAY"));
        assert!(w.app.closing);
        maker.give(Ok(png(64, 48)));

        // It came while the question was up.
        let (mut w, maker) = generating();
        w.app.leave_now(&w.ctx.clone(), Leave::Close);
        w.frames(2);
        assert!(!w.app.closing);
        w.app.stop_assistant();
        maker.give(Ok(png(64, 48)));
        w.until(|app| app.closing);
        assert_eq!(maker.kept().len(), 1);
    }

    #[test]
    fn a_picture_s_report_names_what_made_it() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Done.")]]);
        let maker = Maker::new(&mut w);
        w.until_card();
        w.generate();
        maker.give(Ok(png(64, 48)));
        w.until_done();
        let id = w.last().pictures[0].id;
        let page = w.app.picture_report(id).unwrap();
        let model = Service::Google.models()[0].id;
        assert!(page.contains(&format!("Google%3A%20{model}")), "{page}");
        assert!(!page.contains("city") && !page.contains("City"), "{page}");
        // Not the assistant's, which didn't make it.
        w.app.assistant.settings.provider = Some(Provider::Claude);
        w.app.assistant_settings.provider = Some(Provider::Claude);
        assert_eq!(w.app.picture_report(id).unwrap(), page);
        assert_eq!(ArtworkApp::library_report(&maker.kept()[0]), page);
    }

    #[test]
    fn a_file_s_name_is_one_a_system_takes() {
        assert_eq!(
            file_name("Neon: day/night?", Some("jpg")),
            "Neon- day-night-.jpg"
        );
        assert_eq!(file_name("City", None), "City.png");
        // Windows opens a device for these, whatever their extension.
        for device in ["CON", "nul", "COM1.a"] {
            assert_eq!(file_name(device, None), format!("_{device}.png"));
        }
        assert_eq!(file_name(" City. . ", None), "City.png");
        for empty in ["", " .. "] {
            let untitled = tr!("PICTURE_UNTITLED");
            assert_eq!(file_name(empty, None), format!("{untitled}.png"));
        }
        let long = file_name(&"夜".repeat(200), Some("jpg"));
        assert_eq!(long, format!("{}.jpg", "夜".repeat(65)));
        // No space is left at the end by the cut.
        let long = file_name(&format!("{} {}", "a".repeat(195), "b".repeat(9)), None);
        assert_eq!(long, format!("{}.png", "a".repeat(195)));
    }
}
