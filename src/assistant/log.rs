//! The app's log, on stderr. `RUST_LOG` chooses what it says, but no value of it lets out an
//! API key: people post their log with a bug report.

use env_logger::{Builder, Env, Logger};
use log::{Level, Log, Metadata, Record};

/// The crates that carry the requests to the providers, from the calls down to the
/// connection. At trace level `ureq_proto` logs every byte of a request, its key too, and
/// `reqwest` has code that can; from debug up they leave the keys out. The whole crates, for
/// a later version that logs them elsewhere.
const CARRIERS: [&str; 9] = [
    "anthropic",
    "h2",
    "hyper",
    "hyper_util",
    "reqwest",
    "rustls",
    "tower_http",
    "ureq",
    "ureq_proto",
];

/// Lets everything through to `L` but what could hold a key. It stands before the logger, as
/// a filter in it would give way to a more precise one in `RUST_LOG`.
struct KeyGuard<L>(L);

/// Starts the log: what `RUST_LOG` says, or else `filter`.
pub fn init(filter: &str) {
    let logger = Builder::from_env(Env::default().default_filter_or(filter)).build();
    let level = logger.filter();
    if log::set_boxed_logger(Box::new(KeyGuard::<Logger>(logger))).is_ok() {
        log::set_max_level(level);
    }
}

/// The record could hold a key.
fn may_hold_key(metadata: &Metadata) -> bool {
    let of = |name: &str| {
        let rest = metadata.target().strip_prefix(name);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    };
    metadata.level() == Level::Trace && CARRIERS.into_iter().any(of)
}

impl<L: Log> Log for KeyGuard<L> {
    fn enabled(&self, metadata: &Metadata) -> bool {
        !may_hold_key(metadata) && self.0.enabled(metadata)
    }

    fn log(&self, record: &Record) {
        if !may_hold_key(record.metadata()) {
            self.0.log(record);
        }
    }

    fn flush(&self) {
        self.0.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::testing::{Answer, answers, key, says, send, server};
    use crate::assistant::{claude, openai};
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// Asks for all there is, as precisely as can be.
    const ALL: &str = "trace,ureq_proto=trace,ureq_proto::util=trace,ureq=trace,\
                       reqwest=trace,reqwest::connect=trace,hyper=trace,hyper_util=trace";
    const KEY: &str = "sk-fake-key-of-the-log-test-0123456789";

    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Write for Written {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Written {
        /// What is written so far, taken out.
        fn take(&self) -> String {
            let written = std::mem::take(&mut *self.0.lock().unwrap());
            String::from_utf8_lossy(&written).into_owned()
        }

        /// The app's logger, each line after its thread.
        fn logger(&self) -> Logger {
            Builder::new()
                .parse_filters(ALL)
                .target(env_logger::Target::Pipe(Box::new(self.clone())))
                .format(|out, record| {
                    let thread = std::thread::current().id();
                    writeln!(out, "{thread:?} {} {}", record.target(), record.args())
                })
                .build()
        }
    }

    /// Logs to both sides while it is on: what the guard lets through, and all there is.
    struct Both {
        on: Arc<AtomicBool>,
        guarded: KeyGuard<Logger>,
        open: Logger,
    }

    impl Log for Both {
        fn enabled(&self, _: &Metadata) -> bool {
            self.on.load(Ordering::Relaxed)
        }

        fn log(&self, record: &Record) {
            if self.enabled(record.metadata()) {
                self.guarded.log(record);
                self.open.log(record);
            }
        }

        fn flush(&self) {}
    }

    /// Whether `log` holds the key, also cut over the lines of a dump: 16 bytes a line, in
    /// hexadecimal then as text.
    fn holds_key(log: &str) -> bool {
        let mut dumps = BTreeMap::<&str, String>::new();
        for line in log.lines() {
            let thread = line.split(' ').next().unwrap_or_default();
            let end = line.char_indices().nth_back(15).map_or(0, |(at, _)| at);
            dumps.entry(thread).or_default().push_str(&line[end..]);
        }
        log.contains(KEY) || dumps.values().any(|dump| dump.contains(KEY))
    }

    #[test]
    fn no_key_is_logged_whatever_is_asked_for() {
        let (guarded, open) = (Written::default(), Written::default());
        let on = Arc::new(AtomicBool::new(true));
        let both = Both {
            on: on.clone(),
            guarded: KeyGuard(guarded.logger()),
            open: open.logger(),
        };
        // The only test with a logger: there is one for them all.
        log::set_boxed_logger(Box::new(both)).unwrap();
        log::set_max_level(log::LevelFilter::Trace);

        let list = Answer::new(200, r#"{"data": []}"#);
        let (address, requests) = server(vec![answers("Hi."), list]);
        let mut chat = openai::OpenAiChat::new(&address, Some(key(KEY)), "m", "", vec![]);
        send(&mut chat, says("Hello")).unwrap();
        openai::models(&address, Some(key(KEY))).unwrap();
        for request in requests.iter().take(2) {
            assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        }
        let (kept, all) = (guarded.take(), open.take());
        assert!(holds_key(&all), "ureq logs no key anymore: {all}");
        assert!(!holds_key(&kept), "{kept}");
        // What helps is still there.
        assert!(kept.contains("ureq::run") && kept.contains("chat/completions"));

        let (address, requests) = server(vec![claude::tests::answers("Hi.")]);
        let mut chat = claude::tests::chat_with(key(KEY), address, vec![]);
        send(&mut chat, says("Hello")).unwrap();
        let request = requests.recv().unwrap();
        assert_eq!(request["authorization"], format!("Bearer {KEY}"));
        let (kept, all) = (guarded.take(), open.take());
        on.store(false, Ordering::Relaxed);
        log::set_max_level(log::LevelFilter::Off);
        assert!(
            all.contains("reqwest") || all.contains("hyper_util"),
            "{all}"
        );
        assert!(!holds_key(&kept), "{kept}");
    }

    #[test]
    fn a_precise_filter_doesn_t_open_what_is_guarded() {
        let guard = KeyGuard(Written::default().logger());
        let enabled = |target, level| {
            let metadata = Metadata::builder().target(target).level(level).build();
            guard.enabled(&metadata)
        };
        for target in [
            "ureq_proto::util",
            "ureq_proto",
            "reqwest::connect",
            "anthropic::http::body",
        ] {
            assert!(!enabled(target, Level::Trace), "{target}");
            assert!(enabled(target, Level::Debug), "{target}");
        }
        // Another crate, and the app itself.
        assert!(enabled("ureq_protocol", Level::Trace));
        assert!(enabled("artwork_creator::assistant", Level::Trace));
    }
}
