# TODO

Temporary changes to undo, and why.

## To fix

- **A DXF whose header says inches is read several times over.** Each render or import
  loads and parses it about four times: `template::geom::units_doubt` reads it and works
  out its frame, and `dxf_frame` loads it again and calls `units_guess`, which does it
  all once more. Work the doubt out once and pass it to `dxf_frame`.

- **Import shapes offers holes as the trim line.** "Which shape is the panel's trim
  line?" lists the five largest closed paths (`MAX_CANDIDATES`,
  `template::import`), so on a panel with many buttons it offers a few of its
  same-size button holes, picked by drawing order, and leaves the rest out. Offer only
  the paths no other path encloses (a hole can't be the trim line), skipping the
  question when that leaves one.

## To do

- **A circle's size as one diameter in Properties.** The Size row (`shape_size`,
  `ui/layers/shape_properties.rs`) shows w and h for every shape, while the canvas
  fields of a shape found by Detect or Import shapes show a circle's as one Ø field
  (`Dim::Diameter`, `Mark::Diameter`). Show one Ø field for an ellipse whose width and
  height are equal while its aspect is locked: it sets both (`set_geometry_size`, the
  center kept), linked to Width with Height following (`link_aspect`). Unlocking the
  aspect shows w and h again; an ellipse of unequal sides keeps them. Texts in en-US and
  fr-FR, docs/specs.md, tests.
