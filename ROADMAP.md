# Roadmap

Planned features. Items may still move or change as the work goes on.

## Further features

### Printing

- **CMYK / ICC profile** support for PDF export to print shops.

### Editing

- **Copy and paste effects** from one layer to others.

### Plugins

- **Import / export plugins** for other file formats => requires SDK evolution.

### Interface

- **More languages**.
- **One grid for the icons**: every painter-drawn icon laid out in 24-unit coordinates
  scaled to its square (`ICON_TOOL`, `ICON_PANEL`, `ICON_ROW`, a field's height), within
  the same margin, as Material and Lucide icons are; their lines `tokens::STROKE`, plus a
  bold stroke token for emphasis (the Trim line icon), in place of today's 1.0 to 2.6 pt.
  Each icon redrawn on it, looking at common icon sets for each action; `docs/ui-style.md`
  and `docs/tokens.png` updated.
