//! The Pictures part of Preferences' Assistant tab: the service that makes them, its key and
//! model, what is sent to it, and Test, which is free.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::keys::{Asked, Job, KeyField, Keys, forget_typed};
use super::{assistant::result_row, choice, grid};
use crate::assistant::keys::Key;
use crate::assistant::pictures::settings::Settings;
use crate::assistant::pictures::{self, Service};
use crate::assistant::{Failure, KeyUse};
use crate::i18n::tr;
use crate::ui::callout::{Status, Tone, callout, callout_with};
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};

/// Asks a service about a key and a model (see [pictures::check]).
type Check = Arc<dyn Fn(Service, &str, &Key, &AtomicBool) -> Result<(), Failure> + Send + Sync>;

/// What this part shows beside the settings. Dropped with the window: a test then stops.
pub(super) struct Setup {
    /// The key being typed.
    typed: String,
    /// What the test of these settings gave.
    tested: Option<Result<(), Failure>>,
    testing: Option<Job<Result<(), Failure>>>,
    /// A test is to start once its key is saved, or read.
    test_waits: bool,
    pub(super) check: Check,
}

impl Setup {
    pub(super) fn new() -> Self {
        Self {
            typed: String::new(),
            tested: None,
            testing: None,
            test_waits: false,
            check: Arc::new(pictures::check),
        }
    }

    /// Takes the results that have come. `settings` are those that the test was made with.
    pub(super) fn update(&mut self, ctx: &egui::Context, keys: &mut Keys, settings: &Settings) {
        let Some(service) = settings.service else {
            return;
        };
        let key = service.key_id();
        if self.test_waits
            && let Some(found) = keys.found(key)
        {
            self.test_waits = false;
            if found.is_ok() {
                self.start_test(ctx, keys, service, &settings.model);
            }
        }
        let cut = || Err(Failure::Other(tr!("ASSISTANT_ANSWER_CUT").to_owned()));
        if let Some(tested) = self.testing.as_ref().and_then(|job| job.ended(cut)) {
            if tested.is_ok() {
                // Test could read the key after all.
                keys.look_again(ctx, key);
            }
            self.tested = Some(tested);
            self.testing = None;
        }
    }

    /// Ends the test, if one is going on, and forgets what the last one gave.
    pub(super) fn forget_test(&mut self) {
        self.testing = None;
        self.test_waits = false;
        self.tested = None;
    }

    fn start_test(&mut self, ctx: &egui::Context, keys: &Keys, service: Service, model: &str) {
        self.tested = None;
        let (store, check) = (keys.store(), self.check.clone());
        let model = service.model(model).id;
        self.testing = Some(Job::start(ctx, move |stop| {
            let key = pictures::read_key(service, store.as_deref())?;
            check(service, model, &key, stop)
        }));
    }

    /// Saves the key typed.
    fn save_typed(&mut self, ctx: &egui::Context, keys: &mut Keys, service: Service) {
        self.forget_test();
        let of = KeyUse::Provider;
        keys.save(ctx, service.key_id(), &mut self.typed, key_field(), of);
    }
}

pub(super) fn key_field() -> egui::Id {
    egui::Id::unique("pictures-key")
}

/// This part of the tab. `assistant_key` is the name of the key that the assistant uses.
pub(super) fn show(
    ui: &mut egui::Ui,
    setup: &mut Setup,
    keys: &mut Keys,
    settings: &mut Settings,
    assistant_key: Option<&str>,
) {
    ui.separator();
    ui.strong(tr!("PREFERENCES_PICTURES"));
    ui.add_space(TEXT_GAP);
    grid(ui).show(ui, |ui| {
        ui.label(tr!("PREFERENCES_PICTURE_SERVICE"));
        let all: Vec<Option<Service>> = std::iter::once(None)
            .chain(Service::ALL.map(Some))
            .collect();
        let name =
            |s: Option<Service>| s.map_or(tr!("ASSISTANT_NO_PICTURE_SERVICE"), Service::name);
        let mut chosen = settings.service;
        if choice(ui, "picture-service", &mut chosen, &all, name, |_| None) {
            settings.choose(chosen);
            // Nothing typed for the one before goes to it, nor does its test count.
            setup.typed.clear();
            forget_typed(ui.ctx(), key_field());
            setup.forget_test();
            if let Some(service) = chosen {
                keys.look_again(ui.ctx(), service.key_id());
            }
        }
        ui.end_row();
        if let Some(service) = settings.service {
            let shared = assistant_key == Some(service.key_id());
            key_row(ui, setup, keys, service, shared);
            model_row(ui, setup, service, settings);
        }
    });
    ui.add_space(BLOCK_GAP);
    let Some(service) = settings.service else {
        callout(ui, Tone::Info, tr!("ASSISTANT_PICTURES_INTRO"));
        return;
    };
    let name = service.name();
    callout(
        ui,
        Tone::Info,
        &tr!("ASSISTANT_PICTURES_SENT_TO", name = name),
    );
    ui.add_space(BLOCK_GAP);
    let rights = tr!("ASSISTANT_PICTURES_RIGHTS").to_owned();
    let rights = match service.watermarks() {
        true => format!(
            "{} {rights}",
            tr!("ASSISTANT_PICTURES_WATERMARK", name = name)
        ),
        false => rights,
    };
    callout(ui, Tone::Info, &rights);
    ui.add_space(BLOCK_GAP);
    test_rows(ui, setup, keys, service, settings);
}

/// The key's field. `shared` when it is the assistant's too.
fn key_row(ui: &mut egui::Ui, setup: &mut Setup, keys: &mut Keys, service: Service, shared: bool) {
    let field = KeyField {
        id: key_field(),
        key: service.key_id(),
        typed: &mut setup.typed,
        of: KeyUse::Provider,
        needed: true,
        shared: shared.then(|| tr!("ASSISTANT_KEY_OF_THE_ASSISTANT")),
        // The assistant's own row says it.
        says_place: !shared,
    };
    match keys.row(ui, field) {
        Some(Asked::Save) => setup.save_typed(ui.ctx(), keys, service),
        Some(Asked::Remove) => {
            setup.forget_test();
            keys.remove(ui.ctx(), service.key_id());
        }
        None => {}
    }
}

fn model_row(ui: &mut egui::Ui, setup: &mut Setup, service: Service, settings: &mut Settings) {
    ui.label(tr!("PREFERENCES_ASSISTANT_MODEL"));
    let all: Vec<&'static str> = service.models().iter().map(|model| model.id).collect();
    let mut chosen = service.model(&settings.model).id;
    if choice(ui, "picture-model", &mut chosen, &all, |id| id, |_| None) {
        settings.model = chosen.to_owned();
        setup.forget_test();
    }
    ui.end_row();
}

/// Test, and what it gave.
fn test_rows(
    ui: &mut egui::Ui,
    setup: &mut Setup,
    keys: &mut Keys,
    service: Service,
    settings: &Settings,
) {
    if setup.testing.is_some() || setup.test_waits {
        let mut stop = false;
        callout_with(ui, Tone::Info, tr!("ASSISTANT_PICTURES_TESTING"), |ui| {
            stop = ui.button(tr!("STOP_ASSISTANT_TEST")).clicked();
            ui.spinner();
        });
        if stop {
            setup.forget_test();
        }
        return;
    }
    let name = service.name();
    let hint = tr!("ASSISTANT_PICTURES_TEST_HINT", name = name);
    callout_with(ui, Tone::Info, &hint, |ui| {
        if ui.button(tr!("TEST_ASSISTANT")).clicked() {
            if !setup.typed.trim().is_empty() {
                setup.save_typed(ui.ctx(), keys, service);
                setup.test_waits = true;
            } else if keys.is_pending(service.key_id()) {
                setup.test_waits = true;
            } else {
                setup.start_test(ui.ctx(), keys, service, &settings.model);
            }
        }
    });
    let Some(tested) = &setup.tested else {
        return;
    };
    ui.add_space(BLOCK_GAP);
    match tested {
        Ok(()) => {
            let ready = tr!("ASSISTANT_PICTURES_READY", name = name);
            result_row(ui, Status::Passed, &ready);
        }
        Err(failure) => result_row(ui, Status::Failed, &failure.text()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};

    use super::super::Tab;
    use super::super::assistant::tests::Window;
    use super::super::keys::{Found, KeyWork};
    use super::super::tests::{Values, found};
    use super::*;
    use crate::assistant::keys::{Place, Stored};
    use crate::assistant::settings::Provider;
    use crate::i18n;

    const SECRET: &str = "a-secret";
    const GEMINI: &str = "gemini";

    /// The models and keys that Test asked about.
    type Checked = Arc<Mutex<Vec<(String, String)>>>;

    /// Preferences with this provider and Google for the pictures, whose Test asks nobody and
    /// gives `answer`.
    fn window(
        name: &str,
        provider: Option<Provider>,
        answer: Result<(), Failure>,
    ) -> (Window, Checked) {
        let mut w = Window::new(&format!("pictures-{name}"), provider);
        w.app.picture_settings.choose(Some(Service::Google));
        let checked = Checked::default();
        let seen = checked.clone();
        w.setup().pictures.check = Arc::new(move |_, model, key, _| {
            let asked = (model.to_owned(), key.expose().to_owned());
            seen.lock().unwrap().push(asked);
            answer.clone()
        });
        (w, checked)
    }

    fn ready() -> String {
        tr!("ASSISTANT_PICTURES_READY", name = "Google")
    }

    /// How many of the texts drawn hold this one.
    fn count(w: &mut Window, text: &str) -> usize {
        w.draw().iter().filter(|(t, _)| t.contains(text)).count()
    }

    #[test]
    fn nothing_is_asked_before_test() {
        let (mut w, checked) = window("none", None, Ok(()));
        w.app.picture_settings = Settings::default();
        assert!(w.has(tr!("ASSISTANT_PICTURES_INTRO")) && !w.has(tr!("TEST_ASSISTANT")));
        w.choose_last(tr!("ASSISTANT_NO_PICTURE_SERVICE"), "Google");
        assert_eq!(w.app.picture_settings.service, Some(Service::Google));
        w.key(GEMINI, SECRET);
        assert!(!w.has(tr!("ASSISTANT_PICTURES_INTRO")) && w.has("gemini-nano-banana-3"));
        w.choose_last("gemini-nano-banana-3", "gemini-nano-banana-2.1");
        assert_eq!(w.app.picture_settings.model, "gemini-nano-banana-2.1");
        assert!(checked.lock().unwrap().is_empty());
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&ready());
        let asked = ("gemini-nano-banana-2.1".into(), SECRET.into());
        assert_eq!(*checked.lock().unwrap(), [asked]);
        // It says nothing of another model.
        w.choose_last("gemini-nano-banana-2.1", "gemini-nano-banana-3");
        assert!(!w.has(&ready()));
    }

    #[test]
    fn what_is_sent_billed_and_marked_is_said() {
        let (mut w, _) = window("said", None, Ok(()));
        for text in [
            "description is sent to Google",
            "the picture to change",
            "Google bills it to your account",
            "invisible watermark",
            "your rights to what you print",
            "makes no picture: it is free",
        ] {
            assert_eq!(count(&mut w, text), 1, "{text}");
        }
    }

    #[test]
    fn what_is_said_is_of_the_service_chosen() {
        let (mut w, checked) = window("openai", Some(Provider::OpenAi), Ok(()));
        w.choose_last("Google", "OpenAI");
        assert_eq!(w.app.picture_settings.service, Some(Service::OpenAi));
        for text in [
            "description is sent to OpenAI",
            "OpenAI bills it to your account",
            "your rights to what you print",
        ] {
            assert_eq!(count(&mut w, text), 1, "{text}");
        }
        assert_eq!(count(&mut w, "watermark"), 0);
        assert_eq!(count(&mut w, "Google"), 0);
        // With the key of the assistant's OpenAI.
        w.key("openai", SECRET);
        w.until(tr!("ASSISTANT_KEY_OF_THE_ASSISTANT"));
        w.choose_last("gpt-image-2.6-sunburst", "gpt-image-2.6-flare");
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&tr!("ASSISTANT_PICTURES_READY", name = "OpenAI"));
        let asked = ("gpt-image-2.6-flare".into(), SECRET.into());
        assert_eq!(*checked.lock().unwrap(), [asked]);
    }

    #[test]
    fn a_key_typed_for_gemini_serves_for_pictures() {
        let (mut w, checked) = window("gemini", Some(Provider::Gemini), Ok(()));
        w.type_key(tr!("ASSISTANT_KEY_HINT"), SECRET);
        w.click(tr!("SAVE"));
        w.until(tr!("ASSISTANT_KEY_OF_THE_ASSISTANT"));
        assert_eq!(count(&mut w, tr!("ASSISTANT_KEY_REPLACE_HINT")), 2);
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&ready());
        assert_eq!(checked.lock().unwrap()[0].1, SECRET);
        assert!(!w.key_in_egui());
    }

    /// Typed there and saved by Test.
    #[test]
    fn a_key_typed_for_pictures_serves_for_gemini() {
        let (mut w, checked) = window("back", Some(Provider::Gemini), Ok(()));
        w.until_key_known();
        w.click_last(tr!("ASSISTANT_KEY_HINT"));
        w.input(vec![egui::Event::Paste(SECRET.into())]);
        assert_eq!(count(&mut w, SECRET), 0, "hidden");
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&ready());
        assert_eq!(checked.lock().unwrap()[0].1, SECRET);
        assert_eq!(count(&mut w, tr!("ASSISTANT_KEY_REPLACE_HINT")), 2);
        assert_eq!(w.saved(Provider::Gemini).as_deref(), Some(SECRET));
        assert_eq!(w.setup().pictures.typed, "");
        assert!(!w.key_in_egui());
    }

    #[test]
    fn removing_the_key_says_both_stop() {
        let both = "stops both the assistant and pictures";
        for last in [false, true] {
            let (mut w, _) = window("remove", Some(Provider::Gemini), Ok(()));
            w.key(GEMINI, SECRET);
            w.until(tr!("ASSISTANT_KEY_OF_THE_ASSISTANT"));
            assert_eq!(count(&mut w, both), 2, "said in both parts");
            // Also of one that can't be read.
            let locked = Err("locked".to_owned());
            w.setup().keys.set_found(GEMINI, locked);
            assert_eq!(count(&mut w, both), 2);
            // On a line of its own: an error may end without a period.
            assert!(w.has("locked") && w.has(tr!("ASSISTANT_KEY_ALSO_FOR_PICTURES")));
            match last {
                false => w.click(tr!("REMOVE_ASSISTANT_KEY")),
                true => w.click_last(tr!("REMOVE_ASSISTANT_KEY")),
            }
            w.until_key_known();
            assert_eq!(count(&mut w, tr!("ASSISTANT_KEY_HINT")), 2);
            assert_eq!(count(&mut w, both), 0);
            assert_eq!(w.saved(Provider::Gemini), None);
        }
        // Another key than the assistant's stops only pictures.
        let (mut w, _) = window("remove-other", Some(Provider::OpenAi), Ok(()));
        w.key(GEMINI, SECRET);
        w.until(tr!("ASSISTANT_KEY_IN_FILE"));
        assert_eq!(count(&mut w, both), 0);
    }

    #[test]
    fn the_two_parts_have_their_keys_at_the_same_time() {
        let (mut w, checked) = window("both", Some(Provider::OpenAi), Ok(()));
        w.until_key_known();
        // Gemini's is read after it, its field disabled until then.
        w.until_found(GEMINI);
        // Both typed before either is saved.
        w.click(tr!("ASSISTANT_KEY_HINT"));
        w.input(vec![egui::Event::Paste("for-openai".into())]);
        w.click_last(tr!("ASSISTANT_KEY_HINT"));
        w.input(vec![egui::Event::Paste(SECRET.into())]);
        w.click(tr!("SAVE"));
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&ready());
        assert_eq!(checked.lock().unwrap()[0].1, SECRET);
        assert_eq!(count(&mut w, tr!("ASSISTANT_KEY_REPLACE_HINT")), 2);
        assert_eq!(w.saved(Provider::OpenAi).as_deref(), Some("for-openai"));
        assert_eq!(w.saved(Provider::Gemini).as_deref(), Some(SECRET));
    }

    /// Reading it can ask the user to unlock the system's store.
    #[test]
    fn a_key_that_both_use_is_read_once() {
        let (mut w, _) = window("once", Some(Provider::Gemini), Ok(()));
        w.until_key_known();
        assert_eq!(w.setup().keys.asked(GEMINI), Some(1));
        drop(w);
        let (mut w, _) = window("each", Some(Provider::OpenAi), Ok(()));
        w.until_key_known();
        assert_eq!(w.setup().keys.asked("openai"), Some(1));
        assert_eq!(w.setup().keys.asked(GEMINI), Some(2));
    }

    #[test]
    fn a_test_doesnt_count_for_another_key() {
        let (mut w, _) = window("other-key", Some(Provider::Gemini), Ok(()));
        w.key(GEMINI, SECRET);
        w.until_key_known();
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(&ready());
        // Replaced in the assistant's part.
        w.click(tr!("ASSISTANT_KEY_REPLACE_HINT"));
        w.input(vec![egui::Event::Paste("another".into())]);
        assert!(w.has(&ready()));
        w.click(tr!("SAVE"));
        assert!(!w.has(&ready()));
        // And the assistant's test, with the key removed in the pictures' part.
        w.until_key_known();
        w.setup().show_tested();
        assert!(w.has(tr!("ASSISTANT_CONNECTED")));
        w.click_last(tr!("REMOVE_ASSISTANT_KEY"));
        assert!(!w.has(tr!("ASSISTANT_CONNECTED")));
    }

    #[test]
    fn what_test_found_wrong_is_said() {
        let (mut w, checked) = window("wrong", None, Err(Failure::NoModel));
        w.click_last(tr!("TEST_ASSISTANT"));
        // No key: nothing is sent.
        w.until(tr!("ASSISTANT_FAILED_KEY"));
        assert!(checked.lock().unwrap().is_empty());
        w.key(GEMINI, SECRET);
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_FAILED_NO_MODEL"));
        assert!(!w.has(&ready()));
    }

    /// A key thread for the pictures' key that answers when told to.
    fn held_key(w: &mut Window) -> impl Fn(Found) + use<> {
        let (asked, received) = mpsc::channel();
        let (answer, done) = mpsc::channel();
        let work = KeyWork {
            asked,
            done,
            last: 1,
        };
        w.setup().keys.set_work(GEMINI, work);
        move |found| {
            // Kept alive until here: without it, asking again fails.
            let _ = &received;
            answer.send((1, GEMINI, found)).unwrap();
        }
    }

    #[test]
    fn test_clicked_while_the_key_is_read_waits_for_it() {
        let (mut w, checked) = window("reading", None, Ok(()));
        let answer = held_key(&mut w);
        let keys = w.app.assistant_keys.clone().unwrap();
        keys.set(GEMINI, SECRET).unwrap();
        w.click_last(tr!("TEST_ASSISTANT"));
        assert!(w.has(tr!("ASSISTANT_PICTURES_TESTING")));
        assert!(checked.lock().unwrap().is_empty());
        let place = Place::File;
        let server = None;
        answer(Ok(Some(Stored { place, server })));
        w.until(&ready());
        assert_eq!(checked.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_key_that_cant_be_read_is_said_and_nothing_is_tested() {
        // While it is read.
        let (mut w, checked) = window("locked", None, Ok(()));
        let answer = held_key(&mut w);
        w.click_last(tr!("TEST_ASSISTANT"));
        answer(Err("locked".into()));
        w.until("locked");
        assert!(w.has(tr!("TEST_ASSISTANT")) && !w.has(&ready()));
        let setup = &w.setup().pictures;
        assert!(setup.testing.is_none() && setup.tested.is_none(), "no test");
        assert!(checked.lock().unwrap().is_empty());
        // It holds the settings' lock, which the next one takes.
        drop(w);

        // Already known to be unreadable: Test tries again, and says why it failed.
        let (mut w, checked) = window("unreadable", None, Ok(()));
        let keys = w.app.assistant_keys.clone().unwrap();
        keys.set(GEMINI, SECRET).unwrap();
        // A folder where the file was: reading it fails.
        let file = w.keys_file();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        w.until_found(GEMINI);
        let why = w.setup().keys.found(GEMINI).cloned().unwrap().unwrap_err();
        w.click_last(tr!("TEST_ASSISTANT"));
        let failed = Failure::Other(why).text();
        w.until(&failed);
        assert!(checked.lock().unwrap().is_empty() && !w.has(&ready()));
    }

    #[test]
    fn a_stopped_test_is_ignored() {
        let (mut w, _) = window("stop", None, Ok(()));
        w.key(GEMINI, SECRET);
        let (free, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        w.setup().pictures.check = Arc::new(move |_, _, _, _| {
            let _ = held.lock().unwrap().recv();
            Ok(())
        });
        w.click_last(tr!("TEST_ASSISTANT"));
        w.until(tr!("ASSISTANT_PICTURES_TESTING"));
        w.click_last(tr!("STOP_ASSISTANT_TEST"));
        free.send(()).ok();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(w.has(tr!("TEST_ASSISTANT")) && !w.has(&ready()));
    }

    #[test]
    fn a_key_typed_and_not_saved_goes_with_the_window() {
        let (mut w, _) = window("typed", None, Ok(()));
        w.until(tr!("ASSISTANT_KEY_HINT"));
        w.until_found(GEMINI);
        w.click(tr!("ASSISTANT_KEY_HINT"));
        w.input(vec![egui::Event::Paste(SECRET.into())]);
        w.draw();
        assert!(w.key_in_egui(), "the test sees it");
        // The first leaves the field.
        for _ in 0..2 {
            crate::app::testing::escape(&w.ctx, |ctx| w.app.preferences_window(ctx));
        }
        assert!(w.app.preferences.is_none() && !w.key_in_egui());
        assert_eq!(w.saved(Provider::Gemini), None);
    }

    /// The tab with all it can show for these, in a file.
    fn values(provider: Option<Provider>, service: Option<Service>) -> Values {
        let mut values = Values::new();
        values.tab = Tab::Assistant;
        values.assistant.choose(provider);
        values.pictures.choose(service);
        if service.is_some() {
            values.finding.folders = vec!["/home/someone/Pictures/Arcade".into()];
        }
        let setup = &mut values.assistant_setup;
        let pictures = service.map_or(GEMINI, Service::key_id);
        for key in provider.map(Provider::id).into_iter().chain([pictures]) {
            let place = Place::File;
            let stored = Stored {
                place,
                server: None,
            };
            setup.keys.set_found(key, Ok(Some(stored)));
        }
        setup.show_tested();
        setup.pictures.tested = Some(Ok(()));
        values
    }

    #[test]
    fn the_tab_stays_in_the_smallest_window() {
        for language in [i18n::Language::English, i18n::Language::French] {
            i18n::set(language);
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
            let mut widths = Vec::new();
            for tab in [Tab::General, Tab::Assistant] {
                let mut values = values(Some(Provider::Gemini), Some(Service::Google));
                values.tab = tab;
                let mut rect = egui::Rect::NOTHING;
                // Until the scroll bar has come in.
                for _ in 0..30 {
                    let input = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let mut out = ctx.run_ui(input, |ui| {
                        let modal = crate::app::dialog(ui.ctx(), "preferences");
                        let shown = modal.show(ui.ctx(), |ui| values.body(ui, &found()));
                        rect = shown.response.rect;
                    });
                    out.textures_delta.clear();
                }
                assert!(screen.contains_rect(rect), "{language:?} {tab:?}: {rect:?}");
                widths.push(rect.width());
            }
            assert_eq!(widths[0], widths[1], "{language:?}");
        }
        i18n::set(i18n::Language::English);
    }

    /// `PREFERENCES_PREVIEW=out.png cargo test pictures_preview -- --ignored` draws the tab in
    /// both themes, with and without a service, in English and French.
    #[test]
    #[ignore]
    fn pictures_preview() {
        let Ok(path) = std::env::var("PREFERENCES_PREVIEW") else {
            return;
        };
        for (language, code) in [
            (i18n::Language::English, "en"),
            (i18n::Language::French, "fr"),
        ] {
            i18n::set(language);
            for (name, provider, service, height) in [
                ("none", None, None, 600.0),
                (
                    "shared",
                    Some(Provider::Gemini),
                    Some(Service::Google),
                    1250.0,
                ),
                ("own", Some(Provider::Claude), Some(Service::Google), 1250.0),
                (
                    "openai",
                    Some(Provider::OpenAi),
                    Some(Service::OpenAi),
                    1250.0,
                ),
                (
                    "small",
                    Some(Provider::Gemini),
                    Some(Service::Google),
                    600.0,
                ),
            ] {
                let path = path.replace(".png", &format!("-pictures-{name}-{code}.png"));
                let values = std::cell::RefCell::new(values(provider, service));
                crate::ui::preview::render(&path, egui::vec2(900.0, height), |ui| {
                    crate::app::dialog(ui.ctx(), "preferences").show(ui.ctx(), |ui| {
                        values.borrow_mut().body(ui, &found());
                    });
                });
            }
        }
        i18n::set(i18n::Language::English);
    }
}
