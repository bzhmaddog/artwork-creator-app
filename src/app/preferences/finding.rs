//! The Finding images part of Preferences' Assistant tab: the folders it may search, whether the
//! model may look at the pictures in them, and the space that images found may take.

use super::assistant::receiver;
use super::grid;
use crate::assistant;
use crate::assistant::find::settings::{LIMITS_MB, Settings};
use crate::assistant::settings::{Settings as AssistantSettings, is_local_address};
use crate::i18n::tr;
use crate::ui::callout::{Tone, callout};
use crate::ui::tokens::{BLOCK_GAP, TEXT_GAP};

/// This part of the tab. Whether a folder is to be chosen.
pub(super) fn show(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    assistant: &AssistantSettings,
) -> bool {
    ui.separator();
    ui.strong(tr!("PREFERENCES_FINDING_IMAGES"));
    ui.add_space(TEXT_GAP);
    let mut add = false;
    grid(ui).show(ui, |ui| {
        ui.label(tr!("PREFERENCES_SEARCHED_FOLDERS"));
        ui.vertical(|ui| add = folders(ui, settings, assistant));
        ui.end_row();
        ui.label(tr!("PREFERENCES_FOUND_IMAGES_SPACE"))
            .on_hover_text(tr!("PREFERENCES_FOUND_IMAGES_SPACE_HINT"));
        ui.horizontal(|ui| {
            let value = egui::DragValue::new(&mut settings.limit_mb).range(LIMITS_MB);
            ui.add(value.speed(10.0))
                .on_hover_text(tr!("PREFERENCES_FOUND_IMAGES_SPACE_HINT"));
            crate::ui::layers::unit(ui, tr!("MEGABYTES"));
        });
        ui.end_row();
    });
    ui.add_space(BLOCK_GAP);
    if settings.folders.is_empty() {
        callout(ui, Tone::Info, tr!("FINDING_IMAGES_INTRO"));
    } else {
        callout(ui, Tone::Info, &what_is_sent(settings, assistant));
    }
    ui.add_space(BLOCK_GAP);
    callout(ui, Tone::Info, tr!("FINDING_IMAGES_RIGHTS"));
    add
}

/// The folders allowed, and whether the model may look in them.
fn folders(ui: &mut egui::Ui, settings: &mut Settings, assistant: &AssistantSettings) -> bool {
    let mut removed = None;
    for (i, folder) in settings.folders.iter().enumerate() {
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
            layout,
            |ui| {
                if ui.button(tr!("REMOVE_SEARCHED_FOLDER")).clicked() {
                    removed = Some(i);
                }
                let left = egui::Layout::left_to_right(egui::Align::Center);
                ui.with_layout(left, |ui| {
                    let path = folder.display().to_string();
                    ui.add(egui::Label::new(egui::RichText::new(path).weak()).truncate());
                });
            },
        );
    }
    if let Some(i) = removed {
        settings.folders.remove(i);
    }
    let add = ui.button(tr!("ADD_SEARCHED_FOLDER")).clicked();
    let blind = assistant.images_tested && !assistant.sees_images;
    // Kept as it was chosen, for a model that sees them.
    let mut look = settings.look && !blind;
    ui.add_enabled_ui(!blind && !settings.folders.is_empty(), |ui| {
        let text = egui::Checkbox::new(&mut look, tr!("LOOK_AT_FOLDER_IMAGES"));
        if ui.add(text).changed() {
            settings.look = look;
        }
    });
    if blind {
        ui.weak(tr!("LOOK_AT_FOLDER_IMAGES_BLIND"));
    }
    add
}

/// What a search in the folders sends, and to whom.
fn what_is_sent(settings: &Settings, assistant: &AssistantSettings) -> String {
    let address = |provider| assistant::address(provider, &assistant.address);
    let provider = assistant.provider;
    let name = provider.and_then(|provider| receiver(provider, assistant));
    let name = name.unwrap_or_else(|| tr!("THE_AI_PROVIDER").to_owned());
    let blind = assistant.images_tested && !assistant.sees_images;
    let mut text = if settings.look && !blind {
        tr!("FINDING_IMAGES_SENT_WITH_COPIES", name = name)
    } else {
        tr!("FINDING_IMAGES_SENT", name = name)
    };
    if provider.is_some_and(|provider| is_local_address(address(provider))) {
        text.push(' ');
        text.push_str(tr!("ASSISTANT_SENT_LOCALLY"));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::assistant::tests::Window;
    use super::*;
    use crate::assistant::settings::Provider;
    use crate::ui::file_dialog::Purpose;

    /// Preferences with a folder allowed.
    fn window(name: &str, provider: Option<Provider>) -> Window {
        let mut w = Window::new(&format!("finding-{name}"), provider);
        w.app.find_settings.folders = vec!["/photos/fish".into()];
        w
    }

    fn says(w: &mut Window, text: &str) -> bool {
        w.draw().iter().any(|(t, _)| t.contains(text))
    }

    #[test]
    fn removing_a_folder_stops_its_search_at_once() {
        let mut w = window("remove", None);
        assert!(w.has("/photos/fish") && !w.has(tr!("FINDING_IMAGES_INTRO")));
        w.click_last(tr!("REMOVE_SEARCHED_FOLDER"));
        assert!(w.app.find_settings.folders.is_empty());
        assert!(!w.has("/photos/fish") && w.has(tr!("FINDING_IMAGES_INTRO")));
    }

    #[test]
    fn a_folder_is_chosen_and_added() {
        let mut w = Window::new("finding-add", None);
        w.app.native_dialogs = false;
        w.click_last(tr!("ADD_SEARCHED_FOLDER"));
        assert!(w.app.browser.is_open());
        w.app.browser.close();
        let ctx = w.ctx.clone();
        let folder = PathBuf::from("/photos");
        (w.app).on_files(&ctx, Purpose::SearchedFolder, vec![folder.clone()], false);
        assert_eq!(w.app.find_settings.folders, [folder]);
        assert!(w.app.overwrite.is_none() && w.has("/photos"));
    }

    #[test]
    fn a_blind_model_cant_look() {
        let mut w = window("blind", Some(Provider::OpenAi));
        assert!(says(&mut w, "goes to OpenAI") && !says(&mut w, "small copies"));
        w.click_last(tr!("LOOK_AT_FOLDER_IMAGES"));
        assert!(w.app.find_settings.look && says(&mut w, "small copies"));
        w.app.assistant_settings.images_tested = true;
        assert!(w.has(tr!("LOOK_AT_FOLDER_IMAGES_BLIND")) && !says(&mut w, "small copies"));
        w.click_last(tr!("LOOK_AT_FOLDER_IMAGES"));
        assert!(w.app.find_settings.look, "kept for a model that sees");
        w.app.assistant_settings.sees_images = true;
        assert!(says(&mut w, "small copies"));
    }

    #[test]
    fn a_local_model_keeps_them_here() {
        let mut w = window("local", Some(Provider::Ollama));
        w.app.assistant_settings.address = Provider::Ollama.address().into();
        let texts = w.draw();
        let sent = texts
            .iter()
            .find(|(t, _)| t.contains("goes to http://localhost"));
        let sent = &sent.unwrap_or_else(|| panic!("{texts:?}")).0;
        assert!(sent.ends_with(tr!("ASSISTANT_SENT_LOCALLY")), "{sent}");
    }
}
