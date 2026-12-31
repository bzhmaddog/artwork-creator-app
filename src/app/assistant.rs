//! Runs what the user asks the assistant. The provider is talked to on a thread; the tools it
//! calls change the document here, on the UI thread, the project locked meanwhile. A request
//! is one step to undo, however it ends, and what comes for one that has ended is ignored.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

#[cfg(test)]
mod eval;
mod find;
mod panel;
mod picture;
mod report;

pub(crate) use find::{ROW as FOUND_ROW, Shown as ShownImages, Thumbnail};
pub(crate) use picture::{Of, Proposal, Shot, Stage};
pub(super) use picture::{Pictures, SAVE_PICTURE_TOAST, file_name};

use super::*;
use crate::assistant::find::{LookAt, Search, SharedFinds};
use crate::assistant::keys::Store;
use crate::assistant::plugins::{Here, Lists, ReadHere};
use crate::assistant::settings::{Provider, Reasoning, Settings};
use crate::assistant::template_shapes::{self, TemplateShape};
use crate::assistant::tools::{self, Ask, Change, Context, Done};
use crate::assistant::{self, Call, CallResult, Chat, Content, End, Failure, Input, Reply};
use crate::assistant::{describe, tools::within_limits};
use crate::document::{background, colors, text_links};
use crate::files::recovery::Autosave;
use crate::ui::assistant::Panel;
use picture::Card;

/// Most rounds of tools for a request.
const ROUNDS: usize = 40;
/// Longest side of a picture for the model, in pixels, and how sharp it is at most.
const PICTURE_PX: f32 = 1568.0;
const PICTURE_DPI: f32 = 300.0;
/// Longest side of the page drawn to take a picture of a part of it, in pixels.
const PAGE_PX: f32 = 4096.0;
/// How long tools run before a frame is drawn, so that Stop can be clicked.
const TOOLS_TIME: Duration = Duration::from_millis(50);
/// Said with the message after a refusal: the model has forgotten what it refused, and what
/// it did for it.
const READ_AGAIN: &str = "(Note from the app: the artwork may have changed since your last \
                          answer. Call get_artwork before anything else.)";

/// Makes the chat with the provider of the settings. Called on the conversation's thread.
type Connect = Arc<dyn Fn(&Settings) -> Result<Box<dyn Chat>, Failure> + Send + Sync>;

/// The conversation with the assistant, and the request running.
pub(super) struct Assistant {
    state: State,
    /// What was asked and what came of it, oldest first.
    pub(super) entries: Vec<Entry>,
    /// The tokens used since the conversation started.
    pub(super) tokens: u64,
    /// What its panel keeps from one frame to the next.
    pub(super) panel: Panel,
    connect: Connect,
    /// What the search for plugins starts from.
    here: ReadHere,
    /// Those the conversation was started with.
    settings: Settings,
    /// How many times the provider's key had changed when it was (see [Store::changes]).
    key_changes: u64,
    /// The conversation's thread, from its first request on.
    conversation: Option<Sender<Round>>,
    /// The results of the calls run, to be sent next: with the user's next message when the
    /// request ended before.
    results: Vec<Answered>,
    /// The images found, which its thread adds to.
    finds: SharedFinds,
    /// One being read for the user, to go where another is.
    using: Option<find::Using>,
    /// How many requests in a row the model refused.
    refusals: usize,
    /// The tokens of the last answer and of all that was sent for it: what the conversation
    /// takes of the model's room.
    last_tokens: u64,
}

enum State {
    Idle,
    Running(Running),
}

/// The document, the selection and the formulas applied, as they were.
type BeforeChange = (Document, Option<u64>, variables::Applied);

/// A request going on.
struct Running {
    /// Ends the wait for the provider.
    stop: Arc<AtomicBool>,
    /// What comes from the provider; none while the tools it called run.
    answer: Option<Receiver<Event>>,
    calls: VecDeque<Call>,
    /// A picture proposed or being made, or an image being read: the calls left wait for it.
    card: Option<Card>,
    /// The sheets of the user's own images asked for.
    sheets: usize,
    /// The rounds of tools so far.
    rounds: usize,
    /// Where the text of the answer being received starts in the entry's.
    text_at: usize,
    /// The history's step when it started.
    before: u64,
    /// How much the model is to reason for it, whatever is chosen meanwhile.
    reasoning: Reasoning,
}

/// What the user asked, and what came of it.
#[derive(Default)]
pub(crate) struct Entry {
    pub(crate) asked: String,
    pub(crate) answer: String,
    /// What was done, in the interface's language, and the layer it was done to.
    pub(crate) changes: Vec<(String, Option<u64>)>,
    /// The pictures that the user accepted.
    pub(crate) pictures: Vec<Shot>,
    /// The images found that were placed or offered.
    pub(crate) found: Vec<ShownImages>,
    /// The history's step it is, if it changed something: while it is still the last, Undo
    /// takes the request back.
    pub(crate) step: Option<u64>,
    /// Why it ended before it was done.
    pub(crate) problem: Option<Failure>,
    /// The model starts afresh with it: it knows nothing of the entries before.
    pub(crate) afresh: bool,
}

/// What is sent to the provider at once.
struct Round {
    results: Vec<Answered>,
    user: Option<String>,
    reasoning: Reasoning,
    stop: Arc<AtomicBool>,
    answer: Sender<Event>,
}

/// What comes from the conversation's thread.
enum Event {
    /// The model starts afresh: it knows nothing of what was said before.
    Afresh,
    /// More of the answer's text.
    Text(String),
    End(Result<Reply, Failure>),
}

/// A call's result, or what is still to be done for it.
struct Answered {
    result: CallResult,
    left: Option<Left>,
}

/// What the conversation's thread does for a call, as it takes time.
enum Left {
    Draw(Box<Picture>),
    /// Search the plugins on offer for this.
    Plugins(String),
    /// Search the computer for images.
    Find(Box<Search>),
    LookAt(LookAt),
}

/// A picture of the page to draw on the conversation's thread.
struct Picture {
    scene: Scene,
    dpi: f32,
    /// The part shown: left, top, width and height in mm, all of it on the page.
    area: [f32; 4],
}

impl Assistant {
    /// None started. Without `keys`, no key is read.
    pub(super) fn new(keys: Option<Arc<Store>>) -> Self {
        let connect: Connect =
            Arc::new(move |settings| assistant::connect(settings, keys.as_deref()));
        Self::with(connect, Arc::new(Here::read))
    }

    fn with(connect: Connect, here: ReadHere) -> Self {
        Self {
            state: State::Idle,
            entries: Vec::new(),
            tokens: 0,
            panel: Panel::default(),
            connect,
            here,
            settings: Settings::default(),
            key_changes: 0,
            conversation: None,
            results: Vec::new(),
            finds: Arc::default(),
            using: None,
            refusals: 0,
            last_tokens: 0,
        }
    }

    /// Whom the conversation is with.
    pub(super) fn provider(&self) -> Option<Provider> {
        self.settings.provider
    }

    /// The model goes on refusing: a new conversation may help.
    pub(super) fn suggests_new(&self) -> bool {
        self.refusals >= 2
    }

    /// Lets the provider's side of the conversation go: the next request starts another.
    fn disconnect(&mut self) {
        self.conversation = None;
        self.results.clear();
    }
}

impl Answered {
    fn new(id: &str, text: Result<String, String>) -> Self {
        let error = text.is_err();
        let text = text.unwrap_or_else(|why| why);
        Self {
            result: CallResult {
                id: id.to_owned(),
                content: vec![Content::Text(text)],
                error,
            },
            left: None,
        }
    }

    /// The result, once what was left is done: in place of its first text only, as a note can
    /// follow. `stop` set ends a wait.
    fn finish(self, here: &ReadHere, lists: &mut Lists, stop: &AtomicBool) -> CallResult {
        let mut result = self.result;
        match self.left {
            Some(Left::Draw(picture)) => match picture.draw() {
                Ok(jpeg) => result.content.push(Content::Jpeg(Arc::new(jpeg))),
                Err(why) => {
                    result.error = true;
                    result.content[0] = Content::Text(why);
                }
            },
            Some(Left::Plugins(search)) => {
                let found = lists.search(&here(), &search, stop);
                result.error = found.is_err();
                result.content[0] = Content::Text(found.unwrap_or_else(|why| why));
            }
            Some(Left::Find(search)) => result.answer(search.run(stop)),
            Some(Left::LookAt(look)) => result.answer(look.run(stop)),
            None => {}
        }
        result
    }
}

impl CallResult {
    /// Puts what a search for images gave in place of its first text.
    fn answer(&mut self, answer: Result<find::Answer, String>) {
        self.error = answer.is_err();
        let (text, sheet) = answer.unwrap_or_else(|why| (why, None));
        self.content[0] = Content::Text(text);
        let sheet = sheet.map(|jpeg| Content::Jpeg(Arc::new(jpeg)));
        self.content.splice(1..1, sheet);
    }
}

impl Picture {
    /// How sharp to draw `size` mm of a page of `page` mm.
    fn dpi(page: P2, size: P2) -> f32 {
        let inches = |size: P2| size[0].max(size[1]) / 25.4;
        (PICTURE_PX / inches(size))
            .min(PAGE_PX / inches(page))
            .min(PICTURE_DPI)
    }

    /// As JPEG.
    fn draw(&self) -> Result<Vec<u8>, String> {
        let page = render::compose(&self.scene, self.dpi, true)?;
        let [x, y, w, h] = (self.area).map(|mm| (mm / 25.4 * self.dpi).round() as u32);
        let (x, y) = (x.min(page.width() - 1), y.min(page.height() - 1));
        let (w, h) = (w.clamp(1, page.width() - x), h.clamp(1, page.height() - y));
        let part = tiny_skia::IntRect::from_xywh(x as i32, y as i32, w, h)
            .and_then(|rect| page.clone_rect(rect));
        let part = part.ok_or_else(|| tr!("CANNOT_ALLOCATE_IMAGE", w = w, h = h))?;
        crate::assistant::picture::jpeg(&part)
    }
}

/// Starts a conversation on a thread of its own, which ends once nothing more can be sent to
/// it. The provider is connected to with the first round, again if that fails or its key is
/// wrong. `forgot`: more was said before, which the model won't know.
fn converse(
    connect: Connect,
    here: ReadHere,
    settings: Settings,
    mut forgot: bool,
    ctx: egui::Context,
) -> Sender<Round> {
    let (rounds, received) = mpsc::channel::<Round>();
    std::thread::spawn(move || {
        let mut chat: Option<Box<dyn Chat>> = None;
        // The results the provider waits for, one for each call of its last answer: also of
        // one that came after its request was stopped, whose calls nobody ran.
        let mut owed: Vec<CallResult> = Vec::new();
        // What the user wrote that the model hasn't received: said with the next message.
        let mut unsent: Option<String> = None;
        // The model has answered in this chat.
        let mut answered = false;
        let mut lists = Lists::default();
        for round in received {
            for given in round.results {
                if let Some(result) = owed.iter_mut().find(|r| r.id == given.result.id) {
                    *result = given.finish(&here, &mut lists, &round.stop);
                }
            }
            unsent = match (unsent, round.user) {
                (Some(before), Some(user)) => Some(format!("{before}\n\n{user}")),
                (before, user) => user.or(before),
            };
            let mut on_text = |text: &str| {
                // Nobody listens to a request that has ended.
                let _ = round.answer.send(Event::Text(text.to_owned()));
                ctx.request_repaint();
            };
            let end = match &mut chat {
                Some(chat) => Ok(chat),
                None => connect(&settings).map(|new| chat.insert(new)),
            }
            .and_then(|chat| {
                if forgot {
                    forgot = round.answer.send(Event::Afresh).is_err();
                }
                let input = Input {
                    results: owed.clone(),
                    user: unsent.clone(),
                    reasoning: round.reasoning,
                };
                chat.send(input, &mut on_text, &round.stop)
            });
            match &end {
                Ok(reply) => {
                    let stopped = |call: &Call| {
                        Answered::new(&call.id, Err(assistant::STOPPED.into())).result
                    };
                    owed = reply.calls.iter().map(stopped).collect();
                    unsent = None;
                    answered = true;
                }
                // It would only get longer.
                Err(Failure::TooLong) => unsent = None,
                // Read again with the next round, for another chat.
                Err(Failure::Key) => {
                    chat = None;
                    owed.clear();
                    forgot |= std::mem::take(&mut answered);
                }
                Err(_) => {}
            }
            let _ = round.answer.send(Event::End(end));
            ctx.request_repaint();
        }
    });
    rounds
}

impl ArtworkApp {
    /// A request to the assistant is going on: the project is its alone.
    pub(super) fn assistant_running(&self) -> bool {
        matches!(self.assistant.state, State::Running(_))
    }

    /// Calls of the assistant's are being run: more changes may follow at once.
    pub(super) fn assistant_calls_waiting(&self) -> bool {
        matches!(&self.assistant.state, State::Running(running) if running.answer.is_none())
    }

    /// The assistant can be asked something: it is set up, and the project is there and free.
    pub(super) fn can_ask(&self) -> bool {
        self.assistant_settings.provider.is_some()
            && !self.assistant_settings.no_tools
            && self.project_free()
            && !self.settings_changing()
    }

    /// The conversation is close to the longest that the model takes, where that is known.
    fn nearly_full(&self) -> bool {
        let used = self.assistant.last_tokens;
        // From 80% of it on.
        let is_near = |room: u64| used > 0 && used.saturating_mul(5) >= room.saturating_mul(4);
        !self.other_settings() && self.assistant_settings.context.is_some_and(is_near)
    }

    /// The conversation can't go on with the settings as they are now.
    fn other_settings(&self) -> bool {
        !self.assistant.entries.is_empty()
            && !(self.assistant.settings).same_chat(&self.assistant_settings)
    }

    /// Preferences is open with settings that will start another conversation if they stay:
    /// nothing is asked until then, from the panel's own window, which it doesn't cover.
    fn settings_changing(&self) -> bool {
        self.preferences.is_some() && self.other_settings()
    }

    /// Its panel can be shown: an artwork is there, and not one behind the templates chosen from
    /// or compared.
    pub(super) fn has_assistant_panel(&self) -> bool {
        self.editing.is_none()
            && !self.on_start_screen()
            && !self.choosing_template()
            && !self.comparing_templates()
    }

    /// Shows its panel when Preferences, now closed, made it one that can be used. Elsewhere
    /// than with an artwork, that waits; so it does for a window opened from Preferences, or
    /// what is typed there would go in the panel's box. Its box takes the keyboard, unless a
    /// field has it by then: the key store can answer late.
    pub(super) fn open_assistant_once_ready(&mut self, ctx: &egui::Context) {
        if let Some(closed) = &mut self.assistant_closed
            && let Some((before, now)) = closed.known()
        {
            self.assistant_closed = None;
            self.assistant_ready = now && (self.assistant_ready || !before);
        }
        let free = self.preferences.is_none() && self.shortcuts_editor.is_none();
        if self.assistant_ready && free && self.has_assistant_panel() {
            self.assistant_ready = false;
            self.panels.reveal(PanelId::Assistant);
            self.assistant.panel.focus |= ctx.memory(|m| m.focused().is_none());
        }
    }

    /// The project can be changed from the assistant's panel, which can be in a window of its
    /// own: the questions asked in the app's don't cover it.
    fn project_free(&self) -> bool {
        self.picture_library.is_none() && self.project_free_behind_library()
    }

    /// [Self::project_free], but for the picture library's window, which covers the artwork as
    /// the template manager does: it closes before it adds a picture.
    pub(super) fn project_free_behind_library(&self) -> bool {
        let asked = self.browser.is_open()
            || self.overwrite.is_some()
            || self.confirm_leave.is_some()
            || self.leave_after_save.is_some()
            || self.closing
            || !self.orphans.is_empty()
            || self.template_dialog.is_some()
            || self.template_manager.is_some()
            || self.pending_import.is_some()
            || self.canvas.link_offer.is_some();
        self.editing.is_none()
            && !self.on_start_screen()
            && !self.app_locked()
            && !self.project_locked()
            && !asked
    }

    /// Asks the assistant for `text`. Nothing happens when it can't be asked now (see
    /// [Self::can_ask]).
    pub(super) fn ask(&mut self, ctx: &egui::Context, text: String) {
        if !self.can_ask() || text.trim().is_empty() {
            return;
        }
        let key_changes = match (&self.assistant_keys, self.assistant_settings.provider) {
            (Some(keys), Some(provider)) => keys.changes(provider.id()),
            _ => 0,
        };
        if !(self.assistant.settings).same_chat(&self.assistant_settings)
            || self.assistant.key_changes != key_changes
        {
            self.new_conversation();
            self.assistant.settings = self.assistant_settings.clone();
            self.assistant.key_changes = key_changes;
        }
        // They act on the project.
        self.export_open = false;
        self.print_open = false;
        // So do a color picker or a formula left open: disabling a panel, in the app's window
        // or its own, doesn't disable its popups.
        egui::Popup::close_all(ctx);
        // What was being edited is a step of its own, even with a field still in hand.
        self.settle(ctx);
        self.history.update(&self.doc, true);
        self.dirty = self.is_modified();
        // None is made while it works.
        self.autosave(|autosave, project| Autosave::copy_now(autosave, ctx, project));

        let mut said = text.clone();
        if self.assistant.refusals > 0 {
            said = format!("{said}\n\n{READ_AGAIN}");
        }
        if let Some(note) = self.note_images_used() {
            said = format!("{said}\n\n{note}");
        }
        self.assistant.entries.push(Entry {
            asked: text,
            ..Entry::default()
        });
        self.assistant.state = State::Running(Running {
            stop: Arc::default(),
            answer: None,
            calls: VecDeque::new(),
            card: None,
            sheets: 0,
            rounds: 0,
            text_at: 0,
            before: self.history.step(),
            reasoning: self.assistant_settings.reasoning,
        });
        self.send_round(ctx, Some(said));
    }

    /// Ends the request going on, if any: what it did stays, as one step.
    pub(super) fn stop_assistant(&mut self) {
        self.end_request(Some(Failure::Stopped));
    }

    /// Forgets the conversation, ending the request going on, but not what is typed in the
    /// panel's box.
    pub(super) fn new_conversation(&mut self) {
        self.stop_assistant();
        let panel = std::mem::take(&mut self.assistant.panel);
        let (connect, here) = (self.assistant.connect.clone(), self.assistant.here.clone());
        self.assistant = Assistant::with(connect, here);
        self.assistant.panel = panel.for_another();
    }

    /// Takes what came from the provider, and runs the tools it called.
    pub(super) fn poll_assistant(&mut self, ctx: &egui::Context) {
        // Nothing more is sent once no provider is chosen.
        if self.assistant_settings.provider.is_none() {
            self.stop_assistant();
        }
        // A search going on stops reading a folder as soon as it is removed.
        self.update_find_settings();
        self.poll_pictures(ctx);
        self.poll_images_found(ctx);
        while let State::Running(running) = &mut self.assistant.state
            && let Some(answer) = &running.answer
        {
            match answer.try_recv() {
                Ok(Event::Text(text)) => {
                    if let Some(entry) = self.assistant.entries.last_mut() {
                        entry.answer.push_str(&text);
                    }
                }
                Ok(Event::Afresh) => {
                    self.assistant.last_tokens = 0;
                    if let Some(entry) = self.assistant.entries.last_mut() {
                        entry.afresh = true;
                    }
                }
                Ok(Event::End(Ok(reply))) => self.answered(reply),
                Ok(Event::End(Err(failure))) => self.end_request(Some(failure)),
                Err(TryRecvError::Empty) => return,
                // The conversation's thread panicked: the next request starts another.
                Err(TryRecvError::Disconnected) => {
                    self.assistant.disconnect();
                    let cut = tr!("ASSISTANT_ANSWER_CUT").to_owned();
                    self.end_request(Some(Failure::Other(cut)));
                }
            }
        }
        // Once others are chosen, the panel says to whom the next request goes before there
        // is one. Not while they are being changed: they can be put back as they were.
        if !self.assistant_running() && self.other_settings() && self.preferences.is_none() {
            self.new_conversation();
        }
        self.run_calls(ctx);
    }

    /// Sends the results of the calls run, and what the user wrote.
    fn send_round(&mut self, ctx: &egui::Context, user: Option<String>) {
        let assistant = &mut self.assistant;
        let (State::Running(running), Some(entry)) =
            (&mut assistant.state, assistant.entries.last_mut())
        else {
            return;
        };
        // What it says next is a paragraph of its own.
        entry.answer.truncate(entry.answer.trim_end().len());
        if !entry.answer.is_empty() {
            entry.answer.push_str("\n\n");
        }
        running.text_at = entry.answer.len();
        let (answer, received) = mpsc::channel();
        running.answer = Some(received);
        let round = Round {
            results: std::mem::take(&mut assistant.results),
            user,
            reasoning: running.reasoning,
            stop: running.stop.clone(),
            answer,
        };
        let conversation = assistant.conversation.get_or_insert_with(|| {
            converse(
                assistant.connect.clone(),
                assistant.here.clone(),
                assistant.settings.clone(),
                // In place of one that is gone.
                assistant.entries.len() > 1,
                ctx.clone(),
            )
        });
        // To a thread that is gone, it is dropped, which `poll_assistant` sees.
        let _ = conversation.send(round);
    }

    /// The provider's answer has come whole.
    fn answered(&mut self, reply: Reply) {
        let assistant = &mut self.assistant;
        let (State::Running(running), Some(entry)) =
            (&mut assistant.state, assistant.entries.last_mut())
        else {
            return;
        };
        running.answer = None;
        assistant.tokens += reply.tokens;
        // A refused answer is taken out of the conversation, with its request.
        if reply.end != End::Refused {
            assistant.last_tokens = reply.tokens;
        }
        entry.answer.truncate(running.text_at);
        entry.answer.push_str(&reply.text);
        match reply.end {
            End::Done => self.end_request(None),
            End::CutOff => self.end_request(Some(Failure::CutOff)),
            End::Refused => self.end_request(Some(Failure::Refused)),
            End::Calls if running.rounds == ROUNDS => {
                let why = format!("Not done: a request takes {ROUNDS} rounds of tools at most");
                let refused = |call: &Call| Answered::new(&call.id, Err(why.clone()));
                assistant.results = reply.calls.iter().map(refused).collect();
                self.end_request(Some(Failure::Rounds));
            }
            End::Calls => {
                running.rounds += 1;
                running.calls = reply.calls.into();
            }
        }
    }

    /// Runs the calls waiting, then sends their results.
    fn run_calls(&mut self, ctx: &egui::Context) {
        let started = Instant::now();
        self.update_picture_card();
        while let State::Running(running) = &mut self.assistant.state
            && running.answer.is_none()
            && running.card.is_none()
        {
            // Nothing changes before the recovery copy is on disk.
            if self.autosave.is_copying() {
                ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
            if started.elapsed() > TOOLS_TIME {
                ctx.request_repaint();
                return;
            }
            if let Some(call) = running.calls.pop_front() {
                let answered = self.run_call(ctx, &call);
                self.assistant.results.extend(answered);
                continue;
            }
            if running.rounds == ROUNDS
                && let Some(last) = self.assistant.results.last_mut()
            {
                let note = "This was the last round of tools for this request. Call no other: \
                            say what is done and what is left.";
                (last.result.content).push(Content::Text(note.into()));
            }
            // For all the round's changes at once.
            self.effect_cache.sync(ctx, &mut self.doc, false);
            self.send_round(ctx, None);
        }
    }

    /// Does what `call` asks, and brings the project up to date with it. None when the user is
    /// asked first, with a card.
    fn run_call(&mut self, ctx: &egui::Context, call: &Call) -> Option<Answered> {
        if call.name == tools::CHECK {
            // What they draw around a layer counts.
            self.effect_cache.sync(ctx, &mut self.doc, false);
        }
        let (elements, shapes) = (self.elements(), self.template_shapes());
        let before = self.before_change();
        let mut cx = Context {
            doc: &mut self.doc,
            selected: &mut self.selected,
            elements: &elements,
            shapes: &shapes,
            fonts: &self.fonts,
        };
        let result = match tools::run(&mut cx, call) {
            Ok(Done::Changed(change)) => self.changed(ctx, before, change),
            Ok(Done::Read(text)) => Ok(text),
            Ok(Done::Look(area)) => {
                return Some(match self.picture(area) {
                    Ok(picture) => {
                        let [x, y, w, h] = picture.area;
                        let shown = format!("From ({x}, {y}) to ({}, {}), in mm", x + w, y + h);
                        Answered {
                            left: Some(Left::Draw(Box::new(picture))),
                            ..Answered::new(&call.id, Ok(shown))
                        }
                    }
                    Err(why) => Answered::new(&call.id, Err(why)),
                });
            }
            Ok(Done::Plugins(search)) => {
                return Some(Answered {
                    left: Some(Left::Plugins(search)),
                    ..Answered::new(&call.id, Ok(String::new()))
                });
            }
            Ok(Done::Picture(ask)) => match self.propose_picture(call, ask) {
                Ok(()) => return None,
                Err(why) => Err(why),
            },
            Ok(Done::Find(ask)) => match self.find_images(ask) {
                Ok(search) => {
                    return Some(Answered {
                        left: Some(Left::Find(Box::new(search))),
                        ..Answered::new(&call.id, Ok(String::new()))
                    });
                }
                Err(why) => Err(why),
            },
            Ok(Done::LookAt(ids)) => match self.look_at_images(&ids) {
                Ok(look) => {
                    return Some(Answered {
                        left: Some(Left::LookAt(look)),
                        ..Answered::new(&call.id, Ok(String::new()))
                    });
                }
                Err(why) => Err(why),
            },
            Ok(Done::Place(place)) => match self.place_image(ctx, call, place) {
                Ok(Some(told)) => Ok(told),
                Ok(None) => return None,
                Err(why) => Err(why),
            },
            Err(why) => Err(why),
        };
        Some(Answered::new(&call.id, result))
    }

    /// The template's shapes on the page, as the model is told of them.
    fn template_shapes(&self) -> Vec<TemplateShape> {
        // As `elements`: the template being edited is the document itself.
        let template = self.template.as_ref().filter(|_| self.editing.is_none());
        let none = Default::default();
        let links = (self.template_entry.as_ref()).map_or(&none, |e| &e.config.bindings);
        template.map_or_else(Vec::new, |t| template_shapes::placed(&self.doc, t, links))
    }

    /// What a change that is refused goes back to.
    fn before_change(&self) -> BeforeChange {
        (self.doc.clone(), self.selected, self.applied.clone())
    }

    /// Brings the project up to date with `change`, and lists it; what to tell the model.
    fn changed(
        &mut self,
        ctx: &egui::Context,
        before: BeforeChange,
        change: Change,
    ) -> Result<String, String> {
        let Change { line, text, layer } = change;
        self.settle_formulas(ctx, &before.0);
        // A formula can make a layer too large.
        if let Err(why) = within_limits(&before.0, &self.doc) {
            (self.doc, self.selected, self.applied) = before;
            self.settle(ctx);
            return Err(why);
        }
        if self.doc.page_mm() != before.0.page_mm() {
            self.canvas.fit_pending = true;
        }
        if let Some(entry) = self.assistant.entries.last_mut() {
            entry.changes.push((line, layer));
        }
        // The layer as the formulas leave it.
        Ok(match (layer, text.rsplit_once('\n')) {
            (Some(id), Some((said, _))) => {
                let layer = describe::node(&self.doc, id, tools::RESULT);
                format!("{said}\n{layer}")
            }
            _ => text,
        })
    }

    /// [Self::settle] after formulas may have changed from those of `before`.
    fn settle_formulas(&mut self, ctx: &egui::Context, before: &Document) {
        // A field given another formula wasn't changed by hand: `apply` would unlink it.
        let doc = &self.doc;
        self.applied.retain(|&(id, field), _| {
            let formula = |doc: &Document| doc.layer(id)?.bindings.get(&field).cloned();
            formula(doc) == formula(before)
        });
        self.settle(ctx);
    }

    /// Brings the project up to date with a change, as a frame does: its links, texts and
    /// shapes. Not its effects, which take longer and only the screen and [tools::CHECK] need:
    /// pictures and exports compute their own.
    fn settle(&mut self, ctx: &egui::Context) {
        self.place_template_points();
        let elements = self.elements();
        let rings = self.background_rings(&elements);
        background::sync(&mut self.doc, rings.as_deref());
        variables::apply(&mut self.doc, &mut self.applied, &[]);
        colors::apply(&mut self.doc);
        text_links::apply(&mut self.doc);
        self.sync_shapes(ctx, false);
    }

    /// A picture of the page, or of the part of `area` that is on it, with the template's
    /// lines.
    fn picture(&self, area: Option<[f32; 4]>) -> Result<Picture, String> {
        if !self.assistant.settings.sees_images {
            return Err("this model isn't shown pictures: use get_artwork".into());
        }
        let page = self.doc.page_mm();
        let [x, y, w, h] = area.unwrap_or([0.0, 0.0, page[0], page[1]]);
        let (left, top) = (x.max(0.0), y.max(0.0));
        let size = [(x + w).min(page[0]) - left, (y + h).min(page[1]) - top];
        if size[0] < 1.0 || size[1] < 1.0 {
            let [w, h] = page;
            return Err(format!("the area is off the page, of {w} x {h} mm"));
        }
        let dpi = Picture::dpi(page, size);
        Ok(Picture {
            scene: self.scene(dpi, [true; template::KINDS]),
            dpi,
            area: [left, top, size[0], size[1]],
        })
    }

    /// Ends the request going on, if any, with what kept it from being done: the project is
    /// free again, what was done being one step.
    fn end_request(&mut self, problem: Option<Failure>) {
        let State::Running(running) = std::mem::replace(&mut self.assistant.state, State::Idle)
        else {
            return;
        };
        running.stop.store(true, Ordering::Relaxed);
        // Those would be made with the next message.
        for waiting in &mut self.assistant.results {
            if matches!(
                waiting.left,
                Some(Left::Plugins(_) | Left::Find(_) | Left::LookAt(_))
            ) {
                *waiting = Answered::new(&waiting.result.id, Err(assistant::STOPPED.into()));
            }
        }
        if problem == Some(Failure::Refused) {
            self.assistant.refusals += 1;
        } else {
            self.assistant.refusals = 0;
        }
        self.history.update(&self.doc, true);
        self.dirty = self.is_modified();
        let step = self.history.step();
        if let Some(entry) = self.assistant.entries.last_mut() {
            entry.answer.truncate(entry.answer.trim_end().len());
            entry.step = (step != running.before).then_some(step);
            entry.problem = problem;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::plugins::testing::{list, plugin, with_repositories};
    use crate::assistant::testing::{Answer, server};
    use crate::document::variables::{Field, Value, Variable};
    use crate::render::effects::repository::serve;
    use serde_json::json;
    use std::sync::Mutex;

    pub(super) type Step = Box<
        dyn FnOnce(&mut dyn FnMut(&str), &AtomicBool) -> Result<Reply, Failure> + Send + 'static,
    >;

    /// A chat that answers as it was told to, and hands over what it was sent.
    struct Script {
        steps: VecDeque<Step>,
        sent: Sender<Input>,
    }

    impl Chat for Script {
        fn send(
            &mut self,
            input: Input,
            on_text: &mut dyn FnMut(&str),
            stop: &AtomicBool,
        ) -> Result<Reply, Failure> {
            let _ = self.sent.send(input);
            let step = self.steps.pop_front().expect("one answer more");
            step(on_text, stop)
        }
    }

    fn reply(text: &str, calls: Vec<Call>, end: End) -> Reply {
        Reply {
            text: text.into(),
            calls,
            end,
            tokens: 10,
        }
    }

    /// Answers with `text`.
    pub(super) fn says(text: &'static str) -> Step {
        ends(text, End::Done)
    }

    pub(super) fn ends(text: &'static str, end: End) -> Step {
        Box::new(move |on_text, _| {
            on_text(text);
            Ok(reply(text, Vec::new(), end))
        })
    }

    pub(super) fn fails(failure: Failure) -> Step {
        Box::new(|_, _| Err(failure))
    }

    fn calls(calls: &[(&str, serde_json::Value)]) -> Vec<Call> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let call = |(name, input): &(&str, serde_json::Value)| Call {
            id: format!("call{}", NEXT.fetch_add(1, Ordering::Relaxed)),
            name: (*name).into(),
            input: Ok(input.clone()),
        };
        calls.iter().map(call).collect()
    }

    /// Calls these tools.
    pub(super) fn uses(tools: &[(&str, serde_json::Value)]) -> Step {
        let calls = calls(tools);
        Box::new(|_, _| Ok(reply("", calls, End::Calls)))
    }

    /// Does `step` once let to, stopped or not.
    pub(super) fn held(step: Step) -> (Sender<()>, Step) {
        let (free, wait) = mpsc::channel::<()>();
        let held: Step = Box::new(move |on_text, stop| {
            let _ = wait.recv();
            step(on_text, stop)
        });
        (free, held)
    }

    fn network() -> Step {
        fails(Failure::Network("no route".into()))
    }

    /// Waits until it is stopped.
    pub(super) fn waits() -> Step {
        Box::new(|_, stop| {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(Failure::Stopped)
        })
    }

    pub(super) fn square(color: &str) -> (&'static str, serde_json::Value) {
        let input = json!({"kind": "rectangle", "x": 100, "y": 100, "width": 60, "height": 60,
            "fill": {"color": color}, "stroke": {"none": true}});
        ("add_shape", input)
    }

    /// The app's whole window, an assistant that answers as told, and a text field in hand
    /// when `typing`, as the chat box is.
    pub(super) struct Window {
        pub(super) app: ArtworkApp,
        pub(super) ctx: egui::Context,
        sent: Receiver<Input>,
        pub(super) typing: bool,
    }

    impl Window {
        /// Each of `conversations` is the answers of one.
        pub(super) fn new(conversations: Vec<Vec<Step>>) -> Self {
            let mut app = ArtworkApp::for_tests();
            app.assistant_settings = Settings {
                provider: Some(Provider::Ollama),
                model: "a-model".into(),
                sees_images: true,
                ..Settings::default()
            };
            let (sending, sent) = mpsc::channel();
            let scripts = conversations.into_iter().map(|steps| Script {
                steps: steps.into(),
                sent: sending.clone(),
            });
            let scripts = Mutex::new(scripts.collect::<VecDeque<Script>>());
            let connect: Connect = Arc::new(move |_| {
                let script = scripts.lock().unwrap().pop_front();
                Ok(Box::new(script.expect("one conversation more")))
            });
            app.assistant = Assistant::with(connect, Arc::new(Here::nothing));
            let mut window = Self {
                app,
                ctx: egui::Context::default(),
                sent,
                typing: false,
            };
            window.frames(2);
            window.app.history.reset(&window.app.doc);
            window.frames(1);
            window
        }

        pub(super) fn draw(app: &mut ArtworkApp, ctx: &egui::Context, typing: bool) {
            if typing {
                egui::Area::new(egui::Id::unique("chat")).show(ctx, |ui| {
                    ui.text_edit_singleline(&mut String::new()).request_focus();
                });
            }
            let mut frame = eframe::Frame::_new_kittest();
            egui::Area::new(egui::Id::unique("window"))
                .fixed_pos(egui::Pos2::ZERO)
                .order(egui::Order::Background)
                .show(ctx, |ui| {
                    ui.set_min_size(egui::vec2(1200.0, 900.0));
                    eframe::App::ui(app, ui, &mut frame);
                });
        }

        pub(super) fn frames(&mut self, n: usize) {
            for _ in 0..n {
                let (app, typing) = (&mut self.app, self.typing);
                testing::frame(&self.ctx, Vec::new(), |ctx| Self::draw(app, ctx, typing));
            }
        }

        /// A frame for each of `events`.
        pub(super) fn input(&mut self, events: impl IntoIterator<Item = egui::Event>) {
            for event in events {
                let app = &mut self.app;
                testing::frame(&self.ctx, vec![event], |ctx| Self::draw(app, ctx, false));
            }
        }

        /// What the user's messages were sent as.
        pub(super) fn said(&self) -> Vec<String> {
            self.sent.try_iter().filter_map(|i| i.user).collect()
        }

        pub(super) fn ask(&mut self, text: &str) {
            let ctx = self.ctx.clone();
            self.app.ask(&ctx, text.into());
            assert!(self.app.assistant_running(), "not asked");
        }

        /// Draws frames until `done`.
        pub(super) fn until(&mut self, done: impl Fn(&ArtworkApp) -> bool) {
            let end = Instant::now() + Duration::from_secs(20);
            while !done(&self.app) {
                assert!(Instant::now() < end, "still waiting");
                self.frames(1);
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// Asks, and waits for the end; a few frames more change nothing.
        pub(super) fn request(&mut self, text: &str) {
            self.ask(text);
            self.until(|app| !app.assistant_running());
            let key = self.app.history.key().to_owned();
            self.frames(3);
            assert_eq!(self.app.history.key(), key);
        }

        pub(super) fn next_sent(&self) -> Input {
            (self.sent.recv_timeout(Duration::from_secs(20))).expect("nothing sent")
        }

        fn layers(&self) -> usize {
            self.app.doc.layers.len()
        }

        pub(super) fn last(&self) -> &Entry {
            self.app.assistant.entries.last().unwrap()
        }

        /// How many steps can be undone.
        fn steps(&mut self) -> usize {
            let mut steps = 0;
            while self.app.history.can_undo() {
                self.app.undo();
                steps += 1;
            }
            steps
        }
    }

    pub(super) fn text_of(result: &CallResult) -> String {
        let texts = result.content.iter().filter_map(|c| match c {
            Content::Text(text) => Some(text.as_str()),
            Content::Jpeg(_) => None,
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_request_is_one_step() {
        let page = json!({"background": {"color": "#102030"}});
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000"), square("#00ff00")]),
            uses(&[("set_page", page)]),
            says("Done."),
        ]]);
        w.request("Two squares");
        assert_eq!((w.layers(), w.app.doc.background), (2, [16, 32, 48]));
        assert_eq!(w.app.assistant.tokens, 30);
        let entry = w.last();
        assert_eq!((&*entry.asked, &*entry.answer), ("Two squares", "Done."));
        assert_eq!(entry.problem, None);
        assert_eq!(entry.step, Some(w.app.history.step()));
        assert_eq!(entry.changes.len(), 3);
        assert!(entry.changes.iter().all(|(line, _)| !line.contains('\n')));
        let ids: Vec<Option<u64>> = w.app.doc.layers.iter().map(|n| Some(n.id())).collect();
        assert_eq!([entry.changes[0].1, entry.changes[1].1], ids[..]);
        // Each round gives the results of the calls before it, in their order.
        assert_eq!(w.next_sent().user.as_deref(), Some("Two squares"));
        let second = w.next_sent();
        assert!(second.user.is_none() && second.results.len() == 2);
        assert!(second.results.iter().all(|r| !r.error));

        w.app.undo();
        assert_eq!((w.layers(), w.app.doc.background), (0, [255; 3]));
        assert!(!w.app.history.can_undo());
    }

    #[test]
    fn requests_stay_apart_with_the_chat_box_in_hand() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            says("One."),
            uses(&[square("#00ff00")]),
            says("Two."),
        ]]);
        w.typing = true;
        w.frames(2);
        assert!(w.ctx.egui_wants_keyboard_input());
        w.app.doc.background = [1, 2, 3];
        w.frames(2);
        assert!(!w.app.history.can_undo(), "still being edited");
        w.request("A square");
        w.request("Another");
        assert_eq!(w.layers(), 2);
        assert_eq!(w.steps(), 3);
    }

    #[test]
    fn a_request_that_changes_nothing_is_no_step() {
        let read = ("get_artwork", json!({}));
        let mut w = Window::new(vec![vec![uses(&[read]), says("It is empty.")]]);
        w.request("What is there?");
        assert!(w.last().step.is_none() && w.last().changes.is_empty());
        assert!(!w.app.history.can_undo() && !w.app.dirty);
    }

    #[test]
    fn nothing_else_changes_meanwhile() {
        let (free, step) = held(says("Done."));
        let mut w = Window::new(vec![vec![step]]);
        let ctx = w.ctx.clone();
        w.app.add_shape(&ctx, ShapeKind::Ellipse);
        w.app.add_shape(&ctx, ShapeKind::Rectangle);
        w.frames(3);
        let first = w.app.doc.layers[0].id();
        let name = w.app.doc.layer(first).unwrap().name.clone();
        let selected = w.app.selected;
        w.ask("Wait");
        w.frames(2);
        let key = w.app.history.key().to_owned();

        for command in [
            Command::Save,
            Command::SaveAs,
            Command::Export,
            Command::Undo,
            Command::NewProject,
            Command::OpenProject,
            Command::CloseProject,
            Command::AddShape,
            Command::Delete,
            Command::NewTemplate,
            Command::EditTemplate,
            Command::Preferences,
        ] {
            w.app.run_command(&ctx, command);
        }
        let dir = std::env::temp_dir().join(format!("assistant-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("dropped.png");
        image::RgbaImage::new(4, 4).save(&file).unwrap();
        w.app
            .add_dropped(&ctx, vec![file, dir.join("template.zip")]);
        std::fs::remove_dir_all(&dir).ok();
        testing::click(&ctx, &name, |ctx| Window::draw(&mut w.app, ctx, false));
        w.frames(2);
        assert_eq!((w.layers(), w.app.selected), (2, selected));
        assert!(!w.app.browser.is_open() && !w.app.export_open && !w.app.no_project);
        assert!(w.app.template_manager.is_none() && w.app.confirm_leave.is_none());
        assert!(w.app.editing.is_none() && w.app.preferences.is_none());
        assert!(w.app.messages.is_empty() && w.app.import_queue.is_empty());
        assert!(!w.app.can_ask() && !w.app.can_start_template_editing());

        let zoom = w.app.canvas.camera.zoom;
        w.app.run_command(&ctx, Command::ZoomIn);
        assert!(w.app.canvas.camera.zoom > zoom);
        let mut enabled = |id| {
            let mut enabled = false;
            // The first is only measured.
            for _ in 0..2 {
                testing::frame(&ctx, Vec::new(), |ctx| {
                    egui::Area::new(egui::Id::unique(("panel", id))).show(ctx, |ui| {
                        crate::ui::panels::Contents::contents(&mut w.app, ui, id);
                        enabled = ui.is_enabled();
                    });
                });
            }
            enabled
        };
        assert!(enabled(PanelId::Assistant) && !enabled(PanelId::Layers));
        w.app.run_command(&ctx, Command::Assistant);
        w.frames(1);
        assert!(w.app.panels.is_open(PanelId::Assistant));

        // Then all is free again.
        free.send(()).unwrap();
        w.until(|app| !app.assistant_running());
        w.frames(1);
        assert_eq!(w.app.history.key(), key);
        assert!(!w.app.project_locked() && !w.app.canvas.view_only);
        testing::click(&ctx, &name, |ctx| Window::draw(&mut w.app, ctx, false));
        assert_eq!(w.app.selected, Some(first));
    }

    #[test]
    fn the_canvas_and_the_keys_do_nothing_meanwhile() {
        let (free, step) = held(says("Done."));
        let mut w = Window::new(vec![vec![step]]);
        let ctx = w.ctx.clone();
        w.app.add_shape(&ctx, ShapeKind::Rectangle);
        w.frames(3);
        let id = w.app.selected.unwrap();
        let center = |w: &Window| w.app.doc.layer(id).unwrap().transform.center;
        let copied = w.app.clipboard.copy(&w.app.doc, Some(id)).unwrap();
        // Where the layer is on the screen, from where the pointer is on the page.
        let near = egui::pos2(600.0, 450.0);
        w.input([egui::Event::PointerMoved(near)]);
        w.frames(1);
        let (at, zoom) = (
            w.app.canvas.cursor_mm.expect("over the canvas"),
            w.app.canvas.camera.zoom,
        );
        let c = center(&w);
        let from = near + egui::vec2(c[0] - at[0], c[1] - at[1]) * zoom;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let drag = |w: &mut Window| {
            let by = |x: f32| from + egui::vec2(x, 0.0);
            let moves = [20.0, 60.0].map(|x| egui::Event::PointerMoved(by(x)));
            w.input([egui::Event::PointerMoved(from), button(from, true)]);
            w.input(moves);
            w.input([button(by(60.0), false)]);
        };
        let nudge = |w: &mut Window| {
            w.input([egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            }]);
        };
        let paste = |w: &mut Window| w.input([egui::Event::Paste(copied.clone())]);

        w.ask("Wait");
        drag(&mut w);
        assert_eq!(center(&w), c, "dragged");
        nudge(&mut w);
        assert_eq!(center(&w), c, "nudged");
        paste(&mut w);
        assert_eq!(w.layers(), 1, "pasted");

        // The same once it is done.
        free.send(()).unwrap();
        w.until(|app| !app.assistant_running());
        w.frames(1);
        drag(&mut w);
        let dragged = center(&w);
        assert!(dragged[0] > c[0], "not dragged");
        nudge(&mut w);
        assert!(center(&w)[1] > dragged[1], "not nudged");
        paste(&mut w);
        assert_eq!(w.layers(), 2, "not pasted");
    }

    /// What the last frame of a panel's own window drew: its texts, and its largest gradient
    /// (a color picker's square).
    #[derive(Default)]
    pub(super) struct Drawn {
        pub(super) texts: Vec<(String, egui::Rect)>,
        square: Option<egui::Rect>,
    }

    /// Gives panels windows of their own; the events of the next frame there, and what it drew.
    pub(super) fn own_windows(ctx: &egui::Context) -> Arc<Mutex<(Vec<egui::Event>, Drawn)>> {
        let shared = Arc::<Mutex<(Vec<egui::Event>, Drawn)>>::default();
        let there = shared.clone();
        ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let id = viewport.ids.this;
            let size = egui::vec2(500.0, 800.0);
            let input = egui::RawInput {
                viewport_id: id,
                viewports: std::iter::once((id, egui::ViewportInfo::default())).collect(),
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: std::mem::take(&mut there.lock().unwrap().0),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
            out.textures_delta.clear();
            let mut drawn = Drawn::default();
            let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inside) => shapes.extend(inside),
                    egui::Shape::Text(t) => {
                        let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                        drawn.texts.push((t.galley.text().to_owned(), rect));
                    }
                    egui::Shape::Rect(r)
                        if r.brush.is_some()
                            && drawn.square.is_none_or(|s| s.area() < r.rect.area()) =>
                    {
                        drawn.square = Some(r.rect);
                    }
                    _ => {}
                }
            }
            there.lock().unwrap().1 = drawn;
        });
        shared
    }

    #[test]
    fn a_picker_open_in_a_panel_s_window_is_closed() {
        let (_free, step) = held(says("Done."));
        let mut w = Window::new(vec![vec![step]]);
        let window = own_windows(&w.ctx);
        w.app
            .panels
            .move_to(PanelId::Page, crate::ui::panels::Target::Window);
        w.frames(3);
        let click = |w: &mut Window, pos| {
            for pressed in [true, false] {
                window.lock().unwrap().0 = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::default(),
                    },
                ];
                w.frames(1);
            }
            w.frames(2);
        };
        let find = |text: &str| {
            let window = window.lock().unwrap();
            let found = window.1.texts.iter().find(|(t, _)| t == text);
            found.map(|(_, rect)| *rect)
        };
        let label = find(tr!("PAGE_BACKGROUND")).expect("the Page panel");
        // The color is somewhere right of its label.
        for step in 1..40 {
            let x = label.right() + step as f32 * 8.0;
            click(&mut w, egui::pos2(x, label.center().y));
            if find(tr!("COLOR_VARIABLES")).is_some() {
                break;
            }
            egui::Popup::close_all(&w.ctx);
            w.frames(1);
        }
        assert!(find(tr!("COLOR_VARIABLES")).is_some(), "no picker");
        let square = window.lock().unwrap().1.square.expect("its square");
        click(&mut w, square.center());
        let picked = w.app.doc.background;
        assert_ne!(picked, [255; 3], "the picker works");

        w.ask("Wait");
        w.frames(1);
        click(&mut w, square.center() + egui::vec2(40.0, 40.0));
        assert_eq!(w.app.doc.background, picked);
        assert!(find(tr!("COLOR_VARIABLES")).is_none());
        // Those opened since, as the Assistant panel's, stay.
        let menu = |ctx: &egui::Context| {
            egui::Area::new(egui::Id::unique("menu")).show(ctx, |ui| {
                let button = ui.button("Menu");
                egui::Popup::menu(&button).show(|ui| ui.label("Entry"));
            });
        };
        let app = &mut w.app;
        let mut draw = |ctx: &egui::Context| {
            Window::draw(app, ctx, false);
            menu(ctx);
        };
        testing::click(&w.ctx, "Menu", &mut draw);
        let texts = testing::settle(&w.ctx, &mut draw);
        assert!(texts.iter().any(|(t, _)| t == "Entry"));
        assert!(w.app.assistant_running());
    }

    #[test]
    fn stop_keeps_what_was_done() {
        // An answer that comes in spite of Stop calls a tool: nobody runs it.
        let late = calls(&[square("#0000ff")]);
        let id = late[0].id.clone();
        let (free, step) = held(Box::new(|_, _| Ok(reply("", late, End::Calls))));
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            step,
            says("I go on."),
        ]]);
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty());
        w.app.stop_assistant();
        assert!(!w.app.assistant_running() && !w.app.project_locked());
        assert_eq!(w.last().problem, Some(Failure::Stopped));
        assert_eq!(w.last().step, Some(w.app.history.step()));
        free.send(()).unwrap();
        w.request("Go on");
        assert_eq!(w.layers(), 1);
        assert_eq!(w.last().answer, "I go on.");
        let _ = (w.next_sent(), w.next_sent());
        let next = w.next_sent();
        assert_eq!(next.user.as_deref(), Some("Go on"));
        let [result] = &next.results[..] else {
            panic!("{:?}", next.results);
        };
        assert_eq!(result.id, id);
        assert!(result.error && text_of(result) == "Stopped by the user");
        assert_eq!(w.steps(), 1);
    }

    #[test]
    fn results_that_were_not_received_are_sent_again() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            waits(),
            network(),
            says("Here."),
        ]]);
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty());
        w.app.stop_assistant();
        w.request("Go on");
        assert_eq!(w.last().problem, Some(Failure::Network("no route".into())));
        w.request("Again");
        let _ = w.next_sent();
        for user in [None, Some("Go on"), Some("Go on\n\nAgain")] {
            let sent = w.next_sent();
            assert_eq!(sent.user.as_deref(), user);
            assert!(sent.results.len() == 1 && !sent.results[0].error);
        }
    }

    #[test]
    fn a_message_that_was_not_received_goes_with_the_next() {
        let mut w = Window::new(vec![vec![
            network(),
            waits(),
            says("Here."),
            network(),
            ends("", End::Refused),
            says("Fine."),
        ]]);
        w.request("One");
        // Stopped before any answer.
        w.ask("Two");
        w.frames(2);
        w.app.stop_assistant();
        w.request("Three");
        assert_eq!(w.said(), ["One", "One\n\nTwo", "One\n\nTwo\n\nThree"]);
        // Received, then: not said again. Nor what was refused.
        w.request("Four");
        w.request("Five");
        w.request("Six");
        let said = w.said();
        assert_eq!(said[..2], ["Four", "Four\n\nFive"]);
        assert!(said[2].starts_with("Six") && !said[2].contains("Five"));
        // The panel shows each as it was asked.
        assert_eq!(w.last().asked, "Six");
    }

    #[test]
    fn a_message_too_long_is_not_said_again() {
        let mut w = Window::new(vec![vec![
            network(),
            fails(Failure::TooLong),
            says("Here."),
        ]]);
        w.request("One");
        w.request("Two");
        assert_eq!(w.last().problem, Some(Failure::TooLong));
        w.request("Three");
        assert_eq!(w.said(), ["One", "One\n\nTwo", "Three"]);
    }

    #[test]
    fn effects_are_drawn_once_a_round() {
        let blur = json!({"id": 1, "effects": [{"id": "builtin.blur"}]});
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty());
        let drawn = |w: &Window| w.app.doc.layer(1).unwrap().fx.is_some();
        // A round of two calls, as after its first.
        let State::Running(running) = &mut w.app.assistant.state else {
            panic!("not running");
        };
        let answer = running.answer.take();
        let ctx = w.ctx.clone();
        let call = &calls(&[("set_effects", blur)])[0];
        assert!(!w.app.run_call(&ctx, call).unwrap().result.error);
        w.app.sync_effects(&ctx);
        assert!(!w.app.doc.layer(1).unwrap().effects.is_empty() && !drawn(&w));
        // A check needs their extent; then a change waits again.
        let check = &calls(&[("check_artwork", json!({}))])[0];
        assert!(!w.app.run_call(&ctx, check).unwrap().result.error);
        assert!(drawn(&w), "checked without its effects");
        w.app.doc.layer_mut(1).unwrap().fx = None;
        w.app.sync_effects(&ctx);
        assert!(!drawn(&w));
        // And once its results are given.
        let State::Running(running) = &mut w.app.assistant.state else {
            panic!("not running");
        };
        running.answer = answer;
        w.frames(1);
        assert!(drawn(&w));
    }

    #[test]
    fn a_stop_between_calls_answers_them_all() {
        let tools = [square("#ff0000"), square("#00ff00")];
        let mut w = Window::new(vec![vec![uses(&tools), says("Fine.")]]);
        w.ask("Squares");
        let State::Running(running) = &w.app.assistant.state else {
            panic!("not running");
        };
        let received = running.answer.as_ref().unwrap();
        let Ok(Event::End(Ok(reply))) = received.recv_timeout(Duration::from_secs(20)) else {
            panic!("no answer");
        };
        w.app.answered(reply);
        // Only the first has run.
        let State::Running(running) = &mut w.app.assistant.state else {
            panic!("not running");
        };
        let call = running.calls.pop_front().unwrap();
        let answered = w.app.run_call(&w.ctx.clone(), &call).unwrap();
        w.app.assistant.results.push(answered);
        w.app.stop_assistant();
        assert_eq!(w.layers(), 1);
        w.request("Go on");
        let _ = w.next_sent();
        let results = w.next_sent().results;
        assert_eq!(results.len(), 2);
        assert!(!results[0].error);
        assert!(results[1].error && text_of(&results[1]) == "Stopped by the user");
    }

    #[test]
    fn a_search_that_was_stopped_is_not_made_with_the_next_message() {
        let search = ("search_plugins", json!({}));
        let mut w = Window::new(vec![vec![
            uses(&[search, square("#ff0000")]),
            says("Fine."),
        ]]);
        let searched = Arc::new(AtomicBool::new(false));
        let seen = searched.clone();
        w.app.assistant.here = Arc::new(move || {
            seen.store(true, Ordering::Relaxed);
            Here::nothing()
        });
        w.ask("Make it glow");
        let State::Running(running) = &w.app.assistant.state else {
            panic!("not running");
        };
        let received = running.answer.as_ref().unwrap();
        let Ok(Event::End(Ok(reply))) = received.recv_timeout(Duration::from_secs(20)) else {
            panic!("no answer");
        };
        w.app.answered(reply);
        // The search waits for the other call when the user stops.
        let State::Running(running) = &mut w.app.assistant.state else {
            panic!("not running");
        };
        let call = running.calls.pop_front().unwrap();
        let answered = w.app.run_call(&w.ctx.clone(), &call).unwrap();
        w.app.assistant.results.push(answered);
        w.app.stop_assistant();
        w.request("Go on");
        let _ = w.next_sent();
        let results = w.next_sent().results;
        assert_eq!(results.len(), 2);
        for result in &results {
            assert!(result.error && text_of(result) == assistant::STOPPED);
        }
        assert!(!searched.load(Ordering::Relaxed), "searched all the same");
    }

    #[test]
    fn forty_rounds_then_it_stops() {
        let read = || uses(&[("get_artwork", json!({}))]);
        let mut steps: Vec<Step> = vec![uses(&[square("#ff0000")])];
        steps.extend((0..40).map(|_| read()));
        steps.push(says("Better."));
        let mut w = Window::new(vec![steps]);
        w.request("Go on and on");
        assert_eq!(w.last().problem, Some(Failure::Rounds));
        assert!(w.last().step.is_some() && w.layers() == 1);
        let sent: Vec<Input> = w.sent.try_iter().collect();
        assert_eq!(sent.len(), 41);
        let told = |input: &Input| text_of(&input.results[0]).contains("last round of tools");
        assert!(told(&sent[40]) && !told(&sent[39]));
        w.request("Finish");
        let next = w.next_sent();
        assert!(next.results.len() == 1 && text_of(&next.results[0]).contains("40 rounds"));
        assert_eq!(w.last().problem, None);
    }

    #[test]
    fn what_is_left_to_do_keeps_the_note_of_the_last_round() {
        let read = || uses(&[("get_artwork", json!({}))]);
        let mut steps: Vec<Step> = (0..39).map(|_| read()).collect();
        steps.push(uses(&[("search_plugins", json!({}))]));
        steps.push(says("There is none."));
        let mut w = Window::new(vec![steps]);
        w.request("Make it glow");
        assert_eq!(w.last().answer, "There is none.");
        let sent: Vec<Input> = w.sent.try_iter().collect();
        let result = &sent[40].results[0];
        let text = text_of(result);
        assert!(result.error && text.starts_with("the user has no plugin repository"));
        assert!(text.contains("last round of tools"), "{text}");

        // A picture that can't be drawn: one without a pixel.
        let mut picture = w.app.picture(None).unwrap();
        picture.dpi = 0.0;
        let mut look = Answered {
            left: Some(Left::Draw(Box::new(picture))),
            ..Answered::new("look", Ok("From here to there".into()))
        };
        look.result.content.push(Content::Text("The note".into()));
        let here = w.app.assistant.here.clone();
        let result = look.finish(&here, &mut Lists::default(), &AtomicBool::new(false));
        let text = text_of(&result);
        assert!(result.error && text.ends_with("\nThe note"), "{text}");
        assert!(!text.contains("From here"));
    }

    #[test]
    fn a_failure_keeps_the_changes_made() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            fails(Failure::TooMany),
        ]]);
        w.request("A square");
        assert_eq!(w.last().problem, Some(Failure::TooMany));
        assert_eq!((w.layers(), w.steps()), (1, 1));
        assert!(w.app.can_ask());
    }

    #[test]
    fn a_thread_that_dies_leaves_no_lock() {
        let mut w = Window::new(vec![
            vec![Box::new(|_, _| panic!("scripted"))],
            vec![says("Back.")],
        ]);
        w.request("Hello");
        assert!(matches!(w.last().problem, Some(Failure::Other(_))));
        assert!(!w.last().afresh);
        w.request("Hello?");
        assert_eq!(w.last().answer, "Back.");
        assert!(w.last().afresh);
    }

    #[test]
    fn where_the_model_starts_afresh_is_known() {
        let mut w = Window::new(vec![
            vec![says("One."), fails(Failure::Key)],
            vec![says("Three."), says("Four.")],
        ]);
        for text in ["1", "2", "3", "4"] {
            w.request(text);
        }
        let afresh = |e: &Entry| e.afresh;
        let entries = &w.app.assistant.entries;
        assert_eq!(
            entries.iter().map(afresh).collect::<Vec<_>>(),
            [false, false, true, false]
        );
        // The message the wrong key kept from it is not lost.
        assert_eq!(w.said(), ["1", "2", "2\n\n3", "4"]);
    }

    #[test]
    fn a_late_answer_is_dropped() {
        let late = || held(uses(&[square("#ff0000")]));
        let ((stopped, first), (forgotten, second)) = (late(), late());
        let mut w = Window::new(vec![vec![first, second], vec![says("New.")]]);
        w.ask("A square");
        w.app.stop_assistant();
        stopped.send(()).unwrap();
        w.frames(5);
        w.ask("A square");
        // Both have reached the model: the next conversation, on another thread, could be first.
        let _ = (w.next_sent(), w.next_sent());
        w.app.new_conversation();
        assert!(w.app.assistant.entries.is_empty() && w.app.assistant.tokens == 0);
        forgotten.send(()).unwrap();
        w.frames(5);
        w.request("Hello");
        assert_eq!((w.layers(), w.app.assistant.entries.len()), (0, 1));
        assert!(!w.app.history.can_undo());
        assert!(w.next_sent().results.is_empty());
    }

    #[test]
    fn a_recovery_copy_comes_first() {
        let root = std::env::temp_dir().join(format!("assistant-copy-{}", std::process::id()));
        for minutes in [2, 0] {
            std::fs::remove_dir_all(&root).ok();
            let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), says("Done.")]]);
            w.app.autosave = Autosave::new(Some(root.clone()), minutes);
            w.app.doc.background = [1, 2, 3];
            let free = (minutes > 0).then(|| w.app.autosave.hold_copies());
            w.ask("A square");
            let copies = || -> Vec<PathBuf> {
                std::fs::read_dir(&root)
                    .map(|dirs| dirs.flatten().map(|d| d.path()).collect())
                    .unwrap_or_default()
            };
            if let Some(free) = free {
                // The call has come, and waits.
                w.until(
                    |app| matches!(&app.assistant.state, State::Running(r) if !r.calls.is_empty()),
                );
                w.frames(10);
                assert_eq!(w.layers(), 0);
                assert!(!copies()[0].join("project.artwork").exists());
                free.send(()).unwrap();
            }
            w.until(|app| !app.doc.layers.is_empty());
            let copies = copies();
            if minutes == 0 {
                assert!(copies.is_empty());
                continue;
            }
            let copy = project::load(&copies[0].join("project.artwork")).unwrap();
            assert_eq!(copy.doc.background, [1, 2, 3]);
            assert!(copy.doc.layers.is_empty());
            w.app.autosave.end();
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn closing_stops_it_then_asks() {
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty());
        let mut input = egui::RawInput::default();
        let root = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        root.events.push(egui::ViewportEvent::Close);
        let app = &mut w.app;
        let mut out = w.ctx.run_ui(input, |ui| app.guard_close(ui.ctx()));
        out.textures_delta.clear();
        assert!(!w.app.assistant_running() && w.layers() == 1);
        assert_eq!(w.app.confirm_leave, Some(Leave::Close));
        assert!(!w.app.closing);
    }

    #[test]
    fn another_project_or_model_starts_a_new_conversation() {
        let mut w = Window::new(vec![
            vec![says("One.")],
            vec![says("Two.")],
            vec![says("Three.")],
        ]);
        w.request("Hello");
        w.app.assistant_settings.model = "another".into();
        w.request("Hello");
        assert_eq!(w.app.assistant.entries.len(), 1);
        assert_eq!(w.last().answer, "Two.");
        w.app.leave_now(&w.ctx.clone(), Leave::CloseProject);
        assert!(w.app.assistant.entries.is_empty() && !w.app.can_ask());
        w.app.no_project = false;
        w.request("Hello");
        assert_eq!(w.last().answer, "Three.");
    }

    #[test]
    fn a_changed_key_starts_a_new_conversation() {
        let name = format!("assistant-changed-key-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        let keys = Arc::new(Store::file(path.clone()));
        let mut w = Window::new(vec![vec![says("One."), says("Two.")], vec![says("Three.")]]);
        w.app.assistant_keys = Some(keys.clone());
        w.request("Hello");
        // Another provider's.
        keys.set(Provider::Claude.id(), "sk-1").unwrap();
        w.request("Hello");
        assert_eq!(w.app.assistant.entries.len(), 2);
        keys.set(Provider::Ollama.id(), "sk-2").unwrap();
        w.request("Hello");
        assert_eq!(w.app.assistant.entries.len(), 1);
        assert_eq!(w.last().answer, "Three.");
        std::fs::remove_file(&path).ok();
        std::fs::remove_file(path.with_extension("lock")).ok();
    }

    #[test]
    fn a_look_shows_the_change_just_made() {
        let part = json!({"area": [90, 90, 20, 10]});
        let off = json!({"area": [5000, 0, 20, 10]});
        let mut w = Window::new(vec![vec![
            uses(&[
                square("#ff0000"),
                ("look", json!({})),
                ("look", part),
                ("look", off),
            ]),
            says("Red."),
        ]]);
        w.request("A red square");
        let _ = w.next_sent();
        let results = w.next_sent().results;
        let picture = |result: &CallResult| {
            let jpeg = result.content.iter().find_map(|c| match c {
                Content::Jpeg(jpeg) => Some(jpeg.clone()),
                Content::Text(_) => None,
            });
            image::load_from_memory(&jpeg.unwrap()).unwrap().to_rgb8()
        };
        let page = picture(&results[1]);
        let [pw, ph] = w.app.doc.page_mm();
        assert_eq!(page.width().max(page.height()), 1568);
        let at = |x: f32, y: f32| {
            let x = (x / pw * page.width() as f32) as u32;
            let y = (y / ph * page.height() as f32) as u32;
            page.get_pixel(x, y).0
        };
        // JPEG gives colors back to within a hair.
        let is_red = |[r, g, b]: [u8; 3]| r > 250 && g < 5 && b < 5;
        assert!(is_red(at(100.0, 100.0)));
        assert_eq!(at(10.0, 10.0), [255; 3]);
        // 20 x 10 mm at 300 DPI, all of it in the square.
        let part = picture(&results[2]);
        assert_eq!(part.dimensions(), (236, 118));
        assert!(part.pixels().all(|p| is_red(p.0)));
        assert!(results[3].error, "{:?}", results[3]);
    }

    #[test]
    fn plugins_are_searched_while_the_app_goes_on() {
        let json = list(
            "Some plugins",
            &[plugin("neon", "Neon", "Glows", &["Glow"])],
        );
        let url = serve(vec![("plugins.json", json)]) + "plugins.json";
        let search = || uses(&[("search_plugins", json!({"search": "glow"}))]);
        let mut w = Window::new(vec![
            vec![search(), says("Neon does it.")],
            vec![search(), says("Neon again.")],
        ]);
        // Held where the search starts: were it on this thread, no frame would be drawn.
        let (free, wait) = mpsc::channel::<()>();
        let (started, starts) = mpsc::channel::<std::thread::ThreadId>();
        let held = Mutex::new((wait, started));
        w.app.assistant.here = Arc::new(move || {
            let (wait, started) = &*held.lock().unwrap();
            let _ = started.send(std::thread::current().id());
            let freed = wait.recv_timeout(Duration::from_secs(20));
            freed.expect("still held");
            with_repositories(&[&url])
        });
        w.ask("Make it glow");
        w.until(|app| matches!(&app.assistant.state, State::Running(r) if r.rounds == 1 && r.answer.is_some()));
        let thread = starts.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_ne!(thread, std::thread::current().id());
        w.frames(5);
        assert!(w.app.assistant_running());
        free.send(()).unwrap();
        w.until(|app| !app.assistant_running());
        let _ = w.next_sent();
        let result = w.next_sent().results.remove(0);
        assert!(
            !result.error && text_of(&result).contains("Neon"),
            "{result:?}"
        );
        // As the other tools that read: nothing in the list of changes, and no step.
        assert!(w.last().changes.is_empty() && w.last().step.is_none());
        assert_eq!(w.last().answer, "Neon does it.");

        // The next conversation can search too.
        w.app.new_conversation();
        free.send(()).unwrap();
        w.request("Make it glow");
        let _ = w.next_sent();
        assert!(!w.next_sent().results[0].error);
    }

    #[test]
    fn stop_ends_a_search_whose_server_hangs() {
        let (address, asked) = server(vec![Answer::silent()]);
        let mut w = Window::new(vec![vec![
            uses(&[("search_plugins", json!({}))]),
            waits(),
            says("Here I am."),
        ]]);
        let url = format!("{address}/hangs-in-the-app.json");
        w.app.assistant.here = Arc::new(move || with_repositories(&[&url]));
        w.ask("Make it glow");
        let end = Instant::now() + Duration::from_secs(20);
        while asked.try_recv().is_err() {
            assert!(Instant::now() < end, "the list isn't asked for");
            w.frames(1);
            std::thread::sleep(Duration::from_millis(1));
        }
        w.app.stop_assistant();
        assert!(!w.app.assistant_running() && !w.app.project_locked());
        // The next request doesn't wait for that server, which never answers: a list has 30 s,
        // more than `request` waits.
        w.request("Never mind");
        assert_eq!(w.last().answer, "Here I am.");
        let sent: Vec<Input> = w.sent.try_iter().collect();
        let result = &sent.last().unwrap().results[0];
        assert!(result.error && text_of(result) == assistant::STOPPED);
    }

    #[test]
    fn a_picture_has_the_template_s_lines() {
        let mut app = ArtworkApp::for_tests();
        app.templates = template::scan(&crate::template::tests::fixtures_dir());
        app.take_template(Some("cosmox - T16".into()));
        app.use_template_page();
        app.assistant.settings.sees_images = true;
        let jpeg = app.picture(None).unwrap().draw().unwrap();
        let picture = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert!(picture.pixels().any(|p| p.0 != [255; 3]));
        app.assistant.settings.sees_images = false;
        assert!(app.picture(None).is_err());
    }

    #[test]
    fn a_picture_is_never_too_large() {
        for page in [[20.0, 20.0], [297.0, 210.0], [1500.0, 1500.0]] {
            let dpi = Picture::dpi(page, page);
            assert!(dpi <= PICTURE_DPI);
            assert!(render::pixel_size(page, dpi).iter().all(|&px| px <= 1568));
            let dpi = Picture::dpi(page, [5.0, 5.0]);
            assert!(render::pixel_size(page, dpi).iter().all(|&px| px <= 4096));
        }
    }

    #[test]
    fn a_formula_is_followed_before_the_next_call_and_kept_in_its_limits() {
        let set = |value: f64| ("set_variable", json!({"name": "side", "value": value}));
        let mut w = Window::new(vec![vec![
            uses(&[
                set(30.0),
                ("get_layer", json!({"id": 1})),
                set(6000.0),
                ("get_layer", json!({"id": 1})),
            ]),
            says("Done."),
        ]]);
        let mut layer = shape::new_layer(1, ShapeKind::Rectangle, [100.0, 100.0]);
        layer.bindings.insert(Field::Width, "side".into());
        w.app.doc.layers.push(Node::Layer(Box::new(layer)));
        w.app.doc.next_id = 2;
        w.app.doc.variables.push(Variable {
            name: "side".into(),
            value: Value::Length(20.0),
            formula: None,
        });
        w.frames(2);
        w.request("Wider");
        let _ = w.next_sent();
        let results = w.next_sent().results;
        let width = |result: &CallResult| {
            let layer: serde_json::Value = serde_json::from_str(&text_of(result)).unwrap();
            layer["width"].as_f64().unwrap()
        };
        assert!((width(&results[1]) - 30.0).abs() < 0.1);
        assert!(results[2].error, "{:?}", results[2]);
        assert!((width(&results[3]) - 30.0).abs() < 0.1);
        assert_eq!(w.app.doc.variables[0].value, Value::Length(30.0));
        assert_eq!(w.last().changes.len(), 1);
    }

    #[test]
    fn after_a_refusal_the_model_is_told_to_read_the_artwork() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            ends("", End::Refused),
            ends("", End::Refused),
            says("Fine."),
            says("Yes."),
        ]]);
        w.request("Something");
        assert_eq!(w.last().problem, Some(Failure::Refused));
        assert_eq!((w.layers(), w.app.assistant.suggests_new()), (1, false));
        w.request("Again");
        assert!(w.app.assistant.suggests_new());
        w.request("Something else");
        assert!(!w.app.assistant.suggests_new());
        w.request("Thanks");
        let said: Vec<String> = w.sent.try_iter().filter_map(|input| input.user).collect();
        assert_eq!((&*said[0], &*said[3]), ("Something", "Thanks"));
        // Nothing of the artwork's own: its texts are no words of the user.
        assert_eq!(said[1], format!("Again\n\n{READ_AGAIN}"));
        assert_eq!(said[2], format!("Something else\n\n{READ_AGAIN}"));
        assert_eq!(w.last().asked, "Thanks");
        assert_eq!(w.app.assistant.entries[1].asked, "Again");
    }

    #[test]
    fn refusals_in_a_row_are_counted_by_request() {
        let read = || uses(&[("get_artwork", json!({}))]);
        let mut w = Window::new(vec![vec![
            read(),
            ends("", End::Refused),
            read(),
            ends("", End::Refused),
            read(),
            says("Fine."),
        ]]);
        w.request("One");
        assert!(!w.app.assistant.suggests_new());
        w.request("Two");
        assert!(w.app.assistant.suggests_new());
        w.request("Three");
        assert!(!w.app.assistant.suggests_new());
    }

    #[test]
    fn a_wrong_key_is_read_again() {
        let mut w = Window::new(vec![vec![fails(Failure::Key)], vec![says("Hello.")]]);
        w.request("Hello");
        assert_eq!(w.last().problem, Some(Failure::Key));
        w.request("Hello");
        assert_eq!(w.last().answer, "Hello.");
    }

    #[test]
    fn nothing_is_asked_before_it_is_set_up_nor_in_the_template_editor() {
        let mut w = Window::new(Vec::new());
        let ctx = w.ctx.clone();
        let settings = std::mem::take(&mut w.app.assistant_settings);
        w.app.ask(&ctx, "Hello".into());
        w.app.assistant_settings = settings;
        assert!(w.app.can_ask());
        w.app.ask(&ctx, "  \n".into());
        w.app.confirm_leave = Some(Leave::Close);
        w.app.ask(&ctx, "Hello".into());
        w.app.confirm_leave = None;
        w.app
            .start_template_editing(None, None, None, Document::default());
        w.app.ask(&ctx, "Hello".into());
        assert!(!w.app.assistant_running() && w.app.assistant.entries.is_empty());
        assert!(w.app.hidden_panels().contains(&PanelId::Assistant));
    }

    #[test]
    fn the_shortcut_shows_the_panel() {
        let mut w = Window::new(Vec::new());
        w.frames(1);
        assert!(!w.app.panels.is_open(PanelId::Assistant));
        let key = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                shift: true,
                ctrl: true,
                command: true,
                ..Default::default()
            },
        };
        let app = &mut w.app;
        testing::frame(&w.ctx, vec![key], |ctx| Window::draw(app, ctx, false));
        assert!(w.app.panels.is_open(PanelId::Assistant));
    }
}
