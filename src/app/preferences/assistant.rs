//! The Assistant tab of Preferences: the provider, its address or key and the model, what is
//! sent to it, and Test; then the pictures' part (see [super::pictures]).

use std::cell::Cell;
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

use super::keys::{Asked, Job, KeyField, KeyWork, Keys, forget_typed, is_set, may_be_set};
use super::{CHOICE_WIDTH, choice, grid, pictures};
use crate::assistant::keys::Store;
use crate::assistant::pictures::Service;
use crate::assistant::pictures::settings::Settings as PictureSettings;
use crate::assistant::probe::{self, CONTEXT_NEEDED, Tested};
use crate::assistant::settings::{
    Provider, Settings, check_address, is_local_address, normalize_address,
};
use crate::assistant::{self, Failure, ListedModel, key_use};
use crate::i18n::tr;
use crate::ui::callout::{self, Status, Tone, callout, callout_with};
use crate::ui::suggest::suggest_field;
use crate::ui::tokens::BLOCK_GAP;

/// What the tab shows beside the settings, and what goes on for it. Dropped with the window:
/// a test then stops, but a key being saved still is.
pub(in crate::app) struct Setup {
    pub(super) keys: Keys,
    pub(super) pictures: pictures::Setup,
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
    /// A test is to start once its key is saved, or read.
    test_waits: bool,
    /// The settings changed since the window was opened, with what was known of their models:
    /// it still is once they are put back.
    known: Vec<Settings>,
    /// The settings when the window was opened.
    opened: Settings,
}

/// Whether the assistant could be used when Preferences was opened and whether it can now that
/// it is closed. Known only once its key is read or saved, which may wait for the user.
pub(in crate::app) struct Closed {
    before: Option<bool>,
    now: Option<bool>,
    /// The name of the key it used before.
    opened: Option<&'static str>,
    /// The number of the last thing asked about the key it uses now.
    asked: usize,
    work: Option<KeyWork>,
}

impl Closed {
    /// Whether it could be used before, then whether it can now, once both are known.
    pub(in crate::app) fn known(&mut self) -> Option<(bool, bool)> {
        while let Some(work) = &self.work
            && (self.before.is_none() || self.now.is_none())
        {
            match work.done.try_recv() {
                Ok((number, key, found)) => {
                    if self.opened == Some(key) {
                        self.before.get_or_insert(may_be_set(&found));
                    }
                    if number == self.asked {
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

impl Setup {
    /// `opened` are the settings as they are now.
    pub(in crate::app) fn new(keys: Option<Arc<Store>>, opened: Settings) -> Self {
        Self {
            keys: Keys::new(keys),
            pictures: pictures::Setup::new(),
            typed: String::new(),
            models: None,
            listing: None,
            list_open: false,
            tested: None,
            testing: None,
            test_waits: false,
            known: Vec::new(),
            opened,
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
        let id = |settings: &Settings| settings.provider.map(Provider::id);
        let (before, now) = (id(&self.opened), id(settings));
        let had_key = before.and_then(|key| self.keys.had(key));
        let has_key = now.and_then(|key| self.keys.found(key)).map(is_set);
        let closed = Closed {
            before: usable(&self.opened, had_key),
            now: usable(settings, has_key),
            opened: before,
            asked: now.and_then(|key| self.keys.asked(key)).unwrap_or(0),
            work: self.keys.into_work(),
        };
        let known = closed.before.is_some() && closed.now.is_some();
        (known || closed.work.is_some()).then_some(closed)
    }

    /// Takes the results that have come. `settings` are those that the test was made with:
    /// a change of them ends it. So are `pictures`, for theirs.
    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        pictures: &PictureSettings,
    ) {
        self.keys.update();
        self.pictures.update(ctx, &mut self.keys, pictures);
        if self.test_waits
            && let Some(key) = settings.provider.and_then(|p| self.keys.found(p.id()))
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
                if let Some(provider) = settings.provider {
                    self.keys.look_again(ctx, provider.id());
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

    /// The name of the key removed since this was last called.
    pub(super) fn take_removed(&mut self) -> Option<&'static str> {
        self.keys.take_removed()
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

    /// Saves the key typed for `provider` at this address.
    fn save_typed(&mut self, ctx: &egui::Context, provider: Provider, address: &str) {
        self.forget_test();
        self.forget_models();
        let of = key_use(provider, address);
        (self.keys).save(ctx, provider.id(), &mut self.typed, key_field(), of);
    }

    fn start_test(&mut self, ctx: &egui::Context, settings: &Settings) {
        self.tested = None;
        let (settings, keys) = (settings.clone(), self.keys.store());
        self.testing = Some(Job::start(ctx, move |stop| {
            match assistant::read_key(&settings, keys.as_deref()) {
                Ok(key) => probe::test(&settings, key, stop),
                Err(failure) => Tested::failed(failure),
            }
        }));
    }

    fn read_models(&mut self, ctx: &egui::Context, settings: &Settings) {
        self.models = None;
        let (settings, keys) = (settings.clone(), self.keys.store());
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

pub(super) fn key_field() -> egui::Id {
    egui::Id::unique("assistant-key")
}

/// The tab. `panel` is what the button to the assistant's panel tells of it, where there is one:
/// not in the template editor. Whether that button was clicked.
pub(super) fn show(
    ui: &mut egui::Ui,
    setup: &mut Setup,
    settings: &mut Settings,
    pictures: &mut PictureSettings,
    panel: Option<&str>,
) -> bool {
    let shared = pictures.service.map(Service::key_id);
    let open = provider_part(ui, setup, settings, shared, panel);
    // What was found with another key no longer counts, in the other part either.
    if let Some(changed) = setup.keys.take_changed()
        && shared == Some(changed)
    {
        setup.pictures.forget_test();
    }
    ui.add_space(BLOCK_GAP);
    let shared = settings.provider.map(Provider::id);
    pictures::show(ui, &mut setup.pictures, &mut setup.keys, pictures, shared);
    if let Some(changed) = setup.keys.take_changed()
        && shared == Some(changed)
    {
        setup.forget_test();
        setup.forget_models();
    }
    open
}

/// The assistant's own part. `service_key` is the name of the key that pictures use.
fn provider_part(
    ui: &mut egui::Ui,
    setup: &mut Setup,
    settings: &mut Settings,
    service_key: Option<&str>,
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
            provider_changed(ui.ctx(), setup, chosen);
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
                forget_typed(ui.ctx(), key_field());
            }
            let shared = service_key == Some(provider.id());
            key_row(ui, setup, provider, &settings.address, shared);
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
fn provider_changed(ctx: &egui::Context, setup: &mut Setup, chosen: Option<Provider>) {
    setup.typed.clear();
    forget_typed(ctx, key_field());
    setup.forget_models();
    setup.forget_test();
    if let Some(provider) = chosen {
        setup.keys.look_again(ctx, provider.id());
    }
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

/// The key's field. `shared` when pictures use it too.
fn key_row(ui: &mut egui::Ui, setup: &mut Setup, provider: Provider, address: &str, shared: bool) {
    let field = KeyField {
        id: key_field(),
        key: provider.id(),
        typed: &mut setup.typed,
        of: key_use(provider, address),
        needed: provider.needs_key(),
        shared: shared.then(|| tr!("ASSISTANT_KEY_ALSO_FOR_PICTURES")),
        says_place: true,
    };
    match setup.keys.row(ui, field) {
        Some(Asked::Save) => setup.save_typed(ui.ctx(), provider, address),
        Some(Asked::Remove) => {
            setup.forget_test();
            setup.forget_models();
            setup.keys.remove(ui.ctx(), provider.id());
        }
        None => {}
    }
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

/// Who gets what is sent: a company, or an address; None while that isn't one.
pub(super) fn receiver(provider: Provider, settings: &Settings) -> Option<String> {
    let address = assistant::address(provider, &settings.address);
    let name = match provider {
        Provider::Claude => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::Gemini => "Google",
        Provider::Mistral => "Mistral AI",
        Provider::OpenRouter => "OpenRouter",
        Provider::Ollama | Provider::LmStudio | Provider::Other => {
            check_address(address).ok()?;
            return Some(normalize_address(address).to_string());
        }
    };
    Some(name.to_owned())
}

/// What is sent once something is asked, and to whom; None while the address isn't one.
pub(in crate::app) fn what_is_sent(provider: Provider, settings: &Settings) -> Option<String> {
    let address = assistant::address(provider, &settings.address);
    let name = receiver(provider, settings)?;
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
            } else if provider.takes_key() && setup.keys.is_pending(provider.id()) {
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

pub(super) fn result_row(ui: &mut egui::Ui, status: Status, text: &str) {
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
pub(super) mod tests {
    use super::super::Tab;
    use super::super::tests::{Values, found};
    use super::*;
    use crate::app::ArtworkApp;
    use crate::app::testing::{click, escape, frame, settle};
    use crate::assistant::claude;
    use crate::assistant::keys::{Place, Stored};
    use crate::assistant::testing::{Answer, answers, calls, send, server};
    use crate::i18n;
    use crate::template::dwg;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Sender};
    use std::time::{Duration, Instant};

    const SECRET: &str = "sk-secret";
    /// The name OpenAI's key is kept under.
    const OPENAI: &str = "openai";

    /// Preferences on their Assistant tab, the keys in a file of the test's.
    pub(in crate::app::preferences) struct Window {
        pub(in crate::app::preferences) app: ArtworkApp,
        pub(in crate::app::preferences) ctx: egui::Context,
        dir: PathBuf,
        _settings: std::sync::MutexGuard<'static, ()>,
    }

    impl Window {
        pub(in crate::app::preferences) fn new(name: &str, provider: Option<Provider>) -> Self {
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

        pub(in crate::app::preferences) fn keys_file(&self) -> PathBuf {
            self.dir.join("keys.json")
        }

        pub(in crate::app::preferences) fn setup(&mut self) -> &mut Setup {
            &mut self.app.preferences.as_mut().unwrap().assistant
        }

        pub(in crate::app::preferences) fn draw(&mut self) -> Vec<(String, egui::Rect)> {
            settle(&self.ctx, |ctx| self.app.preferences_window(ctx))
        }

        pub(in crate::app::preferences) fn has(&mut self, text: &str) -> bool {
            self.draw().iter().any(|(t, _)| t == text)
        }

        /// Draws frames until `text` is shown.
        pub(in crate::app::preferences) fn until(&mut self, text: &str) {
            let end = Instant::now() + Duration::from_secs(20);
            while !self.has(text) {
                assert!(Instant::now() < end, "no {text:?} in {:?}", self.draw());
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        pub(in crate::app::preferences) fn click(&mut self, text: &str) {
            click(&self.ctx, text, |ctx| self.app.preferences_window(ctx));
        }

        /// As `click`, the last one drawn: the pictures', or an open list's.
        pub(in crate::app::preferences) fn click_last(&mut self, text: &str) {
            let texts = self.draw();
            let at = texts.iter().rfind(|(t, _)| t == text);
            let at = at.unwrap_or_else(|| panic!("{text:?} not drawn in {texts:?}"));
            self.click_at(at.1.center());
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

        pub(in crate::app::preferences) fn input(
            &mut self,
            events: Vec<egui::Event>,
        ) -> Vec<(String, egui::Rect)> {
            frame(&self.ctx, events, |ctx| self.app.preferences_window(ctx))
        }

        /// Draws frames until what the provider in use has as a key is known. The hint of the
        /// key's field doesn't tell: it shows before, while the field takes nothing.
        pub(in crate::app::preferences) fn until_key_known(&mut self) {
            let end = Instant::now() + Duration::from_secs(20);
            self.draw();
            while !self.app.assistant_key_known() {
                assert!(Instant::now() < end, "no key read in {:?}", self.draw());
                std::thread::sleep(Duration::from_millis(1));
                self.draw();
            }
        }

        /// Types `text` as the key, in the field showing `hint`.
        pub(in crate::app::preferences) fn type_key(&mut self, hint: &str, text: &str) {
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
            self.click_last(provider);
            self.draw();
        }

        /// As `choose`, in the last list that shows this.
        pub(in crate::app::preferences) fn choose_last(&mut self, shown: &str, other: &str) {
            self.click_last(shown);
            self.click_last(other);
            self.draw();
        }

        /// Stores a key as if by an earlier session, then looks for it.
        pub(in crate::app::preferences) fn key(&mut self, id: &'static str, key: &str) {
            self.until_found(id);
            self.app
                .assistant_keys
                .as_ref()
                .unwrap()
                .set(id, key)
                .unwrap();
            self.setup().keys.set_found(id, Err("not yet".into()));
            let ctx = self.ctx.clone();
            self.setup().keys.look_again(&ctx, id);
            self.until_found(id);
        }

        /// Draws frames until this key is known.
        pub(in crate::app::preferences) fn until_found(&mut self, id: &str) {
            let end = Instant::now() + Duration::from_secs(20);
            self.draw();
            while self.setup().keys.found(id).is_none() {
                assert!(Instant::now() < end, "no {id} key read");
                std::thread::sleep(Duration::from_millis(1));
                self.draw();
            }
        }

        pub(in crate::app::preferences) fn saved(&self, provider: Provider) -> Option<String> {
            let keys = self.app.assistant_keys.as_ref().unwrap();
            let settings = Settings {
                provider: Some(provider),
                ..self.app.assistant_settings.clone()
            };
            let key = assistant::read_key(&settings, Some(&**keys)).unwrap();
            key.map(|key| key.expose().to_owned())
        }

        /// What egui remembers of a key's field holds something to undo.
        pub(in crate::app::preferences) fn key_in_egui(&self) -> bool {
            [key_field(), pictures::key_field()].into_iter().any(|id| {
                egui::TextEdit::load_state(&self.ctx, id).is_some_and(|state| {
                    let nothing = (egui::text::CCursorRange::default(), String::new());
                    state.undoer().has_undo(&nothing) || state.undoer().is_in_flux()
                })
            })
        }
    }

    impl Setup {
        /// As if a test had passed.
        pub(in crate::app::preferences) fn show_tested(&mut self) {
            self.tested = Some(Tested {
                connected: Ok(()),
                tools: true,
                images: true,
                context: None,
            });
        }
    }

    impl ArtworkApp {
        /// What the provider in use has as a key is known to Preferences, open on it.
        pub(in crate::app) fn assistant_key_known(&self) -> bool {
            let setup = &self.preferences.as_ref().unwrap().assistant;
            let provider = self.assistant_settings.provider;
            provider.is_some_and(|provider| setup.keys.found(provider.id()).is_some())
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
            let opened = Some(OPENAI);
            let closed = Closed {
                before,
                now,
                opened,
                asked: 2,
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
        answer.send((1, OPENAI, Ok(None))).unwrap();
        assert_eq!(late.known(), None);
        answer.send((2, OPENAI, key())).unwrap();
        assert_eq!(late.known(), Some((false, true)));
        // Opened and closed again before that: still from the first time.
        let (_answer, first) = closed(Some(false));
        let (answer, again) = closed(None);
        let mut again = again.since(Some(first));
        for number in [1, 2] {
            answer.send((number, OPENAI, key())).unwrap();
        }
        assert_eq!(again.known(), Some((false, true)));
        // A key that couldn't be read may have been there: it could be used.
        let (answer, mut unread) = closed(None);
        let why = Err("locked".to_owned());
        answer.send((1, OPENAI, why)).unwrap();
        answer.send((2, OPENAI, key())).unwrap();
        assert_eq!(unread.known(), Some((true, true)));
        // A store that fails, or never answers, opens nothing.
        let (answer, mut fails) = closed(Some(false));
        let why = Err("locked".to_owned());
        answer.send((2, OPENAI, why)).unwrap();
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
            let work = KeyWork {
                asked,
                done,
                last: 1,
            };
            w.setup().keys.set_work(OPENAI, work);
            answer.send((1, OPENAI, found)).unwrap();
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
                if let Some(provider) = provider {
                    let stored = Stored {
                        place: Place::File,
                        server: Some("https://ai.example.com".into()),
                    };
                    setup.keys.set_found(provider.id(), Ok(Some(stored)));
                }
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
        let other = Provider::Other.id();
        w.setup().keys.set_found(other, Err("locked".into()));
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
        // Measured once the window has settled in its place.
        w.draw();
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
