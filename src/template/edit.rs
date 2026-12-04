//! The template editor's document: a template opened as groups of shape layers, one
//! group per element, and saved back as its `template.svg` (one group per element) and
//! `template.json`. It is shown
//! centered on the page its `template.json` asks for, as a project shows it; its settings
//! are kept in the document (`Document::edited_template`).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::document::shape::{self, DashStyle, Shape, ShapeKind};
use crate::document::variables::Field;
use crate::document::{Document, Group, Layer, Node, Orientation, P2, PageSize};
use crate::i18n::{tr, translate};
use crate::template::geom::{self, Frame, Made};
use crate::template::svg::{self as template_svg, SVG_FILE};
use crate::template::{
    self, CONFIG_FILE, ElementConfig, ElementKind, ElementTag, TemplateConfig, TemplateEntry,
};

/// Room around the template on the editor's page, in mm.
const MARGIN_MM: f64 = 20.0;
/// The page of a new template: A3 landscape.
const NEW_PAGE_MM: P2 = [420.0, 297.0];
/// Width of the lines shapes are drawn with in the editor, in mm (the compared source's
/// too).
pub const LINE_WIDTH_MM: f32 = 0.05;

/// What the editor's document holds of the template besides its shapes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditedTemplate {
    /// Its `template.json` settings, written with its elements.
    pub config: TemplateConfig,
    /// The size of its frame in mm, as opened: the shapes are placed on the page from
    /// that frame (its top-left corner at 0, y down) as `Document::template_affine` says.
    pub size_mm: P2,
    /// The id each shape layer has in the template's SVG, by layer id: kept from save to
    /// save, as project layers link their position to it (see `save`).
    #[serde(default)]
    pub shape_ids: std::collections::BTreeMap<u64, String>,
    /// The id of the reference layer: the image at the bottom of the list the shapes are
    /// drawn over (see `template::reference`).
    #[serde(default)]
    pub reference: Option<u64>,
}

/// What `save` wrote: the template's settings, and the id of each shape in its SVG, by
/// layer id, which the editor keeps for the next save.
pub struct Saved {
    pub config: TemplateConfig,
    pub shape_ids: std::collections::BTreeMap<u64, String>,
}

/// The template's settings in the editor's document.
pub fn config(doc: &Document) -> Option<&TemplateConfig> {
    doc.edited_template.as_deref().map(|e| &e.config)
}

/// Where the top-left corner of the template's frame is on the page: the template is
/// centered on it.
fn frame_origin(doc: &Document) -> P2 {
    match &doc.edited_template {
        Some(e) => doc.template_affine(e.size_mm).apply([0.0, 0.0]),
        None => [0.0, 0.0],
    }
}

/// Moves every layer by `d` mm.
fn move_layers(doc: &mut Document, d: P2) {
    doc.for_each_layer_mut(|l| {
        let c = &mut l.transform.center;
        *c = [c[0] + d[0], c[1] + d[1]];
    });
}

/// Sets the page the template's settings ask for (what they leave out: a page around the
/// template, as wide as it is) and moves the shapes, then in the template's frame, onto
/// its middle.
fn place(doc: &mut Document) {
    let Some(edited) = doc.edited_template.clone() else {
        return;
    };
    let size = edited.size_mm;
    set_page(
        doc,
        [
            size[0] + 2.0 * MARGIN_MM as f32,
            size[1] + 2.0 * MARGIN_MM as f32,
        ]
        .map(|v| v.max(50.0)),
    );
    if let Some(Ok(setup)) = edited.config.page.as_ref().map(|p| p.setup()) {
        if let Some(p) = setup.size {
            doc.page = p;
        }
        if let Some(mm) = setup.custom_mm {
            doc.custom_page_mm = mm;
        }
        if let Some(o) = setup.orientation {
            doc.orientation = o;
        }
    }
    move_layers(doc, frame_origin(doc));
}

/// Changes the template's settings; a new page moves the shapes with the template, kept
/// in its middle.
pub fn set_config(doc: &mut Document, config: TemplateConfig) {
    let [x, y] = frame_origin(doc);
    move_layers(doc, [-x, -y]);
    if let Some(e) = &mut doc.edited_template {
        e.config = config;
    }
    place(doc);
    // Linked positions move with the shapes.
    let [nx, ny] = frame_origin(doc);
    crate::document::variables::shift_positions(doc, [nx - x, ny - y]);
}

/// A group standing for an element of `kind`, named `name`.
fn element_group(doc: &mut Document, kind: ElementKind, name: String, color: [u8; 3]) -> Group {
    Group {
        id: doc.alloc_id(),
        name,
        visible: true,
        locked: false,
        opacity: 1.0,
        clip: false,
        blend: crate::document::BlendMode::Normal,
        expanded: true,
        children: Vec::new(),
        element: Some(ElementTag { kind, color }),
    }
}

/// Sets the page to a custom size of `size` mm, as wide as it says.
fn set_page(doc: &mut Document, size: P2) {
    doc.page = PageSize::Custom;
    doc.custom_page_mm = [size[0].min(size[1]), size[0].max(size[1])];
    doc.orientation = if size[0] >= size[1] {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };
}

/// A new template's document, of settings `config`: an empty outline element, on an A3
/// page unless they say otherwise.
pub fn new_document(config: TemplateConfig) -> Document {
    let mut doc = Document::default();
    let margin = 2.0 * MARGIN_MM as f32;
    doc.edited_template = Some(Box::new(EditedTemplate {
        config,
        size_mm: [NEW_PAGE_MM[0] - margin, NEW_PAGE_MM[1] - margin],
        shape_ids: Default::default(),
        reference: None,
    }));
    place(&mut doc);
    let kind = ElementKind::Outline;
    let g = element_group(
        &mut doc,
        kind,
        translate(kind.label()).to_owned(),
        kind.default_color(),
    );
    doc.layers.push(Node::Group(g));
    doc
}

/// A shape layer for what the editor made of a DXF item.
fn made_layer(doc: &mut Document, made: Made) -> Layer {
    let id = doc.alloc_id();
    match made {
        Made::Circle { center, diameter } => {
            let mut s = Shape::new(ShapeKind::Ellipse);
            s.size = [diameter, diameter];
            let name = tr!("TEMPLATE_CIRCLE_NAME", d = format!("{diameter:.1}"));
            shape::new_shape_layer(id, name, s, center)
        }
        Made::Rect {
            center,
            size,
            rotation,
            radius,
        } => {
            let mut s = Shape::new(ShapeKind::Rectangle);
            s.size = size;
            s.corner_radius = radius;
            let name = translate(ShapeKind::Rectangle.name_key()).to_owned();
            let mut layer = shape::new_shape_layer(id, name, s, center);
            layer.transform.rotation_deg = rotation;
            layer
        }
        Made::Path { shape, at } => {
            let name = translate(ShapeKind::Path.name_key()).to_owned();
            shape::new_shape_layer(id, name, *shape, at)
        }
    }
}

/// A template opened for editing, with settings `config` (its own, or renamed for a
/// copy): one group per element, in `template.json` order from the top of the layer list,
/// holding its circles, rectangles and paths, on its page.
pub fn open(entry: &TemplateEntry, config: TemplateConfig) -> Result<Document, String> {
    let units = match &entry.config.units {
        Some(u) => Some(template::units_override(u).ok_or_else(|| {
            tr!(
                "TEMPLATE_UNKNOWN_UNITS",
                u = u,
                path = entry.config_path().display()
            )
        })?),
        None => None,
    };
    // Each item with the id of its SVG shape, which its linked fields are listed by.
    let mut read = Vec::new();
    for src in &entry.sources {
        let items = if src.is_svg() {
            template_svg::read_with_ids(&src.path, src.group.as_deref())?
        } else {
            geom::read(&src.path, units)?
                .into_iter()
                .map(|i| (None, i))
                .collect()
        };
        read.push((src, items));
    }
    // Shapes of the SVG in no element: shown apart, to be moved into one or deleted.
    // (A template whose SVG is its single element has none.)
    let mut orphans = Vec::new();
    let svg = entry.sources.iter().find(|s| s.is_svg());
    if let Some(svg) = svg
        && entry
            .sources
            .iter()
            .all(|s| !s.is_svg() || s.group.is_some())
    {
        let ids: Vec<&str> = entry
            .sources
            .iter()
            .filter_map(|s| s.group.as_deref())
            .collect();
        orphans = template_svg::read_orphans(&svg.path, &ids)?;
    }
    // The frame is the elements' alone, as `template::load` makes it.
    let bounds = geom::items_bounds(read.iter().flat_map(|(_, i)| i.iter().map(|(_, i)| i)))
        .or_else(|| geom::items_bounds(&orphans))
        .unwrap_or(([0.0; 2], [100.0, 100.0]));
    // In the template's frame first, as `template::load` makes it.
    let frame = Frame::for_bounds(bounds, 0.0);
    let mut doc = Document::default();
    let mut shape_ids = std::collections::BTreeMap::new();
    let size = [
        (bounds.1[0] - bounds.0[0]) as f32,
        (bounds.1[1] - bounds.0[1]) as f32,
    ];
    // The first element at the top of the list: the last in the stack.
    for (src, items) in read.into_iter().rev() {
        let color = src.color.unwrap_or_else(|| src.kind.default_color());
        let mut g = element_group(&mut doc, src.kind, translate(&src.name).to_owned(), color);
        for (id, item) in &items {
            if let Some(made) = geom::make(item, frame) {
                let mut layer = made_layer(&mut doc, made);
                if let Some(b) = id.as_ref().and_then(|id| config.bindings.get(id)) {
                    layer.bindings = b.clone();
                }
                if let Some(id) = id {
                    shape_ids.insert(layer.id, id.clone());
                }
                g.children.push(Node::Layer(Box::new(layer)));
            }
        }
        doc.layers.push(Node::Group(g));
    }
    // At the top of the list, in sight.
    for item in &orphans {
        if let Some(made) = geom::make(item, frame) {
            let layer = made_layer(&mut doc, made);
            doc.layers.push(Node::Layer(Box::new(layer)));
        }
    }
    // The reference, at the bottom of the list. A file that can't be read leaves a
    // crossed-out frame of its size.
    let mut reference = None;
    if let Some(r) = &config.reference {
        let id = doc.alloc_id();
        let path = entry.folder.join(&r.file);
        let mut l = crate::template::reference::layer(id, &path).unwrap_or_else(|_| {
            let mut l = Layer::new(id, tr!("REFERENCE_LAYER_NAME", file = r.file), path);
            l.broken = true;
            l
        });
        if l.broken {
            l.size_px = [1, 1];
        }
        let [w, h] = l.size_px.map(|v| v as f32);
        l.transform.scale = [r.size[0] / w, r.size[1] / h];
        l.transform.center = r.center;
        l.transform.rotation_deg = r.rotation;
        l.opacity = r.opacity;
        l.visible = r.visible;
        doc.layers.insert(0, Node::Layer(Box::new(l)));
        reference = Some(id);
    }
    // The variables and links live in the document while it is edited.
    let mut config = config;
    doc.variables = std::mem::take(&mut config.variables);
    config.bindings.clear();
    let saved_origin = config.bindings_origin.take();
    let guides = std::mem::take(&mut config.guides);
    doc.edited_template = Some(Box::new(EditedTemplate {
        config,
        size_mm: size,
        shape_ids,
        reference,
    }));
    place(&mut doc);
    // Where the SVG's top-left corner is on the page (its own (0, 0) is (-lo x, hi y) in
    // the frame).
    let [fx, fy] = frame_origin(&doc);
    let now = [fx - bounds.0[0] as f32, fy + bounds.1[1] as f32];
    // Linked positions are page positions as they were saved: moved by as much as that
    // corner is now elsewhere on the page.
    if let Some([ox, oy]) = saved_origin {
        crate::document::variables::shift_positions(&mut doc, [now[0] - ox, now[1] - oy]);
    }
    // The guides, from that corner.
    doc.guides = (guides.into_iter())
        .map(|g| crate::document::Guide {
            at: g.at + if g.vertical { now[0] } else { now[1] },
            ..g
        })
        .collect();
    sync(&mut doc);
    // Laid out as the canvas lays them out, with their lines' width: the document opened
    // is the one saved, not changed by the first frame.
    doc.for_each_layer_mut(|l| {
        if l.shape.is_some() {
            shape::layout(l, true);
        }
    });
    Ok(doc)
}

/// The shape layers of a node, in stack order.
fn layers_of<'a>(node: &'a Node, out: &mut Vec<&'a Layer>) {
    match node {
        Node::Layer(l) => out.push(l),
        Node::Group(g) => g.children.iter().for_each(|c| layers_of(c, out)),
    }
}

/// An SVG group id for an element named `name`, not among `taken`: lower case letters,
/// digits and dashes, from a letter.
fn group_id(name: &str, taken: &[String]) -> String {
    let slug: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = match slug.chars().next() {
        None => "element".to_owned(),
        Some(c) if c.is_ascii_alphabetic() => slug,
        Some(_) => format!("element-{slug}"),
    };
    let free = |n: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    if free(&base) {
        return base;
    }
    (2..)
        .map(|i| format!("{base}-{i}"))
        .find(|n| free(n))
        .expect("some number is free")
}

/// Writes the document into the template folder `folder`: `template.svg`, a group per
/// element (in mm, in the template's frame), and `template.json`, its settings. The DXF
/// files the old `template.json` listed (an older template's) are deleted. Returns the new
/// settings.
pub fn save(doc: &Document, folder: &Path) -> Result<Saved, String> {
    let config = config(doc).cloned().unwrap_or_default();
    let config = &config;
    match config.version.as_deref().map(str::trim) {
        None | Some("") => return Err(tr!("TEMPLATE_VERSION_REQUIRED").to_owned()),
        Some(v) if !template::is_valid_version(v) => {
            return Err(tr!("TEMPLATE_VERSION_INVALID", version = v));
        }
        Some(_) => {}
    }
    let variables = doc.variables.clone();
    let mut doc = doc.clone();
    let [x, y] = frame_origin(&doc);
    move_layers(&mut doc, [-x, -y]);
    let doc = &doc;
    // Every layer must be a shape in an element.
    let mut stray = Vec::new();
    let mut elements: Vec<(&Group, Vec<&Layer>)> = Vec::new();
    for node in doc.layers.iter().rev() {
        if is_reference(doc, node.id()) {
            continue;
        }
        let mut layers = Vec::new();
        layers_of(node, &mut layers);
        match node {
            Node::Group(g) if g.element.is_some() => {
                stray.extend(
                    layers
                        .iter()
                        .filter(|l| l.shape.is_none())
                        .map(|l| l.name.clone()),
                );
                elements.push((g, layers));
            }
            _ => stray.extend(layers.iter().map(|l| l.name.clone())),
        }
    }
    if !stray.is_empty() {
        return Err(tr!("TEMPLATE_STRAY_LAYERS", names = stray.join(", ")));
    }
    let has_lines = elements
        .iter()
        .any(|(_, layers)| layers.iter().any(|l| l.shape.is_some()));
    if !has_lines {
        return Err(tr!("TEMPLATE_HAS_NO_LINES").to_owned());
    }
    std::fs::create_dir_all(folder)
        .map_err(|e| tr!("CANNOT_WRITE_FILE", path = folder.display(), e = e))?;
    let mut configs = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    let mut drawn = Vec::new();
    let mut bindings = std::collections::BTreeMap::new();
    // Every shape drawn in one piece has an id, which the template's links are listed by
    // and project layers link their position to: the one it had, kept from save to save,
    // or a new one. One drawn in several pieces (a path of several outlines) can't be
    // told apart from them once read again: it has none, and loses its links.
    let known = doc
        .edited_template
        .as_ref()
        .map(|e| e.shape_ids.clone())
        .unwrap_or_default();
    let one_piece = |l: &Layer| geom::layer_items(l).len() == 1;
    let mut shape_ids = std::collections::BTreeMap::new();
    let mut used = std::collections::HashSet::new();
    for l in elements.iter().flat_map(|(_, layers)| layers) {
        if one_piece(l)
            && let Some(id) = known.get(&l.id)
            && used.insert(id.clone())
        {
            shape_ids.insert(l.id, id.clone());
        }
    }
    for (g, layers) in elements {
        let Some(tag) = g.element else { continue };
        let id = group_id(&g.name, &ids);
        ids.push(id.clone());
        let [r, gr, b] = tag.color;
        configs.push(ElementConfig {
            kind: tag.kind,
            id: Some(id.clone()),
            dxf: None,
            name: Some(g.name.clone()),
            color: Some(format!("#{r:02x}{gr:02x}{b:02x}")),
        });
        let mut items = Vec::new();
        let mut item_ids = Vec::new();
        for l in &layers {
            let mine = geom::layer_items(l);
            let shape_id = (mine.len() == 1).then(|| {
                shape_ids
                    .entry(l.id)
                    .or_insert_with(|| {
                        let new = (1..)
                            .map(|n| format!("{id}-{n}"))
                            .find(|c| !used.contains(c))
                            .expect("some number is free");
                        used.insert(new.clone());
                        new
                    })
                    .clone()
            });
            if let Some(shape_id) = &shape_id
                && !l.bindings.is_empty()
            {
                bindings.insert(shape_id.clone(), l.bindings.clone());
            }
            item_ids.extend(std::iter::repeat_n(shape_id, mine.len()));
            items.extend(mine);
        }
        drawn.push((g, tag, items, item_ids));
    }
    // Where the SVG's top-left corner (that of all its items) is on the page.
    let origin = geom::items_bounds(drawn.iter().flat_map(|(_, _, i, _)| i))
        .map(|(lo, hi)| [x + lo[0] as f32, y - hi[1] as f32]);
    let svg: Vec<template_svg::Element> = drawn
        .into_iter()
        .zip(&ids)
        .map(|((g, tag, items, shape_ids), id)| template_svg::Element {
            id,
            name: &g.name,
            color: tag.color,
            items,
            ids: shape_ids,
        })
        .collect();
    template_svg::write(&folder.join(SVG_FILE), &svg)?;
    let mut new = config.clone();
    // The SVG is in mm.
    new.units = None;
    new.dxf = None;
    new.elements = configs;
    new.variables = variables;
    new.bindings_origin = (!bindings.is_empty()).then_some(origin).flatten();
    new.bindings = bindings;
    // The shapes' top-left corner in the frame: the frame's own once opened again.
    let corner = origin.map_or([0.0; 2], |[ox, oy]| [ox - x, oy - y]);
    new.reference = save_reference(doc, config.reference.as_ref(), folder, corner)?;
    // The guides, from the SVG's top-left corner: they stay where they are on the
    // template when it opens elsewhere on its page.
    new.guides = match origin {
        Some([ox, oy]) => (doc.guides.iter())
            .map(|g| crate::document::Guide {
                at: g.at - if g.vertical { ox } else { oy },
                ..*g
            })
            .collect(),
        None => Vec::new(),
    };
    let json = serde_json::to_string_pretty(&new).map_err(|e| e.to_string())?;
    let path = folder.join(CONFIG_FILE);
    std::fs::write(&path, json + "\n")
        .map_err(|e| tr!("CANNOT_WRITE_FILE", path = path.display(), e = e))?;
    // The DXF files of an older template, now in the SVG, and a reference replaced or
    // removed; only plain names in the folder.
    let old_reference = config
        .reference
        .as_ref()
        .map(|r| r.file.clone())
        .filter(|f| new.reference.as_ref().is_none_or(|r| r.file != *f));
    let old = config
        .elements
        .iter()
        .filter_map(|e| e.dxf.clone())
        .chain(config.dxf.clone())
        .chain(old_reference);
    for f in old {
        let p = Path::new(&f);
        if p.components().count() == 1 {
            let _ = std::fs::remove_file(folder.join(p));
        }
    }
    // The variables, links and guides stay in the document.
    new.variables.clear();
    new.guides.clear();
    new.bindings.clear();
    new.bindings_origin = None;
    Ok(Saved {
        config: new,
        shape_ids,
    })
}

/// Line color of the shapes in no element: an error, shown in red.
pub const ORPHAN_COLOR: [u8; 3] = [220, 40, 40];

/// Gives a layer the look of a template shape: lines of `color`, no fill, no paint, no
/// effects. Returns true if something changed.
fn give_look(l: &mut Layer, [r, g, b]: [u8; 3]) -> bool {
    let mut changed = false;
    if !l.effects.is_empty() || l.opacity != 1.0 {
        l.effects.clear();
        l.opacity = 1.0;
        changed = true;
    }
    let Some(s) = l.shape.as_deref_mut() else {
        return changed;
    };
    let color = [r, g, b, 255];
    let look = (
        s.fill,
        s.stroke,
        s.stroke_color,
        s.stroke_width,
        s.dash,
        s.fill_gradient.is_some() || s.stroke_gradient.is_some(),
        s.strokes.is_empty(),
    );
    let want = (
        false,
        true,
        color,
        LINE_WIDTH_MM,
        DashStyle::Solid,
        false,
        true,
    );
    if look != want {
        s.fill = false;
        s.stroke = true;
        s.stroke_color = color;
        s.stroke_width = LINE_WIDTH_MM;
        s.dash = DashStyle::Solid;
        s.fill_gradient = None;
        s.stroke_gradient = None;
        s.strokes.clear();
        changed = true;
    }
    changed
}

/// Gives the element shapes the look of their element: lines of its color, no fill, no
/// paint, no effects; shapes in no element get red lines. Returns true if something
/// changed.
pub fn sync(doc: &mut Document) -> bool {
    let mut changed = false;
    let reference = reference_id(doc);
    for node in &mut doc.layers {
        if Some(node.id()) == reference {
            continue;
        }
        let color = match node {
            Node::Group(g) => g.element.map_or(ORPHAN_COLOR, |t| t.color),
            Node::Layer(_) => ORPHAN_COLOR,
        };
        node.for_each_layer_mut(&mut |l| changed |= give_look(l, color));
    }
    changed
}

/// Whether node `id` is a shape in no element of the template being edited: at the top
/// of the layer list without being an element.
pub fn is_orphan(doc: &Document, id: u64) -> bool {
    doc.edited_template.is_some()
        && !is_reference(doc, id)
        && doc
            .layers
            .iter()
            .any(|n| n.id() == id && n.as_group().is_none_or(|g| g.element.is_none()))
}

/// Whether node `id` may sit in the list at `parent` (the path of its group, empty for
/// the top of the list): an element only at the top, anything else only inside an
/// element. Shapes thus move from an element to another, never out of them.
pub fn fits_in(doc: &Document, id: u64, parent: &[usize]) -> bool {
    let is_element = doc
        .node(id)
        .and_then(Node::as_group)
        .is_some_and(|g| g.element.is_some());
    match parent.first() {
        None => is_element,
        Some(&i) => {
            !is_element
                && doc
                    .layers
                    .get(i)
                    .and_then(Node::as_group)
                    .is_some_and(|g| g.element.is_some())
        }
    }
}

/// The id of the reference layer, when there is one: at the bottom of the list.
fn reference_id(doc: &Document) -> Option<u64> {
    let id = doc.edited_template.as_ref()?.reference?;
    (doc.layers.first()?.id() == id).then_some(id)
}

/// The template's reference layer.
pub fn reference(doc: &Document) -> Option<&Layer> {
    doc.layer(reference_id(doc)?)
}

/// The template's reference layer, to change.
pub fn reference_mut(doc: &mut Document) -> Option<&mut Layer> {
    let id = reference_id(doc)?;
    doc.layer_mut(id)
}

/// Whether node `id` is the template's reference.
pub fn is_reference(doc: &Document, id: u64) -> bool {
    reference_id(doc) == Some(id)
}

/// Makes `layer` the template's reference, in place of the one it had: at the bottom of
/// the list, centered on the template. Returns its id.
pub fn set_reference(doc: &mut Document, mut layer: Layer) -> u64 {
    if let Some(id) = reference_id(doc) {
        doc.remove(id);
    }
    let size = doc.edited_template.as_ref().map_or([0.0; 2], |e| e.size_mm);
    let [x, y] = frame_origin(doc);
    layer.transform.center = [x + size[0] / 2.0, y + size[1] / 2.0];
    let id = layer.id;
    doc.layers.insert(0, Node::Layer(Box::new(layer)));
    if let Some(e) = &mut doc.edited_template {
        e.reference = Some(id);
    }
    id
}

/// Copies the reference's file into the template's folder, as `reference.<extension>`,
/// and says where it lies: from `corner`, the top-left corner of the saved shapes, which
/// is the frame's when the template opens again (`doc` is in the frame it is edited in,
/// which may be larger). A reference whose file couldn't be read stays as it was
/// (`old`).
fn save_reference(
    doc: &Document,
    old: Option<&template::ReferenceConfig>,
    folder: &Path,
    corner: P2,
) -> Result<Option<template::ReferenceConfig>, String> {
    let Some(l) = reference_id(doc).and_then(|id| doc.layer(id)) else {
        return Ok(None);
    };
    if l.broken {
        return Ok(old.cloned());
    }
    let ext = l
        .source
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let file = format!("reference.{ext}");
    let to = folder.join(&file);
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same(&l.source, &to) {
        std::fs::copy(&l.source, &to)
            .map_err(|e| tr!("CANNOT_WRITE_FILE", path = to.display(), e = e))?;
    }
    let [x, y] = l.transform.center;
    Ok(Some(template::ReferenceConfig {
        file,
        center: [x - corner[0], y - corner[1]],
        size: l.size_mm(),
        rotation: l.transform.rotation_deg,
        opacity: l.opacity,
        visible: l.visible,
    }))
}

/// Points the reference layer at its copy in the template folder `folder`, which [save]
/// wrote and `config` (what it saved) names: read from there from now on (by **Detect
/// shapes** on a drawing), as when the template is opened again, whatever becomes of the
/// file it was chosen from.
pub fn use_saved_reference(doc: &mut Document, folder: &Path, config: &TemplateConfig) {
    if let Some(r) = &config.reference
        && let Some(l) = reference_mut(doc)
        && !l.broken
    {
        l.source = folder.join(&r.file);
    }
}

/// Adds an element of `kind` at the top of the layer list, named after its kind, and
/// returns its id.
pub fn add_element(doc: &mut Document, kind: ElementKind) -> u64 {
    let g = element_group(
        doc,
        kind,
        translate(kind.label()).to_owned(),
        kind.default_color(),
    );
    let id = g.id;
    doc.layers.push(Node::Group(g));
    id
}

/// Line colors of the hole elements made by **Detect shapes**, in turn.
const DETECTED_COLORS: [[u8; 3]; 6] = [
    [0, 170, 255],
    [255, 140, 0],
    [0, 150, 70],
    [130, 80, 255],
    [200, 160, 0],
    [0, 0, 0],
];

/// A shape layer for a shape found on the reference.
fn placed_layer(doc: &mut Document, placed: &template::detect::Placed) -> Layer {
    use template::detect::Placed;
    match *placed {
        Placed::Polygon {
            ref points,
            ref handles,
        } => {
            let center = placed.center();
            let mut s = Shape::new(ShapeKind::Polygon);
            s.points = points
                .iter()
                .map(|p| [p[0] - center[0], p[1] - center[1]])
                .collect();
            s.handles.clone_from(handles);
            let name = translate(ShapeKind::Polygon.name_key()).to_owned();
            shape::new_shape_layer(doc.alloc_id(), name, s, center)
        }
        Placed::Ellipse { center, size, .. } if placed.is_circle() => made_layer(
            doc,
            Made::Circle {
                center,
                diameter: size[0],
            },
        ),
        Placed::Ellipse {
            center,
            size,
            rotation,
        } => {
            let mut s = Shape::new(ShapeKind::Ellipse);
            s.size = size;
            let name = translate(ShapeKind::Ellipse.name_key()).to_owned();
            let mut layer = shape::new_shape_layer(doc.alloc_id(), name, s, center);
            layer.transform.rotation_deg = rotation;
            layer
        }
        Placed::Rect {
            center,
            size,
            rotation,
            radius,
        } => made_layer(
            doc,
            Made::Rect {
                center,
                size,
                rotation,
                radius,
            },
        ),
    }
}

/// What [add_detected] added.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Added {
    /// Shapes added, the outline's included.
    pub shapes: usize,
    /// Hole elements added.
    pub elements: usize,
    /// The outline found was left out: the outline element already has shapes.
    pub outline_kept: bool,
    /// Regions found that no shape fits closely, left out.
    pub unrecognized: usize,
    /// Paths of an imported file left out (see [template::detect::Shapes::ignored]).
    pub ignored: usize,
    /// Length variables made for the sizes of the shapes added.
    pub variables: usize,
}

/// A name for variables made by **Detect shapes**: `pattern`, its `{shape}` (if it has
/// one) filled with `shape`. In English whatever the app's language, so that they read the
/// same, and are known again, in every language.
fn variable_name(pattern: &str, shape: &str) -> String {
    crate::i18n::fill(pattern, &[("shape", &shape)])
}

/// The sizes of detected shape `placed` that variables are made for: the fields each one
/// links and its value. A circle's diameter (its width and height), an ellipse's or a
/// rectangle's width and height, and a rounded rectangle's corner radius.
fn sizes(placed: &template::detect::Placed, shape: &str) -> Vec<(Vec<Field>, String, f32)> {
    use template::detect::Placed;
    let diameter = || variable_name("{shape}_diameter", shape);
    let width = || variable_name("{shape}_width", shape);
    let height = || variable_name("{shape}_height", shape);
    let radius = || variable_name("{shape}_radius", shape);
    match *placed {
        Placed::Ellipse { size, .. } if placed.is_circle() => {
            vec![(vec![Field::Width, Field::Height], diameter(), size[0])]
        }
        Placed::Ellipse { size, .. } => vec![
            (vec![Field::Width], width(), size[0]),
            (vec![Field::Height], height(), size[1]),
        ],
        Placed::Polygon { .. } => Vec::new(),
        Placed::Rect {
            size, radius: r, ..
        } => {
            let mut out = vec![
                (vec![Field::Width], width(), size[0]),
                (vec![Field::Height], height(), size[1]),
            ];
            if r > 0.0 {
                out.push((vec![Field::CornerRadius], radius(), r));
            }
            out
        }
    }
}

/// Makes length variables for the sizes of detected shapes `placed` (one of a group
/// stands for them all) and links `layers`, made from them, to them. Their names start
/// with `shape(n)`, for the first `n` from 1 that no variable's name starts with (then
/// `_`). Returns how many were made.
fn link_sizes(
    doc: &mut Document,
    layers: &mut [Layer],
    placed: &template::detect::Placed,
    shape: impl Fn(usize) -> String,
) -> usize {
    use crate::document::variables::{Value, Variable};
    let taken = doc.all_variables();
    let free = |prefix: &str| {
        let start = format!("{prefix}_");
        taken.iter().all(|v| !v.name.starts_with(&start))
    };
    let prefix = (1..)
        .map(&shape)
        .find(|p| free(p))
        .expect("some number is free");
    let mut sizes = sizes(placed, &prefix);
    // A translation without `{shape}` in it could still give a name in use.
    sizes.retain(|(_, name, _)| taken.iter().all(|v| v.name != *name));
    for (fields, name, value) in &sizes {
        doc.variables.push(Variable {
            name: name.clone(),
            value: Value::Length(*value),
            formula: None,
        });
        for layer in layers.iter_mut() {
            for &f in fields {
                layer.bindings.insert(f, name.clone());
            }
        }
    }
    sizes.len()
}

/// What **Detect shapes** does with the shapes the template already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectMode {
    /// Keeps them: the shapes found are added to them.
    Add,
    /// Removes them first: the outline elements are emptied, the holes elements removed.
    Replace,
}

/// The template's polygons (closed polygons and paths) that a rounded rectangle follows
/// closely (see [template::detect::rounded_rect_of]), as choices between the polygon and
/// the rectangle, each with its layer's id; top to bottom in the layer list.
pub fn polygon_choices(doc: &Document) -> Vec<(u64, template::detect::Choice)> {
    use template::detect::{Choice, Placed};
    let mut out = Vec::new();
    for g in doc.layers.iter().filter_map(Node::as_group) {
        let Some(element) = g.element else {
            continue;
        };
        for l in g.children.iter().filter_map(|n| match n {
            Node::Layer(l) => Some(l),
            _ => None,
        }) {
            let polygon = l
                .shape
                .as_deref()
                .is_some_and(|s| matches!(s.kind, ShapeKind::Polygon | ShapeKind::Path));
            let contours = shape::page_contours(l);
            let [(points, true)] = contours.as_slice() else {
                continue;
            };
            if !polygon {
                continue;
            }
            if let Some(mut rect) = template::detect::rounded_rect_of(points) {
                // A square with fully rounded corners is a circle, whichever way it turns.
                if let Placed::Rect {
                    center,
                    size,
                    radius,
                    ..
                } = rect
                    && (size[0] - size[1]).abs() <= 0.03 * size[0].max(size[1])
                    && radius >= 0.45 * size[0].min(size[1])
                {
                    let d = ((size[0] + size[1]) / 2.0 * 10.0).round() / 10.0;
                    rect = Placed::Ellipse {
                        center,
                        size: [d, d],
                        rotation: 0.0,
                    };
                }
                out.push((
                    l.id,
                    Choice {
                        outline: element.kind == ElementKind::Outline,
                        options: vec![
                            Placed::Polygon {
                                points: points.clone(),
                                handles: Vec::new(),
                            },
                            rect,
                        ],
                    },
                ));
            }
        }
    }
    out
}

/// Makes layer `id`'s shape `placed` (a rounded rectangle offered for a polygon by
/// [polygon_choices]), in its place: its id, name, colors and lines kept. Whether it was
/// there.
pub fn reshape(doc: &mut Document, id: u64, placed: &template::detect::Placed) -> bool {
    let Some(old) = doc.layer(id).cloned() else {
        return false;
    };
    let mut new = placed_layer(doc, placed);
    let (Some(mut shape), Some(made)) = (old.shape.clone(), new.shape.take()) else {
        return false;
    };
    shape.kind = made.kind;
    shape.size = made.size;
    shape.corner_radius = made.corner_radius;
    shape.points = made.points;
    shape.handles = made.handles;
    shape.contours = made.contours;
    shape.even_odd = made.even_odd;
    let Some(layer) = doc.layer_mut(id) else {
        return false;
    };
    layer.shape = Some(shape);
    layer.transform = new.transform;
    layer.size_px = new.size_px;
    layer.shape_state = std::mem::take(&mut new.shape_state);
    shape::layout(layer, false);
    if layer.name == translate(ShapeKind::Polygon.name_key())
        || layer.name == translate(ShapeKind::Path.name_key())
    {
        layer.name = new.name;
    }
    true
}

/// Whether one of the template's elements has shapes, which **Detect shapes** asks about.
pub fn has_shapes(doc: &Document) -> bool {
    doc.layers.iter().any(|n| {
        n.as_group()
            .is_some_and(|g| g.element.is_some() && !g.children.is_empty())
    })
}

/// Whether `name` is one **Detect shapes** gives its variables: `holes2_width`,
/// `outline_radius`... (see [link_sizes]).
fn made_by_detection(name: &str) -> bool {
    let sizes = [
        "{shape}_diameter",
        "{shape}_width",
        "{shape}_height",
        "{shape}_radius",
    ];
    // What a pattern with `{shape}` in it leaves of `text` for it.
    fn hole<'a>(text: &'a str, pattern: &str) -> Option<&'a str> {
        let (before, after) = pattern.split_once("{shape}")?;
        text.strip_prefix(before)?.strip_suffix(after)
    }
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    sizes.iter().filter_map(|p| hole(name, p)).any(|shape| {
        hole(shape, "holes{shape}").is_some_and(|n| !n.is_empty() && digits(n))
            || shape.strip_prefix("outline").is_some_and(digits)
    })
}

/// Empties the outline elements and removes the holes elements, for
/// [DetectMode::Replace], with the variables left unused: those only their shapes used,
/// and those **Detect shapes** made (by their names) that nothing uses any more, the
/// shapes they were made for deleted or unlinked since. The reference stays.
fn clear_elements(doc: &mut Document) {
    use crate::document::variables::use_count;
    let names: Vec<String> = doc.variables.iter().map(|v| v.name.clone()).collect();
    let used: Vec<String> = names
        .into_iter()
        .filter(|n| made_by_detection(n) || use_count(doc, n) > 0)
        .collect();
    doc.layers.retain(|n| {
        n.as_group()
            .and_then(|g| g.element)
            .is_none_or(|t| t.kind == ElementKind::Outline)
    });
    for n in &mut doc.layers {
        if let Some(g) = n.as_group_mut()
            && g.element.is_some()
        {
            g.children.clear();
        }
    }
    let unused: Vec<String> = used
        .into_iter()
        .filter(|n| use_count(doc, n) == 0)
        .collect();
    doc.variables.retain(|v| !unused.contains(&v.name));
}

/// Adds the shapes found (choices made, see [add_detected]), after removing those the
/// template had when `mode` says so.
pub fn add_found(doc: &mut Document, found: &template::detect::Shapes, mode: DetectMode) -> Added {
    let kept = keeps_outline(doc, mode);
    if mode == DetectMode::Replace {
        clear_elements(doc);
    }
    let mut added = add_detected(doc, found);
    added.outline_kept |= kept;
    added
}

/// Where **Import shapes** puts the middle of the outline it imports: on the template's
/// outline when it keeps it (see [keeps_outline]), so that the holes fall in place,
/// otherwise in the middle of the template's frame, where a reference goes.
pub fn import_center(doc: &Document, mode: DetectMode) -> P2 {
    if keeps_outline(doc, mode)
        && let Some((lo, hi)) = outline_bounds(doc)
    {
        return [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    }
    let size = doc.edited_template.as_ref().map_or([0.0; 2], |e| e.size_mm);
    let [x, y] = frame_origin(doc);
    [x + size[0] / 2.0, y + size[1] / 2.0]
}

/// Whether **Detect shapes** keeps the template's outline: adding to a template whose
/// outline element has shapes.
pub fn keeps_outline(doc: &Document, mode: DetectMode) -> bool {
    mode == DetectMode::Add && outline_bounds(doc).is_some()
}

/// Takes the outline out of the shapes `found` when the template keeps its own (see
/// [keeps_outline]): it would be left out, so it isn't asked about either. Only the holes
/// are then chosen and added.
pub fn drop_kept_outline(doc: &Document, found: &mut template::detect::Shapes, mode: DetectMode) {
    if keeps_outline(doc, mode) {
        found.outline = None;
        found.choices.retain(|c| !c.outline);
    }
}

/// How a detected shape is described when the user chooses between two fits: "Circle
/// Ø3.7 mm", "Rounded rectangle 3.6 × 3.8 mm, corners 1.8 mm"...
pub fn describe_detected(p: &template::detect::Placed) -> String {
    use template::detect::Placed;
    let mm = |v: f32| format!("{v:.1}");
    match *p {
        Placed::Ellipse { size, .. } if p.is_circle() => {
            tr!("DETECTED_SHAPE_CIRCLE", d = mm(size[0]))
        }
        Placed::Ellipse { size, .. } => {
            tr!("DETECTED_SHAPE_ELLIPSE", w = mm(size[0]), h = mm(size[1]))
        }
        Placed::Rect { size, radius, .. } if radius > 0.0 => tr!(
            "DETECTED_SHAPE_ROUNDED_RECT",
            w = mm(size[0]),
            h = mm(size[1]),
            r = mm(radius)
        ),
        Placed::Rect { size, .. } => {
            tr!("DETECTED_SHAPE_RECT", w = mm(size[0]), h = mm(size[1]))
        }
        Placed::Polygon { ref points, .. } => {
            let s = p.dimensions_box();
            tr!(
                "DETECTED_SHAPE_POLYGON",
                n = points.len(),
                w = mm(s[0]),
                h = mm(s[1])
            )
        }
    }
}

/// Adds the shapes **Detect shapes** found: the outline into the outline element (made if
/// there is none) when it is empty, and each group of holes as a holes element of its
/// own, named after its size, at the top of the list.
pub fn add_detected(doc: &mut Document, found: &template::detect::Shapes) -> Added {
    let mut added = Added {
        unrecognized: found.unrecognized,
        ignored: found.ignored,
        ..Added::default()
    };
    if let Some(outline) = &found.outline {
        let at = doc.layers.iter().position(|n| {
            n.as_group()
                .is_some_and(|g| g.element.is_some_and(|t| t.kind == ElementKind::Outline))
        });
        let at = match at {
            Some(i) => i,
            None => {
                add_element(doc, ElementKind::Outline);
                doc.layers.len() - 1
            }
        };
        // Empty as [keeps_outline] sees it: no shape in it.
        let id = doc.layers[at].id();
        if element_bounds(doc, id).is_none() {
            let mut layer = placed_layer(doc, outline);
            added.variables += link_sizes(doc, std::slice::from_mut(&mut layer), outline, |n| {
                let name = variable_name("outline", "");
                if n == 1 { name } else { format!("{name}{n}") }
            });
            if let Some(g) = doc.layers[at].as_group_mut() {
                g.children.push(Node::Layer(Box::new(layer)));
            }
            added.shapes += 1;
        } else {
            added.outline_kept = true;
        }
    }
    for (i, holes) in found.groups.iter().enumerate() {
        let Some(first) = holes.first() else {
            continue;
        };
        let size = |v: f32| format!("{v:.1}");
        let name = match first {
            template::detect::Placed::Ellipse { size: s, .. } if first.is_circle() => {
                tr!("DETECTED_ROUND_HOLES", d = size(s[0]))
            }
            template::detect::Placed::Ellipse { size: s, .. }
            | template::detect::Placed::Rect { size: s, .. } => {
                tr!("DETECTED_HOLES", w = size(s[0]), h = size(s[1]))
            }
            template::detect::Placed::Polygon { .. } => {
                let s = first.dimensions_box();
                tr!("DETECTED_POLYGON_HOLE", w = size(s[0]), h = size(s[1]))
            }
        };
        let color = DETECTED_COLORS[i % DETECTED_COLORS.len()];
        let mut g = element_group(doc, ElementKind::Holes, name, color);
        let mut layers: Vec<Layer> = holes.iter().map(|p| placed_layer(doc, p)).collect();
        added.variables += link_sizes(doc, &mut layers, first, |n| {
            variable_name("holes{shape}", &n.to_string())
        });
        g.children
            .extend(layers.into_iter().map(|l| Node::Layer(Box::new(l))));
        added.shapes += holes.len();
        added.elements += 1;
        doc.layers.push(Node::Group(g));
    }
    added
}

/// The centers of a shape's closed outlines on the page, as a project's template gives
/// them (images snap to them): crosses mark them in the editor.
pub fn layer_centers(layer: &Layer) -> Vec<P2> {
    let items = geom::layer_items(layer);
    template::centers(&template::item_paths(&items))
        .into_iter()
        // Items are y up.
        .map(|[x, y]| [x as f32, -y as f32])
        .collect()
}

/// The element a node is in, or is: the kind of its top-level group.
pub fn element_of(doc: &Document, id: u64) -> Option<ElementTag> {
    let path = doc.path_of(id)?;
    doc.layers.get(*path.first()?)?.as_group()?.element
}

/// The page area (mm, smallest corner then largest) the shapes of element `id` cover;
/// none for a node that isn't an element, or an element without shapes.
pub fn element_bounds(doc: &Document, id: u64) -> Option<(P2, P2)> {
    fn collect(nodes: &[Node], out: &mut Vec<P2>) {
        for n in nodes {
            match n {
                Node::Layer(l) => out.extend(l.corners()),
                Node::Group(g) => collect(&g.children, out),
            }
        }
    }
    let g = doc.node(id)?.as_group().filter(|g| g.element.is_some())?;
    let mut corners = Vec::new();
    collect(&g.children, &mut corners);
    bounds(corners)
}

/// The page area (mm, smallest corner then largest) the outline element's shapes cover;
/// none when there is no outline element, or it has no shapes.
pub fn outline_bounds(doc: &Document) -> Option<(P2, P2)> {
    let id = doc.layers.iter().find_map(|n| {
        n.as_group()
            .filter(|g| g.element.is_some_and(|t| t.kind == ElementKind::Outline))
            .map(|g| g.id)
    })?;
    element_bounds(doc, id)
}

/// **Center the panel**: moves the reference so the panel found on it (see
/// [template::detect::panel_center]) lines up with the template's outline, middle on
/// middle, or with the page's middle when there is no outline yet. Whether it moved;
/// fails with why no panel was found.
pub fn center_reference_panel(doc: &mut Document) -> Result<bool, template::detect::Problem> {
    let target = match outline_bounds(doc) {
        Some((lo, hi)) => [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
        None => doc.page_mm().map(|v| v / 2.0),
    };
    let Some(id) = reference(doc).map(|l| l.id) else {
        return Ok(false);
    };
    let Some(layer) = doc.layer_mut(id) else {
        return Ok(false);
    };
    let c = template::detect::panel_center(layer)?;
    let d = [target[0] - c[0], target[1] - c[1]];
    if d[0].abs() <= 1e-3 && d[1].abs() <= 1e-3 {
        return Ok(false);
    }
    let at = &mut layer.transform.center;
    *at = [at[0] + d[0], at[1] + d[1]];
    Ok(true)
}

/// The smallest and largest corners of the area `points` cover; none for no points.
pub fn bounds(points: impl IntoIterator<Item = P2>) -> Option<(P2, P2)> {
    let mut points = points.into_iter();
    let first = points.next()?;
    Some(points.fold((first, first), |(lo, hi), q| {
        (
            [lo[0].min(q[0]), lo[1].min(q[1])],
            [hi[0].max(q[0]), hi[1].max(q[1])],
        )
    }))
}

/// **Detect shapes**: the shapes found on the reference image, with the choices left to
/// the user (see [template::detect::Shapes::resolve]); fails with what makes the
/// reference unfit.
#[cfg(test)]
pub fn find_shapes(doc: &Document) -> Result<template::detect::Shapes, template::detect::Problem> {
    let reference = reference(doc).ok_or(template::detect::Problem::NotImage)?;
    template::detect::detect_layer(reference)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_saved_from_the_editor_opens_the_same() {
        let source = crate::template::tests::fixture();
        let doc = open(&source, source.config.clone()).unwrap();
        // One group per element, the first at the top of the list.
        let groups: Vec<(&str, ElementKind, usize)> = doc
            .layers
            .iter()
            .rev()
            .filter_map(|n| n.as_group())
            .map(|g| (g.name.as_str(), g.element.unwrap().kind, g.children.len()))
            .collect();
        assert_eq!(groups[0].1, ElementKind::Outline);
        assert_eq!(groups.len(), source.sources.len());

        let dir = std::env::temp_dir().join(format!("artwork-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = save(&doc, &dir).unwrap().config;
        assert_eq!(config.elements.len(), groups.len());
        let saved = crate::template::read_entry(&dir).unwrap();
        // All in template.svg, each element a group of it.
        assert!(
            saved
                .sources
                .iter()
                .all(|s| s.is_svg() && s.group.is_some())
        );
        assert!(dir.join(SVG_FILE).is_file());
        let (a, b) = (
            crate::template::load(&source).unwrap(),
            crate::template::load(&saved).unwrap(),
        );
        // Same size, same shapes per element, same centers.
        assert!(
            (a.size_mm[0] - b.size_mm[0]).abs() < 0.05,
            "{:?} {:?}",
            a.size_mm,
            b.size_mm
        );
        assert!((a.size_mm[1] - b.size_mm[1]).abs() < 0.05);
        for (x, y) in a.elements.iter().zip(&b.elements) {
            assert_eq!(
                (x.kind, x.polylines.len(), x.centers.len()),
                (y.kind, y.polylines.len(), y.centers.len()),
                "{}",
                x.name
            );
        }
        // Opened again, the same groups and shapes.
        let again = open(&saved, saved.config.clone()).unwrap();
        let count = |d: &Document| d.leaves().len();
        assert_eq!(count(&doc), count(&again));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_reference_is_saved_with_the_template_and_opens_where_it_was() {
        let source = crate::template::tests::fixture();
        let mut doc = open(&source, source.config.clone()).unwrap();
        let dir =
            std::env::temp_dir().join(format!("artwork-edit-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plan.svg");
        std::fs::write(
            &file,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm"><rect width="10" height="10"/></svg>"#,
        )
        .unwrap();
        let folder = dir.join("template");
        let layer = crate::template::reference::layer(doc.alloc_id(), &file).unwrap();
        let id = set_reference(&mut doc, layer);
        // At the bottom, no orphan, no problem.
        assert_eq!(doc.layers[0].id(), id);
        assert!(is_reference(&doc, id) && !is_orphan(&doc, id));
        let problems = crate::template::check::check_document(&doc);
        assert!(problems.iter().all(|p| p.layer != Some(id)));
        assert!(!sync(&mut doc), "keeps its own look");
        let l = reference_mut(&mut doc).unwrap();
        l.transform.center[0] += 12.0;
        l.transform.rotation_deg = 30.0;
        l.opacity = 0.5;
        let before = (l.transform.center, l.size_mm());

        let saved = save(&doc, &folder).unwrap().config;
        let r = saved.reference.clone().unwrap();
        assert_eq!(r.file, "reference.svg");
        assert!(folder.join("reference.svg").is_file());
        assert_eq!((r.rotation, r.opacity, r.visible), (30.0, 0.5, true));
        // Read from the template's copy from now on, not from the file chosen.
        let mut kept = doc.clone();
        use_saved_reference(&mut kept, &folder, &saved);
        assert_eq!(
            reference(&kept).unwrap().source,
            folder.join("reference.svg")
        );
        assert_eq!(reference(&doc).unwrap().source, file);

        let entry = crate::template::read_entry(&folder).unwrap();
        let again = open(&entry, entry.config.clone()).unwrap();
        let l = reference(&again).expect("opened with its reference");
        assert!(!l.broken);
        let close = |a: P2, b: P2| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        assert!(
            close(l.transform.center, before.0),
            "{:?}",
            l.transform.center
        );
        assert!(close(l.size_mm(), before.1));
        assert_eq!(l.opacity, 0.5);

        // Shapes moved within the frame (a new template's frame is larger than its
        // shapes): the reference stays where it is on them once opened again.
        let mut again = again;
        let id = reference(&again).unwrap().id;
        again.for_each_layer_mut(|l| {
            if l.id != id {
                l.transform.center = [l.transform.center[0] + 7.0, l.transform.center[1] + 5.0];
            }
        });
        let gap = |doc: &Document| {
            let r = reference(doc).unwrap().transform.center;
            let first = doc.leaves().into_iter().find(|l| l.layer.id != id).unwrap();
            let s = first.layer.transform.center;
            [r[0] - s[0], r[1] - s[1]]
        };
        let before = gap(&again);
        save(&again, &folder).unwrap();
        let entry = crate::template::read_entry(&folder).unwrap();
        let reopened = open(&entry, entry.config.clone()).unwrap();
        assert!(
            close(gap(&reopened), before),
            "{:?} {:?}",
            gap(&reopened),
            before
        );

        // Removed: its file goes with the next save.
        let mut again = again;
        let id = reference(&again).unwrap().id;
        again.remove(id);
        let saved = save(&again, &folder).unwrap().config;
        assert!(saved.reference.is_none());
        assert!(!folder.join("reference.svg").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn every_shape_has_an_id_kept_from_save_to_save() {
        let source = crate::template::tests::t16();
        let doc = open(&source, source.config.clone()).unwrap();
        let out = std::env::temp_dir().join(format!("artwork-ids-{}", std::process::id()));
        let saved = save(&doc, &out).unwrap();
        let ids = |dir: &Path| -> Vec<Option<String>> {
            template_svg::read_with_ids(&dir.join(SVG_FILE), None)
                .unwrap()
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        };
        let first = ids(&out);
        // The outline had none: it has one now; the buttons kept theirs.
        assert!(first.iter().all(Option::is_some), "{first:?}");
        assert!(first.contains(&Some("outline-1".into())));
        assert!(first.contains(&Some("action-buttons-1".into())));
        // Saved again with the ids given: the same ones.
        let mut doc = doc;
        if let Some(e) = &mut doc.edited_template {
            e.shape_ids = saved.shape_ids;
        }
        save(&doc, &out).unwrap();
        let mut again = ids(&out);
        let mut first = first;
        again.sort();
        first.sort();
        assert_eq!(again, first);
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn provided_templates_round_trip() {
        for source in crate::template::tests::real_templates() {
            let doc = open(&source, source.config.clone()).unwrap();
            let out = std::env::temp_dir().join(format!(
                "artwork-rt-{}-{}",
                std::process::id(),
                source.id
            ));
            save(&doc, &out).unwrap();
            let saved = crate::template::read_entry(&out).unwrap();
            let (a, b) = (
                crate::template::load(&source).unwrap(),
                crate::template::load(&saved).unwrap(),
            );
            let d = |i: usize| (a.size_mm[i] - b.size_mm[i]).abs();
            assert!(
                d(0) < 0.05 && d(1) < 0.05,
                "{}: {:?} {:?}",
                source.id,
                a.size_mm,
                b.size_mm
            );
            for (x, y) in a.elements.iter().zip(&b.elements) {
                assert_eq!(
                    (x.polylines.len(), x.centers.len()),
                    (y.polylines.len(), y.centers.len()),
                    "{} {}",
                    source.id,
                    x.name
                );
            }
            std::fs::remove_dir_all(&out).ok();
        }
    }

    #[test]
    fn saving_keeps_the_fields_the_app_doesnt_know() {
        use crate::template::tests::{
            t16, t16_with_unknown_fields, unknown_fields, written_fields,
        };
        let dir = std::env::temp_dir().join(format!("artwork-save-unknown-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Saved where it was read, as the editor saves: all of them, the same values.
        let folder = dir.join("t16");
        let entry = t16_with_unknown_fields(&folder);
        let doc = open(&entry, entry.config.clone()).unwrap();
        let saved = save(&doc, &folder).unwrap();
        let written = written_fields(&folder);
        // Without them: nothing more written, and saved again, the very same file.
        let plain = dir.join("plain");
        (template::TemplateFiles::read(&t16()).unwrap())
            .write_into(&plain)
            .unwrap();
        let save_plain = || {
            let entry = template::read_entry(&plain).unwrap();
            save(&open(&entry, entry.config.clone()).unwrap(), &plain).unwrap();
            std::fs::read(plain.join(CONFIG_FILE)).unwrap()
        };
        let (first, second) = (save_plain(), save_plain());
        let plain_fields = written_fields(&plain);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(saved.config.extra, unknown_fields());
        for (key, value) in unknown_fields() {
            assert_eq!(written.get(&key), Some(&value), "{key}");
        }
        assert_eq!(first, second);
        let known = [
            "name",
            "vendor",
            "description",
            "version",
            "source",
            "page",
            "units",
            "dxf",
            "elements",
            "variables",
            "bindings",
            "bindings_origin",
            "reference",
            "guides",
        ];
        for key in plain_fields.keys() {
            assert!(known.contains(&key.as_str()), "{key}");
        }
    }

    #[test]
    fn a_template_opened_is_not_changed_by_the_first_frames() {
        // What the app does to the document each frame: it must find nothing to change
        // in a template just opened, or it would count as an unsaved change.
        let ctx = egui::Context::default();
        for entry in crate::template::tests::real_templates() {
            let mut doc = open(&entry, entry.config.clone()).unwrap();
            let before = serde_json::to_string(&doc).unwrap();
            let mut applied = crate::document::variables::Applied::new();
            for _ in 0..2 {
                crate::document::variables::apply(&mut doc, &mut applied, &[]);
                crate::document::colors::apply(&mut doc);
                crate::document::text_links::apply(&mut doc);
                crate::document::shape::sync(&ctx, &mut doc, true);
                sync(&mut doc);
            }
            assert_eq!(serde_json::to_string(&doc).unwrap(), before, "{}", entry.id);
        }
    }

    #[test]
    fn guides_are_saved_and_stay_on_the_template_when_its_page_changes() {
        use crate::document::Guide;
        let source = crate::template::tests::t16();
        let mut doc = open(&source, source.config.clone()).unwrap();
        // Guides through the center of a button.
        let (id, [x, y]) = doc
            .leaves()
            .iter()
            .find(|l| element_of(&doc, l.layer.id).is_some_and(|t| t.kind == ElementKind::Holes))
            .map(|l| (l.layer.id, l.layer.transform.center))
            .unwrap();
        doc.guides = vec![
            Guide {
                vertical: true,
                at: x,
            },
            Guide {
                vertical: false,
                at: y,
            },
        ];
        let out = std::env::temp_dir().join(format!("artwork-guides-{}", std::process::id()));
        let config = save(&doc, &out).unwrap().config;
        // Kept in the document, not in its settings.
        assert!(config.guides.is_empty());
        let mut saved = crate::template::read_entry(&out).unwrap();
        assert_eq!(saved.config.guides.len(), 2);
        // Opened on a wider page: still through the button's center.
        saved.config.page = Some(crate::template::PageConfig {
            size: Some(crate::template::PageSizeConfig::Named("A3".into())),
            orientation: Some("landscape".into()),
        });
        let again = open(&saved, saved.config.clone()).unwrap();
        std::fs::remove_dir_all(&out).ok();
        // The button, the same shape: by its position in the list, as ids are new.
        let index = |d: &Document, id| d.leaves().iter().position(|l| l.layer.id == id);
        let i = index(&doc, id).unwrap();
        let [nx, ny] = again.leaves()[i].layer.transform.center;
        assert!((nx - x).abs() > 1.0, "the page didn't change");
        assert_eq!(again.guides.len(), 2);
        assert!((again.guides[0].at - nx).abs() < 0.01);
        assert!((again.guides[1].at - ny).abs() < 0.01);
    }

    #[test]
    fn variables_and_links_are_saved_and_follow_the_page() {
        use crate::document::variables::{self, Field, Value, Variable};
        let source = crate::template::tests::t16();
        let mut doc = open(&source, source.config.clone()).unwrap();
        // A button linked to two variables: its x and its width.
        let button = doc
            .leaves()
            .iter()
            .find(|l| {
                element_of(&doc, l.layer.id).is_some_and(|t| t.kind == ElementKind::Holes)
                    && l.layer
                        .shape
                        .as_deref()
                        .is_some_and(|s| s.kind == crate::document::shape::ShapeKind::Ellipse)
            })
            .map(|l| (l.layer.id, l.layer.transform.center[0]))
            .unwrap();
        doc.variables = vec![
            Variable {
                formula: None,
                name: "col".into(),
                value: Value::Length(button.1 + 5.0),
            },
            Variable {
                formula: None,
                name: "d".into(),
                value: Value::Length(20.0),
            },
        ];
        // Only this link, not the ones the template comes with.
        doc.for_each_layer_mut(|l| {
            l.bindings.clear();
            if l.id == button.0 {
                l.bindings.insert(Field::X, "col".into());
                l.bindings.insert(Field::Width, "d".into());
            }
        });
        let mut applied = variables::Applied::new();
        assert!(variables::apply(&mut doc, &mut applied, &[]));
        let out = std::env::temp_dir().join(format!("artwork-vars-{}", std::process::id()));
        let config = save(&doc, &out).unwrap().config;
        // Kept in the document, not in its settings.
        assert!(config.variables.is_empty() && config.bindings.is_empty());
        let mut saved = crate::template::read_entry(&out).unwrap();
        assert_eq!(saved.config.variables.len(), 2);
        assert_eq!(saved.config.bindings.len(), 1);
        assert!(saved.config.bindings_origin.is_some());

        // Opened on a wider page: the link moved with the shape.
        saved.config.page = Some(crate::template::PageConfig {
            size: Some(crate::template::PageSizeConfig::Named("A3".into())),
            orientation: Some("landscape".into()),
        });
        let mut again = open(&saved, saved.config.clone()).unwrap();
        assert_eq!(again.variables, doc.variables);
        let linked: Vec<&Layer> = again
            .leaves()
            .into_iter()
            .map(|l| l.layer)
            .filter(|l| !l.bindings.is_empty())
            .collect();
        assert_eq!(linked.len(), 1);
        let (id, x) = (linked[0].id, linked[0].transform.center[0]);
        assert_eq!(linked[0].bindings[&Field::Width], "d");
        assert_ne!(linked[0].bindings[&Field::X], "col");
        let mut applied = variables::Applied::new();
        variables::apply(&mut again, &mut applied, &[]);
        let after = again
            .leaves()
            .into_iter()
            .find(|l| l.layer.id == id)
            .unwrap();
        assert!((after.layer.transform.center[0] - x).abs() < 0.01);
        assert!(after.layer.bindings.contains_key(&Field::X));
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn a_template_opens_centered_on_its_page_and_saves_as_it_was() {
        let source = crate::template::tests::t16();
        let mut doc = open(&source, source.config.clone()).unwrap();
        // A4 landscape, as its template.json says.
        assert_eq!(doc.page, PageSize::A4);
        assert_eq!(doc.orientation, Orientation::Landscape);
        // On another page, the shapes move with the template, kept in its middle.
        let mut config = source.config.clone();
        config.page = Some(crate::template::PageConfig {
            size: Some(crate::template::PageSizeConfig::Named("A3".into())),
            orientation: Some("portrait".into()),
        });
        set_config(&mut doc, config);
        assert_eq!(doc.page, PageSize::A3);
        let out = std::env::temp_dir().join(format!("artwork-placed-{}", std::process::id()));
        save(&doc, &out).unwrap();
        let saved = crate::template::read_entry(&out).unwrap();
        let (a, b) = (
            crate::template::load(&source).unwrap(),
            crate::template::load(&saved).unwrap(),
        );
        // The same centers in the template's frame.
        let centers = |t: &crate::template::Template| {
            let mut v: Vec<(i32, i32)> = t
                .elements
                .iter()
                .flat_map(|e| &e.centers)
                .map(|p| ((p[0] * 10.0).round() as i32, (p[1] * 10.0).round() as i32))
                .collect();
            v.sort();
            v
        };
        let (x, y) = (centers(&a), centers(&b));
        assert!(!x.is_empty());
        assert_eq!(x.len(), y.len());
        for (p, q) in x.iter().zip(&y) {
            assert!(
                (p.0 - q.0).abs() <= 1 && (p.1 - q.1).abs() <= 1,
                "{p:?} {q:?}"
            );
        }
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn shapes_in_no_element_are_shown_apart_and_left_out_of_projects() {
        let dir = std::env::temp_dir().join(format!("artwork-orphans-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(CONFIG_FILE),
            r#"{ "elements": [ { "kind": "outline", "id": "outline" } ] }"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(SVG_FILE),
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
                 <g id="outline"><rect x="0" y="0" width="100" height="50"/></g>
                 <g id="unknown"><circle cx="20" cy="20" r="5"/></g>
                 <circle cx="60" cy="20" r="5"/>
               </svg>"#,
        )
        .unwrap();
        let entry = crate::template::read_entry(&dir).unwrap();
        // Projects: the outline alone, its frame its own.
        let t = crate::template::load(&entry).unwrap();
        assert_eq!(t.elements.len(), 1);
        assert_eq!(t.elements[0].polylines.len(), 1);
        assert!((t.size_mm[0] - 100.0).abs() < 0.05);
        // The editor: the element, then the two shapes in none at the top of the list.
        let mut doc = open(&entry, entry.config.clone()).unwrap();
        assert_eq!(doc.layers.len(), 3);
        let element = doc.layers[0].id();
        let orphan = doc.layers[2].id();
        assert!(doc.layers[1].as_layer().is_some() && doc.layers[2].as_layer().is_some());
        sync(&mut doc);
        let red = |d: &Document, id: u64| {
            d.node(id)
                .unwrap()
                .as_layer()
                .unwrap()
                .shape
                .as_ref()
                .unwrap()
                .stroke_color
        };
        let [r, g, b] = ORPHAN_COLOR;
        assert_eq!(red(&doc, orphan), [r, g, b, 255]);
        assert!(is_orphan(&doc, orphan) && !is_orphan(&doc, element));
        // Saving is refused while they are in no element.
        assert!(save(&doc, &dir.join("out")).is_err());
        // Into an element, never back out; the element stays at the top.
        use crate::ui::layers::{DropTarget, drop_allowed};
        assert!(drop_allowed(&doc, orphan, DropTarget::Into(element), true));
        assert!(!drop_allowed(
            &doc,
            element,
            DropTarget::Into(element),
            true
        ));
        crate::ui::layers::drop_node(&mut doc, orphan, DropTarget::Into(element));
        let shape = doc.layers[0].as_group().unwrap().children[0].id();
        assert!(!is_orphan(&doc, orphan));
        assert!(!drop_allowed(
            &doc,
            orphan,
            DropTarget::Above(element),
            true
        ));
        assert!(!drop_allowed(&doc, shape, DropTarget::Below(element), true));
        assert!(drop_allowed(&doc, shape, DropTarget::Above(orphan), true));
        assert!(drop_allowed(
            &doc,
            element,
            DropTarget::Above(doc.layers[1].id()),
            true
        ));
        sync(&mut doc);
        // In its element's color now.
        let [r, g, b] = doc.layers[0].as_group().unwrap().element.unwrap().color;
        assert_eq!(red(&doc, orphan), [r, g, b, 255]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_panel_is_centered_on_the_outline_or_else_the_page() {
        // A reference of a dark square left of its middle: 600 × 400 px at 0.25 mm.
        let img = image::GrayImage::from_fn(600, 400, |x, y| {
            let inside = (50..250).contains(&x) && (100..300).contains(&y);
            image::Luma([if inside { 20 } else { 235 }])
        });
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut doc = new_document(Default::default());
        let mut layer = Layer::new(doc.alloc_id(), "r".into(), "r.png".into());
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(png));
        layer.transform.scale = [0.25; 2];
        layer.transform.center = [30.0, 40.0];
        set_reference(&mut doc, layer);
        let panel =
            |doc: &Document| template::detect::panel_center(reference(doc).unwrap()).unwrap();
        let near = |a: P2, b: P2| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        // No outline: the page's middle.
        let middle = doc.page_mm().map(|v| v / 2.0);
        assert!(center_reference_panel(&mut doc).unwrap());
        assert!(near(panel(&doc), middle), "{:?}", panel(&doc));
        // Already there: nothing moves.
        assert!(!center_reference_panel(&mut doc).unwrap());
        // An outline: lined up with its middle.
        let found = template::detect::Shapes {
            outline: Some(template::detect::Placed::Rect {
                center: [80.0, 70.0],
                size: [50.0, 50.0],
                rotation: 0.0,
                radius: 0.0,
            }),
            ..Default::default()
        };
        add_detected(&mut doc, &found);
        let (lo, hi) = outline_bounds(&doc).unwrap();
        assert!(near(
            [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
            [80.0, 70.0]
        ));
        assert!(center_reference_panel(&mut doc).unwrap());
        assert!(near(panel(&doc), [80.0, 70.0]), "{:?}", panel(&doc));
    }

    /// **Detect shapes** with the fit picked to start with wherever there is a choice.
    fn detect_shapes(
        doc: &mut Document,
        mode: DetectMode,
    ) -> Result<Added, template::detect::Problem> {
        let mut found = find_shapes(doc)?;
        drop_kept_outline(doc, &mut found, mode);
        Ok(add_found(doc, &found.resolve(&[], &[]), mode))
    }

    #[test]
    fn detection_names_are_told_apart() {
        for name in [
            "holes1_diameter",
            "holes12_width",
            "holes3_height",
            "holes2_radius",
            "outline_width",
            "outline2_radius",
        ] {
            assert!(made_by_detection(name), "{name}");
        }
        for name in [
            "holes_width",
            "holesX_width",
            "outline_depth",
            "button_diameter",
            "holes1",
            "margin",
        ] {
            assert!(!made_by_detection(name), "{name}");
        }
    }

    #[test]
    fn a_polygon_close_to_a_rounded_rectangle_can_become_one() {
        use template::detect::Placed;
        let mut doc = new_document(TemplateConfig::default());
        add_element(&mut doc, ElementKind::Outline);
        // A rounded rectangle drawn as a polygon, and an L that is none.
        let rect = Placed::Rect {
            center: [100.0, 80.0],
            size: [60.0, 30.0],
            rotation: 0.0,
            radius: 5.0,
        };
        let mut ring = rect.outline();
        ring.pop();
        let rounded = placed_layer(
            &mut doc,
            &Placed::Polygon {
                points: ring,
                handles: Vec::new(),
            },
        );
        let l = placed_layer(
            &mut doc,
            &Placed::Polygon {
                points: vec![
                    [0.0, 0.0],
                    [10.0, 0.0],
                    [10.0, 5.0],
                    [5.0, 5.0],
                    [5.0, 10.0],
                    [0.0, 10.0],
                ],
                handles: Vec::new(),
            },
        );
        let (id, other) = (rounded.id, l.id);
        if let Some(g) = doc.layers.last_mut().and_then(Node::as_group_mut) {
            g.children.push(Node::Layer(Box::new(rounded)));
            g.children.push(Node::Layer(Box::new(l)));
        }
        let choices = polygon_choices(&doc);
        assert_eq!(choices.len(), 1, "{choices:?}");
        let (found, choice) = &choices[0];
        assert_eq!(*found, id);
        assert!(choice.outline);
        assert!(choice.options[0].is_polygon());
        assert_eq!(choice.default_pick(), 1);
        assert!(reshape(&mut doc, id, &choice.options[1]));
        let layer = doc.layer(id).unwrap();
        let shape = layer.shape.as_deref().unwrap();
        assert_eq!(shape.kind, ShapeKind::Rectangle);
        assert!(
            (shape.size[0] - 60.0).abs() < 0.2 && (shape.size[1] - 30.0).abs() < 0.2,
            "{:?}",
            shape.size
        );
        assert!(
            (shape.corner_radius - 5.0).abs() < 0.3,
            "{}",
            shape.corner_radius
        );
        let c = layer.transform.center;
        assert!(
            (c[0] - 100.0).abs() < 0.2 && (c[1] - 80.0).abs() < 0.2,
            "{c:?}"
        );
        assert!(doc.layer(other).is_some());
        assert!(polygon_choices(&doc).is_empty());
        // A round polygon: a circle.
        let round = Placed::Ellipse {
            center: [20.0, 20.0],
            size: [3.6, 3.6],
            rotation: 0.0,
        };
        let mut ring = round.outline();
        ring.pop();
        let hole = placed_layer(
            &mut doc,
            &Placed::Polygon {
                points: ring,
                handles: Vec::new(),
            },
        );
        let hole_id = hole.id;
        if let Some(g) = doc.layers.last_mut().and_then(Node::as_group_mut) {
            g.children.push(Node::Layer(Box::new(hole)));
        }
        let choices = polygon_choices(&doc);
        assert_eq!(choices.len(), 1, "{choices:?}");
        assert!(choices[0].1.options[1].is_circle(), "{choices:?}");
        assert!(reshape(&mut doc, hole_id, &choices[0].1.options[1]));
        let kind = doc
            .layer(hole_id)
            .and_then(|l| l.shape.as_deref())
            .map(|s| s.kind);
        assert_eq!(kind, Some(ShapeKind::Ellipse));
    }

    #[test]
    fn detected_shapes_are_described_for_a_choice() {
        use crate::template::detect::Placed;
        let rect = |radius: f32| Placed::Rect {
            center: [0.0; 2],
            size: [3.6, 3.84],
            rotation: 0.0,
            radius,
        };
        let ellipse = |h: f32| Placed::Ellipse {
            center: [0.0; 2],
            size: [3.7, h],
            rotation: 0.0,
        };
        assert_eq!(describe_detected(&ellipse(3.7)), "Circle Ø3.7 mm");
        assert_eq!(describe_detected(&ellipse(5.0)), "Ellipse 3.7 × 5.0 mm");
        assert_eq!(
            describe_detected(&rect(1.8)),
            "Rounded rectangle 3.6 × 3.8 mm, corners 1.8 mm"
        );
        assert_eq!(describe_detected(&rect(0.0)), "Rectangle 3.6 × 3.8 mm");
    }

    #[test]
    fn detected_shapes_fill_the_empty_outline_and_add_hole_elements() {
        use crate::template::detect::{Placed, Shapes};
        let mut doc = new_document(TemplateConfig::default());
        let circle = |x: f32| Placed::Ellipse {
            center: [x, 50.0],
            size: [28.0, 28.0],
            rotation: 0.0,
        };
        let found = Shapes {
            outline: Some(Placed::Rect {
                center: [150.0, 100.0],
                size: [296.0, 196.0],
                rotation: 0.0,
                radius: 10.0,
            }),
            groups: vec![vec![circle(50.0), circle(90.0)]],
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        let added = add_detected(&mut doc, &found);
        assert_eq!(
            added,
            Added {
                shapes: 3,
                elements: 1,
                outline_kept: false,
                unrecognized: 0,
                ignored: 0,
                variables: 4,
            }
        );
        let groups: Vec<&Group> = doc.layers.iter().filter_map(Node::as_group).collect();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].element.unwrap().kind, ElementKind::Outline);
        assert_eq!(groups[0].children.len(), 1);
        assert_eq!(groups[1].element.unwrap().kind, ElementKind::Holes);
        assert_eq!(groups[1].children.len(), 2);
        let l = groups[1].children[1].as_layer().unwrap();
        let s = l.shape.as_deref().unwrap();
        assert_eq!((s.kind, s.size), (ShapeKind::Ellipse, [28.0, 28.0]));
        assert!((l.transform.center[0] - 90.0).abs() < 1e-3);
        // Again: the outline element has its shape, so the outline found is left out.
        let again = add_detected(&mut doc, &found);
        assert!(again.outline_kept);
        assert_eq!(again.shapes, 2);
    }

    #[test]
    fn an_outline_element_holding_no_shape_takes_the_outline_found() {
        use crate::template::detect::{Placed, Shapes};
        let mut doc = new_document(TemplateConfig::default());
        let id = add_element(&mut doc, ElementKind::Outline);
        // Only an empty group in it: no outline yet, as keeps_outline sees it.
        let empty = Group {
            id: 9999,
            name: "empty".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: Vec::new(),
            element: None,
        };
        let outline = doc.node_mut(id).and_then(Node::as_group_mut).unwrap();
        outline.children.push(Node::Group(empty));
        assert!(!keeps_outline(&doc, DetectMode::Add));
        let found = Shapes {
            outline: Some(Placed::Rect {
                center: [150.0, 100.0],
                size: [296.0, 196.0],
                rotation: 0.0,
                radius: 10.0,
            }),
            groups: Vec::new(),
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        let added = add_detected(&mut doc, &found);
        assert!(!added.outline_kept);
        assert_eq!(added.shapes, 1);
        assert!(keeps_outline(&doc, DetectMode::Add));
    }

    #[test]
    fn an_element_covers_its_shapes_and_an_empty_one_nothing() {
        use crate::template::detect::{Placed, Shapes};
        let mut doc = new_document(TemplateConfig::default());
        let circle = |x: f32| Placed::Ellipse {
            center: [x, 50.0],
            size: [28.0, 28.0],
            rotation: 0.0,
        };
        let found = Shapes {
            outline: None,
            groups: vec![vec![circle(50.0), circle(90.0)]],
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        add_detected(&mut doc, &found);
        let holes = doc
            .layers
            .iter()
            .filter_map(Node::as_group)
            .find(|g| g.element.is_some_and(|e| e.kind == ElementKind::Holes))
            .unwrap();
        let (holes, first) = (holes.id, holes.children[0].id());
        let (lo, hi) = element_bounds(&doc, holes).unwrap();
        for (got, want) in [lo, hi].concat().into_iter().zip([36.0, 36.0, 104.0, 64.0]) {
            // Its outline's stroke included.
            assert!((got - want).abs() <= 0.5, "{lo:?} {hi:?}");
        }
        // A shape is no element; an element without shapes covers nothing.
        assert_eq!(element_bounds(&doc, first), None);
        let empty = add_element(&mut doc, ElementKind::Holes);
        assert_eq!(element_bounds(&doc, empty), None);
    }

    #[test]
    fn detected_shapes_make_an_outline_element_when_there_is_none() {
        use crate::template::detect::{Placed, Shapes};
        let mut doc = new_document(TemplateConfig::default());
        doc.layers.clear();
        let found = Shapes {
            outline: Some(Placed::Ellipse {
                center: [100.0; 2],
                size: [200.0, 100.0],
                rotation: 0.0,
            }),
            groups: vec![
                vec![Placed::Ellipse {
                    center: [80.0, 100.0],
                    size: [10.0, 5.0],
                    rotation: 15.0,
                }],
                vec![Placed::Rect {
                    center: [120.0, 100.0],
                    size: [24.0, 13.0],
                    rotation: 0.0,
                    radius: 2.0,
                }],
            ],
            unrecognized: 2,
            ignored: 0,
            choices: Vec::new(),
        };
        let added = add_detected(&mut doc, &found);
        assert_eq!(
            (added.shapes, added.elements, added.unrecognized),
            (3, 2, 2)
        );
        let groups: Vec<&Group> = doc.layers.iter().filter_map(Node::as_group).collect();
        assert_eq!(groups[0].element.unwrap().kind, ElementKind::Outline);
        assert_eq!(groups[1].name, "Holes 10.0 × 5.0 mm");
        assert_eq!(groups[2].name, "Holes 24.0 × 13.0 mm");
        assert_ne!(
            groups[1].element.unwrap().color,
            groups[2].element.unwrap().color
        );
        let ellipse = groups[1].children[0].as_layer().unwrap();
        assert_eq!(ellipse.shape.as_deref().unwrap().size, [10.0, 5.0]);
        assert_eq!(ellipse.transform.rotation_deg, 15.0);
        let rect = groups[2].children[0]
            .as_layer()
            .unwrap()
            .shape
            .as_deref()
            .unwrap();
        assert_eq!((rect.kind, rect.corner_radius), (ShapeKind::Rectangle, 2.0));
    }

    #[test]
    fn shapes_are_detected_on_the_reference_only_when_it_is_an_image() {
        let mut doc = new_document(TemplateConfig::default());
        assert_eq!(
            detect_shapes(&mut doc, DetectMode::Add),
            Err(template::detect::Problem::NotImage)
        );
        let mut layer = Layer::new(doc.alloc_id(), "ref".into(), "plate.png".into());
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(template::detect::sample_plate_png()));
        layer.transform.scale = [0.25; 2];
        set_reference(&mut doc, layer);
        let added = detect_shapes(&mut doc, DetectMode::Add).unwrap();
        assert_eq!((added.shapes, added.elements), (5, 3));
        assert!(!added.outline_kept);
    }

    #[test]
    fn replacing_detected_shapes_removes_those_the_template_had() {
        let mut doc = new_document(TemplateConfig::default());
        let mut layer = Layer::new(doc.alloc_id(), "ref".into(), "plate.png".into());
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(template::detect::sample_plate_png()));
        layer.transform.scale = [0.25; 2];
        let reference = set_reference(&mut doc, layer);
        assert!(!has_shapes(&doc));
        detect_shapes(&mut doc, DetectMode::Add).unwrap();
        assert!(has_shapes(&doc));
        let groups = |doc: &Document| doc.layers.iter().filter_map(Node::as_group).count();
        assert_eq!(groups(&doc), 4);
        // Added again: the outline is kept, not even asked about; the holes come twice.
        let mut found = find_shapes(&doc).unwrap();
        assert!(found.outline.is_some() || found.choices.iter().any(|c| c.outline));
        drop_kept_outline(&doc, &mut found, DetectMode::Add);
        assert!(found.outline.is_none() && !found.choices.iter().any(|c| c.outline));
        let mut replacing = find_shapes(&doc).unwrap();
        drop_kept_outline(&doc, &mut replacing, DetectMode::Replace);
        assert!(replacing.outline.is_some() || replacing.choices.iter().any(|c| c.outline));
        let again = detect_shapes(&mut doc, DetectMode::Add).unwrap();
        assert!(again.outline_kept);
        assert_eq!(groups(&doc), 7);
        // Replaced: as after the first time, the reference still there.
        let outline = doc.layers[1].as_group().unwrap().id;
        let replaced = detect_shapes(&mut doc, DetectMode::Replace).unwrap();
        assert_eq!((replaced.shapes, replaced.elements), (5, 3));
        assert!(!replaced.outline_kept);
        // The variables of the shapes removed went with them: made again, same names.
        assert_eq!(doc.variables.len(), replaced.variables);
        assert_eq!(groups(&doc), 4);
        assert_eq!(doc.layers[1].as_group().unwrap().id, outline);
        assert_eq!(doc.layers[1].as_group().unwrap().children.len(), 1);
        assert!(is_reference(&doc, reference));
        assert!(doc.layer(reference).is_some());
    }

    #[test]
    fn detected_groups_get_variables_for_their_sizes() {
        use crate::document::variables::{self, Value, Variable};
        use crate::template::detect::{Placed, Shapes};
        let mut doc = new_document(TemplateConfig::default());
        let circle = |x: f32| Placed::Ellipse {
            center: [x, 50.0],
            size: [28.5, 28.5],
            rotation: 0.0,
        };
        let found = Shapes {
            outline: Some(Placed::Ellipse {
                center: [150.0, 100.0],
                size: [296.0, 196.0],
                rotation: 0.0,
            }),
            groups: vec![
                vec![circle(50.0), circle(90.0)],
                vec![Placed::Rect {
                    center: [120.0, 100.0],
                    size: [24.0, 13.0],
                    rotation: 30.0,
                    radius: 2.0,
                }],
                vec![Placed::Rect {
                    center: [160.0, 100.0],
                    size: [10.0, 8.0],
                    rotation: 0.0,
                    radius: 0.0,
                }],
            ],
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        let added = add_detected(&mut doc, &found);
        assert_eq!(added.variables, 8);
        let value = |doc: &Document, name: &str| {
            doc.variables
                .iter()
                .find(|v| v.name == name)
                .map(|v| v.value.clone())
        };
        assert_eq!(value(&doc, "outline_width"), Some(Value::Length(296.0)));
        assert_eq!(value(&doc, "outline_height"), Some(Value::Length(196.0)));
        assert_eq!(value(&doc, "holes1_diameter"), Some(Value::Length(28.5)));
        assert_eq!(value(&doc, "holes2_width"), Some(Value::Length(24.0)));
        assert_eq!(value(&doc, "holes2_height"), Some(Value::Length(13.0)));
        assert_eq!(value(&doc, "holes2_radius"), Some(Value::Length(2.0)));
        assert_eq!(value(&doc, "holes3_width"), Some(Value::Length(10.0)));
        assert_eq!(value(&doc, "holes3_radius"), None);
        // Every circle of the group is linked to the diameter, both ways.
        let groups: Vec<&Group> = doc.layers.iter().filter_map(Node::as_group).collect();
        for c in &groups[1].children {
            let b = &c.as_layer().unwrap().bindings;
            assert_eq!(b[&Field::Width], "holes1_diameter");
            assert_eq!(b[&Field::Height], "holes1_diameter");
        }
        let rect = &groups[2].children[0].as_layer().unwrap().bindings;
        assert_eq!(rect[&Field::CornerRadius], "holes2_radius");
        assert_eq!(rect.len(), 3);
        // The links leave the shapes as they are, and a changed variable resizes them.
        let before = serde_json::to_string(&doc.layers).unwrap();
        let mut applied = variables::Applied::new();
        variables::apply(&mut doc, &mut applied, &[]);
        assert_eq!(serde_json::to_string(&doc.layers).unwrap(), before);
        doc.variables
            .iter_mut()
            .find(|v| v.name == "holes1_diameter")
            .unwrap()
            .value = Value::Length(30.0);
        variables::apply(&mut doc, &mut applied, &[]);
        let groups: Vec<&Group> = doc.layers.iter().filter_map(Node::as_group).collect();
        let s = groups[1].children[1]
            .as_layer()
            .unwrap()
            .shape
            .as_deref()
            .unwrap();
        assert!(
            s.size.iter().all(|v| (v - 30.0).abs() < 1e-3),
            "{:?}",
            s.size
        );

        // Added again: new names, the outline left out.
        doc.variables.push(Variable {
            name: "margin".into(),
            value: Value::Length(5.0),
            formula: None,
        });
        let again = add_detected(&mut doc, &found);
        assert!(again.outline_kept);
        assert_eq!(again.variables, 6);
        assert!(value(&doc, "holes4_diameter").is_some());
        assert!(value(&doc, "holes6_width").is_some());
        // Replaced: the variables of the shapes removed go, the user's own stay, and so
        // do detection's names still in use. Detection's left unused (their shapes
        // deleted) go too.
        let unused = |name: &str| Variable {
            name: name.into(),
            value: Value::Length(1.0),
            formula: None,
        };
        doc.variables.push(unused("holes9_radius"));
        doc.variables.push(unused("outline2_width"));
        doc.variables.push(unused("holes_width"));
        clear_elements(&mut doc);
        let names: Vec<&str> = doc.variables.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["margin", "holes_width"]);
    }

    #[test]
    fn replacing_keeps_the_template_when_nothing_can_be_detected() {
        let mut doc = new_document(TemplateConfig::default());
        let found = template::detect::Shapes {
            outline: None,
            groups: vec![vec![template::detect::Placed::Ellipse {
                center: [50.0; 2],
                size: [10.0; 2],
                rotation: 0.0,
            }]],
            unrecognized: 0,
            ignored: 0,
            choices: Vec::new(),
        };
        add_detected(&mut doc, &found);
        let mut layer = Layer::new(doc.alloc_id(), "ref".into(), "plate.png".into());
        layer.size_px = [600, 400];
        layer.data = Some(std::sync::Arc::new(Vec::new()));
        set_reference(&mut doc, layer);
        let before = serde_json::to_string(&doc).unwrap();
        assert!(detect_shapes(&mut doc, DetectMode::Replace).is_err());
        assert_eq!(serde_json::to_string(&doc).unwrap(), before);
    }

    #[test]
    fn layers_outside_elements_are_refused() {
        let mut doc = new_document(TemplateConfig::default());
        let id = doc.alloc_id();
        let layer = shape::new_layer(id, ShapeKind::Rectangle, [50.0, 50.0]);
        doc.layers.push(Node::Layer(Box::new(layer)));
        let dir = std::env::temp_dir();
        assert!(save(&doc, &dir.join("artwork-never-written")).is_err());
    }
}

#[cfg(test)]
mod previews {
    use super::*;
    use std::cell::RefCell;

    /// The Cosmox T16 opened in the editor: its layer list and the canvas, in both
    /// themes: `TEMPLATE_EDITOR_PREVIEW=out.png cargo test template_editor_preview --
    /// --ignored`. `TEMPLATE_EDITOR_REFERENCE=<file>` gives it that reference, selected.
    #[test]
    #[ignore]
    fn template_editor_preview() {
        let Ok(path) = std::env::var("TEMPLATE_EDITOR_PREVIEW") else {
            return;
        };
        let entry = crate::template::tests::t16();
        let mut opened = open(&entry, entry.config.clone()).unwrap();
        let reference = std::env::var("TEMPLATE_EDITOR_REFERENCE").ok().map(|file| {
            let mut l =
                crate::template::reference::layer(opened.alloc_id(), Path::new(&file)).unwrap();
            l.opacity = 0.6;
            // Folded, to see the last row.
            for n in &mut opened.layers {
                if let Node::Group(g) = n {
                    g.expanded = false;
                }
            }
            set_reference(&mut opened, l)
        });
        let doc = RefCell::new(opened);
        let state = RefCell::new(crate::ui::canvas::CanvasState::default());
        let panel = RefCell::new(crate::ui::layers::LayersPanel {
            template_mode: true,
            ..Default::default()
        });
        let last: RefCell<Option<egui::Context>> = Default::default();
        crate::ui::preview::render(&path, egui::vec2(1100.0, 700.0), |ui| {
            let mut doc = doc.borrow_mut();
            let mut state = state.borrow_mut();
            if last.borrow().as_ref() != Some(ui.ctx()) {
                doc.for_each_layer_mut(|l| l.pixmap = None);
                if let Some(l) = reference_mut(&mut doc) {
                    let img = image::load_from_memory(l.data.as_ref().unwrap())
                        .unwrap()
                        .to_rgba8();
                    let side = ui.input(|i| i.max_texture_side) as u32;
                    let img = crate::render::downscale(&img, side);
                    let size = [img.width() as usize, img.height() as usize];
                    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    l.texture = Some(ui.ctx().load_texture(
                        "reference",
                        color,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                *state = crate::ui::canvas::CanvasState::default();
                state.fit_pending = true;
                *last.borrow_mut() = Some(ui.ctx().clone());
            }
            crate::document::shape::sync(ui.ctx(), &mut doc, true);
            let mut sel = reference.or(doc.layers.last().map(|n| n.id()));
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    ui.set_height(680.0);
                    crate::ui::layers::show(ui, &mut doc, &mut sel, &mut panel.borrow_mut());
                });
                ui.vertical(|ui| {
                    ui.set_width(780.0);
                    ui.set_height(680.0);
                    crate::ui::canvas::show(ui, &mut doc, &[], &mut sel, &mut state);
                });
            });
        });
    }
}
