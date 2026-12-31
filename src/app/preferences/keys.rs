//! The keys in Preferences' Assistant tab, the assistant's and the pictures' alike: one that both
//! use is known, changed and removed for both. They are read and written on a thread of their
//! own, as the system's store may wait for the user, and what was typed for one isn't kept.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use super::CHOICE_WIDTH;
use crate::app::danger_button;
use crate::assistant::KeyUse;
use crate::assistant::keys::{Place, Store, Stored};
use crate::i18n::tr;
use crate::ui::callout::{Tone, callout};

/// What is known of the keys, by the name they are kept under, and what goes on for them.
/// Dropped, a key being saved still is.
pub(super) struct Keys {
    store: Option<Arc<Store>>,
    work: Option<KeyWork>,
    known: BTreeMap<&'static str, Known>,
    /// The key just set or removed: what was found with the one before no longer counts.
    changed: Option<&'static str>,
    /// The key just removed: the app ends what still uses it.
    removed: Option<&'static str>,
}

#[derive(Default)]
struct Known {
    /// The number of the last thing asked about it: what the earlier ones gave no longer
    /// matters.
    asked: usize,
    /// None until known.
    found: Option<Found>,
    /// Whether there was one when the window was opened, or may have been (see
    /// [may_be_set]), once known: it is read before it can be changed.
    had: Option<bool>,
}

/// What is known of a key, if there is one, or what went wrong.
pub(super) type Found = Result<Option<Stored>, String>;

/// Something done on a thread. Dropped, it is told to stop and its result is ignored.
pub(super) struct Job<T> {
    result: Receiver<T>,
    pub(super) stop: Arc<AtomicBool>,
}

/// The thread that reads and changes the keys, one after the other. It ends with this, once
/// all that was asked is done.
pub(super) struct KeyWork {
    pub(super) asked: Sender<(usize, &'static str, KeyChange)>,
    pub(super) done: Receiver<(usize, &'static str, Found)>,
    /// The number of the last thing asked.
    pub(super) last: usize,
}

pub(super) enum KeyChange {
    /// None: only what is known of the key.
    Find,
    /// The key and what it is for.
    Set(String, KeyUse),
    Remove,
}

/// The field taking a key.
pub(super) struct KeyField<'a> {
    pub(super) id: egui::Id,
    pub(super) key: &'static str,
    pub(super) typed: &'a mut String,
    pub(super) of: KeyUse,
    /// Nothing works without one.
    pub(super) needed: bool,
    /// What to say of a key that is also used elsewhere.
    pub(super) shared: Option<&'static str>,
    /// Say where the key is kept.
    pub(super) says_place: bool,
}

/// What was asked in a key's row.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Asked {
    Save,
    Remove,
}

impl<T: Send + 'static> Job<T> {
    pub(super) fn start(
        ctx: &egui::Context,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> Self {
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
    pub(super) fn ended(&self, or: impl FnOnce() -> T) -> Option<T> {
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
        let (asked, received) = mpsc::channel::<(usize, &'static str, KeyChange)>();
        let (sender, done) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (number, key, change) in received {
                let found = change.make(key, keys.as_deref());
                let _ = sender.send((number, key, found));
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

impl KeyChange {
    /// Makes the change; what is then known of the key.
    fn make(self, id: &str, keys: Option<&Store>) -> Found {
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

/// The key can be used.
pub(super) fn is_set(found: &Found) -> bool {
    matches!(found, Ok(Some(_)))
}

/// There is a key, or there may be one that couldn't be read.
pub(super) fn may_be_set(found: &Found) -> bool {
    !matches!(found, Ok(None))
}

/// Takes the key typed out of what egui remembers of its field, to undo.
pub(super) fn forget_typed(ctx: &egui::Context, field: egui::Id) {
    ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(field));
}

impl Keys {
    pub(super) fn new(store: Option<Arc<Store>>) -> Self {
        Self {
            store,
            work: None,
            known: BTreeMap::new(),
            changed: None,
            removed: None,
        }
    }

    /// Where they are, to read one on another thread.
    pub(super) fn store(&self) -> Option<Arc<Store>> {
        self.store.clone()
    }

    /// The thread, to know what it still finds once the window is closed.
    pub(super) fn into_work(self) -> Option<KeyWork> {
        self.work
    }

    /// What is known of a key; None until it is.
    pub(super) fn found(&self, key: &str) -> Option<&Found> {
        self.known.get(key)?.found.as_ref()
    }

    /// Whether there was one, or may have been, when the window was opened.
    pub(super) fn had(&self, key: &str) -> Option<bool> {
        self.known.get(key)?.had
    }

    /// The number of the last thing asked about a key.
    pub(super) fn asked(&self, key: &str) -> Option<usize> {
        self.known.get(key).map(|known| known.asked)
    }

    /// Something asked about the key isn't done.
    pub(super) fn is_pending(&self, key: &str) -> bool {
        self.known.get(key).is_some_and(|k| k.found.is_none())
    }

    /// Takes the results that have come.
    pub(super) fn update(&mut self) {
        let Some(work) = &self.work else {
            return;
        };
        loop {
            match work.done.try_recv() {
                Ok((number, key, found)) => {
                    let known = self.known.entry(key).or_default();
                    known.had.get_or_insert(may_be_set(&found));
                    if number == known.asked {
                        known.found = Some(found);
                    }
                }
                Err(TryRecvError::Empty) => return,
                // The thread panicked: the next change starts another.
                Err(TryRecvError::Disconnected) => {
                    for known in self.known.values_mut().filter(|k| k.found.is_none()) {
                        let unreadable = tr!("ASSISTANT_KEY_STORE_UNREADABLE");
                        known.found = Some(Err(unreadable.to_owned()));
                    }
                    self.work = None;
                    return;
                }
            }
        }
    }

    fn ask(&mut self, ctx: &egui::Context, key: &'static str, change: KeyChange) {
        let store = &self.store;
        let work = self
            .work
            .get_or_insert_with(|| KeyWork::start(ctx, store.clone()));
        work.last += 1;
        // To a thread that is gone, it is dropped, which `update` sees.
        let _ = work.asked.send((work.last, key, change));
        let known = self.known.entry(key).or_default();
        known.asked = work.last;
        known.found = None;
    }

    /// Looks again for a key that couldn't be read.
    pub(super) fn look_again(&mut self, ctx: &egui::Context, key: &'static str) {
        if let Some(Err(_)) = self.found(key) {
            self.ask(ctx, key, KeyChange::Find);
        }
    }

    /// Saves the key typed in `field`, which is kept nowhere else.
    pub(super) fn save(
        &mut self,
        ctx: &egui::Context,
        key: &'static str,
        typed: &mut String,
        field: egui::Id,
        of: KeyUse,
    ) {
        let typed = std::mem::take(typed);
        forget_typed(ctx, field);
        self.ask(ctx, key, KeyChange::Set(typed, of));
        self.changed = Some(key);
    }

    pub(super) fn remove(&mut self, ctx: &egui::Context, key: &'static str) {
        self.ask(ctx, key, KeyChange::Remove);
        self.changed = Some(key);
        self.removed = Some(key);
    }

    /// The key set or removed since this was last called.
    pub(super) fn take_changed(&mut self) -> Option<&'static str> {
        self.changed.take()
    }

    /// The key removed since this was last called.
    pub(super) fn take_removed(&mut self) -> Option<&'static str> {
        self.removed.take()
    }

    /// The field taking a key, which never shows the one saved, and what is known of that one.
    pub(super) fn row(&mut self, ui: &mut egui::Ui, field: KeyField) -> Option<Asked> {
        if !self.known.contains_key(field.key) {
            self.ask(ui.ctx(), field.key, KeyChange::Find);
        }
        let found = self.found(field.key);
        ui.label(tr!("PREFERENCES_ASSISTANT_KEY"));
        let known = found.is_some();
        // The server that the key saved is for, when it isn't this one.
        let elsewhere = match (found, &field.of) {
            (Some(Ok(Some(_))), KeyUse::Provider) => None,
            (Some(Ok(Some(Stored { server, .. }))), of) => match (server, of) {
                (Some(server), KeyUse::Server(this)) if server == this => None,
                (server, _) => Some(server.clone().unwrap_or_else(|| "?".into())),
            },
            _ => None,
        };
        let ready = known && field.of != KeyUse::None;
        let mut asked = None;
        ui.horizontal(|ui| {
            let hint = match found {
                Some(Ok(Some(_))) if elsewhere.is_none() => tr!("ASSISTANT_KEY_REPLACE_HINT"),
                _ if field.needed => tr!("ASSISTANT_KEY_HINT"),
                _ => tr!("ASSISTANT_KEY_OPTIONAL_HINT"),
            };
            let edit = egui::TextEdit::singleline(field.typed)
                .id(field.id)
                .password(true)
                .hint_text(hint)
                .desired_width(CHOICE_WIDTH);
            let edit = ui.add_enabled(ready, edit);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = !field.typed.trim().is_empty();
            let save = ui.add_enabled(ready && typed, egui::Button::new(tr!("SAVE")));
            if save.clicked() || (enter && typed) {
                asked = Some(Asked::Save);
            }
            if !known {
                ui.spinner();
            } else if !matches!(found, Some(Ok(None)))
                && ui.add(danger_button(tr!("REMOVE_ASSISTANT_KEY"))).clicked()
            {
                asked = Some(Asked::Remove);
            }
        });
        ui.end_row();
        let Some(Ok(Some(_)) | Err(_)) = found else {
            return asked;
        };
        let status = match (found, elsewhere) {
            (Some(Err(why)), _) => Some((Some(Tone::Error), why.clone())),
            (_, Some(server)) => {
                let text = tr!("ASSISTANT_KEY_ELSEWHERE", address = server);
                Some((Some(Tone::Info), text))
            }
            _ if !field.says_place => None,
            (Some(Ok(Some(stored))), _) if stored.place == Place::File => {
                Some((Some(Tone::Info), tr!("ASSISTANT_KEY_IN_FILE").to_owned()))
            }
            _ => Some((None, tr!("ASSISTANT_KEY_IN_STORE").to_owned())),
        };
        let shared = field.shared.map(|text| (None, text.to_owned()));
        for (tone, text) in status.into_iter().chain(shared) {
            ui.label("");
            match tone {
                Some(tone) => callout(ui, tone, &text),
                None => ui.add(egui::Label::new(egui::RichText::new(text).weak()).wrap()),
            };
            ui.end_row();
        }
        asked
    }
}

#[cfg(test)]
impl Keys {
    /// As if this had been found of the key.
    pub(super) fn set_found(&mut self, key: &'static str, found: Found) {
        self.known.entry(key).or_default().found = Some(found);
    }

    /// As if the thread `work` had been asked for the key.
    pub(super) fn set_work(&mut self, key: &'static str, work: KeyWork) {
        self.known.entry(key).or_default().asked = work.last;
        self.work = Some(work);
    }
}
