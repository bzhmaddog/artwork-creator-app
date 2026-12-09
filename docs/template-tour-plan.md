# Template tour: plan

The template editor's guided tour, made hands-on as the artwork editor's tour is: each
step asks the user to do something, points at what to click, and goes on by itself once
it is done. The user makes a template from a sample reference drawing: a new template,
its name, the reference, Detect shapes, the page fitted to the trim line, the check, then
Save.

## Where it starts

- **After the main tour.** Its last card asks "Make your own template now?", with **Take
  the template tour** and **Not now**.
  - **Take the template tour** starts it at "Create a template", in the artwork editor.
  - **Not now** leaves it unseen. It then starts by itself the first time
    **File > Templates > New template** is used, at "Name it". Opening an existing
    template (Edit template) doesn't start it.
- **Help > Guided tour** stays one entry: the tour of the editor shown, from its first
  step (the template tour from "Name it" when a template is being edited).
- Seen once taken, as now (`tours_seen`), whether finished or ended.

## Steps

| # | Step | Points at | Goes on when |
|---|---|---|---|
| 1 | **Create a template** | File > Templates > **New template**, the menus opened for it | the template editor is open on a new template |
| 2 | **Name it** | the Name field of Template properties | the name isn't empty and the field is left |
| 3 | **Choose a reference** | **Choose...** in the Reference section, scrolled into view; the card has a **Use the sample panel** button | the template has a reference |
| 4 | **Detect shapes** | the magic wand in the Elements toolbar | detection is over, its shapes added (a trim line and holes) |
| 4b | **Pick the fits** (only when Detect shapes asks) | the choice bar at the bottom of the canvas | the bar is closed, its shapes added |
| 5 | **Fit the page** | **Fit to trim line**, right of Page and Orientation | the page is the smallest one the trim line fits on (A3 landscape for the sample) |
| 6 | **Check it** (only tells) | the Template check panel | Next |
| 7 | **Save the template** | File > **Save**, the menu opened for it | the template is saved, no changes left |
| 8 | **Done** | nothing | Finish |

Step 1 is taken only when the tour starts from the main tour's offer; started from New
template or from Help in the template editor, the tour begins at step 2.

**Check it**: the Template check panel lists what the template still needs (a name, one
closed trim line, holes inside it and apart, a page it fits on), checked after every
change; a click on a problem about a shape selects it, and a template with errors can't
be saved. After Detect shapes and Fit page the list should be empty: the step shows that
the template is ready, or what detection missed. To be kept as a short step, unless
decided otherwise.

## The sample reference

`tests/fixtures/detect/detect_panel_generic.png` is a test fixture, not shipped: a scan of
a fight stick panel (a gray plate on white paper, 12 round holes), 3358 x 2345 px at
10 px per mm, so about 336 x 234 mm. Its file says no resolution: loaded as it is, the app
warns that its size is unknown and takes it at 96 DPI (about 890 mm wide).

- Shipped as `tour/detect_panel_generic.png`, next to `templates/`, with a `pHYs` chunk
  of 10 px per mm (254 DPI) so it opens at its true size without the warning. The fixture
  stays as it is (the detection tests use it).
- Packaged everywhere `templates/` is: `make dist`, the .deb, the AppImage, the Windows
  setup and the MSIX (see the Makefile and `scripts/`). Found as the provided templates
  are, next to the executable or in the source tree in a development build.
- It doesn't fit on A4 landscape (297 x 210 mm) but does on A3 landscape (420 x 297 mm),
  so Fit page changes the page.

## Work

### 1. The sample panel button

A button on the "Choose a reference" card, **Use the sample panel**, that sets the
template's reference to the shipped file by the same path as **Choose...** (copied into
the template's folder on save, as any reference). **Choose...** still takes the user's own
file. Grayed out, with a tooltip saying why, when the file is missing.

### 2. A tour across both editors

- Each step says which editor it is in: artwork, template, or either.
- The tour ends when the editor shown is not the step's, rather than whenever the editor
  changes: "Create a template" is in the artwork editor and goes on once the template
  editor opens.
- The main tour's last card gets the offer (two buttons instead of Finish); the answer
  starts the template tour or ends the main one. A new kind of step, a question, as
  `Step` has no buttons of its own yet.
- `Command::NewTemplate` starts the template tour (at "Name it") when it isn't seen and
  no tour is running.

### 3. What the steps point at

Marked where they are drawn, as the artwork tour's controls are (`tour::mark`,
`mark_on`, `mark_scrolled`):

- File > Templates > **New template**: the File menu and its Templates submenu kept open
  during the step. The submenu's popup is opened by its id, as the File menu's is; to be
  checked in egui 0.37 (`SubMenu`). Fallback: the File menu's Templates entry.
- The template's Name field.
- **Choose...** in the Reference section.
- **Detect shapes** in the Elements toolbar.
- The choice bar of Detect shapes: a Middle-order Area, marked with its layer and raised
  above the shade as a floating panel is.
- **Fit to trim line** (its rect is already kept, `fit_button`).

### 4. Goals

- **Template editor open**: a template is being edited that has no folder yet.
- **Named**: the template's name isn't empty, no field being typed in.
- **Reference**: `template::edit::reference(doc)` is some.
- **Shapes detected**: no detection running or waiting for choices, and a trim line.
- **Page fits**: the page size and orientation are `PageSize::smallest_fitting` of the
  trim line.
- **Template saved**: the template has a folder and no changes left.

### 5. Detection

- Detect shapes runs in the background with a progress window: the tour stays shown
  meanwhile (that window doesn't hide it, unlike the app's other windows), pointing at
  the canvas.
- Its question (Add or Replace) comes only when the template already has elements, not
  for a new one; if it comes, the tour hides as for any dialog.
- "Pick the fits" is skipped when there is nothing to choose: its goal is already met,
  so the tour goes on by itself the frame after.
- Before writing its text: run Detect shapes on the sample once and see what it asks
  (the rounded trim line may be offered as a polygon or a rounded rectangle).

### 6. Texts

New keys in `locales/en-US.json` and `locales/fr-FR.json` (and `en-GB.json` where the
spelling differs), as the artwork tour's are:

- `TOUR_OFFER_TEMPLATE_TITLE`, `TOUR_OFFER_TEMPLATE`, `TOUR_TAKE_TEMPLATE_TOUR`,
  `TOUR_NOT_NOW`
- `TOUR_NEW_TEMPLATE_TITLE`, `TOUR_NEW_TEMPLATE`
- `TOUR_TEMPLATE_NAME_TITLE`, `TOUR_TEMPLATE_NAME`
- `TOUR_CHOOSE_REFERENCE_TITLE`, `TOUR_CHOOSE_REFERENCE`, `TOUR_USE_SAMPLE_REFERENCE`
- `TOUR_DETECT_SHAPES_TITLE`, `TOUR_DETECT_SHAPES`
- `TOUR_DETECT_CHOICES_TITLE`, `TOUR_DETECT_CHOICES`
- `TOUR_FIT_PAGE_TITLE`, `TOUR_FIT_PAGE`
- `TOUR_TEMPLATE_DONE_TITLE`, `TOUR_TEMPLATE_DONE`

The template tour's keys no longer used go: `TOUR_TEMPLATE_EDITOR`, `TOUR_TEMPLATE_BAR`,
`TOUR_TEMPLATE_PROPERTIES`, `TOUR_ADD_ELEMENTS`, `TOUR_ELEMENTS`,
`TOUR_PROPERTIES_TITLE`, `TOUR_SHAPE_PROPERTIES`, `TOUR_TOOLS_TITLE`,
`TOUR_TEMPLATE_TOOLS` (with their titles and en-GB entries). `TOUR_CHECKLIST` and
`TOUR_SAVE_TEMPLATE` stay, reworded for the new steps.

### 7. Docs

- `docs/specs.md`: the Guided tour section (the template tour's steps, the offer at the
  end of the main tour, New template starting it, the sample panel) and the files shipped
  (`tour/`).
- `docs/ui-style.md`: the tour rule, for a step about a floating bar and for a card with
  a question.
- `docs/releasing.md` or the packaging notes, if they list what is shipped.

### 8. Tests

- The template tour from the main tour's offer to the end: a new template, its name, the
  sample reference (the real file), Detect shapes run to its end, Fit page (A3
  landscape), saved in a temporary folder.
- "Not now": no template tour until New template; then it starts at "Name it". Edit
  template doesn't start it.
- The shipped sample opens at its true size (about 336 mm wide), with no size warning.
- The targets: the File and Templates menus opened for New template; the choice bar
  outlined above the shade.
- New code covered at 80 % or more, the new files counted (the coverage script counts
  only files git tracks).

## Before it is committed

The tours are taken again at every launch while they are tried (`ArtworkApp::with`,
marked TEMPORARY): put back reading `tours_seen` from storage.
