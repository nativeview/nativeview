//! Direct IR constructors and per-corner/vertex mutators on [`BoxShape`].
//!
//! High-level cutout/notch/callout lowering, path emission, hit-testing, and morphing live in
//! `nativeview_engine::shape`.

use core::f32::consts::PI;
use std::sync::Arc;

use crate::shape::types::{BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd};
use crate::tables::resources::MAX_ITEMS;

#[inline]
fn clean_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

impl BoxShape {
    /// Uniform circular rounded rectangle (`radius` accepts `f32` px or `DimCoord`).
    #[inline]
    pub fn rect(radius: impl Into<DimCoord>) -> Self {
        Self::Rect { corners: [CornerSpec::round(radius); 4] }
    }

    /// Rectangle with explicit per-corner specifications `[TL, TR, BR, BL]`.
    #[inline]
    pub const fn corners(tl: CornerSpec, tr: CornerSpec, br: CornerSpec, bl: CornerSpec) -> Self {
        Self::Rect { corners: [tl, tr, br, bl] }
    }

    /// Uniform G2 continuous squircle rectangle.
    #[inline]
    pub fn squircle(radius: impl Into<DimCoord>) -> Self {
        Self::Rect { corners: [CornerSpec::squircle(radius); 4] }
    }

    /// Uniform concave circular scoop rectangle.
    #[inline]
    pub fn scoop(radius: impl Into<DimCoord>) -> Self {
        Self::Rect { corners: [CornerSpec::scoop(radius); 4] }
    }

    /// Uniform chamfered (`bevel`) rectangle.
    #[inline]
    pub fn bevel(radius: impl Into<DimCoord>) -> Self {
        Self::Rect { corners: [CornerSpec::bevel(radius); 4] }
    }

    /// Uniform 90° notched-corner rectangle.
    #[inline]
    pub fn notch(radius: impl Into<DimCoord>) -> Self {
        Self::Rect { corners: [CornerSpec::notch(radius); 4] }
    }

    /// Full pill / stadium shape.
    #[inline]
    pub const fn capsule() -> Self {
        Self::Capsule
    }

    /// Responsive circle (`cx, cy, radius`).
    #[inline]
    pub fn circle(
        cx: impl Into<DimCoord>,
        cy: impl Into<DimCoord>,
        radius: impl Into<DimCoord>,
    ) -> Self {
        let r = radius.into();
        Self::Circle {
            cx: cx.into(),
            cy: cy.into(),
            radius: DimCoord::new(r.pct.max(0.0), r.px.max(0.0)),
        }
    }

    /// Responsive ellipse (`cx, cy, rx, ry`).
    #[inline]
    pub fn ellipse(
        cx: impl Into<DimCoord>,
        cy: impl Into<DimCoord>,
        rx: impl Into<DimCoord>,
        ry: impl Into<DimCoord>,
    ) -> Self {
        let rx = rx.into();
        let ry = ry.into();
        Self::Ellipse {
            cx: cx.into(),
            cy: cy.into(),
            rx: DimCoord::new(rx.pct.max(0.0), rx.px.max(0.0)),
            ry: DimCoord::new(ry.pct.max(0.0), ry.px.max(0.0)),
        }
    }

    /// Responsive inset rectangle with uniform corner radius.
    #[inline]
    pub fn inset(
        top: impl Into<DimCoord>,
        right: impl Into<DimCoord>,
        bottom: impl Into<DimCoord>,
        left: impl Into<DimCoord>,
        radius: impl Into<DimCoord>,
    ) -> Self {
        Self::Inset {
            top: top.into(),
            right: right.into(),
            bottom: bottom.into(),
            left: left.into(),
            corners: [CornerSpec::round(radius); 4],
        }
    }

    /// Closed polygon from vertices (`(DimCoord, DimCoord)` or [`PolyVertex`]).
    /// Chain [`.round(r)`](Self::round) or [`.vertex_round(i, r)`](Self::vertex_round) to round vertices.
    pub fn polygon<V: Into<PolyVertex>>(verts: impl IntoIterator<Item = V>) -> Self {
        let list: Arc<[PolyVertex]> = verts.into_iter().take(MAX_ITEMS).map(Into::into).collect();
        Self::RoundedPolygon(list)
    }

    /// Regular `sides`-sided convex polygon inscribed in the box with uniform vertex `radius`.
    pub fn regular_polygon(sides: u32, radius: f32) -> Self {
        let n = sides.clamp(3, 64) as usize;
        let r = clean_non_neg(radius);
        let mut verts = Vec::with_capacity(n);
        for i in 0..n {
            let angle = -PI * 0.5 + (2.0 * PI * i as f32) / (n as f32);
            let (sin_a, cos_a) = angle.sin_cos();
            verts.push(
                PolyVertex::new(DimCoord::frac(0.5 + 0.5 * cos_a), DimCoord::frac(0.5 + 0.5 * sin_a))
                    .with_radius(r),
            );
        }
        Self::RoundedPolygon(verts.into())
    }

    /// Custom responsive path from [`ShapeCmd`]s.
    pub fn path(cmds: impl IntoIterator<Item = ShapeCmd>) -> Self {
        let list: Arc<[ShapeCmd]> = cmds.into_iter().take(MAX_ITEMS).collect();
        Self::Path(list)
    }

    /// Applies `kind` to every corner of a `Rect` or `Inset` shape.
    #[inline]
    pub fn corner_shape(mut self, kind: CornerKind) -> Self {
        match &mut self {
            Self::Rect { corners } | Self::Inset { corners, .. } => {
                for c in corners.iter_mut() {
                    c.kind = kind;
                }
            }
            _ => {}
        }
        self
    }

    /// Overrides one corner (`TopLeft`, `TopRight`, `BottomRight`, `BottomLeft`) of a `Rect` or `Inset`.
    #[inline]
    pub fn corner(mut self, which: Corner, spec: CornerSpec) -> Self {
        match &mut self {
            Self::Rect { corners } | Self::Inset { corners, .. } => {
                corners[which as usize] = spec;
            }
            _ => {}
        }
        self
    }

    /// Overrides the top-left corner of a `Rect` or `Inset`.
    #[inline]
    pub fn top_left(self, spec: CornerSpec) -> Self {
        self.corner(Corner::TopLeft, spec)
    }

    /// Overrides the top-right corner of a `Rect` or `Inset`.
    #[inline]
    pub fn top_right(self, spec: CornerSpec) -> Self {
        self.corner(Corner::TopRight, spec)
    }

    /// Overrides the bottom-right corner of a `Rect` or `Inset`.
    #[inline]
    pub fn bottom_right(self, spec: CornerSpec) -> Self {
        self.corner(Corner::BottomRight, spec)
    }

    /// Overrides the bottom-left corner of a `Rect` or `Inset`.
    #[inline]
    pub fn bottom_left(self, spec: CornerSpec) -> Self {
        self.corner(Corner::BottomLeft, spec)
    }

    /// Sets uniform vertex rounding `radius` (logical px) on a [`BoxShape::RoundedPolygon`].
    pub fn round(self, radius: f32) -> Self {
        let r = clean_non_neg(radius);
        match self {
            Self::RoundedPolygon(verts) => {
                let updated: Arc<[PolyVertex]> =
                    verts.iter().map(|&v| v.with_radius(r)).collect();
                Self::RoundedPolygon(updated)
            }
            other => other,
        }
    }

    /// Sets rounding `radius` (logical px) for vertex `index` on a [`BoxShape::RoundedPolygon`].
    pub fn vertex_round(self, index: usize, radius: f32) -> Self {
        let r = clean_non_neg(radius);
        match self {
            Self::RoundedPolygon(verts) => {
                let mut vec = verts.to_vec();
                if let Some(v) = vec.get_mut(index) {
                    *v = v.with_radius(r);
                }
                Self::RoundedPolygon(vec.into())
            }
            other => other,
        }
    }

    /// Sets uniform G2 corner smoothing (`0.0..=1.0`) on a [`BoxShape::RoundedPolygon`].
    pub fn smoothing(self, smoothing: f32) -> Self {
        match self {
            Self::RoundedPolygon(verts) => {
                let updated: Arc<[PolyVertex]> =
                    verts.iter().map(|&v| v.with_smoothing(smoothing)).collect();
                Self::RoundedPolygon(updated)
            }
            other => other,
        }
    }
}
