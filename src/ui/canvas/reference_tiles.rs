//! The template reference, when it is a drawing (an SVG, a PDF of paths, a DXF), drawn
//! sharp at any zoom: the part in view drawn again from its file at the zoom, in tiles, on
//! a thread of its own, over the image the reference was loaded as (shown until they
//! come). Its lines go past the image by half the widest of them: a line along the
//! drawing's edge, which viewers cut in half, is drawn whole.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use egui::{Rect, pos2};

use super::Camera;
use super::draw::{paint_layer, paint_quad};
use crate::document::Layer;
use crate::template::reference::Drawing;

/// Side of a tile, in screen pixels.
const TILE_PX: u32 = 512;
/// Farthest a tile's pixels go: 2^MAX_LEVEL screen pixels per pixel of the reference's
/// image (10 per mm): far past any zoom.
const MAX_LEVEL: i32 = 12;
/// Fewest: 2^MIN_LEVEL screen pixels per image pixel, far out of any zoom.
const MIN_LEVEL: i32 = -8;
/// Most tiles drawn at once: a screen, turned, is far fewer.
const MAX_TILES_IN_VIEW: usize = 128;
/// Most tiles kept: those in view, and those of the zoom before while they come.
const MAX_TILES_KEPT: usize = 256;

/// A tile: its level (2^level screen pixels per image pixel), column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TileKey {
    level: i32,
    col: i32,
    row: i32,
}

impl TileKey {
    /// Pixels per image pixel.
    fn scale(self) -> f64 {
        2f64.powi(self.level)
    }

    /// Where it starts, in the image's pixels, and its size in its own pixels, cut at
    /// `margin` image pixels around the image (`size_px`); `None` past them.
    fn region(self, size_px: [u32; 2], margin: f64) -> Option<([f64; 2], [u32; 2])> {
        let s = self.scale();
        let start = [self.col, self.row].map(|v| f64::from(v) * f64::from(TILE_PX) / s);
        let origin = start.map(|v| v.max(-margin));
        let size = [0, 1].map(|i| {
            let end = (start[i] + f64::from(TILE_PX) / s).min(f64::from(size_px[i]) + margin);
            ((end - origin[i]) * s)
                .ceil()
                .clamp(0.0, f64::from(TILE_PX)) as u32
        });
        (size[0] > 0 && size[1] > 0).then_some((origin, size))
    }
}

/// The level to draw at for `screen_px` screen pixels per image pixel: the next power
/// of two up, so zooming draws again rarely; `None` for no size.
pub(super) fn level_for(screen_px: f64) -> Option<i32> {
    if !screen_px.is_finite() || screen_px <= 0.0 {
        return None;
    }
    Some((screen_px.log2().ceil() as i32).clamp(MIN_LEVEL, MAX_LEVEL))
}

/// The tiles at `level` covering `lo`..`hi` (in the image's pixels) of an image
/// `size_px` large and `margin` pixels around it; `None` when there are too many.
pub(super) fn tiles_over(
    level: i32,
    lo: [f64; 2],
    hi: [f64; 2],
    size_px: [u32; 2],
    margin: f64,
) -> Option<Vec<TileKey>> {
    let per_tile = f64::from(TILE_PX) / 2f64.powi(level);
    let lo = lo.map(|v| v.max(-margin));
    let hi = [0, 1].map(|i| hi[i].min(f64::from(size_px[i]) + margin));
    if hi[0] <= lo[0] || hi[1] <= lo[1] {
        return Some(Vec::new());
    }
    let first = lo.map(|v| (v / per_tile).floor() as i64);
    let last = [0, 1].map(|i| ((hi[i] / per_tile).ceil() as i64 - 1).max(first[i]));
    let count = (last[0] - first[0] + 1) * (last[1] - first[1] + 1);
    if count as usize > MAX_TILES_IN_VIEW {
        return None;
    }
    let mut tiles = Vec::with_capacity(count as usize);
    for row in first[1]..=last[1] {
        for col in first[0]..=last[0] {
            tiles.push(TileKey {
                level,
                col: col as i32,
                row: row as i32,
            });
        }
    }
    Some(tiles)
}

/// What the tiles are drawn from: the reference's file as loaded.
#[derive(Clone, PartialEq)]
struct Source {
    id: u64,
    path: PathBuf,
    size_px: [u32; 2],
    /// Its image, loaded again when the file is (another `Arc`).
    image: usize,
}

impl Source {
    fn of(l: &Layer) -> Self {
        Self {
            id: l.id,
            path: l.source.clone(),
            size_px: l.size_px,
            image: l.data.as_ref().map_or(0, |d| Arc::as_ptr(d) as usize),
        }
    }
}

/// What the thread sends back, for the source of `generation`.
enum Done {
    /// How far the drawing's lines go past its image (see `Drawing::margin`): first.
    Margin { generation: u64, margin: f64 },
    /// A tile, or `None` when it couldn't be drawn or, `skipped`, was no longer wanted.
    Tile {
        generation: u64,
        key: TileKey,
        rgba: Option<(Vec<u8>, [u32; 2])>,
        skipped: bool,
    },
}

/// The tiles of the reference being drawn, and the thread drawing them.
#[derive(Default)]
pub(super) struct ReferenceTiles {
    source: Option<Source>,
    /// Counts the sources: a tile drawn for an older one is dropped.
    generation: u64,
    tiles: HashMap<TileKey, egui::TextureHandle>,
    /// Asked of the thread, not back yet.
    pending: HashSet<TileKey>,
    /// Tiles that couldn't be drawn: not asked again.
    failed: HashSet<TileKey>,
    jobs: Option<Sender<TileKey>>,
    done: Option<Receiver<Done>>,
    /// The level in view: the thread skips tiles of another one.
    wanted: Arc<AtomicI32>,
    /// How far the drawing's lines go past its image, in its pixels, once the thread
    /// has read it.
    margin: f64,
}

impl ReferenceTiles {
    /// Starts over for `source`: its thread, which opens the file, and no tiles.
    fn restart(&mut self, ctx: &egui::Context, l: &Layer) {
        self.generation += 1;
        self.tiles.clear();
        self.pending.clear();
        self.failed.clear();
        self.margin = 0.0;
        self.source = Some(Source::of(l));
        let (jobs, rx) = mpsc::channel::<TileKey>();
        let (tx, done) = mpsc::channel();
        self.jobs = Some(jobs);
        self.done = Some(done);
        let layer = l.clone();
        let generation = self.generation;
        let wanted = self.wanted.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("reference-tiles".into())
            .spawn(move || {
                let drawing = Drawing::open(&layer);
                let margin = drawing.as_ref().map_or(0.0, Drawing::margin);
                if tx.send(Done::Margin { generation, margin }).is_err() {
                    return;
                }
                for key in rx {
                    let skipped = key.level != wanted.load(Ordering::Relaxed);
                    let rgba = match (&drawing, !skipped) {
                        (Some(d), true) => {
                            key.region(layer.size_px, margin)
                                .and_then(|(origin, size)| {
                                    Some((d.render(origin, key.scale(), size)?, size))
                                })
                        }
                        _ => None,
                    };
                    let done = Done::Tile {
                        generation,
                        key,
                        rgba,
                        skipped,
                    };
                    if tx.send(done).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            self.jobs = None;
        }
    }

    /// Takes the tiles the thread has drawn.
    fn receive(&mut self, ctx: &egui::Context) {
        let Some(done) = &self.done else {
            return;
        };
        for d in done.try_iter() {
            let (key, rgba, skipped) = match d {
                Done::Margin { generation, margin } if generation == self.generation => {
                    self.margin = margin;
                    continue;
                }
                Done::Tile {
                    generation,
                    key,
                    rgba,
                    skipped,
                } if generation == self.generation => (key, rgba, skipped),
                _ => continue,
            };
            self.pending.remove(&key);
            let Some((rgba, size)) = rgba else {
                // Not wanted any more (asked again when it is), or couldn't be drawn.
                if !skipped {
                    self.failed.insert(key);
                }
                continue;
            };
            let image = egui::ColorImage::from_rgba_premultiplied(
                [size[0] as usize, size[1] as usize],
                &rgba,
            );
            let texture = ctx.load_texture(
                format!("reference-tile-{}-{}-{}", key.level, key.col, key.row),
                image,
                egui::TextureOptions::LINEAR,
            );
            self.tiles.insert(key, texture);
        }
    }

    /// Draws reference `l`, a drawing, under `opacity`: its tiles at the zoom, past its
    /// image as far as its lines go; its image under them until they have all come. False for a reference this
    /// doesn't draw (an image, a distorted one): drawn as any layer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        &mut self,
        painter: &egui::Painter,
        ctx: &egui::Context,
        cam: Camera,
        rect: Rect,
        l: &Layer,
        texture: egui::TextureId,
        opacity: f32,
    ) -> bool {
        if !crate::template::import::is_drawing(l) || l.transform.is_distorted() || l.fx.is_some() {
            return false;
        }
        if self.source.as_ref() != Some(&Source::of(l)) {
            self.restart(ctx, l);
        }
        self.receive(ctx);
        let to_screen = l.homography().then_affine(cam.affine(rect));
        let ppp = f64::from(ctx.pixels_per_point());
        let screen_px = f64::from(cam.zoom)
            * ppp
            * f64::from(l.transform.scale[0].abs().max(l.transform.scale[1].abs()));
        let (Some(level), Some(to_image)) = (level_for(screen_px), to_screen.inverse()) else {
            paint_layer(painter, cam, rect, l, texture, opacity);
            return true;
        };
        // The part of the image in view.
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
        .map(|p| to_image.apply([p.x, p.y]));
        let lo = [0, 1].map(|i| {
            corners
                .iter()
                .map(|c| f64::from(c[i]))
                .fold(f64::INFINITY, f64::min)
        });
        let hi = [0, 1].map(|i| {
            corners
                .iter()
                .map(|c| f64::from(c[i]))
                .fold(f64::NEG_INFINITY, f64::max)
        });
        let Some(wanted) = tiles_over(level, lo, hi, l.size_px, self.margin) else {
            paint_layer(painter, cam, rect, l, texture, opacity);
            return true;
        };
        self.wanted.store(level, Ordering::Relaxed);
        for key in &wanted {
            if !self.tiles.contains_key(key)
                && !self.failed.contains(key)
                && self.pending.insert(*key)
            {
                let sent = self.jobs.as_ref().is_some_and(|j| j.send(*key).is_ok());
                if !sent {
                    self.pending.remove(key);
                    self.failed.insert(*key);
                }
            }
        }
        // A tile asked at another level, not drawn yet, is asked again when it is wanted.
        self.pending.retain(|k| k.level == level);
        // The image where a tile hasn't come; under transparent tiles (an SVG) it would
        // blur their lines, so only then.
        if !wanted.iter().all(|k| self.tiles.contains_key(k)) {
            paint_layer(painter, cam, rect, l, texture, opacity);
        }
        let at = |p: [f64; 2]| {
            let q = to_screen.apply([p[0] as f32, p[1] as f32]);
            pos2(q[0], q[1])
        };
        for key in &wanted {
            let (Some(tile), Some((origin, size))) =
                (self.tiles.get(key), key.region(l.size_px, self.margin))
            else {
                continue;
            };
            let s = key.scale();
            let end = [
                origin[0] + f64::from(size[0]) / s,
                origin[1] + f64::from(size[1]) / s,
            ];
            let corners = [
                at(origin),
                at([end[0], origin[1]]),
                at(end),
                at([origin[0], end[1]]),
            ];
            paint_quad(painter, tile.id(), corners, opacity);
        }
        // Once there are too many, only those in view stay.
        if self.tiles.len() > MAX_TILES_KEPT {
            let wanted: HashSet<TileKey> = wanted.into_iter().collect();
            self.tiles.retain(|k, _| wanted.contains(k));
        }
        true
    }
}

impl ReferenceTiles {
    /// Lets the tiles and their thread go: no drawing reference is shown.
    pub(super) fn clear(&mut self) {
        if self.source.is_some() {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
impl ReferenceTiles {
    /// The levels of the tiles that have come.
    pub(super) fn drawn(&self) -> HashSet<i32> {
        self.tiles.keys().map(|k| k.level).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_follows_the_zoom_in_powers_of_two() {
        assert_eq!(level_for(0.0), None);
        assert_eq!(level_for(f64::NAN), None);
        // Zoomed out too: drawn at the zoom, not as the image.
        assert_eq!(level_for(0.3), Some(-1));
        assert_eq!(level_for(1.0), Some(0));
        assert_eq!(level_for(1.5), Some(1));
        assert_eq!(level_for(2.0), Some(1));
        assert_eq!(level_for(3.0), Some(2));
        assert_eq!(level_for(1e9), Some(MAX_LEVEL));
        assert_eq!(level_for(1e-9), Some(MIN_LEVEL));
    }

    #[test]
    fn tiles_cover_the_view_and_stop_past_the_image_by_the_margin() {
        // Level 2: a tile is 128 image pixels.
        let tiles = tiles_over(2, [100.0, -50.0], [300.0, 100.0], [1000, 500], 0.0).unwrap();
        let cols: HashSet<i32> = tiles.iter().map(|t| t.col).collect();
        let rows: HashSet<i32> = tiles.iter().map(|t| t.row).collect();
        assert_eq!(cols, HashSet::from([0, 1, 2]));
        assert_eq!(rows, HashSet::from([0]));
        // Out of the image: none.
        let far = tiles_over(2, [2000.0, 0.0], [3000.0, 10.0], [1000, 500], 0.0);
        assert_eq!(far, Some(Vec::new()));
        // Too many: none drawn, the image shown instead.
        let many = tiles_over(8, [0.0, 0.0], [1000.0, 500.0], [1000, 500], 0.0);
        assert_eq!(many, None);
        // The last tile cut at the image's edge: 1000 - 7 * 128 = 104 image pixels.
        let tile = |col, row| TileKey { level: 2, col, row };
        let (origin, size) = tile(7, 0).region([1000, 500], 0.0).unwrap();
        assert_eq!(origin, [896.0, 0.0]);
        assert_eq!(size, [416, TILE_PX]);
        assert!(tile(8, 0).region([1000, 500], 0.0).is_none());
        // With 1.5 pixels of lines past it: a row of tiles above it, 6 pixels high, and
        // the last ones 6 pixels longer.
        let tiles = tiles_over(2, [-50.0, -50.0], [100.0, 100.0], [1000, 500], 1.5).unwrap();
        assert!(tiles.contains(&tile(-1, -1)));
        let (origin, size) = tile(0, -1).region([1000, 500], 1.5).unwrap();
        assert_eq!(origin, [0.0, -1.5]);
        assert_eq!(size, [TILE_PX, 6]);
        let (_, size) = tile(7, 0).region([1000, 500], 1.5).unwrap();
        assert_eq!(size, [422, TILE_PX]);
    }
}
