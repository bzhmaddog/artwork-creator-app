//! The interface's design tokens: the colors, sizes, radii, spacing and strokes that
//! widgets share, so they look alike. Colors that follow the theme come from egui's
//! `Visuals`; the fixed ones are here. `docs/tokens.png` shows
//! them all (`cargo test ui_tokens -- --ignored` draws it again); `docs/widgets.png`,
//! the widgets made with them.

use egui::{Color32, Visuals};

// Colors that stay the same in both themes.

/// Fill of a button that deletes or discards something, under white text.
pub const DANGER: Color32 = Color32::from_rgb(200, 40, 40);
/// Selection and handles on the canvas, and the export sheets' outlines.
pub const ACCENT: Color32 = Color32::from_rgb(220, 20, 60);
/// Guides on the canvas.
pub const GUIDE: Color32 = Color32::from_rgb(0, 180, 216);
/// The safe area's outline on the canvas.
pub const SAFE_AREA: Color32 = Color32::from_rgb(130, 80, 220);
/// The bleed's outer edge on the canvas.
pub const BLEED_LINE: Color32 = Color32::from_rgb(230, 60, 60);
/// Tip callouts, on a dark and a light background (see [`tip`]).
pub const TIP_DARK: Color32 = Color32::from_rgb(110, 200, 140);
pub const TIP_LIGHT: Color32 = Color32::from_rgb(30, 140, 80);

/// The tip color for the theme of `visuals`.
pub fn tip(visuals: &Visuals) -> Color32 {
    if visuals.dark_mode {
        TIP_DARK
    } else {
        TIP_LIGHT
    }
}

/// A callout's fill, border and text on a dark background, whatever its tone, which its
/// bar and icon show; on a light one, the fill and border are tinted with the tone's color.
pub const CALLOUT_FILL_DARK: Color32 = Color32::from_gray(38);
pub const CALLOUT_BORDER_DARK: Color32 = Color32::from_gray(58);
pub const CALLOUT_TEXT_DARK: Color32 = Color32::from_gray(190);

// Sizes, in points.

/// Side of a toolbar icon button (layer toolbar, shortcuts window).
pub const ICON_TOOL: f32 = 24.0;
/// Side of an icon button in a panel's title bar.
pub const ICON_PANEL: f32 = 20.0;
/// Side of an icon in a list row (eye, lock) and of a color swatch.
pub const ICON_ROW: f32 = 18.0;
/// Side of an angle dial: a field's height (egui's `interact_size.y`), so it is no
/// taller than the fields on its row.
pub const DIAL: f32 = 20.0;
/// Side of a layer thumbnail.
pub const THUMB: f32 = 28.0;
/// Height of a progress bar (`ui::progress`).
pub const PROGRESS: f32 = 6.0;

// Corner radii, in points.

/// Buttons, fields and hover fills of icon buttons.
pub const RADIUS: f32 = 3.0;
/// Callouts.
pub const RADIUS_CALLOUT: u8 = 6;
/// Progress bars: nearly square.
pub const RADIUS_PROGRESS: f32 = 1.0;

// Spacing, in points.

/// Room around a dialog's or window's contents (egui's is 6).
pub const DIALOG_MARGIN: i8 = 14;
/// Below the line under a window's title and tabs, before its contents.
pub const HEADER_GAP: f32 = 8.0;
/// Between the rows of a window's settings grid, roomier than a panel's.
pub const DIALOG_ROW_GAP: f32 = 8.0;
/// Between the label and control columns of a settings grid.
pub const COLUMN_GAP: f32 = 8.0;
/// Between the columns of a window's table (its rows are `DIALOG_ROW_GAP` apart).
pub const TABLE_COLUMN_GAP: f32 = 12.0;
/// Between the rows of a panel's settings grid (Properties, Page, Template).
pub const PANEL_ROW_GAP: f32 = 6.0;
/// Between a title or a question and the text or callout explaining it.
pub const TEXT_GAP: f32 = 4.0;
/// Between two blocks of a view: a text, a list, fields, a callout, a choice.
pub const BLOCK_GAP: f32 = 8.0;
/// Above a dialog's bottom row of buttons (`dialog_button_row` adds it).
pub const BUTTONS_GAP: f32 = 12.0;
/// Indent of a folding section's contents inside another, and of a fill's settings.
pub const INDENT: f32 = 8.0;
/// Indent of a layer inside a group, in the layer list.
pub const LAYER_INDENT: f32 = 14.0;

// Strokes, in points.

/// Lines of the drawn icons, and the outline that highlights something.
pub const STROKE: f32 = 1.5;
/// The line of a drawn icon that stands out (the trim line of Add outline).
pub const STROKE_BOLD: f32 = 2.25;

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The files with gaps typed as numbers, and how many: only inside small widgets,
    /// whose parts no other view shares.
    const TYPED: [(&str, usize, &str); 7] = [
        ("ui/canvas/measure.rs", 2, "a measure's label"),
        ("ui/canvas/tools.rs", 1, "groups of icons in the tool bar"),
        ("ui/colors.rs", 1, "the color picker's swatches"),
        (
            "ui/layers/mod.rs",
            2,
            "groups of icons in the layer toolbar",
        ),
        (
            "ui/layers/properties.rs",
            4,
            "a section's line, groups of icons and buttons",
        ),
        ("ui/template.rs", 1, "a label level with its field's text"),
        ("ui/toast.rs", 1, "a toast's buttons"),
    ];

    /// The gaps of `source` typed as numbers (`add_space(4.0)`, `.spacing([8.0, 4.0])`),
    /// with their line numbers; not those of its test modules.
    fn typed_gaps(source: &str) -> Vec<(usize, &str)> {
        let mut found = Vec::new();
        let mut in_tests = false;
        let mut previous = "";
        for (n, line) in source.lines().enumerate() {
            if previous == "#[cfg(test)]" && line.starts_with("mod ") && line.ends_with('{') {
                in_tests = true;
            } else if in_tests && line == "}" {
                in_tests = false;
            }
            previous = line;
            let typed = ["add_space(", ".spacing(["].iter().any(|call| {
                (line.split_once(call))
                    .is_some_and(|(_, gap)| gap.starts_with(|c: char| c.is_ascii_digit()))
            });
            if typed && !in_tests {
                found.push((n + 1, line.trim()));
            }
        }
        found
    }

    /// The Rust files in `dir` and its folders.
    fn sources(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(sources(&path));
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
        found
    }

    #[test]
    fn typed_gaps_are_found_outside_tests() {
        let source = "ui.add_space(4.0);\nui.add_space(TEXT_GAP);\ngrid.spacing([8.0, 4.0]);\n\
                      #[cfg(test)]\nmod tests {\n    ui.add_space(9.0);\n}\nui.add_space(2.0);";
        let lines: Vec<usize> = typed_gaps(source).iter().map(|(n, _)| *n).collect();
        assert_eq!(lines, [1, 3, 8]);
    }

    #[test]
    fn gaps_are_tokens() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut wrong = Vec::new();
        for path in sources(&src) {
            let name = path.strip_prefix(&src).unwrap().to_string_lossy();
            let name = name.replace('\\', "/");
            // Only drawn by tests.
            if name.ends_with("tests.rs") || name == "ui/gallery.rs" {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            let gaps = typed_gaps(&source);
            let allowed = (TYPED.iter())
                .find(|(file, ..)| *file == name)
                .map_or(0, |(_, n, _)| *n);
            if gaps.len() != allowed {
                wrong.push(format!("{name}: {allowed} expected, found {gaps:?}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "use a gap of ui::tokens (see Layout in docs/ui-style.md), or update TYPED for one \
             inside a small widget:\n{}",
            wrong.join("\n")
        );
    }
}
