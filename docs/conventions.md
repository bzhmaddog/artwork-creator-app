# Conventions

Rules for code, texts and features, beyond what `cargo fmt` and clippy check. The
interface's look and layout rules are in [ui-style.md](ui-style.md).

## Consistency

When adding a tool or feature, give it the same treatment as its siblings. For example,
every way of adding a layer has a keyboard shortcut, shown in its menu entry or tooltip
and listed in the Shortcuts table of [specs.md](specs.md#keyboard-shortcuts); every text
has a translation key, with its text in `locales/en-US.json` and `locales/fr-FR.json` (and
`locales/en-GB.json` when the British spelling differs); every feature is described in
[specs.md](specs.md), in the section it belongs to. Before finishing, compare the new feature with the closest
existing one and fill in what it lacks. A number field's unit goes after the field, not inside it
(`ui::layers::unit`); a pair of fields on one row (x and y, width and height) shares one. A
dialog's buttons sit at the right of its bottom row, the main one rightmost and Cancel on
its left (`app::dialog_button_row`); a secondary one such as "Close without saving" or Unlink goes
apart at the left edge (`app::at_left_edge`). A helper text (an explanation, an empty state,
a tip, a warning) is a callout (`callout::callout`, or `callout_small` in tight places),
of the tone that fits: Info, Tip or Warning; data shown for information (sizes, counts,
paths) stays plain weak text. `CALLOUT_PREVIEW=out.png cargo test callout_preview --
--ignored` draws them in both themes, to look at without starting the app. Any piece of the
interface can be drawn that way from a test, with `preview::render`. These and the other
look-and-layout rules are gathered in [ui-style.md](ui-style.md); a change that
adds or changes one updates it.

## Guided tours

The artwork tour and the template tour (`src/ui/tour.rs`, their app side in
`src/app/tour.rs`) are kept up to date with the app. When a feature is added or changed,
read the steps and the `TOUR_` texts near it, and in the same change:

- correct what is no longer so: a button renamed or moved, a question now asked during a
  step, another default;
- mention the feature when somebody making a first artwork or a first template would use it:
  a sentence in the step it belongs to, rather than a new step, unless it has to be tried to
  be understood. Leave out what few people need;
- update the tours' texts in every language, their description in
  [specs.md](specs.md#guided-tour) and their tests, which take each tour from end to end.

`cargo run --features tour-at-each-start` starts the tours in every session, to try them.

## Language

Write code, comments, docs and texts in U.S. English (color, center, gray, canceled);
British spellings belong in `locales/en-GB.json` only. Name translation keys after what
the text is for, in upper snake case: `ADD_TEXT_LAYER`, `EXPORT_CANCELED`.

## Translations

The code names each text by a key that says what it is for: `tr!("ADD_TEXT_LAYER")`
(`tr_n!("LAYER_COUNT", n)` for counts, and `tr_noop!` where a key is defined apart from
where it is shown). The texts live in `locales/<code>.json`, built into the program:

```json
"ADD_TEXT_LAYER": "Add a text layer (Ctrl+T)",
"LAYER_COUNT_ONE": "{n} layer",
"LAYER_COUNT_OTHER": "{n} layers",
```

To reword a text, edit it in that language's file only. `locales/en-US.json` holds the
English of every key and is used for keys missing from another table. `locales/fr-FR.json`
must have every key. `locales/en-GB.json` only holds the texts spelled differently in
British English (colour, centre, grey, cancelled...). The tests check that every key of
the code is in en-US and fr-FR, that no table has leftovers, that `{placeholders}` match,
and that texts with a U.S. spelling have their en-GB entry. Effects and generators from
plugins show the texts their plugin gives for the language (see [plugins.md](plugins.md)).

To add a language: add a `Language` variant and its table in `src/i18n.rs`, and a
`locales/<code>.json` file.
