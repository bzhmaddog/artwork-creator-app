# UI style rules

The rules the interface follows, taken from the code as it is. Follow them for any new
widget, panel or dialog. When a change brings a new rule, or changes one of these, update
this file in the same change. See also "Consistency" in [conventions.md](conventions.md).

The app is built with [egui](https://github.com/emilk/egui) and follows its look, in both
light and dark themes: every color comes from `ui.visuals()` (or is picked per theme), never
a fixed color that only works in one.

## Tokens

The shared values (fixed colors, sizes, corner radii, spacing, strokes) are constants
in [`src/ui/tokens.rs`](../src/ui/tokens.rs); colors that follow the theme come from egui's
`Visuals`. [`docs/tokens.png`](tokens.png) shows them all in both themes, and
[`docs/widgets.png`](widgets.png) the widgets made with them. Use a token, not a literal
number or color; a new value that other widgets will share becomes a token, added to
the image's test (`ui_tokens` in `src/ui/gallery.rs`). Values used by only one widget
(a dial's notch, a handle's reach) stay next to it.

## Texts

- Every text has a translation key (see CLAUDE.md and [conventions.md](conventions.md)). Plain ASCII punctuation:
  `'` and `"..."`, not `’` or `« »`, also in French.
- A helper text (an explanation, an empty state, a tip, a warning, an error) is a callout:
  `callout::callout`, or `callout_small` in tight places (a menu, a table cell, a bar),
  in the tone that fits: `Info`, `Tip`, `Warning` or `Error`. Its bar and icon are in the
  tone's color; its box is gray in the dark theme (`CALLOUT_FILL_DARK`), tinted with that
  color in the light one. A button acting on what it
  says goes inside it, at its right end (`callout_with`). Data shown for information
  (sizes, counts, paths) stays plain weak text (`ui.weak`).
- A field whose value is wrong (required and empty, or invalid) is outlined in the error
  color (inside its edge, so a panel's edge doesn't cut it), with what is wrong in small
  text of that color right under it, 4 points below, as wide as the
  field (`callout::field_error`), as a web form shows it: not a callout away from the
  field. In a row of fields (a variable's), the wrong one is outlined (`mark_field`) and
  the message goes under the row, from the row's first field (`field_error_text`).
- Labels can't be selected (`selectable_labels = false` in `app::set_interaction`).
- Don't add notes, hints or tooltips nobody asked for; one generic message rather than
  one per case.

## Icons and buttons

- An action shown as an icon is drawn with the painter, not a text or emoji glyph (the
  fonts lack many, such as ⚠: use `callout::warning_icon` / `warning_mark`).
- An icon button is `layers::flat_button`: nothing behind it until hovered or pressed,
  then a `weak_bg_fill` rectangle with 3 pt corners; the icon drawn in the color it is
  given; faded when disabled. Examples: `layers::tool_icon`, `panels::icon_button`,
  `effects::regenerate_button`.
- Every drawn icon of the interface is laid out on the icon grid (`ui::icon::Grid`), as
  Material's and Lucide's icons are: 24 units a side, scaled to its square, the drawing
  kept 2 units from its edges. Icons side by side look the same size: the drawing is
  centered, its longer side 18 to 20 units and its shorter one at least 14, 18 for a
  shape with slanted or open sides (the open folder), which looks smaller. Only a sign
  that is thin by nature takes less (a plus, a chevron, a ruler, a dimension line). An
  icon in a widget's square with a hover fill
  (`ICON_TOOL`, `ICON_PANEL`, `ICON_ROW`, a field's height) is `Grid::icon`, which
  leaves `icon::MARGIN` (a tenth of the side) around the grid for that fill; a mark,
  set in a line of text (a callout's or a status' sign, a check, the Ø of a diameter)
  or drawn edge to edge in a list row with no hover fill (the group expander, the clip
  arrow, the folder thumbnail), is `Grid::mark`, the grid filling its square. Lines
  are `tokens::STROKE` at any size, `STROKE_BOLD` for the one that stands out (the
  trim line of Add outline, the T of Add text); the sign cut out of a filled mark is
  `Grid::sign`, `STROKE_BOLD` but thinner in a mark too small for it. Line icons are
  outlines, as Lucide's, but for a shape that reads better filled at this size (the
  bars of the Align icons); a mark of a state (info, warning, error, done) is a filled
  disc or triangle, its sign cut out. A new icon starts from the common icon sets'
  drawing of the action (Lucide first), redrawn on the grid; `docs/icons.png` shows
  them (`cargo test icon_gallery -- --ignored`). The badges drawn over the artwork on
  the canvas (a locked layer's padlock, a shape left out of the template) are bolder,
  to show on any picture, and stay out of this rule.
- A card that is the one in use (the template manager's card of the project's template),
  or selected (the picture library's),
  has a 2 pt border in the selection color (`selection.bg_fill`), its inner margin 1 pt
  thinner so it stays the size of the others. The one in use also says so on hover.
- A badge in a line of text (the template manager's **Installed**) is a small button that
  does nothing: small text after the marks that say more, filled as a button, no border,
  its marks told on hover (`template_manager::installed_badge`).
- Sizes: 24 pt for the layer toolbar (`TOOL`), 20 pt in panel title bars, 18 pt in the
  layer list rows, `interact_size.y` (a field's height) next to fields and menus.
- Every icon button has a tooltip (`on_hover_text`) saying what it does; a command with
  a shortcut shows it there or in its menu entry.
- A toggle that is off is drawn at 35 % (`layers::icon_color`).
- A button that deletes or discards something (Delete guide, Delete template, Remove
  effect, Don't save, Clear guides, Discard a recovery copy) is `app::danger_button`: white text on
  red. Menu entries that do so (Remove effect, Clear recent list) stay plain.
- A square toggle (bold, italic, alignment) is `interact_size.y` high, highlighted with
  `interact_selectable` when on (`properties::style_toggle`).

## Fields

- Nothing on a row of fields is taller than a field (`interact_size.y`, 20 pt): an
  angle dial (`DIAL`), an icon button (`layers::field_icon`), a swatch or a toggle
  beside them is that high or less, so the row keeps the fields' height and its parts
  line up on their middles. A taller widget makes the row grow down, leaving the others
  higher than it.

- A button inside a field (the fx of a number field that can use a variable:
  `variables::formula_field`) takes the clicks and drags over its part of the field, shows
  the pointing hand (not the field's arrows) and, hovered, the hovered button's fill and
  text color (a filled badge: lighter), so it reads as a button of its own.

- A unit never goes inside a field or a slider's value box (no `.suffix`/`.prefix`): it
  follows the field with `layers::unit`. A pair of fields on one row (x and y, width and
  height) shares one.
- A field's short name ("x", "y", "W") goes in a shaded segment on its left:
  `layers::prefixed`, or `prefixed_icon` for an icon.
- A position or size in mm is `mm_value` (one decimal, up to 5000 mm).
- A setting that is on or off is a switch (`ui::switch::switch`) on a row whose label says
  what it turns on, or at the right of a section's header for the whole of it (the
  Reference section's), or of a list's row for what the row names (the Template panel's
  holes), a checkbox when its text follows it (View settings, dialogs).
- A 0 to 100 % value is a slider, unless something else already sets it (a gradient
  stop is dragged on its bar, so its position is a plain field).
- A slider is `ui::slider::add` (`add_with` for a logarithmic one or other settings),
  never a bare `egui::Slider`: the mouse wheel over it steps its value. An angle's field
  passes its response to `slider::angle_wheel` (`dial::angle_dial` does it itself).
- A list of values is a drop-down (`properties::choice`, 130 pt wide); one of names that
  run longer (the plugin manager's repositories) is 260 pt wide.
- A color is a color button (`colors::button`, `linked_button` when it can be linked to
  a color variable): a square swatch, a chain drawn in it when linked.
- Fields in a popup get their frames back with `layers::field_frames`.
- A text field that suggests known values (a template's vendor and model) is
  `suggest::suggest_field`: free text, completed inline with the first value starting
  with what is typed, the part not typed selected; Tab and Shift+Tab go through the
  others (Tab leaves the field when there is only one), Backspace, Delete or Esc take the
  completion away; a ▾ button after it lists every value to pick one. Not a drop-down,
  which would refuse other values.

## Layout

- The room between things comes from the tokens, not from a number typed in:
  `TEXT_GAP` (4 pt) between a title or question and the text or callout explaining it,
  `BLOCK_GAP` (8 pt) between two blocks (a text, a list, fields, a callout, each choice
  of a list of radio buttons), `BUTTONS_GAP` (12 pt) above a dialog's buttons, which
  `dialog_button_row` adds itself. The questions in a bar at the bottom of the canvas
  follow the same rules as dialogs, and so do the panels, whose contents start 8 pt
  (`HEADER_GAP`) under their title. A callout first in a section is `BLOCK_GAP` below its
  header, clear of the header's buttons, and as far from a button under it. A gap typed as a number fails a test
  (`gaps_are_tokens` in `ui/tokens.rs`), but for the few inside small widgets it lists.
- The Export and Print windows' buttons are at the window's bottom right, level with the
  bottom of the preview beside them, or under settings taller than it
  (`output::output_buttons`). The preview of a tall page is narrower, so that they stay on
  the screen. Esc cancels these windows, as it does a dialog, but not the Esc that leaves
  a field.
- What a radio button means, when it needs saying, is weak text under it, in
  `ui.indent`.
- Settings sit in a two-column grid of labels and controls: `prop_grid` in Properties
  (labels as wide as the widest of `PROP_LABELS`, rows 6 pt apart), `panel_grid` in the
  Page and Template panels (`PANEL_LABELS`, rows 6 pt apart too, `PANEL_ROW_GAP`), so
  controls line up from one section to the next in every language. A new label goes in the list.
- Settings under a row, shown when what is picked there has some (a fill's, a split
  page's), are not folded away. They go 8 pt in: across the whole row in Properties
  (`wide_row`), in `ui.indent` in a panel or Preferences, a grid's labels' column narrower
  by the indent so its controls still line up (`preferences::grid_in`).
- A window's table (the managers' lists) has its columns 12 pt apart
  (`TABLE_COLUMN_GAP`) and its rows 8 pt (`DIALOG_ROW_GAP`). A search row, a warning or
  the like above a table or cards is a block of its own, `BLOCK_GAP` above them.
- A table whose rows come in groups (the plugin manager's Installed tab, by repository)
  has a row above each group with its name in the strong text color (as `ui.strong`), drawn across the row from the first
  column without widening it.
- A table with a button on each row (Remove in Preferences' repositories tabs) keeps it in
  the window: the button is the last column, at the right edge, and a column that can be
  cut short (the address, truncated, whole in its tooltip) takes the width left.
- A Properties section is `properties::section`: a line above, the fold arrow and title,
  extra buttons at its right, its body not indented. Folding sections inside it (each
  effect) indent their body by `spacing.indent`, 8 pt, set app-wide in
  `app::set_interaction`.
- Each sidebar has one scroll bar, for all the panels docked there: a docked
  panel is folded or as high as its contents, and nothing in it scrolls on its own (the
  layer list does only in a floating Layers panel). The exceptions are the panels that must
  stay in sight while working elsewhere, Properties, Template and the Checklist
  (`PanelId::is_static`): they stay in place (the last two always shown at the top of the outer left sidebar,
  `PanelId::is_fixed`), take half the sidebar's height at
  most, and scroll their own contents. The Assistant's conversation is another: it scrolls on
  its own past 320 pt, following the answer being written, so that the box under it and Stop
  stay in reach however long it gets, and the panels below aren't pushed away. In a floating
  Assistant, or in its own window, the conversation takes the height that the box and its
  buttons leave, and scrolls; the whole panel scrolls only when it is too low for both.
- A fixed panel can draw its own title (`panels::Contents::title`), in the heading style, a
  button where the others have their menu: Template's is the template's name, and Edit.
- A scroll bar of a side or a floating panel takes room beside what scrolls,
  only while it is shown, rather than floating over its right edge, where the buttons at
  the right of the headers and rows are (`panels::solid_scroll_bars`).
- A plugin's group of effect settings folds under its name in the weak text color; its labels' column is narrower by the indent, so its controls
  line up with the effect's other ones (`params_grid`).
- A button acting on a whole effect (a plugin effect's magic wand, for a new random result) goes in the
  effect's header, at the right, left of its trash, not among its settings.
- Values that can't be changed where they are shown (the template's, in the Variables
  panel) are plain text, not disabled fields nor tinted rows (the selection's look), in the
  columns of the fields near them; a padlock in the list's header says they are read-only.
- An icon button on a row of fields (a reset after a size) is `layers::field_icon`, the
  fields' height: a `tool_icon` is taller, and the row, growing down for it, leaves it
  lower than the fields.
- A length shown on the canvas beside what it measures (the reference's scale, a
  detected shape's sizes) is a label in white on `ACCENT`, mm after the value and a
  painted Ø mark before a diameter's, or its short name ("w", "h", "r") before another's
  (`canvas::Mark`) (`canvas::paint_length_label`); a value typed for it goes in that
  label, made a field (`canvas::length_field`: the length measured faded in it until one
  is typed), not in a separate box. It goes beside a point of what it measures where it
  fits, else centered above or below it (a circle's: outside it, else inside), and in
  last resort against the canvas' edge, never over the line or circle it measures; it
  stays on the canvas, 8 pt at least from its edges, the rulers and the tool bar.

## Dialogs, menus and notices

- A modal dialog is `app::dialog`: framed like a window with 14 pt of room
  (`DIALOG_MARGIN`); a window's contents get the same with `padded`.
- A window that isn't modal (Export, Print: `output::output_window`) opens in the middle
  of the app's window each time, whatever place it was moved to before, and can be moved
  by its title bar; it is placed by its middle (`pivot` `CENTER_CENTER`). egui's
  `current_pos` doesn't move a window dragged by its title bar, so its stored place is
  set instead.
- egui's modals can't be resized. One whose contents gain from room (the template
  manager's cards) gets a grip in its bottom right corner, in its margin, drawn as egui's
  resizable windows' (`template_manager::resize_grip`); it stays centered, so it grows by
  twice the drag. Its title bar moves it (`template_manager::move_by_title`), within the
  app's window; a double click centers it again. Its size and place are kept in the app's
  memory for the next time.
- Its buttons sit at the right of the bottom row, the main one rightmost and Cancel on
  its left (`dialog_buttons` / `dialog_button_row`); a secondary one ("Close without
  saving", Unlink) goes apart at the left edge (`at_left_edge`).
- A confirmation asked from a small button in a panel (removing an effect) opens under the
  click, its main button below the pointer, within the window
  (`modal.area.anchor`), not in the middle of the window: the answer is a short move away.
- A dialog that warns before going on (a reference of unknown size) has a warning
  triangle (`callout::warning_icon`, warning color) before its bold question, and its
  explanation in a `Warning` callout under it.
- A dialog with tabs (the plugin manager) shows them as a row of `selectable_value`
  buttons under its title, a separator below and 8 pt of room before the contents
  (`ui::header_line`); the dialog keeps one width for all tabs.
  It closes with a cross at the right end of its title's row (`panels::cross_button`),
  not a Close button.
- The start screen has its buttons in the middle of the window, one above the other and as wide
  (260 pt), larger than a dialog's (16 pt text, as in the bar comparing templates), the main one
  first and in the accent color (`selection.bg_fill`).
- A window whose changes take effect at once (Preferences) has no OK or Cancel: it closes
  with a cross at the right end of its title's row (`ui::title_bar`), as a dialog with
  tabs does. Its settings sit, in tabs, in two-column grids of labels and controls, its
  rows 8 pt apart (`DIALOG_ROW_GAP`: a window has more room than a panel), its
  drop-downs 260 pt wide. A second part of a tab (Assistant's Pictures) has a line above it
  and its title in the strong text color (`ui.strong`). A tab that can be taller than the app's
  window scrolls (`TAB_CLEARANCE`), its bar beside the contents. A setting shared by all
  projects goes there, not in a panel; a panel holds what is the project's, or how the
  canvas shows it.
- A popup with buttons at its bottom (the formula editor: Unlink, Cancel, OK), and a
  window whose list scrolls above them (Keyboard shortcuts, its title over a
  `ui::header_line` as with tabs), has a separator above their
  row, apart from what they act on (`separated_button_row`). Other dialogs have none.
- A popup with text fields has a fixed width: a field with `desired_width(f32::INFINITY)`
  would stretch it across the screen.
- A button or menu entry that runs a command (`ui::shortcuts::Command`) shows its
  current key: at the right of a menu entry (`menu_entry`), in a button's tooltip
  (`shortcuts::with_key`). A command gets a default key when its siblings have one.
- A menu entry with an icon is `layers::icon_entry`, as wide as the other entries of its
  menu.
- A section with a right-click menu on its empty area (Effects: Copy effects, Paste
  effects) ends with a separator, as one starts each section, 20 pt below its last row:
  that room and the gaps between its rows take the right click; rows with a menu of their
  own keep theirs.
- A question about something on the canvas (Detect shapes' choices between fits, Import shapes' trim line) is a
  bar at the bottom of the canvas, not a modal dialog, so what it asks about stays in
  sight: drawn dotted on the canvas (`CanvasState::proposed`) and framed in the view
  (`CanvasState::reveal`). Several such questions are asked one at a time, "2 of 4" in
  the bar's title; Next (the last one's says what it does) at the right, Back on its
  left, Cancel at the left edge; Enter goes on and Esc cancels.
- A guided tour step (`ui::tour`) outlines what it is about with a `STROKE_BOLD` line in the
  selection color, 6 pt out from it (less against the window's edge, the line inside it),
  above the shade but under the menus and popups opened from it, and puts its card, framed as a window with
  `DIALOG_MARGIN` of room, beside it on the first side with room (right, left, below,
  above), centered on its middle so that an arrow out of the card's edge facing it, in the
  card's fill and border, is in the middle of that edge (moved along it, as far as the
  card's corners let it, when the window's edge pushes the card aside); else inside it at its bottom (the
  canvas), else in the middle of the window, without an arrow: "2 of
  9" small and weak at its top, the step's title in the strong color, its text (an "fx" in it drawn as a field's fx
  button under the pointer: italic, in its hovered fill and text), then Next
  (Skip on a step that asks for something and goes on by itself once it is done) at the
  right, Back on its left, End tour at the left edge. A last card that only closes the
  tour has OK alone (nothing to go back for); the step before it has Finish in place of
  Next or Skip, ending the tour, and no End tour (two ways to end it side by side). The rest
  of the window is shaded, darker than behind a modal dialog (black at alpha 170) and takes the
  clicks, over the panels and the canvas but under the menus, dialogs and toasts; what the
  step is about stays clear and usable (a floating panel, or a floating bar such as Detect
  shapes' choices at the bottom of the canvas, raised above the shade: marked with
  `mark_on` and its layer), and so does the part of the window the step's task is done in
  when it is larger (`work_area`: the canvas, for Detect shapes' choices), the outline and
  the arrow staying on what the step is about. The card of a question about the reference is
  beside the reference on the canvas, its arrow on it, not over the marks and the divider
  dragged there (`place_by_picture`). A panel a step is about is opened and unfolded for it, then put
  back; a menu entry's menu (and submenu) is opened and kept open. The tour steps aside (no
  card, no shade) while a dialog or a window of the app's is open, but for a progress
  window it waits for (Detect shapes), pointing at the canvas meanwhile, and for a window
  a step is about (a manager's Available tab): there the card and the outline are drawn
  at `Order::Tooltip`, above the modal window, which puts itself on top of the
  Foreground layers every frame (Tooltip still takes clicks). A part of the
  window a step can be about says where it is drawn each frame (`tour::mark`, `mark_on`
  for a floating one, `mark_scrolled` for a control in a panel that scrolls).
- A tour card with a question (the artwork tour's last, offering the template tour) has
  its two answers in place of Next/Finish, the one that goes on rightmost ("Take the
  template tour", then "Not now"), Back on their left. A text the user is asked to type
  ("Name it") is a link in the card's text, which fills in its field. Otherwise, a step
  doesn't add buttons of its own for its task: it points at the app's own control (Choose..., which then offers the
  tour's sample).
- A job that makes the user wait (Export, Print, Detect shapes, opening a project or a template for
  editing, converting a DWG) shows a modal progress
  window: its title, then `ui::progress::show`, what is being done at the left with how
  far it is ("42%") at its right and a thin bar under them (`PROGRESS` high, nearly square
  corners `RADIUS_PROGRESS`, the selection color on a button's gray), then the time
  taken at the left and Cancel at the right. Not egui's `ProgressBar`.
- A job that locks the project but not the view (a request to the assistant) has no window: the
  status bar, never disabled, shows a separator, a spinner, what is going on and a small Stop
  button, before the pointer's position so that Stop doesn't move. It is there whatever panel is
  shown.
- Something that must not stop the user is a toast (`ui::toast`), not a message box: a
  warning about something that still worked, a canceled job, an offer (a call to action,
  such as Review or Install). App code pushes it to `App::toasts`, other code with
  `toast::push(ctx, ...)`. Errors that stop what the user asked for, and questions, stay
  dialogs. A toast is a card at the bottom right of the window, above
  the status bar, newest at the bottom, with its intent's color bar and icon (Info blue,
  Success green, Warning amber, Error red), a bold title, its text, and its buttons at
  the bottom right. It goes away after 8 s (`toast::SECONDS`) or when one of its buttons
  or its close button (a cross at the right of its title) is clicked; the pointer over it
  keeps it up. An Error toast (`Intent::lasts`) doesn't go away by itself: only its close
  button or one of its buttons takes it away. No "Not now" button: letting it go, or
  closing it, is that. A toast replaces the one of its key; those that say what became of
  different things (`Toast::about`, such as two pictures) stay up together.

- A proposal that spends money (the Assistant's picture card) is a card in the conversation,
  nothing being sent until it is answered. It shows what would be bought (its name and place,
  the text sent, which can be changed, and the picture sent with it), what it gives (its size
  and what that prints at), about what it costs, or "price unknown", and who receives and bills
  it. **Cancel** and **Generate** are at its bottom right. Generate is the only button that
  spends: it has no default key, and neither a double-click nor a second click on it buys twice.

## Checking the look

- `cargo test widget_gallery -- --ignored` draws one of each widget to
  `docs/widgets.png`; add a new kind of widget to it (`src/ui/gallery.rs`).
  `cargo test ui_tokens -- --ignored` draws the tokens to `docs/tokens.png`.
- `CALLOUT_PREVIEW=out.png cargo test callout_preview -- --ignored` draws the callouts in
  both themes. Any piece of the interface can be drawn from a test with
  `preview::render`, to look at it in both themes without starting the app.
