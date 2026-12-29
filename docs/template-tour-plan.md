# Template tour: plan

The template editor's guided tour, made hands-on as the artwork editor's tour is: each
step asks the user to do something, points at what to click, and goes on by itself once
it is done. The user makes a template from a sample reference drawing: a new template,
its name, the reference, Detect shapes, its elements and variables, the page fitted to
the trim line, the check, then Save.

Implemented; what follows is what was built, with the decisions that changed the first
plan (marked **Changed**). The last section lists what is left before it is committed.

## Where it starts

- **After the main tour.** Its last card asks "Make your own template now?", with **Take
  the template tour** and **Not now**.
  - **Take the template tour** starts it at "Create a template", in the artwork editor.
  - **Not now** leaves it unseen. It then starts by itself the first time a new template
    is started (**Tools > Templates > New template**, or New template in the template
    manager), at its intro card. Opening an existing template (Edit template) doesn't
    start it.
- **Help > Guided tour** stays one entry: the tour of the editor shown, from its first
  step (the template tour from its intro card when a template is being edited).
- Seen once taken, as now (`tours_seen`), whether finished or ended.

**Changed:** New template is under **Tools > Templates**, not File > Templates. Started
in the template editor, the tour opens with an intro card (what a template is, what the
tour does), shown only then, not counted before it and with no Back past it.

## Steps

| # | Step | Points at | Goes on when |
|---|---|---|---|
| 1 | **Create a template** | Tools > Templates > **New template**, the menu and submenu kept open | the template editor is open on a new template |
| – | **Intro** (only when the tour starts in the template editor) | nothing (middle of the window) | Next |
| 2 | **Name it** | the Name and Description fields of Template properties | both hold the texts the card gives ("My stick panel", "12-button fight stick"; translated), case and spaces aside |
| 3 | **Choose a reference** | **Choose...** in the Reference section | the template has a reference |
| 4 | **Detect shapes** | the magic wand in the Elements toolbar | detection is over (its shapes added, or its choices asked) |
| 4b | **Pick the fits** (only when Detect shapes asks) | the choice bar at the bottom of the canvas, the canvas kept clear of the shade | the bar is closed, its shapes added |
| 5 | **The elements** (only tells) | the Elements panel: the trim line, the holes in groups by kind and size | Next |
| 6 | **Its variables** (only tells) | the Variables panel: the size variables Detect shapes made, which projects using the template get read-only | Next |
| 7 | **Fit the page** | **Fit to trim line** | the page is the one Fit picks (A3 landscape for the sample with A sizes, Tabloid with US sizes) |
| 8 | **Check it** (only tells) | the Checklist panel | Next |
| 9 | **Save the template** | Project > **Save**, the menu kept open | the template is saved, no changes left; **Finish** ends the tour, no End tour |
| 10 | **Your template is ready** | nothing | **OK** alone |

**Changed:**
- "Name it" asks for given texts, as the artwork tour asks for a given template, and
  goes on as soon as both fields hold them (no Enter); the field typed in is then left.
  It first went on once both were filled and left with Enter: the multi-line Description
  kept the focus on Enter, so it never went on. Enter in the Description field still types
  a space (a description is one line), as before the tour.
- The steps 5 and 6 were added after detection; the Elements panel and the Variables
  panel are opened and unfolded for them, then put back.
- A3 landscape was planned for the sample, but Tabloid is smaller by area and fit first.
  Fit to trim line now picks among the page sizes Preferences offers (**Page sizes**: A
  sizes by default, US sizes, or both, with the system's paper first), so A3 by default.
  The texts name no page.
- The last card has OK alone; the step before it Finish (ending the tour) and no End
  tour.
- The choice bar's last button is **Finish** (was "Add the shapes"), in and out of the
  tour.

## The sample reference

`tests/fixtures/detect/detect_panel_generic.png`, in the shapes-detect repository, is a
test fixture, not shipped: a scan of a fight stick panel (a gray plate on white paper,
12 round holes), 3358 x 2345 px at 10 px per mm, so about 336 x 234 mm. Its file says no
resolution.

- Shipped as `tour/detect_panel_generic.png`, next to `templates/`, with a `pHYs` chunk
  of 10 px per mm (254 DPI) so it opens at its true size without the size warning. The
  fixture stays as it is (the detection tests use it).
- **Changed:** the top-right hole (Ø25.65) is stretched across to 26.6 x 25.7 mm, just
  past the 3 % under which a hole counts as round, so Detect shapes asks for it, after the
  trim line: ellipse (picked by default) or circle. Detect shapes no longer offers a
  rounded rectangle about as close for a nearly round hole whose closer fit is the
  ellipse (it did: a rectangle with fully rounded ends).
- Packaged everywhere `templates/` is: `make dist`, the .deb, the AppImage, the Windows
  setup and the MSIX. Found as the provided templates are (`crate::shipped_dir`).

## What was built

### 1. Choosing the sample

**Changed:** no "Use the sample panel" button. **Choose...** during step 3 opens the file
dialog on the sample, selected, in its folder. The app's own file browser is kept in that
folder (parent folder, path and places grayed out); a system dialog can only be opened
there. Without the sample installed, the dialog opens as usual.

### 2. A tour across both editors

- Each step says which editor it is in; the tour ends when the editor shown is not the
  step's.
- The main tour's last card is a question (two buttons in place of Finish).
- A step is taken only when asked for (`Extra::WhenAsked`: Pick the fits; the managers'
  Available tabs, below), or only at the start (`Extra::OnlyAtStart`: the intro).
- When a step's task is done, the field with the focus is left.

### 3. What the steps point at

Marked where they are drawn (`tour::mark`, `mark_on`, `mark_scrolled`): New template
(Tools and Templates kept open: `keep_menu_open`, `keep_submenu_open`, which marks the
submenu shown so that egui doesn't drop it), the Name and Description fields, Choose...,
Detect shapes, the choice bar (raised above the shade), Fit to trim line. While Detect
shapes runs, its progress window doesn't hide the tour, which points at the canvas.

### 4. The main tour, extended

After "Export a PDF", before the offer, the template manager and the plugin manager,
two steps each:
- **More templates** / **More effects**: Tools > Templates > Manage templates... /
  Tools > Plugins > Manage plugins..., to click.
- **Templates to install** / **Plugins to install**: the window opens on its
  **Available** tab during the tour (on Installed otherwise); the card, over the window
  (drawn at `Order::Tooltip`, above the modal), says what the tab offers; closing the
  window goes on.

### 5. Other changes made on the way

- The Export and Print windows open in the middle of the window each time.
- The fx button of number fields shows a pointing hand and lights up under the pointer.
- The default panel layout, per editor (template editor: Checklist, Template properties
  folded, Variables on the left; Elements and Properties on the right).
- Preferences > **Page sizes** (see Steps).

## Tests

- The template tour from the main tour's offer to its end, on the real sample with real
  detection: name, reference offered by Choose..., the ellipse-or-circle choice, the
  Elements and Variables steps, Fit (A3 or Tabloid by the preference), saved in a
  temporary folder.
- "Not now", Help in each editor, the intro, Back past steps shown only when asked, the
  last cards' buttons, the canvas kept clear during the choices, the naming step's texts
  and focus.
- The main tour's manager steps: the menus, the Available tabs, the card above the
  windows and clickable, closing going on.
- The shipped sample opens at its true size, with no size warning.

## Before it is committed

- The tours are taken again at every launch while they are tried (`ArtworkApp::with`,
  marked TEMPORARY): put back reading `tours_seen` from storage.
- `tour/detect_panel_generic.png` and `scripts/test_check_tools.py` are new: `git add`
  them.
- This plan can then be removed, `docs/specs.md` and `docs/ui-style.md` describing the
  tours.
