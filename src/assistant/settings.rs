//! Which provider and model the assistant uses, and at what address.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::Proxy;
use ureq::http::Uri;

use crate::i18n::tr;

/// Where eframe keeps the settings.
const STORAGE_KEY: &str = "assistant";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Claude,
    OpenAi,
    Gemini,
    Mistral,
    OpenRouter,
    Ollama,
    LmStudio,
    /// Any compatible service.
    Other,
}

/// How much a model is to reason before it answers, where that can be chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reasoning {
    Low,
    #[default]
    Medium,
    High,
}

/// The assistant's settings. Keys aren't among them: see [`super::keys`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// None until one is set up: nothing is sent before.
    #[serde(serialize_with = "provider_id", deserialize_with = "known_provider")]
    pub provider: Option<Provider>,
    pub model: String,
    pub address: String,
    /// The model can be sent pictures.
    pub sees_images: bool,
    /// Whether it can is known, from Test.
    pub images_tested: bool,
    /// Test has shown that the model can't use tools: nothing is asked of it.
    pub no_tools: bool,
    /// The tokens the model has room for, where the provider says it.
    pub context: Option<u64>,
    /// How much the model is to reason, where that can be chosen (see [`Settings::levels`]).
    #[serde(serialize_with = "reasoning_id", deserialize_with = "known_reasoning")]
    pub reasoning: Reasoning,
    /// What the other providers had when another was chosen, by [`Provider::id`].
    pub others: BTreeMap<String, Remembered>,
}

/// What is kept of a provider that isn't the one in use: the fields of [`Settings`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    model: String,
    address: String,
    sees_images: bool,
    images_tested: bool,
    no_tools: bool,
    context: Option<u64>,
    #[serde(serialize_with = "reasoning_id", deserialize_with = "known_reasoning")]
    reasoning: Reasoning,
}

/// Why an address isn't accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressProblem {
    /// Not an address, or one with a query or a fragment.
    Invalid,
    /// Neither http nor https.
    NotHttp,
    /// It holds a user name or a password.
    UserInfo,
    /// Plain http to somewhere else than this computer or a private network.
    PlainHttp,
}

impl Provider {
    pub const ALL: [Provider; 8] = [
        Provider::Claude,
        Provider::OpenAi,
        Provider::Gemini,
        Provider::Mistral,
        Provider::OpenRouter,
        Provider::Ollama,
        Provider::LmStudio,
        Provider::Other,
    ];

    /// The name it is saved under, and its key with it: never change one.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
            Provider::Mistral => "mistral",
            Provider::OpenRouter => "openrouter",
            Provider::Ollama => "ollama",
            Provider::LmStudio => "lmstudio",
            Provider::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Where it usually answers; empty for [`Provider::Other`], which has no usual one.
    pub fn address(self) -> &'static str {
        match self {
            Provider::Claude => "https://api.anthropic.com",
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Provider::Mistral => "https://api.mistral.ai/v1",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Ollama => "http://localhost:11434/v1",
            Provider::LmStudio => "http://localhost:1234/v1",
            Provider::Other => "",
        }
    }

    /// Whether it can't be used without a key; [`Provider::Other`] may have one.
    pub fn needs_key(self) -> bool {
        !matches!(
            self,
            Provider::Ollama | Provider::LmStudio | Provider::Other
        )
    }

    /// Whether it may be given a key.
    pub fn takes_key(self) -> bool {
        self.needs_key() || self == Provider::Other
    }

    pub fn name(self) -> &'static str {
        match self {
            Provider::Claude => "Claude",
            Provider::OpenAi => "OpenAI",
            Provider::Gemini => "Gemini",
            Provider::Mistral => "Mistral",
            Provider::OpenRouter => "OpenRouter",
            Provider::Ollama => "Ollama",
            Provider::LmStudio => "LM Studio",
            Provider::Other => tr!("ASSISTANT_OTHER_PROVIDER"),
        }
    }
}

impl Reasoning {
    pub const ALL: [Reasoning; 3] = [Reasoning::Low, Reasoning::Medium, Reasoning::High];

    /// The name it is saved under, which is OpenAI's too: never change one.
    pub fn id(self) -> &'static str {
        match self {
            Reasoning::Low => "low",
            Reasoning::Medium => "medium",
            Reasoning::High => "high",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Reasoning::Low => tr!("ASSISTANT_REASONING_LOW"),
            Reasoning::Medium => tr!("ASSISTANT_REASONING_MEDIUM"),
            Reasoning::High => tr!("ASSISTANT_REASONING_HIGH"),
        }
    }

    /// The closest of a model's `levels`, the least first: the next one up, or the highest.
    pub fn among(self, levels: &[Reasoning]) -> Option<Reasoning> {
        let up = levels.iter().find(|level| **level >= self);
        up.or(levels.last()).copied()
    }
}

impl AddressProblem {
    /// What to tell the user.
    pub fn text(self) -> &'static str {
        match self {
            AddressProblem::Invalid => tr!("ASSISTANT_ADDRESS_INVALID"),
            AddressProblem::NotHttp => tr!("ASSISTANT_ADDRESS_NOT_HTTP"),
            AddressProblem::UserInfo => tr!("ASSISTANT_ADDRESS_USER_INFO"),
            AddressProblem::PlainHttp => tr!("ASSISTANT_ADDRESS_PLAIN_HTTP"),
        }
    }
}

impl Settings {
    /// The settings saved by a previous session, or none.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        storage
            .and_then(|s| eframe::get_value(s, STORAGE_KEY))
            .unwrap_or_default()
    }

    /// Not a refused address that may hold a secret.
    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let mut saved = self.clone();
        let others = saved.others.values_mut().map(|other| &mut other.address);
        for address in std::iter::once(&mut saved.address).chain(others) {
            if may_hold_secret(address) {
                address.clear();
            }
        }
        eframe::set_value(storage, STORAGE_KEY, &saved);
    }

    /// Uses another provider, as it was when it was last used, what Test found included. One
    /// never used starts with its usual model and address.
    pub fn choose(&mut self, provider: Option<Provider>) {
        if provider == self.provider {
            return;
        }
        let before = std::mem::take(self);
        self.others = before.others;
        if let Some(left) = before.provider {
            let kept = Remembered {
                model: before.model,
                address: before.address,
                sees_images: before.sees_images,
                images_tested: before.images_tested,
                no_tools: before.no_tools,
                context: before.context,
                reasoning: before.reasoning,
            };
            self.others.insert(left.id().to_owned(), kept);
        }
        self.provider = provider;
        let Some(provider) = provider else {
            return;
        };
        let known = self.others.remove(provider.id());
        let known = known.unwrap_or_else(|| Remembered {
            model: match provider {
                Provider::Claude => super::claude::DEFAULT_MODEL.to_owned(),
                _ => String::new(),
            },
            // Those on the internet have one that can't be changed.
            address: match provider.needs_key() {
                true => String::new(),
                false => provider.address().to_owned(),
            },
            ..Remembered::default()
        });
        self.model = known.model;
        self.address = known.address;
        self.sees_images = known.sees_images;
        self.images_tested = known.images_tested;
        self.no_tools = known.no_tools;
        self.context = known.context;
        self.reasoning = known.reasoning;
    }

    /// The same provider, model, address and level of reasoning, with what `known` says that the
    /// model can do.
    pub fn with_known(self, known: Self) -> Self {
        Self {
            provider: self.provider,
            model: self.model,
            address: self.address,
            reasoning: self.reasoning,
            others: self.others,
            ..known
        }
    }

    /// Enough is set for the assistant to be asked something, but for the key: whether there is
    /// one isn't known here.
    pub fn is_complete(&self) -> bool {
        let Some(provider) = self.provider else {
            return false;
        };
        let model = !self.model.trim().is_empty() || provider == Provider::Claude;
        let address = super::address(provider, &self.address);
        model && check_address(address).is_ok() && !self.no_tools
    }

    /// A conversation started with `self` can go on with `other`: the same is sent, to the
    /// same model.
    pub fn same_chat(&self, other: &Self) -> bool {
        self.same_model(other) && self.sees_images == other.sees_images
    }

    /// The levels of reasoning that the model can be asked for, the least first: none for a
    /// model that has none, or a provider where they aren't chosen.
    pub fn levels(&self) -> &'static [Reasoning] {
        match self.provider {
            Some(Provider::Claude) => &Reasoning::ALL,
            Some(Provider::OpenAi) => super::responses::levels(&self.model),
            _ => &[],
        }
    }

    /// The model asked for when the provider is Claude: the usual one if none is typed.
    pub fn claude_model(&self) -> &str {
        match self.model.trim() {
            "" => super::claude::DEFAULT_MODEL,
            model => model,
        }
    }

    /// `other` is for the same model, at the same address.
    pub fn same_model(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.model == other.model
            && self.address == other.address
    }
}

/// A name, or whatever else is there: read all the same, so that the other settings are.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Saved {
    Text(Option<String>),
    Other(serde::de::IgnoredAny),
}

impl Saved {
    fn text(self) -> Option<String> {
        match self {
            Saved::Text(text) => text,
            Saved::Other(_) => None,
        }
    }
}

fn provider_id<S: serde::Serializer>(
    provider: &Option<Provider>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    provider.map(Provider::id).serialize(serializer)
}

/// A provider saved by a later version counts as none, and the other settings are read.
fn known_provider<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Provider>, D::Error> {
    let id = Saved::deserialize(deserializer)?.text();
    Ok(id.as_deref().and_then(Provider::from_id))
}

fn reasoning_id<S: serde::Serializer>(
    reasoning: &Reasoning,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    reasoning.id().serialize(serializer)
}

/// A level saved by a later version counts as the usual one, and the other settings are read.
fn known_reasoning<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Reasoning, D::Error> {
    let id = Saved::deserialize(deserializer)?.text();
    let known = (Reasoning::ALL.into_iter()).find(|r| id.as_deref() == Some(r.id()));
    Ok(known.unwrap_or_default())
}

/// Whether requests, and the key with them, can be sent to this address.
pub fn check_address(url: &str) -> Result<(), AddressProblem> {
    // Not normalized: `http://` without its slashes would read as a host named http.
    let url = url.trim();
    // The parser drops a fragment, and a path couldn't be added after either.
    if url.contains(['?', '#']) {
        return Err(AddressProblem::Invalid);
    }
    // ureq's own parser: it sees the host that the request goes to.
    let uri: Uri = url.parse().map_err(|_| AddressProblem::Invalid)?;
    let plain = match uri.scheme_str() {
        Some("http") => true,
        Some("https") => false,
        // Another scheme, or none as in `localhost:1234`.
        _ => return Err(AddressProblem::NotHttp),
    };
    let authority = uri.authority().ok_or(AddressProblem::Invalid)?.as_str();
    if authority.contains('@') {
        return Err(AddressProblem::UserInfo);
    }
    let host = uri.host().filter(|h| !h.is_empty());
    let host = host.ok_or(AddressProblem::Invalid)?;
    // What follows the host can only be a port. The parser lets more through, as in
    // `[::1]evil.com` or `:+80`.
    let is_port = |p: &str| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok();
    let rest = authority.strip_prefix(host);
    if !rest.is_some_and(|r| r.is_empty() || r.strip_prefix(':').is_some_and(is_port)) {
        return Err(AddressProblem::Invalid);
    }
    if plain && !is_local(host) {
        return Err(AddressProblem::PlainHttp);
    }
    Ok(())
}

/// Whether a refused address may hold a user name or a password, or a key after `?` or `#`:
/// what is wrong with it can be something else, found first.
fn may_hold_secret(url: &str) -> bool {
    url.contains(['@', '?', '#']) && check_address(url).is_err()
}

/// Whether the address is on this computer or a private network.
pub fn is_local_address(address: &str) -> bool {
    let uri = address.trim().parse::<Uri>();
    uri.is_ok_and(|uri| uri.host().is_some_and(is_local))
}

/// Whether the host is this computer or one of a private network. Only addresses and
/// `localhost` itself: any other name may lead anywhere.
fn is_local(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    // An IPv6 address is between brackets.
    let ip = host.trim_start_matches('[').trim_end_matches(']');
    match ip.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Err(_) => false,
    }
}

/// A typed address without the spaces around it and its last slash, to add a path to.
pub fn normalize_address(url: &str) -> &str {
    url.trim().trim_end_matches('/')
}

/// The server that an address leads to: its scheme, host and port, written the same however
/// they were typed. None for an address that isn't accepted.
pub fn server_of(url: &str) -> Option<String> {
    check_address(url).ok()?;
    let uri: Uri = url.trim().parse().ok()?;
    let scheme = uri.scheme_str()?.to_lowercase();
    let host = uri.host()?.to_lowercase();
    let usual = if scheme == "http" { 80 } else { 443 };
    Some(match uri.port_u16().filter(|port| *port != usual) {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// The HTTP client for requests to providers: it follows no redirect, so that a key goes
/// nowhere else; a redirect comes back as the answer. A request takes at most `total`.
/// Requests to this computer or a private network, as `address` is, skip the
/// environment's proxy.
pub fn agent(address: &str, connect: Duration, total: Duration) -> ureq::Agent {
    agent_with(address, connect, total, Proxy::try_from_env())
}

fn agent_with(
    address: &str,
    connect: Duration,
    total: Duration,
    env_proxy: Option<Proxy>,
) -> ureq::Agent {
    let local = is_local_address(address);
    ureq::Agent::config_builder()
        .proxy(env_proxy.filter(|_| !local))
        .max_redirects(0)
        .timeout_connect(Some(connect))
        .timeout_global(Some(total))
        .build()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Settings kept in memory.
    #[derive(Default)]
    struct Memory(BTreeMap<String, String>);

    impl eframe::Storage for Memory {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_owned(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    fn some_settings() -> Settings {
        Settings {
            provider: Some(Provider::Ollama),
            model: "llama".into(),
            address: "http://localhost:11434/v1".into(),
            sees_images: true,
            images_tested: true,
            no_tools: true,
            context: Some(65_536),
            reasoning: Reasoning::Low,
            others: BTreeMap::from([(
                "claude".to_owned(),
                Remembered {
                    model: "claude-opus-5-6".into(),
                    sees_images: true,
                    images_tested: true,
                    reasoning: Reasoning::High,
                    ..Remembered::default()
                },
            )]),
        }
    }

    #[test]
    fn plain_http_is_for_local_addresses() {
        for url in [
            "http://localhost:11434/v1",
            "http://LocalHost",
            "http://127.0.0.1:1234",
            "http://127.8.9.10/v1",
            "http://10.0.0.2",
            "http://172.16.0.1",
            "http://172.31.255.255:80",
            "http://192.168.1.20:8080",
            "http://169.254.3.4",
            "http://[::1]:1234/v1",
            "http://[fe80::1]",
            "http://[fd12:3456::1]:8080",
            "http://[::ffff:192.168.1.20]",
            "HTTP://localhost",
            "https://example.com/v1",
            "https://8.8.8.8",
            "  https://example.com/v1/ \n",
        ] {
            assert_eq!(check_address(url), Ok(()), "{url}");
        }
        for url in [
            "http://example.com",
            "http://localhost.example.com",
            "http://api.localhost",
            "http://127.0.0.1.example.com",
            "http://192.168.1.20.example.com",
            "http://8.8.8.8",
            "http://172.15.0.1",
            "http://172.32.0.1",
            "http://192.169.0.1",
            "http://0.0.0.0",
            "http://127.1",
            "http://[2001:db8::1]",
            "http://[::ffff:8.8.8.8]",
        ] {
            assert_eq!(check_address(url), Err(AddressProblem::PlainHttp), "{url}");
        }
        for url in ["ftp://localhost", "localhost:11434", "ws://localhost"] {
            assert_eq!(check_address(url), Err(AddressProblem::NotHttp), "{url}");
        }
        for url in [
            "http://user@localhost",
            "http://127.0.0.1@example.com",
            "https://user:secret@example.com",
        ] {
            assert_eq!(check_address(url), Err(AddressProblem::UserInfo), "{url}");
        }
        for url in [
            "",
            "example.com/v1",
            "http://",
            "file:///etc/passwd",
            "http://local host",
            "http://localhost:port",
            "http://localhost:99999",
            "http://localhost:",
            "http://localhost:+80",
            "http://[::1]evil.com:80",
            "http://[::1].evil.com:80",
            "https://example.com/v1?key=1",
            "https://example.com/v1#part",
        ] {
            assert_eq!(check_address(url), Err(AddressProblem::Invalid), "{url}");
        }
    }

    #[test]
    fn a_typed_address_loses_its_spaces_and_last_slash() {
        assert_eq!(
            normalize_address(" http://localhost:1234/v1/\n"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            normalize_address("https://example.com"),
            "https://example.com"
        );
    }

    #[test]
    fn the_providers_own_addresses_pass_the_check() {
        for provider in Provider::ALL {
            if provider != Provider::Other {
                assert_eq!(check_address(provider.address()), Ok(()), "{provider:?}");
            }
            assert_eq!(Provider::from_id(provider.id()), Some(provider));
        }
        let keyless = |p: &Provider| !p.needs_key();
        assert_eq!(
            Provider::ALL
                .into_iter()
                .filter(keyless)
                .collect::<Vec<_>>(),
            [Provider::Ollama, Provider::LmStudio, Provider::Other]
        );
    }

    #[test]
    fn settings_are_kept() {
        let mut storage = Memory::default();
        assert_eq!(Settings::load(Some(&storage)), Settings::default());
        some_settings().save(&mut storage);
        assert_eq!(Settings::load(Some(&storage)), some_settings());
    }

    #[test]
    fn settings_saved_before_the_others_were_kept_are_read() {
        let mut storage = Memory::default();
        let saved = "(provider:Some(\"ollama\"),model:\"llama\",\
                     address:\"http://localhost:11434/v1\",sees_images:true,images_tested:true,\
                     no_tools:true,context:Some(65536))";
        storage.0.insert(STORAGE_KEY.into(), saved.into());
        // Nor was how much to reason.
        let expected = Settings {
            reasoning: Reasoning::Medium,
            others: BTreeMap::new(),
            ..some_settings()
        };
        assert_eq!(Settings::load(Some(&storage)), expected);
    }

    #[test]
    fn a_provider_chosen_again_is_as_it_was_also_in_another_session() {
        let mut settings = some_settings();
        for provider in [Some(Provider::Claude), None, Some(Provider::OpenAi)] {
            settings.choose(provider);
            let mut storage = Memory::default();
            settings.save(&mut storage);
            settings = Settings::load(Some(&storage));
        }
        assert_eq!((&*settings.model, &*settings.address), ("", ""));
        assert_eq!(settings.reasoning, Reasoning::Medium);
        settings.choose(Some(Provider::Claude));
        assert_eq!(settings.model, "claude-opus-5-6");
        assert_eq!(settings.reasoning, Reasoning::High);
        assert!(settings.sees_images && !settings.no_tools && settings.context.is_none());
        settings.choose(Some(Provider::Ollama));
        let before = some_settings();
        assert!(settings.same_chat(&before) && settings.images_tested && settings.no_tools);
        assert_eq!(settings.context, before.context);
        assert_eq!(settings.reasoning, Reasoning::Low);
        // The same one again changes nothing.
        let now = settings.clone();
        settings.choose(Some(Provider::Ollama));
        assert_eq!(settings, now);
    }

    #[test]
    fn it_is_complete_with_a_model_that_works_and_an_address() {
        let with = |provider, model: &str, address: &str| Settings {
            provider,
            model: model.into(),
            address: address.into(),
            ..Settings::default()
        };
        let other = Some(Provider::Other);
        // Claude has a usual model, Ollama a usual address.
        assert!(with(Some(Provider::Claude), "", "").is_complete());
        assert!(with(Some(Provider::Ollama), "m", "").is_complete());
        assert!(with(other, "m", "https://example.com").is_complete());
        assert!(!with(None, "m", "https://example.com").is_complete());
        assert!(!with(other, " ", "https://example.com").is_complete());
        assert!(!with(other, "m", "").is_complete());
        assert!(!with(other, "m", "http://example.com").is_complete());
        let no_tools = Settings {
            no_tools: true,
            ..with(other, "m", "https://example.com")
        };
        assert!(!no_tools.is_complete());
    }

    #[test]
    fn an_unknown_provider_keeps_the_rest() {
        let mut storage = Memory::default();
        some_settings().save(&mut storage);
        let saved = storage.0[STORAGE_KEY].replace("\"ollama\"", "\"of-a-later-version\"");
        storage.0.insert(STORAGE_KEY.into(), saved);
        let expected = Settings {
            provider: None,
            ..some_settings()
        };
        assert_eq!(Settings::load(Some(&storage)), expected);
    }

    #[test]
    fn an_unknown_level_of_reasoning_keeps_the_rest() {
        let mut storage = Memory::default();
        some_settings().save(&mut storage);
        let saved = storage.0[STORAGE_KEY].replace("\"low\"", "\"of-a-later-version\"");
        assert!(saved.contains("of-a-later-version"), "{saved}");
        storage.0.insert(STORAGE_KEY.into(), saved);
        let expected = Settings {
            reasoning: Reasoning::Medium,
            ..some_settings()
        };
        assert_eq!(Settings::load(Some(&storage)), expected);
    }

    /// Whatever a later version, or a hand, put there.
    #[test]
    fn what_is_no_text_keeps_the_rest() {
        for other in ["4", "None", "true", "Some(4)", "[1]", "(level:1)", "Low"] {
            for (field, expected) in [
                (
                    "reasoning:\"low\"",
                    Settings {
                        reasoning: Reasoning::Medium,
                        ..some_settings()
                    },
                ),
                (
                    "provider:Some(\"ollama\")",
                    Settings {
                        provider: None,
                        ..some_settings()
                    },
                ),
            ] {
                let mut storage = Memory::default();
                some_settings().save(&mut storage);
                let saved = &storage.0[STORAGE_KEY];
                assert!(saved.contains(field), "{saved}");
                let name = field.split(':').next().unwrap();
                let saved = saved.replacen(field, &format!("{name}:{other}"), 1);
                storage.0.insert(STORAGE_KEY.into(), saved);
                assert_eq!(Settings::load(Some(&storage)), expected, "{name}: {other}");
            }
        }
    }

    /// The conversation goes on with another, and what Test found stays.
    #[test]
    fn the_level_of_reasoning_is_apart_from_the_model() {
        let before = some_settings();
        let now = Settings {
            reasoning: Reasoning::High,
            ..some_settings()
        };
        assert!(now.same_chat(&before) && now.same_model(&before));
        // It stays with another model of the provider.
        assert_eq!(now.with_known(before).reasoning, Reasoning::High);
    }

    #[test]
    fn the_levels_are_those_of_the_provider_s_model() {
        for provider in Provider::ALL {
            for (model, of_openai) in [
                ("gpt-6-sol", &Reasoning::ALL[..]),
                ("gpt-5.5-pro", &[Reasoning::Medium, Reasoning::High]),
                ("gpt-4o", &[]),
            ] {
                let settings = Settings {
                    provider: Some(provider),
                    model: model.into(),
                    ..Settings::default()
                };
                let expected = match provider {
                    Provider::Claude => &Reasoning::ALL,
                    Provider::OpenAi => of_openai,
                    _ => &[],
                };
                assert_eq!(settings.levels(), expected, "{provider:?} {model}");
            }
        }
        assert!(Settings::default().levels().is_empty());
    }

    #[test]
    fn settings_never_hold_a_key() {
        let mut storage = Memory::default();
        some_settings().save(&mut storage);
        let saved = &storage.0[STORAGE_KEY];
        assert!(saved.contains("sees_images"), "{saved}");
        assert!(!saved.to_lowercase().contains("key"), "{saved}");
    }

    #[test]
    fn an_address_that_may_hold_a_secret_is_never_saved() {
        for address in [
            "https://me:secret@example.com/v1",
            "https://secret@example.com",
            "https://me:secret@example.com/v1?a=b",
            "ftp://me:secret@example.com",
            "me:secret@example.com/v1",
            "https://me:secret@exam ple.com",
            "https://example.com/v1?key=secret",
            "example.com/v1?key=secret",
            "https://example.com/v1#secret",
        ] {
            let mut settings = some_settings();
            settings.address = address.into();
            // In use, then left for another.
            for _ in 0..2 {
                let mut storage = Memory::default();
                settings.save(&mut storage);
                let saved = &storage.0[STORAGE_KEY];
                assert!(!saved.contains("secret"), "{saved}");
                // The rest is.
                assert!(saved.contains("llama"), "{saved}");
                settings.choose(Some(Provider::Claude));
            }
            settings.choose(Some(Provider::Ollama));
            assert_eq!(settings.address, address, "still in its field");
            // Saved by an earlier version, it goes with the next save.
            let mut storage = Memory::default();
            eframe::set_value(&mut storage, STORAGE_KEY, &settings);
            assert!(storage.0[STORAGE_KEY].contains("secret"));
            Settings::load(Some(&storage)).save(&mut storage);
            assert!(!storage.0[STORAGE_KEY].contains("secret"));
        }
        // An address that is refused for something else, or not at all, is kept.
        for address in ["localhost:1234", "https://example.com/@me/v1"] {
            let mut settings = some_settings();
            settings.address = address.into();
            let mut storage = Memory::default();
            settings.save(&mut storage);
            assert_eq!(Settings::load(Some(&storage)).address, address);
        }
    }

    /// A proxy would get the request, and in clear over plain http.
    #[test]
    fn a_local_address_is_reached_without_the_environments_proxy() {
        let proxied = |address: &str| {
            let proxy = Proxy::new("http://proxy.invalid:3128").unwrap();
            let second = Duration::from_secs(1);
            let agent = agent_with(address, second, second, Some(proxy));
            agent.config().proxy().is_some()
        };
        for address in [
            "http://localhost:11434/v1",
            "https://localhost",
            " http://127.0.0.1:1234/ ",
            "http://192.168.1.20:8080",
            "https://10.0.0.2/v1",
            "http://[::1]:1234/v1",
        ] {
            assert!(!proxied(address), "{address}");
        }
        for address in [
            "https://api.openai.com/v1",
            "https://8.8.8.8",
            "https://localhost.example.com",
        ] {
            assert!(proxied(address), "{address}");
        }
    }

    #[test]
    fn a_server_is_a_scheme_a_host_and_a_port() {
        for (url, server) in [
            ("https://Example.com/v1/", "https://example.com"),
            (" HTTPS://example.com:443", "https://example.com"),
            ("https://example.com:80/v1", "https://example.com:80"),
            ("http://localhost:1234/v1", "http://localhost:1234"),
            ("http://localhost:0080", "http://localhost"),
            ("http://[FD12::1]:8080/", "http://[fd12::1]:8080"),
        ] {
            assert_eq!(server_of(url).as_deref(), Some(server), "{url}");
        }
        for url in [
            "",
            "example.com",
            "http://example.com",
            "https://me@example.com",
        ] {
            assert_eq!(server_of(url), None, "{url}");
        }
    }

    /// A redirect could take the key to another server.
    #[test]
    fn a_redirect_is_not_followed() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let location = format!("http://{}/", target.local_addr().unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            let answer = format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(answer.as_bytes()).unwrap();
        });
        let second = Duration::from_secs(1);
        let response = agent(&url, second, 5 * second).get(&url).call().unwrap();
        assert_eq!(response.status(), 307);
        server.join().unwrap();
        let followed = target.accept().map(|_| ()).map_err(|e| e.kind());
        assert_eq!(followed, Err(std::io::ErrorKind::WouldBlock));
    }
}
