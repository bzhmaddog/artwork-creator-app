# Straighten the reference: plan

**Spec:** [the design](../specs/2026-12-25-straighten-reference-design.md)

- [x] **`shapes-detect`**: `outline_points(image, &Placement) -> Result<Vec<P2>, Problem>`,
  sharing `panel_center`'s search. Test: the sample plate's box and area.
- [x] **`src/template/tilt.rs`**: `tilt_of(ring) -> Option<f32>`,
  `panel_tilt(layer) -> Result<Option<f32>, Problem>`, `straightened(layer) -> Option<Layer>`
  (the pixels turned, for detection). Tests: tilts either way, a quarter turn, round and
  slanted shapes, stretched pixels, transparent margins.
- [x] **`detect_layer_with`** reads `straightened`. Test: a tilted plate straightened gives
  upright shapes at their true sizes and places.
- [x] **`edit::straighten_reference(doc, tilt)`** and **`src/app/template_tilt.rs`**: the
  background job, the question's bar, the button's action. Tests: asked or not, both
  answers, undo, the job dropped when the reference changes.
- [x] **Interface**: icon, button, texts (en-US, fr-FR), `docs/specs.md`, `docs/icons.png`.
- [ ] **Release**: `shapes-detect` tagged, then the tag raised in `Cargo.toml` (by the
  user).
