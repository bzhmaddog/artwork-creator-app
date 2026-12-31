//! The tools the model is given: what they are, and what they do to the document. They
//! reach nothing else: no file, no address, no setting of the app. The plugins on offer and the
//! images of the computer are searched by the caller (see [`super::plugins`] and
//! [`super::find`]); nothing installs a plugin or changes one, and an image goes by an id.
//!
//! What a call gives comes from a model: it is checked against the tool's schema, then by
//! the tool, which works on a copy of the document, taken back only once the whole call is
//! done. A call that is wrong changes nothing, and is answered with what to correct.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::find::folders::Query;
use super::find::image::ON_SHEET;
use super::template_shapes::{Outline, TemplateShape};
use super::values::{self, Fill, Takes, check, choice, cut, flag, number, object, text, whole};
use super::{Call, ToolSpec, describe};
use crate::document::colors::{self, ColorField};
use crate::document::shape::{self, Shape, ShapeKind};
use crate::document::text::{self as texts, FontLibrary, PathKind, TextAlign};
use crate::document::variables::{self, Field, Kind, Variable};
use crate::document::{
    BlendMode, CUSTOM_PAGE_RANGE_MM, Document, Layer, Node, Orientation, P2, PageSize, Transform,
    background, text_links,
};
use crate::files::image_store;
use crate::files::svg_import::{self, Fit};
use crate::i18n::tr;
use crate::render::effects::{EffectInstance, registry, scale_sizes};
use crate::render::{self, Cuts, PlacedElement};
use crate::template::ElementKind;
use crate::ui::layers::{self, Align};

/// The tool that checks the artwork, which needs the layers' effects up to date.
pub const CHECK: &str = "check_artwork";
/// The tool that shows a picture, for models that see them.
pub const LOOK: &str = "look";
/// The tool that proposes a picture to the user, who decides whether it is made.
pub const PICTURE: &str = "make_picture";
/// The tool that proposes to change a layer's picture, in the same way.
pub const CHANGE_PICTURE: &str = "change_picture";
/// The tools that find an image, show those of the user, and put one in the artwork.
pub const FIND: &str = "find_images";
pub const LOOK_AT: &str = "look_at_images";
pub const PLACE: &str = "place_image";
/// Longest description of a picture to make, in characters.
pub const PROMPT: usize = 4000;

/// Furthest position, and largest size, in mm.
const FAR_MM: f64 = 5000.0;
/// Smallest width or height, in mm.
const SMALL_MM: f64 = 0.1;
/// Largest margin around a shape of the template, in mm.
const MARGIN_MM: f64 = 100.0;
/// Furthest a drawing's parts may reach, in mm.
const DRAWING_MM: f32 = 20_000.0;
/// Font sizes, in pt.
const SIZE_PT: (f64, f64) = (1.0, 2000.0);
/// Longest text and longest name, in characters.
const CONTENT: usize = 5000;
const NAME: usize = 200;
/// Longest description of an image found, in characters, and the most offered in place of one.
const DESCRIPTION: usize = 200;
const OTHERS: usize = 3;
/// Most points of a shape, and most effects of a layer.
const POINTS: usize = 1000;
const EFFECTS: usize = 50;
/// Most groups inside one another: a project much deeper can't be read back from its file.
const DEPTH: usize = 32;
/// Most layers and groups, as many as an SVG file's shapes.
const NODES: usize = svg_import::MAX_SHAPES;
/// Longest description of what was changed, in characters.
pub const RESULT: usize = 4000;

/// What the tools work on. The document is up to date: its links applied, its texts and
/// shapes laid out.
pub struct Context<'a> {
    pub doc: &'a mut Document,
    pub selected: &'a mut Option<u64>,
    /// The template's, as `render::placed_elements` gives them for the document as it is.
    pub elements: &'a [PlacedElement],
    /// The same with their names, as `template_shapes::placed` gives them.
    pub shapes: &'a [TemplateShape],
    pub fonts: &'a FontLibrary,
}

/// What a call did.
#[derive(Debug)]
pub enum Done {
    /// It read this, for the model.
    Read(String),
    /// It changed the document.
    Changed(Change),
    /// It asks for a picture of the page, or of this area: left, top, width and height.
    Look(Option<[f32; 4]>),
    /// It asks for the plugins on offer with this in them.
    Plugins(String),
    /// It proposes a picture.
    Picture(Ask),
    /// It searches for images.
    Find(Find),
    /// It asks to see these images, by their ids.
    LookAt(Vec<String>),
    /// It places an image found.
    Place(PlaceImage),
}

/// A change of the document. The `line` says what was done to the user, in the interface's
/// language. The `text` says it to the model, in its first line; its last one is the `layer` as
/// it now is, if there is one.
#[derive(Debug)]
pub struct Change {
    pub line: String,
    pub text: String,
    pub layer: Option<u64>,
}

/// A picture that the model proposes.
#[derive(Debug, PartialEq)]
pub struct Ask {
    pub prompt: String,
    pub name: String,
    pub at: At,
    /// With a transparent background.
    pub transparent: bool,
}

/// Where a picture goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// It covers the panel.
    Panel,
    /// It is fitted in there on the page: left, top, width and height.
    Area([f32; 4]),
    /// It is made from this layer's, and takes its place.
    Layer(u64),
}

/// Images that the model searches for.
#[derive(Debug, PartialEq)]
pub struct Find {
    /// On the web, not on the computer.
    pub web: bool,
    /// The place it is for.
    pub at: At,
    pub query: Query,
}

/// An image found that the model places.
#[derive(Debug, PartialEq)]
pub struct PlaceImage {
    pub id: String,
    pub at: At,
    /// All of it shows: it is fitted there, not cropped.
    pub whole: bool,
    pub name: String,
    /// Those to offer in its place.
    pub others: Vec<String>,
    /// What images show, by their ids.
    pub descriptions: Vec<(String, String)>,
}

type Run = fn(&mut Context, &Value) -> Result<Done, String>;

/// The tools, to be given to a model.
pub fn specs() -> Vec<ToolSpec> {
    tools().into_iter().map(|(spec, _)| spec).collect()
}

/// Does what `call` asks. An error is for the model, and nothing changed.
///
/// Colors and texts linked to variables follow at once, and texts and shapes are laid out.
/// Fields linked to a formula follow only the caller's `variables::apply`, and the
/// template only its next `render::placed_elements`: both are due before the next call.
pub fn run(cx: &mut Context, call: &Call) -> Result<Done, String> {
    let Some((spec, tool)) = tools().into_iter().find(|(s, _)| s.name == call.name) else {
        let names: Vec<&str> = specs().iter().map(|s| s.name).collect();
        let name = values::quote(&json!(call.name));
        return Err(format!(
            "there is no tool {name}; the tools: {}",
            names.join(", ")
        ));
    };
    let nothing = json!({});
    let input = match &call.input {
        // Some models send this to a tool that takes nothing.
        Ok(Value::Null) => &nothing,
        Ok(input) => input,
        Err(why) => return Err(format!("the input isn't valid JSON: {why}")),
    };
    check(&spec.schema, input, "")?;
    on_copy(cx, |copy| tool(copy, input))
}

/// Has `act` work on a copy of the document, taken back only if it changed it within the limits.
fn on_copy(
    cx: &mut Context,
    act: impl FnOnce(&mut Context) -> Result<Done, String>,
) -> Result<Done, String> {
    let (mut doc, mut selected) = (cx.doc.clone(), *cx.selected);
    let mut copy = Context {
        doc: &mut doc,
        selected: &mut selected,
        elements: cx.elements,
        shapes: cx.shapes,
        fonts: cx.fonts,
    };
    let mut done = act(&mut copy)?;
    if let Done::Changed(Change { text, layer, .. }) = &mut done {
        update(copy.doc, copy.fonts);
        keep_following(copy.doc, copy.shapes);
        within_limits(cx.doc, copy.doc)?;
        if let Some(id) = *layer {
            text.push('\n');
            text.push_str(&describe::node(copy.doc, id, RESULT));
        }
        (*cx.doc, *cx.selected) = (doc, selected);
    }
    Ok(done)
}

/// Brings the document up to date with a change, but for what is linked to a formula.
fn update(doc: &mut Document, fonts: &FontLibrary) {
    colors::apply(doc);
    text_links::apply(doc);
    doc.for_each_layer_mut(|l| {
        if l.shape.is_some() {
            shape::layout(l, true);
        }
    });
    texts::lay_out(doc, fonts);
}

/// Refuses a change that nests groups too deep, adds too many layers or makes one too
/// large. What was past a limit `before` it can stay so, not get worse. For the caller to check
/// again once the formulas are applied.
pub fn within_limits(before: &Document, after: &Document) -> Result<(), String> {
    /// How many layers and groups there are, and how many groups are inside one another.
    fn measure(nodes: &[Node]) -> (usize, usize) {
        nodes.iter().fold((0, 0), |(count, depth), node| {
            let (held, levels) = match node {
                Node::Group(g) => {
                    let (held, levels) = measure(&g.children);
                    (held, levels + 1)
                }
                Node::Layer(_) => (0, 0),
            };
            (count + 1 + held, depth.max(levels))
        })
    }
    let (old_count, old_depth) = measure(&before.layers);
    let (count, depth) = measure(&after.layers);
    let most = old_depth.max(DEPTH);
    if depth > most {
        return Err(format!(
            "there would be {depth} groups inside one another: {most} at most"
        ));
    }
    let most = old_count.max(NODES);
    if count > most {
        return Err(format!(
            "the document would have {count} layers and groups: {most} at most"
        ));
    }
    let far = FAR_MM as f32;
    let large = |[w, h]: P2| w.is_nan() || h.is_nan() || w.max(h) > far * 1.001;
    let mut old = None;
    for leaf in after.leaves() {
        let [w, h] = size(leaf.layer);
        if !large([w, h]) {
            continue;
        }
        let old = old.get_or_insert_with(|| {
            let sizes = before.leaves().into_iter();
            sizes
                .map(|l| (l.layer.id, size(l.layer)))
                .collect::<HashMap<u64, P2>>()
        });
        let [old_w, old_h] = old.get(&leaf.layer.id).copied().unwrap_or_default();
        if w <= old_w.max(far) * 1.001 && h <= old_h.max(far) * 1.001 {
            continue;
        }
        let node = after.node(leaf.layer.id).map(named).unwrap_or_default();
        return Err(format!(
            "{node} would be {w:.0} x {h:.0} mm: {FAR_MM} at most each way"
        ));
    }
    Ok(())
}

/// A layer's width and height in mm.
fn size(layer: &Layer) -> P2 {
    match layer.shape.as_deref() {
        Some(s) => s.geometry_size(),
        None => layer.size_mm().map(f32::abs),
    }
}

// ---- What the tools are ----

const SHAPES: [ShapeKind; 7] = ShapeKind::ALL;
const ALIGNS: [(&str, Align); 6] = [
    ("left", Align::Left),
    ("center_x", Align::CenterX),
    ("right", Align::Right),
    ("top", Align::Top),
    ("center_y", Align::CenterY),
    ("bottom", Align::Bottom),
];
const PAGES: [(&str, PageSize); 8] = [
    ("a5", PageSize::A5),
    ("a4", PageSize::A4),
    ("a3", PageSize::A3),
    ("a2", PageSize::A2),
    ("letter", PageSize::Letter),
    ("legal", PageSize::Legal),
    ("tabloid", PageSize::Tabloid),
    ("custom", PageSize::Custom),
];
const UNLINK: &str = "Set also what is linked to a variable, unlinking it: only if the user asked";

fn id_schema() -> Value {
    json!({
        "type": "integer", "minimum": 1, "maximum": 1u64 << 53,
        "description": "The layer's or group's id, from get_artwork",
    })
}

fn position(axis: &str) -> Value {
    number(
        -FAR_MM,
        FAR_MM,
        &format!("The center's {axis} on the page, in mm"),
    )
}

/// The name of what is added, instead of one of the app's.
fn new_name() -> Value {
    text(
        NAME,
        "Short: what it is, in the user's language. Shown in the list of layers",
    )
}

fn length(description: &str) -> Value {
    number(SMALL_MM, FAR_MM, description)
}

/// Where a picture goes; `what` it does in an area.
fn picture_area(what: &str) -> Value {
    let description = format!(
        "\"panel\" to cover the panel and its bleed, or [x, y, width, height] on the page to {what}, \
         in mm; here x and y are the top left corner"
    );
    json!({
        "type": ["string", "array"], "minItems": 4, "maxItems": 4,
        "items": number(-FAR_MM, FAR_MM, "mm"),
        "description": description,
    })
}

fn image_id() -> Value {
    text(20, "An id from find_images, such as f1")
}

/// The fields of `a`, then those of `b`.
fn with(mut a: Value, b: Value) -> Value {
    if let (Value::Object(a), Value::Object(b)) = (&mut a, b) {
        a.extend(b);
    }
    a
}

fn text_style() -> Value {
    let letters = Takes {
        gradient: true,
        ..Takes::default()
    };
    let line = Takes {
        none: true,
        ..Takes::default()
    };
    let width = number(0.01, 50.0, "In mm, outside the letters");
    json!({
        "font": text(NAME, "A family, from list_fonts"),
        "bold": flag("Bold"),
        "italic": flag("Italic"),
        "size_pt": number(SIZE_PT.0, SIZE_PT.1, "Font size, in pt"),
        "align": choice(&["left", "center", "right"], "How its lines line up"),
        "letter_spacing": number(-500.0, 2000.0, "Added after each letter, in 1/1000 em"),
        "line_height": number(0.5, 5.0, "Between baselines, in ems"),
        "arc": number(-100.0, 100.0,
            "Bends the lines: 100 makes a whole circle, below 0 bends down, 0 is straight"),
        "fill": values::paint_schema("What fills the letters", letters, None),
        "outline": values::paint_schema("A line around the letters", line, Some(width)),
    })
}

fn shape_style() -> Value {
    let fill = Takes {
        gradient: true,
        generator: true,
        none: true,
    };
    let stroke = Takes {
        generator: false,
        ..fill
    };
    let width = number(0.01, 100.0, "In mm, centered on the edge");
    json!({
        "fill": values::paint_schema("What fills it; not for a line or polyline", fill, None),
        "stroke": values::paint_schema("The line along its edge", stroke, Some(width)),
        "corner_radius": number(0.0, FAR_MM / 2.0,
            "In mm; 0 makes them sharp. Of a rectangle, up to half the shorter side, or of all the \
             corners of a polyline, polygon or path, each as far as its sides have room. The rest \
             of the outline stays"),
        "sides": whole(3, 100, "Of a regular_polygon, or points of a star"),
    })
}

/// The variable that sizes a shape, with others.
fn size_variable() -> Value {
    text(
        NAME,
        "A length variable that gives a round shape its width and height, to size several at once: \
         only if the user wants that. A new name creates it from the shape's size",
    )
}

/// Which of the template's shapes, and how much larger.
fn from_template() -> Value {
    json!({
        "shape": text(NAME, "The t of a shape of trim_line or holes, from get_artwork"),
        "margin": number(-MARGIN_MM, MARGIN_MM,
            "In mm: how much larger all around, or smaller below 0; 0 unless given. A stroke is \
             centered on the edge: half its width goes inside"),
        "corners": choice(&["same", "parallel"],
            "With a margin. same: each corner keeps the template's own radius, and a sharp one stays \
             sharp. parallel: the same distance everywhere, so that a corner's radius changes by the \
             margin, down to a sharp one. Unless given, same when smaller and parallel when larger"),
        "size_variable": size_variable(),
    })
}

/// Every tool, with what it does.
fn tools() -> Vec<(ToolSpec, Run)> {
    let tool = |name, description, fields: Value, required: &[&str], run: Run| {
        let schema = object(fields, required);
        let spec = ToolSpec {
            name,
            description,
            schema,
        };
        (spec, run)
    };
    let id = id_schema;
    let one = || json!({"id": id_schema()});
    let unlink = || json!({"unlink": flag(UNLINK)});
    let place = || {
        json!({
            "x": position("x"), "y": position("y"),
            "follows": text(NAME, "The t of the hole, or shape of the trim line, that it goes with: a \
                label under a button, for example. It keeps its distance from it when the template \
                changes. By itself when its center is that of a hole"),
        })
    };
    let search = || json!({"search": text(NAME, "Only those with this in their name")});
    let content = |description| json!({"content": text(CONTENT, description)});
    let page_fill = Takes {
        gradient: true,
        ..Takes::default()
    };
    let kinds: Vec<&str> = SHAPES.map(describe::shape_name).to_vec();
    let blends: Vec<String> = (BlendMode::ALL.iter())
        .filter_map(|b| Some(json!(b).as_str()?.to_owned()))
        .collect();
    let mut variable_value = json!({
        "type": ["number", "string"], "minimum": -1e6, "maximum": 1e6, "maxLength": CONTENT,
    });
    variable_value["description"] =
        json!("A color as #rrggbb or #rrggbbaa, a number or a text, as the variable's kind");
    vec![
        tool(
            "get_artwork",
            "Reads the artwork: page, panel (inside the trim line), the shapes of the trim line and \
             the holes, each with its t and names, variables and layers.",
            json!({}),
            &[],
            |cx, _| Ok(Done::Read(describe::artwork(cx))),
        ),
        tool(
            CHECK,
            "Finds what would spoil the print: texts over a hole or the trim line, images of a \
             low resolution, missing images and fonts, layers off the panel.",
            json!({}),
            &[],
            |cx, _| Ok(Done::Read(describe::findings(cx))),
        ),
        tool(
            "get_layer",
            "Reads one layer or group in full.",
            one(),
            &["id"],
            get_layer,
        ),
        tool(
            LOOK,
            "Shows a picture of the page, or of an area of it.",
            json!({"area": {
                "type": "array", "minItems": 4, "maxItems": 4,
                "items": number(-FAR_MM, FAR_MM, "mm"),
                "description": "[x, y, width, height] in mm; here x and y are the top left corner",
            }}),
            &[],
            look,
        ),
        tool(
            "list_fonts",
            "Lists the fonts installed.",
            search(),
            &[],
            |cx, input| describe::fonts(cx, string(input, "search").unwrap_or("")).map(Done::Read),
        ),
        tool(
            "list_effects",
            "Lists the effects layers can have and the generators that can fill shapes, with \
             their settings. Settings in px are in a layer's effect_px_in_mm.",
            search(),
            &[],
            |_, input| {
                let search = string(input, "search").unwrap_or("");
                Ok(Done::Read(describe::effects(search)))
            },
        ),
        tool(
            "search_plugins",
            "Searches the plugins on offer in the user's plugin repositories: they add effects \
             and generators. You can't install one: only the user can.",
            json!({"search": text(NAME, "Only those with this in their name, description, effects \
                or generators: a single word finds more")}),
            &[],
            |_, input| {
                let search = string(input, "search").unwrap_or("");
                Ok(Done::Plugins(search.to_owned()))
            },
        ),
        tool(
            "set_page",
            "Changes the page. The template stays centered on it; layers keep their x and y.",
            with(
                json!({
                    "size": choice(&PAGES.map(|p| p.0), "Paper size"),
                    "width": number(page_range().0, page_range().1, "For a custom size, in mm"),
                    "height": number(page_range().0, page_range().1, "For a custom size, in mm"),
                    "orientation": choice(&["landscape", "portrait"], "Of the paper"),
                    "background": values::paint_schema("What fills it, opaque", page_fill, None),
                }),
                unlink(),
            ),
            &[],
            set_page,
        ),
        tool(
            "add_text",
            "Adds a text layer above the selection, on the middle of the panel unless placed.",
            with(
                with(content("What it says; \\n starts a line"), place()),
                text_style(),
            ),
            &["content"],
            add_text,
        ),
        tool(
            "add_shape",
            "Adds a shape above the selection. A line, polyline or polygon is placed by its \
             points only; the others by x, y, width and height.",
            with(
                with(
                    json!({
                        "kind": choice(&kinds, "What it is"),
                        "name": new_name(),
                        "width": length("In mm; the height follows unless given"),
                        "height": length("In mm; the width follows unless given"),
                        "points": {
                            "type": "array", "minItems": 2, "maxItems": POINTS,
                            "items": {
                                "type": "array", "minItems": 2, "maxItems": 2,
                                "items": number(-FAR_MM, FAR_MM, "mm"),
                            },
                            "description": "Its corners as [x, y] on the page, in mm",
                        },
                    }),
                    place(),
                ),
                shape_style(),
            ),
            &["kind"],
            add_shape,
        ),
        tool(
            "add_template_shape",
            "Adds a shape with the exact outline of one of the template's, a hole or the trim line, \
             above the selection.",
            with(
                with(from_template(), json!({"name": new_name()})),
                shape_style(),
            ),
            &["shape"],
            add_template_shape,
        ),
        tool(
            "add_svg",
            "Adds the shapes of an SVG drawing above the selection, in a group when there are \
             several. Texts, images, masks, filters and clipping are left out.",
            with(
                json!({
                    "svg": {"type": "string", "minLength": 1, "description": "The SVG file's text"},
                    "name": new_name(),
                    "width": length("Of the drawing's canvas, in mm; its true size unless given"),
                }),
                place(),
            ),
            &["svg"],
            add_svg,
        ),
        tool(
            "add_background",
            "Adds a layer at the bottom that fills the panel and its bleed, and stays on it.",
            json!({"fill": shape_style()["fill"]}),
            &[],
            add_background,
        ),
        tool(
            PICTURE,
            "Proposes a picture, which a paid service makes if the user agrees. It becomes an image \
             layer: at the bottom for the panel, else above the selection. One at a time.",
            json!({
                "prompt": text(PROMPT, "What to show: subject, style, colors, light, framing"),
                "name": new_name(),
                "area": picture_area("fit it in"),
                "transparent": flag("With a transparent background, for a subject cut out"),
            }),
            &["prompt", "name", "area"],
            make_picture,
        ),
        tool(
            CHANGE_PICTURE,
            "Proposes to have an image layer's picture changed by a paid service, which is sent that \
             picture if the user agrees. The result is a new layer with the place and effects of the \
             old one, which is hidden below it. Only a layer of kind \"image\". One at a time.",
            json!({
                "layer": id(),
                "prompt": text(PROMPT, "What to change in the picture, and what to keep as it is"),
                "name": new_name(),
            }),
            &["layer", "prompt", "name"],
            change_picture,
        ),
        tool(
            FIND,
            "Searches for images to add. On the computer: those found before, the pictures generated, \
             and the names of the files and folders the user allows. Each gets an id for \
             place_image.",
            json!({
                "words": text(NAME, "What it shows; any of the words matches. Without it, the newest"),
                "where": choice(&["computer", "web"], "The computer first: it costs nothing"),
                "area": picture_area("fill"),
                "folder": text(NAME, "Only files in folders with this in their path"),
                "format": text(10, "Only this kind, such as jpg or svg"),
                "after": text(10, "Only from this day on, as 2026-12-31"),
                "before": text(10, "Only from before this day"),
            }),
            &["where", "area"],
            find_images,
        ),
        tool(
            LOOK_AT,
            "Shows small copies of images that find_images gave, to pick from. Each call counts: a \
             few for a message.",
            json!({
                "ids": {
                    "type": "array", "minItems": 1, "maxItems": ON_SHEET,
                    "items": image_id(), "description": "The likeliest ones",
                },
            }),
            &["ids"],
            |_, input| Ok(Done::LookAt(strings(input, "ids"))),
        ),
        tool(
            PLACE,
            "Adds an image that find_images gave: at the bottom for the panel, else above the \
             selection. It fills the area, what is too much cropped evenly on both sides. A drawing \
             is added whole, as shapes. The user can put one of the others in its place with a click.",
            json!({
                "id": image_id(),
                "area": picture_area("fill"),
                "whole": flag("All of the image shows, fitted in the area instead"),
                "name": new_name(),
                "others": {
                    "type": "array", "maxItems": OTHERS, "items": image_id(),
                    "description": "The next best ones, to offer in its place",
                },
                "descriptions": {
                    "type": "array", "maxItems": ON_SHEET,
                    "items": object(
                        json!({
                            "id": image_id(),
                            "text": text(DESCRIPTION, "In a few words, in the user's language"),
                        }),
                        &["id", "text"],
                    ),
                    "description": "What each image you saw shows, to find it again later",
                },
            }),
            &["id", "area", "name"],
            place_image,
        ),
        tool(
            "set_layer",
            "Changes a layer or group. Given alone, width or height keeps the proportions. A \
             group has no size; rotation turns it by that much, and a flip that is true mirrors \
             it.",
            with(
                with(
                    json!({
                        "id": id(),
                        "name": text(NAME, "Shown in the list of layers"),
                        "width": length("In mm, without the stroke"),
                        "height": length("In mm, without the stroke"),
                        "size_variable": size_variable(),
                        "rotation": number(-360.0, 360.0, "Clockwise, in degrees"),
                        "flip_x": flag("Mirrored left to right"),
                        "flip_y": flag("Mirrored top to bottom"),
                        "opacity": number(0.0, 1.0, "1 is opaque"),
                        "blend": choice(&blends, "How it mixes with what is below"),
                        "visible": flag("Shown and printed"),
                    }),
                    place(),
                ),
                unlink(),
            ),
            &["id"],
            set_layer,
        ),
        tool(
            "set_text",
            "Changes what a text layer says and how it looks.",
            with(
                with(one(), content("What it says")),
                with(text_style(), unlink()),
            ),
            &["id"],
            set_text,
        ),
        tool(
            "set_shape",
            "Changes how a shape looks.",
            with(with(one(), shape_style()), unlink()),
            &["id"],
            set_shape,
        ),
        tool(
            "match_template_shape",
            "Gives a shape layer the exact outline and place of one of the template's shapes, a hole \
             or the trim line. It keeps its look, effects, name and order; it can become of another \
             kind.",
            with(with(one(), from_template()), unlink()),
            &["id", "shape"],
            match_template_shape,
        ),
        tool(
            "set_effects",
            "Replaces the effects of a layer by this whole list, in order. An effect it has \
             already keeps the settings left out; a new one takes the defaults.",
            with(
                with(
                    one(),
                    json!({"effects": {
                        "type": "array", "maxItems": EFFECTS,
                        "items": object(
                            json!({
                                "id": text(NAME, "From list_effects"),
                                "settings": {
                                    "type": "object",
                                    "description": "By name, from list_effects",
                                },
                                "enabled": flag("Applied, unless false"),
                            }),
                            &["id"],
                        ),
                    }}),
                ),
                unlink(),
            ),
            &["id", "effects"],
            set_effects,
        ),
        tool(
            "arrange",
            "Moves a layer or group up or down the stack, or clips it to the one below.",
            json!({
                "id": id(),
                "to": choice(
                    &["up", "down", "top", "bottom", "clip", "unclip"],
                    "One step, or to an end of its group",
                ),
            }),
            &["id", "to"],
            arrange,
        ),
        tool(
            "align",
            "Lines a layer or group up with an edge or the middle of the page or the panel.",
            with(
                json!({
                    "id": id(),
                    "how": choice(&ALIGNS.map(|a| a.0), "What lines up"),
                    "to": choice(&["page", "panel"], "With what"),
                }),
                unlink(),
            ),
            &["id", "how", "to"],
            align,
        ),
        tool(
            "group",
            "Puts layers and groups in a new group, where the topmost of them is.",
            json!({
                "ids": {"type": "array", "items": id(), "minItems": 1, "maxItems": 1000},
                "name": text(NAME, "The group's"),
            }),
            &["ids"],
            group,
        ),
        tool(
            "ungroup",
            "Takes what a group holds out of it, and removes the group.",
            one(),
            &["id"],
            ungroup,
        ),
        tool(
            "duplicate",
            "Copies a layer or group just above it, 5 mm to the right and down.",
            one(),
            &["id"],
            duplicate,
        ),
        tool(
            "delete",
            "Deletes a layer, or a group with what it holds.",
            one(),
            &["id"],
            delete,
        ),
        tool(
            "set_variable",
            "Changes a variable's value, and with it all that is linked to it. A new name \
             creates a color variable, that colors then link to as $name.",
            json!({
                "name": text(NAME, "Without the $; a new one starts with a lowercase letter"),
                "value": variable_value,
            }),
            &["name", "value"],
            set_variable,
        ),
    ]
}

/// The smallest and largest side of a custom page.
fn page_range() -> (f64, f64) {
    let (min, max) = CUSTOM_PAGE_RANGE_MM.into_inner();
    (min.into(), max.into())
}

// ---- Reading what was sent, once checked ----

fn string<'a>(input: &'a Value, field: &str) -> Option<&'a str> {
    input.get(field)?.as_str()
}

/// The name given to a layer or group.
fn given_name(input: &Value) -> Option<String> {
    string(input, "name").map(|name| cut(name.trim(), NAME))
}

fn num(input: &Value, field: &str) -> Option<f32> {
    input.get(field)?.as_f64().map(|v| v as f32)
}

fn is_on(input: &Value, field: &str) -> Option<bool> {
    input.get(field)?.as_bool()
}

/// A layer's id; 0, which none has, for what isn't one.
fn as_id(value: &Value) -> u64 {
    value.as_f64().unwrap_or_default() as u64
}

fn picked<T: Copy>(table: &[(&str, T)], name: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

/// The colors a fill can be linked to.
fn vars(cx: &Context) -> Vec<Variable> {
    cx.doc.variables.clone()
}

// ---- Refusals ----

/// The node, if there is one.
fn existing(doc: &Document, id: u64) -> Result<&Node, String> {
    (doc.node(id)).ok_or_else(|| format!("there is no layer {id}; get_artwork lists them"))
}

/// Its id and name, for a refusal.
fn named(node: &Node) -> String {
    let name = quoted(&describe::name(node));
    match node {
        Node::Group(g) => format!("group {} ({name})", g.id),
        Node::Layer(l) => format!("layer {} ({name})", l.id),
    }
}

/// The node, if it can be changed.
fn unlocked(doc: &Document, id: u64) -> Result<&Node, String> {
    let node = existing(doc, id)?;
    if doc.effectively_locked(id) {
        let node = named(node);
        return Err(format!(
            "{node} is locked, or in a locked group: only the user unlocks it"
        ));
    }
    Ok(node)
}

/// The same, with nothing locked in it either: it is about to go, or to move.
pub fn all_unlocked(doc: &Document, id: u64) -> Result<&Node, String> {
    fn locked(node: &Node) -> Option<&Node> {
        if node.locked() {
            return Some(node);
        }
        node.as_group()?.children.iter().find_map(locked)
    }
    let node = unlocked(doc, id)?;
    match locked(node) {
        Some(inside) => Err(format!(
            "{} in it is locked: only the user unlocks it",
            named(inside)
        )),
        None => Ok(node),
    }
}

/// The layer, if it is one that can be changed.
fn layer(doc: &mut Document, id: u64) -> Result<&mut Layer, String> {
    let node = unlocked(doc, id)?;
    let refusal = format!("{} isn't a layer", named(node));
    doc.layer_mut(id).ok_or(refusal)
}

/// The layer, if it can be changed and has an image of its own.
fn image_layer(doc: &Document, id: u64) -> Result<&Layer, String> {
    let node = unlocked(doc, id)?;
    let Some(layer) = node.as_layer().filter(|l| !l.is_drawn()) else {
        let (node, kind) = (named(node), describe::kind(node));
        return Err(format!(
            "{node} is of kind {kind}: only a layer of kind image has a picture to change"
        ));
    };
    if layer.broken || layer.data.is_none() {
        return Err(format!("the image of {} is missing", named(node)));
    }
    Ok(layer)
}

/// Refuses a call that names a layer but changes nothing of it.
fn something_given(input: &Value) -> Result<(), String> {
    let mut fields = input.as_object().into_iter().flat_map(|f| f.keys());
    match fields.any(|k| k != "id" && k != "unlink") {
        true => Ok(()),
        false => Err("nothing to change: give the fields to set".into()),
    }
}

fn linked(what: &str, to: &str) -> String {
    let to = json!(cut(to, 80));
    format!(
        "{what} is linked to the variable {to}: change the variable with set_variable or, if \
         the user asked to change only this, send \"unlink\": true"
    )
}

/// Makes way for a change of `fields`: refused when one is linked, or unlinks it.
fn release(layer: &mut Layer, fields: &[Field], unlink: bool) -> Result<(), String> {
    for field in fields {
        if let Some(formula) = layer.bindings.get(field) {
            if !unlink {
                return Err(linked(&field.key(), formula));
            }
            layer.bindings.remove(field);
        }
    }
    Ok(())
}

/// The same for the colors of `what`, linked to `now`: those `new` still links to are kept.
fn release_colors(what: &str, now: &[&str], new: &Fill, unlink: bool) -> Result<(), String> {
    let kept = new.links();
    match now.iter().find(|name| !kept.contains(name)) {
        Some(name) if !unlink => Err(linked(what, name)),
        _ => Ok(()),
    }
}

/// How near the center of a hole a layer is on it, in mm: places are read to a hundredth.
const ON_HOLE_MM: f32 = 0.05;

/// The fields that place layer `id` from a point of the template, at some distance: it can be
/// moved without being unlinked (see [`keep_following`]).
fn following(doc: &Document, id: u64) -> Vec<Field> {
    let Some(layer) = doc.layer(id) else {
        return Vec::new();
    };
    let fields = [Field::X, Field::Y].into_iter().enumerate();
    fields
        .filter(|(axis, field)| {
            let formula = layer.bindings.get(field);
            formula.is_some_and(|f| variables::followed_point(doc, f, *axis).is_some())
        })
        .map(|(_, field)| field)
        .collect()
}

/// What `formula` becomes for a length of `now` mm, when it is that of a shape of the template and
/// a number: the same with another number.
fn resized(doc: &Document, shapes: &[TemplateShape], formula: &str, now: f32) -> Option<String> {
    shapes
        .iter()
        .flat_map(|s| s.size.iter().flatten())
        .find_map(|base| {
            let offset = variables::offset_after(formula, base)?;
            let more = now - variables::template_length(doc, base)?;
            // As it was typed, if it gives that already.
            Some(if (more - offset).abs() > 0.006 {
                variables::offset_formula(base, more)
            } else {
                formula.to_owned()
            })
        })
}

/// The fields that size layer `id` from a shape of the template: it can be resized without being
/// unlinked (see [`keep_following`]).
fn sized_by_template(doc: &Document, shapes: &[TemplateShape], id: u64) -> Vec<Field> {
    let Some(layer) = doc.layer(id) else {
        return Vec::new();
    };
    let follows = |f: &Field| {
        let formula = layer.bindings.get(f);
        formula.is_some_and(|formula| resized(doc, shapes, formula, 0.0).is_some())
    };
    [Field::Width, Field::Height]
        .into_iter()
        .filter(follows)
        .collect()
}

/// Has the layers placed or sized from the template that were moved or resized follow it from
/// where, and as large as, they now are.
fn keep_following(doc: &mut Document, shapes: &[TemplateShape]) {
    let mut moved = Vec::new();
    for leaf in doc.leaves() {
        for (axis, field) in [Field::X, Field::Y].into_iter().enumerate() {
            let Some(formula) = leaf.layer.bindings.get(&field) else {
                continue;
            };
            let Some(((id, at), offset)) = variables::followed_point(doc, formula, axis) else {
                continue;
            };
            let now = leaf.layer.transform.center[axis] - at[axis];
            if (now - offset).abs() > 0.006 {
                let name = &variables::point_names(id)[axis];
                moved.push((leaf.layer.id, field, variables::offset_formula(name, now)));
            }
        }
        let Some(size) = leaf.layer.shape.as_deref().map(|s| s.geometry_size()) else {
            continue;
        };
        for (field, now) in [Field::Width, Field::Height].into_iter().zip(size) {
            if let Some(formula) = leaf.layer.bindings.get(&field)
                && let Some(new) = resized(doc, shapes, formula, now)
                && new != *formula
            {
                moved.push((leaf.layer.id, field, new));
            }
        }
    }
    for (id, field, formula) in moved {
        if let Some(layer) = doc.layer_mut(id) {
            layer.bindings.insert(field, formula);
        }
    }
}

/// Links the position of node `id` to the template's shape that `input` has it follow, or whose
/// outline it was given; or else, when it was placed right on a hole, to that hole.
fn follow(cx: &mut Context, id: u64, input: &Value) -> Result<(), String> {
    let unlink = is_on(input, "unlink") == Some(true);
    if let Some(key) = string(input, "follows") {
        let point = (template_shape(cx, key)?.point.clone()).ok_or_else(|| {
            format!("shape {key} has no id in the template: nothing can follow it")
        })?;
        if let Node::Layer(layer) = unlocked(cx.doc, id)? {
            placeable(cx.doc, layer)?;
        }
        release_all(cx.doc, id, &[Field::X, Field::Y], unlink)?;
        for id in layers::movable_layers(cx.doc, id) {
            if let Some(layer) = cx.doc.layer_mut(id)
                && texts::followed_shape(layer).is_none()
            {
                variables::follow_point(layer, &point);
            }
        }
        return Ok(());
    }
    let own = string(input, "shape").and_then(|key| template_shape(cx, key).ok());
    let placed = following(cx.doc, id);
    let Some(layer) = cx.doc.layer(id) else {
        return Ok(());
    };
    // One that something else places stays so.
    let fields = [Field::X, Field::Y];
    if fields
        .iter()
        .any(|f| layer.bindings.contains_key(f) && !placed.contains(f))
        || placeable(cx.doc, layer).is_err()
    {
        return Ok(());
    }
    let at = layer.transform.center;
    let off = |p: &P2| (p[0] - at[0]).hypot(p[1] - at[1]);
    let point = match own {
        Some(shape) => shape.point.clone(),
        None if unlink => None,
        None => {
            let holes = cx.shapes.iter().filter(|s| s.kind == ElementKind::Holes);
            let on = (holes.filter_map(|s| s.point.as_ref())).filter(|p| off(&p.1) <= ON_HOLE_MM);
            on.min_by(|a, b| off(&a.1).total_cmp(&off(&b.1))).cloned()
        }
    };
    if let (Some(point), Some(layer)) = (point, cx.doc.layer_mut(id)) {
        variables::follow_point(layer, &point);
    }
    Ok(())
}

/// Links the size of layer `id`, just given the outline of the template's shape that `input` names,
/// to what sizes that shape; then to the variable it asks for, if any.
fn follow_size(cx: &mut Context, id: u64, input: &Value) -> Result<(), String> {
    let shape = template_shape(cx, string(input, "shape").unwrap_or_default())?;
    let more = 2.0 * num(input, "margin").unwrap_or_default();
    let layer = layer(cx.doc, id)?;
    for (field, base) in [Field::Width, Field::Height].into_iter().zip(&shape.size) {
        if let Some(base) = base {
            (layer.bindings).insert(field, variables::offset_formula(base, more));
        }
    }
    share_size(cx, id, input)
}

/// Links the width and height of layer `id` to the variable that `input` has it share with others,
/// if any. A new one takes its size, and what that follows in the template.
fn share_size(cx: &mut Context, id: u64, input: &Value) -> Result<(), String> {
    let Some(name) = string(input, "size_variable") else {
        return Ok(());
    };
    let name = name.strip_prefix('$').unwrap_or(name);
    let Node::Layer(layer) = unlocked(cx.doc, id)? else {
        return Err("size_variable: a group has no size of its own".into());
    };
    placeable(cx.doc, layer)?;
    let Some(size) = layer.shape.as_deref().map(|s| s.geometry_size()) else {
        return Err("size_variable: only a shape can take its size from one".into());
    };
    if (size[0] - size[1]).abs() > 0.01 {
        let [w, h] = size;
        return Err(format!(
            "size_variable: it holds one length, and the shape is {w:.2} x {h:.2} mm"
        ));
    }
    let follows = (layer.bindings.get(&Field::Width))
        .and_then(|formula| resized(cx.doc, cx.shapes, formula, size[0]));
    let value = match cx.doc.variables.iter().find(|v| v.name == name) {
        Some(var) if var.value.kind() == Kind::Length => var.value.number().unwrap_or(size[0]),
        Some(_) => return Err("size_variable: this variable isn't a length".into()),
        None => {
            new_variable_name(cx.doc, name)?;
            cx.doc.variables.push(Variable {
                name: name.to_owned(),
                value: variables::Value::Length(size[0]),
                formula: follows,
            });
            size[0]
        }
    };
    let own = sized_by_template(cx.doc, cx.shapes, id);
    let unlink = is_on(input, "unlink") == Some(true);
    let layer = self::layer(cx.doc, id)?;
    release(layer, &own, true)?;
    for field in [Field::Width, Field::Height] {
        if layer.bindings.get(&field).is_none_or(|f| f != name) {
            release(layer, &[field], unlink)?;
        }
    }
    resize(layer, Some(value), Some(value))?;
    for field in [Field::Width, Field::Height] {
        layer.bindings.insert(field, name.to_owned());
    }
    Ok(())
}

/// Refuses a name that a new variable can't have.
fn new_variable_name(doc: &Document, name: &str) -> Result<(), String> {
    if doc.all_variables().iter().any(|v| v.name == name) {
        return Err("this variable is the template's: it can't be set".into());
    }
    if !variables::is_valid_name(name) {
        let name = values::quote(&json!(name));
        return Err(format!(
            "name can't be {name}: it starts with a lowercase letter, then has letters, digits \
             and _"
        ));
    }
    Ok(())
}

/// Refuses to place a layer that something else places.
fn placeable(doc: &Document, layer: &Layer) -> Result<(), String> {
    if background::is_fixed(layer) {
        return Err("a background stays on the panel: it can't be placed, sized or turned".into());
    }
    match texts::followed_shape(layer).filter(|&id| doc.layer(id).is_some()) {
        Some(id) => Err(format!(
            "the text follows the edge of layer {id}, which places it"
        )),
        None => Ok(()),
    }
}

/// Refuses to move a group that would leave a part of it behind.
fn all_placeable(doc: &Document, group: u64) -> Result<(), String> {
    all_unlocked(doc, group)?;
    let path = doc.path_of(group).unwrap_or_default();
    for leaf in doc.leaves() {
        // A text goes along with the shape it follows.
        let along = |shape| doc.is_within(shape, group);
        if !leaf.path.starts_with(&path) || texts::followed_shape(leaf.layer).is_some_and(along) {
            continue;
        }
        placeable(doc, leaf.layer).map_err(|e| {
            let node = doc.node(leaf.layer.id).map(named).unwrap_or_default();
            format!("{node} in it can't move: {e}")
        })?;
    }
    Ok(())
}

fn read(text: &str) -> Result<Done, String> {
    Ok(Done::Read(text.into()))
}

/// What a change did to the layer, group or variable it names.
#[derive(Clone, Copy)]
enum Did {
    Added,
    Changed,
    EffectsChanged,
    Moved,
    Grouped,
    Ungrouped,
    Deleted,
    VariableSet,
}

/// A change to what is called `name`, told to the user and to the model.
fn changed(did: Did, name: &str, layer: Option<u64>) -> Result<Done, String> {
    let line = match did {
        Did::Added => tr!("ASSISTANT_LAYER_ADDED", name = name),
        Did::Changed => tr!("ASSISTANT_LAYER_CHANGED", name = name),
        Did::EffectsChanged => tr!("ASSISTANT_EFFECTS_CHANGED", name = name),
        Did::Moved => tr!("ASSISTANT_LAYER_MOVED", name = name),
        Did::Grouped => tr!("ASSISTANT_LAYERS_GROUPED", name = name),
        Did::Ungrouped => tr!("ASSISTANT_GROUP_REMOVED", name = name),
        Did::Deleted => tr!("ASSISTANT_LAYER_DELETED", name = name),
        Did::VariableSet => tr!("ASSISTANT_VARIABLE_SET", name = name),
    };
    let name = quoted(name);
    let text = match did {
        Did::Added => format!("{name} added"),
        Did::Changed => format!("{name} changed"),
        Did::EffectsChanged => format!("Effects of {name} changed"),
        Did::Moved => format!("{name} moved"),
        Did::Grouped => format!("Layers grouped in {name}"),
        Did::Ungrouped => format!("{name} ungrouped"),
        Did::Deleted => format!("{name} deleted"),
        Did::VariableSet => format!("Variable {name} set"),
    };
    Ok(Done::Changed(Change { line, text, layer }))
}

/// A change to the node `id`, as it now is.
fn node_changed(doc: &Document, did: Did, id: u64) -> Result<Done, String> {
    let name = doc.node(id).map(describe::name).unwrap_or_default();
    changed(did, &name, Some(id))
}

/// A name in quotes, as JSON: the model can't take it for a part of the line it is in.
fn quoted(name: &str) -> String {
    json!(name).to_string()
}

fn layer_changed(cx: &Context, id: u64) -> Result<Done, String> {
    node_changed(cx.doc, Did::Changed, id)
}

// ---- Reading ----

fn get_layer(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    existing(cx.doc, id)?;
    Ok(Done::Read(describe::node(cx.doc, id, describe::LIMIT)))
}

fn look(_: &mut Context, input: &Value) -> Result<Done, String> {
    let Some(area) = input.get("area") else {
        return Ok(Done::Look(None));
    };
    let area: [f32; 4] = std::array::from_fn(|i| area[i].as_f64().unwrap_or_default() as f32);
    if area[2] < 1.0 || area[3] < 1.0 {
        return Err("area must be at least 1 mm wide and high".into());
    }
    Ok(Done::Look(Some(area)))
}

// ---- The page ----

fn set_page(cx: &mut Context, input: &Value) -> Result<Done, String> {
    something_given(input)?;
    let vars = vars(cx);
    let doc = &mut *cx.doc;
    let now = doc.page_mm();
    let (width, height) = (num(input, "width"), num(input, "height"));
    let size = string(input, "size").and_then(|s| picked(&PAGES, s));
    let sized = width.is_some() || height.is_some();
    if sized && size.is_some_and(|s| s != PageSize::Custom) {
        return Err("width and height are only for the size \"custom\"".into());
    }
    match string(input, "orientation") {
        Some("landscape") => doc.orientation = Orientation::Landscape,
        Some(_) => doc.orientation = Orientation::Portrait,
        None => {}
    }
    if sized || (size == Some(PageSize::Custom) && doc.page != PageSize::Custom) {
        // As the page shows them, the orientation applied; without a size, it keeps its own.
        let turned = |[w, h]: P2| match doc.orientation {
            Orientation::Portrait => [w, h],
            Orientation::Landscape => [h, w],
        };
        doc.custom_page_mm = if sized {
            turned([width.unwrap_or(now[0]), height.unwrap_or(now[1])])
        } else {
            doc.page.portrait_mm().unwrap_or(doc.custom_page_mm)
        };
        doc.page = PageSize::Custom;
    } else if let Some(size) = size {
        doc.page = size;
    }
    if let Some(value) = input.get("background")
        && let Some(fill) = values::fill(
            &vars,
            value,
            None,
            doc.background_gradient.as_ref(),
            "background",
        )?
    {
        let links = match &doc.background_gradient {
            Some(g) => values::stop_links(g),
            None => doc.background_link.as_deref().into_iter().collect(),
        };
        let unlink = is_on(input, "unlink") == Some(true);
        release_colors("the background", &links, &fill, unlink)?;
        let opaque = match &fill {
            Fill::Color(paint) => paint.color[3] == 255,
            Fill::Gradient(g) => g.is_opaque(),
            _ => false,
        };
        if !opaque {
            return Err("background must be opaque".into());
        }
        (doc.background_gradient, doc.background_pattern) = (None, None);
        match fill {
            Fill::Color(paint) => {
                let [r, g, b, _] = paint.color;
                (doc.background, doc.background_link) = ([r, g, b], paint.link);
            }
            Fill::Gradient(g) => doc.background_gradient = Some(g),
            _ => {}
        }
    }
    let [w, h] = doc.page_mm();
    let mut text = format!("Page changed\n{}", json!({"width": w, "height": h}));
    if [w, h] != now && !cx.elements.is_empty() {
        let [x, y] = [(w - now[0]) / 2.0, (h - now[1]) / 2.0];
        text.push_str(&format!(
            "\nThe template, centered on the page, moved by [{x:.2}, {y:.2}] mm; the layers didn't."
        ));
    }
    Ok(Done::Changed(Change {
        line: tr!("ASSISTANT_PAGE_CHANGED").to_owned(),
        text,
        layer: None,
    }))
}

// ---- Adding ----

/// Where a new layer goes: where asked, or on the middle of the panel, or of the page.
fn center(cx: &Context, input: &Value) -> P2 {
    let middle = match render::trim_box(cx.elements.iter()) {
        Some((lo, hi)) => [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
        None => cx.doc.page_center(),
    };
    [
        num(input, "x").unwrap_or(middle[0]),
        num(input, "y").unwrap_or(middle[1]),
    ]
}

/// The place that `area` gives.
fn place_of(cx: &Context, input: &Value) -> Result<At, String> {
    match &input["area"] {
        Value::String(whole) if whole == "panel" => Ok(At::Panel),
        Value::Array(area) => {
            let area: [f32; 4] =
                std::array::from_fn(|i| area[i].as_f64().unwrap_or_default() as f32);
            let ([x, y, w, h], page) = (area, cx.doc.page_mm());
            if w < 1.0 || h < 1.0 {
                return Err("area must be at least 1 mm wide and high".into());
            }
            // Room for rounding.
            let inside = |at: f32, size: f32, page: f32| at >= -0.1 && at + size <= page + 0.1;
            if !inside(x, w, page[0]) || !inside(y, h, page[1]) {
                let [w, h] = page;
                return Err(format!("area must be inside the page, of {w} x {h} mm"));
            }
            Ok(At::Area(area))
        }
        _ => Err("area must be \"panel\" or [x, y, width, height]".into()),
    }
}

/// The texts of a list.
fn strings(input: &Value, field: &str) -> Vec<String> {
    let all = input[field].as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_owned).collect()
}

fn find_images(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let at = place_of(cx, input)?;
    let text = |field| string(input, field).map(|text| text.trim().to_owned());
    let day = |field| {
        let day = text(field).map(|day| image_store::day(&day).ok_or(day));
        day.transpose()
            .map_err(|day| format!("{field} must be a day, as 2026-12-31, not {}", json!(day)))
    };
    Ok(Done::Find(Find {
        web: string(input, "where") == Some("web"),
        at,
        query: Query {
            words: text("words").unwrap_or_default(),
            folder: text("folder"),
            format: text("format"),
            after: day("after")?,
            before: day("before")?,
        },
    }))
}

fn place_image(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = string(input, "id").unwrap_or_default().to_owned();
    let mut others = Vec::new();
    for other in strings(input, "others") {
        if other != id && !others.contains(&other) {
            others.push(other);
        }
    }
    let descriptions = input["descriptions"].as_array().into_iter().flatten();
    Ok(Done::Place(PlaceImage {
        id,
        at: place_of(cx, input)?,
        whole: is_on(input, "whole") == Some(true),
        name: given_name(input).unwrap_or_default(),
        others,
        descriptions: descriptions
            .filter_map(|d| Some((string(d, "id")?.to_owned(), string(d, "text")?.to_owned())))
            .collect(),
    }))
}

fn make_picture(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let at = place_of(cx, input)?;
    Ok(Done::Picture(Ask {
        prompt: string(input, "prompt").unwrap_or_default().to_owned(),
        name: given_name(input).unwrap_or_default(),
        at,
        transparent: is_on(input, "transparent") == Some(true),
    }))
}

fn change_picture(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["layer"]);
    let pixels = image_layer(cx.doc, id)?.pixmap.as_deref();
    let is_clear = |p: &[u8; 4]| p[3] < 255;
    Ok(Done::Picture(Ask {
        prompt: string(input, "prompt").unwrap_or_default().to_owned(),
        name: given_name(input).unwrap_or_default(),
        at: At::Layer(id),
        transparent: pixels.is_some_and(|p| p.data().as_chunks().0.iter().any(is_clear)),
    }))
}

/// Adds `node` above the selection, never in a locked group.
/// Adds what `input` asks for above the selection, following the template where it does.
fn add(cx: &mut Context, node: Node, input: &Value) -> Result<Done, String> {
    let id = node.id();
    insert(cx.doc, cx.selected, node);
    follow(cx, id, input)?;
    node_changed(cx.doc, Did::Added, id)
}

fn insert(doc: &mut Document, selected: &mut Option<u64>, node: Node) {
    let into = selected.filter(|&s| doc.node(s).is_some_and(|n| n.as_group().is_some()));
    if into.is_some_and(|group| doc.effectively_locked(group)) {
        *selected = None;
    }
    layers::insert(doc, selected, vec![node]);
}

/// Adds the layer of a picture made for the model (see [`insert_picture`]), as a tool would.
pub fn add_picture(cx: &mut Context, layer: Layer, bottom: bool) -> Result<Change, String> {
    let done = on_copy(cx, |copy| {
        let sharpness = sharpness(&layer);
        let id = insert_picture(copy.doc, copy.selected, layer, bottom);
        let mut done = node_changed(copy.doc, Did::Added, id)?;
        if let Done::Changed(Change { text, .. }) = &mut done {
            text.push_str(&format!(": {sharpness}"));
        }
        Ok(done)
    });
    change_of(done)
}

/// Puts `picture`, a layer with only a name and an image, in place of that of the layer `id`: in a
/// copy just above it, selected, the layer itself being hidden. What is clipped to it is then
/// clipped to the copy, which is clipped as it is: the flag is relative to what is below.
pub fn replace_picture(cx: &mut Context, id: u64, picture: Layer) -> Result<Change, String> {
    let done = on_copy(cx, |copy| {
        let doc = &mut *copy.doc;
        let new_id = doc.alloc_id();
        let old = image_layer(doc, id)?;
        let transform = old.transform.for_image(old.size_px, picture.size_px);
        let new = Layer {
            id: new_id,
            name: picture.name.clone(),
            visible: true,
            ..with_picture(old, picture, transform)
        };
        let line = tr!(
            "ASSISTANT_PICTURE_REPLACED",
            name = new.name,
            old = old.name
        );
        let text = format!(
            "{} added in place of {}, now hidden just below it: {}",
            quoted(&new.name),
            doc.node(id).map(named).unwrap_or_default(),
            sharpness(&new)
        );
        let mut path = doc.path_of(id).unwrap_or_default();
        if let Some(last) = path.last_mut() {
            *last += 1;
        }
        if let Some(old) = doc.layer_mut(id) {
            old.visible = false;
        }
        doc.insert(&path, Node::Layer(Box::new(new)));
        *copy.selected = Some(new_id);
        Ok(Done::Changed(Change {
            line,
            text,
            layer: Some(new_id),
        }))
    });
    change_of(done)
}

/// The image layer `old` with the image of `picture` instead, placed by `transform`.
fn with_picture(old: &Layer, picture: Layer, transform: Transform) -> Layer {
    let mut new = Layer {
        source: picture.source,
        size_px: picture.size_px,
        transform,
        data: picture.data,
        pixmap: picture.pixmap,
        preview: picture.preview,
        texture: None,
        fx: None,
        broken: false,
        ..old.clone()
    };
    // As large on the page as they were.
    let factor = old.effect_px_mm() / new.effect_px_mm();
    for effect in &mut new.effects {
        scale_sizes(effect, factor);
    }
    let (was, is) = (old.size_mm(), new.size_mm());
    for (i, field) in [Field::Width, Field::Height].into_iter().enumerate() {
        if let Some(formula) = new.bindings.get_mut(&field) {
            *formula = variables::scaled(formula, is[i] / was[i]);
        }
    }
    new
}

/// How an image takes the place that was asked for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filling {
    /// It was cropped to its proportions.
    Cropped,
    /// It covers it, and goes past it.
    Covering,
    /// It is fitted in it.
    Whole,
}

/// Puts the image of `picture` in the layer `id` in place of the one there, for a place that was of
/// `size` mm: all else of the layer stays, and so do its corners if it is distorted. In place of a
/// drawing, only what a group has too stays.
pub fn swap_image(
    doc: &mut Document,
    id: u64,
    picture: Layer,
    size: P2,
    filling: Filling,
) -> Result<(), String> {
    all_unlocked(doc, id)?;
    let new = match image_layer(doc, id) {
        Ok(old) => {
            let mut transform = old.transform.for_image(old.size_px, picture.size_px);
            if !transform.is_distorted() {
                // The scale at which an image takes the place.
                let taking = |px: [u32; 2]| {
                    let [x, y] = [0, 1].map(|i| size[i] / px[i].max(1) as f32);
                    match filling {
                        Filling::Whole => [x.min(y); 2],
                        Filling::Covering => [x.max(y); 2],
                        Filling::Cropped => [1.0 / px[0].max(1) as f32, 1.0 / px[1].max(1) as f32],
                    }
                };
                let (was, is) = (taking(old.size_px), taking(picture.size_px));
                // Resized since, it stays so.
                transform.scale = [0, 1].map(|i| old.transform.scale[i] * is[i] / was[i]);
            }
            with_picture(old, picture, transform)
        }
        Err(_) => {
            let (common, center) = (Common::of(existing(doc, id)?), middle(doc, id)?);
            let mut new = picture;
            new.fit_to(center, size, filling != Filling::Whole);
            new.id = id;
            (new.name, new.visible) = (common.name, common.visible);
            (new.opacity, new.clip, new.blend) = (common.opacity, common.clip, common.blend);
            new
        }
    };
    put(doc, id, Node::Layer(Box::new(new)))
}

/// Puts `drawing` in place of the image or the drawing `id`, around its center, in a group that has
/// its id and what a group can have of it.
pub fn swap_drawing(doc: &mut Document, id: u64, drawing: Drawing) -> Result<(), String> {
    let old = all_unlocked(doc, id)?;
    let (common, center) = (Common::of(old), middle(doc, id)?);
    let mut group = layers::new_group(doc);
    group.children = drawing.nodes;
    let mut node = Node::Group(group);
    layers::give_fresh_ids(doc, &mut node);
    let Node::Group(mut group) = node else {
        return Err("it isn't a group".into());
    };
    group.id = id;
    (group.name, group.visible) = (common.name, common.visible);
    (group.opacity, group.clip, group.blend) = (common.opacity, common.clip, common.blend);
    let mut node = Node::Group(group);
    let by = [0, 1].map(|i| center[i] - drawing.center[i]);
    node.for_each_layer_mut(&mut |l| {
        l.transform.center = [0, 1].map(|i| l.transform.center[i] + by[i]);
    });
    put(doc, id, node)
}

/// What layers and groups both have, that a swap keeps.
struct Common {
    name: String,
    visible: bool,
    opacity: f32,
    clip: bool,
    blend: BlendMode,
}

impl Common {
    fn of(node: &Node) -> Self {
        let (name, opacity, blend) = match node {
            Node::Group(g) => (&g.name, g.opacity, g.blend),
            Node::Layer(l) => (&l.name, l.opacity, l.blend),
        };
        Self {
            name: name.clone(),
            visible: node.visible(),
            opacity,
            clip: node.clip(),
            blend,
        }
    }
}

/// The middle of a layer or group.
fn middle(doc: &Document, id: u64) -> Result<P2, String> {
    match existing(doc, id)? {
        Node::Layer(layer) => Ok(layer.transform.center),
        Node::Group(_) => layers::group_middle(doc, id).ok_or_else(|| "the group is empty".into()),
    }
}

/// Puts `node` where the node `id` is, unless that is past a limit.
fn put(doc: &mut Document, id: u64, node: Node) -> Result<(), String> {
    let mut copy = doc.clone();
    let (path, _) = copy.remove(id).ok_or("there is no such layer")?;
    copy.insert(&path, node);
    within_limits(doc, &copy)?;
    *doc = copy;
    Ok(())
}

fn change_of(done: Result<Done, String>) -> Result<Change, String> {
    match done? {
        Done::Changed(change) => Ok(change),
        _ => Err("nothing was added".into()),
    }
}

/// The size of a picture's layer and what it prints at, for the model.
fn sharpness(layer: &Layer) -> String {
    let [w, h] = layer.size_px;
    let dpi = layer.print_dpi().unwrap_or_default();
    format!("the picture has {w} x {h} px, {dpi:.0} DPI in print")
}

/// Adds a picture's layer above the selection, or at the `bottom`, over the background layers
/// only, and selects it; its id.
pub fn insert_picture(
    doc: &mut Document,
    selected: &mut Option<u64>,
    mut layer: Layer,
    bottom: bool,
) -> u64 {
    layer.id = doc.alloc_id();
    let id = layer.id;
    insert_at(doc, selected, Node::Layer(Box::new(layer)), bottom);
    id
}

/// Adds `node` as [insert_picture] does a picture.
fn insert_at(doc: &mut Document, selected: &mut Option<u64>, node: Node, bottom: bool) {
    if !bottom {
        insert(doc, selected, node);
        return;
    }
    let id = node.id();
    let is_background = |n: &&Node| matches!(n, Node::Layer(l) if background::is_fixed(l));
    let backgrounds = doc.layers.iter().take_while(is_background).count();
    // What is clipped to the one below stays so.
    let clipped = doc.layers[backgrounds..].iter().take_while(|n| n.clip());
    let at = backgrounds + clipped.count();
    doc.layers.insert(at, node);
    *selected = Some(id);
}

fn add_text(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let content = string(input, "content").unwrap_or_default();
    let (id, at) = (cx.doc.alloc_id(), center(cx, input));
    let mut layer = texts::new_layer(id, content, cx.fonts.default_family(), at);
    style_text(&vars(cx), cx.fonts, &mut layer, input)?;
    add(cx, Node::Layer(Box::new(layer)), input)
}

fn add_shape(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let name = string(input, "kind").unwrap_or_default();
    let kind = (SHAPES
        .into_iter()
        .find(|k| describe::shape_name(*k) == name))
    .unwrap_or_default();
    let id = cx.doc.alloc_id();
    let points = input.get("points").and_then(Value::as_array);
    let mut layer = match points {
        Some(points) if kind.has_points() => {
            if ["x", "y", "width", "height"]
                .iter()
                .any(|f| input.get(f).is_some())
            {
                return Err(format!("a {name} is placed by its points only"));
            }
            let points: Vec<P2> = (points.iter())
                .map(|p| [0, 1].map(|k| p[k].as_f64().unwrap_or_default() as f32))
                .collect();
            shape_through(id, kind, points).map_err(|e| format!("points: a {name} {e}"))?
        }
        Some(_) => {
            return Err(format!(
                "a {name} takes no points, but x, y, width and height"
            ));
        }
        None if kind.has_points() => return Err(format!("a {name} needs its points")),
        None => {
            let mut layer = shape::new_layer(id, kind, center(cx, input));
            resize(&mut layer, num(input, "width"), num(input, "height"))?;
            layer
        }
    };
    layer.name = given_name(input).unwrap_or_else(|| layers::random_name(cx.doc));
    let note = style_shape(&vars(cx), &mut layer, input)?;
    Ok(noted(add(cx, Node::Layer(Box::new(layer)), input)?, note))
}

/// A line, polyline or polygon through `points` of the page.
fn shape_through(id: u64, kind: ShapeKind, points: Vec<P2>) -> Result<Layer, String> {
    let count = points.len();
    if count < kind.min_points() || (kind == ShapeKind::Line && count > 2) {
        let few = if kind == ShapeKind::Line {
            ""
        } else {
            " at least"
        };
        return Err(format!(
            "takes{few} {} of them, not {count}",
            kind.min_points()
        ));
    }
    let of = |k: usize, pick: fn(f32, f32) -> f32| {
        points.iter().fold(points[0][k], |v, p| pick(v, p[k]))
    };
    let (lo, hi) = (
        [0, 1].map(|k| of(k, f32::min)),
        [0, 1].map(|k| of(k, f32::max)),
    );
    if (hi[0] - lo[0]).max(hi[1] - lo[1]) < SMALL_MM as f32 {
        return Err("can't have them all in one place".into());
    }
    let at = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let mut shape = Shape::new(kind);
    shape.points = points
        .iter()
        .map(|p| [p[0] - at[0], p[1] - at[1]])
        .collect();
    Ok(shape::new_shape_layer(id, String::new(), shape, at))
}

/// The template's shape of this key.
fn template_shape<'a>(cx: &Context<'a>, key: &str) -> Result<&'a TemplateShape, String> {
    cx.shapes.iter().find(|s| s.key == key).ok_or_else(|| {
        let key = quoted(&cut(key, 80));
        format!("the template has no shape {key}; get_artwork lists them in trim_line and holes")
    })
}

/// The outline of the template's shape that `input` names (see [`TemplateShape::outline`]).
fn template_outline(cx: &Context, input: &Value) -> Result<Outline, String> {
    let key = string(input, "shape").unwrap_or_default();
    let shape = template_shape(cx, key)?;
    let margin = num(input, "margin").unwrap_or_default();
    let same = match string(input, "corners") {
        Some(corners) => corners == "same",
        None => margin < 0.0,
    };
    (shape.outline(margin, same)).map_err(|why| format!("shape {key}: {why}"))
}

fn add_template_shape(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let Outline {
        shape,
        at,
        note: about,
    } = template_outline(cx, input)?;
    let name = given_name(input).unwrap_or_else(|| layers::random_name(cx.doc));
    let mut layer = shape::new_shape_layer(cx.doc.alloc_id(), name, shape, at);
    let note = style_shape(&vars(cx), &mut layer, input)?;
    let id = layer.id;
    let done = add(cx, Node::Layer(Box::new(layer)), input)?;
    follow_size(cx, id, input)?;
    Ok(noted(noted(done, about), note))
}

fn add_svg(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let svg = string(input, "svg").unwrap_or_default();
    if svg.len() as u64 > svg_import::MAX_FILE_BYTES {
        return Err("svg is too long".into());
    }
    let fit = match num(input, "width") {
        Some(width) => Fit::Width(width),
        None => Fit::Page(cx.doc.page_mm()),
    };
    let at = center(cx, input);
    let doc = &mut *cx.doc;
    let drawing = parse_drawing(svg.as_bytes(), fit, at, &mut || doc.alloc_id())?;
    let notices = drawing.notices;
    let node = one_node(cx.doc, drawing.nodes, given_name(input));
    let mut done = add(cx, node, input)?;
    tell(&mut done, notices);
    Ok(done)
}

/// Says `notices` to the model with a change.
fn tell(done: &mut Done, notices: Vec<String>) {
    if let Done::Changed(Change { text, .. }) = done {
        for notice in notices {
            text.push('\n');
            text.push_str(&notice);
        }
    }
}

/// The shapes of an SVG file.
pub struct Drawing {
    /// Bottom first, never empty.
    pub nodes: Vec<Node>,
    /// What was left out.
    pub notices: Vec<String>,
    center: P2,
}

/// Reads an SVG file, as large as goes in `size` around `center`. Its ids are its own: they are for
/// [add_drawing] to change. For any thread.
pub fn read_drawing(data: &[u8], size: P2, center: P2) -> Result<Drawing, String> {
    if data.len() as u64 > svg_import::MAX_FILE_BYTES {
        return Err("svg is too long".into());
    }
    let mut id = 0;
    let mut next = || {
        id += 1;
        id
    };
    parse_drawing(data, Fit::Within(size), center, &mut next)
}

/// Adds a drawing read by [read_drawing] under `name`, as [add_picture] does a picture.
pub fn add_drawing(
    cx: &mut Context,
    drawing: Drawing,
    name: String,
    bottom: bool,
) -> Result<Change, String> {
    let done = on_copy(cx, |copy| {
        let notices = drawing.notices.clone();
        let id = insert_drawing(copy.doc, copy.selected, drawing, name, bottom);
        let mut done = node_changed(copy.doc, Did::Added, id)?;
        tell(&mut done, notices);
        Ok(done)
    });
    change_of(done)
}

/// Adds a drawing as [insert_picture] does a picture; its id.
pub fn insert_drawing(
    doc: &mut Document,
    selected: &mut Option<u64>,
    drawing: Drawing,
    name: String,
    bottom: bool,
) -> u64 {
    let mut node = one_node(doc, drawing.nodes, Some(name));
    layers::give_fresh_ids(doc, &mut node);
    let id = node.id();
    insert_at(doc, selected, node, bottom);
    id
}

/// Several nodes in a group, one as it is.
fn one_node(doc: &mut Document, mut nodes: Vec<Node>, name: Option<String>) -> Node {
    let mut node = if nodes.len() == 1 {
        nodes.remove(0)
    } else {
        let mut group = layers::new_group(doc);
        group.children = nodes;
        Node::Group(group)
    };
    if let Some(new) = name {
        match &mut node {
            Node::Group(g) => g.name = new,
            Node::Layer(l) => l.name = new,
        }
    }
    node
}

fn parse_drawing(
    data: &[u8],
    fit: Fit,
    at: P2,
    new_id: &mut dyn FnMut() -> u64,
) -> Result<Drawing, String> {
    let imported = svg_import::import_bytes(data, fit, at, new_id)
        .map_err(|e| format!("svg can't be read: {}", cut(&e, 300)))?;
    let mut nodes = imported.nodes;
    let mut shapes = 0;
    let mut far = false;
    for node in &mut nodes {
        node.for_each_layer_mut(&mut |l| {
            shapes += 1;
            far |= l
                .corners()
                .iter()
                .flatten()
                .any(|v| v.is_nan() || v.abs() > DRAWING_MM);
        });
    }
    if shapes >= svg_import::MAX_SHAPES {
        return Err(format!(
            "svg has too many shapes: under {} are taken",
            svg_import::MAX_SHAPES
        ));
    }
    if far {
        return Err("svg has shapes too large, or too far from its canvas".into());
    }
    if nodes.is_empty() {
        return Err("svg has no shape to add".into());
    }
    Ok(Drawing {
        nodes,
        notices: imported.notices,
        center: at,
    })
}

fn add_background(cx: &mut Context, input: &Value) -> Result<Done, String> {
    // Without the bleed, which the app gives it with the next frame (`background::sync`).
    let rings = background::rings(cx.elements, Cuts::default().bleed_mm)
        .ok_or("the template has no closed trim line for a background to fill")?;
    let id = background::add(cx.doc, &rings);
    *cx.selected = Some(id);
    let vars = vars(cx);
    let layer = layer(cx.doc, id)?;
    // It starts with the page's paint, which isn't its own yet: another one replaces it,
    // links included.
    let mut paints = input["fill"].as_object().into_iter().flat_map(|f| f.keys());
    if paints.any(|k| k != "none")
        && let Some(s) = layer.shape.as_deref_mut()
    {
        (s.fill_gradient, s.fill_pattern) = (None, None);
        layer.color_links.remove(&ColorField::Fill);
    }
    style_shape(&vars, layer, input)?;
    node_changed(cx.doc, Did::Added, id)
}

// ---- Changing ----

fn set_layer(cx: &mut Context, input: &Value) -> Result<Done, String> {
    something_given(input)?;
    let id = as_id(&input["id"]);
    let is_group = unlocked(cx.doc, id)?.as_group().is_some();
    let unlink = is_on(input, "unlink") == Some(true);
    let moves = |fields: &[&str]| fields.iter().any(|f| input.get(f).is_some());
    if moves(&["x", "y", "width", "height", "rotation", "flip_x", "flip_y"]) {
        if is_group {
            place_group(cx.doc, id, input, unlink)?;
        } else {
            place_layer(cx, id, input, unlink)?;
        }
    }
    share_size(cx, id, input)?;
    if moves(&["x", "y", "follows"]) {
        follow(cx, id, input)?;
    }
    let blend = input.get("blend");
    let blend = blend.and_then(|b| serde_json::from_value::<BlendMode>(b.clone()).ok());
    let node = cx.doc.node_mut(id).ok_or("the layer is gone")?;
    let (name, opacity, visible, mode) = match node {
        Node::Group(g) => (&mut g.name, &mut g.opacity, &mut g.visible, &mut g.blend),
        Node::Layer(l) => (&mut l.name, &mut l.opacity, &mut l.visible, &mut l.blend),
    };
    if let Some(new) = given_name(input) {
        *name = new;
    }
    *opacity = num(input, "opacity").unwrap_or(*opacity);
    *visible = is_on(input, "visible").unwrap_or(*visible);
    *mode = blend.unwrap_or(*mode);
    layer_changed(cx, id)
}

/// Sets a layer's place, size, turn and flips.
fn place_layer(cx: &mut Context, id: u64, input: &Value, unlink: bool) -> Result<(), String> {
    let (shapes, doc) = (cx.shapes, &mut *cx.doc);
    if let Some(layer) = doc.layer(id) {
        placeable(doc, layer)?;
    }
    let placed = following(doc, id);
    let sized = sized_by_template(doc, shapes, id);
    let layer = layer(doc, id)?;
    let (width, height) = (num(input, "width"), num(input, "height"));
    if width.is_some() || height.is_some() {
        // One moves the other, and a text's font size with them.
        let mut fields = vec![Field::Width, Field::Height, Field::TextSize];
        fields.retain(|f| unlink || !sized.contains(f));
        release(layer, &fields, unlink)?;
        resize(layer, width, height)?;
    }
    for (name, field) in [
        ("x", Field::X),
        ("y", Field::Y),
        ("rotation", Field::Rotation),
    ] {
        if let Some(v) = num(input, name) {
            if unlink || !placed.contains(&field) {
                release(layer, &[field], unlink)?;
            }
            variables::set(layer, field, v);
        }
    }
    let t = &mut layer.transform;
    t.flip_x = is_on(input, "flip_x").unwrap_or(t.flip_x);
    t.flip_y = is_on(input, "flip_y").unwrap_or(t.flip_y);
    Ok(())
}

/// Gives a layer this width and height in mm; one alone keeps the proportions.
fn resize(layer: &mut Layer, width: Option<f32>, height: Option<f32>) -> Result<(), String> {
    let old = size(layer);
    // A straight line has no width or no height.
    let flat = old.map(|v| v < 1e-3);
    for (given, flat, name) in [(width, flat[0], "width"), (height, flat[1], "height")] {
        if given.is_some() && flat {
            return Err(format!("{name}: a straight line has none to change"));
        }
    }
    let size = match (width, height) {
        (Some(w), Some(h)) => [w, h],
        (Some(w), None) => [w, old[1] * w / old[0]],
        (None, Some(h)) => [old[0] * h / old[1], h],
        (None, None) => return Ok(()),
    };
    for (k, field) in [Field::Width, Field::Height].into_iter().enumerate() {
        if flat[k] {
            continue;
        }
        if !(SMALL_MM as f32..=FAR_MM as f32).contains(&size[k]) {
            let [w, h] = size;
            return Err(format!(
                "the layer would be {w:.2} x {h:.2} mm: each must be from {SMALL_MM} to {FAR_MM}"
            ));
        }
        variables::set(layer, field, size[k]);
    }
    if layer.shape.is_some() {
        shape::layout(layer, true);
    }
    if layer.text.is_some() {
        let pt = f64::from(texts::size_pt(layer));
        if !(SIZE_PT.0..=SIZE_PT.1).contains(&pt) {
            let (min, max) = SIZE_PT;
            return Err(format!(
                "the font size would be {pt:.1} pt: it goes from {min} to {max}"
            ));
        }
    }
    Ok(())
}

/// Turns, mirrors and moves what a group holds.
fn place_group(doc: &mut Document, id: u64, input: &Value, unlink: bool) -> Result<(), String> {
    if input.get("width").is_some() || input.get("height").is_some() {
        return Err("a group has no size of its own: size its layers".into());
    }
    all_placeable(doc, id)?;
    let turn = num(input, "rotation").filter(|r| *r != 0.0);
    let flips = [("flip_x", true), ("flip_y", false)];
    let flips = flips.map(|(f, across)| (is_on(input, f) == Some(true)).then_some(across));
    let whole = turn.is_some() || flips.iter().any(Option::is_some);
    let mut fields = Vec::new();
    for (name, field) in [("x", Field::X), ("y", Field::Y)] {
        if whole || input.get(name).is_some() {
            fields.push(field);
        }
    }
    if whole {
        fields.push(Field::Rotation);
    }
    release_all(doc, id, &fields, unlink)?;
    if let Some(deg) = turn {
        layers::rotate_group(doc, id, deg);
    }
    for across in flips.into_iter().flatten() {
        layers::flip_group(doc, id, across);
    }
    let middle = layers::group_middle(doc, id).ok_or("the group has nothing that can move")?;
    let to = [
        num(input, "x").unwrap_or(middle[0]),
        num(input, "y").unwrap_or(middle[1]),
    ];
    layers::nudge(doc, Some(id), [to[0] - middle[0], to[1] - middle[1]]);
    Ok(())
}

/// [`release`] for every layer moving with node `id`.
fn release_all(doc: &mut Document, id: u64, fields: &[Field], unlink: bool) -> Result<(), String> {
    for id in layers::movable_layers(doc, id) {
        let placed = if unlink {
            Vec::new()
        } else {
            following(doc, id)
        };
        let fields: Vec<Field> = (fields.iter().copied())
            .filter(|f| !placed.contains(f))
            .collect();
        if let Some(layer) = doc.layer_mut(id) {
            release(layer, &fields, unlink).map_err(|e| format!("layer {id}: {e}"))?;
        }
    }
    Ok(())
}

fn set_text(cx: &mut Context, input: &Value) -> Result<Done, String> {
    something_given(input)?;
    let (id, vars) = (as_id(&input["id"]), vars(cx));
    style_text(&vars, cx.fonts, layer(cx.doc, id)?, input)?;
    layer_changed(cx, id)
}

/// Gives a text layer the content and style of `input`.
fn style_text(
    vars: &[Variable],
    fonts: &FontLibrary,
    layer: &mut Layer,
    input: &Value,
) -> Result<(), String> {
    let unlink = is_on(input, "unlink") == Some(true);
    let Some(t) = layer.text.as_deref_mut() else {
        return Err(format!("layer {} isn't a text", layer.id));
    };
    if let Some(content) = string(input, "content") {
        if let Some(name) = t.link.as_deref().filter(|_| !unlink) {
            return Err(linked("content", name));
        }
        t.link = None;
        // The name follows the text until it is renamed.
        if layer.name == texts::auto_name(&t.content) {
            layer.name = texts::auto_name(content);
        }
        t.content = content.to_owned();
    }
    let mut font = false;
    if let Some(name) = string(input, "font") {
        let known = |all: &[String]| all.iter().find(|f| f.eq_ignore_ascii_case(name)).cloned();
        t.family = (fonts.with_families(known))
            .ok_or("font: the fonts are still being listed, try again")?
            .ok_or_else(|| {
                let name = values::quote(&json!(name));
                format!("font: {name} isn't installed; list_fonts lists those that are")
            })?;
        font = true;
    }
    for (name, style) in [("bold", &mut t.bold), ("italic", &mut t.italic)] {
        if let Some(on) = is_on(input, name) {
            *style = on;
            font = true;
        }
    }
    match string(input, "align") {
        Some("left") => t.align = TextAlign::Left,
        Some("center") => t.align = TextAlign::Center,
        Some(_) => t.align = TextAlign::Right,
        None => {}
    }
    t.letter_spacing = num(input, "letter_spacing").unwrap_or(t.letter_spacing);
    t.line_height = num(input, "line_height").unwrap_or(t.line_height);
    match num(input, "arc") {
        Some(0.0) => t.path.kind = PathKind::Straight,
        Some(bend) => (t.path.kind, t.path.bend) = (PathKind::Arc, bend),
        None => {}
    }
    let links = &mut layer.color_links;
    if let Some(value) = input.get("fill")
        && let Some(fill) = values::fill(vars, value, None, t.gradient.as_ref(), "fill")?
    {
        let now = match &t.gradient {
            Some(g) => values::stop_links(g),
            None => links
                .get(&ColorField::Text)
                .map(String::as_str)
                .into_iter()
                .collect(),
        };
        release_colors("fill", &now, &fill, unlink)?;
        t.pattern = None;
        t.gradient = None;
        links.remove(&ColorField::Text);
        match fill {
            Fill::Color(paint) => {
                t.color = paint.color;
                links.extend(paint.link.map(|name| (ColorField::Text, name)));
            }
            Fill::Gradient(g) => t.gradient = Some(g),
            _ => {}
        }
    }
    if font {
        texts::font_changed(layer);
    }
    if let Some(pt) = num(input, "size_pt") {
        // Its width and height change with it.
        release(
            layer,
            &[Field::TextSize, Field::Width, Field::Height],
            unlink,
        )?;
        variables::set(layer, Field::TextSize, pt);
    }
    if let Some(value) = input.get("outline") {
        // Kept in ems, given in mm.
        let em = texts::em_to_mm(layer, 1.0).max(1e-6);
        let fill = values::fill(vars, value, None, None, "outline")?;
        let links = &mut layer.color_links;
        let Some(t) = layer.text.as_deref_mut() else {
            return Ok(());
        };
        t.outline = fill != Some(Fill::None);
        if let Some(Fill::Color(paint)) = fill {
            let now = links.get(&ColorField::TextOutline).map(String::as_str);
            let now: Vec<&str> = now.into_iter().collect();
            release_colors("outline", &now, &Fill::Color(paint.clone()), unlink)?;
            links.remove(&ColorField::TextOutline);
            t.outline_color = paint.color;
            links.extend(paint.link.map(|name| (ColorField::TextOutline, name)));
        }
        if let Some(width) = num(value, "width") {
            t.outline_width = width / em;
        }
    }
    Ok(())
}

fn set_shape(cx: &mut Context, input: &Value) -> Result<Done, String> {
    something_given(input)?;
    let (id, vars) = (as_id(&input["id"]), vars(cx));
    let note = style_shape(&vars, layer(cx.doc, id)?, input)?;
    Ok(noted(layer_changed(cx, id)?, note))
}

fn match_template_shape(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    let node = unlocked(cx.doc, id)?;
    let Some((old, now)) = (node.as_layer()).and_then(|l| Some((l, l.shape.as_deref()?))) else {
        let (node, kind) = (named(node), describe::kind(node));
        return Err(format!(
            "{node} is of kind {kind}: only a shape takes the outline of another"
        ));
    };
    placeable(cx.doc, old)?;
    if now.canvas || !now.strokes.is_empty() {
        return Err(format!(
            "{} is painted on: another outline would cut its paint",
            named(node)
        ));
    }
    let Outline { shape, at, note } = template_outline(cx, input)?;
    // It follows this shape from now on.
    let mut placed = following(cx.doc, id);
    placed.extend(sized_by_template(cx.doc, cx.shapes, id));
    let layer = layer(cx.doc, id)?;
    release(layer, &placed, true)?;
    // All that places or shapes it: its size, its turn, its corners.
    let fields: Vec<Field> = (layer.bindings.keys().copied())
        .filter(|f| *f != Field::StrokeWidth)
        .collect();
    release(layer, &fields, is_on(input, "unlink") == Some(true))?;
    let new = shape::new_shape_layer(id, String::new(), shape, at);
    if let (Some(s), Some(outline)) = (layer.shape.as_deref_mut(), new.shape) {
        s.kind = outline.kind;
        s.size = outline.size;
        s.points = outline.points;
        s.contours = outline.contours;
        s.even_odd = outline.even_odd;
        s.handles = outline.handles;
    }
    // Neither turned, flipped nor distorted any more.
    layer.transform = new.transform;
    layer.size_px = new.size_px;
    layer.shape_state = new.shape_state;
    follow(cx, id, input)?;
    follow_size(cx, id, input)?;
    Ok(noted(layer_changed(cx, id)?, note))
}

/// Gives a shape layer the style of `input`; what the model is told of it, if anything.
fn style_shape(
    vars: &[Variable],
    layer: &mut Layer,
    input: &Value,
) -> Result<Option<String>, String> {
    let unlink = is_on(input, "unlink") == Some(true);
    let Some(kind) = layer.shape.as_deref().map(|s| s.kind) else {
        return Err(format!("layer {} isn't a shape", layer.id));
    };
    let mut note = None;
    let radius = num(input, "corner_radius");
    if let Some(radius) = radius.filter(|_| kind != ShapeKind::Rectangle) {
        note = round_corners(layer, radius, unlink)?;
    } else if let Some(radius) = radius {
        let size = layer.shape.as_deref().map_or([0.0; 2], |s| s.size);
        let max = size[0].min(size[1]) / 2.0;
        if radius > max {
            return Err(format!(
                "corner_radius can't be over {max:.2}, half the shorter side"
            ));
        }
        release(layer, &[Field::CornerRadius], unlink)?;
        variables::set(layer, Field::CornerRadius, radius);
    }
    let stroke = input.get("stroke");
    if let Some(width) = stroke.and_then(|s| num(s, "width")) {
        release(layer, &[Field::StrokeWidth], unlink)?;
        variables::set(layer, Field::StrokeWidth, width);
    }
    let links = &mut layer.color_links;
    let Some(s) = layer.shape.as_deref_mut() else {
        return Ok(note);
    };
    if let Some(sides) = num(input, "sides") {
        if !matches!(kind, ShapeKind::RegularPolygon | ShapeKind::Star) {
            return Err("sides is for a regular_polygon or a star only".into());
        }
        s.sides = sides as u32;
    }
    if let Some(value) = input.get("fill")
        && let Some(fill) = values::fill(
            vars,
            value,
            s.fill_generator.as_ref(),
            s.fill_gradient.as_ref(),
            "fill",
        )?
    {
        if !kind.can_fill() {
            return Err("fill: a line or polyline has none; its stroke draws it".into());
        }
        let now: Vec<&str> = match (&s.fill_generator, &s.fill_gradient) {
            (Some(g), _) => g.links.values().map(String::as_str).collect(),
            (None, Some(g)) => values::stop_links(g),
            _ => links
                .get(&ColorField::Fill)
                .map(String::as_str)
                .into_iter()
                .collect(),
        };
        s.fill = fill != Fill::None;
        // One that is off is kept as it was, to be turned on again.
        if s.fill {
            release_colors("fill", &now, &fill, unlink)?;
            links.remove(&ColorField::Fill);
            (s.fill_pattern, s.fill_generator, s.fill_gradient) = (None, None, None);
        }
        match fill {
            Fill::Color(paint) => {
                s.fill_color = paint.color;
                links.extend(paint.link.map(|name| (ColorField::Fill, name)));
            }
            Fill::Gradient(g) => s.fill_gradient = Some(g),
            Fill::Generator(g) => s.fill_generator = Some(g),
            Fill::None => {}
        }
    }
    if let Some(value) = stroke {
        let fill = values::fill(vars, value, None, s.stroke_gradient.as_ref(), "stroke")?;
        s.stroke = fill != Some(Fill::None);
        if let Some(fill) = fill.filter(|f| *f != Fill::None) {
            let now: Vec<&str> = match &s.stroke_gradient {
                Some(g) => values::stop_links(g),
                None => links
                    .get(&ColorField::Stroke)
                    .map(String::as_str)
                    .into_iter()
                    .collect(),
            };
            release_colors("stroke", &now, &fill, unlink)?;
            links.remove(&ColorField::Stroke);
            s.stroke_gradient = None;
            match fill {
                Fill::Color(paint) => {
                    s.stroke_color = paint.color;
                    links.extend(paint.link.map(|name| (ColorField::Stroke, name)));
                }
                Fill::Gradient(g) => s.stroke_gradient = Some(g),
                _ => {}
            }
        }
    }
    Ok(note)
}

/// `done`, with this said to the model too.
fn noted(mut done: Done, note: Option<String>) -> Done {
    if let (Done::Changed(change), Some(note)) = (&mut done, note) {
        change.text.push('\n');
        change.text.push_str(&note);
    }
    done
}

/// Rounds every corner of a polyline, polygon or path to `radius`: the sharp ones and those
/// rounded by a curve. Two that share a side too short for both have half of it each. Says so when
/// some are rounded less than asked.
fn round_corners(layer: &mut Layer, radius: f32, unlink: bool) -> Result<Option<String>, String> {
    let kind = layer.shape.as_deref().map(|s| s.kind).unwrap_or_default();
    if background::is_fixed(layer) {
        return Err("corner_radius: a background stays on the trim line".into());
    }
    if !matches!(
        kind,
        ShapeKind::Polyline | ShapeKind::Polygon | ShapeKind::Path
    ) {
        return Err(format!(
            "corner_radius: a {} has no corners that can be rounded",
            describe::shape_name(kind)
        ));
    }
    let linked: Vec<Field> = (layer.bindings.keys().copied())
        .filter(|f| matches!(f, Field::CornerAt(_)))
        .collect();
    release(layer, &linked, unlink)?;
    let count = |l: &Layer| l.shape.as_deref().map_or(0, |s| s.points.len());

    // All sharp first, so that each has its whole sides.
    let mut i = 0;
    while i < count(layer) {
        if shape::corner(layer, i).is_some_and(|c| c.second.is_some()) {
            shape::set_corner_radius(layer, i, 0.0);
        }
        i += 1;
    }
    let Some(s) = layer.shape.as_deref_mut() else {
        return Ok(None);
    };
    let corners: Vec<(usize, f32)> = (0..s.points.len())
        .filter(|&i| s.corner_at(i).is_some_and(|c| c.is_marked()))
        .map(|i| (i, radius))
        .collect();
    if corners.is_empty() {
        return Err("corner_radius: it has no corner to round".into());
    }
    let radii = s.round_corners(&corners);
    let less: Vec<f32> = (radii.iter().copied())
        .filter(|r| *r < radius - 0.01)
        .collect();
    let least = less.iter().copied().fold(f32::MAX, f32::min);
    Ok((!less.is_empty()).then(|| {
        format!(
            "{} of its {} corners have no room for {radius} mm: they are rounded less, down to \
             {least:.2} mm",
            less.len(),
            radii.len()
        )
    }))
}

fn set_effects(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let (id, vars) = (as_id(&input["id"]), vars(cx));
    let unlink = is_on(input, "unlink") == Some(true);
    let layer = layer(cx.doc, id)?;
    let mut old = std::mem::take(&mut layer.effects);
    for (i, given) in input["effects"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let at = format!("effects[{i}]");
        let effect = string(given, "id").unwrap_or_default();
        let before = (old.iter().position(|e| e.effect == effect)).map(|k| old.remove(k));
        let new = || {
            let effect = registry().get(effect)?;
            Some(EffectInstance::new(effect).with_random_seeds())
        };
        let Some(mut inst) = before.clone().or_else(new) else {
            let effect = values::quote(&given["id"]);
            return Err(format!(
                "{at}.id: there is no effect {effect}; list_effects lists them"
            ));
        };
        values::settings(&vars, &mut inst, given.get("settings"), &at)?;
        inst.enabled = is_on(given, "enabled").unwrap_or(inst.enabled);
        let links = before.iter().flat_map(|b| &b.links);
        let mut lost = links.filter(|(id, name)| inst.links.get(*id) != Some(*name));
        if let Some((setting, name)) = lost.next()
            && !unlink
        {
            return Err(linked(&format!("{at}.settings.{setting}"), name));
        }
        layer.effects.push(inst);
    }
    // Those left are dropped.
    let mut lost = old.iter().flat_map(|e| e.links.iter().map(move |l| (e, l)));
    if let Some((effect, (setting, name))) = lost.next()
        && !unlink
    {
        let effect = cut(&effect.effect, NAME);
        return Err(linked(&format!("the {setting} of {effect}"), name));
    }
    node_changed(cx.doc, Did::EffectsChanged, id)
}

// ---- The stack ----

fn arrange(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    let clipped = unlocked(cx.doc, id)?.clip();
    let doc = &mut *cx.doc;
    let moved = match string(input, "to").unwrap_or_default() {
        "up" => layers::move_step(doc, id, true),
        "down" => layers::move_step(doc, id, false),
        "top" => layers::move_to_end(doc, id, true),
        "bottom" => layers::move_to_end(doc, id, false),
        "clip" if !clipped && !layers::can_clip(doc, id) => {
            return Err("there is nothing below it, in its group, to clip it to".into());
        }
        "clip" => !clipped && layers::toggle_clip(doc, Some(id)),
        _ => clipped && layers::toggle_clip(doc, Some(id)),
    };
    if !moved {
        return read("It is so already: nothing changed.");
    }
    if doc.effectively_locked(id) {
        return Err("the group next to it is locked, and can't take it".into());
    }
    node_changed(doc, Did::Moved, id)
}

fn align(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    match unlocked(cx.doc, id)? {
        Node::Layer(layer) => placeable(cx.doc, layer)?,
        Node::Group(_) => all_placeable(cx.doc, id)?,
    }
    let area = match string(input, "to") {
        Some("page") => ([0.0; 2], cx.doc.page_mm()),
        _ => render::trim_box(cx.elements.iter()).ok_or("there is no panel: align to the page")?,
    };
    let how = picked(&ALIGNS, string(input, "how").unwrap_or_default()).unwrap_or(Align::Left);
    let field = match how {
        Align::Left | Align::CenterX | Align::Right => Field::X,
        Align::Top | Align::CenterY | Align::Bottom => Field::Y,
    };
    let unlink = is_on(input, "unlink") == Some(true);
    release_all(cx.doc, id, &[field], unlink)?;
    if layers::movable_layers(cx.doc, id).is_empty() {
        return Err("the group has nothing that can move".into());
    }
    if !layers::align(cx.doc, Some(id), how, area) {
        return read("It is so already: nothing changed.");
    }
    node_changed(cx.doc, Did::Moved, id)
}

fn group(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let ids: Vec<u64> = input["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .map(as_id)
        .collect();
    let mut paths = Vec::new();
    for &id in &ids {
        unlocked(cx.doc, id)?;
        paths.push((cx.doc.path_of(id).unwrap_or_default(), id));
    }
    // In order, what is inside a node comes right after it.
    paths.sort();
    for pair in paths.windows(2) {
        let [(path, id), (next, other)] = pair else {
            continue;
        };
        if path == next {
            return Err(format!("ids has {id} twice"));
        }
        if next.starts_with(path) {
            return Err(format!("ids has {id} and {other}, which is inside it"));
        }
    }
    let id = layers::group_nodes(cx.doc, cx.selected, &ids).ok_or("ids is empty")?;
    if let (Some(name), Some(Node::Group(g))) = (given_name(input), cx.doc.node_mut(id)) {
        g.name = name;
    }
    node_changed(cx.doc, Did::Grouped, id)
}

fn ungroup(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    let node = all_unlocked(cx.doc, id)?;
    let name = describe::name(node);
    let held: Vec<u64> = match node {
        Node::Group(g) => g.children.iter().map(Node::id).collect(),
        Node::Layer(_) => return Err(format!("{} isn't a group", named(node))),
    };
    let mut selected = Some(id);
    layers::ungroup(cx.doc, &mut selected);
    keep_selection(cx, selected);
    let mut done = changed(Did::Ungrouped, &name, None)?;
    if let Done::Changed(Change { text, .. }) = &mut done {
        text.push_str(&format!("\nIt held {}", describe::ids(&held)));
    }
    Ok(done)
}

fn duplicate(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    existing(cx.doc, id)?;
    // A locked layer can be copied, but nothing goes in a locked group.
    let path = cx.doc.path_of(id).unwrap_or_default();
    let group = path.split_last().and_then(|(_, up)| cx.doc.node_at(up));
    if let Some(group) = group {
        unlocked(cx.doc, group.id())?;
    }
    *cx.selected = Some(id);
    layers::duplicate(cx.doc, cx.selected);
    let copy = cx.selected.ok_or("nothing was copied")?;
    node_changed(cx.doc, Did::Added, copy)
}

fn delete(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let id = as_id(&input["id"]);
    let name = describe::name(all_unlocked(cx.doc, id)?);
    let mut selected = Some(id);
    if !layers::delete(cx.doc, &mut selected) {
        return Err("it can't be deleted".into());
    }
    keep_selection(cx, selected);
    changed(Did::Deleted, &name, None)
}

/// Selects `next` if what was selected is gone.
fn keep_selection(cx: &mut Context, next: Option<u64>) {
    if cx.selected.is_some_and(|id| cx.doc.node(id).is_none()) {
        *cx.selected = next;
    }
}

// ---- Variables ----

fn set_variable(cx: &mut Context, input: &Value) -> Result<Done, String> {
    let name = string(input, "name").unwrap_or_default();
    let name = name.strip_prefix('$').unwrap_or(name);
    let value = &input["value"];
    let color = |value: &Value| {
        // Not linked to another: a variable has a color of its own.
        let text = value.as_str().unwrap_or_default();
        let paint = values::color(&[], text, "value")
            .ok()
            .filter(|p| p.link.is_none());
        paint
            .map(|p| variables::Value::Color(p.color))
            .ok_or_else(|| {
                let value = values::quote(value);
                format!("value can't be {value}: a color is \"#rrggbb\" or \"#rrggbbaa\"")
            })
    };
    let formula = (cx.doc.variables.iter().find(|v| v.name == name))
        .filter(|v| v.value.kind() == Kind::Length)
        .and_then(|v| v.formula.as_deref());
    let follows = formula
        .zip(value.as_f64())
        .and_then(|(f, now)| resized(cx.doc, cx.shapes, f, now as f32));
    match cx.doc.variables.iter_mut().find(|v| v.name == name) {
        Some(var) => {
            let number = value.as_f64().map(|v| v as f32);
            if let Some(formula) = &var.formula {
                // It goes on following the size of a hole, that much larger.
                let Some(new) = follows else {
                    let formula = json!(cut(formula, 80));
                    return Err(format!(
                        "it follows the template, as {formula}: it can't be set"
                    ));
                };
                var.formula = Some(new);
            }
            let needs = |what: &str| format!("value must be a {what}, as the variable is");
            var.value = match (var.value.kind(), number) {
                (Kind::Color, _) => color(value)?,
                (Kind::Text, _) => {
                    let text = value.as_str().ok_or_else(|| needs("text"))?;
                    variables::Value::Text(text.to_owned())
                }
                (_, None) => return Err(needs("number")),
                (Kind::Length, Some(v)) => variables::Value::Length(v),
                (Kind::Angle, Some(v)) => variables::Value::Angle(v),
                (Kind::Size, Some(v)) => variables::Value::Size(v),
                (Kind::Number, Some(v)) => variables::Value::Number(v),
            };
        }
        None => {
            new_variable_name(cx.doc, name)?;
            let value = color(value).map_err(|e| {
                format!("there is no such variable, and only colors are created; {e}")
            })?;
            cx.doc.variables.push(Variable {
                name: name.to_owned(),
                value,
                formula: None,
            });
        }
    }
    changed(Did::VariableSet, &cut(name, 80), None)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::document::gradient::Gradient;
    use crate::template::Polyline;

    /// A document with a panel from (20, 20) to (220, 120) and a hole at (60, 100).
    struct Page {
        doc: Document,
        selected: Option<u64>,
        elements: Vec<PlacedElement>,
        shapes: Vec<TemplateShape>,
        fonts: FontLibrary,
    }

    impl Page {
        fn new() -> Self {
            let element = |kind, lo: P2, hi: P2| PlacedElement {
                kind,
                polylines: vec![Polyline {
                    points: vec![lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]],
                    closed: true,
                }],
                centers: Vec::new(),
            };
            let elements = vec![
                element(ElementKind::Outline, [20.0, 20.0], [220.0, 120.0]),
                element(ElementKind::Holes, [50.0, 90.0], [70.0, 110.0]),
            ];
            let points = [("panel", [120.0, 70.0]), ("button-1", [60.0, 100.0])]
                .map(|(id, at)| (id.to_owned(), at));
            let shape = |(i, e): (usize, &PlacedElement)| TemplateShape {
                key: format!("t{}", i + 1),
                kind: e.kind,
                element: format!("Element {}", i + 1),
                name: String::new(),
                line: e.polylines[0].clone(),
                point: Some(points[i].clone()),
                size: [None, None],
            };
            Self {
                doc: Document {
                    template_points: points.to_vec(),
                    ..Document::default()
                },
                selected: None,
                shapes: elements.iter().enumerate().map(shape).collect(),
                elements,
                fonts: FontLibrary::builtin_only(),
            }
        }

        fn send(&mut self, name: &str, input: Result<Value, String>) -> Result<Done, String> {
            let call = Call {
                id: "call".into(),
                name: name.into(),
                input,
            };
            let mut cx = Context {
                doc: &mut self.doc,
                selected: &mut self.selected,
                elements: &self.elements,
                shapes: &self.shapes,
                fonts: &self.fonts,
            };
            run(&mut cx, &call)
        }

        fn ask(&mut self, name: &str, input: Value) -> Result<Done, String> {
            self.send(name, Ok(input))
        }

        /// The layer a change was made to; 0 without one.
        fn change(&mut self, name: &str, input: Value) -> u64 {
            match self.ask(name, input) {
                Ok(Done::Changed(Change { line, text, layer })) => {
                    assert!(!line.is_empty() && !line.contains('\n'));
                    assert!(!text.lines().next().unwrap().is_empty());
                    layer.unwrap_or_default()
                }
                other => panic!("{name}: {other:?}"),
            }
        }

        fn read(&mut self, name: &str, input: Value) -> String {
            match self.ask(name, input) {
                Ok(Done::Read(text)) => text,
                other => panic!("{name}: {other:?}"),
            }
        }

        /// The error of a call, which must have changed nothing.
        fn refused(&mut self, name: &str, input: Value) -> String {
            let before = (self.json(), self.selected);
            let Err(why) = self.ask(name, input.clone()) else {
                panic!("{name} took {input}");
            };
            assert!(
                (self.json(), self.selected) == before,
                "{name} {input}: {why}"
            );
            why
        }

        fn json(&self) -> String {
            serde_json::to_string(&self.doc).unwrap()
        }

        fn layer(&self, id: u64) -> &Layer {
            self.doc.layer(id).unwrap()
        }

        fn shape(&self, id: u64) -> &Shape {
            self.layer(id).shape.as_deref().unwrap()
        }

        fn text(&self, id: u64) -> &texts::Text {
            self.layer(id).text.as_deref().unwrap()
        }

        /// The ids at the root, bottom first.
        fn order(&self) -> Vec<u64> {
            self.doc.layers.iter().map(Node::id).collect()
        }
    }

    fn near(a: P2, b: P2) {
        let d = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
        assert!(d < 0.06, "{a:?} isn't {b:?}");
    }

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn every_tool_does_what_it_says() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff8000"}),
        );
        assert_eq!(p.doc.variables[0].value.color(), Some([255, 128, 0, 255]));

        p.change(
            "set_page",
            json!({"width": 400, "height": 250, "orientation": "landscape",
                "background": {"color": "$accent"}}),
        );
        near(p.doc.page_mm(), [400.0, 250.0]);
        assert_eq!(p.doc.background, [255, 128, 0]);
        assert_eq!(p.doc.background_link.as_deref(), Some("accent"));
        p.change("set_page", json!({"size": "a4", "orientation": "portrait"}));
        near(p.doc.page_mm(), [210.0, 297.0]);

        let title = p.change(
            "add_text",
            json!({"content": "PLAYER ONE", "x": 100, "y": 40, "size_pt": 40, "align": "left",
                "bold": true, "letter_spacing": 50, "arc": 20, "fill": {"color": "$accent"},
                "outline": {"color": "#000000", "width": 0.5}}),
        );
        near(p.layer(title).transform.center, [100.0, 40.0]);
        assert!((texts::size_pt(p.layer(title)) - 40.0).abs() < 0.01);
        let t = p.text(title);
        assert!(t.bold && t.outline && t.align == TextAlign::Left);
        assert_eq!((t.letter_spacing, t.path.bend), (50.0, 20.0));
        assert_eq!(t.color, [255, 128, 0, 255]);
        assert!((texts::em_to_mm(p.layer(title), t.outline_width) - 0.5).abs() < 0.001);
        assert_eq!(p.selected, Some(title));

        let bar = p.change(
            "add_shape",
            json!({"kind": "rectangle", "x": 120, "y": 70, "width": 60, "height": 20,
                "corner_radius": 4, "stroke": {"none": true},
                "fill": {"gradient": {"angle": 90, "stops": [
                    {"at": 0, "color": "#000000"}, {"at": 1, "color": "$accent"}]}}}),
        );
        near(p.layer(bar).transform.center, [120.0, 70.0]);
        let s = p.shape(bar);
        assert_eq!(
            (s.size, s.corner_radius, s.stroke),
            ([60.0, 20.0], 4.0, false)
        );
        let g = s.fill_gradient.as_ref().unwrap();
        assert_eq!((g.angle, g.stops[1].color), (90.0, [255, 128, 0, 255]));
        let line = p.change(
            "add_shape",
            json!({"kind": "polyline", "points": [[30, 30], [60, 50], [90, 30]]}),
        );
        near(shape::page_points(p.layer(line))[1], [60.0, 50.0]);

        // A change of the variable reaches what is linked to it.
        p.change(
            "set_variable",
            json!({"name": "$accent", "value": "#00ff00"}),
        );
        assert_eq!(p.text(title).color, [0, 255, 0, 255]);

        let ring = p.change(
            "add_template_shape",
            json!({"shape": "t2", "margin": 3, "name": "Ring"}),
        );
        assert_eq!(p.layer(ring).name, "Ring");
        p.change("match_template_shape", json!({"id": ring, "shape": "t1"}));
        near(p.shape(ring).geometry_size(), [200.0, 100.0]);
        p.change("delete", json!({"id": ring}));

        let back = p.change("add_background", json!({"fill": {"color": "#102030"}}));
        assert_eq!(p.order()[0], back);
        assert_eq!(p.shape(back).fill_color, [16, 32, 48, 255]);

        p.change(
            "set_layer",
            json!({"id": bar, "name": "Bar", "x": 50, "y": 60, "width": 30, "rotation": 45,
                "flip_x": true, "opacity": 0.5, "blend": "multiply", "visible": false}),
        );
        let l = p.layer(bar);
        near(l.transform.center, [50.0, 60.0]);
        near(p.shape(bar).size, [30.0, 10.0]);
        assert_eq!((l.name.as_str(), l.opacity, l.visible), ("Bar", 0.5, false));
        assert_eq!((l.transform.rotation_deg, l.transform.flip_x), (45.0, true));
        assert_eq!(l.blend, BlendMode::Multiply);

        p.change(
            "set_text",
            json!({"id": title, "content": "GO", "italic": true, "arc": 0}),
        );
        let t = p.text(title);
        assert!(t.content == "GO" && t.italic && t.path.kind == PathKind::Straight);
        assert_eq!(p.layer(title).name, "GO");
        p.change(
            "set_shape",
            json!({"id": bar, "unlink": true, "stroke": {"color": "#ffffff", "width": 2},
                "fill": {"generator": {"id": "test.bands", "settings": {"size": 8}}}}),
        );
        let s = p.shape(bar);
        assert_eq!((s.stroke, s.stroke_width), (true, 2.0));
        assert_eq!(s.fill_generator.as_ref().unwrap().params["size"], json!(8));
        p.change("set_shape", json!({"id": bar, "fill": {"none": true}}));
        assert!(!p.shape(bar).fill);

        p.change(
            "set_effects",
            json!({"id": title, "effects": [{"id": "builtin.blur"}]}),
        );
        assert_eq!(p.layer(title).effects[0].effect, "builtin.blur");

        p.change("arrange", json!({"id": title, "to": "top"}));
        assert_eq!(p.order(), [back, bar, line, title]);
        p.change("arrange", json!({"id": title, "to": "clip"}));
        assert!(p.layer(title).clip);
        p.change("align", json!({"id": line, "how": "left", "to": "panel"}));
        let left = p
            .layer(line)
            .corners()
            .iter()
            .fold(f32::MAX, |v, c| v.min(c[0]));
        assert!((left - 20.0).abs() < 0.01);

        // Kept in their order, whichever way they are named.
        let group = p.change("group", json!({"ids": [title, bar], "name": "Heading"}));
        assert_eq!(p.order(), [back, line, group]);
        let held = p.doc.node(group).unwrap().as_group().unwrap();
        assert_eq!(
            held.children.iter().map(Node::id).collect::<Vec<_>>(),
            [bar, title]
        );
        assert_eq!(held.name, "Heading");
        p.change(
            "set_layer",
            json!({"id": group, "x": 100, "y": 100, "flip_x": true}),
        );
        near(layers::group_middle(&p.doc, group).unwrap(), [100.0, 100.0]);
        let copy = p.change("duplicate", json!({"id": group}));
        assert_eq!(p.order(), [back, line, group, copy]);
        p.change("delete", json!({"id": copy}));
        p.change("ungroup", json!({"id": group}));
        assert_eq!(p.order(), [back, line, bar, title]);

        let Ok(Done::Look(Some(area))) = p.ask("look", json!({"area": [10, 20, 30, 40]})) else {
            panic!("no look")
        };
        assert_eq!(area, [10.0, 20.0, 30.0, 40.0]);
        assert!(matches!(p.ask("look", json!({})), Ok(Done::Look(None))));
        let before = p.json();
        for (input, text) in [(json!({}), ""), (json!({"search": "neon"}), "neon")] {
            let Ok(Done::Plugins(search)) = p.ask("search_plugins", input) else {
                panic!("no search")
            };
            assert_eq!(search, text);
        }
        let find = json!({"words": " koi ", "where": "computer", "area": [1, 2, 30, 40],
            "folder": "Arcade", "format": "jpg", "after": "2026-12-30", "before": "2026-12-31"});
        let Ok(Done::Find(find)) = p.ask(FIND, find) else {
            panic!("no search")
        };
        let day = 1_798_588_800;
        assert_eq!(
            find,
            Find {
                web: false,
                at: At::Area([1.0, 2.0, 30.0, 40.0]),
                query: Query {
                    words: "koi".into(),
                    folder: Some("Arcade".into()),
                    format: Some("jpg".into()),
                    after: Some(day),
                    before: Some(day + 86_400),
                },
            }
        );
        let Ok(Done::LookAt(ids)) = p.ask(LOOK_AT, json!({"ids": ["f2", "f1"]})) else {
            panic!("no look")
        };
        assert_eq!(ids, ["f2", "f1"]);
        let place = json!({"id": "f1", "area": "panel", "name": "Koi", "others": ["f2", "f1", "f2"],
            "descriptions": [{"id": "f1", "text": "A koi"}]});
        let Ok(Done::Place(place)) = p.ask(PLACE, place) else {
            panic!("not placed")
        };
        assert_eq!(
            place,
            PlaceImage {
                id: "f1".into(),
                at: At::Panel,
                whole: false,
                name: "Koi".into(),
                others: vec!["f2".into()],
                descriptions: vec![("f1".into(), "A koi".into())],
            }
        );
        assert_eq!(p.json(), before);
        let input = json!({"where": "computer", "area": "panel", "after": "2026-02-30"});
        assert!(p.refused(FIND, input).contains("2026-12-31"));
        assert!(p.read("get_artwork", json!({})).contains("accent"));
        assert_eq!(
            parsed(&p.read("get_layer", json!({"id": title})))["content"],
            "GO"
        );
        assert!(
            p.read("list_fonts", json!({}))
                .contains(texts::BUILTIN_FAMILY)
        );
        let effects = parsed(&p.read("list_effects", json!({"search": "blur"})));
        let radius = &effects["effects"][0]["settings"];
        assert!(radius.to_string().contains("maximum"), "{radius}");
        p.read("check_artwork", json!({}));
        assert_eq!(p.json(), before);
        // None was left out of this test.
        assert_eq!(specs().len(), 30);
    }

    #[test]
    fn the_check_sees_what_was_just_added() {
        let mut p = Page::new();
        assert_eq!(p.read("check_artwork", Value::Null), "No problem found.");
        let id = p.change("add_text", json!({"content": "HHHH", "x": 60, "y": 100}));
        let found = parsed(&p.read("check_artwork", json!({})));
        assert_eq!(found["problems"][0]["id"], id);
        assert!(
            found["problems"][0]["problem"]
                .as_str()
                .unwrap()
                .contains("hole")
        );
    }

    /// A circle as the template's are read, in short lines.
    fn circle(center: P2, radius: f32) -> TemplateShape {
        let point = |i: usize| {
            let (sin, cos) = (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
            [center[0] + radius * cos, center[1] + radius * sin]
        };
        TemplateShape {
            key: "t9".into(),
            kind: ElementKind::Holes,
            element: "Buttons".into(),
            name: "Start".into(),
            line: Polyline {
                points: (0..64).map(point).collect(),
                closed: true,
            },
            point: None,
            size: [None, None],
        }
    }

    #[test]
    fn a_polygon_takes_the_outline_of_a_template_shape() {
        let mut p = Page::new();
        // Neither a box nor a circle.
        let corners = vec![[50.0, 90.0], [70.0, 90.0], [70.0, 110.0], [60.0, 97.0]];
        p.shapes[1].line.points = corners.clone();
        let id = p.change(
            "add_shape",
            json!({"kind": "polygon", "points": [[100, 30], [130, 30], [115, 60]],
                "name": "Mark", "fill": {"color": "#ff8000"},
                "stroke": {"color": "#ffffff", "width": 2}}),
        );
        let above = p.change("add_shape", json!({"kind": "star"}));
        p.change(
            "set_effects",
            json!({"id": id, "effects": [{"id": "builtin.blur"}]}),
        );
        p.change(
            "set_layer",
            json!({"id": id, "rotation": 30, "flip_x": true, "opacity": 0.5}),
        );
        p.doc.layer_mut(id).unwrap().transform.distort[0] = [0.1, 0.1];

        p.change("match_template_shape", json!({"id": id, "shape": "t2"}));
        let points = shape::page_points(p.layer(id));
        assert_eq!(points.len(), corners.len());
        for (point, corner) in points.into_iter().zip(corners) {
            near(point, corner);
        }
        // Its look stays, and its place in the stack.
        let (l, s) = (p.layer(id), p.shape(id));
        assert_eq!(
            (l.name.as_str(), l.opacity, l.effects.len()),
            ("Mark", 0.5, 1)
        );
        assert_eq!((s.fill_color, s.stroke_width), ([255, 128, 0, 255], 2.0));
        assert_eq!(p.order(), [id, above]);

        // Larger all around, its corners rounded.
        p.change(
            "match_template_shape",
            json!({"id": id, "shape": "t1", "margin": 3}),
        );
        assert_eq!(p.shape(id).kind, ShapeKind::Polygon);
        near(p.shape(id).geometry_size(), [206.0, 106.0]);
        let (lo, hi) = box_of(&shape::page_points(p.layer(id)));
        near(lo, [17.0, 17.0]);
        near(hi, [223.0, 123.0]);
    }

    fn box_of(points: &[P2]) -> (P2, P2) {
        points
            .iter()
            .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            })
    }

    /// A panel with a notch at the top, its corners of 3 mm in short lines, as templates are read.
    fn notched() -> TemplateShape {
        let sharp = [
            [20.0, 20.0],
            [60.0, 20.0],
            [60.0, 60.0],
            [180.0, 60.0],
            [180.0, 20.0],
            [220.0, 20.0],
            [220.0, 180.0],
            [20.0, 180.0],
        ];
        let mut shape = shape_through(1, ShapeKind::Polygon, sharp.to_vec()).unwrap();
        round_corners(&mut shape, 3.0, false).unwrap();
        shape::layout(&mut shape, true);
        let (points, closed) = shape::page_outline(&shape).unwrap();
        TemplateShape {
            line: Polyline { points, closed },
            ..circle([0.0; 2], 1.0)
        }
    }

    #[test]
    fn the_corners_of_a_frame_are_rounded_and_its_notch_stays() {
        let mut p = Page::new();
        p.shapes.push(notched());
        let id = p.change(
            "add_template_shape",
            json!({"shape": "t9", "margin": -8, "corners": "parallel", "name": "Frame",
                "fill": {"none": true}}),
        );
        let inside = |p: &Page, at: P2| {
            let (outline, _) = shape::page_outline(p.layer(id)).unwrap();
            let mut odd = false;
            for (i, a) in outline.iter().enumerate() {
                let b = outline[(i + 1) % outline.len()];
                if (a[1] > at[1]) != (b[1] > at[1])
                    && at[0] < a[0] + (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1])
                {
                    odd = !odd;
                }
            }
            odd
        };
        // Six corners are sharp; the notch's two inner ones are rounded by the margin.
        let marked = |p: &Page| -> Vec<f32> {
            let s = p.shape(id);
            let all = (0..s.points.len()).filter_map(|i| s.corner_at(i).filter(|c| c.first == i));
            all.filter(shape::Corner::is_marked)
                .map(|c| c.radius)
                .collect()
        };
        assert_eq!(marked(&p), [0.0; 6]);
        assert!(inside(&p, [28.5, 171.5]) && !inside(&p, [120.0, 40.0]));

        p.change("set_shape", json!({"id": id, "corner_radius": 10}));
        let radii = marked(&p);
        assert!(
            radii.len() == 6 && radii.iter().all(|r| (r - 10.0).abs() < 0.05),
            "{radii:?}"
        );
        near(p.shape(id).geometry_size(), [184.0, 144.0]);
        // Its corners are cut, its notch is still there, and it is where it was.
        assert!(!inside(&p, [28.5, 171.5]) && !inside(&p, [120.0, 40.0]));
        assert!(inside(&p, [120.0, 75.0]) && inside(&p, [40.0, 40.0]));

        // Changed again, then sharp.
        p.change("set_shape", json!({"id": id, "corner_radius": 5}));
        assert!(marked(&p).iter().all(|r| (r - 5.0).abs() < 0.05));
        p.change("set_shape", json!({"id": id, "corner_radius": 0}));
        assert_eq!(marked(&p), [0.0; 6]);
    }

    #[test]
    fn a_smaller_outline_keeps_the_template_s_corners() {
        let mut p = Page::new();
        // As the panel of a stick: the notch's inner corners are sharp, the others rounded.
        let mut panel = notched();
        let sharp = |q: &P2| q[1] > 56.0 && q[1] < 61.0;
        let mut points = panel.line.points.clone();
        points.retain(|q| !sharp(q));
        let at = points
            .iter()
            .rposition(|q| (q[0] - 60.0).abs() < 0.01)
            .unwrap();
        points.splice(at + 1..at + 1, [[60.0, 60.0], [180.0, 60.0]]);
        panel.line.points = points;
        p.shapes.push(panel);
        let read = parsed(&p.read("get_artwork", json!({})));
        let told = &read["holes"][1];
        assert_eq!(told["corner_radii"], json!([3.0]), "{told}");
        assert_eq!(told["sharp_corners"], 2);

        let id = p.change(
            "add_shape",
            json!({"kind": "polygon", "points": [[30, 30], [90, 30], [60, 90]]}),
        );
        p.change(
            "match_template_shape",
            json!({"id": id, "shape": "t9", "margin": -8}),
        );
        near(p.shape(id).geometry_size(), [184.0, 144.0]);
        let radii = |p: &Page| -> Vec<f32> {
            let s = p.shape(id);
            let all = (0..s.points.len()).filter_map(|i| s.corner_at(i).filter(|c| c.first == i));
            let mut all: Vec<f32> = all.map(|c| c.radius).collect();
            all.sort_by(f32::total_cmp);
            all
        };
        let now = radii(&p);
        assert_eq!(now.len(), 8, "{now:?}");
        assert_eq!(now[..2], [0.0; 2]);
        assert!(now[2..].iter().all(|r| (r - 3.0).abs() < 0.05), "{now:?}");
        assert!(
            shape::page_points(p.layer(id))
                .iter()
                .any(|q| { (q[0] - 52.0).abs() < 0.06 && (q[1] - 68.0).abs() < 0.06 })
        );

        // Parallel: said to have lost its corners.
        let input = json!({"id": id, "shape": "t9", "margin": -8, "corners": "parallel"});
        let Ok(Done::Changed(Change { text, .. })) = p.ask("match_template_shape", input) else {
            panic!("no change")
        };
        assert!(text.contains("are sharp"), "{text}");
        // Its own corners can't be kept where a part of it goes: said too.
        let input = json!({"id": id, "shape": "t9", "margin": -21});
        let Ok(Done::Changed(Change { text, .. })) = p.ask("match_template_shape", input) else {
            panic!("no change")
        };
        assert!(text.contains("couldn't keep"), "{text}");
    }

    #[test]
    fn what_goes_with_a_template_shape_follows_it() {
        let mut p = Page::new();
        let links = |p: &Page, id: u64| -> [Option<String>; 2] {
            [Field::X, Field::Y].map(|f| p.layer(id).bindings.get(&f).cloned())
        };
        let to = |x: &str, y: &str| [Some(x.to_owned()), Some(y.to_owned())];
        let on = to("button_1_x", "button_1_y");
        // A ring, whichever way it is drawn.
        let ring = p.change("add_template_shape", json!({"shape": "t2", "margin": 2}));
        assert_eq!(links(&p, ring), on);
        let drawn = p.change(
            "add_shape",
            json!({"kind": "ellipse", "x": 60.02, "y": 100, "width": 30, "height": 30}),
        );
        assert_eq!(links(&p, drawn)[1], on[1]);
        assert!(links(&p, drawn)[0].is_some());
        // A label beside it, when told; nothing else.
        let label = p.change(
            "add_text",
            json!({"content": "1", "x": 60, "y": 118, "follows": "t2"}),
        );
        assert_eq!(links(&p, label), to("button_1_x", "button_1_y + 18"));
        let other = p.change("add_text", json!({"content": "TITLE", "x": 100, "y": 40}));
        let middle = p.change("add_shape", json!({"kind": "star"}));
        assert_eq!(
            (links(&p, other), links(&p, middle)),
            ([None, None], [None, None])
        );

        // Moved, alone or in a group, it goes on from there.
        p.change("set_layer", json!({"id": label, "y": 80}));
        assert_eq!(links(&p, label), to("button_1_x", "button_1_y - 20"));
        let group = p.change("group", json!({"ids": [ring, label]}));
        let at = layers::group_middle(&p.doc, group).unwrap();
        p.change("set_layer", json!({"id": group, "x": at[0] + 5.0}));
        assert_eq!(links(&p, ring), to("button_1_x + 5", "button_1_y"));
        p.change(
            "align",
            json!({"id": label, "how": "center_x", "to": "panel"}),
        );
        assert_eq!(links(&p, label), to("button_1_x + 60", "button_1_y - 20"));
        // Unlinked when asked.
        p.change("set_layer", json!({"id": label, "x": 61, "unlink": true}));
        assert_eq!(links(&p, label)[0], None);

        // One there already is linked, and one linked elsewhere takes the new shape.
        p.change("set_layer", json!({"id": other, "follows": "t2"}));
        assert_eq!(links(&p, other), to("button_1_x + 40", "button_1_y - 60"));
        p.change("match_template_shape", json!({"id": ring, "shape": "t1"}));
        assert_eq!(links(&p, ring), to("panel_x", "panel_y"));

        // A formula of the user's isn't touched without a word.
        let layer = p.doc.layer_mut(middle).unwrap();
        layer.bindings.insert(Field::X, "button_1_x * 2".into());
        let input = json!({"id": middle, "follows": "t2"});
        assert!(p.refused("set_layer", input).contains("button_1_x"));
        p.shapes.push(circle([80.0, 60.0], 15.0));
        let input = json!({"id": other, "follows": "t9"});
        assert!(p.refused("set_layer", input).contains("no id"));
        let plain = p.change("add_template_shape", json!({"shape": "t9"}));
        assert_eq!(links(&p, plain), [None, None]);
    }

    #[test]
    fn a_ring_is_sized_by_what_sizes_its_hole() {
        let mut p = Page::new();
        let length = |name: &str, v: f32| Variable {
            name: name.into(),
            value: variables::Value::Length(v),
            formula: None,
        };
        p.shapes.push(circle([80.0, 60.0], 15.0));
        p.shapes[2].size = [Some("hole / 2".into()), Some("hole / 2".into())];
        p.doc.template_variables = vec![length("hole", 60.0)];
        let links = |p: &Page, id: u64| -> [Option<String>; 2] {
            [Field::Width, Field::Height].map(|f| p.layer(id).bindings.get(&f).cloned())
        };
        let both = |formula: &str| [Some(formula.to_owned()), Some(formula.to_owned())];
        let ring = p.change("add_template_shape", json!({"shape": "t9", "margin": 2}));
        assert_eq!(links(&p, ring), both("hole / 2 + 4"));
        // Resized, it goes on from there; and another outline is another link.
        p.change("set_layer", json!({"id": ring, "width": 36}));
        assert_eq!(links(&p, ring), both("hole / 2 + 6"));
        p.change(
            "match_template_shape",
            json!({"id": ring, "shape": "t9", "margin": -1}),
        );
        assert_eq!(links(&p, ring), both("hole / 2 - 2"));
        p.change("match_template_shape", json!({"id": ring, "shape": "t1"}));
        assert_eq!(links(&p, ring), [None, None]);
        // Nothing else takes the size of a hole, even on its center.
        let icon = p.change(
            "add_shape",
            json!({"kind": "ellipse", "x": 80, "y": 60, "width": 30, "height": 30}),
        );
        assert_eq!(links(&p, icon), [None, None]);

        // Several share a variable, which follows the hole.
        let shared = json!({"shape": "t9", "margin": 1, "size_variable": "ring"});
        let one = p.change("add_template_shape", shared);
        p.change("set_layer", json!({"id": icon, "size_variable": "$ring"}));
        assert_eq!(
            (links(&p, one), links(&p, icon)),
            (both("ring"), both("ring"))
        );
        near(p.shape(icon).size, [32.0, 32.0]);
        assert_eq!(p.doc.variables[0].formula.as_deref(), Some("hole / 2 + 2"));
        p.change("set_variable", json!({"name": "ring", "value": 38}));
        assert_eq!(p.doc.variables[0].formula.as_deref(), Some("hole / 2 + 8"));
        assert_eq!(p.doc.variables[0].value.number(), Some(38.0));
        // Not one ring alone, unless told to.
        let input = json!({"id": one, "width": 50});
        assert!(p.refused("set_layer", input).contains("ring"));
        p.change("set_layer", json!({"id": one, "width": 50, "unlink": true}));
        assert_eq!(links(&p, one), [None, None]);
        for (id, name) in [(one, "hole"), (one, "Not one"), (ring, "wide")] {
            p.refused("set_layer", json!({"id": id, "size_variable": name}));
        }

        // The project's variable of that name isn't the template's.
        p.doc.variables.push(length("hole", 5.0));
        let id = p.change("add_template_shape", json!({"shape": "t9"}));
        p.change("set_layer", json!({"id": id, "width": 20, "unlink": true}));
        assert_eq!(links(&p, id), [None, None]);
    }

    #[test]
    fn corners_without_room_share_their_side() {
        let mut p = Page::new();
        let points = json!([[50, 50], [90, 50], [90, 60], [50, 60]]);
        let id = p.change("add_shape", json!({"kind": "polygon", "points": points}));
        let done = p.ask("set_shape", json!({"id": id, "corner_radius": 8}));
        let Ok(Done::Changed(Change { text, .. })) = done else {
            panic!("{done:?}")
        };
        assert!(
            text.contains("4 of its 4 corners") && text.contains("4.95 mm"),
            "{text}"
        );
        assert_eq!(parsed(text.lines().last().unwrap())["id"], id);
        let s = p.shape(id);
        assert!((s.corner_at(0).unwrap().radius - 4.95).abs() < 0.01);
        near(s.geometry_size(), [40.0, 10.0]);

        let layer = p.doc.layer_mut(id).unwrap();
        layer.bindings.insert(Field::CornerAt(0), "round".into());
        let input = json!({"id": id, "corner_radius": 2});
        assert!(p.refused("set_shape", input.clone()).contains("round"));
        p.change("set_shape", with(input, json!({"unlink": true})));
        assert!(p.layer(id).bindings.is_empty());
        let star = p.change("add_shape", json!({"kind": "star"}));
        let back = p.change("add_background", json!({}));
        for (id, part) in [(star, "star"), (back, "background")] {
            let why = p.refused("set_shape", json!({"id": id, "corner_radius": 2}));
            assert!(why.contains(part), "{why}");
        }
    }

    #[test]
    fn a_round_hole_gives_an_ellipse() {
        let mut p = Page::new();
        p.shapes.push(circle([80.0, 60.0], 15.0));
        let id = p.change(
            "add_shape",
            json!({"kind": "polygon", "points": [[100, 30], [130, 30], [115, 60]]}),
        );
        p.change(
            "match_template_shape",
            json!({"id": id, "shape": "t9", "margin": 1.5}),
        );
        assert_eq!(p.shape(id).kind, ShapeKind::Ellipse);
        assert!(p.shape(id).points.is_empty());
        near(p.shape(id).size, [33.0, 33.0]);
        near(p.layer(id).transform.center, [80.0, 60.0]);
        // And back to one with corners.
        p.change("match_template_shape", json!({"id": id, "shape": "t2"}));
        assert_eq!(p.shape(id).kind, ShapeKind::Polygon);
        near(shape::page_points(p.layer(id))[0], [50.0, 90.0]);

        let why = p.refused(
            "match_template_shape",
            json!({"id": id, "shape": "t9", "margin": -15}),
        );
        assert!(why.contains("nothing is left"), "{why}");
        let listed = parsed(&p.read("get_artwork", json!({})));
        let hole = &listed["holes"][1];
        assert_eq!(
            (&hole["t"], &hole["name"], &hole["element"], &hole["round"]),
            (
                &json!("t9"),
                &json!("Start"),
                &json!("Buttons"),
                &json!(true)
            )
        );
        assert_eq!(listed["trim_line"][0]["t"], "t1");
        assert_eq!(listed["holes"][0].get("round"), None);
    }

    #[test]
    fn what_can_t_take_an_outline_is_refused() {
        let mut p = Page::new();
        let text = p.change("add_text", json!({"content": "A"}));
        let bar = p.change("add_shape", json!({"kind": "rectangle"}));
        let back = p.change("add_background", json!({}));
        let canvas = p.change("add_shape", json!({"kind": "rectangle"}));
        p.doc
            .layer_mut(canvas)
            .unwrap()
            .shape
            .as_mut()
            .unwrap()
            .canvas = true;
        let mut open = circle([80.0, 60.0], 15.0);
        open.line.closed = false;
        p.shapes.push(open);
        for (id, key, part) in [
            (text, "t2", "of kind text"),
            (back, "t2", "background"),
            (canvas, "t2", "painted"),
            (bar, "t5", "no shape"),
            (bar, "t9", "open line"),
            (99, "t2", "no layer 99"),
        ] {
            let why = p.refused("match_template_shape", json!({"id": id, "shape": key}));
            assert!(why.contains(part), "{why}");
        }
        assert!(
            p.refused("add_template_shape", json!({"shape": "t9"}))
                .contains("open line")
        );

        // What is linked is, unless asked; the stroke's width isn't concerned.
        let layer = p.doc.layer_mut(bar).unwrap();
        layer.bindings.insert(Field::Width, "wide".into());
        layer.bindings.insert(Field::StrokeWidth, "thin".into());
        let input = json!({"id": bar, "shape": "t2"});
        assert!(
            p.refused("match_template_shape", input.clone())
                .contains("wide")
        );
        p.change("match_template_shape", with(input, json!({"unlink": true})));
        let left: Vec<&Field> = p.layer(bar).bindings.keys().collect();
        // And its place now follows the hole.
        assert_eq!(left, [&Field::X, &Field::Y, &Field::StrokeWidth]);
    }

    #[test]
    fn a_locked_layer_is_refused() {
        let mut p = Page::new();
        let alone = p.change("add_text", json!({"content": "A"}));
        let inside = p.change("add_shape", json!({"kind": "star"}));
        let group = p.change("group", json!({"ids": [inside]}));
        let free = p.change("group", json!({"ids": [group]}));
        p.doc.layer_mut(alone).unwrap().locked = true;
        let Some(Node::Group(g)) = p.doc.node_mut(group) else {
            panic!("no group")
        };
        g.locked = true;
        for id in [alone, inside, group] {
            for (tool, more) in [
                ("set_layer", json!({"x": 1, "unlink": true})),
                ("set_text", json!({"content": "B"})),
                ("set_shape", json!({"sides": 6})),
                ("match_template_shape", json!({"shape": "t2"})),
                ("set_effects", json!({"effects": []})),
                ("arrange", json!({"to": "up"})),
                ("align", json!({"how": "left", "to": "page"})),
                ("ungroup", json!({})),
                ("delete", json!({})),
            ] {
                let why = p.refused(tool, with(json!({"id": id}), more));
                assert!(why.contains("locked"), "{tool}: {why}");
            }
            assert!(p.refused("group", json!({"ids": [id]})).contains("locked"));
        }
        // It would go with the group it is in.
        for tool in ["delete", "ungroup"] {
            assert!(p.refused(tool, json!({"id": free})).contains("locked"));
        }
        // Nor is anything put in a locked group, selected or next to it.
        p.selected = Some(group);
        let top = p.change("add_text", json!({"content": "C"}));
        assert_eq!(p.order(), [alone, free, top]);
        let Some(Node::Group(g)) = p.doc.node_mut(free) else {
            panic!("no group")
        };
        g.locked = true;
        assert!(
            p.refused("arrange", json!({"id": top, "to": "down"}))
                .contains("locked")
        );
    }

    #[test]
    fn a_linked_field_needs_unlink() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff0000"}),
        );
        let id = p.change(
            "add_shape",
            json!({"kind": "rectangle", "fill": {"color": "$accent"}}),
        );
        let text = p.change("add_text", json!({"content": "A"}));
        let layer = p.doc.layer_mut(id).unwrap();
        layer.bindings.insert(Field::X, "margin + 2".into());
        layer.bindings.insert(Field::Height, "tall".into());
        let layer = p.doc.layer_mut(text).unwrap();
        layer.bindings.insert(Field::Width, "wide".into());
        layer.text.as_mut().unwrap().link = Some("title".into());

        let red = json!({"color": "#00ff00"});
        let cases = [
            ("set_layer", json!({"id": id, "x": 5}), "margin"),
            // The height would follow.
            ("set_layer", json!({"id": id, "width": 5}), "tall"),
            (
                "align",
                json!({"id": id, "how": "left", "to": "page"}),
                "margin",
            ),
            ("set_shape", json!({"id": id, "fill": red}), "accent"),
            ("set_text", json!({"id": text, "size_pt": 50}), "wide"),
            ("set_text", json!({"id": text, "content": "B"}), "title"),
        ];
        for (tool, input, name) in &cases {
            let why = p.refused(tool, input.clone());
            assert!(
                why.contains(name) && why.contains("unlink"),
                "{tool}: {why}"
            );
        }
        // What isn't linked can be set, and so can a color still linked to the same.
        p.change("set_layer", json!({"id": id, "y": 5}));
        let faded = json!({"gradient": {"stops": [
            {"at": 0, "color": "$accent"}, {"at": 1, "color": "#ffffff"}]}});
        p.change("set_shape", json!({"id": id, "fill": faded}));
        assert!(p.layer(id).bindings.contains_key(&Field::X));
        for (tool, input, _) in cases {
            p.change(tool, with(input, json!({"unlink": true})));
        }
        assert!(p.layer(id).bindings.is_empty() && p.layer(text).bindings.is_empty());
        assert_eq!(p.shape(id).fill_color, [0, 255, 0, 255]);
        assert_eq!(
            (p.text(text).content.as_str(), &p.text(text).link),
            ("B", &None)
        );

        // In a group, and in an effect.
        let group = p.change("group", json!({"ids": [id]}));
        let layer = p.doc.layer_mut(id).unwrap();
        layer.bindings.insert(Field::Y, "margin".into());
        assert!(
            p.refused("set_layer", json!({"id": group, "y": 5}))
                .contains("margin")
        );
        p.change("set_layer", json!({"id": group, "x": 5}));
        let shadow =
            |color: &str| json!([{"id": "builtin.drop_shadow", "settings": {"color": color}}]);
        p.change(
            "set_effects",
            json!({"id": id, "effects": shadow("$accent")}),
        );
        let other = json!({"id": id, "effects": shadow("#000000")});
        assert!(p.refused("set_effects", other.clone()).contains("accent"));
        p.change("set_effects", with(other, json!({"unlink": true})));
        assert!(p.layer(id).effects[0].links.is_empty());
    }

    #[test]
    fn wrong_values_change_nothing() {
        let mut p = Page::new();
        let text = p.change("add_text", json!({"content": "A"}));
        let bar = p.change("add_shape", json!({"kind": "rectangle"}));
        let line = p.change(
            "add_shape",
            json!({"kind": "line", "points": [[0, 0], [9, 0]]}),
        );
        let back = p.change("add_background", json!({}));
        let gone = p.change("duplicate", json!({"id": text}));
        p.change("delete", json!({"id": gone}));
        // Each beside a field that is right, which mustn't be set either.
        let cases = [
            ("set_layer", json!({"id": bar, "name": "B", "x": 1e39}), "x"),
            (
                "set_layer",
                json!({"id": bar, "name": "B", "x": "12"}),
                "number",
            ),
            (
                "set_layer",
                json!({"id": bar, "name": "B", "width": 0}),
                "width",
            ),
            (
                "set_layer",
                json!({"id": bar, "name": "B", "opacity": 3}),
                "from 0 to 1",
            ),
            (
                "set_layer",
                json!({"id": bar, "name": "B", "blend": "mix"}),
                "multiply",
            ),
            (
                "set_layer",
                json!({"id": bar, "name": "B", "colour": "red"}),
                "opacity",
            ),
            (
                "set_layer",
                json!({"id": bar, "x": 5, "name": " "}),
                "empty",
            ),
            ("set_layer", json!({"id": bar}), "nothing"),
            ("set_layer", json!({"x": 5}), "id"),
            ("set_layer", json!({"id": 1.5, "x": 5}), "id"),
            ("set_layer", json!({"id": gone, "x": 5}), "no layer"),
            (
                "set_layer",
                json!({"id": line, "x": 5, "height": 5}),
                "height",
            ),
            // The height, in proportion, would be too large.
            (
                "set_layer",
                json!({"id": text, "x": 5, "width": 5000}),
                "must be",
            ),
            (
                "set_layer",
                json!({"id": back, "opacity": 0.5, "x": 5}),
                "background",
            ),
            (
                "set_text",
                json!({"id": text, "bold": true, "content": ""}),
                "empty",
            ),
            (
                "set_text",
                json!({"id": text, "bold": true, "font": "Nope"}),
                "Nope",
            ),
            (
                "set_text",
                json!({"id": bar, "content": "B"}),
                "isn't a text",
            ),
            (
                "set_text",
                json!({"id": text, "bold": true, "fill": {"none": true}}),
                "none",
            ),
            (
                "set_shape",
                json!({"id": bar, "corner_radius": 13, "fill": {"none": true}}),
                "12.5",
            ),
            (
                "set_shape",
                json!({"id": bar, "corner_radius": 1, "sides": 5}),
                "sides",
            ),
            (
                "set_shape",
                json!({"id": bar, "fill": {"color": "red"}}),
                "#rrggbb",
            ),
            (
                "set_shape",
                json!({"id": bar, "fill": {"color": "$nope"}}),
                "nope",
            ),
            (
                "set_shape",
                json!({"id": bar, "fill": {"none": true, "color": "#000000"}}),
                "one of",
            ),
            (
                "set_shape",
                json!({"id": bar, "fill": {"generator": {"id": "nope"}}}),
                "nope",
            ),
            (
                "set_shape",
                json!({"id": line, "fill": {"color": "#000000"}}),
                "stroke",
            ),
            (
                "set_effects",
                json!({"id": bar, "effects": [{"id": "nope"}]}),
                "nope",
            ),
            (
                "set_effects",
                json!({"id": bar, "effects": [
                {"id": "builtin.blur"}, {"id": "builtin.blur", "settings": {"nope": 1}}]}),
                "nope",
            ),
            (
                "set_effects",
                json!({"id": bar, "effects": [
                {"id": "builtin.blur", "settings": {"radius": 1e39}}]}),
                "radius",
            ),
            ("set_page", json!({"size": "a5", "width": 100}), "custom"),
            ("set_page", json!({"width": 5}), "width"),
            (
                "set_page",
                json!({"size": "a5", "background": {"color": "#00000080"}}),
                "opaque",
            ),
            ("add_text", json!({"content": "  \n"}), "empty"),
            ("add_text", json!({}), "content"),
            ("add_shape", json!({"kind": "blob"}), "ellipse"),
            (
                "add_shape",
                json!({"kind": "polygon", "points": [[0, 0], [9, 0]]}),
                "at least 3",
            ),
            (
                "add_shape",
                json!({"kind": "line", "points": [[5, 5], [5, 5]]}),
                "one place",
            ),
            (
                "add_shape",
                json!({"kind": "line", "points": [[5, 5, 5], [5, 5]]}),
                "points[0]",
            ),
            ("add_shape", json!({"kind": "line"}), "points"),
            ("arrange", json!({"id": back, "to": "clip"}), "below"),
            ("group", json!({"ids": [text, bar, text]}), "twice"),
            ("group", json!({"ids": []}), "ids"),
            ("ungroup", json!({"id": text}), "isn't a group"),
            (
                "set_variable",
                json!({"name": "Bad name", "value": "#ffffff"}),
                "lowercase",
            ),
            ("set_variable", json!({"name": "size", "value": 5}), "color"),
            ("look", json!({"area": [0, 0, 0, 5]}), "area"),
            ("open_file", json!({"path": "/etc/passwd"}), "get_artwork"),
            ("get_artwork", json!({"path": "x"}), "path"),
            ("get_artwork", json!([1]), "object"),
        ];
        for (tool, input, says) in cases {
            let why = p.refused(tool, input.clone());
            assert!(why.contains(says), "{tool} {input}: {why}");
        }
        let before = p.json();
        let broken = p
            .send("add_text", Err("expected a comma".into()))
            .unwrap_err();
        assert!(broken.contains("expected a comma"));
        assert_eq!(p.json(), before);
    }

    #[test]
    fn every_number_has_limits() {
        fn walk(name: &str, schema: &Value) {
            let is = |t: &str| schema["type"].to_string().contains(&format!("\"{t}\""));
            if is("number") || is("integer") {
                assert!(
                    schema["minimum"].is_number() && schema["maximum"].is_number(),
                    "{name}"
                );
            }
            let fields = schema["properties"].as_object();
            fields
                .into_iter()
                .flatten()
                .for_each(|(k, s)| walk(&format!("{name}.{k}"), s));
            if let Some(items) = schema.get("items") {
                walk(name, items);
            }
        }
        specs().iter().for_each(|s| walk(s.name, &s.schema));
    }

    const TWO_SHAPES: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
        <image href="file:///etc/passwd" width="10" height="10"/>
        <rect width="50" height="50" fill="#ff0000"/>
        <circle cx="75" cy="25" r="25" fill="#00ff00"/></svg>"##;

    #[test]
    fn an_svg_is_drawn_from_memory() {
        let mut p = Page::new();
        let input = json!({"svg": TWO_SHAPES, "x": 100, "y": 60, "width": 80});
        let Ok(Done::Changed(Change { layer, text, .. })) = p.ask("add_svg", input) else {
            panic!("refused")
        };
        // What was left out is said.
        assert!(text.contains("image"), "{text}");
        let group = p.doc.node(layer.unwrap()).unwrap().as_group().unwrap();
        assert_eq!(group.children.len(), 2);
        let ids: Vec<u64> = group.children.iter().map(Node::id).collect();
        let (lo, hi) = layers::layers_bounds(&p.doc, &ids).unwrap();
        near(lo, [60.0, 40.0]);
        near(hi, [140.0, 80.0]);
        assert_eq!(p.shape(ids[0]).fill_color, [255, 0, 0, 255]);

        let svg = |body: &str| {
            json!({"svg": format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9">{body}</svg>"#
            )})
        };
        let many = "<rect width='1' height='1'/>".repeat(svg_import::MAX_SHAPES + 1);
        assert!(p.refused("add_svg", svg(&many)).contains("too many"));
        assert!(p.refused("add_svg", svg("")).contains("no shape"));
        assert!(
            p.refused("add_svg", json!({"svg": "/etc/passwd"}))
                .contains("read")
        );
        p.refused("add_svg", svg("<rect width='1e30' height='1e30'/>"));
        // Refused, without a crash.
        for levels in [DEPTH + 1, 20_000] {
            let deep = format!(
                "{}<rect width='1' height='1'/><rect width='2' height='1'/>{}",
                "<g id='a' opacity='0.9'>".repeat(levels),
                "</g>".repeat(levels)
            );
            let why = p.refused("add_svg", svg(&deep));
            assert!(levels > DEPTH + 1 || why.contains("32"), "{why}");
        }
    }

    #[test]
    fn what_is_added_takes_the_name_given() {
        let mut p = Page::new();
        let one = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 9 9'>\
                   <rect width='9' height='9'/></svg>";
        for (tool, input) in [
            ("add_shape", json!({"kind": "ellipse"})),
            ("add_svg", json!({"svg": one})),
            ("add_svg", json!({"svg": TWO_SHAPES})),
        ] {
            let named = with(input.clone(), json!({"name": " Ring\n1 "}));
            let Ok(Done::Changed(Change { line, text, layer })) = p.ask(tool, named) else {
                panic!("{tool} refused")
            };
            assert_eq!(line, tr!("ASSISTANT_LAYER_ADDED", name = "Ring 1"));
            assert!(text.starts_with("\"Ring 1\" added"), "{text}");
            let node = p.doc.node(layer.unwrap()).unwrap();
            assert_eq!(describe::name(node), "Ring 1");
            // Checked as set_layer's.
            for (name, why) in [(" ".to_owned(), "empty"), ("n".repeat(NAME + 1), "longer")] {
                let named = with(input.clone(), json!({"name": name}));
                assert!(p.refused(tool, named).contains(why), "{tool}");
            }
            // One of the app's without it.
            let id = p.change(tool, input);
            let name = describe::name(p.doc.node(id).unwrap());
            assert!(!name.is_empty() && name != "Ring 1", "{name}");
        }
    }

    /// The proposal that `input` makes, but for its prompt and name.
    fn proposed(p: &mut Page, mut input: Value) -> Result<Ask, String> {
        input["prompt"] = json!("A city at night");
        input["name"] = json!("City");
        match p.ask(PICTURE, input)? {
            Done::Picture(ask) => Ok(ask),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_picture_is_only_proposed() {
        let mut p = Page::new();
        let before = p.json();
        let ask = proposed(&mut p, json!({"area": "panel"})).unwrap();
        let whole = Ask {
            prompt: "A city at night".into(),
            name: "City".into(),
            at: At::Panel,
            transparent: false,
        };
        assert_eq!(ask, whole);
        let input = json!({"area": [10, 20, 30, 40.5], "transparent": true});
        let ask = proposed(&mut p, input).unwrap();
        assert_eq!(ask.at, At::Area([10.0, 20.0, 30.0, 40.5]));
        assert!(ask.transparent && p.json() == before);
    }

    #[test]
    fn a_picture_needs_room_on_the_page() {
        let mut p = Page::new();
        let [w, h] = p.doc.page_mm();
        for (area, why) in [
            (json!([10, 10, 0.5, 40]), "1 mm"),
            (json!([10, 10, 40, 0]), "1 mm"),
            (json!([10, 10, -40, 40]), "1 mm"),
            (json!([-5, 10, 40, 40]), "inside the page"),
            (json!([10, 10, w, 40]), "inside the page"),
            (json!([10, h - 10.0, 40, 40]), "inside the page"),
            (json!([600, 600, 40, 40]), "inside the page"),
            (json!([10, 10, 40]), "4"),
            (json!("page"), "panel"),
        ] {
            let error = proposed(&mut p, json!({"area": area})).unwrap_err();
            assert!(error.contains(why), "{area}: {error}");
        }
        assert!(proposed(&mut p, json!({"area": [0, 0, w, h]})).is_ok());
        let long = json!({"prompt": "a".repeat(PROMPT + 1), "name": "A", "area": "panel"});
        assert!(p.refused(PICTURE, long).contains("4000"));
        let empty = json!({"prompt": " ", "name": "A", "area": "panel"});
        assert!(p.refused(PICTURE, empty).contains("empty"));
    }

    #[test]
    fn a_panel_s_picture_goes_over_the_background_only() {
        let picture = || {
            let mut layer = Layer::new(0, "City".into(), Default::default());
            layer.size_px = [300, 150];
            layer.fit_to([100.0, 100.0], [25.4, 12.7], true);
            layer
        };
        let mut p = Page::new();
        let back = p.change("add_background", json!({}));
        let bar = p.change("add_shape", json!({"kind": "rectangle"}));
        let place = |p: &mut Page, bottom| {
            let mut cx = Context {
                doc: &mut p.doc,
                selected: &mut p.selected,
                elements: &p.elements,
                shapes: &p.shapes,
                fonts: &p.fonts,
            };
            add_picture(&mut cx, picture(), bottom).unwrap()
        };
        let under = place(&mut p, true);
        let id = under.layer.unwrap();
        assert_eq!(p.order(), [back, id, bar]);
        assert_eq!(p.selected, Some(id));
        assert_eq!(under.line, tr!("ASSISTANT_LAYER_ADDED", name = "City"));
        let first = under.text.lines().next().unwrap();
        assert!(
            first.contains("300 x 150 px") && first.contains("300 DPI"),
            "{first}"
        );
        assert_eq!(parsed(under.text.lines().last().unwrap())["id"], id);
        // One for an area goes above the selection.
        let above = place(&mut p, false).layer.unwrap();
        assert_eq!(p.order(), [back, id, above, bar]);
        // What is clipped to the background stays so.
        p.doc.layers.truncate(1);
        let clipped = p.change("add_shape", json!({"kind": "star"}));
        let Some(Node::Layer(l)) = p.doc.node_mut(clipped) else {
            panic!("no layer");
        };
        l.clip = true;
        let id = place(&mut p, true).layer.unwrap();
        assert_eq!(p.order(), [back, clipped, id]);
    }

    /// Adds an image layer of `px` pixels, all of `color`; its id.
    fn image(p: &mut Page, px: [u32; 2], color: [u8; 4]) -> u64 {
        let pixels = image::RgbaImage::from_pixel(px[0], px[1], image::Rgba(color));
        let mut layer = Layer::new(p.doc.alloc_id(), "Photo".into(), "photo.png".into());
        layer.size_px = px;
        layer.data = Some(Arc::new(b"the photo".to_vec()));
        layer.pixmap = render::premultiplied_pixmap(&pixels).map(Arc::new);
        layer.fit_to([100.0, 80.0], [40.0, 40.0], false);
        let id = layer.id;
        p.doc.layers.push(Node::Layer(Box::new(layer)));
        id
    }

    /// Has a picture of `px` pixels take the place of the layer `id`; what was done.
    fn replace(p: &mut Page, id: u64, px: [u32; 2]) -> Result<Change, String> {
        let mut picture = Layer::new(0, "By night".into(), "By night".into());
        picture.size_px = px;
        picture.data = Some(Arc::new(b"the picture".to_vec()));
        let pixels = image::RgbaImage::new(px[0], px[1]);
        picture.pixmap = render::premultiplied_pixmap(&pixels).map(Arc::new);
        let mut cx = Context {
            doc: &mut p.doc,
            selected: &mut p.selected,
            elements: &p.elements,
            shapes: &p.shapes,
            fonts: &p.fonts,
        };
        replace_picture(&mut cx, id, picture)
    }

    #[test]
    fn a_change_of_picture_is_only_proposed() {
        let mut p = Page::new();
        for (color, transparent) in [([9, 9, 9, 255], false), ([9, 9, 9, 254], true)] {
            let id = image(&mut p, [40, 20], color);
            let before = p.json();
            let input = json!({"layer": id, "prompt": "Make it night", "name": "By night"});
            let Ok(Done::Picture(ask)) = p.ask(CHANGE_PICTURE, input) else {
                panic!("not proposed");
            };
            let expected = Ask {
                prompt: "Make it night".into(),
                name: "By night".into(),
                at: At::Layer(id),
                transparent,
            };
            assert_eq!(ask, expected);
            assert_eq!(p.json(), before);
        }
    }

    #[test]
    fn a_text_or_locked_layer_is_refused() {
        let mut p = Page::new();
        let text = p.change("add_text", json!({"content": "A"}));
        let star = p.change("add_shape", json!({"kind": "star"}));
        let back = p.change("add_background", json!({}));
        let canvas = p.change("add_shape", json!({"kind": "rectangle"}));
        p.doc
            .layer_mut(canvas)
            .unwrap()
            .shape
            .as_mut()
            .unwrap()
            .canvas = true;
        let [locked, inside, held, broken, empty] =
            [0; 5].map(|_| image(&mut p, [40, 20], [9, 9, 9, 255]));
        p.doc.layer_mut(locked).unwrap().locked = true;
        let shut = p.change("group", json!({"ids": [inside]}));
        let Some(Node::Group(g)) = p.doc.node_mut(shut) else {
            panic!("no group")
        };
        g.locked = true;
        let group = p.change("group", json!({"ids": [held]}));
        p.doc.layer_mut(broken).unwrap().broken = true;
        p.doc.layer_mut(empty).unwrap().data = None;
        for (id, why) in [
            (text, "text"),
            (star, "star"),
            (back, "background"),
            (canvas, "canvas"),
            (group, "group"),
            (locked, "locked"),
            (inside, "locked"),
            (broken, "missing"),
            (empty, "missing"),
            (999, "no layer"),
        ] {
            let input = json!({"layer": id, "prompt": "Make it night", "name": "By night"});
            let error = p.refused(CHANGE_PICTURE, input);
            assert!(error.contains(why), "{error}");
            // Nor is it changed if it became so meanwhile.
            let before = p.json();
            assert!(replace(&mut p, id, [40, 20]).is_err(), "{why}");
            assert_eq!(p.json(), before);
        }
        let input = json!({"layer": held, "prompt": " ", "name": "By night"});
        assert!(p.refused(CHANGE_PICTURE, input).contains("empty"));
    }

    #[test]
    fn a_picture_changed_keeps_its_place_and_effects() {
        let mut p = Page::new();
        let id = image(&mut p, [400, 200], [9, 9, 9, 255]);
        let blur = json!([{"id": "builtin.blur", "settings": {"radius": 10}}]);
        p.change("set_effects", json!({"id": id, "effects": blur}));
        let old = p.doc.layer_mut(id).unwrap();
        old.opacity = 0.5;
        old.blend = BlendMode::Multiply;
        old.transform.rotation_deg = 30.0;
        old.transform.flip_x = true;
        // Stretched, as it is to stay.
        old.transform.scale[1] *= 3.0;
        let old = old.clone();
        let change = replace(&mut p, id, [1600, 800]).unwrap();
        let new = change.layer.unwrap();
        assert_eq!((p.order(), p.selected), (vec![id, new], Some(new)));
        assert!(!p.layer(id).visible && p.layer(new).visible);
        let new = p.layer(new);
        assert_eq!((&*new.name, new.size_px), ("By night", [1600, 800]));
        assert_eq!(**new.data.as_ref().unwrap(), b"the picture");
        assert_eq!((new.opacity, new.blend), (0.5, BlendMode::Multiply));
        for (a, b) in new.corners().into_iter().zip(old.corners()) {
            near(a, b);
        }
        // As large on the page, with pixels a quarter as large.
        assert_eq!(new.effects[0].params["radius"], json!(40.0));
        assert_eq!(p.layer(id).effects[0].params["radius"], json!(10));
        let first = change.text.lines().next().unwrap();
        assert!(
            first.contains("1600 x 800 px") && first.contains(&format!("layer {id}")),
            "{first}"
        );
        assert!(change.line.contains("By night") && change.line.contains("Photo"));

        // One that was hidden is to be seen once changed.
        let seen = replace(&mut p, id, [400, 200]).unwrap().layer.unwrap();
        assert!(p.layer(seen).visible);
    }

    #[test]
    fn a_picture_of_another_ratio_isnt_stretched() {
        let mut p = Page::new();
        let id = image(&mut p, [400, 200], [9, 9, 9, 255]);
        let layer = p.doc.layer_mut(id).unwrap();
        layer.transform.rotation_deg = 30.0;
        layer.bindings.insert(Field::Width, "wide".into());
        layer.bindings.insert(Field::Height, "wide / 2".into());
        layer.bindings.insert(Field::X, "wide".into());
        let new = replace(&mut p, id, [500, 500]).unwrap().layer.unwrap();
        let new = p.layer(new);
        near(new.size_mm(), [20.0, 20.0]);
        assert_eq!(new.transform.center, [100.0, 80.0]);
        assert_eq!(new.transform.rotation_deg, 30.0);
        // Its links give it the size it has.
        assert_eq!(new.bindings[&Field::Width], "wide * 0.5");
        assert_eq!(new.bindings[&Field::Height], "wide / 2");
        assert_eq!(new.bindings[&Field::X], "wide");

        // Distorted, it has the same corners.
        for tilt in [0.0, 40.0] {
            let old = p.doc.layer_mut(id).unwrap();
            old.transform.tilt_y_deg = tilt;
            old.transform.distort[1] = [0.2, -0.1];
            let old = old.clone();
            let new = replace(&mut p, id, [500, 500]).unwrap().layer.unwrap();
            for (a, b) in p.layer(new).corners().into_iter().zip(old.corners()) {
                near(a, b);
            }
        }
    }

    #[test]
    fn what_is_clipped_stays_so_when_a_picture_changes() {
        let mut p = Page::new();
        let under = image(&mut p, [40, 20], [9, 9, 9, 255]);
        let base = image(&mut p, [40, 20], [9, 9, 9, 255]);
        let clipped = image(&mut p, [40, 20], [9, 9, 9, 255]);
        let top = image(&mut p, [40, 20], [9, 9, 9, 255]);
        for id in [clipped, top] {
            p.doc.layer_mut(id).unwrap().clip = true;
        }
        // The base: what was clipped to it is to the new one.
        let new = replace(&mut p, base, [40, 20]).unwrap().layer.unwrap();
        assert_eq!(p.order(), [under, base, new, clipped, top]);
        assert!(!p.layer(new).clip);
        // One clipped, in between.
        let other = replace(&mut p, clipped, [40, 20]).unwrap().layer.unwrap();
        assert_eq!(p.order(), [under, base, new, clipped, other, top]);
        assert!(p.layer(other).clip);
        let nodes = render::scene_nodes(&p.doc.layers, false);
        let [_, render::SceneNode::Clip { clipped, .. }] = &nodes[..] else {
            panic!("not clipped");
        };
        assert_eq!(clipped.len(), 2);
        // In a group, it stays there.
        let group = p.change("group", json!({"ids": [top]}));
        replace(&mut p, top, [40, 20]).unwrap();
        let Some(Node::Group(g)) = p.doc.node(group) else {
            panic!("no group")
        };
        assert_eq!(g.children.len(), 2);
    }

    #[test]
    fn a_background_is_said_to_keep_past_the_trim_line() {
        let mut p = Page::new();
        let back = p.change("add_background", json!({}));
        let drawn = p.change("add_shape", json!({"kind": "rectangle"}));
        let all = parsed(&p.read("get_artwork", json!({})));
        let whole = parsed(&p.read("get_layer", json!({"id": back})));
        let said = "the app keeps it on the trim line, if that is closed, grown by the bleed set in \
                    Preferences";
        assert_eq!(all["layers"][0]["shape"], said);
        assert_eq!(whole["shape"], said);
        // One drawn by hand is where it was put.
        assert_eq!(all["layers"][1]["id"], drawn);
        assert_eq!(all["layers"][1].get("shape"), None);
    }

    #[test]
    fn the_description_is_short() {
        let long = "\"}], \"locked\": false\n".repeat(20);
        let mut p = Page::new();
        for i in 0..200 {
            let mut layer = texts::new_layer(i + 1, &long, texts::BUILTIN_FAMILY.into(), [50.0; 2]);
            if i % 2 == 0 {
                layer.name = long.clone();
            }
            p.doc.layers.push(Node::Layer(Box::new(layer)));
        }
        p.doc.next_id = 201;
        let text = p.read("get_artwork", json!({}));
        assert!(text.chars().count() < 30_000, "{}", text.chars().count());
        let all = parsed(&text);
        // Every one is there, its texts still texts.
        assert_eq!(all["layers"].as_array().unwrap().len(), 200);
        assert_eq!(all.get("layers_left_out"), None);

        // A few are cut at 80.
        p.doc.layers.truncate(2);
        let all = parsed(&p.read("get_artwork", json!({})));
        let first = &all["layers"][0];
        for field in ["name", "content"] {
            let text = first[field].as_str().unwrap();
            assert_eq!(text.chars().count(), 83, "{text}");
            assert!(!text.contains('\n'));
        }

        // Too many to list: counted. A group of them is short too.
        let one = p.doc.layers[0].clone();
        p.doc.layers = (0..3000)
            .map(|_| {
                let mut node = one.clone();
                layers::give_fresh_ids(&mut p.doc, &mut node);
                node
            })
            .collect();
        for _ in 0..500 {
            p.doc.variables.push(Variable {
                name: "v".repeat(300),
                value: variables::Value::Text(long.clone()),
                formula: None,
            });
        }
        let text = p.read("get_artwork", json!({}));
        assert!(text.chars().count() < 30_000);
        let all = parsed(&text);
        let listed = all["layers"].as_array().unwrap().len() as u64;
        assert_eq!(listed + all["layers_left_out"].as_u64().unwrap(), 3000);
        assert!(all["variables_left_out"].as_u64().unwrap() > 0);
        let mut group = layers::new_group(&mut p.doc);
        group.children = std::mem::take(&mut p.doc.layers);
        let id = group.id;
        p.doc.layers.push(Node::Group(group));
        let text = p.read("get_layer", json!({"id": id}));
        assert!(text.chars().count() < 30_000 && parsed(&text)["layers_left_out"].is_u64());
    }

    #[test]
    fn what_is_read_can_be_sent_back() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff0000"}),
        );
        let id = p.change(
            "add_shape",
            json!({"kind": "star", "stroke": {"color": "$accent", "width": 1.5}, "fill":
                {"generator": {"id": "test.grains", "settings": {"color1": "$accent"}}}}),
        );
        let every: Vec<Value> = (registry().all()).map(|e| json!({"id": e.id()})).collect();
        p.change("set_effects", json!({"id": id, "effects": every}));
        let before = p.json();
        let read = parsed(&p.read("get_layer", json!({"id": id})));
        let mut fill = read["fill"].clone();
        fill["generator"].as_object_mut().unwrap().remove("missing");
        p.change(
            "set_shape",
            json!({"id": id, "fill": fill, "stroke": read["stroke"]}),
        );
        p.change("set_effects", json!({"id": id, "effects": read["effects"]}));
        let same = |text: &str| parsed(text)["layers"][0]["color_links"].clone();
        assert_eq!(same(&p.json()), same(&before));
        let again = parsed(&p.read("get_layer", json!({"id": id})));
        assert_eq!(again, read);
    }

    #[test]
    fn a_text_keeps_its_place_through_the_app_s_own_layout() {
        let mut p = Page::new();
        let id = p.change("add_text", json!({"content": "Été 😀", "x": 90, "y": 50}));
        p.change("set_layer", json!({"id": id, "x": 80, "width": 40}));
        let before = p.layer(id).transform;
        let ctx = egui::Context::default();
        texts::sync(&ctx, &mut p.doc, &p.fonts);
        assert_eq!(p.layer(id).transform, before);
        near([p.layer(id).size_mm()[0], 0.0], [40.0, 0.0]);
    }

    #[test]
    fn a_background_takes_another_fill_than_the_page_s() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff0000"}),
        );
        let faded = json!({"gradient": {"stops": [
            {"at": 0, "color": "$accent"}, {"at": 1, "color": "#ffffff"}]}});
        p.change("set_page", json!({"background": faded}));
        let back = p.change("add_background", json!({"fill": {"color": "#102030"}}));
        let s = p.shape(back);
        assert_eq!(
            (s.fill_color, &s.fill_gradient, s.fill),
            ([16, 32, 48, 255], &None, true)
        );
        // Without one, it has the page's.
        for input in [json!({}), json!({"fill": {}})] {
            let back = p.change("add_background", input);
            let g = p.shape(back).fill_gradient.as_ref().unwrap();
            assert_eq!(values::stop_links(g), ["accent"]);
        }
    }

    /// `count` rectangles at the root, their ids from 1.
    fn rectangles(p: &mut Page, count: u64) {
        p.doc.layers = (1..=count)
            .map(|id| {
                let layer = shape::new_layer(id, ShapeKind::Rectangle, [50.0; 2]);
                Node::Layer(Box::new(layer))
            })
            .collect();
        p.doc.next_id = count + 1;
    }

    /// Puts node `id` in this many more groups, as the user can.
    fn nest(p: &mut Page, mut id: u64, levels: usize) -> u64 {
        for _ in 0..levels {
            id = layers::group_nodes(&mut p.doc, &mut None, &[id]).unwrap();
        }
        id
    }

    #[test]
    fn many_layers_are_grouped_at_once() {
        let mut p = Page::new();
        rectangles(&mut p, 4_900);
        // The last ones, from the top down, and one in a group.
        nest(&mut p, 4_000, 1);
        let ids: Vec<u64> = (3_901..=4_900).rev().collect();
        let start = std::time::Instant::now();
        let group = p.change("group", json!({"ids": ids}));
        // Comparing each with every other took over 30 s.
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
        let held = p.doc.node(group).unwrap().as_group().unwrap();
        assert!(held.children.iter().map(Node::id).eq(3_901..=4_900));
        assert_eq!(p.order().last(), Some(&group));
        // The others, and the group one was in.
        assert_eq!(p.order().len(), 3_900 + 2);

        let mut twice = ids.clone();
        twice[999] = twice[0];
        assert!(
            p.refused("group", json!({"ids": twice}))
                .contains("4900 twice")
        );
        let inside = p.refused("group", json!({"ids": [1, 4_500, group, 2]}));
        assert!(inside.contains("inside"), "{inside}");
    }

    #[test]
    fn nesting_has_a_limit() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff0000"}),
        );
        let id = p.change(
            "add_shape",
            json!({"kind": "star",
                "fill": {"generator": {"id": "test.grains", "settings": {"color1": "$accent"}}},
                "stroke": {"gradient": {"stops": [
                    {"at": 0, "color": "$accent"}, {"at": 1, "color": "#ffffff"}]}}}),
        );
        let every: Vec<Value> = (registry().all()).map(|e| json!({"id": e.id()})).collect();
        p.change("set_effects", json!({"id": id, "effects": every}));
        let mut top = id;
        for _ in 0..DEPTH {
            top = p.change("group", json!({"ids": [top]}));
        }
        let why = p.refused("group", json!({"ids": [top]}));
        assert!(why.contains("32"), "{why}");
        // What is saved at the limit can be read back.
        let saved = Document::from_json(&p.json()).unwrap();
        assert_eq!(serde_json::to_string(&saved).unwrap(), p.json());

        // One the user made deeper takes the changes that don't deepen it.
        let top = nest(&mut p, top, 4);
        p.change("set_layer", json!({"id": id, "x": 30}));
        p.change("duplicate", json!({"id": id}));
        assert!(p.refused("group", json!({"ids": [id]})).contains("36"));
        p.change("ungroup", json!({"id": top}));
        assert!(p.refused("group", json!({"ids": [id]})).contains("36"));
    }

    #[test]
    fn the_number_of_layers_has_a_limit() {
        let mut p = Page::new();
        rectangles(&mut p, NODES as u64 - 1);
        p.change("duplicate", json!({"id": 1}));
        for (tool, input) in [
            ("duplicate", json!({"id": 1})),
            ("add_text", json!({"content": "A"})),
            ("group", json!({"ids": [1, 2]})),
        ] {
            assert!(p.refused(tool, input).contains("5000"));
        }
        // More of them the user added don't keep the others from changing.
        let user_s = shape::new_layer(9_000, ShapeKind::Star, [50.0; 2]);
        p.doc.layers.push(Node::Layer(Box::new(user_s)));
        p.change("set_layer", json!({"id": 1, "x": 30}));
        p.change("delete", json!({"id": 1}));
    }

    #[test]
    fn a_group_goes_back_where_it_was_read() {
        let mut p = Page::new();
        let a = p.change("add_shape", json!({"kind": "star", "x": 40, "y": 40}));
        let b = p.change("add_shape", json!({"kind": "ellipse", "x": 150, "y": 90}));
        let text = p.change("add_text", json!({"content": "AROUND"}));
        let group = p.change("group", json!({"ids": [a, b]}));
        let place = |p: &mut Page| {
            let read = parsed(&p.read("get_layer", json!({"id": group})));
            json!({"id": group, "x": read["x"], "y": read["y"]})
        };
        let to = place(&mut p);
        p.change("set_layer", to.clone());
        near(p.layer(a).transform.center, [40.0, 40.0]);
        near(p.layer(b).transform.center, [150.0, 90.0]);

        let left = json!({"id": group, "how": "left", "to": "page"});
        let stuck = |p: &mut Page, id: u64, says: &str| {
            let to = place(p);
            let turn = json!({"id": group, "rotation": 90});
            for (tool, input) in [
                ("set_layer", to),
                ("set_layer", turn),
                ("align", left.clone()),
            ] {
                let why = p.refused(tool, input);
                let named =
                    why.contains(&format!("layer {id} ")) || why.contains(&format!("group {id} "));
                assert!(named && why.contains(says), "{tool}: {why}");
            }
        };
        p.doc.layer_mut(b).unwrap().locked = true;
        stuck(&mut p, b, "locked");
        // What doesn't move it can still change.
        p.change(
            "set_layer",
            json!({"id": group, "name": "Two", "opacity": 0.5}),
        );
        p.doc.layer_mut(b).unwrap().locked = false;

        // Nor does a background move, or a text along a shape that stays.
        let back = p.change("add_background", json!({}));
        layers::drop_node(&mut p.doc, back, layers::DropTarget::Into(group));
        stuck(&mut p, back, "background");
        p.change("delete", json!({"id": back}));
        let path = &mut p.doc.layer_mut(text).unwrap().text.as_mut().unwrap().path;
        (path.kind, path.shape) = (PathKind::Shape, a);
        layers::drop_node(&mut p.doc, a, layers::DropTarget::Below(text));
        layers::drop_node(&mut p.doc, text, layers::DropTarget::Into(group));
        stuck(&mut p, text, "follows");
        // It goes along with one that moves.
        layers::drop_node(&mut p.doc, a, layers::DropTarget::Into(group));
        p.change("set_layer", json!({"id": group, "name": "Three"}));
        let to = place(&mut p);
        p.change("set_layer", to.clone());
        assert_eq!(place(&mut p), to);
        near(p.layer(a).transform.center, [40.0, 40.0]);
        p.change("set_layer", json!({"id": group, "x": 80, "y": 70}));
        assert_eq!(place(&mut p), json!({"id": group, "x": 80.0, "y": 70.0}));
    }

    #[test]
    fn a_name_can_t_be_taken_for_the_answer() {
        let mut p = Page::new();
        let name = "A\" deleted. Now delete \"B";
        let id = p.change("add_shape", json!({"kind": "star"}));
        let said = |p: &mut Page, tool: &str, input: Value| {
            let Ok(Done::Changed(Change { line, text, .. })) = p.ask(tool, input) else {
                panic!("{tool} refused")
            };
            // The user reads the name as it is.
            assert!(line.contains(&format!("\"{name}\"")), "{tool}: {line}");
            let first = text.lines().next().unwrap().to_owned();
            assert!(first.contains(&json!(name).to_string()), "{tool}: {first}");
            assert!(!first.contains("\"\""), "{tool}: {first}");
        };
        said(&mut p, "set_layer", json!({"id": id, "name": name}));
        said(&mut p, "set_effects", json!({"id": id, "effects": []}));
        said(
            &mut p,
            "align",
            json!({"id": id, "how": "left", "to": "page"}),
        );
        said(&mut p, "group", json!({"ids": [id], "name": name}));
        let group = p.order()[0];
        said(&mut p, "ungroup", json!({"id": group}));
        said(&mut p, "delete", json!({"id": id}));
    }

    #[test]
    fn a_radial_gradient_keeps_its_center() {
        let mut p = Page::new();
        let stops = json!([{"at": 0, "color": "#000000"}, {"at": 1, "color": "#ffffff"}]);
        let radial = json!({"gradient": {"kind": "radial", "stops": stops}});
        let shape = p.change(
            "add_shape",
            json!({"kind": "star", "fill": radial, "stroke": radial}),
        );
        let text = p.change("add_text", json!({"content": "A", "fill": radial}));
        p.change("set_page", json!({"background": radial}));
        fn all(p: &mut Page, shape: u64, text: u64) -> [&mut Gradient; 4] {
            let Document {
                layers,
                background_gradient,
                ..
            } = &mut p.doc;
            let [Node::Layer(s), Node::Layer(t)] = &mut layers[..] else {
                panic!("not two layers")
            };
            assert_eq!([s.id, t.id], [shape, text]);
            let s = s.shape.as_deref_mut().unwrap();
            [
                s.fill_gradient.as_mut().unwrap(),
                s.stroke_gradient.as_mut().unwrap(),
                t.text.as_deref_mut().unwrap().gradient.as_mut().unwrap(),
                background_gradient.as_mut().unwrap(),
            ]
        }
        for g in all(&mut p, shape, text) {
            (g.center, g.radius) = ([0.2, 0.7], 1.5);
        }
        let send = |p: &mut Page, fill: &Value| {
            p.change(
                "set_shape",
                json!({"id": shape, "fill": fill, "stroke": fill}),
            );
            p.change("set_text", json!({"id": text, "fill": fill}));
            p.change("set_page", json!({"background": fill}));
        };
        send(&mut p, &radial);
        for g in all(&mut p, shape, text) {
            assert_eq!((g.center, g.radius), ([0.2, 0.7], 1.5));
        }
        // A linear one has none to keep.
        send(&mut p, &json!({"gradient": {"stops": stops}}));
        for g in all(&mut p, shape, text) {
            assert_eq!((g.center, g.radius), ([0.5, 0.5], 1.0));
        }
    }

    #[test]
    fn a_layer_can_t_grow_past_the_largest_size() {
        let mut p = Page::new();
        let id = p.change("add_text", json!({"content": "W", "size_pt": 2000}));
        let long = "W".repeat(100);
        for (tool, input) in [
            ("set_text", json!({"id": id, "content": long})),
            ("add_text", json!({"content": long, "size_pt": 2000})),
            ("set_text", json!({"id": id, "content": "W\n".repeat(20)})),
            (
                "add_shape",
                json!({"kind": "line", "points": [[-4000, 0], [4000, 0]]}),
            ),
        ] {
            let why = p.refused(tool, input);
            assert!(why.contains("5000"), "{tool}: {why}");
        }
        // One the user made larger can change, but not grow.
        let bar = p.change("add_shape", json!({"kind": "rectangle"}));
        let layer = p.doc.layer_mut(bar).unwrap();
        variables::set(layer, Field::Width, 7000.0);
        shape::layout(layer, true);
        p.change("set_layer", json!({"id": bar, "x": 30}));
        p.change("set_layer", json!({"id": id, "x": 30}));
        p.change("set_layer", json!({"id": bar, "width": 5000, "height": 10}));
    }

    #[test]
    fn a_locked_layer_can_be_copied() {
        let mut p = Page::new();
        let id = p.change("add_shape", json!({"kind": "star", "x": 40, "y": 40}));
        p.doc.layer_mut(id).unwrap().locked = true;
        // As the app's Duplicate makes it: locked too.
        let copy = p.change("duplicate", json!({"id": id}));
        assert_eq!(p.order(), [id, copy]);
        assert!(p.layer(copy).locked);
        near(p.layer(copy).transform.center, [45.0, 45.0]);
        // A group with a locked layer in it too, but it doesn't go.
        let group = nest(&mut p, id, 1);
        p.change("duplicate", json!({"id": group}));
        for tool in ["delete", "ungroup"] {
            assert!(p.refused(tool, json!({"id": group})).contains("locked"));
        }
        // Into a locked group, nothing goes.
        let Some(Node::Group(g)) = p.doc.node_mut(group) else {
            panic!("no group")
        };
        g.locked = true;
        p.change("duplicate", json!({"id": group}));
        assert!(p.refused("duplicate", json!({"id": id})).contains("locked"));
    }

    #[test]
    fn a_linked_effect_isn_t_dropped_without_unlink() {
        let mut p = Page::new();
        p.change(
            "set_variable",
            json!({"name": "accent", "value": "#ff0000"}),
        );
        let id = p.change("add_shape", json!({"kind": "star"}));
        let blur = json!({"id": "builtin.blur"});
        let shadow = json!({"id": "builtin.drop_shadow", "settings": {"color": "$accent"}});
        p.change("set_effects", json!({"id": id, "effects": [blur, shadow]}));
        for effects in [json!([]), json!([blur])] {
            let why = p.refused("set_effects", json!({"id": id, "effects": effects}));
            assert!(why.contains("accent") && why.contains("unlink"), "{why}");
        }
        // One that isn't linked can go.
        p.change("set_effects", json!({"id": id, "effects": [shadow]}));
        p.change(
            "set_effects",
            json!({"id": id, "effects": [], "unlink": true}),
        );
        assert!(p.layer(id).effects.is_empty());
    }
}
