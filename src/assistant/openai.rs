//! The connector for the services that talk as OpenAI's chat completions do: Gemini, Mistral,
//! OpenRouter, Ollama, LM Studio and others. OpenAI itself has another (see
//! [`super::responses`]), which shares the [`Connection`].

use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Map, Value, json};
use ureq::http::Response;
use ureq::{Body, RequestBuilder, Timeout};

use super::connector::{CONNECT, CUT_OFF, POLL, TOTAL, hide_key, says_too_long, server_failure};
use super::keys::Key;
use super::settings::{agent, check_address, is_local_address, normalize_address};
use super::{Call, CallResult, Chat, Content, End, Failure, Input, Reply, ToolSpec};
use crate::i18n::tr;

/// The most an answer's stream may hold, in bytes.
const ANSWER_LIMIT: u64 = 32 << 20;
/// What the model is made to say between its tools' results and the user: Mistral, and maybe
/// others, refuse the whole conversation without it.
const RESULTS_READ: &str = "I have the results.";
/// For the list of models.
const LIST_TOTAL: Duration = Duration::from_secs(30);
/// The most read of an error's body, in bytes.
const ERROR_LIMIT: u64 = 64 << 10;

/// The codes of an account that can't pay, or may not spend more.
const NO_CREDIT: [&str; 6] = [
    "insufficient_quota",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "api_key_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
];

/// A conversation with a model of such a service.
pub struct OpenAiChat {
    connection: Connection,
    model: String,
    tools: Vec<Value>,
    /// The conversation so far, the instructions first.
    messages: Vec<Value>,
    /// Where the last turn starts in the conversation: at the user's text.
    last_turn: usize,
    /// The user may speak right after a tool's result.
    user_after_tool: bool,
}

/// A service at one address, reached with one key.
pub(super) struct Connection {
    agent: ureq::Agent,
    address: String,
    key: Arc<Option<Key>>,
    pub(super) limit: u64,
}

/// An answer put together from the events of a stream.
pub(super) trait Streamed: Default + Send + 'static {
    /// Takes in one event; returns the text it adds.
    fn add(&mut self, event: &Value) -> String;

    /// Whether it is whole, once `[DONE]` has come or not: with neither that nor its own end,
    /// it was cut.
    fn is_whole(&self, done: bool) -> bool;

    /// The error that an event tells, if it is one.
    fn error(event: &Value) -> Option<&Value>;

    /// Whether an error is the service's refusal to answer, where it tells it so.
    fn is_refusal(_error: &Value) -> bool {
        false
    }
}

/// What a request's thread tells the one waiting for it.
enum Event<A> {
    Text(String),
    End(Result<A, Failure>),
}

/// An answer as it is put together from the stream's pieces.
#[derive(Default)]
struct Answer {
    text: String,
    calls: Vec<PartialCall>,
    finish: Option<String>,
    refused: bool,
    tokens: u64,
}

#[derive(Default)]
struct PartialCall {
    index: Option<u64>,
    /// The call's other fields, to send back as received: its id, and what a provider adds,
    /// as Gemini's signature of its reasoning.
    fields: Map<String, Value>,
    name: String,
    arguments: String,
}

/// What a request's thread needs.
struct Request {
    agent: ureq::Agent,
    url: String,
    key: Arc<Option<Key>>,
    local: bool,
    body: Vec<u8>,
    limit: u64,
    /// See [`Streamed::is_refusal`].
    is_refusal: fn(&Value) -> bool,
    /// Set when nobody waits for the answer anymore.
    cancel: Arc<AtomicBool>,
}

impl OpenAiChat {
    pub fn new(
        address: &str,
        key: Option<Key>,
        model: &str,
        system: &str,
        tools: Vec<ToolSpec>,
    ) -> OpenAiChat {
        let tools = tools
            .into_iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.schema,
                }})
            })
            .collect();
        OpenAiChat {
            connection: Connection::new(address, key),
            model: model.to_owned(),
            tools,
            messages: vec![json!({"role": "system", "content": system})],
            last_turn: 1,
            user_after_tool: false,
        }
    }

    /// For a service known to take what the user says right after a tool's result. For the
    /// others a few words of the model go between.
    pub fn user_after_tool(mut self) -> OpenAiChat {
        self.user_after_tool = true;
        self
    }
}

impl Connection {
    pub(super) fn new(address: &str, key: Option<Key>) -> Connection {
        let address = normalize_address(address).to_owned();
        Connection {
            agent: agent(&address, CONNECT, TOTAL),
            address,
            key: Arc::new(key),
            limit: ANSWER_LIMIT,
        }
    }

    /// Sends `body` to `path` and waits for the answer's end, giving its text to `on_text` as
    /// it comes, until `stop` is set.
    pub(super) fn ask<A: Streamed>(
        &mut self,
        path: &str,
        body: &Value,
        on_text: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<A, Failure> {
        if stop.load(Ordering::Relaxed) {
            return Err(Failure::Stopped);
        }
        if check_address(&self.address).is_err() {
            return Err(Failure::Other(tr!("ASSISTANT_BAD_ADDRESS").to_string()));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let request = Request {
            agent: self.agent.clone(),
            url: format!("{}/{path}", self.address),
            key: self.key.clone(),
            local: is_local_address(&self.address),
            body: body.to_string().into_bytes(),
            limit: self.limit,
            is_refusal: A::is_refusal,
            cancel: cancel.clone(),
        };
        // On a thread of its own, so that a stop is seen while it waits: a model may take
        // minutes to start its answer.
        let (events, received) = mpsc::channel();
        std::thread::spawn(move || {
            let end = request.run(&events);
            let _ = events.send(Event::End(end));
        });
        loop {
            if stop.load(Ordering::Relaxed) {
                cancel.store(true, Ordering::Relaxed);
                // Ends what the thread waits for, so that the server stops too. An
                // agent that was shut down refuses requests: the next one has its own.
                let fresh = agent(&self.address, CONNECT, TOTAL);
                std::mem::replace(&mut self.agent, fresh).shutdown();
                return Err(Failure::Stopped);
            }
            match received.recv_timeout(POLL) {
                Ok(Event::Text(text)) => on_text(&text),
                Ok(Event::End(end)) => return end,
                Err(RecvTimeoutError::Timeout) => {}
                // The thread panicked.
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Other(tr!("ASSISTANT_ANSWER_CUT").to_string()));
                }
            }
        }
    }
}

impl Chat for OpenAiChat {
    fn send(
        &mut self,
        input: Input,
        on_text: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<Reply, Failure> {
        let has_text = input.user.is_some();
        let added = input_messages(input, self.user_after_tool);
        let messages: Vec<&Value> = self.messages.iter().chain(&added).collect();
        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
            "stream_options": {"include_usage": true},
        });
        // Some services refuse an empty list.
        if !self.tools.is_empty() {
            body["tools"] = self.tools.clone().into();
        }
        let answer: Answer = (self.connection).ask("chat/completions", &body, on_text, stop)?;
        let (reply, message) = answer.finish(self.messages.len());
        self.messages.extend(added);
        if has_text {
            // The user's text is the last one added.
            self.last_turn = self.messages.len() - 1;
        }
        match message {
            Some(message) => self.messages.push(message),
            None => self.messages.truncate(self.last_turn),
        }
        Ok(reply)
    }
}

/// The names of the models that the service at `address` has, as it lists them.
pub fn models(address: &str, key: Option<Key>) -> Result<Vec<String>, Failure> {
    let address = normalize_address(address);
    if check_address(address).is_err() {
        return Err(Failure::Other(tr!("ASSISTANT_BAD_ADDRESS").to_string()));
    }
    let request = Request {
        agent: agent(address, CONNECT, LIST_TOTAL),
        url: format!("{address}/models"),
        key: Arc::new(key),
        local: is_local_address(address),
        body: Vec::new(),
        limit: ANSWER_LIMIT,
        is_refusal: |_| false,
        cancel: Arc::default(),
    };
    request.list()
}

/// The messages that `input` adds: the results, then their pictures and the user's text, after
/// a few words of the model unless these can come right after a result.
fn input_messages(input: Input, user_after_tool: bool) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut pictures = Vec::new();
    for CallResult { id, content, .. } in input.results {
        let mut texts = Vec::new();
        let before = pictures.len();
        for piece in content {
            match piece {
                Content::Text(text) => texts.push(text),
                Content::Jpeg(jpeg) => {
                    let data = base64::engine::general_purpose::STANDARD.encode(jpeg.as_slice());
                    let url = format!("data:image/jpeg;base64,{data}");
                    pictures.push(json!({"type": "image_url", "image_url": {"url": url}}));
                }
            }
        }
        if texts.is_empty() && pictures.len() > before {
            texts.push("The picture is in the next message.".into());
        }
        let content = texts.join("\n");
        messages.push(json!({"role": "tool", "tool_call_id": id, "content": content}));
    }
    let user_speaks = !pictures.is_empty() || input.user.is_some();
    if !messages.is_empty() && user_speaks && !user_after_tool {
        messages.push(json!({"role": "assistant", "content": RESULTS_READ}));
    }
    // Many services take no picture in a tool's result.
    if !pictures.is_empty() {
        let label = json!({"type": "text", "text": "The pictures of the results above."});
        pictures.insert(0, label);
        messages.push(json!({"role": "user", "content": pictures}));
    }
    if let Some(user) = input.user {
        messages.push(json!({"role": "user", "content": user}));
    }
    messages
}

impl Request {
    /// Sends the request and reads the answer, giving its text to `events` as it comes.
    fn run<A: Streamed>(&self, events: &Sender<Event<A>>) -> Result<A, Failure> {
        let request = self
            .prepare(self.agent.post(&self.url))
            .content_type("application/json");
        let mut body = self.body_of(request.send(&self.body[..]))?;
        let body = body.as_reader();

        let mut answer = A::default();
        let mut reader = BufReader::new(body.take(self.limit));
        let mut line = Vec::new();
        let mut done = false;
        while !done {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Failure::Stopped);
            }
            line.clear();
            let read = match reader.read_until(b'\n', &mut line) {
                Ok(read) => read,
                // The answer had ended: only its usage or `[DONE]` is lost.
                Err(_) if answer.is_whole(done) => break,
                Err(e) => return Err(Failure::Network(self.hide_key(&e.to_string()))),
            };
            if reader.get_ref().limit() == 0 {
                return Err(Failure::Other(
                    tr!("ASSISTANT_ANSWER_TOO_LARGE").to_string(),
                ));
            }
            if read == 0 {
                break;
            }
            // Whole lines only: a character may come in two pieces.
            let line = String::from_utf8_lossy(&line);
            // Comments, event names and the empty lines between events are left.
            let Some(data) = line.trim_end().strip_prefix("data:") else {
                continue;
            };
            let data = data.trim_start();
            if data == "[DONE]" {
                done = true;
            } else if !data.is_empty() {
                let Ok(event) = serde_json::from_str::<Value>(data) else {
                    if answer.is_whole(done) {
                        break;
                    }
                    return Err(Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string()));
                };
                if let Some(error) = A::error(&event) {
                    return Err(self.failure(None, &error.to_string()));
                }
                let text = answer.add(&event);
                if !text.is_empty() && events.send(Event::Text(text)).is_err() {
                    return Err(Failure::Stopped);
                }
            }
        }
        if !answer.is_whole(done) {
            return Err(Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string()));
        }
        Ok(answer)
    }

    /// Asks for the list of models and reads it.
    fn list(&self) -> Result<Vec<String>, Failure> {
        let not_a_list = || Failure::Other(tr!("ASSISTANT_NO_MODEL_LIST").to_string());
        let request = self.prepare(self.agent.get(&self.url));
        let mut body = self.body_of(request.call()).map_err(|e| match e {
            // The address has no such list.
            Failure::NoModel => not_a_list(),
            e => e,
        })?;
        let mut json = Vec::new();
        body.as_reader()
            .take(self.limit)
            .read_to_end(&mut json)
            .map_err(|e| Failure::Network(self.hide_key(&e.to_string())))?;
        let answer: Value = serde_json::from_slice(&json).map_err(|_| not_a_list())?;
        let models = answer["data"].as_array().ok_or_else(not_a_list)?;
        let ids = models.iter().filter_map(|model| model["id"].as_str());
        // Gemini's are paths.
        let names = ids.map(|id| id.strip_prefix("models/").unwrap_or(id).to_owned());
        Ok(names.collect())
    }

    /// Adds what every request has.
    fn prepare<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        let request = request
            .config()
            // An error's body says what is wrong.
            .http_status_as_error(false)
            .build();
        match &*self.key {
            Some(key) => request.header("Authorization", format!("Bearer {}", key.expose())),
            None => request,
        }
    }

    /// The body of a successful answer, or why there is none.
    fn body_of(&self, response: Result<Response<Body>, ureq::Error>) -> Result<Body, Failure> {
        let response = response.map_err(|e| self.unreachable(e))?;
        let status = response.status();
        let mut body = response.into_body();
        // A redirect isn't followed: it is a failure too.
        if !status.is_success() {
            let mut text = Vec::new();
            // What was read of it is enough to tell the error.
            let _ = body.as_reader().take(ERROR_LIMIT).read_to_end(&mut text);
            let text = String::from_utf8_lossy(&text);
            return Err(self.failure(Some(status.as_u16()), &text));
        }
        Ok(body)
    }

    /// Why there was no answer.
    fn unreachable(&self, error: ureq::Error) -> Failure {
        let nothing_there = match &error {
            ureq::Error::ConnectionFailed | ureq::Error::Timeout(Timeout::Connect) => true,
            ureq::Error::Io(e) => e.kind() == std::io::ErrorKind::ConnectionRefused,
            _ => false,
        };
        if self.local && nothing_there {
            Failure::LocalNotRunning
        } else {
            Failure::Network(self.hide_key(&error.to_string()))
        }
    }

    /// The kind of an error the service answered with: with a status, or in its stream.
    fn failure(&self, status: Option<u16>, body: &str) -> Failure {
        let parsed: Value = serde_json::from_str(body).unwrap_or_default();
        // Gemini puts its error in a list.
        let parsed = parsed.get(0).unwrap_or(&parsed);
        let error = parsed.get("error").unwrap_or(parsed);
        let message = error["message"].as_str().or(error.as_str()).unwrap_or(body);
        let code = error["code"].as_str().unwrap_or_default();
        let kind = error["type"].as_str().unwrap_or_default();
        // In a stream, the status may be the error's code.
        let status = status.or_else(|| error["code"].as_u64().and_then(|c| c.try_into().ok()));
        let said = format!("{code} {message}");
        match status {
            Some(401) => Failure::Key,
            Some(402) => Failure::Credit,
            _ if (self.is_refusal)(error) => Failure::Refused,
            _ if NO_CREDIT.contains(&code) || kind == "insufficient_quota" => Failure::Credit,
            Some(429) => Failure::TooMany,
            // Told in a stream.
            None if code == "rate_limit_exceeded" => Failure::TooMany,
            Some(404) => Failure::NoModel,
            _ if code == "model_not_found" => Failure::NoModel,
            Some(400 | 413 | 422) | None if says_too_long(&said) => Failure::TooLong,
            // Gemini's answer to a wrong key.
            Some(400) if said.to_lowercase().contains("api key not valid") => Failure::Key,
            _ => server_failure(status, message, self.key.as_ref().as_ref()),
        }
    }

    /// A text to show, without the key that a server may repeat.
    fn hide_key(&self, text: &str) -> String {
        hide_key(text, self.key.as_ref().as_ref())
    }
}

impl PartialCall {
    fn id(&self) -> Option<&str> {
        self.fields.get("id").and_then(Value::as_str)
    }
}

impl Streamed for Answer {
    fn add(&mut self, event: &Value) -> String {
        let usage = &event["usage"];
        let count = |name: &str| usage[name].as_u64().unwrap_or(0);
        if usage.is_object() {
            let sum = count("prompt_tokens").saturating_add(count("completion_tokens"));
            self.tokens = usage["total_tokens"].as_u64().unwrap_or(sum);
        }
        let choice = &event["choices"][0];
        let finish = choice["finish_reason"].as_str();
        if let Some(finish) = finish.filter(|f| !f.is_empty()) {
            self.finish = Some(finish.to_owned());
        }
        let delta = &choice["delta"];
        for piece in delta["tool_calls"].as_array().into_iter().flatten() {
            self.add_call(piece);
        }
        let mut text = delta["content"].as_str().unwrap_or_default().to_owned();
        if let Some(refusal) = delta["refusal"].as_str() {
            self.refused |= !refusal.is_empty();
            text.push_str(refusal);
        }
        self.text.push_str(&text);
        text
    }

    /// Some services send no `[DONE]`, others no reason.
    fn is_whole(&self, done: bool) -> bool {
        done || self.finish.is_some()
    }

    fn error(event: &Value) -> Option<&Value> {
        (!event["error"].is_null()).then_some(event)
    }
}

impl Answer {
    /// Takes in a piece of a call, for the call it continues or a new one. Some services
    /// give no index, or the same one to every call, and some repeat the name in every
    /// piece.
    fn add_call(&mut self, piece: &Value) {
        let index = piece["index"].as_u64();
        let id = piece["id"].as_str().unwrap_or_default();
        let name = piece["function"]["name"].as_str().unwrap_or_default();
        let at = self.continued(index, id, name).unwrap_or_else(|| {
            self.calls.push(PartialCall {
                index,
                ..PartialCall::default()
            });
            self.calls.len() - 1
        });
        let call = &mut self.calls[at];
        for (field, value) in piece.as_object().into_iter().flatten() {
            let kept = !matches!(field.as_str(), "index" | "function");
            if kept && !value.is_null() && value != "" {
                call.fields.insert(field.clone(), value.clone());
            }
        }
        if !name.is_empty() {
            call.name = name.to_owned();
        }
        if let Some(arguments) = piece["function"]["arguments"].as_str() {
            call.arguments.push_str(arguments);
        }
    }

    /// The call that a piece continues, if any. Ids alone decide when the piece and the
    /// call have one; otherwise a name starts a new call after a call that is whole, or,
    /// without an index, that has another name.
    fn continued(&self, index: Option<u64>, id: &str, name: &str) -> Option<usize> {
        if !id.is_empty()
            && let Some(at) = self.calls.iter().rposition(|c| c.id() == Some(id))
        {
            return Some(at);
        }
        let at = self
            .calls
            .iter()
            .rposition(|c| index.is_none() || c.index == index)?;
        let call = &self.calls[at];
        if !id.is_empty() && call.id().is_some() {
            return None;
        }
        let whole = || serde_json::from_str::<Value>(&call.arguments).is_ok();
        let other = !name.is_empty()
            && !call.name.is_empty()
            && (whole() || (index.is_none() && name != call.name));
        (!other).then_some(at)
    }

    /// The reply, and the message that keeps it in the conversation; none for a refused one.
    /// `turn` tells apart the ids made for calls that have none.
    fn finish(self, turn: usize) -> (Reply, Option<Value>) {
        let end = match self.finish.as_deref() {
            Some("length") => End::CutOff,
            Some("content_filter") => End::Refused,
            _ if self.refused => End::Refused,
            _ if !self.calls.is_empty() => End::Calls,
            _ => End::Done,
        };
        let mut calls = Vec::new();
        let mut kept = Vec::new();
        // A truncated or refused answer's calls are neither run nor kept.
        let whole = self.calls.into_iter().filter(|_| end == End::Calls);
        for (number, partial) in whole.enumerate() {
            let PartialCall {
                mut fields,
                name,
                mut arguments,
                ..
            } = partial;
            let id = match fields.get("id").and_then(Value::as_str) {
                Some(id) => id.to_owned(),
                None => format!("call_{turn}_{number}"),
            };
            let input = read_arguments(&arguments);
            // Services that read the arguments again would refuse the whole conversation
            // for broken ones: the call's result tells the model what was wrong.
            if input.is_err() || arguments.trim().is_empty() {
                arguments = "{}".into();
            }
            fields.insert("id".into(), id.as_str().into());
            fields.insert("type".into(), "function".into());
            fields.insert(
                "function".into(),
                json!({"name": name, "arguments": arguments}),
            );
            kept.push(Value::Object(fields));
            calls.push(Call { id, name, input });
        }
        // Some services refuse an empty message from then on.
        let content = match end {
            End::CutOff if self.text.is_empty() => CUT_OFF,
            _ => &self.text,
        };
        let mut message = json!({"role": "assistant", "content": content});
        if !kept.is_empty() {
            if self.text.is_empty() {
                message["content"] = Value::Null;
            }
            message["tool_calls"] = kept.into();
        }
        let reply = Reply {
            text: self.text,
            calls,
            end,
            tokens: self.tokens,
        };
        (reply, (end != End::Refused).then_some(message))
    }
}

/// A call's input. Nothing at all is how some services call a tool without fields.
pub(super) fn read_arguments(arguments: &str) -> Result<Value, String> {
    if arguments.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str::<Value>(arguments) {
        Ok(input) if input.is_object() => Ok(input),
        Ok(_) => Err("The arguments aren't a JSON object.".into()),
        Err(e) => Err(format!("The arguments aren't valid JSON: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::testing::{
        Answer, key, messages, result, says, send, server, stop_soon, strict_server,
    };
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    const KEY: &str = "sk-secret-123";

    fn chat(address: &str) -> OpenAiChat {
        let key = Some(key(KEY));
        let tool = ToolSpec {
            name: "add_text",
            description: "Adds a text.",
            schema: json!({"type": "object"}),
        };
        OpenAiChat::new(address, key, "some-model", "Be brief.", vec![tool])
    }

    fn scripted(answers: Vec<Answer>) -> (OpenAiChat, Receiver<Value>) {
        let (address, requests) = server(answers);
        (chat(&format!("{address}/v1/")), requests)
    }

    fn delta(delta: Value) -> Value {
        json!({"choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
    }

    fn finish(reason: &str) -> Value {
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
    }

    fn answers(text: &str) -> Answer {
        Answer::stream(&[delta(json!({"content": text})), finish("stop")])
    }

    fn calls(pieces: &[Value]) -> Answer {
        let mut events: Vec<Value> = pieces
            .iter()
            .map(|piece| delta(json!({"tool_calls": [piece]})))
            .collect();
        events.push(finish("tool_calls"));
        Answer::stream(&events)
    }

    #[test]
    fn text_streams_as_it_comes() {
        let usage = json!({"choices": [], "usage":
            {"prompt_tokens": 10, "completion_tokens": 3, "total_tokens": 13}});
        let (mut chat, requests) = scripted(vec![Answer::stream(&[
            delta(json!({"role": "assistant", "content": ""})),
            delta(json!({"content": "One"})),
            delta(json!({"content": " two"})),
            delta(json!({"content": " three"})),
            finish("stop"),
            usage,
        ])]);
        let mut pieces = Vec::new();
        let reply = chat
            .send(
                says("Hello"),
                &mut |text| pieces.push(text.to_owned()),
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(pieces, ["One", " two", " three"]);
        assert_eq!(reply.text, "One two three");
        assert_eq!((reply.end, reply.tokens), (End::Done, 13));
        assert!(reply.calls.is_empty());

        let request = requests.recv().unwrap();
        assert_eq!(request["path"], "/v1/chat/completions");
        assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        assert_eq!(
            request["body"],
            json!({
                "model": "some-model",
                "stream": true,
                "stream_options": {"include_usage": true},
                "messages": [
                    {"role": "system", "content": "Be brief."},
                    {"role": "user", "content": "Hello"},
                ],
                "tools": [{"type": "function", "function": {
                    "name": "add_text",
                    "description": "Adds a text.",
                    "parameters": {"type": "object"},
                }}],
            })
        );
    }

    #[test]
    fn a_tool_call_split_in_pieces_is_joined() {
        let (mut chat, requests) = scripted(vec![
            calls(&[
                json!({"index": 0, "id": "a", "type": "function",
                    "extra_content": {"signature": "s"},
                    "function": {"name": "add_text", "arguments": ""}}),
                json!({"index": 0, "function": {"arguments": "{\"content\": \"Hé"}}),
                json!({"index": 1, "id": "b", "type": "function",
                    "function": {"name": "delete", "arguments": "{\"id\""}}),
                json!({"index": 0, "function": {"arguments": "llo\"}"}}),
                json!({"index": 1, "function": {"arguments": ": 4}"}}),
            ]),
            answers("Done."),
        ]);
        let reply = send(&mut chat, says("Do it")).unwrap();
        assert_eq!(reply.end, End::Calls);
        let got: Vec<_> = reply
            .calls
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str(), c.input.clone().unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                ("a", "add_text", json!({"content": "Héllo"})),
                ("b", "delete", json!({"id": 4})),
            ]
        );

        // The next request has the calls as they came, then their results.
        let results = reply
            .calls
            .iter()
            .map(|c| CallResult {
                id: c.id.clone(),
                content: vec![Content::Text("ok".into())],
                error: false,
            })
            .collect();
        let input = Input {
            results,
            ..Input::default()
        };
        send(&mut chat, input).unwrap();
        requests.recv().unwrap();
        let sent = messages(&requests);
        assert_eq!(
            sent[2],
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "a", "type": "function", "extra_content": {"signature": "s"},
                    "function": {"name": "add_text", "arguments": "{\"content\": \"Héllo\"}"}},
                {"id": "b", "type": "function",
                    "function": {"name": "delete", "arguments": "{\"id\": 4}"}},
            ]})
        );
        assert_eq!(
            sent[3],
            json!({"role": "tool", "tool_call_id": "a", "content": "ok"})
        );
        assert_eq!(sent[4]["tool_call_id"], "b");
    }

    /// Some servers number no calls, or give them no id.
    #[test]
    fn calls_without_index_or_id_stay_apart() {
        let (mut chat, _requests) = scripted(vec![calls(&[
            json!({"function": {"name": "one", "arguments": "{}"}}),
            json!({"function": {"name": "two", "arguments": ""}}),
            json!({"index": 0, "id": "c", "function": {"name": "three", "arguments": "{}"}}),
        ])]);
        let reply = send(&mut chat, says("Go")).unwrap();
        let names: Vec<_> = reply.calls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["one", "two", "three"]);
        assert_eq!(reply.calls[1].input, Ok(json!({})));
        let ids: Vec<_> = reply.calls.iter().map(|c| c.id.as_str()).collect();
        assert!(!ids[0].is_empty() && ids[0] != ids[1], "{ids:?}");
        assert_eq!(ids[2], "c");
    }

    fn names_and_inputs(pieces: &[Value]) -> Vec<(String, Value)> {
        let (mut chat, _requests) = scripted(vec![calls(pieces)]);
        let reply = send(&mut chat, says("Go")).unwrap();
        let calls = reply.calls.into_iter();
        calls.map(|c| (c.name, c.input.unwrap())).collect()
    }

    #[test]
    fn whole_calls_with_one_index_and_no_id_stay_apart() {
        let got = names_and_inputs(&[
            json!({"index": 0, "function": {"name": "delete", "arguments": "{\"id\": 1}"}}),
            json!({"index": 0, "id": "",
                "function": {"name": "delete", "arguments": "{\"id\": 2}"}}),
        ]);
        let delete = |id: u64| ("delete".to_owned(), json!({"id": id}));
        assert_eq!(got, [delete(1), delete(2)]);
    }

    #[test]
    fn a_name_repeated_in_each_piece_is_one_call() {
        let piece = |index: Option<u64>, id: Option<&str>, arguments: &str| {
            let mut piece = json!({"function": {"name": "delete", "arguments": arguments}});
            if let Some(index) = index {
                piece["index"] = index.into();
            }
            if let Some(id) = id {
                piece["id"] = id.into();
            }
            piece
        };
        for (index, id) in [(None, Some("a")), (None, None), (Some(0), None)] {
            let got = names_and_inputs(&[
                piece(index, id, "{\"id\""),
                piece(index, id, ": "),
                piece(index, id, "4}"),
            ]);
            assert_eq!(
                got,
                [("delete".to_owned(), json!({"id": 4}))],
                "{index:?} {id:?}"
            );
        }
    }

    #[test]
    fn broken_arguments_are_told() {
        let (mut chat, requests) = scripted(vec![
            calls(&[
                json!({"index": 0, "id": "a",
                    "function": {"name": "add_text", "arguments": "{\"id\": 4,"}}),
                json!({"index": 1, "id": "b",
                    "function": {"name": "add_text", "arguments": "4"}}),
            ]),
            answers("Sorry."),
        ]);
        let reply = send(&mut chat, says("Go")).unwrap();
        assert!(reply.calls[0].input.is_err());
        assert!(reply.calls[1].input.is_err());
        // Servers that read the arguments again would refuse the whole conversation.
        send(&mut chat, Input::default()).unwrap();
        requests.recv().unwrap();
        let sent = messages(&requests);
        assert_eq!(sent[2]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(sent[2]["tool_calls"][1]["function"]["arguments"], "{}");
    }

    #[test]
    fn a_picture_follows_its_result() {
        let (mut chat, requests) = scripted(vec![answers("Seen.")]);
        let input = Input {
            results: vec![
                CallResult {
                    id: "a".into(),
                    content: vec![Content::Jpeg(Arc::new(vec![1, 2, 3]))],
                    error: false,
                },
                CallResult {
                    id: "b".into(),
                    content: vec![Content::Text("two".into()), Content::Text("lines".into())],
                    error: true,
                },
            ],
            ..says("And?")
        };
        send(&mut chat, input).unwrap();
        let sent = messages(&requests);
        assert_eq!(sent[1]["role"], "tool");
        assert_eq!(sent[1]["tool_call_id"], "a");
        assert!(sent[1]["content"].as_str().is_some_and(|c| !c.is_empty()));
        assert_eq!(sent[2]["content"], "two\nlines");
        assert_eq!(sent[3]["role"], "assistant");
        assert_eq!(sent[4]["role"], "user");
        assert_eq!(
            sent[4]["content"][1],
            json!({"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AQID"}})
        );
        assert_eq!(sent[5], json!({"role": "user", "content": "And?"}));
    }

    /// Mistral refuses what the user says right after a tool's result: after a stop, whose
    /// results go with the next message, and with a picture.
    #[test]
    fn the_user_never_speaks_right_after_a_tool() {
        let mut picture = result("a", None);
        picture.results[0].content = vec![Content::Jpeg(Arc::new(vec![1]))];
        for input in [result("a", Some("Go on")), picture] {
            let (address, requests) = strict_server(vec![checks("a"), answers("Done.")]);
            let mut chat = chat(&address);
            send(&mut chat, says("Hello")).unwrap();
            assert_eq!(send(&mut chat, input).unwrap().text, "Done.");
            requests.recv().unwrap();
            let sent = messages(&requests);
            assert_eq!(sent[3]["role"], "tool");
            assert_eq!(sent[4], said("assistant", RESULTS_READ));
            assert_eq!(sent[5]["role"], "user");
        }
        // Results alone need nothing.
        let (mut chat, requests) = scripted(vec![answers("Done.")]);
        send(&mut chat, result("a", None)).unwrap();
        assert_eq!(messages(&requests).as_array().unwrap().len(), 2);
    }

    /// Google takes it as it is.
    #[test]
    fn a_service_may_take_the_user_right_after_a_tool() {
        let (address, requests) = server(vec![answers("Done.")]);
        let mut chat = chat(&address).user_after_tool();
        send(&mut chat, result("a", Some("Go on"))).unwrap();
        let sent = messages(&requests);
        assert_eq!(sent[1]["role"], "tool");
        assert_eq!(sent[2], said("user", "Go on"));
    }

    /// A truncated or refused answer's calls are never run, nor kept.
    #[test]
    fn a_cut_off_or_refused_answer_has_no_calls() {
        let call = delta(json!({"tool_calls": [{"index": 0, "id": "a",
            "function": {"name": "delete", "arguments": ""}}]}));
        let (mut chat, requests) = scripted(vec![
            Answer::stream(&[call.clone(), finish("length")]),
            Answer::stream(&[call, finish("content_filter")]),
            Answer::stream(&[delta(json!({"refusal": "No."})), finish("stop")]),
        ]);
        for (end, text) in [(End::CutOff, ""), (End::Refused, ""), (End::Refused, "No.")] {
            let reply = send(&mut chat, says("Go")).unwrap();
            assert_eq!((reply.end, reply.text.as_str()), (end, text));
            assert!(reply.calls.is_empty());
        }
        requests.recv().unwrap();
        // Some servers refuse an empty message from then on.
        let sent = messages(&requests);
        assert_eq!(sent[2]["role"], "assistant");
        assert!(sent[2]["content"].as_str().is_some_and(|c| !c.is_empty()));
    }

    fn said(role: &str, text: &str) -> Value {
        json!({"role": role, "content": text})
    }

    /// While a declined turn stays in the conversation, what follows it may be refused too.
    #[test]
    fn a_refused_first_message_leaves_the_conversation() {
        for refused in [
            Answer::stream(&[finish("content_filter")]),
            Answer::stream(&[delta(json!({"refusal": "No."})), finish("stop")]),
        ] {
            let (mut chat, requests) = scripted(vec![refused, answers("Back.")]);
            assert_eq!(send(&mut chat, says("Bad")).unwrap().end, End::Refused);
            send(&mut chat, says("Good")).unwrap();
            requests.recv().unwrap();
            assert_eq!(
                messages(&requests),
                json!([said("system", "Be brief."), said("user", "Good")])
            );
        }
    }

    fn checks(id: &str) -> Answer {
        calls(&[json!({"index": 0, "id": id, "function": {"name": "check", "arguments": "{}"}})])
    }

    #[test]
    fn a_turn_refused_after_its_tools_ran_leaves_the_conversation() {
        let (mut chat, requests) = scripted(vec![
            answers("Hi."),
            checks("a"),
            checks("b"),
            Answer::stream(&[delta(json!({"content": "Half"})), finish("content_filter")]),
            answers("Back."),
        ]);
        send(&mut chat, says("Hello")).unwrap();
        send(&mut chat, says("Bad")).unwrap();
        send(&mut chat, result("a", None)).unwrap();
        // The picture's message isn't the user's own.
        let mut input = result("b", None);
        input.results[0].content = vec![Content::Jpeg(Arc::new(vec![1]))];
        let reply = send(&mut chat, input).unwrap();
        assert_eq!((reply.end, reply.text.as_str()), (End::Refused, "Half"));
        send(&mut chat, says("Good")).unwrap();
        let sent = [(); 5].map(|()| messages(&requests));
        assert_eq!(
            sent[4],
            json!([
                said("system", "Be brief."),
                said("user", "Hello"),
                said("assistant", "Hi."),
                said("user", "Good"),
            ])
        );
    }

    /// As after a stop: the results are those of the turn before, which wasn't declined and
    /// whose calls need them.
    #[test]
    fn a_text_refused_along_with_results_leaves_them() {
        let (mut chat, requests) = scripted(vec![
            checks("a"),
            Answer::stream(&[finish("content_filter")]),
            answers("Back."),
        ]);
        send(&mut chat, says("Hello")).unwrap();
        send(&mut chat, result("a", Some("Bad"))).unwrap();
        send(&mut chat, says("Good")).unwrap();
        let sent = [(); 3].map(|()| messages(&requests));
        let before = sent[1].as_array().unwrap();
        let after = sent[2].as_array().unwrap();
        assert_eq!(after[..5], before[..5]);
        assert_eq!(after[3]["tool_call_id"], "a");
        assert_eq!(after[5..], [said("user", "Good")]);
    }

    #[test]
    fn the_stream_may_be_cut_anywhere() {
        let body = format!(
            ": waiting\r\n\r\nevent: message\r\ndata:{}\r\n\r\ndata: {}",
            delta(json!({"content": "é€"})),
            finish("stop"),
        );
        let pieces = body.into_bytes().chunks(1).map(<[u8]>::to_vec).collect();
        // Neither `[DONE]` nor a last line break.
        let (mut chat, _requests) = scripted(vec![Answer::pieces(200, pieces)]);
        let reply = send(&mut chat, says("Go")).unwrap();
        assert_eq!((reply.text.as_str(), reply.end), ("é€", End::Done));
    }

    /// Wherever the body ends, the answer is either whole or a failure.
    #[test]
    fn a_stream_truncated_anywhere_is_never_a_partial_answer() {
        let text = [
            delta(json!({"content": "Half "})),
            delta(json!({"content": "é€"})),
            finish("stop"),
        ];
        let call = |arguments: &str| {
            delta(json!({"tool_calls": [{"index": 0,
                "function": {"name": "delete", "arguments": arguments}}]}))
        };
        let tool = [call("{\"id\": "), call("4}"), finish("tool_calls")];
        for events in [text, tool] {
            let mut body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
            body.push_str("data: {\"choices\": [], \"usage\": {}}\n\ndata: [DONE]\n\n");
            let body = body.into_bytes();
            let cuts = (0..=body.len()).map(|end| Answer::new(200, &body[..end]));
            let (mut chat, _requests) = scripted(cuts.collect());
            let cut = Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string());
            let mut whole = 0;
            for end in 0..=body.len() {
                match send(&mut chat, says("Go")) {
                    Ok(reply) if reply.calls.is_empty() => {
                        assert_eq!((reply.text.as_str(), reply.end), ("Half é€", End::Done));
                        whole += 1;
                    }
                    Ok(reply) => {
                        assert_eq!(reply.calls[0].input, Ok(json!({"id": 4})), "{end}");
                        whole += 1;
                    }
                    Err(failure) => assert_eq!(failure, cut, "{end}"),
                }
            }
            assert!(whole > 0 && whole < body.len(), "{whole}");
        }
    }

    #[test]
    fn what_fails_after_the_finish_reason_ends_the_answer() {
        let events = format!(
            "data: {}\n\ndata: {}\n\n",
            delta(json!({"content": "All"})),
            finish("stop")
        );
        let (mut chat, _requests) = scripted(vec![Answer::new(200, events).short()]);
        assert_eq!(send(&mut chat, says("Go")).unwrap().text, "All");
    }

    #[test]
    fn an_empty_finish_reason_is_none() {
        let part = |reason: &str| json!({"choices": [{"delta": {"content": "x"}, "finish_reason": reason}]});
        let (mut chat, _requests) = scripted(vec![
            Answer::new(200, format!("data: {}\n\n", part(""))),
            Answer::stream(&[part("length"), part("")]),
        ]);
        assert!(send(&mut chat, says("a")).is_err());
        assert_eq!(send(&mut chat, says("b")).unwrap().end, End::CutOff);
    }

    #[test]
    fn a_stream_that_fails_on_the_way_is_a_failure() {
        let part = delta(json!({"content": "Half"}));
        let error = |error: Value| Answer::stream(&[part.clone(), json!({"error": error})]);
        let (mut chat, _requests) = scripted(vec![
            Answer::new(200, format!("data: {part}\n\n")),
            Answer::new(200, format!("data: {part}\n\ndata: {{\"choi")),
            error(json!({"code": 429, "message": "slow down"})),
            error(json!({"message": "maximum context length exceeded"})),
            error(json!({"message": format!("boom {KEY}")})),
        ]);
        let cut = Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string());
        assert_eq!(send(&mut chat, says("a")).unwrap_err(), cut);
        assert!(send(&mut chat, says("b")).is_err());
        assert_eq!(send(&mut chat, says("c")).unwrap_err(), Failure::TooMany);
        assert_eq!(send(&mut chat, says("d")).unwrap_err(), Failure::TooLong);
        let Failure::Other(message) = send(&mut chat, says("e")).unwrap_err() else {
            panic!("another failure");
        };
        assert!(
            message.contains("boom") && !message.contains(KEY),
            "{message}"
        );
    }

    #[test]
    fn errors_have_their_kind() {
        let error = |code: &str, message: &str| {
            json!({"error": {"code": code, "message": message}}).to_string()
        };
        for (status, body, failure) in [
            (401, error("invalid_api_key", "bad"), Failure::Key),
            (
                400,
                json!([{"error": {"code": 400, "message": "API key not valid."}}]).to_string(),
                Failure::Key,
            ),
            (402, String::new(), Failure::Credit),
            (429, error("insufficient_quota", "pay"), Failure::Credit),
            (429, error("rate_limit_exceeded", "slow"), Failure::TooMany),
            (
                429,
                error("credit_balance_exhausted", "pay"),
                Failure::Credit,
            ),
            (
                429,
                error("organization_spend_limit_exceeded", "pay"),
                Failure::Credit,
            ),
            (
                429,
                error("project_spend_limit_exceeded", "pay"),
                Failure::Credit,
            ),
            (
                429,
                error("api_key_spend_limit_exceeded", "pay"),
                Failure::Credit,
            ),
            (
                429,
                error("organization_usage_limit_exceeded", "pay"),
                Failure::Credit,
            ),
            (404, "404 page not found".into(), Failure::NoModel),
            (400, error("model_not_found", "no"), Failure::NoModel),
            (
                400,
                error("context_length_exceeded", "too long"),
                Failure::TooLong,
            ),
            (
                400,
                json!({"error": "the request exceeds the available context size"}).to_string(),
                Failure::TooLong,
            ),
            (
                400,
                error(
                    "",
                    "The input token count (9) exceeds the maximum number of tokens allowed (8).",
                ),
                Failure::TooLong,
            ),
        ] {
            let (mut chat, _requests) = scripted(vec![Answer::new(status, body.clone())]);
            let got = send(&mut chat, says("Go")).unwrap_err();
            assert_eq!(got, failure, "{status} {body}");
        }

        // Nothing listens where a listener was just closed.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        assert_eq!(
            send(&mut chat(&address), says("Go")).unwrap_err(),
            Failure::LocalNotRunning
        );
    }

    /// Only a stream, which has no status, is told by this code.
    #[test]
    fn a_status_goes_before_the_code_of_a_rate_limit() {
        let error = json!({"error": {"code": "rate_limit_exceeded", "message": "busy"}});
        let (mut chat, _requests) = scripted(vec![
            Answer::new(503, error.to_string()),
            Answer::stream(&[error]),
        ]);
        let said = send(&mut chat, says("Go")).unwrap_err();
        assert!(
            matches!(&said, Failure::Other(why) if why.contains("busy")),
            "{said:?}"
        );
        assert_eq!(send(&mut chat, says("Go")).unwrap_err(), Failure::TooMany);
    }

    #[test]
    fn other_errors_are_told_without_the_key() {
        let long = format!("{KEY} {}", "x".repeat(100_000));
        let (mut chat, _requests) = scripted(vec![
            Answer::new(500, json!({"error": {"message": long}}).to_string()),
            Answer::new(503, format!("<html>{KEY}</html>")),
            Answer::new(307, ""),
        ]);
        for status in ["500", "503", "307"] {
            let Failure::Other(message) = send(&mut chat, says("Go")).unwrap_err() else {
                panic!("another failure");
            };
            assert!(message.contains(status), "{message}");
            assert!(!message.contains(KEY), "{message}");
            assert!(message.len() < 1_000, "{}", message.len());
        }
    }

    #[test]
    fn a_too_large_answer_is_refused() {
        let (mut chat, _requests) = scripted(vec![answers(&"x".repeat(2_000))]);
        chat.connection.limit = 1_000;
        assert_eq!(
            send(&mut chat, says("Go")).unwrap_err(),
            Failure::Other(tr!("ASSISTANT_ANSWER_TOO_LARGE").to_string())
        );
    }

    #[test]
    fn nothing_goes_to_an_address_that_is_not_accepted() {
        let mut chat = chat("http://example.com/v1");
        assert_eq!(
            send(&mut chat, says("Go")).unwrap_err(),
            Failure::Other(tr!("ASSISTANT_BAD_ADDRESS").to_string())
        );
    }

    /// Also the wait for the headers; the server is left, and the next request works.
    #[test]
    fn stop_ends_the_wait_for_the_next_piece() {
        let part = format!("data: {}\n\n", delta(json!({"content": "Half"})));
        let (mut chat, requests) = scripted(vec![
            Answer::new(200, part).held(),
            // As a local model reading a long conversation.
            Answer::silent(),
            answers("Back."),
        ]);
        let wait = Duration::from_secs(5);
        let closed = || {
            requests.recv_timeout(wait).unwrap();
            assert_eq!(requests.recv_timeout(wait), Ok(json!({"closed": true})));
        };
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        let got = chat.send(
            says("Go"),
            &mut |_| stop.store(true, Ordering::Relaxed),
            &stop,
        );
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        closed();

        let got = chat.send(says("Go"), &mut |_| {}, &stop_soon());
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        closed();
        assert!(start.elapsed() < wait);

        assert_eq!(send(&mut chat, says("Again")).unwrap().text, "Back.");
    }

    #[test]
    fn a_failure_leaves_the_conversation() {
        let (mut chat, requests) = scripted(vec![
            answers("First."),
            Answer::new(429, ""),
            answers("Third."),
        ]);
        send(&mut chat, says("one")).unwrap();
        send(&mut chat, says("two")).unwrap_err();
        send(&mut chat, says("three")).unwrap();
        requests.recv().unwrap();
        requests.recv().unwrap();
        assert_eq!(
            messages(&requests),
            json!([
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": "one"},
                {"role": "assistant", "content": "First."},
                {"role": "user", "content": "three"},
            ])
        );
    }
}
