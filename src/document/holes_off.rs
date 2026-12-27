//! The template's holes turned off in a project, one by one or by group.
//!
//! Each is kept with its key (its id, or its group's, in the template's SVG) and its place,
//! so it stays off when the project takes another version of its template, or a copy of it,
//! where it was renamed (see [`HolesOff::follow`]). The template itself doesn't change.

use serde::{Deserialize, Serialize};

use crate::template::{ElementKind, Place, Template, TemplateElement};

/// Holes at most this far apart, and as different in size, are the same one, in mm.
const SAME_MM: f32 = 0.5;

/// The holes turned off (see the module).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HolesOff(Vec<Off>);

/// A hole turned off, or all those of a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Off {
    /// `TemplateElement::hole_key` or `group_key`.
    key: String,
    /// Its group's name, and its number there; none for the whole group.
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<usize>,
    /// The name it was given, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Where it is on the template, or where the group's holes are.
    places: Vec<Place>,
}

impl Off {
    /// The hole `i` of `e`, or all of them.
    fn new(e: &TemplateElement, i: Option<usize>) -> Self {
        Self {
            key: key(e, i),
            group: e.name.clone(),
            number: i.map(|i| i + 1),
            name: i.and_then(|i| e.names.get(i).cloned().flatten()),
            places: match i {
                Some(i) => vec![e.place(i)],
                None => (0..e.polylines.len()).map(|i| e.place(i)).collect(),
            },
        }
    }

    /// What it is in `template`, whose holes are `shift` away from where they were.
    fn find(&self, template: &Template, shift: [f32; 2]) -> Option<Self> {
        let places: Vec<Place> = (self.places.iter())
            .map(|&[x, y, w, h]| [x + shift[0], y + shift[1], w, h])
            .collect();
        let groups = (template.elements.iter()).filter(|e| e.kind == ElementKind::Holes);
        if self.number.is_none() {
            // The group that has the most of its holes, more than half of them.
            return groups
                .map(|e| {
                    let named = e.group_key() == self.key;
                    let here = |p: &&Place| {
                        (0..e.polylines.len()).any(|i| fit(**p, e.place(i), named).is_some())
                    };
                    (places.iter().filter(here).count(), named, e)
                })
                .filter(|(n, ..)| n * 2 > places.len())
                .max_by_key(|(n, named, _)| (*n, *named))
                .map(|(_, _, e)| Self::new(e, None));
        }
        let place = *places.first()?;
        groups
            .flat_map(|e| (0..e.polylines.len()).map(move |i| (e, i)))
            .filter_map(|(e, i)| {
                let rank = fit(place, e.place(i), e.hole_key(i) == self.key)?;
                Some((rank, e, i))
            })
            .min_by_key(|(rank, ..)| *rank)
            .map(|(_, e, i)| Self::new(e, Some(i)))
    }
}

/// How well a hole at `now` is the one that was at `before`, 0 the best; `None`: another
/// one. One at the same place is, whatever its name; one of the same name (`named`) is as
/// long as it covers the middle of where it was: farther, a new hole took the name.
fn fit(before: Place, now: Place, named: bool) -> Option<u8> {
    let d: Vec<f32> = (before.iter().zip(now))
        .map(|(a, b)| (a - b).abs())
        .collect();
    if d.iter().all(|d| *d <= SAME_MM) {
        return Some(if named { 0 } else { 1 });
    }
    (named && d[0] <= now[2] / 2.0 && d[1] <= now[3] / 2.0).then_some(2)
}

fn key(e: &TemplateElement, i: Option<usize>) -> String {
    i.map_or_else(|| e.group_key(), |i| e.hole_key(i))
}

/// How far the shapes both templates have, by id, went from `old` to `new`: a template's
/// places are from its top left corner, which a larger trim line moves. The median, as some
/// may have been moved on their own.
fn shift(old: &Template, new: &Template) -> [f32; 2] {
    let shapes = |t: &Template| -> std::collections::HashMap<String, Place> {
        (t.elements.iter())
            .flat_map(|e| {
                let id = |i: usize| e.ids.get(i).cloned().flatten();
                (0..e.polylines.len()).filter_map(move |i| Some((id(i)?, e.place(i))))
            })
            .collect()
    };
    let (old, new) = (shapes(old), shapes(new));
    [0, 1].map(|axis| {
        let mut moved: Vec<f32> = (old.iter())
            .filter_map(|(id, p)| Some(new.get(id)?[axis] - p[axis]))
            .collect();
        moved.sort_by(f32::total_cmp);
        moved.get(moved.len() / 2).copied().unwrap_or(0.0)
    })
}

/// Whether `new` is drawn as `old` is: more than half of the holes of `old` are in it, of
/// the same size at the same place, or all moved by a larger trim line. So a copy of a
/// template is told from another one, whatever its name and its shapes' ids.
///
/// A move is believed when two holes agree on it, or when the trim line made it: a hole
/// alone always fits the one of its id once moved onto it.
pub fn same_holes(old: &Template, new: &Template) -> bool {
    let places = |t: &Template| -> Vec<Place> {
        (t.elements.iter())
            .filter(|e| e.kind == ElementKind::Holes)
            .flat_map(|e| (0..e.polylines.len()).map(|i| e.place(i)))
            .collect()
    };
    let trim = |t: &Template| {
        (t.elements.iter())
            .find(|e| e.kind == ElementKind::Outline)
            .map(|e| e.place(0))
    };
    let trim_moved = |by: [f32; 2]| {
        (trim(old).zip(trim(new)))
            .is_some_and(|(a, b)| (0..2).all(|k| (b[k] - a[k] - by[k]).abs() <= SAME_MM))
    };
    let (before, now) = (places(old), places(new));
    let moved = shift(old, new);
    let alone = if trim_moved(moved) { 1 } else { 2 };
    [([0.0; 2], 1), (moved, alone)]
        .iter()
        .any(|([dx, dy], least)| {
            let found = (before.iter())
                .map(|&[x, y, w, h]| [x + dx, y + dy, w, h])
                .filter(|&p| now.iter().any(|&n| fit(p, n, false).is_some()))
                .count();
            found >= *least && found * 2 > before.len()
        })
}

impl HolesOff {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Turns them all back on, and returns them.
    pub fn take(&mut self) -> Vec<Off> {
        std::mem::take(&mut self.0)
    }

    /// Whether what has this key (a hole or a group) is turned off.
    pub fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|o| o.key == key)
    }

    /// `key`, of a hole of `e` or of all of them, is turned off; the trim line never is.
    /// Asked for every shape in every frame: the key is made only when some are.
    pub fn leaves_out(&self, e: &TemplateElement, key: impl FnOnce() -> String) -> bool {
        !self.is_empty() && e.kind == ElementKind::Holes && self.contains(&key())
    }

    /// The hole `i` of `e` is turned off, or its group is.
    pub fn leaves_out_hole(&self, e: &TemplateElement, i: usize) -> bool {
        self.leaves_out(e, || e.group_key()) || self.leaves_out(e, || e.hole_key(i))
    }

    /// Turns the hole `i` of `e`, or all of them as a group, on or off.
    pub fn set(&mut self, e: &TemplateElement, i: Option<usize>, on: bool) {
        let key = key(e, i);
        self.0.retain(|o| o.key != key);
        if !on {
            self.0.push(Off::new(e, i));
        }
    }

    /// Finds the holes turned off again in `new`, the project's template from now on, where
    /// they may have been renamed or moved a little; `old` is the one it had. Those not found
    /// are no longer off: returns them.
    ///
    /// Their places are tried as they were and moved as the shapes of `old` were (see
    /// `shift`): the one that finds more of them under their own ids is right, as another
    /// hole may now be where one was; else the one that finds more.
    pub fn follow(&mut self, old: Option<&Template>, new: &Template) -> Vec<Off> {
        if self.is_empty() {
            return Vec::new();
        }
        let found =
            |shift| -> Vec<Option<Off>> { self.0.iter().map(|o| o.find(new, shift)).collect() };
        // A key made of a place says nothing of a hole that moved.
        let same = |(before, now): (&Off, &Option<Off>)| {
            let by_place = before.key.starts_with("at:") || before.key.contains("/at:");
            !by_place && now.as_ref().is_some_and(|n| n.key == before.key)
        };
        let score = |f: &[Option<Off>]| {
            let same = self.0.iter().zip(f).filter(|p| same(*p)).count();
            (same, f.iter().flatten().count())
        };
        let mut best = found([0.0; 2]);
        if let Some(old) = old {
            let shifted = found(shift(old, new));
            if score(&shifted) > score(&best) {
                best = shifted;
            }
        }
        let mut lost = Vec::new();
        for (before, now) in std::mem::take(&mut self.0).into_iter().zip(best) {
            match now {
                Some(now) if !self.contains(&now.key) => self.0.push(now),
                Some(_) => {}
                None => lost.push(before),
            }
        }
        lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Polyline;

    /// A template of one trim line and a group of 10 mm square holes: their ids and
    /// centers.
    fn template(group: &str, holes: &[(&str, [f32; 2])]) -> Template {
        let square = |[x, y]: [f32; 2], r: f32| Polyline {
            points: vec![
                [x - r, y - r],
                [x + r, y - r],
                [x + r, y + r],
                [x - r, y + r],
            ],
            closed: true,
        };
        let element = |kind, id: &str, shapes: &[(&str, [f32; 2])], r| TemplateElement {
            kind,
            name: id.to_owned(),
            color: None,
            polylines: shapes.iter().map(|(_, c)| square(*c, r)).collect(),
            ids: (shapes.iter())
                .map(|(id, _)| (!id.is_empty()).then(|| (*id).to_owned()))
                .collect(),
            names: Vec::new(),
            centers: shapes.iter().map(|(_, c)| *c).collect(),
            points: Vec::new(),
            id: Some(id.to_owned()),
            optional: false,
            off_by_default: false,
        };
        Template {
            elements: vec![
                element(
                    ElementKind::Outline,
                    "outline",
                    &[("edge", [100.0; 2])],
                    100.0,
                ),
                element(ElementKind::Holes, group, holes, 5.0),
            ],
            size_mm: [200.0; 2],
        }
    }

    const OLD: [(&str, [f32; 2]); 3] = [
        ("b-1", [20.0, 20.0]),
        ("b-2", [60.0, 20.0]),
        ("b-3", [100.0, 20.0]),
    ];

    /// What stays off in `new` of the holes `off` of `old` (`None`: their group), by number
    /// (0: the group), and how many are lost.
    fn followed(off: &[Option<usize>], old: &Template, new: &Template) -> (Vec<usize>, usize) {
        let mut holes = HolesOff::default();
        for i in off {
            holes.set(&old.elements[1], *i, false);
        }
        let lost = holes.follow(Some(old), new).len();
        let e = &new.elements[1];
        for o in &holes.0 {
            assert_eq!(o.key, key(e, o.number.map(|n| n - 1)), "as named now");
        }
        (
            holes.0.iter().map(|o| o.number.unwrap_or(0)).collect(),
            lost,
        )
    }

    #[test]
    fn a_hole_renamed_or_moved_a_little_stays_off() {
        let old = template("buttons", &OLD);
        // The same template, its group renamed, its holes renamed.
        assert_eq!(followed(&[Some(1)], &old, &old), (vec![2], 0));
        assert_eq!(
            followed(&[Some(1)], &old, &template("keys", &OLD)),
            (vec![2], 0)
        );
        let renamed = [
            ("k", [100.0, 20.0]),
            ("", [60.0, 20.0]),
            ("m", [20.0, 20.0]),
        ];
        let new = template("buttons", &renamed);
        assert_eq!(followed(&[Some(0), Some(1)], &old, &new), (vec![3, 2], 0));
        // Moved by 3 mm under its name.
        let moved = [OLD[0], ("b-2", [63.0, 20.0]), OLD[2]];
        let new = template("buttons", &moved);
        assert_eq!(followed(&[Some(1)], &old, &new), (vec![2], 0));
        // Two that trade names: the place wins.
        let traded = [("b-2", [20.0, 20.0]), ("b-1", [60.0, 20.0]), OLD[2]];
        let new = template("buttons", &traded);
        assert_eq!(followed(&[Some(1)], &old, &new), (vec![2], 0));
    }

    #[test]
    fn a_new_hole_under_an_old_name_is_on() {
        let old = template("buttons", &OLD);
        let new = template("buttons", &[OLD[0], ("b-2", [60.0, 90.0]), OLD[2]]);
        assert_eq!(followed(&[Some(1)], &old, &new), (vec![], 1));
        // One gone, the other still there.
        let new = template("buttons", &[OLD[0], OLD[2]]);
        assert_eq!(followed(&[Some(1), Some(2)], &old, &new), (vec![2], 1));
    }

    #[test]
    fn a_group_renamed_stays_off() {
        let old = template("buttons", &OLD);
        assert_eq!(
            followed(&[None], &old, &template("keys", &OLD)),
            (vec![0], 0)
        );
        // Another group of that name, elsewhere.
        let other = [("x", [20.0, 90.0]), ("y", [60.0, 90.0])];
        assert_eq!(
            followed(&[None], &old, &template("buttons", &other)),
            (vec![], 1)
        );
    }

    #[test]
    fn a_hole_moved_onto_another_s_place_is_not_taken_for_it() {
        let old = template("buttons", &OLD);
        // All moved by the space between two: b-1 is where b-2 was.
        let moved = OLD.map(|(id, [x, y])| (id, [x + 40.0, y]));
        let new = template("buttons", &moved);
        assert_eq!(followed(&[Some(1)], &old, &new), (vec![2], 0));
        assert_eq!(followed(&[Some(1), Some(2)], &old, &new), (vec![2, 3], 0));
    }

    #[test]
    fn a_copy_is_told_from_another_template_by_its_holes() {
        let old = template("buttons", &OLD);
        // Renamed, one hole moved; then all moved by a larger trim line.
        let copy = [
            ("k", [20.0, 20.0]),
            ("", [60.0, 20.0]),
            ("m", [100.0, 50.0]),
        ];
        assert!(same_holes(&old, &template("keys", &copy)));
        let moved = OLD.map(|(id, [x, y])| (id, [x + 30.0, y + 8.0]));
        assert!(same_holes(&old, &template("buttons", &moved)));
        // The same ids, other places.
        let other = [
            ("b-1", [20.0, 20.0]),
            ("b-2", [70.0, 90.0]),
            ("b-3", [150.0, 40.0]),
        ];
        assert!(!same_holes(&old, &template("buttons", &other)));
    }

    #[test]
    fn a_hole_alone_is_not_taken_for_another_template_s() {
        let old = template("holes", &[("holes-1", [20.0, 20.0])]);
        // Another template with the same ids: its hole is elsewhere, its trim line is not.
        let mut new = template("holes", &[("holes-1", [50.0, 28.0])]);
        assert!(!same_holes(&old, &new));
        // The trim line moved as the hole did: a larger one of the same template.
        for p in &mut new.elements[0].polylines[0].points {
            *p = [p[0] + 30.0, p[1] + 8.0];
        }
        assert!(same_holes(&old, &new));
    }

    #[test]
    fn groups_without_an_id_are_told_apart() {
        let group = |x: f32| {
            let mut e = template("holes", &[("", [x, 20.0])]).elements.remove(1);
            e.id = None;
            e
        };
        let (a, b) = (group(20.0), group(60.0));
        assert_eq!(a.name, b.name);
        let mut holes = HolesOff::default();
        holes.set(&a, None, false);
        assert!(holes.contains(&a.group_key()) && !holes.contains(&b.group_key()));
    }

    #[test]
    fn holes_stay_off_when_a_larger_trim_line_moves_them_all() {
        let old = template("buttons", &OLD);
        let moved = OLD.map(|(id, [x, y])| (id, [x + 30.0, y + 8.0]));
        let new = template("keys", &moved);
        let off = [None, Some(1)];
        assert_eq!(followed(&off, &old, &new), (vec![0, 2], 0));
    }
}
