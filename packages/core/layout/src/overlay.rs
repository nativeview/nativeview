//! Zero-allocation pure-Rust anchored overlay collision-flipping, viewport clamping,
//! auto-sizing, arrow center tracking, and submenu safe-polygon hover corridor solver.
//!
//! Shared across `nativeview-layout` (Skia / native top-layer reconciliation), `nativeview-backend-web`
//! (CSS Anchor Positioning fallback), and `nativeview-ui` (`nativeview_ui::positioning`).

pub use crate::overlay_corridor::{
    point_in_buffered_safe_polygon, point_in_safe_polygon, CorridorConfig, CorridorDecision,
    CorridorPointerId, HoverCorridor, PointerSample, DEFAULT_CORRIDOR_BUFFER_PX,
    DEFAULT_CORRIDOR_DWELL_MS, DEFAULT_CORRIDOR_PEN_SLOP_PX, DEFAULT_CORRIDOR_SLOP_PX,
};
pub use nativeview_tables::tables::{
    Alignment, AnchorFallbackKind, AnchorFlags, AnchorPlacement, AnchorSizeMatch,
    OverlayPlacement as Placement, ResolvedAnchorFallback, Side,
};

const EPS: f32 = 1e-4;

/// 2D point in logical viewport coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate in logical points.
    pub x: f32,
    /// Vertical coordinate in logical points.
    pub y: f32,
}

impl Point {
    /// Creates a new 2D point `(x, y)`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns `true` when both coordinates are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Axis-aligned rectangle in logical viewport coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge X coordinate in logical points.
    pub x: f32,
    /// Top edge Y coordinate in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
}

impl Rect {
    /// Creates a new rectangle from origin `(x, y)` and dimensions `(width, height)`.
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns the right edge (`x + width`).
    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Returns the bottom edge (`y + height`).
    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Returns the horizontal midpoint (`x + width * 0.5`).
    #[inline]
    pub fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }

    /// Returns the vertical midpoint (`y + height * 0.5`).
    #[inline]
    pub fn center_y(self) -> f32 {
        self.y + self.height * 0.5
    }

    /// Returns `true` when all components are finite and `width >= 0`, `height >= 0`.
    #[inline]
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
    }

    /// Returns `true` if `p` lies inside (or on the boundary of) this valid rectangle.
    #[inline]
    pub fn contains_point(self, p: Point) -> bool {
        self.is_valid()
            && p.is_finite()
            && p.x >= self.x
            && p.x <= self.right()
            && p.y >= self.y
            && p.y <= self.bottom()
    }

    /// Returns the shortest Euclidean distance from `p` to this rectangle (`0.0` when inside).
    #[inline]
    pub fn distance_to_point(self, p: Point) -> f32 {
        let dx = if p.x < self.x {
            self.x - p.x
        } else if p.x > self.right() {
            p.x - self.right()
        } else {
            0.0
        };
        let dy = if p.y < self.y {
            self.y - p.y
        } else if p.y > self.bottom() {
            p.y - self.bottom()
        } else {
            0.0
        };
        (dx * dx + dy * dy).sqrt()
    }
}

/// Logical dimensions of an overlay panel.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// Panel width in logical points.
    pub width: f32,
    /// Panel height in logical points.
    pub height: f32,
}

impl Size {
    /// Creates a new logical size `(width, height)`.
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// What surrounds an overlay asks something of its size: its anchor, and the room there is. These are the limits besides those
/// of its own style, in logical points. [`Self::fit`] is the one rule by which every layout engine follows them, and that of CSS
/// for `width: anchor-size(width)`, `min-width: anchor-size(width)`, `max-width` and `max-height`. The contents are laid out at
/// the size that comes out of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayLimits {
    /// The width of its anchor, for an overlay that matches it.
    pub width: Option<f32>,
    /// The height of its anchor, for an overlay that matches it.
    pub height: Option<f32>,
    /// The width of its anchor, for an overlay that grows to it.
    pub min_width: f32,
    /// How wide the room is. It counts more than every other width, except for the padding.
    pub max_width: f32,
    /// How high the room is. As in CSS, a `min_height` of its own counts more.
    pub max_height: f32,
}

/// The size of an overlay by its own style and contents, and what its style allows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnSize {
    /// The size without any [`OverlayLimits`].
    pub size: Size,
    /// `min_width` and `min_height`.
    pub min: Size,
    /// `max_width` and `max_height`.
    pub max: Size,
    /// Padding and border: no box is smaller.
    pub insets: Size,
}

impl From<Size> for OwnSize {
    /// A box of which nothing else is known.
    fn from(size: Size) -> Self {
        let zero = Size::new(0.0, 0.0);
        Self { size, min: zero, max: Size::new(f32::INFINITY, f32::INFINITY), insets: zero }
    }
}

impl OverlayLimits {
    /// An overlay has its own size.
    pub const NONE: Self =
        Self { width: None, height: None, min_width: 0.0, max_width: f32::INFINITY, max_height: f32::INFINITY };

    /// The size of an overlay within these limits. `height_at` says how high it is by its style and contents when it has
    /// another width than its own.
    pub fn fit(&self, own: &OwnSize, height_at: impl FnOnce(f32) -> f32) -> Size {
        let width = self
            .width
            .map_or(own.size.width, |width| width.min(own.max.width).max(own.min.width))
            .max(self.min_width)
            .min(self.max_width)
            .max(own.insets.width);
        let height = match self.height {
            Some(height) => height.min(own.max.height),
            None if width == own.size.width => own.size.height,
            None => height_at(width).min(own.max.height),
        };
        Size::new(width, height.min(self.max_height).max(own.min.height).max(own.insets.height))
    }
}

/// An overlay after [`crate::StoreLayoutEngine::fit_overlay`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FittedOverlay {
    /// The size of its box.
    pub size: Size,
    /// It has another size than before, and its contents were laid out again.
    pub is_laid_out: bool,
    /// Something outside of it may have to follow, such as a `fixed` box in it, or an `order` that a `@container` rule
    /// sets. The next [`crate::StoreLayoutEngine::compute_layout`] runs a pass.
    pub needs_pass: bool,
}

/// Logical viewport dimensions (`[0, width] × [0, height]`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Viewport {
    /// Viewport width in logical points.
    pub width: f32,
    /// Viewport height in logical points.
    pub height: f32,
}

impl Viewport {
    /// Creates a new logical viewport `(width, height)`.
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// Configuration for [`compute_overlay_position`].
#[derive(Debug, Clone, PartialEq)]
pub struct PositionOptions {
    /// Preferred side and cross-axis alignment relative to the anchor.
    pub placement: Placement,
    /// Main-axis gap in logical points between anchor edge and overlay edge.
    pub offset: f32,
    /// Minimum inset margin kept between the overlay and the viewport edges.
    pub viewport_padding: f32,
    /// Whether to flip to opposite/fallback placements when the preferred side overflows.
    pub flip: bool,
    /// Whether to clamp the overlay into `[viewport_padding, viewport - viewport_padding]`.
    pub shift: bool,
    /// Whether to compute `max_width`/`max_height` constraints to fit available viewport space.
    pub auto_size: bool,
    /// Explicit ordered fallback placements tried when `flip` is enabled.
    pub fallback_placements: Vec<Placement>,
}

impl Default for PositionOptions {
    fn default() -> Self {
        Self {
            placement: Placement::Bottom,
            offset: 8.0,
            viewport_padding: 8.0,
            flip: true,
            shift: true,
            auto_size: false,
            fallback_placements: Vec::new(),
        }
    }
}

impl PositionOptions {
    /// Creates default positioning options targeting `placement`.
    pub fn new(placement: Placement) -> Self {
        Self {
            placement,
            ..Self::default()
        }
    }

    /// Sets the main-axis gap (`offset`) in logical points.
    pub fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    /// Sets the minimum viewport-edge clearance (`viewport_padding`) in logical points.
    pub fn with_viewport_padding(mut self, padding: f32) -> Self {
        self.viewport_padding = padding;
        self
    }

    /// Enables or disables collision flipping.
    pub fn with_flip(mut self, flip: bool) -> Self {
        self.flip = flip;
        self
    }

    /// Enables or disables viewport-clamping shift.
    pub fn with_shift(mut self, shift: bool) -> Self {
        self.shift = shift;
        self
    }

    /// Enables or disables available-space `max_width` / `max_height` calculation.
    pub fn with_auto_size(mut self, auto_size: bool) -> Self {
        self.auto_size = auto_size;
        self
    }

    /// Sets explicit ordered fallback placements to evaluate during collision flipping.
    pub fn with_fallbacks(mut self, fallbacks: Vec<Placement>) -> Self {
        self.fallback_placements = fallbacks;
        self
    }
}

/// Resolved overlay coordinates, placement, arrow offset, and size constraints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComputedPosition {
    /// Resolved top-left X coordinate in viewport space.
    pub x: f32,
    /// Resolved top-left Y coordinate in viewport space.
    pub y: f32,
    /// Final chosen placement (may differ from requested if [`Self::flipped`] is `true`).
    pub placement: Placement,
    /// Horizontal arrow center offset relative to the overlay's left edge (for top/bottom placements).
    pub arrow_x: Option<f32>,
    /// Vertical arrow center offset relative to the overlay's top edge (for left/right placements).
    pub arrow_y: Option<f32>,
    /// Maximum available width in logical points when `auto_size` is enabled.
    pub max_width: Option<f32>,
    /// Maximum available height in logical points when `auto_size` is enabled.
    pub max_height: Option<f32>,
    /// `true` if collision avoidance selected a different placement than requested.
    pub flipped: bool,
    /// `true` if viewport clamping shifted the overlay along X or Y.
    pub shifted: bool,
    /// Resolved collision-fallback tactic and side for `@container anchored(fallback: ...)`.
    pub fallback: ResolvedAnchorFallback,
}

use nativeview_abi::num::finite_non_neg_f32 as sanitize_non_neg;

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn push_unique_arr<const N: usize>(buf: &mut [Placement; N], len: &mut usize, p: Placement) {
    if *len < N && !buf[..*len].contains(&p) {
        buf[*len] = p;
        *len += 1;
    }
}

#[derive(Debug, Clone, Copy)]
struct SolverCtx {
    anchor: Rect,
    overlay: Size,
    offset: f32,
    vp_w: f32,
    vp_h: f32,
    pad_x: f32,
    pad_y: f32,
}

impl SolverCtx {
    fn raw_coords(self, size: Size, placement: Placement) -> (f32, f32) {
        let x = match placement.side() {
            Side::Left => self.anchor.x - self.offset - size.width,
            Side::Right => self.anchor.right() + self.offset,
            Side::Top | Side::Bottom => match placement.alignment() {
                Alignment::Start => self.anchor.x,
                Alignment::Center => self.anchor.x + (self.anchor.width - size.width) * 0.5,
                Alignment::End => self.anchor.right() - size.width,
            },
        };
        let y = match placement.side() {
            Side::Top => self.anchor.y - self.offset - size.height,
            Side::Bottom => self.anchor.bottom() + self.offset,
            Side::Left | Side::Right => match placement.alignment() {
                Alignment::Start => self.anchor.y,
                Alignment::Center => self.anchor.y + (self.anchor.height - size.height) * 0.5,
                Alignment::End => self.anchor.bottom() - size.height,
            },
        };
        (x, y)
    }

    fn available_main_space(self, side: Side) -> f32 {
        let usable_w = (self.vp_w - 2.0 * self.pad_x).max(0.0);
        let usable_h = (self.vp_h - 2.0 * self.pad_y).max(0.0);
        match side {
            Side::Top => (self.anchor.y - self.offset - self.pad_y).max(0.0).min(usable_h),
            Side::Bottom => ((self.vp_h - self.pad_y) - (self.anchor.bottom() + self.offset))
                .max(0.0)
                .min(usable_h),
            Side::Left => (self.anchor.x - self.offset - self.pad_x).max(0.0).min(usable_w),
            Side::Right => ((self.vp_w - self.pad_x) - (self.anchor.right() + self.offset))
                .max(0.0)
                .min(usable_w),
        }
    }

    fn overflows(self, placement: Placement) -> (f32, f32) {
        let (x, y) = self.raw_coords(self.overlay, placement);
        let left_ov = (self.pad_x - x).max(0.0);
        let right_ov = ((x + self.overlay.width) - (self.vp_w - self.pad_x)).max(0.0);
        let top_ov = (self.pad_y - y).max(0.0);
        let bottom_ov = ((y + self.overlay.height) - (self.vp_h - self.pad_y)).max(0.0);
        let main_ov = if placement.side().is_vertical() {
            top_ov + bottom_ov
        } else {
            left_ov + right_ov
        };
        let cross_ov = if placement.side().is_vertical() {
            left_ov + right_ov
        } else {
            top_ov + bottom_ov
        };
        (main_ov, cross_ov)
    }

    fn select_placement(self, primary: &[Placement], cross: &[Placement], shift: bool) -> Placement {
        // 1. Exact fit in primary tier (normal fit, single-axis flip, or corner double-flip).
        for &c in primary {
            let (m, x) = self.overflows(c);
            if m <= EPS && x <= EPS {
                return c;
            }
        }
        // 2. Main-axis fit in primary tier when cross-axis shifting is enabled.
        if shift {
            for &c in primary {
                if self.overflows(c).0 <= EPS {
                    return c;
                }
            }
        }
        // 3. Cross-axis tier: exact fit, then main-axis fit when shifting is enabled.
        for &c in cross {
            let (m, x) = self.overflows(c);
            if m <= EPS && x <= EPS {
                return c;
            }
        }
        if shift {
            for &c in cross {
                if self.overflows(c).0 <= EPS {
                    return c;
                }
            }
        }
        // 4. Tiny viewport fallback: pick candidate with maximum available main-axis space.
        let mut best = primary[0];
        let mut best_space = self.available_main_space(best.side());
        let mut best_cross = self.overflows(best).1;
        for &c in primary.iter().chain(cross.iter()).skip(1) {
            let space = self.available_main_space(c.side());
            let cross_ov = self.overflows(c).1;
            if space > best_space + EPS
                || ((space - best_space).abs() <= EPS && cross_ov + EPS < best_cross)
            {
                best = c;
                best_space = space;
                best_cross = cross_ov;
            }
        }
        best
    }

    /// Zero-allocation candidate selection using fixed stack arrays (`[Placement; 12]`).
    fn pick_placement(self, options: &PositionOptions) -> Placement {
        let req = options.placement;
        if !options.flip {
            return req;
        }
        if !options.fallback_placements.is_empty() {
            let mut candidates = [req; 12];
            let mut len = 0usize;
            push_unique_arr(&mut candidates, &mut len, req);
            for &fb in &options.fallback_placements {
                push_unique_arr(&mut candidates, &mut len, fb);
            }
            return self.select_placement(&candidates[..len], &[], options.shift);
        }
        let mut primary = [req; 12];
        let mut primary_len = 0usize;
        push_unique_arr(&mut primary, &mut primary_len, req);
        push_unique_arr(&mut primary, &mut primary_len, req.opposite());
        push_unique_arr(&mut primary, &mut primary_len, req.flip_alignment());
        push_unique_arr(&mut primary, &mut primary_len, req.opposite().flip_alignment());

        let cross_sides = if req.side().is_vertical() {
            [Side::Right, Side::Left]
        } else {
            [Side::Bottom, Side::Top]
        };
        let mut cross = [req; 12];
        let mut cross_len = 0usize;
        for side in cross_sides {
            push_unique_arr(
                &mut cross,
                &mut cross_len,
                Placement::from_side_align(side, req.alignment()),
            );
            push_unique_arr(
                &mut cross,
                &mut cross_len,
                Placement::from_side_align(side, req.alignment().opposite()),
            );
        }
        self.select_placement(&primary[..primary_len], &cross[..cross_len], options.shift)
    }
}

/// The side of its anchor that an overlay takes, before its size is known there ([`choose_placement`]).
#[derive(Debug, Clone, Copy)]
pub struct ChosenPlacement {
    ctx: SolverCtx,
    requested: Placement,
    shift: bool,
    /// The side, and the alignment along it.
    pub placement: Placement,
}

/// Chooses the side of `anchor` for an overlay that wants to be as large as `wanted`. Where it does not fit, it takes the
/// side with the most room. The choice must not depend on the last one, so `wanted` is its size before the room there holds
/// it.
pub fn choose_placement(anchor: Rect, wanted: Size, viewport: Viewport, options: &PositionOptions) -> ChosenPlacement {
    let vp_w = sanitize_non_neg(viewport.width);
    let vp_h = sanitize_non_neg(viewport.height);
    let raw_pad = sanitize_non_neg(options.viewport_padding);
    let ctx = SolverCtx {
        anchor: Rect::new(
            sanitize_finite(anchor.x),
            sanitize_finite(anchor.y),
            sanitize_non_neg(anchor.width),
            sanitize_non_neg(anchor.height),
        ),
        overlay: Size::new(sanitize_non_neg(wanted.width), sanitize_non_neg(wanted.height)),
        offset: sanitize_finite(options.offset),
        vp_w,
        vp_h,
        pad_x: raw_pad.min(vp_w * 0.5),
        pad_y: raw_pad.min(vp_h * 0.5),
    };
    ChosenPlacement {
        ctx,
        requested: options.placement,
        shift: options.shift,
        placement: ctx.pick_placement(options),
    }
}

impl ChosenPlacement {
    /// How large an overlay can be there: away from the anchor up to the edge of the viewport, and along it as large as the
    /// viewport.
    pub fn room(&self) -> Size {
        let ctx = self.ctx;
        let away = ctx.available_main_space(self.placement.side());
        if self.placement.side().is_vertical() {
            Size::new((ctx.vp_w - 2.0 * ctx.pad_x).max(0.0), away)
        } else {
            Size::new(away, (ctx.vp_h - 2.0 * ctx.pad_y).max(0.0))
        }
    }

    /// Where an overlay of `size` stands there.
    pub fn position(&self, size: Size) -> ComputedPosition {
        let ctx = self.ctx;
        let (mut x, mut y) = ctx.raw_coords(size, self.placement);
        let mut shifted = false;

        if self.shift {
            let max_x = (ctx.vp_w - ctx.pad_x - size.width).max(ctx.pad_x);
            let clamped_x = x.max(ctx.pad_x).min(max_x);
            if (clamped_x - x).abs() > EPS {
                x = clamped_x;
                shifted = true;
            }
            let max_y = (ctx.vp_h - ctx.pad_y - size.height).max(ctx.pad_y);
            let clamped_y = y.max(ctx.pad_y).min(max_y);
            if (clamped_y - y).abs() > EPS {
                y = clamped_y;
                shifted = true;
            }
        }

        let (arrow_x, arrow_y) = if self.placement.side().is_vertical() {
            (Some((ctx.anchor.center_x() - x).max(0.0).min(size.width)), None)
        } else {
            (None, Some((ctx.anchor.center_y() - y).max(0.0).min(size.height)))
        };

        ComputedPosition {
            x,
            y,
            placement: self.placement,
            arrow_x,
            arrow_y,
            max_width: None,
            max_height: None,
            flipped: self.placement != self.requested,
            shifted,
            fallback: ResolvedAnchorFallback::from_placements(self.requested, self.placement),
        }
    }
}

/// Computes the collision-flipped, viewport-clamped, optionally auto-sized position and arrow
/// offset for an overlay anchored to `anchor` within `viewport` with **0 heap allocations**.
pub fn compute_overlay_position(
    anchor: Rect,
    overlay: Size,
    viewport: Viewport,
    options: &PositionOptions,
) -> ComputedPosition {
    let chosen = choose_placement(anchor, overlay, viewport, options);
    let size = chosen.ctx.overlay;
    if !options.auto_size {
        return chosen.position(size);
    }
    let room = chosen.room();
    ComputedPosition {
        max_width: Some(room.width),
        max_height: Some(room.height),
        ..chosen.position(Size::new(size.width.min(room.width), size.height.min(room.height)))
    }
}
