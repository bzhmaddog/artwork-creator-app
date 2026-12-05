# Roadmap

Planned features, with the core features first. Items may still move or change as the
work goes on.

## Core features

### Template creator

- Publish template to a repository (see [design](docs/template-repository.md))
- **Manage templates**, the rest of the Installed tab: each card's problems (what the
  template check finds), and **Use in project**, **Edit...** and **Open folder** beside
  Export... and Delete...; **New template...** beside Import template... at the top.
- **Fit the page to the trim line**: a button in Template properties, beside the page size
  and orientation, that picks the smallest of the offered page sizes (A5, A4, A3, A2,
  Letter, Legal, Tabloid) that the trim line fits on, and the orientation it fits in.
  Grayed out while the template has no trim line (its tooltip says why).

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
