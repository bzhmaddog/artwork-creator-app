//! What a provider offers and what its model can do: the list of its models, and the test that
//! Preferences makes with small real requests.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::connector::CONNECT;
use super::keys::{Key, Store};
use super::settings::{Provider, Settings, agent, check_address, normalize_address};
use super::{CallResult, Chat, Content, Failure, Input, ListedModel, ToolSpec};
use super::{address, claude, openai, read_key, start};

/// The models that did what was asked in the assistant's own tests.
const RECOMMENDED: &[(Provider, &str)] = &[
    (Provider::Claude, "claude-opus-5-6"),
    (Provider::OpenAi, "gpt-6-sol"),
];
/// The least a model must have room for, in tokens: the tools, the artwork, the conversation.
pub const CONTEXT_NEEDED: u64 = 32_000;

const INSTRUCTIONS: &str = "This is a test of what you can do. Do what the user asks, no more.";
const TOOL: &str = "set_number";
const NUMBER: f64 = 7.0;
/// For what Ollama says of a model.
const SHOW_TOTAL: Duration = Duration::from_secs(10);
/// The most read of it, in bytes.
const SHOW_LIMIT: u64 = 16 << 20;

/// What a model can do.
#[derive(Debug, PartialEq)]
pub struct Tested {
    /// Whether the test could be made; when not, the rest isn't known.
    pub connected: Result<(), Failure>,
    pub tools: bool,
    /// It sees the pictures that tools give it: false without tools.
    pub images: bool,
    /// The tokens it has room for, where Ollama or Anthropic says it.
    pub context: Option<u64>,
}

impl Tested {
    pub fn failed(failure: Failure) -> Tested {
        Tested {
            connected: Err(failure),
            tools: false,
            images: false,
            context: None,
        }
    }
}

/// Tests the model of `settings` with a few short requests, until `stop` is set. It waits
/// for the answers: not to be called on the UI thread.
pub fn test(settings: &Settings, key: Option<Key>, stop: &AtomicBool) -> Tested {
    let new = |tools| start(settings, key.clone(), INSTRUCTIONS, tools);
    match try_model(&new, stop) {
        Ok((tools, images)) => Tested {
            connected: Ok(()),
            tools,
            images,
            context: match (settings.provider, &key) {
                (Some(Provider::Claude), Some(key)) => {
                    claude::context(key.clone(), settings.claude_model(), stop)
                }
                _ => ollama_context(settings, stop),
            },
        },
        Err(failure) => Tested::failed(failure),
    }
}

/// The models that the provider of `settings` has, the recommended ones first. It waits for
/// the answer, for Claude until `stop` is set: not to be called on the UI thread.
pub fn models(
    settings: &Settings,
    keys: Option<&Store>,
    stop: &AtomicBool,
) -> Result<Vec<ListedModel>, Failure> {
    let provider = settings.provider.ok_or(Failure::Key)?;
    let key = read_key(settings, keys)?;
    let mut models = if provider == Provider::Claude {
        claude::models(key.ok_or(Failure::Key)?, stop)?
    } else {
        if key.is_none() && provider.needs_key() {
            return Err(Failure::Key);
        }
        let mut models = openai::models(address(provider, &settings.address), key)?;
        models.sort();
        models.dedup();
        let models = shorten(provider, models);
        let unsaid = |name| ListedModel {
            name,
            context: None,
        };
        models.into_iter().map(unsaid).collect()
    };
    models.sort_by_key(|model| !is_recommended(provider, &model.name));
    Ok(models)
}

/// Words of the names of models made for something else than a conversation.
const NOT_CHAT: &[&str] = &[
    "aqa",
    "audio",
    "babbage",
    "dall",
    "davinci",
    "embed",
    "embedding",
    "embeddings",
    "guard",
    "image",
    "imagen",
    "live",
    "lyria",
    "moderation",
    "ocr",
    "realtime",
    "sora",
    "speech",
    "transcribe",
    "transcription",
    "tts",
    "veo",
    "whisper",
];

/// The models of a cloud provider without those that can't be an assistant, and without the
/// dated copies of one that is there: these lists don't say what a model is for. What isn't
/// known stays, so that a new model is listed. One left out can still be typed.
fn shorten(provider: Provider, models: Vec<String>) -> Vec<String> {
    // The user's own models, or a server that they chose.
    if matches!(
        provider,
        Provider::Ollama | Provider::LmStudio | Provider::Other
    ) {
        return models;
    }
    let is_chat = |name: &str| {
        let name = name.to_lowercase();
        let mut words = name.split(|c: char| !c.is_alphanumeric());
        !words.any(|word| NOT_CHAT.contains(&word))
    };
    let is_copy = |name: &str| undated(name).is_some_and(|name| models.iter().any(|m| m == name));
    let kept = models.iter().filter(|name| is_chat(name) && !is_copy(name));
    kept.cloned().collect()
}

/// The name before the date that ends it, as in `gpt-4o-2024-08-06`, `name-20240806` or
/// `gpt-4-0613` (a month and a day, or a year and a month).
fn undated(name: &str) -> Option<&str> {
    let number = |text: &str, digits: usize| {
        let is_number = text.len() == digits && text.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| text.parse::<u32>().ok()).flatten()
    };
    let is_month = |month: u32| (1..=12).contains(&month);
    let is_day = |day: u32| (1..=31).contains(&day);
    let (start, last) = name.rsplit_once('-')?;
    if let Some(date) = number(last, 8) {
        return (is_month(date / 100 % 100) && is_day(date % 100)).then_some(start);
    }
    if let Some(date) = number(last, 4) {
        let (first, second) = (date / 100, date % 100);
        let is_date = is_month(first) && is_day(second) || first >= 20 && is_month(second);
        return is_date.then_some(start);
    }
    let day = number(last, 2)?;
    let (start, month) = start.rsplit_once('-')?;
    let (start, year) = start.rsplit_once('-')?;
    let is_date = number(year, 4).is_some() && is_month(number(month, 2)?) && is_day(day);
    is_date.then_some(start)
}

pub fn is_recommended(provider: Provider, model: &str) -> bool {
    RECOMMENDED.contains(&(provider, model))
}

/// Whether the model calls a tool as it is asked to, and sees the picture that the tool gives.
/// `new` starts a conversation with it, with these tools.
fn try_model(
    new: &dyn Fn(Vec<ToolSpec>) -> Result<Box<dyn Chat>, Failure>,
    stop: &AtomicBool,
) -> Result<(bool, bool), Failure> {
    let send = |chat: &mut dyn Chat, input| chat.send(input, &mut |_| {}, stop);
    let says = |text: String| Input {
        user: Some(text),
        ..Input::default()
    };
    let mut chat = new(vec![number_tool()])?;
    let asked = says(format!("Call {TOOL} with the number {NUMBER}."));
    let reply = match send(&mut *chat, asked) {
        Ok(reply) => reply,
        // It may only refuse the tool.
        Err(failure) if may_be_the_model(&failure) => {
            let mut chat = new(Vec::new())?;
            send(&mut *chat, says("Say hello.".into()))?;
            return Ok((false, false));
        }
        Err(failure) => return Err(failure),
    };
    let is_right = |input: &Value| input["number"].as_f64() == Some(NUMBER);
    let called = (reply.calls.iter())
        .any(|call| call.name == TOOL && call.input.as_ref().is_ok_and(is_right));
    if !called {
        return Ok((false, false));
    }
    let picture = Arc::new(red_picture()?);
    // Every call needs its result.
    let results = reply.calls.iter().map(|call| CallResult {
        id: call.id.clone(),
        content: vec![
            Content::Text("Done. Here is a picture.".into()),
            Content::Jpeg(picture.clone()),
        ],
        error: false,
    });
    let asked = Input {
        results: results.collect(),
        user: Some("What color is the picture? Answer with one English word.".into()),
        ..Input::default()
    };
    match send(&mut *chat, asked) {
        Ok(reply) => Ok((true, says_red(&reply.text))),
        Err(failure) if may_be_the_model(&failure) => Ok((true, false)),
        Err(failure) => Err(failure),
    }
}

/// Whether a failure may come from what was asked of the model, which another request
/// wouldn't meet. Some services say that they have no such model when it lacks an ability.
/// Any other failure says nothing of the model.
fn may_be_the_model(failure: &Failure) -> bool {
    matches!(failure, Failure::Rejected(_) | Failure::NoModel)
}

fn number_tool() -> ToolSpec {
    ToolSpec {
        name: TOOL,
        description: "Sets the number.",
        schema: json!({
            "type": "object",
            "properties": {"number": {"type": "number"}},
            "required": ["number"],
            "additionalProperties": false,
        }),
    }
}

/// A small red square, as JPEG.
fn red_picture() -> Result<Vec<u8>, Failure> {
    let failed = |e: String| Failure::Other(e);
    let mut picture = tiny_skia::Pixmap::new(64, 64).ok_or_else(|| failed(String::new()))?;
    picture.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    super::picture::jpeg(&picture).map_err(failed)
}

fn says_red(answer: &str) -> bool {
    let answer = answer.to_lowercase();
    let mut words = answer.split(|c: char| !c.is_alphabetic());
    words.any(|word| word == "red")
}

/// The tokens that Ollama gives the model of `settings` room for, if the model sets it. None
/// too for another provider.
fn ollama_context(settings: &Settings, stop: &AtomicBool) -> Option<u64> {
    if settings.provider != Some(Provider::Ollama) || stop.load(Ordering::Relaxed) {
        return None;
    }
    let address = normalize_address(address(Provider::Ollama, &settings.address));
    check_address(address).ok()?;
    // Ollama's own calls are beside those it has as OpenAI's.
    let root = address.strip_suffix("/v1").unwrap_or(address);
    let body = json!({"model": settings.model.trim()}).to_string();
    let mut response = agent(address, CONNECT, SHOW_TOTAL)
        .post(format!("{root}/api/show"))
        .content_type("application/json")
        .send(body.as_bytes())
        .ok()?;
    let mut json = Vec::new();
    let body = response.body_mut().as_reader();
    body.take(SHOW_LIMIT).read_to_end(&mut json).ok()?;
    let shown: Value = serde_json::from_slice(&json).ok()?;
    // A setting a line: its name, spaces, its value.
    let mut lines = shown["parameters"].as_str()?.lines();
    lines.find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("num_ctx")).then(|| words.next()?.parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::testing::{
        Answer, answers as text, calls as call, key, server, stop_soon, strict_server,
    };
    use std::sync::mpsc::Receiver;

    fn settings(provider: Provider, address: &str) -> Settings {
        Settings {
            provider: Some(provider),
            model: "a-model".into(),
            address: format!("{address}/v1/"),
            ..Settings::default()
        }
    }

    fn calls(number: Value) -> Answer {
        call(TOOL, &json!({"number": number}))
    }

    fn refuses(status: u16, message: &str) -> Answer {
        Answer::new(status, json!({"error": {"message": message}}).to_string())
    }

    fn shows(parameters: &str) -> Answer {
        Answer::new(200, json!({"parameters": parameters}).to_string())
    }

    fn tested(provider: Provider, answers: Vec<Answer>) -> (Tested, Receiver<Value>) {
        let (address, requests) = server(answers);
        let tested = test(&settings(provider, &address), None, &AtomicBool::new(false));
        (tested, requests)
    }

    fn able(tools: bool, images: bool, context: Option<u64>) -> Tested {
        Tested {
            connected: Ok(()),
            tools,
            images,
            context,
        }
    }

    #[test]
    fn a_model_that_can_do_all() {
        let answers = vec![calls(json!(7)), text("It is **Red**.")];
        let (tested, requests) = tested(Provider::LmStudio, answers);
        assert_eq!(tested, able(true, true, None));
        let first = requests.recv().unwrap();
        assert_eq!(first["path"], "/v1/chat/completions");
        assert_eq!(first["body"]["tools"].as_array().unwrap().len(), 1);
        let second = requests.recv().unwrap()["body"]["messages"].to_string();
        assert!(second.contains("data:image/jpeg;base64,"), "{second}");
    }

    /// Mistral's models that see would be told apart as blind.
    #[test]
    fn a_service_strict_on_the_order_of_messages_is_tested_whole() {
        let (address, _requests) = strict_server(vec![calls(json!(7)), text("Red")]);
        let settings = settings(Provider::LmStudio, &address);
        let tested = test(&settings, None, &AtomicBool::new(false));
        assert_eq!(tested, able(true, true, None));
    }

    #[test]
    fn a_model_without_tools() {
        // Refused, as Ollama and OpenRouter say it; not called; called wrong.
        for (answers, asked) in [
            (
                vec![
                    refuses(400, "a-model does not support tools"),
                    text("Hello."),
                ],
                2,
            ),
            (
                vec![
                    refuses(404, "No endpoints found that support tool use"),
                    text("Hello."),
                ],
                2,
            ),
            (vec![text("set_number(7)")], 1),
            (vec![calls(json!("seven"))], 1),
        ] {
            let (tested, requests) = tested(Provider::LmStudio, answers);
            assert_eq!(tested, able(false, false, None));
            let sent: Vec<Value> = requests.iter().collect();
            assert_eq!(sent.len(), asked);
            if let Some(plain) = sent.get(1) {
                assert!(plain["body"].get("tools").is_none());
            }
        }
    }

    #[test]
    fn a_model_without_images() {
        for blind in [
            refuses(500, "this model does not support images"),
            refuses(400, "invalid content"),
            Answer::stream(&[json!({"error": {"message": "image input is not supported"}})]),
            text("I can't see any picture, only text referred to."),
        ] {
            let (tested, _) = tested(Provider::LmStudio, vec![calls(json!(7)), blind]);
            assert_eq!(tested, able(true, false, None));
        }
    }

    #[test]
    fn the_context_is_the_one_ollama_gives_the_model() {
        for (parameters, context) in [
            (
                "stop    \"<|end|>\"\nnum_ctx                        4096",
                Some(4096),
            ),
            ("num_ctx 65536\ntemperature 1", Some(65_536)),
            ("temperature 1", None),
        ] {
            let answers = vec![calls(json!(7)), text("red"), shows(parameters)];
            let (tested, requests) = tested(Provider::Ollama, answers);
            assert_eq!(tested, able(true, true, context));
            let show = requests.iter().last().unwrap();
            assert_eq!(show["path"], "/api/show");
            assert_eq!(show["body"], json!({"model": "a-model"}));
        }
        // An older Ollama, or something else at this address.
        let answers = vec![calls(json!(7)), text("red"), Answer::new(404, "")];
        let (tested, _) = tested(Provider::Ollama, answers);
        assert_eq!(tested, able(true, true, None));
    }

    #[test]
    fn a_failure_is_told_and_nothing_else_is_known() {
        for (answers, failure) in [
            (vec![refuses(401, "no")], Failure::Key),
            (
                vec![calls(json!(7)), refuses(429, "slow")],
                Failure::TooMany,
            ),
            // Asked again without tools: the model isn't there.
            (
                vec![refuses(404, "no"), refuses(404, "no")],
                Failure::NoModel,
            ),
        ] {
            let (tested, _) = tested(Provider::Ollama, answers);
            assert_eq!(tested, Tested::failed(failure));
        }
        let claude = settings(Provider::Claude, "");
        let tested = test(&claude, None, &AtomicBool::new(false));
        assert_eq!(tested, Tested::failed(Failure::Key));
    }

    /// What the test of a Claude model that answers so gives.
    fn claude_tested(answers: Vec<Answer>) -> Result<(bool, bool), Failure> {
        let (address, _requests) = server(answers);
        let new = |tools| {
            let chat = claude::tests::chat_at(address.clone(), tools);
            Ok(Box::new(chat) as Box<dyn Chat>)
        };
        try_model(&new, &AtomicBool::new(false))
    }

    /// Whether the test ended with an error in these words.
    fn failed_with(tested: Result<(bool, bool), Failure>, words: &str) -> bool {
        matches!(tested, Err(Failure::Other(text)) if text.contains(words))
    }

    #[test]
    fn an_error_that_passes_says_nothing_of_the_model() {
        for (status, words) in [
            (500, "oops"),
            (503, "busy"),
            (529, "overloaded"),
            (403, "no"),
        ] {
            // The answers that come after would do.
            for answers in [
                vec![refuses(status, words), text("Hello.")],
                vec![calls(json!(7)), refuses(status, words), text("Red")],
            ] {
                let (tested, _) = tested(Provider::LmStudio, answers);
                let tested = tested.connected.map(|()| (tested.tools, tested.images));
                assert!(failed_with(tested, &status.to_string()), "{status}");
            }
            let refuses = || claude::tests::error(status, "api_error", words);
            for answers in [
                vec![refuses(), claude::tests::answers("Hello.")],
                vec![
                    claude::tests::calls(TOOL, &json!({"number": 7})),
                    refuses(),
                    claude::tests::answers("Red"),
                ],
            ] {
                let tested = claude_tested(answers);
                assert!(failed_with(tested, &status.to_string()), "{status}");
            }
        }
        // Told in the stream, with no status.
        let busy = || Answer::stream(&[json!({"error": {"message": "vision-7b is overloaded"}})]);
        for answers in [
            vec![busy(), text("Hello.")],
            vec![calls(json!(7)), busy(), text("Red")],
        ] {
            let (tested, _) = tested(Provider::LmStudio, answers);
            assert!(failed_with(
                tested.connected.map(|()| (true, true)),
                "overloaded"
            ));
        }
    }

    #[test]
    fn a_claude_model_that_refuses_what_is_asked() {
        let refuses = |words| claude::tests::error(400, "invalid_request_error", words);
        let called = || claude::tests::calls(TOOL, &json!({"number": 7}));
        for (answers, able) in [
            (vec![called(), claude::tests::answers("Red.")], (true, true)),
            (
                vec![refuses("no such tool"), claude::tests::answers("Hello.")],
                (false, false),
            ),
            (vec![called(), refuses("bad content")], (true, false)),
        ] {
            assert_eq!(claude_tested(answers), Ok(able));
        }
    }

    #[test]
    fn a_test_can_be_stopped() {
        let (address, _requests) = server(vec![Answer::silent()]);
        let tested = test(&settings(Provider::Ollama, &address), None, &stop_soon());
        assert_eq!(tested, Tested::failed(Failure::Stopped));
    }

    #[test]
    fn models_are_listed_in_order() {
        let go = AtomicBool::new(false);
        let list = json!({"data": [{"id": "models/b"}, {"id": "a"}, {"id": "a"}, {}]});
        let (address, requests) = server(vec![Answer::new(200, list.to_string())]);
        let listed = models(&settings(Provider::Ollama, &address), None, &go).unwrap();
        let names: Vec<&str> = listed.iter().map(|m| &*m.name).collect();
        assert_eq!(names, ["a", "b"]);
        assert!(listed.iter().all(|m| m.context.is_none()));
        let request = requests.recv().unwrap();
        assert_eq!(
            (&request["path"], &request["authorization"]),
            (&json!("/v1/models"), &Value::Null)
        );
        for provider in [Provider::Claude, Provider::OpenAi] {
            let listed = models(&settings(provider, ""), None, &go);
            assert_eq!(listed, Err(Failure::Key));
        }
    }

    #[test]
    fn models_that_cant_be_an_assistant_are_left_out() {
        let short = |provider, names: &[&str]| {
            let names = names.iter().map(|name| name.to_string()).collect();
            shorten(provider, names)
        };
        let of_openai = [
            "chatgpt-image-latest",
            "dall-e-3",
            "gpt-4-0613",
            "gpt-4o",
            "gpt-4o-2024-08-06",
            "gpt-4o-audio-preview",
            "gpt-4o-mini-transcribe",
            "gpt-4o-mini-tts",
            "gpt-5",
            "gpt-5-2025-08-07",
            "gpt-realtime",
            "o9-2030-01-02",
            "omni-moderation-latest",
            "sora-2",
            "text-embedding-3-large",
            "tts-1-hd",
            "whisper-1",
        ];
        // A dated one stays when it is the only one of its name.
        let kept = ["gpt-4-0613", "gpt-4o", "gpt-5", "o9-2030-01-02"];
        assert_eq!(short(Provider::OpenAi, &of_openai), kept);
        assert_eq!(short(Provider::OpenAi, &["gpt-4", "gpt-4-0613"]), ["gpt-4"]);
        assert_eq!(
            short(
                Provider::OpenRouter,
                &[
                    "a/b",
                    "a/b-20260501",
                    "a/b:free",
                    "c/b-2026-05-01",
                    "a/Embed-1"
                ]
            ),
            ["a/b", "a/b:free", "c/b-2026-05-01"]
        );
        // Whole words only, and a number that is no date is a model of its own.
        let others = [
            "imagine-1",
            "m",
            "m-001",
            "m-9999",
            "m-2026-13-01",
            "é-2026-05-01",
        ];
        assert_eq!(short(Provider::Mistral, &others), others);
        // The user's own models, or a server they chose.
        for provider in [Provider::Ollama, Provider::LmStudio, Provider::Other] {
            assert_eq!(short(provider, &of_openai), of_openai);
        }
    }

    #[test]
    fn a_list_that_isnt_one_is_a_failure() {
        for (answer, failure) in [
            (Answer::new(200, "<html>"), None),
            (Answer::new(404, ""), None),
            (Answer::new(401, ""), Some(Failure::Key)),
        ] {
            let (address, requests) = server(vec![answer]);
            let failed = openai::models(&address, Some(key("sk-1"))).unwrap_err();
            let no_list = || Failure::Other(crate::i18n::tr!("ASSISTANT_NO_MODEL_LIST").into());
            assert_eq!(failed, failure.unwrap_or_else(no_list));
            assert_eq!(requests.recv().unwrap()["authorization"], "Bearer sk-1");
        }
    }
}
