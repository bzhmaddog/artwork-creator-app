//! Document model. All geometry is in page millimeters: origin at the
//! top-left corner of the page, x to the right, y down.

pub mod background;
pub mod clipboard;
pub mod colors;
pub mod gradient;
pub mod history;
pub mod holes_off;
pub mod paint;
pub mod pattern;
pub mod shape;
pub mod text;
pub mod text_links;
pub mod variables;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::document::shape::{Shape, ShapeState};
use crate::document::text::{Text, TextState};
use crate::i18n::tr;
use crate::render::effects::EffectInstance;
use crate::render::effects::cache::Processed;

/// A 2D point or vector, usually in page millimeters.
pub type P2 = [f32; 2];

/// 2D affine transform: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// Moves by (x, y).
    pub fn translate(x: f32, y: f32) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::IDENTITY
        }
    }

    /// Scales x by `sx` and y by `sy`.
    pub fn scale(sx: f32, sy: f32) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::IDENTITY
        }
    }

    /// Rotation by `rad`, clockwise on screen because y points down.
    pub fn rotate(rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `self.then(other)` applies `self` first, then `other`.
    pub fn then(self, o: Self) -> Self {
        Self {
            a: o.a * self.a + o.c * self.b,
            b: o.b * self.a + o.d * self.b,
            c: o.a * self.c + o.c * self.d,
            d: o.b * self.c + o.d * self.d,
            e: o.a * self.e + o.c * self.f + o.e,
            f: o.b * self.e + o.d * self.f + o.f,
        }
    }

    /// Maps a point.
    pub fn apply(&self, p: P2) -> P2 {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }

    /// The reverse transform; `None` if it flattens the plane.
    pub fn inverse(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        Some(Self {
            a: self.d * inv,
            b: -self.b * inv,
            c: -self.c * inv,
            d: self.a * inv,
            e: (self.c * self.f - self.d * self.e) * inv,
            f: (self.b * self.e - self.a * self.f) * inv,
        })
    }
}

/// 2D projective transform (homography), row-major 3x3 with `m[8]` usually 1.
/// Maps `(x, y)` to `((m0 x + m1 y + m2) / w, (m3 x + m4 y + m5) / w)`, `w = m6 x + m7 y +
/// m8`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography {
    /// Row-major matrix. f64 keeps strong perspective precise.
    pub m: [f64; 9],
}

impl From<Affine> for Homography {
    fn from(a: Affine) -> Self {
        let [a, b, c, d, e, f] = [a.a, a.b, a.c, a.d, a.e, a.f].map(f64::from);
        Self {
            m: [a, c, e, b, d, f, 0.0, 0.0, 1.0],
        }
    }
}

impl Homography {
    /// Maps the unit square's corners (0,0), (1,0), (1,1), (0,1) onto `q`, in that order.
    pub fn unit_square_to(q: [P2; 4]) -> Self {
        let [x0, x1, x2, x3] = q.map(|p| p[0] as f64);
        let [y0, y1, y2, y3] = q.map(|p| p[1] as f64);
        let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
        let (g, h) = if sx.abs() < 1e-12 && sy.abs() < 1e-12 {
            (0.0, 0.0)
        } else {
            let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
            let det = dx1 * dy2 - dx2 * dy1;
            if det.abs() < 1e-12 {
                (0.0, 0.0)
            } else {
                ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det)
            }
        };
        Self {
            m: [
                x1 - x0 + g * x1,
                x3 - x0 + h * x3,
                x0,
                y1 - y0 + g * y1,
                y3 - y0 + h * y3,
                y0,
                g,
                h,
                1.0,
            ],
        }
    }

    /// `self.then(other)` applies `self` first, then `other`.
    pub fn then(self, o: Self) -> Self {
        let (a, b) = (o.m, self.m);
        let mut m = [0.0; 9];
        for r in 0..3 {
            for c in 0..3 {
                m[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum();
            }
        }
        Self { m }
    }

    /// Applies `self`, then the affine map `a`.
    pub fn then_affine(self, a: Affine) -> Self {
        self.then(a.into())
    }

    /// Maps a point, dividing by the perspective term.
    pub fn apply(&self, p: P2) -> P2 {
        let m = &self.m;
        let (x, y) = (p[0] as f64, p[1] as f64);
        let w = m[6] * x + m[7] * y + m[8];
        [
            ((m[0] * x + m[1] * y + m[2]) / w) as f32,
            ((m[3] * x + m[4] * y + m[5]) / w) as f32,
        ]
    }

    /// The reverse map; `None` if degenerate.
    pub fn inverse(&self) -> Option<Self> {
        let [a, b, c, d, e, f, g, h, i] = self.m;
        let co = [
            e * i - f * h,
            c * h - b * i,
            b * f - c * e,
            f * g - d * i,
            a * i - c * g,
            c * d - a * f,
            d * h - e * g,
            b * g - a * h,
            a * e - b * d,
        ];
        let det = a * co[0] + b * co[3] + c * co[6];
        if det.abs() < 1e-18 || !det.is_finite() {
            return None;
        }
        Some(Self {
            m: co.map(|v| v / det),
        })
    }

    /// The affine part, if there is no perspective.
    pub fn as_affine(&self) -> Option<Affine> {
        let m = self.m.map(|v| v / self.m[8]);
        (m[6].abs() < 1e-9 && m[7].abs() < 1e-9).then(|| Affine {
            a: m[0] as f32,
            b: m[3] as f32,
            c: m[1] as f32,
            d: m[4] as f32,
            e: m[2] as f32,
            f: m[5] as f32,
        })
    }
}

/// True if the quad (in order) is strictly convex, so it can be the image of a rectangle.
pub fn is_convex(q: [P2; 4]) -> bool {
    let cross = |i: usize| {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    };
    let s = [cross(0), cross(1), cross(2), cross(3)];
    s.iter().all(|&v| v > 1e-6) || s.iter().all(|&v| v < -1e-6)
}

/// Paper size of the printed page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageSize {
    A5,
    #[default]
    A4,
    A3,
    A2,
    Letter,
    Legal,
    Tabloid,
    /// Any size, from `Document::custom_page_mm`.
    Custom,
}

/// Smallest and largest side of a custom page, in mm.
pub const CUSTOM_PAGE_RANGE_MM: std::ops::RangeInclusive<f32> = 20.0..=1500.0;

/// The page sizes the lists offer, set in Preferences: A sizes, U.S. ones, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PagePresets {
    /// A5 to A2, in mm.
    #[default]
    Metric,
    /// Letter, Legal and Tabloid, in inches.
    Imperial,
    Both,
}

impl PagePresets {
    pub const ALL: [PagePresets; 3] = [
        PagePresets::Metric,
        PagePresets::Imperial,
        PagePresets::Both,
    ];
    /// Where Preferences keeps it.
    pub const STORAGE_KEY: &str = "page_presets";

    /// The paper it keeps to; `None` for both.
    fn family(self) -> Option<PaperFamily> {
        match self {
            PagePresets::Metric => Some(PaperFamily::Iso),
            PagePresets::Imperial => Some(PaperFamily::NorthAmerican),
            PagePresets::Both => None,
        }
    }

    /// Whether it offers pages of `family`.
    fn offers(self, family: Option<PaperFamily>) -> bool {
        self.family().is_none() || self.family() == family
    }

    /// As Preferences lists it.
    pub fn label(self) -> &'static str {
        crate::i18n::translate(match self {
            PagePresets::Metric => crate::i18n::tr_noop!("PAGE_SIZES_METRIC"),
            PagePresets::Imperial => crate::i18n::tr_noop!("PAGE_SIZES_IMPERIAL"),
            PagePresets::Both => crate::i18n::tr_noop!("PAGE_SIZES_BOTH"),
        })
    }

    /// The one set for `ctx` with [Self::set] (by the app, each frame), for the widgets
    /// that list page sizes.
    pub fn of(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::unique(Self::STORAGE_KEY)))
            .unwrap_or_default()
    }

    pub fn set(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(Self::STORAGE_KEY), self));
    }
}

/// The paper sizes a region uses, which **Fit to trim line** picks from first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperFamily {
    /// A5, A4, A3, A2: most of the world.
    Iso,
    /// Letter, Legal, Tabloid: the United States, Canada, Mexico and some of Latin America
    /// and the Philippines.
    NorthAmerican,
}

impl PaperFamily {
    /// The regions using Letter (Unicode CLDR's), by ISO 3166 code.
    const LETTER_REGIONS: [&str; 14] = [
        "US", "CA", "MX", "BZ", "CL", "CO", "CR", "GT", "NI", "PA", "PH", "PR", "SV", "VE",
    ];

    /// The family of a page size; `None` for a custom one.
    fn of(page: PageSize) -> Option<Self> {
        match page {
            PageSize::A5 | PageSize::A4 | PageSize::A3 | PageSize::A2 => Some(Self::Iso),
            PageSize::Letter | PageSize::Legal | PageSize::Tabloid => Some(Self::NorthAmerican),
            PageSize::Custom => None,
        }
    }

    /// The family of the region of a locale such as `fr-FR`, `en_US.UTF-8` or
    /// `zh-Hans-CN`. Without a region, Letter's for English (the app's English being U.S.
    /// English then) and A sizes for any other language.
    pub fn from_locale(locale: &str) -> Self {
        let mut parts = locale.split(['-', '_', '.', '@']);
        let language = parts.next().unwrap_or("").to_ascii_lowercase();
        // The region is the part of two letters (a script has four).
        let region = parts.find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()));
        match region {
            Some(r) if Self::LETTER_REGIONS.contains(&r.to_ascii_uppercase().as_str()) => {
                Self::NorthAmerican
            }
            Some(_) => Self::Iso,
            None if language == "en" => Self::NorthAmerican,
            None => Self::Iso,
        }
    }

    /// The family of the paper set in environment variables `var` (`LC_ALL`, else
    /// `LC_PAPER`, else `LANG`, as the system reads them, an empty one unset): the paper
    /// can be set apart from the language (U.S. English texts on A4 paper).
    #[cfg(any(not(windows), test))]
    fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        ["LC_ALL", "LC_PAPER", "LANG"]
            .into_iter()
            .find_map(|name| var(name).filter(|v| !v.is_empty()))
            .map(|l| Self::from_locale(&l))
    }

    /// The paper size set for the region in Windows' settings: Letter or Legal, else A
    /// sizes; `None` when it can't be read.
    #[cfg(windows)]
    fn from_windows() -> Option<Self> {
        use windows_sys::Win32::Globalization::{
            GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER,
        };
        let mut size: u32 = 0;
        // The user's locale (no name), the number in place of text: 2 UTF-16 units.
        let read = unsafe {
            GetLocaleInfoEx(
                std::ptr::null(),
                LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER,
                (&mut size as *mut u32).cast(),
                2,
            )
        };
        // 1 is Letter, 5 Legal; 8 A3, 9 A4.
        (read != 0).then_some(match size {
            1 | 5 => Self::NorthAmerican,
            _ => Self::Iso,
        })
    }

    /// The family of the system's paper, read once: Windows' paper size setting, the
    /// paper locale on Linux, else the system's locale; A sizes when none can be read.
    pub fn system() -> Self {
        static FAMILY: std::sync::OnceLock<PaperFamily> = std::sync::OnceLock::new();
        *FAMILY.get_or_init(|| {
            #[cfg(windows)]
            let set = Self::from_windows();
            #[cfg(not(windows))]
            let set = Self::from_env(|name| std::env::var(name).ok());
            set.or_else(|| sys_locale::get_locale().map(|l| Self::from_locale(&l)))
                .unwrap_or(Self::Iso)
        })
    }
}

impl PageSize {
    pub const ALL: [PageSize; 8] = [
        PageSize::A5,
        PageSize::A4,
        PageSize::A3,
        PageSize::A2,
        PageSize::Letter,
        PageSize::Legal,
        PageSize::Tabloid,
        PageSize::Custom,
    ];

    /// The page sizes the lists offer with `presets`: those of its paper, the one `current`
    /// (in use, kept even when not preferred) and Custom, in [Self::ALL]'s order.
    pub fn offered(presets: PagePresets, current: PageSize) -> Vec<PageSize> {
        Self::ALL
            .into_iter()
            .filter(|&p| {
                p == current || p == PageSize::Custom || presets.offers(PaperFamily::of(p))
            })
            .collect()
    }

    /// The smallest page offered with `presets` that `size` (width, height in mm) fits on,
    /// and the orientation it fits in: with both papers offered, those of the system's
    /// first ([PaperFamily::system]; see [Self::smallest_fitting_in]).
    pub fn smallest_fitting(size: P2, presets: PagePresets) -> Option<(PageSize, Orientation)> {
        match presets.family() {
            None => Self::smallest_fitting_in(size, PaperFamily::system()),
            Some(family) => Self::smallest_fitting_in(size, family)
                .filter(|&(p, _)| PaperFamily::of(p) == Some(family)),
        }
    }

    /// The smallest page (by area) of `family` that `size` (width, height in mm) fits on,
    /// else the smallest of the others, and the orientation it fits in: the one of its own
    /// shape when it fits in both. `None` when it is larger than all of them.
    pub fn smallest_fitting_in(size: P2, family: PaperFamily) -> Option<(PageSize, Orientation)> {
        // Room for rounding: a trim line drawn at the page's exact size fits.
        const SLACK: f32 = 0.01;
        let fits = |page: P2| size[0] <= page[0] + SLACK && size[1] <= page[1] + SLACK;
        let own = if size[0] >= size[1] {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        };
        let other = match own {
            Orientation::Landscape => Orientation::Portrait,
            Orientation::Portrait => Orientation::Landscape,
        };
        Self::ALL
            .into_iter()
            .filter_map(|p| Some((p, p.portrait_mm()?)))
            .filter_map(|(p, [w, h])| {
                let mm = |o| match o {
                    Orientation::Landscape => [h, w],
                    Orientation::Portrait => [w, h],
                };
                [own, other]
                    .into_iter()
                    .find(|&o| fits(mm(o)))
                    .map(|o| (p, o, w * h))
            })
            // The family's first, then by area.
            .min_by(|a, b| {
                let other = |p: PageSize| PaperFamily::of(p) != Some(family);
                (other(a.0), a.2).partial_cmp(&(other(b.0), b.2)).unwrap()
            })
            .map(|(p, o, _)| (p, o))
    }

    /// Width and height in portrait orientation; `None` for a custom size.
    pub fn portrait_mm(self) -> Option<P2> {
        const INCH: f32 = 25.4;
        Some(match self {
            PageSize::A5 => [148.0, 210.0],
            PageSize::A4 => [210.0, 297.0],
            PageSize::A3 => [297.0, 420.0],
            PageSize::A2 => [420.0, 594.0],
            PageSize::Letter => [8.5 * INCH, 11.0 * INCH],
            PageSize::Legal => [8.5 * INCH, 14.0 * INCH],
            PageSize::Tabloid => [11.0 * INCH, 17.0 * INCH],
            PageSize::Custom => return None,
        })
    }

    /// Name with dimensions, for the page menu. `custom` is the custom size, as for
    /// `Document::custom_page_mm`.
    pub fn label(self, custom: P2) -> String {
        match self {
            PageSize::A5 => "A5 (148 x 210 mm)".into(),
            PageSize::A4 => "A4 (210 x 297 mm)".into(),
            PageSize::A3 => "A3 (297 x 420 mm)".into(),
            PageSize::A2 => "A2 (420 x 594 mm)".into(),
            PageSize::Letter => "Letter (8.5 x 11 in)".into(),
            PageSize::Legal => "Legal (8.5 x 14 in)".into(),
            PageSize::Tabloid => "Tabloid (11 x 17 in)".into(),
            PageSize::Custom => crate::i18n::tr!(
                "PAGE_CUSTOM_SIZE",
                w = format!("{:.0}", custom[0]),
                h = format!("{:.0}", custom[1])
            ),
        }
    }
}

/// Page orientation; landscape swaps the paper's width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    #[default]
    Landscape,
    Portrait,
}

/// Placement of an image layer on the page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Center of the image on the page, in mm.
    pub center: P2,
    /// Millimeters per image pixel, along the image's x and y axes.
    pub scale: P2,
    /// Clockwise rotation in degrees.
    pub rotation_deg: f32,
    /// Mirrored left to right, in the image's own frame.
    pub flip_x: bool,
    /// Mirrored top to bottom, in the image's own frame.
    pub flip_y: bool,
    /// Corner offsets for perspective distortion, as fractions of the image's width and
    /// height in its own frame: top-left, top-right, bottom-right, bottom-left. Zero when
    /// undistorted, so moving, scaling, rotating and flipping keep the distortion.
    #[serde(default, skip_serializing_if = "is_undistorted")]
    pub distort: [P2; 4],
    /// 3D tilt around the layer's horizontal axis, in degrees: positive takes its top
    /// away from the viewer. Applied before `distort`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tilt_x_deg: f32,
    /// 3D tilt around the layer's vertical axis, in degrees: positive takes its right
    /// side away from the viewer.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tilt_y_deg: f32,
    /// How strong the depth of a tilted layer looks, 0 (none: parallel lines stay
    /// parallel) to 1 (a camera as close as the layer is large).
    #[serde(
        default = "default_perspective",
        skip_serializing_if = "is_default_perspective"
    )]
    pub perspective: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// The perspective of a new layer.
pub const DEFAULT_PERSPECTIVE: f32 = 0.5;

fn default_perspective() -> f32 {
    DEFAULT_PERSPECTIVE
}

fn is_default_perspective(v: &f32) -> bool {
    *v == DEFAULT_PERSPECTIVE
}

/// Image layers printed below this resolution, in DPI, are flagged: they may look blurry.
pub const MIN_PRINT_DPI: f32 = 150.0;

/// Under [`MIN_PRINT_DPI`]. An image sized for exactly that can come out a hair under it: it
/// isn't.
pub fn is_low_dpi(dpi: f32) -> bool {
    dpi < MIN_PRINT_DPI - 0.01
}

/// Largest 3D tilt, in degrees: beyond it a layer is seen edge on.
pub const MAX_TILT_DEG: f32 = 85.0;

/// No corner has been moved.
fn is_undistorted(d: &[P2; 4]) -> bool {
    *d == [[0.0; 2]; 4]
}

/// Corners of the unit square, in the order of `Transform::distort`.
pub const UNIT_CORNERS: [P2; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

impl Default for Transform {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            scale: [1.0, 1.0],
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            distort: [[0.0; 2]; 4],
            tilt_x_deg: 0.0,
            tilt_y_deg: 0.0,
            perspective: DEFAULT_PERSPECTIVE,
        }
    }
}

impl Transform {
    /// At least one corner has been moved.
    pub fn is_distorted(&self) -> bool {
        !is_undistorted(&self.distort) || self.is_tilted()
    }

    /// Tilted in 3D.
    pub fn is_tilted(&self) -> bool {
        self.tilt_x_deg != 0.0 || self.tilt_y_deg != 0.0
    }

    /// This placement for an image of `new` pixels put in place of one of `old`: with the same
    /// corners if it is distorted, else fitted in the same box, not stretched more than it was.
    pub fn for_image(self, old: [u32; 2], new: [u32; 2]) -> Self {
        let [x, y] = [0, 1].map(|i| old[i].max(1) as f32 / new[i].max(1) as f32);
        let [x, y] = match self.is_distorted() {
            true => [x, y],
            false => [x.min(y); 2],
        };
        Self {
            scale: [self.scale[0] * x, self.scale[1] * y],
            ..self
        }
    }

    /// The corners of an image of `size_px` tilted in 3D, in unit-square coordinates:
    /// the plane turned around its center, then seen through a camera in front of it
    /// (`perspective`). The center stays where it is.
    pub fn tilted_corners(&self, size_px: [u32; 2]) -> [P2; 4] {
        if !self.is_tilted() {
            return UNIT_CORNERS;
        }
        // In mm, centered: the tilt depends on the layer's proportions.
        let w = (size_px[0].max(1) as f32 * self.scale[0]).abs().max(1e-6);
        let h = (size_px[1].max(1) as f32 * self.scale[1]).abs().max(1e-6);
        let lim = MAX_TILT_DEG.to_radians();
        let (a, b) = (
            self.tilt_x_deg.to_radians().clamp(-lim, lim),
            self.tilt_y_deg.to_radians().clamp(-lim, lim),
        );
        let p = self.perspective.clamp(0.0, 1.0);
        let camera = w.max(h) / p.max(1e-6);
        UNIT_CORNERS.map(|[u, v]| {
            let (x, y) = ((u - 0.5) * w, (v - 0.5) * h);
            // Top away (y up is negative), then right side away.
            let (y1, z1) = (y * a.cos(), -y * a.sin());
            let (x2, z2) = (x * b.cos() - z1 * b.sin(), x * b.sin() + z1 * b.cos());
            let k = if p > 0.0 { camera / (camera + z2) } else { 1.0 };
            [x2 * k / w + 0.5, y1 * k / h + 0.5]
        })
    }

    /// The corners of an image of `size_px`, tilted then distorted, in unit-square
    /// coordinates.
    pub fn unit_quad(&self, size_px: [u32; 2]) -> [P2; 4] {
        let base = self.tilted_corners(size_px);
        std::array::from_fn(|i| {
            [
                base[i][0] + self.distort[i][0],
                base[i][1] + self.distort[i][1],
            ]
        })
    }

    /// Maps image pixel coordinates to page millimeters, including the distortion.
    pub fn to_homography(self, size_px: [u32; 2]) -> Homography {
        let affine = self.to_affine(size_px);
        if !self.is_distorted() {
            return affine.into();
        }
        let (w, h) = (size_px[0].max(1) as f32, size_px[1].max(1) as f32);
        Homography::from(Affine::scale(1.0 / w, 1.0 / h))
            .then(Homography::unit_square_to(self.unit_quad(size_px)))
            .then_affine(Affine::scale(w, h).then(affine))
    }

    /// Maps image pixel coordinates (0..w, 0..h) to page millimeters.
    pub fn to_affine(self, size_px: [u32; 2]) -> Affine {
        let (w, h) = (size_px[0] as f32, size_px[1] as f32);
        let fx = if self.flip_x { -1.0 } else { 1.0 };
        let fy = if self.flip_y { -1.0 } else { 1.0 };
        Affine::translate(-w / 2.0, -h / 2.0)
            .then(Affine::scale(self.scale[0] * fx, self.scale[1] * fy))
            .then(Affine::rotate(self.rotation_deg.to_radians()))
            .then(Affine::translate(self.center[0], self.center[1]))
    }
}

/// An image, a text or a shape placed on the page: a leaf of the layer tree.
#[derive(Clone, Serialize, Deserialize)]
pub struct Layer {
    /// Unique in the project, shared with groups; never reused.
    pub id: u64,
    /// Shown in the layer list.
    pub name: String,
    /// Image file. Saved relative to the project file when it's in the same folder.
    pub source: PathBuf,
    /// Pixel size of the source image, kept so a missing file still has a footprint.
    pub size_px: [u32; 2],
    /// Drawn and exported.
    pub visible: bool,
    /// Can't be picked or moved on the canvas.
    pub locked: bool,
    /// 0 (transparent) to 1 (opaque).
    pub opacity: f32,
    /// Clipped to the layer below (see `Node::clip`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub clip: bool,
    /// How it mixes with what lies below.
    #[serde(default, skip_serializing_if = "BlendMode::is_normal")]
    pub blend: BlendMode,
    /// Placement on the page.
    pub transform: Transform,
    /// Effects applied to the image, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    /// Fields linked to formulas of the project's variables (see `variables`), saved as
    /// `bindings` and `corner_bindings` (see `variables::saved_bindings`).
    #[serde(flatten, with = "crate::document::variables::saved_bindings")]
    pub bindings: crate::document::variables::Bindings,
    /// Colors linked to saved colors, by name (see `colors`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub color_links: crate::document::colors::Links,
    /// Makes this a text layer: its pixels are drawn from this text, and `source` and
    /// `data` are its font file (see `text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Box<Text>>,
    /// Where the drawing of a text layer stands.
    #[serde(skip)]
    pub text_state: TextState,
    /// Makes this a shape layer: its pixels are drawn from this shape, and it has no
    /// `source` (see `shape`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Box<Shape>>,
    /// Where the drawing of a shape layer stands.
    #[serde(skip)]
    pub shape_state: ShapeState,
    /// In the template editor: the template element this shape is (the outline, a single
    /// shape at the top of the list; holes are groups, see `Group::element`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<crate::template::ElementTag>,
    /// A template's reference whose photo, taken at an angle, is corrected (see
    /// `template::perspective`): `data` is then the corrected image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perspective: Option<crate::template::perspective::Perspective>,

    /// The image file's original bytes, saved into project archives as they are.
    #[serde(skip)]
    pub data: Option<Arc<Vec<u8>>>,
    /// The photo `perspective` corrects, as loaded.
    #[serde(skip)]
    pub photo: Option<Arc<Vec<u8>>>,
    /// Full-resolution pixels, premultiplied, used for export.
    #[serde(skip)]
    pub pixmap: Option<Arc<tiny_skia::Pixmap>>,
    /// Smaller premultiplied copy, used to preview semi-transparent groups.
    #[serde(skip)]
    pub preview: Option<Arc<tiny_skia::Pixmap>>,
    /// Copy uploaded to the GPU for the canvas, at most 4096 px.
    #[serde(skip)]
    pub texture: Option<egui::TextureHandle>,
    /// The image file couldn't be loaded; for text, the font wasn't found.
    #[serde(skip)]
    pub broken: bool,
    /// A template's reference read from a PDF whose page draws an image (a scan): shapes
    /// can be detected on it (see `template::detect::can_detect`).
    #[serde(skip)]
    pub pdf_image: bool,
    /// The image with its effects applied, for the screen. Kept up to date by
    /// `EffectCache`; not kept in undo snapshots.
    #[serde(skip)]
    pub fx: Option<Processed>,
    /// A text or shape layer drawn in two parts while its effects leave its stroke out
    /// (see `effects::leaves_strokes`); `pixmap` still has both.
    #[serde(skip)]
    pub parts: Option<Arc<DrawnParts>>,
}

/// A drawn layer's pixels in two parts, each the size of its `pixmap`, premultiplied:
/// its stroke (a shape's) or outline (a text's), and the rest.
pub struct DrawnParts {
    pub rest: Arc<tiny_skia::Pixmap>,
    pub stroke: Arc<tiny_skia::Pixmap>,
    /// The stroke goes behind the rest (a text's outline), not over it.
    pub behind: bool,
}

impl Layer {
    /// The length on the page, in mm, of one pixel of its effects, which their sizes are
    /// counted in (see `render::effects::Role::Size`): a fraction of the font size for a
    /// text (see `text::EM`), a fixed fraction of a mm for a shape (see
    /// `shape::UNITS_PER_MM`), an image pixel for an image.
    pub fn effect_px_mm(&self) -> f32 {
        if self.text.is_some() {
            self.transform.scale[1].abs()
        } else if self.shape.is_some() {
            1.0 / shape::UNITS_PER_MM
        } else {
            (self.transform.scale[0].abs() + self.transform.scale[1].abs()) / 2.0
        }
    }

    /// Its effects' settings, then its fill generator's (a shape's), which hold parameters
    /// and color links alike.
    pub fn param_sets(&self) -> impl Iterator<Item = &EffectInstance> {
        let generator = self.shape.as_ref().and_then(|s| s.fill_generator.as_ref());
        self.effects.iter().chain(generator)
    }

    pub fn param_sets_mut(&mut self) -> impl Iterator<Item = &mut EffectInstance> {
        let generator = self.shape.as_mut().and_then(|s| s.fill_generator.as_mut());
        self.effects.iter_mut().chain(generator)
    }

    /// A visible, unlocked layer; its image is loaded separately.
    pub fn new(id: u64, name: String, source: PathBuf) -> Self {
        Self {
            id,
            name,
            source,
            size_px: [1, 1],
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: BlendMode::Normal,
            transform: Transform::default(),
            effects: Vec::new(),
            bindings: Default::default(),
            color_links: Default::default(),
            text: None,
            text_state: TextState::default(),
            shape: None,
            shape_state: ShapeState::default(),
            element: None,
            perspective: None,
            data: None,
            photo: None,
            pixmap: None,
            preview: None,
            texture: None,
            broken: false,
            pdf_image: false,
            fx: None,
            parts: None,
        }
    }

    /// Its pattern fills: a shape's fill, a text's letters.
    pub fn patterns_mut(&mut self) -> impl Iterator<Item = &mut crate::document::pattern::Pattern> {
        let shape = self.shape.as_mut().and_then(|s| s.fill_pattern.as_mut());
        let text = self.text.as_mut().and_then(|t| t.pattern.as_mut());
        shape.into_iter().chain(text)
    }

    /// Texture to draw on the canvas: with the effects applied once they are computed.
    pub fn shown_texture(&self) -> Option<&egui::TextureHandle> {
        match &self.fx {
            Some(fx) => Some(&fx.texture),
            None => self.texture.as_ref(),
        }
    }

    /// Area covered by `shown_texture` and `shown_preview`, in source pixels (left, top,
    /// right, bottom): the image, plus any margin its effects draw into.
    pub fn shown_rect(&self) -> [f32; 4] {
        let [w, h] = self.size_px.map(|v| v as f32);
        match &self.fx {
            Some(fx) => [-fx.pad[0], -fx.pad[1], w + fx.pad[2], h + fx.pad[3]],
            None => [0.0, 0.0, w, h],
        }
    }

    /// Part of `shown_texture` holding the image itself, in texture coordinates (min x,
    /// min y, max x, max y).
    pub fn image_uv(&self) -> [f32; 4] {
        let [x0, y0, x1, y1] = self.shown_rect();
        let [w, h] = self.size_px.map(|v| v as f32);
        let (sw, sh) = ((x1 - x0).max(1e-6), (y1 - y0).max(1e-6));
        [-x0 / sw, -y0 / sh, (w - x0) / sw, (h - y0) / sh]
    }

    /// Small pixmap for on-screen compositing, with the effects applied like
    /// `shown_texture`.
    pub fn shown_preview(&self) -> Option<&Arc<tiny_skia::Pixmap>> {
        match &self.fx {
            Some(fx) => Some(&fx.preview),
            None => self.preview.as_ref(),
        }
    }

    /// Image pixels to page mm, without the perspective distortion.
    pub fn affine(&self) -> Affine {
        self.transform.to_affine(self.size_px)
    }

    /// Its gradients: a text's letters', a shape's fill's and stroke's.
    pub fn gradients(&self) -> Vec<&crate::document::gradient::Gradient> {
        let text = self.text.as_deref().and_then(|t| t.gradient.as_ref());
        let shape = self.shape.as_deref();
        let fill = shape.and_then(|s| s.fill_gradient.as_ref());
        let stroke = shape.and_then(|s| s.stroke_gradient.as_ref());
        [text, fill, stroke].into_iter().flatten().collect()
    }

    /// [`Layer::gradients`], to change them.
    pub fn gradients_mut(&mut self) -> Vec<&mut crate::document::gradient::Gradient> {
        let text = self.text.as_deref_mut().and_then(|t| t.gradient.as_mut());
        let (fill, stroke) = match self.shape.as_deref_mut() {
            Some(s) => (s.fill_gradient.as_mut(), s.stroke_gradient.as_mut()),
            None => (None, None),
        };
        [text, fill, stroke].into_iter().flatten().collect()
    }

    /// Its pixels are drawn by the app, from a text or a shape, rather than read from
    /// an image file.
    pub fn is_drawn(&self) -> bool {
        self.text.is_some() || self.shape.is_some()
    }

    /// Image pixels to page mm, including the perspective distortion.
    pub fn homography(&self) -> Homography {
        self.transform.to_homography(self.size_px)
    }

    /// Corners in page mm: top-left, top-right, bottom-right, bottom-left.
    pub fn corners(&self) -> [P2; 4] {
        let m = self.affine();
        let (w, h) = (self.size_px[0] as f32, self.size_px[1] as f32);
        self.transform
            .unit_quad(self.size_px)
            .map(|q| m.apply([q[0] * w, q[1] * h]))
    }

    /// Page mm to unit-square coordinates of the undistorted image frame.
    pub fn page_to_unit(&self, p: P2) -> Option<P2> {
        let q = self.affine().inverse()?.apply(p);
        let (w, h) = (self.size_px[0].max(1) as f32, self.size_px[1].max(1) as f32);
        Some([q[0] / w, q[1] / h])
    }

    /// True if the page-mm point lies inside the layer's image.
    pub fn contains(&self, p: P2) -> bool {
        let Some(inv) = self.homography().inverse() else {
            return false;
        };
        let q = inv.apply(p);
        q[0] >= 0.0
            && q[1] >= 0.0
            && q[0] <= self.size_px[0] as f32
            && q[1] <= self.size_px[1] as f32
    }

    /// Print resolution of an image layer, in DPI: its pixels over its printed size,
    /// along its most stretched edge, so a distorted layer counts where it is thinnest.
    /// `None` for text and shapes, which are drawn at the export resolution.
    pub fn print_dpi(&self) -> Option<f32> {
        if self.is_drawn() || self.size_px.contains(&0) {
            return None;
        }
        let [tl, tr, br, bl] = self.corners();
        let len = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) / 25.4;
        let [w, h] = self.size_px.map(|v| v as f32);
        [
            w / len(tl, tr),
            w / len(bl, br),
            h / len(tl, bl),
            h / len(tr, br),
        ]
        .into_iter()
        .filter(|d| d.is_finite())
        .reduce(f32::min)
    }

    /// [`Self::print_dpi`] when it is low (see [`is_low_dpi`]), which is flagged.
    pub fn low_dpi(&self) -> Option<f32> {
        self.print_dpi().filter(|&dpi| is_low_dpi(dpi))
    }

    /// Size on the page in mm (unrotated width and height).
    pub fn size_mm(&self) -> P2 {
        [
            self.size_px[0] as f32 * self.transform.scale[0],
            self.size_px[1] as f32 * self.transform.scale[1],
        ]
    }

    /// Scale uniformly so the image covers (`cover = true`) or fits inside an area.
    pub fn fit_to(&mut self, center: P2, size: P2, cover: bool) {
        let (w, h) = (self.size_px[0].max(1) as f32, self.size_px[1].max(1) as f32);
        let (sx, sy) = (size[0] / w, size[1] / h);
        let s = if cover { sx.max(sy) } else { sx.min(sy) };
        self.transform.center = center;
        self.transform.scale = [s, s];
        self.transform.rotation_deg = 0.0;
    }
}

/// Serde default for flags that are true unless saved otherwise.
fn yes() -> bool {
    true
}

/// How a layer's colors mix with those below it, as in image editors (and PDF and CSS,
/// which have the same modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// In the order image editors list them: normal, darkening, lightening, contrast,
    /// comparing, then the color components.
    pub const ALL: [BlendMode; 16] = [
        BlendMode::Normal,
        BlendMode::Darken,
        BlendMode::Multiply,
        BlendMode::ColorBurn,
        BlendMode::Lighten,
        BlendMode::Screen,
        BlendMode::ColorDodge,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];

    pub fn is_normal(&self) -> bool {
        *self == BlendMode::Normal
    }

    /// Its name in the interface.
    pub fn name_key(self) -> &'static str {
        use crate::i18n::tr_noop;
        match self {
            BlendMode::Normal => tr_noop!("BLEND_NORMAL"),
            BlendMode::Multiply => tr_noop!("BLEND_MULTIPLY"),
            BlendMode::Screen => tr_noop!("BLEND_SCREEN"),
            BlendMode::Overlay => tr_noop!("BLEND_OVERLAY"),
            BlendMode::Darken => tr_noop!("BLEND_DARKEN"),
            BlendMode::Lighten => tr_noop!("BLEND_LIGHTEN"),
            BlendMode::ColorDodge => tr_noop!("BLEND_COLOR_DODGE"),
            BlendMode::ColorBurn => tr_noop!("BLEND_COLOR_BURN"),
            BlendMode::HardLight => tr_noop!("BLEND_HARD_LIGHT"),
            BlendMode::SoftLight => tr_noop!("BLEND_SOFT_LIGHT"),
            BlendMode::Difference => tr_noop!("BLEND_DIFFERENCE"),
            BlendMode::Exclusion => tr_noop!("BLEND_EXCLUSION"),
            BlendMode::Hue => tr_noop!("BLEND_HUE"),
            BlendMode::Saturation => tr_noop!("BLEND_SATURATION"),
            BlendMode::Color => tr_noop!("BLEND_COLOR"),
            BlendMode::Luminosity => tr_noop!("BLEND_LUMINOSITY"),
        }
    }

    /// The same mode for tiny-skia, which draws the pixels.
    pub fn skia(self) -> tiny_skia::BlendMode {
        use tiny_skia::BlendMode as B;
        match self {
            BlendMode::Normal => B::SourceOver,
            BlendMode::Multiply => B::Multiply,
            BlendMode::Screen => B::Screen,
            BlendMode::Overlay => B::Overlay,
            BlendMode::Darken => B::Darken,
            BlendMode::Lighten => B::Lighten,
            BlendMode::ColorDodge => B::ColorDodge,
            BlendMode::ColorBurn => B::ColorBurn,
            BlendMode::HardLight => B::HardLight,
            BlendMode::SoftLight => B::SoftLight,
            BlendMode::Difference => B::Difference,
            BlendMode::Exclusion => B::Exclusion,
            BlendMode::Hue => B::Hue,
            BlendMode::Saturation => B::Saturation,
            BlendMode::Color => B::Color,
            BlendMode::Luminosity => B::Luminosity,
        }
    }

    /// Its name in CSS (SVG's `mix-blend-mode`), which PDF's are spelled after.
    pub fn css(self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Overlay => "overlay",
            BlendMode::Darken => "darken",
            BlendMode::Lighten => "lighten",
            BlendMode::ColorDodge => "color-dodge",
            BlendMode::ColorBurn => "color-burn",
            BlendMode::HardLight => "hard-light",
            BlendMode::SoftLight => "soft-light",
            BlendMode::Difference => "difference",
            BlendMode::Exclusion => "exclusion",
            BlendMode::Hue => "hue",
            BlendMode::Saturation => "saturation",
            BlendMode::Color => "color",
            BlendMode::Luminosity => "luminosity",
        }
    }
}

/// Leaves flags that are off out of the saved file.
fn is_false(b: &bool) -> bool {
    !*b
}

/// A folder of layers. Its opacity applies to the group as a whole: the children are
/// composited together first, then blended onto what lies below.
#[derive(Clone, Serialize, Deserialize)]
pub struct Group {
    /// Unique in the project, shared with layers.
    pub id: u64,
    /// Shown in the layer list.
    pub name: String,
    /// Hides all its children when off.
    pub visible: bool,
    /// Locks all its children.
    #[serde(default)]
    pub locked: bool,
    /// Applied to the group as a whole, 0 to 1.
    pub opacity: f32,
    /// Clipped to the layer below (see `Node::clip`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub clip: bool,
    /// How the group, composited on its own, mixes with what lies below. Normal lets
    /// its children mix with what lies below the group themselves.
    #[serde(default, skip_serializing_if = "BlendMode::is_normal")]
    pub blend: BlendMode,
    /// Children shown in the layer list.
    #[serde(default = "yes")]
    pub expanded: bool,
    /// Bottom of the stack first.
    pub children: Vec<Node>,
    /// In the template editor: the template element this group is, its shapes the
    /// element's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<crate::template::ElementTag>,
}

/// An entry in the layer stack. Untagged so that projects written before groups existed
/// (a plain list of layers) still load: only groups have `children`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Node {
    Group(Group),
    Layer(Box<Layer>),
}

impl Node {
    /// Id of the layer or group.
    pub fn id(&self) -> u64 {
        match self {
            Node::Group(g) => g.id,
            Node::Layer(l) => l.id,
        }
    }

    /// Its own visibility flag, ignoring parent groups.
    pub fn visible(&self) -> bool {
        match self {
            Node::Group(g) => g.visible,
            Node::Layer(l) => l.visible,
        }
    }

    /// Its own lock flag, ignoring parent groups.
    pub fn locked(&self) -> bool {
        match self {
            Node::Group(g) => g.locked,
            Node::Layer(l) => l.locked,
        }
    }

    /// Clipped to the layer below: drawn only where the nearest node under it in the
    /// same list that is not clipped itself, its base, shows. Several clipped nodes can
    /// share a base; at the bottom of a list, with no base, the flag does nothing.
    pub fn clip(&self) -> bool {
        match self {
            Node::Group(g) => g.clip,
            Node::Layer(l) => l.clip,
        }
    }

    /// Itself or something in it, shown, mixes with what lies below in a mode other
    /// than normal.
    pub fn has_blend(&self) -> bool {
        match self {
            Node::Group(g) => {
                g.visible && (!g.blend.is_normal() || g.children.iter().any(Node::has_blend))
            }
            Node::Layer(l) => l.visible && !l.blend.is_normal(),
        }
    }

    /// The `clip` flag, to change it.
    pub fn clip_mut(&mut self) -> &mut bool {
        match self {
            Node::Group(g) => &mut g.clip,
            Node::Layer(l) => &mut l.clip,
        }
    }

    /// The template element it is, in the template editor: an element group's, or the
    /// outline shape's.
    pub fn element(&self) -> Option<crate::template::ElementTag> {
        match self {
            Node::Group(g) => g.element,
            Node::Layer(l) => l.element,
        }
    }

    /// The group, if this node is one.
    pub fn as_group(&self) -> Option<&Group> {
        match self {
            Node::Group(g) => Some(g),
            Node::Layer(_) => None,
        }
    }

    /// The group, if this node is one.
    pub fn as_group_mut(&mut self) -> Option<&mut Group> {
        match self {
            Node::Group(g) => Some(g),
            Node::Layer(_) => None,
        }
    }

    /// The image layer, if this node is one.
    pub fn as_layer(&self) -> Option<&Layer> {
        match self {
            Node::Layer(l) => Some(l),
            Node::Group(_) => None,
        }
    }

    /// The image layer, if this node is one.
    pub fn as_layer_mut(&mut self) -> Option<&mut Layer> {
        match self {
            Node::Layer(l) => Some(l),
            Node::Group(_) => None,
        }
    }

    /// Image layers in this node and below, bottom of the stack first, to change them.
    pub fn for_each_layer_mut(&mut self, f: &mut dyn FnMut(&mut Layer)) {
        match self {
            Node::Layer(l) => f(l),
            Node::Group(g) => g.children.iter_mut().for_each(|c| c.for_each_layer_mut(f)),
        }
    }

    /// Calls `f` on every node in this subtree, this one first.
    pub fn for_each_node_mut(&mut self, f: &mut dyn FnMut(&mut Node)) {
        f(self);
        if let Node::Group(g) = self {
            g.children.iter_mut().for_each(|c| c.for_each_node_mut(f));
        }
    }
}

/// An image layer as seen through its parent groups.
pub struct Leaf<'a> {
    /// The image layer itself.
    pub layer: &'a Layer,
    /// Index path from the root list down to the layer.
    pub path: Vec<usize>,
    /// The layer and all its parent groups are visible.
    pub visible: bool,
    /// The layer or one of its parent groups is locked.
    pub locked: bool,
}

/// The project's own copy of its template. Its version and fingerprint are saved in the
/// project's JSON; its files in a project archive, beside it (see `project`), and only
/// kept in memory here.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TemplateCopy {
    /// The version `template.json` gives, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Of its files (see `TemplateFiles::fingerprint`): tells it from another version.
    pub fingerprint: String,
    /// The fingerprint its files had when the project took it: they were changed in the
    /// project since if `fingerprint` differs. Unknown in a project saved before it was
    /// recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_fingerprint: Option<String>,
    /// The template of a repository it is a version of, if it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryTemplate>,
    /// The fingerprints of the other versions the user chose not to use ("Keep project's"):
    /// they are not offered again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_fingerprints: Vec<String>,
    /// Its files; empty for a project saved before projects kept their template.
    #[serde(skip)]
    pub files: crate::template::TemplateFiles,
}

/// A template of a template repository, whatever its version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryTemplate {
    /// The address of the repository's index. A project can come from anyone: nothing is
    /// downloaded from it unless the user lists that repository.
    pub url: String,
    /// The template's id there.
    pub id: String,
}

impl TemplateCopy {
    /// A copy of an installed template.
    pub fn of(entry: &crate::template::TemplateEntry) -> Result<Self, String> {
        let files = crate::template::TemplateFiles::read(entry)?;
        let fingerprint = files.fingerprint();
        Ok(Self {
            version: entry.version.clone(),
            taken_fingerprint: Some(fingerprint.clone()),
            fingerprint,
            repository: crate::template::archive::repository_id(entry)
                .map(|(url, id)| RepositoryTemplate { url, id }),
            refused_fingerprints: Vec::new(),
            files,
        })
    }

    /// A copy of a template downloaded from a repository, which isn't installed.
    pub fn of_download(imported: &crate::template::archive::Imported) -> Result<Self, String> {
        // Read as an installed one is: only the files a project keeps.
        let folder = imported.files.unpack(&imported.id)?;
        let entry = crate::template::read_entry(&folder)
            .ok_or_else(|| tr!("TEMPLATE_NOT_FOUND", id = imported.id))?;
        Ok(Self {
            repository: (imported.copied_from.clone())
                .map(|(url, id)| RepositoryTemplate { url, id }),
            ..Self::of(&entry)?
        })
    }

    /// This copy once changed in the project: `entry`, as edited from it. It stays the version
    /// of the same template of the same repository.
    pub fn changed_to(&self, entry: &crate::template::TemplateEntry) -> Result<Self, String> {
        let files = crate::template::TemplateFiles::read(entry)?;
        Ok(Self {
            version: entry.version.clone(),
            // Not recorded by an older version of the app: unchanged until now.
            taken_fingerprint: (self.taken_fingerprint.clone())
                .or_else(|| Some(self.fingerprint.clone())),
            fingerprint: files.fingerprint(),
            repository: self.repository.clone(),
            refused_fingerprints: self.refused_fingerprints.clone(),
            files,
        })
    }

    /// Another version, of this fingerprint, isn't to be offered again.
    pub fn refuse(&mut self, fingerprint: String) {
        if !self.refused_fingerprints.contains(&fingerprint) {
            self.refused_fingerprints.push(fingerprint);
        }
    }

    /// Whether the version of this fingerprint is no news: the one it is, the one it was
    /// before the project changed it, or one refused.
    pub fn knows(&self, fingerprint: &String) -> bool {
        self.fingerprint == *fingerprint
            || self.taken_fingerprint.as_ref() == Some(fingerprint)
            || self.refused_fingerprints.contains(fingerprint)
    }

    /// Whether its files were changed in the project since it took them.
    pub fn is_modified(&self) -> bool {
        (self.taken_fingerprint.as_ref()).is_some_and(|taken| *taken != self.fingerprint)
    }

    /// Checks that a project can use it as its template `id`: its files can be written out
    /// and read. Otherwise, why not.
    pub fn check(&self, id: &str) -> Result<(), String> {
        let folder = self.files.unpack(id)?;
        let entry = crate::template::read_entry(&folder)
            .ok_or_else(|| tr!("TEMPLATE_NOT_FOUND", id = id))?;
        crate::template::load(&entry).map(|_| ())
    }
}

/// A guide line across the page, which layers snap to (see `ui::canvas`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    /// A vertical line at x = `at`, or a horizontal one at y = `at`.
    pub vertical: bool,
    /// Its distance from the page's left or top edge, in mm.
    pub at: f32,
}

/// A project: page setup, template choice and the layer tree. Saved as JSON.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    /// Paper size.
    pub page: PageSize,
    /// Width and height in mm of a `PageSize::Custom` page, in portrait orientation.
    pub custom_page_mm: P2,
    /// Portrait or landscape.
    pub orientation: Orientation,
    /// Name of the template folder, e.g. "cosmox - T16".
    pub template: Option<String>,
    /// The template as the project was made with it, kept with the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_copy: Option<TemplateCopy>,
    /// Only in the template editor's document: the template's settings, kept here so
    /// that Undo covers them (see `template::edit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_template: Option<Box<crate::template::edit::EditedTemplate>>,
    /// Page color (RGB), printed under the layers.
    pub background: [u8; 3],
    /// Name of the color variable the background is linked to (see `colors`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_link: Option<String>,
    /// Fills the page instead of `background`, when set; its stops' opacity is left out,
    /// the page being opaque.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_gradient: Option<crate::document::gradient::Gradient>,
    /// Fills the page over `background`, instead of `background_gradient`, when set; in
    /// page mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_pattern: Option<crate::document::pattern::Pattern>,
    /// Layers and groups, bottom of the stack first.
    pub layers: Vec<Node>,
    /// Saved colors of the first projects that had them, made color variables once
    /// read (see `colors::migrate_palette`); never saved.
    #[serde(default, rename = "palette", skip_serializing)]
    pub old_palette: Vec<crate::document::colors::OldSwatch>,
    /// Named lengths, angles, sizes, numbers and colors that layer fields can be linked
    /// to (see `variables`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<crate::document::variables::Variable>,
    /// The variables of the project's template (its `template.json`), which layer fields
    /// can be linked to as well; read-only, taken from the template each time it is
    /// loaded, never saved with the project.
    #[serde(skip)]
    pub template_variables: Vec<crate::document::variables::Variable>,
    /// The centers of the template's shapes that have an id, on the page (mm), which
    /// layer positions can be linked to (see `variables::point_names`); set by the app
    /// each frame, never saved.
    #[serde(skip)]
    pub template_points: Vec<(String, P2)>,
    /// Guide lines dragged out of the canvas' rulers, for lining things up; not printed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    /// The template's optional holes groups turned on (true) or off, by their group's id
    /// in its SVG; one not listed is as the template sets it (see `element_on`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub template_options: BTreeMap<String, bool>,
    /// The template's holes turned off in the Template panel, one by one or by group (see
    /// `hole_on`). The template itself doesn't change.
    #[serde(default, skip_serializing_if = "holes_off::HolesOff::is_empty")]
    pub holes_off: holes_off::HolesOff,
    /// Next id for a new layer or group.
    pub next_id: u64,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            page: PageSize::A4,
            custom_page_mm: [210.0, 297.0],
            orientation: Orientation::Landscape,
            template: None,
            template_copy: None,
            edited_template: None,
            background: [255, 255, 255],
            background_link: None,
            background_gradient: None,
            background_pattern: None,
            layers: Vec::new(),
            old_palette: Vec::new(),
            variables: Vec::new(),
            template_variables: Vec::new(),
            template_points: Vec::new(),
            guides: Vec::new(),
            template_options: BTreeMap::new(),
            holes_off: Default::default(),
            next_id: 1,
        }
    }
}

impl Document {
    /// Whether the template's element `e` is in the project: always, unless it is an
    /// optional holes group turned off (by default, or in the Template panel).
    pub fn element_on(&self, e: &crate::template::TemplateElement) -> bool {
        match (&e.id, e.optional) {
            (Some(id), true) => {
                (self.template_options.get(id).copied()).unwrap_or(e.on_by_default())
            }
            _ => true,
        }
    }

    /// Whether the holes of the template's element `e` are in the project, but those
    /// turned off one by one (see `hole_on`). The trim line always is.
    pub fn holes_on(&self, e: &crate::template::TemplateElement) -> bool {
        self.element_on(e) && !self.holes_off.leaves_out(e, || e.group_key())
    }

    /// Whether the shape `i` of the template's element `e` (in the order of its
    /// `polylines`) is in the project.
    pub fn hole_on(&self, e: &crate::template::TemplateElement, i: usize) -> bool {
        self.element_on(e) && !self.holes_off.leaves_out_hole(e, i)
    }

    /// Whether the shape of the template's element `e` that has this id is in the project.
    pub fn point_on(&self, e: &crate::template::TemplateElement, id: &str) -> bool {
        let key = || crate::template::TemplateElement::id_key(id);
        self.holes_on(e) && !self.holes_off.leaves_out(e, key)
    }

    /// Every variable formulas can use: the project's, then its template's (those a
    /// project variable doesn't already name).
    pub fn all_variables(&self) -> Vec<crate::document::variables::Variable> {
        let mut vars = self.variables.clone();
        vars.extend(
            self.template_variables
                .iter()
                .filter(|t| self.variables.iter().all(|v| v.name != t.name))
                .cloned(),
        );
        // The template's points, as lengths: an x and a y each.
        for (id, p) in &self.template_points {
            for (name, v) in crate::document::variables::point_names(id)
                .into_iter()
                .zip(*p)
            {
                if vars.iter().all(|w| w.name != name) {
                    vars.push(crate::document::variables::Variable {
                        formula: None,
                        name,
                        value: crate::document::variables::Value::Length(v),
                    });
                }
            }
        }
        vars
    }

    /// Page width and height in mm, orientation applied.
    pub fn page_mm(&self) -> P2 {
        let [w, h] = self.page.portrait_mm().unwrap_or(self.custom_page_mm);
        match self.orientation {
            Orientation::Portrait => [w, h],
            Orientation::Landscape => [h, w],
        }
    }

    /// Center of the page in mm.
    pub fn page_center(&self) -> P2 {
        let [w, h] = self.page_mm();
        [w / 2.0, h / 2.0]
    }

    /// A fresh id for a new layer or group.
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Index path from the root list down to the node with `id`.
    pub fn path_of(&self, id: u64) -> Option<Vec<usize>> {
        fn find(nodes: &[Node], id: u64, path: &mut Vec<usize>) -> bool {
            for (i, n) in nodes.iter().enumerate() {
                path.push(i);
                if n.id() == id {
                    return true;
                }
                if let Node::Group(g) = n
                    && find(&g.children, id, path)
                {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        find(&self.layers, id, &mut path).then_some(path)
    }

    /// The node at an index path.
    pub fn node_at(&self, path: &[usize]) -> Option<&Node> {
        let (&first, rest) = path.split_first()?;
        rest.iter().try_fold(self.layers.get(first)?, |n, &i| {
            n.as_group()?.children.get(i)
        })
    }

    /// Mutable version of `node_at`.
    pub fn node_at_mut(&mut self, path: &[usize]) -> Option<&mut Node> {
        let (&first, rest) = path.split_first()?;
        rest.iter().try_fold(self.layers.get_mut(first)?, |n, &i| {
            n.as_group_mut()?.children.get_mut(i)
        })
    }

    /// The list holding the children of the group at `parent`, or the root list.
    pub fn list_mut(&mut self, parent: &[usize]) -> Option<&mut Vec<Node>> {
        if parent.is_empty() {
            Some(&mut self.layers)
        } else {
            Some(&mut self.node_at_mut(parent)?.as_group_mut()?.children)
        }
    }

    /// Read-only version of `list_mut`.
    pub fn list(&self, parent: &[usize]) -> Option<&Vec<Node>> {
        if parent.is_empty() {
            Some(&self.layers)
        } else {
            Some(&self.node_at(parent)?.as_group()?.children)
        }
    }

    /// The node with `id`, anywhere in the tree.
    pub fn node(&self, id: u64) -> Option<&Node> {
        self.node_at(&self.path_of(id)?)
    }

    /// Mutable version of `node`.
    pub fn node_mut(&mut self, id: u64) -> Option<&mut Node> {
        let path = self.path_of(id)?;
        self.node_at_mut(&path)
    }

    /// The image layer with `id`; `None` for groups.
    pub fn layer(&self, id: u64) -> Option<&Layer> {
        self.node(id)?.as_layer()
    }

    /// Mutable version of `layer`.
    pub fn layer_mut(&mut self, id: u64) -> Option<&mut Layer> {
        self.node_mut(id)?.as_layer_mut()
    }

    /// Removes a node and returns it with the path it had.
    pub fn remove(&mut self, id: u64) -> Option<(Vec<usize>, Node)> {
        let path = self.path_of(id)?;
        let (&i, parent) = path.split_last()?;
        let node = self.list_mut(parent)?.remove(i);
        Some((path, node))
    }

    /// Inserts a node so that it ends up at `path` (parent path + index, clamped).
    pub fn insert(&mut self, path: &[usize], node: Node) {
        let (&i, parent) = path.split_last().expect("non-empty path");
        let list = self.list_mut(parent).expect("parent is a group");
        list.insert(i.min(list.len()), node);
    }

    /// True if `id` is `ancestor` or lies inside it.
    pub fn is_within(&self, id: u64, ancestor: u64) -> bool {
        match (self.path_of(id), self.path_of(ancestor)) {
            (Some(p), Some(a)) => p.starts_with(&a),
            _ => false,
        }
    }

    /// The node is visible and so are all its parent groups.
    pub fn effectively_visible(&self, id: u64) -> bool {
        self.ancestry(id)
            .is_some_and(|nodes| nodes.iter().all(|n| n.visible()))
    }

    /// The node or one of its parent groups is locked.
    pub fn effectively_locked(&self, id: u64) -> bool {
        self.ancestry(id)
            .is_none_or(|nodes| nodes.iter().any(|n| n.locked()))
    }

    /// The node and its parent groups, outermost first.
    fn ancestry(&self, id: u64) -> Option<Vec<&Node>> {
        let path = self.path_of(id)?;
        (1..=path.len()).map(|k| self.node_at(&path[..k])).collect()
    }

    /// Every image layer in paint order (bottom first), with its inherited state.
    pub fn leaves(&self) -> Vec<Leaf<'_>> {
        fn walk<'a>(
            nodes: &'a [Node],
            path: &mut Vec<usize>,
            visible: bool,
            locked: bool,
            out: &mut Vec<Leaf<'a>>,
        ) {
            for (i, n) in nodes.iter().enumerate() {
                path.push(i);
                match n {
                    Node::Layer(l) => out.push(Leaf {
                        layer: l,
                        path: path.clone(),
                        visible: visible && l.visible,
                        locked: locked || l.locked,
                    }),
                    Node::Group(g) => walk(
                        &g.children,
                        path,
                        visible && g.visible,
                        locked || g.locked,
                        out,
                    ),
                }
                path.pop();
            }
        }
        let mut out = Vec::new();
        walk(&self.layers, &mut Vec::new(), true, false, &mut out);
        out
    }

    /// Calls `f` on every image layer in the project.
    pub fn for_each_layer_mut(&mut self, mut f: impl FnMut(&mut Layer)) {
        for n in &mut self.layers {
            n.for_each_layer_mut(&mut f);
        }
    }

    /// Calls `f` on every pattern fill: the background's, then the layers'.
    pub fn for_each_pattern_mut(
        &mut self,
        mut f: impl FnMut(&mut crate::document::pattern::Pattern),
    ) {
        if let Some(p) = &mut self.background_pattern {
            f(p);
        }
        self.for_each_layer_mut(|l| l.patterns_mut().for_each(&mut f));
    }

    /// Maps template mm (origin at its top-left, size `tpl_size`) to page mm: the
    /// template centered on the page, as drawn.
    pub fn template_affine(&self, tpl_size: P2) -> Affine {
        let c = self.page_center();
        Affine::translate(c[0] - tpl_size[0] / 2.0, c[1] - tpl_size[1] / 2.0)
    }

    /// Parses a project description, making sure new ids won't clash with saved ones.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut doc: Document =
            serde_json::from_str(text).map_err(|e| tr!("INVALID_PROJECT_FILE", e = e))?;
        let mut max_id = 0;
        for n in &mut doc.layers {
            n.for_each_node_mut(&mut |n| max_id = max_id.max(n.id()));
        }
        doc.next_id = doc.next_id.max(max_id + 1);
        // Saved colors of older projects are color variables now.
        crate::document::colors::migrate_palette(&mut doc);
        // Shapes painted in before only canvases could be stay canvases.
        doc.for_each_layer_mut(|l| {
            if let Some(s) = l.shape.as_deref_mut() {
                s.canvas |= !s.strokes.is_empty();
            }
            migrate_layer(l);
        });
        Ok(doc)
    }
}

/// Gives the effects and generated fill of a layer saved by an older app their current
/// form: its built-in generators come from plugins now, and Sepia is a Tint.
pub(crate) fn migrate_layer(l: &mut Layer) {
    if let Some(g) = (l.shape.as_deref_mut()).and_then(|s| s.fill_generator.as_mut()) {
        crate::render::effects::generators::migrate(g);
    }
    l.effects
        .iter_mut()
        .for_each(crate::render::effects::builtin::migrate);
}

#[cfg(test)]
mod tests {
    #[test]
    fn low_dpi_is_under_the_minimum_by_more_than_a_hair() {
        assert!(!is_low_dpi(MIN_PRINT_DPI));
        assert!(!is_low_dpi(MIN_PRINT_DPI - 0.005));
        assert!(is_low_dpi(MIN_PRINT_DPI - 0.02));
    }

    #[test]
    fn the_smallest_page_a_size_fits_on_in_the_regions_paper() {
        use super::{Orientation::*, PageSize, PageSize::*, PaperFamily};
        // A sizes first.
        let fit = |size| PageSize::smallest_fitting_in(size, PaperFamily::Iso);
        assert_eq!(fit([140.0, 200.0]), Some((A5, Portrait)));
        assert_eq!(fit([200.0, 140.0]), Some((A5, Landscape)));
        // Square: in landscape, both fitting.
        assert_eq!(fit([100.0, 100.0]), Some((A5, Landscape)));
        // A4, though Letter is smaller.
        assert_eq!(fit([250.0, 180.0]), Some((A4, Landscape)));
        assert_eq!(fit([297.0, 210.0]), Some((A4, Landscape)));
        assert_eq!(fit([300.0, 200.0]), Some((A3, Landscape)));
        // Too wide one way, fits turned.
        assert_eq!(fit([200.0, 420.0]), Some((A3, Portrait)));
        // The tour's sample: A3, though Tabloid is smaller.
        assert_eq!(fit([325.8, 224.5]), Some((A3, Landscape)));
        assert_eq!(fit([500.0, 400.0]), Some((A2, Landscape)));
        assert_eq!(fit([600.0, 100.0]), None);
        // Letter, Legal and Tabloid first; A sizes when none of them is large enough.
        let fit = |size| PageSize::smallest_fitting_in(size, PaperFamily::NorthAmerican);
        assert_eq!(fit([140.0, 200.0]), Some((Letter, Portrait)));
        assert_eq!(fit([250.0, 180.0]), Some((Letter, Landscape)));
        assert_eq!(fit([297.0, 210.0]), Some((Legal, Landscape)));
        assert_eq!(fit([200.0, 420.0]), Some((Tabloid, Portrait)));
        assert_eq!(fit([325.8, 224.5]), Some((Tabloid, Landscape)));
        assert_eq!(fit([500.0, 400.0]), Some((A2, Landscape)));
        assert_eq!(fit([600.0, 100.0]), None);
    }

    #[test]
    fn the_page_sizes_offered_are_those_preferred() {
        use super::{Orientation::*, PagePresets, PageSize, PageSize::*};
        // Custom always, and the size in use even when not preferred.
        assert_eq!(
            PageSize::offered(PagePresets::Metric, A4),
            [A5, A4, A3, A2, Custom]
        );
        assert_eq!(
            PageSize::offered(PagePresets::Metric, Tabloid),
            [A5, A4, A3, A2, Tabloid, Custom]
        );
        assert_eq!(
            PageSize::offered(PagePresets::Imperial, Custom),
            [Letter, Legal, Tabloid, Custom]
        );
        assert_eq!(PageSize::offered(PagePresets::Both, A4), PageSize::ALL);
        // Fit to trim line picks among them only.
        let fit = PageSize::smallest_fitting;
        let tour = [325.8, 224.5];
        assert_eq!(fit(tour, PagePresets::Metric), Some((A3, Landscape)));
        assert_eq!(fit(tour, PagePresets::Imperial), Some((Tabloid, Landscape)));
        assert_eq!(fit([500.0, 400.0], PagePresets::Imperial), None);
        assert_eq!(
            fit([500.0, 400.0], PagePresets::Both),
            Some((A2, Landscape))
        );
        assert_eq!(PagePresets::default(), PagePresets::Metric);
    }

    #[test]
    fn the_paper_setting_wins_over_the_language() {
        use super::PaperFamily::{self, *};
        let env = |vars: &[(&str, &str)]| {
            PaperFamily::from_env(|name| {
                (vars.iter())
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| v.to_string())
            })
        };
        // U.S. English texts, French paper: A sizes.
        let us_texts = [("LANG", "en_US.UTF-8"), ("LC_PAPER", "fr_FR.UTF-8")];
        assert_eq!(env(&us_texts), Some(Iso));
        assert_eq!(
            env(&[("LANG", "fr_FR.UTF-8"), ("LC_PAPER", "en_US.UTF-8")]),
            Some(NorthAmerican)
        );
        // LC_ALL over both; an empty one is unset.
        let all = [("LC_ALL", "en_CA.UTF-8"), ("LC_PAPER", "fr_FR.UTF-8")];
        assert_eq!(env(&all), Some(NorthAmerican));
        assert_eq!(env(&[("LC_ALL", ""), ("LANG", "de_DE.UTF-8")]), Some(Iso));
        assert_eq!(env(&[]), None);
    }

    #[test]
    fn the_paper_family_is_the_regions() {
        use super::PaperFamily::{self, *};
        for (locale, family) in [
            ("fr-FR", Iso),
            ("en-GB", Iso),
            ("de_DE.UTF-8", Iso),
            ("zh-Hans-CN", Iso),
            ("en_US.UTF-8", NorthAmerican),
            ("en-US", NorthAmerican),
            ("fr_CA", NorthAmerican),
            ("es-MX", NorthAmerican),
            // No region: U.S. paper for English, as its texts are U.S. English.
            ("en", NorthAmerican),
            ("fr", Iso),
            ("C", Iso),
        ] {
            assert_eq!(PaperFamily::from_locale(locale), family, "{locale}");
        }
    }

    #[test]
    fn node_element_reads_groups_and_layers() {
        use crate::template::{ElementKind, ElementTag};
        let tag = ElementTag::new(ElementKind::Outline, [255, 0, 0]);
        let mut layer = Layer::new(1, "Outline".into(), PathBuf::new());
        assert_eq!(Node::Layer(Box::new(layer.clone())).element(), None);
        layer.element = Some(tag);
        let node = Node::Layer(Box::new(layer));
        assert_eq!(node.element(), Some(tag));
        let mut group = Document::default();
        let id = group.alloc_id();
        let g = Group {
            id,
            name: "Holes".into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            clip: false,
            blend: BlendMode::Normal,
            expanded: true,
            children: Vec::new(),
            element: Some(ElementTag::new(ElementKind::Holes, [0, 0, 0])),
        };
        assert_eq!(Node::Group(g).element().unwrap().kind, ElementKind::Holes);
    }

    #[test]
    fn a_layer_without_element_serializes_without_the_field() {
        let layer = Layer::new(1, "Shape".into(), PathBuf::new());
        let text = serde_json::to_string(&layer).unwrap();
        assert!(!text.contains("\"element\""), "{text}");
        let tagged = text.replacen(
            '{',
            r#"{"element":{"kind":"outline","color":[255,0,0]},"#,
            1,
        );
        let back: Layer = serde_json::from_str(&tagged).unwrap();
        assert_eq!(
            back.element.map(|t| t.kind),
            Some(crate::template::ElementKind::Outline)
        );
    }

    use super::*;

    fn close(a: P2, b: P2) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn a_tilt_turns_the_layer_in_3d() {
        let size = [200, 100];
        let mut t = Transform {
            scale: [0.5, 0.5],
            ..Default::default()
        };
        assert_eq!(t.tilted_corners(size), UNIT_CORNERS);
        assert!(!t.is_distorted());
        // Without perspective: only shorter, by the cosine.
        t.tilt_x_deg = 60.0;
        t.perspective = 0.0;
        let q = t.tilted_corners(size);
        assert!((q[3][1] - q[0][1] - 0.5).abs() < 1e-4, "{q:?}");
        assert!((q[1][0] - q[0][0] - 1.0).abs() < 1e-4);
        // With it: the top, away, is narrower than the bottom; the center stays.
        t.perspective = 0.5;
        let q = t.tilted_corners(size);
        let (top, bottom) = (q[1][0] - q[0][0], q[2][0] - q[3][0]);
        assert!(top < bottom, "{top} {bottom}");
        assert!(t.is_distorted());
        let m = t.to_homography(size);
        let c = m.apply([100.0, 50.0]);
        let c0 = t.to_affine(size).apply([100.0, 50.0]);
        assert!(close(c, c0), "{c:?} {c0:?}");
        // The right side away: shorter than the left.
        let t = Transform {
            scale: [0.5, 0.5],
            tilt_y_deg: 40.0,
            ..Default::default()
        };
        let q = t.tilted_corners(size);
        assert!(q[2][1] - q[1][1] < q[3][1] - q[0][1]);
        // Saved only when used; an older project opens untilted.
        let json = serde_json::to_string(&Transform::default()).unwrap();
        assert!(!json.contains("tilt") && !json.contains("perspective"));
        let old: Transform = serde_json::from_str(&json).unwrap();
        assert_eq!(old.perspective, DEFAULT_PERSPECTIVE);
    }

    #[test]
    fn affine_inverse_roundtrip() {
        let t = Transform {
            center: [50.0, 20.0],
            scale: [0.2, 0.3],
            rotation_deg: 33.0,
            flip_x: true,
            flip_y: false,
            ..Default::default()
        };
        let m = t.to_affine([400, 300]);
        let inv = m.inverse().unwrap();
        let p = [123.0, 45.0];
        assert!(close(inv.apply(m.apply(p)), p));
        // The image center lands on the transform center.
        assert!(close(m.apply([200.0, 150.0]), [50.0, 20.0]));
    }

    #[test]
    fn homography_maps_unit_square_to_quad_and_back() {
        let q = [[10.0, 5.0], [90.0, 20.0], [70.0, 60.0], [20.0, 50.0]];
        let h = Homography::unit_square_to(q);
        for (c, want) in UNIT_CORNERS.iter().zip(q) {
            assert!(close(h.apply(*c), want), "{:?}", h.apply(*c));
        }
        let inv = h.inverse().unwrap();
        let p = [0.3, 0.8];
        assert!(close(inv.apply(h.apply(p)), p));
        assert!(h.as_affine().is_none());
        // A parallelogram needs no perspective.
        let par = Homography::unit_square_to([[0.0, 0.0], [2.0, 1.0], [3.0, 4.0], [1.0, 3.0]]);
        assert!(par.as_affine().is_some());
    }

    #[test]
    fn distorted_layer_corners_and_hit_test() {
        let mut l = Layer::new(1, "l".into(), "x.png".into());
        l.size_px = [100, 50];
        l.transform.center = [50.0, 25.0];
        // Pull the top corners inwards: a trapezoid, narrower at the top.
        l.transform.distort = [[0.2, 0.0], [-0.2, 0.0], [0.0, 0.0], [0.0, 0.0]];
        let c = l.corners();
        assert!(close(c[0], [20.0, 0.0]) && close(c[1], [80.0, 0.0]));
        assert!(close(c[2], [100.0, 50.0]) && close(c[3], [0.0, 50.0]));
        assert!(close(l.homography().apply([100.0, 0.0]), [80.0, 0.0]));
        assert!(l.contains([50.0, 2.0]));
        assert!(!l.contains([10.0, 2.0]), "cut off by the slanted edge");
        assert!(l.contains([5.0, 48.0]));
        // Moving the layer keeps the distortion.
        l.transform.center = [60.0, 25.0];
        assert!(close(l.corners()[0], [30.0, 0.0]));
        // Old projects without the field still load; undistorted ones don't write it.
        let json = serde_json::to_string(&Transform::default()).unwrap();
        assert!(!json.contains("distort"));
        let t: Transform = serde_json::from_str(&json).unwrap();
        assert!(!t.is_distorted());
    }

    #[test]
    fn convexity() {
        assert!(is_convex(UNIT_CORNERS));
        assert!(!is_convex([[0.0, 0.0], [1.0, 0.0], [0.2, 0.2], [0.0, 1.0]]));
        assert!(!is_convex([[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]));
    }

    #[test]
    fn print_resolution_of_image_layers() {
        // 1000 x 500 px printed 254 x 127 mm wide: 100 DPI.
        let mut l = Layer::new(1, "photo".into(), "a.png".into());
        l.size_px = [1000, 500];
        l.transform.scale = [0.254, 0.254];
        let dpi = l.print_dpi().unwrap();
        assert!((dpi - 100.0).abs() < 0.01, "{dpi}");
        // Rotation doesn't change it; stretching the height lowers it.
        l.transform.rotation_deg = 30.0;
        assert!((l.print_dpi().unwrap() - 100.0).abs() < 0.01);
        l.transform.scale[1] = 0.508;
        assert!((l.print_dpi().unwrap() - 50.0).abs() < 0.01);
        // A corner pulled out stretches its edges: they count.
        l.transform.scale = [0.254, 0.254];
        l.transform.distort[1] = [0.5, 0.0];
        assert!(l.print_dpi().unwrap() < 100.0 / 1.4);

        let text = crate::document::text::new_layer(
            4,
            "Text",
            crate::document::text::BUILTIN_FAMILY.into(),
            [0.0; 2],
        );
        assert!(text.print_dpi().is_none(), "drawn at the export resolution");
    }

    #[test]
    fn page_sizes() {
        let mut d = Document::default();
        assert_eq!(d.page_mm(), [297.0, 210.0]);
        d.page = PageSize::A3;
        d.orientation = Orientation::Portrait;
        assert_eq!(d.page_mm(), [297.0, 420.0]);
        d.page = PageSize::Letter;
        assert_eq!(d.page_mm(), [215.9, 279.4]);
        d.page = PageSize::Custom;
        d.custom_page_mm = [300.0, 200.0];
        d.orientation = Orientation::Landscape;
        assert_eq!(d.page_mm(), [200.0, 300.0]);
        // Saved and opened again.
        let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!(
            (back.page, back.custom_page_mm),
            (PageSize::Custom, [300.0, 200.0])
        );
    }

    #[test]
    fn template_is_centered_on_the_page() {
        let d = Document::default();
        let m = d.template_affine([196.0, 296.0]);
        assert!(close(m.apply([98.0, 148.0]), d.page_center()));
        // Not turned: its width stays across.
        let (a, b) = (m.apply([0.0, 0.0]), m.apply([196.0, 0.0]));
        assert!(close([b[0] - a[0], b[1] - a[1]], [196.0, 0.0]));
    }

    #[test]
    fn a_project_saved_with_a_template_placement_still_opens() {
        let json = r#"{ "template_placement": { "rotation": 90, "flip_y": true } }"#;
        assert!(Document::from_json(json).is_ok());
    }

    #[test]
    fn project_roundtrip() {
        let dir = std::path::PathBuf::from("/x");
        let mut d = Document::default();
        let id = d.alloc_id();
        d.template = Some("cosmox - T16".into());
        let mut layer = Layer::new(id, "bg".into(), dir.join("img").join("bg.png"));
        layer.size_px = [100, 50];
        layer.opacity = 0.5;
        let gid = d.alloc_id();
        let inner = Layer::new(d.alloc_id(), "inner".into(), dir.join("inner.png"));
        d.layers.push(Node::Layer(Box::new(layer)));
        d.layers.push(Node::Group(Group {
            id: gid,
            name: "g".into(),
            visible: false,
            locked: false,
            opacity: 0.25,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![Node::Layer(Box::new(inner))],
            element: None,
        }));
        let back = Document::from_json(&serde_json::to_string(&d).unwrap()).unwrap();
        let bg = back.layers[0].as_layer().unwrap();
        assert_eq!(bg.source, dir.join("img").join("bg.png"));
        assert_eq!(bg.opacity, 0.5);
        let g = back.layers[1].as_group().unwrap();
        assert_eq!((g.opacity, g.visible), (0.25, false));
        let inner = g.children[0].as_layer().unwrap();
        assert_eq!(inner.source, dir.join("inner.png"));
        assert_eq!(back.template.as_deref(), Some("cosmox - T16"));
        assert!(back.next_id > inner.id);
    }

    #[test]
    fn loads_projects_from_before_groups() {
        let json = r#"{"layers":[{"id":3,"name":"a","source":"/x/a.png","size_px":[10,10],
            "visible":true,"locked":false,"opacity":1.0,
            "transform":{"center":[0,0],"scale":[1,1],"rotation_deg":0,"flip_x":false,"flip_y":false}}]}"#;
        let d: Document = serde_json::from_str(json).unwrap();
        assert_eq!(d.layers[0].as_layer().unwrap().id, 3);
    }

    #[test]
    fn only_canvases_take_paint_and_painted_shapes_load_as_canvases() {
        use crate::document::shape::{self, ShapeKind};
        let canvas = shape::new_canvas_layer(1, ShapeKind::Rectangle, [0.0, 0.0], [50.0, 50.0]);
        let plain = shape::new_layer(2, ShapeKind::Rectangle, [25.0, 25.0]);
        assert!(shape::paintable(&canvas));
        assert!(
            !shape::paintable(&plain),
            "a closed shape that is no canvas"
        );
        // A shape painted in before canvases were marked: it stays paintable.
        let mut painted = plain.clone();
        painted.id = 3;
        let pen = crate::document::paint::Pen::new(
            crate::document::paint::Tool::Pencil,
            2.0,
            [0, 0, 0, 255],
        );
        painted.shape.as_deref_mut().unwrap().canvas = true;
        assert!(shape::add_stroke(
            &mut painted,
            &[[20.0, 25.0, 1.0], [30.0, 25.0, 1.0]],
            &pen
        ));
        painted.shape.as_deref_mut().unwrap().canvas = false;
        let mut doc = Document::default();
        doc.layers.push(Node::Layer(Box::new(plain)));
        doc.layers.push(Node::Layer(Box::new(painted)));
        let json = serde_json::to_string(&doc).unwrap();
        assert!(!json.contains("\"canvas\""), "not saved when false");
        let back = Document::from_json(&json).unwrap();
        assert!(!shape::paintable(back.layer(2).unwrap()));
        assert!(shape::paintable(back.layer(3).unwrap()));
    }

    #[test]
    fn effects_are_saved_and_kept_even_when_unknown() {
        use crate::render::effects::{EffectInstance, ParamValues};
        let mut l = Layer::new(1, "a".into(), "a.png".into());
        let plain = serde_json::to_string(&l).unwrap();
        assert!(!plain.contains("effects"), "no key when there are none");
        l.effects.push(EffectInstance {
            effect: "plugin.not-installed".into(),
            enabled: false,
            params: ParamValues::from([("x".into(), serde_json::Value::from(3))]),
            links: Default::default(),
            // The plugin it came from is saved, to offer to install it.
            plugin: Some(crate::render::effects::PluginRef {
                id: "not-installed".into(),
                version: "1.0.0".into(),
            }),
            name: Some("Not installed".into()),
            with_stroke: false,
        });
        let json = serde_json::to_string(&l).unwrap();
        let back: Layer = serde_json::from_str(&json).unwrap();
        assert_eq!(back.effects, l.effects);
    }

    #[test]
    fn tree_paths_and_inherited_state() {
        let mut d = Document::default();
        let a = Layer::new(1, "a".into(), "a.png".into());
        let b = Layer::new(2, "b".into(), "b.png".into());
        d.layers.push(Node::Layer(Box::new(a)));
        d.layers.push(Node::Group(Group {
            id: 3,
            name: "g".into(),
            visible: false,
            locked: true,
            opacity: 1.0,
            clip: false,
            blend: crate::document::BlendMode::Normal,
            expanded: true,
            children: vec![Node::Layer(Box::new(b))],
            element: None,
        }));
        assert_eq!(d.path_of(2), Some(vec![1, 0]));
        assert!(d.is_within(2, 3) && !d.is_within(1, 3));
        assert!(!d.effectively_visible(2) && d.effectively_visible(1));
        assert!(d.effectively_locked(2) && !d.effectively_locked(1));
        let leaves = d.leaves();
        assert_eq!(leaves.len(), 2);
        assert!(!leaves[1].visible && leaves[1].locked);
        let (path, node) = d.remove(2).unwrap();
        assert_eq!(path, vec![1, 0]);
        d.insert(&[0], node);
        assert_eq!(d.path_of(2), Some(vec![0]));
    }
}
