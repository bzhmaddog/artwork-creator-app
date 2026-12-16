//! Cut, copy and paste of layers and groups, and of effects from one layer to others.
//!
//! The copied node, its loaded images, pattern tiles and fonts with it, is kept here; the
//! system clipboard gets only a short marker for it. The system clipboard has to hold
//! something: egui turns Ctrl+V into a paste event carrying the clipboard's text, and
//! sends none when it is empty. Whatever is copied last, here or in another program, is
//! what Ctrl+V pastes: a paste adds the node only when the clipboard still holds this
//! window's marker.
//!
//! Layers don't go from one window of the app to another: the marker holds nothing to
//! paste, so a paste never reads a file a layer names, nor a text another program wrote.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::document::{Document, Layer, Node};
use crate::render::effects::{EffectInstance, scale_sizes};
use crate::ui::layers;

/// First line of the clipboard text, before what tells this copy from others.
const HEADER: &str = "Artwork Creator layers 3\n";

/// A new clipboard text, unlike any other copy's, in this window or another one.
fn marker() -> String {
    static COPIES: AtomicU64 = AtomicU64::new(0);
    let n = COPIES.fetch_add(1, Ordering::Relaxed);
    format!("{HEADER}{}-{n}", std::process::id())
}

/// How far each copy is moved from the one before, in mm, as for Duplicate.
const STEP_MM: f32 = 5.0;

/// The layer or group last cut or copied.
#[derive(Default)]
pub struct Clipboard {
    /// The node as copied, with its loaded images.
    node: Option<Node>,
    /// The marker put on the system clipboard for `node`.
    text: String,
    /// The id the node had where it was copied from.
    source: Option<u64>,
    /// Pastes of `text` so far; each one lands a step further away.
    pastes: u32,
    /// The first paste goes where the node was: it was cut.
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
}

impl Clipboard {
    /// Something was cut or copied here, so the Paste menu entry can be enabled.
    pub fn has_content(&self) -> bool {
        self.node.is_some()
    }

    /// Copies the selected node. Returns the text to put on the system clipboard.
    pub fn copy(&mut self, doc: &Document, selected: Option<u64>) -> Option<String> {
        let node = doc.node(selected?)?.clone();
        let text = marker();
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

    /// Pastes the layers copied here, if `text` (the system clipboard's) is still their
    /// marker: above the selection, or at the top of a selected group, then selects them.
    /// `None` for any other text, layers copied in another window included.
    pub fn paste(
        &mut self,
        doc: &mut Document,
        selected: &mut Option<u64>,
        text: &str,
    ) -> Option<Pasted> {
        if text != self.text {
            return None;
        }
        let mut node = self.node.clone()?;
        let steps = self.pastes + u32::from(!self.in_place);
        self.pastes += 1;
        let d = STEP_MM * steps as f32;
        node.for_each_layer_mut(&mut |l| {
            l.transform.center[0] += d;
            l.transform.center[1] += d;
            // A copy of the template's outline is a plain shape: a template has one.
            l.element = None;
            // Stepped away, it stays where it lands; a cut pasted in place keeps its links.
            if steps > 0 {
                crate::document::variables::unlink_position(&mut l.bindings);
            }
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
        Some(Pasted { id })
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
    fn a_copy_keeps_its_images_and_puts_only_a_marker_on_the_clipboard() {
        let image = std::sync::Arc::new(vec![7u8; 100_000]);
        let mut l = Layer::new(1, "a".into(), "a.png".into());
        l.data = Some(image.clone());
        let mut d = doc_with(vec![Node::Layer(Box::new(l))]);
        let mut clip = Clipboard::default();
        let text = clip.copy(&d, Some(1)).unwrap();
        assert!(text.starts_with(HEADER));
        assert!(text.len() < 100, "{}", text.len());
        let mut sel = None;
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        let data = d.layer(p.id).unwrap().data.as_ref().unwrap();
        assert!(
            std::sync::Arc::ptr_eq(data, &image),
            "the same bytes, not a copy"
        );
        // Each copy has its own marker.
        assert_ne!(clip.copy(&d, Some(1)).unwrap(), text);
    }

    fn ids(nodes: &[Node]) -> Vec<u64> {
        nodes.iter().map(Node::id).collect()
    }

    fn x(doc: &Document, id: u64) -> f32 {
        doc.layer(id).unwrap().transform.center[0]
    }

    #[test]
    fn a_copy_stepped_away_loses_its_position_links_and_a_cut_keeps_them() {
        use crate::document::variables::Field;
        let mut l = Layer::new(1, "l1".into(), "x.png".into());
        l.bindings.insert(Field::X, "action_buttons_3_x".into());
        l.bindings.insert(Field::Y, "action_buttons_3_y + 2".into());
        l.bindings.insert(Field::Width, "button".into());
        let mut d = doc_with(vec![Node::Layer(Box::new(l))]);
        let mut clip = Clipboard::default();
        let text = clip.copy(&d, Some(1)).unwrap();
        let mut sel = Some(1);
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        let fields = |d: &Document, id| -> Vec<Field> {
            d.layer(id).unwrap().bindings.keys().copied().collect()
        };
        assert_eq!(
            fields(&d, p.id),
            [Field::Width],
            "where it lands, not on the hole"
        );
        assert_eq!(fields(&d, 1).len(), 3, "the original keeps them");
        let text = clip.cut(&mut d, &mut sel).unwrap();
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(fields(&d, p.id), [Field::Width], "a copy's, cut");
        let mut sel = Some(1);
        let text = clip.cut(&mut d, &mut sel).unwrap();
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(
            fields(&d, p.id).len(),
            3,
            "a cut pasted in place keeps them"
        );
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(
            fields(&d, p.id),
            [Field::Width],
            "its next pastes step away"
        );
    }

    #[test]
    fn copies_step_away_and_cut_pastes_in_place() {
        let mut d = doc_with(vec![layer(1, 10.0), layer(2, 20.0)]);
        let mut clip = Clipboard::default();
        let text = clip.copy(&d, Some(1)).unwrap();
        assert!(text.starts_with(HEADER));
        let mut sel = Some(1);
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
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
            clip.paste(&mut d, &mut sel, &format!("{HEADER}not ours"))
                .is_none()
        );
        // An older app's layers, with their JSON.
        let old = format!(
            "Artwork Creator layers 1\n{}",
            serde_json::to_string(&layer(5, 0.0)).unwrap()
        );
        assert!(clip.paste(&mut d, &mut sel, &old).is_none());
        assert_eq!(ids(&d.layers), [1]);
    }

    #[test]
    fn layers_copied_in_another_window_paste_nothing() {
        let other = doc_with(vec![layer(7, 30.0)]);
        let text = Clipboard::default().copy(&other, Some(7)).unwrap();
        let mut d = doc_with(vec![layer(1, 0.0)]);
        let mut clip = Clipboard::default();
        let mut sel = None;
        assert!(clip.paste(&mut d, &mut sel, &text).is_none());
        // Nor the layers copied here before, once another window has copied.
        clip.copy(&d, Some(1)).unwrap();
        assert!(clip.paste(&mut d, &mut sel, &text).is_none());
        assert_eq!(ids(&d.layers), [1]);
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

        // Alone, a text keeps following its shape here, and drops one missing in another
        // project.
        let text = clip.copy(&d, Some(3)).unwrap();
        let mut sel = Some(3);
        let p = clip.paste(&mut d, &mut sel, &text).unwrap();
        assert_eq!(followed(&d, p.id), 2);
        let mut elsewhere = doc_with(Vec::new());
        let p = clip.paste(&mut elsewhere, &mut None, &text).unwrap();
        assert_eq!(followed(&elsewhere, p.id), 0);
    }
}
