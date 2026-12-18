//! Ergonomic high-level builders for [`BoxShape`] (corner cutouts, edge notches, callout arrows)
//! that lower into the flat [`BoxShape`] IR, plus [`BoxShapeExt`] / [`BoxShapeViewExt`].

use core::f32::consts::{FRAC_PI_4, SQRT_2};

use nativeview_tables::shape::{
    BoxShape, BoxShapeView, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, pct, px,
};
use nativeview_tables::tables::Side;

use crate::shape::geometry::{box_shape_contains_point, box_shape_view_contains_point};
use crate::shape::morph::lerp_box_shape;

#[inline]
fn clean_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Concave corner cutout specification for [`BoxShape::cutout`], e.g. hugging a circular badge
/// or rectangular pill tucked into a card corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cutout {
    /// Circular cutout hugging a badge of `diameter` with clearance `gap` over `hug_deg` (`90°..=180°`).
    Circle {
        /// Diameter of the nested circular badge in logical pixels.
        diameter: f32,
        /// Clearance gap between badge outer edge and card border outer edge in logical pixels.
        gap: f32,
        /// Arc span hugging the badge in degrees (clamped to `90.0..=180.0`, default `180.0`).
        hug_deg: f32,
        /// Optional G2 continuous smoothing (`0.0..=1.0`, default `0.0` for exact circular hug).
        smoothing: f32,
    },
    /// Rectangular cutout with smooth rounded inner/outer transitions.
    Rect {
        /// Cutout width in logical pixels (excluding `gap`).
        width: f32,
        /// Cutout height in logical pixels (excluding `gap`).
        height: f32,
        /// Corner rounding radius in logical pixels.
        radius: f32,
        /// Clearance gap in logical pixels.
        gap: f32,
    },
}

impl Cutout {
    /// Creates a circular corner cutout hugging a badge of `diameter` (`180°` wrap by default).
    #[inline]
    pub fn circle(diameter: f32) -> Self {
        Self::Circle { diameter: clean_non_neg(diameter), gap: 0.0, hug_deg: 180.0, smoothing: 0.0 }
    }

    /// Creates a rectangular corner cutout of `(width, height)`.
    #[inline]
    pub fn rect(width: f32, height: f32) -> Self {
        Self::Rect {
            width: clean_non_neg(width),
            height: clean_non_neg(height),
            radius: 0.0,
            gap: 0.0,
        }
    }

    /// Adds a concentric clearance `gap` in logical pixels around the nested badge/element.
    #[inline]
    pub fn gap(mut self, gap: f32) -> Self {
        let g = clean_non_neg(gap);
        match &mut self {
            Self::Circle { gap: dst, .. } | Self::Rect { gap: dst, .. } => *dst = g,
        }
        self
    }

    /// Sets the angular hug span in degrees (`90.0..=180.0`) for a circular cutout.
    #[inline]
    pub fn hug_deg(mut self, deg: f32) -> Self {
        if let Self::Circle { hug_deg, .. } = &mut self {
            *hug_deg = if deg.is_finite() { deg.clamp(90.0, 180.0) } else { 180.0 };
        }
        self
    }

    /// Sets corner rounding `radius` in logical pixels for a rectangular cutout.
    #[inline]
    pub fn radius(mut self, radius: f32) -> Self {
        if let Self::Rect { radius: dst, .. } = &mut self {
            *dst = clean_non_neg(radius);
        }
        self
    }

    /// Sets G2 corner smoothing (`0.0..=1.0`) for a circular cutout.
    #[inline]
    pub fn smoothing(mut self, smoothing: f32) -> Self {
        if let Self::Circle { smoothing: dst, .. } = &mut self {
            *dst = if smoothing.is_finite() { smoothing.clamp(0.0, 1.0) } else { 0.0 };
        }
        self
    }
}

/// Concave edge notch specification for [`BoxShape::edge_notch`] (FAB cradle, ticket punch,
/// Dynamic Island indent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeNotch {
    /// Width of the notch opening along the edge (logical pixels).
    pub width: f32,
    /// Depth of the notch into the box interior (logical pixels).
    pub depth: f32,
    /// Corner fillet radius (logical pixels).
    pub radius: f32,
    /// Center position along the edge (default `50%`).
    pub position: DimCoord,
}

impl EdgeNotch {
    /// Circular semicircle cradle for a FAB or badge of `diameter` plus optional [`Self::gap`].
    #[inline]
    pub fn circle(diameter: f32) -> Self {
        let d = clean_non_neg(diameter);
        Self { width: d, depth: d * 0.5, radius: d * 0.5, position: DimCoord::HALF }
    }

    /// Pill-shaped inset notch of `(width, depth)`.
    #[inline]
    pub fn pill(width: f32, depth: f32) -> Self {
        let w = clean_non_neg(width);
        let h = clean_non_neg(depth);
        Self { width: w, depth: h, radius: (w * 0.5).min(h), position: DimCoord::HALF }
    }

    /// Expands the notch clearance concentrically by `gap` logical pixels.
    #[inline]
    pub fn gap(mut self, gap: f32) -> Self {
        let g = clean_non_neg(gap);
        self.width += g * 2.0;
        self.depth += g;
        self.radius += g;
        self
    }

    /// Sets the fillet rounding radius in logical pixels.
    #[inline]
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = clean_non_neg(radius);
        self
    }

    /// Positions the notch center along the edge (e.g. `pct(50.0)`, `px(48.0)`).
    #[inline]
    pub fn at(mut self, position: impl Into<DimCoord>) -> Self {
        self.position = position.into();
        self
    }
}

/// Outward triangular callout / tooltip arrow specification for [`BoxShape::callout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Callout {
    /// Base width of the triangle along the edge (logical pixels).
    pub width: f32,
    /// Protrusion height of the triangle tip (logical pixels).
    pub height: f32,
    /// Tip/base rounding radius (logical pixels).
    pub radius: f32,
    /// Center position along the edge (default `50%`).
    pub position: DimCoord,
}

impl Callout {
    /// Creates a triangular callout arrow of `(width, height)` centered at `50%`.
    #[inline]
    pub fn triangle(width: f32, height: f32) -> Self {
        Self {
            width: clean_non_neg(width),
            height: clean_non_neg(height),
            radius: 0.0,
            position: DimCoord::HALF,
        }
    }

    /// Rounds the callout tip and base transitions by `radius` logical pixels.
    #[inline]
    pub fn round(mut self, radius: f32) -> Self {
        self.radius = clean_non_neg(radius);
        self
    }

    /// Positions the callout center along the edge (e.g. `pct(50.0)`, `px(24.0)`).
    #[inline]
    pub fn at(mut self, position: impl Into<DimCoord>) -> Self {
        self.position = position.into();
        self
    }
}

/// High-level geometry builders, hit-testing, and morphing extension methods on [`BoxShape`].
pub trait BoxShapeExt: Sized {
    /// Carves a concave [`Cutout`] out of one box corner while preserving the other three corners'
    /// radii from a [`BoxShape::Rect`].
    ///
    /// For `Cutout::circle(d).gap(g).hug_deg(180.0)` at `Corner::TopLeft`, this lowers directly
    /// to the exact 7-vertex `RoundedPolygon` where `r = d/2 + g` and `c = r * sqrt(2)`, producing
    /// a 180° circular arc of exact radius `r` around `(c, c)`.
    fn cutout(self, corner: Corner, cutout: Cutout) -> Self;

    /// Carves a concave [`EdgeNotch`] (e.g. FAB cradle or ticket punch) along one box [`Side`].
    fn edge_notch(self, side: Side, notch: EdgeNotch) -> Self;

    /// Adds a triangular [`Callout`] arrow protruding from one [`Side`] (e.g. tooltip or speech bubble),
    /// inset inside the box bounds by `callout.height` on that edge so the arrow never clips.
    fn callout(self, side: Side, callout: Callout) -> Self;

    /// Evaluates whether local point `(px, py)` inside a box of size `(w, h)` lies inside this shape.
    fn contains_point(&self, px: f32, py: f32, w: f32, h: f32) -> bool;

    /// The shape `t` of the way from `self` to `to`, `None` when the two cannot interpolate.
    fn lerp(&self, to: &Self, t: f32) -> Option<Self>;
}

/// Zero-allocation hit-testing extension on [`BoxShapeView`].
pub trait BoxShapeViewExt {
    /// Zero-allocation hit-test for local point `(px, py)` inside a box of size `(w, h)`.
    fn contains_point(self, px: f32, py: f32, w: f32, h: f32) -> bool;
}

impl BoxShapeViewExt for BoxShapeView<'_> {
    #[inline]
    fn contains_point(self, px: f32, py: f32, w: f32, h: f32) -> bool {
        box_shape_view_contains_point(self, px, py, w, h)
    }
}

impl BoxShapeExt for BoxShape {
    fn cutout(self, corner: Corner, cutout: Cutout) -> Self {
        let base_corners = match self {
            Self::Rect { corners } => corners,
            Self::None => [CornerSpec::SQUARE; 4],
            other => return other,
        };
        if let Cutout::Circle { diameter, gap, hug_deg, .. } = cutout
            && hug_deg <= 90.01
        {
            let r = clean_non_neg(diameter) * 0.5 + clean_non_neg(gap);
            return Self::Rect { corners: base_corners }.corner(corner, CornerSpec::scoop(r));
        }

        let mut verts = Vec::with_capacity(8);
        let corner_pt = |c: Corner| -> (DimCoord, DimCoord) {
            match c {
                Corner::TopLeft => (px(0.0), px(0.0)),
                Corner::TopRight => (pct(100.0), px(0.0)),
                Corner::BottomRight => (pct(100.0), pct(100.0)),
                Corner::BottomLeft => (px(0.0), pct(100.0)),
            }
        };
        for (c, &spec) in Corner::ALL.into_iter().zip(base_corners.iter()) {
            if c == corner {
                push_cutout_vertices(&mut verts, c, cutout);
            } else {
                let (x, y) = corner_pt(c);
                verts.push(corner_vertex(x, y, spec));
            }
        }
        Self::RoundedPolygon(verts.into())
    }

    fn edge_notch(self, side: Side, notch: EdgeNotch) -> Self {
        let base_corners = match self {
            Self::Rect { corners } => corners,
            Self::None => [CornerSpec::SQUARE; 4],
            other => return other,
        };
        let hw = clean_non_neg(notch.width) * 0.5;
        let d = clean_non_neg(notch.depth);
        let r = clean_non_neg(notch.radius);
        if hw <= 0.0 || d <= 0.0 {
            return Self::Rect { corners: base_corners };
        }
        let pos = notch.position;
        let mut verts = Vec::with_capacity(8);
        let push_corner = |out: &mut Vec<PolyVertex>, x: DimCoord, y: DimCoord, idx: usize| {
            out.push(corner_vertex(x, y, base_corners[idx]));
        };

        push_corner(&mut verts, px(0.0), px(0.0), 0);
        if side == Side::Top {
            verts.push(PolyVertex::new(pos - px(hw + r * 0.5), px(0.0)).with_radius(r * 0.5));
            verts.push(PolyVertex::new(pos - px(hw), px(d)).with_radius(r));
            verts.push(PolyVertex::new(pos + px(hw), px(d)).with_radius(r));
            verts.push(PolyVertex::new(pos + px(hw + r * 0.5), px(0.0)).with_radius(r * 0.5));
        }
        push_corner(&mut verts, pct(100.0), px(0.0), 1);
        if side == Side::Right {
            verts.push(PolyVertex::new(pct(100.0), pos - px(hw + r * 0.5)).with_radius(r * 0.5));
            verts.push(PolyVertex::new(pct(100.0) - px(d), pos - px(hw)).with_radius(r));
            verts.push(PolyVertex::new(pct(100.0) - px(d), pos + px(hw)).with_radius(r));
            verts.push(PolyVertex::new(pct(100.0), pos + px(hw + r * 0.5)).with_radius(r * 0.5));
        }
        push_corner(&mut verts, pct(100.0), pct(100.0), 2);
        if side == Side::Bottom {
            verts.push(PolyVertex::new(pos + px(hw + r * 0.5), pct(100.0)).with_radius(r * 0.5));
            verts.push(PolyVertex::new(pos + px(hw), pct(100.0) - px(d)).with_radius(r));
            verts.push(PolyVertex::new(pos - px(hw), pct(100.0) - px(d)).with_radius(r));
            verts.push(PolyVertex::new(pos - px(hw + r * 0.5), pct(100.0)).with_radius(r * 0.5));
        }
        push_corner(&mut verts, px(0.0), pct(100.0), 3);
        if side == Side::Left {
            verts.push(PolyVertex::new(px(0.0), pos + px(hw + r * 0.5)).with_radius(r * 0.5));
            verts.push(PolyVertex::new(px(d), pos + px(hw)).with_radius(r));
            verts.push(PolyVertex::new(px(d), pos - px(hw)).with_radius(r));
            verts.push(PolyVertex::new(px(0.0), pos - px(hw + r * 0.5)).with_radius(r * 0.5));
        }
        Self::RoundedPolygon(verts.into())
    }

    fn callout(self, side: Side, callout: Callout) -> Self {
        let base_corners = match self {
            Self::Rect { corners } => corners,
            Self::None => [CornerSpec::SQUARE; 4],
            other => return other,
        };
        let hw = clean_non_neg(callout.width) * 0.5;
        let h = clean_non_neg(callout.height);
        let r = clean_non_neg(callout.radius);
        if hw <= 0.0 || h <= 0.0 {
            return Self::Rect { corners: base_corners };
        }
        let pos = callout.position;
        let (top_y, right_x, bot_y, left_x) = match side {
            Side::Top => (px(h), pct(100.0), pct(100.0), px(0.0)),
            Side::Right => (px(0.0), pct(100.0) - px(h), pct(100.0), px(0.0)),
            Side::Bottom => (px(0.0), pct(100.0), pct(100.0) - px(h), px(0.0)),
            Side::Left => (px(0.0), pct(100.0), pct(100.0), px(h)),
        };
        let mut verts = Vec::with_capacity(7);

        verts.push(corner_vertex(left_x, top_y, base_corners[0]));
        if side == Side::Top {
            verts.push(PolyVertex::new(pos - px(hw), top_y).with_radius(r));
            verts.push(PolyVertex::new(pos, px(0.0)).with_radius(r));
            verts.push(PolyVertex::new(pos + px(hw), top_y).with_radius(r));
        }
        verts.push(corner_vertex(right_x, top_y, base_corners[1]));
        if side == Side::Right {
            verts.push(PolyVertex::new(right_x, pos - px(hw)).with_radius(r));
            verts.push(PolyVertex::new(pct(100.0), pos).with_radius(r));
            verts.push(PolyVertex::new(right_x, pos + px(hw)).with_radius(r));
        }
        verts.push(corner_vertex(right_x, bot_y, base_corners[2]));
        if side == Side::Bottom {
            verts.push(PolyVertex::new(pos + px(hw), bot_y).with_radius(r));
            verts.push(PolyVertex::new(pos, pct(100.0)).with_radius(r));
            verts.push(PolyVertex::new(pos - px(hw), bot_y).with_radius(r));
        }
        verts.push(corner_vertex(left_x, bot_y, base_corners[3]));
        if side == Side::Left {
            verts.push(PolyVertex::new(left_x, pos + px(hw)).with_radius(r));
            verts.push(PolyVertex::new(px(0.0), pos).with_radius(r));
            verts.push(PolyVertex::new(left_x, pos - px(hw)).with_radius(r));
        }
        Self::RoundedPolygon(verts.into())
    }

    #[inline]
    fn contains_point(&self, px: f32, py: f32, w: f32, h: f32) -> bool {
        box_shape_contains_point(self, px, py, w, h)
    }

    #[inline]
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        lerp_box_shape(self, to, t)
    }
}

/// `PolyVertex::smoothing` preserving a [`CornerKind::Squircle`] base corner on polygon lowering.
#[inline]
fn corner_smoothing(spec: CornerSpec) -> f32 {
    if matches!(spec.kind, CornerKind::Squircle) { 1.0 } else { 0.0 }
}

/// Polygon vertex at `(x, y)` keeping a base rect corner's radius and squircle smoothing.
#[inline]
fn corner_vertex(x: DimCoord, y: DimCoord, spec: CornerSpec) -> PolyVertex {
    PolyVertex::new(x, y).with_radius(spec.radius.px).with_smoothing(corner_smoothing(spec))
}

/// Maps a local top-left corner offset `(u, v)` (where `u` is along the incoming edge toward
/// the corner and `v` is along the outgoing edge away from the corner in clockwise order) onto
/// the target box [`Corner`].
#[inline]
fn map_corner_offset(corner: Corner, a: f32, b: f32) -> (DimCoord, DimCoord) {
    match corner {
        // TopLeft: incoming from Left (0, H) -> (0, 0) -> outgoing Top (W, 0)
        // Here `a` = x from left, `b` = y from top.
        Corner::TopLeft => (px(a), px(b)),
        // TopRight: rotate 90° CW around box: (a, b) -> (100% - b, a)
        Corner::TopRight => (pct(100.0) - px(b), px(a)),
        // BottomRight: rotate 180°: (a, b) -> (100% - a, 100% - b)
        Corner::BottomRight => (pct(100.0) - px(a), pct(100.0) - px(b)),
        // BottomLeft: rotate 270° CW: (a, b) -> (b, 100% - a)
        Corner::BottomLeft => (px(b), pct(100.0) - px(a)),
    }
}

fn push_cutout_vertices(out: &mut Vec<PolyVertex>, corner: Corner, cutout: Cutout) {
    match cutout {
        Cutout::Circle { diameter, gap, hug_deg, smoothing } => {
            let r = clean_non_neg(diameter) * 0.5 + clean_non_neg(gap);
            if r <= 0.0 {
                let (x, y) = map_corner_offset(corner, 0.0, 0.0);
                out.push(PolyVertex::new(x, y));
                return;
            }
            let hug_rad = hug_deg.clamp(90.0, 180.0).to_radians();
            let psi = hug_rad * 0.5;
            let t = r * (psi * 0.5).tan();
            let (sin_p, cos_p) = (FRAC_PI_4 + psi).sin_cos();

            // Circle center on the 45° diagonal so V0 lies exactly on x = 0 (and V3 on y = 0).
            // At hug_deg = 180° (psi = pi/2), o = r * sqrt(2) = c, giving the exact 4 vertices:
            // (0, c), (c, 2c), (2c, c), (c, 0).
            let (v0, v1, v2, v3) = if (hug_deg - 180.0).abs() < 1e-3 {
                let c = r * SQRT_2;
                ((0.0, c), (c, 2.0 * c), (2.0 * c, c), (c, 0.0))
            } else {
                let o = t * sin_p - r * cos_p;
                let t0x = o + r * cos_p;
                let t0y = o + r * sin_p;
                let dir_x = sin_p;
                let dir_y = -cos_p;
                let v0 = (0.0, t0y - t * dir_y);
                let v1 = (t0x + t * dir_x, t0y + t * dir_y);
                let v2 = (v1.1, v1.0);
                let v3 = (v0.1, v0.0);
                (v0, v1, v2, v3)
            };

            for (a, b) in [v0, v1, v2, v3] {
                let (x, y) = map_corner_offset(corner, a, b);
                out.push(PolyVertex::new(x, y).with_radius(r).with_smoothing(smoothing));
            }
        }
        Cutout::Rect { width, height, radius, gap } => {
            let cw = clean_non_neg(width) + clean_non_neg(gap);
            let ch = clean_non_neg(height) + clean_non_neg(gap);
            let r = clean_non_neg(radius);
            if cw <= 0.0 || ch <= 0.0 {
                let (x, y) = map_corner_offset(corner, 0.0, 0.0);
                out.push(PolyVertex::new(x, y));
                return;
            }
            for (a, b) in [(0.0, ch), (cw, ch), (cw, 0.0)] {
                let (x, y) = map_corner_offset(corner, a, b);
                out.push(PolyVertex::new(x, y).with_radius(r));
            }
        }
    }
}
