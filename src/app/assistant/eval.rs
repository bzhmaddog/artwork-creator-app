//! Asks a model for the same changes to an artwork each time, to judge what it makes of them:
//! `make assistant-eval` (see docs/testing.md). Its own tests answer from this computer.

use std::io::{BufRead, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::tests::{Window, text_of};
use super::*;
use crate::assistant::settings::{Provider, check_address};
use crate::assistant::testing::{Answer, answers, calls, server};
use crate::assistant::{check, probe};
use crate::document::TemplateCopy;
use crate::ui::tour::TEMPLATE_ID;

/// Something to ask for, and what a good result is.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    /// Names its files.
    name: String,
    /// The tool calls that make the artwork it starts from.
    setup: Vec<(String, Value)>,
    request: String,
    /// What to look for, for who judges the result.
    expect: String,
}

fn requests() -> Vec<Request> {
    serde_json::from_str(include_str!("../../../tests/assistant/requests.json")).unwrap()
}

/// What the requests to a model came to, kept with their files: a later run asks only for what
/// is missing.
#[derive(Serialize, Deserialize)]
struct Results {
    model: String,
    address: String,
    outcomes: Vec<Outcome>,
}

/// What a request came to.
#[derive(Serialize, Deserialize)]
struct Outcome {
    /// The name of its files.
    name: String,
    request: Request,
    line: String,
    /// How many the check found.
    problems: usize,
    /// It ended before it was done.
    failed: bool,
    /// The model had its say, even if only to refuse: not asked again.
    settled: bool,
    tokens: u64,
}

impl Results {
    const FILE: &str = "results.json";

    /// Those of `model` at `address` in the folder `out`; none when there is no such folder.
    fn read(out: &Path, model: &str, address: &str) -> Result<Self, String> {
        let shown = out.display();
        if !out.exists() {
            return Ok(Self {
                model: model.to_owned(),
                address: address.to_owned(),
                outcomes: Vec::new(),
            });
        }
        let read = std::fs::read(out.join(Self::FILE)).map_err(|e| e.to_string());
        let read = read.and_then(|json| serde_json::from_slice(&json).map_err(|e| e.to_string()));
        let results: Self = read.map_err(|why| {
            format!("{shown} has earlier results that can't be read ({why}): move it or delete it")
        })?;
        if results.model != model || results.address != address {
            let Self { model, address, .. } = results;
            return Err(format!(
                "{shown} has the results of {model} at {address}: move it or delete it"
            ));
        }
        Ok(results)
    }

    fn of(&self, name: &str, request: &Request) -> Option<&Outcome> {
        let is_it = |o: &&Outcome| o.name == name && o.request == *request;
        self.outcomes.iter().find(is_it)
    }

    /// Adds `outcome`, in place of an earlier one of the same name, and writes them all.
    fn add(&mut self, mut outcome: Outcome, out: &Path) -> std::io::Result<()> {
        if let Some(i) = self.outcomes.iter().position(|o| o.name == outcome.name) {
            outcome.tokens += self.outcomes.remove(i).tokens;
        }
        self.outcomes.push(outcome);
        self.outcomes.sort_by(|a, b| a.name.cmp(&b.name));
        self.write(out)
    }

    fn write(&self, out: &Path) -> std::io::Result<()> {
        // Whole or not at all: they are paid for.
        let new = out.join("results.new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(new, out.join(Self::FILE))?;
        let lines = self.outcomes.iter().map(|o| format!("{}\n", o.line));
        std::fs::write(out.join("summary.txt"), lines.collect::<String>())
    }

    /// What `requests`, each with its name, came to.
    fn sum_up(&self, requests: &[(String, &Request)]) -> String {
        let (mut sound, mut tokens) = (0, 0);
        let (mut failed, mut missing) = (Vec::new(), Vec::new());
        for (name, request) in requests {
            let Some(outcome) = self.of(name, request) else {
                missing.push(&**name);
                continue;
            };
            tokens += outcome.tokens;
            if outcome.failed {
                failed.push(&**name);
            } else if outcome.problems == 0 {
                sound += 1;
            }
        }
        let mut text = format!(
            "The check finds nothing in {sound} of {}; {} tokens in all.\n",
            requests.len(),
            i18n::grouped(tokens)
        );
        for (what, names) in [("Failed", failed), ("Not asked yet", missing)] {
            if !names.is_empty() {
                text.push_str(&format!("{what}: {}.\n", names.join(", ")));
            }
        }
        text
    }
}

/// The others would fail for the same reason.
fn stops_all(failure: &Failure) -> bool {
    use Failure::*;
    matches!(failure, Key | Credit | NoModel | TooMany)
}

/// It ended so because of what the model did.
fn is_the_model_s(failure: &Failure) -> bool {
    use Failure::*;
    matches!(failure, Refused | CutOff | TooLong | Rounds)
}

/// A project on the tour's template, with what `request` starts from.
fn prepared(request: &Request) -> Window {
    let mut w = Window::new(Vec::new());
    let ctx = w.ctx.clone();
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    w.app.templates = template::scan(&templates);
    let copy = TemplateCopy::of(w.app.installed(TEMPLATE_ID).unwrap()).unwrap();
    w.app.start_project(TEMPLATE_ID.to_owned(), copy);
    w.frames(2);
    for (tool, input) in &request.setup {
        let done = w.app.run_call(&ctx, &call(tool, input.clone()));
        let done = done.expect("a call that asks the user nothing").result;
        assert!(!done.error, "{}: {}", request.name, text_of(&done));
    }
    w.frames(2);
    w.app.history.reset(&w.app.doc);
    w
}

fn call(tool: &str, input: Value) -> Call {
    Call {
        id: String::new(),
        name: tool.to_owned(),
        input: Ok(input),
    }
}

/// Names a folder after the provider and the model.
fn folder(settings: &Settings) -> String {
    let model = settings.model.trim();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    let model = model.replace(|c| !plain(c), "-");
    format!("{}-{model}", settings.provider.map_or("", Provider::id))
}

impl Window {
    /// What the artwork check finds.
    fn problems(&self) -> Vec<check::Finding> {
        check::artwork(&self.app.doc, &self.app.elements())
    }

    /// Writes the project, a picture of its page and what was said to files named `path`, but
    /// for their ends.
    fn keep(&mut self, request: &Request, path: &Path) -> Result<(), String> {
        let ctx = self.ctx.clone();
        let check = self.app.run_call(&ctx, &call(tools::CHECK, json!({})));
        let check = check.ok_or("the check asked the user something")?;
        let app = &self.app;
        let to = |end: &str| PathBuf::from(format!("{}.{end}", path.display()));
        crate::files::project::save(&app.doc, &app.export_settings, &to("artwork"))?;

        let [w, h] = app.doc.page_mm();
        let dpi = Picture::dpi([w, h], [w, h]);
        let picture = Picture {
            scene: app.scene(dpi, [true; template::KINDS]),
            dpi,
            area: [0.0, 0.0, w, h],
        };
        let failed = |e: std::io::Error| e.to_string();
        std::fs::write(to("jpg"), picture.draw()?).map_err(failed)?;

        let entry = self.last();
        let changes: Vec<&str> = entry.changes.iter().map(|(line, _)| &**line).collect();
        let text = format!(
            "Asked: {}\nExpected: {}\n\nEnded: {}\nAnswer: {}\n\nChanges:\n{}\n\nCheck: {}\n",
            request.request,
            request.expect,
            ended(entry),
            entry.answer,
            changes.join("\n"),
            text_of(&check.result),
        );
        std::fs::write(to("txt"), text).map_err(failed)
    }
}

fn ended(entry: &Entry) -> String {
    (entry.problem.as_ref()).map_or_else(|| "done".to_owned(), Failure::text)
}

/// Asks the model of `settings` for each of `requests` that has no result yet in the folder
/// `out`, once `input` agrees to it, and keeps there what it did. `say` is told how it goes.
fn evaluate(
    mut settings: Settings,
    keys: Option<Arc<Store>>,
    requests: &[Request],
    out: &Path,
    input: &mut dyn BufRead,
    say: &mut dyn Write,
) -> Result<(), String> {
    let failed = |e: std::io::Error| e.to_string();
    let provider = settings.provider.ok_or("no provider")?;
    let address = assistant::address(provider, &settings.address);
    check_address(address).map_err(|problem| problem.text())?;
    let mut results = Results::read(out, settings.model.trim(), address)?;
    let requests: Vec<(String, &Request)> = (requests.iter().enumerate())
        .map(|(i, request)| (format!("{:02}-{}", i + 1, request.name), request))
        .collect();
    let is_settled = |(name, request): &&(String, &Request)| {
        results.of(name, request).is_some_and(|o| o.settled)
    };
    let (settled, to_ask): (Vec<_>, Vec<_>) = requests.iter().partition(is_settled);
    if !settled.is_empty() {
        let (settled, count) = (settled.len(), requests.len());
        let out = out.display();
        writeln!(say, "{settled} of {count} have their result in {out}.").map_err(failed)?;
    }
    if to_ask.is_empty() {
        return write!(say, "{}{TO_JUDGE}", results.sum_up(&requests)).map_err(failed);
    }
    write!(
        say,
        "This tests {} at {address}, then sends it {} requests, each in up to \
         {ROUNDS} rounds of tools.\nIt costs money where the provider charges for its models.\n\
         The results go in {}.\nType yes to start: ",
        settings.model,
        to_ask.len(),
        out.display()
    )
    .and_then(|()| say.flush())
    .map_err(failed)?;
    let mut answer = String::new();
    input.read_line(&mut answer).map_err(failed)?;
    if answer.trim() != "yes" {
        return writeln!(say, "Nothing was sent.").map_err(failed);
    }

    // As Test in Preferences, which says whether it is shown pictures.
    let key = assistant::read_key(&settings, keys.as_deref()).map_err(|f| f.text())?;
    let tested = probe::test(&settings, key, &AtomicBool::new(false));
    tested.connected.map_err(|f| f.text())?;
    if !tested.tools {
        return Err(tr!("ASSISTANT_NO_TOOLS").to_owned());
    }
    (settings.sees_images, settings.images_tested) = (tested.images, true);
    let images = if tested.images { "sees" } else { "doesn't see" };
    writeln!(say, "It can use tools, and {images} pictures.").map_err(failed)?;
    if provider == Provider::Ollama {
        let context = tested
            .context
            .map_or("not known".to_owned(), |n| n.to_string());
        let needed = probe::CONTEXT_NEEDED;
        writeln!(say, "Its context: {context}; it needs {needed} tokens.").map_err(failed)?;
    }

    std::fs::create_dir_all(out).map_err(failed)?;
    results.write(out).map_err(failed)?;
    for (name, request) in to_ask {
        writeln!(say, "{name}...").map_err(failed)?;
        let mut w = prepared(request);
        w.app.assistant_settings = settings.clone();
        w.app.assistant_keys = keys.clone();
        w.app.assistant = Assistant::new(keys.clone());
        w.app.assistant.here = Arc::new(Here::nothing);
        w.ask(&request.request);
        while w.app.assistant_running() {
            w.frames(1);
            std::thread::sleep(Duration::from_millis(10));
        }
        w.keep(request, &out.join(name))?;
        let (problems, tokens) = (w.problems().len(), w.app.assistant.tokens);
        let entry = w.last();
        let line = format!(
            "{name}: {}, {}, {}, {problems} found by the check",
            ended(entry),
            tr_n!("ASSISTANT_CHANGES", entry.changes.len()),
            tr!("ASSISTANT_TOKENS", n = i18n::grouped(tokens)),
        );
        writeln!(say, "{line}").map_err(failed)?;
        let problem = entry.problem.as_ref();
        let outcome = Outcome {
            name: name.clone(),
            request: (*request).clone(),
            line,
            problems,
            failed: problem.is_some(),
            settled: problem.is_none_or(is_the_model_s),
            tokens,
        };
        // Each at once: what is paid for is kept if the next one is interrupted.
        results.add(outcome, out).map_err(failed)?;
        if let Some(failure) = problem.filter(|f| stops_all(f)) {
            write!(say, "{}", results.sum_up(&requests)).map_err(failed)?;
            return Err(format!(
                "Stopped, as the others would fail too: {} Run it again to go on from there.",
                failure.text()
            ));
        }
    }
    write!(say, "{}{TO_JUDGE}", results.sum_up(&requests)).map_err(failed)
}

const TO_JUDGE: &str = "Look at each picture and answer: a model that did what was expected, with \
                        nothing found by the check, in 14 of 17 goes in RECOMMENDED \
                        (src/assistant/probe.rs).\n";

/// Runs it for `make assistant-eval`, which names the provider and the model.
#[test]
#[ignore = "it costs money"]
fn assistant_eval() {
    let var = |name: &str| std::env::var(format!("ASSISTANT_EVAL_{name}")).unwrap_or_default();
    let (id, model) = (var("PROVIDER"), var("MODEL"));
    if id.is_empty() {
        return;
    }
    let known = Provider::ALL.map(Provider::id).join(", ");
    let provider = Provider::from_id(&id);
    let provider = provider.unwrap_or_else(|| panic!("no provider {id:?}: one of {known}"));
    assert!(!model.trim().is_empty(), "MODEL is missing");
    let settings = Settings {
        provider: Some(provider),
        model,
        address: var("ADDRESS"),
        ..Settings::default()
    };
    // Where the app keeps those set in Preferences: they are had from nowhere else.
    let keys = crate::data_dir().map(|dir| Arc::new(Store::system(&dir)));
    let out = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tmp/assistant-eval")
        .join(folder(&settings));
    let (mut input, mut say) = (std::io::stdin().lock(), std::io::stdout());
    let ended = evaluate(settings, keys, &requests(), &out, &mut input, &mut say);
    if let Err(why) = ended {
        panic!("{why}");
    }
}

#[test]
fn each_request_starts_from_a_sound_artwork() {
    let requests = requests();
    assert_eq!(requests.len(), 17);
    let names: std::collections::BTreeSet<&str> = requests.iter().map(|r| &*r.name).collect();
    assert_eq!(names.len(), 17, "a name twice");
    for request in &requests {
        let is_plain = |c: char| c.is_ascii_lowercase() || c == '-';
        assert!(request.name.chars().all(is_plain), "{}", request.name);
        assert!(!request.request.is_empty() && !request.expect.is_empty());
        // Every call of its setup is accepted.
        let w = prepared(request);
        assert_eq!(w.app.doc.template.as_deref(), Some(TEMPLATE_ID));
        assert!(!w.app.elements().is_empty() && !w.app.history.can_undo());
        assert_eq!(w.app.doc.layers.is_empty(), request.setup.is_empty());
        // Only the one about it starts with something to fix.
        let to_fix = request.name == "fix-the-check";
        assert_eq!(!w.problems().is_empty(), to_fix, "{}", request.name);
    }
}

/// A new folder's path, and settings for a server on this computer that gives `answers`, with
/// a key for it.
fn local(name: &str, answers: Vec<Answer>) -> (PathBuf, Settings, Arc<Store>, Receiver<Value>) {
    let dir = std::env::temp_dir().join(format!("artwork-eval-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let (address, asked) = server(answers);
    let keys = Store::file(dir.join("keys.json"));
    keys.set_for(Provider::Other.id(), &address, SECRET)
        .unwrap();
    let settings = Settings {
        provider: Some(Provider::Other),
        model: "maker/a-model:7b".into(),
        address: format!("{address}/v1"),
        ..Settings::default()
    };
    (dir, settings, Arc::new(keys), asked)
}

const SECRET: &str = "sk-secret";

#[test]
fn what_the_model_did_is_kept() {
    let title = json!({"content": "NEON CITY", "x": 148.5, "y": 35, "size_pt": 40});
    let answers = vec![
        // The test of what it can do.
        calls("set_number", &json!({"number": 7})),
        answers("Red"),
        calls("add_text", &title),
        answers("The title is there."),
        Answer::new(500, format!("no more for {SECRET}")),
    ];
    let (dir, settings, keys, asked) = local("kept", answers);
    let out = dir.join(folder(&settings));
    assert_eq!(out.file_name().unwrap(), "other-maker-a-model-7b");
    let all = requests();
    let mut said = Vec::new();
    evaluate(
        settings,
        Some(keys),
        &all[..2],
        &out,
        &mut &b"yes\n"[..],
        &mut said,
    )
    .unwrap();

    let asked: Vec<Value> = asked.try_iter().collect();
    assert_eq!(asked.len(), 5);
    let bearer = format!("Bearer {SECRET}");
    assert!(asked.iter().all(|a| a["authorization"] == *bearer));
    // As in the app, with the pictures that the test found it sees.
    let first = asked[2]["body"].to_string();
    assert!(first.contains(&all[0].request) && first.contains(tools::LOOK));
    // The second starts another conversation.
    let second = asked[4]["body"].to_string();
    assert!(second.contains(&all[1].request) && !second.contains(&all[0].request));

    let doc = crate::files::project::load(&out.join("01-title.artwork"))
        .unwrap()
        .doc;
    let texts = doc
        .leaves()
        .into_iter()
        .filter_map(|l| l.layer.text.as_ref());
    assert_eq!(
        texts.map(|t| &*t.content).collect::<Vec<_>>(),
        ["NEON CITY"]
    );
    let picture = image::open(out.join("01-title.jpg")).unwrap();
    assert_eq!(picture.width().max(picture.height()), 1568);
    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    let kept = read("01-title.txt");
    for part in [
        &*all[0].request,
        &all[0].expect,
        "The title is there.",
        "No problem found.",
    ] {
        assert!(kept.contains(part), "{part:?} not in {kept}");
    }
    let summary = read("summary.txt");
    let lines: Vec<&str> = summary.lines().collect();
    assert!(
        lines[0].starts_with("01-title: done, 1 change"),
        "{summary}"
    );
    // One that failed doesn't end the others, and is kept too.
    assert!(
        lines[1].starts_with("02-palette: ") && lines[1].contains("500"),
        "{summary}"
    );
    assert!(out.join("02-palette.artwork").exists());
    let said = String::from_utf8(said).unwrap();
    // Its artwork is as it was, with nothing to find: that isn't the model's doing.
    assert!(said.contains("nothing in 1 of 2"), "{said}");
    assert!(said.contains("Failed: 02-palette."), "{said}");
    assert!(said.contains("costs money") && said.contains(&*out.to_string_lossy()));
    for text in [said, summary, kept, read("02-palette.txt")] {
        assert!(!text.contains(SECRET), "{text}");
    }
    std::fs::remove_dir_all(dir).ok();
}

/// What is on offer changes, and would count in the results: the search finds no repository.
#[test]
fn no_plugin_is_on_offer() {
    let script = vec![
        calls("set_number", &json!({"number": 7})),
        answers("Red"),
        calls("search_plugins", &json!({"search": "neon"})),
        answers("There is none."),
    ];
    let (dir, settings, keys, asked) = local("plugins", script);
    run(&settings, &keys, &requests()[..1], &dir.join("results"))
        .0
        .unwrap();
    let last = asked.try_iter().last().unwrap()["body"]["messages"].to_string();
    assert!(last.contains("the user has no plugin repository"), "{last}");
    std::fs::remove_dir_all(dir).ok();
}

/// No one is there to answer a card.
#[test]
fn a_picture_is_never_waited_for() {
    let input = json!({"prompt": "A city", "name": "City", "area": "panel"});
    let script = vec![
        calls("set_number", &json!({"number": 7})),
        answers("Red"),
        calls("make_picture", &input),
        answers("There is none."),
    ];
    let (dir, settings, keys, asked) = local("pictures", script);
    run(&settings, &keys, &requests()[..1], &dir.join("results"))
        .0
        .unwrap();
    let last = asked.try_iter().last().unwrap()["body"]["messages"].to_string();
    assert!(last.contains("pictures need a picture service"), "{last}");
    std::fs::remove_dir_all(dir).ok();
}

/// Runs `requests` with `settings`, a `yes` ready; returns how it ended and what was said.
fn run(
    settings: &Settings,
    keys: &Arc<Store>,
    requests: &[Request],
    out: &Path,
) -> (Result<(), String>, String) {
    let (mut input, mut said) = (&b"yes\n"[..], Vec::new());
    let keys = Some(keys.clone());
    let ended = evaluate(settings.clone(), keys, requests, out, &mut input, &mut said);
    (ended, String::from_utf8(said).unwrap())
}

#[test]
fn it_stops_where_the_others_would_fail_too_and_goes_on_from_there() {
    let all = requests();
    for (status, why) in [
        (401, tr!("ASSISTANT_FAILED_KEY")),
        (402, tr!("ASSISTANT_FAILED_CREDIT")),
        (404, tr!("ASSISTANT_FAILED_NO_MODEL")),
        (429, tr!("ASSISTANT_FAILED_TOO_MANY")),
    ] {
        let tested = || [calls("set_number", &json!({"number": 7})), answers("Red")];
        let mut script = Vec::from(tested());
        script.extend([answers("The first."), Answer::new(status, "")]);
        script.extend(tested());
        script.extend([answers("The second."), answers("The third.")]);
        let (dir, settings, keys, asked) = local(&format!("stops-{status}"), script);
        let out = dir.join("results");
        let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();

        let (ended, said) = run(&settings, &keys, &all[..3], &out);
        let error = ended.unwrap_err();
        assert!(error.contains(why) && error.contains("again"), "{error}");
        assert!(said.contains("nothing in 1 of 3"), "{said}");
        assert!(said.contains("Failed: 02-palette."), "{said}");
        assert!(said.contains("Not asked yet: 03-contrast."), "{said}");
        assert_eq!(asked.try_iter().count(), 4, "{status}");
        assert_eq!(read("summary.txt").lines().count(), 2);

        // Only what has no result yet is asked.
        let (ended, said) = run(&settings, &keys, &all[..3], &out);
        ended.unwrap();
        assert!(said.contains("sends it 2 requests"), "{said}");
        assert!(said.contains("nothing in 3 of 3"), "{said}");
        assert!(!said.contains("Failed:") && !said.contains("Not asked"));
        let asked_then: Vec<Value> = asked.try_iter().collect();
        assert_eq!(asked_then.len(), 4);
        for (sent, request) in asked_then[2..].iter().zip(&all[1..]) {
            assert!(sent["body"].to_string().contains(&request.request));
        }
        assert!(read("01-title.txt").contains("The first."));
        assert!(read("02-palette.txt").contains("The second."));
        let summary = read("summary.txt");
        let names = summary.lines().map(|l| l.split(':').next().unwrap());
        let names: Vec<&str> = names.collect();
        assert_eq!(names, ["01-title", "02-palette", "03-contrast"]);

        // Nor is anything once each has one.
        let (ended, said) = run(&settings, &keys, &all[..3], &out);
        ended.unwrap();
        assert!(said.contains("nothing in 3 of 3") && !said.contains("yes"));
        // Those of another model aren't its own, though the folder can be the same.
        let another = Settings {
            model: "maker-a-model:7b".into(),
            ..settings
        };
        let (ended, _) = run(&another, &keys, &all[..3], &out);
        assert!(ended.unwrap_err().contains("maker/a-model:7b"));
        assert!(asked.try_recv().is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn a_request_that_changed_is_asked_again() {
    let mut script = Vec::new();
    for text in ["The first.", "The other."] {
        script.extend([calls("set_number", &json!({"number": 7})), answers("Red")]);
        script.push(answers(text));
    }
    let (dir, settings, keys, asked) = local("changed", script);
    let out = dir.join("results");
    let mut all = requests();
    all.truncate(1);
    run(&settings, &keys, &all, &out).0.unwrap();
    all[0].request.push_str(" In red.");
    run(&settings, &keys, &all, &out).0.unwrap();
    assert_eq!(asked.try_iter().count(), 6);
    let kept = std::fs::read_to_string(out.join("01-title.txt")).unwrap();
    assert!(kept.contains("In red.") && kept.contains("The other."));
    std::fs::remove_dir_all(dir).ok();
}

/// What the assistant places on a hole stays linked to it when it moves it, and follows the
/// template.
#[test]
fn a_ring_stays_linked_to_its_button() {
    let all = requests();
    let request = all.iter().find(|r| r.name == "button-rings").unwrap();
    let mut w = prepared(request);
    let ctx = w.ctx.clone();
    let run = |w: &mut Window, tool: &str, input: Value| {
        let done = w.app.run_call(&ctx, &call(tool, input)).unwrap().result;
        assert!(!done.error, "{}", text_of(&done));
        w.frames(2);
    };
    run(
        &mut w,
        "add_template_shape",
        json!({"shape": "t3", "margin": 1.5}),
    );
    let id = w.app.selected.unwrap();
    let y = |w: &Window| {
        let layer = w.app.doc.layer(id).unwrap();
        let formula = layer.bindings.get(&variables::Field::Y).cloned();
        (formula.unwrap(), layer.transform.center[1])
    };
    let (formula, start) = y(&w);
    assert_eq!(formula, "action_buttons_1_y");
    for n in [2.0, 5.0] {
        run(&mut w, "set_layer", json!({"id": id, "y": start + n}));
        let (formula, now) = y(&w);
        assert_eq!(formula, format!("action_buttons_1_y + {n}"));
        assert!((now - start - n).abs() < 0.01);
    }
    // The template goes with the page's center, and the ring with it.
    run(&mut w, "set_page", json!({"height": 250}));
    let (formula, now) = y(&w);
    assert_eq!(formula, "action_buttons_1_y + 5");
    assert!((now - start - 25.0).abs() < 0.01, "{start} {now}");
}

/// A ring takes the size of its hole from the template's variable, and follows it, resized or not.
#[test]
fn a_ring_follows_the_size_of_its_button() {
    let all = requests();
    let request = all.iter().find(|r| r.name == "button-rings").unwrap();
    let mut w = prepared(request);
    let ctx = w.ctx.clone();
    let holes = w.app.template_shapes();
    let (_, across) = (holes.iter().find(|s| s.key == "t3"))
        .and_then(|s| s.circle())
        .unwrap();
    let hole = |v: f32| variables::Variable {
        name: "hole_size".into(),
        value: variables::Value::Length(v),
        formula: None,
    };
    let config = &mut w.app.template_entry.as_mut().unwrap().config;
    let link = variables::Bindings::from([(variables::Field::Width, "hole_size".to_owned())]);
    config.bindings.insert("action-buttons-1".into(), link);
    config.variables = vec![hole(across)];
    w.app.doc.template_variables = vec![hole(across)];
    let run = |w: &mut Window, tool: &str, input: Value| {
        let done = w.app.run_call(&ctx, &call(tool, input)).unwrap().result;
        assert!(!done.error, "{}", text_of(&done));
        w.frames(2);
    };
    let ring = json!({"shape": "t3", "margin": 1.5});
    run(&mut w, "add_template_shape", ring);
    let id = w.app.selected.unwrap();
    let size = |w: &Window| {
        let layer = w.app.doc.layer(id).unwrap();
        let formula = |f| layer.bindings.get(&f).cloned();
        let formulas = [variables::Field::Width, variables::Field::Height].map(formula);
        (formulas, layer.shape.as_ref().unwrap().size)
    };
    let both = |formula: &str| [Some(formula.to_owned()), Some(formula.to_owned())];
    let near = |a: P2, b: f32| a.iter().all(|v| (v - b).abs() < 0.02);
    assert_eq!(size(&w).0, both("hole_size + 3"));
    run(
        &mut w,
        "set_layer",
        json!({"id": id, "width": across + 5.0}),
    );
    let (formulas, now) = size(&w);
    assert_eq!(formulas, both("hole_size + 5"));
    assert!(near(now, across + 5.0), "{now:?}");
    // The template's hole grows.
    w.app.doc.template_variables = vec![hole(across + 4.0)];
    w.frames(2);
    let (formulas, now) = size(&w);
    assert_eq!(formulas, both("hole_size + 5"));
    assert!(near(now, across + 9.0), "{now:?}");
}

/// The rings that the request asks for don't touch each other, nor a hole.
#[test]
fn the_rings_asked_for_fit_between_the_buttons() {
    let all = requests();
    let request = all.iter().find(|r| r.name == "button-rings").unwrap();
    let w = prepared(request);
    // The holes: center and radius.
    let holes: Vec<(P2, f32)> = (w.app.elements().iter())
        .filter(|e| e.kind == template::ElementKind::Holes)
        .flat_map(|e| &e.polylines)
        .map(|p| {
            let of = |axis: usize| {
                let along = p.points.iter().map(|p| p[axis]);
                (
                    along.clone().fold(f32::MAX, f32::min),
                    along.fold(f32::MIN, f32::max),
                )
            };
            let ((left, right), (top, bottom)) = (of(0), of(1));
            let center = [(left + right) / 2.0, (top + bottom) / 2.0];
            (center, (right - left) / 2.0)
        })
        .collect();
    assert_eq!(holes.len(), 9, "eight buttons and the lever");
    let buttons = holes.iter().filter(|(_, r)| (r - 15.0).abs() < 0.1);
    let buttons: Vec<P2> = buttons.map(|(center, _)| *center).collect();
    assert_eq!(buttons.len(), 8);

    // As the request says it, "a 1 mm gap" and "1 mm thick", and as it is expected.
    let mm = |text: &str, before: &str| -> f32 {
        let text = text.split(before).next().unwrap();
        text.rsplit(' ').next().unwrap().parse().unwrap()
    };
    let inside = 30.0 + 2.0 * mm(&request.request, " mm gap");
    let outside = inside + 2.0 * mm(&request.request, " mm thick");
    assert_eq!(mm(&request.expect, " mm across inside"), inside);
    assert_eq!(mm(&request.expect, " mm outside"), outside);
    for (i, a) in buttons.iter().enumerate() {
        for b in &buttons[i + 1..] {
            let apart = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!(apart > outside, "{apart} mm apart, {outside} mm across");
        }
    }
}

#[test]
fn nothing_is_sent_without_a_yes() {
    for answer in ["", "\n", "no\n", "y\n"] {
        let (dir, settings, keys, asked) = local("no", vec![Answer::new(500, "")]);
        let out = dir.join("results");
        let mut said = Vec::new();
        let mut input = answer.as_bytes();
        evaluate(
            settings,
            Some(keys),
            &requests(),
            &out,
            &mut input,
            &mut said,
        )
        .unwrap();
        assert!(
            String::from_utf8(said)
                .unwrap()
                .contains("Nothing was sent")
        );
        assert!(asked.try_recv().is_err() && !out.exists());
        std::fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn what_can_t_be_evaluated_is_said_before_the_requests() {
    let run = |name: &str, answers, address: Option<&str>, earlier: bool| {
        let (dir, mut settings, keys, asked) = local(name, answers);
        if let Some(address) = address {
            settings.address = address.into();
        }
        let out = dir.join("results");
        if earlier {
            std::fs::create_dir_all(&out).unwrap();
        }
        let mut input = &b"yes\n"[..];
        let ended = evaluate(
            settings,
            Some(keys),
            &requests(),
            &out,
            &mut input,
            &mut Vec::new(),
        );
        assert_eq!(out.exists(), earlier);
        std::fs::remove_dir_all(dir).ok();
        (ended.unwrap_err(), asked.try_iter().count())
    };
    let (why, asked) = run("tools", vec![answers("Seven.")], None, false);
    assert!(why.contains("tools") && asked == 1, "{why}");
    let (why, asked) = run("key", vec![Answer::new(401, "")], None, false);
    assert_eq!((&*why, asked), (tr!("ASSISTANT_FAILED_KEY"), 1));
    // Paid for: never written over.
    let (why, asked) = run("earlier", vec![], None, true);
    assert!(why.contains("earlier results") && asked == 0, "{why}");
    let (why, asked) = run("address", vec![], Some("http://example.com/v1"), false);
    assert_eq!((&*why, asked), (tr!("ASSISTANT_ADDRESS_PLAIN_HTTP"), 0));
}
