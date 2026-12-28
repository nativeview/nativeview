//! Single-source zero-allocation geometry kernel for [`BoxShape`] & [`BoxShapeView`]:
//! - Per-corner `CornerKind` (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`, `Superellipse`)
//! - `RoundedPolygon` with water-filling edge-budget fillet clamping and G2 clothoid smoothing
//! - Positive/negative normal offsetting (`inset_px`) for inner borders & concentric focus outlines
//! - Exact zero-allocation curved-path point-in-shape hit-testing (EvenOdd winding over cubics)

use nativeview_tables::shape::{
    BoxShape, BoxShapeView, CornerSpec, DimCoord, ShapeCmd, ShapeCmdsView, ShapeFillRule,
};
use nativeview_tables::tables::MaskImageView;

use crate::shape::corner::{KAPPA_90, emit_rect_corners};
use crate::shape::polygon::{emit_rounded_polygon_iter, emit_rounded_polygon_view};
use crate::shape::squircle::PathVerb;

/// Resolves the CSS Shapes Level 1 pixel radius for a circle `radius` percentage on box `(w, h)`
/// (reference length `hypot(w, h) / sqrt(2)`).
#[inline]
pub fn resolve_circle_radius_px(w: f32, h: f32, norm_radius: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || !norm_radius.is_finite() || norm_radius <= 0.0 {
        return 0.0;
    }
    norm_radius * (w * w + h * h).sqrt() * core::f32::consts::FRAC_1_SQRT_2
}

/// Maximum cubic subdivision depth for exact zero-alloc hit-testing (`2^4 = 16` segments/cubic).
const HIT_CUBIC_STEPS: usize = 16;

#[inline]
fn resolve_box_valid(x: f32, y: f32, w: f32, h: f32) -> bool {
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

/// Emits closed clockwise [`PathVerb`]s (`MoveTo`, `LineTo`, `CubicTo`, `Close`) for `shape`
/// anchored at `(x, y, w, h)` with optional signed `inset_px` (`> 0` shrinks inward for inner
/// borders/clips, `< 0` expands outward for focus outlines).
///
/// `BoxShape::Path` ignores `inset_px`: arbitrary curves have no exact normal offset, so the path
/// is emitted as authored. Rounded polygons whose inward offset collapses (inset past the
/// polygon's inner width) emit nothing rather than an inverted contour.
///
/// Performs **zero heap allocations** for all `Rect`, `Capsule`, `Circle`, `Ellipse`, `Inset`,
/// `Path`, and `RoundedPolygon` shapes with `<= 64` vertices.
pub fn emit_box_shape(
    shape: &BoxShape,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    if !resolve_box_valid(x, y, w, h) || !inset_px.is_finite() {
        return;
    }
    match shape {
        BoxShape::None => {}
        BoxShape::Rect { corners } => emit_rect_corners(x, y, w, h, *corners, inset_px, emit),
        BoxShape::Capsule => {
            let r = (w.min(h) * 0.5).max(0.0);
            emit_rect_corners(x, y, w, h, [CornerSpec::round(r); 4], inset_px, emit);
        }
        BoxShape::Circle { cx, cy, radius } => {
            emit_circle(x, y, w, h, *cx, *cy, *radius, inset_px, emit);
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            emit_ellipse(x, y, w, h, *cx, *cy, *rx, *ry, inset_px, emit);
        }
        BoxShape::Inset { top, right, bottom, left, corners } => {
            emit_inset(x, y, w, h, *top, *right, *bottom, *left, *corners, inset_px, emit);
        }
        BoxShape::RoundedPolygon(verts) => {
            emit_rounded_polygon_iter(x, y, w, h, inset_px, verts.len(), |i| verts[i], emit);
        }
        BoxShape::Path(cmds) => emit_path_slice(x, y, w, h, cmds, emit),
    }
}

/// Zero-copy [`BoxShapeView`] counterpart of [`emit_box_shape`].
pub fn emit_box_shape_view(
    shape: BoxShapeView<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    if !resolve_box_valid(x, y, w, h) || !inset_px.is_finite() {
        return;
    }
    match shape {
        BoxShapeView::None => {}
        BoxShapeView::Rect { corners } => emit_rect_corners(x, y, w, h, corners, inset_px, emit),
        BoxShapeView::Capsule => {
            let r = (w.min(h) * 0.5).max(0.0);
            emit_rect_corners(x, y, w, h, [CornerSpec::round(r); 4], inset_px, emit);
        }
        BoxShapeView::Circle { cx, cy, radius } => {
            emit_circle(x, y, w, h, cx, cy, radius, inset_px, emit);
        }
        BoxShapeView::Ellipse { cx, cy, rx, ry } => {
            emit_ellipse(x, y, w, h, cx, cy, rx, ry, inset_px, emit);
        }
        BoxShapeView::Inset { top, right, bottom, left, corners } => {
            emit_inset(x, y, w, h, top, right, bottom, left, corners, inset_px, emit);
        }
        BoxShapeView::RoundedPolygon(verts) => {
            emit_rounded_polygon_view(x, y, w, h, inset_px, verts, emit);
        }
        BoxShapeView::Path(cmds) => emit_path_view(x, y, w, h, cmds, emit),
    }
}

/// Evaluates whether local point `(px, py)` inside a box `(0..w, 0..h)` lies within `shape`.
///
/// Exact over circular arcs, G2 squircles, scoops, bevels, notches, rounded polygons, and paths,
/// with **zero heap allocations** for all shapes (`<= 64` polygon vertices).
#[inline]
pub fn box_shape_contains_point(shape: &BoxShape, px: f32, py: f32, w: f32, h: f32) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    if shape.is_none() {
        return px >= 0.0 && px <= w && py >= 0.0 && py <= h;
    }
    let mut hit = RayCastHit::new(px, py, shape.fill_rule());
    emit_box_shape(shape, 0.0, 0.0, w, h, 0.0, |v| hit.feed(v));
    hit.finish()
}

/// Zero-copy [`BoxShapeView`] counterpart of [`box_shape_contains_point`].
#[inline]
pub fn box_shape_view_contains_point(
    shape: BoxShapeView<'_>,
    px: f32,
    py: f32,
    w: f32,
    h: f32,
) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    if shape.is_none() {
        return px >= 0.0 && px <= w && py >= 0.0 && py <= h;
    }
    let fill_rule = match shape {
        BoxShapeView::Path(cmds) => cmds.fill_rule(),
        _ => ShapeFillRule::EvenOdd,
    };
    let mut hit = RayCastHit::new(px, py, fill_rule);
    emit_box_shape_view(shape, 0.0, 0.0, w, h, 0.0, |v| hit.feed(v));
    hit.finish()
}

/// Zero-allocation exact point-in-shape check for a stack-resident [`nativeview_tables::shape::RectShape`]
/// (`Rect` or `Inset` with per-corner `CornerKind`, including concentric, squircle, bevel, scoop, notch).
#[inline]
pub fn rect_shape_contains_point(
    shape: nativeview_tables::shape::RectShape,
    px: f32,
    py: f32,
    w: f32,
    h: f32,
) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    let mut hit = RayCastHit::new(px, py, ShapeFillRule::EvenOdd);
    match shape.insets {
        None => emit_rect_corners(0.0, 0.0, w, h, shape.corners, 0.0, |v| hit.feed(v)),
        Some([top, right, bottom, left]) => {
            emit_inset(0.0, 0.0, w, h, top, right, bottom, left, shape.corners, 0.0, |v| {
                hit.feed(v)
            });
        }
    }
    hit.finish()
}

/// Evaluates whether local point `(px, py)` inside a node box `(0..w, 0..h)` survives `mask`
/// hit-testing with **zero heap allocations**.
///
/// - For [`MaskImageView::Cutout`]: rejects points outside `[0..w] × [0..h]` when `clip_to_box` is
///   `true`, and rejects any point that falls inside any punched-out cutout shape.
/// - For gradient and image masks (`Linear`, `Radial`, `Conic`, `Image`): returns `true` for any
///   finite point and positive box size (alpha/luminance masks do not punch geometric holes).
#[inline]
pub fn mask_image_view_contains_point(
    mask: &MaskImageView<'_>,
    px: f32,
    py: f32,
    w: f32,
    h: f32,
) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    match mask {
        MaskImageView::Cutout { clip_to_box, shapes, .. } => {
            if *clip_to_box && (px < 0.0 || px > w || py < 0.0 || py > h) {
                return false;
            }
            for shape in shapes.iter() {
                if box_shape_view_contains_point(shape, px, py, w, h) {
                    return false;
                }
            }
            true
        }
        MaskImageView::Linear { .. }
        | MaskImageView::Radial { .. }
        | MaskImageView::Conic { .. }
        | MaskImageView::Image { .. } => true,
    }
}

// -------------------------------------------------------------------------------------------------
// Circle, Ellipse, Inset, and Rect with per-corner CornerKind
// -------------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn emit_circle(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: DimCoord,
    cy: DimCoord,
    radius: DimCoord,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let r_pct = resolve_circle_radius_px(w, h, radius.pct);
    let r = (r_pct + radius.px - inset_px).max(0.0);
    if r <= 0.0 {
        return;
    }
    emit_oval(x + cx.resolve(w), y + cy.resolve(h), r, r, emit);
}

#[allow(clippy::too_many_arguments)]
fn emit_ellipse(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: DimCoord,
    cy: DimCoord,
    rx: DimCoord,
    ry: DimCoord,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let rx_px = (rx.resolve(w) - inset_px).max(0.0);
    let ry_px = (ry.resolve(h) - inset_px).max(0.0);
    if rx_px <= 0.0 || ry_px <= 0.0 {
        return;
    }
    emit_oval(x + cx.resolve(w), y + cy.resolve(h), rx_px, ry_px, emit);
}

fn emit_oval(cx: f32, cy: f32, rx: f32, ry: f32, mut emit: impl FnMut(PathVerb)) {
    let kx = rx * KAPPA_90;
    let ky = ry * KAPPA_90;
    emit(PathVerb::MoveTo(cx, cy - ry));
    emit(PathVerb::CubicTo { c1x: cx + kx, c1y: cy - ry, c2x: cx + rx, c2y: cy - ky, x: cx + rx, y: cy });
    emit(PathVerb::CubicTo { c1x: cx + rx, c1y: cy + ky, c2x: cx + kx, c2y: cy + ry, x: cx, y: cy + ry });
    emit(PathVerb::CubicTo { c1x: cx - kx, c1y: cy + ry, c2x: cx - rx, c2y: cy + ky, x: cx - rx, y: cy });
    emit(PathVerb::CubicTo { c1x: cx - rx, c1y: cy - ky, c2x: cx - kx, c2y: cy - ry, x: cx, y: cy - ry });
    emit(PathVerb::Close);
}

#[allow(clippy::too_many_arguments)]
fn emit_inset(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    top: DimCoord,
    right: DimCoord,
    bottom: DimCoord,
    left: DimCoord,
    corners: [CornerSpec; 4],
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let l = left.resolve(w);
    let r = right.resolve(w);
    let t = top.resolve(h);
    let b = bottom.resolve(h);
    let iw = (w - l - r).max(0.0);
    let ih = (h - t - b).max(0.0);
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    emit_rect_corners(x + l, y + t, iw, ih, corners, inset_px, emit);
}

// -------------------------------------------------------------------------------------------------
// Arbitrary ShapeCmd Path emission (promotes QuadTo -> CubicTo so hosts only need 4 verbs)
// -------------------------------------------------------------------------------------------------

fn emit_path_slice(x: f32, y: f32, w: f32, h: f32, cmds: &[ShapeCmd], mut emit: impl FnMut(PathVerb)) {
    let (mut cur, mut start) = ((x, y), (x, y));
    for &cmd in cmds {
        emit_one_cmd(cmd, x, y, w, h, &mut cur, &mut start, &mut emit);
    }
}

fn emit_path_view(x: f32, y: f32, w: f32, h: f32, cmds: ShapeCmdsView<'_>, mut emit: impl FnMut(PathVerb)) {
    let (mut cur, mut start) = ((x, y), (x, y));
    cmds.for_each(|cmd| emit_one_cmd(cmd, x, y, w, h, &mut cur, &mut start, &mut emit));
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn emit_one_cmd(
    cmd: ShapeCmd,
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    cur: &mut (f32, f32),
    subpath_start: &mut (f32, f32),
    emit: &mut impl FnMut(PathVerb),
) {
    match cmd {
        ShapeCmd::MoveTo(x, y) => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            *subpath_start = p;
            emit(PathVerb::MoveTo(p.0, p.1));
        }
        ShapeCmd::LineTo(x, y) => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            emit(PathVerb::LineTo(p.0, p.1));
        }
        ShapeCmd::QuadTo { cx, cy, x, y } => {
            let qx = ox + cx.resolve(w);
            let qy = oy + cy.resolve(h);
            let ex = ox + x.resolve(w);
            let ey = oy + y.resolve(h);
            // Exact degree elevation from quadratic `(cur, q, e)` to cubic.
            let c1x = cur.0 + (2.0 / 3.0) * (qx - cur.0);
            let c1y = cur.1 + (2.0 / 3.0) * (qy - cur.1);
            let c2x = ex + (2.0 / 3.0) * (qx - ex);
            let c2y = ey + (2.0 / 3.0) * (qy - ey);
            *cur = (ex, ey);
            emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
        }
        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            emit(PathVerb::CubicTo {
                c1x: ox + c1x.resolve(w),
                c1y: oy + c1y.resolve(h),
                c2x: ox + c2x.resolve(w),
                c2y: oy + c2y.resolve(h),
                x: p.0,
                y: p.1,
            });
        }
        ShapeCmd::Close => {
            *cur = *subpath_start;
            emit(PathVerb::Close);
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Exact zero-allocation EvenOdd ray-cast hit-tester over PathVerb streams
// -------------------------------------------------------------------------------------------------

struct RayCastHit {
    px: f32,
    py: f32,
    start: (f32, f32),
    cur: (f32, f32),
    has_subpath: bool,
    fill_rule: ShapeFillRule,
    winding: i32,
}

impl RayCastHit {
    #[inline]
    const fn new(px: f32, py: f32, fill_rule: ShapeFillRule) -> Self {
        Self {
            px,
            py,
            start: (0.0, 0.0),
            cur: (0.0, 0.0),
            has_subpath: false,
            fill_rule,
            winding: 0,
        }
    }

    #[inline]
    fn test_segment(&mut self, a: (f32, f32), b: (f32, f32)) {
        if (a.1 > self.py) != (b.1 > self.py) {
            let x_cross = a.0 + (self.py - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if self.px < x_cross {
                if b.1 > a.1 {
                    self.winding += 1;
                } else {
                    self.winding -= 1;
                }
            }
        }
    }

    #[inline]
    fn feed(&mut self, verb: PathVerb) {
        match verb {
            PathVerb::MoveTo(x, y) => {
                if self.has_subpath {
                    self.test_segment(self.cur, self.start);
                }
                self.start = (x, y);
                self.cur = (x, y);
                self.has_subpath = true;
            }
            PathVerb::LineTo(x, y) => {
                if !self.has_subpath {
                    self.start = self.cur;
                    self.has_subpath = true;
                }
                let next = (x, y);
                self.test_segment(self.cur, next);
                self.cur = next;
            }
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                if !self.has_subpath {
                    self.start = self.cur;
                    self.has_subpath = true;
                }
                let p0 = self.cur;
                let p3 = (x, y);
                // Fast vertical bounding-box reject before sampling the cubic.
                let min_y = p0.1.min(c1y).min(c2y).min(p3.1);
                let max_y = p0.1.max(c1y).max(c2y).max(p3.1);
                if self.py >= min_y && self.py <= max_y {
                    let mut prev = p0;
                    let inv = 1.0 / (HIT_CUBIC_STEPS as f32);
                    for s in 1..=HIT_CUBIC_STEPS {
                        let t = (s as f32) * inv;
                        let mt = 1.0 - t;
                        let mt2 = mt * mt;
                        let t2 = t * t;
                        let nx = mt2 * mt * p0.0
                            + 3.0 * mt2 * t * c1x
                            + 3.0 * mt * t2 * c2x
                            + t2 * t * p3.0;
                        let ny = mt2 * mt * p0.1
                            + 3.0 * mt2 * t * c1y
                            + 3.0 * mt * t2 * c2y
                            + t2 * t * p3.1;
                        let next = (nx, ny);
                        self.test_segment(prev, next);
                        prev = next;
                    }
                }
                self.cur = p3;
            }
            PathVerb::Close => {
                if self.has_subpath {
                    self.test_segment(self.cur, self.start);
                    self.cur = self.start;
                    self.has_subpath = false;
                }
            }
        }
    }

    #[inline]
    fn finish(mut self) -> bool {
        if self.has_subpath {
            self.test_segment(self.cur, self.start);
        }
        match self.fill_rule {
            ShapeFillRule::EvenOdd => (self.winding & 1) != 0,
            ShapeFillRule::NonZero => self.winding != 0,
        }
    }
}
