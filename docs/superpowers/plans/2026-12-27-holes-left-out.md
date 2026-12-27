# Turning holes off in a project: plan

**Spec:** docs/superpowers/specs/2026-12-27-holes-left-out-design.md

**Architecture.** The document keeps the holes turned off, `holes_off` (src/document/holes_off.rs); `render::placed_elements`,
which everything drawn, cut, snapped to and exported comes from, leaves those holes out.

## Review focus

- Two holes with the same center (a counterbore): only the one turned off goes.
- A hole without an id: still off after saving and opening.
- A group turned off and on: its holes as they were set.
- Another template: off only what is at the same place, or has the same id nearby.
- An open project without the new field: every hole on.

## Task 1: the holes left out

- [ ] `TemplateElement`: `ids: Vec<Option<String>>` (by polyline), `group_key()`, `hole_key(i)`.
- [ ] `Document`: `holes_off: HolesOff`, `holes_on(e)`, `hole_on(e, i)`, `point_on(e, id)`.
- [ ] `placed_elements` and `template_points` use them; `load_template` finds the holes again (`HolesOff::follow`).
- [ ] Test: `holes_turned_off_leave_the_project_not_the_template` (src/render/mod.rs).

## Task 2: the Template panel

- [ ] The rows, the switches, `CanvasState::pointed` drawn as `proposed` is.
- [ ] Texts in en-US and fr-FR; docs/specs.md and docs/ui-style.md.
- [ ] Test: `the_template_panel_turns_holes_off` (src/app/tests.rs); a preview to look at.
