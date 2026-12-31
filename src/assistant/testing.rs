//! A local server for the assistant's tests: it gives the answers it was told to, one per
//! request and in order, and hands over what it was asked.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::keys::{Key, Store};
use super::{CallResult, Chat, Content, Failure, Input, Reply};

/// An address where nothing answers. A port that was just closed could be taken by the server of
/// another test.
pub const NOWHERE: &str = "http://127.0.0.1:1";

/// Settings kept in memory.
#[derive(Default)]
pub struct Memory(pub BTreeMap<String, String>);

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

/// One scripted answer.
pub struct Answer {
    status: u16,
    /// The body, in the pieces it is written in.
    pieces: Vec<Vec<u8>>,
    /// Keep the connection open after the last piece: more never comes.
    hold: bool,
    /// Don't even send the status and the headers.
    silent: bool,
    /// Announce a longer body than is sent: reading it ends in an error.
    short: bool,
    /// Where a redirect leads.
    location: Option<String>,
}

impl Answer {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Answer {
        Answer::pieces(status, vec![body.into()])
    }

    pub fn pieces(status: u16, pieces: Vec<Vec<u8>>) -> Answer {
        Answer {
            status,
            pieces,
            hold: false,
            silent: false,
            short: false,
            location: None,
        }
    }

    /// A stream of server-sent events, ended by `[DONE]`.
    pub fn stream(events: &[Value]) -> Answer {
        let mut pieces: Vec<Vec<u8>> = events
            .iter()
            .map(|event| format!("data: {event}\n\n").into_bytes())
            .collect();
        pieces.push(b"data: [DONE]\n\n".to_vec());
        Answer::pieces(200, pieces)
    }

    /// A redirect that repeats the request elsewhere, body and all.
    pub fn redirect(address: &str) -> Answer {
        Answer {
            location: Some(address.to_owned()),
            ..Answer::new(307, "")
        }
    }

    /// No answer at all, and the connection kept open.
    pub fn silent() -> Answer {
        Answer {
            silent: true,
            ..Answer::pieces(200, Vec::new()).held()
        }
    }

    /// No answer at all, and the connection closed.
    pub fn closed() -> Answer {
        Answer {
            silent: true,
            ..Answer::pieces(200, Vec::new())
        }
    }

    pub fn held(self) -> Answer {
        Answer { hold: true, ..self }
    }

    pub fn short(self) -> Answer {
        Answer {
            short: true,
            ..self
        }
    }
}

/// An answer in the form of OpenAI's: a text.
pub fn answers(text: &str) -> Answer {
    let choice = json!({"delta": {"content": text}, "finish_reason": "stop"});
    Answer::stream(&[json!({"choices": [choice]})])
}

/// In the same form, a call of the tool `name`.
pub fn calls(name: &str, arguments: &Value) -> Answer {
    let call = json!({"index": 0, "id": "a", "type": "function",
        "function": {"name": name, "arguments": arguments.to_string()}});
    let choice = json!({"delta": {"tool_calls": [call]}, "finish_reason": "tool_calls"});
    Answer::stream(&[json!({"choices": [choice]})])
}

/// Starts a server on this computer; returns its address and the requests it gets, each as
/// `{"path": .., "authorization": .., "headers": .., "body": ..}`, and `{"closed": true}`
/// when a client closes a connection that was held. It closes after the last answer.
pub fn server(answers: Vec<Answer>) -> (String, Receiver<Value>) {
    start(answers, |answer, _| answer)
}

/// The same, but it refuses what the user says right after a tool's result, as Mistral does.
pub fn strict_server(answers: Vec<Answer>) -> (String, Receiver<Value>) {
    start(answers, |answer, body| {
        let messages = body["messages"].as_array().map_or(&[][..], Vec::as_slice);
        if (messages.windows(2)).any(|two| two[0]["role"] == "tool" && two[1]["role"] == "user") {
            let error = json!({"object": "error", "type": "invalid_request_message_order",
                "message": "Unexpected role 'user' after role 'tool'", "code": "3230"});
            return Answer::new(400, error.to_string());
        }
        answer
    })
}

/// A server that gives what `choose` makes of each answer and the body it answers.
fn start(answers: Vec<Answer>, choose: fn(Answer, &Value) -> Answer) -> (String, Receiver<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (requests, received) = mpsc::channel();
    std::thread::spawn(move || {
        for answer in answers {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            // A client that left isn't the server's concern.
            let _ = serve(stream, |body| choose(answer, body), &requests);
        }
    });
    (address, received)
}

fn serve(
    stream: TcpStream,
    answer: impl FnOnce(&Value) -> Answer,
    requests: &Sender<Value>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut headers = Map::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().into());
    }
    let header = |name: &str| headers.get(name).cloned().unwrap_or_default();
    let length = header("content-length");
    let length = length.as_str().and_then(|l| l.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let answer = answer(&body);
    let _ = requests.send(json!({
        "path": path,
        "authorization": header("authorization"),
        "headers": headers,
        "body": body,
    }));

    let mut stream = stream;
    if !answer.silent {
        // Without a length, the body ends where the connection does.
        let length = if answer.short {
            "Content-Length: 1000000\r\n"
        } else {
            ""
        };
        let location = answer.location.map(|to| format!("Location: {to}\r\n"));
        write!(
            stream,
            "HTTP/1.1 {} Scripted\r\nConnection: close\r\n{length}{}\r\n",
            answer.status,
            location.unwrap_or_default()
        )?;
    }
    for piece in answer.pieces {
        stream.write_all(&piece)?;
        stream.flush()?;
    }
    if answer.hold {
        // Until the client closes; a reset is a close too.
        let _ = reader.read_to_end(&mut Vec::new());
        let _ = requests.send(json!({"closed": true}));
    }
    Ok(())
}

/// A key: one is only had from a store.
pub fn key(key: &str) -> Key {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("artwork-creator-key-{}-{next}.json", std::process::id());
    let path = std::env::temp_dir().join(name);
    let store = Store::file(path.clone());
    store.set("some-provider", key).unwrap();
    let key = store.get("some-provider").unwrap().unwrap();
    std::fs::remove_file(path).unwrap();
    key
}

/// What the user writes.
pub fn says(text: &str) -> Input {
    Input {
        user: Some(text.into()),
        ..Input::default()
    }
}

/// A call's result, and what the user writes with it, if anything.
pub fn result(id: &str, user: Option<&str>) -> Input {
    let result = CallResult {
        id: id.into(),
        content: vec![Content::Text("ok".into())],
        error: false,
    };
    Input {
        results: vec![result],
        user: user.map(str::to_owned),
        ..Input::default()
    }
}

/// Sends without listening to the text nor stopping.
pub fn send(chat: &mut dyn Chat, input: Input) -> Result<Reply, Failure> {
    chat.send(input, &mut |_| {}, &AtomicBool::new(false))
}

/// The messages of the next request the server got.
pub fn messages(requests: &Receiver<Value>) -> Value {
    requests.recv().unwrap()["body"]["messages"].clone()
}

/// Set in a moment, as when the user stops a request that waits.
pub fn stop_soon() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let later = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        later.store(true, Ordering::Relaxed);
    });
    stop
}
