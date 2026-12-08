# Artwork Creator: functional specification

What the app does, feature by feature, as a user sees it. [README.md](../README.md) covers
building the app and working on it; [ROADMAP.md](../ROADMAP.md) lists what is planned.

When a feature is added or changed, describe it here, in the section it belongs to.

## Contents

- [Overview](#overview)
- [Window and workspace](#window-and-workspace)
- [Preferences](#preferences)
- [Projects](#projects)
- [Page](#page)
- [Templates](#templates)
- [Template editor](#template-editor)
- [Template file format](#template-file-format)
- [Layers](#layers)
- [Image layers](#image-layers)
- [Text layers](#text-layers)
- [Shape layers](#shape-layers)
- [SVG import](#svg-import)
- [Background layers](#background-layers)
- [Painting](#painting)
- [Eyedropper](#eyedropper)
- [Fills: colors, gradients and patterns](#fills-colors-gradients-and-patterns)
- [Transforming layers](#transforming-layers)
- [Opacity, blend modes and clipping masks](#opacity-blend-modes-and-clipping-masks)
- [Effects](#effects)
- [Plugins](#plugins)
- [Variables](#variables)
- [Snapping, rulers and guides](#snapping-rulers-and-guides)
- [View settings](#view-settings)
- [Print settings](#print-settings)
- [Export](#export)
- [Printing](#printing)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Languages](#languages)

## Overview

A desktop app (Windows and Linux) for designing printed artwork for arcade controllers and
fightsticks. A controller **template**, drawn in SVG, gives the panel's trim line and its
holes (buttons, cutouts, fasteners). The user arranges images, texts and shapes on top,
and exports print-ready PNG, PDF or SVG at true size, or prints straight from the app. The
artwork is clipped to the panel's trim line and left blank in the holes.

## Window and workspace

### Menus

- **File**: New, Open…, Open Recent (with **Clear list**), Save, Save As…,
  Export…, Print…, Quit. While a template is edited, only Save (the template), Export
  template… (it, as a zip: see [Importing and exporting
  templates](#importing-and-exporting-templates)) and Quit work.
- **Edit**: Undo, Redo, Cut, Copy, Paste, Duplicate, Delete; Preferences… (see
  [Preferences](#preferences)).
- **View**: Panels (show or hide each panel, reset the layout).
- **Tools**: Eyedropper; **Templates** submenu: Manage templates… (see
  [Template repositories](#template-repositories)), New template, Edit
  template…, Delete template…, Compare with source, and
  **Rescan templates** (looks again for templates added, changed or removed on disk);
  **Plugins** submenu: Manage plugins… (see [Plugins](#plugins)).
- **Help**: About Artwork Creator (version and build date).

Menu entries show their current keyboard shortcut.

### Panels

Template, Page, View, Print, Variables, Colors in use, Layers and Properties are each a
panel (the template editor adds Template properties and Checklist).

- Drag a panel by its title onto the left or right side of the window to dock it there,
  above or below the other panels of that side (a line shows where it goes), or anywhere
  else to float it over the canvas; drag a floating panel's title to move it, or onto a
  side to dock it again.
- The menu at the right of a panel's title docks it on either side, floats it, opens it in
  a window of its own (to put it on another screen; keyboard shortcuts work there too) or
  hides it.
- A click on a docked panel's title folds it; the Checklist doesn't fold (no arrow), so
  its checks stay in sight while a template is edited.
- Panels on the same side share its height: small ones get what they need, the others
  share the rest and scroll. Drag the edge of a side to widen it (up to 40% of the
  window), or the line between two docked panels to give the one above more or less height
  (double-click the line to give it the height it needs again).
- **View > Panels** shows hidden panels again and resets the layout. The layout is kept
  between sessions.

### Canvas navigation

- **Pan**: Space+drag, middle or right drag, or drag on empty canvas (or outside the
  page). Panning never changes the selection. A plain click on empty canvas, without
  dragging, selects nothing.
- **Zoom**: mouse wheel, Ctrl+scroll, or Ctrl++ / Ctrl+-, from 30% to about 21000%.
  The zoom bar has **-** / **+**, the zoom in percent (100% is real size on a 96 DPI screen), **Fit** (fit the page in the view, F)
  and **Real size**.

### Theme

**Theme** in [Preferences](#preferences): System (follows the operating system's light or
dark setting), Light or Dark. On Linux under X11 or WSLg, the system setting is read from the XDG desktop portal,
then GNOME's settings.

### Status bar

Shows the project's state (a template that doesn't fit the page, an export in progress),
and at its right end when the project was last saved ("Last saved 5 minutes ago") and,
with unsaved changes, when their recovery copy was made ("Recovery copy just now").

### Toasts

Notices that don't need an answer appear as toasts at the bottom right of the window,
above the status bar: a card with a title, a text and sometimes a button, colored by what
it says (info, success, warning, error). A toast goes away after a few seconds, unless
the pointer is over it, or when its button or its close button (✕) is clicked. An error
(a failed autosave) stays up until it is closed. Toasts say: a new version of the app
(Download, which opens the download page), new plugin versions (Review), a project's template not installed (Install), an export or a printing
canceled, a failed autosave, a project saved with image files missing, plugin settings
saved by an older version, a template reference that couldn't be read, no templates
found at startup, and a text unlinked by typing. Errors that stop something (a project
that can't be opened or saved, a failed export) and questions stay in a dialog.

### File dialogs

Native file dialogs are used where the system provides them. On Linux systems without an
xdg-desktop-portal or zenity (such as WSLg), a built-in file browser is shown instead:
places (Home, Desktop, Documents, Downloads, Pictures, current folder), Up, a file-type
filter, Ctrl+click to select several files. Saving over an existing file asks first.

### Dialogs and messages

A dialog's buttons sit at the right of its bottom row, the main one rightmost and Cancel on
its left. Explanations, tips and warnings are shown as callouts (Info, Tip, Warning).

## Preferences

**Edit > Preferences…** (Ctrl+,) holds the app's own settings, the same for every project
and kept between sessions. A change takes effect at once; the cross at the right of the
title closes the window.

- **Theme**: System, Light or Dark (see [Theme](#theme)).
- **Language**: System, or a language (see [Languages](#languages)).
- **Autosave**: how often a copy of unsaved changes is kept, or Off (see [Autosave and
  crash recovery](#autosave-and-crash-recovery)).
- **Update channel**: which new versions of the app to tell about at startup, Stable or
  Development (pre-releases too); see "At startup" in [Plugins](#plugins). Not in the
  Microsoft Store package, which the Store updates.
- **Keyboard shortcuts**: **Change...** opens the Keyboard shortcuts window (see
  [Keyboard shortcuts](#keyboard-shortcuts)), closing Preferences.
- **DWG converter**: the converter DWG files are opened with (see [DWG files](#dwg-files)),
  its label's tooltip saying why one is needed: its name, "(chosen)" or "(found automatically)", and where it is. **Choose...** picks its
  program (on Windows an `.exe`; on macOS the ODA File Converter's app will do), told by
  its name: `dwg2dxf` or `ODAFileConverter`; any other program is refused with a
  message. **Find automatically** (when one was chosen) forgets it and looks for one
  installed. A converter chosen that is no longer there is said in a warning, and the one
  found, if any, is used meanwhile. When none is found, a callout says what to install.
- **Preferred converter** (shown when both converters are installed): the one picked first
  when a DWG asks which converter to use. dwg2dxf until another is preferred. Unlike
  **Choose...**, it doesn't stop the question.

## Projects

- A project is saved as a single `.artwork` file (a zip archive) holding the project, all
  its images and fonts and its own copy of its template, so it can be moved or shared on
  its own and opens the same where that template isn't installed. Fonts whose license
  forbids embedding are left out.
- It keeps the Export window's choices too (formats and lines printed); changing them
  counts as an unsaved change, but not as an undo step. The Print panel's settings are the
  app's, the same for every project.
- **File > Open Recent** lists the last 10 projects; a missing one says so.
- With unsaved changes, **New**, **Open**, **Open Recent** and closing the window first ask
  whether to save them (Save, Don't save or Cancel).
- Saving a project whose image files are missing warns which layers can't be shown.
- **Undo / redo** for every change to the project. Opening or closing a group in the layer
  list is no change: neither an undo step nor an unsaved change (Undo leaves groups as
  they are).
- Several windows of the app can be open at once; layers can be copied between them.

### Autosave and crash recovery

- While a project has unsaved changes, a copy of it is kept every 2 minutes (**Autosave**
  in [Preferences](#preferences): off, or every 1 to 30 minutes) in the app's data folder, never in the
  project file.
- If the app closes unexpectedly (a crash, a plugin failing), the next start offers the
  copy back: **Recover** opens it as the project it came from, with its changes unsaved;
  **Not now** asks again at the next start; **Discard** deletes it. When several projects
  can be recovered, they are offered one after the other.
- The copy is deleted once the project is saved, its changes let go, or the app closed
  normally. Several windows of the app each keep their own.

## Page

The **Page** panel sets:

- **Size**: A5, A4, A3, A2, Letter, Legal and Tabloid, or a custom width and height in mm.
- **Orientation**: portrait or landscape.
- **Background**: the page's color, gradient or pattern (see [Fills](#fills-colors-gradients-and-patterns)).

Picking a template, or starting a new project with it, sets the page the template asks for
(what it leaves out stays as it was); an opened project keeps its own page. A template that
does not fit on the page is flagged.

## Templates

- A template is made of several **elements**, each a layer of the template's SVG, with its
  own color and visibility: one **trim line** (clips the artwork) and any number of **holes**
  elements (buttons, cutouts, fastener holes: left blank in the export unless turned off
  in the Print panel).
- The **Template** panel picks the template (listed by vendor, each vendor's models under
  its name, those without one first; shown as "Cosmox - T16" once picked), shows or hides
  each element's lines and sets their color. A template with problems has a warning mark
  in the list (red for errors, amber for warnings), its tooltip listing them.
- The template is centered on the page, as it is drawn: never turned or mirrored.
- The center of each closed shape of the template is a point layers snap to (see
  [Snapping](#snapping-rulers-and-guides)), drawn as a small cross in the element's color.
  Centers are not printed.

### Where templates are found

- The **provided** templates: a `templates` folder next to the executable, then in the
  current directory; installed, `../share/artwork-creator/templates` from the executable.
  The app never changes them, so an update can replace them.
- **Your** templates: the `templates` folder of the app's data folder
  (`~/.local/share/artwork-creator/templates` on Linux,
  `%APPDATA%\Artwork Creator\data\templates` on Windows). One of yours named like a
  provided one (the same folder name) is used instead of it.
- The templates imported **read-only** (from a zip or a template repository): the
  `installed-templates` folder of the app's data folder. Only the app writes there. One
  of yours of the same folder name is used instead of it; it is used instead of a
  provided one.
- Editing a provided or read-only template edits a copy, saved into your templates under a
  new name; the project uses the copy from then on.

### Importing and exporting templates

- **Export template...** writes a template into a zip file: its `template.json`, its
  drawings and its reference, in a folder named like the template's. In the template
  editor, **File > Export template...** (the shortcut of Export…) exports the template being
  edited, as saved: with unsaved changes, or before its first save (a new template, or the
  copy of a provided or read-only one), a popup asks first: **Save and export** or
  **Cancel**. Otherwise, **Export...** on a card of the template manager's Installed tab
  exports that template, whatever its folder (provided, read-only or yours), and the
  Export template shortcut exports the project's template.
- **Import template...** in the template manager (see
  [Template repositories](#template-repositories)), its keyboard shortcut, or dropping zip
  files on the window (not while
  a template is edited: a message says so; several are imported one after the other), installs the template
  of such a zip file (its files in a folder, or at the top of the zip). It is checked first, as
  the template list checks templates (see [Template check](#template-check)): one with
  errors, or a zip that holds no template, is refused with what is wrong; files it doesn't
  use are left out. It keeps its folder name unless an installed template has it, then
  " (2)" and so on is added.
- A popup then asks how to import it: **Editable copy** (the default) puts it into your
  templates, to change as you like, named with " - imported" added ("T16 - imported"; one
  named so already keeps its name) and without its `source.json`: it is yours, not the
  template it came from, so it can't replace a read-only one and the template manager
  doesn't count it as installed. A zip of one of your own templates (the same folder
  name, or the same vendor and name) keeps its name instead, so it can replace it. **Read-only** installs it into the
  installed templates folder (`installed-templates` in the app's data folder), marked
  with a padlock in the template list: like a provided template, it can't be changed, and
  editing it makes a copy in your templates; a template from a repository can be updated
  from it. Cancel (Esc) imports nothing.
- Once the popup is answered, the template is checked against the installed ones under
  the name it is installed under: its own for a read-only import, "T16 - imported" for an
  editable copy (so an editable copy is compared with an earlier editable copy, not with
  the read-only T16), its own for an editable copy of one of your templates.
- When a template of the same folder name, or the same vendor and name, is installed
  (provided, read-only or yours; one installed the same way as the import first, which it
  can replace), both are compared on the canvas at once: the installed
  one left of a divider, the imported one right of it, each labeled with its version, every
  element of both (whatever the View panel hides). A bar at the bottom of the canvas says
  which template is installed and how, and asks: **Replace** (only for one installed the
  same way: a read-only one by a read-only import, one of yours by an editable copy; the
  imported template overwrites it; projects that use it are told it changed), **Keep
  both** (installed beside it, named as a copy: "Copy of T16", or "Copy (2) of T16" and so
  on), or **Cancel**. Esc leaves the comparison for a popup with both versions and the same
  choices, Cancel (Esc) there too, and **Compare** to go back to the canvas. The popup is
  shown at once when the installed template can't be read. When the installed template
  has the very same files, nothing is asked: a message says there is nothing to import.

### Template repositories

**Tools > Templates > Manage templates...** opens the template manager, to install templates
shared in a template repository (an index, `templates.json`, and a zip and a thumbnail per
version; see [docs/template-repository.md](template-repository.md)).
**Import template...**, at the top right of the window, imports a zip (see
[Importing and exporting templates](#importing-and-exporting-templates)); the window stays
open, hidden while the import asks about the template or compares it, and while the
built-in file browser, a message or a dialog is shown.

- **Installed** (the tab it opens on) shows every installed template (provided, read-only
  and yours; not a project's own copy), as cards grouped by vendor (those without one
  first), with a search box matching the folder name, name and vendor. A card shows a
  preview drawn from the template itself (its page in white, its elements in their colors
  centered on it as a project places them, the trim line on top), its name after the mark of
  its origin as the template list shows it (the app's icon for a provided template, a
  padlock for a read-only one, a person for yours; told in full on hover), its version
  (followed by **Verified**, a check in the tip color, when it was printed and checked on
  the controller: see `verified` in [Template file format](#template-file-format)), **Export...**
  (writes it into a zip file, see [Importing and exporting
  templates](#importing-and-exporting-templates)) and **Delete...** (not for a provided
  template, which the app never changes: grayed out, its tooltip says why): it asks first, as **Delete template...** does, and when the open project uses the template,
  which template it uses instead (projects keep their own copy). The previews are
  read in the background, a spinner in their place meanwhile, and again when the templates
  are listed again.
- **Available** shows the templates of one repository at a time, picked in its drop-down
  (the official one by default), as cards grouped by vendor (those without one first):
  thumbnail, name, description, latest version (with **Verified** when the index marks it
  so, `"verified": true`), and "Installed" when a template of the same
  vendor and name, or this one, is installed read-only or provided (not one of yours, such
  as an editable copy). The search box matches the id, name, vendor
  and description. A card opens the template's page: its thumbnail large, the version to
  install (the latest by default; a drop-down lists those that work in this version of the
  app; **Verified** beside it when the one picked is), the installed version, what changed
  in each version (each verified one marked so), and **Install**.
- **Install** downloads the zip, checks its size and SHA-256 against the index, and imports
  it as **Import template...** does (see above), into a folder named by its id in the
  repository (`cosmox-t16`): checked first, read-only or as an editable copy as chosen in
  the popup, and asked about first when a template of the same folder, or vendor and name,
  is installed. The window stays open; closing it during the download doesn't stop the
  install (opened again, it shows the download going on). It is hidden while
  **Compare** shows both on the canvas. The template's folder gets a `source.json`: the
  repository's address, its id and version, whether the index said that version was
  verified (`"verified": true`, written only then), and a fingerprint of its files as
  installed (one kept beside another under a copy's name gets none).
- **Repositories** lists the repositories (name, address, number of templates); type a
  template list's address and **Add repository** (it must be readable), or **Remove** one,
  the official one too; its templates stay installed. The list is kept in
  `template-repositories.json` in the app's data folder. Thumbnails and zips downloaded
  are kept in its `cache` folder, by their SHA-256.
- Each index read is saved too, in the `repositories` folder of the `cache` folder (by
  the SHA-256 of its address). When an index can't be read (no network, the site down, an
  index not valid) and a saved copy can, the copy is shown instead: a note above the
  templates says why the index couldn't be read and how old the copy is, and the
  Repositories tab gives the number of templates with "(saved copy)", why in its tooltip.
  Templates whose zip is in the cache still install. Adding a repository always reads its
  index.
- An index is read as plugin lists are: a template or a version that can't be read is left
  out, the rest kept. Its files' addresses may be relative to the index's. Only https://
  addresses are read, and http:// in development builds (to try a repository's local
  preview, `make serve`).

### Template kept in the project

- A project archive keeps its own copy of its template and always opens with it.
- When the installed template of the same folder differs from that copy, now or after its
  files change on disk, a popup says so, with both versions, and offers to **Compare** them
  (the project's copy left of a divider on the canvas, the installed one right of it; drag
  the divider, and choose from the bar at the bottom of the canvas), **Use installed** (the
  project takes it and keeps it; Undo goes back), or **Keep project's** (not asked again
  for that installed version). Esc decides later: the Template panel then has a
  **Review...** button that brings the popup back.
- When the project's template isn't installed at all (deleted, or the project comes from
  another computer), opening the project offers in a toast to **Install** the copy it keeps into
  your templates, where it is listed and can be edited from then on; otherwise the project
  goes on with its copy, and the offer comes again the next time it is opened. The Template panel's list then shows that template
  among the others, marked with a sheet as the project's own.

### Template check

Every template is checked when the templates are listed. While a template is edited, the
**Checklist** panel shows the checks as a list, checked again after every change:
**Properties** (name, description and version), **Trim line** (one trim line, a closed
shape: a new template has none, which fails it), **Shapes** (only closed shapes, each in an element, no element
without shapes), **Holes** (inside the trim line, apart from each other), **Page** (the
template fits on its page) and **Variables** (no shape linked to a variable the template
doesn't have). An item is checked in green when nothing fails it; otherwise it has the
error or warning mark, with its problems under it, errors first (click one about a shape
to select it). The properties' problems are shown under their fields in Template
properties (outlined in red, the message right under each), so Properties only says to
look there. **View > Panels** shows the panel again after it was closed. A
template with errors can't be saved or exported: **File > Save** and **File > Export
template…** are disabled (their tooltips say why), and so is Save in the dialog asked
when editing ends with unsaved changes; their shortcuts show an error toast instead and
show the panel. What is checked:

- Files and settings: `template.json` can be read, its colors, page and units are
  understood, it has a version of the form x.y, each element names a group that
  `template.svg` has (or a DXF file that is there), no two elements name the same group,
  and no shape is in no element. A shape linked to a variable the template doesn't have is
  a warning. An element with no shapes is a warning that names it as a group (it is one in
  the layer list): "The group "Holes 0.1 × 2.6 mm" has no shapes".
- Trim line: the template has one trim line element (none or more than one is an error), made
  of one closed shape (no shape is an error, several a warning), and it fits on the page `page` asks for.
- Holes: holes lie inside the trim line without crossing it, and don't overlap each other.
- Every shape, in any element, is closed.

## Template editor

- **Edit** (a pencil) next to the Template panel's template field, or **Tools > Templates >
  Edit template...**, opens the project's template; **Tools > Templates > New template** a
  new one at once, without asking anything: untitled, with the Template properties panel
  open and its name field in hand, to be typed in. The project is put aside and the template opens in the window, under a colored
  bar saying which one, with **Back to project** (ends editing, asking to save first).
  The editor shows at once, while the template opened is read in the background (a large
  reference image takes a moment), with a progress window as an export has (what it is
  doing: reading the shapes, loading the reference image; the time taken; and
  **Cancel**, back to the project); nothing can be changed meanwhile, in the panels in
  windows of their own too, and of the shortcuts only Quit's works; the questions
  that come with opening a template (which shape is the trim line, simplifying its
  polygons) come once it is read.
  **File > Save** (Ctrl+S) saves the template. They are grayed out, and their shortcuts do
  nothing, while the template manager is open or an imported template waits for a choice.
- A template provided with the app can't be changed: editing it first says so and asks
  (**Edit a copy** or Cancel), then edits a copy, named "Copy of name" unless you change the
  name there, that saving puts into your templates; the project uses the copy from then
  on. A copy is named "Copy of name", or "Copy (2) of name" and so on when that name is
  taken.
- The template is shown centered on its page, as a project shows it.
- A project that uses the template takes the saved version when editing ends (Undo goes
  back).
- Saving one of your templates changed (its guides don't count) without changing its
  version asks once while it is edited whether to increase it: **Increase to x.y+1**
  (1.2 to 1.3) saves it with that version, **Keep x.y** saves it as it is, Cancel (or
  Esc) doesn't save. A new template, or a copy not saved yet, isn't asked; a new first
  number (2.0) is set in the Version field.

### Template properties panel

Shown only while a template is edited:

- **Name**, **Vendor** (optional), **Model** (optional: the controller the template fits),
  **Description** (one line, in English, shown
  under the name in a template repository's index and the Manage templates window; its
  box wraps it over a few lines, and a line break typed or pasted becomes a space),
  **Version** and **Page**. A template needs a name, a description
  and a version (without a name or a description, a warning says so and it can't be
  saved); the version is two numbers, x.y (a new template starts at 1.0): without one, or
  in another form, it is shown as a warning and can't be saved. The shapes move with a new
  page, kept in its middle (Undo goes back).
- **Fit to trim line**, an icon button (a small square in the corner of a large one, an arrow pointing out of it) right of the
  page size and orientation, centered on both rows, picks the smallest of the
  page sizes offered (A5, A4, A3, A2, Letter, Legal, Tabloid, by area: Letter before A4)
  that the trim line's box fits on, and the orientation it fits in (the trim line's own
  when it fits in both). It is grayed out while the template has no trim line, or has
  one larger than every page offered (its tooltip says why: a custom size is left).
- **Verified**: a checkbox, "Printed and checked on the controller", ticked once this
  version was printed and fits. Changing the version clears it, as a new version isn't
  verified until printed again. A copy made to edit a template keeps it, being the same
  files at the same version. Saved as `verified` in `template.json`.
- **Vendor** and **Model** complete, while typed, with the vendors and models of the
  controllers database the official templates repository publishes (`controllers.json`,
  next to its index), inline: the first one starting with the text typed (in any case) is
  put in the field, the part not typed selected, so typing goes on over it; a name typed
  in full is left as it is, even when longer ones start with it. The models
  are the vendor's when the vendor typed is one the database knows (by its name or another
  it sells under), else all of them. **Tab** and **Shift+Tab** go through the others
  starting with the text typed; with only one, Tab goes to the next field as usual.
  Backspace or Delete takes the completion away, and so does Esc, staying in the field
  (Esc again leaves it); a value completed is kept when the field is left. Anything else
  can be typed. A ▾ button after each lists them all, in alphabetical order, to pick one
  (the value held marked and in view): every vendor, and the vendor's models when the
  vendor typed is one the database knows, else every model. The database loads in
  the background once per session, when a template is edited or the Manage templates
  window opens, and is saved: offline, the copy saved last is used; without one, the
  fields suggest nothing.
- A copy shows its **Source**, the template it was copied from ("Cosmox - T16 - v1.1"), and
  starts at its version. **Compare** (beside Source, or **Tools > Templates > Compare with
  source**) shows that source on the canvas left of a divider, the template being edited
  right of it; it only shows them (**End comparison**, at the bottom of the canvas, Esc, or
  Compare again, ends it). It is available when the source is installed.
- **Open folder**: the template's folder in the file manager (also in **Tools >
  Templates**; a new template has one once saved, the copy of a provided one shows the
  provided folder until then).
- **Delete...**, in red: once saved in your templates, after confirming; editing ends. When
  the open project uses it, the dialog asks which template it uses instead (None by
  default), and Undo goes back.
- Outside the template editor, **Tools > Templates > Delete template...** deletes the
  project's template, yours or one imported read-only, after the same question. A
  provided template can't be deleted (the entry is grayed out): the app never changes it.
- **Reference**, a section of its own below: the drawing the template is drawn over (see
  [Reference](#reference)).

### Template tool bar

While a template is edited, the tool bar at the canvas' top left holds the template's
tools, in place of the paint tools and the Eyedropper:

- **Select**: picking and moving shapes, as usual; it ends setting the scale.
- **Set scale** (a ruler): sets the reference's scale by a length known on it (see
  [Reference](#reference)); it stays highlighted meanwhile, and Select ends it. Grayed out
  without a reference. As the brush's, its button opens a menu (a small triangle in its
  corner) of what it measures: **By a distance** (a line between two end ticks) or **By a
  diameter** (Ø); the one picked stays picked the next time.

Each says its name, its key and what it does in its tooltip. The trim line, the holes
groups and the holes are added in the Elements panel, and Detect shapes and Import
shapes are there too.

### Elements panel

- The Layers panel, renamed **Elements** while a template is edited. The trim line is a
  single shape of its own, at the top of the list (named "Trim line"). Holes are shapes of
  their own at the top of the list too, or in a **holes group** (Action buttons...), its
  shapes inside, named and colored together. The trim line's, a hole's at the top of the
  list and a group's Properties show the element's **Kind** and set its color (the holes
  at the top of the list share one: setting it on one sets it on all). Elements and
  shapes are renamed in the list, as layers are (double-click or F2). `template.svg` keeps
  the trim line in a group of its own, and the holes at the top of the list in one group,
  `artwork-creator-root-holes` (named "Holes" in every language), in their order, so
  every version of the app reads them; that group opens as holes at the top of the list
  again.
- The first button of the panel's toolbar, **Trim line** (a rounded rectangle drawn bold),
  is a menu of the shapes the trim line can be, as Add shape offers them (Rectangle,
  Ellipse, Polygon, Regular polygon, and Path... from an SVG file): the shape made is the
  trim line, a polygon drawn point by point on the canvas. It is grayed out once the
  template has one (its tooltip says why): a template has a single trim line. A new
  template has none. Path... reads the file's shape; when it has several, the bar
  described below asks which is the trim line (**Cancel**, Esc, adds nothing), and when it
  has none, a message says so. Trim line stays grayed out while that question is asked,
  while a trim line polygon waits for its first point, and while Detect shapes or Import
  shapes asks its own question.
- Beside it, **Add shape**: its menu of kinds (and a path from an SVG file) adds a hole: into
  the selected holes group (or the group of the shape selected), else at the top of the
  list; grayed out until the template has a trim line (its tooltip says why). A path from
  an SVG file of several shapes adds each, out of the file's groups, at the top of the
  list. Only closed kinds are offered, as a trim line and holes must be: Rectangle,
  Ellipse, Polygon and Regular polygon (no Line, Polyline or Star). Its shortcut adds the
  kind added last, a rectangle when that was one a template doesn't offer. Nothing goes
  into the trim line: shapes can't be dropped on it, and a hole added with it selected goes
  at the top of the list. A copy of the trim line (Duplicate, Paste) is a hole at the top of
  the list, not a second trim line.
- Then **Holes group** (a folder with a plus) adds an empty holes group, selected, for the
  holes added next, named apart from the other elements ("Holes", else "Holes 2",
  "Holes 3"...).
- A trim line drawn in pieces whose ends meet (CAD's lines and arcs) opens as one shape,
  as projects read it. A template saved with a trim line of several shapes (older apps
  allowed it) asks on opening, before anything else, which one is the trim line, in a bar at the bottom of the
  canvas as Import shapes asks for the panel's trim line: "Which shape is the template's
  trim line?", each shape by its name and size, the one picked (or under the pointer) drawn
  dotted and all brought into view. **Done** (Enter) keeps it and deletes the others;
  it can't be canceled (Esc does nothing). As in the Detect shapes and Import shapes
  bars, the Enter or Esc that ends typing in a field is the field's, not the bar's. Moving or deleting its shapes meanwhile answers it: the
  one left is the trim line, and with none left the template has no trim line. The template
  is then modified, to be saved, and the offer to simplify its polygons comes once it is
  answered. A trim line holding no shape opens as no trim line.
- After them, past a separator, **Detect shapes** (a magic wand) finds the trim line and holes on the
  reference, an image or a drawing (SVG, DXF, PDF), and adds them as elements; grayed out
  without a reference (its tooltip says why). Then **Import shapes...**
  (a sheet with a hole drawn on it) reads them from a drawing of the panel, an SVG, a DXF
  or a PDF of paths, and needs no reference. See [Reference](#reference) for both.
- There are no canvases, groups or stacking order: Group, Ungroup and the move buttons are
  left out.
- A click on the canvas selects the smallest shape under it, so clicking inside a button
  or a cutout picks that hole rather than the trim line around it (the trim line is picked
  from its own area or the list).
- **Reset**, in a shape's Properties, puts it back where it was and as large as it was
  when the template was last saved, or opened if it hasn't been saved since (its look,
  its element's color, stays as it is now). It is grayed out when the shape is already so,
  or was added since (nothing to go back to). Undo goes back.
- A shape selected anywhere (on the canvas, after adding it, with Undo) is shown in the
  list: its element opens if it was closed, and the list scrolls to its row. An element
  closed by hand afterward stays closed until another shape is selected.
- An element selected in the list (a click on its row, or the arrow keys) is brought
  into view on the canvas, the zoom kept unless it must change: the view stays as it is
  when its shapes are already in sight, moves to center them when they fit at the
  current zoom, and zooms out only for one larger than the view. An element without
  shapes leaves the view as it is.
- Every shape belongs to an element: a shape dragged or pasted to the top of the list is
  a hole there (in the color of the holes there), and one dragged into a holes group is
  that group's; a hole at the top of the list can be dragged into a group and back out.
  A group of shapes (pasted from a project) goes only into a holes group. Shapes the SVG
  draws in no element (drawn outside its layers in Inkscape, say) are listed at the top in
  red, with an error mark (also on the canvas, in the middle of one selected): drag them
  (at the top of the list or into a group) or delete them before saving.
- Shapes are drawn, moved, resized and point-edited as usual, in their element's color
  (on the canvas as lines drawn at the zoom, sharp however close it is, not as images),
  with no fill, paint or effects, as thin lines (0.05 mm in the editor; the saved
  `template.svg` keeps its 0.3 mm), and never tilted in 3D or distorted (Properties has no 3D tilt, Perspective or
  their reset buttons, and Ctrl doesn't tilt or distort them on the canvas); images, texts
  and canvases can't be added, and the
  Template, Page, View, Print and Colors in use panels are hidden meanwhile.
- Circles come in as circles (with their size), rectangles as rectangles (rounded or not),
  other outlines as paths whose points can be edited. A closed polygon or path that a
  rounded rectangle follows closely (within 2 % of its shorter side, 0.1 mm at least,
  its area within 4 %; turned along its longest side when that is closer) is offered as
  that rectangle, easier to change, or as a circle when that rectangle is a square with
  fully rounded corners. On opening, a dialog says how many shapes could be simplified
  ("Simplify shapes?"): **Keep as is** (Esc) leaves them; **Simplify** opens the same
  bar as Detect shapes' choices, which asks about each, one at a time, "Polygon, 24 corners, 3.6 × 3.6 mm" or "Circle Ø3.6 mm", the
  rectangle or circle picked to start with. **Done** on the last makes those picked
  rectangles and circles, keeping each shape's name (unless it is the default one),
  element and lines; **Cancel** (Esc) keeps every polygon. The dialog comes again the
  next time the template is opened if a polygon was kept. When the template's trim line
  is asked about first (above), the dialog comes once it is answered.
- The **Variables** panel stays: lengths, angles and numbers that the shapes' sizes,
  positions and rotations link to, as in a project (a changed variable moves or resizes
  every shape using it). They are saved in `template.json`, with each shape's links.

### Reference

A drawing to draw the template over: **Choose...** in the **Reference** section of the
Template properties panel takes a DXF, DWG, SVG, PNG, JPEG or PDF file (a PDF's first page, on white paper as a viewer shows it; a DXF's lines in black on white paper too; a DWG, when a converter is installed, converted to a DXF first, see [DWG files](#dwg-files)), shown at
its true size (a PNG or a JPEG from its resolution, 96 DPI when it says none; a
JPEG's from its JFIF header, else its EXIF, or its EXIF's when the JFIF header's is the
same rounded to whole numbers, and turned upright as its EXIF says), centered
on the template. A file that doesn't say its real size (an image without a resolution, an
SVG without a width and height in mm, cm, in, pt, pc or Q) gets a warning first:
**Import** (at its guessed size, to be typed in the Reference section or set with
**Set scale**) or **Cancel** (the reference it had stays). A DXF without units, or one
saying inches that would be over 1 m in them, is asked about instead, as Import shapes asks (see [Reference](#reference)): **Millimeters** or
**Inches**, the guess from its size selected, then **Import**, or **Cancel** (the reference it had
stays).

On the canvas it is shown with all its pixels up to 8192 on a side (other images up to
4096), smaller only when the graphics card can't hold that, and zoomed in each pixel is
a sharp square, as an image editor shows it, so that the edges to draw along don't blur;
a larger image is shown smoothed instead, its pixels being fewer on screen than in the
file. Zoomed out it is smoothed.

- Everything about it is in the **Reference** section, at the bottom of the Template
  properties panel: its file (an eye that hides it, the file's name, its
  path in the tooltip), opacity, position (a circular arrow after it puts it back where it
  was when the template was last saved or opened; grayed out when it is there, or for a
  file chosen since and not saved yet; and under it, **Align**: six buttons lining it up,
  as drawn, turned or not, with the page's left edge, middle across, right edge, top edge,
  middle down and bottom edge; then **Center the panel**, which moves it so the panel
  found on it lines up with the template's trim line (the middle of the trim line element's
  shapes), or is in the middle of the page when there is no trim line yet, whatever the
  margins around the panel in the image; only moved, never scaled or turned. On a drawing
  (an SVG, a DXF, a PDF of paths) its closed paths are read, as Detect shapes reads them,
  and when several could be the panel a bar at the bottom of the canvas asks which one,
  as Import shapes asks for the trim line: the one nearest the trim line's size picked to
  start with (without a trim line, the one enclosing the most), drawn dotted, **Center**
  (Enter) or **Cancel** (Esc, the reference left where it is); nothing else can be done
  while it is asked (panels, menus, the canvas and shortcuts wait), so the reference stays
  as it was read. Grayed out while Detect shapes or Import shapes runs or asks. On an image, or a drawing
  whose paths can't be read: the middle of the box of the largest region of the panel's
  tone, found as Detect shapes finds the trim line, on the image reduced to 2048 px. Undo
  goes back, and a toast says why when no panel is found), size (its aspect kept; a circular arrow after it puts it
  back at the size its file gives: an image's resolution, 96 DPI if it says none, or a
  drawing's units, for a DXF without units in millimeters or in inches, whichever is
  nearer its size; grayed out when it is at that size) and rotation, then
  **Choose...** (another file replaces it) and **Remove** at the right; a note with a
  Choose... button when there is none. **Set scale** is in the canvas' tool bar (see
  [Template tool bar](#template-tool-bar)), **Detect shapes** and **Import shapes** in the
  Elements panel's (see [Elements panel](#elements-panel)). It is
  not in the Elements panel and is drawn under every element.
- It isn't picked on the canvas: a click or a drag on it selects or moves nothing there,
  so the elements over it can be worked on freely. Only **Remove** takes it away: Delete
  and Cut never do.
- **Set scale** scales it by a length known on it, for a photo or a scan whose
  resolution is wrong, measured by a distance or a diameter (picked in its menu):
  - By a distance: click two points on it (the line snaps level or plumb when within 3° of
    it, or 6 screen pixels for a short one; Shift always keeps it so, Alt places it
    freely). Drag one end to move it (the other stays; it snaps as above), or the line to
    move it whole.
  - By a diameter: click the center of a round shape (a hole, a button), then a point of
    its edge: a circle is drawn around the center through that point. Drag its edge (or
    the point on it) to make it larger or smaller about its center, or its center or
    inside to move it whole.
  - Either can also be drawn by a drag instead of two clicks: press at the first point
    (the line's first end, the circle's center), drag, and let go at the second.
  - Its length shows in a red label as it is drawn (Ø before a diameter), where it is
    whole on the canvas (a small gap kept from its edges, the rulers and the tool bar)
    and never on what it measures. For a line: beside its middle, then its second point,
    then its first, trying each side in turn, then centered above or below its middle;
    always above or below the line, never on it. For a circle: outside it, just past its
    edge point, else further around it; inside it when there is no room outside and it
    is large enough (beside its center, off the radius); never across its outline.
    Failing all that, it is moved in from the canvas' edges, never over the panels or the
    tool bar. Once both points are
    placed, the label is a field, the length measured shown in it, faded: type the real
    distance or diameter there, in mm, and Enter. It is scaled evenly about the line's
    first point, or the circle's center, which stays where it is; Undo goes back, and the
    circular arrow after its size in the Reference section puts it back at the size its
    file gives. Enter with nothing typed takes the length measured as it is: the scale
    stays, and setting it ends. Esc or Select stops at any time.
- **Detect shapes** (a PNG or JPEG reference, or a PDF whose first page draws an image,
  such as a scan: its page is read as it is shown, at 10 px per mm, at most 4096 px on a
  side; a PDF of paths is read as a drawing, below) finds the panel's
  trim line and holes on the image and adds them as shapes, at the reference's place and
  scale, so set its scale first. The image is checked
  before anything is added, and a toast says what makes it unfit: smaller than 200 pixels
  on a side, fewer than 2 pixels per mm, no two clear tones (a dim, blurred or unevenly lit
  photo), edges that aren't plain background (the panel running off the image), or no
  region large enough to be the panel. A panel printed with artwork, whose tones run from
  dark to near white so that no gray level splits them from the paper, is still read when
  the paper along the image's edges is one flat tone: then only that tone is background,
  and white specks narrower than about half a millimeter in the artwork stay with the
  panel, so that one touching a hole doesn't change its shape. A white area of the
  artwork is told from a hole by its edge: a hole is cut, the panel right around it
  clearly darker than the paper (lighter, on dark paper), where a highlight fades into light gray; such an area is
  left out. A hole joined to a white area beside it is the circle inside them whose edge
  theirs follows most of the way round; a hole that is itself nearly round (a near-round
  ellipse, a square with large rounded corners) is found that way too, with its own shape
  offered as the other choice. It reads a solid panel (a scan of the plate, dark
  on light or light on dark) and a line drawing (shapes then along the lines' middle).
  Transparent parts are background, whatever color is under them: laid over white when
  what is opaque is mostly dark, over black otherwise. An image larger than 4096 pixels
  on a side is reduced to that first, as a JPEG reference is when imported (a pixel is
  still finer than the sizes' 0.1 mm), so that a large scan takes a moment. Detection
  runs in the background, with a progress window as an export has (what it is doing:
  reading the image, finding the regions, fitting the shapes; the time taken; and
  **Cancel**, after which a toast says it was canceled and nothing is added); the
  template can't be changed meanwhile.
  Each hole is fitted with a circle, an ellipse or a rectangle (corners rounded or not);
  regions under 2.5 mm across (text, dust) are left out. A region no shape fits closely
  (an L, a triangle, a cross), the trim line included, is traced along its edge as a
  polygon with few corners (within 1 % of its larger side, a pixel at least), each corner
  where the straight lines its two sides follow meet, so that rounded corners don't tilt
  its sides; a corner rounded by more than a few pixels is then rounded again, by the
  radius told by how far its outline lies from that point, as a curve joining its two
  sides. It is asked about like the others, between "Polygon, 6 corners, 30.0 × 35.0 mm"
  and the rounded rectangle of its box, the rectangle picked to start with (easier to
  change); a polygon kept goes in a holes element of its own ("Hole 30.0 × 35.0 mm"), without size
  variables. Those that can't be traced either are skipped and counted. A rectangle's corner radius is measured at its corners,
  less how far its straight edges lie inside its box (blur, a slight tilt). When two of
  them fit a shape about as well (a hole between an ellipse and a rectangle with fully
  rounded ends), or an ellipse is near round (width and height within 10 %: a circle
  scanned a little out of round, a circle of their average diameter then offered too),
  the user chooses, one shape at a time (the trim line first, then the holes top to bottom
  and left to right), in a bar at the bottom of the canvas: "Which shape? 2 of 4", "A
  hole" or "The trim line", and its fits ("Ellipse 7.2 × 7.8 mm", "Circle Ø7.5 mm",
  "Rounded rectangle 7.2 × 7.8 mm, corners 3.6 mm"), the closer first. The circle is
  picked to start with when the choice is between a circle and an ellipse (a hole is most
  likely round), the closer otherwise. The shape asked about is drawn dotted on the canvas in the fit picked, or in
  another while the pointer is over it, and the view zooms in close on it (it takes
  about half the view, with at most 20 mm around it and 12 mm across at the least, so
  even a small hole is seen large). The arrow keys move it, in every fit, before it is
  added (1 mm, 10 mm with Shift, 0.1 mm with Ctrl), to correct where it was found. Its
  sizes in the fit picked are in red fields on the canvas, as the scale's length is,
  outside the shape: a circle's diameter (Ø), right of it; an ellipse's or a
  rectangle's width (w) above it and height (h) right of it; a rectangle's corner radius
  (r, 0 for square corners) beside its top right corner; each moved to another side
  when it doesn't fit there (the canvas' edges, the bars, the other fields). They show
  the sizes detected; what is typed in one changes the shape as it is typed (about its
  center; a corner radius stays at most half the shorter side), and the fit's text in
  the bar follows. Another fit, or another shape, shows its own sizes. While typing in
  one, Enter and Esc leave the field rather than go on or cancel; Tab and Shift+Tab go
  round the shape's fields. An ellipse typed round keeps its w and h fields until the
  field is left (10 typed on the way to 10.5 doesn't make it a circle), then becomes a
  circle with its Ø field.
  **Next** (Enter) goes to the next
  choice, **Back** to the one before, and on the last **Add the shapes** adds them all.
  **Skip** (Delete) leaves the shape out (a speck, a mark that is no hole) and goes on
  to the next in one step, or on the last adds the others: nothing is drawn for it and
  it isn't added, nor counted in its group's sizes. Coming back to it, the bar says it
  was skipped, and a fit picked brings it back. When the trim line is skipped, no trim
  line is added. Skip isn't there when the polygons of a template being opened are asked
  about.
  **Cancel** (Esc) adds nothing. Detect shapes can't start again meanwhile. Once it is
  over (the shapes added, or the choices canceled), the view fits the page again, as
  after the close-ups on the shapes asked about. A round hole
  with fully rounded corners is always a circle, without asking. The trim line found is
  added as the template's trim line when it has none; the reference and all the shapes
  then move together so that its middle is in the middle of the page (they keep their
  places on each other; one Undo takes it all back). When shapes are added to a template
  that has a trim line, its trim line is kept: the one found isn't asked
  about nor added (the panel is still found, to look for the holes in it), and the toast
  says so; to detect it again, replace the template's shapes. The holes go into new holes elements, one per kind and size
  ("Holes Ø28.7 mm"), each hole at the group's average size; a group with holes whose
  sizes were typed while choosing takes those sizes (their average) instead, so what was
  typed is kept. The sizes found (and their averages) are rounded to 0.1 mm, as close as
  an image measures; their positions are not; sizes typed are kept as typed. Each group gets length
  [variables](#variables) for its size, which all its holes are linked to:
  `holes1_diameter` for circles, `holes2_width` and `holes2_height` for ellipses and
  rectangles, and `holes2_radius` for rounded corners (the trim line's are `outline_width`
  and so on), in English whatever the interface's language; the number is the first that
  gives names no variable has. When the
  template already has shapes, a dialog first asks whether to **Add** the shapes found to
  them or **Replace all** (the trim line and the holes elements removed, and the
  variables left unused deleted: those only their shapes used, and those Detect shapes
  made, known by their names, that nothing uses any more; then the shapes found added;
  nothing is removed if the image can't be read). A toast says what was added; Undo
  removes it all.
- **Detect shapes** on a drawing (an SVG or DXF reference, or a PDF whose first page draws
  no image) reads its paths as **Import shapes** does (below): the trim line asked about first
  when several paths could be it, small paths and those inside a hole left out, exact
  shapes and close fits; but the shapes go where the reference shows them, at its place,
  size and turn, rather than in the middle of the template (then moved with it, as below),
  and the toast says "Shapes detected". There is no image to check, nor a progress window: reading is quick.
- **Import shapes...** reads the shapes from a drawing of the panel rather than finding
  them on an image: an SVG (at its true size: its units, `px` at 96 per inch), or a PDF
  made of paths (its first page, 72 points to the inch, as a vendor or a CAD program
  exports a panel; a PDF holding a scan is a reference for Detect shapes), or a DXF
  (its model space, at the units its header says; blocks read where each insert places
  them, turned, scaled or mirrored; ellipses read; text, hatches and dimensions left out),
  or a DWG when a converter is installed (converted to a DXF first, see
  [DWG files](#dwg-files)).
  A DXF that doesn't say its units (as AutoCAD R14 and older files don't) is asked about
  first, in a dialog: "{file} doesn't say its units", "Which units give the panel its real
  size?", **Millimeters** or **Inches** as radio buttons, each with the size the drawing
  has in them under it ("Size: 297 × 197 mm"; in meters from 1 m), the guess from its
  size selected and its size said to be "the likelier for a panel" (millimeters when it
  would be over 1 m wide or tall in inches, else inches), then **Import**, or **Cancel**
  (Esc too), which imports nothing. So is one whose header says inches but that would be
  over 1 m wide or tall in them (drawn in millimeters in a drawing set to inches, as a
  DWG made from an imperial template often is): "{file} says it is drawn in inches", then
  why that is doubted ("In inches, though, it would be far too large for a panel: drawings
  made from an imperial template often say inches while being drawn in millimeters."),
  **Millimeters** guessed. It needs no
  reference. Its closed paths are read, filled or stroked; lines that don't close, text
  and images are left out, and a path drawn twice (filled, then stroked) counts once.
  When the drawing has several closed paths, a bar at the bottom of the canvas first
  asks "Which shape is the panel's trim line?" among the five largest, the one enclosing
  the most others picked to start with; the one picked, or the one under the pointer,
  is drawn dotted, and all are brought into view. **Next** (Enter) goes on, **Cancel**
  (Esc) adds nothing. When the trim line then runs the other way from the template's
  page (portrait on a landscape page, or landscape on a portrait one; a square one, or
  a square page, never), or from the template's own trim line when the holes are added
  to it, the same bar asks "Turn the drawing?", saying which runs which
  way: **Not turned**, **90° clockwise** (picked to start with), **180°** or **90°
  counterclockwise**, as seen on the canvas, around the trim line's middle. The turn
  picked, or the one under the pointer, is shown at once: the drawing shown as the
  reference (see below) turns, and the trim line and its holes are drawn dotted where
  they would go (all that shows when the template has a reference of its own, which
  doesn't turn); every turn is brought into view. **Next** (Enter) goes on with the
  drawing turned, **Cancel** (Esc) adds nothing. A rectangle is made unturned whatever
  side it was drawn from: a turned panel's trim line comes in as a plain rectangle. The
  holes are the paths inside the trim line; those outside it,
  those inside a hole (a button's cap drawn in it), and those under 2.5 mm across (text
  drawn as paths), as Detect shapes leaves them out, are left out, and the toast counts
  them. Each shape is made what it draws when it is exactly a circle or a rectangle
  (rounded or not); otherwise an ellipse (or circle) or a rounded rectangle that follows
  it within 0.02 mm is taken without asking (a circle another program drew with its own
  Beziers); one that follows it less closely, within the tolerance of polygons offered as
  rectangles (2 % of its shorter side, 0.1 mm at least), is asked about in Detect shapes'
  choices bar, against the path as it is drawn; a path nothing follows (a D-shaped hole)
  is kept as it is, its curves too, in a holes element of its own ("Hole 23.7 × 26.1 mm"),
  shared with the paths of the same shape: the same corners and curves within 0.01 mm,
  moved (not turned nor mirrored), drawn from any corner, one way round or the other
  ("Holes 23.7 × 26.1 mm", without size variables). The rest is as Detect
  shapes: the trim line is added as the template's trim line when it has none, the holes into one
  holes element per kind and size with size variables, the template's shapes added to or
  replaced (the same question, asked before the file dialog opens when the template
  already has shapes), and a toast ("Shapes imported") says what was
  added. The trim line's middle is put in the middle of the template's frame, or on the
  template's trim line when it is kept, so the holes fall in place on it. Undo removes it
  all.
- When the template has no reference, **Import shapes** shows the drawing as one while it
  runs, at its true size, centered on the template, and reads its paths where it shows
  them, so the trim line question and the choices are seen on it. The shapes then lie on
  the drawing: a trim line added puts both in the middle of the page, as Detect shapes
  does; one kept moves the drawing so the path picked lies on it. Canceled, the drawing
  goes. Once the shapes are added, a dialog asks "Keep {file} as the template's
  reference?": **Keep as reference**, or **Remove** (Esc too); the shapes stay either
  way. The import and the answer are one step for Undo. A drawing whose size isn't known
  isn't shown: the import goes on as without it; a DXF whose units were asked is shown
  at the units answered.
- A DXF, as a reference or read by Import shapes, is framed by what it draws, leaving out
  stray marks: open lines under 2.5 mm across and points that touch nothing else (as some
  exporters leave at the origin, one per layer), measured at the file's own units (its header's, or
  the guess for one without), so the frame is the same whatever units it is read at; the frame has a margin of 0.1 % of its larger side.
- Saving copies it into the template's folder as `reference.<extension>`, with where it
  lies in `template.json`. Only the template editor shows it: projects, export and print
  never do.


### DWG files

A DWG (AutoCAD's own format) is taken wherever a DXF is: as the reference, and by
**Import shapes**, when a converter is installed on the computer. DWG is closed (no
published specification) and changes with AutoCAD's versions, while DXF is the open format
CAD programs exchange drawings in: so the app doesn't read DWG itself, nor ship a converter: the converter turns the file into a DXF, which is then
read as any DXF (its units asked about as a DXF's are). The converter is the one chosen in
[Preferences](#preferences) while it is there, else LibreDWG's `dwg2dxf` on the `PATH`
(on macOS, in Homebrew's folders too), else the ODA File Converter (on the `PATH`, or
where its installer puts it, the newest version first). When none was chosen and both are
installed, a DWG that needs converting asks first which converter to use ("Which converter
should convert R16.dwg?", under it why a DWG is converted, each converter by its name with its path under it, the preferred converter picked (see
[Preferences](#preferences); dwg2dxf when none is preferred), then
**Convert** and Cancel); **Remember my choice** keeps the one picked as the converter
chosen in Preferences, so the question isn't asked again. It is asked for a DWG converted
before too, so that it can be imported again with the other converter (the one used
before gives its DXF back at once). The
file dialogs of **Choose...** (Reference) and **Import shapes...** offer DWG files ("DXF,
DWG, SVG, PNG, JPEG, PDF") only when one is found, looked for each time a dialog opens,
so one installed while the app runs is found. The conversion runs in the background, with
a progress window as an export has ("Converting R16.dwg", the time taken and Cancel); a
converter still running after 2 minutes has hung, and is stopped. The DXF is kept in the
cache's `dwg` folder, named by the SHA-256 of the DWG and the converter, and by the DWG's
own name (`R16.dxf` for `R16.dwg`): a DWG converted once by a converter isn't converted
again by it, and each converter's DXF is kept apart (with no converter installed, the DXF
either one made before still opens); a DXF the converter didn't
write to its end (it crashed or was stopped) isn't kept. The reference's copy in the
template folder is that DXF. The dialogs asked about it as it is chosen (its units,
keeping it as the reference after Import shapes) name the DWG, the file the user chose.
The DXF's OBJECTS and THUMBNAILIMAGE sections are left out: nothing in them is read, and
what LibreDWG writes there doesn't read. When the converter fails (or was removed since
the dialog opened), a message says so (and suggests saving the drawing as a DXF from the
CAD program).

### Saving

Saving writes `template.svg` (in mm, a layer per element: circles as circles, arcs as
arcs, curves as Beziers) and `template.json`; an older template's DXF files are replaced by
it. Every shape drawn in one piece gets an `id` in the SVG, kept from save to save.

## Template file format

Each subfolder of a templates folder holding a `template.svg` (or, for an older template,
DXF files) is one template. The SVG draws every element, each in a group of its own (an
Inkscape layer), and a `template.json` file next to it describes the elements, each by its
group's `id` (the app always writes its fields in the order shown below):

```json
{
  "name": "T16",
  "vendor": "Cosmox",
  "description": "16-button arcade controller",
  "version": "1.1",
  "verified": true,
  "page": { "size": "A4", "orientation": "landscape" },
  "elements": [
    { "kind": "outline", "id": "outline", "name": "Trim line", "color": "#ff00ff" },
    { "kind": "holes", "id": "action-buttons", "name": "Action buttons", "color": "#00aaff" },
    { "kind": "holes", "id": "menu-buttons", "name": "Menu buttons", "color": "#00aaff" },
    { "kind": "holes", "id": "fastener-holes", "name": "Fastener holes", "color": "#ff8c00" }
  ]
}
```

- The SVG can be edited in Inkscape: its units are worked out (a file in mm keeps its
  size; one in `px` is read at 96 per inch), and so are transforms, styles and the basic
  shapes. Only outlines count: text, images and fills are ignored. Every shape must be in
  an element's group: shapes outside them (in a group named by no element, or in none) are
  ignored by projects, and shown as errors in the template editor. An element whose group
  is missing draws nothing.
- `kind` is `outline` (the trim line, one per template) or `holes` (as many elements as
  needed). The trim line's group always has the id `outline` (or `outline-2` and so on
  when a holes group has that id), whatever its name and the interface's language. One
  named "Outline" or "Contour", its default name before it was called the trim line, is
  shown under the trim line's name in the interface's language. The template editor writes the holes at the top of its list in the `artwork-creator-root-holes`
  element (no holes group takes that id) and opens it as them again. No two ids of the
  SVG, an element's group or a shape, are the same.
  `buttons` and `cutouts`, from older templates, are read as `holes`; the template is saved
  with `holes`. An `anchors` element from an older version is ignored: the centers of the
  holes replace it.
- `vendor`, `model`, `name`, `color` (`#rrggbb`) and `page` are optional. `name` defaults to the
  folder's name. An element's `color` is its line color on the canvas and in the export,
  always written by the template editor; one missing is magenta for the trim line, orange for
  holes. A `placement` left by an older version is ignored.
- `page` is the page the template is made for: `size` is `A5`, `A4`, `A3`, `A2`,
  `Letter`, `Legal` or `Tabloid`, or `[width, height]` in mm for a custom page;
  `orientation` is `landscape` or `portrait`.
- `version` (such as `"1.2"`) tells versions of a template apart for people; the app tells
  them apart by their files' contents in any case.
- `verified`: `true` when this version was printed and checked on the controller (it
  fits); absent (the app writes nothing then) or `false` when not. It belongs to the
  version: the Template properties panel clears it when the version changes. A template
  repository's release copies it into its index; a template installed read-only from a
  repository is also verified when the index said so (its `source.json`), as a version
  can be marked there after its release.
- `description`, `texts` and `engines` are optional in a `template.json`, for template
  repositories (see [docs/template-repository.md](template-repository.md)); the editor
  only saves a template with a description. `description` is one line in English
  (`"16-button arcade controller"`), set in the Template properties panel. `texts` gives, for each language code, a
  catalog from the template's English texts (its name, description and element names) to
  that language's: `{ "fr-FR": { "Action buttons": "Boutons d'action" } }`. `engines` says
  which versions of the app the template needs, as a Cargo version requirement:
  `{ "app": ">=0.25.0" }`; a repository copies it into the template's index, and the
  template manager offers a version only to the apps it names. The app doesn't show or
  edit them yet.
- Fields the app doesn't know (those three, or fields of later apps) are kept as they are:
  saving a template in the template editor, copying it, exporting and importing it never
  remove them. The app writes them after its own fields, in alphabetical order.
- Without `elements`, the whole `template.svg` (or else the folder's single DXF file) is
  used as the trim line.
- An older template draws each element in its own DXF file, named by `"dxf":
  "outline.dxf"` instead of `id`; it is still read, and saving it from the template editor
  turns it into a `template.svg`. Its DXF files must share the same coordinates, as when
  they are exported from one drawing. A trim line drawn as separate lines and arcs is joined
  automatically. `units` (`mm`, `cm` or `inch`) is used when DXF files don't declare their
  units (the SVG says its own).

The template editor adds what a template is made from. A copy names its `source`
(`{ "name": "T16", "vendor": "Cosmox", "version": "1.1" }`; its name and version are
required, its vendor optional: a `source` lacking its name or version is ignored, and a
copy of a template without a version gets none). `variables` lists the template's
variables, as a project saves them, and `bindings` the formulas of each linked shape, by
the `id` the editor gives that shape in `template.svg`; `bindings_origin` is where the
SVG's top-left corner was on the editor's page, X and Y formulas being page positions
(they are moved along when the template opens elsewhere on its page). `guides` are the
editor's guides, each `at` mm from the SVG's top-left corner, so they stay on the
template whatever its page; changing them doesn't count as a change of the template for
the projects that use it. Projects only use the shapes as drawn:

```json
{
  "variables": [ { "name": "pitch", "kind": "length", "value": 24 } ],
  "bindings": { "action-buttons-1": { "x": "pitch * 2", "width": "pitch - 6" } },
  "bindings_origin": [20, 20],
  "guides": [ { "vertical": true, "at": 32.5 } ]
}
```

## Layers

The **Layers** panel lists the project's layers and groups, top of the list drawn on top.

### Kinds

- **Image**, **Text**, **Shape** (including SVG paths and background layers) and
  **Canvas** (a shape to paint in), added by the buttons under the list (Image, Text,
  Shape, Canvas), their shortcuts, or by dropping image or SVG files on the window.
- **Groups** hold layers and other groups; a group's opacity is applied to the group as a
  whole. A folded group hides its layers in the list.

### The list

- Each row has a thumbnail, the name, an eye (show / hide) and a padlock (lock / unlock).
- **Rename** a layer or group (also a group's layers, and in the template editor an
  element or its shapes) in the list: double-click its name, press **F2** for the
  selected row, or choose Rename in its right-click menu or the Edit menu. The name
  becomes a field, its text selected; Enter or a click elsewhere keeps the name typed
  (an empty one is ignored), Esc keeps the old one.
- Rows are dragged to reorder or to move into or out of a group; the buttons move the
  selection up, down, to the top or the bottom of its group.
- Marks on a row: a bent arrow for a layer clipped to the one below; ⚠ for an image that
  prints at a low resolution; a broken chain, in the warning color, for links to
  variables that no longer exist (naming them in its tooltip; also on a folded group
  holding one); a missing image file is named in the tooltip.
- **Up** / **Down** select the layer above / below (in the layer list clicked last).
- With no layers yet, the panel says how to add some.

### Operations

- **Cut, Copy, Paste** layers and groups, within a project, into another one, or between
  two windows of the app. A paste goes where a new layer would (below). Copies land 5 mm from the
  original, each one a step further. The first paste of a cut, or of a copy from another
  window, lands in place. Layers pasted into another project bring their color variables
  along, unless that project gives the name to another variable.
- **Duplicate**: a copy whose name is taken is named "name copy", then "name copy (2)",
  and so on (the same for pastes).
- **Group** puts the selection in a new group ("Group n"), or adds an empty group;
  **Ungroup** takes its layers out.
- **Delete** removes the selection.
- **Hide**: a hidden layer is neither shown nor printed.
- **Lock**: a locked layer does not move or change on the canvas, but a click selects it
  when no unlocked layer is under the pointer (so the layer toolbar and Properties work on
  it); a padlock in its middle shows it is locked.

### Naming and placing new layers

- A new layer (added, imported, drawn or pasted) goes into a group only when that group
  is selected, at its top. With a layer selected, it goes at the top level of the list,
  just above that layer, or above the group holding it when it is in one. With nothing selected, it
  goes at the top of the stack. In the template editor, a new shape goes next to the
  selected one, in its element.
- New text and shape layers go in the middle of the template, or of the view when that is
  out of sight.
- A new shape or canvas is named with two random words, an adjective and a noun (Swift
  Otter, Golden Comet...), a name the project doesn't use yet. A new text says such a
  name, selected to be typed over, and is named after its text until renamed.
- An image layer is named after its file.

### Properties panel

Shows the selected layer or group (or says to select one):

- **General**: position (x, y), size (w, h) with an aspect-ratio lock, rotation with
  its angle dial, 3D tilt and perspective, opacity, blend mode, clip to layer below, Flip H
  / Flip V, **Fit page** (cover the whole page), **Fit template** (cover the template's
  trim line), **Reset** (fit inside the page, no rotation), Reset distortion, Reset 3D tilt,
  and **Align** (below).
- Then the sections of its kind: Image (source size in pixels, print resolution), Text,
  Shape, and Effects.
- A number field's unit is shown after the field.

## Image layers

- PNG, JPEG, WebP, BMP and GIF, added by the Image button (several at once) or by dropping
  files on the window. Images that can't be loaded are named in a message.
- The image file is never changed: effects, crops and transforms are applied when drawing.
- Properties show its source size in pixels and the resolution it prints at.
- **Low resolution warning**: image layers that would print below a chosen resolution (150
  DPI by default, set in the Print panel) are flagged with a ⚠ in the layer list, in
  Properties, in the Print panel and in the Export window. The resolution is measured where
  the image is stretched most, distortion included.

## Text layers

- Typed in place on the canvas (double-click a straight text), in any installed font
  (searchable list), bold and italic, multi-line text aligned left, centered or right,
  font size (pt), letter spacing (in thousandths of the font size), line spacing (in font
  sizes), color (or gradient or pattern) and outline thickness.
- Text layers move, scale, rotate, distort and take effects like images, and are drawn at
  the export resolution so they print sharp.
- Characters the font lacks (other scripts, symbols, emoji) are taken from the system's
  fallback fonts, or the built-in emoji font; Properties list the fonts used ("Also
  from"). Characters no installed font has are named.
- Fonts, fallback ones included, are saved inside `.artwork` projects (except those whose
  license forbids embedding them), so a shared project looks the same elsewhere. A font
  that is not installed and not in the project is shown with the built-in font, with a
  warning.
- A text can be linked to a text variable (see [Variables](#variables)).

### Typing on the canvas

While typing in a text layer on the canvas, the keys edit the text as in any text field:
arrows, Home / End, Shift to select, Ctrl+A / C / X / V, Ctrl+Z for the typing itself. A
click on the text moves the cursor, a drag selects, a double click selects a word. Esc or
a click outside stops. Dragging a handle stops typing and transforms the layer as usual.

### Text along a path

The **Path** of a text: Straight, **Arc** (bent by **Bend**: at 100% the first line makes
a whole circle; below 0 they bend down), **Circle** (the layer centered on it, so its
center snaps to a button's center; its **Radius** set), or **Shape layer** (following the
outline of a shape layer, curves included; a text following a shape moves with it).

- **Position** along the path (a share of its length, from its start: the top of a
  circle), **Other side** (the text on the other side of the path, running the other way:
  inside a circle, readable at its bottom) and **Baseline shift** (its distance from the
  path).
- Each letter stays upright on the path.
- Text on a path is typed in Properties, not on the canvas.

## Shape layers

- Kinds: **rectangle** (with rounded corners: corner radius, its field marked by a
  rounded corner icon), **ellipse**, **line**,
  **polyline**, **polygon**, **regular polygon** (number of sides), **star** (number of
  points and inner radius, as a share of the points' distance) and **path** (from
  [SVG import](#svg-import)). A shape keeps the kind it was made as.
- The Shape button opens a menu of the kinds (and Path..., Background); its shortcut adds
  the kind added last.
- **Stroke**: width (in mm, centered on the outline; resizing the shape keeps it), color
  (or gradient), opacity, dashes (solid, dashed, dotted, dash-dot), line ends (flat, round,
  square) and joins (sharp, round, beveled).
- **Fill**, for closed shapes: a color, gradient or pattern. A path's fill rule: nonzero
  or even-odd (inner outlines are holes).
- Shapes move, rotate, distort and take effects like images, and are drawn at the export
  resolution. Resizing a shape keeps its stroke width in mm.

### Drawing lines, polylines and polygons

Picked in the Shape menu, they are drawn on the canvas: each click places a sharp point,
and a press dragged places a smooth one, pulling out its curve handles. A click on the
first point closes a polyline into a polygon; a double click, **Enter**, **Esc** or a right
click finishes; a line is done at its second point.

### Editing points

Double-click a line, polyline, polygon or path (or **Edit points** in Properties) to edit
its points; Esc or selecting something else stops.

- Drag a point to move it, or double-click a segment to add a point there; the curve keeps
  its shape.
- The picked point shows its curve handles, and its neighbors the ones facing it: drag them
  to bend the curve. A smooth point's two handles turn together; **Alt** moves one on its
  own.
- Double-click a point to make it smooth or sharp. **Del** removes the point picked last
  and the **arrow keys** nudge it.
- While drawing or editing points, **Shift** keeps the segment at 15° steps, and points
  snap to the template's shape centers unless **Alt** is held.

## SVG import

An SVG file picked from **Path...** in the Shape menu or dropped on the window comes in as
shape layers above the selection.

- A group is made for each of the file's own groups that has an id or an opacity. When
  that makes several layers and groups, they all go in one group named after the file, so
  the layer list gets one entry.
- Fills, strokes (width, color, opacity, caps, joins, dashes as the nearest of the app's
  styles), linear and radial gradients and fill rules are kept.
- It keeps its true size, shrunk to fit the page if larger.
- A path made of several outlines (a letter with a hole, a logo in one piece) becomes a
  **path** shape, its fill rule (nonzero or even-odd) set in Properties and its points
  edited like a polygon's.
- Only shapes come in: texts, images, scripts, links, embedded HTML, filters, masks,
  clipping and patterns are left out (the app says which), and nothing the file points to
  is ever loaded. Too large files, and shapes past a maximum count, are refused with a
  message.

## Background layers

**Background** in the Shape button's menu (Ctrl+B) adds, at the bottom of the stack, a
shape filling the template's trim line grown by the bleed, so the print has no white rim
where the cut drifts.

- It starts with the page background's color, gradient or pattern, and its fill, opacity,
  blend mode and effects change as any shape's.
- Unlike the page background, it can go anywhere in the stack, be hidden, or have layers
  clipped to it.
- It follows the trim line: another template, a new version or another bleed redraws it,
  and it can't be moved, turned or reshaped by hand (nudging, aligning, flipping or
  turning a group leaves it where it is).
- A template with no closed trim line can't have one (the app says so).

## Painting

Only a **canvas** is painted in: a closed shape added with the Canvas button (see
[Canvases](#canvases)). Other shapes, even closed ones, can't take paint. A shape painted
in by an older version of the app, before only canvases could be, is a canvas when the
project opens.

- While a canvas is selected, a tool bar at the canvas' top left has **Select**,
  **Pencil**, **Brush**, **Eraser** and the **Eyedropper**; the tool picked last comes back
  whenever a canvas is selected. With anything else selected, the paint tools and Clear
  the paint are hidden: only Select and the Eyedropper stay. Each tool has its color and width (in mm on the page) on the
  tool bar. Esc goes back to selecting.
- The **pencil** paints an even line.
- The **brush** comes in several kinds, picked in the menu its tool bar button opens (its
  icon shows the kind in use): **round** (thinning out at both ends), **calligraphy** (a
  flat nib at an angle set by turning the wheel on the tool bar, double-click for 45°:
  broad across it, thin along it), **marker** (square ends, at half the color's opacity,
  like a highlighter), **spray** (dots scattered around the line, denser in the middle, as
  thick as the density set on the tool bar) and **bristle** (thin lines side by side,
  swelling and running dry here and there, like a dry brush).
- The **eraser** cuts the selected shape's strokes where it passes; a stroke crossed in the
  middle becomes two, a spray loses the dots it passes over.
- **Clear the paint**, next to the tools, empties the selected shape of all its strokes at
  once (Undo brings them back).
- With a pen on Windows, the width follows its pressure.
- Strokes are vectors, sharp at any size and in the PDF, cut off at the shape's outline,
  over its fill (the background) and under its stroke (the border): painting never changes
  the shape.
- Resizing the shape (by its handles or its Size) stretches its strokes, or, with
  **Stretch paint** off in its Properties (shown for canvases only), leaves them where they are on the page, the
  shape showing more or less of them, as when its points are moved. Ctrl+Alt on a handle
  does the other way for that drag. Turned into a line or polyline, it hides them until it
  is closed again.

### Canvases

The **Canvas** button, next to Image, Text and Shape, opens a menu of the closed kinds
(rectangle, ellipse, polygon, regular polygon, star) and adds one to paint in, without
fill or stroke (its outline shows dashed on screen, not printed), with Select in hand:
half the page's size (an ellipse starts as a circle, its handles stretch it), or, for a
polygon, drawn point by point as from the Shape menu. Its shortcut adds the kind added
last.

## Eyedropper

On the canvas' tool bar (always there, with Select, when no canvas is selected) and
in **Tools > Eyedropper** (I).

- With it in hand, a swatch next to the pointer shows the artwork's color under it and its
  code (the page and its layers, without the template's lines, guides or handles).
- A click takes it: it becomes the paint's color and its hex code is copied to the
  clipboard.
- A Ctrl+click also adds it to the colors in use, first (each one before those added
  earlier, a thin line below them), in the Colors in use panel and in every color picker.
- Esc goes back to selecting.

## Fills: colors, gradients and patterns

A shape's fill and stroke, a text's letters and the page background can each be **Solid**
(one color), a **Linear gradient**, a **Radial gradient**, or (fills, texts and page) a
**Pattern**, or (a shape's fill) **Generated**, chosen with the switch next to its color.
A gradient's, pattern's or generator's settings show below it, under a **Settings** header
that folds them away.

### Color pickers

- Every color picker (text, outline, fill, stroke, effects, page background) shows the
  color variables and the colors already used in the project; a click on one applies it.
- Below its sliders, the color's **Hex** code, to type or copy (`#RRGGBBAA` sets the
  opacity too), and its **Opacity** in %. Hovering a color button or swatch shows its code
  and opacity.
- **Save this color** makes a color variable of the color and links to it (only for a color
  that can be linked: not the paint color, a color variable's own or a template element's
  line color).
- See [Variables](#variables) for linked colors.

### Gradients

- A linear gradient runs at an angle (0° upward, turning clockwise: 90° from left to
  right), from one corner of the layer's box to the opposite one.
- A radial one grows from a center (its position and radius can be set) in an ellipse the
  shape of the box.
- Its colors sit on a bar: click the bar to add one, drag one along it, right-click it to
  remove it (two always stay). The box under the bar, pointing at the selected one, sets
  its color, its place (a slider) and removes it.
- Each color has its own opacity and can be linked to a color variable.

### Pattern fills

- An image (PNG, JPEG, WebP, BMP, GIF) repeated side by side: pick **Pattern** in the
  fill's switch, then the image; a click on its name chooses another. An image that can't
  be loaded shows the color or gradient instead.
- **Tile** sets the width of one copy (its height follows the image), **Angle** turns the
  copies and **Offset** moves where they start. A new pattern's tile is the image's size
  printed at 300 dpi.
- The pattern moves and turns with its layer, and keeps its tile's size when a shape is
  resized; a text's grows with the text.
- The image is saved in the project file.
- In PDF and SVG exports the shape's or text's outline stays vector: SVG gets an SVG
  pattern, PDF the image repeated under the outline; a layer that is distorted, or would
  need over 4000 copies of the image, is exported as pixels.

### Generated fills

- A shape's fill drawn by a generator: pick **Generated** in the fill's switch, then the
  generator in the menu next to it; its settings show below. Its sizes are in mm.
- It is made again at the export resolution, so it stays sharp at any size; resizing the
  shape shows more or less of it. PDF and SVG exports get it as an image under the
  outline.
- Generators come from [plugins](#plugins), listed under the plugin's name: the
  official repository has Noise, Clouds, Checkerboard and Stripes (part of the app up
  to 0.20) and Dot grid (Halftone). With none installed, Generated is
  grayed out, its tooltip pointing to the plugin manager.
- A project using a generator whose plugin is not installed still opens: it shows as
  "Missing generator" (its repository and name in the tooltip, as a missing effect is
  named), with an Install button when one of the user's repositories has
  the plugin, is not drawn, and is saved unchanged. One of the generators that came with
  the app is read (opened or pasted) as the official repository's plugin of the same name.
- The magic wand button next to the generator menu (for a generator with a seed
  setting) draws another random picture with the same settings. A new generated fill,
  or one switched to another generator, starts with a random picture too. The picture
  is saved with the project.
- Its colors can be linked to color variables, as effects' are.

## Transforming layers

### On the canvas

With a layer selected:

- **Drag** it to move it; the **arrow keys** nudge it by 1 mm (10 mm with Shift, 0.1 mm
  with Ctrl). The arrow keys don't move a layer along a linked X or Y.
- **Corner handles** scale; **Shift** scales width and height freely.
- **Edge handles** stretch one side; **Alt** stretches both sides from the center.
- **Rotation handle** rotates; **Shift** snaps to 15° steps. A selected group has one too,
  above its dashed box, turning the whole group.
- **Ctrl+drag on a corner handle** moves that corner alone, distorting the layer for
  perspective; **Reset distortion** in Properties puts the corners back.
- **Ctrl+drag on the selected layer** tilts it in 3D: up and down tip its top, left and
  right turn its sides (**Shift** snaps to 15°).
- **Ctrl+Alt** on a corner or edge handle of a canvas: its paint does the other
  way than its **Stretch paint** setting says, for that drag only.

### In Properties

- **Position**, **Size** (with the aspect-ratio lock) and **Rotation**, typed or linked to
  variables. Dragged, the position and size fields move 0.5 mm a point; with **Ctrl**
  held, 0.1 mm (Shift: ten times slower still). With the focus in one, Up and Down step it
  by 0.5 mm, Ctrl+Up and Ctrl+Down by 0.1 mm.
- **3D tilt** (under Rotation) turns a layer in 3D around its center: **x** takes its top
  away from you, **y** its right side (negative values bring them toward you), up to 85°.
  **Perspective** sets how strong the depth looks, from 0 (parallel lines stay parallel) to
  1. Effects such as a halftone are applied before, so they recede with the layer. The
  tilts can be linked to variables like the rotation; corners moved with Ctrl move on top
  of the tilt, and **Reset** clears both; **Reset 3D tilt** (next to Reset distortion)
  clears only the tilt and its perspective.
- **Angle dials**, next to each angle's field in the panels (a layer's rotation, a group's
  turn, a linear gradient's and a pattern's angle, an effect's angles, the calligraphy
  nib): drag or click on one to turn it; **Shift** snaps to 15° steps; a double click puts
  it back to its default. The angle fields themselves aren't dragged: click one to type a
  value.
- **Fit page**, **Fit template**, **Reset**, as listed under [Properties panel](#properties-panel).

### Align

**Align** layers or groups to the **Page** or to the **Template**: left, center
horizontally, right, top, center vertically, bottom edges.

### Flip

**Flip H**, **Flip V** in Properties. A layer is mirrored in place; a group is mirrored as
a whole around its middle, its layers swapping sides and mirrored too (locked ones stay as
they are; a linked position or rotation keeps its formula's value).

### Rotate a group

As a whole around its middle: with the rotation handle above its dashed box on the canvas
(**Shift** snaps to 15° steps), a quarter turn with **-90°** / **+90°** in its Properties,
or by an exact angle with **Rotate by** and **Rotate**. Its layers go around the middle and
turn with it; as for Flip, locked ones stay put. A group has no angle of its own: each
turn is added to its layers'.

## Opacity, blend modes and clipping masks

### Opacity

Each layer and group has an opacity; a group's is applied to the group as a whole.

### Blend modes

A layer's or group's **Blend mode** in Properties (Normal, Multiply, Screen, Overlay,
Darken, Lighten, Color dodge and burn, Soft and Hard light, Difference, Exclusion, Hue,
Saturation, Color, Luminosity) sets how its colors mix with what lies below it, the page
background included.

- A group in Normal mode lets each of its layers mix with what lies below the group; in
  another mode, its layers are put together first and the group mixes as a whole.
- A layer clipped to another mixes with it.
- PDF and SVG exports keep the modes (PDF blend modes, SVG `mix-blend-mode`), so text and
  shapes stay vectors; a text or shape made of several shapes (an outline, a fill and a
  stroke) is exported as an image when in another mode than normal.

### Clipping masks

**Clip to layer below** (in a layer's right-click menu, its Properties, Ctrl+Alt+G, or
Alt+click on the line between two layers in the list) shows a layer or group only where
the one right under it in the list, its base, shows, and as much as it shows: soft edges,
opacity and effects included.

- Several layers in a row can be clipped to the same base, an image, a text, a shape or a
  group; a bent arrow before their thumbnail marks them.
- Hiding the base hides them too; at the bottom of a list, with nothing below, the setting
  does nothing.
- Grouping a clipped layer clips the new group instead, and ungrouping a clipped group
  clips its layers.
- In PDF and SVG exports, layers clipped to a text or shape layer are clipped by its
  outline as vectors when that is what its pixels show (no effects, opaque); otherwise the
  base and its clipped layers are exported as one image.

## Effects

Each image, text and shape layer has a stack of effects, in the **Effects** section of its
Properties: **Add effect** adds one; each can be toggled, reset to its defaults, removed
(after confirming), and dragged to reorder. As layers are, they are applied from the bottom of the list
up, a new one added at the top. They are applied to the export at full
resolution and never change the image file. Sizes of a text's or shape's effects are on the
page (a text's follow the font size).

| Effect | Settings |
|---|---|
| Brightness / Contrast | brightness, contrast (-100 to 100%) |
| Hue / Saturation | hue (-180° to 180°), saturation, lightness |
| Grayscale | amount |
| Tint | color, mode (colorize, multiply, screen), amount |
| Invert | |
| Posterize | levels (2 to 64) |
| Threshold | level (0 to 255), white on black |
| Gaussian blur | radius |
| Sharpen (unsharp mask) | amount, radius, threshold |
| Drop shadow | color, opacity, light angle, distance, softness |
| Outline | color, width, position (outside, center, inside), dashes (solid, dashed, dotted, dash-dot), opacity |
| Fade (linear) | toward (right, left, top, bottom), fade start, fully transparent at, curve |
| Fade (radial) | center x / y, fade start, fully transparent at, curve, transparent center |

- On a shape layer the color effects (Brightness / Contrast, Hue / Saturation, Grayscale,
  Tint, Invert, Posterize, Threshold, and the plugins' that say so, such as Halftone) leave
  the shape's stroke out, as they do a text's outline: the stroke comes back unchanged,
  over the fill (a text's outline behind its letters), just before the first effect up the
  list that isn't one, or at the end. So a shadow or a blur after a tint takes the stroke
  too, and a tint after a shadow colors the stroke as well as its shadow. A shape with
  nothing but its stroke (a line, or a shape with its fill off) keeps it in them.
  **Include the stroke**, a checkbox of each of these effects on a text or shape layer,
  makes that one take the stroke (or outline) too, as the other effects do.

- Sepia, an effect of the app up to 0.20, is a Tint now: one saved in a project opens
  (or is pasted) as Tint in colorize mode with a sepia color, at the same amount.
- The fades work along the layer's visible pixels, so margins added by a shadow or outline
  do not count. Their **curve** is an easing curve as in animation tools: Linear, Ease in,
  Ease out, Ease in-out, or your own by dragging the two handles of its graph.
- Angles have an angle dial; colors a color picker; numbers can be linked to variables.
- More effects come from [plugins](#plugins). A plugin's effect with a seed setting (a
  random variation) shows a magic wand button in its header, next to the trash, instead of
  a setting; it gives another random result with the same settings, as for [generated fills](#generated-fills). Such an effect
  starts with a random result when added; **Reset to defaults** keeps it. It is saved with
  the project. A plugin can put settings in named groups: each group folds, open at first,
  where its first setting is, and its controls line up with the others.

## Plugins

Plugins are shared libraries (`.dll` on Windows, `.so` on Linux) or Python scripts
(`.py`). They add effects and generators (see [Generated fills](#generated-fills)). The
app loads those of every `plugins` folder it finds, in this order:

- next to the executable (or in `../share/artwork-creator/` from it, where the Linux
  packages install their files);
- **your** plugins: the `plugins` folder of the app's data folder
  (`~/.local/share/artwork-creator/plugins` on Linux,
  `%APPDATA%\Artwork Creator\data\plugins` on Windows), to create.

Never from the current directory, which may be any folder, such as the one a project was
opened from: plugins found there would run without being asked for. Debug builds also
look there, so `make run` finds the `plugins` folder of the repository.

- The app loads them at startup and lists their effects in **Add effect**, and their
  generators in a fill's **Generated** menu (an entry's tooltip gives its plugin's name
  and version), grouped by source:
  "Local plugins" (those not installed from a repository), then each repository's under
  its name (its address in the tooltip; "Unknown repository" until its list was read). A library that
  fails to load, or was made for a plugin interface version this app doesn't know, is
  skipped and reported at the bottom of the Add effect menu. Plugins made for version 1
  of the interface, which had effects only, still load. A Python plugin installed from a
  repository for a plugin SDK older than the oldest this app runs (one the SDK has since
  changed in a way that breaks it) is skipped and reported the same way, asking to
  update it.
- Python plugins need Python 3.8 or later. Every package comes with one, the same
  version everywhere, which it uses first: the Windows ones (zip, installer, Microsoft
  Store) in a `python` folder next to the app, the Linux ones in a `python` folder next
  to it (the `.tar.gz`) or in `../lib/artwork-creator/python` (the `.deb`, the
  AppImage). On Linux that Python is isolated from the system's (no user site-packages,
  no `PYTHON*` variables), which is used only by debug builds (`python3` or `python`).
  On Windows, without it, Python is found as `py -3` or `python`. Without any, Python
  plugins are skipped, and the Add effect menu reports "Python plugins need Python 3,
  which was not found". The Python that comes with the app starts with the standard
  library only: the other packages a plugin needs are installed when it is allowed
  (below).
- **A plugin runs only once you allow it**, a library or a Python plugin, wherever it
  is. At startup, a plugin file that is new, or has changed since you allowed it, is not
  loaded: once the window is open (after the question about recovering unsaved work),
  the app opens the plugin manager, where it is "Waiting to be allowed" with an **Allow**
  button. Allowing loads it at once (its effects and generators appear, and a project
  using them is drawn again); the file is remembered with a SHA-256 of its content, in
  `plugins.json` in the app's data folder, so a plugin that changes waits again. One not
  allowed stays off, and waits again at the next start. A waiting plugin shows its file
  name and "?" for its version: it has not run yet.
- **Tools > Plugins > Manage plugins…** lists every plugin file found, with its name,
  version, type (Python or Library) and what became of it: Loaded, Disabled, Waiting to
  be allowed, or Failed to load (why in its tooltip). Its check box
  enables or disables it; a disabled plugin is not loaded at all, nor asked about.
  Enabling and disabling apply at the next
  start (the window says so, with a **Restart** button, shown only then, that closes the app and starts it again
  with the same project, asking first to save unsaved changes): until then, the effects
  of a plugin disabled stay available. The choices are kept in `plugins.json`.
  **Uninstall**, on the row of a plugin in **your** plugins folder (not one that comes with
  the app), removes its file (set aside as `.<name>.old` beside it, never loaded, as
  updating does) and what `plugins.json` says of it, and unloads it at once: the plugin
  leaves the list, its effects and generators leave the menus (layers using them draw
  without them, as with any missing effect), and a Python plugin's process stops. The
  packages a Python plugin needed stay installed.
  These are on its **Installed** tab, where the plugins are grouped by the repository
  they were installed from (its name above them, its address in the tooltip; by name),
  then those that come from none (shipped with the app or put in a plugins folder by
  hand) under "Not from a repository".
- **Installing plugins from a repository**: the manager's **Available** tab lists the
  plugins of one repository at a time, picked in its drop-down (the official one by
  default, else the first; its address in the tooltip) among those listed on its
  **Repositories** tab (name, address, number of
  plugins or why its list could not be read), a list of plugins on the web (a `plugins.json` file, format
  described in `src/render/effects/repository.rs`). The official one,
  [artwork-creator-plugins](https://github.com/bzhmaddog/artwork-creator-plugins), is
  there to begin with, its list read from that repository's GitHub Pages site
  (`https://bzhmaddog.github.io/artwork-creator-plugins/plugins.json`). Earlier versions
  read it from the repository's main branch: that address, if saved or typed, is read as
  the new one, and the plugins installed from it stay where they are, under the same ids.
  **Add repository** adds another by the address of its list, which
  is downloaded and checked first (a list that can't be read or is not valid is not
  added, and the window says why). A plugin or a version of a list that this app can't
  read or that is not valid (one made for later apps, say) is left out, and the rest of
  the list is shown. **Remove** takes a repository out, the official one
  too (add its address again to get it back); the plugins installed from it stay
  installed. The repositories are kept in `plugins.json`; their lists are downloaded
  each time the plugin manager opens. Each list read is saved in the `repositories`
  folder of the app's `cache` folder; when a list can't be read and a saved copy can, the
  copy is shown instead, with a note saying why and how old it is ("(saved copy)" on the
  Repositories tab), as the template manager does.
  The search field filters the plugins of that repository by name, description, author
  or the name of one of their effects or generators. Each plugin shows the latest version that works with this version of the
  app on this system (what its `engines` asks of the app and, for a Python plugin, of the
  plugin SDK, a library's plugin interface version, and a file for this system;
  "Not available" otherwise); its **Version** column is a drop-down of the versions that
  work (disabled when there is only one), the latest first and picked by default ("1.2.0 (latest)"), what changed
  in each in its tooltip, to install an earlier one instead (the version picked is kept
  while the window is open; when another version of the plugin is installed, **Install**
  puts the one picked in its place, as an update does). Its **Provides** column shows how many effects and
  generators the version picked adds ("1 effect, 1 generator", their names in the tooltip; empty
  when the list does not say). **Install** downloads its file (the `.dll`, `.so` or `.py`)
  into the repository's folder in **your** plugins folder (named with a hash of the
  repository's address, with a `source.json` giving its name and address, written again
  whenever the repositories' lists are downloaded), checks its size and SHA-256 against the list (a file that
  differs is not kept), installs the packages a Python plugin needs as **Allow** does, and,
  since you chose to install it, allows and enables it: it is loaded at once, and can be
  disabled later on the Installed tab like any other. A plugin installed from that
  repository already shows "Installed". The same plugin from two repositories is two
  plugins: both can be installed, their effects and generators are listed apart (each
  under its repository), and a project using one
  shows the effect as missing or "Missing generator" where only the other is installed.
- **Installed plugins a repository lists** are recognized by the SHA-256 of their file,
  or, for one installed from a repository whose list no longer has that version, by the
  id and version its `source.json` recorded (one edited by hand, or that no repository
  lists, is not; one installed from a repository, by that repository's list only): the
  Installed tab shows the
  repository's description in its **Description** column, what the installed version
  provides in its **Provides** column, and when a later version
  works here (none past the plugin's `latest` in the list), an icon next to the version
  (an up arrow in a disc; the new version and what changed in it in its tooltip): a click
  downloads that version in place of the installed one, used at once. When
  that version's `compatible_from` is later than the installed one (it can't read the
  settings the installed version saved), the icon is in the warning color and its tooltip
  says so.
- **Plugin settings in projects**: an effect or generator of a plugin installed from a
  repository saves that plugin's id and version with its settings. Install and Update
  record the version's `compatible_from` in `source.json`. When a project is opened,
  settings saved by a version older than the installed one's `compatible_from` are
  reported in one message listing their layers, since they may now be read differently;
  every saved version is then set to the installed one, so the project no longer warns
  once saved. The open project gets the same check when a plugin is installed, updated
  or allowed without a restart. Updating downloads and checks the new file like Install, in the
  folder of the old one, which is replaced (set aside as `.<name>.old` beside it, never
  loaded: a library in use can't be deleted on Windows; `.<name>.<n>.old` while an older
  copy set aside is still in use, deleted at a later update); the new file is allowed,
  keeps the old one's enabled or disabled state, and is loaded at once in place of the old
  one, which is unloaded only once the new one has loaded. It is used from the next start
  only when it can't be (a disabled plugin, a new file that fails to load, or more than 16
  plugins installed or updated since startup): the row then shows a check mark, "Updated
  to x.y.z" in its tooltip, and the window offers the restart. A library loaded again
  since startup (installed again after it was uninstalled, or updated) is loaded from a
  copy in `plugin-copies` in the app's data folder (the user's own, not the temporary
  folder that other users can write to), as the system would give the one already loaded
  from that path.
- **At startup**, the app also looks for a newer version of itself: the latest release's version,
  which the project's web page publishes with the download page. **Update channel** in
  [Preferences](#preferences) chooses which: **Stable** (the default), the latest release that isn't a pre-release, in
  https://bzhmaddog.github.io/artwork-creator-app/version.json; or **Development
  (pre-releases too)**, the latest release, in
  https://bzhmaddog.github.io/artwork-creator-app/version-dev.json. The channel is kept
  with the app's preferences; changing it looks again right away. If the version is newer,
  a toast says so; its **Download** button opens the download page
  (https://bzhmaddog.github.io/artwork-creator-app/download.html). Nothing is said when the
  file can't be read. The Microsoft Store package doesn't look: the Store updates it.
- **At startup**, if plugins are installed, the app downloads the repositories' lists in
  the background (the saved copy of one that can't be read stands in for it; one with no
  copy is skipped, without a message). If new versions
  are found, a toast at the bottom right of the window says so (it goes away after a few
  seconds, unless the pointer is over it): its **Review** button opens the plugin manager
  on its Installed tab, the new versions highlighted; otherwise it tells again at the
  next start. When the
  plugin manager is already open (plugins waiting to be allowed), it just shows them.
- **Packages a Python plugin needs** (numpy...) are listed in a block at the top of its
  file, the standard one of Python's inline script metadata (PEP 723):

  ```python
  # /// script
  # dependencies = ["numpy>=1.24", "pillow"]
  # ///
  ```

  With the Python that comes with the app, which has pip, **Allow** first installs
  those not already there (from PyPI, into `python-packages` in the app's data folder,
  which every Python plugin has on its path; its tooltip lists them), then loads the
  plugin. If the install fails, the plugin stays waiting and the window says why (pip's
  last line). With another Python, nothing is installed: the Allow tooltip lists the
  packages, to install for that Python. To remove a package, delete its folder in
  `python-packages`.
- Each Python plugin runs in a Python process of its own, started with the app and kept
  running: its calls wait their turn. If it crashes, only that call fails, like an effect
  error of a native plugin (the layer is drawn without it, the error goes to the log), and
  the next call starts it again.
- **Install only plugins you trust.** A plugin is native code running inside the app with
  all its rights: it can read and write your files, and a crash in it closes the app (the
  autosave copy is then offered back). A Python plugin has your rights too, though a
  crash in it doesn't close the app.
- A project that uses an effect whose plugin is not installed still opens: the effect is
  shown in red by its repository's name and its own, "Official plugins / Halftone" (its
  own saved with it, its id for one saved before; translated when the repository's list
  translates it; the repository is the one of the user's repositories it was installed
  from, else the one its plugins folder names, else "Unknown repository"; none for a
  plugin put in a plugins folder by hand), unchecked, with
  an error box saying it is missing; it is not applied, and is saved unchanged. An effect saves the repository plugin it came from and
  its version (recorded in the repository folder's `source.json` when the plugin is
  installed or updated): when the same repository, among yours, lists that plugin at the
  same version or a later one that works here, the box has an **Install** button, which
  installs it as the plugin manager does (a spinner meanwhile; the effect shows again once
  loaded, or the box asks for a restart). Effects added before this, or from plugins put
  in a plugins folder by hand, have no such button.
- Effects and generators from plugins show their names, descriptions and settings in the
  language of the interface when the plugin translates them (the app asks it for each of
  its languages when loading it), in the texts of its code otherwise; changing the
  language changes them too, without a restart. The plugin manager shows a repository's
  plugins' names, descriptions and effect and generator names in the language of the
  interface where its list translates them (each version's `texts`). A missing
  generator's tooltip names it as a missing effect is named, and it has the same Install
  button, below its menu.

Writing a plugin: see "Plugins" in [README.md](../README.md#plugins).

## Variables

Named values kept with the project, in the **Variables** panel, each of a kind: a
**length** in mm (`button = 30`), an **angle** in degrees, a **text size** in pt, a
**number** without a unit (`count = 3`), a **color** or a **text**.

- **Add a variable** asks for the kind; the panel lists the variables grouped by kind, each
  behind its kind's icon, with its unit after its value and how many fields use it. A
  value shows at most 2 decimals (one typed with more keeps them, shown rounded). A
  search box narrows the list.
- A name starts with a lowercase letter or `_` (not a capital or a digit), then letters,
  digits or `_`; its field turns red otherwise, or when another variable has the name.

### Template variables

- The project's template brings its own variables (set in the template editor): the panel
  then has two sections, **Template** first, in tinted read-only rows, then **Project**,
  the project's own. Formulas use the template's like the others
  (`actionButtonDiameter + 2`). They come from the project's copy of its template, not
  saved with the project's variables; a project variable can't take one of their names
  (one that already does is used instead).
- A project length, angle, text size or number can inherit from the template's variables:
  type a formula such as `templateVar + 2` in its value, or use its **fx** button (it lists
  the template's variables only). It then follows the template's variables, and the layers
  using it follow too. If the template no longer has a variable the formula uses (the
  template replaced), its value field is outlined in red, a message under the row names
  the missing variable, and it keeps its last value until the formula is changed or
  unlinked. A name that isn't valid or is taken is shown the same way: its field outlined,
  what is wrong under the row (as in Template properties).

### Linked fields and formulas

- Type a variable's name, or a formula such as `button + 2` or `(panel - 2 * margin) / 3`,
  in a layer's width, height, x, y, stroke width or corner radius field (lengths),
  rotation and tilt fields (angles) or text size field (text sizes) to link it: the field
  then shows the result (the formula is in its tooltip and its fx button is filled with the
  link color), and follows when a variable changes.
- Formulas use numbers, variable names, `+ - * /` and parentheses. A field takes the
  variables of its kind and numbers; a formula using another kind, an unknown name, a
  division by zero or a syntax error shows an error and leaves the field as it is.
- Typing a plain number in a linked field, or dragging its value, unlinks it, and so does
  moving, resizing or turning the layer some other way (on the canvas or with Align).
- The **fx** button inside each of those fields, at its right end, opens the formula
  editor: the formula (the field's value to start with), its result or what is wrong with
  it, and the variables the field takes, a click inserting one at the cursor: the
  template's points come folded by family (`action_buttons (16)`), and a search box above
  them narrows the list. **OK** (or Enter) links the field to the formula, or just sets the
  value when it names no variable; **Unlink, keeping the value** unlinks the field. The fx
  becomes a badge filled with the link color when the field is linked, so the fields using
  variables stand out, and with the warning color when its variable is gone.
- With the size's aspect locked, linking the width also links the height to the same
  formula scaled by their ratio (`button` gives `button * 0.5` for a layer half as tall as
  wide), and the other way round; unlinking one unlinks both, and locking the aspect with
  only one of them linked links the other.

### Linked colors

A color picked from the color variables stays linked to it (a chain link is drawn inside
its square swatch, the variable's name in its tooltip) and follows when the variable
changes; picking another color, or clicking the linked color variable again in the picker
(it shows a chain), unlinks it.

### Linked texts

A text layer's text is linked to a text variable with the link button at the top right of
its text box: it then shows the variable's text and follows when it changes, so one
variable can fill several layers. Typing in the text, in the panel or on the canvas,
unlinks it, with a toast saying so (undo links it again); **Unlink, keeping the
value** unlinks it too.

### Colors in use

The **Colors in use** panel, below Variables by default, lists the colors in use one per
row, as `#RRGGBB` followed by its opacity (`100%`). Double-click one to add a color
variable of that color, even if another color variable has it.

### Renaming and removing

- Renaming a variable renames it in the formulas and links.
- Removing one that is in use asks first; the fields and colors using it keep their value
  and show a broken link icon (hover it to see what it was linked to). Typing a value in
  such a field, or picking a color, unlinks it; adding a variable of the same name links it
  again.
- In the layer list, a layer with such broken links shows a broken chain, in the warning
  color, naming the variables in its tooltip; so does a folded group holding one.

## Snapping, rulers and guides

### Snap to centers

The centers, corners and edge middles of images snap to the center of each closed shape of
the template (its holes and trim line), drawn as a small cross in the element's color. So do
a shape's center, the corners and side middles of its box, or its points (its stroke left
out). Hold Alt to drag freely. On or off with **Snap to centers** in the View panel.

**Linking a position to a template shape**: when a single layer is dropped on the center of
a template shape that has an id in the template's SVG, the app asks whether to link its
position to it. Its X and Y then become formulas over the shape's position
(`action_buttons_3_x`, `action_buttons_3_y`, plus the offset of the snapped corner or
edge), so the layer follows the shape when the template changes. Edit the formulas to
change the offset. A layer whose position is linked stays linked while it is dragged, a
warning next to the pointer while it is near where it started: released there, it goes
back to its linked position; released farther, it is unlinked and stays where it is
dropped. If the shape is no longer in the template, the layer stays put and its links show
as broken.

### Snap to page and trim line

While a layer or group is moved, its edges and middle snap to the page's edges and middle,
and to the template's trim line: the edges and middle of its bounds, its straight sides, and
the bleed line when there is a bleed. An edge being stretched and a corner being resized
snap too. A dashed line shows the guide it snapped to. Hold Alt to drag freely, or turn it
off with **Snap to page and trim line** in the View panel.

### Rulers and guides

- Rulers along the canvas' top and left edges measure in mm from the page's top-left
  corner; zoomed in close, their numbers go down to tenths and hundredths of a mm.
- Drag from a ruler to add a guide: a horizontal one from the top ruler, a vertical one
  from the left ruler. Drag a guide to move it, off the canvas (onto a ruler) to delete it,
  or double-click it to type its position (or delete it).
- Guides are saved with the project and never printed. In the template editor, they are
  saved with the template (in its `template.json`), where they stay on the template
  when its page changes; a project using the template doesn't show them.
- While moved or resized, layer edges and centers snap to them as they do to the page; a
  dragged guide snaps to the edges and centers of the layers, the page and the trim line.
  Hold Alt to drag freely.
- The View panel shows or hides the rulers and the guides (hidden guides are neither
  snapped to nor moved), turns snapping to guides on or off, locks the guides so they
  can't be moved, deleted or edited by accident, and clears them all.

## View settings

The **View** panel's settings are the app's, not the project's: saved as soon as they
change, and back at the next start.

- **Show template lines**: the template's trim line and holes on the canvas. Never printed.
- **Preview cuts** covers what is cut out of the panel (outside the trim line, inside the
  holes) on the canvas, at the **Cut opacity** set there, and hatches it, whatever the
  export prints: the panel is cut there anyway.
- **Preview bleed** shows the cut preview with the bleed set in the Print panel (the holes
  smaller and the trim line larger by it), or, turned off, the cut lines themselves. On,
  with a bleed and the template lines shown, a dashed red line marks the bleed's outer
  edge, where the printed artwork ends. Never printed.
- **Preview safe area** shows the safe area as a dashed guide on the canvas, that far
  inside the trim line and around the holes (its width set next to it), to keep text and
  details clear of the cuts. Never printed.
- **Snapping**: Snap to centers, Snap to page and trim line, Snap to guides.
- **Rulers and guides**: Show rulers, Show guides, Lock guides, Clear guides.

## Print settings

How the artwork is printed is set once for all projects in the **Print** panel, saved as
soon as it changes:

- **Resolution**: 72 to 1200 DPI, for the PNG and the images in the PDF and SVG (a printer
  on Windows prints at its own resolution). The page's pixel size is shown.
- **Leave blank**: the outside of the trim line and the inside of the holes, each left blank
  or printed over.
- **Bleed**: the artwork printed a few mm past the trim line and into the holes, so a cut
  slightly off the line leaves no blank edge: what is under that band is printed, so a
  shape meant to reach the cut should go past it by the bleed.
- **Marks**: **crop marks** in line with the edges of the trim line's box and **registration
  marks** at the middle of its sides, both outside the bleed. Marks falling off the page
  or the sheets are flagged.
- **Mirror**: flips the whole print **Horizontally** (left to right) and / or
  **Vertically** (top to bottom), template lines and marks included, to print on the back
  of clear film or plexi and see it the right way through it.
- **Warn below**: the resolution under which image layers are flagged (150 DPI by
  default; see [Image layers](#image-layers)).
- **Split over several sheets** (tiled printing), below.

### Tiled printing

A page larger than your paper is split over several sheets (A5 to Tabloid, portrait or
landscape): one PDF page, and one PNG and one SVG file (`name-r1c2.png`, `name-r1c2.svg`)
per sheet.

- Each sheet keeps a blank **margin**, the artwork of neighboring sheets **overlaps**, and
  **alignment marks** in the margin show the corners of each sheet's artwork and where to
  trim one sheet to line it up with the next.
- The sheets are centered on the page; drag them on the export preview, or set their
  **position**, to place the joins where you want them (**Center** puts them back).
- The number of sheets (columns x rows) and their pixel size are shown.

## Export

**File > Export…** (Ctrl+E) exports PNG, PDF and/or SVG. The Export window only asks what
to export: the **formats** and which template lines are **printed**, saved with the project,
with a preview. It shows the low-resolution warning and, for the rest, points to the Print
panel.

- The export runs in the background with a progress window (rendering, saving PNG, PDF,
  SVG) and can be canceled. Replacing existing files asks first.
- **PNG**: the page (or each sheet) at the Print panel's resolution.
- **PDF**: template lines, text and shapes stay sharp vectors (text as outlines, so no font
  is needed to print it), gradients included. Text and shape layers with effects, inside a
  semi-transparent group, distorted with a gradient, or with a gradient whose colors are
  not all opaque, are printed as images like the rest.
- **SVG**: the same as the PDF, for a vector editor such as Inkscape or for a cutting
  machine: the artwork, each template element's lines and the marks are in layers of their
  own, and the images are embedded in the file.
- See also blend modes, clipping and patterns above for how they are exported.

## Printing

**File > Print…** (Ctrl+P) prints straight from the app, at true size, with the Print
panel's settings.

- The Print window shows the same preview and choice of lines as the Export window, shared
  between the two.
- On Windows, the printer, copies and paper are chosen in the system print dialog, its
  paper preset to the page's or the sheets'; keep its scale at 100%.
- On Linux, printing goes through CUPS (`lp`): pick the printer and copies in the Print
  window.
- Printing runs with a progress window (rendering, sending to the printer) and can be
  canceled.

## Keyboard shortcuts

The keys of the commands can be changed in **Edit > Preferences**, **Keyboard shortcuts**
(**Change...**), or with the Keyboard shortcuts command's key, which it has none of by
default:

- Click a command's key and press the new one (Esc to keep it), **+** to give it another
  one, and right-click a key to remove it; the trash at the end of the row removes them
  all.
- A key can belong to one command only: one already used by another command is refused:
  the window says which, and briefly highlights that command's row and key (shown whatever
  the search); remove it there first.
- The circular arrow at the end of the row gives a command its default keys back, those
  another command does not use by then, and **Reset all** does it for every command.
- Save As, Quit, Real size, the View panel's options, the template commands (Manage, New, Import,
  Edit, Export, Delete, Open folder, Check) and the window itself have no key by default; you can give
  them one. Cut, Copy and Paste, and the arrow keys, keep theirs.
- Search by command name or by key.
- While you type in a text field, only the File commands work, and only with Ctrl or Alt
  held.
- The keys are kept between sessions; menus and tooltips show the current ones.

The default keys:

| Action | Shortcut |
|---|---|
| New / Open / Save project | Ctrl+N / Ctrl+O / Ctrl+S |
| Export | Ctrl+E |
| Print | Ctrl+P |
| Preferences | Ctrl+, |
| Undo / Redo | Ctrl+Z / Ctrl+Shift+Z or Ctrl+Y |
| Add an image layer | Ctrl+I, or drop image files on the window |
| Add a text layer | Ctrl+T |
| Add a shape layer (the kind added last; others from the Shape button, Path... importing SVG files) | Ctrl+R, or drop SVG files on the window |
| Add a canvas to paint in (the kind added last; others from the Canvas button) | Ctrl+K |
| Add a background layer filling the trim line | Ctrl+B |
| Type in a text layer on the canvas | Double-click it (straight text only); Esc or a click outside it to stop |
| Finish drawing a polyline or polygon | Double-click, Enter, Esc or right-click; a click on the first point closes it |
| Edit the points of a line, polyline, polygon or path | Double-click it; Esc or selecting something else to stop |
| End comparing the edited template with its source | Esc, or End comparison |
| Stop setting the reference's scale | Esc, or Select |
| Scale the reference by the length typed in the scale label | Enter |
| Detect shapes: next choice, or add the shapes on the last | Enter, or Next / Add the shapes |
| Detect shapes: skip the shape asked about | Delete, or Skip |
| Detect shapes: add nothing | Esc, or Cancel |
| Detect shapes: move the shape asked about | Arrow keys (1 mm; 10 mm with Shift, 0.1 mm with Ctrl) |
| Import shapes: go on with the trim line picked | Enter, or Next |
| Import shapes: go on with the drawing turned as picked | Enter, or Next |
| Import shapes: add nothing | Esc, or Cancel |
| Which shape is the template's trim line: keep the one picked | Enter, or Done |
| Which shape is the template's trim line (an SVG file's shapes): add none | Esc, or Cancel |
| Keep the reference's scale line level or plumb | Shift while placing its second point or dragging a point |
| Place the reference's scale line without snapping | Alt while placing its second point or dragging a point |
| Draw the reference's scale line or circle | Two clicks, or a drag from the first point to the second |
| Adjust the reference's scale line or circle | Drag a line's end, the line, the circle's center or inside (to move it), or its edge (to resize it) |
| Add a point while editing points | Double-click a segment |
| Make a point smooth or sharp | Double-click it while editing points |
| Place a smooth point while drawing | Press and drag |
| Cut / Copy / Paste layer | Ctrl+X / Ctrl+C / Ctrl+V |
| Duplicate | Ctrl+D |
| Rename the selected layer or group in the list | F2, or double-click its name |
| Group / Ungroup | Ctrl+G / Ctrl+Shift+G |
| Clip to layer below (on or off) | Ctrl+Alt+G, or Alt+click on the line between two layers in the list |
| Delete layer | Del or Backspace |
| Nudge by 1 mm (10 mm with Shift, 0.1 mm with Ctrl) | Arrow keys |
| Drag a position or size field in 0.1 mm steps (0.5 mm without Ctrl) | Ctrl+drag the field |
| Step the position or size field being typed in by 0.1 mm (0.5 mm without Ctrl) | Ctrl+Up / Ctrl+Down |
| Next / previous completion of Vendor or Model | Tab / Shift+Tab (while a completion is shown) |
| Tilt the selected layer in 3D (Shift: 15° steps) | Ctrl+drag on it |
| Distort the selected layer (move one corner) | Ctrl+drag a corner handle |
| Select the layer above / below (the layer list clicked last) | Up / Down |
| Zoom in / out | Ctrl++ (or Ctrl+=) / Ctrl+- |
| Fit page in view | F |
| Select / Pencil / Brush / Eraser tool (with a canvas selected) | V / P / B / E (Esc: back to Select) |
| Eyedropper | I (Esc: back to Select) |
| Clear the paint in the selected canvas | Ctrl+Shift+Delete |
| Add a guide | Drag from a ruler |
| Move / delete a guide | Drag it / drag it off the canvas |
| Type a guide's position | Double-click it |
| Pan | Space+drag, middle or right drag, or drag on empty canvas |
| Zoom | Mouse wheel, or Ctrl+scroll |

Modifier keys while dragging on the canvas: **Shift** (free scaling, 15° steps), **Alt**
(stretch from the center, drag without snapping, move one curve handle), **Ctrl**
(distort a corner, tilt in 3D), **Ctrl+Alt** (invert Stretch paint for that drag); see
[Transforming layers](#transforming-layers) and [Editing points](#editing-points).

## Languages

English (US and UK) and French (France) interface. It follows the system language by
default; choose another in **Language** in [Preferences](#preferences).
