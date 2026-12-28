//! Printing through CUPS: the page written as a PDF, handed to `lp`.

use std::process::Command;
use std::sync::{Arc, OnceLock};

use super::Paper;
use crate::document::{Orientation, PageSize};
use crate::export::{self, ExportSettings, Progress};
use crate::i18n::tr;
use crate::render::Scene;

/// The printers CUPS knows, and its default one.
#[derive(Clone, Debug, Default)]
pub struct Printers {
    pub names: Vec<String>,
    pub default: Option<String>,
}

/// Asks CUPS for its printers; none when it isn't installed or running.
pub fn printers() -> Printers {
    let run = |args: &[&str]| {
        Command::new("lpstat")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let names = run(&["-e"])
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    // "system default destination: name"
    let default = run(&["-d"])
        .split_once(':')
        .map(|(_, name)| name.trim().to_owned())
        .filter(|n| !n.is_empty());
    Printers { names, default }
}

/// Where to print and how, picked in the Print window.
#[derive(Clone, Debug)]
pub struct PrintTo {
    pub printer: String,
    pub copies: u32,
    /// Print up to the edges of the paper, on a printer that offers it for that paper.
    pub borderless: bool,
}

impl Default for PrintTo {
    fn default() -> Self {
        Self {
            printer: String::new(),
            copies: 1,
            borderless: false,
        }
    }
}

/// What CUPS adds to a paper's name for printing it without margins.
const BORDERLESS: &str = ".Borderless";

/// The papers a printer prints without margins, asked for in the background: CUPS may
/// have to reach the printer, which takes a while when it is off.
#[derive(Clone, Debug)]
pub struct BorderlessPapers {
    printer: String,
    found: Arc<OnceLock<Vec<String>>>,
}

impl BorderlessPapers {
    /// Starts asking CUPS; `ctx` is redrawn once it answers.
    pub fn ask(printer: &str, ctx: &egui::Context) -> Self {
        let asked = Self {
            printer: printer.to_owned(),
            found: Arc::default(),
        };
        let (answer, ctx) = (asked.clone(), ctx.clone());
        std::thread::spawn(move || {
            let options = Command::new("lpoptions")
                .args(["-p", &answer.printer, "-l"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            answer.found.set(borderless_papers(&options)).ok();
            ctx.request_repaint();
        });
        asked
    }

    /// Whether these are the papers of `printer`.
    pub fn is_for(&self, printer: &str) -> bool {
        self.printer == printer
    }

    /// Whether the printer prints `paper` without margins; `None` until CUPS answers.
    pub fn offers(&self, paper: &Paper) -> Option<bool> {
        let papers = self.found.get()?;
        Some(papers.contains(&media(paper)))
    }
}

/// The papers offered without margins in what `lpoptions -l` prints, whose line for the
/// paper is "PageSize/Media Size: *A4 A4.Borderless Letter" (the default is starred).
fn borderless_papers(options: &str) -> Vec<String> {
    options
        .lines()
        .filter(|l| l.starts_with("PageSize"))
        .filter_map(|l| l.split_once(':'))
        .flat_map(|(_, papers)| papers.split_whitespace())
        .filter_map(|p| p.trim_start_matches('*').strip_suffix(BORDERLESS))
        .map(str::to_owned)
        .collect()
}

/// The paper's name for CUPS.
fn media(paper: &Paper) -> String {
    match paper.preset {
        Some(PageSize::Custom) | None => {
            let [w, h] = paper.portrait_mm();
            format!("Custom.{w:.1}x{h:.1}mm")
        }
        Some(p) => format!("{p:?}"),
    }
}

/// Arguments for `lp`: printer, copies, paper, and no scaling, so it prints at true
/// size. A landscape page is said to be: with no scaling CUPS doesn't turn it to the
/// paper, which is fed portrait, and it would print upright and cut off.
fn lp_args(to: &PrintTo, paper: &Paper, title: &str, file: &str) -> Vec<String> {
    let copies = to.copies.max(1).to_string();
    let borderless = if to.borderless { BORDERLESS } else { "" };
    let media = format!("media={}{borderless}", media(paper));
    let mut args = vec!["-d", &to.printer, "-n", &copies, "-t", title];
    args.extend(["-o", &media, "-o", "print-scaling=none"]);
    if paper.orientation() == Orientation::Landscape {
        // IPP's number for landscape.
        args.extend(["-o", "orientation-requested=4"]);
    }
    args.extend(["--", file]);
    args.into_iter().map(str::to_owned).collect()
}

/// Writes the print as a PDF, the same as the export's, and hands it to `lp`.
pub fn print(
    to: &PrintTo,
    paper: &Paper,
    scene: &Scene,
    settings: &ExportSettings,
    title: &str,
    progress: &Progress,
) -> Result<(), String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::files::scratch::dir()?.join(format!("print-{n}"));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let settings = ExportSettings {
        png: false,
        pdf: true,
        ..settings.clone()
    };
    let result = export::run(scene, &settings, &dir.join("print"), progress).and_then(|files| {
        let file = files[0].to_string_lossy().into_owned();
        let out = Command::new("lp")
            .args(lp_args(to, paper, title, &file))
            .output()
            .map_err(|e| tr!("PRINT_NO_CUPS", e = e))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(tr!(
                "PRINT_REFUSED",
                e = String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
    });
    std::fs::remove_dir_all(&dir).ok();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    impl BorderlessPapers {
        /// The answer for a printer, without asking CUPS: for tests.
        pub fn known(printer: &str, options: &str) -> Self {
            Self {
                printer: printer.to_owned(),
                found: Arc::new(OnceLock::from(borderless_papers(options))),
            }
        }

        /// A printer CUPS hasn't answered for: for tests.
        pub fn waiting(printer: &str) -> Self {
            Self {
                printer: printer.to_owned(),
                found: Arc::default(),
            }
        }
    }

    fn to(printer: &str, copies: u32) -> PrintTo {
        PrintTo {
            printer: printer.into(),
            copies,
            borderless: false,
        }
    }

    #[test]
    fn borderless_is_asked_for_with_the_paper() {
        let a4 = Paper {
            size_mm: [297.0, 210.0],
            preset: Some(PageSize::A4),
        };
        let borderless = PrintTo {
            borderless: true,
            ..to("office", 1)
        };
        let args = lp_args(&borderless, &a4, "stick", "f");
        assert!(args.contains(&"media=A4.Borderless".to_owned()), "{args:?}");
        // Still at true size, and turned to the paper.
        assert!(args.contains(&"print-scaling=none".to_owned()));
        assert!(args.contains(&"orientation-requested=4".to_owned()));
    }

    #[test]
    fn borderless_papers_are_those_the_printer_offers() {
        let options = "PageSize/Media Size: 4x6 4x6.Borderless *A4 A4.Borderless A5 Letter \
                       *Letter.Borderless Custom.WIDTHxHEIGHT\n\
                       MediaType/Media Type: *Stationery Odd.Borderless\n";
        assert_eq!(borderless_papers(options), ["4x6", "A4", "Letter"]);
        assert!(borderless_papers("").is_empty());

        let papers = BorderlessPapers::known("office", options);
        assert!(papers.is_for("office") && !papers.is_for("home"));
        let paper = |preset| Paper {
            size_mm: [297.0, 210.0],
            preset,
        };
        assert_eq!(papers.offers(&paper(Some(PageSize::A4))), Some(true));
        assert_eq!(papers.offers(&paper(Some(PageSize::A5))), Some(false));
        assert_eq!(papers.offers(&paper(None)), Some(false), "a custom page");
    }

    #[test]
    fn a_printer_cups_does_not_know_offers_no_borderless_paper() {
        let papers = BorderlessPapers::ask("no-such-printer", &egui::Context::default());
        assert!(papers.found.wait().is_empty());
    }

    #[test]
    fn lp_prints_at_true_size_on_the_right_paper() {
        let a4 = Paper {
            size_mm: [297.0, 210.0],
            preset: Some(PageSize::A4),
        };
        let args = lp_args(&to("office", 2), &a4, "stick", "/tmp/print.pdf");
        assert_eq!(
            args,
            [
                "-d",
                "office",
                "-n",
                "2",
                "-t",
                "stick",
                "-o",
                "media=A4",
                "-o",
                "print-scaling=none",
                "-o",
                "orientation-requested=4",
                "--",
                "/tmp/print.pdf"
            ]
        );
        // A portrait page is the paper's way up already.
        let portrait = Paper {
            size_mm: [210.0, 297.0],
            ..a4
        };
        let args = lp_args(&to("office", 1), &portrait, "stick", "f");
        assert!(!args.iter().any(|a| a.starts_with("orientation-requested")));
        let custom = Paper {
            size_mm: [400.0, 250.0],
            preset: None,
        };
        assert!(
            lp_args(&to("p", 0), &custom, "t", "f")
                .contains(&"media=Custom.250.0x400.0mm".to_owned())
        );
        assert!(lp_args(&to("p", 0), &custom, "t", "f").contains(&"1".to_owned()));
    }
}
