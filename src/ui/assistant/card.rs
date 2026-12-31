//! The card of a picture that the assistant proposes, and what the conversation shows of those
//! accepted.

use egui::{Align, Frame, Label, Layout, Margin, RichText, ScrollArea, Ui, Vec2, vec2};

use super::{Action, BOX_HEIGHT, View, failed, preferences, shortened};
use crate::app::{Of, Proposal, Shot, Stage};
use crate::assistant::pictures::{Offer, PRICES_OF, Service, Size};
use crate::assistant::tools::PROMPT;
use crate::document::{MIN_PRINT_DPI, is_low_dpi};
use crate::i18n::tr;
use crate::ui::callout::{Tone, callout, callout_with, field_error};
use crate::ui::tokens::{BLOCK_GAP, RADIUS_CALLOUT, TEXT_GAP};

/// Longest name shown, in characters.
const NAME: usize = 200;
/// The most height that a picture takes.
const PICTURE_HEIGHT: f32 = 200.0;
/// The most that one to be changed takes each way, on its card.
const ORIGINAL: f32 = 72.0;

/// What would be sent and what it costs, to be changed, accepted or refused.
pub(super) fn proposal(ui: &mut Ui, card: &mut Proposal) -> Option<Action> {
    let mut action = None;
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    Frame::new()
        .stroke(stroke)
        .corner_radius(RADIUS_CALLOUT)
        .inner_margin(Margin::same(7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match card.original.as_ref().and_then(|o| o.thumbnail.as_ref()) {
                Some(thumbnail) => {
                    // Beside the names, for the card to stay low.
                    ui.horizontal_top(|ui| {
                        let image = egui::Image::new(thumbnail);
                        ui.add(image.max_size(Vec2::splat(ORIGINAL)).shrink_to_fit());
                        ui.vertical(|ui| names(ui, card));
                    });
                }
                None => names(ui, card),
            }
            ui.add_space(BLOCK_GAP);
            prompt(ui, card);
            ui.add_space(BLOCK_GAP);
            if let Some((service, model)) = card.with {
                size(ui, card, service);
                background(ui, card);
                ui.add_space(BLOCK_GAP);
                let (name, model) = (service.name(), model.id);
                let sent = match card.original {
                    Some(_) => tr!("PICTURE_TO_CHANGE_SENT_TO", name = name, model = model),
                    None => tr!("PICTURE_SENT_TO", name = name, model = model),
                };
                callout(ui, Tone::Info, &sent);
            } else {
                callout_with(ui, Tone::Warning, tr!("PICTURE_NO_SERVICE"), |ui| {
                    if preferences(ui) {
                        action = Some(Action::Preferences);
                    }
                });
            }
            ui.add_space(BLOCK_GAP);
            right(ui, |ui| {
                let generate = egui::Button::new(tr!("GENERATE_PICTURE"));
                let generate = ui.add_enabled(card.can_generate(), generate);
                // Not the second click of a double-click on what was there before the card.
                if generate.clicked() && !generate.double_clicked() {
                    action = Some(Action::Generate);
                }
                let cancel = ui.button(tr!("CANCEL"));
                if cancel.clicked() && !cancel.double_clicked() {
                    action = Some(Action::CancelPicture);
                }
            });
        });
    action
}

/// Its name, and what it is for.
fn names(ui: &mut Ui, card: &Proposal) {
    let name = RichText::new(shortened(&card.name, NAME)).strong();
    ui.add(Label::new(name).wrap());
    let [w, h] = card.place.size.map(|mm| format!("{mm:.0}"));
    let what = match card.place.of {
        Of::Panel => tr!("PICTURE_FOR_PANEL", w = w, h = h),
        Of::Page => tr!("PICTURE_FOR_PAGE", w = w, h = h),
        Of::Area => tr!("PICTURE_FOR_AREA", w = w, h = h),
        Of::Layer => {
            let name = card.original.as_ref().map_or("", |o| &o.name);
            let name = shortened(name, NAME);
            tr!("PICTURE_FOR_LAYER", name = name, w = w, h = h)
        }
    };
    ui.add(Label::new(RichText::new(what).weak()).wrap());
}

/// A row of buttons at the right, the first one at the edge.
fn right(ui: &mut Ui, buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), buttons));
}

fn prompt(ui: &mut Ui, card: &mut Proposal) {
    let label = ui.label(tr!("PICTURE_PROMPT"));
    let empty = card.prompt.trim().is_empty();
    field_error(ui, empty.then_some(tr!("PICTURE_PROMPT_EMPTY")), |ui| {
        ScrollArea::vertical()
            .id_salt("prompt")
            .max_height(BOX_HEIGHT)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut card.prompt)
                        .id_salt("prompt")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .char_limit(PROMPT),
                )
            })
            .inner
    })
    .labelled_by(label.id);
}

/// The size, with what it gives in print and costs.
fn size(ui: &mut Ui, card: &mut Proposal, service: Service) {
    let with_source = card.original.is_some() && service.bills_source();
    ui.horizontal(|ui| {
        let label = ui.label(tr!("PICTURE_SIZE"));
        let picked = card.offer().map(size_name).unwrap_or_default();
        egui::ComboBox::from_id_salt("size")
            .selected_text(picked)
            .show_ui(ui, |ui| {
                for (i, offer) in card.offers.iter().enumerate() {
                    let text = tr!(
                        "PICTURE_SIZE_GIVES",
                        size = size_name(offer),
                        dpi = format!("{:.0}", offer.dpi),
                        price = price(offer, with_source)
                    );
                    ui.selectable_value(&mut card.picked, i, text);
                }
            })
            .response
            .labelled_by(label.id);
    });
    let Some(offer) = card.offer() else {
        return;
    };
    let dpi = format!("{:.0}", offer.dpi);
    let gives = tr!(
        "PICTURE_PRINTS_AT",
        dpi = dpi,
        price = price(offer, with_source)
    );
    let name = service.name();
    let mut hint = match offer.dollars {
        Some(_) => tr!("PICTURE_PRICE_HINT", name = name, date = PRICES_OF),
        None => tr!("PICTURE_PRICE_UNKNOWN_HINT", name = name),
    };
    if with_source {
        hint = format!("{hint} {}", tr!("PICTURE_SENT_BILLED_HINT", name = name));
    }
    ui.weak(gives).on_hover_text(hint);
    if is_low_dpi(offer.dpi) {
        ui.add_space(TEXT_GAP);
        let least = format!("{MIN_PRINT_DPI:.0}");
        callout(ui, Tone::Warning, &tr!("PICTURE_LOW_DPI", min = least));
    }
}

fn size_name(offer: &Offer) -> String {
    match offer.size {
        Size::Google { size, .. } => size.to_owned(),
        Size::Pixels([w, h]) => {
            let megapixels = f64::from(w) * f64::from(h) / 1e6;
            tr!("PICTURE_MEGAPIXELS", n = format!("{megapixels:.1}"))
        }
    }
}

/// `with_source` when the picture sent is billed on top.
fn price(offer: &Offer, with_source: bool) -> String {
    match offer.dollars {
        Some(dollars) if with_source => {
            tr!("PICTURE_PRICE_AND_SENT", price = format!("{dollars:.2}"))
        }
        Some(dollars) => tr!("PICTURE_PRICE", price = format!("{dollars:.2}")),
        None => tr!("PICTURE_PRICE_UNKNOWN").to_owned(),
    }
}

/// That the model can't make the background wanted, if so, and the one that can.
fn background(ui: &mut Ui, card: &mut Proposal) {
    let opaque = card.with.is_some_and(|(_, model)| !model.transparent);
    if !card.transparent || !opaque {
        return;
    }
    ui.add_space(TEXT_GAP);
    callout(ui, Tone::Warning, tr!("PICTURE_NOT_TRANSPARENT"));
    let Some(model) = card.capable_model() else {
        return;
    };
    ui.add_space(TEXT_GAP);
    let mut clicked = false;
    right(ui, |ui| {
        let button = egui::Button::new(tr!("PICTURE_USE_MODEL", model = model.id)).truncate();
        clicked = ui.add(button).clicked();
    });
    if clicked {
        card.use_model(model);
    }
}

/// A picture accepted: being made, made or failed. `waited` by the request going on, or not.
pub(super) fn shot(
    ui: &mut Ui,
    view: &View,
    shot: &Shot,
    last: bool,
    waited: bool,
) -> Option<Action> {
    let mut action = None;
    match &shot.stage {
        Stage::Making => {
            ui.horizontal(|ui| {
                ui.spinner();
                let text = if waited {
                    tr!("MAKING_PICTURE")
                } else {
                    tr!("MAKING_PICTURE_FOR_LIBRARY")
                };
                ui.add(Label::new(RichText::new(text).weak()).wrap());
            });
        }
        Stage::Made { thumbnail, .. } => {
            let room = vec2(ui.available_width(), PICTURE_HEIGHT);
            ui.add(egui::Image::new(thumbnail).max_size(room).shrink_to_fit())
                .on_hover_text(shortened(&shot.name, NAME));
            ui.horizontal(|ui| {
                let report = RichText::new(tr!("REPORT_PICTURE")).small();
                let report = ui.link(report);
                if report
                    .on_hover_text(tr!("REPORT_ASSISTANT_CONTENT_HINT"))
                    .clicked()
                {
                    action = Some(Action::ReportPicture(shot.id));
                }
                if !shot.is_in(view.doc) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = egui::Button::new(tr!("ADD_PICTURE_TO_ARTWORK"));
                        if ui
                            .add_enabled(view.project_free && !view.adding, add)
                            .clicked()
                        {
                            action = Some(Action::AddPicture(shot.id));
                        }
                    });
                }
            });
        }
        Stage::Failed(failure) => return failed(ui, failure, last && !view.running),
    }
    action
}
