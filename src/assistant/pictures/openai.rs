//! OpenAI's pictures, through its Image API. A request is sent once, whatever happens: a picture is
//! paid for.

use std::ops::RangeInclusive;
use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::{Api, CHECK_TOTAL, Request, Size, decoded, may_pass, server_failure, until_stopped};
use crate::assistant::Failure;
use crate::assistant::connector::TOTAL;
use crate::assistant::keys::Key;
use crate::assistant::{openai, responses};
use crate::i18n::tr;

pub const ADDRESS: &str = "https://api.openai.com";
/// The header that holds the key.
const KEY_HEADER: &str = "Authorization";
const GENERATIONS: &str = "v1/images/generations";
const EDITS: &str = "v1/images/edits";
/// The sides of a picture are multiples of this, and no longer than [`SIDE`].
const STEP: u32 = 16;
const SIDE: u32 = 3840;
/// How many times as long as the other a side can be.
const LONGEST: u32 = 3;
/// The pixels that a picture can have in all.
const PIXELS: RangeInclusive<u32> = 655_360..=8_294_400;
/// The pixels aimed at by each size offered: those of 1536x1024, 2560x1440 and 3840x2160.
const AIMS: [u32; 3] = [1_572_864, 3_686_400, 8_294_400];

/// The sizes offered for a ratio, width over height, smallest first: of that ratio, or the nearest
/// allowed.
pub fn sizes(ratio: f32) -> [[u32; 2]; 3] {
    let longest = LONGEST as f32;
    let ratio = ratio.clamp(1.0 / longest, longest);
    AIMS.map(|aim| {
        // How far apart they are, as a proportion.
        let off = |a: f32, b: f32| (a / b).ln().abs();
        // The ratio counts the most: what is off is cropped, or left empty.
        let wrong = |&[w, h]: &[u32; 2]| {
            4.0 * off(w as f32 / h as f32, ratio) + off((w * h) as f32, aim as f32)
        };
        let all = (STEP..=SIDE).step_by(STEP as usize).flat_map(|w| {
            let steps = w as f32 / ratio / STEP as f32;
            [steps.floor(), steps.ceil()].map(|steps| [w, steps as u32 * STEP])
        });
        all.filter(|&px| is_taken(px))
            .min_by(|a, b| wrong(a).total_cmp(&wrong(b)))
            .unwrap_or([1024, 1024])
    })
}

/// Whether OpenAI makes pictures of this size.
fn is_taken([w, h]: [u32; 2]) -> bool {
    w.max(h) <= SIDE && w.max(h) <= LONGEST * w.min(h) && PIXELS.contains(&(w * h))
}

/// What a picture of this size costs at high quality, for the few sizes with a published price,
/// without the picture sent to be changed.
pub fn dollars(px: [u32; 2]) -> Option<f64> {
    match px {
        // Under the pixels that [`sizes`] aims at: none it offers has this price.
        [1024, 1024] => Some(0.053),
        [1536, 1024] | [1024, 1536] => Some(0.041),
        _ => None,
    }
}

/// See [`super::make`].
pub fn make(
    address: &str,
    request: &Request,
    key: &Key,
    stop: Option<&AtomicBool>,
) -> Result<Vec<u8>, Failure> {
    let path = match request.source {
        Some(_) => EDITS,
        None => GENERATIONS,
    };
    let body = body(request).to_string().into_bytes();
    let api = Api::new(address, key, TOTAL);
    let agent = api.agent.clone();
    until_stopped(&agent, stop, move || ask(&api, path, &body))
}

/// See [`super::check`].
pub fn check(address: &str, model: &str, key: &Key, stop: &AtomicBool) -> Result<(), Failure> {
    let path = format!("v1/models/{model}");
    let api = Api::new(address, key, CHECK_TOTAL);
    let agent = api.agent.clone();
    until_stopped(&agent, Some(stop), move || {
        let response = api.get(&path).header(KEY_HEADER, bearer(&api.key)).call();
        let failure = |status, body: &str| failure(&api.key, status, body);
        api.body_of(response, failure).map(|_| ())
    })
}

fn body(request: &Request) -> Value {
    let Size::Pixels([w, h]) = request.size else {
        unreachable!("a size of another service");
    };
    // Left out, the model decides.
    let background = if request.transparent {
        "transparent"
    } else {
        "opaque"
    };
    let mut body = json!({
        "model": request.model,
        "prompt": request.prompt,
        "size": format!("{w}x{h}"),
        "quality": "high",
        "output_format": "png",
        "background": background,
        "moderation": "auto",
        "n": 1,
    });
    if let Some(source) = &request.source {
        let data = STANDARD.encode(&source.data);
        body["images"] = json!([{"image_url": format!("data:{};base64,{data}", source.mime)}]);
        // OpenAI may keep both pictures for weeks otherwise, for other changes.
        body["store"] = false.into();
    }
    body
}

fn bearer(key: &Key) -> String {
    format!("Bearer {}", key.expose())
}

fn ask(api: &Api, path: &str, body: &[u8]) -> Result<Vec<u8>, Failure> {
    let request = api
        .post(path)
        .header(KEY_HEADER, bearer(&api.key))
        .content_type("application/json");
    let failure = |status, body: &str| failure(&api.key, status, body);
    let answer = api.ask(request, body, failure)?;
    picture(&answer)
}

/// The kind of an error that OpenAI answered with.
fn failure(key: &Key, status: u16, body: &str) -> Failure {
    let parsed: Value = serde_json::from_str(body).unwrap_or_default();
    let message = parsed["error"]["message"].as_str().unwrap_or(body);
    // It has no code of its own, and its status can be that of a missing model.
    if message
        .to_lowercase()
        .contains("organization must be verified")
    {
        return Failure::Rejected(tr!("ORGANIZATION_NOT_VERIFIED").to_string());
    }
    let is_refusal =
        |error: &Value| error["code"] == "moderation_blocked" || responses::is_refusal(error);
    match openai::failure(Some(status), body, Some(key), is_refusal) {
        // Said of a conversation: here, it is the description.
        Failure::TooLong => server_failure(Some(status), message, key),
        failure => may_pass(Some(status), failure),
    }
}

/// The picture of an answer, or why there is none.
fn picture(answer: &Value) -> Result<Vec<u8>, Failure> {
    let made = answer["data"].as_array().map_or(&[][..], Vec::as_slice);
    if made.is_empty() {
        return Err(Failure::Rejected(tr!("ASSISTANT_NO_PICTURE").to_string()));
    }
    made.iter()
        .find_map(|picture| decoded(&picture["b64_json"]))
        .ok_or_else(|| Failure::Other(tr!("ASSISTANT_PICTURE_DAMAGED").to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::pictures::Source;
    use crate::assistant::testing::{Answer, key, server, stop_soon};
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    const KEY: &str = "sk-secret-123";
    const PNG: &[u8] = b"\x89PNG and the rest";
    const MODEL: &str = "gpt-image-2.6-sunburst";
    /// What OpenAI says to an organization that isn't verified.
    const UNVERIFIED: &str = "Your organization must be verified to use the model \
        `gpt-image-2.6-sunburst`. Please go to: \
        https://platform.openai.com/settings/organization/general and click on Verify Organization.";

    fn request() -> Request {
        Request {
            model: MODEL,
            prompt: "Neon city".into(),
            size: Size::Pixels([2432, 1520]),
            transparent: false,
            source: None,
        }
    }

    fn answer(pictures: Value) -> Answer {
        Answer::new(200, json!({"created": 1, "data": pictures}).to_string())
    }

    fn made() -> Answer {
        answer(json!([{"b64_json": STANDARD.encode(PNG)}]))
    }

    fn refuses(status: u16, code: &str, message: &str) -> Answer {
        let error = json!({"error": {"code": code, "message": message}});
        Answer::new(status, error.to_string())
    }

    /// What asking for a picture gives, and the requests it took.
    fn asked(
        request: &Request,
        answers: Vec<Answer>,
    ) -> (Result<Vec<u8>, Failure>, Receiver<Value>) {
        let (address, requests) = server(answers);
        (make(&address, request, &key(KEY), None), requests)
    }

    fn fails(answer: Answer) -> Failure {
        asked(&request(), vec![answer]).0.unwrap_err()
    }

    #[test]
    fn openais_request_is_as_documented() {
        let mut request = request();
        let (got, requests) = asked(&request, vec![made()]);
        assert_eq!(got.unwrap(), PNG);
        let sent = requests.recv().unwrap();
        assert_eq!(sent["path"], "/v1/images/generations");
        assert_eq!(sent["headers"]["authorization"], format!("Bearer {KEY}"));
        assert_eq!(sent["headers"]["content-type"], "application/json");
        let mut body = json!({
            "model": "gpt-image-2.6-sunburst",
            "prompt": "Neon city",
            "size": "2432x1520",
            "quality": "high",
            "output_format": "png",
            "background": "opaque",
            "moderation": "auto",
            "n": 1,
        });
        assert_eq!(sent["body"], body);

        request.transparent = true;
        request.source = Some(Source {
            data: b"a photo".to_vec(),
            mime: "image/jpeg",
        });
        let (got, requests) = asked(&request, vec![made()]);
        assert_eq!(got.unwrap(), PNG);
        let sent = requests.recv().unwrap();
        assert_eq!(sent["path"], "/v1/images/edits");
        assert_eq!(sent["headers"]["content-type"], "application/json");
        body["background"] = "transparent".into();
        body["images"] = json!([{"image_url": "data:image/jpeg;base64,YSBwaG90bw=="}]);
        body["store"] = false.into();
        assert_eq!(sent["body"], body);
    }

    #[test]
    fn a_whole_answer_is_read_though_the_connection_fails() {
        let (got, _) = asked(&request(), vec![made().short()]);
        assert_eq!(got.unwrap(), PNG);
    }

    #[test]
    fn moderation_blocked_is_a_refusal() {
        let blocked = json!({"error": {
            "type": "image_generation_user_error",
            "code": "moderation_blocked",
            "message": "Your request was rejected by the safety system.",
            "moderation_details": {"moderation_stage": "output", "categories": ["violence"]},
        }});
        let blocked = Answer::new(400, blocked.to_string());
        assert_eq!(fails(blocked), Failure::Refused);
        // As it tells it to the assistant.
        let blocked = refuses(400, "image_content_policy_violation", "No");
        assert_eq!(fails(blocked), Failure::Refused);
        // Its other errors of that type aren't refusals.
        let other = json!({"error": {
            "type": "image_generation_user_error",
            "code": "invalid_image",
            "message": "The image can't be read.",
        }});
        let other = fails(Answer::new(400, other.to_string()));
        assert!(matches!(other, Failure::Rejected(_)), "{other:?}");
    }

    #[test]
    fn an_unverified_organization_is_told_what_to_do() {
        let what_to_do = Failure::Rejected(tr!("ORGANIZATION_NOT_VERIFIED").to_string());
        for (status, code) in [
            (403, Value::Null),
            // As for its models that reason.
            (404, "model_not_found".into()),
            (400, "invalid_request_error".into()),
        ] {
            let error = json!({"error": {"code": code, "message": UNVERIFIED}});
            assert_eq!(fails(Answer::new(status, error.to_string())), what_to_do);
        }
        let text = what_to_do.text();
        assert!(text.contains("platform.openai.com"), "{text}");
        assert!(text.contains("Settings > Organization"), "{text}");

        // The others keep their own words.
        for message in [
            "Country, region, or territory not supported",
            "You must be a member of an organization to use the API",
            "Your email must be verified",
        ] {
            let why = fails(refuses(403, "some_code", message)).text();
            assert!(why.contains(message), "{why}");
        }
    }

    #[test]
    fn an_answer_without_a_picture_is_a_failure() {
        for nothing in [answer(json!([])), Answer::new(200, "{}")] {
            let why = tr!("ASSISTANT_NO_PICTURE").to_string();
            assert_eq!(fails(nothing), Failure::Rejected(why));
        }
    }

    #[test]
    fn a_damaged_answer_is_a_failure() {
        let damaged = Failure::Other(tr!("ASSISTANT_PICTURE_DAMAGED").to_string());
        for picture in [
            json!({"b64_json": "not base64!"}),
            json!({"b64_json": ""}),
            json!({"url": "https://example.com/a.png"}),
        ] {
            assert_eq!(fails(answer(json!([picture]))), damaged);
        }

        let cut = Failure::MaybeBilled(tr!("ASSISTANT_ANSWER_CUT").to_string());
        assert_eq!(fails(Answer::new(200, "{\"data\": [")), cut);
        let short = fails(Answer::new(200, "{\"data\": [").short());
        assert!(matches!(short, Failure::MaybeBilled(_)), "{short:?}");
    }

    #[test]
    fn a_too_large_answer_is_refused() {
        let (address, _requests) = server(vec![made()]);
        let mut api = Api::new(&address, &key(KEY), TOTAL);
        api.limit = 20;
        assert_eq!(
            ask(&api, GENERATIONS, b"{}").unwrap_err(),
            Failure::MaybeBilled(tr!("ASSISTANT_ANSWER_TOO_LARGE").to_string())
        );
    }

    #[test]
    fn a_wrong_key_no_credit_too_many() {
        let repeated = format!("Not with {KEY}");
        for (status, code, expected) in [
            (401, "invalid_api_key", Failure::Key),
            (402, "some_code", Failure::Credit),
            (429, "insufficient_quota", Failure::Credit),
            (429, "project_spend_limit_exceeded", Failure::Credit),
            (429, "rate_limit_exceeded", Failure::TooMany),
            (404, "some_code", Failure::NoModel),
            (403, "model_not_found", Failure::NoModel),
        ] {
            let got = fails(refuses(status, code, &repeated));
            assert_eq!(got, expected, "{status} {code}");
        }
        for status in [400, 403, 500] {
            let why = fails(refuses(status, "some_code", &repeated)).text();
            assert!(why.contains("Not with ***"), "{why}");
        }
        let why = fails(Answer::new(503, format!("<html>{KEY}</html>"))).text();
        assert!(why.contains("503") && !why.contains(KEY), "{why}");
    }

    /// Not a conversation that is too long: there is none to start again.
    #[test]
    fn a_description_too_long_is_told_in_its_words() {
        let message = "The prompt exceeds the maximum number of tokens allowed.";
        let long = fails(refuses(400, "some_code", message));
        assert!(
            matches!(&long, Failure::Rejected(why) if why.contains(message)),
            "{long:?}"
        );
    }

    #[test]
    fn an_error_of_the_service_about_images_may_pass() {
        let busy = "The image model is overloaded.";
        let why = fails(refuses(503, "server_error", busy));
        assert!(
            matches!(&why, Failure::Other(w) if w.contains(busy)),
            "{why:?}"
        );
    }

    #[test]
    fn it_is_asked_once() {
        let (got, requests) = asked(
            &request(),
            vec![refuses(500, "server_error", "Oops"), made()],
        );
        assert!(matches!(got, Err(Failure::MaybeBilled(why)) if why.contains("Oops")));
        assert_eq!(requests.try_iter().count(), 1);
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let (elsewhere, others) = server(vec![made()]);
        let (got, _requests) = asked(&request(), vec![Answer::redirect(&elsewhere)]);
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
    }

    #[test]
    fn check_makes_no_picture() {
        let going = AtomicBool::new(false);
        let model = json!({"id": MODEL, "object": "model"}).to_string();
        for (answer, expected) in [
            (Answer::new(200, model), Ok(())),
            (refuses(401, "invalid_api_key", "No"), Err(Failure::Key)),
            (refuses(404, "model_not_found", "No"), Err(Failure::NoModel)),
        ] {
            let (address, requests) = server(vec![answer]);
            assert_eq!(check(&address, MODEL, &key(KEY), &going), expected);
            let sent: Vec<Value> = requests.iter().collect();
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["path"], format!("/v1/models/{MODEL}"));
            assert_eq!(sent[0]["headers"]["authorization"], format!("Bearer {KEY}"));
            assert_eq!(sent[0]["body"], Value::Null);
        }
    }
}
