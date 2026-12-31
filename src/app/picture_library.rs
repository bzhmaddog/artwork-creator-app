//! The app's side of the picture library's window (`ui::picture_library`): what it asks for
//! that the app does.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use super::*;
use crate::assistant::find::image::for_artwork;
use crate::files::found::Found;
use crate::files::pictures::{Library, thumbnails};
use crate::ui::picture_library::{Item, Manager, Outcome};

/// A picture on its way to the file chosen.
#[derive(Default)]
pub(super) struct Export {
    /// The picture whose file is asked for.
    item: Option<Item>,
    /// The files being written, each telling why it couldn't be.
    done: Vec<Receiver<Result<(), String>>>,
}

impl ArtworkApp {
    pub(super) fn open_picture_library(&mut self, ctx: &egui::Context) {
        if self.picture_library.is_none() {
            let (library, found) = (self.library(), self.found_images());
            self.picture_library = Some(Manager::new(ctx, library, found));
        }
    }

    fn found_images(&self) -> Option<Found> {
        self.pictures.found.clone().map(Found::new)
    }

    /// What reads the file of `item`, on a thread.
    fn reads(&self, item: Item) -> impl FnOnce() -> Result<Vec<u8>, String> + Send + use<> {
        let (library, found) = (self.library(), self.found_images());
        let no_folder = || tr!("PICTURES_NO_FOLDER").to_owned();
        move || match item {
            Item::Generated(picture) => library.ok_or_else(no_folder)?.read(&picture.id),
            Item::Found(kept) => found.ok_or_else(no_folder)?.read(&kept.id),
        }
    }

    fn library(&self) -> Option<Library> {
        let folder = self.pictures.folder()?.to_owned();
        let small = thumbnails(&folder);
        Some(Library::new(folder).with_thumbnails(small))
    }

    /// Why a picture of the library can't be added to the artwork now.
    pub(super) fn library_add_off(&self) -> Option<&'static str> {
        if self.editing.is_some() {
            Some(tr!("ADD_PICTURE_OFF_TEMPLATE"))
        } else if self.on_start_screen() {
            Some(tr!("ADD_PICTURE_OFF_NO_PROJECT"))
        } else if self.assistant_running() {
            Some(tr!("ADD_PICTURE_OFF_ASSISTANT"))
        } else if self.pictures.is_adding() || !self.project_free_behind_library() {
            Some(tr!("ADD_PICTURE_OFF_BUSY"))
        } else {
            None
        }
    }

    /// The window, while open; hidden while a message, a file dialog or a question of the app's
    /// is shown, which it could cover.
    pub(super) fn picture_library_window(&mut self, ctx: &egui::Context) {
        if self.browser.is_open()
            || self.overwrite.is_some()
            || self.confirm_leave.is_some()
            || !self.messages.is_empty()
        {
            return;
        }
        let add_off = self.library_add_off();
        let Some(manager) = &mut self.picture_library else {
            return;
        };
        let outcome = manager.show(ctx, add_off);
        match outcome {
            Outcome::Open => {}
            Outcome::Closed => self.picture_library = None,
            Outcome::Add(picture) => {
                // Closed, to show it in the artwork.
                self.picture_library = None;
                let name = picture.name().into_owned();
                let used = match &picture {
                    Item::Generated(_) => None,
                    Item::Found(kept) => self.found_images().map(|f| (f, kept.id.clone())),
                };
                let read = self.reads(picture);
                self.add_picture_from(ctx, name, None, move || {
                    let data = read()?;
                    let Some((found, id)) = used else {
                        return Ok(Arc::new(data));
                    };
                    let damaged = |_| tr!("ASSISTANT_PICTURE_DAMAGED").to_owned();
                    let data = for_artwork(data, None).map_err(damaged)?;
                    found.used(&id);
                    Ok(Arc::new(data))
                });
            }
            Outcome::Export(picture) => self.pick_export_file(ctx, picture),
            Outcome::Report(picture) => {
                let page = Self::library_report(&picture.details);
                ctx.open_url(egui::OpenUrl::new_tab(page));
            }
            Outcome::OpenPage(page) => ctx.open_url(egui::OpenUrl::new_tab(page)),
            Outcome::OpenFolder(folder) => {
                // Not there before the first picture.
                let made = std::fs::create_dir_all(&folder)
                    .map_err(|e| tr!("CANNOT_OPEN_FOLDER", path = folder.display(), e = e));
                if let Err(e) = made.and_then(|()| crate::ui::file_dialog::open_folder(&folder)) {
                    self.messages.push(e);
                }
            }
            Outcome::Error(e) => self.messages.push(e),
        }
    }

    fn pick_export_file(&mut self, ctx: &egui::Context, picture: Item) {
        let extension = picture.format().extensions_str().first().copied();
        let default_name = assistant::file_name(&picture.name(), extension);
        self.picture_export.item = Some(picture);
        self.request_file(
            ctx,
            Request {
                purpose: Purpose::ExportPicture,
                title: tr!("EXPORT_PICTURE_DIALOG_TITLE"),
                save: true,
                multiple: false,
                filters: IMAGE_FILTERS,
                default_name,
            },
        );
    }

    /// Copies the picture's file, as it is, to `path`, on a thread.
    pub(super) fn export_picture(&mut self, ctx: &egui::Context, path: PathBuf) {
        let Some(item) = self.picture_export.item.take() else {
            return;
        };
        let read = self.reads(item);
        let (sender, done) = mpsc::channel();
        self.picture_export.done.push(done);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let written = read().and_then(|data| {
                let write = |tmp: &Path| std::fs::write(tmp, &data).map_err(|e| e.to_string());
                project::write_safely(&path, write)
            });
            let _ = sender.send(written);
            ctx.request_repaint();
        });
    }

    /// Says why an export failed.
    pub(super) fn poll_picture_export(&mut self) {
        let messages = &mut self.messages;
        self.picture_export.done.retain(|done| {
            let done = match done.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(done) => done,
                Err(TryRecvError::Disconnected) => Err(tr!("PICTURE_SAVE_FAILED").to_owned()),
            };
            messages.extend(done.err());
            false
        });
    }

    /// Reads the library again while its window is open: something changed in it.
    pub(super) fn refresh_picture_library(&mut self, ctx: &egui::Context) {
        if let Some(manager) = &mut self.picture_library {
            manager.refresh(ctx);
        }
    }

    /// A command's key while the window is open, which covers the artwork: it acts on the
    /// pictures, never on what is behind.
    pub(super) fn picture_library_command(&mut self, ctx: &egui::Context, command: Command) {
        let Some(manager) = &mut self.picture_library else {
            return;
        };
        match command {
            Command::Rename => manager.rename_selected(),
            Command::Delete => manager.ask_delete(),
            Command::Save | Command::Quit => self.run_command(ctx, command),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;
    use crate::files::pictures::Details;

    /// The app with a library of its own.
    struct Scene {
        app: ArtworkApp,
        ctx: egui::Context,
        folder: PathBuf,
    }

    impl Scene {
        fn new(test: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "artwork-picture-window-{test}-{}",
                std::process::id()
            ));
            std::fs::remove_dir_all(&folder).ok();
            let mut app = ArtworkApp::for_tests();
            app.pictures.set_folder(folder.clone());
            app.pictures.found = Some(folder.with_added_extension("found"));
            Self {
                app,
                ctx: egui::Context::default(),
                folder,
            }
        }

        fn library(&self) -> Library {
            let small = thumbnails(&self.folder);
            Library::new(self.folder.clone()).with_thumbnails(small)
        }

        /// A picture made in another window of the app.
        fn made(&self, name: &str) -> String {
            let mut data = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(64, 48, image::Rgb([200, 30, 90]))
                .write_to(&mut data, image::ImageFormat::Png)
                .unwrap();
            let details = Details {
                name: name.into(),
                prompt: "A city at night".into(),
                service: "google".into(),
                made: 1_798_675_200,
                ..Details::default()
            };
            self.library().add(data.get_ref(), details).unwrap().id
        }

        fn draw(app: &mut ArtworkApp, ctx: &egui::Context) {
            let mut frame = eframe::Frame::_new_kittest();
            egui::Area::new(egui::Id::unique("window"))
                .fixed_pos(egui::Pos2::ZERO)
                .order(egui::Order::Background)
                .show(ctx, |ui| {
                    ui.set_min_size(egui::vec2(1200.0, 900.0));
                    eframe::App::ui(app, ui, &mut frame);
                });
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
            let app = &mut self.app;
            testing::frame(&self.ctx, events, |ctx| Self::draw(app, ctx))
        }

        /// Draws until the library is read and nothing is on its way; the texts drawn.
        fn settled(&mut self) -> Vec<String> {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                self.frame(Vec::new());
                let manager = self.app.picture_library.as_ref();
                if !manager.is_some_and(Manager::is_busy) && !self.app.pictures.is_adding() {
                    break;
                }
                assert!(Instant::now() < end, "still busy");
                std::thread::sleep(Duration::from_millis(1));
            }
            self.frame(Vec::new());
            let drawn = self.frame(Vec::new());
            drawn.into_iter().map(|(text, _)| text).collect()
        }

        /// Clicks the last `text` drawn: the window's, over the panels'.
        fn click(&mut self, text: &str) {
            let drawn = self.frame(Vec::new());
            let found = drawn.iter().rev().find(|(t, _)| t == text);
            let at = found
                .unwrap_or_else(|| panic!("no {text:?} in {drawn:?}"))
                .1
                .center();
            self.click_at(at);
        }

        fn click_at(&mut self, pos: egui::Pos2) {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
        }

        fn open(&mut self) -> Vec<String> {
            let ctx = self.ctx.clone();
            self.app.run_command(&ctx, Command::PictureLibrary);
            self.settled()
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }]);
        }

        fn kept(&self) -> usize {
            self.library().list().pictures.len()
        }
    }

    impl Drop for Scene {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.folder).ok();
            let found = self.folder.with_added_extension("found");
            std::fs::remove_dir_all(found.with_added_extension("thumbnails")).ok();
            std::fs::remove_dir_all(found).ok();
            if let Some(small) = thumbnails(&self.folder) {
                std::fs::remove_dir_all(small).ok();
            }
        }
    }

    fn has(shown: &[String], text: &str) -> bool {
        shown.iter().any(|t| t == text)
    }

    #[test]
    fn it_opens_offline_without_a_key() {
        let mut s = Scene::new("offline");
        assert!(s.app.assistant_keys.is_none() && s.app.picture_settings.service.is_none());
        let shown = s.open();
        assert!(has(&shown, tr!("NO_PICTURES")), "{shown:?}");
        s.made("Neon city");
        s.app.picture_library = None;
        let shown = s.open();
        assert!(has(&shown, "Neon city"), "{shown:?}");
        assert!(s.app.messages.is_empty());
    }

    #[test]
    fn one_made_in_another_window_shows_on_focus() {
        let mut s = Scene::new("focus");
        s.open();
        s.made("Dragon");
        assert!(!has(&s.settled(), "Dragon"));
        s.frame(vec![egui::Event::WindowFocused(true)]);
        assert!(has(&s.settled(), "Dragon"));
    }

    #[test]
    fn adding_is_off_without_a_project_and_in_the_template_editor() {
        let mut s = Scene::new("off");
        assert_eq!(s.app.library_add_off(), None);
        s.app.no_project = true;
        let why = s.app.library_add_off();
        assert_eq!(why, Some(tr!("ADD_PICTURE_OFF_NO_PROJECT")));
        s.made("Koi");
        s.open();
        s.click("Koi");
        s.click(tr!("ADD_PICTURE_TO_ARTWORK"));
        s.settled();
        assert!(s.app.picture_library.is_some() && s.app.doc.layers.is_empty());
        s.app.picture_library = None;
        s.app.no_project = false;
        s.app.new_template();
        let why = s.app.library_add_off();
        assert_eq!(why, Some(tr!("ADD_PICTURE_OFF_TEMPLATE")));
        // It opens there all the same.
        assert!(has(&s.open(), "Koi"));
    }

    #[test]
    fn it_can_be_added_twice() {
        let mut s = Scene::new("twice");
        s.made("Koi");
        for layers in [1, 2] {
            s.open();
            s.click("Koi");
            s.click(tr!("ADD_PICTURE_TO_ARTWORK"));
            s.settled();
            assert!(s.app.picture_library.is_none(), "still open");
            assert_eq!(s.app.doc.layers.len(), layers);
        }
        assert!(s.app.doc.leaves()[0].layer.name == "Koi" && s.app.history.can_undo());
        assert_eq!(s.kept(), 1);
    }

    #[test]
    fn deleting_asks_first_and_leaves_the_project() {
        let mut s = Scene::new("delete");
        let id = s.made("Koi");
        s.open();
        s.click("Koi");
        s.click(tr!("ADD_PICTURE_TO_ARTWORK"));
        s.settled();
        let data = s.app.doc.leaves()[0].layer.data.clone();
        s.app.selected = Some(s.app.doc.leaves()[0].layer.id);
        s.open();
        s.click("Koi");
        let thumbnail = thumbnails(&s.folder).unwrap().join(format!("{id}.png"));
        assert!(thumbnail.is_file());
        // Its key asks about the picture, not about the layer behind.
        s.key(egui::Key::Delete);
        let question = tr!("CONFIRM_DELETE_NAMED_PICTURE", name = "Koi");
        assert!(has(&s.settled(), &question));
        assert_eq!((s.app.doc.layers.len(), s.kept()), (1, 1));
        // Cancel has the focus.
        s.key(egui::Key::Enter);
        assert!(!has(&s.settled(), &question));
        assert_eq!(s.kept(), 1);
        s.click(tr!("DELETE_PICTURE"));
        assert!(has(&s.settled(), &question));
        // The question's button, drawn above the pane's.
        s.click(tr!("DELETE_PICTURE"));
        assert!(has(&s.settled(), tr!("NO_PICTURES")));
        assert!(s.kept() == 0 && !thumbnail.exists() && s.app.messages.is_empty());
        assert_eq!(s.app.doc.leaves()[0].layer.data, data);
    }

    #[test]
    fn several_are_deleted_at_once() {
        let mut s = Scene::new("several");
        s.made("Koi");
        s.made("Dragon");
        s.open();
        s.click("Koi");
        let drawn = s.frame(Vec::new());
        let at = drawn
            .iter()
            .find(|(t, _)| t == "Dragon")
            .unwrap()
            .1
            .center();
        let modifiers = egui::Modifiers::COMMAND;
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        s.frame(vec![egui::Event::ModifiersChanged(modifiers)]);
        s.frame(vec![egui::Event::PointerMoved(at)]);
        s.frame(vec![press(true)]);
        s.frame(vec![press(false)]);
        let shown = s.settled();
        assert!(has(&shown, &tr_n!("PICTURES_SELECTED", 2)), "{shown:?}");
        s.key(egui::Key::Delete);
        assert!(has(&s.settled(), &tr_n!("CONFIRM_DELETE_PICTURES", 2)));
    }

    #[test]
    fn reopened_before_the_picture_is_read_it_is_still_added() {
        let mut s = Scene::new("reopen");
        let id = s.made("Koi");
        let data = s.library().read(&id).unwrap();
        let (give, given) = mpsc::channel::<()>();
        let ctx = s.ctx.clone();
        s.app.add_picture_from(&ctx, "Koi".into(), None, move || {
            given.recv().unwrap();
            Ok(Arc::new(data))
        });
        s.app.open_picture_library(&ctx);
        s.frame(Vec::new());
        assert!(s.app.pictures.is_adding());
        give.send(()).unwrap();
        s.settled();
        assert_eq!(s.app.doc.layers.len(), 1);
        assert!(!s.app.toasts.is_up("picture") && s.app.picture_library.is_some());
    }

    /// The names of the files in the library's folder, sorted.
    fn on_disk(s: &Scene) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(&s.folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        ids.sort();
        ids
    }

    fn both_files(ids: &[&String]) -> Vec<String> {
        let mut files: Vec<String> = ids
            .iter()
            .flat_map(|id| [format!("{id}.json"), format!("{id}.png")])
            .collect();
        files.sort();
        files
    }

    impl Scene {
        /// Clicks `text` with `modifiers` held.
        fn click_with(&mut self, text: &str, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::ModifiersChanged(modifiers)]);
            self.click(text);
            self.frame(vec![egui::Event::ModifiersChanged(Default::default())]);
        }

        /// Answers the delete question, open.
        fn confirm(&mut self) {
            self.settled();
            self.click(tr!("DELETE_PICTURE"));
            self.settled();
        }
    }

    #[test]
    fn deleting_two_leaves_the_third_s_files() {
        let mut s = Scene::new("two-of-three");
        let koi = s.made("Koi");
        let dragon = s.made("Dragon");
        let carp = s.made("Carp");
        s.open();
        s.click("Koi");
        s.click_with("Dragon", egui::Modifiers::COMMAND);
        s.key(egui::Key::Delete);
        assert_eq!(on_disk(&s), both_files(&[&koi, &dragon, &carp]));
        s.confirm();
        assert_eq!(on_disk(&s), both_files(&[&carp]));
    }

    #[test]
    fn what_the_search_hides_isnt_deleted() {
        let mut s = Scene::new("hidden");
        s.made("Koi");
        let dragon = s.made("Dragon");
        s.open();
        s.click("Koi");
        s.click_with("Dragon", egui::Modifiers::COMMAND);
        s.click(tr!("SEARCH_PICTURES_HINT"));
        s.frame(vec![egui::Event::Text("koi".into())]);
        s.settled();
        // The click leaves the box, so that the key is the window's.
        s.click(tr!("PICTURE_LIBRARY_TITLE"));
        s.key(egui::Key::Delete);
        s.confirm();
        assert_eq!(on_disk(&s), both_files(&[&dragon]));
    }

    #[test]
    fn shift_click_selects_a_range() {
        let mut s = Scene::new("range");
        // Newest first, those of one time by their ids: sorted by name, the order is known.
        let ids = ["Ant", "Bee", "Cat", "Dog"].map(|name| s.made(name));
        s.open();
        s.click(tr!("SORT_NEWEST"));
        s.settled();
        s.click(tr!("SORT_NAME"));
        s.settled();
        s.click("Ant");
        s.click_with("Cat", egui::Modifiers::SHIFT);
        let shown = s.settled();
        let three = tr_n!("PICTURES_SELECTED", 3).to_string();
        assert!(has(&shown, &three), "{shown:?}");
        s.key(egui::Key::Delete);
        s.confirm();
        assert_eq!(on_disk(&s), both_files(&[&ids[3]]));
    }

    #[test]
    fn the_question_names_the_picture_when_there_is_one() {
        let mut s = Scene::new("named");
        s.made("Koi");
        s.open();
        s.click("Koi");
        s.key(egui::Key::Delete);
        let shown = s.settled();
        assert!(shown.iter().any(|t| t.contains("\"Koi\"?")), "{shown:?}");
    }

    #[test]
    fn a_folder_that_cant_be_read_says_so_in_the_window() {
        let mut s = Scene::new("unreadable");
        std::fs::write(&s.folder, b"").unwrap();
        let shown = s.open();
        assert!(!has(&shown, tr!("NO_PICTURES")), "{shown:?}");
        let path = s.folder.display().to_string();
        assert!(shown.iter().any(|t| t.contains(&path)), "{shown:?}");
        std::fs::remove_file(&s.folder).unwrap();
    }

    #[test]
    fn a_second_export_doesnt_hide_the_first_s_failure() {
        let mut s = Scene::new("exports");
        s.made("Koi");
        let ctx = s.ctx.clone();
        let picture = Item::Generated(s.library().list().pictures.remove(0));
        for path in [s.folder.join("no/such/out.png"), s.folder.join("out.png")] {
            s.app.pick_export_file(&ctx, picture.clone());
            s.app.write_files(&ctx, Purpose::ExportPicture, path);
        }
        let end = Instant::now() + Duration::from_secs(20);
        while !s.app.picture_export.done.is_empty() {
            assert!(Instant::now() < end, "still writing");
            s.app.poll_picture_export();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(s.app.messages.len(), 1, "{:?}", s.app.messages);
        assert!(s.folder.join("out.png").is_file());
    }

    #[test]
    fn a_picture_is_renamed_from_its_key() {
        let mut s = Scene::new("rename");
        s.made("Koi");
        s.open();
        s.click("Koi");
        s.key(egui::Key::F2);
        s.settled();
        // The name is selected: typing replaces it.
        s.frame(vec![egui::Event::Text("Carp".into())]);
        s.key(egui::Key::Enter);
        assert!(has(&s.settled(), "Carp"));
        assert_eq!(s.library().list().pictures[0].details.name, "Carp");
        // Esc leaves the name, and the window open.
        s.click(tr!("RENAME_PICTURE"));
        s.settled();
        s.frame(vec![egui::Event::Text("Pike".into())]);
        s.key(egui::Key::Escape);
        s.settled();
        assert!(s.app.picture_library.is_some());
        assert_eq!(s.library().list().pictures[0].details.name, "Carp");
    }

    #[test]
    fn exporting_copies_the_file_as_it_is() {
        let mut s = Scene::new("export");
        let id = s.made("Koi");
        let ctx = s.ctx.clone();
        let picture = Item::Generated(s.library().list().pictures.remove(0));
        s.app.pick_export_file(&ctx, picture);
        let path = s.folder.join("out.png");
        std::fs::write(&path, b"old").unwrap();
        // Over another file only once agreed.
        s.app
            .on_files(&ctx, Purpose::ExportPicture, vec![path.clone()], false);
        assert!(s.app.overwrite.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        s.app.overwrite = None;
        s.app
            .write_files(&ctx, Purpose::ExportPicture, path.clone());
        let end = Instant::now() + Duration::from_secs(20);
        while !s.app.picture_export.done.is_empty() {
            assert!(Instant::now() < end, "still writing");
            s.app.poll_picture_export();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            std::fs::read(&path).unwrap(),
            s.library().read(&id).unwrap()
        );
        assert!(s.app.messages.is_empty());
    }

    impl Scene {
        fn found(&self) -> Found {
            self.app.found_images().unwrap()
        }

        /// An image fetched before, unlike those of another `shade`.
        fn fetched(&self, description: &str, shade: u8) -> String {
            let mut data = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_pixel(40, 80, image::Rgb([shade, 30, 90]))
                .write_to(&mut data, image::ImageFormat::Gif)
                .unwrap();
            let details = crate::files::found::Details {
                words: vec!["fish pond".into()],
                description: description.into(),
                page: "https://ponds.example/koi".into(),
                site: "ponds.example".into(),
                ..Default::default()
            };
            self.found().add(data.get_ref(), details).unwrap().id
        }
    }

    #[test]
    fn the_filter_shows_each_kind() {
        let mut s = Scene::new("filter");
        s.made("Neon city");
        s.fetched("Koi from above", 1);
        let shown = s.open();
        assert!(has(&shown, "Neon city") && has(&shown, "Koi from above"));
        assert!(!has(&shown, tr!("DELETE_ALL_FOUND_IMAGES")));
        s.click(tr!("SHOW_GENERATED_PICTURES"));
        let shown = s.settled();
        assert!(has(&shown, "Neon city") && !has(&shown, "Koi from above"));
        s.click(tr!("SHOW_FOUND_IMAGES"));
        let shown = s.settled();
        assert!(!has(&shown, "Neon city") && has(&shown, "Koi from above"));
        // By its words and its site too.
        s.click(tr!("SEARCH_PICTURES_HINT"));
        s.frame(vec![egui::Event::Text("pond".into())]);
        assert!(has(&s.settled(), "Koi from above"));
        s.frame(vec![egui::Event::Text("x".into())]);
        assert!(has(&s.settled(), tr!("NO_PICTURES_MATCH")));
    }

    #[test]
    fn a_kind_without_images_says_what_goes_there() {
        let mut s = Scene::new("none-of-a-kind");
        s.made("Neon city");
        s.open();
        s.click(tr!("SHOW_FOUND_IMAGES"));
        assert!(has(&s.settled(), tr!("NO_FOUND_IMAGES")));
        // Nothing to delete.
        s.click(tr!("DELETE_ALL_FOUND_IMAGES"));
        let shown = s.settled();
        assert!(!has(&shown, tr!("DELETE_PICTURES_WARNING")), "{shown:?}");
    }

    #[test]
    fn a_folder_that_cant_be_read_doesnt_hide_those_found() {
        let mut s = Scene::new("one-unreadable");
        std::fs::write(&s.folder, b"").unwrap();
        s.fetched("Koi from above", 1);
        let shown = s.open();
        let path = s.folder.display().to_string();
        assert!(has(&shown, "Koi from above"));
        assert!(shown.iter().any(|t| t.contains(&path)), "{shown:?}");
        std::fs::remove_file(&s.folder).unwrap();
    }

    #[test]
    fn found_ones_have_no_report() {
        let mut s = Scene::new("no-report");
        s.made("Neon city");
        s.fetched("Koi from above", 1);
        s.open();
        s.click("Neon city");
        let shown = s.settled();
        assert!(has(&shown, tr!("REPORT_PICTURE")) && has(&shown, tr!("COPY_PROMPT")));
        assert!(!has(&shown, tr!("OPEN_IMAGE_PAGE")));
        s.click("Koi from above");
        let shown = s.settled();
        for text in [
            tr!("REPORT_PICTURE"),
            tr!("COPY_PROMPT"),
            tr!("RENAME_PICTURE"),
        ] {
            assert!(!has(&shown, text), "{text}");
        }
        let site = tr!("FOUND_IMAGE_FROM_SITE", site = "ponds.example");
        let words = tr!("FOUND_IMAGE_WORDS", words = "fish pond");
        assert!(has(&shown, &site) && has(&shown, &words), "{shown:?}");
        assert!(has(&shown, tr!("OPEN_IMAGE_PAGE")));
        // Nor a name to change.
        s.key(egui::Key::F2);
        s.settled();
        s.frame(vec![egui::Event::Text("Carp".into())]);
        s.key(egui::Key::Enter);
        assert!(has(&s.settled(), "Koi from above"));
    }

    #[test]
    fn delete_all_leaves_the_generated() {
        let mut s = Scene::new("delete-all");
        s.made("Neon city");
        s.fetched("Koi from above", 1);
        s.fetched("Dragon", 2);
        s.open();
        s.click(tr!("SHOW_FOUND_IMAGES"));
        s.settled();
        s.click(tr!("DELETE_ALL_FOUND_IMAGES"));
        let shown = s.settled();
        let count = tr_n!("PICTURE_COUNT", 2).to_string();
        assert!(
            shown.iter().any(|t| t.contains(&count) && t.contains('?')),
            "{shown:?}"
        );
        // Cancel has the focus.
        s.key(egui::Key::Enter);
        s.settled();
        assert_eq!(s.found().list().len(), 2);
        s.click(tr!("DELETE_ALL_FOUND_IMAGES"));
        s.confirm();
        assert!(s.found().list().is_empty());
        assert_eq!(s.kept(), 1);
        assert!(s.app.messages.is_empty());
    }

    #[test]
    fn a_project_keeps_an_image_deleted_from_the_cache() {
        let mut s = Scene::new("project-keeps");
        let id = s.fetched("Koi from above", 1);
        s.open();
        s.click("Koi from above");
        s.click(tr!("ADD_PICTURE_TO_ARTWORK"));
        s.settled();
        let leaves = s.app.doc.leaves();
        assert!(leaves.len() == 1 && leaves[0].layer.name == "Koi from above");
        let data = leaves[0].layer.data.clone();
        assert!(data.is_some());
        s.found().delete(&[id]).unwrap();
        let path = s.folder.with_added_extension("artwork");
        project::save(&s.app.doc, &Default::default(), &path).unwrap();
        let read = project::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(read.doc.leaves()[0].layer.data, data);
    }

    #[test]
    fn both_kinds_are_deleted_at_once() {
        let mut s = Scene::new("both-kinds");
        s.made("Neon city");
        s.fetched("Koi from above", 1);
        s.fetched("Dragon", 2);
        s.open();
        s.click("Neon city");
        s.click_with("Dragon", egui::Modifiers::COMMAND);
        s.key(egui::Key::Delete);
        s.confirm();
        assert_eq!((s.kept(), s.found().list().len()), (0, 1));
        assert_eq!(s.found().list()[0].details.description, "Koi from above");
    }
}
