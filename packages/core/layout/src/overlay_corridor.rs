//! Zero-allocation safe-polygon hover corridor geometry and state machine shared by layout,
//! primitives, UI, Skia, and Web cascading menus.

use nativeview_abi::{
    DurationMs, TimestampUs, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_store::ValidatedEvent;

use crate::overlay::{Point, Rect};

/// Default polygon buffer in logical points around the apex and target corners.
pub const DEFAULT_CORRIDOR_BUFFER_PX: f32 = 2.0;
/// Default mouse micro-movement jitter deadzone in logical points.
pub const DEFAULT_CORRIDOR_SLOP_PX: f32 = 2.0;
/// Default stylus/pen micro-movement jitter deadzone in logical points.
pub const DEFAULT_CORRIDOR_PEN_SLOP_PX: f32 = 4.0;
/// Default dwell timeout in milliseconds when the pointer pauses inside the corridor.
pub const DEFAULT_CORRIDOR_DWELL_MS: u32 = 140;

const EPS: f32 = 1e-4;

#[inline]
fn cross_2d(a: Point, b: Point, p: Point) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

#[inline]
fn point_in_triangle(p: Point, a: Point, b: Point, c: Point) -> bool {
    if cross_2d(a, b, c).abs() <= EPS {
        return false;
    }
    let (d1, d2, d3) = (cross_2d(a, b, p), cross_2d(b, c, p), cross_2d(c, a, p));
    !((d1 < -EPS || d2 < -EPS || d3 < -EPS) && (d1 > EPS || d2 > EPS || d3 > EPS))
}

#[inline]
fn silhouette_corners(anchor: Point, r: Rect) -> (Point, Point) {
    let tl = Point::new(r.x, r.y);
    let tr = Point::new(r.right(), r.y);
    let br = Point::new(r.right(), r.bottom());
    let bl = Point::new(r.x, r.bottom());
    if anchor.x < r.x {
        if anchor.y < r.y {
            (tr, bl)
        } else if anchor.y > r.bottom() {
            (tl, br)
        } else {
            (tl, bl)
        }
    } else if anchor.x > r.right() {
        if anchor.y < r.y {
            (tl, br)
        } else if anchor.y > r.bottom() {
            (tr, bl)
        } else {
            (tr, br)
        }
    } else if anchor.y < r.y {
        (tl, tr)
    } else {
        (bl, br)
    }
}

/// Safe-triangle hover corridor test for cascading submenus.
pub fn point_in_safe_polygon(cursor: Point, prev_cursor: Point, submenu_rect: Rect) -> bool {
    if !submenu_rect.is_valid()
        || submenu_rect.width <= 0.0
        || submenu_rect.height <= 0.0
        || !cursor.is_finite()
        || !prev_cursor.is_finite()
    {
        return false;
    }
    if submenu_rect.contains_point(cursor) {
        return true;
    }
    if submenu_rect.contains_point(prev_cursor) {
        return false;
    }
    let (c1, c2) = silhouette_corners(prev_cursor, submenu_rect);
    point_in_triangle(cursor, prev_cursor, c1, c2)
}

/// Five-point buffered safe-polygon hover corridor test for cascading submenus and hover cards.
///
/// Expands `target_rect` by `buffer` (>= 0) and widens the `anchor` apex perpendicularly along
/// each silhouette edge's outward normal by `buffer` (plus a small back-cap) so grazing edges
/// or slight human-arc movements near the apex stay inside the corridor. Zero-allocation.
pub fn point_in_buffered_safe_polygon(
    cursor: Point,
    anchor: Point,
    target_rect: Rect,
    buffer: f32,
) -> bool {
    if !target_rect.is_valid()
        || target_rect.width <= 0.0
        || target_rect.height <= 0.0
        || !cursor.is_finite()
        || !anchor.is_finite()
    {
        return false;
    }
    let buf = if buffer.is_finite() && buffer > 0.0 {
        buffer
    } else {
        0.0
    };
    let expanded = Rect::new(
        target_rect.x - buf,
        target_rect.y - buf,
        target_rect.width + buf * 2.0,
        target_rect.height + buf * 2.0,
    );
    if expanded.contains_point(cursor) {
        return true;
    }
    if target_rect.contains_point(anchor) {
        return false;
    }
    if buf <= EPS {
        return point_in_safe_polygon(cursor, anchor, target_rect);
    }

    let poly_rect = if expanded.contains_point(anchor) {
        target_rect
    } else {
        expanded
    };
    let (c1, c2) = silhouette_corners(anchor, poly_rect);
    let mid = Point::new((c1.x + c2.x) * 0.5, (c1.y + c2.y) * 0.5);
    let outward_offset = |corner: Point, other: Point| -> Point {
        let (ex, ey) = (corner.x - anchor.x, corner.y - anchor.y);
        let elen = (ex * ex + ey * ey).sqrt();
        if elen <= EPS {
            return anchor;
        }
        let (mut nx, mut ny) = (-ey / elen, ex / elen);
        if cross_2d(anchor, corner, Point::new(anchor.x + nx, anchor.y + ny))
            * cross_2d(anchor, corner, other)
            > 0.0
        {
            nx = -nx;
            ny = -ny;
        }
        Point::new(anchor.x + nx * buf, anchor.y + ny * buf)
    };
    let a1 = outward_offset(c1, c2);
    let a2 = outward_offset(c2, c1);
    let (vx, vy) = (mid.x - anchor.x, mid.y - anchor.y);
    let len = (vx * vx + vy * vy).sqrt();
    let back = if len > EPS {
        Point::new(
            anchor.x - (vx / len) * (buf * 0.5),
            anchor.y - (vy / len) * (buf * 0.5),
        )
    } else {
        anchor
    };

    point_in_triangle(cursor, back, a1, a2)
        || point_in_triangle(cursor, a1, c1, c2)
        || point_in_triangle(cursor, a1, c2, a2)
}

/// Typed pointer contact identifier isolating multi-pointer hover corridor streams.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CorridorPointerId(pub u32);

impl CorridorPointerId {
    /// Unassigned / no-pointer sentinel (`0`).
    pub const NONE: Self = Self(0);

    /// Returns the raw `u32` pointer identifier.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the raw `u32` pointer identifier.
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for CorridorPointerId {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

/// Configuration for [`HoverCorridor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorridorConfig {
    /// Perpendicular & corner expansion around the safe polygon in logical points.
    pub buffer_px: f32,
    /// Mouse jitter deadzone (backward movement within this distance is ignored).
    pub slop_px: f32,
    /// Pen/stylus jitter deadzone (higher than mouse to absorb hand/tip tremor).
    pub pen_slop_px: f32,
    /// Time in milliseconds before a stationary pointer inside the corridor commits.
    pub dwell_ms: DurationMs,
    /// When `true`, moving meaningfully away from the target cancels immediately.
    pub require_intent: bool,
}

impl Default for CorridorConfig {
    #[inline]
    fn default() -> Self {
        Self {
            buffer_px: DEFAULT_CORRIDOR_BUFFER_PX,
            slop_px: DEFAULT_CORRIDOR_SLOP_PX,
            pen_slop_px: DEFAULT_CORRIDOR_PEN_SLOP_PX,
            dwell_ms: DurationMs(DEFAULT_CORRIDOR_DWELL_MS),
            require_intent: true,
        }
    }
}

/// Single pointer observation fed into [`HoverCorridor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerSample {
    /// Surface-space logical coordinates.
    pub pos: Point,
    /// Pointer contact identifier (isolates multi-pointer streams).
    pub pointer_id: CorridorPointerId,
    /// `NV_POINTER_TYPE_*` device discriminant (`MOUSE`, `PEN`, `TOUCH`).
    pub pointer_type: u8,
    /// Monotonic event timestamp in microseconds.
    pub timestamp_us: TimestampUs,
}

impl PointerSample {
    /// Creates a primary mouse sample.
    #[inline]
    pub const fn mouse(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: CorridorPointerId(1),
            pointer_type: NV_POINTER_TYPE_MOUSE,
            timestamp_us: TimestampUs(timestamp_us),
        }
    }

    /// Creates a primary pen/stylus sample.
    #[inline]
    pub const fn pen(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: CorridorPointerId(1),
            pointer_type: NV_POINTER_TYPE_PEN,
            timestamp_us: TimestampUs(timestamp_us),
        }
    }

    /// Creates a primary touch sample.
    #[inline]
    pub const fn touch(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: CorridorPointerId(1),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            timestamp_us: TimestampUs(timestamp_us),
        }
    }

    /// Extracts a [`PointerSample`] from a [`ValidatedEvent`].
    #[inline]
    pub const fn from_event(ev: &ValidatedEvent<'_>) -> Self {
        Self {
            pos: Point::new(ev.x(), ev.y()),
            pointer_id: CorridorPointerId(ev.pointer_id()),
            pointer_type: ev.pointer_type(),
            timestamp_us: ev.timestamp(),
        }
    }
}

/// Outcome returned by [`HoverCorridor`] on each pointer/keyboard/timer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorridorDecision {
    /// No corridor is active; handle hover transitions normally.
    Inactive,
    /// Pointer is inside the safe corridor toward the target; defer sibling switch / close.
    Hold {
        /// Remaining dwell budget in milliseconds.
        dwell_ms: u32,
        /// `true` when the pointer made meaningful forward progress toward the target
        /// (caller should reset its dwell timer).
        reset_dwell: bool,
    },
    /// Pointer reached the target surface or an open descendant; corridor cleared.
    InsideTarget,
    /// Pointer exited the corridor, moved away, clicked, touched, timed out, or keyboard
    /// preempted; corridor cleared and caller should commit the pending transition immediately.
    CommitNow,
}

/// Pure, zero-allocation (`Copy`) safe-polygon hover corridor state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverCorridor {
    config: CorridorConfig,
    active: bool,
    pointer_id: CorridorPointerId,
    pointer_type: u8,
    anchor: Point,
    last_progress_pos: Point,
    last_progress_us: TimestampUs,
}

impl Default for HoverCorridor {
    #[inline]
    fn default() -> Self {
        Self::new(CorridorConfig::default())
    }
}

impl HoverCorridor {
    /// Creates an inactive corridor with the given [`CorridorConfig`].
    #[inline]
    pub const fn new(config: CorridorConfig) -> Self {
        Self {
            config,
            active: false,
            pointer_id: CorridorPointerId::NONE,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            anchor: Point::new(0.0, 0.0),
            last_progress_pos: Point::new(0.0, 0.0),
            last_progress_us: TimestampUs::ZERO,
        }
    }

    /// Returns `true` while a safe corridor is actively gating hover transitions.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Returns the active [`CorridorConfig`].
    #[inline]
    pub const fn config(&self) -> CorridorConfig {
        self.config
    }

    /// Returns remaining dwell budget in milliseconds at `now_us`, or `None` when inactive.
    #[inline]
    pub fn dwell_remaining_ms(&self, now_us: u64) -> Option<u32> {
        self.active.then(|| self.remaining_dwell_ms(now_us))
    }

    /// Clears any active corridor immediately.
    #[inline]
    pub fn reset(&mut self) {
        self.active = false;
    }

    /// Arms the corridor when the pointer leaves an active trigger toward an open target.
    ///
    /// Returns `false` (without arming) for touch pointers, non-finite coordinates, or when
    /// `sample.pos` is already inside a measured `target_rect`. When `target_rect` is `None`
    /// or zero-area (e.g. before the first layout pass), arms in dwell-only fallback mode until
    /// layout coordinates arrive.
    pub fn arm(
        &mut self,
        sample: PointerSample,
        _trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
    ) -> bool {
        if sample.pointer_type == NV_POINTER_TYPE_TOUCH || !sample.pos.is_finite() {
            self.active = false;
            return false;
        }
        if let Some(tr) = target_rect
            && is_measured(tr)
            && tr.contains_point(sample.pos)
        {
            self.active = false;
            return false;
        }
        self.active = true;
        self.pointer_id = sample.pointer_id;
        self.pointer_type = sample.pointer_type;
        self.anchor = sample.pos;
        self.last_progress_pos = sample.pos;
        self.last_progress_us = sample.timestamp_us;
        true
    }

    /// Evaluates a pointer movement sample against the active corridor, live `target_rect`,
    /// and any open `descendant_rects` (for multi-level nested submenus).
    pub fn on_pointer_move(
        &mut self,
        sample: PointerSample,
        _trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
        descendant_rects: &[Rect],
    ) -> CorridorDecision {
        if !self.active {
            return CorridorDecision::Inactive;
        }
        if sample.pointer_type == NV_POINTER_TYPE_TOUCH {
            self.active = false;
            return CorridorDecision::CommitNow;
        }
        if sample.pointer_id != self.pointer_id {
            return CorridorDecision::Hold {
                dwell_ms: self.remaining_dwell_ms(sample.timestamp_us.raw()),
                reset_dwell: false,
            };
        }
        if !sample.pos.is_finite() {
            self.active = false;
            return CorridorDecision::CommitNow;
        }

        // Multi-level tree awareness: entering any open descendant submenu clears corridor.
        for &desc in descendant_rects {
            if is_measured(desc) && desc.contains_point(sample.pos) {
                self.active = false;
                return CorridorDecision::InsideTarget;
            }
        }

        let slop = self.active_slop_px(sample.pointer_type);
        let Some(tr) = target_rect.filter(|&r| is_measured(r)) else {
            return self.check_dwell_or_hold(sample.timestamp_us.raw());
        };

        if tr.contains_point(sample.pos) {
            self.active = false;
            return CorridorDecision::InsideTarget;
        }

        let in_poly =
            point_in_buffered_safe_polygon(sample.pos, self.anchor, tr, self.config.buffer_px);
        if !in_poly {
            if dist_points(sample.pos, self.last_progress_pos) <= slop {
                return self.check_dwell_or_hold(sample.timestamp_us.raw());
            }
            self.active = false;
            return CorridorDecision::CommitNow;
        }

        // Side-agnostic directional intent & monotone funnel advancement: Euclidean distance
        // to `tr` strictly decreases when approaching from any side (LTR, RTL, top, bottom, flip).
        let prev_dist = tr.distance_to_point(self.anchor);
        let cur_dist = tr.distance_to_point(sample.pos);

        if cur_dist < prev_dist - slop * 0.25 {
            self.anchor = sample.pos;
            self.last_progress_pos = sample.pos;
            self.last_progress_us = sample.timestamp_us;
            return CorridorDecision::Hold {
                dwell_ms: self.config.dwell_ms.raw(),
                reset_dwell: true,
            };
        }

        if self.config.require_intent && cur_dist > prev_dist + slop {
            self.active = false;
            return CorridorDecision::CommitNow;
        }

        self.check_dwell_or_hold(sample.timestamp_us.raw())
    }

    /// Click / `PointerDown` priority: immediately cancels the corridor and commits.
    #[inline]
    pub fn on_pointer_down(&mut self, _pointer_id: u32) -> CorridorDecision {
        if !self.active {
            return CorridorDecision::Inactive;
        }
        self.active = false;
        CorridorDecision::CommitNow
    }

    /// Keyboard navigation preemption: immediately cancels the corridor and commits.
    #[inline]
    pub fn on_key_down(&mut self) -> CorridorDecision {
        if !self.active {
            return CorridorDecision::Inactive;
        }
        self.active = false;
        CorridorDecision::CommitNow
    }

    /// Dwell timer expiration callback.
    ///
    /// Commits if the corridor is still active and `now_us` has reached the dwell deadline
    /// (or when `now_us == 0`, for host wall-clock timer callbacks that don't pass a timestamp).
    #[inline]
    pub fn on_dwell_timeout(&mut self, now_us: u64) -> CorridorDecision {
        if !self.active {
            return CorridorDecision::Inactive;
        }
        let dwell_us = u64::from(self.config.dwell_ms.raw()).saturating_mul(1_000);
        if now_us == 0 || now_us.saturating_sub(self.last_progress_us.raw()) >= dwell_us {
            self.active = false;
            CorridorDecision::CommitNow
        } else {
            CorridorDecision::Hold {
                dwell_ms: self.remaining_dwell_ms(now_us),
                reset_dwell: false,
            }
        }
    }

    /// Pointer re-entered the active trigger or entered the target surface.
    #[inline]
    pub fn on_enter_safe_surface(&mut self) {
        self.active = false;
    }

    /// Pointer left the enclosing menu/overlay root completely.
    #[inline]
    pub fn on_leave_root(&mut self) {
        self.active = false;
    }

    #[inline]
    fn active_slop_px(&self, pointer_type: u8) -> f32 {
        let s = if pointer_type == NV_POINTER_TYPE_PEN {
            self.config.pen_slop_px
        } else {
            self.config.slop_px
        };
        if s.is_finite() && s >= 0.0 { s } else { 0.0 }
    }

    #[inline]
    fn remaining_dwell_ms(&self, now_us: u64) -> u32 {
        let dwell_us = u64::from(self.config.dwell_ms.raw()).saturating_mul(1_000);
        let elapsed = now_us.saturating_sub(self.last_progress_us.raw());
        let rem_us = dwell_us.saturating_sub(elapsed);
        ((rem_us + 999) / 1_000).min(u64::from(u32::MAX)) as u32
    }

    #[inline]
    fn check_dwell_or_hold(&mut self, now_us: u64) -> CorridorDecision {
        let dwell_us = u64::from(self.config.dwell_ms.raw()).saturating_mul(1_000);
        if self.config.dwell_ms.raw() == 0
            || now_us.saturating_sub(self.last_progress_us.raw()) >= dwell_us
        {
            self.active = false;
            CorridorDecision::CommitNow
        } else {
            CorridorDecision::Hold {
                dwell_ms: self.remaining_dwell_ms(now_us),
                reset_dwell: false,
            }
        }
    }
}

#[inline]
fn is_measured(r: Rect) -> bool {
    r.is_valid() && r.width > 0.0 && r.height > 0.0
}

#[inline]
fn dist_points(a: Point, b: Point) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}
