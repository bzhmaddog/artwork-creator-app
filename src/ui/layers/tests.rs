use super::ops::{all_names, copy_base};
use super::*;
use crate::document::Layer;
use egui::{Pos2, Shape};

fn layer(id: u64) -> Node {
    Node::Layer(Box::new(Layer::new(id, format!("l{id}"), "x.png".into())))
}

/// Ids in the tree, as "id" or "id[children]", bottom first.
fn shape(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(|n| match n {
            Node::Layer(l) => l.id.to_string(),
            Node::Group(g) => format!("{}[{}]", g.id, shape(&g.children)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn doc_with(nodes: Vec<Node>) -> Document {
    Document {
        layers: nodes,
        next_id: 100,
        ..Default::default()
    }
}

/// Puts node `id` in a new group in its place, as group `doc.next_id`, and selects it.
fn wrap(d: &mut Document, sel: &mut Option<u64>) {
    let (path, node) = d.remove(sel.unwrap()).unwrap();
    let id = d.alloc_id();
    let Node::Group(mut g) = group_of(id, "Group 1", vec![node]) else {
        unreachable!()
    };
    g.clip = std::mem::take(g.children[0].clip_mut());
    d.insert(&path, Node::Group(g));
    *sel = Some(id);
}

/// Drives the real panel with synthetic pointer input.
struct Harness {
    ctx: egui::Context,
    doc: Document,
    selected: Option<u64>,
    state: LayersPanel,
    time: f64,
    /// Centers of the dots drawn in the last frame (effect drag handles).
    dots: Vec<Pos2>,
    /// Filled rectangles drawn in the last frame, with their color.
    fills: Vec<(Rect, egui::Color32)>,
    /// The mouse cursor asked for in the last frame.
    cursor: egui::CursorIcon,
    /// A shape kind picked from the Shape button's menu.
    added_shape: Option<ShapeKind>,
    /// A shape kind picked from the Outline button's menu.
    added_outline: Option<ShapeKind>,
    /// The Holes group button was clicked.
    added_holes_group: bool,
    /// Detect shapes was clicked (in the Elements panel's toolbar, or in the reference's
    /// Properties).
    detect_shapes: bool,
    /// Import shapes was clicked, in the Elements panel's toolbar.
    import_shapes: bool,
    /// The Template properties panel's Reference section is drawn above the others.
    reference_section: bool,
    /// The Reference section's Choose button was clicked.
    choose_reference: bool,
    /// The rows the list said were selected in it, in order.
    picked: Vec<u64>,
}

impl Harness {
    fn new(doc: Document) -> Self {
        let ctx = egui::Context::default();
        crate::app::set_interaction(&ctx);
        let mut h = Self {
            ctx,
            doc,
            selected: None,
            state: LayersPanel::default(),
            time: 0.0,
            dots: Vec::new(),
            fills: Vec::new(),
            cursor: egui::CursorIcon::Default,
            added_shape: None,
            added_outline: None,
            added_holes_group: false,
            detect_shapes: false,
            import_shapes: false,
            reference_section: false,
            choose_reference: false,
            picked: Vec::new(),
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    /// Runs one frame; returns where each text label was drawn.
    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, Pos2)> {
        self.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 1000.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut added = None;
        let mut outline = None;
        let mut holes_group = false;
        let mut detect = false;
        let mut import = false;
        let mut choose = false;
        let mut picked = None;
        let mut out = self.ctx.run_ui(input, |ui| {
            if self.reference_section {
                let grid = egui::Grid::new("reference").num_columns(2);
                let out = reference_section(ui, &mut self.doc, &self.state, grid);
                choose = out.choose_reference;
                detect = out.detect_shapes;
                ui.separator();
            }
            // The Layers panel above the Properties panel, as docked by default.
            let out = show(ui, &mut self.doc, &mut self.selected, &mut self.state);
            added = out.add_shape;
            outline = outline.or(out.add_outline);
            holes_group |= out.add_holes_group;
            detect |= out.detect_shapes;
            import |= out.import_shapes;
            // A frame can run twice: the pick is in the first.
            picked = picked.or(out.picked);
            ui.separator();
            detect |= properties_panel(
                ui,
                &mut self.doc,
                self.selected,
                &mut self.state,
                None,
                &FontLibrary::builtin_only(),
            )
            .detect_shapes;
        });
        self.added_shape = self.added_shape.or(added);
        self.added_outline = self.added_outline.or(outline);
        self.added_holes_group |= holes_group;
        self.detect_shapes |= detect;
        self.import_shapes |= import;
        self.choose_reference |= choose;
        self.picked.extend(picked);
        out.textures_delta.clear();
        self.cursor = out.platform_output.cursor_icon;
        self.dots = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Circle(d) => Some(d.center),
                _ => None,
            })
            .collect();
        self.fills = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) => Some((r.rect, r.fill)),
                _ => None,
            })
            .collect();
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
                _ => None,
            })
            .collect()
    }

    /// The "+" at the right of the Effects header.
    fn add_effect_button(&mut self) -> Pos2 {
        let labels = self.frame(vec![]);
        let (_, p) = labels
            .into_iter()
            .find(|(t, _)| t.starts_with("Effects"))
            .expect("Effects header");
        Pos2::new(388.0, p.y + 6.0)
    }

    fn label(&mut self, text: &str) -> Pos2 {
        let labels = self.frame(vec![]);
        let (_, p) = labels.into_iter().find(|(t, _)| t == text).expect(text);
        p + vec2(4.0, 6.0)
    }

    fn pointer(&mut self, p: Pos2, pressed: Option<bool>) {
        let mut events = vec![egui::Event::PointerMoved(p)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        self.frame(events);
    }

    fn click(&mut self, p: Pos2) {
        self.pointer(p, None);
        self.pointer(p, Some(true));
        self.pointer(p, Some(false));
    }

    /// Middle of the drag handle left of an effect's name.
    fn handle(&mut self, name: &str) -> Pos2 {
        let labels = self.frame(vec![]);
        let (_, t) = labels.into_iter().find(|(t, _)| t == name).expect(name);
        let dots: Vec<Pos2> = self
            .dots
            .iter()
            .copied()
            .filter(|d| d.x < t.x && (t.y - 6.0..t.y + 22.0).contains(&d.y))
            .collect();
        assert_eq!(dots.len(), 6, "handle of {name}");
        let sum = dots.iter().fold(vec2(0.0, 0.0), |a, d| a + d.to_vec2());
        (sum / 6.0).to_pos2()
    }

    fn secondary_click(&mut self, p: Pos2) {
        self.pointer(p, None);
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        self.frame(vec![]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.pointer(from, None);
        self.pointer(from, Some(true));
        for k in 1..=5 {
            self.pointer(from + (to - from) * (k as f32 / 5.0), None);
        }
        self.pointer(to, Some(false));
        self.frame(vec![]);
    }
}

#[test]
fn a_docked_list_scrolls_its_side_and_ends_at_its_last_row() {
    let ctx = egui::Context::default();
    let mut doc = doc_with((1..=40).map(layer).collect());
    let mut selected = None;
    let mut state = LayersPanel::default();
    let mut time = 0.0;
    // The list in a side that scrolls, with another panel below it. Returns the side's
    // scroll offset and where that panel is.
    let mut side = |state: &mut LayersPanel, selected: &mut Option<u64>, to, events| {
        time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut seen = (0.0, Rect::NOTHING);
        let mut out = ctx.run_ui(input, |ui| {
            let mut area = egui::ScrollArea::vertical().id_salt("side");
            if let Some(to) = to {
                area = area.vertical_scroll_offset(to);
            }
            let out = area.show(ui, |ui| {
                // As in a side: see `Layout::docked_panel`.
                ui.scope(|ui| {
                    ui.set_max_height(f32::INFINITY);
                    show(ui, &mut doc, selected, state);
                });
                ui.allocate_exact_size(vec2(200.0, 600.0), Sense::hover()).0
            });
            seen = (out.state.clamped_offset().y, out.inner);
        });
        out.textures_delta.clear();
        seen
    };
    for _ in 0..3 {
        side(&mut state, &mut selected, None, vec![]);
    }
    // The bottom row, picked with the keyboard: the side follows.
    selected = Some(1);
    state.scroll_to_selected = true;
    let mut offset = 0.0;
    for _ in 0..20 {
        offset = side(&mut state, &mut selected, None, vec![]).0;
    }
    assert!(offset > 100.0, "{offset}");
    assert!(!state.list_out_of_sight);

    // A press on the list gives it the arrow keys, one on the panel below takes them.
    let press = |p: Pos2| {
        [true, false].map(|pressed| {
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        })
    };
    side(&mut state, &mut selected, Some(offset + 100.0), vec![]);
    let (_, below) = side(&mut state, &mut selected, None, vec![]);
    for events in press(below.min + vec2(50.0, -30.0)) {
        side(&mut state, &mut selected, None, events);
    }
    assert!(state.list_focused);
    for events in press(below.min + vec2(50.0, 30.0)) {
        side(&mut state, &mut selected, None, events);
    }
    assert!(!state.list_focused);

    // Scrolled past the list: out of sight.
    for _ in 0..2 {
        side(&mut state, &mut selected, Some(offset + 500.0), vec![]);
    }
    assert!(state.list_out_of_sight);
}

#[test]
fn the_reference_is_set_in_its_section_not_among_the_elements() {
    let mut doc = crate::template::edit::new_document(Default::default());
    let mut layer = Layer::new(
        doc.alloc_id(),
        "Reference: plate.png".into(),
        "plate.png".into(),
    );
    layer.size_px = [600, 400];
    let id = crate::template::edit::set_reference(&mut doc, layer);
    // Not in the Elements list, nor stepped to with the arrow keys.
    assert!(rows(&doc).iter().all(|r| r.id != id));
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.reference_section = true;
    let labels = h.frame(vec![]);
    // The switch at the right of the section's title hides it, then shows it again.
    let shown = |h: &Harness| crate::template::edit::reference(&h.doc).unwrap().visible;
    let title = h.label("Reference");
    let click_switch = |h: &mut Harness| {
        let before = shown(h);
        for x in (title.x as i32 + 80..600).step_by(10) {
            h.click(Pos2::new(x as f32, title.y));
            if shown(h) != before {
                return;
            }
        }
        panic!("no switch at the right of the title");
    };
    click_switch(&mut h);
    assert!(!shown(&h));
    click_switch(&mut h);
    assert!(shown(&h));
    // Its file isn't named, nor a row of the elements' list.
    assert!(
        !labels.iter().any(|(t, _)| t.contains("plate.png")),
        "{labels:?}"
    );
    // But when it is missing.
    crate::template::edit::reference_mut(&mut h.doc)
        .unwrap()
        .broken = true;
    let labels = h.frame(vec![]);
    assert!(
        labels.iter().any(|(t, _)| t.starts_with("Missing file")),
        "{labels:?}"
    );
    crate::template::edit::reference_mut(&mut h.doc)
        .unwrap()
        .broken = false;
    // Its size, kept in aspect: 600 × 400 px at 1 mm/px by default.
    assert!(labels.iter().any(|(t, _)| t == "Size"));
    let at = h.label("Choose...");
    h.click(at);
    assert!(h.choose_reference);
    let at = h.label("Remove");
    h.click(at);
    assert!(crate::template::edit::reference(&h.doc).is_none());
    let labels = h.frame(vec![]);
    assert!(labels.iter().any(|(t, _)| t.starts_with("No reference")));
    assert!(labels.iter().any(|(t, _)| t == "Choose..."));
}

#[test]
fn the_reference_goes_back_where_it_was_last_saved() {
    let mut doc = crate::template::edit::new_document(Default::default());
    let mut layer = Layer::new(doc.alloc_id(), "plate.png".into(), "plate.png".into());
    layer.size_px = [600, 400];
    crate::template::edit::set_reference(&mut doc, layer);
    crate::template::edit::reference_mut(&mut doc)
        .unwrap()
        .transform
        .center = [10.0, 20.0];
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.reference_section = true;
    h.state.saved_reference = saved_reference(&h.doc);
    let center = |h: &Harness| {
        crate::template::edit::reference(&h.doc)
            .unwrap()
            .transform
            .center
    };
    // Clicks along the row after the position's unit, where its arrow is, until the
    // reference moves.
    let click_arrow = |h: &mut Harness| {
        let labels = h.frame(vec![]);
        let row = labels.iter().find(|(t, _)| t == "Position").unwrap().1.y;
        let mm = (labels.iter())
            .find(|(t, p)| t == "mm" && (p.y - row).abs() < 4.0)
            .unwrap()
            .1;
        let before = center(h);
        for dx in (12..60).step_by(4) {
            h.click(Pos2::new(mm.x + dx as f32, mm.y + 6.0));
            if center(h) != before {
                return;
            }
        }
    };
    crate::template::edit::reference_mut(&mut h.doc)
        .unwrap()
        .transform
        .center = [55.0, -3.0];
    click_arrow(&mut h);
    assert_eq!(center(&h), [10.0, 20.0]);
    // Another file chosen since: not saved, nothing to go back to.
    let mut other = Layer::new(h.doc.alloc_id(), "other.png".into(), "other.png".into());
    other.size_px = [600, 400];
    crate::template::edit::set_reference(&mut h.doc, other);
    crate::template::edit::reference_mut(&mut h.doc)
        .unwrap()
        .transform
        .center = [70.0, 80.0];
    click_arrow(&mut h);
    assert_eq!(center(&h), [70.0, 80.0]);
}

#[test]
fn the_reference_aligns_with_the_page_edges_and_middle() {
    let mut doc = crate::template::edit::new_document(Default::default());
    let mut layer = Layer::new(doc.alloc_id(), "plate.png".into(), "plate.png".into());
    layer.size_px = [600, 400];
    crate::template::edit::set_reference(&mut doc, layer);
    crate::template::edit::reference_mut(&mut doc)
        .unwrap()
        .transform
        .center = [10.0, 20.0];
    let page = doc.page_mm();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.reference_section = true;
    let labels = h.frame(vec![]);
    let row = labels.iter().find(|(t, _)| t == "Align").unwrap().1;
    let x = labels.iter().find(|(t, _)| t == "x").unwrap().1.x;
    let center = |h: &Harness| {
        crate::template::edit::reference(&h.doc)
            .unwrap()
            .transform
            .center
    };
    // The six buttons of the Align row, under the position's fields: left, middle and
    // right, then top, middle and bottom. 600 × 400 mm, at 1 mm/px.
    let mut seen = Vec::new();
    for dx in (-12..240).step_by(4) {
        let before = center(&h);
        h.click(Pos2::new(x + dx as f32, row.y + 6.0));
        let after = center(&h);
        if after != before {
            seen.push(after);
        }
    }
    let (mid, right) = (page[0] / 2.0, page[0] - 300.0);
    assert_eq!(
        seen,
        vec![
            [300.0, 20.0],
            [mid, 20.0],
            [right, 20.0],
            [right, 200.0],
            [right, page[1] / 2.0],
            [right, page[1] - 200.0],
        ],
        "page {page:?}"
    );
}

#[test]
fn a_shape_selected_elsewhere_is_shown_in_its_closed_element() {
    let entry = crate::template::tests::t16();
    let mut doc = crate::template::edit::open(&entry, entry.config.clone()).unwrap();
    // Every element closed.
    for n in &mut doc.layers {
        if let Node::Group(g) = n {
            g.expanded = false;
        }
    }
    let (element, shape) = doc
        .layers
        .iter()
        .find_map(|n| {
            let g = n.as_group()?;
            Some((g.id, g.children.first()?.id()))
        })
        .unwrap();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.frame(vec![]);
    assert!(!rows(&h.doc).iter().any(|r| r.id == shape));
    // Picked on the canvas: its element opens, and it stays open once the user closes it.
    h.selected = Some(shape);
    h.frame(vec![]);
    assert!(rows(&h.doc).iter().any(|r| r.id == shape));
    if let Some(Node::Group(g)) = h.doc.node_mut(element) {
        g.expanded = false;
    }
    h.frame(vec![]);
    assert!(!rows(&h.doc).iter().any(|r| r.id == shape));
}

#[test]
fn a_template_shape_has_no_3d_tilt_or_distortion() {
    let entry = crate::template::tests::t16();
    let doc = crate::template::edit::open(&entry, entry.config.clone()).unwrap();
    let shape = doc
        .leaves()
        .iter()
        .find(|l| l.layer.shape.is_some())
        .map(|l| l.layer.id)
        .unwrap();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.selected = Some(shape);
    // Its element opens for it: the others folded, so Properties is in sight.
    h.frame(vec![]);
    let open = h.doc.path_of(shape).unwrap()[0];
    for (i, n) in h.doc.layers.iter_mut().enumerate() {
        if let Node::Group(g) = n {
            g.expanded = i == open;
        }
    }
    let labels = h.frame(vec![]);
    let has = |t: &str| labels.iter().any(|(l, _)| l == t);
    assert!(has("Rotation"), "{labels:?}");
    for gone in [
        "3D tilt",
        "Perspective",
        "Reset distortion",
        "Reset 3D tilt",
    ] {
        assert!(!has(gone), "{gone}");
    }
}

#[test]
fn reset_puts_a_template_shape_back_as_last_saved() {
    let entry = crate::template::tests::t16();
    let doc = crate::template::edit::open(&entry, entry.config.clone()).unwrap();
    let shape = doc
        .leaves()
        .iter()
        .find(|l| l.layer.shape.is_some())
        .map(|l| l.layer.id)
        .unwrap();
    let saved = doc.layer(shape).unwrap().clone();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.state.saved_shapes = saved_shapes(&h.doc);
    h.selected = Some(shape);
    h.frame(vec![]);
    let open = h.doc.path_of(shape).unwrap()[0];
    for (i, n) in h.doc.layers.iter_mut().enumerate() {
        if let Node::Group(g) = n {
            g.expanded = i == open;
        }
    }
    // Moved, turned and resized since, and drawn in another color.
    let l = h.doc.layer_mut(shape).unwrap();
    l.shape.as_mut().unwrap().stroke_color = [1, 2, 3, 255];
    l.transform.center[0] += 12.0;
    l.transform.rotation_deg = 30.0;
    l.shape.as_mut().unwrap().size[0] += 5.0;
    let at = h.label("Reset");
    h.click(at);
    let l = h.doc.layer(shape).unwrap();
    assert_eq!(l.transform, saved.transform);
    let mut back = saved.shape.clone().unwrap();
    back.stroke_color = [1, 2, 3, 255];
    assert_eq!(
        l.shape.as_deref(),
        Some(&*back),
        "its geometry back, its look kept"
    );
    // A shape added since has nothing to go back to: the button is grayed out.
    let mut added = l.clone();
    added.id = h.doc.alloc_id();
    added.transform.center[0] += 3.0;
    let new_id = added.id;
    let path = crate::ui::layers::insertion_path(&mut h.doc, Some(shape));
    h.doc.insert(&path, Node::Layer(Box::new(added)));
    h.selected = Some(new_id);
    h.frame(vec![]);
    let before = h.doc.layer(new_id).unwrap().transform;
    let at = h.label("Reset");
    h.click(at);
    assert_eq!(h.doc.layer(new_id).unwrap().transform, before);
}

/// Opens the Outline button's menu (the first of the tool bar): whether it opened.
fn open_outline_menu(h: &mut Harness) -> bool {
    for dy in (4..40).step_by(4) {
        h.click(Pos2::new(TOOL / 2.0, dy as f32));
        if h.frame(vec![]).iter().any(|(t, _)| t == "Ellipse") {
            return true;
        }
    }
    false
}

#[test]
fn the_outline_button_adds_an_outline_of_the_kind_picked() {
    let doc = crate::template::edit::new_document(Default::default());
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    assert!(open_outline_menu(&mut h), "the Outline menu");
    let at = h.label("Ellipse");
    h.click(at);
    assert_eq!(h.added_outline, Some(ShapeKind::Ellipse));
    // Once there is an outline, it is grayed out.
    let (doc, _, _, _) = crate::template::edit::tests::outline_shape_doc();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    assert!(!open_outline_menu(&mut h));
    assert_eq!(h.added_outline, None);
}

/// Opens the Add shape button's menu (the second of the tool bar, after Outline): the
/// texts drawn with it open (its Path... entry, in no other place), if it opened.
fn open_add_shape_menu(h: &mut Harness) -> Option<Vec<String>> {
    // Off its edges: a click near Outline's, the button grayed out, would open Outline's.
    for dx in (TOOL as i32 + 10..TOOL as i32 * 2 - 2).step_by(4) {
        for dy in (4..40).step_by(8) {
            h.click(Pos2::new(dx as f32, dy as f32));
            let texts: Vec<String> = h.frame(vec![]).into_iter().map(|(t, _)| t).collect();
            if texts.iter().any(|t| t == "Path...") {
                return Some(texts);
            }
        }
    }
    None
}

#[test]
fn a_templates_add_shape_menu_offers_closed_kinds_only() {
    let (doc, outline, _, _) = crate::template::edit::tests::outline_shape_doc();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    // Beside the Outline button, whatever is selected (the outline too).
    h.selected = Some(outline);
    let texts = open_add_shape_menu(&mut h).expect("the Add shape menu");
    for kind in ["Rectangle", "Ellipse", "Polygon"] {
        assert!(texts.iter().any(|t| t == kind), "{kind}: {texts:?}");
    }
    for kind in ["Line", "Polyline", "Star"] {
        assert!(!texts.iter().any(|t| t == kind), "{kind}: {texts:?}");
    }
    let at = h.label("Ellipse");
    h.click(at);
    assert_eq!(h.added_shape, Some(ShapeKind::Ellipse));
}

#[test]
fn add_shape_is_grayed_out_until_there_is_an_outline() {
    let mut doc = crate::template::edit::new_document(Default::default());
    let holes = crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Holes);
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.selected = Some(holes);
    assert!(open_add_shape_menu(&mut h).is_none());
    assert_eq!(h.added_shape, None);
}

#[test]
fn a_copy_of_the_outline_is_a_hole() {
    let (mut doc, outline, _, _) = crate::template::edit::tests::outline_shape_doc();
    let mut selected = Some(outline);
    assert!(duplicate(&mut doc, &mut selected));
    let copy = selected.unwrap();
    assert_ne!(copy, outline);
    assert!(crate::template::edit::is_root_hole(&doc, copy));
    assert!(doc.layer(outline).unwrap().element.is_some());
    let mut clipboard = crate::document::clipboard::Clipboard::default();
    let text = clipboard.copy(&doc, Some(outline)).unwrap();
    let mut selected = Some(outline);
    let pasted = clipboard.paste(&mut doc, &mut selected, &text).unwrap();
    // Untagged by the clipboard, a hole once settled at the top of the list (as the app
    // does after a paste).
    assert!(doc.layer(pasted.id).unwrap().element.is_none());
    crate::template::edit::settle(&mut doc, pasted.id);
    assert!(crate::template::edit::is_root_hole(&doc, pasted.id));
    let outlines = doc
        .layers
        .iter()
        .filter(|n| {
            n.element()
                .is_some_and(|t| t.kind == crate::template::ElementKind::Outline)
        })
        .count();
    assert_eq!(outlines, 1);
    // Nor is a copy of an older template's outline group an outline.
    let group = crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Outline);
    let mut selected = Some(group);
    assert!(duplicate(&mut doc, &mut selected));
    assert!(doc.node(selected.unwrap()).unwrap().element().is_none());
    let text = clipboard.copy(&doc, Some(group)).unwrap();
    let mut selected = Some(group);
    let pasted = clipboard.paste(&mut doc, &mut selected, &text).unwrap();
    assert!(doc.node(pasted.id).unwrap().element().is_none());
}

#[test]
fn the_outline_layer_shows_its_kind_and_color() {
    let (doc, outline, _, _) = crate::template::edit::tests::outline_shape_doc();
    let mut h = Harness::new(doc);
    h.state.template_mode = true;
    h.selected = Some(outline);
    // Its row in the list, and its Kind in Properties.
    let labels = h.frame(vec![]);
    let outline = labels.iter().filter(|(t, _)| t == "Trim line").count();
    assert_eq!(outline, 2, "{labels:?}");
}

#[test]
fn delete_and_cut_leave_the_reference() {
    let mut doc = crate::template::edit::new_document(Default::default());
    let mut layer = Layer::new(doc.alloc_id(), "plate.png".into(), "plate.png".into());
    layer.size_px = [600, 400];
    let id = crate::template::edit::set_reference(&mut doc, layer);
    // Should it be selected, Delete and Cut do nothing to it.
    let mut selected = Some(id);
    assert!(!delete(&mut doc, &mut selected));
    let mut clipboard = crate::document::clipboard::Clipboard::default();
    assert!(clipboard.cut(&mut doc, &mut selected).is_none());
    assert!(crate::template::edit::reference(&doc).is_some());
    // Deleting the element next to it doesn't select it.
    crate::template::edit::add_element(&mut doc, crate::template::ElementKind::Holes);
    let outline = doc.layers.iter().map(Node::id).find(|&n| n != id).unwrap();
    let mut selected = Some(outline);
    assert!(delete(&mut doc, &mut selected));
    assert_ne!(selected, Some(id));
    assert!(crate::template::edit::reference(&doc).is_some());
}

#[test]
fn the_references_rotation_field_is_as_wide_whatever_the_angle() {
    let ctx = egui::Context::default();
    // Where the unit after the field starts, and whether the angle fits before it.
    let unit_at = |deg: f32| {
        let mut doc = crate::template::edit::new_document(Default::default());
        let mut layer = Layer::new(doc.alloc_id(), "plate.png".into(), "plate.png".into());
        layer.size_px = [600, 400];
        layer.transform.rotation_deg = deg;
        crate::template::edit::set_reference(&mut doc, layer);
        let state = LayersPanel::default();
        let mut texts = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let grid = egui::Grid::new("reference").num_columns(2);
                reference_section(ui, &mut doc, &state, grid);
            });
            out.textures_delta.clear();
            texts = (out.shapes.iter())
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos.x, t.galley.size().x))
                    }
                    _ => None,
                })
                .collect();
        }
        let unit = texts.iter().find(|(t, ..)| t == "°").unwrap().1;
        let angle = format!("{deg:.1}");
        let (_, x, width) = (texts.iter().find(|(t, ..)| *t == angle))
            .unwrap_or_else(|| panic!("{angle:?} not in {texts:?}"));
        assert!(x + width < unit, "{deg}");
        unit
    };
    let expected = unit_at(1.2);
    for deg in [-9.9, 12.3, 123.4, -179.9] {
        assert_eq!(unit_at(deg), expected, "{deg}");
    }
}

/// Draws the Reference section, with and without a reference, to `REFERENCE_PREVIEW`.
#[test]
#[ignore]
fn reference_section_preview() {
    let Ok(path) = std::env::var("REFERENCE_PREVIEW") else {
        return;
    };
    let mut doc = crate::template::edit::new_document(Default::default());
    // A real image, its size from its file (96 DPI) not the one it has: Reset size on.
    let file = std::env::temp_dir().join(format!("plate-{}.png", std::process::id()));
    image::RgbaImage::new(600, 400).save(&file).unwrap();
    let mut layer = Layer::new(doc.alloc_id(), "plate.png".into(), file.clone());
    layer.size_px = [600, 400];
    layer.transform.scale = [0.5; 2];
    layer.transform.rotation_deg = -179.9;
    layer.data = Some(std::sync::Arc::new(Vec::new()));
    crate::template::edit::set_reference(&mut doc, layer);
    let empty = crate::template::edit::new_document(Default::default());
    let state = LayersPanel::default();
    crate::ui::preview::render(&path, vec2(300.0, 390.0), |ui| {
        let grid = |id: &str| {
            egui::Grid::new(id.to_owned())
                .num_columns(2)
                .spacing([8.0, 4.0])
        };
        ui.push_id("a", |ui| {
            reference_section(ui, &mut doc.clone(), &state, grid("a"))
        });
        ui.add_space(20.0);
        ui.push_id("b", |ui| {
            reference_section(ui, &mut empty.clone(), &state, grid("b"))
        });
    });
    let _ = std::fs::remove_file(&file);
}

#[test]
fn name_field_gives_up_focus_on_a_press_elsewhere() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    let p = h.label("alpha");
    // Double-clicking the name in the list makes it a field, focused.
    h.double_click(p);
    h.frame(vec![]);
    assert!(h.ctx.memory(|m| m.focused().is_some()));
    // Press and drag on empty space below the panel, as when grabbing the canvas.
    let empty = Pos2::new(200.0, 780.0);
    h.drag(empty, empty + vec2(40.0, -20.0));
    assert!(h.ctx.memory(|m| m.focused().is_none()));
    assert!(h.state.renaming.is_none());
    assert_eq!(name_of(&h.doc, 1).as_deref(), Some("alpha"));
}

#[test]
fn arrow_keys_move_the_cursor_in_the_name_field_not_the_focus() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha"), named(2, "beta")]));
    h.selected = Some(2);
    h.state.rename(Some(2));
    h.frame(vec![]);
    h.frame(vec![]);
    let focused = h.ctx.memory(|m| m.focused());
    assert!(focused.is_some());
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    for k in [
        egui::Key::ArrowLeft,
        egui::Key::ArrowRight,
        egui::Key::ArrowUp,
        egui::Key::ArrowDown,
    ] {
        h.frame(vec![key(k)]);
        h.frame(vec![]);
        assert_eq!(h.ctx.memory(|m| m.focused()), focused, "{k:?}");
        assert!(h.state.renaming.is_some(), "{k:?}");
    }
    assert_eq!(name_of(&h.doc, 2).as_deref(), Some("beta"));
}

#[test]
fn new_layers_get_two_random_words_not_used_yet() {
    let mut doc = Document::default();
    for k in 0..40 {
        let name = random_name(&doc);
        let words: Vec<&str> = name.split(' ').collect();
        assert_eq!(words.len(), 2, "{name}");
        assert!(is_random_name(&name), "{name}");
        assert!(tr!("LAYER_NAME_ADJECTIVES").contains(words[0]), "{name}");
        assert!(tr!("LAYER_NAME_NOUNS").contains(words[1]), "{name}");
        assert!(
            !all_names(&doc).contains(&name.as_str()),
            "{name} used already"
        );
        doc.layers.push(named(k + 1, &name));
    }
    assert!(!is_random_name("Punch") && !is_random_name("Swift Punch"));
}

fn named(id: u64, name: &str) -> Node {
    Node::Layer(Box::new(Layer::new(id, name.into(), "x.png".into())))
}

#[test]
fn properties_and_effects_fold_from_their_titles() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.selected = Some(1);
    let shown = |h: &mut Harness, text: &str| h.frame(vec![]).iter().any(|(t, _)| t == text);
    assert!(shown(&mut h, "Opacity") && shown(&mut h, "Effects"));

    let p = h.label("General");
    h.click(p);
    // Let the folding animation finish.
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(!shown(&mut h, "Opacity"), "General folded");
    // The image's own section comes after General, not inside it.
    let res = |h: &mut Harness| {
        h.frame(vec![])
            .iter()
            .any(|(t, _)| t.starts_with("Print resolution"))
    };
    assert!(res(&mut h), "Image still open");
    assert!(
        shown(
            &mut h,
            "Effects change how the image looks without changing its file."
        ),
        "Effects still open"
    );

    let p = h.label("Effects");
    h.click(p);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(!shown(
        &mut h,
        "Effects change how the image looks without changing its file."
    ));
    // The + stays in the header, so effects can be added while folded; that opens it.
    let p = h.add_effect_button();
    h.click(p);
    let p = h.label("Invert");
    h.click(p);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert_eq!(h.doc.layer(1).unwrap().effects.len(), 1);
    assert!(shown(&mut h, "Effects (1)"));
    assert!(h.handle("Invert").x > 0.0, "Effects opened on adding");

    let p = h.label("General");
    h.click(p);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(shown(&mut h, "Opacity"), "General open again");
}

#[test]
fn text_cursor_only_over_what_can_be_edited() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.selected = Some(1);
    for (label, want) in [
        ("Opacity", egui::CursorIcon::Default),
        ("General", egui::CursorIcon::Default),
    ] {
        let p = h.label(label);
        h.pointer(p, None);
        h.frame(vec![]);
        assert_eq!(h.cursor, want, "over {label:?}");
    }
    // The name being typed in the list.
    let p = h.label("alpha") + vec2(40.0, 0.0);
    h.state.rename(Some(1));
    h.frame(vec![]);
    h.pointer(p, None);
    h.frame(vec![]);
    assert_eq!(h.cursor, egui::CursorIcon::Text, "over the name field");
}

#[test]
fn padlock_right_of_the_size_toggles_the_aspect_ratio() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.selected = Some(1);
    let labels = h.frame(vec![]);
    let (_, hpos) = labels
        .iter()
        .find(|(t, _)| t == "h")
        .unwrap_or_else(|| panic!("height field: {labels:?}"));
    // The closed padlock's body: a filled rectangle 18 x 11 units of the icon grid (its
    // edges moved to the pixels' edges, so within a pixel of that), right of the
    // height, on the same line.
    let unit = ICON * (1.0 - 2.0 * crate::ui::icon::MARGIN) / crate::ui::icon::UNITS;
    let body = h
        .fills
        .iter()
        .map(|(r, _)| *r)
        .find(|r| {
            (r.width() - 18.0 * unit).abs() <= 1.0
                && (r.height() - 11.0 * unit).abs() <= 1.0
                && r.left() > hpos.x
                && (r.center().y - hpos.y).abs() < 16.0
        })
        .expect("padlock");
    assert!(!h.state.free_aspect);
    h.click(body.center());
    assert!(h.state.free_aspect, "unlocked");
    h.click(body.center());
    assert!(!h.state.free_aspect, "locked again");
}

#[test]
fn hovered_row_is_highlighted_across_its_width() {
    let mut h = Harness::new(doc_with(vec![named(1, "a"), named(2, "b")]));
    let b = h.label("b");
    h.pointer(Pos2::new(380.0, b.y), None);
    h.frame(vec![]);
    let fill = h.ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
    let rows: Vec<Rect> = h
        .fills
        .iter()
        .filter(|(r, c)| *c == fill && r.left() < 20.0 && r.width() > 300.0)
        .map(|(r, _)| *r)
        .collect();
    assert_eq!(rows.len(), 1, "{:?}", h.fills);
    assert!(rows[0].y_range().contains(b.y));
}

fn group_of(id: u64, name: &str, children: Vec<Node>) -> Node {
    Node::Group(Group {
        id,
        name: name.into(),
        visible: true,
        locked: false,
        opacity: 1.0,
        clip: false,
        blend: crate::document::BlendMode::Normal,
        expanded: true,
        children,
        element: None,
    })
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

fn name_of(doc: &Document, id: u64) -> Option<String> {
    doc.node(id).map(|n| match n {
        Node::Group(g) => g.name.clone(),
        Node::Layer(l) => l.name.clone(),
    })
}

impl Harness {
    fn double_click(&mut self, p: Pos2) {
        self.click(p);
        self.click(p);
    }

    /// Types `text` over the name being edited, then presses `key`.
    fn type_name(&mut self, text: &str, key: egui::Key) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.frame(vec![key_event(key)]);
        self.frame(vec![]);
    }
}

#[test]
fn a_double_click_renames_a_group_or_a_layer_in_it_in_the_list() {
    let doc = doc_with(vec![group_of(10, "group", vec![named(1, "inner")])]);
    let mut h = Harness::new(doc);
    let at = h.label("group");
    h.double_click(at);
    assert_eq!(h.selected, Some(10));
    assert_eq!(h.state.renaming.as_ref().map(|r| r.id), Some(10));
    // The name selected: typing replaces it, Enter keeps it.
    h.frame(vec![]);
    h.type_name("Buttons", egui::Key::Enter);
    assert_eq!(name_of(&h.doc, 10).as_deref(), Some("Buttons"));
    assert!(h.state.renaming.is_none());
    let at = h.label("inner");
    h.time += 1.0;
    h.double_click(at);
    assert_eq!(h.state.renaming.as_ref().map(|r| r.id), Some(1));
    h.frame(vec![]);
    h.type_name("A1", egui::Key::Enter);
    assert_eq!(name_of(&h.doc, 1).as_deref(), Some("A1"));
}

#[test]
fn esc_or_an_empty_name_keeps_the_old_one_and_f2_starts_renaming() {
    let mut h = Harness::new(doc_with(vec![named(1, "a"), named(2, "b")]));
    h.selected = Some(2);
    // F2, as the app's command does.
    h.state.rename(h.selected);
    h.frame(vec![]);
    h.type_name("zzz", egui::Key::Escape);
    assert_eq!(name_of(&h.doc, 2).as_deref(), Some("b"));
    assert!(h.state.renaming.is_none());
    h.state.rename(h.selected);
    h.frame(vec![]);
    h.type_name(" ", egui::Key::Enter);
    assert_eq!(name_of(&h.doc, 2).as_deref(), Some("b"));
}

#[test]
fn renaming_a_row_not_in_the_list_stops_at_once() {
    let mut group = group_of(10, "group", vec![named(1, "inner")]);
    if let Node::Group(g) = &mut group {
        g.expanded = false;
    }
    let mut h = Harness::new(doc_with(vec![group]));
    h.selected = Some(1);
    h.state.rename(h.selected);
    h.frame(vec![]);
    assert!(h.state.renaming.is_none());
}

#[test]
fn clicking_right_of_a_short_name_selects_the_layer() {
    let mut h = Harness::new(doc_with(vec![named(1, "a"), named(2, "b")]));
    let p = h.label("b");
    h.click(Pos2::new(380.0, p.y));
    assert_eq!(h.selected, Some(2));
}

#[test]
fn a_row_selected_in_the_list_is_reported_not_one_selected_elsewhere() {
    let mut h = Harness::new(doc_with(vec![named(1, "a"), named(2, "b")]));
    let p = h.label("b");
    h.click(p);
    assert_eq!(h.picked, vec![2]);
    // Selected on the canvas: nothing to bring into view.
    h.selected = Some(1);
    h.frame(vec![]);
    assert_eq!(h.picked, vec![2]);
}

#[test]
fn selected_row_is_highlighted_across_its_width() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha"), named(2, "beta")]));
    let alpha = h.label("alpha");
    h.click(alpha);
    assert_eq!(h.selected, Some(1));
    let beta = h.label("beta");
    let fill = h.ctx.global_style().visuals.selection.bg_fill;
    let rows: Vec<Rect> = h
        .fills
        .iter()
        .filter(|(r, c)| *c == fill && r.left() < 20.0 && r.width() > 300.0)
        .map(|(r, _)| *r)
        .collect();
    assert_eq!(rows.len(), 1, "one full-row highlight: {:?}", h.fills);
    let row = rows[0];
    // From the eye icon on the left to the name and beyond.
    assert!(
        row.left() < 20.0 && row.y_range().contains(alpha.y),
        "{row:?}"
    );
    assert!(!row.y_range().contains(beta.y), "{row:?}");
}

#[test]
fn panel_click_selects_and_drag_drops_into_group() {
    let mut d = doc_with(vec![named(1, "alpha"), named(2, "beta")]);
    wrap(&mut d, &mut Some(2)); // alpha 100[beta]
    let mut h = Harness::new(d);

    let g = h.label("Group 1");
    h.click(g);
    assert_eq!(h.selected, Some(100), "clicking a group row selects it");

    // Drop alpha onto the middle of the group row.
    let from = h.label("alpha");
    let to = h.label("Group 1");
    h.drag(from, to);
    assert_eq!(shape(&h.doc.layers), "100[2 1]");

    // Drop alpha below beta (lower half of beta's row): bottom of the group.
    let from = h.label("alpha");
    let to = h.label("beta") + vec2(0.0, 7.0);
    h.drag(from, to);
    assert_eq!(shape(&h.doc.layers), "100[1 2]");
}

#[test]
fn a_row_is_clicked_and_dragged_by_its_thumbnail_too() {
    // The middle of the thumbnail (or a group's folder icon) left of a row's name.
    let thumb = |h: &mut Harness, name: &str| {
        let text_left = h.label(name) - vec2(4.0, 0.0);
        text_left - vec2(3.0 + THUMB / 2.0, 0.0)
    };
    let mut d = doc_with(vec![named(1, "alpha"), named(2, "beta")]);
    wrap(&mut d, &mut Some(2)); // alpha 100[beta]
    let mut h = Harness::new(d);
    let p = thumb(&mut h, "alpha");
    h.click(p);
    assert_eq!(
        h.selected,
        Some(1),
        "a click on the thumbnail selects the row"
    );
    // Alpha dropped onto the middle of the group row, from its thumbnail.
    let (from, to) = (thumb(&mut h, "alpha"), h.label("Group 1"));
    h.drag(from, to);
    assert_eq!(shape(&h.doc.layers), "100[2 1]");
    // The group dragged by its folder icon below alpha (the lower half of its row).
    let mut d = doc_with(vec![named(1, "alpha"), named(2, "beta")]);
    wrap(&mut d, &mut Some(2)); // alpha 100[beta]
    let mut h = Harness::new(d);
    assert_eq!(shape(&h.doc.layers), "1 100[2]");
    let (from, to) = (thumb(&mut h, "Group 1"), h.label("alpha") + vec2(0.0, 7.0));
    h.drag(from, to);
    assert_eq!(shape(&h.doc.layers), "100[2] 1");
}

#[test]
fn panel_adds_and_removes_effects() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.selected = Some(1);
    let p = h.add_effect_button();
    h.click(p);
    let p = h.label("Invert");
    h.click(p);
    let effects = |h: &Harness| h.doc.layer(1).unwrap().effects.clone();
    assert_eq!(effects(&h).len(), 1);
    let labels = h.frame(vec![]);
    assert!(
        !labels.iter().any(|(t, _)| t == "Grayscale"),
        "menu closed after picking"
    );
    assert_eq!(effects(&h)[0].effect, "builtin.invert");

    // Parameters get controls built from their specs.
    let p = h.add_effect_button();
    h.click(p);
    let p = h.label("Gaussian blur");
    h.click(p);
    h.label("Radius");
    assert_eq!(effects(&h)[1].effect, "builtin.blur");

    let ids = |h: &Harness| -> Vec<String> { effects(h).into_iter().map(|e| e.effect).collect() };
    // Dragging the name does nothing: only the handle moves effects.
    let from = h.label("Invert");
    let to = h.label("Radius");
    h.drag(from, to);
    assert_eq!(ids(&h), ["builtin.invert", "builtin.blur"]);

    // Shown as layers are, the last applied at the top: the blur, added last, is above.
    assert!(h.handle("Gaussian blur").y < h.handle("Invert").y);
    // Drag Invert's handle into the space just above the list: applied last.
    let from = h.handle("Invert");
    let to = h.handle("Gaussian blur") - vec2(0.0, 14.0);
    h.drag(from, to);
    assert_eq!(ids(&h), ["builtin.blur", "builtin.invert"]);
    assert!(h.handle("Invert").y < h.handle("Gaussian blur").y);
    // And back, onto the lower half of the blur (its Radius row): applied first.
    let from = h.handle("Invert");
    let to = h.label("Radius");
    h.drag(from, to);
    assert_eq!(ids(&h), ["builtin.invert", "builtin.blur"]);

    // Remove from the right-click menu, after confirming; Cancel keeps it.
    let p = h.label("Invert");
    h.secondary_click(p);
    let p = h.label("Remove");
    h.click(p);
    let p = h.label("Cancel");
    assert!(
        h.frame(vec![])
            .iter()
            .any(|(t, _)| t == "Remove the effect Invert?")
    );
    h.click(p);
    assert_eq!(ids(&h), ["builtin.invert", "builtin.blur"]);
    let p = h.label("Invert");
    h.secondary_click(p);
    let p = h.label("Remove");
    h.click(p);
    assert_eq!(
        ids(&h),
        ["builtin.invert", "builtin.blur"],
        "not before confirming"
    );
    let p = h.label("Remove");
    h.click(p);
    // The blur stays.
    assert_eq!(ids(&h), ["builtin.blur"]);
}

#[test]
fn right_click_duplicates_a_layer_with_its_effects() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.doc
        .layer_mut(1)
        .unwrap()
        .effects
        .push(crate::render::effects::EffectInstance::new(
            crate::render::effects::registry()
                .get("builtin.invert")
                .unwrap(),
        ));
    let p = h.label("alpha");
    h.secondary_click(p);
    let p = h.label("Duplicate");
    h.click(p);
    let copy = h
        .doc
        .node(h.selected.unwrap())
        .and_then(Node::as_layer)
        .unwrap();
    assert_eq!(copy.name, "alpha copy");
    assert_eq!(copy.effects, h.doc.layer(1).unwrap().effects);
    assert_ne!(copy.id, 1);
}

#[test]
fn text_layer_shows_its_text_settings() {
    let mut doc = Document::default();
    let mut layer = text::new_layer(1, "Hello", text::BUILTIN_FAMILY.into(), [50.0, 50.0]);
    // Laid out, as the app does before showing the panel.
    let font = skrifa::FontRef::new(epaint_default_fonts::UBUNTU_LIGHT).unwrap();
    layer.size_px = text::layout(layer.text.as_ref().unwrap(), &font).size;
    doc.layers.push(Node::Layer(Box::new(layer)));
    let mut h = Harness::new(doc);
    h.selected = Some(1);
    let labels = h.frame(vec![]);
    for want in ["Font", "Font size", "Letter spacing", "Outline", "General"] {
        assert!(labels.iter().any(|(t, _)| t == want), "no {want:?}");
    }
    assert!(
        !labels
            .iter()
            .any(|(t, _)| t.starts_with("Print resolution")),
        "no DPI for text"
    );
    // The font size field shows the default size.
    assert!(labels.iter().any(|(t, _)| t == "24.0"), "{labels:?}");
    // The text settings are a part of Properties, below the common ones.
    let y = |want: &str| labels.iter().find(|(t, _)| t == want).unwrap().1.y;
    assert!(y("General") < y("Opacity") && y("Opacity") < y("Text"));
    assert!(y("Text") < y("Font"));
}

#[test]
fn panel_eye_toggles_visibility() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    // 1000 DPI: no low resolution mark before the name.
    h.doc.layer_mut(1).unwrap().transform.scale = [0.0254; 2];
    let name = h.label("alpha");
    // The eye sits left of the lock and the thumbnail space.
    let eye = name - vec2(3.0 + THUMB + 3.0 + ICON + 3.0 + ICON / 2.0 + 4.0, 0.0);
    h.click(eye);
    assert!(!h.doc.layer(1).unwrap().visible);
    h.click(eye);
    assert!(h.doc.layer(1).unwrap().visible);
}

#[test]
fn new_group_goes_at_the_root_unless_a_group_is_selected() {
    let mut d = doc_with(vec![layer(1), group_of(50, "g", vec![layer(2)])]);
    // A selected layer, even one in a group, stays where it is.
    for start in [None, Some(1), Some(2)] {
        let mut sel = start;
        assert!(group(&mut d, &mut sel));
        let id = sel.unwrap();
        assert_eq!(
            d.layers.last().map(Node::id),
            Some(id),
            "at the top of the list"
        );
        assert!(d.node(id).unwrap().as_group().unwrap().children.is_empty());
    }
    assert_eq!(shape(&d.layers), "1 50[2] 100[] 101[] 102[]");
    // A collapsed group is opened, so that the new group shows.
    if let Some(Node::Group(g)) = d.node_mut(50) {
        g.expanded = false;
    }
    let mut sel = Some(50);
    assert!(group(&mut d, &mut sel));
    assert_eq!(shape(&d.layers), "1 50[2 103[]] 100[] 101[] 102[]");
    assert!(d.node(50).unwrap().as_group().unwrap().expanded);
    assert_eq!(sel, Some(103));
    assert_eq!(d.node(103).unwrap().as_group().unwrap().name, "Group 5");
}

#[test]
fn group_and_ungroup() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    let mut sel = Some(1);
    wrap(&mut d, &mut sel);
    assert_eq!(shape(&d.layers), "100[1] 2");
    if let Some(Node::Group(g)) = d.node_mut(100) {
        g.opacity = 0.5;
        g.visible = false;
    }
    assert!(ungroup(&mut d, &mut sel));
    assert_eq!(shape(&d.layers), "1 2");
    let l = d.layer(1).unwrap();
    assert_eq!((l.opacity, l.visible), (0.5, false));
}

/// The layer list and Properties with layers clipped to a text layer, to look at:
/// `CLIP_PANEL_PREVIEW=out.png cargo test clip_panel_preview -- --ignored`.
#[test]
#[ignore]
fn clip_panel_preview() {
    let Ok(path) = std::env::var("CLIP_PANEL_PREVIEW") else {
        return;
    };
    let t = text::new_layer(2, "Title", text::BUILTIN_FAMILY.into(), [50.0, 50.0]);
    let mut a = layer(3);
    *a.clip_mut() = true;
    let mut b = layer(4);
    *b.clip_mut() = true;
    let doc = std::cell::RefCell::new(doc_with(vec![layer(1), Node::Layer(Box::new(t)), a, b]));
    let state = std::cell::RefCell::new(LayersPanel::default());
    crate::ui::preview::render(&path, vec2(320.0, 560.0), |ui| {
        let (mut doc, mut state) = (doc.borrow_mut(), state.borrow_mut());
        let mut sel = Some(3);
        show(ui, &mut doc, &mut sel, &mut state);
        ui.separator();
        properties_panel(
            ui,
            &mut doc,
            sel,
            &mut state,
            None,
            &FontLibrary::builtin_only(),
        );
    });
}

#[test]
fn flipping_a_group_mirrors_it_as_a_whole() {
    // Two 10 x 10 mm squares side by side, the right one turned and tilted: the
    // group covers [0, 30] x [0, 10] mm.
    let square = |id: u64, x: f32| {
        let mut l = Layer::new(id, format!("l{id}"), "x.png".into());
        l.size_px = [10, 10];
        l.transform.center = [x, 5.0];
        l
    };
    let mut b = square(2, 25.0);
    b.transform.rotation_deg = 20.0;
    b.transform.tilt_y_deg = 15.0;
    let mut d = doc_with(vec![Node::Group(Group {
        id: 10,
        name: "g".into(),
        visible: true,
        locked: false,
        opacity: 1.0,
        clip: false,
        blend: crate::document::BlendMode::Normal,
        expanded: true,
        children: vec![
            Node::Layer(Box::new(square(1, 5.0))),
            Node::Layer(Box::new(b)),
        ],
        element: None,
    })]);
    let mirrored = |p: P2, mid: f32| [2.0 * mid - p[0], p[1]];
    let before: Vec<[P2; 4]> = [1, 2].map(|id| d.layer(id).unwrap().corners()).into();
    let (lo, hi) = layers_bounds(&d, &[1, 2]).unwrap();
    let mid = (lo[0] + hi[0]) / 2.0;
    assert!(flip_group(&mut d, 10, true));
    for (k, id) in [1, 2].into_iter().enumerate() {
        let after = d.layer(id).unwrap().corners();
        // The mirror image of each corner is one of the corners now.
        for p in before[k] {
            let m = mirrored(p, mid);
            assert!(
                after
                    .iter()
                    .any(|q| (q[0] - m[0]).abs() < 1e-3 && (q[1] - m[1]).abs() < 1e-3),
                "layer {id}: {m:?} in {after:?}"
            );
        }
    }
    let t = &d.layer(2).unwrap().transform;
    assert!(t.flip_x && t.rotation_deg == -20.0 && t.tilt_y_deg == 15.0);
    // Twice gives it back.
    assert!(flip_group(&mut d, 10, true));
    assert_eq!(d.layer(2).unwrap().corners(), before[1]);
}

#[test]
fn rotating_a_group_turns_it_as_a_whole() {
    let square = |id: u64, x: f32| {
        let mut l = Layer::new(id, format!("l{id}"), "x.png".into());
        l.size_px = [10, 10];
        l.transform.center = [x, 5.0];
        l
    };
    let mut b = square(2, 25.0);
    b.transform.rotation_deg = 20.0;
    b.transform.flip_x = true;
    let mut d = doc_with(vec![Node::Group(Group {
        id: 10,
        name: "g".into(),
        visible: true,
        locked: false,
        opacity: 1.0,
        clip: false,
        blend: crate::document::BlendMode::Normal,
        expanded: true,
        children: vec![
            Node::Layer(Box::new(square(1, 5.0))),
            Node::Layer(Box::new(b)),
        ],
        element: None,
    })]);
    let mid = group_middle(&d, 10).unwrap();
    // A quarter turn clockwise with y down: (x, y) -> (-y, x) around the middle.
    let turned = |p: P2| [mid[0] - (p[1] - mid[1]), mid[1] + (p[0] - mid[0])];
    let before: Vec<[P2; 4]> = [1, 2].map(|id| d.layer(id).unwrap().corners()).into();
    assert!(rotate_group(&mut d, 10, 90.0));
    for (k, id) in [1, 2].into_iter().enumerate() {
        let after = d.layer(id).unwrap().corners();
        for (p, q) in before[k].iter().zip(after) {
            let t = turned(*p);
            assert!(
                (q[0] - t[0]).abs() < 1e-3 && (q[1] - t[1]).abs() < 1e-3,
                "layer {id}: {t:?} vs {q:?}"
            );
        }
    }
    assert_eq!(d.layer(2).unwrap().transform.rotation_deg, 110.0);
    assert!(!rotate_group(&mut d, 10, 360.0), "a full turn does nothing");
}

#[test]
fn reset_tilt_clears_only_the_tilt() {
    let mut l = Layer::new(1, "l1".into(), "x.png".into());
    l.transform.tilt_x_deg = 20.0;
    l.transform.tilt_y_deg = -10.0;
    l.transform.perspective = 0.9;
    l.transform.rotation_deg = 30.0;
    let mut h = Harness::new(doc_with(vec![Node::Layer(Box::new(l))]));
    h.selected = Some(1);
    h.frame(vec![]);
    let button = h.label("Reset 3D tilt");
    h.click(button);
    let t = &h.doc.layer(1).unwrap().transform;
    assert_eq!((t.tilt_x_deg, t.tilt_y_deg), (0.0, 0.0));
    assert_eq!(t.perspective, crate::document::DEFAULT_PERSPECTIVE);
    assert_eq!(t.rotation_deg, 30.0, "the rotation stays");
}

/// A group's Properties, to look at them:
/// `GROUP_PANEL_PREVIEW=out.png cargo test group_panel_preview -- --ignored`.
#[test]
#[ignore]
fn group_panel_preview() {
    let Ok(path) = std::env::var("GROUP_PANEL_PREVIEW") else {
        return;
    };
    let doc = std::cell::RefCell::new(doc_with(vec![layer(1), layer(2)]));
    let state = std::cell::RefCell::new(LayersPanel {
        group_turn_deg: 12.5,
        ..Default::default()
    });
    {
        let mut sel = Some(2);
        wrap(&mut doc.borrow_mut(), &mut sel);
    }
    crate::ui::preview::render(&path, vec2(320.0, 300.0), |ui| {
        let (mut doc, mut state) = (doc.borrow_mut(), state.borrow_mut());
        properties_panel(
            ui,
            &mut doc,
            Some(100),
            &mut state,
            None,
            &FontLibrary::builtin_only(),
        );
    });
}

#[test]
fn clip_toggles_only_with_a_layer_below() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    // The bottom layer has nothing below to clip to.
    assert!(!toggle_clip(&mut d, Some(1)));
    assert!(!d.node(1).unwrap().clip());
    assert!(toggle_clip(&mut d, Some(2)));
    assert!(d.node(2).unwrap().clip());
    assert!(toggle_clip(&mut d, Some(2)));
    assert!(!d.node(2).unwrap().clip());
    // Moved to the bottom while clipped, it can still be turned off.
    *d.node_mut(1).unwrap().clip_mut() = true;
    assert!(toggle_clip(&mut d, Some(1)));
    assert!(!d.node(1).unwrap().clip());
}

#[test]
fn ungrouping_keeps_clipping_to_the_layer_below() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    *d.node_mut(2).unwrap().clip_mut() = true;
    let mut sel = Some(2);
    wrap(&mut d, &mut sel);
    assert_eq!(shape(&d.layers), "1 100[2]");
    assert!(d.node(100).unwrap().clip(), "the group is clipped");
    assert!(!d.node(2).unwrap().clip(), "its layer no longer is");
    assert!(ungroup(&mut d, &mut sel));
    assert!(d.node(2).unwrap().clip(), "clipped again once ungrouped");
}

#[test]
fn steps_enter_and_leave_groups() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    wrap(&mut d, &mut Some(2)); // 1 100[2]
    assert!(move_step(&mut d, 1, true));
    assert_eq!(shape(&d.layers), "100[1 2]");
    assert!(move_step(&mut d, 1, true));
    assert_eq!(shape(&d.layers), "100[2 1]");
    assert!(move_step(&mut d, 1, true));
    assert_eq!(shape(&d.layers), "100[2] 1");
    assert!(!can_step(&d, 1, true));
    assert!(move_step(&mut d, 1, false));
    assert_eq!(shape(&d.layers), "100[2 1]");
}

#[test]
fn drag_and_drop_moves() {
    let mut d = doc_with(vec![layer(1), layer(2), layer(3)]);
    wrap(&mut d, &mut Some(3)); // 1 2 100[3]
    assert!(drop_node(&mut d, 1, DropTarget::Into(100)));
    assert_eq!(shape(&d.layers), "2 100[3 1]");
    assert!(drop_node(&mut d, 2, DropTarget::Above(3)));
    assert_eq!(shape(&d.layers), "100[3 2 1]");
    assert!(drop_node(&mut d, 1, DropTarget::Below(100)));
    assert_eq!(shape(&d.layers), "1 100[3 2]");
    // A group cannot go inside itself.
    let mut sel = Some(100);
    wrap(&mut d, &mut sel); // 1 101[100[3 2]]
    assert!(!drop_node(&mut d, 101, DropTarget::Into(100)));
    assert_eq!(shape(&d.layers), "1 101[100[3 2]]");
}

#[test]
fn copies_are_numbered_after_the_original() {
    let named = |name: &str| {
        let mut n = layer(9);
        *name_mut(&mut n) = name.into();
        n
    };
    let mut d = doc_with(vec![named("star")]);
    let add = |d: &mut Document, name: &str| {
        let mut n = named(name);
        name_copy(d, &mut n);
        let name = name_mut(&mut n).clone();
        d.layers.push(n);
        name
    };
    assert_eq!(add(&mut d, "star"), "star copy");
    assert_eq!(add(&mut d, "star"), "star copy (2)");
    assert_eq!(add(&mut d, "star copy"), "star copy (3)");
    assert_eq!(add(&mut d, "star copy (2)"), "star copy (4)");
    assert_eq!(add(&mut d, "moon"), "moon", "an unused name stays");
    assert_eq!(add(&mut d, "moon"), "moon copy");
    assert_eq!(copy_base("(2)"), "(2)");
    assert_eq!(copy_base("a copy (x)"), "a copy (x)");
}

#[test]
fn duplicate_group_gets_fresh_ids_and_delete_selects_neighbor() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    let mut sel = Some(2);
    wrap(&mut d, &mut sel); // 1 100[2]
    assert!(duplicate(&mut d, &mut sel));
    assert_eq!(shape(&d.layers), "1 100[2] 101[102]");
    assert_eq!(sel, Some(101));
    assert!(delete(&mut d, &mut sel));
    assert_eq!(sel, Some(100));
    let mut sel = Some(2);
    delete(&mut d, &mut sel);
    assert_eq!(sel, Some(100), "falls back to the parent group");
}

#[test]
fn a_duplicate_loses_its_position_links_even_in_a_group() {
    use crate::document::variables::Field;
    let mut l = Layer::new(2, "l2".into(), "x.png".into());
    l.bindings.insert(Field::X, "menu_buttons_1_x".into());
    l.bindings.insert(Field::Y, "menu_buttons_1_y".into());
    l.bindings.insert(Field::Height, "button".into());
    let mut d = doc_with(vec![Node::Layer(Box::new(l))]);
    let mut sel = Some(2);
    wrap(&mut d, &mut sel); // 100[2]
    assert!(duplicate(&mut d, &mut sel)); // 100[2] 101[102]
    let fields = |d: &Document, id| -> Vec<Field> {
        d.layer(id).unwrap().bindings.keys().copied().collect()
    };
    assert_eq!(fields(&d, 102), [Field::Height]);
    assert_eq!(fields(&d, 2).len(), 3, "the original keeps them");
}

#[test]
fn align_uses_drawn_bounds_and_moves_groups_as_a_block() {
    let sized = |id: u64, center: P2| {
        let mut l = crate::document::Layer::new(id, format!("l{id}"), "x.png".into());
        l.size_px = [20, 10];
        l.transform.center = center;
        Node::Layer(Box::new(l))
    };
    let page = ([0.0, 0.0], [297.0, 210.0]);
    let mut d = doc_with(vec![sized(1, [50.0, 50.0])]);
    assert!(align(&mut d, Some(1), Align::Left, page));
    assert_eq!(d.layer(1).unwrap().transform.center, [10.0, 50.0]);
    assert!(align(&mut d, Some(1), Align::Bottom, page));
    assert_eq!(d.layer(1).unwrap().transform.center, [10.0, 205.0]);
    assert!(align(&mut d, Some(1), Align::CenterX, page));
    assert!(align(&mut d, Some(1), Align::CenterY, page));
    assert_eq!(d.layer(1).unwrap().transform.center, [148.5, 105.0]);
    assert!(
        !align(&mut d, Some(1), Align::CenterY, page),
        "already there"
    );

    // Rotated a quarter turn, the 20 x 10 image is 10 wide on the page.
    d.layer_mut(1).unwrap().transform.rotation_deg = 90.0;
    assert!(align(&mut d, Some(1), Align::Right, page));
    assert!((d.layer(1).unwrap().transform.center[0] - 292.0).abs() < 1e-3);

    // A group keeps its members' spacing.
    let mut d = doc_with(vec![sized(1, [50.0, 50.0]), sized(2, [100.0, 80.0])]);
    wrap(&mut d, &mut Some(1));
    let g = d.layers.iter().find_map(|n| n.as_group()).unwrap().id;
    // Group holds layer 1 only; put 2 in as well.
    drop_node(&mut d, 2, DropTarget::Into(g));
    assert!(align(&mut d, Some(g), Align::Top, page));
    assert_eq!(d.layer(1).unwrap().transform.center, [50.0, 5.0]);
    assert_eq!(d.layer(2).unwrap().transform.center, [100.0, 35.0]);
    assert!(align(&mut d, Some(g), Align::Right, page));
    assert_eq!(d.layer(1).unwrap().transform.center, [237.0, 5.0]);
    assert_eq!(d.layer(2).unwrap().transform.center, [287.0, 35.0]);

    // Locked layers stay put.
    d.layer_mut(1).unwrap().locked = true;
    assert!(!align(&mut d, Some(1), Align::Left, page));
}

#[test]
fn nudge_moves_unlocked_group_members() {
    let mut d = doc_with(vec![layer(1), layer(2)]);
    wrap(&mut d, &mut Some(1));
    drop_node(&mut d, 2, DropTarget::Into(100));
    d.layer_mut(2).unwrap().locked = true;
    assert!(nudge(&mut d, Some(100), [1.0, 0.0]));
    assert_eq!(d.layer(1).unwrap().transform.center, [1.0, 0.0]);
    assert_eq!(d.layer(2).unwrap().transform.center, [0.0, 0.0]);
    if let Some(Node::Group(g)) = d.node_mut(100) {
        g.locked = true;
    }
    assert!(!nudge(&mut d, Some(1), [1.0, 0.0]));
}

#[test]
fn step_selection_follows_the_rows() {
    let mut d = doc_with(vec![layer(1), layer(2), layer(3)]);
    wrap(&mut d, &mut Some(2));
    drop_node(&mut d, 1, DropTarget::Into(100));
    // Rows, top first: 3, the group, 2, 1.
    let mut sel = None;
    assert!(step_selection(&d, &mut sel, true));
    assert_eq!(sel, Some(3));
    let order: Vec<_> = (0..3)
        .map(|_| {
            step_selection(&d, &mut sel, true);
            sel.unwrap()
        })
        .collect();
    assert_eq!(
        order,
        rows(&d).iter().skip(1).map(|r| r.id).collect::<Vec<_>>()
    );
    assert!(!step_selection(&d, &mut sel, true), "stays on the last row");
    assert!(step_selection(&d, &mut sel, false));
    assert_eq!(sel, Some(rows(&d)[2].id));
}

#[test]
fn linked_axes_of_layer_and_group() {
    use crate::document::variables::Field;
    let mut d = doc_with(vec![layer(1), layer(2)]);
    wrap(&mut d, &mut Some(1));
    drop_node(&mut d, 2, DropTarget::Into(100));
    assert_eq!(linked_axes(&d, Some(100)), [false, false]);
    d.layer_mut(2)
        .unwrap()
        .bindings
        .insert(Field::Y, "p_y".into());
    assert_eq!(linked_axes(&d, Some(1)), [false, false]);
    assert_eq!(linked_axes(&d, Some(2)), [false, true]);
    assert_eq!(linked_axes(&d, Some(100)), [false, true]);
    assert_eq!(linked_axes(&d, None), [false, false]);
}

#[test]
fn shape_menu_and_properties() {
    let mut h = Harness::new(doc_with(vec![layer(1)]));
    // The Shape button is the third in the toolbar, at the top of the panel, above
    // the layer list.
    let labels = h.frame(vec![]);
    assert!(!labels.iter().any(|(t, _)| t == "Star"), "menu closed");
    let first_layer = labels
        .iter()
        .find(|(t, _)| t == "l1")
        .map(|(_, p)| p.y)
        .expect("the layer is listed");
    let mut found = None;
    for y in (2..first_layer as i32).step_by(4) {
        let p = Pos2::new(2.0 * (TOOL + 2.0) + TOOL / 2.0, y as f32);
        h.click(p);
        if h.frame(vec![]).iter().any(|(t, _)| t == "Star") {
            found = Some(p);
            break;
        }
    }
    assert!(found.is_some(), "a toolbar button opens the shape menu");
    let star = h.label("Star");
    h.click(star);
    assert_eq!(h.added_shape, Some(ShapeKind::Star));
    // Last in the menu, paths come from SVG files.
    h.added_shape = None;
    h.click(found.unwrap());
    let path = h.label("Path...");
    h.click(path);
    assert_eq!(h.added_shape, Some(ShapeKind::Path));

    // A shape layer's Properties: its kind (shown, not changed), fill and stroke.
    let l = shape::new_layer(2, ShapeKind::Rectangle, [50.0, 50.0]);
    let mut h = Harness::new(doc_with(vec![Node::Layer(Box::new(l))]));
    h.selected = Some(2);
    let labels = h.frame(vec![]);
    for want in [
        "Shape",
        "Kind",
        "Corner radius",
        "Fill",
        "Stroke",
        "Dashes",
        "Joins",
    ] {
        assert!(labels.iter().any(|(t, _)| t == want), "{want}");
    }
    let kind = labels
        .iter()
        .filter(|(t, _)| t == "Rectangle")
        .map(|(_, p)| *p)
        .next_back()
        .expect("kind shown");
    h.click(kind + vec2(4.0, 6.0));
    assert!(
        !h.frame(vec![]).iter().any(|(t, _)| t == "Ellipse"),
        "no list of kinds"
    );
    let shape = h.doc.layer(2).unwrap().shape.as_ref().unwrap();
    assert_eq!(shape.kind, ShapeKind::Rectangle);

    // A polyline's points are edited on the canvas, turned on here too.
    let l = shape::new_layer(3, ShapeKind::Polyline, [50.0, 50.0]);
    let mut h = Harness::new(doc_with(vec![Node::Layer(Box::new(l))]));
    h.selected = Some(3);
    let button = h.label("Edit points");
    h.click(button);
    assert_eq!(h.state.edit_points, Some(3));
    h.click(button);
    assert_eq!(h.state.edit_points, None);
}

#[test]
fn text_path_in_properties() {
    let t = text::new_layer(1, "Hello", text::BUILTIN_FAMILY.into(), [50.0, 50.0]);
    let ring = shape::new_layer(2, ShapeKind::Ellipse, [50.0, 50.0]);
    let mut h = Harness::new(doc_with(vec![
        Node::Layer(Box::new(ring)),
        Node::Layer(Box::new(t)),
    ]));
    h.selected = Some(1);
    let labels = h.frame(vec![]);
    assert!(labels.iter().any(|(t, _)| t == "Path"));
    assert!(
        !labels.iter().any(|(t, _)| t == "Radius"),
        "straight: nothing more"
    );
    let straight = h.label("Straight");
    h.click(straight);
    let circle = h.label("Circle");
    h.click(circle);
    let labels = h.frame(vec![]);
    for want in ["Radius", "Position", "Other side", "Baseline shift"] {
        assert!(labels.iter().any(|(t, _)| t == want), "{want}");
    }
    let p = &h.doc.layer(1).unwrap().text.as_ref().unwrap().path;
    assert_eq!(p.kind, PathKind::Circle);
    assert!(p.radius >= 1.0);
    // Following a shape picks the first one.
    let circle = h.label("Circle");
    h.click(circle);
    let shape_kind = h.label("Shape layer");
    h.click(shape_kind);
    let p = &h.doc.layer(1).unwrap().text.as_ref().unwrap().path;
    assert_eq!((p.kind, p.shape), (PathKind::Shape, 2));
    assert!(h.frame(vec![]).iter().any(|(t, _)| t == "Follows"));
}

/// Draws the layer list with a layer linked to a variable gone, and a folded group
/// holding another, to the PNG named by `LAYER_LIST_PREVIEW`.
#[test]
#[ignore]
fn layer_list_preview() {
    let Ok(path) = std::env::var("LAYER_LIST_PREVIEW") else {
        return;
    };
    let mut fine = Layer::new(1, "Logo".into(), "".into());
    fine.size_px = [10, 10];
    let mut gone = Layer::new(2, "Button text".into(), "".into());
    gone.size_px = [10, 10];
    gone.bindings.insert(Field::X, "margin".into());
    let mut inner = gone.clone();
    inner.id = 3;
    inner.name = "Label".into();
    let doc = std::cell::RefCell::new(Document {
        layers: vec![
            Node::Group(crate::document::Group {
                id: 4,
                name: "Folded group".into(),
                visible: true,
                locked: false,
                opacity: 1.0,
                clip: false,
                blend: crate::document::BlendMode::Normal,
                expanded: false,
                children: vec![Node::Layer(Box::new(inner))],
                element: None,
            }),
            Node::Layer(Box::new(gone)),
            Node::Layer(Box::new(fine)),
        ],
        ..Default::default()
    });
    let state = std::cell::RefCell::new(LayersPanel::default());
    crate::ui::preview::render(&path, vec2(260.0, 330.0), |ui| {
        let mut selected = None;
        show(
            ui,
            &mut doc.borrow_mut(),
            &mut selected,
            &mut state.borrow_mut(),
        );
    });
}

/// The brush kinds' menu, as below the canvas tool bar's brush button, the
/// calligraphy brush picked, to look at their icons:
/// `BRUSH_MENU_PREVIEW=out.png cargo test brush_menu_preview -- --ignored`.
#[test]
#[ignore]
fn brush_menu_preview() {
    let Ok(path) = std::env::var("BRUSH_MENU_PREVIEW") else {
        return;
    };
    crate::ui::preview::render(&path, egui::vec2(220.0, 170.0), |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for kind in crate::document::paint::BrushKind::ALL {
            let on = kind == crate::document::paint::BrushKind::Calligraphy;
            let labels = crate::document::paint::BrushKind::ALL.map(|k| translate(k.name_key()));
            icon_entry(
                ui,
                Tool::Brush(kind),
                translate(kind.name_key()),
                &labels,
                on,
            );
        }
    });
}

#[test]
fn position_size_rotation_and_tilt_fields_line_up_in_columns() {
    let mut h = Harness::new(doc_with(vec![named(1, "alpha")]));
    h.selected = Some(1);
    let labels = h.frame(vec![]);
    let row_of = |name: &str| labels.iter().find(|(t, _)| t == name).expect(name).1.y;
    // The fields' fx buttons, left to right, on the row of `name`.
    let fx = |name: &str| -> Vec<f32> {
        let y = row_of(name);
        let mut xs: Vec<f32> = labels
            .iter()
            .filter(|(t, p)| t == "fx" && (p.y - y).abs() < 6.0)
            .map(|(_, p)| p.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        xs
    };
    let position = fx("Position");
    assert_eq!(position.len(), 2);
    for row in ["Size", "3D tilt"] {
        assert_eq!(fx(row), position, "{row}");
    }
    // Rotation, one field: in the first column.
    assert_eq!(fx("Rotation"), position[..1], "Rotation");
}

#[test]
fn new_layers_go_into_a_group_only_when_the_group_is_selected() {
    let mut d = doc_with(vec![
        layer(1),
        Node::Group(Group {
            id: 10,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: false,
            children: vec![layer(2), layer(3)],
            element: None,
        }),
        layer(4),
    ]);
    // The group selected: at its top.
    assert_eq!(insertion_path(&mut d, Some(10)), [1, 2]);
    // A layer in the group: above the group, at the top level.
    assert_eq!(insertion_path(&mut d, Some(2)), [2]);
    // A top-level layer: just above it.
    assert_eq!(insertion_path(&mut d, Some(1)), [1]);
    // Nothing selected: at the top of the stack.
    assert_eq!(insertion_path(&mut d, None), [3]);
}

#[test]
fn a_wide_row_spans_the_grid_from_its_label_column_indented() {
    let ctx = egui::Context::default();
    let (mut label_x, mut wide) = (0.0, egui::Rect::NOTHING);
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        super::properties::prop_grid(ui, "wide").show(ui, |ui| {
            label_x = ui.label("Label").rect.left();
            ui.label("value");
            ui.end_row();
            wide = super::properties::wide_row(ui, |ui| ui.label("settings").rect);
            ui.label("Next");
            ui.end_row();
        });
    });
    out.textures_delta.clear();
    assert_eq!(wide.left(), label_x + crate::ui::tokens::INDENT);
}

/// Draws the Add element icon to `ADD_ELEMENT_PREVIEW`.
#[test]
#[ignore]
fn add_element_icon_preview() {
    let Ok(path) = std::env::var("ADD_ELEMENT_PREVIEW") else {
        return;
    };
    crate::ui::preview::render(&path, vec2(60.0, 40.0), |ui| {
        tool_icon(ui, Tool::AddElement, true, "");
    });
}

#[test]
fn ctrl_up_and_down_step_a_mm_field_by_a_tenth() {
    let ctx = egui::Context::default();
    let mut v = 10.0f32;
    // A frame of the field given `keys` (Ctrl held when `ctrl`), the focus asked for
    // when `focus`.
    let frame = |v: &mut f32, keys: &[egui::Key], ctrl: bool, focus: bool| {
        let modifiers = if ctrl {
            egui::Modifiers::COMMAND
        } else {
            egui::Modifiers::NONE
        };
        let input = egui::RawInput {
            events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(keys.iter().map(|&key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }))
                .collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let r = mm_field(ui, |ui, fine| {
                ui.add(mm_value(DragValue::new(v), f32::NEG_INFINITY, fine))
            });
            if focus {
                r.request_focus();
            }
        });
        out.textures_delta.clear();
    };
    frame(&mut v, &[], false, true);
    frame(&mut v, &[], false, false);
    frame(&mut v, &[egui::Key::ArrowUp], true, false);
    frame(&mut v, &[], false, false);
    assert!((v - 10.1).abs() < 1e-4, "{v}");
    frame(
        &mut v,
        &[egui::Key::ArrowDown, egui::Key::ArrowDown],
        true,
        false,
    );
    frame(&mut v, &[], false, false);
    assert!((v - 9.9).abs() < 1e-4, "{v}");
    // Without Ctrl: 0.5 mm.
    frame(&mut v, &[egui::Key::ArrowUp], false, false);
    frame(&mut v, &[], false, false);
    assert!((v - 10.4).abs() < 1e-4, "{v}");
}

#[test]
fn add_shape_holes_group_then_detect_and_import_shapes_are_in_the_toolbar() {
    for (source, detects) in [
        ("plate.png", true),
        ("plate.svg", true),
        ("plate.dxf", true),
        ("broken.png", false),
    ] {
        let mut doc = crate::template::edit::new_document(Default::default());
        let mut layer = Layer::new(doc.alloc_id(), source.into(), source.into());
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(Vec::new()));
        // A reference whose file is missing: nothing to detect shapes on.
        layer.broken = source.starts_with("broken");
        crate::template::edit::set_reference(&mut doc, layer);
        let mut h = Harness::new(doc);
        h.state.template_mode = true;
        h.frame(vec![]);
        // Outline, Add shape (grayed out: no outline yet), Holes group, a separator,
        // then Detect shapes, then Import shapes, in the toolbar at the top.
        let button = |i: f32| Pos2::new(i * (TOOL + 2.0) + TOOL / 2.0, 0.0);
        let mut found = None;
        'scan: for x in (button(3.0).x as i32..button(6.0).x as i32).step_by(2) {
            for y in (2..60).step_by(4) {
                h.click(Pos2::new(x as f32, y as f32));
                if h.import_shapes {
                    found = Some((x as f32, y as f32));
                    break 'scan;
                }
            }
        }
        let (x, y) = found.expect("Import shapes in the toolbar");
        // Past the separator: its left edge further than the fifth button's would be
        // without it.
        assert!(x > 4.0 * (TOOL + 2.0), "{x}");
        h.detect_shapes = false;
        h.click(Pos2::new(x - (TOOL + 2.0), y));
        assert_eq!(h.detect_shapes, detects, "{source}");
        h.click(Pos2::new(button(1.0).x, y));
        assert_eq!(h.added_shape, None, "{source}");
        assert!(!h.added_holes_group, "{source}");
        h.click(Pos2::new(button(2.0).x, y));
        assert!(h.added_holes_group, "{source}");
    }
}

/// A shape layer of `kind` resized to `size` mm.
fn shape_node(id: u64, kind: ShapeKind, size: [f32; 2]) -> Node {
    let mut l = shape::new_layer(id, kind, [10.0, 20.0]);
    shape::set_geometry_size(&mut l, size);
    Node::Layer(Box::new(l))
}

fn geometry_size(h: &Harness) -> [f32; 2] {
    let l = h.doc.layer(1).unwrap();
    l.shape.as_ref().unwrap().geometry_size()
}

#[test]
fn a_circle_shows_its_size_as_one_diameter_while_its_aspect_is_locked() {
    let mut h = Harness::new(doc_with(vec![shape_node(1, ShapeKind::Ellipse, [30.0; 2])]));
    h.selected = Some(1);
    let has = |h: &mut Harness, text: &str| h.frame(vec![]).iter().any(|(t, _)| t == text);
    assert!(has(&mut h, "30.0"), "its diameter");
    assert!(!has(&mut h, "w") && !has(&mut h, "h"), "no w and h fields");

    // Typed in, it sets both sides, about the center.
    let at = h.label("30.0");
    h.click(at);
    h.frame(vec![egui::Event::Text("12".into())]);
    h.frame(vec![key_event(egui::Key::Enter)]);
    h.frame(vec![]);
    assert_eq!(geometry_size(&h), [12.0, 12.0]);

    // Unlocking the aspect shows w and h again.
    h.state.free_aspect = true;
    assert!(has(&mut h, "w") && has(&mut h, "h"), "unlocked");
}

#[test]
fn only_a_round_ellipse_shows_a_diameter() {
    for (kind, size) in [
        (ShapeKind::Ellipse, [30.0, 20.0]),
        (ShapeKind::Rectangle, [30.0, 30.0]),
        (ShapeKind::RegularPolygon, [30.0, 30.0]),
    ] {
        let mut h = Harness::new(doc_with(vec![shape_node(1, kind, size)]));
        h.selected = Some(1);
        let labels = h.frame(vec![]);
        assert!(
            labels.iter().any(|(t, _)| t == "w") && labels.iter().any(|(t, _)| t == "h"),
            "{kind:?} {size:?}"
        );
    }
}

#[test]
fn a_circle_whose_sides_are_linked_apart_keeps_w_and_h() {
    use crate::document::variables::Field;
    let mut node = shape_node(1, ShapeKind::Ellipse, [30.0; 2]);
    if let Node::Layer(l) = &mut node {
        l.bindings.insert(Field::Width, "10 + 20".into());
        l.bindings.insert(Field::Height, "15 * 2".into());
    }
    let mut h = Harness::new(doc_with(vec![node]));
    h.selected = Some(1);
    let labels = h.frame(vec![]);
    assert!(labels.iter().any(|(t, _)| t == "w") && labels.iter().any(|(t, _)| t == "h"));
}

#[test]
fn a_circles_diameter_is_linked_as_its_width_the_height_following() {
    use crate::document::variables::Field;
    let mut node = shape_node(1, ShapeKind::Ellipse, [30.0; 2]);
    if let Node::Layer(l) = &mut node {
        l.bindings.insert(Field::Width, "5 + 5".into());
    }
    let mut h = Harness::new(doc_with(vec![node]));
    h.selected = Some(1);
    h.frame(vec![]);
    let b = &h.doc.layer(1).unwrap().bindings;
    assert_eq!(b.get(&Field::Height).map(String::as_str), Some("5 + 5"));
}
