//! The Assistant panel: the conversation with the AI assistant, and the box to ask it for a
//! change. It draws what the app keeps of the conversation (see [Entry]) and says what was
//! asked of the app, which runs the requests.
//!
//! What the assistant answers comes from a model, and the names from a document: both are
//! shown as plain text, cut when too long. A conversation can be long too: only the entries
//! in sight are laid out, the others keep the room they took.

mod card;
mod found;

use std::borrow::Cow;
use std::collections::BTreeSet;

use egui::{Align, Frame, Key, Label, Layout, Margin, Rect, ScrollArea, Sense, Ui, vec2};

use crate::app::{Entry, Proposal, Stage};
use crate::assistant::Failure;
use crate::assistant::settings::Reasoning;
use crate::document::Document;
use crate::document::history::History;
use crate::i18n::{grouped, tr, tr_n};
use crate::ui::callout::{Tone, callout, callout_with};
use crate::ui::panels::fold_arrow;
use crate::ui::tokens::{BLOCK_GAP, RADIUS, RADIUS_CALLOUT, TEXT_GAP};

/// Longest message, and longest answer and problem shown, in characters.
const MESSAGE: usize = 10_000;
const ANSWER: usize = 20_000;
const PROBLEM: usize = 600;
/// The most a docked panel's conversation takes of its side's height, then it scrolls.
const DOCKED_HEIGHT: f32 = 320.0;
/// The least height of the conversation in a panel too low for it all: the panel scrolls.
const LEAST_HEIGHT: f32 = 80.0;
/// The most the box takes, then it scrolls: about six lines.
const BOX_HEIGHT: f32 = 100.0;

/// How many frames it takes to be at the end of the conversation: a scroll bar that comes
/// makes it narrower, so longer, on the next one.
const TO_END: u8 = 3;

/// What the panel keeps from one frame to the next.
#[derive(Default)]
pub struct Panel {
    /// What is typed in the box.
    pub draft: String,
    /// The box takes the keyboard, and is brought in sight, when it is next drawn.
    pub focus: bool,
    /// The box, once drawn: what is typed there changes nothing of the project.
    pub box_id: Option<egui::Id>,
    /// The frames left in which the conversation goes to its end (see [TO_END]).
    to_end: u8,
    /// The entries whose changes are listed, by their place in the conversation.
    open: BTreeSet<usize>,
    /// How high each entry was when last drawn.
    heights: Vec<Option<Height>>,
    /// The width they were drawn at.
    width: f32,
    /// The height of what is under the conversation.
    below: f32,
    /// The height the conversation had, and whether the buttons under it were in sight.
    conversation: f32,
    in_sight: bool,
}

/// An entry's height, and what it was drawn with: it is drawn again once that changes.
#[derive(Clone, Copy)]
struct Height {
    of: Shown,
    height: f32,
}

/// What an entry's height depends on, but for the texts that never change.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    afresh: bool,
    answer: usize,
    changes: usize,
    problem: bool,
    undo: bool,
    open: bool,
    last: bool,
    running: bool,
    suggests_new: bool,
    /// The pictures accepted, those that have come or failed, and those in the artwork.
    pictures: [usize; 3],
    /// The images found: what is shown of them.
    found: [usize; 4],
}

/// What the panel shows.
pub struct View<'a> {
    pub entries: &'a [Entry],
    pub running: bool,
    /// What the model asked for is being done; else it is waited for.
    pub changing: bool,
    /// The user is to answer the card of a picture.
    pub awaiting: bool,
    /// A picture is on its way to the artwork.
    pub adding: bool,
    /// The image found that is about to be put in place of another, with where it is shown.
    pub image_awaited: Option<(u64, &'a str)>,
    /// Something can be asked now.
    pub can_ask: bool,
    /// Nothing can until Preferences is closed.
    pub settings_changing: bool,
    /// The project can be changed now.
    pub project_free: bool,
    /// The model goes on refusing.
    pub suggests_new: bool,
    /// The model can't use tools: nothing can be asked of it.
    pub no_tools: bool,
    /// The conversation is close to the longest that the model takes.
    pub nearly_full: bool,
    /// What is sent once something is asked, and to whom; or what is needed first.
    pub sent: Result<String, &'a str>,
    /// The provider's name.
    pub provider: &'a str,
    pub model: &'a str,
    /// The levels of reasoning to choose from, if any, and the one asked for.
    pub levels: &'a [Reasoning],
    pub reasoning: Reasoning,
    /// Used by the conversation.
    pub tokens: u64,
    pub doc: &'a Document,
    pub history: &'a History,
}

/// What was clicked, or asked with the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Send what is in the box.
    Send,
    Stop,
    /// Start a new conversation.
    New,
    Undo,
    /// Select this layer or group.
    Select(u64),
    /// Reason this much from the next request on.
    Reason(Reasoning),
    /// Open the assistant's settings.
    Preferences,
    /// Report something the assistant made to the app's author.
    Report,
    /// Have the picture of the card made, which costs money.
    Generate,
    /// Refuse it.
    CancelPicture,
    /// Add this picture of the conversation to the artwork.
    AddPicture(u64),
    ReportPicture(u64),
    /// Put this image found where the one in use is, or add it.
    UseFound {
        shown: u64,
        at: usize,
    },
    /// Show more of the images found together.
    MoreFound(u64),
    /// Open the page that the image in use comes from.
    OpenPage(u64),
}

impl Panel {
    /// For another conversation: only what is in the box is kept.
    pub fn for_another(self) -> Self {
        Self {
            draft: self.draft,
            focus: self.focus,
            ..Self::default()
        }
    }

    /// Takes the message in the box, and shows the end of the conversation, where it goes.
    pub fn take_message(&mut self) -> String {
        self.show_end();
        std::mem::take(&mut self.draft)
    }

    /// Shows the end of the conversation.
    pub fn show_end(&mut self) {
        self.to_end = TO_END;
    }
}

impl Shown {
    fn new(panel: &Panel, view: &View, i: usize) -> Self {
        let entry = &view.entries[i];
        let last = i + 1 == view.entries.len();
        Self {
            afresh: entry.afresh,
            answer: entry.answer.len(),
            changes: entry.changes.len(),
            problem: entry.problem.is_some(),
            undo: can_undo(view, entry),
            open: panel.open.contains(&i),
            last,
            running: last && view.running,
            suggests_new: last && view.suggests_new,
            pictures: [
                entry.pictures.len(),
                (entry.pictures.iter())
                    .filter(|p| !matches!(p.stage, Stage::Making))
                    .count(),
                entry.pictures.iter().filter(|p| p.is_in(view.doc)).count(),
            ],
            found: found::shape(&entry.found, view.doc),
        }
    }
}

/// The panel's contents, with the `card` that the user is to answer.
pub fn show(
    ui: &mut Ui,
    panel: &mut Panel,
    view: &View,
    card: Option<&mut Proposal>,
) -> Option<Action> {
    let height = ui.available_height();
    // Docked, it has no limit: its side scrolls.
    if !height.is_finite() {
        return contents(ui, panel, view, card, None);
    }
    ScrollArea::vertical()
        .id_salt("assistant")
        .auto_shrink([false, true])
        .show(ui, |ui| contents(ui, panel, view, card, Some(height)))
        .inner
}

/// The conversation, then the box and its buttons, in `height` when there is a limit.
fn contents(
    ui: &mut Ui,
    panel: &mut Panel,
    view: &View,
    card: Option<&mut Proposal>,
    height: Option<f32>,
) -> Option<Action> {
    let mut action = None;
    // Without a provider there is nothing to show above what is needed.
    if !view.entries.is_empty() || view.sent.is_ok() {
        // Whole points, and one less, or rounding could make it all scroll.
        let room = height.map(|h| (h - panel.below - 1.0).floor().max(LEAST_HEIGHT));
        action = conversation(ui, panel, view, card, room);
        ui.add_space(BLOCK_GAP);
    }
    let top = ui.cursor().top();
    let under = ui.scope(|ui| match view.sent {
        // What runs can be stopped, whatever was chosen since.
        Err(needed) if !view.running => {
            panel.focus = false;
            let mut clicked = false;
            callout_with(ui, Tone::Info, needed, |ui| clicked = preferences(ui));
            clicked.then_some(Action::Preferences)
        }
        _ => composer(ui, panel, view),
    });
    // With the gap above it, and egui's own.
    let below = ui.cursor().top() - top + BLOCK_GAP + 2.0 * ui.spacing().item_spacing.y;
    if height.is_some() && (below - panel.below).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    panel.below = below;
    under.inner.or(action)
}

/// What was said, oldest first; before that, how to start and what is sent to whom. At most
/// `room` high, filling it, or docked without one.
fn conversation(
    ui: &mut Ui,
    panel: &mut Panel,
    view: &View,
    mut card: Option<&mut Proposal>,
    room: Option<f32>,
) -> Option<Action> {
    let mut action = None;
    let area = ScrollArea::vertical()
        .id_salt("conversation")
        .max_height(room.unwrap_or(DOCKED_HEIGHT))
        .min_scrolled_height(0.0)
        .auto_shrink([false, room.is_none()])
        // Goes to the end at once. Even an animation of no time ends on the next frame: an
        // answer that came in it made the end move away, and was no longer followed.
        .animated(false)
        // Follows an answer being written, unless it was scrolled up.
        .stick_to_bottom(!view.entries.is_empty());
    let shown = area.show(ui, |ui| {
        if view.entries.is_empty() {
            start(ui, view);
        }
        // From how to start to the first entry.
        if panel.heights.is_empty() && !view.entries.is_empty() {
            panel.to_end = TO_END;
        }
        let width = ui.available_width();
        if panel.width != width {
            panel.width = width;
            panel.heights.clear();
        }
        panel.heights.resize(view.entries.len(), None);
        for i in 0..view.entries.len() {
            if i > 0 {
                ui.add_space(BLOCK_GAP);
            }
            let of = Shown::new(panel, view, i);
            // With the last one, and never skipped: its height depends on what is typed in it.
            let card = card.take_if(|_| i + 1 == view.entries.len());
            if card.is_none()
                && let Some(known) = panel.heights[i].filter(|h| h.of == of)
            {
                let rect = Rect::from_min_size(ui.cursor().min, vec2(width, known.height));
                if !ui.is_rect_visible(rect) {
                    ui.allocate_space(rect.size());
                    continue;
                }
            }
            let drawn = ui.push_id(i, |ui| {
                ui.set_width(width);
                action = entry(ui, panel, view, card, i).or(action);
            });
            let height = drawn.response.rect.height();
            panel.heights[i] = Some(Height { of, height });
        }
        if panel.to_end > 0 && !view.entries.is_empty() {
            panel.to_end -= 1;
            ui.ctx().request_repaint();
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
    });
    let height = shown.inner_rect.height().min(shown.content_size.y);
    // Pushed down by an answer, the buttons under it stay in sight: Stop is one of them.
    let grew = height > panel.conversation;
    panel.conversation = height;
    if grew && panel.in_sight && view.running {
        let below = vec2(1.0, panel.below.max(LEAST_HEIGHT));
        ui.scroll_to_rect(Rect::from_min_size(ui.cursor().min, below), None);
    }
    action
}

/// Before anything is asked: what to ask, and what is sent to whom.
fn start(ui: &mut Ui, view: &View) {
    callout(ui, Tone::Tip, tr!("ASSISTANT_START"));
    if let Ok(sent) = &view.sent {
        ui.add_space(BLOCK_GAP);
        callout(ui, Tone::Info, sent);
    }
}

/// What was asked, and what came of it.
fn entry(
    ui: &mut Ui,
    panel: &mut Panel,
    view: &View,
    card: Option<&mut Proposal>,
    i: usize,
) -> Option<Action> {
    let entry = &view.entries[i];
    let last = i + 1 == view.entries.len();
    let running = last && view.running;
    let mut action = None;
    if entry.afresh {
        callout(ui, Tone::Info, tr!("ASSISTANT_STARTED_AFRESH"));
        ui.add_space(BLOCK_GAP);
    }
    Frame::new()
        .fill(ui.visuals().widgets.inactive.weak_bg_fill)
        .corner_radius(RADIUS_CALLOUT)
        .inner_margin(Margin::same(7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(shortened(&entry.asked, MESSAGE)).wrap());
        });
    let answer = entry.answer.trim_end();
    if !answer.is_empty() {
        ui.add_space(TEXT_GAP);
        ui.add(Label::new(both_ends(answer, ANSWER)).wrap());
    }
    if !entry.changes.is_empty() || can_undo(view, entry) {
        ui.add_space(TEXT_GAP);
        action = changes(ui, panel, view, i);
    }
    let mut making = false;
    for picture in &entry.pictures {
        ui.add_space(TEXT_GAP);
        making |= matches!(picture.stage, Stage::Making);
        action = card::shot(ui, view, picture, last, running).or(action);
    }
    for shown in &entry.found {
        ui.add_space(BLOCK_GAP);
        action = found::images(ui, view, shown).or(action);
    }
    if let Some(card) = card {
        ui.add_space(BLOCK_GAP);
        action = card::proposal(ui, card).or(action);
    } else if running && !making {
        ui.add_space(TEXT_GAP);
        ui.horizontal(|ui| {
            ui.spinner();
            let done = entry.changes.last().filter(|_| view.changing);
            let doing = done.map_or(tr!("ASSISTANT_THINKING"), |(line, _)| line);
            ui.add(Label::new(egui::RichText::new(doing).weak()).truncate());
        });
    }
    if let Some(problem) = &entry.problem {
        ui.add_space(TEXT_GAP);
        action = failed(ui, problem, last).or(action);
    }
    if !running && (!answer.is_empty() || !entry.changes.is_empty()) {
        ui.add_space(TEXT_GAP);
        let report = egui::RichText::new(tr!("REPORT_ASSISTANT_CONTENT")).small();
        let report = ui
            .link(report)
            .on_hover_text(tr!("REPORT_ASSISTANT_CONTENT_HINT"));
        if report.clicked() {
            action = Some(Action::Report);
        }
    }
    if last && view.suggests_new && !view.running {
        ui.add_space(BLOCK_GAP);
        let mut clicked = false;
        callout_with(ui, Tone::Tip, tr!("ASSISTANT_SUGGESTS_NEW"), |ui| {
            clicked = new_button(ui, true);
        });
        if clicked {
            action = Some(Action::New);
        }
    }
    action
}

/// Why a request ended before it was done, with what helps when it is the `last` one.
fn failed(ui: &mut Ui, problem: &Failure, last: bool) -> Option<Action> {
    let text = problem.text();
    let text = shortened(text.trim(), PROBLEM);
    let (tone, helps) = match problem {
        // The user knows.
        Failure::Stopped => {
            ui.weak(text);
            return None;
        }
        Failure::Key | Failure::NoModel | Failure::OldModel => {
            (Tone::Error, Some(Action::Preferences))
        }
        Failure::TooLong => (Tone::Error, Some(Action::New)),
        Failure::Refused | Failure::CutOff | Failure::Rounds | Failure::MaybeBilled(_) => {
            (Tone::Warning, None)
        }
        Failure::Credit
        | Failure::TooMany
        | Failure::TooManyOrNoBilling
        | Failure::Network(_)
        | Failure::LocalNotRunning
        | Failure::Rejected(_)
        | Failure::Other(_) => (Tone::Error, None),
    };
    let Some(helps) = helps.filter(|_| last) else {
        callout(ui, tone, &text);
        return None;
    };
    let mut clicked = false;
    callout_with(ui, tone, &text, |ui| {
        clicked = match helps {
            Action::New => new_button(ui, true),
            _ => preferences(ui),
        };
    });
    clicked.then_some(helps)
}

/// How many changes were made, with Undo while they are the last step, and their list once
/// it is opened.
fn changes(ui: &mut Ui, panel: &mut Panel, view: &View, i: usize) -> Option<Action> {
    let entry = &view.entries[i];
    let mut action = None;
    ui.horizontal(|ui| {
        if !entry.changes.is_empty() {
            let open = panel.open.contains(&i);
            let count = tr_n!("ASSISTANT_CHANGES", entry.changes.len());
            let arrow = fold_arrow(ui, !open).clicked();
            if ui.add(Label::new(count).sense(Sense::click())).clicked() || arrow {
                if open {
                    panel.open.remove(&i);
                } else {
                    panel.open.insert(i);
                }
            }
        }
        if can_undo(view, entry) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let undo = ui.add_enabled(view.project_free, egui::Button::new(tr!("UNDO")));
                if undo.on_hover_text(tr!("UNDO_ASSISTANT_HINT")).clicked() {
                    action = Some(Action::Undo);
                }
            });
        }
    });
    if panel.open.contains(&i) {
        for (line, layer) in &entry.changes {
            // Not one deleted since.
            let layer = layer.filter(|&id| view.doc.node(id).is_some());
            if change(ui, line, layer.is_some(), view.project_free) {
                action = layer.map(Action::Select);
            }
        }
    }
    action
}

/// A line of the changes' list; whether it was clicked, when it has a layer to select. There
/// can be hundreds: only those in sight are laid out.
fn change(ui: &mut Ui, line: &str, has_layer: bool, project_free: bool) -> bool {
    let sense = if has_layer && project_free {
        Sense::click()
    } else {
        Sense::hover()
    };
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (rect, r) = ui.allocate_exact_size(size, sense);
    if !ui.is_rect_visible(rect) {
        return r.clicked();
    }
    let text = rect.with_min_x(rect.left() + ui.spacing().indent);
    let ink = if has_layer {
        ui.style().interact(&r).fg_stroke.color
    } else {
        ui.visuals().weak_text_color()
    };
    if r.hovered() && r.sense.senses_click() {
        let fill = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(rect, RADIUS, fill);
    }
    let galley = egui::WidgetText::from(line).into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        text.width(),
        egui::TextStyle::Body,
    );
    let at = egui::pos2(text.left(), text.center().y - galley.size().y / 2.0);
    let cut = galley.elided;
    ui.painter().galley(at, galley, ink);
    let r = if cut { r.on_hover_text(line) } else { r };
    r.clicked()
}

/// What is to be known before the next message is sent, if anything, and what was clicked in it.
fn notice(ui: &mut Ui, view: &View) -> Option<Option<Action>> {
    // Said with the last entry already.
    let problem = view.entries.last().and_then(|entry| entry.problem.as_ref());
    let suggests_new = view.suggests_new || problem == Some(&Failure::TooLong);
    let mut clicked = false;
    if view.settings_changing {
        callout(ui, Tone::Info, tr!("ASSISTANT_SETTINGS_CHANGING"));
        return Some(None);
    }
    if view.no_tools {
        callout_with(ui, Tone::Warning, tr!("ASSISTANT_WITHOUT_TOOLS"), |ui| {
            clicked = preferences(ui);
        });
        return Some(clicked.then_some(Action::Preferences));
    }
    if view.nearly_full && !suggests_new {
        callout_with(ui, Tone::Tip, tr!("ASSISTANT_NEARLY_FULL"), |ui| {
            clicked = new_button(ui, true);
        });
        return Some(clicked.then_some(Action::New));
    }
    None
}

/// The box to type in, its buttons, how much to reason, then the model and what the conversation used.
fn composer(ui: &mut Ui, panel: &mut Panel, view: &View) -> Option<Action> {
    let mut action = None;
    if !view.running
        && let Some(clicked) = notice(ui, view)
    {
        action = clicked;
        ui.add_space(BLOCK_GAP);
    }
    if view.awaiting {
        ui.label(tr!("ASSISTANT_AWAITS_ANSWER"));
        ui.add_space(TEXT_GAP);
    }
    let typed = ScrollArea::vertical()
        .id_salt("message")
        .max_height(BOX_HEIGHT)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut panel.draft)
                    .id_salt("message")
                    .hint_text(tr!("ASK_ASSISTANT_HINT"))
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .char_limit(MESSAGE)
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        Key::Enter,
                    )),
            )
        })
        .inner;
    panel.box_id = Some(typed.id);
    // While one runs, the next one can be typed, not sent.
    let can_send = view.can_ask && !panel.draft.trim().is_empty();
    if can_send && typed.has_focus() && enter_pressed(ui) {
        action = Some(Action::Send);
    }
    ui.add_space(TEXT_GAP);
    let buttons = ui.horizontal(|ui| {
        if new_button(ui, !view.running && !view.entries.is_empty()) {
            action = Some(Action::New);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if view.running {
                let stop = ui.button(tr!("STOP_ASSISTANT"));
                // Not the second click of a double-click on Send, which was there.
                if stop.clicked() && !stop.double_clicked() {
                    action = Some(Action::Stop);
                }
                stop.on_hover_text(tr!("STOP_ASSISTANT_HINT"));
            } else {
                let send = egui::Button::new(tr!("SEND_TO_ASSISTANT"));
                let send = ui.add_enabled(can_send, send);
                if send.on_hover_text(tr!("SEND_TO_ASSISTANT_HINT")).clicked() {
                    action = Some(Action::Send);
                }
            }
        });
    });
    if view.levels.len() > 1 {
        action = reasoning(ui, view).map(Action::Reason).or(action);
    }
    let mut used = shortened(view.model.trim(), 80);
    if view.tokens > 0 {
        let tokens = tr!("ASSISTANT_TOKENS", n = grouped(view.tokens));
        let dash = if used.is_empty() { "" } else { " - " };
        used = format!("{used}{dash}{tokens}");
    }
    let used = egui::RichText::new(used).small().weak();
    ui.add(Label::new(used).truncate())
        .on_hover_text(view.provider);

    if std::mem::take(&mut panel.focus) {
        typed.request_focus();
        ui.scroll_to_rect(typed.rect.union(ui.min_rect()), None);
        // Asked for from another window.
        if ui.input(|i| i.viewport().focused) == Some(false) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
    let row = buttons.response.rect;
    panel.in_sight = ui.clip_rect().y_range().contains(row.center().y);
    action
}

/// The choice of how much the model reasons; the level picked, if another was.
fn reasoning(ui: &mut Ui, view: &View) -> Option<Reasoning> {
    // What is asked of a model without the level chosen.
    let now = view.reasoning.among(view.levels)?;
    let mut picked = now;
    ui.horizontal(|ui| {
        let label = ui.label(tr!("ASSISTANT_REASONING"));
        let list = egui::ComboBox::from_id_salt("reasoning")
            .width(130.0)
            .selected_text(now.name())
            .show_ui(ui, |ui| {
                for &level in view.levels {
                    ui.selectable_value(&mut picked, level, level.name());
                }
            });
        for part in [label, list.response] {
            part.on_hover_text(tr!("ASSISTANT_REASONING_HINT"));
        }
    });
    (picked != now).then_some(picked)
}

/// Enter was pressed to send: not Shift+Enter, which makes a line, nor the Enter that ends a
/// word being composed (Japanese, Chinese...).
fn enter_pressed(ui: &Ui) -> bool {
    ui.input(|i| {
        let composing = i.events.iter().any(|e| match e {
            // Nothing is being composed, or any more.
            egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => !text.is_empty(),
            egui::Event::Ime(_) => true,
            _ => false,
        });
        let enter = i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                    if !modifiers.shift
            )
        });
        enter && !composing
    })
}

/// The button starting a new conversation; whether it was clicked.
fn new_button(ui: &mut Ui, enabled: bool) -> bool {
    let button = egui::Button::new(tr!("NEW_ASSISTANT_CONVERSATION"));
    ui.add_enabled(enabled, button)
        .on_hover_text(tr!("NEW_ASSISTANT_CONVERSATION_HINT"))
        .clicked()
}

/// The button to the assistant's settings; whether it was clicked.
fn preferences(ui: &mut Ui) -> bool {
    ui.button(tr!("MENU_PREFERENCES")).clicked()
}

/// What the entry's request changed is the last step, which Undo takes back.
fn can_undo(view: &View, entry: &Entry) -> bool {
    !view.running && entry.step.is_some_and(|step| view.history.is_at(step))
}

/// The first `max` characters of `text`, with "..." when some are left out.
fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

/// `text` without its middle, "..." on a line of its own in place of it, when it has more
/// than `max` characters: an answer ends with what was done and what is left.
fn both_ends(text: &str, max: usize) -> Cow<'_, str> {
    // No longer in characters than in bytes.
    if text.len() <= max || text.chars().count() <= max {
        return text.into();
    }
    let half = max / 2;
    let start = text.char_indices().nth(half).map_or(0, |(at, _)| at);
    let end = text
        .char_indices()
        .nth_back(half - 1)
        .map_or(0, |(at, _)| at);
    format!("{}\n...\n{}", &text[..start], &text[end..]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_cut_between_characters() {
        assert_eq!(shortened("été", 3), "été");
        assert_eq!(shortened("étés", 3), "été...");
        assert_eq!(both_ends("étés", 4), "étés");
        assert_eq!(both_ends("été à là", 4), "ét\n...\nlà");
    }

    #[test]
    fn an_entry_out_of_sight_keeps_its_room_until_it_says_more() {
        let doc = Document::default();
        let history = History::new(&doc);
        let mut entries: Vec<Entry> = (0..20)
            .map(|i| Entry {
                asked: format!("Question {i}"),
                ..Entry::default()
            })
            .collect();
        let ctx = egui::Context::default();
        let mut panel = Panel::default();
        let mut height = |entries: &[Entry]| {
            for _ in 0..5 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(310.0, 300.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let view = View {
                        image_awaited: None,
                        entries,
                        running: false,
                        changing: false,
                        awaiting: false,
                        adding: false,
                        can_ask: true,
                        settings_changing: false,
                        project_free: true,
                        suggests_new: false,
                        no_tools: false,
                        nearly_full: false,
                        sent: Ok(String::new()),
                        provider: "",
                        model: "",
                        levels: &[],
                        reasoning: Reasoning::Medium,
                        tokens: 0,
                        doc: &doc,
                        history: &history,
                    };
                    show(ui, &mut panel, &view, None);
                });
                out.textures_delta.clear();
            }
            panel.heights[0].unwrap().height
        };
        let before = height(&entries);
        assert_eq!(height(&entries), before);
        entries[0].afresh = true;
        assert!(height(&entries) > before);
    }
}
