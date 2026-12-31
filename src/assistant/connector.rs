//! What the connectors share: their limits, and how they tell what went wrong.

use std::io::Read;
use std::time::Duration;

use ureq::Body;
use ureq::http::Response;

use super::Failure;
use super::keys::Key;
use crate::i18n::tr;

pub const CONNECT: Duration = Duration::from_secs(10);
/// For a whole answer, or for its start where the rest has a limit of its own: a model on
/// this computer can take minutes.
pub const TOTAL: Duration = Duration::from_secs(600);
/// How often a wait looks whether it was stopped.
pub const POLL: Duration = Duration::from_millis(50);
/// The most read of an error's body, in bytes.
const ERROR_LIMIT: u64 = 64 << 10;
/// The most shown of an error's message, in characters.
const MESSAGE_LIMIT: usize = 300;

/// What stands in the conversation for an answer cut off before any text: services refuse an
/// empty message from then on.
pub const CUT_OFF: &str = "(The answer was cut off.)";
/// The same for a finished answer without text.
pub const EMPTY: &str = "(No answer.)";

/// Whether an error's message says that the conversation is longer than the model takes.
pub fn says_too_long(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "context_length",
        "context length",
        "context size",
        "context window",
        "maximum context",
        "prompt is too long",
        "input token count",
        "maximum number of tokens",
    ]
    .iter()
    .any(|words| message.contains(words))
}

/// Whether an error's message is about tools or images. A model's name, as in
/// `qwen-vision:7b`, is one word.
fn says_ability(message: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || "-_.:/".contains(c);
    let message = message.to_lowercase();
    let mut words = message
        .split(|c| !is_part(c))
        .map(|w| w.trim_end_matches(['.', ':']));
    words.any(|word| {
        matches!(
            word,
            "tool" | "tools" | "image" | "images" | "vision" | "multimodal"
        )
    })
}

/// The body of a successful answer, or else the status and what the service says of the error.
pub fn body_of(response: Response<Body>) -> Result<Body, (u16, String)> {
    let status = response.status();
    let mut body = response.into_body();
    // A redirect isn't followed: it is a failure too.
    if !status.is_success() {
        let mut text = Vec::new();
        // What was read of it is enough to tell the error.
        let _ = body.as_reader().take(ERROR_LIMIT).read_to_end(&mut text);
        let text = String::from_utf8_lossy(&text).into_owned();
        return Err((status.as_u16(), text));
    }
    Ok(body)
}

/// An error of no kind of its own, in the service's words: answered with a status, or in
/// its stream.
pub fn server_failure(status: Option<u16>, message: &str, key: Option<&Key>) -> Failure {
    let message = shown(message, key);
    // Local servers may answer 500 for what the model can't do.
    let rejected = matches!(status, Some(400 | 404 | 413 | 415 | 422)) || says_ability(&message);
    let text = match status {
        Some(status) => tr!("ASSISTANT_SERVER_ERROR", status = status, message = message),
        None => tr!("ASSISTANT_SERVER_SAID", message = message),
    };
    if rejected {
        Failure::Rejected(text)
    } else {
        Failure::Other(text)
    }
}

/// The start of what a service said, to show, without the key.
pub fn shown(message: &str, key: Option<&Key>) -> String {
    // The key goes before the cut, which could leave a part of it.
    let message = hide_key(message, key);
    message.trim().chars().take(MESSAGE_LIMIT).collect()
}

/// A text to show, without the key that a server may repeat.
pub fn hide_key(text: &str, key: Option<&Key>) -> String {
    match key {
        Some(key) if !key.expose().is_empty() => text.replace(key.expose(), "***"),
        _ => text.to_owned(),
    }
}
