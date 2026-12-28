//! What the plugin and template managers share: their title bar, the indexes of their
//! repositories, downloaded in the background, the drop-down picking the repository shown,
//! and the Repositories tab.

use std::thread::JoinHandle;

use egui::Ui;

use crate::app::{button_width, danger_button, text_width};
use crate::i18n::{tr, tr_n};
use crate::render::effects::repository::{self as plugins, Repository, Saved};
use crate::template::repository::{self as templates, Index};
use crate::ui::callout::{Tone, callout};
use crate::ui::tokens::{BLOCK_GAP, DIALOG_ROW_GAP, TABLE_COLUMN_GAP};

/// Width of the field taking a repository's address.
const URL_WIDTH: f32 = 420.0;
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

/// A repository's index, as a manager lists it.
pub trait Listing: Send + Sized + 'static {
    /// Downloads and reads the index at `url`, else the copy saved when it last loaded.
    fn fetch(url: &str) -> Result<Self, String>;
    /// Why it is the copy saved when it last loaded, if it is.
    fn saved(&self) -> Option<&Saved>;
    /// The repository's name.
    fn name(&self) -> &str;
    /// How many items it offers, as the Repositories tab says it.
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

    /// What the Repositories tab says of it, once read: how many items it offers, and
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

    /// The name of the repository at `url`: its index's, else its address.
    fn name_or(&self, url: &str) -> String {
        match self {
            Fetch::Ready(index) => index.name().to_owned(),
            _ => url.to_owned(),
        }
    }
}

/// The texts of a manager's Repositories tab, translated.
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

/// What the user asked in the Repositories tab.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    /// To add the repository typed in.
    Add,
    /// To remove the repository at this index.
    Remove(usize),
}

/// The Repositories tab: what a repository is, the field taking the address of a repository to add (`adding`:
/// one is being downloaded; `error`: why the last one could not be added), then the
/// repositories (`repos`: their addresses and indexes), to remove. `id` is the grid's.
pub fn tab<T: Listing>(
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
        .max_height(ui.available_height())
        .auto_shrink([false, true])
        .show(ui, |ui| {
            const GAP: f32 = TABLE_COLUMN_GAP;
            let right = ui.max_rect().right();
            let height = ui.spacing().interact_size.y;
            // The status column is as wide as its widest text, Remove sits at the right
            // edge, and the address takes the width left.
            let mut status = text_width(ui, texts.status, egui::TextStyle::Body);
            for (text, _) in repos.iter().filter_map(|(_, fetch)| fetch.status()) {
                status = status.max(text_width(ui, &text, egui::TextStyle::Body));
            }
            let status = status.max(height);
            let button = button_width(ui, tr!("REMOVE_REPOSITORY"));
            let left = egui::Layout::left_to_right(egui::Align::Center);
            let mut address = 0.0;
            egui::Grid::new(id)
                .num_columns(4)
                .spacing([GAP, DIALOG_ROW_GAP])
                .striped(true)
                .show(ui, |ui| {
                    ui.strong(texts.name);
                    address = (right - ui.cursor().left() - status - button - 2.0 * GAP).max(0.0);
                    for (width, header) in
                        [(address, tr!("REPOSITORY_ADDRESS")), (status, texts.status)]
                    {
                        ui.allocate_ui_with_layout(egui::vec2(width, height), left, |ui| {
                            ui.set_min_width(width);
                            ui.strong(header);
                        });
                    }
                    ui.end_row();
                    for (i, (url, fetch)) in repos.iter().enumerate() {
                        match fetch {
                            Fetch::Ready(index) => ui.label(index.name()),
                            _ => ui.label("?"),
                        };
                        ui.allocate_ui_with_layout(egui::vec2(address, height), left, |ui| {
                            ui.set_min_width(address);
                            let text = egui::RichText::new(*url).weak();
                            ui.add(egui::Label::new(text).truncate())
                                .on_hover_text(*url);
                        });
                        match fetch.status() {
                            None => {
                                ui.spinner();
                            }
                            Some((text, None)) => {
                                ui.weak(text);
                            }
                            Some((text, Some(hint))) => {
                                ui.weak(text).on_hover_text(hint);
                            }
                        }
                        if ui.add(danger_button(tr!("REMOVE_REPOSITORY"))).clicked() {
                            action = Action::Remove(i);
                        }
                        ui.end_row();
                    }
                });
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
        // The Repositories tab: its count, marked as the saved copy, why on hover.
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
}
