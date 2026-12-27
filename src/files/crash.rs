//! Crash reports: a text file for each panic, saying where it happened and with what, and
//! for an error of the window or the graphics that closes the app.
//!
//! The message goes to stderr, which nobody sees when the app is started from the
//! desktop, and which Windows release builds don't have. So it is also written, with a
//! panic's backtrace, the app's version and the plugins loaded, into the `crashes` folder of the
//! app's data folder. It stays there: nothing is sent.
//!
//! Only the app's own panics are seen: a plugin library has a panic hook of its own (its
//! SDK turns its panics into errors), and a fault in native code (a segmentation fault)
//! is not a panic. A panic in a background thread is written too, though the app goes on.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many reports are kept, the newest ones.
const KEPT: usize = 20;
/// What a report's file name starts and ends with, its time and process in between.
const PREFIX: &str = "crash-";
const SUFFIX: &str = ".txt";

/// The folder holding the reports: in the app's data folder.
pub fn root() -> Option<PathBuf> {
    crate::data_dir().map(|d| d.join("crashes"))
}

/// Writes a report in `dir` for each panic from now on, after the usual message.
pub fn install(dir: PathBuf) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture();
        record(
            &dir,
            &format!("{info}\n\n{backtrace}"),
            thread.name().unwrap_or("unnamed"),
        );
    }));
}

/// Writes a report in `dir` for `error`, of the window or the graphics, that closed the
/// app. What the system said of it may be on stderr only: the window library gives no
/// more than an exit code when it loses the display.
pub fn closed_by(dir: &Path, error: &dyn std::fmt::Display) {
    record(
        dir,
        &format!("The app closed on an error: {error}\n"),
        "main",
    );
}

/// Writes a report in `dir` and says on stderr where it is. It may not panic: a panic in
/// the hook aborts the app. `eprintln` does when stderr is closed.
fn record(dir: &Path, what: &str, thread: &str) {
    let text = report(what, thread, &crate::render::effects::loaded_plugins());
    let _ = match write(dir, &text) {
        Ok(path) => writeln!(std::io::stderr(), "crash report: {}", path.display()),
        Err(e) => writeln!(std::io::stderr(), "cannot write a crash report: {e}"),
    };
}

/// The text of a report.
fn report(what: &str, thread: &str, plugins: &[String]) -> String {
    let plugins = if plugins.is_empty() {
        "none".to_owned()
    } else {
        plugins.join(", ")
    };
    format!(
        "Artwork Creator {} ({} {}, {} build)\nThread: {thread}\nPlugins: {plugins}\n\n{what}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    )
}

/// Writes `text` as a new report in `dir`, and removes the oldest ones past `KEPT`.
fn write(dir: &Path, text: &str) -> std::io::Result<PathBuf> {
    // Tells apart two panics of the same second.
    static COUNT: AtomicU32 = AtomicU32::new(0);
    fs::create_dir_all(dir)?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = dir.join(format!(
        "{PREFIX}{secs:010}-{}-{:03}{SUFFIX}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?
        .write_all(text.as_bytes())?;
    prune(dir);
    Ok(path)
}

/// Removes the oldest reports of `dir` past `KEPT`; other files are left alone.
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    // By name, so by time.
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX))
        .collect();
    names.sort_unstable();
    let extra = names.len().saturating_sub(KEPT);
    for name in names.iter().take(extra) {
        fs::remove_file(dir.join(name)).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `panics_with_the_hook` writes its reports.
    const DIR_VAR: &str = "ARTWORK_CRASH_TEST_DIR";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-crash-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        dir
    }

    fn reports(dir: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = (fs::read_dir(dir).unwrap().flatten())
            .map(|e| e.path())
            .collect();
        found.sort();
        found
    }

    /// Run by `a_panic_leaves_a_report` in a process of its own: the hook is the whole
    /// process's, so the other tests' too.
    #[test]
    #[ignore = "run by a_panic_leaves_a_report"]
    fn panics_with_the_hook() {
        if let Some(dir) = std::env::var_os(DIR_VAR) {
            install(dir.into());
            panic!("the dots are too round");
        }
    }

    #[test]
    fn a_panic_leaves_a_report() {
        let dir = temp_dir("hook");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["files::crash::tests::panics_with_the_hook", "--exact"])
            .args(["--ignored", "--nocapture"])
            .env(DIR_VAR, &dir)
            .output()
            .unwrap();
        assert!(!out.status.success());
        // The usual message is still there.
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("the dots are too round"), "{stderr}");
        let found = reports(&dir);
        assert_eq!(found.len(), 1);
        let text = fs::read_to_string(&found[0]).unwrap();
        for part in [
            env!("CARGO_PKG_VERSION"),
            "the dots are too round",
            "crash.rs:",
            "Plugins: none",
        ] {
            assert!(text.contains(part), "no {part:?} in {text}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_report_names_the_thread_and_the_plugins() {
        let plugins = ["Halftone 1.4.0".to_owned(), "Relief 1.0.0".to_owned()];
        let text = report("panicked at x.rs:1:2:\noops", "main", &plugins);
        assert!(text.contains("Thread: main\n"));
        assert!(text.contains("Plugins: Halftone 1.4.0, Relief 1.0.0\n"));
        assert!(text.ends_with("\n\npanicked at x.rs:1:2:\noops"));
    }

    #[test]
    fn an_error_that_closes_the_app_leaves_a_report() {
        let dir = temp_dir("closed");
        closed_by(&dir, &"the display is gone");
        let found = reports(&dir);
        assert_eq!(found.len(), 1);
        let text = fs::read_to_string(&found[0]).unwrap();
        assert!(text.contains("The app closed on an error: the display is gone"));
        assert!(text.contains(env!("CARGO_PKG_VERSION")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_newest_reports_are_kept() {
        let dir = temp_dir("prune");
        fs::create_dir_all(&dir).unwrap();
        for i in 0..KEPT {
            fs::write(dir.join(format!("{PREFIX}{i:010}-1-000{SUFFIX}")), "").unwrap();
        }
        fs::write(dir.join("a note.txt"), "").unwrap();
        let new = write(&dir, "new").unwrap();
        let found = reports(&dir);
        assert_eq!(found.len(), KEPT + 1);
        assert!(found.contains(&new) && found.contains(&dir.join("a note.txt")));
        assert!(!found.contains(&dir.join(format!("{PREFIX}{:010}-1-000{SUFFIX}", 0))));
        fs::remove_dir_all(&dir).unwrap();
    }
}
