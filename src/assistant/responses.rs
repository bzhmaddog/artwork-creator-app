//! The connector for OpenAI, through its Responses API: its recent models use tools only there.
//! Nothing of the conversation is stored there for it: each request holds it all.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use serde_json::{Value, json};

use super::connector::{CUT_OFF, EMPTY};
use super::keys::Key;
use super::openai::{Connection, Streamed, read_arguments};
use super::settings::Reasoning;
use super::{Call, CallResult, Chat, Content, End, Failure, Input, Reply, ToolSpec};

/// The codes of the errors that say that a policy blocked the request.
const BLOCKED: [&str; 4] = [
    "bio_policy",
    "cyber_policy",
    "image_content_policy_violation",
    "misalignment_policy_violation",
];

/// A conversation with a model of OpenAI's.
pub struct ResponsesChat {
    connection: Connection,
    model: String,
    tools: Vec<Value>,
    /// The conversation so far, the instructions first: what was sent, and the answers' items as
    /// they were received.
    items: Vec<Value>,
    /// Where the last turn starts in the conversation: at the user's text.
    last_turn: usize,
}

impl ResponsesChat {
    pub fn new(
        address: &str,
        key: Option<Key>,
        model: &str,
        system: &str,
        tools: Vec<ToolSpec>,
    ) -> ResponsesChat {
        let tools = tools.into_iter().map(|tool| {
            json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.schema,
                // Left out, the server rewrites the schemas; the tools check what they get.
                "strict": false,
            })
        });
        ResponsesChat {
            connection: Connection::new(address, key),
            model: model.to_owned(),
            tools: tools.collect(),
            // Not in the request's `instructions`: the latest models put these at the end, where
            // they are billed in full each time.
            items: vec![json!({"role": "developer", "content": system})],
            last_turn: 1,
        }
    }
}

/// The levels of reasoning that an OpenAI model can be asked for, the least first, going by the
/// models' pages of its documentation. None for a model that doesn't reason, whose requests
/// with a level fail, and for one whose name doesn't tell.
pub fn levels(model: &str) -> &'static [Reasoning] {
    let name = model.trim().to_lowercase();
    // One of the user's own is named after its base: `ft:gpt-4o:maker::id`.
    let name = name.strip_prefix("ft:").unwrap_or(&name);
    let name = name.split(':').next().unwrap_or_default();
    let version = |family: &str| -> Option<u32> {
        let rest = name.strip_prefix(family)?;
        let end = rest.find(|c: char| !c.is_ascii_digit());
        rest[..end.unwrap_or(rest.len())].parse().ok()
    };
    // All the GPT since the fifth, so that a new one works, and the o series.
    let reasons = version("gpt-").is_some_and(|v| v >= 5) || version("o").is_some();
    let is_a = |kind: &str| name.split('-').any(|word| word == kind);
    // ChatGPT's own, as `gpt-5-chat-latest`, are the instant ones.
    if !reasons || is_a("chat") {
        &[]
    } else if name == "gpt-5-pro" || name.starts_with("gpt-5-pro-") {
        &[Reasoning::High]
    } else if is_a("pro") {
        &[Reasoning::Medium, Reasoning::High]
    } else {
        &Reasoning::ALL
    }
}

impl Chat for ResponsesChat {
    fn send(
        &mut self,
        input: Input,
        on_text: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<Reply, Failure> {
        let has_text = input.user.is_some();
        let reasoning = input.reasoning.among(levels(&self.model));
        let added = input_items(input);
        let items: Vec<&Value> = self.items.iter().chain(&added).collect();
        let mut body = json!({
            "model": self.model,
            "input": items,
            "stream": true,
            "store": false,
        });
        if !self.tools.is_empty() {
            body["tools"] = self.tools.clone().into();
        }
        if let Some(reasoning) = reasoning {
            // Some models' own default is not to reason.
            body["reasoning"] = json!({"effort": reasoning.id()});
            // Nothing being stored, the reasoning is sent back with the rest. It comes so by
            // default too: a model that may not reason isn't asked for it.
            body["include"] = json!(["reasoning.encrypted_content"]);
        }
        let answer = match self.connection.ask("responses", &body, on_text, stop) {
            // Blocked before the answer began.
            Err(Failure::Refused) => Answer {
                end: Some(Ending::Filtered),
                ..Answer::default()
            },
            answer => answer?,
        };
        let (reply, kept) = answer.finish();
        self.items.extend(added);
        if has_text {
            // The user's text is the last one added.
            self.last_turn = self.items.len() - 1;
        }
        match kept {
            Some(kept) => self.items.extend(kept),
            None => self.items.truncate(self.last_turn),
        }
        Ok(reply)
    }
}

/// The items that `input` adds: the results, with their pictures, then the user's text.
fn input_items(input: Input) -> Vec<Value> {
    let results = input.results.into_iter().map(|result| {
        let CallResult { id, content, .. } = result;
        json!({"type": "function_call_output", "call_id": id, "output": output(content)})
    });
    let user = input
        .user
        .map(|user| json!({"role": "user", "content": user}));
    results.chain(user).collect()
}

/// A result's content: a text, or a list when it has a picture.
fn output(content: Vec<Content>) -> Value {
    let mut texts = Vec::new();
    let mut pictures = Vec::new();
    for piece in content {
        match piece {
            Content::Text(text) => texts.push(text),
            Content::Jpeg(jpeg) => {
                let data = base64::engine::general_purpose::STANDARD.encode(jpeg.as_slice());
                let url = format!("data:image/jpeg;base64,{data}");
                pictures.push(json!({"type": "input_image", "image_url": url}));
            }
        }
    }
    let text = texts.join("\n");
    if pictures.is_empty() {
        return text.into();
    }
    if !text.is_empty() {
        pictures.insert(0, json!({"type": "input_text", "text": text}));
    }
    pictures.into()
}

/// An answer as it is put together from the stream's events.
#[derive(Default)]
struct Answer {
    /// By their place in the answer.
    items: BTreeMap<u64, Item>,
    end: Option<Ending>,
    refused: bool,
    tokens: u64,
}

/// A message, a call, or some reasoning.
#[derive(Default)]
struct Item {
    /// As last received: whole once `done`.
    value: Value,
    done: bool,
    /// A message's text so far.
    text: String,
}

/// How the service said that the answer ended.
#[derive(Clone, Copy, PartialEq)]
enum Ending {
    Whole,
    CutOff,
    Filtered,
}

impl Streamed for Answer {
    fn add(&mut self, event: &Value) -> String {
        let index = event["output_index"].as_u64().unwrap_or(0);
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.added" => {
                self.items.entry(index).or_default().value = event["item"].clone();
            }
            "response.output_item.done" => {
                let item = self.items.entry(index).or_default();
                item.value = event["item"].clone();
                item.done = true;
                let parts = item.value["content"].as_array();
                self.refused |= (parts.into_iter().flatten()).any(|p| p["type"] == "refusal");
            }
            kind @ ("response.output_text.delta" | "response.refusal.delta") => {
                let delta = event["delta"].as_str().unwrap_or_default();
                if delta.is_empty() {
                    return String::new();
                }
                self.refused |= kind == "response.refusal.delta";
                // A message after another, as a remark before the answer, is a paragraph.
                let starts = self.items.get(&index).is_none_or(|i| i.text.is_empty());
                let follows = self.items.values().any(|item| !item.text.is_empty());
                self.items.entry(index).or_default().text.push_str(delta);
                let gap = if starts && follows { "\n\n" } else { "" };
                return format!("{gap}{delta}");
            }
            "response.completed" => self.ends(Ending::Whole, event),
            "response.incomplete" => {
                let reason = &event["response"]["incomplete_details"]["reason"];
                let filtered = reason == "content_filter";
                // Whatever else stopped it, it isn't whole.
                let end = if filtered {
                    Ending::Filtered
                } else {
                    Ending::CutOff
                };
                self.ends(end, event);
            }
            // The other errors don't come here. What was said before stays shown.
            "error" | "response.failed" if told(event).is_some_and(Self::is_refusal) => {
                self.ends(Ending::Filtered, event);
            }
            _ => {}
        }
        String::new()
    }

    fn is_whole(&self, _done: bool) -> bool {
        self.end.is_some()
    }

    fn error(event: &Value) -> Option<&Value> {
        // A refusal is an end of the answer.
        told(event).filter(|error| !Self::is_refusal(error))
    }

    fn is_refusal(error: &Value) -> bool {
        is_refusal(error)
    }
}

/// Whether an error says that a policy blocked the request.
pub(super) fn is_refusal(error: &Value) -> bool {
    match error["code"].as_str() {
        // Also the code of a mistake in the request: only the message tells which.
        Some("invalid_prompt") => {
            let message = error["message"].as_str().unwrap_or_default().to_lowercase();
            ["policy", "policies", "flagged", "moderation"]
                .iter()
                .any(|word| message.contains(word))
        }
        Some(code) => BLOCKED.contains(&code),
        None => false,
    }
}

/// The error in an event. A failure that gives none is as an answer that was cut.
fn told(event: &Value) -> Option<&Value> {
    match event["type"].as_str() {
        Some("error") => Some(event.get("error").unwrap_or(event)),
        Some("response.failed") => Some(&event["response"]["error"]).filter(|e| !e.is_null()),
        _ => None,
    }
}

impl Answer {
    fn ends(&mut self, end: Ending, event: &Value) {
        self.end = Some(end);
        let usage = &event["response"]["usage"];
        let count = |name: &str| usage[name].as_u64().unwrap_or(0);
        let sum = count("input_tokens").saturating_add(count("output_tokens"));
        self.tokens = usage["total_tokens"].as_u64().unwrap_or(sum);
    }

    /// The reply, and the items that keep it in the conversation; none for a refused one.
    fn finish(self) -> (Reply, Option<Vec<Value>>) {
        let is_call = |item: &Item| item.done && item.value["type"] == "function_call";
        let end = match self.end {
            Some(Ending::Whole) if self.refused => End::Refused,
            Some(Ending::Whole) if self.items.values().any(is_call) => End::Calls,
            Some(Ending::Whole) => End::Done,
            Some(Ending::Filtered) => End::Refused,
            Some(Ending::CutOff) | None => End::CutOff,
        };
        let texts: Vec<&str> = (self.items.values())
            .map(|item| item.text.as_str())
            .filter(|text| !text.is_empty())
            .collect();
        // A truncated or refused answer's calls are neither run nor kept.
        let calls = self
            .items
            .values()
            .filter(|i| end == End::Calls && is_call(i));
        let reply = Reply {
            text: texts.join("\n\n"),
            calls: calls.map(|item| read_call(&item.value)).collect(),
            end,
            tokens: self.tokens,
        };
        let kept = match end {
            End::Refused => None,
            End::CutOff => Some(self.cut()),
            End::Done | End::Calls => Some(self.whole()),
        };
        (reply, kept)
    }

    /// What stays of a whole answer: all of it, in order, the reasoning too, which the service
    /// needs with the calls; but not what it would refuse from then on.
    fn whole(self) -> Vec<Value> {
        let done = self.items.into_values().filter(|item| item.done);
        let mut kept: Vec<Value> = done.map(|item| item.value).collect();
        // Reasoning can't be without what it led to.
        while kept.last().is_some_and(leads_nowhere) {
            kept.pop();
        }
        for item in &mut kept {
            // The call's result tells the model what was wrong.
            let arguments = item["arguments"].as_str().unwrap_or_default();
            let is_empty = arguments.trim().is_empty();
            if item["type"] == "function_call" && (is_empty || read_arguments(arguments).is_err()) {
                item["arguments"] = "{}".into();
            }
        }
        if kept.is_empty() {
            kept.push(json!({"role": "assistant", "content": EMPTY}));
        }
        kept
    }

    /// What stays of an answer cut off: its text, in messages without an id. A call would need
    /// its result, and the reasoning, which may be unfinished, what it led to.
    fn cut(self) -> Vec<Value> {
        let said = self
            .items
            .into_values()
            .filter(|item| !item.text.is_empty());
        let mut kept: Vec<Value> = said
            .map(|item| {
                let mut message = json!({"role": "assistant", "content": item.text});
                let phase = &item.value["phase"];
                if !phase.is_null() {
                    message["phase"] = phase.clone();
                }
                message
            })
            .collect();
        if kept.is_empty() {
            kept.push(json!({"role": "assistant", "content": CUT_OFF}));
        }
        kept
    }
}

/// Reasoning, or a message that says nothing.
fn leads_nowhere(item: &Value) -> bool {
    let is_blank = |part: &Value| part["text"].as_str().is_some_and(|t| t.trim().is_empty());
    match item["type"].as_str() {
        Some("reasoning") => true,
        Some("message") => (item["content"].as_array()).is_none_or(|c| c.iter().all(is_blank)),
        _ => false,
    }
}

/// A call to run. Its result goes back under its `call_id`, not the item's own id.
fn read_call(item: &Value) -> Call {
    let text = |name: &str| item[name].as_str().unwrap_or_default();
    Call {
        id: text("call_id").to_owned(),
        name: text("name").to_owned(),
        input: read_arguments(text("arguments")),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::assistant::testing::{Answer, key, result, says, send, server};
    use crate::i18n::tr;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    const KEY: &str = "sk-secret-123";

    fn chat_with(address: &str, model: &str) -> ResponsesChat {
        let tool = ToolSpec {
            name: "add_text",
            description: "Adds a text.",
            schema: json!({"type": "object"}),
        };
        ResponsesChat::new(address, Some(key(KEY)), model, "Be brief.", vec![tool])
    }

    fn scripted(answers: Vec<Answer>) -> (ResponsesChat, Receiver<Value>) {
        let (address, requests) = server(answers);
        (chat_with(&format!("{address}/v1/"), "gpt-6-sol"), requests)
    }

    /// The conversation that the next request holds, after the instructions, always its start.
    fn input(requests: &Receiver<Value>) -> Value {
        let mut body = requests.recv().unwrap()["body"].take();
        assert!(body.get("instructions").is_none());
        let items = body["input"].as_array_mut().unwrap();
        assert_eq!(items.remove(0), instructions());
        body["input"].take()
    }

    fn instructions() -> Value {
        json!({"role": "developer", "content": "Be brief."})
    }

    fn user(text: &str) -> Value {
        json!({"role": "user", "content": text})
    }

    /// A stream of these events, each with its name, and no `[DONE]`.
    fn written(events: &[Value]) -> Vec<u8> {
        let write = |event: &Value| {
            let name = event["type"].as_str().unwrap();
            format!("event: {name}\ndata: {event}\n\n")
        };
        events.iter().map(write).collect::<String>().into_bytes()
    }

    fn stream(events: &[Value]) -> Answer {
        Answer::new(200, written(events))
    }

    fn message(id: &str, text: &str) -> Value {
        json!({"id": id, "type": "message", "status": "completed", "role": "assistant",
            "content": [{"type": "output_text", "text": text, "annotations": [], "logprobs": []}]})
    }

    fn reasoning(id: &str) -> Value {
        json!({"id": id, "type": "reasoning", "summary": [], "encrypted_content": "gAAA=="})
    }

    fn call(id: &str, name: &str, arguments: &str) -> Value {
        json!({"id": format!("fc_{id}"), "type": "function_call", "status": "completed",
            "call_id": id, "name": name, "arguments": arguments})
    }

    fn delta(index: usize, text: &str) -> Value {
        json!({"type": "response.output_text.delta", "output_index": index, "content_index": 0,
            "delta": text})
    }

    /// The item as it is announced, still empty.
    fn added(index: usize, item: &Value) -> Value {
        let mut item = item.clone();
        for (field, empty) in [
            ("content", json!([])),
            ("arguments", json!("")),
            ("encrypted_content", json!("gA")),
            ("status", json!("in_progress")),
        ] {
            if item.get(field).is_some() {
                item[field] = empty;
            }
        }
        json!({"type": "response.output_item.added", "output_index": index, "item": item})
    }

    fn done(index: usize, item: &Value) -> Value {
        json!({"type": "response.output_item.done", "output_index": index, "item": item})
    }

    fn end(kind: &str, details: Value) -> Value {
        let mut response = json!({"id": "resp_1", "object": "response", "status": kind,
            "error": null, "incomplete_details": null, "output": [],
            "usage": {"input_tokens": 10, "output_tokens": 3, "total_tokens": 13}});
        for (field, value) in details.as_object().unwrap() {
            response[field] = value.clone();
        }
        json!({"type": format!("response.{kind}"), "response": response})
    }

    fn completed() -> Value {
        end("completed", json!({}))
    }

    fn incomplete(reason: &str) -> Value {
        end(
            "incomplete",
            json!({"incomplete_details": {"reason": reason}}),
        )
    }

    /// The events of these items, the text of the messages in one piece.
    fn events(items: &[Value]) -> Vec<Value> {
        let mut events = vec![json!({"type": "response.created", "response": {"error": null}})];
        for (index, item) in items.iter().enumerate() {
            events.push(added(index, item));
            if let Some(text) = item["content"][0]["text"].as_str() {
                events.push(delta(index, text));
            }
            events.push(done(index, item));
        }
        events
    }

    fn gives(items: &[Value]) -> Answer {
        let mut events = events(items);
        events.push(completed());
        stream(&events)
    }

    pub fn answers(text: &str) -> Answer {
        gives(&[message("msg_1", text)])
    }

    fn error(status: u16, code: &str, message: &str) -> Answer {
        let error = json!({"error": {"code": code, "message": message, "param": null,
            "type": "invalid_request_error"}});
        Answer::new(status, error.to_string())
    }

    #[test]
    fn text_streams_as_it_comes() {
        let said = message("msg_1", "One two é€");
        let (mut chat, requests) = scripted(vec![stream(&[
            added(0, &said),
            delta(0, "One"),
            delta(0, " two"),
            delta(0, " é€"),
            done(0, &said),
            completed(),
        ])]);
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
        assert_eq!((reply.end, reply.tokens), (End::Done, 13));
        assert!(reply.calls.is_empty());

        let request = requests.recv().unwrap();
        assert_eq!(request["path"], "/v1/responses");
        assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        assert_eq!(
            request["body"],
            json!({
                "model": "gpt-6-sol",
                "input": [
                    {"role": "developer", "content": "Be brief."},
                    {"role": "user", "content": "Hello"},
                ],
                "stream": true,
                "store": false,
                "include": ["reasoning.encrypted_content"],
                "reasoning": {"effort": "medium"},
                "tools": [{
                    "type": "function",
                    "name": "add_text",
                    "description": "Adds a text.",
                    "parameters": {"type": "object"},
                    "strict": false,
                }],
            })
        );
    }

    #[test]
    fn no_tools_are_left_out() {
        let (address, requests) = server(vec![answers("Hi.")]);
        let mut chat = ResponsesChat::new(&address, None, "gpt-6-sol", "", vec![]);
        send(&mut chat, says("Hello")).unwrap();
        let request = requests.recv().unwrap();
        assert!(request["body"].get("tools").is_none());
        assert_eq!(request["authorization"], Value::Null);
    }

    #[test]
    fn a_model_is_asked_for_a_level_that_it_has() {
        use Reasoning::{High, Low, Medium};
        for (model, levels) in [
            // Its own default is not to reason.
            ("gpt-5.1", ["low", "medium", "high"]),
            ("gpt-5.1-2025-11-13", ["low", "medium", "high"]),
            ("gpt-6-sol", ["low", "medium", "high"]),
            ("ft:gpt-6-luna:maker-pro::id", ["low", "medium", "high"]),
            // One of later.
            ("gpt-12.5-nova", ["low", "medium", "high"]),
            ("o3", ["low", "medium", "high"]),
            ("gpt-5.5-pro", ["medium", "medium", "high"]),
            ("gpt-5.5-pro-2026-04-23", ["medium", "medium", "high"]),
            ("gpt-5-pro", ["high", "high", "high"]),
            ("gpt-5-pro-2025-10-06", ["high", "high", "high"]),
        ] {
            let (address, requests) = server((0..3).map(|_| answers("Hi.")).collect());
            let mut chat = chat_with(&address, model);
            for (reasoning, level) in [Low, Medium, High].into_iter().zip(levels) {
                let asked = Input {
                    reasoning,
                    ..says("Hello")
                };
                send(&mut chat, asked).unwrap();
                let body = requests.recv().unwrap()["body"].clone();
                assert_eq!(body["reasoning"], json!({"effort": level}), "{model}");
                assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
            }
        }
        // They would refuse it.
        for model in [
            "gpt-4o",
            "gpt-4o-2024-08-06",
            "gpt-4.1",
            "gpt-3.5-turbo",
            "ft:gpt-4o:maker::id",
            "chat-latest",
            "gpt-5-chat-latest",
            "gpt-oss-120b",
            "omni",
            "something-else",
        ] {
            let (address, requests) = server(vec![answers("Hi.")]);
            let mut chat = chat_with(&address, model);
            send(&mut chat, says("Hello")).unwrap();
            let body = requests.recv().unwrap()["body"].clone();
            assert!(body.get("reasoning").is_none(), "{model}");
            assert!(body.get("include").is_none(), "{model}");
        }
    }

    #[test]
    fn an_answer_goes_back_as_it_was_received() {
        let mut remark = message("msg_1", "I'll look.");
        remark["phase"] = "commentary".into();
        let items = [
            reasoning("rs_1"),
            remark,
            call("call_a", "add_text", "{\"content\": \"Hé\"}"),
            reasoning("rs_2"),
            call("call_b", "delete", "{}"),
        ];
        let mut last = message("msg_2", "Done.");
        last["phase"] = "final_answer".into();
        let last = [reasoning("rs_3"), last];
        let (mut chat, requests) = scripted(vec![gives(&items), gives(&last), answers("Bye.")]);
        let reply = send(&mut chat, says("Do it")).unwrap();
        assert_eq!((reply.end, &*reply.text), (End::Calls, "I'll look."));
        let got: Vec<_> = (reply.calls.iter())
            .map(|c| (c.id.as_str(), c.name.as_str(), c.input.clone().unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                ("call_a", "add_text", json!({"content": "Hé"})),
                ("call_b", "delete", json!({})),
            ]
        );

        let mut results = result("call_a", None);
        results.results.extend(result("call_b", None).results);
        assert_eq!(send(&mut chat, results).unwrap().end, End::Done);
        send(&mut chat, says("Thanks")).unwrap();

        let mut whole = vec![user("Do it")];
        assert_eq!(input(&requests), json!(whole));
        whole.extend(items);
        for id in ["call_a", "call_b"] {
            whole.push(json!({"type": "function_call_output", "call_id": id, "output": "ok"}));
        }
        assert_eq!(input(&requests), json!(whole));
        whole.extend(last);
        whole.push(user("Thanks"));
        assert_eq!(input(&requests), json!(whole));
    }

    /// The items can come mixed: their place tells their order.
    #[test]
    fn items_are_in_the_answer_s_order() {
        let items = [call("a", "one", "{}"), call("b", "two", "{}")];
        let (mut chat, requests) = scripted(vec![
            stream(&[
                added(0, &items[0]),
                added(1, &items[1]),
                done(1, &items[1]),
                done(0, &items[0]),
                completed(),
            ]),
            answers("Done."),
        ]);
        let reply = send(&mut chat, says("Go")).unwrap();
        let names: Vec<_> = reply.calls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["one", "two"]);
        send(&mut chat, Input::default()).unwrap();
        requests.recv().unwrap();
        assert_eq!(input(&requests), json!([user("Go"), items[0], items[1]]));
    }

    #[test]
    fn a_message_after_another_is_a_paragraph() {
        let items = [message("msg_1", "First."), message("msg_2", "Then.")];
        let (mut chat, _requests) = scripted(vec![gives(&items)]);
        let mut streamed = String::new();
        let go = AtomicBool::new(false);
        let reply = chat.send(says("Go"), &mut |text| streamed.push_str(text), &go);
        assert_eq!(reply.unwrap().text, "First.\n\nThen.");
        assert_eq!(streamed, "First.\n\nThen.");
    }

    #[test]
    fn broken_arguments_are_told() {
        let items = [
            call("a", "add_text", "{\"id\": 4,"),
            call("b", "add_text", "4"),
            // Nothing at all is right for a tool without fields.
            call("c", "delete", ""),
        ];
        let (mut chat, requests) = scripted(vec![gives(&items), answers("Sorry.")]);
        let reply = send(&mut chat, says("Go")).unwrap();
        let broken: Vec<_> = reply.calls.iter().map(|c| c.input.is_err()).collect();
        assert_eq!(broken, [true, true, false]);
        // The service would refuse them from then on.
        send(&mut chat, result("a", None)).unwrap();
        requests.recv().unwrap();
        let sent = input(&requests);
        for (index, name) in ["add_text", "add_text", "delete"].into_iter().enumerate() {
            let id = ["a", "b", "c"][index];
            assert_eq!(sent[index + 1], call(id, name, "{}"));
        }
        assert_eq!(sent[4]["call_id"], "a");
    }

    /// Reasoning with nothing after it would be refused from then on.
    #[test]
    fn an_answer_without_text_leaves_no_lone_reasoning() {
        let nothing = json!({"role": "assistant", "content": EMPTY});
        let said = message("msg_1", "Hi.");
        for (items, kept) in [
            (vec![reasoning("rs_1")], vec![nothing.clone()]),
            (vec![], vec![nothing.clone()]),
            (vec![reasoning("rs_1"), message("msg_1", "")], vec![nothing]),
            (
                vec![reasoning("rs_1"), said.clone(), reasoning("rs_2")],
                vec![reasoning("rs_1"), said],
            ),
        ] {
            let (mut chat, requests) = scripted(vec![gives(&items), answers("Yes?")]);
            assert_eq!(send(&mut chat, says("Go")).unwrap().end, End::Done);
            send(&mut chat, says("And?")).unwrap();
            requests.recv().unwrap();
            let whole = [vec![user("Go")], kept, vec![user("And?")]].concat();
            assert_eq!(input(&requests), json!(whole));
        }
    }

    #[test]
    fn an_answer_cut_off_after_tools_leaves_every_call_its_result() {
        let called = [call("a", "one", "{}"), call("b", "two", "{}")];
        let more = call("c", "three", "{}");
        let cut = [
            &events(std::slice::from_ref(&more))[..],
            &[incomplete("max_output_tokens")],
        ];
        let (mut chat, requests) = scripted(vec![
            gives(&called),
            stream(&cut.concat()),
            answers("Go on."),
        ]);
        send(&mut chat, says("Go")).unwrap();
        let mut results = result("a", None);
        results.results.extend(result("b", None).results);
        assert_eq!(send(&mut chat, results).unwrap().end, End::CutOff);
        send(&mut chat, says("And?")).unwrap();
        requests.iter().take(2).count();
        let output =
            |id: &str| json!({"type": "function_call_output", "call_id": id, "output": "ok"});
        let nothing = json!({"role": "assistant", "content": CUT_OFF});
        assert_eq!(
            input(&requests),
            json!([
                user("Go"),
                called[0],
                called[1],
                output("a"),
                output("b"),
                nothing,
                user("And?")
            ])
        );
    }

    #[test]
    fn a_picture_is_in_its_result() {
        let (mut chat, requests) = scripted(vec![answers("Seen.")]);
        let picture = || Content::Jpeg(Arc::new(vec![1, 2, 3]));
        let given = |id: &str, content| CallResult {
            id: id.into(),
            content,
            error: false,
        };
        let results = vec![
            given("a", vec![Content::Text("The page.".into()), picture()]),
            given("b", vec![picture()]),
            given(
                "c",
                vec![Content::Text("two".into()), Content::Text("lines".into())],
            ),
        ];
        let asked = Input {
            results,
            ..says("And?")
        };
        send(&mut chat, asked).unwrap();
        let image = json!({"type": "input_image", "image_url": "data:image/jpeg;base64,AQID"});
        assert_eq!(
            input(&requests),
            json!([
                {"type": "function_call_output", "call_id": "a",
                    "output": [{"type": "input_text", "text": "The page."}, image]},
                {"type": "function_call_output", "call_id": "b", "output": [image]},
                {"type": "function_call_output", "call_id": "c", "output": "two\nlines"},
                user("And?"),
            ])
        );
    }

    #[test]
    fn a_cut_off_answer_leaves_only_its_text() {
        let mut remark = message("msg_1", "Half");
        remark["phase"] = "commentary".into();
        let kept = json!({"role": "assistant", "content": "Half", "phase": "commentary"});
        let text = [added(1, &remark), delta(1, "Half")];
        let whole_text = [&text[..], &[done(1, &remark)]].concat();
        let thought = [added(0, &reasoning("rs_1")), done(0, &reasoning("rs_1"))];
        let called = call("a", "delete", "{}");
        let called = [added(2, &called), done(2, &called)];
        let nothing = json!({"role": "assistant", "content": CUT_OFF});
        for (before, said, kept) in [
            ([&thought[..], &text].concat(), "Half", &kept),
            ([&thought[..], &whole_text, &called].concat(), "Half", &kept),
            ([&thought[..], &called].concat(), "", &nothing),
            (thought[..1].to_vec(), "", &nothing),
            (vec![], "", &nothing),
        ] {
            for reason in ["max_output_tokens", "a_later_reason"] {
                let events = [&before[..], &[incomplete(reason)]].concat();
                let (mut chat, requests) = scripted(vec![stream(&events), answers("Go on.")]);
                let reply = send(&mut chat, says("Go")).unwrap();
                assert_eq!((reply.end, &*reply.text), (End::CutOff, said));
                assert!(reply.calls.is_empty());
                assert_eq!(reply.tokens, 13);
                send(&mut chat, says("And?")).unwrap();
                requests.recv().unwrap();
                assert_eq!(input(&requests), json!([user("Go"), kept, user("And?")]));
            }
        }
    }

    /// The answers that refuse, and what they say.
    fn refusals() -> Vec<(Answer, &'static str)> {
        let mut refusal = message("msg_1", "");
        refusal["content"] = json!([{"type": "refusal", "refusal": "No."}]);
        let said = json!({"type": "response.refusal.delta", "output_index": 0, "delta": "No."});
        let half = events(&[call("a", "delete", "{}")]);
        vec![
            (
                stream(&[added(0, &refusal), said, done(0, &refusal), completed()]),
                "No.",
            ),
            (stream(&[incomplete("content_filter")]), ""),
            (
                stream(&[&half[..], &[incomplete("content_filter")]].concat()),
                "",
            ),
            // The policies' own blocks come as errors: before the answer, or in the middle.
            (error(400, "bio_policy", "no"), ""),
            (error(400, "cyber_policy", "no"), ""),
            (error(400, "image_content_policy_violation", "no"), ""),
            (error(403, "misalignment_policy_violation", "no"), ""),
            (
                error(400, "invalid_prompt", "Flagged under our usage policy."),
                "",
            ),
            (stream(&[failed("bio_policy", "no")]), ""),
            (
                stream(&[
                    delta(0, "Half"),
                    json!({"type": "error", "code": "cyber_policy", "message": "no"}),
                ]),
                "Half",
            ),
        ]
    }

    fn failed(code: &str, message: &str) -> Value {
        let error = json!({"code": code, "message": message});
        end("failed", json!({"error": error, "usage": null}))
    }

    /// The code is also that of a mistake in the request, whose text says what is wrong.
    #[test]
    fn an_invalid_prompt_is_a_refusal_only_for_a_policy() {
        let (mut chat, _requests) = scripted(vec![
            error(400, "invalid_prompt", "Item 3 is malformed."),
            stream(&[failed("invalid_prompt", "Item 3 is malformed.")]),
        ]);
        for _ in 0..2 {
            let said = send(&mut chat, says("Go")).unwrap_err().text();
            assert!(said.contains("Item 3"), "{said}");
        }
    }

    #[test]
    fn a_failure_without_a_reason_is_told_in_words() {
        let failed = end("failed", json!({"usage": null}));
        let (mut chat, _requests) = scripted(vec![stream(&[failed])]);
        let said = send(&mut chat, says("Go")).unwrap_err().text();
        assert!(said.contains(tr!("ASSISTANT_ANSWER_CUT")), "{said}");
    }

    #[test]
    fn a_refused_turn_leaves_the_conversation() {
        for (refused, said) in refusals() {
            let (mut chat, requests) = scripted(vec![answers("First."), refused, answers("Back.")]);
            send(&mut chat, says("One")).unwrap();
            let reply = send(&mut chat, says("Bad")).unwrap();
            assert_eq!((reply.end, &*reply.text), (End::Refused, said));
            assert!(reply.calls.is_empty());
            send(&mut chat, says("Good")).unwrap();
            requests.iter().take(2).count();
            assert_eq!(
                input(&requests),
                json!([user("One"), message("msg_1", "First."), user("Good")])
            );
        }
    }

    #[test]
    fn a_turn_refused_after_its_tools_ran_leaves_the_conversation() {
        for (refused, _) in refusals() {
            let calls = gives(&[reasoning("rs_1"), call("a", "check", "{}")]);
            let (mut chat, requests) = scripted(vec![calls, refused, answers("Back.")]);
            send(&mut chat, says("Bad")).unwrap();
            let reply = send(&mut chat, result("a", None)).unwrap();
            assert_eq!(reply.end, End::Refused);
            send(&mut chat, says("Good")).unwrap();
            requests.iter().take(2).count();
            assert_eq!(input(&requests), json!([user("Good")]));
        }
    }

    /// The calls before the text still have their results.
    #[test]
    fn a_text_refused_along_with_results_leaves_them() {
        for (refused, _) in refusals() {
            let called = call("a", "check", "{}");
            let calls = gives(std::slice::from_ref(&called));
            let (mut chat, requests) = scripted(vec![calls, refused, answers("Back.")]);
            send(&mut chat, says("One")).unwrap();
            send(&mut chat, result("a", Some("Bad"))).unwrap();
            send(&mut chat, says("Good")).unwrap();
            requests.iter().take(2).count();
            let output = json!({"type": "function_call_output", "call_id": "a", "output": "ok"});
            assert_eq!(
                input(&requests),
                json!([user("One"), called, output, user("Good")])
            );
        }
    }

    #[test]
    fn a_stream_truncated_anywhere_is_never_a_partial_answer() {
        let items = [
            reasoning("rs_1"),
            message("msg_1", "Hé"),
            call("a", "delete", "{\"id\": 4}"),
        ];
        let mut events = events(&items);
        events.push(completed());
        let body = written(&events);
        // The last event is all there from its last brace on.
        let last = body.len() - 2;
        let cut = Failure::Network(tr!("ASSISTANT_ANSWER_CUT").to_string());
        for end in (0..=body.len())
            .step_by(7)
            .chain([last - 1, last, body.len()])
        {
            let (mut chat, _requests) = scripted(vec![Answer::new(200, &body[..end])]);
            match send(&mut chat, says("Go")) {
                Ok(reply) => {
                    assert!(end >= last, "{end}");
                    assert_eq!(reply.calls[0].input, Ok(json!({"id": 4})));
                }
                Err(failure) => {
                    assert!(end < last, "{end}");
                    assert_eq!(failure, cut);
                }
            }
        }
        // Nor does `[DONE]` make it whole.
        let (mut chat, _requests) = scripted(vec![Answer::stream(&events[..events.len() - 1])]);
        assert_eq!(send(&mut chat, says("Go")).unwrap_err(), cut);
    }

    #[test]
    fn what_fails_after_the_end_is_nothing() {
        let mut events = events(&[message("msg_1", "All")]);
        events.push(completed());
        let (mut chat, _requests) = scripted(vec![stream(&events).short()]);
        assert_eq!(send(&mut chat, says("Go")).unwrap().text, "All");
    }

    #[test]
    fn a_failure_told_in_the_stream_has_its_kind() {
        let error = |code: &str, message: &str| json!({"type": "error", "code": code, "message": message, "param": null});
        let nested = json!({"type": "error", "error": {"code": "insufficient_quota",
            "type": "insufficient_quota", "message": "pay"}});
        for (event, failure) in [
            (failed("rate_limit_exceeded", "slow"), Failure::TooMany),
            (error("rate_limit_exceeded", "slow"), Failure::TooMany),
            (error("insufficient_quota", "pay"), Failure::Credit),
            (nested, Failure::Credit),
            (
                failed("context_length_exceeded", "too long"),
                Failure::TooLong,
            ),
            (
                error("", "Your input exceeds the context window of this model."),
                Failure::TooLong,
            ),
        ] {
            let mut before = events(&[message("msg_1", "Half")]);
            before.push(event.clone());
            let (mut chat, requests) = scripted(vec![stream(&before), answers("Back.")]);
            assert_eq!(send(&mut chat, says("Go")).unwrap_err(), failure, "{event}");
            send(&mut chat, says("Again")).unwrap();
            requests.recv().unwrap();
            assert_eq!(input(&requests), json!([user("Again")]));
        }
        for event in [
            failed("server_error", &format!("boom {KEY}")),
            error("ERR", &format!("boom {KEY}")),
        ] {
            let (mut chat, _requests) = scripted(vec![stream(&[event])]);
            let Failure::Other(said) = send(&mut chat, says("Go")).unwrap_err() else {
                panic!("another failure");
            };
            assert!(said.contains("boom") && !said.contains(KEY), "{said}");
        }
    }

    #[test]
    fn errors_have_their_kind_and_leave_the_conversation() {
        for (answer, failure) in [
            (error(401, "invalid_api_key", "bad"), Failure::Key),
            (Answer::new(402, ""), Failure::Credit),
            (error(429, "insufficient_quota", "pay"), Failure::Credit),
            (error(429, "rate_limit_exceeded", "slow"), Failure::TooMany),
            (error(404, "model_not_found", "no"), Failure::NoModel),
            (
                error(400, "context_length_exceeded", "too long"),
                Failure::TooLong,
            ),
        ] {
            let (mut chat, requests) = scripted(vec![answers("First."), answer, answers("Third.")]);
            send(&mut chat, says("One")).unwrap();
            assert_eq!(send(&mut chat, says("Two")).unwrap_err(), failure);
            send(&mut chat, says("Three")).unwrap();
            requests.iter().take(2).count();
            assert_eq!(
                input(&requests),
                json!([user("One"), message("msg_1", "First."), user("Three")])
            );
        }
        // What chat completions said of these models: the user reads why.
        let why = "On this model, function tools conflict with the default 'reasoning_effort'";
        let (mut chat, _requests) = scripted(vec![
            error(400, "", &format!("{why} {KEY}")),
            error(500, "", KEY),
        ]);
        let Failure::Rejected(said) = send(&mut chat, says("Go")).unwrap_err() else {
            panic!("another failure");
        };
        assert!(said.contains(why) && !said.contains(KEY), "{said}");
        let said = send(&mut chat, says("Go")).unwrap_err().text();
        assert!(said.contains("500") && !said.contains(KEY), "{said}");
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

    /// Before the request, before its answer and in the middle of it.
    #[test]
    fn stop_leaves_the_conversation() {
        let said = message("msg_1", "Half");
        let half = written(&[added(0, &said), delta(0, "Half")]);
        let (mut chat, requests) = scripted(vec![
            Answer::silent(),
            Answer::new(200, half).held(),
            answers("Back."),
        ]);
        let wait = Duration::from_secs(5);
        let start = Instant::now();
        let stopped = AtomicBool::new(true);
        let got = chat.send(says("Go"), &mut |_| {}, &stopped);
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        assert!(requests.try_recv().is_err(), "nothing was sent");

        // Once the server has the request.
        let stop = Arc::new(AtomicBool::new(false));
        let stopper = std::thread::spawn({
            let stop = stop.clone();
            move || {
                let got = requests.recv_timeout(wait);
                stop.store(true, Ordering::Relaxed);
                got.unwrap();
                requests
            }
        });
        let got = chat.send(says("Go"), &mut |_| {}, &stop);
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        let requests = stopper.join().unwrap();
        let closed = || assert_eq!(requests.recv_timeout(wait), Ok(json!({"closed": true})));
        closed();
        let stop = AtomicBool::new(false);
        let got = chat.send(
            says("Go"),
            &mut |_| stop.store(true, Ordering::Relaxed),
            &stop,
        );
        assert_eq!(got.unwrap_err(), Failure::Stopped);
        requests.recv_timeout(wait).unwrap();
        closed();
        assert!(start.elapsed() < wait);

        assert_eq!(send(&mut chat, says("Again")).unwrap().text, "Back.");
        assert_eq!(input(&requests), json!([user("Again")]));
    }
}
