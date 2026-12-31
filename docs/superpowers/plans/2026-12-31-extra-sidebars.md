# Extra Sidebars Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let users make any number of sidebars on each side of the window, as many as fit.

**Architecture:** Each docked panel gets a sidebar number, 0 at the window's edge. A new child module
works out which sidebars are shown and merged; `panels.rs` draws them and handles drops. Callers keep
`show_dock(ui, side, app)`, which draws every sidebar of that side.

**Tech Stack:** Rust, egui/eframe, serde.

**Spec:** `docs/superpowers/specs/2026-12-31-extra-sidebars-design.md`

## Global Constraints

- Work on the current branch, `feat/ai-assistant`: the user merges everything at once (pull request #101).
- Don't commit or push: the user does, or asks for it. Each task ends with its tests passing.
- The canvas keeps at least 320 points; one sidebar takes at most 40% of the window (`MAX_SHARE`).
- The default layout has one sidebar a side, and only the user makes another.
- U.S. English. Every text has a key in `locales/en-US.json` and `locales/fr-FR.json`.
- Never read `.env` or `.envrc` files.

## Review Focus

- The window shrinks, then grows: merged sidebars come back with the same panels in the same order (Task 2).
- A sidebar's only panel is dropped on that sidebar's own canvas edge: nothing changes (Task 3).
- A panel is dropped on a merged sidebar: it stays where it was dropped once they separate (Task 3).
- Properties in an extra left sidebar when a template is opened: shown on the right, then back in the
  same sidebar (Task 1).
- A damaged saved number (`18446744073709551615`): the layout opens and a new sidebar can't overflow (Task 1).

## Files

- Create `src/ui/panels/sidebars.rs`: `Bar`, which sidebars are shown, merging, whether one more fits.
- Modify `src/ui/panels.rs`: the saved number, drawing, widths, drops, menu; its tests.
- Modify `locales/en-US.json`, `locales/fr-FR.json`, `docs/specs.md`, `docs/ui-style.md`.

---

### Task 1: Sidebars in the layout

**Files:** create `src/ui/panels/sidebars.rs`; modify and test `src/ui/panels.rs`.

**Interfaces, produced:**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bar { pub side: Side, pub column: usize } // 0 at the window's edge
// On Entry: #[serde(default)] column: usize
// On Target, beside the existing variants:
//   Sidebar(Bar)      below the last panel of that sidebar
//   NewSidebar(Side)  alone in a new one, next to the canvas
impl Layout {
    pub fn bars(&self, side: Side) -> Vec<Bar>;        // shown, from the window's edge inward
    pub fn docked_in(&self, bar: Bar) -> Vec<PanelId>; // top to bottom
    pub fn docked(&self, side: Side) -> Vec<PanelId>;  // every bar's, in the order of bars()
}
```

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_new_sidebar_is_next_to_the_canvas_and_goes_with_its_last_panel() {
    use PanelId::*;
    let left = |column| Bar { side: Side::Left, column };
    let mut l = Layout::default();
    assert_eq!(l.bars(Side::Left), [left(0)]);
    assert_eq!(l.bars(Side::Right).len(), 1);
    l.move_to(Variables, Target::NewSidebar(Side::Left));
    l.move_to(View, Target::NewSidebar(Side::Left));
    l.move_to(Page, Target::Sidebar(left(1)));
    assert_eq!(l.bars(Side::Left), [left(0), left(1), left(2)]);
    assert_eq!(l.docked_in(left(1)), [Variables, Page]);
    // Hidden, then shown again where it was.
    l.set_open(View, false);
    assert_eq!(l.bars(Side::Left), [left(0), left(1)]);
    l.set_open(View, true);
    assert_eq!(l.docked_in(left(2)), [View]);
    // Above a panel: in that panel's sidebar.
    l.move_to(View, Target::Dock(Side::Left, Some(Page)));
    assert_eq!(l.docked_in(left(1)), [Variables, View, Page]);
    // Docked on the side: in the outer sidebar.
    l.move_to(View, Target::Dock(Side::Left, None));
    assert_eq!(l.docked_in(left(0)).last(), Some(&View));
    // A fixed panel stays; reset goes back to one.
    l.move_to(Template, Target::NewSidebar(Side::Right));
    assert_eq!(l.docked_in(left(0))[0], Template);
    l.reset();
    assert_eq!(l.bars(Side::Left), [left(0)]);
}

#[test]
fn sidebars_are_saved_and_older_layouts_open_with_one_a_side() {
    let mut l = Layout::default();
    l.move_to(PanelId::Variables, Target::NewSidebar(Side::Left));
    let json = serde_json::to_string(&l).unwrap();
    let back: Layout = serde_json::from_str(&json).unwrap();
    assert_eq!(back.bars(Side::Left).len(), 2);
    let old = json.replace("\"column\":1", "\"other\":1");
    assert_ne!(old, json);
    let old: Layout = serde_json::from_str(&old).unwrap();
    assert_eq!(old.bars(Side::Left).len(), 1);
    // Damaged.
    let bad = json.replace("\"column\":1", "\"column\":18446744073709551615");
    let mut bad: Layout = serde_json::from_str(&bad).unwrap();
    bad.normalize();
    bad.move_to(PanelId::View, Target::NewSidebar(Side::Left));
    assert_eq!(bad.bars(Side::Left).len(), 3);
}

#[test]
fn properties_comes_back_to_its_sidebar_after_a_template_is_edited() {
    let mut l = Layout::default();
    l.move_to(PanelId::Properties, Target::NewSidebar(Side::Left));
    l.set_template_editing(true);
    assert_eq!(l.bars(Side::Left).len(), 1);
    assert_eq!(l.docked(Side::Right), [PanelId::Layers, PanelId::Properties]);
    l.set_template_editing(false);
    assert_eq!(l.docked_in(Bar { side: Side::Left, column: 1 }), [PanelId::Properties]);
}
```

- [ ] **Step 2:** Run `cargo test ui::panels`. Expected: doesn't compile, `Bar` not found.
- [ ] **Step 3: Implement.**
  - `NewSidebar` takes one more than the highest number on that side, hidden panels included. Numbers
    may have gaps: don't renumber on a move, as widths are remembered by number.
  - `normalize` renumbers each side's from 0 without gaps, hidden panels included, and puts fixed
    panels in 0.
  - `docked_in` keeps today's order rules (fixed first, static at the top or bottom) within each sidebar.
    `order_as_shown` goes through the sidebars.
  - `Dock(side, None)` and a panel shown on the other side for now go in the first shown sidebar, or 0.
  - `move_to` refuses the new targets as it does `Dock`: fixed panels, and sides `allows` refuses.
- [ ] **Step 4:** Run `cargo test ui::panels`. Expected: PASS, the existing tests unchanged.

### Task 2: Drawing, widths and merging

**Files:** modify `src/ui/panels/sidebars.rs`; modify and test `src/ui/panels.rs`.

**Interfaces:** consumes Task 1. Produces:

```rust
const MIN_CANVAS: f32 = 320.0;
impl Layout {
    /// Whether `id` could go in a new sidebar on `side`.
    pub fn fits_new(&self, id: PanelId, side: Side) -> bool;
}
// Runtime: docks and slots are keyed by Bar instead of Side; needed and overhead too.
// Test only: Harness::sized(layout: Layout, width: f32), and Harness::resize(&mut self, width: f32).
```

- [ ] **Step 1: Write the failing tests** (panels' minimum widths: 240 left, 310 for Layers, Assistant and Properties)

```rust
#[test]
fn sidebars_merge_in_a_narrow_window_and_come_back() {
    let mut l = Layout::default();
    l.move_to(PanelId::Variables, Target::NewSidebar(Side::Left));
    let mut h = Harness::sized(l, 1600.0);
    assert!(h.title(PanelId::Variables).x > h.title(PanelId::Page).x + 200.0);
    let before = h.layout.docked(Side::Left);
    // 240 + 240 + 310 + 320 = 1110.
    h.resize(1100.0);
    assert_eq!(h.layout.bars(Side::Left).len(), 1);
    assert_eq!(h.layout.docked(Side::Left), before);
    h.resize(1120.0);
    assert_eq!(h.layout.bars(Side::Left).len(), 2);
    assert_eq!(h.layout.docked(Side::Left), before);
}

#[test]
fn a_new_sidebar_needs_room_for_the_canvas() {
    let mut h = Harness::sized(Layout::default(), 1100.0);
    assert!(!h.layout.fits_new(PanelId::Page, Side::Left));
    h.resize(1120.0);
    assert!(h.layout.fits_new(PanelId::Page, Side::Left));
    assert!(!h.layout.fits_new(PanelId::Template, Side::Left)); // fixed
    // Alone in the sidebar next to the canvas already.
    h.resize(1600.0);
    h.layout.move_to(PanelId::Page, Target::NewSidebar(Side::Left));
    assert!(!h.layout.fits_new(PanelId::Page, Side::Left));
    assert!(h.layout.fits_new(PanelId::Page, Side::Right));
}

#[test]
fn the_canvas_keeps_its_room() {
    let mut l = Layout::default();
    l.move_to(PanelId::Variables, Target::NewSidebar(Side::Left));
    l.move_to(PanelId::Properties, Target::NewSidebar(Side::Right));
    let mut h = Harness::sized(l, 1900.0);
    for width in [1900.0, 1600.0, 1430.0] {
        h.resize(width);
        let edge = |h: &Harness, side| {
            let bar = *h.layout.bars(side).last().unwrap();
            h.layout.runtime.last.docks[&bar]
        };
        let (left, right) = (edge(&h, Side::Left), edge(&h, Side::Right));
        assert!(right.left() - left.right() >= 319.0, "{width}");
    }
}
```

- [ ] **Step 2:** Run `cargo test ui::panels`. Expected: doesn't compile, `Harness::sized` not found.
- [ ] **Step 3: Implement.**
  - `begin_frame` works out merging from the area's width and `PanelId::min_width` only, not the measured
    `needed`, which changes with the merging and would make it flicker. The order is in the spec's "My calls".
    Before the first frame nothing is merged. Merging never changes the saved numbers. A merged sidebar's panels follow its neighbor's.
  - `show_dock` draws `bars(side)` from the edge inward. Number 0 keeps today's egui id, for its saved
    width; the others' ids include the number, as do their scroll areas'.
  - A sidebar's greatest width is the smaller of 40% of the window and the width left, less 320 and
    the last widths of the sidebars drawn after it (right side included), but never under its minimum.
    So shrinking the window narrows them in one frame.
  - `docked_width(side)`, used by tests, is the outer sidebar's.
- [ ] **Step 4:** Run `cargo test ui::panels` and `cargo test the_template_is_the_title_of_its_panel`. Expected: PASS.

### Task 3: Making one by dragging or from the menu

**Files:** modify and test `src/ui/panels.rs`; modify `locales/en-US.json`, `locales/fr-FR.json`.

**Interfaces:** consumes `Target::{Sidebar, NewSidebar}`, `fits_new`, `Harness::sized`. Produces:

```rust
const NEW_SIDEBAR_ZONE: f32 = 24.0; // on the canvas, beside the last sidebar of a side
enum Line { Across(Bar, f32), Along(Side, f32) } // in a sidebar at y; a new sidebar at x
pub fn drop_target(&self, p: Pos2) -> Option<(Target, Line)>;
```

- [ ] **Step 1: Write the failing tests**, and move `drops_land_above_the_panel_under_the_pointer` to the new return type

```rust
#[test]
fn a_panel_dropped_beside_a_sidebar_gets_its_own() {
    use PanelId::*;
    let mut h = Harness::sized(Layout::default(), 1600.0);
    let beside = |h: &Harness| {
        let bar = *h.layout.bars(Side::Left).last().unwrap();
        pos2(h.layout.runtime.last.docks[&bar].right() + 12.0, 400.0)
    };
    let (from, to) = (h.title(Variables), beside(&h));
    h.drag(from, to);
    let inner = Bar { side: Side::Left, column: 1 };
    assert_eq!(h.layout.docked_in(inner), [Variables]);
    // Its only panel, on its own edge: nothing changes.
    let (from, to) = (h.title(Variables), beside(&h));
    h.drag(from, to);
    assert_eq!(h.layout.docked_in(inner), [Variables]);
    // Below it.
    let (from, to) = (h.title(Page), h.title(Variables) + vec2(0.0, 300.0));
    h.drag(from, to);
    assert_eq!(h.layout.docked_in(inner), [Variables, Page]);
    // No room: it floats, as anywhere on the canvas.
    let mut h = Harness::sized(Layout::default(), 1000.0);
    let (from, to) = (h.title(Variables), beside(&h));
    h.drag(from, to);
    assert_eq!(h.layout.place(Variables), Place::Floating);
}

#[test]
fn a_panel_dropped_on_merged_sidebars_stays_beside_its_neighbor() {
    use PanelId::*;
    let mut l = Layout::default();
    l.move_to(Variables, Target::NewSidebar(Side::Left));
    let mut h = Harness::sized(l, 1000.0);
    let (from, to) = (h.title(Page), h.title(Variables) + vec2(0.0, 300.0));
    h.drag(from, to);
    h.resize(1600.0);
    assert_eq!(h.layout.docked_in(Bar { side: Side::Left, column: 1 }), [Variables, Page]);
}
```

  Also `the_menu_makes_a_sidebar_when_there_is_room`: open Page's menu as
  `the_checklist_stays_at_the_top_of_the_left_side` does, at 1600 points; clicking
  `tr!("NEW_SIDEBAR_LEFT")` leaves two bars on the left. At 1000 points the click changes nothing.

- [ ] **Step 2:** Run `cargo test ui::panels`. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - The zone counts only when `fits_new` allows the dragged panel there. An empty side keeps today's
    `edge_zone`, which gives `Target::Sidebar` with number 0.
  - A drop below the last panel of merged sidebars goes in that last panel's own sidebar.
  - `drag_overlay` draws `Line::Along` as a 3-point accent line the height of the area, with the zone filled.
  - Menu, after the two Dock entries: `NEW_SIDEBAR_LEFT` "New sidebar on the left" / "Nouvelle barre latérale
    à gauche", `NEW_SIDEBAR_RIGHT` "New sidebar on the right" / "Nouvelle barre latérale à droite", off when
    `fits_new` is false. **Dock on the left/right** is on unless the panel is in that side's outer sidebar.
  - `PANEL_DRAG_HINT`: "Drag to move the panel: onto a side of the window to dock it there, just beside a
    sidebar to make a new one, anywhere else to float it" / "Faire glisser pour déplacer le panneau : sur un
    côté de la fenêtre pour l'y ancrer, juste à côté d'une barre latérale pour en créer une nouvelle, ailleurs
    pour le laisser flottant".
- [ ] **Step 4:** Run `cargo test ui::panels`. Expected: PASS.

### Task 4: Documents and checks

**Files:** modify `docs/specs.md` (Panels), `docs/ui-style.md` (the one-scroll-bar rule), the module
comment of `src/ui/panels.rs`, and `panels_preview`.

- [ ] **Step 1:** Describe in specs.md what "Decided with the user" and "My calls" say. In ui-style.md, the scroll
  bar is one per sidebar, not per side.
- [ ] **Step 2:** Read the steps of both tours in `src/ui/tour.rs` and their texts. Change those that say a side has
  one sidebar, if any.
- [ ] **Step 3:** Give `panels_preview` an extra left sidebar at 1400 x 520, run
  `PANELS_PREVIEW=<scratch>/panels.png cargo test panels_preview -- --ignored`, and look at the picture: two
  separate left sidebars, no overlap.
- [ ] **Step 4:** Run `make pre-commit`. Expected: exit code 0.
- [ ] **Step 5:** By hand, in the app: make a sidebar by dragging and from the menu, resize it, narrow and widen
  the window, restart the app, open a template, reset the layout.
