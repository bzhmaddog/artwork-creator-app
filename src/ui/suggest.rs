//! A text field suggesting values while it is typed in: those that match what it holds,
//! listed under it while it has the focus. Up and Down pick one, Enter or a click takes
//! it, Esc closes the list (and leaves the field) until the text changes. Anything can
//! still be typed.

use egui::{Key, Modifiers, Ui};

/// What the field keeps from one frame to the next.
#[derive(Clone, Default)]
struct State {
    /// The suggestions shown.
    shown: Vec<String>,
    /// The one highlighted, by Up and Down.
    highlight: Option<usize>,
    /// The text when the list was closed (a suggestion taken, or Esc): it stays closed
    /// until the text changes.
    closed_at: Option<String>,
    /// Where the list was.
    rect: Option<egui::Rect>,
}

/// A one-line field `width` wide, showing `hint` while empty, listing under it the
/// suggestions `suggest` makes for its text while it has the focus. The response is
/// changed when a suggestion is taken.
pub fn suggest_field(
    ui: &mut Ui,
    id_salt: &str,
    text: &mut String,
    hint: &str,
    width: f32,
    suggest: impl FnOnce(&str) -> Vec<String>,
) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let ctx = ui.ctx().clone();
    let mut state: State = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let focused = ctx.memory(|m| m.has_focus(id));
    let mut taken = None;
    let mut picked = false;
    // The keys moving in the list, taken before the field sees them.
    if focused && !state.shown.is_empty() {
        let count = state.shown.len();
        let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::ArrowDown) {
            state.highlight = Some(state.highlight.map_or(0, |h| (h + 1) % count));
        } else if key(Key::ArrowUp) {
            state.highlight = Some(
                state
                    .highlight
                    .map_or(count - 1, |h| (h + count - 1) % count),
            );
        } else if let Some(h) = state.highlight
            && key(Key::Enter)
        {
            taken = state.shown.get(h).cloned();
        } else if key(Key::Escape) {
            state.closed_at = Some(text.clone());
        }
    }
    if let Some(t) = taken {
        take(&ctx, id, text, t, &mut state);
        picked = true;
    }
    let mut response = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .desired_width(width),
    );
    if response.changed() {
        state.highlight = None;
    }
    // A press on the list takes the focus from the field: the list stays until the
    // click ends, for the click to take its suggestion.
    let on_list = ctx.input(|i| {
        let pressing = i.pointer.any_down() || i.pointer.any_released();
        let pos = i.pointer.interact_pos();
        pressing && pos.zip(state.rect).is_some_and(|(p, r)| r.contains(p))
    });
    let list = suggest(text);
    let open = !list.is_empty()
        && state.closed_at.as_deref() != Some(text.as_str())
        && (response.has_focus() || on_list);
    if open {
        let field_width = response.rect.width();
        state.highlight = state.highlight.filter(|&h| h < list.len());
        let shown = egui::Popup::new(
            id.with("suggestions"),
            ctx.clone(),
            &response,
            response.layer_id,
        )
        .open(true)
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .width(field_width)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .show(|ui| {
            // As wide as the field, its frame included.
            let margin = ui.spacing().menu_margin.sum().x;
            ui.set_min_width(field_width - margin);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let mut clicked = None;
            for (i, s) in list.iter().enumerate() {
                if ui.selectable_label(state.highlight == Some(i), s).clicked() {
                    clicked = Some(s.clone());
                }
            }
            clicked
        });
        state.rect = shown.as_ref().map(|s| s.response.rect);
        if let Some(t) = shown.and_then(|s| s.inner) {
            take(&ctx, id, text, t, &mut state);
            ctx.memory_mut(|m| m.request_focus(id));
            picked = true;
        }
        state.shown = list;
    } else {
        state = State {
            closed_at: state.closed_at,
            ..State::default()
        };
    }
    if picked {
        state.shown.clear();
        response.mark_changed();
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
    response
}

/// Puts `suggestion` in the field `id` holding `text`, the cursor at its end, and closes
/// the list.
fn take(
    ctx: &egui::Context,
    id: egui::Id,
    text: &mut String,
    suggestion: String,
    state: &mut State,
) {
    *text = suggestion;
    state.closed_at = Some(text.clone());
    state.highlight = None;
    let mut edit = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    edit.cursor
        .set_char_range(Some(egui::text::CCursorRange::one(end)));
    edit.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 3] = ["Fighting Edge", "Fighting Stick Alpha", "Flex Stick"];

    /// A frame of a field holding `text`, given `events`, suggesting the names holding
    /// what it holds; the focus asked for when `focus`. Returns whether it changed and the
    /// texts drawn.
    fn frame(
        ctx: &egui::Context,
        text: &mut String,
        events: Vec<egui::Event>,
        focus: bool,
    ) -> (bool, Vec<String>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 300.0),
            )),
            ..Default::default()
        };
        let mut changed = false;
        let mut out = ctx.run_ui(input, |ui| {
            let response = suggest_field(ui, "field", text, "", 200.0, |t| {
                let t = t.to_lowercase();
                (NAMES.iter())
                    .filter(|n| !t.is_empty() && n.to_lowercase().contains(&t) && **n != t)
                    .map(|n| n.to_string())
                    .collect()
            });
            if focus {
                response.request_focus();
            }
            changed = response.changed();
        });
        out.textures_delta.clear();
        let texts = (out.shapes.iter())
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        (changed, texts)
    }

    fn key(key: Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn typing_lists_the_suggestions_and_enter_takes_one() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        frame(&ctx, &mut text, vec![], true);
        let (_, texts) = frame(
            &ctx,
            &mut text,
            vec![egui::Event::Text("stick".into())],
            false,
        );
        assert_eq!(text, "stick");
        let (_, texts) = if texts.iter().any(|t| t == "Flex Stick") {
            (false, texts)
        } else {
            frame(&ctx, &mut text, vec![], false)
        };
        assert!(
            texts.iter().any(|t| t == "Fighting Stick Alpha"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t == "Flex Stick"), "{texts:?}");
        assert!(!texts.iter().any(|t| t == "Fighting Edge"), "{texts:?}");
        // Down twice: the second one.
        frame(&ctx, &mut text, vec![key(Key::ArrowDown)], false);
        frame(&ctx, &mut text, vec![key(Key::ArrowDown)], false);
        let (changed, _) = frame(&ctx, &mut text, vec![key(Key::Enter)], false);
        assert!(changed);
        assert_eq!(text, "Flex Stick");
        // Taken: the list is closed, the field still has the focus.
        let (_, texts) = frame(&ctx, &mut text, vec![], false);
        assert!(
            !texts.iter().any(|t| t == "Fighting Stick Alpha"),
            "{texts:?}"
        );
        assert!(ctx.memory(|m| m.focused().is_some()));
    }

    #[test]
    fn escape_closes_the_list_until_the_text_changes() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        frame(&ctx, &mut text, vec![], true);
        frame(&ctx, &mut text, vec![egui::Event::Text("fi".into())], false);
        let (_, texts) = frame(&ctx, &mut text, vec![], false);
        assert!(texts.iter().any(|t| t == "Fighting Edge"), "{texts:?}");
        frame(&ctx, &mut text, vec![key(Key::Escape)], false);
        let (_, texts) = frame(&ctx, &mut text, vec![], false);
        assert!(!texts.iter().any(|t| t == "Fighting Edge"), "{texts:?}");
        // Esc leaves the field too (egui's doing); back in it, the list stays closed.
        frame(&ctx, &mut text, vec![], true);
        let (_, texts) = frame(&ctx, &mut text, vec![], false);
        assert!(!texts.iter().any(|t| t == "Fighting Edge"), "{texts:?}");
        frame(&ctx, &mut text, vec![egui::Event::Text("g".into())], false);
        let (_, texts) = frame(&ctx, &mut text, vec![], false);
        assert!(texts.iter().any(|t| t == "Fighting Edge"), "{texts:?}");
    }
}
