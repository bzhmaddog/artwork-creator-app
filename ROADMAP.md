# Roadmap

Planned features, with the core features first. Items may still move or change as the
work goes on.

## Core features

### Template creator

- Publish template to a repository (see [design](docs/template-repository.md))
- **Manage templates** window (Tools > Templates), like the plugin manager: every template
  listed by vendor with its origin, version and problems, a search box, and for each one
  Use in project, Edit..., Export..., Open folder and Delete... (yours only), with New
  template... and Import template... at the top; no need to edit a template to delete or
  export it.
- **Rename the template's "Outline" to "Trim line"** in the interface and docs ("Outline"
  is not the print word for a panel's outer edge, and it is also an effect's and a text's
  name): the texts about the panel's edge only, in English and French (French word to
  choose, e.g. "Ligne de coupe"). `"kind": "outline"` in `template.json` and the code's
  names stay, so saved templates keep working; an outline element saved under the old
  default name "Outline" is shown under the new one.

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
