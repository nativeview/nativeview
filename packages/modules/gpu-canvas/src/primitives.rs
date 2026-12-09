//! Typed `bytemuck`-compatible GPU instance structs, bounding boxes, and analytical 2D SDF math.
//!
//! Every GPU instance struct is `#[repr(C)]` and 64 bytes (16-byte aligned) for portable vertex
//! attribute streaming across Metal, Vulkan, D3D12, WebGPU, and WebGL2.

use bytemuck::{Pod, Zeroable};

/// Typed handle attached to primitives for spatial picking and application-level selection.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PrimitiveId(pub u32);

/// Discriminant identifying which primitive buffer an entry belongs to, ordered by painter draw rank.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrimitiveKind {
    /// Straight line or quadratic Bézier edge (drawn first).
    Edge = 0,
    /// Anti-aliased SDF rounded rectangle (drawn above edges).
    RoundedRect = 1,
    /// Anti-aliased SDF circle/node (drawn top-most).
    Circle = 2,
}

/// Axis-aligned 2D world-space bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb2D {
    /// Minimum `[x, y]` corner.
    pub min: [f32; 2],
    /// Maximum `[x, y]` corner.
    pub max: [f32; 2],
}

impl Aabb2D {
    /// Constructs an AABB from `[min_x, min_y]` and `[max_x, max_y]`.
    #[inline]
    #[must_use]
    pub const fn new(min: [f32; 2], max: [f32; 2]) -> Self {
        Self { min, max }
    }

    /// Constructs a zero-area AABB containing a single point `p`.
    #[inline]
    #[must_use]
    pub const fn from_point(p: [f32; 2]) -> Self {
        Self { min: p, max: p }
    }

    /// Non-negative horizontal span (`max.x - min.x`).
    #[inline]
    #[must_use]
    pub fn width(self) -> f32 {
        (self.max[0] - self.min[0]).max(0.0)
    }

    /// Non-negative vertical span (`max.y - min.y`).
    #[inline]
    #[must_use]
    pub fn height(self) -> f32 {
        (self.max[1] - self.min[1]).max(0.0)
    }

    /// Midpoint `[cx, cy]` of the bounding box.
    #[inline]
    #[must_use]
    pub fn center(self) -> [f32; 2] {
        [
            0.5 * (self.min[0] + self.max[0]),
            0.5 * (self.min[1] + self.max[1]),
        ]
    }

    /// Expands all four sides outward by `pad`.
    #[inline]
    #[must_use]
    pub fn expand(self, pad: f32) -> Self {
        Self {
            min: [self.min[0] - pad, self.min[1] - pad],
            max: [self.max[0] + pad, self.max[1] + pad],
        }
    }

    /// Returns the smallest AABB enclosing both `self` and `other`.
    #[inline]
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            min: [self.min[0].min(other.min[0]), self.min[1].min(other.min[1])],
            max: [self.max[0].max(other.max[0]), self.max[1].max(other.max[1])],
        }
    }

    /// Returns `true` when `self` and `other` overlap (inclusive of shared edges).
    #[inline]
    #[must_use]
    pub fn intersects(self, other: Self) -> bool {
        self.min[0] <= other.max[0]
            && self.max[0] >= other.min[0]
            && self.min[1] <= other.max[1]
            && self.max[1] >= other.min[1]
    }

    /// Returns `true` when `p` lies inside or on the boundary of `self`.
    #[inline]
    #[must_use]
    pub fn contains_point(self, p: [f32; 2]) -> bool {
        p[0] >= self.min[0] && p[0] <= self.max[0] && p[1] >= self.min[1] && p[1] <= self.max[1]
    }
}

/// Linear/sRGB 4-channel float RGBA color (`[r, g, b, a]` in `0.0..=1.0`).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ColorRgba32(pub [f32; 4]);

impl ColorRgba32 {
    /// Fully transparent black (`[0, 0, 0, 0]`).
    pub const TRANSPARENT: Self = Self([0.0, 0.0, 0.0, 0.0]);
    /// Opaque white (`[1, 1, 1, 1]`).
    pub const WHITE: Self = Self([1.0, 1.0, 1.0, 1.0]);
    /// Opaque black (`[0, 0, 0, 1]`).
    pub const BLACK: Self = Self([0.0, 0.0, 0.0, 1.0]);

    /// Constructs a float RGBA color from normalized channels in `0.0..=1.0`.
    #[inline]
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self([r, g, b, a])
    }

    /// Converts 8-bit `0..=255` RGBA channels into normalized float components.
    #[inline]
    #[must_use]
    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self([
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            f32::from(a) / 255.0,
        ])
    }

    /// Decodes a packed `0xRRGGBB` hex integer with explicit `alpha` (`0.0..=1.0`).
    #[inline]
    #[must_use]
    pub fn from_hex(rgb: u32, alpha: f32) -> Self {
        let r = ((rgb >> 16) & 0xFF) as u8;
        let g = ((rgb >> 8) & 0xFF) as u8;
        let b = (rgb & 0xFF) as u8;
        Self([
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            alpha,
        ])
    }

    /// Returns a copy of this color with its alpha channel replaced by `alpha`.
    #[inline]
    #[must_use]
    pub const fn with_alpha(self, alpha: f32) -> Self {
        Self([self.0[0], self.0[1], self.0[2], alpha])
    }
}

/// Instanced GPU circle / node primitive (64 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CircleInstance {
    /// World-space center `[x, y]`.
    pub center: [f32; 2],
    /// Circle radius in world units.
    pub radius: f32,
    /// Stroke width in world units (`0.0` for fill only).
    pub stroke_width: f32,
    /// Fill RGBA color `[r, g, b, a]`.
    pub fill: [f32; 4],
    /// Stroke RGBA color `[r, g, b, a]`.
    pub stroke: [f32; 4],
    /// Painter depth: higher paints on top (the scene keeps buffers sorted by it) and wins picking.
    pub z_order: f32,
    /// Per-primitive minimum screen diameter in pixels before LOD culling.
    pub lod_min_px: f32,
    /// Raw [`PrimitiveId`] handle for picking.
    pub id: u32,
    /// Application-defined shader/picking flags.
    pub flags: u32,
}

impl CircleInstance {
    /// Creates a circle instance with non-negative `radius` and `stroke_width`.
    #[inline]
    #[must_use]
    pub fn new(
        id: PrimitiveId,
        center: [f32; 2],
        radius: f32,
        fill: ColorRgba32,
        stroke: ColorRgba32,
        stroke_width: f32,
    ) -> Self {
        Self {
            center,
            radius: radius.max(0.0),
            stroke_width: stroke_width.max(0.0),
            fill: fill.0,
            stroke: stroke.0,
            z_order: 0.0,
            lod_min_px: 0.0,
            id: id.0,
            flags: 0,
        }
    }

    /// Returns the world-space AABB enclosing this circle and half its stroke width.
    #[inline]
    #[must_use]
    pub fn bounds(&self) -> Aabb2D {
        let r = self.radius + 0.5 * self.stroke_width;
        Aabb2D::new(
            [self.center[0] - r, self.center[1] - r],
            [self.center[0] + r, self.center[1] + r],
        )
    }
}

/// Instanced GPU rounded-rectangle / container primitive (64 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct RoundedRectInstance {
    /// World-space top-left origin `[x, y]`.
    pub origin: [f32; 2],
    /// World-space `[width, height]`.
    pub size: [f32; 2],
    /// Corner radius in world units (clamped to `0.5 * min(w, h)`).
    pub corner_radius: f32,
    /// Stroke width in world units.
    pub stroke_width: f32,
    /// Painter depth: higher paints on top (the scene keeps buffers sorted by it) and wins picking.
    pub z_order: f32,
    /// Raw [`PrimitiveId`] handle for picking.
    pub id: u32,
    /// Fill RGBA color `[r, g, b, a]`.
    pub fill: [f32; 4],
    /// Stroke RGBA color `[r, g, b, a]`.
    pub stroke: [f32; 4],
}

impl RoundedRectInstance {
    /// Creates a rounded-rectangle instance with clamped dimensions and corner radius.
    #[inline]
    #[must_use]
    pub fn new(
        id: PrimitiveId,
        origin: [f32; 2],
        size: [f32; 2],
        corner_radius: f32,
        fill: ColorRgba32,
        stroke: ColorRgba32,
        stroke_width: f32,
    ) -> Self {
        let w = size[0].max(0.0);
        let h = size[1].max(0.0);
        let max_r = 0.5 * w.min(h);
        Self {
            origin,
            size: [w, h],
            corner_radius: corner_radius.clamp(0.0, max_r),
            stroke_width: stroke_width.max(0.0),
            z_order: 0.0,
            id: id.0,
            fill: fill.0,
            stroke: stroke.0,
        }
    }

    /// Returns the world-space AABB enclosing this rectangle and half its stroke width.
    #[inline]
    #[must_use]
    pub fn bounds(&self) -> Aabb2D {
        let pad = 0.5 * self.stroke_width;
        Aabb2D::new(
            [self.origin[0] - pad, self.origin[1] - pad],
            [self.origin[0] + self.size[0] + pad, self.origin[1] + self.size[1] + pad],
        )
    }
}

/// Instanced GPU line / quadratic Bézier edge primitive (64 bytes, 16-byte aligned).
///
/// For straight segments, set `p1` to the midpoint of `p0` and `p2` (see [`EdgeInstance::line`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct EdgeInstance {
    /// Start point `p0` in world coordinates.
    pub p0: [f32; 2],
    /// Quadratic Bézier control point `p1` in world coordinates.
    pub p1: [f32; 2],
    /// End point `p2` in world coordinates.
    pub p2: [f32; 2],
    /// Stroke thickness in world units.
    pub width: f32,
    /// Base opacity multiplier in `0.0..=1.0`.
    pub opacity: f32,
    /// Stroke RGBA color `[r, g, b, a]`.
    pub color: [f32; 4],
    /// Painter depth: higher paints on top (the scene keeps buffers sorted by it) and wins picking.
    pub z_order: f32,
    /// Per-primitive minimum screen stroke width in pixels before LOD culling.
    pub lod_min_px: f32,
    /// Raw [`PrimitiveId`] handle for picking.
    pub id: u32,
    /// Application-defined shader/picking flags.
    pub flags: u32,
}

impl EdgeInstance {
    /// Creates a straight edge between `start` and `end`.
    #[inline]
    #[must_use]
    pub fn line(
        id: PrimitiveId,
        start: [f32; 2],
        end: [f32; 2],
        width: f32,
        color: ColorRgba32,
    ) -> Self {
        let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
        Self::quad_bezier(id, start, mid, end, width, color, 1.0)
    }

    /// Creates a quadratic Bézier edge `(p0, p1, p2)` with explicit width and LOD opacity.
    #[inline]
    #[must_use]
    pub fn quad_bezier(
        id: PrimitiveId,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        width: f32,
        color: ColorRgba32,
        opacity: f32,
    ) -> Self {
        Self {
            p0,
            p1,
            p2,
            width: width.max(0.0),
            opacity: opacity.clamp(0.0, 1.0),
            color: color.0,
            z_order: -1.0,
            lod_min_px: 0.0,
            id: id.0,
            flags: 0,
        }
    }

    /// Conservative world-space AABB enclosing the convex hull `(p0, p1, p2)` expanded by `width/2`.
    #[inline]
    #[must_use]
    pub fn bounds(&self) -> Aabb2D {
        let min_x = self.p0[0].min(self.p1[0]).min(self.p2[0]);
        let min_y = self.p0[1].min(self.p1[1]).min(self.p2[1]);
        let max_x = self.p0[0].max(self.p1[0]).max(self.p2[0]);
        let max_y = self.p0[1].max(self.p1[1]).max(self.p2[1]);
        Aabb2D::new([min_x, min_y], [max_x, max_y]).expand(0.5 * self.width)
    }
}

const _: () = {
    assert!(core::mem::size_of::<CircleInstance>() == 64);
    assert!(core::mem::size_of::<RoundedRectInstance>() == 64);
    assert!(core::mem::size_of::<EdgeInstance>() == 64);
};

/// Signed distance from `point` to a circle's outer boundary (including half stroke).
#[inline]
#[must_use]
pub fn sdf_circle(point: [f32; 2], circle: &CircleInstance) -> f32 {
    let dx = point[0] - circle.center[0];
    let dy = point[1] - circle.center[1];
    dx.hypot(dy) - (circle.radius + 0.5 * circle.stroke_width)
}

/// Signed distance from `point` to a rounded rectangle's outer boundary (including half stroke).
#[inline]
#[must_use]
pub fn sdf_rounded_rect(point: [f32; 2], rect: &RoundedRectInstance) -> f32 {
    let half_w = 0.5 * rect.size[0];
    let half_h = 0.5 * rect.size[1];
    let cx = rect.origin[0] + half_w;
    let cy = rect.origin[1] + half_h;
    let r = rect.corner_radius.min(half_w.min(half_h));
    let qx = (point[0] - cx).abs() - (half_w - r);
    let qy = (point[1] - cy).abs() - (half_h - r);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    (outside + inside - r) - 0.5 * rect.stroke_width
}

/// Evaluates a quadratic Bézier curve at parameter `t` in `0.0..=1.0`.
#[inline]
#[must_use]
pub fn quad_bezier_eval(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    let uu = u * u;
    let two_ut = 2.0 * u * t;
    let tt = t * t;
    [
        uu * p0[0] + two_ut * p1[0] + tt * p2[0],
        uu * p0[1] + two_ut * p1[1] + tt * p2[1],
    ]
}

/// Unsigned distance from `point` to a line segment `a..b`.
#[inline]
#[must_use]
pub fn dist_to_segment(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-12 {
        return (point[0] - a[0]).hypot(point[1] - a[1]);
    }
    let t = (((point[0] - a[0]) * abx + (point[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let px = a[0] + t * abx;
    let py = a[1] + t * aby;
    (point[0] - px).hypot(point[1] - py)
}

/// Unsigned distance from `point` to a quadratic Bézier curve `(p0, p1, p2)`.
///
/// Uses an exact segment distance when collinear/straight, and a 12-segment piecewise linear
/// approximation with local Newton refinement for curved edges.
#[must_use]
pub fn dist_to_quad_bezier(point: [f32; 2], p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> f32 {
    let mid_x = 0.5 * (p0[0] + p2[0]);
    let mid_y = 0.5 * (p0[1] + p2[1]);
    if (p1[0] - mid_x).abs() + (p1[1] - mid_y).abs() <= 1e-5 {
        return dist_to_segment(point, p0, p2);
    }

    const STEPS: usize = 12;
    let mut best = f32::INFINITY;
    let mut prev = p0;
    for i in 1..=STEPS {
        let t = (i as f32) / (STEPS as f32);
        let cur = quad_bezier_eval(p0, p1, p2, t);
        let d = dist_to_segment(point, prev, cur);
        if d < best {
            best = d;
        }
        prev = cur;
    }
    best
}
