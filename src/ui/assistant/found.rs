//! What the conversation shows of the images found: the one in the artwork, and others that take
//! its place with a click.

use egui::{Align, Label, Layout, RichText, Sense, Ui, Vec2, vec2};

use super::{Action, View, shortened};
use crate::app::{FOUND_ROW, ShownImages, Thumbnail};
use crate::assistant::find::Source;
use crate::document::{Document, is_low_dpi};
use crate::i18n::tr;
use crate::ui::tokens::{RADIUS, TEXT_GAP};

/// Longest title shown, in characters.
const TITLE: usize = 200;
/// The most that a small copy takes each way.
const LARGEST: f32 = 110.0;

/// What the height of these images depends on.
pub(super) fn shape(found: &[ShownImages], doc: &Document) -> [usize; 4] {
    let count = |f: &dyn Fn(&&ShownImages) -> bool| found.iter().filter(f).count();
    [
        found.len(),
        found.iter().map(|s| s.visible).sum(),
        count(&|s| s.in_use(doc).is_some()),
        count(&|s| s.page(doc).is_some()),
    ]
}

/// The image in use, or that none is, then small copies to choose from.
pub(super) fn images(ui: &mut Ui, view: &View, shown: &ShownImages) -> Option<Action> {
    let mut action = None;
    let in_use = shown.in_use(view.doc);
    if shown.offer && in_use.is_none() {
        ui.add(Label::new(tr!("FOUND_IMAGES_OFFERED")).wrap());
    } else {
        let at = in_use.unwrap_or(0);
        ui.add(Label::new(RichText::new(title(shown, at)).strong()).truncate());
        let from = RichText::new(origin(shown, at)).weak();
        ui.add(Label::new(from).truncate());
    }
    ui.add_space(TEXT_GAP);
    let gap = ui.spacing().item_spacing.x;
    let room = ui.available_width() - gap * (FOUND_ROW - 1) as f32;
    let width = (room / FOUND_ROW as f32).floor().min(LARGEST);
    let off = shown.use_off(view.doc, view.running, view.project_free);
    let visible: Vec<usize> = (0..shown.visible).collect();
    for row in visible.chunks(FOUND_ROW) {
        ui.horizontal_top(|ui| {
            for &at in row {
                let clicked = ui.push_id(&shown.images[at].id, |ui| {
                    let layout = Layout::top_down(Align::Center);
                    ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
                        ui.set_width(width);
                        image(ui, view, shown, at, in_use == Some(at), off)
                    })
                    .inner
                });
                if clicked.inner {
                    let shown = shown.id;
                    action = Some(Action::UseFound { shown, at });
                }
            }
        });
    }
    let more = shown.visible < shown.images.len();
    let page = shown.page(view.doc);
    if more || page.is_some() {
        ui.horizontal(|ui| {
            if more && ui.button(tr!("MORE_FOUND_IMAGES")).clicked() {
                action = Some(Action::MoreFound(shown.id));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(page) = page
                    && ui
                        .button(tr!("OPEN_IMAGE_PAGE"))
                        .on_hover_text(shortened(page, TITLE))
                        .clicked()
                {
                    action = Some(Action::OpenPage(shown.id));
                }
            });
        });
    }
    action
}

/// A small copy, what it prints at, and the button to use it; whether that was clicked.
fn image(
    ui: &mut Ui,
    view: &View,
    shown: &ShownImages,
    at: usize,
    in_use: bool,
    off: Option<&str>,
) -> bool {
    let candidate = &shown.images[at];
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(width), Sense::hover());
    match shown.thumbnail(&candidate.id) {
        Some(Thumbnail::Ready(texture)) => {
            let size = texture.size_vec2();
            let size = size * (width / size.max_elem().max(1.0));
            let inside = egui::Rect::from_center_size(rect.center(), size);
            egui::Image::new(texture)
                .corner_radius(RADIUS)
                .paint_at(ui, inside);
        }
        Some(Thumbnail::Failed) => {
            let ink = ui.visuals().weak_text_color();
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.painter()
                .text(rect.center(), egui::Align2::CENTER_CENTER, "?", font, ink);
        }
        Some(Thumbnail::Loading(_)) | None => {
            let size = ui.spacing().interact_size.y;
            let inside = egui::Rect::from_center_size(rect.center(), Vec2::splat(size));
            egui::Spinner::new().paint_at(ui, inside);
        }
    }
    response.on_hover_text(format!("{}\n{}", title(shown, at), origin(shown, at)));
    let (text, low) = match shown.dpi(view.doc, at) {
        _ if candidate.source.is_drawing() => (tr!("FOUND_IMAGE_DRAWING").to_owned(), false),
        Some(dpi) => (
            tr!("FOUND_IMAGE_DPI", dpi = format!("{dpi:.0}")),
            is_low_dpi(dpi),
        ),
        None => (String::new(), false),
    };
    let ink = match low {
        true => ui.visuals().warn_fg_color,
        false => ui.visuals().weak_text_color(),
    };
    let label = ui.add(Label::new(RichText::new(text).small().color(ink)).truncate());
    if low {
        label.on_hover_text(tr!("FOUND_IMAGE_LOW_DPI_HINT"));
    }
    let height = ui.spacing().interact_size.y;
    if in_use {
        ui.add_sized(
            [width, height],
            Label::new(tr!("FOUND_IMAGE_IN_USE")).truncate(),
        );
        return false;
    }
    if view.image_awaited == Some((shown.id, &candidate.id)) {
        ui.add_sized([width, height], egui::Spinner::new());
        return false;
    }
    let button = egui::Button::new(tr!("USE_FOUND_IMAGE")).truncate();
    let button = ui
        .add_enabled_ui(off.is_none(), |ui| ui.add_sized([width, height], button))
        .inner;
    let clicked = button.clicked();
    if let Some(why) = off {
        button.on_disabled_hover_text(why);
    }
    clicked
}

fn title(shown: &ShownImages, at: usize) -> String {
    match shown.images[at].title.trim() {
        "" => tr!("PICTURE_UNTITLED").to_owned(),
        title => shortened(title, TITLE),
    }
}

/// Where an image comes from.
fn origin(shown: &ShownImages, at: usize) -> String {
    let image = &shown.images[at];
    match &image.source {
        Source::Kept(_) if image.site.is_empty() => tr!("FOUND_IMAGE_BEFORE").to_owned(),
        Source::Kept(_) => tr!(
            "FOUND_IMAGE_FROM_SITE",
            site = shortened(&image.site, TITLE)
        ),
        Source::Generated(_) => tr!("FOUND_IMAGE_GENERATED").to_owned(),
        Source::File(_) => tr!("FOUND_IMAGE_FROM_FOLDERS").to_owned(),
    }
}
