//! Cut, copy and paste of layers and groups, and of effects from one layer to others.
//!
//! The copied node is kept here, and also put on the system clipboard as JSON after a
//! first line that says what it is. The system clipboard has to hold something: egui
//! turns Ctrl+V into a paste event carrying the clipboard's text, and sends none when it
//! is empty. It also lets another window of the app paste the layers. Whatever is copied
//! last, here or in another program, is what Ctrl+V pastes.
//!
//! As a project does, the clipboard's text holds the files its layers show (their images,
//! pattern tiles and fonts, which the node's JSON leaves out): a paste never reads a file
//! a layer names, which the text, written by any program, could make any path.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Layer, Node};
use crate::render::effects::{EffectInstance, scale_sizes};
use crate::ui::layers;

/// First line of the clipboard text, before its JSON ([`Copied`]).
const HEADER: &str = "Artwork Creator layers 2\n";
/// The first line of older apps' clipboard text, before the node's JSON alone: its
/// layers are pasted without their files (shown missing).
const HEADER_1: &str = "Artwork Creator layers 1\n";

/// The clipboard text's JSON: the node and the files its layers show.
#[derive(Serialize, Deserialize)]
struct Copied {
    node: Node,
    /// For each place a file goes in the node (see [`for_each_file`]), in order: the
    /// index of its file in `files`, or none.
    #[serde(default)]
    uses: Vec<Option<usize>>,
    /// Each file once, in base64.
    #[serde(default)]
    files: Vec<String>,
}

/// Where a layer keeps a file's bytes, if it has them.
type File = Option<Arc<Vec<u8>>>;

/// Calls `f` on each place a file the layers of `node` show is kept: a layer's image or
/// font, its pattern tiles, its text's fallback fonts; always in the same order.
fn for_each_file(node: &mut Node, f: &mut dyn FnMut(&mut File)) {
    node.for_each_layer_mut(&mut |l| {
        f(&mut l.data);
        for p in l.patterns_mut() {
            f(&mut p.data);
        }
        if let Some(t) = &mut l.text {
            for fallback in &mut t.fallbacks {
                f(&mut fallback.data);
            }
        }
    });
}

/// The clipboard text for `node`, its files with it.
fn to_text(node: &Node) -> Option<String> {
    let mut node = node.clone();
    let (mut uses, mut files) = (Vec::new(), Vec::new());
    let mut seen: HashMap<*const Vec<u8>, usize> = HashMap::new();
    for_each_file(&mut node, &mut |data| {
        uses.push(data.as_ref().map(|d| {
            *seen.entry(Arc::as_ptr(d)).or_insert_with(|| {
                files.push(base64::engine::general_purpose::STANDARD.encode(d.as_slice()));
                files.len() - 1
            })
        }));
    });
    let copied = Copied { node, uses, files };
    Some(format!("{HEADER}{}", serde_json::to_string(&copied).ok()?))
}

/// The node a clipboard text holds, its files back in their places; `None` if the text
/// holds none.
fn from_text(text: &str) -> Option<Node> {
    if let Some(json) = text.strip_prefix(HEADER_1) {
        return serde_json::from_str(json).ok();
    }
    let Copied {
        mut node,
        uses,
        files,
    } = serde_json::from_str(text.strip_prefix(HEADER)?).ok()?;
    let files: Vec<File> = (files.iter())
        .map(|f| {
            (base64::engine::general_purpose::STANDARD.decode(f))
                .ok()
                .map(Arc::new)
        })
        .collect();
    let mut uses = uses.into_iter();
    for_each_file(&mut node, &mut |data| {
        *data = uses
            .next()
            .flatten()
            .and_then(|i| files.get(i).cloned().flatten());
    });
    Some(node)
}

/// How far each copy is moved from the one before, in mm, as for Duplicate.
const STEP_MM: f32 = 5.0;

/// The layer or group last cut or copied.
#[derive(Default)]
pub struct Clipboard {
    /// The node as copied, with its loaded images, while `text` is on the clipboard.
    node: Option<Node>,
    /// What was put on the system clipboard, or the last pasted text from elsewhere.
    text: String,
    /// The id the node had where it was copied from.
    source: Option<u64>,
    /// Pastes of `text` so far; each one lands a step further away.
    pastes: u32,
    /// The first paste goes where the node was: it was cut, or comes from elsewhere.
    in_place: bool,
    /// The effects last copied, apart from the layers: copying a layer keeps them.
    effects: Option<CopiedEffects>,
}

/// Effects copied from a layer, to paste on others.
struct CopiedEffects {
    /// As they were in the stack, the first applied first.
    stack: Vec<EffectInstance>,
    /// The length of a pixel of the layer they were copied from (see
    /// `Layer::effect_px_mm`): their sizes are converted to the layer they are pasted on.
    px_mm: f32,
}

/// What a paste added.
pub struct Pasted {
    /// The pasted node, now selected.
    pub id: u64,
    /// It came from another window of the app: its images still have to be decoded.
    pub foreign: bool,
}

impl Clipboard {
    /// Something was cut or copied here, so the Paste menu entry can be enabled.
    pub fn has_content(&self) -> bool {
        self.node.is_some()
    }

    /// Copies the selected node. Returns the text to put on the system clipboard.
    pub fn copy(&mut self, doc: &Document, selected: Option<u64>) -> Option<String> {
        let node = doc.node(selected?)?.clone();
        let text = to_text(&node)?;
        *self = Self {
            node: Some(node),
            text: text.clone(),
            source: selected,
            pastes: 0,
            in_place: false,
            effects: self.effects.take(),
        };
        Some(text)
    }

    /// Copies the selected node, then deletes it. Returns the text to put on the system
    /// clipboard.
    pub fn cut(&mut self, doc: &mut Document, selected: &mut Option<u64>) -> Option<String> {
        // Not the template's reference, removed only by its Remove button.
        if selected.is_some_and(|id| crate::template::edit::is_reference(doc, id)) {
            return None;
        }
        let text = self.copy(doc, *selected)?;
        layers::delete(doc, selected);
        self.in_place = true;
        Some(text)
    }

    /// Pastes the layers `text` (the system clipboard's) holds: above the selection, or
    /// at the top of a selected group, then selects them. `None` if the text holds none.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        selected: &mut Option<u64>,
        text: &str,
    ) -> Option<Pasted> {
        let foreign = text != self.text || self.node.is_none();
        let mut node = if foreign {
            let node = from_text(text)?;
            // Copied in another window: pasted where it was there, then a step further.
            if text != self.text {
                *self = Self {
                    node: None,
                    text: text.to_owned(),
                    source: None,
                    pastes: 0,
                    in_place: true,
                    effects: self.effects.take(),
                };
            }
            node
        } else {
            self.node.clone()?
        };
        let steps = self.pastes + u32::from(!self.in_place);
        self.pastes += 1;
        let d = STEP_MM * steps as f32;
        node.for_each_layer_mut(&mut |l| {
            l.transform.center[0] += d;
            l.transform.center[1] += d;
            // A copy of the template's outline is a plain shape: a template has one.
            l.element = None;
        });
        // Nor is a copy of an older template's outline group an outline.
        if let Node::Group(g) = &mut node
            && g.element
                .is_some_and(|t| t.kind == crate::template::ElementKind::Outline)
        {
            g.element = None;
        }
        layers::give_fresh_ids(doc, &mut node);
        layers::name_copy(doc, &mut node);
        // From another project, its links name color and text variables this one may
        // not have.
        crate::document::colors::adopt_links(&mut doc.variables, &mut node);
        crate::document::text_links::adopt_links(&mut doc.variables, &mut node);
        // From an older app: in the current form of its effects and generators.
        node.for_each_layer_mut(&mut crate::document::migrate_layer);
        // Over the copied group itself, the copy goes next to it rather than inside.
        let path = match selected.filter(|&s| Some(s) == self.source) {
            Some(s) => doc.path_of(s).map(|mut p| {
                *p.last_mut().unwrap() += 1;
                p
            }),
            None => None,
        }
        .unwrap_or_else(|| layers::insertion_path(doc, *selected));
        let id = node.id();
        doc.insert(&path, node);
        *selected = Some(id);
        Some(Pasted { id, foreign })
    }

    /// Effects were copied, so Paste effects can be enabled.
    pub fn has_effects(&self) -> bool {
        self.effects.is_some()
    }

    /// Copies the effects of the layer `id`: all of them, or the one at `only` in its
    /// stack. Returns false, keeping what was copied before, when there are none.
    pub fn copy_effects(&mut self, doc: &Document, id: Option<u64>, only: Option<usize>) -> bool {
        let Some(layer) = id.and_then(|id| doc.layer(id)) else {
            return false;
        };
        let stack: Vec<_> = match only {
            Some(i) => layer.effects.get(i).cloned().into_iter().collect(),
            None => layer.effects.clone(),
        };
        if stack.is_empty() {
            return false;
        }
        self.effects = Some(CopiedEffects {
            stack,
            px_mm: layer.effect_px_mm(),
        });
        true
    }

    /// Adds the effects copied on top of those of the layer `id`, as large on the page as
    /// where they were copied. Returns true if it changed.
    pub fn paste_effects(&self, doc: &mut Document, id: Option<u64>) -> bool {
        let (Some(copied), Some(id)) = (&self.effects, id) else {
            return false;
        };
        if !takes_effects(doc, id) {
            return false;
        }
        // Their links keep to the color variables of their names, with the colors those
        // have now. Copied from another project, they may name colors this one lacks.
        let mut carrier = Layer::new(0, String::new(), Default::default());
        carrier.effects = copied.stack.clone();
        for inst in &mut carrier.effects {
            crate::document::colors::follow_links(&doc.variables, inst);
        }
        let mut carrier = Node::Layer(Box::new(carrier));
        crate::document::colors::adopt_links(&mut doc.variables, &mut carrier);
        crate::document::text_links::adopt_links(&mut doc.variables, &mut carrier);
        let Node::Layer(carrier) = carrier else {
            return false;
        };
        let Some(layer) = doc.layer_mut(id) else {
            return false;
        };
        let factor = copied.px_mm / layer.effect_px_mm();
        for mut inst in carrier.effects {
            scale_sizes(&mut inst, factor);
            layer.effects.push(inst);
        }
        true
    }
}

/// The node `id` has effects: a layer (image, text or shape), not a group, nor one of a
/// template's elements or its reference, which have none.
pub fn takes_effects(doc: &Document, id: u64) -> bool {
    doc.layer(id).is_some()
        && crate::template::edit::element_of(doc, id).is_none()
        && !crate::template::edit::is_reference(doc, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Group, Layer};

    fn layer(id: u64, x: f32) -> Node {
        let mut l = Layer::new(id, format!("l{id}"), "x.png".into());
        l.transform.center = [x, 0.0];
        Node::Layer(Box::new(l))
    }

    fn doc_with(nodes: Vec<Node>) -> Document {
        Document {
            next_id: 100,
            layers: nodes,
            ..Document::default()
        }
    }

    #[test]
    fn a_paste_in_another_window_brings_the_files_and_reads_none() {
        let image = Arc::new(b"image bytes".to_vec());
        let tile = Arc::new(b"tile bytes".to_vec());
        let mut a = Layer::new(1, "a".into(), "/elsewhere/a.png".into());
        a.data = Some(image.clone());
        let mut b = Layer::new(2, "b".into(), "/elsewhere/a.png".into());
        b.data = Some(image.clone());
        b.shape = Some(Box::default());
        b.shape.as_mut().unwrap().fill_pattern = Some(crate::document::pattern::Pattern {
            source: "/elsewhere/tile.png".into(),
            size: 1.0,
            angle_deg: 0.0,
            offset: [0.0; 2],
            data: Some(tile.clone()),
            tile: None,
        });
        let c = Layer::new(3, "c".into(), "/elsewhere/missing.png".into());
        let group = Node::Group(Group {
            id: 4,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![
                Node::Layer(Box::new(a)),
                Node::Layer(Box::new(b)),
                Node::Layer(Box::new(c)),
            ],
            element: None,
        });
        let d = doc_with(vec![group]);
        let text = Clipboard::default().copy(&d, Some(4)).unwrap();
        assert!(text.starts_with(HEADER));
        assert_eq!(
            text.matches(&base64::engine::general_purpose::STANDARD.encode(&*image))
                .count(),
            1,
            "a file used twice is copied once"
        );
        // Another window: its own clipboard, so the text is foreign.
        let mut other = doc_with(vec![]);
        let mut sel = None;
        let pasted = Clipboard::default()
            .paste(&mut other, &mut sel, &text)
            .unwrap();
        assert!(pasted.foreign);
        let leaves = other.leaves();
        let data = |i: usize| leaves[i].layer.data.as_deref().cloned();
        assert_eq!(data(0).as_deref(), Some(&image[..]));
        assert_eq!(data(1).as_deref(), Some(&image[..]));
        let pattern = leaves[1]
            .layer
            .shape
            .as_ref()
            .unwrap()
            .fill_pattern
            .as_ref();
        assert_eq!(pattern.unwrap().data.as_deref(), Some(&*tile));
        assert!(data(2).is_none(), "none copied, none read");
    }

    #[test]
    fn an_older_apps_paste_comes_without_files_and_broken_ones_are_left_out() {
        let node = layer(1, 0.0);
        let mut d = doc_with(vec![]);
        let mut sel = None;
        let old = format!("{HEADER_1}{}", serde_json::to_string(&node).unwrap());
        Clipboard::default().paste(&mut d, &mut sel, &old).unwrap();
        assert!(d.leaves()[0].layer.data.is_none());
        // Uses pointing past the files, or files that aren't base64: no file.
        let bad = format!(
            "{HEADER}{}",
            serde_json::json!({"node": node, "uses": [5], "files": ["not base64!"]})
        );
        Clipboard::default().paste(&mut d, &mut sel, &bad).unwrap();
        assert!(d.leaves().iter().all(|l| l.layer.data.is_none()));
    }

    fn ids(nodes: &[Node]) -> Vec<u64> {
        nodes.iter().map(Node::id).collect()
    }

    fn x(doc: &Document, id: u64) -> f32 {
        doc.layer(id).unwrap().transform.center[0]
    }

    #[test]
    fn copies_step_away_and_cut_pastes_in_place() {
        let mut d = doc_with(vec![layer(1, 10.0), layer(2, 20.0)]);
        let mut clip = Clipboard::default();
        let text = clip.copy(&d, Some(1)).unwrap();
        assert!(text.starts_with(HEADER));
        let mut sel = Some(1);
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert!(!p.foreign);
        assert_eq!((p.id, sel), (100, Some(100)));
        assert_eq!(ids(&d.layers), [1, 100, 2], "just above the selection");
        assert_eq!(x(&d, 100), 15.0);
        clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(x(&d, 101), 20.0, "each paste a step further");
        assert_eq!(d.layer(100).unwrap().name, "l1 copy");
        assert_eq!(d.layer(101).unwrap().name, "l1 copy (2)");

        let mut sel = Some(2);
        let text = clip.cut(&mut d, &mut sel).unwrap();
        assert!(d.node(2).is_none());
        clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(x(&d, 102), 20.0, "the first paste of a cut is in place");
        assert_eq!(d.layer(102).unwrap().name, "l2", "the original is gone");
        clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(x(&d, 103), 25.0);
    }

    fn blur(radius: f32) -> EffectInstance {
        let reg = crate::render::effects::registry();
        let mut e = EffectInstance::new(reg.get("builtin.blur").unwrap());
        e.params.insert("radius".into(), radius.into());
        e
    }

    fn radius(doc: &Document, id: u64, i: usize) -> f64 {
        doc.layer(id).unwrap().effects[i].params["radius"]
            .as_f64()
            .unwrap()
    }

    #[test]
    fn effects_paste_on_top_as_large_on_the_page() {
        let mut d = doc_with(vec![layer(1, 0.0), layer(2, 0.0), layer(3, 0.0)]);
        // Layer 1: 0.1 mm a pixel; layer 2: 0.2 mm, so half as many pixels.
        d.layer_mut(1).unwrap().transform.scale = [0.1, 0.1];
        d.layer_mut(2).unwrap().transform.scale = [0.2, 0.2];
        let invert = EffectInstance::new(
            crate::render::effects::registry()
                .get("builtin.invert")
                .unwrap(),
        );
        d.layer_mut(1).unwrap().effects = vec![blur(10.0), invert.clone()];
        d.layer_mut(2).unwrap().effects = vec![invert];
        let mut clip = Clipboard::default();
        assert!(!clip.has_effects());
        assert!(!clip.copy_effects(&d, Some(3), None), "none to copy");
        assert!(!clip.has_effects());

        assert!(clip.copy_effects(&d, Some(1), None));
        assert!(clip.paste_effects(&mut d, Some(2)));
        let ids = |d: &Document, id| -> Vec<String> {
            d.layer(id)
                .unwrap()
                .effects
                .iter()
                .map(|e| e.effect.clone())
                .collect()
        };
        assert_eq!(
            ids(&d, 2),
            ["builtin.invert", "builtin.blur", "builtin.invert"],
            "added on top, in their order"
        );
        assert!(
            (radius(&d, 2, 1) - 5.0).abs() < 1e-4,
            "{}",
            radius(&d, 2, 1)
        );
        assert_eq!(radius(&d, 1, 0), 10.0, "the copy is left as it was");

        // One effect alone; copying a layer keeps the effects copied.
        assert!(clip.copy_effects(&d, Some(1), Some(1)));
        clip.copy(&d, Some(1)).unwrap();
        assert!(clip.paste_effects(&mut d, Some(3)));
        assert_eq!(ids(&d, 3), ["builtin.invert"]);
    }

    #[test]
    fn pasted_effects_keep_their_color_links() {
        use crate::document::variables::{Value, Variable};
        let color = |c: [u8; 4]| Variable {
            formula: None,
            name: "brand".into(),
            value: Value::Color(c),
        };
        let (red, blue) = ([200, 0, 0, 255], [0, 0, 200, 255]);
        let mut d = doc_with(vec![layer(1, 0.0), layer(2, 0.0)]);
        d.variables = vec![color(red)];
        let mut shadow = EffectInstance::new(
            crate::render::effects::registry()
                .get("builtin.drop_shadow")
                .unwrap(),
        );
        shadow.params.insert(
            "color".into(),
            crate::render::effects::color_to_hex(red).into(),
        );
        shadow.links.insert("color".into(), "brand".into());
        d.layer_mut(1).unwrap().effects = vec![shadow];
        let mut clip = Clipboard::default();
        assert!(clip.copy_effects(&d, Some(1), None));
        // The variable changes between the copy and the paste.
        d.variables = vec![color(blue)];
        assert!(clip.paste_effects(&mut d, Some(2)));
        let fx = &d.layer(2).unwrap().effects[0];
        assert_eq!(fx.links["color"], "brand", "still linked");
        assert_eq!(
            fx.params["color"].as_str(),
            Some(crate::render::effects::color_to_hex(blue).as_str())
        );
        assert_eq!(d.variables, [color(blue)], "no variable added");
    }

    #[test]
    fn effects_paste_on_layers_only() {
        let group = Node::Group(Group {
            id: 5,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![],
            element: None,
        });
        let mut d = doc_with(vec![layer(1, 0.0), group]);
        d.layer_mut(1).unwrap().effects = vec![blur(2.0)];
        let mut clip = Clipboard::default();
        assert!(!clip.paste_effects(&mut d, Some(1)), "nothing copied");
        assert!(clip.copy_effects(&d, Some(1), None));
        assert!(
            !clip.paste_effects(&mut d, Some(5)),
            "a group has no effects"
        );
        assert!(!clip.paste_effects(&mut d, None));
        assert!(!clip.paste_effects(&mut d, Some(9)));
    }

    #[test]
    fn effect_sizes_follow_the_text_and_shape_pixels() {
        let mut text = Layer::new(1, "t".into(), "".into());
        text.text = Some(Box::default());
        text.transform.scale = [0.05, 0.05];
        let mut shape = Layer::new(2, "s".into(), "".into());
        shape.shape = Some(Box::default());
        let mut d = doc_with(vec![
            Node::Layer(Box::new(text)),
            Node::Layer(Box::new(shape)),
        ]);
        d.layer_mut(1).unwrap().effects = vec![blur(20.0)];
        let mut clip = Clipboard::default();
        clip.copy_effects(&d, Some(1), None);
        clip.paste_effects(&mut d, Some(2));
        // 20 text pixels of 0.05 mm: 1 mm, 10 shape units of 0.1 mm.
        assert!(
            (radius(&d, 2, 0) - 10.0).abs() < 1e-4,
            "{}",
            radius(&d, 2, 0)
        );
        // Within the setting's range (at most 200).
        d.layer_mut(1).unwrap().transform.scale = [1.0, 1.0];
        clip.copy_effects(&d, Some(1), None);
        clip.paste_effects(&mut d, Some(2));
        assert_eq!(radius(&d, 2, 1), 200.0);
    }

    #[test]
    fn other_text_pastes_nothing() {
        let mut d = doc_with(vec![layer(1, 0.0)]);
        let mut clip = Clipboard::default();
        clip.copy(&d, Some(1)).unwrap();
        let mut sel = Some(1);
        assert!(clip.paste(&mut d, &mut sel, "some text").is_none());
        assert!(
            clip.paste(&mut d, &mut sel, &format!("{HEADER}not json"))
                .is_none()
        );
        assert_eq!(ids(&d.layers), [1]);
    }

    #[test]
    fn pastes_layers_copied_in_another_window() {
        let other = doc_with(vec![layer(7, 30.0)]);
        let text = Clipboard::default().copy(&other, Some(7)).unwrap();
        let mut d = doc_with(vec![layer(1, 0.0)]);
        let mut clip = Clipboard::default();
        let mut sel = None;
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert!(p.foreign);
        assert_eq!(ids(&d.layers), [1, 100], "on top without a selection");
        assert_eq!(x(&d, 100), 30.0, "in place first");
        clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(x(&d, 101), 35.0);
    }

    #[test]
    fn former_built_in_generators_pasted_from_an_older_app_name_their_plugin() {
        let mut shape = Layer::new(7, "shape".into(), "".into());
        let s = crate::document::Shape {
            fill_generator: Some(crate::render::effects::EffectInstance {
                effect: "builtin.noise".into(),
                enabled: true,
                params: Default::default(),
                links: Default::default(),
                plugin: None,
                name: None,
                with_stroke: false,
            }),
            ..Default::default()
        };
        shape.shape = Some(Box::new(s));
        let other = doc_with(vec![Node::Layer(Box::new(shape))]);
        let text = Clipboard::default().copy(&other, Some(7)).unwrap();
        let mut d = doc_with(vec![]);
        let mut sel = None;
        Clipboard::default().paste(&mut d, &mut sel, &text).unwrap();
        let g = (d.layer(100).unwrap().shape.as_ref())
            .and_then(|s| s.fill_generator.as_ref())
            .unwrap();
        assert_eq!(g.plugin.as_ref().unwrap().id, "noise");
        assert!(g.effect.ends_with("/noise.noise"), "{}", g.effect);
    }

    #[test]
    fn a_copied_group_pastes_beside_itself_with_its_texts_following_the_copied_shapes() {
        let mut shape = Layer::new(2, "shape".into(), "".into());
        shape.shape = Some(Box::default());
        let mut follower = Layer::new(3, "text".into(), "".into());
        let mut t = crate::document::text::Text::default();
        t.path.kind = crate::document::text::PathKind::Shape;
        t.path.shape = 2;
        follower.text = Some(Box::new(t));
        let group = Node::Group(Group {
            id: 1,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![
                Node::Layer(Box::new(shape)),
                Node::Layer(Box::new(follower)),
            ],
            element: None,
        });
        let mut d = doc_with(vec![group]);
        let mut clip = Clipboard::default();
        let text = clip.copy(&d, Some(1)).unwrap();
        let mut sel = Some(1);
        clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(ids(&d.layers), [1, 100], "beside the group, not inside");
        let followed = |d: &Document, id| d.layer(id).unwrap().text.as_ref().unwrap().path.shape;
        assert_eq!(followed(&d, 102), 101, "follows the pasted shape");

        // Alone, a text keeps following its shape here, and drops one missing elsewhere.
        let text = clip.copy(&d, Some(3)).unwrap();
        let mut sel = Some(3);
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(followed(&d, p.id), 2);
        let mut elsewhere = doc_with(Vec::new());
        let p = Clipboard::default()
            .paste(&mut elsewhere, &mut None, &text)
            .unwrap();
        assert_eq!(followed(&elsewhere, p.id), 0);
    }
}
