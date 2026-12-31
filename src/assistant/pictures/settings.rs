//! Which service makes the pictures, and with which of its models.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Service;
use crate::assistant::settings::Saved;

/// Where eframe keeps the settings.
const STORAGE_KEY: &str = "assistant_pictures";

/// The settings of the pictures. Keys aren't among them: see [`crate::assistant::keys`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// None until one is chosen: nothing is sent before.
    #[serde(serialize_with = "service_id", deserialize_with = "known_service")]
    pub service: Option<Service>,
    /// The [`super::Model::id`] of the service's model.
    #[serde(deserialize_with = "text")]
    pub model: String,
    /// The model that the other services had when another was chosen, by [`Service::id`].
    #[serde(deserialize_with = "texts")]
    pub others: BTreeMap<String, String>,
}

impl Settings {
    /// The settings saved by a previous session, or none.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let saved = storage.and_then(|s| eframe::get_value(s, STORAGE_KEY));
        let mut settings: Self = saved.unwrap_or_default();
        // One that is gone, or of a later version.
        settings.model = model_of(settings.service, &settings.model);
        settings
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, self);
    }

    /// Uses another service, with the model it last had, or else its usual one.
    pub fn choose(&mut self, service: Option<Service>) {
        if service == self.service {
            return;
        }
        let model = std::mem::take(&mut self.model);
        if let Some(left) = self.service {
            self.others.insert(left.id().to_owned(), model);
        }
        self.service = service;
        let had = service.and_then(|service| self.others.remove(service.id()));
        self.model = model_of(service, &had.unwrap_or_default());
    }
}

/// The service's model of this id, or else its usual one; empty without a service.
fn model_of(service: Option<Service>, id: &str) -> String {
    service
        .map_or("", |service| service.model(id).id)
        .to_owned()
}

fn service_id<S: serde::Serializer>(
    service: &Option<Service>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    service.map(Service::id).serialize(serializer)
}

/// A service saved by a later version counts as none, and the other settings are read.
fn known_service<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Service>, D::Error> {
    let id = Saved::deserialize(deserializer)?.text();
    Ok(id.as_deref().and_then(Service::from_id))
}

fn text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Saved::deserialize(deserializer)?.text().unwrap_or_default())
}

/// Without those that aren't names, so that the other settings are read.
fn texts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    let saved = BTreeMap::<String, Saved>::deserialize(deserializer)?;
    Ok(saved
        .into_iter()
        .filter_map(|(id, model)| Some((id, model.text()?)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::testing::Memory;

    fn usual() -> &'static str {
        Service::Google.models()[0].id
    }

    fn other() -> &'static str {
        Service::Google.models()[1].id
    }

    /// What is read from settings written as `saved`.
    fn read(saved: &str) -> Settings {
        let mut storage = Memory::default();
        storage.0.insert(STORAGE_KEY.into(), saved.into());
        Settings::load(Some(&storage))
    }

    #[test]
    fn no_service_until_one_is_chosen() {
        let mut settings = Settings::load(Some(&Memory::default()));
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.service, None);
        settings.choose(Some(Service::Google));
        assert_eq!(settings.service, Some(Service::Google));
        assert_eq!(settings.model, usual());
    }

    #[test]
    fn settings_are_kept_without_a_key() {
        let settings = Settings {
            service: Some(Service::Google),
            model: other().into(),
            others: BTreeMap::from([("later".into(), "a-model".into())]),
        };
        let mut storage = Memory::default();
        settings.save(&mut storage);
        assert_eq!(Settings::load(Some(&storage)), settings);
        let saved = &storage.0[STORAGE_KEY];
        assert!(!saved.to_lowercase().contains("key"), "{saved}");
    }

    #[test]
    fn an_unknown_model_becomes_the_default() {
        for model in ["\"of-a-later-version\"", "\"\"", "4", "None"] {
            let settings = read(&format!("(service:Some(\"google\"),model:{model})"));
            assert_eq!(settings.service, Some(Service::Google), "{model}");
            assert_eq!(settings.model, usual(), "{model}");
        }
        // Also one that the service had before.
        let mut settings = read("(others:{\"google\":\"of-a-later-version\"})");
        settings.choose(Some(Service::Google));
        assert_eq!(settings.model, usual());
    }

    #[test]
    fn an_unknown_service_reads_as_none() {
        for service in ["Some(\"of-a-later-version\")", "4", "\"\""] {
            let saved = format!(
                "(service:{service},model:\"a-model\",others:{{\"google\":\"{}\"}})",
                other()
            );
            let mut settings = read(&saved);
            assert_eq!(settings.service, None, "{service}");
            assert_eq!(settings.model, "", "{service}");
            settings.choose(Some(Service::Google));
            assert_eq!(settings.model, other(), "{service}");
        }
    }

    #[test]
    fn a_bad_model_kept_for_another_service_loses_nothing_else() {
        for bad in ["4", "None", "(a:1)", "[\"x\"]"] {
            let saved = format!(
                "(service:Some(\"google\"),model:\"{}\",others:{{\"openai\":{bad},\"later\":\"m\"}})",
                other()
            );
            let settings = read(&saved);
            assert_eq!(settings.service, Some(Service::Google), "{bad}");
            assert_eq!(settings.model, other(), "{bad}");
            let kept = BTreeMap::from([("later".into(), "m".into())]);
            assert_eq!(settings.others, kept, "{bad}");
        }
    }

    #[test]
    fn each_service_keeps_its_model() {
        let saved = format!("(service:Some(\"google\"),model:\"{}\")", other());
        let mut settings = read(&saved);
        settings.choose(Some(Service::OpenAi));
        assert_eq!(settings.model, "gpt-image-2.6-sunburst");
        settings.model = "gpt-image-2.6-flare".into();
        settings.choose(Some(Service::Google));
        assert_eq!(settings.model, other());
        let mut storage = Memory::default();
        settings.save(&mut storage);
        let mut settings = Settings::load(Some(&storage));
        settings.choose(Some(Service::OpenAi));
        assert_eq!(settings.model, "gpt-image-2.6-flare");
    }

    #[test]
    fn a_service_chosen_again_has_its_model() {
        let mut settings = Settings::default();
        settings.choose(Some(Service::Google));
        settings.model = other().into();
        settings.choose(None);
        assert_eq!(settings.model, "");
        settings.choose(Some(Service::Google));
        assert_eq!(settings.model, other());
        // The same one again changes nothing.
        let now = settings.clone();
        settings.choose(Some(Service::Google));
        assert_eq!(settings, now);
    }
}
