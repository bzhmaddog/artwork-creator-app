# TODO

Temporary changes to undo, and why.

## To fix

## To do

- **A circle's size as one diameter in Properties.** The Size row (`shape_size`,
  `ui/layers/shape_properties.rs`) shows w and h for every shape, while the canvas
  fields of a shape found by Detect or Import shapes show a circle's as one Ø field
  (`Dim::Diameter`, `Mark::Diameter`). Show one Ø field for an ellipse whose width and
  height are equal while its aspect is locked: it sets both (`set_geometry_size`, the
  center kept), linked to Width with Height following (`link_aspect`). Unlocking the
  aspect shows w and h again; an ellipse of unequal sides keeps them. Texts in en-US and
  fr-FR, docs/specs.md, tests.
