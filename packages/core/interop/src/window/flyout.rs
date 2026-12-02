//! Zero-allocation flyout anchor placement ([`compute_flyout_rect`], [`compute_flyout_placement`])
//! and status-item toggle-close debounce ([`ToggleDebounce`]) shared across all hosts
//! (`[INV:popover-dismiss-deterministic]`).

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
/// (discriminants match `desktop_menu.nve.rs::BarEdge`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nve_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum BarEdge {
    #[default]
    Unknown = 0,
    Top = 1,
    Bottom = 2,
    Left = 3,
    Right = 4,
}

/// Resolved flyout placement result returned by [`compute_flyout_placement`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlyoutPlacement {
    pub rect: WindowRect,
    pub resolved_edge: FlyoutEdge,
    pub flipped: bool,
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn sanitize_pos(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        fallback
    }
}

#[inline]
fn sanitize_coord(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Resolves the initial candidate edge before work-area overflow flipping.
#[inline]
fn initial_edge(
    preferred: FlyoutEdge,
    bar_edge: BarEdge,
    anchor: WindowRect,
    work: WindowRect,
    flyout_h: f32,
    gap: f32,
) -> FlyoutEdge {
    match preferred {
        FlyoutEdge::Top | FlyoutEdge::Bottom | FlyoutEdge::Left | FlyoutEdge::Right => preferred,
        FlyoutEdge::Auto => match bar_edge {
            BarEdge::Top => FlyoutEdge::Bottom,
            BarEdge::Bottom => FlyoutEdge::Top,
            BarEdge::Left => FlyoutEdge::Right,
            BarEdge::Right => FlyoutEdge::Left,
            BarEdge::Unknown => {
                let work_bottom = work.y + work.height;
                let room_below = work_bottom - (anchor.y + anchor.height + gap);
                let room_above = (anchor.y - gap) - work.y;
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
/// All rectangles are in top-left logical coordinates. Returns [`FlyoutPlacement`] containing the
/// clamped logical rectangle, the resolved edge, and whether the edge flipped to avoid clipping.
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
    let work_x = sanitize_coord(display_work_area.x, 0.0);
    let work_y = sanitize_coord(display_work_area.y, 0.0);
    let work_w = sanitize_pos(display_work_area.width, 1.0);
    let work_h = sanitize_pos(display_work_area.height, 1.0);
    let work = WindowRect::new(work_x, work_y, work_w, work_h);

    let anchor_w = sanitize_non_neg(anchor_rect.width);
    let anchor_h = sanitize_non_neg(anchor_rect.height);
    let anchor_x = sanitize_coord(anchor_rect.x, work_x + work_w * 0.5);
    let anchor_y = sanitize_coord(anchor_rect.y, work_y + work_h * 0.5);
    let anchor = WindowRect::new(anchor_x, anchor_y, anchor_w, anchor_h);

    let gap = sanitize_non_neg(anchor_gap);
    let raw_margin = sanitize_non_neg(clamp_margin);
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

    let avail_w = (work_w - margin_x * 2.0).max(f32::EPSILON);
    let avail_h = (work_h - margin_y * 2.0).max(f32::EPSILON);
    let w = sanitize_pos(content_width, 1.0).min(avail_w);
    let h = sanitize_pos(content_height, 1.0).min(avail_h);

    let min_x = work_x + margin_x;
    let max_x = (work_x + work_w - margin_x - w).max(min_x);
    let min_y = work_y + margin_y;
    let max_y = (work_y + work_h - margin_y - h).max(min_y);

    let work_right = work_x + work_w - margin_x;
    let work_bottom = work_y + work_h - margin_y;
    let work_left = min_x;
    let work_top = min_y;

    let candidate = initial_edge(preferred_edge, bar_edge, anchor, work, h, gap);

    let (resolved_edge, flipped) = match candidate {
        FlyoutEdge::Bottom => {
            let room_below = work_bottom - (anchor.y + anchor.height + gap);
            let room_above = (anchor.y - gap) - work_top;
            if room_below < h && room_above > room_below {
                (FlyoutEdge::Top, true)
            } else {
                (FlyoutEdge::Bottom, false)
            }
        }
        FlyoutEdge::Top => {
            let room_above = (anchor.y - gap) - work_top;
            let room_below = work_bottom - (anchor.y + anchor.height + gap);
            if room_above < h && room_below > room_above {
                (FlyoutEdge::Bottom, true)
            } else {
                (FlyoutEdge::Top, false)
            }
        }
        FlyoutEdge::Right => {
            let room_right = work_right - (anchor.x + anchor.width + gap);
            let room_left = (anchor.x - gap) - work_left;
            if room_right < w && room_left > room_right {
                (FlyoutEdge::Left, true)
            } else {
                (FlyoutEdge::Right, false)
            }
        }
        FlyoutEdge::Left => {
            let room_left = (anchor.x - gap) - work_left;
            let room_right = work_right - (anchor.x + anchor.width + gap);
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
            anchor.x + (anchor.width - w) * 0.5,
            anchor.y + anchor.height + gap,
        ),
        FlyoutEdge::Top => (
            anchor.x + (anchor.width - w) * 0.5,
            anchor.y - gap - h,
        ),
        FlyoutEdge::Right => (
            anchor.x + anchor.width + gap,
            anchor.y + (anchor.height - h) * 0.5,
        ),
        FlyoutEdge::Left => (
            anchor.x - gap - w,
            anchor.y + (anchor.height - h) * 0.5,
        ),
    };

    // When an anchor sits inside an adjacent OS bar (e.g. macOS menu bar at `anchor.bottom <= work_y`
    // or Windows taskbar at `anchor.y >= work_y + work_h`), allow `anchor_gap` on the bar-facing edge
    // instead of forcing the larger `clamp_margin`, while preserving `clamp_margin` on all other edges.
    let bar_eps = 0.5f32;
    let clamp_min_x = if resolved_edge == FlyoutEdge::Right
        && anchor.x + anchor.width <= work_x + bar_eps
    {
        work_x
    } else {
        min_x
    };
    let clamp_max_x = if resolved_edge == FlyoutEdge::Left
        && anchor.x >= work_x + work_w - bar_eps
    {
        (work_x + work_w - w).max(clamp_min_x)
    } else {
        max_x.max(clamp_min_x)
    };
    let clamp_min_y = if matches!(resolved_edge, FlyoutEdge::Bottom | FlyoutEdge::Auto)
        && anchor.y + anchor.height <= work_y + bar_eps
    {
        work_y
    } else {
        min_y
    };
    let clamp_max_y = if resolved_edge == FlyoutEdge::Top
        && anchor.y >= work_y + work_h - bar_eps
    {
        (work_y + work_h - h).max(clamp_min_y)
    } else {
        max_y.max(clamp_min_y)
    };

    let x = raw_x.clamp(clamp_min_x, clamp_max_x);
    let y = raw_y.clamp(clamp_min_y, clamp_max_y);

    FlyoutPlacement {
        rect: WindowRect::new(x, y, w, h),
        resolved_edge,
        flipped,
    }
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

/// Snaps a logical [`WindowRect`] to physical pixel boundaries for a display with `scale_factor`
/// while preserving clamping inside `display_work_area` (zero heap allocations).
#[inline]
pub fn snap_rect_to_scale(
    rect: WindowRect,
    display_work_area: WindowRect,
    scale_factor: f32,
) -> WindowRect {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        return rect;
    }
    let min_x_px = (display_work_area.x * scale_factor).ceil();
    let max_right_px = ((display_work_area.x + display_work_area.width) * scale_factor).floor();
    let min_y_px = (display_work_area.y * scale_factor).ceil();
    let max_bottom_px = ((display_work_area.y + display_work_area.height) * scale_factor).floor();
    let avail_w_px = (max_right_px - min_x_px).max(1.0);
    let avail_h_px = (max_bottom_px - min_y_px).max(1.0);

    let w_px = (rect.width * scale_factor).round().clamp(1.0, avail_w_px);
    let h_px = (rect.height * scale_factor).round().clamp(1.0, avail_h_px);
    let x_px = (rect.x * scale_factor)
        .round()
        .clamp(min_x_px, (max_right_px - w_px).max(min_x_px));
    let y_px = (rect.y * scale_factor)
        .round()
        .clamp(min_y_px, (max_bottom_px - h_px).max(min_y_px));
    WindowRect::new(
        x_px / scale_factor,
        y_px / scale_factor,
        w_px / scale_factor,
        h_px / scale_factor,
    )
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
///
/// Suppresses the cross-platform status-item toggle race where clicking the status item to dismiss
/// an open flyout first triggers `WM_ACTIVATE(WA_INACTIVE)` (Win32) or a global click monitor
/// (macOS) and milliseconds later delivers the status-item click event.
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
        Self {
            last_dismissed_ns: 0,
            window_ns: window_ms.saturating_mul(1_000_000),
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
    ///
    /// - Returns `false` if no dismissal is latched, if `now_ns < last_dismissed_ns` (non-monotonic
    ///   clock / stale event), or if `now_ns - last_dismissed_ns > window_ns`.
    /// - When both an `anchor_rect` was recorded AND `point` is provided, only suppresses clicks
    ///   landing inside `anchor_rect` (so clicking a different status item opens immediately).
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

    /// Checks [`Self::should_suppress_reopen`] and consumes (clears) the latched dismissal when
    /// suppressed so a subsequent intentional tap is not blocked.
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
