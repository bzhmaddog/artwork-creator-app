# Template repository: design

Status: in progress. Built: reading the index (`src/template/repository.rs`), the Manage
templates window's two tabs, installing (`imported.json`), and telling a project of a new
version of its template (`src/app/template_version.rs`). Not yet: the zip's
contents on a template's
page, description and translations in `template.json`, the app's thumbnails and the
command-line tools. This file covers the app's side. The repository's side (its layout,
versions, the `templates.json` index, checks, releases) is in the templates repository's
[design](https://github.com/bzhmaddog/artwork-creator-templates/blob/main/docs/design.md).

## Goals

- Browse, install and update templates shared by others, from the app.
- Publish the official templates, made by the maintainer. Users can't publish theirs to
  the official repository from the app.
- Use only what GitHub offers: a repository
  ([artwork-creator-templates](https://github.com/bzhmaddog/artwork-creator-templates)), its
  releases and its Pages site. There is no server.

Not in scope: publishing from the app, hosting anywhere other than GitHub, accounts,
ratings, or paid templates.

## Why the plugin model fits

The plugin repository already works with GitHub only (see "Plugins" in [specs.md](specs.md#plugins)):
files on GitHub releases, an index (`plugins.json`) published on GitHub Pages, one
"Index" pull request per release, a manager window with Installed and Available tabs, and
a tab of Preferences listing the repositories. Templates can use the same model, and they need less of it:

| | Plugins | Templates |
|---|---|---|
| Content | Code (a `.dll`, `.so` or `.py` file) | Data (`template.json`, `template.svg`, a reference) |
| Trust | Must be allowed before it runs | Checked by the template check; nothing runs |
| Files | One per system | One zip for all systems |
| Compatibility | ABI, SDK and app versions | App version only (the template format) |
| Packing | Built by CI | Already done: `src/template/archive.rs` |
| Old versions | Needed: settings are saved per version | Rarely needed: a project keeps its own copy |

## Template check from the command line

The templates repository's CI checks templates with the app itself, so the rules stay in
`src/template/check.rs`: `artwork-creator --check-template <folder>...` prints each
template's problems (errors and warnings, untranslated) and exits non-zero on any error.
Nothing opens on screen. It must ship in a release before the templates repository's CI
can use it.

**Description and translations.** `template.json` gains two optional fields, written by
the template editor, so templates carry them into exports and the
repository's index:

```json
{
  "description": "16-button arcade controller",
  "texts": { "fr-FR": { "16-button arcade controller": "Contrôleur d'arcade 16 boutons",
                        "Action buttons": "Boutons d'action" } }
}
```

- `description`: one line, in English, shown in the tooltip of the template's name in the Template panel, the Manage
  templates window and the explorer. Edited in the Template properties panel.
- `texts`: for each language code, a catalog from the template's English texts (its name,
  description and element names) to that language's, as plugins do. The app
  shows them in the interface's language, so the Template panel, the View and Print
  panels and the explorer show "Boutons d'action". The template editor edits them in a
  Translations section of the Template properties panel (a table of the texts, one column
  per language the app has). A missing one falls back to English.
- Both go in "Template file format" in `specs.md`. Older apps ignore them.

**App versions.** A template that needs a later app says so in its `template.json`:
`"engines": { "app": ">=0.25.0" }` (a Cargo version requirement). The repository's
release scripts copy it from `template.json` into the version's entry in the index, where
the app reads it (see "Manage templates" below). The app keeps `engines`, `description`,
`texts` and any field it doesn't know when the template editor saves a template, when a
template is copied, exported or imported.

**Thumbnails.** The app draws every template's thumbnail; users can't supply one. It
writes `thumbnail.jpg` (512 px wide, a white page with the trim line and holes in their
elements' colors, as the canvas draws them) into the template's folder:

- when the template editor saves a template;
- when a template is exported, so the zip carries it;
- when a template is imported or installed. The zip's copy is never kept, so an image
  made by hand doesn't come in this way either;
- for a template without one (every template today, and a provided one): drawn when the
  templates are listed, into the cache folder, since the app never writes to provided
  templates.

It's rendered with `resvg` and saved with `image`'s JPEG encoder, both already
dependencies. `artwork-creator --template-thumbnail <folder> <file.jpg>` does the same from
the command line, for the templates repository's releases. `thumbnail.jpg` is added to
"Template file format" in `specs.md`, as a file the app owns.

The index is read from GitHub Pages
(`https://bzhmaddog.github.io/artwork-creator-templates/templates.json`) from the start.
This avoids the raw.githubusercontent move the plugins index had to make
(`OFFICIAL_BEFORE`).

The index copies each template's `model` (the controller it fits, optional) along with its
name, vendor and description; the Available tab's search matches it and a template's page
shows it. Next to the index, the repository publishes its controllers database
(`controllers.json`, `src/template/controllers.rs`): the app reads the vendors' names and
aliases and their models' names, to suggest them in the Template properties panel. It is
saved as the indexes are, and read from that copy when it can't be downloaded.

## In the app

### Manage templates

The **Manage templates** window (Tools > Templates) has two tabs, and
the repositories are listed in Preferences:

- **My templates**: the user's own (made here, imported or installed from a repository), the
  latest changed first, with version and problems, the one the project uses outlined, and its
  actions: Edit..., Open folder, Push to repository (see [Publishing](#publishing)), Export...
  and Delete...; New template beside Import template... at the top.
- **Available**: the template explorer. The templates of one repository as a grid of
  cards (thumbnail, vendor and name, description, version, and **Verified** when the index
  marks that version `"verified": true`: printed and checked on the controller), the latest released first, a refresh
  button beside the repository's drop-down that downloads its index again, with a search
  box and Vendor and Model fields, like the repository's web page. Thumbnails are downloaded
  with the index (a few KB each), checked against their SHA-256, cached by hash in the
  app's cache folder, and decoded with `image`, which the app already has. Selecting a card
  downloads its zip (a few KB) and shows the thumbnail large, with its page, its elements
  (in the interface's language, from the zip's `texts`) and what changed in each
  version. A version drop-down picks an earlier version, or an installed one the repository
  doesn't offer, shown by its preview. **Add to My templates** installs the one picked, if offered.
- **Project > New** opens the same window to choose the template of the new project: **Create
  project** takes the place of Install and of the cards' buttons. A template of a repository is
  downloaded (or read from the cache) and checked, not installed; the project keeps its copy and
  records the repository and id (`TemplateCopy::of_download`).
- **Preferences, Template repositories**: the official one to begin with; **Add repository**
  and **Remove**, as for plugins.

The code that downloads and reads the list (download, `format`, leaving out what can't
be read, `engines`; the format is in the templates repository's design) is shared with `repository.rs` rather than copied.

### Installing

1. Download the zip, and check its size and SHA-256 against the index.
2. Pass it to the existing import (`archive::import`). That gives the template check,
   the limits on size and file count, and the **Replace / Keep both / Compare** popup
   when a template with the same repository and id, the same folder, or the same vendor and
   name, is installed.
3. Write `imported.json` into the template's folder: the repository's index address, the
   template's id there, and `TemplateFiles::fingerprint` of the files as installed.

**Always editable.** An import (a zip or a repository template) goes into the user's
templates and is theirs from then on, under its own name. Older versions added " - imported"
to it: a copy named so is still matched, by its repository and id, and replaced by an update.
The manager counts it as installed when its `imported.json` says which template of a repository it
is. Templates installed read-only by older versions (`installed-templates` in the data folder)
are no longer read: projects made with them keep their own copy.

**Recommended: install into one folder, not a folder per repository.**
Plugins go into a folder named by a hash of the repository's address, because effect ids
saved in documents must tell repositories apart. Templates don't need this: a project
names its template by folder name and keeps its own copy of the files. Installing flat
keeps My templates, `scan_all` and project files as they are. The import already
handles name clashes, which a per-repository folder would only hide. The cost is that
two repositories can't both install a template with the same folder name without one
being renamed (" (2)"), which the import does today.

### Updating

- Installing a later version replaces an earlier copy only while its files still match the
  fingerprint in `imported.json`: edited, or without the file (the user's own template), only
  **Keep both** is offered, so local edits are never lost silently. Built.
- Projects are told of new versions themselves: see the
  [template management design](superpowers/specs/2026-12-29-template-management-design.md).
  Built.
- Projects keep their own copy. After an update, the existing "installed template
  differs" popup offers **Compare**, **Use current version** and **Keep project's version**. Nothing
  else changes for projects.
- Editing a repository template in the template editor works as it does for one of
  yours: the edits stay local, and the next update asks first, as described above.

## Publishing

The maintainer adds templates to the official repository. Anyone can still host a
repository of their own with the same layout, which users add in Preferences, Template repositories.

**Pushing to a local clone.** `make serve` in a clone of the templates repository serves
its preview, `http://127.0.0.1:8766/templates.json`, with an upload API beside it
(`GET /api/upload`, `PUT /api/upload/<id>`; see the templates repository's design).
Added in Preferences, Template repositories, it becomes a push target: **Push to repository** on a
template's card (My templates tab) writes the template's `template.json`,
`template.svg` and reference into `templates/<id>/` of that working tree, never
`thumbnail.jpg` or `imported.json`; the preview is rebuilt, and
`git diff` shows what changed, to commit and release as usual. A template installed
from a repository, or made as a new version of a project's, records that
repository and id in its `imported.json`, so
its push goes back to that id at once (the repository keeps its template's name); one
without a source asks for the repository and id, which it records once pushed (see
"Manage templates" in [specs.md](specs.md)). A push over the same or a later version,
or one that can't be read, asks first.

**One editable version per template.** Of your templates, one at most is a version of a given
template of a repository: the one in the works, pushed to its id. Editing the
template of a repository that only the project has asks whether the copy is its next version (its name and id kept, its version one up)
or a different template (another name, no id); when you have an editable version already, it
is offered instead of a second. One imported with **Keep both** beside it takes
no id. A template installed
from a local clone's server records the address that clone is published at, so it is the same
template as one installed from there.

Template indexes and their files on `http://127.0.0.1` or `http://localhost` are read in
every build, the files only when their index is there too; other addresses must be
`https://` (`http://` in debug builds too).

## Rollout

1. `--check-template` and `--template-thumbnail`, released. Not before the templates
   repository can deliver the T16 (step 2): the app no longer ships it.
2. The templates repository is set up and its first templates released (see its design).
3. The Manage templates window (My templates tab), then the Available tab and the repositories' list,
   installing and updating.

## Open questions

- **Provided templates.** The app ships only the guided tour's template; the Cosmox T16 moved to the
  templates repository (it stays in `tests/fixtures/templates`, for the tests). Projects
  made with it keep their copy. See the repository design's question on ids for the folder name.
- **Several versions installed.** The plan installs one version per template, like
  plugins. Projects that need an older one keep it in their own copy.
