//! The sidebars of each side of the window: one by default, more when the user makes them.
//!
//! Each docked panel has the number of its sidebar ([`Entry::column`]): 0 at the window's edge,
//! then toward the canvas. The numbers may have gaps until the layout is read again
//! ([`Layout::renumber`]), so that moving a panel doesn't rename the others' sidebars. Where the window is too
//! narrow for all of them, those next to the canvas are shown merged with their neighbor,
//! keeping their numbers for when there is room again.

use egui::{Id, PanelState, Ui};

use super::{Entry, Layout, MAX_SHARE, PanelId, Place, Side};

/// The least width sidebars leave to the canvas.
pub(super) const MIN_CANVAS: f32 = 320.0;

/// A sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bar {
    pub side: Side,
    /// 0 at the window's edge, then toward the canvas.
    pub column: usize,
}

impl Bar {
    /// The one at the window's edge.
    pub fn outer(side: Side) -> Self {
        Self { side, column: 0 }
    }
}

impl Layout {
    /// The sidebars shown on a side, from the window's edge inward. Merged ones are shown as
    /// the outermost of them.
    pub fn bars(&self, side: Side) -> Vec<Bar> {
        let [left, right] = self.merged();
        let groups = match side {
            Side::Left => left,
            Side::Right => right,
        };
        groups.iter().map(|g| Bar { side, column: g[0] }).collect()
    }

    /// The panels shown in a sidebar, top to bottom, with those of the sidebars merged into
    /// it. The static ones are at the top when they come before the others, otherwise at the
    /// bottom: the others scroll together. The fixed one is always first.
    pub fn docked_in(&self, bar: Bar) -> Vec<PanelId> {
        let columns = self.columns_of(bar);
        let ids = columns.iter().flat_map(|&column| {
            self.alone(Bar {
                side: bar.side,
                column,
            })
        });
        in_order(ids.collect())
    }

    /// The panels shown on a side, those of each sidebar top to bottom.
    #[cfg(test)]
    pub fn docked(&self, side: Side) -> Vec<PanelId> {
        let bars = self.bars(side);
        bars.into_iter().flat_map(|b| self.docked_in(b)).collect()
    }

    /// Whether panel `id` could go in a new sidebar on `side`: it may be there, there is room
    /// left for the canvas, and it isn't alone in the last one already.
    pub fn fits_new(&self, id: PanelId, side: Side) -> bool {
        if id.is_fixed() || !self.allows(id, side) || self.is_alone_inside(id, side) {
            return false;
        }
        let others: f32 = Side::BOTH
            .into_iter()
            .flat_map(|side| self.columns(side).into_iter().map(move |c| (side, c)))
            .map(|(side, column)| {
                let mut ids = self.alone(Bar { side, column });
                ids.retain(|&x| x != id);
                min_width(&ids)
            })
            .sum();
        others + id.min_width() + MIN_CANVAS <= self.runtime.this.area.width()
    }

    /// Whether panel `id` is the only one shown in the sidebar of `side` next to the canvas.
    pub(super) fn is_alone_inside(&self, id: PanelId, side: Side) -> bool {
        let last = self.columns(side).last().copied();
        last.is_some_and(|column| self.alone(Bar { side, column }) == [id])
    }

    /// The sidebar a panel is in, merged or not; none when it isn't docked. One shown on the
    /// other side for now is in the outer one there.
    pub(super) fn bar_of(&self, id: PanelId) -> Option<Bar> {
        self.entry_bar(self.entry(id))
    }

    fn entry_bar(&self, e: &Entry) -> Option<Bar> {
        let Place::Docked(side) = self.place_of(e) else {
            return None;
        };
        if e.place == Place::Docked(side) {
            let column = e.column;
            return Some(Bar { side, column });
        }
        Some(self.outer_bar(side))
    }

    /// The first sidebar shown on a side, where panels are docked by default.
    pub(super) fn outer_bar(&self, side: Side) -> Bar {
        let column = self.own_columns(side).min().unwrap_or(0);
        Bar { side, column }
    }

    /// The number for a new sidebar on a side, next to the canvas: after all the others, those
    /// whose panels are hidden included. The outer one on a side that shows none.
    pub(super) fn next_column(&self, side: Side) -> usize {
        if self.columns(side).is_empty() {
            return 0;
        }
        let docked = self.entries.iter();
        docked
            .filter(|e| e.place == Place::Docked(side))
            .map(|e| e.column)
            .max()
            .map_or(0, |c| c.saturating_add(1))
    }

    /// Numbers the sidebars of each side from 0, without gaps, those whose panels are hidden
    /// included, and their widths with them.
    pub(super) fn renumber(&mut self) {
        for side in Side::BOTH {
            let here = |e: &&mut Entry| e.place == Place::Docked(side);
            let mut columns: Vec<usize> = self
                .entries
                .iter_mut()
                .filter(here)
                .map(|e| e.column)
                .collect();
            columns.sort_unstable();
            columns.dedup();
            for e in self.entries.iter_mut().filter(here) {
                e.column = columns.binary_search(&e.column).unwrap_or(0);
            }
            // A side with nothing docked keeps its width for when it has.
            if columns.is_empty() {
                continue;
            }
            self.widths.retain_mut(|(s, column, _)| {
                if *s != side {
                    return true;
                }
                let new = columns.binary_search(column);
                *column = new.unwrap_or(0);
                new.is_ok()
            });
        }
    }

    /// The numbers of the sidebars with panels of their own shown on a side.
    fn own_columns(&self, side: Side) -> impl Iterator<Item = usize> {
        self.entries
            .iter()
            .filter(move |e| {
                let here = Place::Docked(side);
                e.place == here && self.place_of(e) == here && self.shown(e)
            })
            .map(|e| e.column)
    }

    /// The numbers of a side's sidebars with a panel shown, from the window's edge inward, as
    /// if none were merged.
    pub(super) fn columns(&self, side: Side) -> Vec<usize> {
        let shown = self.entries.iter().filter(|e| self.shown(e));
        let mut columns: Vec<usize> = shown
            .filter_map(|e| self.entry_bar(e))
            .filter(|b| b.side == side)
            .map(|b| b.column)
            .collect();
        columns.sort_unstable();
        columns.dedup();
        columns
    }

    /// The panels shown in a sidebar, top to bottom, without those of any merged into it.
    pub(super) fn alone(&self, bar: Bar) -> Vec<PanelId> {
        let shown = self.entries.iter().filter(|e| self.shown(e));
        let mut ids: Vec<PanelId> = shown
            .filter(|e| self.entry_bar(e) == Some(bar))
            .map(|e| e.id)
            .collect();
        // One from the other side goes last.
        ids.sort_by_key(|&id| self.entry(id).place != Place::Docked(bar.side));
        in_order(ids)
    }

    /// The numbers of the sidebars shown as `bar`: its own, and those merged into it.
    pub(super) fn columns_of(&self, bar: Bar) -> Vec<usize> {
        let [left, right] = self.merged();
        let mut groups = match bar.side {
            Side::Left => left,
            Side::Right => right,
        }
        .into_iter();
        groups.find(|g| g[0] == bar.column).unwrap_or_default()
    }

    /// The sidebars of the left and right sides, each with the numbers of those merged in it.
    /// From the panels' own minimum widths, not what their contents were found to need, which
    /// changes with the merging: they would merge and separate in turn.
    fn merged(&self) -> [Vec<Vec<usize>>; 2] {
        let mut sides =
            Side::BOTH.map(|side| self.columns(side).into_iter().map(|c| vec![c]).collect());
        let area = self.runtime.this.area.width();
        // Before the first frame.
        if area <= 0.0 {
            return sides;
        }
        loop {
            let width: f32 = Side::BOTH
                .into_iter()
                .zip(&sides)
                .flat_map(|(side, groups): (Side, &Vec<Vec<usize>>)| {
                    groups.iter().map(move |g| (side, g))
                })
                .map(|(side, group)| {
                    let widths = group
                        .iter()
                        .map(|&column| min_width(&self.alone(Bar { side, column })));
                    widths.fold(0.0, f32::max)
                })
                .sum();
            // On the side with the most, the left one when equal.
            let most = usize::from(sides[1].len() > sides[0].len());
            if width + MIN_CANVAS <= area || sides[most].len() < 2 {
                return sides;
            }
            let last = sides[most].pop().unwrap_or_default();
            if let Some(neighbor) = sides[most].last_mut() {
                neighbor.extend(last);
            }
        }
    }
}

/// How wide a sidebar is drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Width {
    pub bar: Bar,
    /// The least: what its panels and their contents need.
    pub least: f32,
    /// The most, whatever the room.
    pub most: f32,
    pub width: f32,
}

impl Layout {
    /// The widths of the sidebars shown: those the user gave them where there is room, narrower
    /// in proportion to what each can give otherwise.
    pub(super) fn widths(&self, ui: &Ui) -> Vec<Width> {
        let share = ui.ctx().content_rect().width() * MAX_SHARE;
        let mut widths: Vec<Width> = Side::BOTH
            .into_iter()
            .flat_map(|side| self.bars(side))
            .map(|bar| {
                let shown = self.docked_in(bar);
                let min = min_width(&shown);
                let most = share.max(min);
                // Not narrower than the contents need: they would stick out of it, and leave a
                // gap between the sidebar and the canvas. Whatever makes them stick out, it
                // never takes over the window.
                let needed = match self.runtime.needed.get(&bar) {
                    Some((panels, width)) if *panels == shown => *width,
                    _ => 0.0,
                };
                let least = needed.clamp(min, most);
                let width = self.wanted_width(ui, bar).max(least).min(most);
                Width {
                    bar,
                    least,
                    most,
                    width,
                }
            })
            .collect();
        let total: f32 = widths.iter().map(|w| w.width).sum();
        let extra: f32 = widths.iter().map(|w| w.width - w.least).sum();
        let over = total + MIN_CANVAS - self.runtime.this.area.width();
        if over > 0.0 && extra > 0.0 {
            let kept = (1.0 - over / extra).max(0.0);
            for w in &mut widths {
                w.width = w.least + (w.width - w.least) * kept;
            }
        }
        widths
    }

    /// The width the user gave a sidebar, or its default one.
    fn wanted_width(&self, ui: &Ui, bar: Bar) -> f32 {
        let same = |w: &&(Side, usize, f32)| (w.0, w.1) == (bar.side, bar.column);
        if let Some(&(_, _, width)) = self.widths.iter().find(same) {
            return width;
        }
        // Kept by egui before the layout had the widths.
        let kept = PanelState::load(ui, panel_id(ui, bar)).filter(|_| bar.column == 0);
        kept.map_or(bar.side.default_width(), |s| s.size().x)
    }

    /// Notes the widths of sidebars that have none yet, before they are drawn: egui's own
    /// follow the room there is.
    pub(super) fn note_widths(&mut self, ui: &Ui) {
        let bars = Side::BOTH.map(|side| self.bars(side));
        for bar in bars.into_iter().flatten() {
            let width = self.wanted_width(ui, bar);
            self.set_width(bar, width);
        }
    }

    pub(super) fn set_width(&mut self, bar: Bar, width: f32) {
        self.forget_width(bar);
        self.widths.push((bar.side, bar.column, width));
    }

    pub(super) fn forget_width(&mut self, bar: Bar) {
        self.widths
            .retain(|&(side, column, _)| (side, column) != (bar.side, bar.column));
    }

    /// Takes the widths the sidebars have now as those the user gave them.
    pub(super) fn keep_widths(&mut self, ui: &Ui) {
        for w in self.widths(ui) {
            self.set_width(w.bar, w.width);
        }
    }
}

/// What names a sidebar's panel in egui. The outer ones have the names of the side panels from
/// before panels could move, whose widths egui kept.
pub(super) fn name(bar: Bar) -> String {
    match (bar.side, bar.column) {
        (Side::Left, 0) => "settings".to_owned(),
        (Side::Right, 0) => "layers".to_owned(),
        (Side::Left, n) => format!("left_sidebar_{n}"),
        (Side::Right, n) => format!("right_sidebar_{n}"),
    }
}

/// The id egui gives a sidebar's panel shown in `ui`.
pub(super) fn panel_id(ui: &Ui, bar: Bar) -> Id {
    ui.scope_id().with(name(bar).as_str())
}

/// The narrowest width panels docked together fit in.
pub(super) fn min_width(ids: &[PanelId]) -> f32 {
    ids.iter().map(|id| id.min_width()).fold(0.0, f32::max)
}

/// Puts the panels of a sidebar in the order they are shown in (see [`Layout::docked_in`]).
fn in_order(mut ids: Vec<PanelId>) -> Vec<PanelId> {
    ids.sort_by_key(|id| !id.is_fixed());
    let top = ids.iter().take_while(|id| id.is_static()).count();
    // Stable: each kind keeps its order.
    ids[top..].sort_by_key(|id| id.is_static());
    ids
}
