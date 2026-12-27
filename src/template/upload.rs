//! Pushing a template to a local templates repository: finding the repositories served
//! on this machine that take uploads (`make serve` in the templates repository), and
//! sending a template's zip to one.

use std::time::Duration;

use serde::Deserialize;

use crate::render::effects::repository::is_loopback_http;
use crate::template::tr;

/// How long finding out whether a server takes uploads may last.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a push may last.
const PUSH_TIMEOUT: Duration = Duration::from_secs(120);
/// The most a server's answer may hold.
const MAX_ANSWER: u64 = 1024 * 1024;

/// A local templates repository that takes uploads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Its index address, as the user added it.
    pub index_url: String,
    /// The upload address: pushes go to `<api>/<id>`.
    pub api: String,
    /// The address its templates are published at (its official index).
    pub published: String,
    /// The ids of the templates it holds.
    pub templates: Vec<String>,
}

impl Target {
    /// Its address as shown: its index's, without the usual file name.
    pub fn shown(&self) -> &str {
        (self.index_url.strip_suffix("/templates.json")).unwrap_or(&self.index_url)
    }
}

/// What a server answers to `GET <api>`.
#[derive(Deserialize)]
struct Listing {
    published: String,
    templates: Vec<String>,
}

/// What a server answers to a push it accepted.
#[derive(Debug, Deserialize)]
pub struct Pushed {
    pub id: String,
    pub created: bool,
    #[serde(default)]
    pub problems: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub ignored: Vec<String>,
}

/// An HTTP client giving up after `timeout`; an answer of any status is read.
fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into()
}

/// The text of `response`, at most [MAX_ANSWER] bytes.
fn read(response: &mut ureq::http::Response<ureq::Body>) -> Result<String, String> {
    (response
        .body_mut()
        .with_config()
        .limit(MAX_ANSWER)
        .read_to_string())
    .map_err(|e| e.to_string())
}

/// The message of a refused request: the server's `error`, else its status.
fn refusal(status: u16, body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("HTTP {status}"))
}

/// Asks the repository whose index is at `index_url` whether it takes uploads.
pub fn probe(index_url: &str) -> Result<Target, String> {
    let base = &index_url[..index_url.rfind('/').map_or(0, |i| i + 1)];
    let api = format!("{base}api/upload");
    let mut response = agent(PROBE_TIMEOUT)
        .get(&api)
        .call()
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = read(&mut response)?;
    if !(200..300).contains(&status) {
        return Err(refusal(status, &body));
    }
    let listing: Listing = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(Target {
        index_url: index_url.to_owned(),
        api,
        published: listing.published,
        templates: listing.templates,
    })
}

/// The address the templates of the repository at `index_url` are known by: for a local one
/// that takes uploads, the one it is published at, so that a template installed from it is
/// the same as one installed from there; else its own.
pub fn published(index_url: &str) -> String {
    if !is_loopback_http(index_url) {
        return index_url.to_owned();
    }
    probe(index_url).map_or_else(|_| index_url.to_owned(), |t| t.published)
}

/// The port of a `http://` address.
fn port(url: &str) -> &str {
    let authority = url
        .strip_prefix("http://")
        .and_then(|r| r.split(['/', '?', '#']).next())
        .unwrap_or_default();
    authority.split_once(':').map_or("", |(_, p)| p)
}

/// The repositories among `index_urls` served on this machine that take uploads; one
/// reached by two names (`127.0.0.1` and `localhost`) counts once.
pub fn targets(index_urls: &[String]) -> Vec<Target> {
    let mut found: Vec<Target> = Vec::new();
    for url in index_urls.iter().filter(|u| is_loopback_http(u)) {
        let Ok(target) = probe(url) else { continue };
        let same = |t: &Target| {
            port(&t.index_url) == port(url)
                && t.published == target.published
                && t.templates == target.templates
        };
        if !found.iter().any(same) {
            found.push(target);
        }
    }
    found
}

/// The targets that are the repository at `repository`: by the address it is published
/// at, or its own index address.
pub fn matching<'a>(targets: &'a [Target], repository: &str) -> Vec<&'a Target> {
    targets
        .iter()
        .filter(|t| t.published == repository || t.index_url == repository)
        .collect()
}

/// Sends `zip` as the template `id` to `target`.
pub fn push(target: &Target, id: &str, zip: Vec<u8>) -> Result<Pushed, String> {
    if !is_valid_id(id) {
        return Err(tr!("TEMPLATE_PUSH_INVALID_ID", id = id));
    }
    let url = format!("{}/{id}", target.api);
    // Sent from memory, with its length: the server refuses a chunked body.
    let mut response = agent(PUSH_TIMEOUT)
        .put(&url)
        .header("Content-Type", "application/zip")
        .send(&zip[..])
        .map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let body = read(&mut response)?;
    if !(200..300).contains(&status) {
        return Err(refusal(status, &body));
    }
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

/// Whether `id` follows the repository's rule: lowercase letters and digits, in groups
/// separated by single hyphens.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// An id for a new template of the repository: the vendor and name in lowercase ASCII,
/// other characters (non-ASCII ones dropped) becoming single hyphens.
pub fn suggested_id(vendor: Option<&str>, name: &str) -> String {
    let mut id = String::new();
    let mut gap = false;
    for c in vendor
        .into_iter()
        .chain(Some(""))
        .flat_map(|v| v.chars().chain(Some(' ')))
        .chain(name.chars())
    {
        if c.is_ascii_alphanumeric() {
            if gap && !id.is_empty() {
                id.push('-');
            }
            gap = false;
            id.push(c.to_ascii_lowercase());
        } else if c.is_ascii() {
            gap = true;
        }
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    /// What the stub server received: method, path, headers (lowercase names), body.
    type Request = (String, String, Vec<(String, String)>, Vec<u8>);

    /// A server on 127.0.0.1 answering every request with `status` and `body`; returns its
    /// port and what it received.
    fn stub(status: u16, body: &'static str) -> (u16, Arc<Mutex<Vec<Request>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let mut parts = line.split(' ');
                let method = parts.next().unwrap_or_default().to_owned();
                let path = parts.next().unwrap_or_default().to_owned();
                let mut headers = Vec::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                        break;
                    }
                    if let Some((k, v)) = line.trim_end().split_once(':') {
                        headers.push((k.to_lowercase(), v.trim().to_owned()));
                    }
                }
                let length = headers
                    .iter()
                    .find(|(k, _)| k == "content-length")
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                let mut data = vec![0; length];
                let _ = reader.read_exact(&mut data);
                log.lock().unwrap().push((method, path, headers, data));
                let mut out = &stream;
                let _ = write!(
                    out,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (port, seen)
    }

    const LISTING: &str =
        r#"{"format":1,"published":"https://example.com/templates.json","templates":["acme-pad"]}"#;

    fn target(port: u16) -> Target {
        Target {
            index_url: format!("http://127.0.0.1:{port}/templates.json"),
            api: format!("http://127.0.0.1:{port}/api/upload"),
            published: String::new(),
            templates: Vec::new(),
        }
    }

    #[test]
    fn ids_follow_the_repository_rule() {
        assert!(is_valid_id("cosmox-t16"));
        assert!(!is_valid_id("Cosmox"));
        assert!(!is_valid_id("a--b"));
        assert!(!is_valid_id("-a"));
        assert!(!is_valid_id("a-"));
        assert!(!is_valid_id(""));
    }

    #[test]
    fn the_suggested_id_is_vendor_and_name() {
        assert_eq!(
            suggested_id(Some("Cosmox"), "T16 - imported"),
            "cosmox-t16-imported"
        );
        assert_eq!(suggested_id(None, "Pad  Ü!"), "pad");
        assert!(is_valid_id(&suggested_id(Some(" A_b "), "c")));
    }

    #[test]
    fn a_target_is_shown_without_the_usual_file_name() {
        let mut t = target(8766);
        assert_eq!(t.shown(), "http://127.0.0.1:8766");
        t.index_url = "http://127.0.0.1:8766/other.json".into();
        assert_eq!(t.shown(), "http://127.0.0.1:8766/other.json");
    }

    #[test]
    fn a_local_server_is_a_target() {
        let (port, seen) = stub(200, LISTING);
        let url = format!("http://127.0.0.1:{port}/templates.json");
        let t = probe(&url).unwrap();
        assert_eq!(t.index_url, url);
        assert_eq!(t.api, format!("http://127.0.0.1:{port}/api/upload"));
        assert_eq!(t.published, "https://example.com/templates.json");
        assert_eq!(t.templates, vec!["acme-pad"]);
        assert_eq!(seen.lock().unwrap()[0].1, "/api/upload");
    }

    #[test]
    fn a_local_server_s_templates_are_those_of_the_repository_it_publishes() {
        let (port, _) = stub(
            200,
            r#"{"format": 1, "published": "https://example.com/templates.json", "templates": []}"#,
        );
        let local = format!("http://127.0.0.1:{port}/templates.json");
        assert_eq!(published(&local), "https://example.com/templates.json");
        // One that doesn't say, and a remote one: their own address.
        let (port, _) = stub(404, "");
        let local = format!("http://127.0.0.1:{port}/templates.json");
        assert_eq!(published(&local), local);
        let remote = "https://example.org/templates.json";
        assert_eq!(published(remote), remote);
    }

    #[test]
    fn a_server_that_does_not_answer_is_no_target() {
        let (port, _) = stub(404, "{}");
        assert!(probe(&format!("http://127.0.0.1:{port}/templates.json")).is_err());
        let (port, _) = stub(200, "not json");
        assert!(probe(&format!("http://127.0.0.1:{port}/templates.json")).is_err());
    }

    #[test]
    fn the_same_server_by_two_names_counts_once() {
        let (port, _) = stub(200, LISTING);
        let found = targets(&[
            format!("http://127.0.0.1:{port}/templates.json"),
            format!("http://localhost:{port}/templates.json"),
        ]);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn remote_repositories_are_never_probed() {
        assert!(targets(&["https://example.com/templates.json".to_owned()]).is_empty());
        assert!(targets(&["http://example.com:1/templates.json".to_owned()]).is_empty());
    }

    #[test]
    fn a_source_matches_by_published_or_own_url() {
        let (port, _) = stub(200, LISTING);
        let found = targets(&[format!("http://127.0.0.1:{port}/templates.json")]);
        assert_eq!(
            matching(&found, "https://example.com/templates.json").len(),
            1
        );
        assert_eq!(
            matching(&found, &format!("http://127.0.0.1:{port}/templates.json")).len(),
            1
        );
        assert!(matching(&found, "https://other.example/templates.json").is_empty());
    }

    #[test]
    fn a_push_sends_the_zip_and_reads_the_answer() {
        let (port, seen) = stub(
            200,
            r#"{"id":"acme-pad","created":true,"problems":[],"warnings":["w"],"ignored":["x"]}"#,
        );
        let zip = vec![1u8, 2, 3, 0, 255];
        let pushed = push(&target(port), "acme-pad", zip.clone()).unwrap();
        assert_eq!(pushed.id, "acme-pad");
        assert!(pushed.created);
        assert_eq!(pushed.warnings, vec!["w"]);
        assert_eq!(pushed.ignored, vec!["x"]);
        let seen = seen.lock().unwrap();
        let (method, path, headers, body) = &seen[0];
        assert_eq!(method, "PUT");
        assert_eq!(path, "/api/upload/acme-pad");
        let header = |n: &str| {
            headers
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(header("content-type"), Some("application/zip"));
        assert_eq!(header("content-length"), Some("5"));
        assert_eq!(body, &zip);
    }

    #[test]
    fn a_refused_push_says_why() {
        let (port, _) = stub(400, r#"{"error":"bad zip"}"#);
        let e = push(&target(port), "acme-pad", vec![0]).unwrap_err();
        assert!(e.contains("bad zip"), "{e}");
    }

    #[test]
    fn an_id_against_the_rule_is_never_sent() {
        let (port, seen) = stub(200, "{}");
        assert!(push(&target(port), "Bad Id", vec![0]).is_err());
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn an_answer_without_lists_has_none() {
        let (port, _) = stub(200, r#"{"id":"acme-pad","created":false}"#);
        let pushed = push(&target(port), "acme-pad", vec![0]).unwrap();
        assert!(!pushed.created);
        assert!(
            pushed.problems.is_empty() && pushed.warnings.is_empty() && pushed.ignored.is_empty()
        );
    }

    #[test]
    fn a_stopped_server_is_an_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(push(&target(port), "acme-pad", vec![0]).is_err());
    }
}
