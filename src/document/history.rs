//! Undo / redo by document snapshots.
//!
//! The app reports the document after every frame. When it differs from the last
//! snapshot and the edit is finished (no mouse button held, no text field being edited),
//! the previous snapshot goes on the undo stack. So a whole drag, slider move or rename
//! is one step, and every kind of edit is covered without hooks in the editing code.
//! Snapshots are cheap: image pixels and textures are shared, not copied.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::document::{Document, Node};

/// Oldest steps are dropped beyond this.
const MAX_STEPS: usize = 200;

/// Undo and redo stacks of document snapshots.
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The document as of the last recorded step.
    current: Step,
    current_key: String,
    /// The first step's id.
    project: u64,
    /// The key of the document as last reported, an edit not finished included (a value
    /// still being typed): what tells whether it is modified.
    latest_key: String,
    /// `latest_key` when the project was last opened or saved.
    saved_key: String,
}

/// The document as a step left it.
struct Step {
    /// Its own, unlike its [key]: the document can come back to the same by other steps.
    id: u64,
    doc: Document,
}

impl Step {
    fn new(doc: &Document) -> Self {
        // No other has it, in another project's history either.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            doc: snapshot(doc),
        }
    }
}

/// A copy of `doc` to keep as a step, without the on-screen effect results: they can be
/// large, and `EffectCache` brings them back.
fn snapshot(doc: &Document) -> Document {
    let mut d = doc.clone();
    d.for_each_layer_mut(|l| l.fx = None);
    d
}

/// What gets compared: everything saved to the project file but which groups are open in
/// the layer list: opening or closing one (by hand, or to show a shape selected on the
/// canvas) is no edit.
fn key(doc: &Document) -> String {
    let mut d = doc.clone();
    for n in &mut d.layers {
        n.for_each_node_mut(&mut |n| {
            if let Node::Group(g) = n {
                g.expanded = true;
            }
        });
    }
    serde_json::to_string(&d).unwrap_or_default()
}

/// Which groups of `doc` are open in the layer list, by id.
fn open_groups(doc: &mut Document) -> HashMap<u64, bool> {
    let mut open = HashMap::new();
    for n in &mut doc.layers {
        n.for_each_node_mut(&mut |n| {
            if let Node::Group(g) = n {
                open.insert(g.id, g.expanded);
            }
        });
    }
    open
}

impl History {
    /// A history starting at `doc`, which counts as saved.
    pub fn new(doc: &Document) -> Self {
        let k = key(doc);
        let first = Step::new(doc);
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            project: first.id,
            current: first,
            current_key: k.clone(),
            latest_key: k.clone(),
            saved_key: k,
        }
    }

    /// Forgets all steps, e.g. after opening a project.
    pub fn reset(&mut self, doc: &Document) {
        *self = Self::new(doc);
    }

    /// Records `doc` as a new step if it changed and the edit is `finished`; until then,
    /// it only counts as modified.
    pub fn update(&mut self, doc: &Document, finished: bool) {
        let k = key(doc);
        self.latest_key.clone_from(&k);
        if !finished || k == self.current_key {
            return;
        }
        let prev = std::mem::replace(&mut self.current, Step::new(doc));
        self.undo.push(prev);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.current_key = k;
    }

    /// There is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// There is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Steps back; `doc` becomes the previous state. Returns false if there is none.
    pub fn undo(&mut self, doc: &mut Document) -> bool {
        // An edit not recorded yet (e.g. Ctrl+Z mid-drag) becomes a step first.
        self.update(doc, true);
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.current, prev));
        self.restore(doc);
        true
    }

    /// Re-applies the last undone step.
    pub fn redo(&mut self, doc: &mut Document) -> bool {
        self.update(doc, true);
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.current, next));
        self.restore(doc);
        true
    }

    /// Copies the current snapshot back into `doc`.
    fn restore(&mut self, doc: &mut Document) {
        // Groups stay open or closed as they are, that being no edit (see [key]).
        let open = open_groups(doc);
        *doc = self.current.doc.clone();
        for n in &mut doc.layers {
            n.for_each_node_mut(&mut |n| {
                if let Node::Group(g) = n
                    && let Some(&e) = open.get(&g.id)
                {
                    g.expanded = e;
                }
            });
        }
        self.current_key = key(doc);
        self.latest_key.clone_from(&self.current_key);
    }

    /// Records in every step, done and undone, something that is no edit: `change` makes no
    /// step, and what was saved still counts as saved.
    pub fn amend(&mut self, change: impl Fn(&mut Document)) {
        for Step { doc, .. } in (self.undo.iter_mut())
            .chain(&mut self.redo)
            .chain([&mut self.current])
        {
            let saved = key(doc) == self.saved_key;
            change(doc);
            if saved {
                self.saved_key = key(doc);
            }
        }
        self.current_key = key(&self.current.doc);
        self.latest_key.clone_from(&self.current_key);
    }

    /// The current state is what was last saved.
    pub fn mark_saved(&mut self, doc: &Document) {
        self.update(doc, true);
        self.saved_key.clone_from(&self.latest_key);
    }

    /// The document differs from the saved project, an edit not finished included.
    pub fn is_modified(&self) -> bool {
        self.latest_key != self.saved_key
    }

    /// What the project file holds of the document as of the last step: equal for equal
    /// documents.
    pub fn key(&self) -> &str {
        &self.current_key
    }

    /// The last step's id, which it keeps when it is undone and redone, and no other has.
    pub fn step(&self) -> u64 {
        self.current.id
    }

    /// Tells the project from any other opened since the app started, or the same opened again.
    pub fn project(&self) -> u64 {
        self.project
    }

    /// `step`, a [Self::step], is the last one and can be undone, with no edit since, not
    /// even one not finished.
    pub fn is_at(&self, step: u64) -> bool {
        self.current.id == step && self.latest_key == self.current_key && self.can_undo()
    }

    /// The document counts as unsaved, e.g. recovered after a crash: not what its file
    /// holds.
    pub fn mark_unsaved(&mut self) {
        self.saved_key.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Layer, Node};

    fn doc_with_layer() -> Document {
        let mut l = Layer::new(1, "a".into(), "a.png".into());
        l.size_px = [10, 10];
        Document {
            layers: vec![Node::Layer(Box::new(l))],
            next_id: 2,
            ..Default::default()
        }
    }

    fn x(doc: &Document) -> f32 {
        doc.layer(1).unwrap().transform.center[0]
    }

    #[test]
    fn undo_redo_steps() {
        let mut doc = doc_with_layer();
        let mut h = History::new(&doc);
        assert!(!h.can_undo() && !h.is_modified());

        // A drag over several frames, recorded once the button is released.
        for step in 1..=5 {
            doc.layer_mut(1).unwrap().transform.center[0] = step as f32;
            h.update(&doc, false);
        }
        h.update(&doc, true);
        doc.layer_mut(1).unwrap().name = "renamed".into();
        h.update(&doc, true);
        h.update(&doc, true); // no change, no step

        assert!(h.undo(&mut doc));
        assert_eq!(doc.layer(1).unwrap().name, "a");
        assert_eq!(x(&doc), 5.0);
        assert!(h.undo(&mut doc));
        assert_eq!(x(&doc), 0.0, "the whole drag is one step");
        assert!(!h.undo(&mut doc));
        assert!(!h.is_modified(), "back to the opened state");

        assert!(h.redo(&mut doc));
        assert_eq!(x(&doc), 5.0);
        assert!(h.is_modified());

        // A new edit drops what could be redone.
        doc.layer_mut(1).unwrap().transform.center[0] = 9.0;
        h.update(&doc, true);
        assert!(!h.can_redo());
        assert!(h.undo(&mut doc));
        assert_eq!(x(&doc), 5.0);
    }

    #[test]
    fn a_step_is_known_from_another_leading_to_the_same_document() {
        let mut doc = doc_with_layer();
        let mut h = History::new(&doc);
        let paint = |h: &mut History, doc: &mut Document, background| {
            doc.background = background;
            h.update(doc, true);
            h.step()
        };
        let red = paint(&mut h, &mut doc, [255, 0, 0]);
        let blue = paint(&mut h, &mut doc, [0, 0, 255]);
        let again = paint(&mut h, &mut doc, [255, 0, 0]);
        assert!(h.is_at(again) && !h.is_at(red) && !h.is_at(blue));
        // Kept through undo and redo.
        h.undo(&mut doc);
        assert!(h.is_at(blue));
        h.undo(&mut doc);
        assert!(h.is_at(red));
        h.redo(&mut doc);
        h.redo(&mut doc);
        assert!(h.is_at(again));
        // Not with an edit going on, unless it comes to nothing.
        doc.background = [1, 2, 3];
        h.update(&doc, false);
        assert!(!h.is_at(again));
        doc.background = [255, 0, 0];
        h.update(&doc, false);
        assert!(h.is_at(again));
        // Nor in the history of what is opened next, the same or not.
        h.amend(|doc| doc.next_id += 1);
        assert!(h.is_at(again), "no step");
        h.reset(&doc);
        assert!(!h.is_at(again) && !h.is_at(h.step()), "nothing to undo");
    }

    #[test]
    fn deleted_layer_comes_back_with_its_image() {
        let mut doc = doc_with_layer();
        let img = image::RgbaImage::new(2, 2);
        doc.layer_mut(1).unwrap().pixmap = Some(std::sync::Arc::new(
            crate::render::premultiplied_pixmap(&img).unwrap(),
        ));
        let mut h = History::new(&doc);
        doc.layers.clear();
        h.update(&doc, true);
        assert!(h.undo(&mut doc));
        assert!(doc.layer(1).unwrap().pixmap.is_some());
    }

    #[test]
    fn unfinished_edit_is_recorded_before_undo() {
        let mut doc = doc_with_layer();
        let mut h = History::new(&doc);
        doc.layer_mut(1).unwrap().transform.center[0] = 3.0;
        h.update(&doc, false);
        assert!(h.undo(&mut doc));
        assert_eq!(x(&doc), 0.0);
        assert!(h.redo(&mut doc));
        assert_eq!(x(&doc), 3.0);
    }

    #[test]
    fn unfinished_edit_counts_as_modified_without_being_a_step() {
        let mut doc = doc_with_layer();
        let mut h = History::new(&doc);
        doc.layer_mut(1).unwrap().transform.center[0] = 3.0;
        h.update(&doc, false);
        assert!(h.is_modified() && !h.can_undo());
        // Put back before it is finished: no change.
        doc.layer_mut(1).unwrap().transform.center[0] = 0.0;
        h.update(&doc, false);
        assert!(!h.is_modified());
        // Undone while unfinished: back to the saved state.
        doc.layer_mut(1).unwrap().transform.center[0] = 3.0;
        h.update(&doc, false);
        assert!(h.undo(&mut doc));
        assert!(!h.is_modified());
    }

    #[test]
    fn opening_or_closing_a_group_is_no_edit() {
        let mut doc = doc_with_layer();
        let l = Layer::new(5, "b".into(), "b.png".into());
        doc.layers.push(Node::Group(crate::document::Group {
            id: 4,
            name: "g".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: false,
            children: vec![Node::Layer(Box::new(l))],
            element: None,
        }));
        let open = |doc: &mut Document, e: bool| {
            if let Some(Node::Group(g)) = doc.layers.last_mut() {
                g.expanded = e;
            }
        };
        let is_open = |doc: &Document| doc.layers.last().unwrap().as_group().unwrap().expanded;
        let mut h = History::new(&doc);
        open(&mut doc, true);
        h.update(&doc, true);
        assert!(!h.can_undo() && !h.is_modified());
        // Undoing an edit leaves the group open.
        doc.layer_mut(1).unwrap().name = "renamed".into();
        h.update(&doc, true);
        assert!(h.undo(&mut doc));
        assert_eq!(doc.layer(1).unwrap().name, "a");
        assert!(is_open(&doc));
        assert!(!h.is_modified());
    }

    #[test]
    fn saving_sets_the_clean_point() {
        let mut doc = doc_with_layer();
        let mut h = History::new(&doc);
        doc.background = [0, 0, 0];
        h.update(&doc, true);
        assert!(h.is_modified());
        h.mark_saved(&doc);
        assert!(!h.is_modified());
        h.undo(&mut doc);
        assert!(h.is_modified(), "undoing past a save modifies the project");
    }
}
