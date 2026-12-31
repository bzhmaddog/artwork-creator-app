//! Reporting content the assistant made to the app's author, as the Microsoft Store asks of
//! apps that generate content: a page of the user's browser, where they write it themselves.

use crate::assistant::pictures::Service;
use crate::assistant::settings::{Provider, Settings};
use crate::i18n::tr;

/// The page that starts an issue in the app's repository.
pub(in crate::app) const NEW_ISSUE: &str =
    "https://github.com/bzhmaddog/artwork-creator-app/issues/new";

/// The page to report content made with `settings`. It holds the app's version, the provider
/// and the model, but for a service of the user's own, which may be private; nothing of the
/// conversation or the artwork.
pub(super) fn page(settings: &Settings) -> String {
    let made_with = match settings.provider {
        None | Some(Provider::Other) => String::new(),
        Some(provider) => {
            let model = match provider {
                Provider::Claude => settings.claude_model(),
                _ => settings.model.trim(),
            };
            format!("\n{}: {model}", provider.name())
        }
    };
    page_of(&made_with)
}

/// The page to report a picture: as [page], with only the service and the model that made it, not
/// the assistant's. A service is unknown when a later version of the app kept its picture.
pub(super) fn picture_page(service: Option<Service>, model: &str) -> String {
    let made_with = service.map(|service| format!("\n{}: {model}", service.name()));
    page_of(&made_with.unwrap_or_default())
}

fn page_of(made_with: &str) -> String {
    let body = format!(
        "{}\n\n\n---\nArtwork Creator {}{made_with}",
        tr!("REPORT_ASSISTANT_BODY"),
        env!("CARGO_PKG_VERSION"),
    );
    let title = encoded(tr!("REPORT_ASSISTANT_TITLE"));
    format!("{NEW_ISSUE}?title={title}&body={}", encoded(&body))
}

/// `text` as a value in an address.
fn encoded(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte.into());
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_names_the_model_and_nothing_private() {
        let mut settings = Settings {
            provider: Some(Provider::OpenAi),
            model: "gpt-6-sol".into(),
            address: "https://example.com/v1".into(),
            ..Settings::default()
        };
        let known = page(&settings);
        assert!(known.starts_with(&format!("{NEW_ISSUE}?title=")));
        assert!(known.contains(env!("CARGO_PKG_VERSION")));
        assert!(known.contains("OpenAI%3A%20gpt-6-sol"), "{known}");
        assert!(!known.contains("example"));
        settings.provider = Some(Provider::Other);
        assert!(!page(&settings).contains("gpt-6-sol"));
    }

    #[test]
    fn a_picture_s_page_names_only_what_made_it() {
        let named = picture_page(Some(Service::Google), "a-model");
        assert!(named.contains("---%0AArtwork%20Creator%20"), "{named}");
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            named.ends_with(&format!("{version}%0AGoogle%3A%20a-model")),
            "{named}"
        );
        // From a service that this version doesn't know.
        let unknown = picture_page(None, "a-model");
        assert!(unknown.ends_with(version), "{unknown}");
    }

    #[test]
    fn a_text_is_encoded_for_an_address() {
        assert_eq!(encoded("a-Z_0.~"), "a-Z_0.~");
        assert_eq!(encoded("é & #?\n"), "%C3%A9%20%26%20%23%3F%0A");
    }
}
