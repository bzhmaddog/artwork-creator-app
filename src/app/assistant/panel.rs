//! The Assistant panel's side of the app: what it shows (see [crate::ui::assistant]), and what
//! its buttons do.

use super::*;
use crate::ui::assistant::{Action, View, show};

impl ArtworkApp {
    /// The Assistant panel's contents.
    pub(in crate::app) fn assistant_panel(&mut self, ui: &mut egui::Ui) {
        self.load_found_thumbnails(ui.ctx());
        let awaited = self
            .image_awaited()
            .map(|(shown, id)| (shown, id.to_owned()));
        let mut panel = std::mem::take(&mut self.assistant.panel);
        let settings = &self.assistant_settings;
        let sent = match settings.provider {
            None => Err(tr!("ASSISTANT_NOT_SET_UP")),
            Some(provider) => match preferences::what_is_sent(provider, settings) {
                // None are, until it is known.
                Some(sent) if !settings.images_tested && !settings.sees_images => {
                    Ok(format!("{sent} {}", tr!("ASSISTANT_PICTURES_UNTESTED")))
                }
                sent => sent.ok_or_else(|| tr!("ASSISTANT_BAD_ADDRESS")),
            },
        };
        let model = match settings.provider {
            Some(Provider::Claude) => settings.claude_model(),
            _ => &settings.model,
        };
        let view = View {
            entries: &self.assistant.entries,
            running: self.assistant_running(),
            changing: self.assistant_calls_waiting(),
            awaiting: self.assistant_awaits_answer(),
            adding: self.pictures.is_adding(),
            image_awaited: awaited.as_ref().map(|(shown, id)| (*shown, id.as_str())),
            can_ask: self.can_ask(),
            settings_changing: self.settings_changing(),
            project_free: self.project_free(),
            suggests_new: self.assistant.suggests_new(),
            no_tools: settings.no_tools,
            nearly_full: self.nearly_full(),
            sent,
            provider: settings.provider.map_or("", Provider::name),
            model,
            levels: settings.levels(),
            reasoning: settings.reasoning,
            tokens: self.assistant.tokens,
            doc: &self.doc,
            history: &self.history,
        };
        let card = match &mut self.assistant.state {
            State::Running(Running {
                card: Some(Card::Proposed(card)),
                ..
            }) => Some(&mut **card),
            _ => None,
        };
        let action = show(ui, &mut panel, &view, card);
        self.assistant.panel = panel;
        if let Some(action) = action {
            self.assistant_action(ui.ctx(), action);
        }
    }

    fn assistant_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Send if self.can_ask() => {
                let message = self.assistant.panel.take_message();
                self.ask(ctx, message.trim().to_owned());
            }
            Action::Stop => self.stop_assistant(),
            Action::New => {
                self.new_conversation();
                self.assistant.panel.focus = true;
            }
            Action::Undo if self.project_free() => self.undo(),
            Action::Select(id) if self.project_free() => self.selected = Some(id),
            Action::Reason(reasoning) => self.assistant_settings.reasoning = reasoning,
            Action::Preferences => {
                if self.assistant_awaits_answer() {
                    // The command is off during a request, and this one waits for the user.
                    self.open_preferences();
                } else {
                    self.run_command(ctx, Command::Preferences);
                }
                if let Some(preferences) = &mut self.preferences {
                    preferences.tab = preferences::Tab::Assistant;
                }
            }
            Action::Report => {
                let page = report::page(&self.assistant.settings);
                ctx.open_url(egui::OpenUrl::new_tab(page));
            }
            Action::Generate => self.generate_picture(ctx),
            Action::CancelPicture => self.cancel_picture(),
            Action::AddPicture(id) => self.add_picture(ctx, id),
            Action::UseFound { shown, at } => self.use_image(ctx, shown, at),
            Action::MoreFound(shown) => self.show_more_images(shown),
            Action::OpenPage(shown) => {
                if let Some(page) = self.page_of_image(shown) {
                    ctx.open_url(egui::OpenUrl::new_tab(page));
                }
            }
            Action::ReportPicture(id) => {
                if let Some(page) = self.picture_report(id) {
                    ctx.open_url(egui::OpenUrl::new_tab(page));
                }
            }
            Action::Send | Action::Undo | Action::Select(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture::tests::{Maker, changes, placed_unkept, png, proposes};
    use super::super::tests::*;
    use super::*;
    use crate::app::testing::{click, frame, settle};
    use crate::assistant::pictures::Service;
    use crate::ui::panels::{Side, Target};
    use serde_json::json;

    impl Window {
        /// Shows the panel with its shortcut, the box in hand.
        pub(in crate::app::assistant) fn show_panel(&mut self) {
            let shortcut = egui::Modifiers {
                ctrl: true,
                command: true,
                shift: true,
                ..Default::default()
            };
            self.input([key(egui::Key::A, shortcut)]);
            self.frames(4);
        }

        /// The texts drawn, and where.
        fn placed(&mut self) -> Vec<(String, egui::Rect)> {
            let app = &mut self.app;
            settle(&self.ctx, |ctx| Self::draw(app, ctx, false))
        }

        fn texts(&mut self) -> Vec<String> {
            self.placed().into_iter().map(|(text, _)| text).collect()
        }

        pub(in crate::app::assistant) fn has(&mut self, text: &str) -> bool {
            self.texts().iter().any(|t| t == text)
        }

        fn find(&mut self, text: &str) -> egui::Rect {
            let placed = self.placed();
            let found = placed.iter().find(|(t, _)| t == text);
            found
                .unwrap_or_else(|| panic!("{text:?} not in {placed:?}"))
                .1
        }

        pub(in crate::app::assistant) fn click(&mut self, text: &str) {
            let app = &mut self.app;
            click(&self.ctx, text, |ctx| Self::draw(app, ctx, false));
            self.frames(1);
        }

        /// Where the panel's own Stop is: the status bar, drawn before it, has another.
        fn panel_stop(&mut self) -> egui::Rect {
            let placed = self.placed();
            let mut stops = placed.iter().filter(|(t, _)| t == tr!("STOP_ASSISTANT"));
            stops.next().expect("the status bar's");
            stops.next().expect("the panel's").1
        }

        fn click_at(&mut self, pos: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.input([egui::Event::PointerMoved(pos), button(true), button(false)]);
            self.frames(1);
        }

        fn type_in(&mut self, text: &str) {
            self.input([egui::Event::Text(text.into())]);
        }

        fn enter(&mut self) {
            self.input([key(egui::Key::Enter, egui::Modifiers::NONE)]);
        }

        fn draft(&self) -> &str {
            &self.app.assistant.panel.draft
        }
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// An entry of a conversation, answered.
    fn said(asked: &str, answer: &str) -> Entry {
        Entry {
            asked: asked.into(),
            answer: answer.into(),
            ..Entry::default()
        }
    }

    #[test]
    fn the_shortcut_shows_it_with_the_box_in_hand() {
        let mut w = Window::new(vec![]);
        assert!(!w.has(tr!("ASSISTANT_SECTION")));
        w.show_panel();
        assert!(w.has(tr!("ASSISTANT_SECTION")) && w.has(tr!("ASK_ASSISTANT_HINT")));
        w.type_in("A title");
        assert_eq!(w.draft(), "A title");
    }

    #[test]
    fn enter_sends_and_shift_enter_makes_a_line() {
        let mut w = Window::new(vec![vec![says("Done.")]]);
        w.show_panel();
        // Nothing to send.
        w.enter();
        w.type_in(" ");
        w.enter();
        assert!(w.app.assistant.entries.is_empty());
        w.type_in("One");
        w.input([key(egui::Key::Enter, egui::Modifiers::SHIFT)]);
        w.type_in("two");
        assert_eq!(w.draft(), " One\ntwo");
        assert!(w.app.assistant.entries.is_empty());
        w.enter();
        assert_eq!(w.last().asked, "One\ntwo");
        assert_eq!(w.draft(), "");
        w.until(|app| !app.assistant_running());
        assert!(w.has("One\ntwo") && w.has("Done."));
        // Still in hand for the next one.
        w.type_in("Three");
        assert_eq!(w.draft(), "Three");
    }

    #[test]
    fn the_enter_of_a_word_being_composed_sends_nothing() {
        let mut w = Window::new(vec![]);
        w.show_panel();
        w.type_in("Neon");
        let commit = egui::Event::Ime(egui::ImeEvent::Commit("街".into()));
        let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
        let app = &mut w.app;
        frame(&w.ctx, vec![commit, enter], |ctx| {
            Window::draw(app, ctx, false)
        });
        w.frames(1);
        assert!(w.app.assistant.entries.is_empty() && !w.draft().is_empty());
    }

    #[test]
    fn send_becomes_stop() {
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        w.show_panel();
        w.type_in("A square");
        w.click(tr!("SEND_TO_ASSISTANT"));
        assert!(w.app.assistant_running());
        w.until(|app| !app.doc.layers.is_empty());
        assert!(!w.has(tr!("SEND_TO_ASSISTANT")));
        // The next message can be typed, not sent.
        w.app.show_assistant = true;
        w.frames(2);
        w.type_in("Then a circle");
        w.enter();
        assert_eq!(w.app.assistant.entries.len(), 1);
        let stop = w.panel_stop().center();
        w.click_at(stop);
        assert!(!w.app.assistant_running());
        assert_eq!(w.draft(), "Then a circle");
        assert!(w.has(tr!("ASSISTANT_STOPPED")) && w.has(tr!("SEND_TO_ASSISTANT")));
    }

    #[test]
    fn a_change_selects_its_layer() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000"), square("#00ff00")]),
            says("Done."),
        ]]);
        w.show_panel();
        w.request("Two squares");
        let first = w.app.doc.layers[0].id();
        let line = w.last().changes[0].0.clone();
        w.app.selected = None;
        assert!(!w.has(&line), "folded");
        let count = tr_n!("ASSISTANT_CHANGES", 2);
        w.click(&count);
        w.click(&line);
        assert_eq!(w.app.selected, Some(first));
        // Deleted since: nothing to select.
        w.app.doc.layers.remove(0);
        w.app.selected = None;
        w.click(&line);
        assert_eq!(w.app.selected, None);
        w.click(&count);
        assert!(!w.has(&line), "folded again");
    }

    #[test]
    fn undo_shows_while_the_request_is_the_last_step() {
        let mut w = Window::new(vec![vec![
            uses(&[square("#ff0000")]),
            says("One."),
            says("Nothing to do."),
        ]]);
        w.show_panel();
        w.request("A square");
        assert!(w.has(tr!("UNDO")));
        // One that changes nothing leaves it.
        w.request("And?");
        assert!(w.has(tr!("UNDO")));
        let background = w.app.doc.background;
        w.app.doc.background = [1, 2, 3];
        // Even before it is recorded, the box being in hand.
        w.app.show_assistant = true;
        w.frames(3);
        assert!(!w.has(tr!("UNDO")));
        w.app.doc.background = background;
        w.frames(3);
        w.click(tr!("UNDO"));
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
        assert!(!w.has(tr!("UNDO")));
        w.app.redo();
        assert!(w.has(tr!("UNDO")));
    }

    #[test]
    fn what_it_made_can_be_reported_once_it_has_ended() {
        let mut w = Window::new(vec![vec![says("Hello."), waits()]]);
        w.show_panel();
        assert!(!w.has(tr!("REPORT_ASSISTANT_CONTENT")));
        w.request("Say hello");
        assert_eq!(count(&mut w, tr!("REPORT_ASSISTANT_CONTENT")), 1);
        // Not while it runs, nor where it made nothing.
        w.ask("And again");
        w.frames(2);
        assert_eq!(count(&mut w, tr!("REPORT_ASSISTANT_CONTENT")), 1);
        w.app.stop_assistant();
        w.frames(2);
        assert_eq!(count(&mut w, tr!("REPORT_ASSISTANT_CONTENT")), 1);
        // It opens the page where the user writes it.
        let ctx = w.ctx.clone();
        w.app.assistant_action(&ctx, Action::Report);
        let opened = ctx.output(|o| o.commands.clone());
        let page = opened.iter().find_map(|c| match c {
            egui::OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        });
        let page = page.expect("a page");
        assert!(page.starts_with(crate::app::assistant::report::NEW_ISSUE));
        assert!(!page.contains("hello"), "nothing of the conversation");
    }

    /// How many times `text` is drawn.
    fn count(w: &mut Window, text: &str) -> usize {
        w.texts().iter().filter(|t| *t == text).count()
    }

    #[test]
    fn undo_is_the_last_request_s_alone_when_the_artwork_comes_back_to_the_same() {
        let paint = |color: &str| {
            let page = json!({"background": {"color": color}});
            uses(&[("set_page", page)])
        };
        let mut w = Window::new(vec![vec![
            paint("#ff0000"),
            says("Red."),
            paint("#0000ff"),
            says("Blue."),
            paint("#ff0000"),
            says("Red again."),
        ]]);
        w.show_panel();
        let undo = tr!("UNDO");
        for asked in ["One", "Two", "Three"] {
            w.request(asked);
            assert_eq!(count(&mut w, undo), 1, "{asked}");
        }
        assert!(w.has("One"), "in sight");
        assert!(w.find(undo).top() > w.find("Three").top());
        // The one before has it once the last is undone, and gives it back when it is redone.
        w.click(undo);
        assert_eq!(w.app.doc.background, [0, 0, 255]);
        assert_eq!(count(&mut w, undo), 1);
        let at = w.find(undo).top();
        assert!(w.find("Two").top() < at && at < w.find("Three").top());
        w.app.redo();
        assert_eq!(count(&mut w, undo), 1);
        assert!(w.find(undo).top() > w.find("Three").top());
        // Changed by hand, and back by hand: two more steps.
        for background in [[1, 2, 3], [255, 0, 0]] {
            w.app.doc.background = background;
            w.app.history.update(&w.app.doc, true);
            assert_eq!(count(&mut w, undo), 0);
        }
        w.app.undo();
        w.app.undo();
        assert_eq!(count(&mut w, undo), 1);
    }

    #[test]
    fn stop_stays_whatever_is_chosen_meanwhile() {
        let mut w = Window::new(vec![vec![waits()]]);
        w.show_panel();
        w.ask("Hello");
        w.app.assistant_settings.provider = Some(Provider::Other);
        w.app.assistant_settings.address = "http://example.com/v1".into();
        w.frames(3);
        assert!(w.has("Hello") && w.app.assistant_running());
        let stop = w.panel_stop().center();
        w.click_at(stop);
        assert!(!w.app.assistant_running());
        assert!(!w.has(tr!("STOP_ASSISTANT")) && w.has(tr!("MENU_PREFERENCES")));
    }

    #[test]
    fn the_status_bar_stops_a_request_with_the_panel_hidden() {
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        assert!(!w.has(tr!("ASSISTANT_WORKING")));
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty() && !app.assistant_calls_waiting());
        assert!(!w.has(tr!("ASSISTANT_SECTION")) && w.has(tr!("ASSISTANT_WORKING")));
        w.click(tr!("STOP_ASSISTANT"));
        assert!(!w.app.assistant_running() && !w.has(tr!("ASSISTANT_WORKING")));
        // What was done stays, as one step.
        assert_eq!(w.last().problem, Some(Failure::Stopped));
        assert_eq!(w.last().step, Some(w.app.history.step()));
        w.app.undo();
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
    }

    /// Nothing new is sent with None: what was done before stays, as one step.
    #[test]
    fn choosing_none_ends_the_request() {
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        w.ask("A square");
        w.until(|app| !app.doc.layers.is_empty() && !app.assistant_calls_waiting());
        open_preferences(&mut w);
        w.app.assistant_settings.provider = None;
        w.frames(2);
        assert!(!w.app.assistant_running());
        assert_eq!(w.last().problem, Some(Failure::Stopped));
        assert_eq!(w.last().step, Some(w.app.history.step()));
        w.app.undo();
        assert!(w.app.doc.layers.is_empty() && !w.app.history.can_undo());
    }

    #[test]
    fn removing_the_key_in_use_ends_the_request() {
        let dir = std::env::temp_dir().join(format!("assistant-key-{}", std::process::id()));
        // Gemini's is removed in the pictures' part, which uses it too.
        for (used, shown, ends) in [
            (Provider::OpenAi, Provider::OpenAi, true),
            (Provider::Mistral, Provider::OpenAi, false),
            (Provider::Gemini, Provider::Ollama, true),
        ] {
            // A file for each: the key removed from the first goes on a thread of its own.
            let keys = Store::file(dir.join(used.id()).join("keys.json"));
            for provider in [Provider::OpenAi, Provider::Mistral, Provider::Gemini] {
                keys.set(provider.id(), "sk-fake").unwrap();
            }
            let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
            if used == Provider::Gemini {
                w.app.picture_settings.choose(Some(Service::Google));
            }
            w.app.assistant_keys = Some(Arc::new(keys));
            w.app.assistant_settings.provider = Some(used);
            w.ask("A square");
            w.until(|app| !app.doc.layers.is_empty() && !app.assistant_calls_waiting());
            open_preferences(&mut w);
            // Another one's, looked at meanwhile, is not in use.
            w.app.assistant_settings.provider = Some(shown);
            let end = Instant::now() + Duration::from_secs(20);
            while !w.has(tr!("REMOVE_ASSISTANT_KEY")) {
                assert!(Instant::now() < end, "no key");
                std::thread::sleep(Duration::from_millis(1));
            }
            w.click(tr!("REMOVE_ASSISTANT_KEY"));
            assert_eq!(w.app.assistant_running(), !ends, "{used:?}");
            assert_eq!(w.app.doc.layers.len(), 1);
            w.app.stop_assistant();
            assert_eq!(w.last().step, Some(w.app.history.step()));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn settings_chosen_during_a_request_count_as_soon_as_it_ends() {
        let (free, step) = held(says("One."));
        let mut w = Window::new(vec![vec![step]]);
        w.ask("Hello");
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        w.frames(2);
        assert!(w.app.assistant_running());
        free.send(()).unwrap();
        w.until(|app| !app.assistant_running());
        assert!(w.app.assistant.entries.is_empty(), "in the same frame");
    }

    #[test]
    fn a_model_that_cant_use_tools_is_not_asked() {
        let mut w = Window::new(vec![]);
        w.show_panel();
        w.type_in("A title");
        assert!(!w.has(tr!("ASSISTANT_WITHOUT_TOOLS")));
        w.app.assistant_settings.no_tools = true;
        assert!(w.has(tr!("ASSISTANT_WITHOUT_TOOLS")));
        w.enter();
        w.click(tr!("SEND_TO_ASSISTANT"));
        assert!(w.app.assistant.entries.is_empty() && !w.app.can_ask());
        assert_eq!(w.draft(), "A title");
        w.click(tr!("MENU_PREFERENCES"));
        assert!(w.app.preferences.is_some());
    }

    #[test]
    fn a_long_conversation_is_told_of_before_its_limit() {
        let notice = tr!("ASSISTANT_NEARLY_FULL");
        let refuses = ends("", End::Refused);
        let mut w = Window::new(vec![vec![says("One."), refuses, says("Two.")]]);
        w.show_panel();
        // Each answer reports 10 tokens.
        w.app.assistant_settings.context = Some(12);
        assert!(!w.has(notice));
        w.request("Hello");
        assert!(w.has(notice));
        w.app.assistant_settings.context = Some(13);
        assert!(!w.has(notice), "under 80%");
        w.app.assistant_settings.context = None;
        assert!(!w.has(notice), "not known");
        w.app.assistant_settings.context = Some(12);
        // More can be asked all the same.
        w.request("Bad");
        w.request("Again");
        assert_eq!(w.last().answer, "Two.");
        assert!(w.has(notice));
        w.click(tr!("NEW_ASSISTANT_CONVERSATION"));
        assert!(w.app.assistant.entries.is_empty() && !w.has(notice));
    }

    #[test]
    fn another_provider_is_told_of_before_anything_is_sent() {
        let mut w = Window::new(vec![vec![says("One."), says("Two.")]]);
        w.show_panel();
        w.request("Hello");
        // Testing a model that sees nothing changes nothing of what is sent.
        w.app.assistant_settings.images_tested = true;
        w.request("Again");
        assert_eq!(w.app.assistant.entries.len(), 2);
        w.app.assistant.panel.draft = "Kept".into();
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        assert!(w.texts().iter().any(|t| t.contains("sent to OpenAI")));
        assert!(!w.has("Hello") && w.app.assistant.entries.is_empty());
        assert_eq!(w.draft(), "Kept");
    }

    /// Opens Preferences on the assistant's tab.
    fn open_preferences(w: &mut Window) {
        w.app.open_preferences();
        w.app.preferences.as_mut().unwrap().tab = preferences::Tab::Assistant;
        w.frames(3);
    }

    /// Closes Preferences as Esc does; the first may only leave a field.
    fn close_preferences(w: &mut Window) {
        for _ in 0..3 {
            if w.app.preferences.is_some() {
                w.input([key(egui::Key::Escape, egui::Modifiers::NONE)]);
            }
        }
        assert!(w.app.preferences.is_none());
        w.frames(4);
    }

    fn is_open(w: &Window) -> bool {
        w.app.panels.is_open(PanelId::Assistant)
    }

    /// An app whose assistant isn't set up.
    fn not_set_up() -> Window {
        let mut w = Window::new(vec![]);
        w.app.assistant_settings = Settings::default();
        w
    }

    fn set_up(w: &mut Window, provider: Provider) {
        w.app.assistant_settings.provider = Some(provider);
        w.app.assistant_settings.model = "a-model".into();
    }

    #[test]
    fn it_opens_once_preferences_has_set_it_up() {
        let mut w = not_set_up();
        // Nothing set up, or only a part.
        open_preferences(&mut w);
        close_preferences(&mut w);
        assert!(!is_open(&w));
        open_preferences(&mut w);
        w.app.assistant_settings.provider = Some(Provider::Ollama);
        close_preferences(&mut w);
        assert!(!is_open(&w), "no model");
        open_preferences(&mut w);
        set_up(&mut w, Provider::Ollama);
        w.frames(3);
        assert!(!is_open(&w), "still in Preferences");
        close_preferences(&mut w);
        assert!(is_open(&w) && w.has(tr!("ASK_ASSISTANT_HINT")));
        w.type_in("A title");
        assert_eq!(w.draft(), "A title");
        // It worked already: hidden since, it stays so.
        w.app.panels.set_open(PanelId::Assistant, false);
        open_preferences(&mut w);
        set_up(&mut w, Provider::LmStudio);
        close_preferences(&mut w);
        assert!(!is_open(&w));
    }

    #[test]
    fn a_model_or_an_address_that_cant_work_opens_nothing() {
        let mut w = not_set_up();
        open_preferences(&mut w);
        set_up(&mut w, Provider::Other);
        w.app.assistant_settings.address = "http://example.com/v1".into();
        close_preferences(&mut w);
        assert!(!is_open(&w));
        open_preferences(&mut w);
        set_up(&mut w, Provider::Ollama);
        w.app.assistant_settings.address.clear();
        w.app.assistant_settings.no_tools = true;
        close_preferences(&mut w);
        assert!(!is_open(&w));
        // One that can use tools, then.
        open_preferences(&mut w);
        w.app.assistant_settings.no_tools = false;
        close_preferences(&mut w);
        assert!(is_open(&w));
    }

    #[test]
    fn a_key_counts_in_what_preferences_has_set_up() {
        let dir = std::env::temp_dir().join(format!("assistant-ready-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let keys = Arc::new(Store::file(dir.join("keys.json")));
        let mut w = not_set_up();
        w.app.assistant_keys = Some(keys.clone());
        let hint = tr!("ASSISTANT_KEY_HINT");
        let shows = |w: &mut Window, text: &str| {
            let end = Instant::now() + Duration::from_secs(20);
            while !w.has(text) {
                assert!(Instant::now() < end, "no {text}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // The hint shows before the field takes a key.
        let known = |w: &mut Window| {
            shows(w, hint);
            w.until(|app| app.assistant_key_known());
            w.frames(1);
        };
        // Without its key, it can't be used.
        open_preferences(&mut w);
        set_up(&mut w, Provider::OpenAi);
        known(&mut w);
        close_preferences(&mut w);
        std::thread::sleep(Duration::from_millis(50));
        w.frames(3);
        assert!(!is_open(&w));
        // Given now, and closed at once, before it may be saved.
        open_preferences(&mut w);
        known(&mut w);
        w.click(hint);
        w.input([egui::Event::Paste("sk-fake".into())]);
        w.enter();
        close_preferences(&mut w);
        w.until(|app| app.panels.is_open(PanelId::Assistant));
        assert!(keys.get("openai").unwrap().is_some());
        w.frames(3);
        w.app.panels.set_open(PanelId::Assistant, false);
        // Looked at, or another that works chosen: it had its key.
        keys.set("mistral", "sk-fake").unwrap();
        for provider in [Provider::OpenAi, Provider::Mistral] {
            open_preferences(&mut w);
            shows(&mut w, tr!("REMOVE_ASSISTANT_KEY"));
            set_up(&mut w, provider);
            w.frames(3);
            shows(&mut w, tr!("REMOVE_ASSISTANT_KEY"));
            close_preferences(&mut w);
            std::thread::sleep(Duration::from_millis(50));
            w.frames(3);
            assert!(!is_open(&w), "{provider:?}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn it_opens_late_without_taking_the_keyboard_from_a_field() {
        let mut w = Window::new(vec![]);
        let field = egui::Id::unique("elsewhere");
        let mut typed = String::new();
        let mut show = |w: &mut Window, events| {
            let app = &mut w.app;
            frame(&w.ctx, events, |ctx| {
                egui::Area::new(egui::Id::unique("other")).show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut typed).id(field));
                });
                Window::draw(app, ctx, false);
            });
        };
        show(&mut w, vec![]);
        w.ctx.memory_mut(|m| m.request_focus(field));
        show(&mut w, vec![]);
        // The key store has answered.
        w.app.assistant_ready = true;
        for _ in 0..4 {
            show(&mut w, vec![]);
        }
        assert!(is_open(&w));
        show(&mut w, vec![egui::Event::Text("A title".into())]);
        assert_eq!(w.draft(), "");
        assert_eq!(typed, "A title");
    }

    #[test]
    fn closed_with_the_keyboard_preferences_gives_it_to_the_panel() {
        let mut w = not_set_up();
        open_preferences(&mut w);
        set_up(&mut w, Provider::Ollama);
        // The cross, at the end of the title's row.
        let title = w.find(tr!("PREFERENCES_TITLE"));
        let on_close = |w: &Window| {
            let focused = w.ctx.memory(|m| m.focused());
            let button = focused.and_then(|id| w.ctx.read_response(id));
            button.is_some_and(|r| r.rect.y_range().contains(title.center().y))
        };
        for _ in 0..200 {
            if !on_close(&w) {
                w.input([key(egui::Key::Tab, egui::Modifiers::NONE)]);
                w.frames(1);
            }
        }
        assert!(on_close(&w));
        w.enter();
        assert!(w.app.preferences.is_none());
        w.frames(4);
        assert!(is_open(&w));
        w.type_in("A title");
        assert_eq!(w.draft(), "A title");
    }

    #[test]
    fn set_up_where_it_has_no_place_it_opens_once_back_to_the_artwork() {
        let mut w = not_set_up();
        w.app
            .start_template_editing(None, None, None, Document::default());
        open_preferences(&mut w);
        set_up(&mut w, Provider::Ollama);
        close_preferences(&mut w);
        assert!(!is_open(&w));
        w.app.editing = None;
        w.frames(4);
        assert!(is_open(&w) && w.has(tr!("ASK_ASSISTANT_HINT")));
        // Not when it was given up meanwhile. And so on the start screen.
        for gives_up in [true, false] {
            let mut w = not_set_up();
            w.app.no_project = true;
            open_preferences(&mut w);
            set_up(&mut w, Provider::Ollama);
            close_preferences(&mut w);
            assert!(!is_open(&w));
            if gives_up {
                open_preferences(&mut w);
                w.app.assistant_settings.provider = None;
                close_preferences(&mut w);
            }
            w.app.no_project = false;
            w.frames(4);
            assert_eq!(is_open(&w), !gives_up);
        }
    }

    #[test]
    fn set_up_before_the_shortcuts_it_waits_for_their_window() {
        let mut w = not_set_up();
        w.app.open_preferences();
        set_up(&mut w, Provider::Ollama);
        w.click(tr!("CHANGE_KEYBOARD_SHORTCUTS"));
        w.frames(3);
        assert!(w.app.shortcuts_editor.is_some() && !is_open(&w));
        w.app.shortcuts_editor = None;
        w.frames(3);
        assert!(is_open(&w));
    }

    #[test]
    fn a_model_that_passed_test_leads_to_the_panel() {
        use crate::assistant::testing::{answers, calls, server};
        let open = tr!("OPEN_ASSISTANT");
        let passes = || {
            let number = calls("set_number", &json!({"number": 7}));
            server(vec![number, answers("Red")]).0
        };
        let tested = |w: &mut Window, address: String, says: &str| {
            open_preferences(w);
            w.app.assistant_settings.address = address;
            assert!(!w.has(open), "not tested");
            w.click(tr!("TEST_ASSISTANT"));
            let end = Instant::now() + Duration::from_secs(20);
            while !w.has(says) {
                assert!(Instant::now() < end, "no {says}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let mut w = Window::new(vec![]);
        w.app.assistant_settings.provider = Some(Provider::LmStudio);
        // One without tools can't work.
        let (address, _requests) = server(vec![answers("I can't.")]);
        tested(&mut w, address, tr!("ASSISTANT_NO_TOOLS"));
        assert!(!w.has(open));
        close_preferences(&mut w);
        tested(&mut w, passes(), tr!("ASSISTANT_USES_TOOLS"));
        w.app.panels.set_open(PanelId::Assistant, false);
        w.click(open);
        assert!(w.app.preferences.is_none());
        w.frames(4);
        assert!(is_open(&w));
        w.type_in("A title");
        assert_eq!(w.draft(), "A title");
        close_preferences(&mut w);
        w.app
            .start_template_editing(None, None, None, Document::default());
        tested(&mut w, passes(), tr!("ASSISTANT_USES_TOOLS"));
        assert!(!w.has(open), "in the template editor");
    }

    #[test]
    fn a_letter_typed_and_removed_in_preferences_keeps_the_conversation() {
        let mut w = Window::new(vec![vec![says("One."), says("Two.")]]);
        w.show_panel();
        w.request("Hello");
        w.app.assistant_settings.no_tools = true;
        w.app.assistant_settings.context = Some(50_000);
        let before = w.app.assistant_settings.clone();
        open_preferences(&mut w);
        // The field's, larger than the one under the panel's box.
        let placed = w.placed();
        let model = (placed.iter().filter(|(t, _)| t == "a-model"))
            .max_by(|a, b| a.1.height().total_cmp(&b.1.height()));
        let pos = model.unwrap().1.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        w.input([egui::Event::PointerMoved(pos), button(true), button(false)]);
        w.input([key(egui::Key::End, egui::Modifiers::NONE)]);
        w.type_in("x");
        w.frames(5);
        assert_eq!(w.app.assistant_settings.model, "a-modelx");
        assert_eq!(w.app.assistant.entries.len(), 1);
        w.input([key(egui::Key::Backspace, egui::Modifiers::NONE)]);
        w.frames(5);
        assert_eq!(w.app.assistant_settings, before, "what is known of it too");
        w.app.assistant_settings.no_tools = false;
        w.app.preferences = None;
        w.frames(5);
        w.request("Again");
        assert_eq!(w.app.assistant.entries.len(), 2);
        assert_eq!(w.last().answer, "Two.");
    }

    #[test]
    fn other_settings_start_another_conversation_once_preferences_closes() {
        let mut w = Window::new(vec![vec![says("One.")], vec![says("Two.")]]);
        w.show_panel();
        w.request("Hello");
        open_preferences(&mut w);
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        w.frames(5);
        assert_eq!(w.app.assistant.entries.len(), 1);
        w.app.preferences = None;
        assert!(w.texts().iter().any(|t| t.contains("sent to OpenAI")));
        assert!(w.app.assistant.entries.is_empty());
        w.request("Hello");
        assert_eq!(w.last().answer, "Two.");
    }

    #[test]
    fn its_own_window_sends_nothing_to_another_provider_while_preferences_is_open() {
        let mut w = Window::new(vec![vec![says("One."), waits()], vec![says("Two.")]]);
        let window = own_windows(&w.ctx);
        w.show_panel();
        w.app.panels.move_to(PanelId::Assistant, Target::Window);
        w.app.show_assistant = true;
        w.frames(4);
        let drawn = || window.lock().unwrap().1.texts.clone();
        let shows = |text: &str| drawn().iter().any(|(t, _)| t.contains(text));
        let there = |w: &mut Window, event| {
            window.lock().unwrap().0 = vec![event];
            w.frames(1);
        };
        w.request("Hello");
        w.ask("Again");
        open_preferences(&mut w);
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        w.frames(3);
        // What runs can be stopped.
        let stop = drawn();
        let stop = stop.iter().find(|(t, _)| t == tr!("STOP_ASSISTANT"));
        let pos = stop.unwrap().1.center();
        there(&mut w, egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            let event = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            there(&mut w, event);
        }
        assert!(!w.app.assistant_running());
        // Nothing else is sent, and why is said.
        w.app.show_assistant = true;
        w.frames(3);
        let enter = || key(egui::Key::Enter, egui::Modifiers::NONE);
        there(&mut w, egui::Event::Text("More".into()));
        there(&mut w, enter());
        w.frames(2);
        assert_eq!((w.app.assistant.entries.len(), w.draft()), (2, "More"));
        assert!(!w.app.assistant_running());
        assert!(shows(tr!("ASSISTANT_SETTINGS_CHANGING")));
        w.app.preferences = None;
        w.frames(3);
        assert!(shows("sent to OpenAI") && !shows(tr!("ASSISTANT_SETTINGS_CHANGING")));
        assert!(w.app.assistant.entries.is_empty());
        there(&mut w, enter());
        w.until(|app| !app.assistant_running() && !app.assistant.entries.is_empty());
        assert_eq!((&*w.last().asked, &*w.last().answer), ("More", "Two."));
    }

    #[test]
    fn it_thinks_again_after_a_change() {
        let mut w = Window::new(vec![vec![uses(&[square("#ff0000")]), waits()]]);
        w.show_panel();
        w.ask("A square");
        assert!(w.has(tr!("ASSISTANT_THINKING")));
        w.until(|app| !app.doc.layers.is_empty() && !app.assistant_calls_waiting());
        let line = w.last().changes[0].0.clone();
        assert!(w.has(tr!("ASSISTANT_THINKING")) && !w.has(&line));
        w.app.stop_assistant();
    }

    #[test]
    fn an_input_method_that_was_dismissed_leaves_enter() {
        let mut w = Window::new(vec![vec![says("Done.")]]);
        w.show_panel();
        w.type_in("Neon");
        let dismissed = egui::Event::Ime(egui::ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        });
        let enter = key(egui::Key::Enter, egui::Modifiers::NONE);
        let app = &mut w.app;
        frame(&w.ctx, vec![dismissed, enter], |ctx| {
            Window::draw(app, ctx, false)
        });
        w.frames(1);
        assert_eq!(w.last().asked, "Neon");
    }

    #[test]
    fn each_failure_is_said_with_what_helps() {
        let other = "the server's words".to_owned();
        let settings = Some(tr!("MENU_PREFERENCES"));
        for (failure, button) in [
            (Failure::Key, settings),
            (Failure::NoModel, settings),
            (Failure::OldModel, settings),
            (Failure::TooLong, Some(tr!("NEW_ASSISTANT_CONVERSATION"))),
            (Failure::Credit, None),
            (Failure::TooMany, None),
            (Failure::TooManyOrNoBilling, None),
            (Failure::Network(other.clone()), None),
            (Failure::MaybeBilled(other.clone()), None),
            (Failure::LocalNotRunning, None),
            (Failure::Stopped, None),
            (Failure::Refused, None),
            (Failure::CutOff, None),
            (Failure::Rounds, None),
            (Failure::Rejected(other.clone()), None),
            (Failure::Other(other), None),
        ] {
            let text = failure.text();
            let mut w = Window::new(vec![vec![fails(failure)]]);
            w.show_panel();
            w.request("Hello");
            let texts = w.texts();
            assert!(texts.contains(&text), "{text}");
            for helps in [tr!("MENU_PREFERENCES"), tr!("NEW_ASSISTANT_CONVERSATION")] {
                // One is always under the box.
                let under = usize::from(helps == tr!("NEW_ASSISTANT_CONVERSATION"));
                let count = texts.iter().filter(|t| *t == helps).count();
                assert_eq!(count, under + usize::from(button == Some(helps)), "{text}");
            }
        }
    }

    #[test]
    fn a_wrong_key_leads_to_its_settings_and_too_long_to_a_new_one() {
        let mut w = Window::new(vec![vec![fails(Failure::Key), fails(Failure::TooLong)]]);
        w.show_panel();
        w.request("Hello");
        w.click(tr!("MENU_PREFERENCES"));
        let tab = w.app.preferences.as_ref().map(|p| p.tab);
        assert_eq!(tab, Some(preferences::Tab::Assistant));
        w.app.preferences = None;
        w.request("Hello");
        w.app.assistant.panel.draft = "Kept".into();
        // The callout's is drawn before the one under the box.
        w.click(tr!("NEW_ASSISTANT_CONVERSATION"));
        assert!(w.app.assistant.entries.is_empty());
        assert_eq!(w.draft(), "Kept");
    }

    #[test]
    fn not_set_up_it_says_what_is_needed() {
        let mut w = Window::new(vec![]);
        w.app.assistant_settings.provider = None;
        w.show_panel();
        assert!(w.has(tr!("ASSISTANT_NOT_SET_UP")));
        assert!(!w.has(tr!("SEND_TO_ASSISTANT")) && !w.has(tr!("ASK_ASSISTANT_HINT")));
        w.click(tr!("MENU_PREFERENCES"));
        let tab = w.app.preferences.as_ref().map(|p| p.tab);
        assert_eq!(tab, Some(preferences::Tab::Assistant));
        // Nor with an address nothing is sent to.
        w.app.preferences = None;
        w.app.assistant_settings.provider = Some(Provider::Other);
        w.app.assistant_settings.address = "http://example.com/v1".into();
        assert!(w.has(tr!("ASSISTANT_BAD_ADDRESS")) && !w.has(tr!("SEND_TO_ASSISTANT")));
    }

    #[test]
    fn it_says_what_is_sent_and_to_whom() {
        let mut w = Window::new(vec![]);
        w.show_panel();
        for (provider, name) in [
            (Provider::Claude, "Anthropic"),
            (Provider::OpenAi, "OpenAI"),
            (Provider::Gemini, "Google"),
        ] {
            w.app.assistant_settings.provider = Some(provider);
            for (sees_images, images_tested) in [(true, true), (false, true), (false, false)] {
                w.app.assistant_settings.sees_images = sees_images;
                w.app.assistant_settings.images_tested = images_tested;
                let texts = w.texts();
                let mut said = texts.iter().filter(|t| t.contains("sent"));
                let sent = said.next().unwrap();
                assert_eq!(said.next(), None, "one notice");
                assert!(sent.contains(&format!("sent to {name}.")), "{sent}");
                assert!(sent.contains("plugins and the plugins on offer"), "{sent}");
                let retention = sent.contains("30 days");
                assert_eq!(retention, provider == Provider::Claude, "{sent}");
                // Of a model that was tested and sees none, there is nothing to say.
                assert_eq!(sent.contains("and pictures of the page"), sees_images);
                assert_eq!(
                    sent.contains("Test in Preferences"),
                    !images_tested,
                    "{sent}"
                );
                assert_eq!(sent.contains("ictures"), sees_images || !images_tested);
            }
        }
    }

    #[test]
    fn how_much_to_reason_is_chosen_where_the_model_has_levels() {
        let mut w = Window::new(vec![]);
        w.show_panel();
        for (provider, model, shown) in [
            (Provider::Claude, "", true),
            (Provider::OpenAi, "gpt-6-sol", true),
            (Provider::OpenAi, "gpt-5.1", true),
            (Provider::OpenAi, "gpt-4o", false),
            // It has one level only.
            (Provider::OpenAi, "gpt-5-pro", false),
            (Provider::Gemini, "gpt-6-sol", false),
            (Provider::Ollama, "gpt-6-sol", false),
        ] {
            w.app.assistant_settings.provider = Some(provider);
            w.app.assistant_settings.model = model.into();
            let has = w.has(tr!("ASSISTANT_REASONING"));
            assert_eq!(has, shown, "{provider:?} {model}");
            assert_eq!(w.has(Reasoning::Medium.name()), shown);
        }
        // One without the least shows what is asked of it instead.
        w.app.assistant_settings.provider = Some(Provider::OpenAi);
        w.app.assistant_settings.model = "gpt-5.5-pro".into();
        w.app.assistant_settings.reasoning = Reasoning::Low;
        assert!(w.has(Reasoning::Medium.name()));
        w.click(Reasoning::Medium.name());
        assert!(w.has(Reasoning::High.name()) && !w.has(Reasoning::Low.name()));
    }

    #[test]
    fn another_level_of_reasoning_is_for_the_next_request() {
        let (free, held) = held(uses(&[square("#ff0000")]));
        let steps = vec![says("One."), held, says("Two."), says("Three.")];
        let mut w = Window::new(vec![steps]);
        w.app.assistant_settings.provider = Some(Provider::Claude);
        w.show_panel();
        w.request("One");
        let choose = |w: &mut Window, from: Reasoning, to: Reasoning| {
            w.click(from.name());
            w.click(to.name());
            assert_eq!(w.app.assistant_settings.reasoning, to);
        };
        choose(&mut w, Reasoning::Medium, Reasoning::High);
        w.ask("Two");
        // While it runs, for the one after.
        choose(&mut w, Reasoning::High, Reasoning::Low);
        assert!(w.app.assistant_running());
        free.send(()).unwrap();
        w.until(|app| !app.assistant_running());
        w.request("Three");
        assert_eq!(w.app.assistant.entries.len(), 3, "one conversation");
        assert!(w.app.assistant.entries.iter().all(|entry| !entry.afresh));
        let sent: Vec<Reasoning> = (0..4).map(|_| w.next_sent().reasoning).collect();
        use Reasoning::{High, Low, Medium};
        assert_eq!(sent, [Medium, High, High, Low]);
    }

    #[test]
    fn it_all_fits_in_the_narrowest_panel() {
        let mut w = Window::new(vec![vec![says("Done."), waits()]]);
        w.app.assistant_settings.provider = Some(Provider::Claude);
        w.app.assistant_settings.model = "claude-of-a-very-long-name".repeat(3);
        w.show_panel();
        w.request("Hello");
        w.app.assistant.tokens = 1_234_567;
        for button in ["SEND_TO_ASSISTANT", "STOP_ASSISTANT"] {
            let width = PanelId::Assistant.min_width();
            let drawn = settle(&w.ctx, |ctx| {
                let area = egui::Area::new(egui::Id::unique("narrow")).fixed_pos(egui::Pos2::ZERO);
                area.show(ctx, |ui| {
                    ui.set_width(width);
                    w.app.assistant_panel(ui);
                });
            });
            let find = |text: &str| {
                let found = drawn.iter().find(|(t, _)| t.starts_with(text));
                found
                    .unwrap_or_else(|| panic!("{text:?} not in {drawn:?}"))
                    .1
            };
            assert!(drawn.iter().all(|(_, at)| at.right() <= width), "{drawn:?}");
            let button = find(i18n::translate(button));
            let (label, level) = (
                find(tr!("ASSISTANT_REASONING")),
                find(Reasoning::Medium.name()),
            );
            assert!(label.right() < level.left() && button.bottom() < level.top());
            assert!(level.bottom() < find("claude-of").top());
            if !w.app.assistant_running() {
                w.ask("Again");
            }
        }
    }

    #[test]
    fn two_clicks_make_one_picture() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.show_panel();
        w.until_card();
        w.frames(5);
        assert!(w.has(tr!("ASSISTANT_AWAITS_ANSWER")));
        let at = w.find(tr!("GENERATE_PICTURE")).center();
        w.click_at(at);
        assert!(w.app.pictures.is_making() && !w.app.assistant_awaits_answer());
        w.click_at(at);
        w.generate();
        w.frames(3);
        assert!(w.has(tr!("MAKING_PICTURE")) && !w.has(tr!("GENERATE_PICTURE")));
        maker.give(Ok(png(64, 48)));
        w.until(|app| !app.pictures.is_making());
        w.frames(5);
        assert_eq!(maker.asked.try_iter().count(), 1);
        assert_eq!(w.app.doc.layers.len(), 1);
        assert!(!w.has(tr!("MAKING_PICTURE")) && !w.has(tr!("ADD_PICTURE_TO_ARTWORK")));
    }

    #[test]
    fn enter_held_on_generate_makes_one_picture() {
        let conversation = vec![proposes(json!("panel")), proposes(json!("panel")), waits()];
        let mut w = Window::new(vec![conversation]);
        let maker = Maker::new(&mut w);
        w.show_panel();
        w.until_card();
        w.frames(5);
        let at = w.find(tr!("GENERATE_PICTURE")).center();
        let button = w.ctx.viewport(|v| {
            let all = v.prev_pass.widgets.layers().flat_map(|(_, all)| all);
            let under = all.filter(|r| r.sense.senses_click() && r.rect.contains(at));
            under.last().expect("no button").id
        });
        w.ctx.memory_mut(|m| m.request_focus(button));
        let held = |repeat| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        w.input([held(false), held(true), held(true), held(true)]);
        assert!(w.app.pictures.is_making());
        maker.give(Ok(png(64, 48)));
        // Still held once another card is there, in the same place.
        let end = Instant::now() + Duration::from_secs(20);
        while !w.app.assistant_awaits_answer() {
            assert!(Instant::now() < end, "no other card");
            w.input([held(true)]);
        }
        w.input([held(true), held(true), held(true)]);
        assert_eq!(maker.asked.try_iter().count(), 1);
        assert!(w.app.assistant_awaits_answer());
    }

    #[test]
    fn the_card_shows_the_edited_prompt_is_sent() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.show_panel();
        w.until_card();
        w.frames(5);
        let at = w.find("A city at night").center();
        w.click_at(at);
        w.input([key(egui::Key::End, egui::Modifiers::NONE)]);
        w.type_in(", in blue");
        // A line more, no picture.
        w.enter();
        w.type_in("Seen from above");
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
        let prompt = "A city at night, in blue\nSeen from above";
        assert!(w.has(prompt));
        w.click(tr!("GENERATE_PICTURE"));
        maker.give(Ok(png(64, 48)));
        w.until(|app| !app.pictures.is_making());
        assert_eq!(maker.asked.try_recv().unwrap().prompt, prompt);
    }

    #[test]
    fn a_card_without_a_service_or_a_prompt_sends_nothing() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), says("Fine.")]]);
        let maker = Maker::new(&mut w);
        w.show_panel();
        w.until_card();
        w.app.picture_settings.choose(None);
        w.frames(5);
        assert!(w.has(tr!("PICTURE_NO_SERVICE")));
        w.click(tr!("GENERATE_PICTURE"));
        w.click(tr!("MENU_PREFERENCES"));
        let preferences = w.app.preferences.take().expect("not opened");
        assert!(preferences.tab == preferences::Tab::Assistant);
        w.app.picture_settings.choose(Some(Service::Google));
        w.app.picture_card().unwrap().prompt.clear();
        w.frames(5);
        assert!(w.has(tr!("PICTURE_PROMPT_EMPTY")));
        w.click(tr!("GENERATE_PICTURE"));
        assert!(w.app.assistant_awaits_answer() && maker.asked.try_recv().is_err());
        w.click(tr!("CANCEL"));
        w.until(|app| !app.assistant_running());
        assert_eq!(w.last().answer, "Fine.");
    }

    #[test]
    fn a_picture_not_added_can_be() {
        let mut w = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
        let maker = Maker::new(&mut w);
        w.show_panel();
        w.until_card();
        w.generate();
        w.app.stop_assistant();
        w.frames(5);
        assert!(w.has(tr!("MAKING_PICTURE_FOR_LIBRARY")));
        maker.give(Ok(png(64, 48)));
        w.until(|app| !app.pictures.is_making());
        w.frames(5);
        assert!(w.has(tr!("REPORT_PICTURE")));
        w.click(tr!("ADD_PICTURE_TO_ARTWORK"));
        w.until(|app| !app.doc.layers.is_empty());
        w.frames(3);
        assert_eq!(w.app.doc.layers.len(), 1);
        assert!(!w.has(tr!("ADD_PICTURE_TO_ARTWORK")));
        w.app.undo();
        w.frames(3);
        assert!(w.has(tr!("ADD_PICTURE_TO_ARTWORK")));
    }

    #[test]
    fn the_card_says_the_picture_is_sent() {
        let mut w = Window::new(vec![vec![changes(7), waits()]]);
        let _maker = Maker::new(&mut w);
        w.has_photo(7, png(60, 40));
        let name = "Photo".repeat(30);
        w.app.doc.layer_mut(7).unwrap().name.clone_from(&name);
        w.until_card();
        let card = w.app.picture_card().unwrap();
        let shown = card.original.as_ref().unwrap();
        let thumbnail = shown.thumbnail.as_ref().unwrap().id();
        let width = PanelId::Assistant.min_width();
        let mut images = Vec::new();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut out = w.ctx.run_ui(egui::RawInput::default(), |ui| {
                let area = egui::Area::new(egui::Id::unique("narrow")).fixed_pos(egui::Pos2::ZERO);
                area.show(ui.ctx(), |ui| {
                    // High enough for the card.
                    ui.allocate_ui(egui::vec2(width, 800.0), |ui| w.app.assistant_panel(ui));
                });
            });
            (images, texts) = (Vec::new(), Vec::new());
            for clipped in &out.shapes {
                match &clipped.shape {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_owned()),
                    egui::Shape::Rect(r) => {
                        let brush = r.brush.as_ref().map(|b| b.fill_texture_id);
                        images.extend((brush == Some(thumbnail)).then_some(r.rect));
                    }
                    _ => {}
                }
            }
            out.textures_delta.clear();
        }
        let model = Service::Google.models()[0].id;
        let sent = tr!("PICTURE_TO_CHANGE_SENT_TO", name = "Google", model = model);
        assert!(sent.starts_with("This picture will be sent to Google"));
        assert!(texts.contains(&sent), "{texts:?}");
        let what = tr!("PICTURE_FOR_LAYER", name = name, w = 100, h = 67);
        assert!(texts.contains(&what), "{texts:?}");
        // The picture itself, not stretched.
        let [at] = images[..] else {
            panic!("{images:?}");
        };
        assert!(
            at.right() <= width && (at.aspect_ratio() - 1.5).abs() < 0.05,
            "{at:?}"
        );
    }

    #[test]
    fn a_card_fits_in_the_narrowest_panel() {
        let step = uses(&[(
            crate::assistant::tools::PICTURE,
            json!({"prompt": "A city ".repeat(100), "name": "City".repeat(40),
                "area": "panel", "transparent": true}),
        )]);
        let mut w = Window::new(vec![vec![step, waits()]]);
        let _maker = Maker::new(&mut w);
        w.app.picture_settings.model = Service::Google.models()[1].id.into();
        w.until_card();
        let width = PanelId::Assistant.min_width();
        let drawn = settle(&w.ctx, |ctx| {
            let area = egui::Area::new(egui::Id::unique("narrow")).fixed_pos(egui::Pos2::ZERO);
            area.show(ctx, |ui| {
                ui.set_width(width);
                w.app.assistant_panel(ui);
            });
        });
        assert!(drawn.iter().any(|(t, _)| t == tr!("GENERATE_PICTURE")));
        let out: Vec<_> = drawn.iter().filter(|(_, at)| at.right() > width).collect();
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn the_template_editor_doesn_t_have_it() {
        let mut w = Window::new(vec![]);
        w.show_panel();
        assert!(w.has(tr!("ASSISTANT_SECTION")));
        let ctx = w.ctx.clone();
        w.app.run_command(&ctx, Command::NewTemplate);
        w.until(|app| app.editing.is_some());
        assert!(!w.has(tr!("ASSISTANT_SECTION")));
    }

    #[test]
    fn a_fresh_start_and_refusals_are_told() {
        let mut w = Window::new(vec![vec![ends("", End::Refused), ends("", End::Refused)]]);
        w.show_panel();
        w.request("One");
        assert!(!w.has(tr!("ASSISTANT_SUGGESTS_NEW")));
        w.request("Two");
        assert!(w.has(tr!("ASSISTANT_SUGGESTS_NEW")));
        assert!(!w.has(tr!("ASSISTANT_STARTED_AFRESH")));
        w.app.assistant.entries[1].afresh = true;
        w.app.assistant.panel = Panel::default();
        w.frames(2);
        let told = w.find(tr!("ASSISTANT_STARTED_AFRESH"));
        assert!(w.find("One").bottom() < told.top() && told.bottom() < w.find("Two").top());
        w.click(tr!("NEW_ASSISTANT_CONVERSATION"));
        assert!(w.app.assistant.entries.is_empty());
    }

    /// Has `entries` be the conversation, with the provider chosen.
    fn converse(w: &mut Window, entries: Vec<Entry>) {
        w.app.assistant.settings = w.app.assistant_settings.clone();
        w.app.assistant.entries = entries;
    }

    /// The panel floating over the canvas.
    fn floating() -> Window {
        let mut w = Window::new(vec![vec![says("Done."), waits()]]);
        w.show_panel();
        let at = egui::pos2(450.0, 150.0);
        w.app.panels.move_to(PanelId::Assistant, Target::Float(at));
        w.frames(4);
        w
    }

    #[test]
    fn only_what_is_in_sight_is_drawn_and_scrolling_up_is_kept() {
        let mut w = floating();
        let asked = |i| said(&format!("Question {i}"), &"A line.\n".repeat(5));
        converse(&mut w, (0..200).map(asked).collect());
        w.frames(3);
        let questions = |w: &mut Window| -> Vec<(String, egui::Rect)> {
            let mut placed = w.placed();
            placed.retain(|(t, _)| t.starts_with("Question"));
            placed
        };
        let shown = questions(&mut w);
        assert!(shown.len() < 10, "{shown:?}");
        assert_eq!(shown.last().unwrap().0, "Question 199");

        // What comes is followed at the end...
        w.app.assistant.entries.push(said("Question 200", "Hello"));
        w.frames(3);
        assert_eq!(questions(&mut w).last().unwrap().0, "Question 200");
        // ...but not from further up.
        let over = questions(&mut w)[0].1.center();
        w.input([egui::Event::PointerMoved(over)]);
        for _ in 0..5 {
            w.input([egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 300.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        w.frames(60);
        let up = questions(&mut w);
        assert_ne!(up.last().unwrap().0, "Question 200");
        let last = w.app.assistant.entries.last_mut().unwrap();
        last.answer = "More.\n".repeat(100);
        w.frames(5);
        assert_eq!(questions(&mut w), up);
        // Until something is asked.
        w.app.show_assistant = true;
        w.frames(2);
        w.type_in("Question 201");
        w.enter();
        w.frames(3);
        assert_eq!(questions(&mut w).last().unwrap().0, "Question 201");
    }

    #[test]
    fn an_answer_is_followed_whichever_frame_it_comes_in() {
        for frames in 0..8 {
            let mut w = floating();
            let long = "More.\n".repeat(100);
            converse(&mut w, vec![said("Question 1", &long)]);
            w.frames(5);
            w.app.show_assistant = true;
            w.frames(2);
            w.type_in("Question 2");
            w.enter();
            w.app.stop_assistant();
            w.frames(frames);
            let last = w.app.assistant.entries.last_mut().unwrap();
            last.answer = format!("{}The end.", "A line.\n".repeat(30));
            w.frames(3);
            let bottom = w.find(tr!("ASK_ASSISTANT_HINT")).top();
            let answer = w
                .placed()
                .into_iter()
                .find(|(t, _)| t.ends_with("The end."));
            let (_, answer) = answer.unwrap_or_else(|| panic!("not in sight after {frames}"));
            assert!(
                answer.bottom() < bottom,
                "after {frames}: {answer:?}, {bottom}"
            );
        }
    }

    #[test]
    fn how_to_start_is_shown_from_its_beginning() {
        let mut w = floating();
        w.app.assistant_settings.provider = Some(Provider::Claude);
        w.app.assistant_settings.sees_images = false;
        // Too low for it all.
        w.frames(10);
        let title = w.find(tr!("ASSISTANT_SECTION"));
        assert!(w.find(tr!("ASSISTANT_START")).top() > title.bottom());
    }

    #[test]
    fn a_long_answer_is_cut_and_stays_text() {
        let mut w = floating();
        let linked = "[here](https://example.com) **now**";
        let mut entry = said("Hello", &"a ".repeat(500_000));
        entry.answer.insert_str(0, "The start. ");
        entry.answer.push_str("The end.");
        converse(&mut w, vec![entry, said("Link", linked)]);
        w.frames(3);
        assert!(w.has(linked));
        w.app.assistant.entries.pop();
        w.frames(3);
        let texts = w.texts();
        assert!(texts.iter().all(|t| t.chars().count() <= 20_010));
        let answer = texts.iter().find(|t| t.starts_with("The start.")).unwrap();
        assert!(answer.ends_with("The end."));
        w.app.assistant.entries[0].problem = Some(Failure::Other("b".repeat(5000)));
        w.frames(3);
        let texts = w.texts();
        assert!(texts.iter().any(|t| t.starts_with("bbb") && t.len() < 1000));
    }

    #[test]
    fn stop_stays_in_sight() {
        // Docked, as the answer grows.
        let mut w = Window::new(vec![vec![Box::new(|on_text, stop| {
            for _ in 0..40 {
                on_text("A line.\n");
                std::thread::sleep(Duration::from_millis(1));
            }
            waits()(on_text, stop)
        })]]);
        w.show_panel();
        w.ask("Hello");
        w.until(|app| app.assistant.entries[0].answer.len() >= 320);
        w.frames(5);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));
        let stop = w.panel_stop();
        assert!(screen.contains_rect(stop));
        w.click_at(stop.center());
        assert!(!w.app.assistant_running());

        // Floating, in the panel, which keeps its size.
        let mut w = floating();
        w.request("Hello");
        w.app.assistant.entries[0].answer = "A line.\n".repeat(200);
        w.ask("Again");
        w.frames(5);
        let ends = |w: &mut Window| {
            let title = w.find(tr!("ASSISTANT_SECTION"));
            (title.top(), w.panel_stop().bottom())
        };
        let (top, bottom) = ends(&mut w);
        assert!(bottom - top < 430.0, "{top} {bottom}");
        w.frames(20);
        assert_eq!(ends(&mut w), (top, bottom));
        let stop = w.panel_stop().center();
        w.click_at(stop);
        assert!(!w.app.assistant_running());
    }

    #[test]
    fn it_works_in_its_own_window() {
        let mut w = Window::new(vec![vec![says("Done.")]]);
        let window = own_windows(&w.ctx);
        w.show_panel();
        w.app.panels.move_to(PanelId::Assistant, Target::Window);
        w.app.show_assistant = true;
        w.frames(4);
        let there = |event| window.lock().unwrap().0 = vec![event];
        there(egui::Event::Text("Hello".into()));
        w.frames(1);
        assert_eq!(w.draft(), "Hello");
        there(key(egui::Key::Enter, egui::Modifiers::NONE));
        w.frames(1);
        w.until(|app| !app.assistant_running() && !app.assistant.entries.is_empty());
        w.frames(2);
        let drawn = &window.lock().unwrap().1.texts;
        assert!(drawn.iter().any(|(t, _)| t == "Done."));
    }

    /// Draws the panel of `window` to a PNG.
    fn draw_panel(path: &str, size: egui::Vec2, window: Window) {
        let window = std::cell::RefCell::new(window);
        crate::ui::preview::render(path, size, |ui| {
            crate::app::set_interaction(ui.ctx());
            let app = &mut window.borrow_mut().app;
            // The window's textures aren't in the context drawn here.
            let entries = app.assistant.entries.iter_mut();
            for shot in entries.flat_map(|e| &mut e.pictures) {
                if let Stage::Made { thumbnail, data } = &mut shot.stage {
                    let img = image::load_from_memory(data).unwrap().to_rgba8();
                    let size = [img.width() as usize, img.height() as usize];
                    let img = ColorImage::from_rgba_unmultiplied(size, &img);
                    *thumbnail = ui.ctx().load_texture("made", img, Default::default());
                }
            }
            if let Some(card) = app.picture_card()
                && let Some(original) = &mut card.original
            {
                let img = image::load_from_memory(&png(240, 160)).unwrap().to_rgba8();
                let img = ColorImage::from_rgba_unmultiplied([240, 160], &img);
                let texture = ui.ctx().load_texture("original", img, Default::default());
                original.thumbnail = Some(texture);
            }
            app.assistant_panel(ui);
        });
    }

    /// Draws the cards of OpenAI's pictures, as [`assistant_panel_preview`], which has no room left
    /// on its stack for them: `ASSISTANT_PREVIEW=out.png cargo test openai_cards_preview -- --ignored`.
    #[test]
    #[ignore]
    fn openai_cards_preview() {
        let Ok(path) = std::env::var("ASSISTANT_PREVIEW") else {
            return;
        };
        for (language, code) in [
            (i18n::Language::English, "en"),
            (i18n::Language::French, "fr"),
        ] {
            i18n::set(language);
            for name in ["priced", "unpriced", "change", "not-verified"] {
                let area = match name {
                    "priced" => json!([20, 20, 60, 40]),
                    _ => json!("panel"),
                };
                let ask = json!({"prompt": "A neon city at night seen from above, wet streets",
                    "name": "Neon city", "area": area, "transparent": false});
                let step = match name {
                    "change" => changes(7),
                    _ => uses(&[(crate::assistant::tools::PICTURE, ask)]),
                };
                let mut w = Window::new(vec![vec![step, says("Done.")]]);
                let maker = Maker::new(&mut w);
                w.app.assistant_settings.provider = Some(Provider::OpenAi);
                w.app.picture_settings.choose(Some(Service::OpenAi));
                if name == "change" {
                    w.has_photo(7, png(240, 160));
                }
                w.until_card();
                if name == "not-verified" {
                    w.generate();
                    let why = tr!("ORGANIZATION_NOT_VERIFIED").to_owned();
                    maker.give(Err(Failure::Rejected(why)));
                    w.until(|app| !app.assistant_running());
                }
                let path = path.replace(".png", &format!("-openai-{name}-{code}.png"));
                draw_panel(&path, egui::vec2(310.0, 640.0), w);
            }
        }
        i18n::set(i18n::Language::English);
    }

    /// Draws the panel to PNGs named after `ASSISTANT_PREVIEW`, "-empty-en" and so on added:
    /// `ASSISTANT_PREVIEW=out.png cargo test assistant_panel_preview -- --ignored`.
    #[test]
    #[ignore]
    fn assistant_panel_preview() {
        let Ok(path) = std::env::var("ASSISTANT_PREVIEW") else {
            return;
        };
        let asked = "A neon city panel, with the title Neon City at the top";
        let answer = "I added a night gradient, a skyline and the title, clear of the buttons.\n\n\
                      The title is in Orbitron, 48 pt. Tell me if you want it larger.";
        let conversation = || {
            let mut w = Window::new(vec![vec![
                uses(&[square("#ff0000"), square("#00ff00")]),
                uses(&[("set_page", json!({"background": {"color": "#102030"}}))]),
                says(answer),
                waits(),
            ]]);
            w.app.assistant_settings.provider = Some(Provider::Claude);
            w.app.assistant_settings.model = "claude-opus-5-6".into();
            w.show_panel();
            w.request(asked);
            w.app.assistant.tokens = 12_400;
            w
        };
        let failed = |failure| {
            let mut w = conversation();
            let entries = &mut w.app.assistant.entries;
            entries[0].step = None;
            let mut entry = said("Make the title larger", "");
            entry.problem = Some(failure);
            entries.push(entry);
            w
        };
        let narrow = egui::vec2(310.0, 420.0);
        for (language, code) in [
            (i18n::Language::English, "en"),
            (i18n::Language::French, "fr"),
        ] {
            i18n::set(language);
            let mut unset = Window::new(vec![]);
            unset.app.assistant_settings.provider = None;
            let mut empty = Window::new(vec![]);
            empty.app.assistant_settings.provider = Some(Provider::Claude);
            empty.app.assistant_settings.sees_images = false;
            let mut open = conversation();
            open.click(&tr_n!("ASSISTANT_CHANGES", 3));
            let mut running = conversation();
            running.app.assistant.entries[0].step = None;
            running.ask("Now make the title larger, and move it a little lower");
            let mut changing = conversation();
            changing.app.open_preferences();
            changing.app.assistant_settings.provider = Some(Provider::OpenAi);
            let mut refused = failed(Failure::Refused);
            refused.app.assistant.refusals = 2;
            refused.app.assistant.entries[1].afresh = true;
            let mut long = conversation();
            long.app.assistant_settings.context = Some(12);
            let mut no_tools = conversation();
            no_tools.app.assistant_settings.no_tools = true;
            let mut makers = Vec::new();
            let mut card = |area: serde_json::Value, transparent: bool| {
                let prompt = "A neon city at night seen from above, wet streets, cyan and magenta \
                              light, no text, seen through a light mist";
                let ask = json!({"prompt": prompt, "name": "Neon city", "area": area,
                    "transparent": transparent});
                let picture = (crate::assistant::tools::PICTURE, ask);
                let mut w = Window::new(vec![vec![uses(&[picture]), says("Done.")]]);
                makers.push(Maker::new(&mut w));
                w.app.assistant_settings.provider = Some(Provider::Claude);
                w.app.picture_settings.model =
                    Service::Google.models()[usize::from(transparent)].id.into();
                w.until_card();
                w
            };
            let proposed = card(json!("panel"), false);
            let mut low = card(json!("panel"), true);
            low.app.picture_card().unwrap().picked = 0;
            let mut no_service = card(json!([20, 20, 60, 40]), false);
            no_service.app.picture_settings.choose(None);
            no_service.app.picture_card().unwrap().prompt.clear();
            no_service.frames(1);
            let mut making = card(json!("panel"), false);
            making.generate();
            let mut stopped = card(json!("panel"), false);
            stopped.generate();
            stopped.app.stop_assistant();
            let mut made = card(json!("panel"), false);
            made.generate();
            let mut not_made = card(json!("panel"), false);
            not_made.generate();
            let small = card(json!([20, 20, 60, 40]), false);
            let changing_one = |model: usize| {
                let mut w = Window::new(vec![vec![changes(7), says("Done.")]]);
                let maker = Maker::new(&mut w);
                w.app.assistant_settings.provider = Some(Provider::Claude);
                w.app.picture_settings.model = Service::Google.models()[model].id.into();
                w.has_photo(7, png(240, 160));
                w.until_card();
                (w, maker)
            };
            let ((change, _maker), (mut change_low, _other)) = (changing_one(0), changing_one(1));
            let card = change_low.app.picture_card().unwrap();
            card.transparent = true;
            card.picked = 0;
            makers[5].give(Ok(png(594, 420)));
            makers[6].give(Err(Failure::Credit));
            made.until(|app| !app.assistant_running());
            made.app.undo();
            not_made.until(|app| !app.assistant_running());
            let tall = egui::vec2(310.0, 640.0);
            let (found, _folder) = super::super::find::tests::previewed(true);
            let (offered, _other_folder) = super::super::find::tests::previewed(false);
            for (name, window, size) in [
                ("found", found, tall),
                ("found-offered", offered, tall),
                ("card", proposed, tall),
                ("card-low", low, tall),
                ("card-small", small, narrow),
                ("card-no-service", no_service, tall),
                ("card-change", change, tall),
                ("card-change-opaque", change_low, tall),
                ("making", making, narrow),
                ("making-stopped", stopped, narrow),
                ("made", made, tall),
                ("not-made", not_made, narrow),
                ("not-set-up", unset, narrow),
                ("empty", empty, narrow),
                ("conversation", conversation(), narrow),
                ("wide", open, egui::vec2(640.0, 420.0)),
                ("running", running, narrow),
                ("changing", changing, narrow),
                ("key", failed(Failure::Key), narrow),
                ("too-long", failed(Failure::TooLong), narrow),
                ("refused", refused, narrow),
                ("nearly-full", long, narrow),
                ("without-tools", no_tools, narrow),
            ] {
                let path = path.replace(".png", &format!("-{name}-{code}.png"));
                draw_panel(&path, size, window);
            }
        }
        i18n::set(i18n::Language::English);
        // The question asked when closing.
        for language in [i18n::Language::English, i18n::Language::French] {
            i18n::set(language);
            let mut making = Window::new(vec![vec![proposes(json!("panel")), waits()]]);
            let _maker = Maker::new(&mut making);
            making.until_card();
            making.generate();
            making.app.stop_assistant();
            let (unsaved, _other) = placed_unkept();
            for (name, mut w) in [("quit", making), ("quit-unsaved", unsaved)] {
                let ctx = w.ctx.clone();
                w.app.leave_now(&ctx, Leave::Close);
                let path = path.replace(".png", &format!("-{name}-{language:?}.png"));
                let window = std::cell::RefCell::new(w);
                crate::ui::preview::render(&path, egui::vec2(700.0, 300.0), |ui| {
                    ui.ctx().all_styles_mut(|s| s.animation_time = 0.0);
                    window.borrow_mut().app.close_modal(ui.ctx());
                });
            }
        }
        i18n::set(i18n::Language::English);
        // In the whole window, on its side and over the canvas.
        for (name, target) in [
            (
                "docked",
                Target::Dock(Side::Right, Some(PanelId::Properties)),
            ),
            ("floating", Target::Float(egui::pos2(400.0, 150.0))),
        ] {
            let mut window = conversation();
            window.app.panels.move_to(PanelId::Assistant, target);
            let path = path.replace(".png", &format!("-{name}.png"));
            let window = std::cell::RefCell::new(window);
            crate::ui::preview::render(&path, egui::vec2(1200.0, 900.0), |ui| {
                // Not fading in.
                ui.ctx().all_styles_mut(|s| s.animation_time = 0.0);
                Window::draw(&mut window.borrow_mut().app, ui.ctx(), false);
            });
        }
    }
}
