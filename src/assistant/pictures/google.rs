//! Google's pictures, through its Interactions API. A request is sent once, whatever happens: a
//! picture is paid for.

use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::{Api, CHECK_TOTAL, Request, Size, decoded, server_failure, until_stopped};
use crate::assistant::Failure;
use crate::assistant::connector::{TOTAL, shown};
use crate::assistant::keys::Key;
use crate::i18n::tr;

pub const ADDRESS: &str = "https://generativelanguage.googleapis.com";
/// The version of the API that these requests are written for.
const REVISION: &str = "2026-05-20";
/// What the pictures are filtered for. Google filters nothing on its current models unless asked.
const FILTERS: [&str; 4] = [
    "harassment",
    "hate_speech",
    "sexually_explicit",
    "dangerous_content",
];
/// The codes of the errors that say that a request was blocked.
const BLOCKED: [&str; 4] = ["safety", "jailbreak", "prohibited_content", "blocklist"];
/// The header that holds the key.
const KEY_HEADER: &str = "x-goog-api-key";

/// See [`super::make`].
pub fn make(
    address: &str,
    request: &Request,
    key: &Key,
    stop: Option<&AtomicBool>,
) -> Result<Vec<u8>, Failure> {
    let body = body(request).to_string().into_bytes();
    let api = Api::new(address, key, TOTAL);
    let agent = api.agent.clone();
    until_stopped(&agent, stop, move || ask(&api, &body))
}

/// See [`super::check`].
pub fn check(address: &str, model: &str, key: &Key, stop: &AtomicBool) -> Result<(), Failure> {
    let path = format!("v1beta/models/{model}");
    let api = Api::new(address, key, CHECK_TOTAL);
    let agent = api.agent.clone();
    until_stopped(&agent, Some(stop), move || {
        let response = api.get(&path).header(KEY_HEADER, api.key.expose()).call();
        let failure = |status, body: &str| failure(&api.key, status, body);
        api.body_of(response, failure).map(|_| ())
    })
}

fn body(request: &Request) -> Value {
    let Size::Google { ratio, size } = request.size else {
        unreachable!("a size of another service");
    };
    let mut input = vec![json!({"type": "text", "text": request.prompt})];
    if let Some(source) = &request.source {
        let data = STANDARD.encode(&source.data);
        input.push(json!({"type": "image", "mime_type": source.mime, "data": data}));
    }
    let mut format = json!({
        "type": "image",
        "mime_type": "image/png",
        // Without `delivery`: Google documents "inline" but refuses it with an error 400. Its
        // examples leave it out, and read the picture from the answer.
        "aspect_ratio": ratio,
        "image_size": size,
    });
    if request.transparent {
        format["background"] = "transparent".into();
    }
    json!({
        "model": request.model,
        "input": input,
        "response_format": format,
        "safety_settings":
            FILTERS.map(|kind| json!({"type": kind, "threshold": "block_medium_and_above"})),
        // Google keeps the prompt and the picture for weeks otherwise.
        "store": false,
    })
}

fn ask(api: &Api, body: &[u8]) -> Result<Vec<u8>, Failure> {
    let request = api
        .post("v1beta/interactions")
        .header(KEY_HEADER, api.key.expose())
        .header("Api-Revision", REVISION)
        .content_type("application/json");
    let failure = |status, body: &str| failure(&api.key, status, body);
    let answer = api.ask(request, body, failure)?;
    picture(&answer, &api.key)
}

/// The kind of an error that Google answered with.
fn failure(key: &Key, status: u16, body: &str) -> Failure {
    let parsed: Value = serde_json::from_str(body).unwrap_or_default();
    // Some of its errors are in a list.
    let error = &parsed.get(0).unwrap_or(&parsed)["error"];
    let message = error["message"].as_str().unwrap_or(body);
    match status {
        401 | 403 => Failure::Key,
        402 => Failure::Credit,
        404 => Failure::NoModel,
        // It says the same of a project that can't make pictures, for want of billing.
        429 => Failure::TooManyOrNoBilling,
        _ if is_blocked(error) => Failure::Refused,
        // Its other answer to a wrong key.
        400 if message.to_lowercase().contains("api key not valid") => Failure::Key,
        _ => server_failure(Some(status), message, key),
    }
}

/// The last picture of an answer that can be read, the ones before it being drafts, or why
/// there is none. A picture is taken whatever the answer's status: it is paid for.
fn picture(answer: &Value, key: &Key) -> Result<Vec<u8>, Failure> {
    let content = parts(answer, "model_output", "content");
    if let Some(picture) = last_picture(&content) {
        return Ok(picture);
    }
    let errors = answer["errors"].as_array().map_or(&[][..], Vec::as_slice);
    // Before the thoughts, which may hold what was blocked.
    if errors.iter().any(is_blocked) {
        return Err(Failure::Refused);
    }
    let thoughts = parts(answer, "thought", "summary");
    if let Some(picture) = last_picture(&thoughts) {
        return Ok(picture);
    }
    if content.iter().chain(&thoughts).any(|part| is_picture(part)) {
        let damaged = tr!("ASSISTANT_PICTURE_DAMAGED").to_string();
        return Err(Failure::Other(damaged));
    }
    if let Some(message) = errors.iter().find_map(|error| error["message"].as_str()) {
        return Err(server_failure(None, message, key));
    }
    let texts: Vec<&str> = content.iter().filter_map(|p| p["text"].as_str()).collect();
    let said = shown(&texts.join("\n"), Some(key));
    Err(Failure::Rejected(if said.is_empty() {
        tr!("ASSISTANT_NO_PICTURE").to_string()
    } else {
        tr!("ASSISTANT_NO_PICTURE_SAID", message = said)
    }))
}

/// What the steps of a type hold in `field`, in order.
fn parts<'a>(answer: &'a Value, step_type: &str, field: &str) -> Vec<&'a Value> {
    let steps = answer["steps"].as_array().into_iter().flatten();
    steps
        .filter(|step| step["type"] == step_type)
        .filter_map(|step| step[field].as_array())
        .flatten()
        .collect()
}

fn is_picture(part: &Value) -> bool {
    part["type"] == "image"
}

/// The last picture that can be decoded.
fn last_picture(parts: &[&Value]) -> Option<Vec<u8>> {
    let pictures = parts.iter().rev().filter(|part| is_picture(part));
    pictures.map(|picture| &picture["data"]).find_map(decoded)
}

fn is_blocked(error: &Value) -> bool {
    // Its codes can be URIs, which end with the short one.
    let code = error["code"].as_str().and_then(|c| c.rsplit('/').next());
    code.is_some_and(|code| BLOCKED.contains(&code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::pictures::Source;
    use crate::assistant::testing::{Answer, key, server, stop_soon};
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    const KEY: &str = "AIza-secret-123";
    const PNG: &[u8] = b"\x89PNG and the rest";
    const MODEL: &str = "gemini-nano-banana-3";

    fn request() -> Request {
        Request {
            model: MODEL,
            prompt: "Neon city".into(),
            size: Size::Google {
                ratio: "3:2",
                size: "2K",
            },
            transparent: false,
            source: None,
        }
    }

    fn said(text: &str) -> Value {
        json!({"type": "text", "text": text})
    }

    fn picture(data: &[u8]) -> Value {
        json!({"type": "image", "mime_type": "image/png", "data": STANDARD.encode(data)})
    }

    fn output(content: &[Value]) -> Value {
        json!({"type": "model_output", "content": content})
    }

    fn thought(summary: &[Value]) -> Value {
        json!({"type": "thought", "summary": summary})
    }

    fn answer(status: &str, steps: &[Value]) -> Answer {
        Answer::new(200, json!({"status": status, "steps": steps}).to_string())
    }

    fn made() -> Answer {
        answer("completed", &[output(&[picture(PNG)])])
    }

    fn refuses(status: u16, code: &str, message: &str) -> Answer {
        let error = json!({"error": {"code": code, "message": message}});
        Answer::new(status, error.to_string())
    }

    /// What asking for a picture gives, and the requests it took.
    fn ask(request: &Request, answers: Vec<Answer>) -> (Result<Vec<u8>, Failure>, Receiver<Value>) {
        let (address, requests) = server(answers);
        (make(&address, request, &key(KEY), None), requests)
    }

    fn failure(answer: Answer) -> Failure {
        ask(&request(), vec![answer]).0.unwrap_err()
    }

    #[test]
    fn a_picture_is_asked_for_and_read() {
        let mut request = request();
        let (got, requests) = ask(&request, vec![made()]);
        assert_eq!(got.unwrap(), PNG);
        let sent = requests.recv().unwrap();
        assert_eq!(sent["path"], "/v1beta/interactions");
        assert_eq!(sent["headers"]["x-goog-api-key"], KEY);
        assert_eq!(sent["headers"]["api-revision"], "2026-05-20");
        assert_eq!(sent["headers"]["content-type"], "application/json");
        let mut body = json!({
            "model": "gemini-nano-banana-3",
            "input": [{"type": "text", "text": "Neon city"}],
            "response_format": {
                "type": "image",
                "mime_type": "image/png",
                "aspect_ratio": "3:2",
                "image_size": "2K",
            },
            "safety_settings": [
                {"type": "harassment", "threshold": "block_medium_and_above"},
                {"type": "hate_speech", "threshold": "block_medium_and_above"},
                {"type": "sexually_explicit", "threshold": "block_medium_and_above"},
                {"type": "dangerous_content", "threshold": "block_medium_and_above"},
            ],
            "store": false,
        });
        assert_eq!(sent["body"], body);

        request.transparent = true;
        request.source = Some(Source {
            data: b"a photo".to_vec(),
            mime: "image/jpeg",
        });
        let (got, requests) = ask(&request, vec![made()]);
        assert_eq!(got.unwrap(), PNG);
        body["response_format"]["background"] = "transparent".into();
        let source = json!({"type": "image", "mime_type": "image/jpeg", "data": "YSBwaG90bw=="});
        body["input"].as_array_mut().unwrap().push(source);
        assert_eq!(requests.recv().unwrap()["body"], body);
    }

    /// Also when a picture is changed.
    #[test]
    fn the_filters_are_on_and_nothing_is_stored() {
        for source in [None, Some(b"a photo".to_vec())] {
            let source = source.map(|data| Source {
                data,
                mime: "image/png",
            });
            let request = Request {
                source,
                ..request()
            };
            let (got, requests) = ask(&request, vec![made()]);
            assert_eq!(got.unwrap(), PNG);
            let body = requests.recv().unwrap()["body"].take();
            assert_eq!(body["store"], false);
            let filters = body["safety_settings"].as_array().unwrap();
            for kind in [
                "harassment",
                "hate_speech",
                "sexually_explicit",
                "dangerous_content",
            ] {
                let on = json!({"type": kind, "threshold": "block_medium_and_above"});
                assert!(filters.contains(&on), "{kind}");
            }
        }
    }

    /// The ones before it are drafts. It is paid for, whatever the status.
    #[test]
    fn the_last_picture_of_the_answer_is_the_one() {
        let steps = [
            output(&[picture(b"draft")]),
            output(&[picture(b"other"), picture(PNG), said("Here it is.")]),
            thought(&[picture(b"thought")]),
        ];
        for status in ["completed", "incomplete", "failed"] {
            let (got, _) = ask(&request(), vec![answer(status, &steps)]);
            assert_eq!(got.unwrap(), PNG, "{status}");
        }
    }

    #[test]
    fn a_damaged_picture_leaves_the_one_before_it() {
        let damaged = json!({"type": "image", "data": "not base64!"});
        for steps in [
            vec![output(&[picture(b"first"), picture(PNG), damaged.clone()])],
            vec![
                thought(&[picture(b"thought")]),
                output(&[picture(PNG)]),
                output(std::slice::from_ref(&damaged)),
            ],
        ] {
            let (got, _) = ask(&request(), vec![answer("completed", &steps)]);
            assert_eq!(got.unwrap(), PNG);
        }
    }

    #[test]
    fn a_picture_in_the_thoughts_is_the_last_resort() {
        let damaged = json!({"type": "image", "data": "not base64!"});
        let thoughts = thought(&[picture(b"first"), picture(PNG), damaged.clone()]);
        for last in [said("Here it is."), damaged] {
            let steps = [thoughts.clone(), output(&[last])];
            let (got, _) = ask(&request(), vec![answer("completed", &steps)]);
            assert_eq!(got.unwrap(), PNG);
        }

        // Not when it was blocked: it may be what the filters stopped.
        let errors = json!([{"code": "safety", "message": "Blocked."}]);
        let blocked = json!({"status": "failed", "steps": [thoughts], "errors": errors});
        let blocked = Answer::new(200, blocked.to_string());
        assert_eq!(failure(blocked), Failure::Refused);
    }

    #[test]
    fn a_whole_answer_is_read_though_the_connection_fails() {
        let (got, _) = ask(&request(), vec![made().short()]);
        assert_eq!(got.unwrap(), PNG);
    }

    #[test]
    fn a_blocked_picture_is_a_refusal() {
        for code in ["safety", "jailbreak", "prohibited_content", "blocklist"] {
            let blocked = refuses(400, code, "Input blocked: no.");
            assert_eq!(failure(blocked), Failure::Refused, "{code}");
            let errors = json!([{"code": code, "message": "Blocked."}]);
            let failed = json!({"status": "failed", "errors": errors});
            let failed = Answer::new(200, failed.to_string());
            assert_eq!(failure(failed), Failure::Refused, "{code}");
        }
    }

    /// Google documents its codes as URIs, or as short names.
    #[test]
    fn a_code_can_be_the_end_of_a_uri() {
        let uri = |code: &str| format!("https://ai.google.dev/errors/{code}");
        let blocked = refuses(400, &uri("safety"), "Input blocked: no.");
        assert_eq!(failure(blocked), Failure::Refused);
        for code in [uri("internal"), uri("safety/other"), uri("not_safety")] {
            let other = failure(refuses(400, &code, "Oops"));
            assert!(matches!(other, Failure::Rejected(_)), "{code}: {other:?}");
        }
    }

    #[test]
    fn an_answer_without_a_picture_is_a_failure() {
        let long = format!("I can't draw {KEY}. {}", "x".repeat(10_000));
        let Failure::Rejected(why) = failure(answer("completed", &[output(&[said(&long)])])) else {
            panic!("another failure");
        };
        assert!(why.contains("I can't draw ***."), "{why}");
        assert!(why.len() < 1_000, "{}", why.len());

        for nothing in [
            answer("incomplete", &[]),
            answer("completed", &[output(&[said(" ")])]),
            Answer::new(200, "{}"),
        ] {
            let why = tr!("ASSISTANT_NO_PICTURE").to_string();
            assert_eq!(failure(nothing), Failure::Rejected(why));
        }
    }

    #[test]
    fn a_failed_answer_says_why() {
        let errors = json!([{"code": "internal", "message": format!("Overloaded {KEY}")}]);
        let failed = json!({"status": "failed", "errors": errors}).to_string();
        let why = failure(Answer::new(200, failed)).text();
        assert!(why.contains("Overloaded ***"), "{why}");
    }

    #[test]
    fn a_damaged_answer_is_a_failure() {
        let damaged = Failure::Other(tr!("ASSISTANT_PICTURE_DAMAGED").to_string());
        for picture in [
            json!({"type": "image", "data": "not base64!"}),
            json!({"type": "image", "data": ""}),
            json!({"type": "image", "uri": "https://example.com/a.png"}),
        ] {
            let got = failure(answer("completed", &[output(&[picture])]));
            assert_eq!(got, damaged);
        }

        let cut = Failure::MaybeBilled(tr!("ASSISTANT_ANSWER_CUT").to_string());
        assert_eq!(failure(Answer::new(200, "{\"steps\": [")), cut);
        let short = failure(Answer::new(200, "{\"steps\": [").short());
        assert!(matches!(short, Failure::MaybeBilled(_)), "{short:?}");
    }

    #[test]
    fn a_too_large_answer_is_refused() {
        let (address, _requests) = server(vec![made()]);
        let mut api = Api::new(&address, &key(KEY), TOTAL);
        api.limit = 20;
        assert_eq!(
            super::ask(&api, b"{}").unwrap_err(),
            Failure::MaybeBilled(tr!("ASSISTANT_ANSWER_TOO_LARGE").to_string())
        );
    }

    #[test]
    fn a_wrong_key_no_credit_too_many() {
        let repeated = format!("Not with {KEY}");
        for (status, expected) in [
            (401, Failure::Key),
            (403, Failure::Key),
            (402, Failure::Credit),
            (429, Failure::TooManyOrNoBilling),
            (404, Failure::NoModel),
        ] {
            let got = failure(refuses(status, "some_code", &repeated));
            assert_eq!(got, expected, "{status}");
        }
        // Google's other answer to a wrong key, in a list.
        let wrong = json!([{"error": {"code": 400, "message": "API key not valid."}}]);
        assert_eq!(failure(Answer::new(400, wrong.to_string())), Failure::Key);

        for status in [400, 500] {
            let why = failure(refuses(status, "some_code", &repeated)).text();
            assert!(why.contains("Not with ***"), "{why}");
        }
        let why = failure(Answer::new(503, format!("<html>{KEY}</html>"))).text();
        assert!(why.contains("503") && !why.contains(KEY), "{why}");
    }

    /// Every picture service's errors are about images: it isn't what the model can't do.
    #[test]
    fn an_error_of_the_service_about_images_may_pass() {
        let busy = "The image model is overloaded.";
        let errors = json!([{"code": "internal", "message": busy}]);
        let failed = json!({"status": "failed", "errors": errors}).to_string();
        for answer in [refuses(503, "internal", busy), Answer::new(200, failed)] {
            let why = failure(answer);
            assert!(
                matches!(&why, Failure::Other(w) if w.contains(busy)),
                "{why:?}"
            );
        }
        let wrong = failure(refuses(400, "invalid_request", "No such image size."));
        assert!(matches!(wrong, Failure::Rejected(_)), "{wrong:?}");
    }

    #[test]
    fn it_is_asked_once() {
        let (got, requests) = ask(&request(), vec![refuses(500, "internal", "Oops"), made()]);
        assert!(matches!(got, Err(Failure::MaybeBilled(why)) if why.contains("Oops")));
        assert_eq!(requests.try_iter().count(), 1);
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let (elsewhere, others) = server(vec![made()]);
        let (got, _requests) = ask(&request(), vec![Answer::redirect(&elsewhere)]);
        let why = got.unwrap_err().text();
        assert!(why.contains("307"), "{why}");
        assert_eq!(others.try_iter().count(), 0);
    }

    #[test]
    fn a_stop_ends_the_wait() {
        let wait = Duration::from_secs(5);
        let (address, requests) = server(vec![Answer::silent()]);
        let start = Instant::now();
        let got = make(&address, &request(), &key(KEY), Some(&stop_soon()));
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        assert!(start.elapsed() < wait);
        requests.recv_timeout(wait).unwrap();
        assert_eq!(requests.recv_timeout(wait), Ok(json!({"closed": true})));

        // Stopped before it started: nothing is sent.
        let (address, requests) = server(vec![made()]);
        let stopped = AtomicBool::new(true);
        let got = make(&address, &request(), &key(KEY), Some(&stopped));
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        assert_eq!(requests.try_iter().count(), 0);

        // Not stopped, the picture comes as without it.
        let going = AtomicBool::new(false);
        let got = make(&address, &request(), &key(KEY), Some(&going));
        assert_eq!(got.unwrap(), PNG);
    }

    #[test]
    fn check_makes_no_picture() {
        let going = AtomicBool::new(false);
        let model = json!({"name": format!("models/{MODEL}")}).to_string();
        for (answer, expected) in [
            (Answer::new(200, model), Ok(())),
            (refuses(403, "forbidden", "No"), Err(Failure::Key)),
            (refuses(404, "not_found", "No"), Err(Failure::NoModel)),
        ] {
            let (address, requests) = server(vec![answer]);
            assert_eq!(check(&address, MODEL, &key(KEY), &going), expected);
            let sent: Vec<Value> = requests.iter().collect();
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["path"], format!("/v1beta/models/{MODEL}"));
            assert_eq!(sent[0]["headers"]["x-goog-api-key"], KEY);
            assert_eq!(sent[0]["body"], Value::Null);
        }
    }
}
