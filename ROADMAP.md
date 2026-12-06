# Roadmap

Planned features, with the core features first. Items may still move or change as the
work goes on.

## Core features

### Template creator

- Publish template to a repository (see [design](docs/template-repository.md))
- **Manage templates**, the rest of the Installed tab: each card's problems (what the
  template check finds), and **Use in project**, **Edit...** and **Open folder** beside
  Export... and Delete...; **New template...** beside Import template... at the top.
- **Import shapes from DWG** drawings, beside the files it reads today (SVG, PDF, DXF).

## Further features

### Printing

- **CMYK / ICC profile** support for PDF export to print shops.

### Editing

- **Copy and paste effects** from one layer to others.

### Files and safety

- **Template library**: browse and download templates shared by others (see
  [design](docs/template-repository.md)).

### Plugins

- **Import / export plugins** for other file formats.

### Interface

- **More languages**.
- **One grid for the icons**: every painter-drawn icon laid out in 24-unit coordinates
  scaled to its square (`ICON_TOOL`, `ICON_PANEL`, `ICON_ROW`, a field's height), within
  the same margin, as Material and Lucide icons are; their lines `tokens::STROKE`, plus a
  bold stroke token for emphasis (the Trim line icon), in place of today's 1.0 to 2.6 pt.
  Each icon redrawn on it, looking at common icon sets for each action; `docs/ui-style.md`
  and `docs/tokens.png` updated.
