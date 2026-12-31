//! The document as the model reads it, in JSON: the names and texts it holds are quoted, so
//! they can't be taken for anything but content. Lengths are in mm on the page, colors in
//! hex, or $name for one linked to a color variable, as the tools take them. However big the
//! document, a description stays under [`LIMIT`]: long texts are cut, then what still
//! doesn't fit is left out, and counted.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::check::{self, FindingKind};
use super::plugins::Here;
use super::template_shapes::TemplateShape;
use super::tools::Context;
use super::values::{cut, exact, setting_schema};
use crate::document::colors::{ColorField, Links};
use crate::document::gradient::Gradient;
use crate::document::shape::{self, ShapeKind};
use crate::document::text::{self, PathKind, TextAlign};
use crate::document::variables::{Kind, Variable};
use crate::document::{Document, Layer, MIN_PRINT_DPI, Node, Orientation, P2, background};
use crate::i18n::tr;
use crate::render;
use crate::render::effects::plugin::{Status, origin};
use crate::render::effects::repository::{self, Download, Entry, Repository, Saved, Version};
use crate::render::effects::{
    Effect, EffectInstance, Generator, ParamSpec, Params, color_to_hex, registry,
};
use crate::template::ElementKind;

/// Longest description, in characters.
pub const LIMIT: usize = 30_000;
/// Where names are cut, and in the list of layers their texts.
const NAME: usize = 80;
/// Shorter cuts, tried in turn when a list doesn't fit.
const CUTS: [usize; 4] = [NAME, 40, 20, 10];
/// Room for the list of variables, and for the list of the trim line's shapes.
const PART: usize = 5_000;
/// Room for the list of holes, each with its names.
const HOLES: usize = 8_000;
/// Longest text given in full.
const CONTENT: usize = 5_000;
/// Most points given of a line or polygon.
const POINTS: usize = 50;
/// Most fonts listed.
const FONTS: usize = 200;
/// Most effects, and most generators, named of a plugin on offer.
const PROVIDED: usize = 20;

/// The page, the trim line, the holes, the variables, the selection and every layer.
pub fn artwork(cx: &Context) -> String {
    let doc = &*cx.doc;
    let [width, height] = doc.page_mm();
    let page = json!({
        "size": format!("{:?}", doc.page).to_lowercase(),
        "width": mm(width),
        "height": mm(height),
        "orientation": match doc.orientation {
            Orientation::Landscape => "landscape",
            Orientation::Portrait => "portrait",
        },
        "background": background_fill(doc),
    });
    let mut out = Map::new();
    let units = "mm from the page's top left corner, y down; x and y are centers; \
                 layers from the bottom of the stack up";
    out.insert("units".into(), json!(units));
    out.insert("page".into(), page);
    out.insert(
        "panel".into(),
        json!(render::trim_box(cx.elements.iter()).map(placed)),
    );
    let list =
        |out: &mut Map<String, Value>, name: &str, (items, left_out): (Vec<Value>, usize)| {
            out.insert(name.into(), json!(items));
            if left_out > 0 {
                out.insert(format!("{name}_left_out"), json!(left_out));
            }
        };
    for (name, kind, room) in [
        ("trim_line", ElementKind::Outline, PART),
        ("holes", ElementKind::Holes, HOLES),
    ] {
        let shapes: Vec<&TemplateShape> = cx.shapes.iter().filter(|s| s.kind == kind).collect();
        list(&mut out, name, fitted(&shapes, room, &CUTS, template_shape));
    }
    let variables = fitted(&doc.variables, PART, &CUTS, variable);
    list(&mut out, "variables", variables);
    out.insert("selected".into(), json!(cx.selected));
    let rows = rows(&doc.layers);
    // What is around the list: its name and how many were left out.
    let room = LIMIT - length(&json!(out)) - 100;
    list(&mut out, "layers", fitted(&rows, room, &CUTS, brief));
    json!(out).to_string()
}

/// A layer or group in full, and what a group holds, in `room` characters: [`LIMIT`] at most,
/// and enough for one in short.
pub fn node(doc: &Document, id: u64, room: usize) -> String {
    let Some(node) = doc.node(id) else {
        return json!(null).to_string();
    };
    let row = Row {
        node,
        group: doc.path_of(id).and_then(|path| {
            let (_, parent) = path.split_last()?;
            doc.node_at(parent).map(Node::id)
        }),
        locked: doc.effectively_locked(id),
    };
    let mut out = brief(&row, NAME);
    let more = match node {
        Node::Group(g) => {
            let rows = rows_in(&g.children, Some(g.id), row.locked);
            let (items, left_out) = fitted(&rows, room - 1_000, &CUTS, brief);
            json!({"layers": items, "layers_left_out": left_out})
        }
        Node::Layer(l) => details(doc, l),
    };
    merge(&mut out, more);
    if length(&out) > room {
        out = brief(&row, NAME);
        merge(
            &mut out,
            json!({"note": "the rest is too long to be given here"}),
        );
    }
    out.to_string()
}

/// What the artwork check finds.
pub fn findings(cx: &Context) -> String {
    let found = check::artwork(cx.doc, cx.elements);
    if found.is_empty() {
        return "No problem found.".into();
    }
    let problem = |f: &check::Finding, _| {
        let text = match f.kind {
            FindingKind::TextOverHole => "letters are over a hole".to_owned(),
            FindingKind::TextOverTrim => "the trim line cuts through the text".to_owned(),
            FindingKind::LowResolution(dpi) => {
                format!("prints at {dpi:.0} DPI, under {MIN_PRINT_DPI:.0}: it may look blurry")
            }
            FindingKind::Missing => "its image file or its font wasn't found".to_owned(),
            FindingKind::OffPanel => "it is entirely outside the trim line".to_owned(),
        };
        json!({"id": f.layer, "problem": text})
    };
    let (items, left_out) = fitted(&found, LIMIT - 100, &CUTS[..1], problem);
    json!({"problems": items, "problems_left_out": left_out}).to_string()
}

/// The font families whose name has `search`, or why they can't be told yet.
pub fn fonts(cx: &Context, search: &str) -> Result<String, String> {
    let default = cx.fonts.default_family();
    let list = cx.fonts.with_families(|all| {
        let search = search.to_lowercase();
        let found: Vec<&String> = (all.iter())
            .filter(|f| f.to_lowercase().contains(&search))
            .collect();
        let shown = &found[..found.len().min(FONTS)];
        let (items, left_out) = fitted(shown, LIMIT - 500, &[200], |f, max| json!(cut(f, max)));
        json!({
            "default": default,
            "fonts": items,
            "fonts_left_out": left_out + found.len() - shown.len(),
        })
    });
    (list.map(|l| l.to_string())).ok_or_else(|| "the fonts are still being listed".into())
}

/// The effects and generators whose id, name or description has `search`, with their settings.
pub fn effects(search: &str) -> String {
    let (effects, generators) = (registry().all(), registry().generators());
    effects_of(effects.collect(), generators.collect(), search)
}

fn effects_of(effects: Vec<&dyn Effect>, generators: Vec<&dyn Generator>, search: &str) -> String {
    struct Entry<'a> {
        id: &'a str,
        name: &'a str,
        description: &'a str,
        settings: &'a [ParamSpec],
        /// None for one built in.
        plugin: Option<&'a str>,
    }
    let search = search.to_lowercase();
    let entry = |e: &Entry, max: usize| {
        let mut out = json!({"id": e.id, "name": cut(e.name, NAME)});
        if let Some(plugin) = e.plugin {
            out["plugin"] = json!(cut(plugin, NAME));
        }
        if max == NAME {
            let settings: Map<String, Value> = (e.settings.iter())
                .map(|s| (s.id.clone(), setting_schema(s)))
                .collect();
            merge(
                &mut out,
                json!({"description": cut(e.description, 200), "settings": settings}),
            );
        }
        out
    };
    let list = |all: Vec<Entry>| {
        let found: Vec<Entry> = (all.into_iter())
            .filter(|e| {
                [e.id, e.name, e.description]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&search))
            })
            .collect();
        // Without the settings when there are too many.
        fitted(&found, LIMIT / 2 - 200, &CUTS[..2], entry)
    };
    let effects = effects.iter().map(|e| Entry {
        id: e.id(),
        name: e.name(),
        description: e.description(),
        settings: e.params(),
        plugin: e.plugin(),
    });
    let (effects, effects_out) = list(effects.collect());
    let generators = generators.iter().map(|g| Entry {
        id: g.id(),
        name: g.name(),
        description: g.description(),
        settings: g.params(),
        plugin: g.plugin(),
    });
    let (generators, generators_out) = list(generators.collect());
    let short = |list: &[Value]| list.iter().any(|e| e.get("settings").is_none());
    let mut out = json!({
        "effects": effects,
        "effects_left_out": effects_out,
        "generators": generators,
        "generators_left_out": generators_out,
    });
    if short(&effects) || short(&generators) {
        let note = "too many to give their settings: search for those you need";
        merge(&mut out, json!({"note": note}));
    }
    out.to_string()
}

/// The plugins with `search` in them among the `lists` of the user's repositories, each with its
/// address, and what this computer has of them. The lists of `unread` others aren't known.
pub fn plugins(lists: &[(&str, &Repository)], unread: usize, here: &Here, search: &str) -> String {
    struct Offer<'a> {
        repository: &'a str,
        origin: String,
        plugin: &'a Entry,
        best: Option<(&'a Version, &'a Download)>,
    }
    let search = search.trim().to_lowercase();
    let mut found: Vec<Offer> = Vec::new();
    for (url, list) in lists {
        let offers = list.plugins.iter().map(|plugin| Offer {
            repository: &list.name,
            origin: origin(url),
            plugin,
            best: plugin.best(),
        });
        found.extend(offers.filter(|o| o.plugin.matches(o.best.map(|(v, _)| v), &search)));
    }
    // Those of no use here are the first left out.
    found.sort_by_key(|o| o.best.is_none());
    let paths = || here.files.iter().map(|f| &f.path);
    let hashes = repository::hashes(paths().map(PathBuf::as_path));
    let known = repository::known(&hashes, lists.iter().copied());
    let one = |o: &Offer, max: usize| {
        let p = o.plugin;
        let mut out = json!({
            "name": cut(&p.tr(&p.name), NAME),
            "repository": cut(o.repository, NAME),
        });
        if !p.description.is_empty() {
            let max = if max == NAME { 200 } else { max };
            out["description"] = json!(cut(&p.tr(&p.description), max));
        }
        if let Some((version, _)) = o.best {
            out["version"] = json!(cut(&version.version, NAME));
            for (what, names) in [
                ("effects", &version.effects),
                ("generators", &version.generators),
            ] {
                let shown = &names[..names.len().min(PROVIDED)];
                if !shown.is_empty() {
                    let shown = shown.iter().map(|name| cut(&p.tr(name), max));
                    out[what] = json!(shown.collect::<Vec<_>>());
                }
                if names.len() > PROVIDED {
                    out[format!("{what}_left_out")] = json!(names.len() - PROVIDED);
                }
            }
        } else {
            out["unavailable"] = json!("no version of it works with this app on this computer");
        }
        let file = o.best.map_or("", |(_, file)| file.file_name());
        match repository::installed_of(paths(), &known, &o.origin, p, file) {
            Some((path, version)) => {
                out["installed"] = version.map_or(json!(true), |v| json!(cut(&v, NAME)));
                out["state"] = json!(state(here, &path));
            }
            None => out["installed"] = json!(false),
        }
        out
    };

    let place = [
        tr!("MENU_TOOLS"),
        tr!("MENU_PLUGINS"),
        tr!("MANAGE_PLUGINS").trim_end_matches('.'),
        tr!("PLUGINS_AVAILABLE_TAB"),
    ];
    let mut out = json!({"the_user_installs_them_in": place.join(" > ")});
    if unread > 0 {
        out["repositories_that_can_t_be_read"] = json!(unread);
    }
    let copies: Vec<(&str, &Saved)> = (lists.iter())
        .filter_map(|(_, list)| Some((list.name.as_str(), list.saved.as_ref()?)))
        .collect();
    if !copies.is_empty() {
        let (copies, left_out) = fitted(&copies, PART, &CUTS[..1], |(name, saved), max| {
            let age = saved.at.elapsed().unwrap_or_default();
            json!({"repository": cut(name, max), "days_old": age.as_secs() / 86_400})
        });
        out["read_from_a_saved_copy"] = json!(copies);
        if left_out > 0 {
            out["read_from_a_saved_copy_left_out"] = json!(left_out);
        }
    }
    // What is around the list: its name, how many were left out and the note.
    let room = LIMIT - length(&out) - 200;
    let (plugins, left_out) = fitted(&found, room, &CUTS[..3], one);
    out["plugins"] = json!(plugins);
    if left_out > 0 {
        out["plugins_left_out"] = json!(left_out);
        out["note"] = json!("too many to give them all: search for what you need");
    }
    out.to_string()
}

/// What becomes of the installed plugin file `path`.
fn state(here: &Here, path: &Path) -> &'static str {
    if here.settings.is_disabled(path) {
        return "disabled by the user";
    }
    let file = here.files.iter().find(|f| f.path == path);
    match file.map(|f| &f.status) {
        Some(Status::Loaded { .. }) => "loaded",
        Some(Status::Waiting) => "waits for the user to allow it",
        // Not why: it can name the user's folders.
        Some(Status::Failed(_)) => "failed to load",
        Some(Status::Disabled) | None => "loaded at the next start",
    }
}

// ---- Lists that fit ----

/// `items` as `one` describes them, cutting texts at the first of `cuts` that makes them fit
/// in `room` characters; at the last one, as many as fit, and how many were left out.
fn fitted<T>(
    items: &[T],
    room: usize,
    cuts: &[usize],
    one: impl Fn(&T, usize) -> Value,
) -> (Vec<Value>, usize) {
    let mut out = Vec::new();
    for &max in cuts {
        out.clear();
        let mut used = 0;
        for item in items {
            let value = one(item, max);
            // And the comma after it.
            used += length(&value) + 1;
            if used > room {
                break;
            }
            out.push(value);
        }
        if out.len() == items.len() {
            break;
        }
    }
    let left_out = items.len() - out.len();
    (out, left_out)
}

fn length(value: &Value) -> usize {
    value.to_string().chars().count()
}

fn merge(into: &mut Value, more: Value) {
    if let (Value::Object(into), Value::Object(more)) = (into, more) {
        into.extend(more);
    }
}

/// Rounded to a hundredth, without an f32's noise.
fn mm(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

/// A box given by its corners, as its center and size.
fn placed((lo, hi): (P2, P2)) -> Value {
    json!({
        "x": mm((lo[0] + hi[0]) / 2.0),
        "y": mm((lo[1] + hi[1]) / 2.0),
        "width": mm(hi[0] - lo[0]),
        "height": mm(hi[1] - lo[1]),
    })
}

/// A shape of the template: its key, its names and the box around it.
fn template_shape(shape: &&TemplateShape, max: usize) -> Value {
    let mut out = json!({"t": shape.key, "element": cut(&shape.element, max)});
    if !shape.name.is_empty() {
        out["name"] = json!(cut(&shape.name, max));
    }
    if let Some(bounds) = shape.bounds() {
        merge(&mut out, placed(bounds));
    }
    if shape.circle().is_some() {
        out["round"] = json!(true);
    }
    let (radii, sharp) = shape.corners();
    if !radii.is_empty() {
        out["corner_radii"] = json!(radii.into_iter().take(8).map(mm).collect::<Vec<_>>());
    }
    if sharp > 0 {
        out["sharp_corners"] = json!(sharp);
    }
    if !shape.line.closed {
        out["open"] = json!(true);
    }
    out
}

fn variable(v: &Variable, max: usize) -> Value {
    let value = match v.value.kind() {
        Kind::Color => json!(v.value.color().map(hex)),
        Kind::Text => json!(v.value.text().map(|t| cut(t, max))),
        _ => json!(v.value.number()),
    };
    let mut out = json!({"name": cut(&v.name, NAME), "kind": v.value.kind(), "value": value});
    if let Some(formula) = &v.formula {
        merge(&mut out, json!({"formula": cut(formula, max)}));
    }
    out
}

// ---- Layers ----

/// A layer or group in the list.
struct Row<'a> {
    node: &'a Node,
    /// The group it is in.
    group: Option<u64>,
    /// It or a group it is in is locked.
    locked: bool,
}

fn rows(nodes: &[Node]) -> Vec<Row<'_>> {
    rows_in(nodes, None, false)
}

fn rows_in(nodes: &[Node], group: Option<u64>, locked: bool) -> Vec<Row<'_>> {
    let mut out = Vec::new();
    for node in nodes {
        let locked = locked || node.locked();
        out.push(Row {
            node,
            group,
            locked,
        });
        if let Node::Group(g) = node {
            out.extend(rows_in(&g.children, Some(g.id), locked));
        }
    }
    out
}

/// What a layer is.
pub fn kind(node: &Node) -> &'static str {
    let Node::Layer(l) = node else { return "group" };
    match l.shape.as_deref() {
        Some(_) if background::is_fixed(l) => "background",
        Some(s) if s.canvas => "canvas",
        Some(s) => match s.kind {
            ShapeKind::Path => "path",
            kind => shape_name(kind),
        },
        None if l.text.is_some() => "text",
        None => "image",
    }
}

/// The name the tools give a kind of shape.
pub fn shape_name(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Rectangle => "rectangle",
        ShapeKind::Ellipse => "ellipse",
        ShapeKind::Line => "line",
        ShapeKind::Polyline => "polyline",
        ShapeKind::Polygon => "polygon",
        ShapeKind::RegularPolygon => "regular_polygon",
        ShapeKind::Star => "star",
        ShapeKind::Path => "path",
    }
}

/// A layer or group in short, its name and text cut at `max` characters. What is as usual
/// is left out.
fn brief(row: &Row, max: usize) -> Value {
    let node = row.node;
    let mut out = json!({"id": node.id(), "kind": kind(node)});
    // Or the model tells the user to check it (see `background::sync`).
    if matches!(node, Node::Layer(l) if background::is_fixed(l)) {
        out["shape"] = json!(
            "the app keeps it on the trim line, if that is closed, grown by the bleed set in Preferences"
        );
    }
    if let Some(group) = row.group {
        out["group"] = json!(group);
    }
    let (name, opacity, blend) = match node {
        Node::Group(g) => {
            let mut ids = Vec::new();
            leaf_corners(node, &mut ids);
            if let Some(first) = ids.first() {
                let at = |k: usize, pick: fn(f32, f32) -> f32| {
                    ids.iter().fold(first[k], |v, p| pick(v, p[k]))
                };
                let lo = [at(0, f32::min), at(1, f32::min)];
                let hi = [at(0, f32::max), at(1, f32::max)];
                merge(&mut out, placed((lo, hi)));
            }
            (Some(g.name.as_str()), g.opacity, g.blend)
        }
        Node::Layer(l) => {
            let [x, y] = l.transform.center.map(mm);
            let size = match l.shape.as_deref() {
                Some(s) => s.geometry_size(),
                None => l.size_mm(),
            };
            let [width, height] = size.map(mm);
            merge(
                &mut out,
                json!({"x": x, "y": y, "width": width, "height": height}),
            );
            if l.transform.rotation_deg != 0.0 {
                out["rotation"] = json!(mm(l.transform.rotation_deg));
            }
            let content = l.text.as_deref().map(|t| t.content.as_str());
            if let Some(content) = content {
                out["content"] = json!(cut(content, max));
            }
            // A text's name says the same, unless it was renamed.
            let named = content.is_none_or(|c| l.name != text::auto_name(c));
            (named.then_some(l.name.as_str()), l.opacity, l.blend)
        }
    };
    if let Some(name) = name {
        out["name"] = json!(cut(name, max));
    }
    if opacity != 1.0 {
        out["opacity"] = json!(mm(opacity));
    }
    if !blend.is_normal() {
        out["blend"] = json!(blend);
    }
    if !node.visible() {
        out["visible"] = json!(false);
    }
    if row.locked {
        out["locked"] = json!(true);
    }
    if node.clip() {
        out["clipped_to_the_one_below"] = json!(true);
    }
    out
}

/// The corners of the layers in `node`.
fn leaf_corners(node: &Node, out: &mut Vec<P2>) {
    match node {
        Node::Group(g) => g.children.iter().for_each(|n| leaf_corners(n, out)),
        Node::Layer(l) => out.extend(l.corners()),
    }
}

/// What [`brief`] doesn't say of a layer.
fn details(doc: &Document, layer: &Layer) -> Value {
    let vars = &doc.variables;
    let mut out = json!({
        "flip_x": layer.transform.flip_x,
        "flip_y": layer.transform.flip_y,
        "effects": layer.effects.iter().map(|e| effect(vars, e)).collect::<Vec<_>>(),
        "effect_px_in_mm": (f64::from(layer.effect_px_mm()) * 1e4).round() / 1e4,
    });
    if let Some(t) = layer.text.as_deref() {
        let outline = if t.outline {
            let link = link(&layer.color_links, ColorField::TextOutline);
            json!({
                "color": color(vars, t.outline_color, link),
                "width": mm(text::em_to_mm(layer, t.outline_width)),
            })
        } else {
            json!({"none": true})
        };
        let text_link = link(&layer.color_links, ColorField::Text);
        let fill = match (&t.pattern, &t.gradient) {
            (Some(_), _) => json!({"image_pattern": true}),
            (None, Some(g)) => json!({"gradient": gradient(vars, g)}),
            _ => json!({"color": color(vars, t.color, text_link)}),
        };
        merge(
            &mut out,
            json!({
                "content": match t.content.chars().count() > CONTENT {
                    true => format!("{}...", t.content.chars().take(CONTENT).collect::<String>()),
                    false => t.content.clone(),
                },
                "font": cut(&t.family, NAME),
                "bold": t.bold,
                "italic": t.italic,
                "size_pt": mm(text::size_pt(layer)),
                "align": match t.align {
                    TextAlign::Left => "left",
                    TextAlign::Center => "center",
                    TextAlign::Right => "right",
                },
                "letter_spacing": mm(t.letter_spacing),
                "line_height": mm(t.line_height),
                "fill": fill,
                "outline": outline,
            }),
        );
        match t.path.kind {
            PathKind::Straight => {}
            PathKind::Arc => out["arc"] = json!(mm(t.path.bend)),
            PathKind::Circle => out["follows"] = json!("a circle"),
            PathKind::Shape => out["follows"] = json!({"id": t.path.shape}),
        }
        if !layer.text_state.missing.is_empty() {
            let missing: String = layer.text_state.missing.iter().take(NAME).collect();
            out["characters_no_font_has"] = json!(missing);
        }
    }
    if let Some(s) = layer.shape.as_deref() {
        let stroke = match &s.stroke_gradient {
            Some(g) => json!({"gradient": gradient(vars, g)}),
            None => {
                let link = link(&layer.color_links, ColorField::Stroke);
                json!({"color": color(vars, s.stroke_color, link)})
            }
        };
        let mut stroke = if s.stroke {
            stroke
        } else {
            json!({"none": true})
        };
        if s.stroke {
            stroke["width"] = json!(mm(s.stroke_width));
        }
        out["stroke"] = stroke;
        if s.kind.can_fill() {
            out["fill"] = match (s.fill, &s.fill_pattern, &s.fill_generator, &s.fill_gradient) {
                (false, ..) => json!({"none": true}),
                (_, Some(_), ..) => json!({"image_pattern": true}),
                (_, _, Some(g), _) => json!({"generator": effect(vars, g)}),
                (_, _, _, Some(g)) => json!({"gradient": gradient(vars, g)}),
                _ => {
                    let link = link(&layer.color_links, ColorField::Fill);
                    json!({"color": color(vars, s.fill_color, link)})
                }
            };
        }
        match s.kind {
            ShapeKind::Rectangle => out["corner_radius"] = json!(mm(s.corner_radius)),
            ShapeKind::RegularPolygon | ShapeKind::Star => out["sides"] = json!(s.sides),
            _ if background::is_fixed(layer) => {}
            k if k.has_points() && s.points.len() <= POINTS => {
                let points = shape::page_points(layer);
                out["points"] = json!(points.iter().map(|p| p.map(mm)).collect::<Vec<_>>());
            }
            k if k.has_points() => out["point_count"] = json!(s.points.len()),
            _ => {}
        }
    }
    if let Some(s) =
        (layer.shape.as_deref()).filter(|s| s.kind.has_points() && !background::is_fixed(layer))
    {
        let corners = (0..s.points.len()).filter_map(|i| s.corner_at(i).filter(|c| c.first == i));
        let (sharp, rounded): (Vec<_>, Vec<_>) = corners
            .filter(shape::Corner::is_marked)
            .partition(|c| c.radius == 0.0);
        out["sharp_corners"] = json!(sharp.len());
        if !rounded.is_empty() {
            let mut radii: Vec<f64> = rounded.iter().map(|c| mm(c.radius)).collect();
            radii.sort_by(f64::total_cmp);
            radii.dedup();
            radii.truncate(POINTS);
            out["rounded_corners"] = json!({"count": rounded.len(), "radii": radii});
        }
    }
    if let Some(dpi) = layer.print_dpi() {
        out["dpi"] = json!(dpi.round());
    }
    if layer.broken {
        out["missing"] = json!("its image file or its font wasn't found");
    }
    let mut linked: Map<String, Value> = (layer.bindings.iter())
        .map(|(field, formula)| (field.key(), json!(cut(formula, NAME))))
        .collect();
    if let Some(name) = layer.text.as_ref().and_then(|t| t.link.as_deref()) {
        linked.insert("content".into(), json!(format!("${}", cut(name, NAME))));
    }
    if !linked.is_empty() {
        out["linked"] = json!(linked);
    }
    out
}

fn link(links: &Links, field: ColorField) -> Option<&str> {
    links.get(&field).map(String::as_str)
}

/// `#rrggbb`, with the opacity when it isn't opaque.
fn hex(color: [u8; 4]) -> String {
    let mut hex = color_to_hex(color);
    if color[3] == 255 {
        hex.truncate(7);
    }
    hex
}

/// A color as the tools take it: the variable it is linked to, if there still is one.
fn color(vars: &[Variable], color: [u8; 4], link: Option<&str>) -> String {
    let there = |name: &&str| {
        let found = vars.iter().find(|v| v.name == *name);
        found.is_some_and(|v| v.value.color().is_some())
    };
    match link.filter(there) {
        Some(name) => format!("${}", cut(name, NAME)),
        None => hex(color),
    }
}

fn gradient(vars: &[Variable], g: &Gradient) -> Value {
    let stops: Vec<Value> = (g.stops.iter())
        .map(|s| json!({"at": mm(s.pos), "color": color(vars, s.color, s.link.as_deref())}))
        .collect();
    json!({"kind": g.kind, "angle": mm(g.angle), "stops": stops})
}

/// The page's background.
fn background_fill(doc: &Document) -> Value {
    if doc.background_pattern.is_some() {
        return json!({"image_pattern": true});
    }
    if let Some(g) = &doc.background_gradient {
        return json!({"gradient": gradient(&doc.variables, g)});
    }
    let [r, g, b] = doc.background;
    json!({"color": color(&doc.variables, [r, g, b, 255], doc.background_link.as_deref())})
}

/// An effect or generator with its settings.
fn effect(vars: &[Variable], inst: &EffectInstance) -> Value {
    let mut out = json!({"id": cut(&inst.effect, 200)});
    match registry().params_of(&inst.effect) {
        Some(specs) => {
            let mut settings = Params::new(specs, &inst.params).resolved();
            // Without an f32's noise, which could take one out of its range.
            for value in settings
                .as_object_mut()
                .into_iter()
                .flat_map(Map::values_mut)
            {
                if let Some(v) = value.as_f64().filter(|_| value.is_f64()) {
                    *value = json!(exact(v as f32));
                }
            }
            for (id, name) in &inst.links {
                if let Some(c) = settings[id]
                    .as_str()
                    .and_then(crate::render::effects::color_from_hex)
                {
                    settings[id] = json!(color(vars, c, Some(name)));
                }
            }
            out["settings"] = settings;
        }
        None => out["missing"] = json!("its plugin isn't installed"),
    }
    if !inst.enabled {
        out["enabled"] = json!(false);
    }
    out
}

/// These ids as a list, as many as fit.
pub fn ids(ids: &[u64]) -> String {
    let (shown, left_out) = fitted(ids, 2_000, &CUTS[..1], |id, _| json!(id));
    let more = if left_out > 0 { ", and others" } else { "" };
    format!("{}{more}", json!(shown))
}

/// A layer's name on one line, to show or to quote.
pub fn name(node: &Node) -> String {
    let name = match node {
        Node::Group(g) => &g.name,
        Node::Layer(l) => &l.name,
    };
    cut(name, NAME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    /// An effect or generator of the plugin named, or one built in.
    struct From(Option<String>);

    impl Effect for From {
        fn id(&self) -> &str {
            "some.effect"
        }
        fn name(&self) -> &str {
            "Some"
        }
        fn params(&self) -> &[ParamSpec] {
            &[]
        }
        fn plugin(&self) -> Option<&str> {
            self.0.as_deref()
        }
        fn apply(&self, _: &mut RgbaImage, _: &Params, _: f32) -> Result<(), String> {
            Ok(())
        }
    }

    impl Generator for From {
        fn id(&self) -> &str {
            "some.generator"
        }
        fn name(&self) -> &str {
            "Some"
        }
        fn params(&self) -> &[ParamSpec] {
            &[]
        }
        fn plugin(&self) -> Option<&str> {
            self.0.as_deref()
        }
        fn generate(&self, _: &mut RgbaImage, _: &Params, _: f32) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn effects_name_the_plugin_they_come_from() {
        let from = [
            From(Some("Halftone".into())),
            From(Some("\"long\"\n".repeat(200))),
            From(None),
        ];
        let effects = from.iter().map(|f| f as &dyn Effect).collect();
        let generators = from.iter().map(|f| f as &dyn Generator).collect();
        let text = effects_of(effects, generators, "some");
        let all: Value = serde_json::from_str(&text).unwrap();
        for list in ["effects", "generators"] {
            let plugin = |i: usize| all[list][i].get("plugin").and_then(Value::as_str);
            assert_eq!(plugin(0), Some("Halftone"), "{list}");
            let long = plugin(1).unwrap();
            assert!(long.chars().count() == NAME + 3 && !long.contains('\n'));
            // A built-in one says nothing of it.
            assert_eq!(plugin(2), None);
        }
    }
}
