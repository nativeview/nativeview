//! Zero-allocation edge auto-scroll engine supporting smooth speed ramping, RTL horizontal
//! scroll coordinates, and nested scroll container chaining.

use nativeview_store::NodeId;

use super::geometry::{DndContainerId, DndPoint, DndRect};

/// Default distance from a scrollport edge (in logical px) that activates auto-scroll.
pub const DEFAULT_AUTO_SCROLL_EDGE_PX: f32 = 48.0;

/// Default maximum auto-scroll velocity in logical px/s at the scrollport boundary.
pub const DEFAULT_AUTO_SCROLL_MAX_SPEED: f32 = 720.0;

/// Default acceleration curve exponent (`1.0` = linear, `> 1.0` = smooth ease-in ramp).
pub const DEFAULT_AUTO_SCROLL_EXPONENT: f32 = 1.6;

/// Minimum non-zero auto-scroll speed (logical px/s) that requests frame ticks and emits scroll
/// steps. Combined with the per-scrollport `f64` remainder accumulator and zero-epsilon clamped
/// emission (`dx != 0.0 || dy != 0.0`), demand and step emission agree across all scroll offsets.
pub(crate) const MIN_AUTO_SCROLL_SPEED_PX_PER_SEC: f32 = 2.0;

/// Configuration for edge auto-scrolling during an active drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoScrollConfig {
    /// Whether edge auto-scrolling is enabled.
    pub enabled: bool,
    /// Width/height of the active edge activation band in logical pixels.
    pub edge_zone_px: f32,
    /// Peak scroll speed in logical pixels per second at the scrollport border.
    pub max_speed_px_per_sec: f32,
    /// Ease-in ramp exponent (`>= 1.0` for smooth slow-start acceleration).
    pub acceleration_exponent: f32,
}

impl Default for AutoScrollConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoScrollConfig {
    /// Creates the default auto-scroll configuration (`48` px edge zone, `720` px/s max speed).
    #[inline]
    pub const fn new() -> Self {
        Self {
            enabled: true,
            edge_zone_px: DEFAULT_AUTO_SCROLL_EDGE_PX,
            max_speed_px_per_sec: DEFAULT_AUTO_SCROLL_MAX_SPEED,
            acceleration_exponent: DEFAULT_AUTO_SCROLL_EXPONENT,
        }
    }

    /// Returns a disabled auto-scroll configuration.
    #[inline]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::new()
        }
    }

    /// Sets the edge activation zone depth in logical pixels.
    #[inline]
    pub const fn edge_zone_px(mut self, px: f32) -> Self {
        self.edge_zone_px = if px.is_finite() && px > 0.0 {
            px
        } else {
            DEFAULT_AUTO_SCROLL_EDGE_PX
        };
        self
    }

    /// Sets the maximum auto-scroll speed in logical px/s.
    #[inline]
    pub const fn max_speed_px_per_sec(mut self, speed: f32) -> Self {
        self.max_speed_px_per_sec = if speed.is_finite() && speed >= 0.0 {
            speed
        } else {
            DEFAULT_AUTO_SCROLL_MAX_SPEED
        };
        self
    }

    /// Sets the smooth ramp exponent (clamped `>= 1.0`).
    #[inline]
    pub const fn acceleration_exponent(mut self, exp: f32) -> Self {
        self.acceleration_exponent = if exp.is_finite() && exp >= 1.0 {
            exp
        } else {
            DEFAULT_AUTO_SCROLL_EXPONENT
        };
        self
    }

    /// Sanitizes all float parameters against `NaN`, infinities, and out-of-range values.
    #[inline]
    pub const fn sanitized(self) -> Self {
        Self {
            enabled: self.enabled,
            edge_zone_px: if self.edge_zone_px.is_finite() && self.edge_zone_px > 0.0 {
                self.edge_zone_px
            } else {
                DEFAULT_AUTO_SCROLL_EDGE_PX
            },
            max_speed_px_per_sec: if self.max_speed_px_per_sec.is_finite()
                && self.max_speed_px_per_sec >= 0.0
            {
                self.max_speed_px_per_sec
            } else {
                DEFAULT_AUTO_SCROLL_MAX_SPEED
            },
            acceleration_exponent: if self.acceleration_exponent.is_finite()
                && self.acceleration_exponent >= 1.0
            {
                self.acceleration_exponent
            } else {
                DEFAULT_AUTO_SCROLL_EXPONENT
            },
        }
    }
}

/// Snapshot of one registered scrollable container participating in drag auto-scroll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollContainerState {
    /// Container identifier owning this scrollport.
    pub container_id: DndContainerId,
    /// Underlying scene [`NodeId`] receiving programmatic scroll requests.
    pub node_id: NodeId,
    /// Measured viewport rectangle of the scroll container in surface coordinates.
    pub viewport_rect: DndRect,
    /// Current horizontal scroll offset (`[0, max_x]` in LTR, `[-max_x, 0]` in RTL).
    pub scroll_x: f32,
    /// Current vertical scroll offset (`[0, max_y]`).
    pub scroll_y: f32,
    /// Total scrollable content width in logical pixels.
    pub content_width: f32,
    /// Total scrollable content height in logical pixels.
    pub content_height: f32,
    /// Whether horizontal scrolling is allowed on this container.
    pub allow_x: bool,
    /// Whether vertical scrolling is allowed on this container.
    pub allow_y: bool,
    /// Whether horizontal scrolling follows right-to-left negative offsets (`[-max_x, 0]`).
    pub rtl: bool,
    /// Nesting depth (`0` = outermost; higher values are nested deeper inside ancestors).
    pub nesting_depth: u16,
    /// How much of the top of the viewport stays where it is, as the heading of a lane. What scrolls is hidden there.
    pub header: f32,
}

impl ScrollContainerState {
    /// A scrollport that nothing is known about yet, and that scrolls in no direction.
    pub const fn new(container_id: DndContainerId) -> Self {
        Self {
            container_id,
            node_id: NodeId::NULL,
            viewport_rect: DndRect::ZERO,
            scroll_x: 0.0,
            scroll_y: 0.0,
            content_width: 0.0,
            content_height: 0.0,
            allow_x: false,
            allow_y: false,
            rtl: false,
            nesting_depth: 0,
            header: 0.0,
        }
    }

    /// The part of the viewport where people see what scrolls.
    #[inline]
    pub fn content_rect(&self) -> DndRect {
        let viewport = self.viewport_rect;
        let header = if self.header.is_finite() { self.header.clamp(0.0, viewport.height.max(0.0)) } else { 0.0 };
        DndRect::new(viewport.x, viewport.y + header, viewport.width, viewport.height - header)
    }

    /// Maximum horizontal scroll distance (`>= 0.0`).
    #[inline]
    pub fn max_scroll_x(&self) -> f32 {
        if self.viewport_rect.is_valid() && self.content_width.is_finite() {
            (self.content_width - self.viewport_rect.width).max(0.0)
        } else {
            0.0
        }
    }

    /// Maximum vertical scroll distance (`>= 0.0`).
    #[inline]
    pub fn max_scroll_y(&self) -> f32 {
        if self.viewport_rect.is_valid() && self.content_height.is_finite() {
            (self.content_height - self.viewport_rect.height).max(0.0)
        } else {
            0.0
        }
    }

    /// Clamps a horizontal scroll offset into this container's valid range (`[-max, 0]` for RTL).
    #[inline]
    pub fn clamp_scroll_x(&self, x: f32) -> f32 {
        let max_x = self.max_scroll_x();
        if self.rtl {
            x.clamp(-max_x, 0.0)
        } else {
            x.clamp(0.0, max_x)
        }
    }

    /// Clamps a vertical scroll offset into `[0, max_scroll_y]`.
    #[inline]
    pub fn clamp_scroll_y(&self, y: f32) -> f32 {
        y.clamp(0.0, self.max_scroll_y())
    }
}

/// Reusable per-scrollport `f64` sub-ULP fractional displacement accumulator so small per-frame
/// edge-scroll deltas (e.g. `2 px/s` at 120/240 Hz at large scroll offsets like `1_048_576`)
/// accumulate and advance smoothly instead of rounding to zero on every frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AutoScrollRemainder {
    /// Retained unapplied horizontal fractional displacement in logical pixels.
    pub x: f64,
    /// Retained unapplied vertical fractional displacement in logical pixels.
    pub y: f64,
}

/// One computed programmatic scroll advance emitted by [`compute_nested_auto_scroll`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollStep {
    /// Owning container identifier.
    pub container_id: DndContainerId,
    /// Target scroll container [`NodeId`].
    pub node_id: NodeId,
    /// Next clamped horizontal scroll offset.
    pub next_scroll_x: f32,
    /// Next clamped vertical scroll offset.
    pub next_scroll_y: f32,
    /// Applied horizontal offset delta (`next_scroll_x - prev_scroll_x`).
    pub dx: f32,
    /// Applied vertical offset delta (`next_scroll_y - prev_scroll_y`).
    pub dy: f32,
}

#[inline]
fn ramp_edge_speed(dist_from_edge: f32, zone_px: f32, config: AutoScrollConfig) -> f32 {
    if !dist_from_edge.is_finite() || zone_px <= 0.0 || dist_from_edge >= zone_px {
        return 0.0;
    }
    let normalized = ((zone_px - dist_from_edge.max(0.0)) / zone_px).clamp(0.0, 1.0);
    let speed = normalized.powf(config.acceleration_exponent) * config.max_speed_px_per_sec;
    if speed.is_finite() && speed >= MIN_AUTO_SCROLL_SPEED_PX_PER_SEC {
        speed
    } else {
        0.0
    }
}

/// Computes signed `(vx, vy)` auto-scroll velocity in logical px/s for `pointer` inside
/// `container`.
///
/// Positive `vx` moves content to the right (revealing farther right content in LTR, or returning
/// toward `0` from negative offsets in RTL); negative `vx` reveals farther left content (more
/// negative in RTL, toward `0` in LTR). Returns `(0.0, 0.0)` when `pointer` is outside
/// `container.viewport_rect`, outside every edge band, or below
/// `MIN_AUTO_SCROLL_SPEED_PX_PER_SEC`.
pub fn compute_auto_scroll_velocity(
    pointer: DndPoint,
    container: &ScrollContainerState,
    config: AutoScrollConfig,
) -> (f32, f32) {
    let config = config.sanitized();
    if !config.enabled
        || !pointer.is_finite()
        || !container.viewport_rect.contains(pointer)
        || config.max_speed_px_per_sec < MIN_AUTO_SCROLL_SPEED_PX_PER_SEC
    {
        return (0.0, 0.0);
    }
    // Over a header, what is below it scrolls as fast as at its edge.
    let r = container.content_rect();
    let zone_x = config.edge_zone_px.min(r.width * 0.45);
    let zone_y = config.edge_zone_px.min(r.height * 0.45);

    let vx = if container.allow_x && container.max_scroll_x() > 0.0 {
        let dist_left = pointer.x - r.x;
        let dist_right = r.right() - pointer.x;
        if dist_left < zone_x && dist_left <= dist_right {
            -ramp_edge_speed(dist_left, zone_x, config)
        } else if dist_right < zone_x {
            ramp_edge_speed(dist_right, zone_x, config)
        } else {
            0.0
        }
    } else {
        0.0
    };

    let vy = if container.allow_y && container.max_scroll_y() > 0.0 {
        let dist_top = pointer.y - r.y;
        let dist_bottom = r.bottom() - pointer.y;
        if dist_top < zone_y && dist_top <= dist_bottom {
            -ramp_edge_speed(dist_top, zone_y, config)
        } else if dist_bottom < zone_y {
            ramp_edge_speed(dist_bottom, zone_y, config)
        } else {
            0.0
        }
    } else {
        0.0
    };

    (vx, vy)
}

/// Returns `true` iff at least one container in `containers` has both eligible auto-scroll speed
/// (`>= MIN_AUTO_SCROLL_SPEED_PX_PER_SEC`) and at least one representable `f32` step of unclamped
/// scroll travel remaining along that axis.
pub fn has_auto_scroll_demand(
    pointer: DndPoint,
    containers: &[ScrollContainerState],
    config: AutoScrollConfig,
) -> bool {
    let config = config.sanitized();
    if !config.enabled || !pointer.is_finite() {
        return false;
    }
    containers.iter().any(|c| {
        let (vx, vy) = compute_auto_scroll_velocity(pointer, c, config);
        let cur_x = c.clamp_scroll_x(c.scroll_x);
        let (min_x, max_x) = if c.rtl {
            (-c.max_scroll_x(), 0.0)
        } else {
            (0.0, c.max_scroll_x())
        };
        let can_x = vx.abs() >= MIN_AUTO_SCROLL_SPEED_PX_PER_SEC
            && if vx > 0.0 {
                cur_x < max_x
            } else {
                cur_x > min_x
            };

        let cur_y = c.clamp_scroll_y(c.scroll_y);
        let max_y = c.max_scroll_y();
        let can_y = vy.abs() >= MIN_AUTO_SCROLL_SPEED_PX_PER_SEC
            && if vy > 0.0 { cur_y < max_y } else { cur_y > 0.0 };

        can_x || can_y
    })
}

/// Evaluates nested scroll containers from innermost (`highest nesting_depth`) to outermost with
/// zero heap allocations, chaining along any axis where an inner scroll container has reached its
/// scroll boundary.
///
/// Writes resulting steps into `out` and returns the number of entries written.
pub fn compute_nested_auto_scroll(
    pointer: DndPoint,
    containers: &[ScrollContainerState],
    config: AutoScrollConfig,
    dt_s: f32,
    out: &mut [ScrollStep],
) -> usize {
    compute_nested_auto_scroll_with_remainder(pointer, containers, &mut [], config, dt_s, out)
}

/// Evaluates nested scroll containers like [`compute_nested_auto_scroll`] while retaining
/// unapplied sub-ULP fractional displacement in `remainders` (aligned 1:1 with `containers`).
pub fn compute_nested_auto_scroll_with_remainder(
    pointer: DndPoint,
    containers: &[ScrollContainerState],
    remainders: &mut [AutoScrollRemainder],
    config: AutoScrollConfig,
    dt_s: f32,
    out: &mut [ScrollStep],
) -> usize {
    let config = config.sanitized();
    if !config.enabled
        || !pointer.is_finite()
        || !dt_s.is_finite()
        || dt_s <= 0.0
        || containers.is_empty()
        || out.is_empty()
    {
        return 0;
    }

    // Track whether an inner container already consumed X or Y scrolling so outer containers only
    // chain on axes that still have unconsumed edge demand.
    let mut consumed_x = false;
    let mut consumed_y = false;
    let mut written = 0usize;

    // Walk distinct nesting depths in strictly descending order without allocating a sort buffer.
    let mut max_depth_ceiling = u16::MAX;
    loop {
        if (consumed_x && consumed_y) || written >= out.len() {
            break;
        }
        let mut next_depth: Option<u16> = None;
        for c in containers {
            if c.nesting_depth <= max_depth_ceiling && c.viewport_rect.contains(pointer) {
                next_depth =
                    Some(next_depth.map_or(c.nesting_depth, |cur| cur.max(c.nesting_depth)));
            }
        }
        let Some(depth) = next_depth else {
            break;
        };

        for (idx, c) in containers.iter().enumerate() {
            if c.nesting_depth != depth || !c.viewport_rect.contains(pointer) {
                continue;
            }
            if written >= out.len() {
                break;
            }
            let (vx, vy) = compute_auto_scroll_velocity(pointer, c, config);
            let cur_x = c.clamp_scroll_x(c.scroll_x);
            let cur_y = c.clamp_scroll_y(c.scroll_y);
            let (min_x, max_x) = if c.rtl {
                (-c.max_scroll_x(), 0.0)
            } else {
                (0.0, c.max_scroll_x())
            };
            let max_y = c.max_scroll_y();

            let (rem_x, rem_y) = match remainders.get_mut(idx) {
                Some(r) => (Some(&mut r.x), Some(&mut r.y)),
                None => (None, None),
            };
            let (next_x, dx, active_x) =
                accumulate_scroll_axis(cur_x, min_x, max_x, vx, dt_s, consumed_x, rem_x);
            let (next_y, dy, active_y) =
                accumulate_scroll_axis(cur_y, 0.0, max_y, vy, dt_s, consumed_y, rem_y);

            if active_x {
                consumed_x = true;
            }
            if active_y {
                consumed_y = true;
            }
            if dx != 0.0 || dy != 0.0 {
                out[written] = ScrollStep {
                    container_id: c.container_id,
                    node_id: c.node_id,
                    next_scroll_x: next_x,
                    next_scroll_y: next_y,
                    dx,
                    dy,
                };
                written += 1;
            }
        }

        if depth == 0 {
            break;
        }
        max_depth_ceiling = depth - 1;
    }

    written
}

/// Advances one scroll axis with `f64` sub-ULP fractional carry so slow speeds at large offsets
/// or high refresh rates (120/240 Hz) accumulate accurately without rounding to zero forever.
#[inline]
fn accumulate_scroll_axis(
    cur: f32,
    min_b: f32,
    max_b: f32,
    vel: f32,
    dt_s: f32,
    consumed: bool,
    rem: Option<&mut f64>,
) -> (f32, f32, bool) {
    if consumed || vel.abs() < MIN_AUTO_SCROLL_SPEED_PX_PER_SEC {
        if let Some(r) = rem {
            *r = 0.0;
        }
        return (cur, 0.0, false);
    }
    if (vel > 0.0 && cur >= max_b) || (vel < 0.0 && cur <= min_b) {
        if let Some(r) = rem {
            *r = 0.0;
        }
        return (cur, 0.0, false);
    }
    let prev_rem = rem.as_deref().copied().unwrap_or(0.0);
    let acc = prev_rem + f64::from(vel) * f64::from(dt_s);
    let raw = ((f64::from(cur) + acc) as f32).clamp(min_b, max_b);
    // Prevent residual sign flip from ever emitting a step opposite to `vel`.
    let next = if vel > 0.0 {
        raw.max(cur)
    } else {
        raw.min(cur)
    };
    let applied = f64::from(next) - f64::from(cur);
    if let Some(r) = rem {
        let hit_bound = (vel > 0.0 && next >= max_b) || (vel < 0.0 && next <= min_b);
        *r = if hit_bound { 0.0 } else { acc - applied };
    }
    (next, applied as f32, true)
}
