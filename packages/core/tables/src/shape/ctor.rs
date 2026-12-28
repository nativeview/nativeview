//! Direct IR constructors and per-corner/vertex mutators on [`BoxShape`].
//!
//! High-level cutout/notch/callout lowering, path emission, hit-testing, and morphing live in
//! `nativeview_engine::shape`.

use core::f32::consts::PI;
use std::sync::Arc;

use nativeview_abi::svg_path::{
    MAX_SVG_PATH_INPUT_BYTES, SvgPathCmd, SvgPathParseStatus, parse_svg_path_with_status,
};

use crate::shape::types::{
    BoxShape, Corner, CornerKind, CornerSpec, DimCoord, PolyVertex, ShapeCmd, ShapeFillRule,
    ShapePath,
};
use crate::tables::resources::MAX_ITEMS;

use nativeview_abi::finite_non_neg_f32 as clean_non_neg;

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

    /// Custom responsive path from [`ShapeCmd`]s (`EvenOdd` fill rule).
    pub fn path(cmds: impl IntoIterator<Item = ShapeCmd>) -> Self {
        Self::path_with_rule(cmds, ShapeFillRule::EvenOdd)
    }

    /// Custom responsive path from [`ShapeCmd`]s with an explicit [`ShapeFillRule`].
    pub fn path_with_rule(
        cmds: impl IntoIterator<Item = ShapeCmd>,
        fill_rule: ShapeFillRule,
    ) -> Self {
        let list: Arc<[ShapeCmd]> = cmds.into_iter().take(MAX_ITEMS).collect();
        if list.is_empty() {
            return Self::None;
        }
        Self::Path(ShapePath { cmds: list, fill_rule })
    }

    /// Parses an SVG path data string (optionally prefixed with `evenodd,` or `nonzero,`, matching
    /// CSS `clip-path: path(...)` whose default fill rule is `nonzero`) into a pixel-space
    /// [`BoxShape::Path`]. Rejects malformed, truncated/capped, missing-moveto, or degenerate
    /// inputs with [`BoxShape::None`].
    pub fn from_svg_path(d: &str) -> Self {
        let mut body = d.trim();
        let mut rule = ShapeFillRule::NonZero;
        if let Some((prefix, rest)) = body.split_once(',') {
            let p = prefix.trim();
            if p.eq_ignore_ascii_case("evenodd") {
                rule = ShapeFillRule::EvenOdd;
                body = rest.trim();
            } else if p.eq_ignore_ascii_case("nonzero") {
                rule = ShapeFillRule::NonZero;
                body = rest.trim();
            }
        }
        Self::from_svg_path_with_rule(body, rule)
    }

    /// Parses an SVG path data string (`d="..."`) with an explicit [`ShapeFillRule`].
    /// Strictly requires an initial `M`/`m` and rejects malformed or capped paths with
    /// [`BoxShape::None`].
    pub fn from_svg_path_with_rule(d: &str, fill_rule: ShapeFillRule) -> Self {
        let mut cmds = Vec::new();
        let mut has_draw = false;
        let (_, status) =
            parse_svg_path_with_status(d, MAX_SVG_PATH_INPUT_BYTES, MAX_ITEMS, true, |cmd| {
                let sc = match cmd {
                    SvgPathCmd::MoveTo(x, y) => ShapeCmd::MoveTo(DimCoord::px(x), DimCoord::px(y)),
                    SvgPathCmd::LineTo(x, y) => {
                        has_draw = true;
                        ShapeCmd::LineTo(DimCoord::px(x), DimCoord::px(y))
                    }
                    SvgPathCmd::QuadTo(cx, cy, x, y) => {
                        has_draw = true;
                        ShapeCmd::QuadTo {
                            cx: DimCoord::px(cx),
                            cy: DimCoord::px(cy),
                            x: DimCoord::px(x),
                            y: DimCoord::px(y),
                        }
                    }
                    SvgPathCmd::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                        has_draw = true;
                        ShapeCmd::CubicTo {
                            c1x: DimCoord::px(c1x),
                            c1y: DimCoord::px(c1y),
                            c2x: DimCoord::px(c2x),
                            c2y: DimCoord::px(c2y),
                            x: DimCoord::px(x),
                            y: DimCoord::px(y),
                        }
                    }
                    SvgPathCmd::Close => ShapeCmd::Close,
                };
                cmds.push(sc);
            });
        if status != SvgPathParseStatus::Complete || !has_draw || cmds.is_empty() {
            return Self::None;
        }
        Self::Path(ShapePath { cmds: Arc::from(cmds), fill_rule })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_svg_path_parses_all_commands_and_rejects_degenerate_inputs() {
        // Triangle + quadratic + cubic + elliptical arc + close.
        let shape = BoxShape::from_svg_path(
            "M 0 0 L 80 0 h 20 v 40 Q 100 80 60 80 C 40 80 20 60 20 40 A 20 20 0 0 1 0 20 Z",
        );
        let BoxShape::Path(path) = shape else {
            panic!("expected BoxShape::Path, got {shape:?}");
        };
        assert_eq!(path.fill_rule, ShapeFillRule::NonZero);
        assert!(path.cmds.iter().any(|c| matches!(c, ShapeCmd::MoveTo(..))));
        assert!(path.cmds.iter().any(|c| matches!(c, ShapeCmd::LineTo(..))));
        assert!(path.cmds.iter().any(|c| matches!(c, ShapeCmd::QuadTo { .. })));
        assert!(path.cmds.iter().any(|c| matches!(c, ShapeCmd::CubicTo { .. })));
        assert!(matches!(path.cmds.last(), Some(ShapeCmd::Close)));

        let eo = BoxShape::from_svg_path("evenodd, M 0 0 L 40 0 L 20 30 Z");
        assert_eq!(eo.fill_rule(), ShapeFillRule::EvenOdd);

        // Empty, whitespace, move-only, missing-moveto, and partial/malformed inputs yield BoxShape::None cleanly.
        for degenerate in [
            "",
            "   ",
            "M 10 20",
            "M 0 0 Z",
            "not-a-path",
            "L 10 20",
            "M 0 0 L 20 20 @garbage",
            "M 0 0 L 20",
        ] {
            assert_eq!(
                BoxShape::from_svg_path(degenerate),
                BoxShape::None,
                "degenerate/malformed input `{degenerate}` must return BoxShape::None"
            );
        }
        assert_eq!(BoxShape::path([]), BoxShape::None);
    }
}
