//! Zero-allocation G2 continuous corner curves (squircles) and typed CSS `clip-path` basic shapes
//! ([`ClipShape`], [`ClipShapeRes`], [`ClipShapeView`]).

pub mod squircle;
pub use squircle::{
    CONTINUOUS_CORNER_EXTENSION, ContinuousCornerParams, PathVerb, emit_continuous_rrect,
    rrect_contains_point,
};

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::tables::resources::MAX_ITEMS;

/// Typed CSS `clip-path` basic shape.
///
/// - [`ClipShape::Inset`] uses logical pixel edge insets and optional corner radius, matching CSS
///   `inset(top px right px bottom px left px round radius px)`.
/// - [`ClipShape::Circle`] uses normalized center `(cx, cy)` (`0.5, 0.5` = box center) and
///   normalized `radius` relative to the CSS Shapes reference length `hypot(w, h) / sqrt(2)`.
/// - [`ClipShape::Ellipse`] uses normalized center `(cx, cy)` and normalized radii `(rx, ry)`
///   relative to `(width, height)`.
/// - [`ClipShape::Polygon`] uses normalized `(x, y)` vertices relative to `(width, height)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum ClipShape {
    /// No clip-path applied.
    #[default]
    None,
    /// Rounded inset rectangle in logical pixels.
    Inset {
        /// Top inset in logical pixels.
        top: f32,
        /// Right inset in logical pixels.
        right: f32,
        /// Bottom inset in logical pixels.
        bottom: f32,
        /// Left inset in logical pixels.
        left: f32,
        /// Uniform corner radius in logical pixels (`>= 0.0`).
        radius: f32,
    },
    /// Circle with normalized center `(cx, cy)` and normalized CSS reference `radius`.
    Circle {
        /// Normalized horizontal center (`0.5` = 50% of box width).
        cx: f32,
        /// Normalized vertical center (`0.5` = 50% of box height).
        cy: f32,
        /// Normalized radius (`0.5` = 50% of `hypot(w, h) / sqrt(2)`).
        radius: f32,
    },
    /// Ellipse with normalized center `(cx, cy)` and normalized radii `(rx, ry)`.
    Ellipse {
        /// Normalized horizontal center (`0.5` = 50% of box width).
        cx: f32,
        /// Normalized vertical center (`0.5` = 50% of box height).
        cy: f32,
        /// Normalized horizontal semi-axis (`0.5` = 50% of box width).
        rx: f32,
        /// Normalized vertical semi-axis (`0.5` = 50% of box height).
        ry: f32,
    },
    /// Closed polygon with normalized `(x, y)` vertices (`0.0..=1.0` maps to box edges).
    Polygon(Arc<[(f32, f32)]>),
}

#[inline]
fn clean_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

impl ClipShape {
    /// Constructs a sanitized [`ClipShape::Inset`] with non-negative `radius`.
    #[inline]
    pub fn inset(top: f32, right: f32, bottom: f32, left: f32, radius: f32) -> Self {
        Self::Inset {
            top: clean_f32(top, 0.0),
            right: clean_f32(right, 0.0),
            bottom: clean_f32(bottom, 0.0),
            left: clean_f32(left, 0.0),
            radius: clean_f32(radius, 0.0).max(0.0),
        }
    }

    /// Constructs a sanitized [`ClipShape::Circle`] (`cx, cy, radius` normalized).
    #[inline]
    pub fn circle(cx: f32, cy: f32, radius: f32) -> Self {
        Self::Circle {
            cx: clean_f32(cx, 0.5),
            cy: clean_f32(cy, 0.5),
            radius: clean_f32(radius, 0.5).max(0.0),
        }
    }

    /// Constructs a sanitized [`ClipShape::Ellipse`] (`cx, cy, rx, ry` normalized).
    #[inline]
    pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Self {
        Self::Ellipse {
            cx: clean_f32(cx, 0.5),
            cy: clean_f32(cy, 0.5),
            rx: clean_f32(rx, 0.5).max(0.0),
            ry: clean_f32(ry, 0.5).max(0.0),
        }
    }

    /// Constructs a sanitized [`ClipShape::Polygon`] from normalized `(x, y)` vertices.
    pub fn polygon(points: impl IntoIterator<Item = (f32, f32)>) -> Self {
        let pts: Arc<[(f32, f32)]> = points
            .into_iter()
            .take(MAX_ITEMS)
            .map(|(x, y)| (clean_f32(x, 0.0), clean_f32(y, 0.0)))
            .collect();
        Self::Polygon(pts)
    }

    /// Rounded rect `(x, y, width, height)` in a `box_w x box_h` border box as an
    /// [`ClipShape::Inset`] (insets go negative where the rect extends past the box).
    #[inline]
    pub const fn inset_rect(x: f32, y: f32, width: f32, height: f32, radius: f32, box_w: f32, box_h: f32) -> Self {
        Self::Inset {
            top: y,
            right: box_w - (x + width),
            bottom: box_h - (y + height),
            left: x,
            radius,
        }
    }

    /// Returns `true` when this shape is [`ClipShape::None`].
    #[inline]
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Evaluates whether local point `(x, y)` inside a box of size `(w, h)` lies within this shape.
    #[inline]
    pub fn contains_point(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        match self {
            Self::None => true,
            Self::Inset { top, right, bottom, left, radius } => {
                rrect_contains_point(x, y, *left, *top, w - *right, h - *bottom, *radius)
            }
            Self::Circle { cx, cy, radius } => circle_contains_point(x, y, w, h, *cx, *cy, *radius),
            Self::Ellipse { cx, cy, rx, ry } => ellipse_contains_point((x, y), (w, h), (*cx, *cy), (*rx, *ry)),
            Self::Polygon(pts) => polygon_contains_point_iter(x, y, w, h, pts.len(), |i| pts[i]),
        }
    }

    /// Formats this shape as a canonical, injection-free CSS `clip-path` value into `out`.
    pub fn write_css(&self, out: &mut String) {
        match self {
            Self::None => out.push_str("none"),
            Self::Inset { top, right, bottom, left, radius } => {
                write_css_inset(out, *top, *right, *bottom, *left, *radius);
            }
            Self::Circle { cx, cy, radius } => write_css_circle(out, *cx, *cy, *radius),
            Self::Ellipse { cx, cy, rx, ry } => write_css_ellipse(out, *cx, *cy, *rx, *ry),
            Self::Polygon(pts) => write_css_polygon(out, pts.len(), |i| pts[i]),
        }
    }

    /// Returns the canonical CSS `clip-path` value string.
    pub fn to_css(&self) -> String {
        let mut s = String::new();
        self.write_css(&mut s);
        s
    }
}

/// Resolves the CSS Shapes Level 1 pixel radius for `Circle { radius }` on box `(w, h)`.
#[inline]
pub fn resolve_circle_radius_px(w: f32, h: f32, norm_radius: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || !norm_radius.is_finite() || norm_radius <= 0.0 {
        return 0.0;
    }
    norm_radius * (w * w + h * h).sqrt() * core::f32::consts::FRAC_1_SQRT_2
}

#[inline]
fn circle_contains_point(x: f32, y: f32, w: f32, h: f32, cx: f32, cy: f32, radius: f32) -> bool {
    let r = resolve_circle_radius_px(w, h, radius);
    if r <= 0.0 {
        return false;
    }
    let (dx, dy) = (x - cx * w, y - cy * h);
    dx * dx + dy * dy <= r * r
}

#[inline]
fn ellipse_contains_point(pt: (f32, f32), size: (f32, f32), center: (f32, f32), radii: (f32, f32)) -> bool {
    let (rx_px, ry_px) = (radii.0 * size.0, radii.1 * size.1);
    if rx_px <= 0.0 || ry_px <= 0.0 {
        return false;
    }
    let (nx, ny) = ((pt.0 - center.0 * size.0) / rx_px, (pt.1 - center.1 * size.1) / ry_px);
    nx * nx + ny * ny <= 1.0
}

#[inline]
fn polygon_contains_point_iter(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    len: usize,
    get: impl Fn(usize) -> (f32, f32),
) -> bool {
    if len < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = len - 1;
    for i in 0..len {
        let (xi, yi) = {
            let p = get(i);
            (p.0 * w, p.1 * h)
        };
        let (xj, yj) = {
            let p = get(j);
            (p.0 * w, p.1 * h)
        };
        if ((yi > y) != (yj > y)) && (x < xi + (y - yi) * (xj - xi) / (yj - yi)) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn push_num(out: &mut String, v: f32) {
    let clean = if v == 0.0 { 0.0 } else { v };
    let _ = write!(out, "{}", (clean * 1000.0).round() / 1000.0);
}

fn write_css_inset(out: &mut String, top: f32, right: f32, bottom: f32, left: f32, radius: f32) {
    out.push_str("inset(");
    push_num(out, top);
    out.push_str("px ");
    push_num(out, right);
    out.push_str("px ");
    push_num(out, bottom);
    out.push_str("px ");
    push_num(out, left);
    out.push_str("px");
    if radius > 0.0 {
        out.push_str(" round ");
        push_num(out, radius);
        out.push_str("px");
    }
    out.push(')');
}

fn write_css_circle(out: &mut String, cx: f32, cy: f32, radius: f32) {
    out.push_str("circle(");
    push_num(out, radius * 100.0);
    out.push_str("% at ");
    push_num(out, cx * 100.0);
    out.push_str("% ");
    push_num(out, cy * 100.0);
    out.push_str("%)");
}

fn write_css_ellipse(out: &mut String, cx: f32, cy: f32, rx: f32, ry: f32) {
    out.push_str("ellipse(");
    push_num(out, rx * 100.0);
    out.push_str("% ");
    push_num(out, ry * 100.0);
    out.push_str("% at ");
    push_num(out, cx * 100.0);
    out.push_str("% ");
    push_num(out, cy * 100.0);
    out.push_str("%)");
}

fn write_css_polygon(out: &mut String, len: usize, get: impl Fn(usize) -> (f32, f32)) {
    out.push_str("polygon(evenodd");
    for i in 0..len {
        out.push_str(", ");
        let (x, y) = get(i);
        push_num(out, x * 100.0);
        out.push_str("% ");
        push_num(out, y * 100.0);
        out.push('%');
    }
    out.push(')');
}

/// Owned [`ClipShape`] wrapper stored as a flat [`FlatResource`] (`nv.res.clip_path`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClipShapeRes(pub ClipShape);

/// Zero-copy borrowed view over flat polygon vertices (`[(x_bits, y_bits)*]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolygonPointsView<'a>(&'a [u32]);

impl<'a> PolygonPointsView<'a> {
    /// Returns the number of vertices in this polygon.
    #[inline(always)]
    pub const fn len(self) -> usize {
        self.0.len() / 2
    }

    /// Returns `true` when this polygon contains no vertices.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Decodes vertex `index` as normalized `(x, y)`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<(f32, f32)> {
        let b = index.checked_mul(2)?;
        Some((f32::from_bits(*self.0.get(b)?), f32::from_bits(*self.0.get(b + 1)?)))
    }

    /// Collects all vertices into an owned `Arc<[(f32, f32)]>`.
    pub fn to_arc(self) -> Arc<[(f32, f32)]> {
        (0..self.len()).filter_map(|i| self.get(i)).collect()
    }
}

/// Zero-copy borrowed view over flat [`ClipShapeRes`] words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipShapeView<'a> {
    /// No clip-path.
    None,
    /// Rounded inset rectangle in logical pixels.
    Inset {
        /// Top inset in logical pixels.
        top: f32,
        /// Right inset in logical pixels.
        right: f32,
        /// Bottom inset in logical pixels.
        bottom: f32,
        /// Left inset in logical pixels.
        left: f32,
        /// Corner radius in logical pixels.
        radius: f32,
    },
    /// Normalized circle.
    Circle {
        /// Normalized center X.
        cx: f32,
        /// Normalized center Y.
        cy: f32,
        /// Normalized CSS reference radius.
        radius: f32,
    },
    /// Normalized ellipse.
    Ellipse {
        /// Normalized center X.
        cx: f32,
        /// Normalized center Y.
        cy: f32,
        /// Normalized semi-axis X.
        rx: f32,
        /// Normalized semi-axis Y.
        ry: f32,
    },
    /// Normalized polygon vertices.
    Polygon(PolygonPointsView<'a>),
}

impl ClipShapeView<'_> {
    /// Returns `true` if this view represents [`ClipShapeView::None`].
    #[inline]
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    /// Zero-allocation hit-test for local point `(x, y)` inside a box of size `(w, h)`.
    #[inline]
    pub fn contains_point(self, x: f32, y: f32, w: f32, h: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return false;
        }
        match self {
            Self::None => true,
            Self::Inset { top, right, bottom, left, radius } => {
                rrect_contains_point(x, y, left, top, w - right, h - bottom, radius)
            }
            Self::Circle { cx, cy, radius } => circle_contains_point(x, y, w, h, cx, cy, radius),
            Self::Ellipse { cx, cy, rx, ry } => ellipse_contains_point((x, y), (w, h), (cx, cy), (rx, ry)),
            Self::Polygon(pts) => polygon_contains_point_iter(x, y, w, h, pts.len(), |i| {
                pts.get(i).unwrap_or((0.0, 0.0))
            }),
        }
    }

    /// Formats this view as a canonical CSS `clip-path` string into `out`.
    pub fn write_css(self, out: &mut String) {
        match self {
            Self::None => out.push_str("none"),
            Self::Inset { top, right, bottom, left, radius } => {
                write_css_inset(out, top, right, bottom, left, radius);
            }
            Self::Circle { cx, cy, radius } => write_css_circle(out, cx, cy, radius),
            Self::Ellipse { cx, cy, rx, ry } => write_css_ellipse(out, cx, cy, rx, ry),
            Self::Polygon(pts) => {
                write_css_polygon(out, pts.len(), |i| pts.get(i).unwrap_or((0.0, 0.0)));
            }
        }
    }

    /// Materializes an owned [`ClipShape`].
    pub fn to_owned(self) -> ClipShape {
        match self {
            Self::None => ClipShape::None,
            Self::Inset { top, right, bottom, left, radius } => {
                ClipShape::Inset { top, right, bottom, left, radius }
            }
            Self::Circle { cx, cy, radius } => ClipShape::Circle { cx, cy, radius },
            Self::Ellipse { cx, cy, rx, ry } => ClipShape::Ellipse { cx, cy, rx, ry },
            Self::Polygon(pts) => ClipShape::Polygon(pts.to_arc()),
        }
    }
}

impl FlatResource for ClipShapeRes {
    const KIND: Key64 = Key64::of("nv.res.clip_path");
    type View<'a> = ClipShapeView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        match &self.0 {
            ClipShape::None => out.push(0),
            ClipShape::Inset { top, right, bottom, left, radius } => {
                if !top.is_finite() || !right.is_finite() || !bottom.is_finite()
                    || !left.is_finite() || !radius.is_finite() || *radius < 0.0
                {
                    return false;
                }
                out.extend_from_slice(&[
                    1, top.to_bits(), right.to_bits(), bottom.to_bits(), left.to_bits(), radius.to_bits(),
                ]);
            }
            ClipShape::Circle { cx, cy, radius } => {
                if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() || *radius < 0.0 {
                    return false;
                }
                out.extend_from_slice(&[2, cx.to_bits(), cy.to_bits(), radius.to_bits()]);
            }
            ClipShape::Ellipse { cx, cy, rx, ry } => {
                if !cx.is_finite() || !cy.is_finite() || !rx.is_finite() || !ry.is_finite()
                    || *rx < 0.0 || *ry < 0.0
                {
                    return false;
                }
                out.extend_from_slice(&[3, cx.to_bits(), cy.to_bits(), rx.to_bits(), ry.to_bits()]);
            }
            ClipShape::Polygon(pts) => {
                if pts.len() > MAX_ITEMS || !pts.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
                    return false;
                }
                out.reserve(2 + pts.len() * 2);
                out.push(4);
                out.push(pts.len() as u32);
                for &(x, y) in pts.iter() {
                    out.push(x.to_bits());
                    out.push(y.to_bits());
                }
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&tag) = words.first() else { return false };
        let f = |i: usize| f32::from_bits(words[i]);
        match tag {
            0 => words.len() == 1,
            1 => words.len() == 6 && (1..=5).all(|i| f(i).is_finite()) && f(5) >= 0.0,
            2 => words.len() == 4 && (1..=3).all(|i| f(i).is_finite()) && f(3) >= 0.0,
            3 => words.len() == 5 && (1..=4).all(|i| f(i).is_finite()) && f(3) >= 0.0 && f(4) >= 0.0,
            4 => {
                let Some(&count_u32) = words.get(1) else { return false };
                let count = count_u32 as usize;
                count <= MAX_ITEMS
                    && count.checked_mul(2).and_then(|n| n.checked_add(2)).is_some_and(|exp| words.len() == exp)
                    && words[2..].as_chunks::<2>().0.iter().all(|p| {
                        f32::from_bits(p[0]).is_finite() && f32::from_bits(p[1]).is_finite()
                    })
            }
            _ => false,
        }
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> ClipShapeView<'_> {
        let s = words.as_slice();
        let f = |i: usize| f32::from_bits(s.get(i).copied().unwrap_or(0));
        match s.first().copied() {
            Some(1) => ClipShapeView::Inset { top: f(1), right: f(2), bottom: f(3), left: f(4), radius: f(5) },
            Some(2) => ClipShapeView::Circle { cx: f(1), cy: f(2), radius: f(3) },
            Some(3) => ClipShapeView::Ellipse { cx: f(1), cy: f(2), rx: f(3), ry: f(4) },
            Some(4) => ClipShapeView::Polygon(PolygonPointsView(s.get(2..).unwrap_or(&[]))),
            _ => ClipShapeView::None,
        }
    }
}
