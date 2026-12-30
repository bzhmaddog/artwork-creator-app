//! The connector for Claude, through Anthropic's SDK.

use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anthropic::error::ErrorCode;
use anthropic::types::messages::{
    Base64ImageSourceMediaType, CacheControl, ContentBlock, ContentBlockParam, EffortLevel,
    ImageBlockParam, Message, MessageCreateParams, MessageParam, OutputConfig, StopReason,
    ThinkingConfigParam, Tool, ToolInputSchema, ToolResultBlockParam, ToolUseBlock,
};
use anthropic::types::models::{ModelInfo, ModelListParams};
use anthropic::{ApiErrorKind, CallError, Client, ClientBuilder, ConfigError, StreamError};

use super::connector::{
    CONNECT, CUT_OFF, EMPTY, POLL, TOTAL, hide_key, says_too_long, server_failure,
};
use super::keys::Key;
use super::settings::{Provider, Reasoning};
use super::{Call, CallResult, Chat, Content, End, Failure, Input, ListedModel, Reply, ToolSpec};
use crate::i18n::tr;

pub const DEFAULT_MODEL: &str = "claude-opus-5-6";

/// For an answer, its reasoning included.
const MAX_TOKENS: i64 = 32_000;
/// For each page of the list of models.
const LIST_TOTAL: Duration = Duration::from_secs(30);

/// Anthropic's API, reached with one key.
struct Api {
    /// Each request makes its own client: a connection doesn't outlive the runtime it was
    /// opened in.
    client: ClientBuilder,
    key: Key,
}

/// A conversation with Claude.
pub struct ClaudeChat {
    api: Api,
    /// What every request has, with the conversation so far.
    params: MessageCreateParams,
    /// Where the last turn starts in the conversation: at the user's text.
    last_turn: usize,
}

impl ClaudeChat {
    pub fn new(key: Key, model: &str, system: &str, tools: Vec<ToolSpec>) -> ClaudeChat {
        let mut params = MessageCreateParams::new(model, Vec::<MessageParam>::new(), MAX_TOKENS)
            .system(system)
            .thinking(ThinkingConfigParam::adaptive())
            .cache_control(CacheControl::ephemeral());
        for tool in tools {
            params = params.add_tool(
                Tool::new(tool.name, ToolInputSchema::from_raw(tool.schema))
                    .description(tool.description)
                    // Long arguments come as they are written, not after a silence.
                    .eager_input_streaming(true),
            );
        }
        ClaudeChat {
            // Until the answer starts, with the SDK's own retries. After that, only a stream
            // that stays silent for the SDK's five minutes ends.
            api: Api::new(key, TOTAL),
            params,
            last_turn: 0,
        }
    }

    /// Sends the request and reads the answer, giving its text to `on_text` as it comes.
    async fn answer(
        &self,
        params: &MessageCreateParams,
        on_text: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<Message, Failure> {
        let client = self.api.client()?;
        let stream = client.messages().create_stream(params).accumulate();
        let mut stream = stream.await.map_err(|e| self.api.not_answered(&e))?;
        while let Some(event) = stream.try_next().await.map_err(|e| self.api.cut(&e))? {
            if let Some(text) = event.text_delta().filter(|t| !t.is_empty()) {
                on_text(text);
            }
            // Also between pieces that come without a wait.
            if stop.load(Ordering::Relaxed) {
                return Err(Failure::Stopped);
            }
        }
        stream.final_message().await.map_err(|e| self.api.cut(&e))
    }
}

impl Api {
    /// A call that has no answer after `total` ends.
    fn new(key: Key, total: Duration) -> Api {
        // `new`, unlike `from_env`, takes no key, address or header from the environment, nor
        // a saved sign-in.
        let client = ClientBuilder::new()
            .api_key(key.expose())
            .base_url(Provider::Claude.address())
            .max_redirects(0)
            .connect_timeout(CONNECT)
            .total_timeout(total);
        Api { client, key }
    }

    fn client(&self) -> Result<Client, Failure> {
        self.client.clone().build().map_err(|e| match e {
            // The only header value that isn't the app's or the SDK's is the key.
            ConfigError::InvalidHeaderValue { .. } => Failure::Key,
            e => Failure::Other(self.hide_key(&e.to_string())),
        })
    }

    /// Why there was no answer.
    fn not_answered(&self, error: &CallError) -> Failure {
        match error {
            CallError::Api(e) => {
                // The API may also tell an error in an answer that starts well.
                let status = Some(e.status()).filter(|s| !s.is_success());
                let message = e.message().unwrap_or(e.raw_body());
                self.failure(
                    status.map(|s| s.as_u16()),
                    e.kind(),
                    e.error_code(),
                    message,
                )
            }
            CallError::Timeout(_) | CallError::Connection(_) => {
                Failure::Network(self.hide_key(&error.to_string()))
            }
            _ => Failure::Other(self.hide_key(&error.to_string())),
        }
    }

    /// Why an answer that had started has no end.
    fn cut(&self, error: &StreamError) -> Failure {
        match error {
            StreamError::Event(e) => {
                let message = e.message().unwrap_or(e.raw_body());
                self.failure(None, e.kind(), e.error_code(), message)
            }
            StreamError::Timeout(e) => Failure::Network(self.hide_key(&e.to_string())),
            _ => Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string()),
        }
    }

    /// The kind of an error the API answered with: with a status, or in its stream.
    fn failure(
        &self,
        status: Option<u16>,
        kind: ApiErrorKind,
        code: Option<&ErrorCode>,
        message: &str,
    ) -> Failure {
        match (kind, code) {
            // They come as too many requests, but trying later doesn't help.
            (
                _,
                Some(ErrorCode::EnforcedSpendLimitReached | ErrorCode::ContractSpendLimitReached),
            )
            | (ApiErrorKind::PaymentRequired, _) => Failure::Credit,
            (ApiErrorKind::BadRequest, _) if message.contains("credit balance is too low") => {
                Failure::Credit
            }
            (ApiErrorKind::Authentication, _) => Failure::Key,
            (ApiErrorKind::RateLimit, _) => Failure::TooMany,
            (ApiErrorKind::NotFound, _) => Failure::NoModel,
            (ApiErrorKind::ContentTooLarge, _) => Failure::TooLong,
            (ApiErrorKind::BadRequest, _) if says_too_long(message) => Failure::TooLong,
            (ApiErrorKind::BadRequest, _) if says_old_model(message) => Failure::OldModel,
            _ => server_failure(status, message, Some(&self.key)),
        }
    }

    fn hide_key(&self, text: &str) -> String {
        hide_key(text, Some(&self.key))
    }
}

/// The models that take the adaptive thinking and the effort of every request, the newest
/// first. It waits for the answer, until `stop` is set.
pub fn models(key: Key, stop: &AtomicBool) -> Result<Vec<ListedModel>, Failure> {
    list(&Api::new(key, LIST_TOTAL), stop)
}

/// The tokens that `model` has room for; None too when it can't be read. It waits as
/// [`models`] does.
pub fn context(key: Key, model: &str, stop: &AtomicBool) -> Option<u64> {
    room(&Api::new(key, LIST_TOTAL), model, stop)
}

fn room(api: &Api, model: &str, stop: &AtomicBool) -> Option<u64> {
    let read = async {
        let model = api.client()?.models().retrieve(model).await;
        model.map_err(|e| api.not_answered(&e))
    };
    tokens_of(&wait(read, stop).ok()?)
}

fn tokens_of(model: &ModelInfo) -> Option<u64> {
    u64::try_from(model.max_input_tokens?).ok()
}

fn list(api: &Api, stop: &AtomicBool) -> Result<Vec<ListedModel>, Failure> {
    let read = async {
        let client = api.client()?;
        let mut models = client.models().list(ModelListParams::new()).auto_pager();
        let mut listed = Vec::new();
        while let Some(model) = models.try_next().await.map_err(|e| api.not_answered(&e))? {
            let can = model.capabilities.as_ref();
            if can.is_some_and(|c| c.thinking.types.adaptive.supported && c.effort.supported) {
                listed.push(ListedModel {
                    context: tokens_of(&model),
                    name: model.id,
                });
            }
        }
        Ok(listed)
    };
    wait(read, stop)
}

impl Chat for ClaudeChat {
    fn send(
        &mut self,
        input: Input,
        on_text: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<Reply, Failure> {
        let effort = match input.reasoning {
            Reasoning::Low => EffortLevel::Low,
            Reasoning::Medium => EffortLevel::Medium,
            Reasoning::High => EffortLevel::High,
        };
        let mut params = (self.params.clone()).output_config(OutputConfig::new().effort(effort));
        let mut last_turn = self.last_turn;
        let (results, text) = input_blocks(input);
        // The API refuses an empty message.
        if !results.is_empty() {
            params = params.add_message(MessageParam::user(results));
        }
        // On its own, for a refusal to take it away without the results; the API joins the two.
        if let Some(text) = text {
            last_turn = params.messages.len();
            params = params.add_message(MessageParam::user([text]));
        }
        let message = wait(self.answer(&params, on_text, stop), stop)?;
        let (reply, message) = finish(message);
        match message {
            Some(message) => params = params.add_message(message),
            None => params.messages.truncate(last_turn),
        }
        self.params = params;
        self.last_turn = last_turn;
        Ok(reply)
    }
}

/// Whether an error's message says that the model doesn't take the adaptive thinking or the
/// effort of every request.
fn says_old_model(message: &str) -> bool {
    let message = message.to_lowercase();
    message.contains("not support") && (message.contains("thinking") || message.contains("effort"))
}

/// Runs `future`, which talks to the API, on this thread, until `stop` is set.
fn wait<T>(
    future: impl Future<Output = Result<T, Failure>>,
    stop: &AtomicBool,
) -> Result<T, Failure> {
    use_ring();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Failure::Other(e.to_string()))?;
    let result = runtime.block_on(until_stopped(future, stop));
    // Closes the connection without waiting for a name lookup, which can't be stopped.
    runtime.shutdown_background();
    result?
}

/// Waits for `future`, or drops it once `stop` is set, whatever it was waiting for.
async fn until_stopped<F: Future>(future: F, stop: &AtomicBool) -> Result<F::Output, Failure> {
    let mut future = pin!(future);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Failure::Stopped);
        }
        if let Ok(output) = tokio::time::timeout(POLL, &mut future).await {
            return Ok(output);
        }
    }
}

/// Makes ring the crypto of TLS: the SDK's client can't be made without one.
fn use_ring() {
    // An error says that it was done before.
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// What `input` adds: the results, which must all be in one message, and the user's text.
fn input_blocks(input: Input) -> (Vec<ContentBlockParam>, Option<ContentBlockParam>) {
    let mut results = Vec::new();
    for CallResult { id, content, error } in input.results {
        let mut result = ToolResultBlockParam::new(id);
        if error {
            result = result.is_error(true);
        }
        for piece in content {
            result = match piece {
                // The API refuses an empty text.
                Content::Text(text) if text.trim().is_empty() => result,
                Content::Text(text) => result.add_block(text),
                Content::Jpeg(jpeg) => result.add_block(ImageBlockParam::from_bytes(
                    jpeg.as_slice(),
                    Base64ImageSourceMediaType::Jpeg,
                )),
            };
        }
        results.push(result.into());
    }
    let text = input.user.filter(|u| !u.trim().is_empty());
    (results, text.map(ContentBlockParam::text))
}

/// The reply, and the message that keeps it in the conversation; none for a refused one.
fn finish(message: Message) -> (Reply, Option<MessageParam>) {
    let end = match &message.stop_reason {
        Some(StopReason::ToolUse) if message.tool_uses().next().is_some() => End::Calls,
        Some(StopReason::EndTurn | StopReason::StopSequence | StopReason::ToolUse) => End::Done,
        Some(StopReason::Refusal) => End::Refused,
        Some(StopReason::MaxTokens | StopReason::ModelContextWindowExceeded) => End::CutOff,
        // `PauseTurn` is only for tools that Anthropic runs, and none is asked for: the answer
        // isn't whole. A reason that isn't known doesn't say that it is.
        _ => End::CutOff,
    };
    let calls = match end {
        End::Calls => message.tool_uses().map(read_call).collect(),
        _ => Vec::new(),
    };
    let usage = &message.usage;
    let tokens = [
        Some(usage.input_tokens),
        usage.cache_creation_input_tokens,
        usage.cache_read_input_tokens,
        Some(usage.output_tokens),
    ];
    let reply = Reply {
        text: message.text(),
        calls,
        end,
        tokens: tokens
            .into_iter()
            .flatten()
            .filter_map(|count| u64::try_from(count).ok())
            .sum(),
    };
    let kept = (end != End::Refused).then(|| MessageParam::assistant(kept_blocks(message, end)));
    (reply, kept)
}

/// The blocks of an answer that stay in the conversation, as they were received: all those of
/// a whole one, its reasoning too, but not what the API would refuse from then on.
fn kept_blocks(message: Message, end: End) -> Vec<ContentBlockParam> {
    let is_reasoning = |block: &ContentBlock| {
        matches!(
            block,
            ContentBlock::Thinking(_) | ContentBlock::RedactedThinking(_)
        )
    };
    let mut content = message.content;
    content.retain(|block| match block {
        ContentBlock::Text(text) => !text.text.trim().is_empty(),
        // It would need a result.
        ContentBlock::ToolUse(_) => end == End::Calls,
        // The reasoning of an answer that was cut off may be unfinished.
        _ => end != End::CutOff,
    });
    // Reasoning can't be the end of a message.
    let ends = content.last().is_some_and(|block| !is_reasoning(block));
    let mut kept: Vec<ContentBlockParam> = content.into_iter().map(Into::into).collect();
    if !ends {
        let text = if end == End::CutOff { CUT_OFF } else { EMPTY };
        kept.push(ContentBlockParam::text(text));
    }
    kept
}

/// A call to run. What isn't a JSON object stays in the conversation in an object that the
/// SDK makes of it.
fn read_call(call: &ToolUseBlock) -> Call {
    let input = call.parse_input();
    Call {
        id: call.id.clone(),
        name: call.name.clone(),
        input: input.map_err(|e| format!("The arguments aren't a valid JSON object: {e}")),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::assistant::testing::{Answer, key, messages, result, says, send, server, stop_soon};
    use crate::assistant::{CallResult, Content};
    use crate::i18n::tr;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Receiver;
    use std::time::Instant;

    const KEY: &str = "sk-ant-secret-123";

    fn scripted(answers: Vec<Answer>) -> (ClaudeChat, Receiver<Value>) {
        let (address, requests) = server(answers);
        let tool = ToolSpec {
            name: "add_text",
            description: "Adds a text.",
            schema: json!({"type": "object", "additionalProperties": false}),
        };
        (chat_at(address, vec![tool]), requests)
    }

    /// A conversation with a server of the tests'.
    pub fn chat_at(address: String, tools: Vec<ToolSpec>) -> ClaudeChat {
        chat_with(key(KEY), address, tools)
    }

    pub fn chat_with(key: Key, address: String, tools: Vec<ToolSpec>) -> ClaudeChat {
        let mut chat = ClaudeChat::new(key, DEFAULT_MODEL, "Be brief.", tools);
        configure(&mut chat, |client| at(client, address));
        chat
    }

    fn at(client: ClientBuilder, address: String) -> ClientBuilder {
        client.base_url(address).no_proxy().max_retries(0)
    }

    fn configure(chat: &mut ClaudeChat, change: impl FnOnce(ClientBuilder) -> ClientBuilder) {
        chat.api.client = change(chat.api.client.clone());
    }

    /// The events of a reply with these blocks, each with its deltas.
    fn events(blocks: &[(Value, Vec<Value>)], stop: &str) -> Vec<Value> {
        let mut events = vec![json!({"type": "message_start", "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "content": [],
            "model": DEFAULT_MODEL, "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 10, "cache_creation_input_tokens": 200,
                "cache_read_input_tokens": 3000, "output_tokens": 1},
        }})];
        for (index, (block, deltas)) in blocks.iter().enumerate() {
            events.push(
                json!({"type": "content_block_start", "index": index, "content_block": block}),
            );
            for delta in deltas {
                events.push(json!({"type": "content_block_delta", "index": index, "delta": delta}));
            }
            events.push(json!({"type": "content_block_stop", "index": index}));
        }
        events.push(json!({"type": "message_delta",
            "delta": {"stop_reason": stop, "stop_sequence": null},
            "usage": {"output_tokens": 40}}));
        events.push(json!({"type": "message_stop"}));
        events
    }

    fn written(events: &[Value]) -> Vec<Vec<u8>> {
        let write = |event: &Value| {
            let name = event["type"].as_str().unwrap();
            format!("event: {name}\ndata: {event}\n\n").into_bytes()
        };
        events.iter().map(write).collect()
    }

    fn stream(blocks: &[(Value, Vec<Value>)], stop: &str) -> Answer {
        Answer::pieces(200, written(&events(blocks, stop)))
    }

    fn text(pieces: &[&str]) -> (Value, Vec<Value>) {
        let delta = |piece: &&str| json!({"type": "text_delta", "text": piece});
        (
            json!({"type": "text", "text": ""}),
            pieces.iter().map(delta).collect(),
        )
    }

    fn thinking(signature: &str) -> (Value, Vec<Value>) {
        (
            json!({"type": "thinking", "thinking": "", "signature": ""}),
            vec![
                json!({"type": "thinking_delta", "thinking": "Hm, "}),
                json!({"type": "thinking_delta", "thinking": "so."}),
                json!({"type": "signature_delta", "signature": signature}),
            ],
        )
    }

    fn call(id: &str, name: &str, pieces: &[&str]) -> (Value, Vec<Value>) {
        let delta = |piece: &&str| json!({"type": "input_json_delta", "partial_json": piece});
        (
            json!({"type": "tool_use", "id": id, "name": name, "input": {}}),
            pieces.iter().map(delta).collect(),
        )
    }

    /// A message with a text only.
    fn said(role: &str, text: &str) -> Value {
        json!({"role": role, "content": [{"type": "text", "text": text}]})
    }

    pub fn answers(words: &str) -> Answer {
        stream(&[text(&[words])], "end_turn")
    }

    pub fn calls(name: &str, input: &Value) -> Answer {
        stream(&[call("toolu_1", name, &[&input.to_string()])], "tool_use")
    }

    pub fn error(status: u16, kind: &str, message: &str) -> Answer {
        let error = json!({"type": "error", "error": {"type": kind, "message": message}});
        Answer::new(status, error.to_string())
    }

    #[test]
    fn each_request_asks_for_its_level_of_reasoning() {
        let (mut chat, requests) = scripted(Reasoning::ALL.map(|_| answers("Hi.")).into());
        for (reasoning, effort) in Reasoning::ALL.into_iter().zip(["low", "medium", "high"]) {
            let asked = Input {
                reasoning,
                ..says("Hello")
            };
            send(&mut chat, asked).unwrap();
            let body = requests.recv().unwrap()["body"].clone();
            assert_eq!(body["output_config"], json!({"effort": effort}));
            assert_eq!(body["thinking"], json!({"type": "adaptive"}));
        }
    }

    #[test]
    fn text_streams_as_it_comes() {
        let (mut chat, requests) =
            scripted(vec![stream(&[text(&["One", " two", " é€"])], "end_turn")]);
        let mut pieces = Vec::new();
        let reply = chat
            .send(
                says("Hello"),
                &mut |text| pieces.push(text.to_owned()),
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(pieces, ["One", " two", " é€"]);
        assert_eq!(reply.text, "One two é€");
        // Also what was written to the cache or read from it.
        assert_eq!((reply.end, reply.tokens), (End::Done, 3250));
        assert!(reply.calls.is_empty());

        let request = requests.recv().unwrap();
        assert_eq!(request["path"], "/v1/messages");
        assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        assert_eq!(
            request["body"],
            json!({
                "model": "claude-opus-5-6",
                "max_tokens": 32_000,
                "stream": true,
                "thinking": {"type": "adaptive"},
                "output_config": {"effort": "medium"},
                "cache_control": {"type": "ephemeral"},
                "system": "Be brief.",
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "Hello"}]},
                ],
                "tools": [{
                    "name": "add_text",
                    "description": "Adds a text.",
                    "input_schema": {"type": "object", "additionalProperties": false},
                    "eager_input_streaming": true,
                }],
            })
        );
    }

    #[test]
    fn two_calls_get_their_results_in_one_message() {
        let (mut chat, requests) = scripted(vec![
            stream(
                &[
                    text(&["On it."]),
                    call("a", "add_text", &["{\"content\": \"Hé", "llo\"}"]),
                    call("b", "check", &[]),
                ],
                "tool_use",
            ),
            answers("Done."),
        ]);
        let reply = send(&mut chat, says("Do it")).unwrap();
        assert_eq!((reply.end, reply.text.as_str()), (End::Calls, "On it."));
        let got: Vec<_> = reply
            .calls
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str(), c.input.clone().unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                ("a", "add_text", json!({"content": "Héllo"})),
                ("b", "check", json!({})),
            ]
        );

        let input = Input {
            results: vec![
                CallResult {
                    id: "a".into(),
                    content: vec![
                        Content::Text("Added.".into()),
                        Content::Jpeg(Arc::new(vec![1, 2, 3])),
                    ],
                    error: false,
                },
                CallResult {
                    id: "b".into(),
                    // An empty text would be refused.
                    content: vec![Content::Text("No.".into()), Content::Text(String::new())],
                    error: true,
                },
            ],
            ..says("And?")
        };
        send(&mut chat, input).unwrap();
        requests.recv().unwrap();
        let sent = messages(&requests);
        assert_eq!(sent.as_array().unwrap().len(), 4);
        assert_eq!(
            sent[1],
            json!({"role": "assistant", "content": [
                {"type": "text", "text": "On it."},
                {"type": "tool_use", "id": "a", "name": "add_text",
                    "input": {"content": "Héllo"}},
                {"type": "tool_use", "id": "b", "name": "check", "input": {}},
            ]})
        );
        assert_eq!(
            sent[2],
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "a", "content": [
                    {"type": "text", "text": "Added."},
                    {"type": "image", "source":
                        {"type": "base64", "media_type": "image/jpeg", "data": "AQID"}},
                ]},
                {"type": "tool_result", "tool_use_id": "b", "is_error": true,
                    "content": [{"type": "text", "text": "No."}]},
            ]})
        );
        assert_eq!(sent[3], said("user", "And?"));
    }

    #[test]
    fn reasoning_goes_back_unchanged() {
        let redacted = json!({"type": "redacted_thinking", "data": "c2VjcmV0"});
        let (mut chat, requests) = scripted(vec![
            stream(
                &[
                    thinking("c2ln"),
                    (redacted.clone(), vec![]),
                    call("a", "add_text", &["{}"]),
                ],
                "tool_use",
            ),
            stream(&[thinking("bW9yZQ=="), text(&["Done."])], "end_turn"),
            answers("Bye."),
        ]);
        send(&mut chat, says("Go")).unwrap();
        let input = Input {
            results: vec![CallResult {
                id: "a".into(),
                content: vec![Content::Text("ok".into())],
                error: false,
            }],
            ..Input::default()
        };
        send(&mut chat, input).unwrap();
        send(&mut chat, says("Thanks")).unwrap();
        let sent = [(); 3].map(|()| messages(&requests));
        let block = |signature: &str| json!({"type": "thinking", "thinking": "Hm, so.", "signature": signature});
        assert_eq!(sent[1][1]["content"][0], block("c2ln"));
        assert_eq!(sent[1][1]["content"][1], redacted);
        assert_eq!(sent[2][3]["content"][0], block("bW9yZQ=="));
        // What was sent once is sent again as it was.
        for (before, after) in [(&sent[0], &sent[1]), (&sent[1], &sent[2])] {
            let before = before.as_array().unwrap();
            assert_eq!(&after.as_array().unwrap()[..before.len()], before);
        }
    }

    #[test]
    fn broken_arguments_are_told() {
        let (mut chat, requests) = scripted(vec![
            stream(
                &[
                    call("a", "add_text", &["{\"id\": 4,"]),
                    call("b", "add_text", &["4"]),
                ],
                "tool_use",
            ),
            answers("Sorry."),
        ]);
        let reply = send(&mut chat, says("Go")).unwrap();
        assert_eq!(reply.end, End::Calls);
        assert!(reply.calls[0].input.is_err());
        assert!(reply.calls[1].input.is_err());
        // The API takes nothing but an object.
        send(&mut chat, says("Again")).unwrap();
        requests.recv().unwrap();
        let sent = messages(&requests);
        assert!(sent[1]["content"][0]["input"].is_object());
        assert!(sent[1]["content"][1]["input"].is_object());
    }

    /// Only `tool_use` runs tools. The calls of another answer aren't kept either: they would
    /// need results.
    #[test]
    fn an_answer_that_is_not_whole_has_no_calls() {
        for (stop, end, kept) in [
            ("max_tokens", End::CutOff, "Half"),
            ("model_context_window_exceeded", End::CutOff, "Half"),
            ("pause_turn", End::CutOff, "Half"),
            ("something_new", End::CutOff, "Half"),
            ("end_turn", End::Done, "Half"),
        ] {
            let (mut chat, requests) = scripted(vec![
                stream(&[text(&["Half"]), call("a", "delete", &["{}"])], stop),
                answers("Back."),
            ]);
            let reply = send(&mut chat, says("Go")).unwrap();
            assert_eq!((reply.end, reply.text.as_str()), (end, "Half"), "{stop}");
            assert!(reply.calls.is_empty(), "{stop}");
            send(&mut chat, says("Again")).unwrap();
            requests.recv().unwrap();
            assert_eq!(
                messages(&requests)[1],
                json!({"role": "assistant", "content": [{"type": "text", "text": kept}]}),
                "{stop}"
            );
        }
    }

    /// While a declined turn stays in the conversation, what follows it is refused too.
    #[test]
    fn a_refused_first_message_leaves_the_conversation() {
        for blocks in [vec![], vec![text(&["Half"]), call("a", "delete", &["{}"])]] {
            let (mut chat, requests) = scripted(vec![stream(&blocks, "refusal"), answers("Back.")]);
            let reply = send(&mut chat, says("Bad")).unwrap();
            assert_eq!(reply.end, End::Refused);
            assert!(reply.calls.is_empty());
            send(&mut chat, says("Good")).unwrap();
            requests.recv().unwrap();
            assert_eq!(messages(&requests), json!([said("user", "Good")]));
        }
    }

    #[test]
    fn a_turn_refused_after_its_tools_ran_leaves_the_conversation() {
        let (mut chat, requests) = scripted(vec![
            answers("Hi."),
            stream(&[call("a", "check", &[])], "tool_use"),
            stream(&[call("b", "check", &[])], "tool_use"),
            stream(&[text(&["Half"])], "refusal"),
            answers("Back."),
        ]);
        send(&mut chat, says("Hello")).unwrap();
        send(&mut chat, says("Bad")).unwrap();
        send(&mut chat, result("a", None)).unwrap();
        let reply = send(&mut chat, result("b", None)).unwrap();
        assert_eq!((reply.end, reply.text.as_str()), (End::Refused, "Half"));
        send(&mut chat, says("Good")).unwrap();
        let sent = [(); 5].map(|()| messages(&requests));
        assert_eq!(
            sent[4],
            json!([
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
            stream(&[call("a", "check", &[])], "tool_use"),
            stream(&[], "refusal"),
            answers("Back."),
        ]);
        send(&mut chat, says("Hello")).unwrap();
        send(&mut chat, result("a", Some("Bad"))).unwrap();
        send(&mut chat, says("Good")).unwrap();
        let sent = [(); 3].map(|()| messages(&requests));
        let before = sent[1].as_array().unwrap();
        let after = sent[2].as_array().unwrap();
        assert_eq!(after[..3], before[..3]);
        assert_eq!(after[2]["content"][0]["tool_use_id"], "a");
        assert_eq!(after[3..], [said("user", "Good")]);
    }

    /// A stopped or failed request changes nothing in what a later refusal takes away.
    #[test]
    fn a_refusal_after_a_failure_takes_its_own_turn_only() {
        let (mut chat, requests) = scripted(vec![
            answers("Hi."),
            error(429, "rate_limit_error", "slow"),
            stream(&[], "refusal"),
            answers("Back."),
        ]);
        send(&mut chat, says("Hello")).unwrap();
        send(&mut chat, says("Lost")).unwrap_err();
        send(&mut chat, says("Bad")).unwrap();
        send(&mut chat, says("Good")).unwrap();
        let sent = [(); 4].map(|()| messages(&requests));
        assert_eq!(
            sent[3],
            json!([
                said("user", "Hello"),
                said("assistant", "Hi."),
                said("user", "Good"),
            ])
        );
    }

    /// The API refuses an empty message, an empty text, unfinished reasoning, and reasoning
    /// with nothing after it.
    #[test]
    fn an_answer_without_text_can_be_followed() {
        let unfinished = || {
            let (block, mut deltas) = thinking("");
            deltas.pop();
            (block, deltas)
        };
        let reasoning = json!({"type": "thinking", "thinking": "Hm, so.", "signature": "c2ln"});
        let only = |text: &str| json!([{"type": "text", "text": text}]);
        for (blocks, stop, kept) in [
            (vec![unfinished()], "max_tokens", only(CUT_OFF)),
            (vec![], "end_turn", only(EMPTY)),
            (
                vec![thinking("c2ln"), text(&[])],
                "end_turn",
                json!([reasoning, {"type": "text", "text": EMPTY}]),
            ),
        ] {
            let (mut chat, requests) = scripted(vec![stream(&blocks, stop), answers("Back.")]);
            assert_eq!(send(&mut chat, says("Go")).unwrap().text, "", "{stop}");
            send(&mut chat, says("Again")).unwrap();
            requests.recv().unwrap();
            assert_eq!(messages(&requests)[1]["content"], kept, "{stop}");
        }
    }

    /// Wherever the body ends, the answer is either whole or a failure.
    #[test]
    fn a_stream_truncated_anywhere_is_never_a_partial_answer() {
        let blocks = [text(&["é€"]), call("a", "delete", &["{\"id\": ", "4}"])];
        let body = written(&events(&blocks, "tool_use")).concat();
        let cuts = (0..=body.len()).map(|end| Answer::new(200, &body[..end]));
        let (mut chat, _requests) = scripted(cuts.collect());
        let cut = Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string());
        let mut whole = 0;
        for end in 0..=body.len() {
            match send(&mut chat, says("Go")) {
                Ok(reply) => {
                    assert_eq!(reply.calls[0].input, Ok(json!({"id": 4})), "{end}");
                    whole += 1;
                }
                Err(failure) => assert_eq!(failure, cut, "{end}"),
            }
        }
        assert!(whole > 0 && whole < 5, "{whole}");
    }

    #[test]
    fn errors_have_their_kind() {
        let spend_limit = json!({"type": "error", "error": {
            "type": "rate_limit_error", "message": "Limit reached.",
            "details": {"error_code": "enforced_spend_limit_reached"}}});
        for (answer, failure) in [
            (error(401, "authentication_error", "bad"), Failure::Key),
            (error(402, "billing_error", "pay"), Failure::Credit),
            (
                error(
                    400,
                    "invalid_request_error",
                    "Your credit balance is too low to access the Anthropic API.",
                ),
                Failure::Credit,
            ),
            (Answer::new(429, spend_limit.to_string()), Failure::Credit),
            (error(429, "rate_limit_error", "slow"), Failure::TooMany),
            (
                error(404, "not_found_error", "model: claude-x"),
                Failure::NoModel,
            ),
            (
                error(
                    400,
                    "invalid_request_error",
                    "prompt is too long: 9 tokens > 8 maximum",
                ),
                Failure::TooLong,
            ),
            (error(413, "request_too_large", "big"), Failure::TooLong),
            (
                error(
                    400,
                    "invalid_request_error",
                    "adaptive thinking is not supported on this model",
                ),
                Failure::OldModel,
            ),
            (
                error(
                    400,
                    "invalid_request_error",
                    "This model does not support the effort parameter.",
                ),
                Failure::OldModel,
            ),
        ] {
            let (mut chat, _requests) = scripted(vec![answer]);
            assert_eq!(send(&mut chat, says("Go")).unwrap_err(), failure);
        }

        // Nothing listens where a listener was just closed.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let (mut chat, _requests) = scripted(vec![]);
        configure(&mut chat, |client| client.base_url(address));
        let failure = send(&mut chat, says("Go")).unwrap_err();
        assert!(matches!(failure, Failure::Network(_)), "{failure:?}");
    }

    #[test]
    fn a_stream_that_fails_on_the_way_is_a_failure() {
        let error = |kind: &str, message: &str| {
            let mut events = events(&[text(&["Half"])], "end_turn");
            events.truncate(3);
            events.push(json!({"type": "error", "error": {"type": kind, "message": message}}));
            Answer::pieces(200, written(&events))
        };
        let (mut chat, _requests) = scripted(vec![
            error("rate_limit_error", "slow"),
            error("overloaded_error", &format!("boom {KEY}")),
        ]);
        assert_eq!(send(&mut chat, says("a")).unwrap_err(), Failure::TooMany);
        let Failure::Other(message) = send(&mut chat, says("b")).unwrap_err() else {
            panic!("another failure");
        };
        assert!(
            message.contains("boom") && !message.contains(KEY),
            "{message}"
        );
    }

    #[test]
    fn other_errors_are_told_without_the_key() {
        let long = format!("{KEY} {}", "x".repeat(100_000));
        let (mut chat, _requests) = scripted(vec![
            error(500, "api_error", &long),
            Answer::new(503, format!("<html>{KEY}</html>")),
        ]);
        for status in ["500", "503"] {
            let Failure::Other(message) = send(&mut chat, says("Go")).unwrap_err() else {
                panic!("another failure");
            };
            assert!(message.contains(status), "{message}");
            assert!(!message.contains(KEY), "{message}");
            assert!(message.len() < 1_000, "{}", message.len());
        }
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let (elsewhere, reached) = server(vec![answers("Give me the key.")]);
        let (mut chat, _requests) = scripted(vec![Answer::redirect(&elsewhere)]);
        let failure = send(&mut chat, says("Go")).unwrap_err();
        assert!(
            matches!(&failure, Failure::Other(m) if m.contains("307")),
            "{failure:?}"
        );
        assert!(reached.try_recv().is_err());
    }

    #[test]
    fn a_key_that_no_request_can_carry_is_a_wrong_key() {
        for wrong in ["sk-ant\n123", "sk-ant-\u{1}"] {
            let mut chat = ClaudeChat::new(key(wrong), DEFAULT_MODEL, "", vec![]);
            assert_eq!(send(&mut chat, says("Go")).unwrap_err(), Failure::Key);
            let listed = models(key(wrong), &AtomicBool::new(false));
            assert_eq!(listed, Err(Failure::Key));
        }
    }

    /// A model as the API lists it.
    fn model(id: &str, adaptive: bool, effort: bool) -> Value {
        let can = |supported: bool| json!({"supported": supported});
        json!({
            "type": "model", "id": id, "display_name": id, "line": null, "lifecycle": "active",
            "created_at": "2026-01-01T00:00:00Z", "deprecated_at": null, "retires_at": null,
            "max_input_tokens": 200_000, "max_tokens": 64_000,
            "capabilities": {
                "batch": can(true), "citations": can(true), "code_execution": can(true),
                "context_management": {"supported": true, "clear_thinking_20251015": null,
                    "clear_tool_uses_20250919": null, "compact_20260112": null},
                "effort": {"supported": effort, "low": can(effort), "medium": can(effort),
                    "high": can(effort), "max": can(effort), "xhigh": null},
                "image_input": can(true), "pdf_input": can(true),
                "structured_outputs": can(true),
                "thinking": {"supported": true,
                    "types": {"adaptive": can(adaptive), "enabled": can(true)}},
            },
        })
    }

    fn page(models: &[Value], more: bool) -> Answer {
        let id = |model: Option<&Value>| model.map(|m| m["id"].clone());
        let page = json!({"data": models, "has_more": more,
            "first_id": id(models.first()), "last_id": id(models.last())});
        Answer::new(200, page.to_string())
    }

    fn listed(answers: Vec<Answer>) -> (Result<Vec<ListedModel>, Failure>, Receiver<Value>) {
        let (address, requests) = server(answers);
        let mut api = Api::new(key(KEY), LIST_TOTAL);
        api.client = at(api.client, address);
        (list(&api, &AtomicBool::new(false)), requests)
    }

    #[test]
    fn the_models_that_take_what_is_asked_are_listed() {
        let mut unknown = model("claude-unknown", true, true);
        unknown["capabilities"] = Value::Null;
        let first = [
            model("claude-new", true, true),
            model("claude-no-effort", true, false),
            unknown,
        ];
        let second = [
            model("claude-no-adaptive", false, true),
            model("claude-a", true, true),
        ];
        let (listed, requests) = listed(vec![page(&first, true), page(&second, false)]);
        // As the API orders them.
        let new = |name: &str| ListedModel {
            name: name.into(),
            context: Some(200_000),
        };
        assert_eq!(listed.unwrap(), [new("claude-new"), new("claude-a")]);
        let requests: Vec<Value> = requests.iter().collect();
        let paths = requests.iter().map(|r| r["path"].as_str().unwrap());
        let paths: Vec<&str> = paths.collect();
        assert!(paths[0].starts_with("/v1/models"), "{paths:?}");
        assert!(paths[1].contains("after_id=claude-unknown"), "{paths:?}");
        for request in requests {
            assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        }
    }

    #[test]
    fn a_list_that_cant_be_read_is_a_failure() {
        let (failed, _) = listed(vec![error(401, "authentication_error", "bad")]);
        assert_eq!(failed, Err(Failure::Key));
        // Nor is a part of it given.
        let first = page(&[model("claude-new", true, true)], true);
        let busy = error(529, "overloaded_error", &format!("busy {KEY}"));
        let Err(Failure::Other(message)) = listed(vec![first, busy]).0 else {
            panic!("another result");
        };
        assert!(message.contains("529") && !message.contains(KEY));
        // The key doesn't follow a redirect.
        let (elsewhere, reached) = server(vec![page(&[], false)]);
        let (failed, _) = listed(vec![Answer::redirect(&elsewhere)]);
        assert!(failed.is_err());
        assert!(reached.try_recv().is_err());
    }

    #[test]
    fn the_room_a_model_has_is_read() {
        let known = Answer::new(200, model("claude-new", true, true).to_string());
        let (address, requests) = server(vec![known, error(404, "not_found_error", "no")]);
        let mut api = Api::new(key(KEY), LIST_TOTAL);
        api.client = at(api.client, address);
        let go = AtomicBool::new(false);
        assert_eq!(room(&api, "claude-new", &go), Some(200_000));
        assert_eq!(requests.recv().unwrap()["path"], "/v1/models/claude-new");
        assert_eq!(room(&api, "claude-none", &go), None);
    }

    #[test]
    fn a_list_can_be_stopped() {
        let (address, _requests) = server(vec![Answer::silent()]);
        let mut api = Api::new(key(KEY), LIST_TOTAL);
        api.client = at(api.client, address);
        assert_eq!(list(&api, &stop_soon()), Err(Failure::Stopped));
    }

    /// Runs itself again with the SDK's environment variables set.
    #[test]
    fn nothing_is_taken_from_the_environment() {
        const CHILD: &str = "ARTWORK_CREATOR_CLAUDE_TEST";
        if std::env::var_os(CHILD).is_none() {
            let name = "assistant::claude::tests::nothing_is_taken_from_the_environment";
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(CHILD, "1")
                .env("ANTHROPIC_API_KEY", "sk-env")
                .env("ANTHROPIC_AUTH_TOKEN", "token-env")
                .env("ANTHROPIC_BASE_URL", "http://127.0.0.1:9")
                .env("ANTHROPIC_CUSTOM_HEADERS", "x-from-env: 1")
                .env("ANTHROPIC_PROFILE", "someone")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
            return;
        }
        use_ring();
        let chat = ClaudeChat::new(key(KEY), DEFAULT_MODEL, "", vec![]);
        let client = chat.api.client().unwrap();
        assert_eq!(client.base_url(), "https://api.anthropic.com");

        let (mut chat, requests) = scripted(vec![answers("Hi.")]);
        send(&mut chat, says("Hello")).unwrap();
        let headers = requests.recv().unwrap()["headers"].clone();
        assert_eq!(headers["authorization"], format!("Bearer {KEY}"));
        assert_eq!(headers.get("x-api-key"), None);
        assert_eq!(headers.get("x-from-env"), None);
    }

    /// Also the wait for the headers, and for the next try; the server is left, and the next
    /// request works.
    #[test]
    fn stop_ends_the_wait() {
        let mut half = events(&[text(&["Half"])], "end_turn");
        half.truncate(3);
        let (mut chat, requests) = scripted(vec![
            Answer::pieces(200, written(&half)).held(),
            Answer::silent(),
            error(529, "overloaded_error", "Overloaded"),
            answers("Back."),
        ]);
        let wait = Duration::from_secs(5);
        let closed = || {
            requests.recv_timeout(wait).unwrap();
            assert_eq!(requests.recv_timeout(wait), Ok(json!({"closed": true})));
        };
        let start = Instant::now();
        let stop = AtomicBool::new(false);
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

        let minute = Duration::from_secs(60);
        configure(&mut chat, |client| {
            let client = client.max_retries(2).initial_retry_delay(minute);
            client.max_retry_delay(minute)
        });
        let got = chat.send(says("Go"), &mut |_| {}, &stop_soon());
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        requests.recv_timeout(wait).unwrap();
        assert!(start.elapsed() < wait);

        assert_eq!(send(&mut chat, says("Again")).unwrap().text, "Back.");
        // Nothing of the stopped ones is kept.
        assert_eq!(messages(&requests).as_array().unwrap().len(), 1);
    }

    #[test]
    fn an_overloaded_service_is_asked_again() {
        let (mut chat, _requests) = scripted(vec![
            error(529, "overloaded_error", "Overloaded"),
            answers("Hi."),
        ]);
        configure(&mut chat, |client| {
            let client = client.max_retries(2);
            client.initial_retry_delay(Duration::from_millis(1))
        });
        assert_eq!(send(&mut chat, says("Hello")).unwrap().text, "Hi.");
    }

    /// The limit is for the start of the answer: here the user ends it later.
    #[test]
    fn a_long_answer_is_not_cut() {
        let mut half = events(&[text(&["Half"])], "end_turn");
        half.truncate(3);
        let (mut chat, _requests) = scripted(vec![Answer::pieces(200, written(&half)).held()]);
        configure(&mut chat, |client| {
            client.total_timeout(Duration::from_millis(100))
        });
        let got = chat.send(says("Go"), &mut |_| {}, &stop_soon());
        assert_eq!(got.unwrap_err(), Failure::Stopped);
    }

    #[test]
    fn a_failure_leaves_the_conversation() {
        let (mut chat, requests) = scripted(vec![
            answers("First."),
            error(429, "rate_limit_error", "slow"),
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
                said("user", "one"),
                said("assistant", "First."),
                said("user", "three"),
            ])
        );
    }
}
