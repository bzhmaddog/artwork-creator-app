//! The Assistant tab of Preferences: the provider, its address or key and the model, what is
//! sent to it, and Test. The keys are read and written on a thread of their own, as the
//! system's store may wait for the user, and what was typed for one isn't kept.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use super::{CHOICE_WIDTH, choice, grid};
use crate::app::danger_button;
use crate::assistant::keys::{Place, Store, Stored};
use crate::assistant::probe::{self, CONTEXT_NEEDED, Tested};
use crate::assistant::settings::{
    Provider, Settings, check_address, is_local_address, normalize_address,
};
use crate::assistant::{self, Failure, KeyUse, ListedModel, key_use};
use crate::i18n::tr;
use crate::ui::callout::{self, Status, Tone, callout, callout_with};
use crate::ui::suggest::suggest_field;
use crate::ui::tokens::BLOCK_GAP;

/// What the tab shows beside the settings, and what goes on for it. Dropped with the window:
/// a test then stops, but a key being saved still is.
pub(in crate::app) struct Setup {
    keys: Option<Arc<Store>>,
    key_work: Option<KeyWork>,
    /// The provider `key` is about.
    key_of: Option<Provider>,
    /// What is known of that provider's key, if it has one, or what went wrong; None until
    /// known.
    key: Option<Found>,
    /// The key being typed.
    typed: String,
    /// The provider's models, once read.
    models: Option<Result<Vec<ListedModel>, Failure>>,
    listing: Option<Job<Result<Vec<ListedModel>, Failure>>>,
    /// The list of models was open in the last frame.
    list_open: bool,
    /// What the test of these settings gave.
    tested: Option<Tested>,
    testing: Option<Job<Tested>>,
    /// A test is to start once the key typed is saved.
    test_waits: bool,
    /// The provider whose key was just removed: the app ends what still uses it.
    removed: Option<Provider>,
    /// The settings changed since the window was opened, with what was known of their models:
    /// it still is once they are put back.
    known: Vec<Settings>,
    /// The settings when the window was opened.
    opened: Settings,
    /// Whether their provider had its key then, or may have (see [may_be_set]), once known: it
    /// is read before it can be changed.
    had_key: Option<bool>,
}

/// Whether the assistant could be used when Preferences was opened and whether it can now that
/// it is closed. Known only once its key is read or saved, which may wait for the user.
pub(in crate::app) struct Closed {
    before: Option<bool>,
    now: Option<bool>,
    /// The provider it had before.
    opened: Option<Provider>,
    work: Option<KeyWork>,
}

type Found = Result<Option<Stored>, String>;

/// Something done on a thread. Dropped, it is told to stop and its result is ignored.
struct Job<T> {
    result: Receiver<T>,
    stop: Arc<AtomicBool>,
}

/// The thread that reads and changes the keys, one after the other. It ends with this, once
/// all that was asked is done.
struct KeyWork {
    asked: Sender<(usize, Provider, KeyChange)>,
    done: Receiver<(usize, Provider, Found)>,
    /// The number of the last thing asked: what the earlier ones gave no longer matters.
    last: usize,
}

enum KeyChange {
    /// None: only what is known of the key.
    Find,
    /// The key and what it is for.
    Set(String, KeyUse),
    Remove,
}

impl<T: Send + 'static> Job<T> {
    fn start(ctx: &egui::Context, work: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> Self {
        let (sender, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, ctx) = (stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(work(&stopped));
            ctx.request_repaint();
        });
        Self { result, stop }
    }

    /// What it gave, once it has ended; `or` if it ended with nothing.
    fn ended(&self, or: impl FnOnce() -> T) -> Option<T> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(or()),
        }
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl KeyWork {
    fn start(ctx: &egui::Context, keys: Option<Arc<Store>>) -> Self {
        let (asked, received) = mpsc::channel::<(usize, Provider, KeyChange)>();
        let (sender, done) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (number, provider, change) in received {
                let found = change.make(provider, keys.as_deref());
                let _ = sender.send((number, provider, found));
                ctx.request_repaint();
            }
        });
        Self {
            asked,
            done,
            last: 0,
        }
    }
}

impl Closed {
    /// Whether it could be used before, then whether it can now, once both are known.
    pub(in crate::app) fn known(&mut self) -> Option<(bool, bool)> {
        while let Some(work) = &self.work
            && (self.before.is_none() || self.now.is_none())
        {
            match work.done.try_recv() {
                Ok((number, provider, found)) => {
                    if self.opened == Some(provider) {
                        self.before.get_or_insert(may_be_set(&found));
                    }
                    if number == work.last {
                        self.now.get_or_insert(is_set(&found));
                    }
                }
                Err(TryRecvError::Empty) => return None,
                // The thread panicked.
                Err(TryRecvError::Disconnected) => self.work = None,
            }
        }
        // What can't be known opens nothing.
        Some((self.before.unwrap_or(true), self.now.unwrap_or(false)))
    }

    /// Counts from when Preferences was opened before, if what it changed then isn't known yet.
    pub(in crate::app) fn since(mut self, earlier: Option<Closed>) -> Self {
        if earlier.is_some_and(|earlier| earlier.before == Some(false)) {
            self.before = Some(false);
        }
        self
    }
}

/// The key can be used.
fn is_set(found: &Found) -> bool {
    matches!(found, Ok(Some(_)))
}

/// There is a key, or there may be one that couldn't be read.
fn may_be_set(found: &Found) -> bool {
    !matches!(found, Ok(None))
}

impl KeyChange {
    /// Makes the change; what is then known of the key.
    fn make(self, provider: Provider, keys: Option<&Store>) -> Found {
        let id = provider.id();
        match (self, keys) {
            (KeyChange::Find, Some(keys)) => keys.stored(id),
            // It is kept nowhere else.
            (KeyChange::Set(key, of), keys) => save_key(id, &key, of, keys)
                .map_err(|why| tr!("ASSISTANT_KEY_NOT_SAVED", why = why)),
            (KeyChange::Remove, Some(keys)) => keys.remove(id).map(|()| None),
            (_, None) => Ok(None),
        }
    }
}

fn save_key(id: &str, key: &str, of: KeyUse, keys: Option<&Store>) -> Found {
    let keys = keys.ok_or_else(|| tr!("ASSISTANT_KEY_NO_FOLDER").to_owned())?;
    let (place, server) = match of {
        KeyUse::Server(server) => (keys.set_for(id, &server, key)?, Some(server)),
        KeyUse::Provider => (keys.set(id, key)?, None),
        // The field takes none then.
        KeyUse::None => return keys.stored(id),
    };
    Ok(place.map(|place| Stored { place, server }))
}

impl Setup {
    /// `opened` are the settings as they are now.
    pub(in crate::app) fn new(keys: Option<Arc<Store>>, opened: Settings) -> Self {
        Self {
            keys,
            key_work: None,
            key_of: None,
            key: None,
            typed: String::new(),
            models: None,
            listing: None,
            list_open: false,
            tested: None,
            testing: None,
            test_waits: false,
            removed: None,
            known: Vec::new(),
            opened,
            had_key: None,
        }
    }

    /// The window is closed, with these settings. None when nothing of them can have changed:
    /// the tab wasn't shown.
    pub(super) fn close(self, settings: &Settings) -> Option<Closed> {
        let usable = |settings: &Settings, has_key: Option<bool>| match settings.provider {
            Some(provider) if settings.is_complete() => {
                (!provider.needs_key()).then_some(true).or(has_key)
            }
            _ => Some(false),
        };
        let has_key = (self.key_of == settings.provider)
            .then(|| self.key.as_ref().map(is_set))
            .flatten();
        let closed = Closed {
            before: usable(&self.opened, self.had_key),
            now: usable(settings, has_key),
            opened: self.opened.provider,
            work: self.key_work,
        };
        let known = closed.before.is_some() && closed.now.is_some();
        (known || closed.work.is_some()).then_some(closed)
    }

    /// Takes the results that have come. `settings` are those that the test was made with:
    /// a change of them ends it.
    pub(super) fn update(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        if let Some(work) = &self.key_work {
            loop {
                match work.done.try_recv() {
                    Ok((number, provider, found)) => {
                        if self.opened.provider == Some(provider) {
                            self.had_key.get_or_insert(may_be_set(&found));
                        }
                        if number == work.last {
                            self.key = Some(found);
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    // The thread panicked: the next change starts another.
                    Err(TryRecvError::Disconnected) => {
                        let unreadable = tr!("ASSISTANT_KEY_STORE_UNREADABLE");
                        self.key = Some(Err(unreadable.to_owned()));
                        self.key_work = None;
                        break;
                    }
                }
            }
        }
        if self.test_waits
            && let Some(key) = &self.key
        {
            self.test_waits = false;
            if key.is_ok() {
                self.start_test(ctx, settings);
            }
        }
        let cut = || Failure::Other(tr!("ASSISTANT_ANSWER_CUT").to_owned());
        if let Some(models) = self.listing.as_ref().and_then(|j| j.ended(|| Err(cut()))) {
            self.models = Some(models);
            self.listing = None;
        }
        let ended = |job: &Job<Tested>| job.ended(|| Tested::failed(cut()));
        if let Some(tested) = self.testing.as_ref().and_then(ended) {
            if tested.connected.is_ok() {
                settings.sees_images = tested.images;
                settings.images_tested = true;
                settings.no_tools = !tested.tools;
                settings.context = tested.context;
                // Test could read the key after all.
                if let (Some(Err(_)), Some(provider)) = (&self.key, self.key_of) {
                    self.change_key(ctx, provider, KeyChange::Find);
                }
            }
            self.tested = Some(tested);
            self.testing = None;
        }
        // The list may say it of a model chosen without a test.
        if let Some(Ok(models)) = &self.models {
            let name = match settings.provider {
                Some(Provider::Claude) => settings.claude_model(),
                _ => settings.model.trim(),
            };
            let listed = models.iter().find(|model| model.name == name);
            if let Some(context) = listed.and_then(|model| model.context) {
                settings.context = Some(context);
            }
        }
    }

    /// The provider whose key was removed since this was last called.
    pub(super) fn take_removed(&mut self) -> Option<Provider> {
        self.removed.take()
    }

    /// Ends the test, if one is going on, and forgets what the last one gave.
    fn forget_test(&mut self) {
        self.testing = None;
        self.test_waits = false;
        self.tested = None;
    }

    fn forget_models(&mut self) {
        self.models = None;
        self.listing = None;
    }

    fn change_key(&mut self, ctx: &egui::Context, provider: Provider, change: KeyChange) {
        let keys = &self.keys;
        let work = self
            .key_work
            .get_or_insert_with(|| KeyWork::start(ctx, keys.clone()));
        work.last += 1;
        // To a thread that is gone, it is dropped, which `update` sees.
        let _ = work.asked.send((work.last, provider, change));
        self.key_of = Some(provider);
        self.key = None;
    }

    /// Saves the key typed, which is kept nowhere else, for `provider` at this address.
    fn save_typed(&mut self, ctx: &egui::Context, provider: Provider, address: &str) {
        let typed = std::mem::take(&mut self.typed);
        forget_typed(ctx);
        self.forget_test();
        self.forget_models();
        let of = key_use(provider, address);
        self.change_key(ctx, provider, KeyChange::Set(typed, of));
    }

    fn start_test(&mut self, ctx: &egui::Context, settings: &Settings) {
        self.tested = None;
        let (settings, keys) = (settings.clone(), self.keys.clone());
        self.testing = Some(Job::start(ctx, move |stop| {
            match assistant::read_key(&settings, keys.as_deref()) {
                Ok(key) => probe::test(&settings, key, stop),
                Err(failure) => Tested::failed(failure),
            }
        }));
    }

    fn read_models(&mut self, ctx: &egui::Context, settings: &Settings) {
        self.models = None;
        let (settings, keys) = (settings.clone(), self.keys.clone());
        self.listing = Some(Job::start(ctx, move |stop| {
            probe::models(&settings, keys.as_deref(), stop)
        }));
    }

    /// The models to choose from, or what to say in place of them.
    fn listed(&self) -> Result<Vec<String>, String> {
        match &self.models {
            None => Err(tr!("ASSISTANT_READING_MODELS").to_owned()),
            Some(Ok(models)) if models.is_empty() => Err(tr!("ASSISTANT_NO_MODELS").to_owned()),
            Some(Ok(models)) => Ok(names(models)),
            Some(Err(failure)) => Err(failure.text()),
        }
    }
}

fn names(models: &[ListedModel]) -> Vec<String> {
    models.iter().map(|model| model.name.clone()).collect()
}

fn key_field() -> egui::Id {
    egui::Id::unique("assistant-key")
}

/// Takes the key typed out of what egui remembers of its field, to undo.
pub(super) fn forget_typed(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(key_field()));
}

/// The tab. `panel` is what the button to the assistant's panel tells of it, where there is one:
/// not in the template editor. Whether that button was clicked.
pub(super) fn show(
    ui: &mut egui::Ui,
    setup: &mut Setup,
    settings: &mut Settings,
    panel: Option<&str>,
) -> bool {
    let before = settings.clone();
    grid(ui).show(ui, |ui| {
        ui.label(tr!("PREFERENCES_ASSISTANT_PROVIDER"));
        let all: Vec<Option<Provider>> = std::iter::once(None)
            .chain(Provider::ALL.map(Some))
            .collect();
        let name = |p: Option<Provider>| p.map_or(tr!("ASSISTANT_NO_PROVIDER"), Provider::name);
        let mut chosen = settings.provider;
        if choice(ui, "assistant", &mut chosen, &all, name, |_| None) {
            settings.choose(chosen);
            provider_changed(ui.ctx(), setup);
        }
        ui.end_row();
        let Some(provider) = settings.provider else {
            return;
        };
        if !provider.needs_key() {
            address_row(ui, provider, &mut settings.address);
        }
        if provider.takes_key() {
            // Nor does a key typed for one server go to another.
            let is_for = |settings: &Settings| key_use(provider, &settings.address);
            if before.provider == Some(provider) && is_for(&before) != is_for(settings) {
                setup.typed.clear();
                forget_typed(ui.ctx());
            }
            key_row(ui, setup, provider, &settings.address);
        }
        model_row(ui, setup, provider, settings);
    });
    let same_address = settings.address == before.address;
    if !same_address {
        setup.forget_models();
    }
    // What a model can do isn't known of another. Another provider comes with what is known of
    // its own.
    if before.provider == settings.provider && !before.same_model(settings) {
        setup.known.retain(|known| !known.same_model(&before));
        let known = setup.known.iter().find(|known| known.same_model(settings));
        let known = known.cloned().unwrap_or_default();
        *settings = std::mem::take(settings).with_known(known);
        if before.sees_images || before.images_tested || before.context.is_some() {
            setup.known.push(before);
        }
        setup.forget_test();
    }
    ui.add_space(BLOCK_GAP);
    let Some(provider) = settings.provider else {
        callout(ui, Tone::Info, tr!("ASSISTANT_INTRO"));
        return false;
    };
    if let Some(sent) = what_is_sent(provider, settings) {
        callout(ui, Tone::Info, &sent);
        ui.add_space(BLOCK_GAP);
    }
    test_rows(ui, setup, provider, settings);
    let works = (setup.tested.as_ref()).is_some_and(|t| t.connected.is_ok() && t.tools);
    let Some(tip) = panel.filter(|_| works) else {
        return false;
    };
    ui.add_space(BLOCK_GAP);
    let open = ui.button(tr!("OPEN_ASSISTANT")).on_hover_text(tip);
    open.clicked()
}

/// Another provider was chosen: nothing typed for the one before goes to it, nor does its test
/// count.
fn provider_changed(ctx: &egui::Context, setup: &mut Setup) {
    setup.typed.clear();
    forget_typed(ctx);
    setup.forget_models();
    setup.forget_test();
}

fn address_row(ui: &mut egui::Ui, provider: Provider, address: &mut String) {
    ui.label(tr!("PREFERENCES_ASSISTANT_ADDRESS"));
    let problem = check_address(assistant::address(provider, address)).err();
    callout::field_error(ui, problem.map(|p| p.text()), |ui| {
        ui.add(
            egui::TextEdit::singleline(address)
                .hint_text(provider.address())
                .desired_width(CHOICE_WIDTH),
        )
    });
    ui.end_row();
}

/// The field taking a key, which never shows the one saved, and what is known of that one.
fn key_row(ui: &mut egui::Ui, setup: &mut Setup, provider: Provider, address: &str) {
    if setup.key_of != Some(provider) {
        setup.change_key(ui.ctx(), provider, KeyChange::Find);
    }
    ui.label(tr!("PREFERENCES_ASSISTANT_KEY"));
    let known = setup.key.is_some();
    let of = key_use(provider, address);
    // The server that the key saved is for, when it isn't this one.
    let elsewhere = match (&setup.key, &of) {
        (Some(Ok(Some(_))), KeyUse::Provider) => None,
        (Some(Ok(Some(Stored { server, .. }))), of) => match (server, of) {
            (Some(server), KeyUse::Server(this)) if server == this => None,
            (server, _) => Some(server.clone().unwrap_or_else(|| "?".into())),
        },
        _ => None,
    };
    let ready = known && of != KeyUse::None;
    ui.horizontal(|ui| {
        let hint = match &setup.key {
            Some(Ok(Some(_))) if elsewhere.is_none() => tr!("ASSISTANT_KEY_REPLACE_HINT"),
            _ if provider.needs_key() => tr!("ASSISTANT_KEY_HINT"),
            _ => tr!("ASSISTANT_KEY_OPTIONAL_HINT"),
        };
        let field = egui::TextEdit::singleline(&mut setup.typed)
            .id(key_field())
            .password(true)
            .hint_text(hint)
            .desired_width(CHOICE_WIDTH);
        let field = ui.add_enabled(ready, field);
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let typed = !setup.typed.trim().is_empty();
        let save = ui.add_enabled(ready && typed, egui::Button::new(tr!("SAVE")));
        if save.clicked() || (enter && typed) {
            setup.save_typed(ui.ctx(), provider, address);
        }
        if !known {
            ui.spinner();
        } else if !matches!(setup.key, Some(Ok(None)))
            && ui.add(danger_button(tr!("REMOVE_ASSISTANT_KEY"))).clicked()
        {
            setup.forget_test();
            setup.forget_models();
            setup.change_key(ui.ctx(), provider, KeyChange::Remove);
            setup.removed = Some(provider);
        }
    });
    ui.end_row();
    let Some(Ok(Some(_)) | Err(_)) = &setup.key else {
        return;
    };
    ui.label("");
    match (&setup.key, elsewhere) {
        (Some(Err(why)), _) => callout(ui, Tone::Error, why),
        (_, Some(server)) => {
            let text = tr!("ASSISTANT_KEY_ELSEWHERE", address = server);
            callout(ui, Tone::Info, &text)
        }
        (Some(Ok(Some(stored))), _) if stored.place == Place::File => {
            callout(ui, Tone::Info, tr!("ASSISTANT_KEY_IN_FILE"))
        }
        _ => ui.weak(tr!("ASSISTANT_KEY_IN_STORE")),
    };
    ui.end_row();
}

fn model_row(ui: &mut egui::Ui, setup: &mut Setup, provider: Provider, settings: &mut Settings) {
    ui.label(tr!("PREFERENCES_ASSISTANT_MODEL"));
    let open = Cell::new(false);
    let known = |_: &str| match &setup.models {
        Some(Ok(models)) => names(models),
        _ => Vec::new(),
    };
    let list = || {
        open.set(true);
        setup.listed()
    };
    let hint = tr!("ASSISTANT_MODEL_HINT");
    let model = &mut settings.model;
    suggest_field(
        ui,
        "assistant-model",
        model,
        hint,
        CHOICE_WIDTH,
        known,
        list,
    );
    let opens = open.get() && !setup.list_open;
    setup.list_open = open.get();
    // Opened again, a list that couldn't be read is asked for again.
    if opens && setup.listing.is_none() && !matches!(setup.models, Some(Ok(_))) {
        setup.read_models(ui.ctx(), settings);
    }
    ui.end_row();
    let model = settings.model.trim();
    if !model.is_empty() {
        ui.label("");
        ui.weak(if probe::is_recommended(provider, model) {
            tr!("ASSISTANT_MODEL_RECOMMENDED")
        } else {
            tr!("ASSISTANT_MODEL_UNTESTED")
        });
        ui.end_row();
    }
}

/// What is sent once something is asked, and to whom; None while the address isn't one.
pub(in crate::app) fn what_is_sent(provider: Provider, settings: &Settings) -> Option<String> {
    let address = assistant::address(provider, &settings.address);
    let name = match provider {
        Provider::Claude => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::Gemini => "Google",
        Provider::Mistral => "Mistral AI",
        Provider::OpenRouter => "OpenRouter",
        Provider::Ollama | Provider::LmStudio | Provider::Other => {
            check_address(address).ok()?;
            normalize_address(address)
        }
    };
    let mut text = if settings.sees_images {
        tr!("ASSISTANT_SENT_WITH_PICTURES_TO", name = name)
    } else {
        tr!("ASSISTANT_SENT_TO", name = name)
    };
    let more = match provider {
        Provider::Claude => tr!("ASSISTANT_SENT_CLAUDE"),
        Provider::OpenRouter => tr!("ASSISTANT_SENT_OPENROUTER"),
        _ if is_local_address(address) => tr!("ASSISTANT_SENT_LOCALLY"),
        _ => return Some(text),
    };
    text.push(' ');
    text.push_str(more);
    Some(text)
}

/// Test, and what it gave.
fn test_rows(ui: &mut egui::Ui, setup: &mut Setup, provider: Provider, settings: &Settings) {
    if setup.testing.is_some() || setup.test_waits {
        let mut stop = false;
        callout_with(ui, Tone::Info, tr!("ASSISTANT_TESTING"), |ui| {
            stop = ui.button(tr!("STOP_ASSISTANT_TEST")).clicked();
            ui.spinner();
        });
        if stop {
            setup.forget_test();
        }
        return;
    }
    let address = assistant::address(provider, &settings.address);
    let ready = !settings.model.trim().is_empty() && check_address(address).is_ok();
    let mut hint = tr!("ASSISTANT_TEST_HINT").to_owned();
    if !is_local_address(address) {
        hint.push(' ');
        hint.push_str(tr!("ASSISTANT_TEST_COST"));
    }
    callout_with(ui, Tone::Info, &hint, |ui| {
        let button = egui::Button::new(tr!("TEST_ASSISTANT"));
        if ui.add_enabled(ready, button).clicked() {
            if provider.takes_key() && !setup.typed.trim().is_empty() {
                setup.save_typed(ui.ctx(), provider, &settings.address);
                setup.test_waits = true;
            } else {
                setup.start_test(ui.ctx(), settings);
            }
        }
    });
    let Some(tested) = &setup.tested else {
        return;
    };
    ui.add_space(BLOCK_GAP);
    if let Err(failure) = &tested.connected {
        result_row(ui, Status::Failed, &failure.text());
        return;
    }
    result_row(ui, Status::Passed, tr!("ASSISTANT_CONNECTED"));
    if tested.tools {
        result_row(ui, Status::Passed, tr!("ASSISTANT_USES_TOOLS"));
        if tested.images {
            result_row(ui, Status::Passed, tr!("ASSISTANT_SEES_IMAGES"));
        } else {
            result_row(ui, Status::Warning, tr!("ASSISTANT_NO_IMAGES"));
        }
    } else {
        result_row(ui, Status::Failed, tr!("ASSISTANT_NO_TOOLS"));
    }
    if provider == Provider::Ollama
        && let Some(warning) = context_warning(tested.context, settings.model.trim())
    {
        ui.add_space(BLOCK_GAP);
        callout(ui, Tone::Warning, &warning);
    }
}

fn result_row(ui: &mut egui::Ui, status: Status, text: &str) {
    ui.horizontal(|ui| {
        callout::status_icon(ui, status);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// What to say when Ollama gives `model` too little room, or doesn't say how much. A size
/// set in the model itself goes before Ollama's own setting.
fn context_warning(context: Option<u64>, model: &str) -> Option<String> {
    match context {
        Some(n) if n >= CONTEXT_NEEDED => None,
        Some(n) => {
            let command = "/set parameter num_ctx 32768";
            Some(tr!(
                "ASSISTANT_CONTEXT_SHORT",
                n = n,
                model = model,
                command = command
            ))
        }
        None => Some(tr!("ASSISTANT_CONTEXT_UNKNOWN").to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Tab;
    use super::super::tests::{Values, found};
    use super::*;
    use crate::app::ArtworkApp;
    use crate::app::testing::{click, escape, frame, settle};
    use crate::assistant::claude;
    use crate::assistant::testing::{Answer, answers, calls, send, server};
    use crate::i18n;
    use crate::template::dwg;
    use serde_json::json;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    const SECRET: &str = "sk-secret";

    /// Preferences on their Assistant tab, the keys in a file of the test's.
    struct Window {
        app: ArtworkApp,
        ctx: egui::Context,
        dir: PathBuf,
        _settings: std::sync::MutexGuard<'static, ()>,
    }

    impl Window {
        fn new(name: &str, provider: Option<Provider>) -> Self {
            i18n::set(i18n::Language::English);
            let settings = (dwg::SETTINGS_LOCK.lock()).unwrap_or_else(|e| e.into_inner());
            let dir = format!("artwork-prefs-assistant-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(dir);
            std::fs::remove_dir_all(&dir).ok();
            let mut app = ArtworkApp::for_tests();
            app.assistant_keys = Some(Arc::new(Store::file(dir.join("keys.json"))));
            app.assistant_settings = Settings {
                provider,
                model: "a-model".into(),
                ..Settings::default()
            };
            app.open_preferences();
            app.preferences.as_mut().unwrap().tab = Tab::Assistant;
            Self {
                app,
                ctx: egui::Context::default(),
                dir,
                _settings: settings,
            }
        }

        fn setup(&mut self) -> &mut Setup {
            &mut self.app.preferences.as_mut().unwrap().assistant
        }

        fn draw(&mut self) -> Vec<(String, egui::Rect)> {
            settle(&self.ctx, |ctx| self.app.preferences_window(ctx))
        }

        fn has(&mut self, text: &str) -> bool {
            self.draw().iter().any(|(t, _)| t == text)
        }

        /// Draws frames until `text` is shown.
        fn until(&mut self, text: &str) {
            let end = Instant::now() + Duration::from_secs(20);
            while !self.has(text) {
                assert!(Instant::now() < end, "no {text:?} in {:?}", self.draw());
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn click(&mut self, text: &str) {
            click(&self.ctx, text, |ctx| self.app.preferences_window(ctx));
        }

        fn click_at(&mut self, pos: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            self.input(vec![egui::Event::PointerMoved(pos), button(true)]);
            self.input(vec![button(false)]);
        }

        fn input(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
            frame(&self.ctx, events, |ctx| self.app.preferences_window(ctx))
        }

        /// Draws frames until what the provider in use has as a key is known. The hint of the
        /// key's field doesn't tell: it shows before, while the field takes nothing.
        fn until_key_known(&mut self) {
            let end = Instant::now() + Duration::from_secs(20);
            self.draw();
            while !self.app.assistant_key_known() {
                assert!(Instant::now() < end, "no key read in {:?}", self.draw());
                std::thread::sleep(Duration::from_millis(1));
                self.draw();
            }
        }

        /// Types `text` as the key, in the field showing `hint`.
        fn type_key(&mut self, hint: &str, text: &str) {
            self.until_key_known();
            self.type_in(hint, text);
        }

        /// Types `text` in the field showing `hint`.
        fn type_in(&mut self, hint: &str, text: &str) {
            self.until(hint);
            self.click(hint);
            self.input(vec![egui::Event::Paste(text.into())]);
        }

        /// Types `text` in place of the one that a field shows.
        fn replace(&mut self, shown: &str, text: &str) {
            self.click(shown);
            let all = egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            self.input(vec![all, egui::Event::Paste(text.into())]);
        }

        /// Picks another provider in the list, open from the one shown.
        fn choose(&mut self, shown: &str, provider: &str) {
            self.click(shown);
            self.click(provider);
            self.draw();
        }

        fn saved(&self, provider: Provider) -> Option<String> {
            let keys = self.app.assistant_keys.as_ref().unwrap();
            let settings = Settings {
                provider: Some(provider),
                ..self.app.assistant_settings.clone()
            };
            let key = assistant::read_key(&settings, Some(&**keys)).unwrap();
            key.map(|key| key.expose().to_owned())
        }

        /// What egui remembers of the key's field holds something to undo.
        fn key_in_egui(&self) -> bool {
            egui::TextEdit::load_state(&self.ctx, key_field()).is_some_and(|state| {
                let nothing = (egui::text::CCursorRange::default(), String::new());
                state.undoer().has_undo(&nothing) || state.undoer().is_in_flux()
            })
        }
    }

    impl ArtworkApp {
        /// What the provider in use has as a key is known to Preferences, open on it.
        pub(in crate::app) fn assistant_key_known(&self) -> bool {
            let setup = &self.preferences.as_ref().unwrap().assistant;
            setup.key_of == self.assistant_settings.provider && setup.key.is_some()
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    #[test]
    fn a_key_is_hidden_then_only_said_to_be_set() {
        let mut w = Window::new("key", Some(Provider::OpenAi));
        let hides = |w: &mut Window| {
            let texts = w.draw();
            assert!(
                !texts.iter().any(|(t, _)| t.contains("secret")),
                "{texts:?}"
            );
        };
        w.type_key(tr!("ASSISTANT_KEY_HINT"), &format!(" {SECRET}\n"));
        assert!(w.setup().typed.contains(SECRET));
        hides(&mut w);
        w.click(tr!("SAVE"));
        assert!(
            w.app
                .preferences
                .as_ref()
                .unwrap()
                .assistant
                .typed
                .is_empty()
        );
        w.until(tr!("ASSISTANT_KEY_IN_FILE"));
        hides(&mut w);
        assert!(!w.key_in_egui());
        assert_eq!(w.saved(Provider::OpenAi).as_deref(), Some(SECRET));
        // Known again by a new window, and for its provider only.
        w.app.preferences = None;
        w.app.open_preferences();
        w.app.preferences.as_mut().unwrap().tab = Tab::Assistant;
        w.until(tr!("ASSISTANT_KEY_IN_FILE"));
        assert!(w.has(tr!("ASSISTANT_KEY_REPLACE_HINT")));
        w.app.assistant_settings.provider = Some(Provider::Mistral);
        w.until_key_known();
        assert!(w.has(tr!("ASSISTANT_KEY_HINT")) && !w.has(tr!("ASSISTANT_KEY_IN_FILE")));
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        w.until(tr!("REMOVE_ASSISTANT_KEY"));
        w.click(tr!("REMOVE_ASSISTANT_KEY"));
        w.until_key_known();
        assert!(w.has(tr!("ASSISTANT_KEY_HINT")));
        assert_eq!(w.saved(Provider::OpenAi), None);
    }

    #[test]
    fn a_key_typed_and_not_saved_goes_with_the_window() {
        let mut w = Window::new("typed", Some(Provider::OpenAi));
        w.type_key(tr!("ASSISTANT_KEY_HINT"), SECRET);
        w.draw();
        assert!(w.key_in_egui(), "the test sees it");
        // The first leaves the field.
        for _ in 0..2 {
            escape(&w.ctx, |ctx| w.app.preferences_window(ctx));
        }
        assert!(w.app.preferences.is_none());
        assert!(!w.key_in_egui());
        assert_eq!(w.saved(Provider::OpenAi), None);
    }

    #[test]
    fn a_local_provider_has_an_address_and_no_key() {
        let address = tr!("PREFERENCES_ASSISTANT_ADDRESS");
        let key = tr!("PREFERENCES_ASSISTANT_KEY");
        for provider in Provider::ALL {
            let mut w = Window::new("rows", None);
            assert!(w.has(tr!("ASSISTANT_INTRO")) && !w.has(tr!("TEST_ASSISTANT")));
            // As when it is chosen.
            w.app.assistant_settings.choose(Some(provider));
            let local = matches!(provider, Provider::Ollama | Provider::LmStudio);
            let other = provider == Provider::Other;
            assert_eq!(w.has(address), local || other, "{provider:?}");
            assert_eq!(w.has(key), !local, "{provider:?}");
            if !other {
                assert_eq!(w.has(provider.address()), local, "{provider:?}");
            }
            assert_eq!(w.has(claude::DEFAULT_MODEL), provider == Provider::Claude);
        }
    }

    #[test]
    fn each_provider_gets_back_what_it_had() {
        let mut w = Window::new("each", Some(Provider::LmStudio));
        let had = Settings {
            provider: Some(Provider::LmStudio),
            model: "a-model".into(),
            address: "http://192.168.1.20:1234/v1".into(),
            sees_images: true,
            images_tested: true,
            context: Some(65_536),
            ..Settings::default()
        };
        w.app.assistant_settings = had.clone();
        w.choose("LM Studio", "Claude");
        // One never used starts as usual, and none of it is known.
        let now = w.app.assistant_settings.clone();
        assert_eq!(
            (now.model.as_str(), &*now.address),
            (claude::DEFAULT_MODEL, "")
        );
        assert!(!now.sees_images && !now.images_tested && now.context.is_none());
        w.app.assistant_settings.no_tools = true;
        w.choose("Claude", tr!("ASSISTANT_NO_PROVIDER"));
        w.choose(tr!("ASSISTANT_NO_PROVIDER"), "LM Studio");
        let now = &w.app.assistant_settings;
        assert!(now.same_chat(&had) && now.images_tested && !now.no_tools);
        assert_eq!(now.context, had.context);
        // Another model of it forgets what was known of the one before, and only of it.
        w.replace("a-model", "b-model");
        w.draw();
        assert!(!w.app.assistant_settings.sees_images);
        w.choose("LM Studio", "Claude");
        assert!(w.app.assistant_settings.no_tools);
        w.choose("Claude", "LM Studio");
        let now = &w.app.assistant_settings;
        assert_eq!(
            (now.model.as_str(), &now.address),
            ("b-model", &had.address)
        );
        assert!(!now.sees_images && !now.images_tested && now.context.is_none());
        assert_eq!(w.saved(Provider::LmStudio), None);
    }

    #[test]
    fn a_test_counts_only_for_the_provider_it_was_made_with() {
        let mut w = Window::new("whose", Some(Provider::LmStudio));
        let (free, stop) = held_test(&mut w);
        w.choose("LM Studio", "Ollama");
        assert!(stop.load(Ordering::Relaxed));
        let _ = free.send(());
        std::thread::sleep(Duration::from_millis(20));
        w.draw();
        assert!(!w.app.assistant_settings.images_tested);
        w.choose("Ollama", "LM Studio");
        assert!(!w.app.assistant_settings.images_tested);
        assert_eq!(w.app.assistant_settings.model, "a-model");
    }

    #[test]
    fn closing_never_waits_for_the_key_store() {
        // The store answers when told to.
        let closed = |before: Option<bool>| {
            let (asked, _) = mpsc::channel();
            let (answer, done) = mpsc::channel();
            let work = Some(KeyWork {
                asked,
                done,
                last: 2,
            });
            let now = None;
            let opened = Some(Provider::OpenAi);
            let closed = Closed {
                before,
                now,
                opened,
                work,
            };
            (answer, closed)
        };
        let key = || {
            let place = Place::System;
            Ok(Some(Stored {
                place,
                server: None,
            }))
        };
        // Read for the first time, then saved.
        let (answer, mut late) = closed(None);
        assert_eq!(late.known(), None);
        answer.send((1, Provider::OpenAi, Ok(None))).unwrap();
        assert_eq!(late.known(), None);
        answer.send((2, Provider::OpenAi, key())).unwrap();
        assert_eq!(late.known(), Some((false, true)));
        // Opened and closed again before that: still from the first time.
        let (_answer, first) = closed(Some(false));
        let (answer, again) = closed(None);
        let mut again = again.since(Some(first));
        for number in [1, 2] {
            answer.send((number, Provider::OpenAi, key())).unwrap();
        }
        assert_eq!(again.known(), Some((false, true)));
        // A key that couldn't be read may have been there: it could be used.
        let (answer, mut unread) = closed(None);
        let why = Err("locked".to_owned());
        answer.send((1, Provider::OpenAi, why)).unwrap();
        answer.send((2, Provider::OpenAi, key())).unwrap();
        assert_eq!(unread.known(), Some((true, true)));
        // A store that fails, or never answers, opens nothing.
        let (answer, mut fails) = closed(Some(false));
        let why = Err("locked".to_owned());
        answer.send((2, Provider::OpenAi, why)).unwrap();
        assert_eq!(fails.known(), Some((false, false)));
        let (answer, mut gone) = closed(Some(false));
        drop(answer);
        assert_eq!(gone.known(), Some((false, false)));
    }

    #[test]
    fn a_key_that_couldnt_be_read_may_have_been_there() {
        for (found, before) in [(Err("locked".to_owned()), true), (Ok(None), false)] {
            let mut w = Window::new("unread", Some(Provider::OpenAi));
            let (asked, _) = mpsc::channel();
            let (answer, done) = mpsc::channel();
            let setup = w.setup();
            setup.key_of = Some(Provider::OpenAi);
            setup.key_work = Some(KeyWork {
                asked,
                done,
                last: 1,
            });
            answer.send((1, Provider::OpenAi, found)).unwrap();
            w.draw();
            let setup = w.app.preferences.take().unwrap().assistant;
            let closed = setup.close(&w.app.assistant_settings).unwrap();
            assert_eq!(closed.before, Some(before));
        }
    }

    #[test]
    fn what_is_wrong_with_an_address_is_said() {
        let mut w = Window::new("address", Some(Provider::Other));
        for (address, problem) in [
            ("", tr!("ASSISTANT_ADDRESS_INVALID")),
            ("localhost:1234", tr!("ASSISTANT_ADDRESS_NOT_HTTP")),
            ("https://me@example.com", tr!("ASSISTANT_ADDRESS_USER_INFO")),
            ("http://example.com", tr!("ASSISTANT_ADDRESS_PLAIN_HTTP")),
        ] {
            w.app.assistant_settings.address = address.into();
            assert!(w.has(problem), "{address}");
            w.click(tr!("TEST_ASSISTANT"));
            assert!(w.setup().testing.is_none(), "{address}");
        }
    }

    #[test]
    fn what_is_sent_and_to_whom_is_said_for_each_provider() {
        let mut w = Window::new("sent", None);
        for (provider, address, said) in [
            (
                Provider::Claude,
                "",
                &["newest Claude models", "Claude Opus 5.6", "30 days"][..],
            ),
            (Provider::OpenAi, "", &["to OpenAI"]),
            (Provider::Gemini, "", &["to Google"]),
            (Provider::Mistral, "", &["to Mistral AI"]),
            (
                Provider::OpenRouter,
                "",
                &["to OpenRouter", "company that runs"],
            ),
            (
                Provider::Ollama,
                "",
                &["localhost:11434", "stay on this computer"],
            ),
            (
                Provider::LmStudio,
                "",
                &["localhost:1234", "stay on this computer"],
            ),
            (
                Provider::Other,
                "https://ai.example.com/v1",
                &["ai.example.com"],
            ),
        ] {
            w.app.assistant_settings.provider = Some(provider);
            w.app.assistant_settings.address = address.into();
            let texts = w.draw();
            let (sent, _) = (texts.iter().find(|(t, _)| t.contains("your messages")))
                .unwrap_or_else(|| panic!("{provider:?}: {texts:?}"));
            for text in ["names and texts", "plugins and the plugins on offer"]
                .iter()
                .chain(said)
            {
                assert!(sent.contains(text), "{provider:?}: {sent}");
            }
            assert!(!sent.contains("pictures"), "{provider:?}: {sent}");
            w.app.assistant_settings.sees_images = true;
            assert!((w.draw().iter()).any(|(t, _)| t.contains("and pictures of the page")));
            w.app.assistant_settings.sees_images = false;
            let local = matches!(provider, Provider::Ollama | Provider::LmStudio);
            assert_eq!(sent.contains("stay on this"), local, "{provider:?}");
            assert_eq!(sent.contains("30 days"), provider == Provider::Claude);
        }
        // A server elsewhere is no local one.
        w.app.assistant_settings.provider = Some(Provider::Ollama);
        w.app.assistant_settings.address = "https://ai.example.com/v1".into();
        assert!(!w.draw().iter().any(|(t, _)| t.contains("stay on this")));
    }

    fn able_server(context: u64) -> String {
        let parameters = format!("num_ctx {context}");
        let (address, _) = server(vec![
            calls("set_number", &json!({"number": 7})),
            answers("Red"),
            Answer::new(200, json!({"parameters": parameters}).to_string()),
        ]);
        format!("{address}/v1")
    }

    #[test]
    fn test_says_what_the_model_can_do() {
        for (context, warned) in [(4096, true), (65_536, false)] {
            let mut w = Window::new("test", Some(Provider::Ollama));
            w.app.assistant_settings.address = able_server(context);
            assert!(!w.app.assistant_settings.sees_images);
            w.click(tr!("TEST_ASSISTANT"));
            w.until(tr!("ASSISTANT_CONNECTED"));
            assert!(w.has(tr!("ASSISTANT_USES_TOOLS")) && w.has(tr!("ASSISTANT_SEES_IMAGES")));
            let settings = &w.app.assistant_settings;
            assert!(settings.sees_images && settings.images_tested);
            assert_eq!(settings.context, Some(context));
            let texts = w.draw();
            let says = |text: &str| texts.iter().any(|(t, _)| t.contains(text));
            assert_eq!(says("4096 tokens") && says("num_ctx 32768"), warned);
            assert!(!says("OLLAMA_CONTEXT_LENGTH"));
            // Not known of another model.
            w.type_in("a-model", "-2");
            assert!(w.app.assistant_settings.model.contains("-2"));
            let settings = &w.app.assistant_settings;
            assert!(!settings.sees_images && !settings.images_tested);
            assert_eq!(settings.context, None);
            assert!(!w.has(tr!("ASSISTANT_CONNECTED")));
        }
    }

    #[test]
    fn a_model_without_tools_is_remembered_until_another_or_a_test_passes() {
        let (address, _requests) = server(vec![
            answers("I can't."),
            Answer::new(500, ""),
            calls("set_number", &json!({"number": 7})),
            answers("Red"),
        ]);
        let mut w = Window::new("no-tools", Some(Provider::LmStudio));
        w.app.assistant_settings.address = address;
        let mut test = || {
            w.click(tr!("TEST_ASSISTANT"));
            let end = Instant::now() + Duration::from_secs(20);
            while w.setup().tested.is_none() {
                assert!(Instant::now() < end, "still testing");
                w.draw();
                std::thread::sleep(Duration::from_millis(1));
            }
            let connected = w.setup().tested.as_ref().unwrap().connected.is_ok();
            (connected, w.app.assistant_settings.no_tools)
        };
        assert_eq!(test(), (true, true));
        // One that couldn't finish says nothing of the model.
        assert_eq!(test(), (false, true));
        assert_eq!(test(), (true, false));
        w.app.assistant_settings.no_tools = true;
        w.type_in("a-model", "-2");
        w.draw();
        assert!(w.app.assistant_settings.model.contains("-2"));
        assert!(!w.app.assistant_settings.no_tools);
    }

    #[test]
    fn the_list_of_models_tells_the_room_of_the_one_chosen() {
        let mut w = Window::new("room", Some(Provider::Claude));
        w.setup().models = Some(Ok(vec![ListedModel {
            name: "a-model".into(),
            context: Some(200_000),
        }]));
        w.draw();
        assert_eq!(w.app.assistant_settings.context, Some(200_000));
    }

    /// `PREFERENCES_PREVIEW=out.png cargo test assistant_preview -- --ignored` draws the tab in
    /// both themes, set up and tested for a few providers, in English and French.
    #[test]
    #[ignore]
    fn assistant_preview() {
        let Ok(path) = std::env::var("PREFERENCES_PREVIEW") else {
            return;
        };
        for (language, code) in [
            (i18n::Language::English, "en"),
            (i18n::Language::French, "fr"),
        ] {
            i18n::set(language);
            for provider in [
                None,
                Some(Provider::Claude),
                Some(Provider::Ollama),
                Some(Provider::Other),
            ] {
                let mut values = Values::new();
                values.tab = Tab::Assistant;
                let setup = &mut values.assistant_setup;
                setup.key_of = provider;
                setup.key = Some(Ok(Some(Stored {
                    place: Place::File,
                    server: Some("https://ai.example.com".into()),
                })));
                setup.tested = Some(Tested {
                    connected: Ok(()),
                    tools: true,
                    images: false,
                    context: Some(4096),
                });
                values.assistant = Settings {
                    provider,
                    model: "a-model".into(),
                    ..Settings::default()
                };
                let name = provider.map_or("none", Provider::id);
                let path = path.replace(".png", &format!("-{name}-{code}.png"));
                let values = std::cell::RefCell::new(values);
                crate::ui::preview::render(&path, egui::vec2(700.0, 560.0), |ui| {
                    crate::app::dialog(ui.ctx(), "preferences").show(ui.ctx(), |ui| {
                        values.borrow_mut().body(ui, &found());
                    });
                });
            }
        }
        i18n::set(i18n::Language::English);
    }

    #[test]
    fn a_context_is_warned_about_below_what_is_needed() {
        assert!(context_warning(Some(31_999), "m").is_some());
        assert_eq!(context_warning(Some(32_000), "m"), None);
        let unknown = context_warning(None, "m");
        assert_eq!(unknown.as_deref(), Some(tr!("ASSISTANT_CONTEXT_UNKNOWN")));
    }

    #[test]
    fn what_a_model_lacks_is_said() {
        let mut w = Window::new("lacks", Some(Provider::LmStudio));
        for (tools, text) in [
            (true, tr!("ASSISTANT_NO_IMAGES")),
            (false, tr!("ASSISTANT_NO_TOOLS")),
        ] {
            w.setup().tested = Some(Tested {
                connected: Ok(()),
                tools,
                images: false,
                context: None,
            });
            assert!(w.has(text));
            // LM Studio doesn't say it, and isn't Ollama.
            assert!(!w.has(tr!("ASSISTANT_CONTEXT_UNKNOWN")));
        }
        w.setup().tested = Some(Tested::failed(Failure::OldModel));
        assert!(w.has(tr!("ASSISTANT_FAILED_OLD_MODEL")) && !w.has(tr!("ASSISTANT_CONNECTED")));
    }

    #[test]
    fn a_key_typed_is_saved_then_used_by_test() {
        let (address, requests) = server(vec![calls("set_number", &json!({})), answers("")]);
        let mut w = Window::new("typed-test", Some(Provider::Other));
        w.app.assistant_settings.address = address;
        w.type_key(tr!("ASSISTANT_KEY_OPTIONAL_HINT"), SECRET);
        w.click(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_NO_TOOLS"));
        assert_eq!(w.saved(Provider::Other).as_deref(), Some(SECRET));
        let sent = requests.recv().unwrap();
        assert_eq!(sent["authorization"], format!("Bearer {SECRET}"));
    }

    /// The answers to a test that ends at once, then to the list of models.
    fn tested_and_listed() -> Vec<Answer> {
        let list = json!({"data": [{"id": "model-a"}]}).to_string();
        vec![calls("set_number", &json!({})), Answer::new(200, list)]
    }

    #[test]
    fn a_key_goes_only_to_the_address_it_was_saved_for() {
        let (first, at_first) = server(tested_and_listed());
        let mut more = tested_and_listed();
        more.push(answers("Hi."));
        let (second, at_second) = server(more);
        let mut w = Window::new("origin", Some(Provider::Other));
        w.app.assistant_settings.address = format!("{first}/v1");
        w.type_key(tr!("ASSISTANT_KEY_OPTIONAL_HINT"), SECRET);
        w.click(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_NO_TOOLS"));
        let bearer = format!("Bearer {SECRET}");
        assert_eq!(at_first.recv().unwrap()["authorization"], bearer);

        let keys = w.app.assistant_keys.clone();
        let list = |w: &Window| {
            let go = AtomicBool::new(false);
            probe::models(&w.app.assistant_settings, keys.as_deref(), &go).unwrap()
        };
        w.app.assistant_settings.address = format!("{second}/v1");
        w.setup().forget_test();
        // It is asked for another, and told whose the saved one is.
        let texts = w.draw();
        let says = |text: &str| texts.iter().any(|(t, _)| t.contains(text));
        assert!(
            says(&first) && !says(tr!("ASSISTANT_KEY_REPLACE_HINT")),
            "{texts:?}"
        );
        assert!(says(tr!("ASSISTANT_KEY_OPTIONAL_HINT")) && says(tr!("REMOVE_ASSISTANT_KEY")));
        w.click(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_NO_TOOLS"));
        list(&w);
        let mut chat = assistant::connect(&w.app.assistant_settings, keys.as_deref()).unwrap();
        send(&mut *chat, says_hello()).unwrap();
        for request in ["the test", "the list", "a request"] {
            let sent = at_second.recv().unwrap().to_string();
            assert!(!sent.contains(SECRET), "{request}: {sent}");
        }

        // Still there for the first, whatever the path.
        w.app.assistant_settings.address = first;
        list(&w);
        assert_eq!(at_first.recv().unwrap()["authorization"], bearer);
        assert!(w.has(tr!("ASSISTANT_KEY_REPLACE_HINT")));
    }

    fn says_hello() -> crate::assistant::Input {
        crate::assistant::testing::says("Hello")
    }

    #[test]
    fn a_key_typed_for_an_address_goes_with_it() {
        let mut w = Window::new("typed-origin", Some(Provider::Other));
        // None is taken for no address.
        w.until_key_known();
        w.click(tr!("ASSISTANT_KEY_OPTIONAL_HINT"));
        w.input(vec![egui::Event::Paste(SECRET.into())]);
        assert_eq!(w.setup().typed, "");

        w.app.assistant_settings.address = "https://a.example.com/v1".into();
        w.type_key(tr!("ASSISTANT_KEY_OPTIONAL_HINT"), SECRET);
        w.replace("https://a.example.com/v1", "https://A.example.com:443/v2");
        assert_eq!(w.setup().typed, SECRET);
        w.replace("https://A.example.com:443/v2", "https://b.example.com/v2");
        assert_eq!(w.app.assistant_settings.address, "https://b.example.com/v2");
        assert_eq!(w.setup().typed, "");
        assert!(!w.key_in_egui());
    }

    #[test]
    fn a_key_typed_for_a_provider_is_gone_with_it() {
        let mut w = Window::new("typed-provider", Some(Provider::OpenAi));
        w.type_key(tr!("ASSISTANT_KEY_HINT"), SECRET);
        assert_eq!(w.setup().typed, SECRET);
        w.click("OpenAI");
        w.click("Mistral");
        assert_eq!(w.app.assistant_settings.provider, Some(Provider::Mistral));
        assert_eq!(w.setup().typed, "");
        assert!(!w.key_in_egui());
    }

    #[test]
    fn a_key_that_isnt_saved_must_be_pasted_again() {
        let mut w = Window::new("unsaved", Some(Provider::OpenAi));
        w.until_key_known();
        // A file where the keys' folder should be.
        std::fs::write(&w.dir, "").unwrap();
        w.type_key(tr!("ASSISTANT_KEY_HINT"), SECRET);
        w.click(tr!("SAVE"));
        w.until_key_known();
        let texts = w.draw();
        std::fs::remove_file(&w.dir).unwrap();
        assert!(
            texts.iter().any(|(t, _)| t.contains("paste it again")),
            "{texts:?}"
        );
    }

    #[test]
    fn a_key_that_test_could_read_is_looked_for_again() {
        let (address, _requests) = server(tested_and_listed());
        let mut w = Window::new("again", Some(Provider::Other));
        w.app.assistant_settings.address = address;
        w.until_key_known();
        w.setup().key = Some(Err("locked".into()));
        assert!(w.has("locked"));
        w.click(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_NO_TOOLS"));
        let end = Instant::now() + Duration::from_secs(20);
        while w.has("locked") {
            assert!(Instant::now() < end);
        }
    }

    #[test]
    fn a_test_that_fails_changes_no_setting() {
        let busy = || Answer::new(503, json!({"error": {"message": "busy"}}).to_string());
        let called = || calls("set_number", &json!({"number": 7}));
        for answers in [vec![busy(), answers("Hello.")], vec![called(), busy()]] {
            let mut w = Window::new("busy", Some(Provider::LmStudio));
            w.app.assistant_settings.address = server(answers).0;
            w.app.assistant_settings.sees_images = true;
            w.click(tr!("TEST_ASSISTANT"));
            w.until(&tr!(
                "ASSISTANT_SERVER_ERROR",
                status = 503,
                message = "busy"
            ));
            assert!(w.app.assistant_settings.sees_images);
            assert!(!w.has(tr!("ASSISTANT_NO_TOOLS")) && !w.has(tr!("ASSISTANT_NO_IMAGES")));
        }
    }

    #[test]
    fn test_says_what_it_is_for_and_that_it_may_cost() {
        let mut w = Window::new("hint", None);
        for (provider, address, costs) in [
            (Provider::Claude, "", true),
            (Provider::Ollama, "https://ai.example.com/v1", true),
            (Provider::Ollama, "", false),
            (Provider::Other, "http://192.168.1.20:8080", false),
        ] {
            w.app.assistant_settings.provider = Some(provider);
            w.app.assistant_settings.address = address.into();
            let texts = w.draw();
            let says = |text: &str| texts.iter().any(|(t, _)| t.contains(text));
            assert!(says("no pictures until"), "{texts:?}");
            assert_eq!(says("cost a little"), costs, "{provider:?} {address}");
        }
    }

    /// A test that ends when told to; whether it was stopped is known by `stop`.
    fn held_test(w: &mut Window) -> (Sender<()>, Arc<AtomicBool>) {
        let (free, held) = mpsc::channel();
        let job = Job::start(&w.ctx.clone(), move |_| {
            let _ = held.recv();
            Tested {
                connected: Ok(()),
                tools: true,
                images: true,
                context: None,
            }
        });
        let stop = job.stop.clone();
        w.setup().testing = Some(job);
        assert!(w.has(tr!("ASSISTANT_TESTING")));
        (free, stop)
    }

    #[test]
    fn a_test_of_other_settings_or_stopped_is_ignored() {
        let mut w = Window::new("late", Some(Provider::LmStudio));
        let changes: [fn(&mut Window); 3] = [
            |w| w.type_in("a-model", "-2"),
            |w| w.type_in(Provider::LmStudio.address(), "/x"),
            |w| w.click(tr!("STOP_ASSISTANT_TEST")),
        ];
        for change in changes {
            let (free, stop) = held_test(&mut w);
            change(&mut w);
            assert!(stop.load(Ordering::Relaxed));
            let _ = free.send(());
            std::thread::sleep(Duration::from_millis(20));
            assert!(w.has(tr!("TEST_ASSISTANT")) && !w.has(tr!("ASSISTANT_CONNECTED")));
            assert!(!w.app.assistant_settings.sees_images);
            w.app.assistant_settings.model = "a-model".into();
            w.app.assistant_settings.address = Provider::LmStudio.address().into();
        }
        let (_free, stop) = held_test(&mut w);
        w.app.preferences = None;
        assert!(stop.load(Ordering::Relaxed), "closed");
    }

    #[test]
    fn the_models_are_listed_to_choose_from() {
        let list = json!({"data": [{"id": "model-b"}, {"id": "model-a"}]}).to_string();
        let (address, requests) = server(vec![Answer::new(500, ""), Answer::new(200, list)]);
        let mut w = Window::new("models", Some(Provider::Ollama));
        w.app.assistant_settings.address = address;
        w.app.assistant_settings.sees_images = true;
        let texts = w.draw();
        assert!(requests.try_recv().is_err(), "nothing asked yet");
        let model = texts.iter().find(|(t, _)| t == "a-model").unwrap().1;
        let arrow = egui::pos2(model.left() + CHOICE_WIDTH - 14.0, model.center().y);
        w.click_at(arrow);
        let failed = |w: &mut Window| {
            let shown = w.draw();
            shown.iter().any(|(t, _)| t.contains("error 500"))
        };
        let end = Instant::now() + Duration::from_secs(20);
        while !failed(&mut w) {
            assert!(Instant::now() < end, "{:?}", w.draw());
        }
        // Closed, then opened again: asked again.
        w.click_at(arrow);
        w.draw();
        w.click_at(arrow);
        w.until("model-a");
        w.click("model-b");
        assert_eq!(w.app.assistant_settings.model, "model-b");
        assert!(!w.app.assistant_settings.sees_images);
        assert!(w.has(tr!("ASSISTANT_MODEL_UNTESTED")));
    }
}
