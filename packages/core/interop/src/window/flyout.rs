//! Zero-allocation flyout anchor placement ([`compute_flyout_rect`], [`compute_flyout_placement`])
//! and status-item toggle-close debounce ([`ToggleDebounce`]) shared across all hosts
//! (`[INV:popover-dismiss-deterministic]`).

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use super::{FlyoutEdge, WindowRect};

/// Default minimum logical-pixel gap between a flyout and display work-area edges
/// (matches `APP_SCENE_POLICY::FLYOUT_SCREEN_MARGIN_PX`).
pub const DEFAULT_FLYOUT_SCREEN_MARGIN_PX: f32 = 8.0;

/// Default logical-pixel gap between a flyout and its status-item / anchor rect
/// (matches `APP_SCENE_POLICY::FLYOUT_ANCHOR_GAP_PX`).
pub const DEFAULT_FLYOUT_ANCHOR_GAP_PX: f32 = 6.0;

/// Default debounce window in milliseconds suppressing the Win32 `WM_ACTIVATE(WA_INACTIVE)` /
/// macOS global-monitor dismiss-then-reopen race (matches `APP_SCENE_POLICY::TRAY_TOGGLE_DEBOUNCE_MS`).
pub const DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS: u64 = 200;

/// Screen edge hosting the OS menu bar, taskbar, or panel where a status item lives
/// (discriminants match `desktop_menu.nv.rs::BarEdge`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum BarEdge {
    /// Host did not report which screen edge holds the bar.
    #[default]
    Unknown = 0,
    /// Bar is anchored along the top display edge (e.g. macOS menu bar).
    Top = 1,
    /// Bar is anchored along the bottom display edge (e.g. Windows taskbar).
    Bottom = 2,
    /// Bar is anchored along the left display edge.
    Left = 3,
    /// Bar is anchored along the right display edge.
    Right = 4,
}

/// Resolved flyout placement result returned by [`compute_flyout_placement`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlyoutPlacement {
    /// Computed logical flyout rectangle clamped within the screen work area.
    pub rect: WindowRect,
    /// Final concrete edge (`Top`, `Bottom`, `Left`, `Right`) selected relative to the anchor.
    pub resolved_edge: FlyoutEdge,
    /// `true` if insufficient space forced flipping opposite the requested edge.
    pub flipped: bool,
}

/// Safe coordinate ceiling (`1e18`) keeping `f64` intermediates and `f32` outputs strictly finite
/// without overflow when callers pass extreme finite floats (e.g. `3e38`).
const MAX_SAFE_COORD_F64: f64 = 1.0e18;

#[inline]
fn sanitize_non_neg_f64(v: f32) -> f64 {
    if v.is_finite() && v >= 0.0 {
        (v as f64).min(MAX_SAFE_COORD_F64)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_pos_f64(v: f32, fallback: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        (v as f64).min(MAX_SAFE_COORD_F64)
    } else {
        fallback
    }
}

#[inline]
fn sanitize_coord_f64(v: f32, fallback: f64) -> f64 {
    if v.is_finite() {
        (v as f64).clamp(-MAX_SAFE_COORD_F64, MAX_SAFE_COORD_F64)
    } else {
        fallback
    }
}

#[inline]
fn safe_clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    let hi = hi.max(lo);
    if !v.is_finite() {
        return lo;
    }
    v.clamp(lo, hi)
}

/// Resolves the initial candidate edge before work-area overflow flipping.
#[inline]
#[allow(clippy::too_many_arguments)]
fn initial_edge(
    preferred: FlyoutEdge,
    bar_edge: BarEdge,
    anchor_y: f64,
    anchor_h: f64,
    work_y: f64,
    work_h: f64,
    flyout_h: f64,
    gap: f64,
) -> FlyoutEdge {
    match preferred {
        FlyoutEdge::Top | FlyoutEdge::Bottom | FlyoutEdge::Left | FlyoutEdge::Right => preferred,
        FlyoutEdge::Auto => match bar_edge {
            BarEdge::Top => FlyoutEdge::Bottom,
            BarEdge::Bottom => FlyoutEdge::Top,
            BarEdge::Left => FlyoutEdge::Right,
            BarEdge::Right => FlyoutEdge::Left,
            BarEdge::Unknown => {
                let work_bottom = work_y + work_h;
                let room_below = work_bottom - (anchor_y + anchor_h + gap);
                let room_above = (anchor_y - gap) - work_y;
                if room_below >= flyout_h || room_below >= room_above {
                    FlyoutEdge::Bottom
                } else {
                    FlyoutEdge::Top
                }
            }
        },
    }
}

/// Zero-allocation flyout placement with edge-flip and strict display work-area clamping across
/// multi-monitor, negative-origin, and mixed-DPI configurations (`[INV:popover-dismiss-deterministic]`).
///
/// All rectangles are in top-left logical coordinates. Internal math executes in `f64` with
/// non-finite/extreme-float sanitization so clamping can never panic or produce `NaN`/`inf`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn compute_flyout_placement(
    anchor_rect: WindowRect,
    content_width: f32,
    content_height: f32,
    display_work_area: WindowRect,
    preferred_edge: FlyoutEdge,
    bar_edge: BarEdge,
    anchor_gap: f32,
    clamp_margin: f32,
) -> FlyoutPlacement {
    let work_x = sanitize_coord_f64(display_work_area.x, 0.0);
    let work_y = sanitize_coord_f64(display_work_area.y, 0.0);
    let work_w = sanitize_pos_f64(display_work_area.width, 1.0);
    let work_h = sanitize_pos_f64(display_work_area.height, 1.0);

    let anchor_w = sanitize_non_neg_f64(anchor_rect.width);
    let anchor_h = sanitize_non_neg_f64(anchor_rect.height);
    let anchor_x = sanitize_coord_f64(anchor_rect.x, work_x + work_w * 0.5);
    let anchor_y = sanitize_coord_f64(anchor_rect.y, work_y + work_h * 0.5);

    let gap = sanitize_non_neg_f64(anchor_gap);
    let raw_margin = sanitize_non_neg_f64(clamp_margin);
    // Shrink margins cleanly if the display work area is narrower than `2 * margin`.
    let margin_x = if work_w > raw_margin * 2.0 {
        raw_margin
    } else {
        0.0
    };
    let margin_y = if work_h > raw_margin * 2.0 {
        raw_margin
    } else {
        0.0
    };

    let avail_w = (work_w - margin_x * 2.0).max(f32::EPSILON as f64);
    let avail_h = (work_h - margin_y * 2.0).max(f32::EPSILON as f64);
    let w = sanitize_pos_f64(content_width, 1.0).min(avail_w);
    let h = sanitize_pos_f64(content_height, 1.0).min(avail_h);

    let min_x = work_x + margin_x;
    let max_x = (work_x + work_w - margin_x - w).max(min_x);
    let min_y = work_y + margin_y;
    let max_y = (work_y + work_h - margin_y - h).max(min_y);

    let work_right = work_x + work_w - margin_x;
    let work_bottom = work_y + work_h - margin_y;
    let work_left = min_x;
    let work_top = min_y;

    let candidate = initial_edge(
        preferred_edge,
        bar_edge,
        anchor_y,
        anchor_h,
        work_y,
        work_h,
        h,
        gap,
    );

    let (resolved_edge, flipped) = match candidate {
        FlyoutEdge::Bottom => {
            let room_below = work_bottom - (anchor_y + anchor_h + gap);
            let room_above = (anchor_y - gap) - work_top;
            if room_below < h && room_above > room_below {
                (FlyoutEdge::Top, true)
            } else {
                (FlyoutEdge::Bottom, false)
            }
        }
        FlyoutEdge::Top => {
            let room_above = (anchor_y - gap) - work_top;
            let room_below = work_bottom - (anchor_y + anchor_h + gap);
            if room_above < h && room_below > room_above {
                (FlyoutEdge::Bottom, true)
            } else {
                (FlyoutEdge::Top, false)
            }
        }
        FlyoutEdge::Right => {
            let room_right = work_right - (anchor_x + anchor_w + gap);
            let room_left = (anchor_x - gap) - work_left;
            if room_right < w && room_left > room_right {
                (FlyoutEdge::Left, true)
            } else {
                (FlyoutEdge::Right, false)
            }
        }
        FlyoutEdge::Left => {
            let room_left = (anchor_x - gap) - work_left;
            let room_right = work_right - (anchor_x + anchor_w + gap);
            if room_left < w && room_right > room_left {
                (FlyoutEdge::Right, true)
            } else {
                (FlyoutEdge::Left, false)
            }
        }
        FlyoutEdge::Auto => (FlyoutEdge::Bottom, false),
    };

    let (raw_x, raw_y) = match resolved_edge {
        FlyoutEdge::Bottom | FlyoutEdge::Auto => (
            anchor_x + (anchor_w - w) * 0.5,
            anchor_y + anchor_h + gap,
        ),
        FlyoutEdge::Top => (anchor_x + (anchor_w - w) * 0.5, anchor_y - gap - h),
        FlyoutEdge::Right => (anchor_x + anchor_w + gap, anchor_y + (anchor_h - h) * 0.5),
        FlyoutEdge::Left => (anchor_x - gap - w, anchor_y + (anchor_h - h) * 0.5),
    };

    // When an anchor sits inside an adjacent OS bar (e.g. macOS menu bar at `anchor.bottom <= work_y`
    // or Windows taskbar at `anchor.y >= work_y + work_h`), allow `anchor_gap` on the bar-facing edge
    // instead of forcing the larger `clamp_margin`, while preserving `clamp_margin` on all other edges.
    let bar_eps = 0.5_f64;
    let clamp_min_x = if resolved_edge == FlyoutEdge::Right
        && anchor_x + anchor_w <= work_x + bar_eps
    {
        work_x
    } else {
        min_x
    };
    let clamp_max_x = if resolved_edge == FlyoutEdge::Left
        && anchor_x >= work_x + work_w - bar_eps
    {
        (work_x + work_w - w).max(clamp_min_x)
    } else {
        max_x.max(clamp_min_x)
    };
    let clamp_min_y = if matches!(resolved_edge, FlyoutEdge::Bottom | FlyoutEdge::Auto)
        && anchor_y + anchor_h <= work_y + bar_eps
    {
        work_y
    } else {
        min_y
    };
    let clamp_max_y = if resolved_edge == FlyoutEdge::Top
        && anchor_y >= work_y + work_h - bar_eps
    {
        (work_y + work_h - h).max(clamp_min_y)
    } else {
        max_y.max(clamp_min_y)
    };

    let x = safe_clamp_f64(raw_x, clamp_min_x, clamp_max_x);
    let y = safe_clamp_f64(raw_y, clamp_min_y, clamp_max_y);

    let (fx, fw) = clamp_axis_f32(x, w, work_x, work_x + work_w);
    let (fy, fh) = clamp_axis_f32(y, h, work_y, work_y + work_h);

    FlyoutPlacement {
        rect: WindowRect::new(fx, fy, fw, fh),
        resolved_edge,
        flipped,
    }
}

/// Converts a single axis `(pos, size)` back to `f32` while guaranteeing `pos >= work_lo` and
/// `pos + size <= work_hi` in `f32` arithmetic (preventing 1-ULP rounding bleed).
#[inline]
fn clamp_axis_f32(pos: f64, size: f64, work_lo: f64, work_hi: f64) -> (f32, f32) {
    let lo_f = work_lo as f32;
    let hi_f = work_hi as f32;
    let mut p = (pos as f32).clamp(lo_f, hi_f);
    let max_span = (hi_f - p).max(0.0);
    let mut s = (size as f32).clamp(0.0, max_span);
    if p + s > hi_f {
        s = s.next_down().max(0.0);
    }
    if p < lo_f {
        p = lo_f;
    }
    (p, s)
}

/// Zero-allocation convenience wrapper returning only the placed, clamped logical [`WindowRect`].
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn compute_flyout_rect(
    anchor_rect: WindowRect,
    content_width: f32,
    content_height: f32,
    display_work_area: WindowRect,
    preferred_edge: FlyoutEdge,
    bar_edge: BarEdge,
    anchor_gap: f32,
    clamp_margin: f32,
) -> WindowRect {
    compute_flyout_placement(
        anchor_rect,
        content_width,
        content_height,
        display_work_area,
        preferred_edge,
        bar_edge,
        anchor_gap,
        clamp_margin,
    )
    .rect
}

#[inline]
fn snap_axis(pos: f64, size: f64, work_lo: f64, work_hi: f64, sf: f64) -> (f32, f32) {
    let lo_f = work_lo as f32;
    let hi_f = work_hi as f32;
    let min_px = (work_lo * sf).ceil();
    let max_px = (work_hi * sf).floor();

    // Sub-pixel work area (< 1 physical pixel): keep strictly clamped within `[work_lo, work_hi]`.
    if !min_px.is_finite() || !max_px.is_finite() || max_px - min_px < 1.0 {
        let clamped_s = size.clamp(0.0, (work_hi - work_lo).max(0.0));
        let clamped_p = safe_clamp_f64(pos, work_lo, (work_hi - clamped_s).max(work_lo));
        return clamp_axis_f32(clamped_p, clamped_s, work_lo, work_hi);
    }

    let avail_px = max_px - min_px;
    let mut w_px = (size * sf).round().clamp(1.0, avail_px);
    let mut x_px = (pos * sf)
        .round()
        .clamp(min_px, (max_px - w_px).max(min_px));

    // Guard against 1-ULP `f32` division overshoot on fractional scales (e.g. 1.3, 1.25, 1.5, 1.75).
    let mut fx = (x_px / sf) as f32;
    if fx < lo_f && x_px + 1.0 <= max_px {
        x_px += 1.0;
        fx = (x_px / sf) as f32;
    }
    if fx < lo_f {
        fx = lo_f;
    }

    let mut fw = (w_px / sf) as f32;
    while fx + fw > hi_f && x_px > min_px {
        x_px -= 1.0;
        let cand = (x_px / sf) as f32;
        if cand < lo_f {
            break;
        }
        fx = cand;
    }
    while fx + fw > hi_f && w_px > 1.0 {
        w_px -= 1.0;
        fw = (w_px / sf) as f32;
    }
    if fx + fw > hi_f {
        fw = (hi_f - fx).max(0.0);
        if fx + fw > hi_f {
            fw = fw.next_down().max(0.0);
        }
    }
    (fx, fw)
}

/// Snaps a logical [`WindowRect`] to physical pixel boundaries for a display with `scale_factor`
/// while strictly guaranteeing the output stays finite and inside `display_work_area` even at
/// fractional scales (`1.25`, `1.3`, `1.5`, `1.75`) and sub-pixel work areas (zero allocations).
#[inline]
pub fn snap_rect_to_scale(
    rect: WindowRect,
    display_work_area: WindowRect,
    scale_factor: f32,
) -> WindowRect {
    let work_x = sanitize_coord_f64(display_work_area.x, 0.0);
    let work_y = sanitize_coord_f64(display_work_area.y, 0.0);
    let work_w = sanitize_pos_f64(display_work_area.width, 1.0);
    let work_h = sanitize_pos_f64(display_work_area.height, 1.0);

    let rx = sanitize_coord_f64(rect.x, work_x);
    let ry = sanitize_coord_f64(rect.y, work_y);
    let rw = sanitize_non_neg_f64(rect.width).min(work_w);
    let rh = sanitize_non_neg_f64(rect.height).min(work_h);

    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        let (fx, fw) = clamp_axis_f32(
            safe_clamp_f64(rx, work_x, (work_x + work_w - rw).max(work_x)),
            rw,
            work_x,
            work_x + work_w,
        );
        let (fy, fh) = clamp_axis_f32(
            safe_clamp_f64(ry, work_y, (work_y + work_h - rh).max(work_y)),
            rh,
            work_y,
            work_y + work_h,
        );
        return WindowRect::new(fx, fy, fw, fh);
    }

    let sf = (scale_factor as f64).min(1.0e6);
    let (fx, fw) = snap_axis(rx, rw, work_x, work_x + work_w, sf);
    let (fy, fh) = snap_axis(ry, rh, work_y, work_y + work_h, sf);
    WindowRect::new(fx, fy, fw, fh)
}

#[inline]
fn rect_contains_point(rect: WindowRect, px: f32, py: f32) -> bool {
    px.is_finite()
        && py.is_finite()
        && rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width >= 0.0
        && rect.height >= 0.0
        && px >= rect.x
        && px <= rect.x + rect.width
        && py >= rect.y
        && py <= rect.y + rect.height
}

/// Zero-allocation monotonic toggle-close debounce state machine
/// (`[INV:popover-dismiss-deterministic]`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToggleDebounce {
    last_dismissed_ns: u64,
    window_ns: u64,
    anchor_rect: WindowRect,
    has_dismissal: bool,
    has_anchor_rect: bool,
}

impl Default for ToggleDebounce {
    #[inline]
    fn default() -> Self {
        Self::with_default_window()
    }
}

impl ToggleDebounce {
    /// Creates a debounce state machine with an explicit suppression window in milliseconds.
    #[inline]
    pub const fn new(window_ms: u64) -> Self {
        Self::from_raw_ns(window_ms.saturating_mul(1_000_000))
    }

    /// Creates a debounce state machine with an exact suppression window in nanoseconds
    /// (preserving sub-millisecond windows across C ABI boundaries without truncation).
    #[inline]
    pub const fn from_raw_ns(window_ns: u64) -> Self {
        Self {
            last_dismissed_ns: 0,
            window_ns,
            anchor_rect: WindowRect::new(0.0, 0.0, 0.0, 0.0),
            has_dismissal: false,
            has_anchor_rect: false,
        }
    }

    /// Creates a debounce state machine using [`DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS`] (200 ms).
    #[inline]
    pub const fn with_default_window() -> Self {
        Self::new(DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS)
    }

    /// Configured suppression window in nanoseconds.
    #[inline]
    pub const fn window_ns(&self) -> u64 {
        self.window_ns
    }

    /// Records a transient dismissal at monotonic timestamp `now_ns` with an optional status-item
    /// logical screen `anchor_rect`.
    #[inline]
    pub fn record_dismissal(&mut self, now_ns: u64, anchor_rect: Option<WindowRect>) {
        self.last_dismissed_ns = now_ns;
        self.has_dismissal = true;
        match anchor_rect {
            Some(r) => {
                self.anchor_rect = r;
                self.has_anchor_rect = true;
            }
            None => {
                self.anchor_rect = WindowRect::new(0.0, 0.0, 0.0, 0.0);
                self.has_anchor_rect = false;
            }
        }
    }

    /// Clears any latched dismissal state.
    #[inline]
    pub fn clear(&mut self) {
        self.has_dismissal = false;
        self.has_anchor_rect = false;
        self.last_dismissed_ns = 0;
    }

    /// Pure read-only check returning `true` when a toggle click at monotonic timestamp `now_ns`
    /// (and optional logical screen click `point`) should be suppressed as a dismiss-reopen bounce.
    #[inline]
    pub fn should_suppress_reopen(&self, now_ns: u64, point: Option<(f32, f32)>) -> bool {
        if !self.has_dismissal {
            return false;
        }
        let Some(elapsed) = now_ns.checked_sub(self.last_dismissed_ns) else {
            return false;
        };
        if elapsed >= self.window_ns {
            return false;
        }
        if self.has_anchor_rect
            && let Some((px, py)) = point
        {
            return rect_contains_point(self.anchor_rect, px, py);
        }
        true
    }

    /// Consuming check: returns `true` and clears the latched dismissal if suppressed, so only one
    /// status-item bounce click is eaten per dismissal.
    #[inline]
    pub fn should_suppress_and_consume(&mut self, now_ns: u64, point: Option<(f32, f32)>) -> bool {
        if self.should_suppress_reopen(now_ns, point) {
            self.clear();
            true
        } else {
            false
        }
    }
}
