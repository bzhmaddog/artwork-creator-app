//! What the plugin and template managers share: their title bar, the indexes of their
//! repositories, downloaded in the background, and the drop-down picking the repository
//! shown; and the tabs of Preferences that add and remove those repositories ([Editor]).

use std::thread::JoinHandle;

use egui::Ui;

use crate::app::{button_width, danger_button, text_width};
use crate::i18n::{tr, tr_n};
use crate::render::effects::plugin::Settings;
use crate::render::effects::repository::{self as plugins, Repository, Saved};
use crate::template::repository::{self as templates, Index, Repositories};
use crate::ui::callout::{Tone, callout};
use crate::ui::tokens::{BLOCK_GAP, DIALOG_ROW_GAP, TABLE_COLUMN_GAP};

/// Width of the field taking a repository's address.
const URL_WIDTH: f32 = 420.0;
/// The least width a long name leaves to the address in the repositories' table.
const MIN_ADDRESS_WIDTH: f32 = 120.0;
/// Width of the drop-down of repositories.
const SOURCE_WIDTH: f32 = 260.0;

/// A manager's (or Preferences') title, with the cross closing it at the right; whether it
/// was clicked.
pub fn title_bar(ui: &mut Ui, title: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = crate::ui::panels::cross_button(ui, tr!("CLOSE")).clicked();
        });
    });
    close
}

/// The line under a window's title and tabs, and the room between it and the contents.
pub fn header_line(ui: &mut Ui) {
    ui.separator();
    ui.add_space(crate::ui::tokens::HEADER_GAP);
}

/// A repository's index, as a manager and Preferences list it.
pub trait Listing: Send + Sized + 'static {
    /// Downloads and reads the index at `url`, else the copy saved when it last loaded.
    fn fetch(url: &str) -> Result<Self, String>;
    /// Why it is the copy saved when it last loaded, if it is.
    fn saved(&self) -> Option<&Saved>;
    /// The repository's name.
    fn name(&self) -> &str;
    /// How many items it offers, as its tab of Preferences says it.
    fn count(&self) -> String;
}

impl Listing for Repository {
    fn fetch(url: &str) -> Result<Self, String> {
        plugins::fetch_or_saved(url)
    }

    fn saved(&self) -> Option<&Saved> {
        self.saved.as_ref()
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn count(&self) -> String {
        tr_n!("REPOSITORY_PLUGIN_COUNT", self.plugins.len()).to_string()
    }
}

impl Listing for Index {
    fn fetch(url: &str) -> Result<Self, String> {
        templates::fetch_or_saved(url)
    }

    fn saved(&self) -> Option<&Saved> {
        self.saved.as_ref()
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn count(&self) -> String {
        tr_n!("REPOSITORY_TEMPLATE_COUNT", self.templates.len()).to_string()
    }
}

/// A repository's index: being downloaded, read, or why it could not be.
pub enum Fetch<T> {
    Loading(JoinHandle<Result<T, String>>),
    Ready(T),
    Failed(String),
}

impl<T: Listing> Fetch<T> {
    pub fn start(url: &str) -> Self {
        let url = url.to_owned();
        Fetch::Loading(std::thread::spawn(move || T::fetch(&url)))
    }

    /// Takes the result of a finished download.
    pub fn update(&mut self) {
        if let Fetch::Loading(h) = self
            && h.is_finished()
        {
            let Fetch::Loading(h) = std::mem::replace(self, Fetch::Failed(String::new())) else {
                unreachable!()
            };
            *self = match h.join().unwrap_or_else(|_| Err("stopped".into())) {
                Ok(r) => Fetch::Ready(r),
                Err(e) => Fetch::Failed(e),
            };
        }
    }

    /// What its tab of Preferences says of it, once read: how many items it offers, and
    /// whether that is the copy saved, with why (on hover); or that it can't be read.
    fn status(&self) -> Option<(String, Option<String>)> {
        Some(match self {
            Fetch::Loading(_) => return None,
            Fetch::Ready(index) => match index.saved() {
                Some(saved) => (
                    tr!("REPOSITORY_STATUS_SAVED", count = index.count()),
                    Some(saved_hint(saved)),
                ),
                None => (index.count(), None),
            },
            Fetch::Failed(e) => (tr!("REPOSITORY_STATUS_FAILED").to_owned(), Some(e.clone())),
        })
    }

    /// The repository's name in its table, `?` until its index is read.
    fn label(&self) -> &str {
        match self {
            Fetch::Ready(index) => index.name(),
            _ => "?",
        }
    }

    /// The name of the repository at `url`: its index's, else its address.
    fn name_or(&self, url: &str) -> String {
        match self {
            Fetch::Ready(index) => index.name().to_owned(),
            _ => url.to_owned(),
        }
    }
}

/// The texts of a repositories tab, translated.
pub struct Texts<'a> {
    /// What a repository is and what adding one does, at the top.
    pub intro: &'a str,
    /// The hint of the field taking a repository's address.
    pub hint: &'a str,
    /// Said when there are no repositories.
    pub empty: &'a str,
    /// The headers of the name and status columns.
    pub name: &'a str,
    pub status: &'a str,
}

/// The user's repositories of a kind (of plugins or of templates), as kept.
pub trait Store {
    type List: Listing;
    /// The id of its table.
    const ID: &'static str;
    /// The addresses, in the order added.
    fn addresses(&self) -> Vec<String>;
    /// Adds the repository at `url`, saved at once.
    fn add_saved(&mut self, url: &str);
    /// Removes the repository at `url`, saved at once; what came from it stays installed.
    fn remove_saved(&mut self, url: &str);
    /// The address to list for the one typed, `url`.
    fn current(url: &str) -> &str {
        url
    }
    /// Downloads and reads the index at `url`, never a saved copy.
    fn read_index(url: &str) -> Result<Self::List, String>;
    fn texts() -> Texts<'static>;
    /// Why the repository at `url` can't be added.
    fn invalid(url: &str, error: &str) -> String;
}

impl Store for Settings {
    type List = Repository;
    const ID: &'static str = "plugin_repositories";

    fn addresses(&self) -> Vec<String> {
        self.repositories()
    }

    // Read again first: the file holds the plugins allowed too, which may have changed.
    fn add_saved(&mut self, url: &str) {
        self.reload();
        self.add_repository(url);
        self.save();
    }

    fn remove_saved(&mut self, url: &str) {
        self.reload();
        self.remove_repository(url);
        self.save();
    }

    /// The official repository's former address is read as its current one, so that it
    /// can't be listed twice.
    fn current(url: &str) -> &str {
        plugins::current(url)
    }

    fn read_index(url: &str) -> Result<Repository, String> {
        plugins::fetch(url)
    }

    fn texts() -> Texts<'static> {
        Texts {
            intro: tr!("PLUGIN_REPOSITORIES_INTRO"),
            hint: tr!("REPOSITORY_URL_HINT"),
            empty: tr!("NO_REPOSITORIES"),
            name: tr!("PLUGIN_NAME"),
            status: tr!("REPOSITORY_PLUGINS"),
        }
    }

    fn invalid(url: &str, error: &str) -> String {
        tr!("REPOSITORY_INVALID", url = url, error = error)
    }
}

impl Store for Repositories {
    type List = Index;
    const ID: &'static str = "template_repositories";

    fn addresses(&self) -> Vec<String> {
        self.list()
    }

    fn add_saved(&mut self, url: &str) {
        self.reload();
        self.add(url);
        self.save();
    }

    fn remove_saved(&mut self, url: &str) {
        self.reload();
        self.remove(url);
        self.save();
    }

    fn read_index(url: &str) -> Result<Index, String> {
        templates::fetch(url)
    }

    fn texts() -> Texts<'static> {
        Texts {
            intro: tr!("TEMPLATE_REPOSITORIES_INTRO"),
            hint: tr!("TEMPLATE_REPOSITORY_URL_HINT"),
            empty: tr!("NO_TEMPLATE_REPOSITORIES"),
            name: tr!("REPOSITORY_NAME"),
            status: tr!("REPOSITORY_TEMPLATES"),
        }
    }

    fn invalid(url: &str, error: &str) -> String {
        tr!("TEMPLATE_REPOSITORY_INVALID", url = url, error = error)
    }
}

/// A repository being added: its address, and its index being downloaded.
type Adding<T> = (String, JoinHandle<Result<T, String>>);

/// A tab of Preferences: the repositories of a kind, to add or remove.
pub struct Editor<S: Store> {
    store: S,
    /// The repositories and their indexes, downloaded the first time the tab is shown.
    repos: Option<Vec<(String, Fetch<S::List>)>>,
    /// The address typed in, of a repository to add.
    new_repo: String,
    adding: Option<Adding<S::List>>,
    /// Why the repository typed in could not be added.
    add_error: Option<String>,
}

impl<S: Store> Editor<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            repos: None,
            new_repo: String::new(),
            adding: None,
            add_error: None,
        }
    }

    /// Takes the results of the downloads that finished, and asks for a repaint while
    /// some go on; whether a repository was added. To call each frame, whichever tab is
    /// shown.
    pub fn update(&mut self, ctx: &egui::Context) -> bool {
        let mut added = false;
        for (_, fetch) in self.repos.iter_mut().flatten() {
            fetch.update();
        }
        if self.adding.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (url, handle) = self.adding.take().unwrap();
            match handle.join().unwrap_or_else(|_| Err("stopped".into())) {
                Ok(index) => {
                    self.store.add_saved(&url);
                    (self.repos.get_or_insert_default()).push((url, Fetch::Ready(index)));
                    self.new_repo.clear();
                    added = true;
                }
                Err(e) => self.add_error = Some(S::invalid(&url, &e)),
            }
        }
        let loading = |(_, fetch): &(String, Fetch<S::List>)| matches!(fetch, Fetch::Loading(_));
        if self.adding.is_some() || self.repos.iter().flatten().any(loading) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        added
    }

    /// Adds the repository typed in, once its index is read.
    fn add(&mut self) {
        let url = S::current(self.new_repo.trim()).to_owned();
        self.add_error = None;
        if url.is_empty() {
            return;
        }
        if self.repos.iter().flatten().any(|(r, _)| *r == url) {
            self.add_error = Some(tr!("REPOSITORY_ALREADY_ADDED").to_owned());
            return;
        }
        let fetch = url.clone();
        self.adding = Some((url, std::thread::spawn(move || S::read_index(&fetch))));
    }

    /// The tab's contents; whether a repository was removed.
    pub fn show(&mut self, ui: &mut Ui) -> bool {
        let store = &self.store;
        let repos = self.repos.get_or_insert_with(|| {
            // The spinners of those being downloaded turn from the next frame.
            ui.ctx().request_repaint();
            (store.addresses().into_iter())
                .map(|url| (url.clone(), Fetch::start(&url)))
                .collect()
        });
        let shown: Vec<_> = repos.iter().map(|(url, f)| (url.as_str(), f)).collect();
        let action = tab(
            ui,
            S::ID,
            &mut self.new_repo,
            self.adding.is_some(),
            self.add_error.as_deref(),
            &shown,
            &S::texts(),
        );
        match action {
            Action::None => false,
            Action::Add => {
                self.add();
                // Its result is looked for from the next frame.
                ui.ctx().request_repaint();
                false
            }
            Action::Remove(i) => {
                let (url, _) = repos.remove(i);
                self.store.remove_saved(&url);
                true
            }
        }
    }
}

/// What the user asked in a repositories tab.
#[derive(Debug, PartialEq)]
enum Action {
    None,
    /// To add the repository typed in.
    Add,
    /// To remove the repository at this index.
    Remove(usize),
}

/// A repositories tab's contents: what a repository is, the field taking the address of a
/// repository to add (`adding`: one is being downloaded; `error`: why the last one could not be added), then the
/// repositories (`repos`: their addresses and indexes), to remove. `id` is the table's.
fn tab<T: Listing>(
    ui: &mut Ui,
    id: &str,
    new_repo: &mut String,
    adding: bool,
    error: Option<&str>,
    repos: &[(&str, &Fetch<T>)],
    texts: &Texts,
) -> Action {
    let mut action = Action::None;
    if !texts.intro.is_empty() {
        callout(ui, Tone::Info, texts.intro);
        ui.add_space(BLOCK_GAP);
    }
    ui.horizontal(|ui| {
        let field = ui.add_enabled(
            !adding,
            egui::TextEdit::singleline(new_repo)
                .hint_text(texts.hint)
                .desired_width(URL_WIDTH),
        );
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if adding {
            ui.spinner();
        } else if ui.button(tr!("ADD_REPOSITORY")).clicked() || enter {
            action = Action::Add;
        }
    });
    if let Some(e) = error {
        ui.add_space(BLOCK_GAP);
        callout(ui, Tone::Warning, e);
    }
    ui.add_space(BLOCK_GAP);
    if repos.is_empty() {
        callout(ui, Tone::Info, texts.empty);
        return action;
    }
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(ui.available_height())
        .auto_shrink([false, true])
        .show(ui, |ui| {
            const GAP: f32 = TABLE_COLUMN_GAP;
            let right = ui.max_rect().right();
            let height = ui.spacing().interact_size.y;
            // The name and status columns are as wide as their widest text, Remove sits at the
            // right edge, and the address takes the width left (a very long name leaves it
            // some). All known before drawing: the window never grows, even for a frame.
            let mut status = text_width(ui, texts.status, egui::TextStyle::Body);
            for (text, _) in repos.iter().filter_map(|(_, fetch)| fetch.status()) {
                status = status.max(text_width(ui, &text, egui::TextStyle::Body));
            }
            // Whole points: a fraction, rounded up in each cell, would widen the row.
            let status = status.max(height).ceil();
            let button = button_width(ui, tr!("REMOVE_REPOSITORY")).ceil();
            let left = egui::Layout::left_to_right(egui::Align::Center);
            let mut name = text_width(ui, texts.name, egui::TextStyle::Body);
            for (_, fetch) in repos {
                name = name.max(text_width(ui, fetch.label(), egui::TextStyle::Body));
            }
            let room = right - ui.max_rect().left() - status - button - 3.0 * GAP;
            let name = name.ceil().min(room - MIN_ADDRESS_WIDTH).max(0.0);
            let address = (room - name).floor().max(0.0);
            // A cell of its column's width, whatever it holds.
            let cell = |ui: &mut Ui, width: f32, add: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(egui::vec2(width, height), left, |ui| {
                    ui.set_min_width(width);
                    add(ui);
                });
            };
            // Not a grid: it places its columns by the widths they had the frame before,
            // and would push the window out when a list just read changes them.
            let row = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    add(ui);
                });
            };
            ui.spacing_mut().item_spacing.y = DIALOG_ROW_GAP;
            row(ui, &mut |ui| {
                for (width, header) in [
                    (name, texts.name),
                    (address, tr!("REPOSITORY_ADDRESS")),
                    (status, texts.status),
                ] {
                    cell(ui, width, &mut |ui| {
                        ui.strong(header);
                    });
                }
            });
            for (i, (url, fetch)) in repos.iter().enumerate() {
                // Every other row striped, as a grid's.
                if i % 2 == 0 {
                    let size = egui::vec2(right - ui.cursor().left(), height);
                    let stripe = egui::Rect::from_min_size(ui.cursor().min, size)
                        .expand2(egui::vec2(2.0, DIALOG_ROW_GAP / 2.0));
                    let color = ui.visuals().faint_bg_color;
                    ui.painter().rect_filled(stripe, 2.0, color);
                }
                row(ui, &mut |ui| {
                    cell(ui, name, &mut |ui| {
                        ui.add(egui::Label::new(fetch.label()).truncate());
                    });
                    cell(ui, address, &mut |ui| {
                        let text = egui::RichText::new(*url).weak();
                        ui.add(egui::Label::new(text).truncate())
                            .on_hover_text(*url);
                    });
                    cell(ui, status, &mut |ui| match fetch.status() {
                        None => {
                            ui.spinner();
                        }
                        Some((text, None)) => {
                            ui.weak(text);
                        }
                        Some((text, Some(hint))) => {
                            ui.weak(text).on_hover_text(hint);
                        }
                    });
                    if ui.add(danger_button(tr!("REMOVE_REPOSITORY"))).clicked() {
                        action = Action::Remove(i);
                    }
                });
            }
        });
    action
}

/// Why a list is the copy saved when it last loaded, and how old that copy is.
fn saved_hint(saved: &Saved) -> String {
    tr!(
        "REPOSITORY_SAVED_HINT",
        error = saved.error,
        age = crate::i18n::time_ago(saved.at)
    )
}

/// The note above a manager's list when it is the copy saved: `text`, the manager's
/// own, filled with the address `url`, why it couldn't be read and how old the copy is.
pub fn saved_note(ui: &mut Ui, saved: &Saved, text: &str, url: &str) {
    let text = crate::i18n::fill(
        text,
        &[
            ("url", &url as &dyn std::fmt::Display),
            ("error", &saved.error),
            ("age", &crate::i18n::time_ago(saved.at)),
        ],
    );
    callout(ui, Tone::Warning, &text);
    ui.add_space(BLOCK_GAP);
}

/// The drop-down of the repositories (`repos`: their addresses and indexes), `current`
/// shown; the address of the one picked, if one is. `id` is the drop-down's.
pub fn source_picker<'a, T: Listing>(
    ui: &mut Ui,
    id: &str,
    repos: impl Iterator<Item = (&'a str, &'a Fetch<T>)> + Clone,
    current: &str,
) -> Option<String> {
    let selected = (repos.clone())
        .find(|(url, _)| *url == current)
        .map(|(url, fetch)| fetch.name_or(url));
    let mut picked = None;
    egui::ComboBox::from_id_salt(id)
        .width(SOURCE_WIDTH)
        .selected_text(selected.unwrap_or_default())
        .show_ui(ui, |ui| {
            for (url, fetch) in repos {
                if ui
                    .selectable_label(url == current, fetch.name_or(url))
                    .on_hover_text(url)
                    .clicked()
                {
                    picked = Some(url.to_owned());
                }
            }
        })
        .response
        .on_hover_text(current);
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts `add_contents` draws.
    fn drawn(add_contents: impl FnMut(&mut Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut add_contents = add_contents;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| add_contents(ui));
        out.textures_delta.clear();
        (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_saved_copy_is_told_with_why_and_how_old_it_is() {
        let url = "https://example.com/plugins.json";
        let mut list = plugins::parse(r#"{"format": 1, "name": "Saved", "plugins": []}"#).unwrap();
        list.saved = Some(Saved {
            at: std::time::SystemTime::now(),
            error: "timed out".into(),
        });
        let fetch = Fetch::Ready(list);
        // Its tab of Preferences: its count, marked as the saved copy, why on hover.
        let (status, hint) = fetch.status().unwrap();
        let count = tr_n!("REPOSITORY_PLUGIN_COUNT", 0);
        assert_eq!(status, tr!("REPOSITORY_STATUS_SAVED", count = count));
        assert!(hint.unwrap().contains("timed out"));
        let texts = Texts {
            intro: "",
            hint: "",
            empty: "",
            name: "Name",
            status: "Plugins",
        };
        let Fetch::Ready(list) = &fetch else {
            unreachable!()
        };
        let saved = list.saved.as_ref().unwrap();
        let shown = drawn(|ui| {
            let action = tab(
                ui,
                "repos",
                &mut String::new(),
                false,
                None,
                &[(url, &fetch)],
                &texts,
            );
            assert_eq!(action, Action::None);
            // The note above the list: the manager's text, filled.
            saved_note(ui, saved, "{url}: {error} ({age})", url);
        });
        assert!(shown.contains(&status));
        let note = format!("{url}: timed out ({})", tr!("TIME_AGO_JUST_NOW"));
        assert!(shown.contains(&note), "{shown:?}");
        // Read from the repository: its count alone, nothing on hover.
        let mut list = list.clone();
        list.saved = None;
        assert_eq!(Fetch::Ready(list).status(), Some((count, None)));
    }

    /// Runs one frame of `editor` as Preferences shows it: whether it changed, and where
    /// each text is.
    fn frame<S: Store>(
        ctx: &egui::Context,
        editor: &mut Editor<S>,
        events: Vec<egui::Event>,
    ) -> (bool, Vec<(String, egui::Rect)>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 400.0),
            )),
            events,
            ..Default::default()
        };
        let mut changed = false;
        let mut out = ctx.run_ui(input, |ui| {
            // egui may run a frame twice, to lay it out again.
            changed |= editor.update(ui.ctx());
            changed |= editor.show(ui);
        });
        out.textures_delta.clear();
        let texts = (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    egui::Rect::from_min_size(t.pos, t.galley.size()),
                )),
                _ => None,
            })
            .collect();
        (changed, texts)
    }

    fn find(texts: &[(String, egui::Rect)], text: &str) -> Option<egui::Rect> {
        texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// A click on `text`; whether it changed the repositories.
    fn click<S: Store>(ctx: &egui::Context, editor: &mut Editor<S>, text: &str) -> bool {
        frame(ctx, editor, Vec::new());
        let (_, texts) = frame(ctx, editor, Vec::new());
        let pos = find(&texts, text).unwrap().center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, editor, vec![egui::Event::PointerMoved(pos)]);
        frame(ctx, editor, vec![press(true)]);
        frame(ctx, editor, vec![press(false)]).0
    }

    /// Frames until nothing is being downloaded; whether one was added.
    fn wait<S: Store>(ctx: &egui::Context, editor: &mut Editor<S>) -> bool {
        let mut changed = false;
        for _ in 0..500 {
            changed |= frame(ctx, editor, Vec::new()).0;
            let mut repos = editor.repos.iter().flatten();
            if editor.adding.is_none() && !repos.any(|(_, f)| matches!(f, Fetch::Loading(_))) {
                return changed;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never done");
    }

    /// A new folder of this test's own.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn repositories_are_added_once_refused_when_unreadable_and_removed() {
        let dir = folder("editor-templates");
        let index = r#"{"format": 1, "name": "Local", "templates": []}"#;
        let base = plugins::serve(vec![("templates.json", index.as_bytes().to_vec())]);
        let ok = format!("{base}templates.json");
        let file = dir.join("repos.json");
        let mut store = Repositories::read_from(Some(file.clone()));
        store.remove(templates::OFFICIAL);
        store.save();
        let ctx = egui::Context::default();
        let mut e = Editor::new(store);
        let (_, texts) = frame(&ctx, &mut e, Vec::new());
        assert!(find(&texts, tr!("NO_TEMPLATE_REPOSITORIES")).is_some());
        // Add reads the index first, then keeps the repository, saved.
        e.new_repo = format!(" {ok} ");
        click(&ctx, &mut e, tr!("ADD_REPOSITORY"));
        assert!(wait(&ctx, &mut e), "said to be added");
        assert_eq!(e.repos.as_ref().unwrap().len(), 1);
        assert!(e.new_repo.is_empty() && e.add_error.is_none());
        assert_eq!(Repositories::read_from(Some(file.clone())).list(), [&*ok]);
        // The same one again is refused at once.
        e.new_repo = ok.clone();
        click(&ctx, &mut e, tr!("ADD_REPOSITORY"));
        assert_eq!(
            e.add_error.as_deref(),
            Some(tr!("REPOSITORY_ALREADY_ADDED"))
        );
        assert!(e.adding.is_none());
        // One whose index can't be read isn't kept, and why is said.
        e.new_repo = format!("{base}gone.json");
        click(&ctx, &mut e, tr!("ADD_REPOSITORY"));
        assert!(!wait(&ctx, &mut e));
        assert_eq!(e.repos.as_ref().unwrap().len(), 1);
        let (_, texts) = frame(&ctx, &mut e, Vec::new());
        assert!(find(&texts, e.add_error.as_deref().unwrap()).is_some());
        // Remove forgets it.
        assert!(click(&ctx, &mut e, tr!("REMOVE_REPOSITORY")));
        assert!(e.repos.as_ref().unwrap().is_empty());
        assert!(Repositories::read_from(Some(file)).list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plugin_repositories_keep_what_else_their_file_holds() {
        let dir = folder("editor-plugins");
        let index = r#"{"format": 1, "name": "Local", "plugins": []}"#;
        let base = plugins::serve(vec![("plugins.json", index.as_bytes().to_vec())]);
        let ok = format!("{base}plugins.json");
        let file = dir.join("plugins.json");
        let mut store = Settings::read_from(Some(file.clone()));
        store.remove_repository(plugins::OFFICIAL);
        store.save();
        let ctx = egui::Context::default();
        let mut e = Editor::new(store);
        e.new_repo = ok.clone();
        click(&ctx, &mut e, tr!("ADD_REPOSITORY"));
        // A plugin disabled elsewhere meanwhile stays so.
        let plugin = dir.join("some.py");
        let mut elsewhere = Settings::read_from(Some(file.clone()));
        elsewhere.set_disabled(&plugin, true);
        elsewhere.save();
        wait(&ctx, &mut e);
        assert!(click(&ctx, &mut e, tr!("REMOVE_REPOSITORY")));
        let saved = Settings::read_from(Some(file));
        assert!(saved.repositories().is_empty() && saved.is_disabled(&plugin));
        // The official repository's former address is its current one: not added twice.
        let official = plugins::parse(index).unwrap();
        e.repos = Some(vec![(plugins::OFFICIAL.into(), Fetch::Ready(official))]);
        e.new_repo = plugins::OFFICIAL_BEFORE.into();
        e.add();
        assert!(e.add_error.is_some() && e.adding.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_table_never_goes_past_the_width_given_while_its_repositories_load() {
        type State = fn() -> Fetch<Index>;
        let loading: State = || {
            Fetch::Loading(std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(1));
                Err("late".into())
            }))
        };
        let failed: State = || Fetch::Failed("gone".into());
        let short: State = || Fetch::Ready(index_named("Some community templates"));
        let long: State = || Fetch::Ready(index_named(&"A very long repository name ".repeat(6)));
        let states = [loading, failed, short, long];
        for (i, first) in states.iter().enumerate() {
            for (k, second) in states.iter().enumerate() {
                let mut e = Editor::new(Repositories::read_from(None));
                let url = |n: usize| format!("http://127.0.0.1:41{n}37/a/long/enough/path/t.json");
                e.repos = Some(vec![(url(i), first()), (url(k), second())]);
                let ctx = egui::Context::default();
                for _ in 0..3 {
                    let mut width = 0.0;
                    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                        let room = egui::vec2(640.0, 400.0);
                        let shown = ui.allocate_ui(room, |ui| {
                            e.show(ui);
                            ui.min_rect().width()
                        });
                        width = shown.inner;
                    });
                    out.textures_delta.clear();
                    assert!(width <= 640.0, "{width} with states {i} and {k}");
                }
            }
        }
    }

    fn index_named(name: &str) -> Index {
        let json = serde_json::json!({"format": 1, "name": name, "templates": []});
        templates::parse(&json.to_string(), "http://127.0.0.1/t.json").unwrap()
    }

    #[test]
    fn the_remove_buttons_line_up() {
        let index = r#"{"format": 1, "name": "Local", "templates": []}"#;
        let base = plugins::serve(vec![("templates.json", index.as_bytes().to_vec())]);
        let mut e = Editor::new(Repositories::read_from(None));
        let start = |name: &str| {
            let url = format!("{base}{name}");
            (url.clone(), Fetch::start(&url))
        };
        e.repos = Some(vec![start("gone.json"), start("templates.json")]);
        let ctx = egui::Context::default();
        wait(&ctx, &mut e);
        let mut first = None;
        for _ in 0..4 {
            let (_, texts) = frame(&ctx, &mut e, Vec::new());
            let removes: Vec<_> = (texts.iter())
                .filter(|(t, _)| t == tr!("REMOVE_REPOSITORY"))
                .map(|(_, r)| (r.left(), r.right()))
                .collect();
            assert_eq!(removes.len(), 2);
            assert_eq!(removes[0], removes[1]);
            assert!(removes[0].1 <= 640.0, "in the window");
            let failed = find(&texts, tr!("REPOSITORY_STATUS_FAILED")).unwrap();
            assert!(failed.right() < removes[0].0);
            // The same place from one frame to the next.
            assert_eq!(*first.get_or_insert(removes[0]), removes[0]);
        }
    }
}
