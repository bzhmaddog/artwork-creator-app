//! A text field completing what is typed in it with a known value, inline: the first
//! value starting with the text typed (in any case) is put in, the part not typed
//! selected, so typing goes on over it; a value typed in full is left as it is. Tab and Shift+Tab go through the other values
//! starting with it; with only one, Tab leaves the field as usual. Backspace or Delete
//! takes the completion away (and it stays away until more is typed), and so does Esc,
//! the field kept (Esc again leaves it). The value completed is kept when the field is
//! left. Anything else can be typed. A ▾ button after it lists every value, to pick one.

use egui::text::{CCursor, CCursorRange};
use egui::{EventFilter, Key, Modifiers, Ui};

/// The most the list of values takes; it scrolls beyond.
const LIST_HEIGHT: f32 = 260.0;

/// What the field keeps from one frame to the next.
#[derive(Clone, Default)]
struct State {
    /// What was typed, before the completion.
    typed: String,
    /// The values starting with `typed`, the one put in at `index`.
    matches: Vec<String>,
    index: usize,
}

impl State {
    /// The value put in, if the field still holds it with its completion selected.
    fn completing(&self, ctx: &egui::Context, id: egui::Id, text: &str) -> bool {
        let Some(value) = self.matches.get(self.index).filter(|v| *v == text) else {
            return false;
        };
        let range = egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range());
        let [start, end] = completion(&self.typed, value);
        range.is_some_and(|r| r.sorted_cursors() == [start, end])
    }
}

/// The ends of the completion of `typed` by `value`: from after the text typed to the end.
fn completion(typed: &str, value: &str) -> [CCursor; 2] {
    [
        CCursor::new(typed.chars().count()),
        CCursor::new(value.chars().count()),
    ]
}

/// A one-line field showing `hint` while empty, completing what is typed with the
/// values `suggest` gives for it that start with it (see the module), then a ▾ button
/// opening the list `list` gives, to pick one from, or the text it gives in place of one;
/// both `width` wide. The response is
/// the field's, changed when a completion is put in or taken away, or a value picked.
pub fn suggest_field(
    ui: &mut Ui,
    id_salt: &str,
    text: &mut String,
    hint: &str,
    width: f32,
    suggest: impl FnOnce(&str) -> Vec<String>,
    list: impl FnOnce() -> Result<Vec<String>, String>,
) -> egui::Response {
    // The field's id, from the Ui it is asked in, not the row made for it.
    let id = ui.make_persistent_id(id_salt);
    ui.horizontal(|ui| {
        let gap = 2.0;
        ui.spacing_mut().item_spacing.x = gap;
        let side = ui.spacing().interact_size.y;
        let mut response = field(ui, id, text, hint, width - side - gap, suggest);
        if let Some(picked) = list_button(ui, side, width, text, list) {
            *text = picked;
            ui.data_mut(|d| d.remove::<State>(id));
            response.mark_changed();
        }
        response
    })
    .inner
}

/// The ▾ button, `side` wide and high, opening the values `list` gives in a list
/// `width` wide, `text` marked in it: the value picked.
fn list_button(
    ui: &mut Ui,
    side: f32,
    width: f32,
    text: &str,
    list: impl FnOnce() -> Result<Vec<String>, String>,
) -> Option<String> {
    let button = ui
        .add(egui::Button::new("").min_size(egui::vec2(side, side)))
        .on_hover_text(crate::i18n::tr!("SUGGEST_LIST_HINT"));
    // A triangle pointing down, as a drop-down's.
    let color = ui.style().interact(&button).fg_stroke.color;
    let g = crate::ui::icon::Grid::icon(ui.painter(), button.rect, color);
    g.fill(&[(6.5, 9.5), (17.5, 9.5), (12.0, 15.5)], color);
    let mut picked = None;
    // Whether this opening of the list has scrolled to the value held yet.
    let scrolled = button.id.with("scrolled");
    let open = egui::Popup::menu(&button)
        .width(width)
        .align(egui::RectAlign::BOTTOM_END)
        .show(|ui| {
            let values = match list() {
                Ok(values) if values.is_empty() => {
                    ui.weak(crate::i18n::tr!("SUGGEST_LIST_EMPTY"));
                    return;
                }
                Ok(values) => values,
                Err(why) => {
                    ui.weak(why);
                    return;
                }
            };
            let current = text.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height(LIST_HEIGHT)
                // The popup keeps the size of what it showed before, such as one line saying
                // that the list is being read: the area would only get that.
                .min_scrolled_height(LIST_HEIGHT)
                .show(ui, |ui| {
                    ui.set_min_width(width - ui.spacing().menu_margin.sum().x);
                    for v in values {
                        let selected = v.to_lowercase() == current;
                        let item = ui.selectable_label(selected, &v);
                        if selected && item.rect.is_positive() {
                            // Once, as the list opens: the value held is in view.
                            if ui.memory(|m| !m.data.get_temp::<bool>(scrolled).unwrap_or(false)) {
                                item.scroll_to_me(Some(egui::Align::Center));
                                ui.memory_mut(|m| m.data.insert_temp(scrolled, true));
                            }
                        }
                        if item.clicked() {
                            picked = Some(v);
                        }
                    }
                });
        })
        .is_some();
    if !open {
        ui.memory_mut(|m| m.data.remove::<bool>(scrolled));
    }
    picked
}

/// The field itself, `id`, `width` wide, completing inline.
fn field(
    ui: &mut Ui,
    id: egui::Id,
    text: &mut String,
    hint: &str,
    width: f32,
    suggest: impl FnOnce(&str) -> Vec<String>,
) -> egui::Response {
    let ctx = ui.ctx().clone();
    let mut state: State = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let focused = ctx.memory(|m| m.has_focus(id));
    let mut put = false;
    if focused && state.completing(&ctx, id, text) {
        let n = state.matches.len();
        let tab = |m| ui.input_mut(|i| i.consume_key(m, Key::Tab));
        let step = if n < 2 {
            None
        } else if tab(Modifiers::NONE) {
            Some(1)
        } else if tab(Modifiers::SHIFT) {
            Some(n - 1)
        } else {
            None
        };
        if let Some(step) = step {
            state.index = (state.index + step) % n;
            *text = state.matches[state.index].clone();
            select(&ctx, id, completion(&state.typed, text));
            put = true;
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            *text = state.typed.clone();
            state.matches.clear();
            select(&ctx, id, [CCursor::new(text.chars().count()); 2]);
            put = true;
        }
    }
    // Backspace and Delete take a completion away rather than complete again.
    let deleting = ui.input(|i| i.key_pressed(Key::Backspace) || i.key_pressed(Key::Delete));
    let mut response = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .desired_width(width),
    );
    if !response.has_focus() {
        state = State::default();
    } else if response.changed() && !put {
        state = State {
            typed: text.clone(),
            ..State::default()
        };
        let at_end = egui::TextEdit::load_state(&ctx, id)
            .and_then(|s| s.cursor.char_range())
            .is_some_and(|r| r.sorted_cursors() == [CCursor::new(text.chars().count()); 2]);
        if !deleting && at_end && !text.is_empty() {
            let typed = text.to_lowercase();
            let values = suggest(text);
            // A value typed in full stays as typed, even if longer ones start with it.
            if !values.iter().any(|v| v.to_lowercase() == typed) {
                state.matches = (values.into_iter())
                    .filter(|v| v.to_lowercase().starts_with(&typed))
                    .collect();
            }
            if let Some(first) = state.matches.first() {
                *text = first.clone();
                select(&ctx, id, completion(&state.typed, text));
            }
        }
    }
    // While a completion is in, Esc takes it away, and Tab goes through the values while
    // there are several; else they leave the field.
    if response.has_focus() {
        let completing = state.completing(&ctx, id, text);
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: completing && state.matches.len() > 1,
                    escape: completing,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            );
        });
    }
    if put {
        response.mark_changed();
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
    response
}

/// Selects `[start, end]` in the field `id`, the cursor at `end`.
fn select(ctx: &egui::Context, id: egui::Id, [start, end]: [CCursor; 2]) {
    let mut edit = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    edit.cursor
        .set_char_range(Some(CCursorRange::two(start, end)));
    edit.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 5] = [
        "Fighting Edge",
        "Fighting Stick Alpha",
        "Flex Stick",
        "Stick",
        "Stick Pro",
    ];

    /// A frame of a field holding `text`, given `events`, suggesting the names holding
    /// what it holds, listing them all; the focus asked for when `focus`. Returns
    /// whether it changed, its row's right end, and where each text was drawn.
    fn frame_at(
        ctx: &egui::Context,
        text: &mut String,
        events: Vec<egui::Event>,
        focus: bool,
    ) -> (bool, egui::Pos2, Vec<(String, egui::Pos2)>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 400.0),
            )),
            ..Default::default()
        };
        let mut changed = false;
        let mut end = egui::Pos2::ZERO;
        let mut out = ctx.run_ui(input, |ui| {
            let names = || NAMES.map(String::from).to_vec();
            let response = suggest_field(
                ui,
                "field",
                text,
                "",
                200.0,
                |t| {
                    let t = t.to_lowercase();
                    (names().into_iter())
                        .filter(|n| n.to_lowercase().contains(&t))
                        .collect()
                },
                || Ok(names()),
            );
            end = egui::pos2(response.rect.left() + 200.0, response.rect.center().y);
            // Another field, for Tab to go to.
            ui.text_edit_singleline(&mut String::new());
            if focus {
                response.request_focus();
            }
            changed = response.changed();
        });
        out.textures_delta.clear();
        let texts = (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                _ => None,
            })
            .collect();
        (changed, end, texts)
    }

    fn frame(
        ctx: &egui::Context,
        text: &mut String,
        events: Vec<egui::Event>,
        focus: bool,
    ) -> bool {
        frame_at(ctx, text, events, focus).0
    }

    /// A click at `p`, over three frames: whether it changed the field, and the texts
    /// drawn after.
    fn click(
        ctx: &egui::Context,
        text: &mut String,
        p: egui::Pos2,
    ) -> (bool, Vec<(String, egui::Pos2)>) {
        let mut changed = false;
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![egui::Event::PointerMoved(p)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            changed |= frame(ctx, text, events, false);
        }
        let (_, _, texts) = frame_at(ctx, text, vec![], false);
        (changed, texts)
    }

    #[test]
    fn the_button_lists_every_value_to_pick_one() {
        let ctx = egui::Context::default();
        let mut text = "anything".to_owned();
        let (_, end, texts) = frame_at(&ctx, &mut text, vec![], false);
        assert!(!texts.iter().any(|(t, _)| t == "Flex Stick"));
        // The ▾ button at the row's right end: the list opens, every value in it.
        let (_, texts) = click(&ctx, &mut text, end - egui::vec2(6.0, 0.0));
        for name in NAMES {
            assert!(texts.iter().any(|(t, _)| t == name), "{texts:?}");
        }
        // A value clicked: in the field, the list closed.
        let at = texts.iter().find(|(t, _)| t == "Flex Stick").unwrap().1;
        let (changed, texts) = click(&ctx, &mut text, at + egui::vec2(4.0, 4.0));
        assert!(changed);
        assert_eq!(text, "Flex Stick");
        assert!(
            !texts.iter().any(|(t, _)| t == "Fighting Edge"),
            "{texts:?}"
        );
    }

    /// The Preferences' list of models says that it is being read, then lists them.
    #[test]
    fn a_list_that_comes_late_gets_its_whole_height() {
        let ctx = egui::Context::default();
        let names: Vec<String> = (0..40).map(|n| format!("Model {n}")).collect();
        let frame = |events: Vec<egui::Event>, ready: bool| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 600.0));
            let input = egui::RawInput {
                events,
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut button = egui::Pos2::ZERO;
            let mut out = ctx.run_ui(input, |ui| {
                let list = || match ready {
                    true => Ok(names.clone()),
                    false => Err("Reading...".to_owned()),
                };
                let text = &mut String::new();
                let field = suggest_field(ui, "field", text, "", 200.0, |_| vec![], list);
                button = egui::pos2(field.rect.left() + 194.0, field.rect.center().y);
            });
            out.textures_delta.clear();
            let shown = (out.shapes.iter())
                .filter(|c| match &c.shape {
                    egui::Shape::Text(t) => {
                        t.galley.text().starts_with("Model")
                            && c.clip_rect.contains_rect(t.visual_bounding_rect())
                    }
                    _ => false,
                })
                .count();
            (button, shown)
        };
        let (at, _) = frame(vec![], false);
        frame(vec![egui::Event::PointerMoved(at)], false);
        for pressed in [true, false] {
            let click = egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![click], false);
        }
        for ready in [false, false, true, true, true] {
            frame(vec![], ready);
        }
        let (_, shown) = frame(vec![], true);
        assert!(shown >= 9, "{shown} shown");
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn typed(ctx: &egui::Context, text: &mut String, t: &str) {
        frame(ctx, text, vec![egui::Event::Text(t.into())], false);
        frame(ctx, text, vec![], false);
    }

    /// The selection in the field focused, as character indices.
    fn selection(ctx: &egui::Context) -> Option<[usize; 2]> {
        let id = ctx.memory(|m| m.focused())?;
        let r = egui::TextEdit::load_state(ctx, id)?.cursor.char_range()?;
        let [a, b] = r.sorted_cursors();
        Some([a.index.0, b.index.0])
    }

    #[test]
    fn typing_completes_inline_and_tab_goes_through_the_values() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        frame(&ctx, &mut text, vec![], true);
        frame(&ctx, &mut text, vec![], false);
        typed(&ctx, &mut text, "fi");
        // The first value starting with it, the part not typed selected.
        assert_eq!(text, "Fighting Edge");
        assert_eq!(selection(&ctx), Some([2, 13]));
        // Tab: the next; Shift+Tab: back; round the list.
        frame(&ctx, &mut text, vec![key(Key::Tab, Modifiers::NONE)], false);
        assert_eq!(text, "Fighting Stick Alpha");
        frame(&ctx, &mut text, vec![key(Key::Tab, Modifiers::NONE)], false);
        assert_eq!(text, "Fighting Edge");
        frame(
            &ctx,
            &mut text,
            vec![key(Key::Tab, Modifiers::SHIFT)],
            false,
        );
        assert_eq!(text, "Fighting Stick Alpha");
        // Still in the field.
        assert!(ctx.memory(|m| m.focused().is_some()));
        // Typing goes on over the completion, completing again.
        typed(&ctx, &mut text, "ghting s");
        assert_eq!(text, "Fighting Stick Alpha");
        assert_eq!(selection(&ctx), Some([10, 20]));
        // Backspace takes the completion away, and nothing comes back.
        frame(
            &ctx,
            &mut text,
            vec![key(Key::Backspace, Modifiers::NONE)],
            false,
        );
        frame(&ctx, &mut text, vec![], false);
        assert_eq!(text, "Fighting S");
    }

    #[test]
    fn a_value_typed_in_full_is_not_completed_with_a_longer_one() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        frame(&ctx, &mut text, vec![], true);
        frame(&ctx, &mut text, vec![], false);
        typed(&ctx, &mut text, "stick");
        assert_eq!(text, "stick");
        // Left: kept as typed.
        frame(&ctx, &mut text, vec![key(Key::Tab, Modifiers::NONE)], false);
        frame(&ctx, &mut text, vec![], false);
        assert_eq!(text, "stick");
    }

    #[test]
    fn with_one_value_tab_leaves_the_field_with_it_and_esc_takes_it_away() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        frame(&ctx, &mut text, vec![], true);
        frame(&ctx, &mut text, vec![], false);
        let field = ctx.memory(|m| m.focused());
        assert!(field.is_some());
        typed(&ctx, &mut text, "fl");
        assert_eq!(text, "Flex Stick");
        // Esc: as typed, still in the field; again: out of it.
        frame(
            &ctx,
            &mut text,
            vec![key(Key::Escape, Modifiers::NONE)],
            false,
        );
        frame(&ctx, &mut text, vec![], false);
        assert_eq!(text, "fl");
        assert_eq!(ctx.memory(|m| m.focused()), field);
        frame(
            &ctx,
            &mut text,
            vec![key(Key::Escape, Modifiers::NONE)],
            false,
        );
        frame(&ctx, &mut text, vec![], false);
        assert_eq!(ctx.memory(|m| m.focused()), None);
        // Typed again, Tab leaves it with the only value, for the next field.
        text.clear();
        frame(&ctx, &mut text, vec![], true);
        frame(&ctx, &mut text, vec![], false);
        typed(&ctx, &mut text, "fl");
        assert_eq!(text, "Flex Stick");
        frame(&ctx, &mut text, vec![key(Key::Tab, Modifiers::NONE)], false);
        frame(&ctx, &mut text, vec![], false);
        assert_eq!(text, "Flex Stick");
        let now = ctx.memory(|m| m.focused());
        assert!(now.is_some() && now != field);
    }
}
