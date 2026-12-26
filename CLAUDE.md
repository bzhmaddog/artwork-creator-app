# Project notes

- **Consistency**: a new tool or feature gets the same treatment as its siblings
  (keyboard shortcut shown in its menu entry or tooltip and listed in docs/specs.md's Shortcuts
  table, a translation key with its text in `locales/en-US.json` and `locales/fr-FR.json`,
  its description in docs/specs.md, etc.). Before finishing, compare it with
  the closest existing feature and fill in what it lacks. See "Consistency" in
  docs/conventions.md.
- **Guided tours**: a change that affects what a tour (`src/ui/tour.rs`: the artwork tour and
  the template tour) shows or says updates that tour in the same change. See "Guided tours"
  in docs/conventions.md.
- **U.S. English** everywhere in code, comments, docs and UI texts (color, center, gray,
  canceled). British spellings go only in `locales/en-GB.json`, which holds just the
  texts spelled differently; add an entry there when a new text has one.
- **UI style**: new widgets, panels and dialogs follow docs/ui-style.md; a change that adds
  or changes a rule updates that file in the same change.
- **Translation keys** say what the text is for, in upper snake case (`ADD_TEXT_LAYER`,
  `EXPORT_CANCELED`), not a copy of its words. Plurals are `KEY_ONE` / `KEY_OTHER`.
- **Secrets**: never read `.env` or `.envrc` files, in any folder: not with a file read,
  `cat`, `grep`, `source` or any other command, not even in part. If a task needs a value
  from one, ask the user.
  