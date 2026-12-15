//! Zero-allocation safe-polygon hover corridor state machine and reactive dwell controller.
//!
//! Shared across cascading submenus (`context_menu::Sub`, `menu::Sub`, `DropdownMenu`),
//! `HoverCard`, `Tooltip`, and custom-rendered desktop menus so diagonal pointer movement
//! across sibling triggers or gaps stays open while leaving the corridor switches immediately,
//! pausing inside commits after a brief dwell, and clicking or keyboard navigation takes
//! immediate priority.

use nativeview_abi::{NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::LayoutRect;
use nativeview_layout::overlay::{point_in_buffered_safe_polygon, Point, Rect};
use nativeview_reactive::{on_cleanup, Callback, StoredValue, Task};
use nativeview_store::ValidatedEvent;

/// Default polygon buffer in logical points around the apex and target corners.
pub const DEFAULT_CORRIDOR_BUFFER_PX: f32 = 2.0;
/// Default mouse micro-movement jitter deadzone in logical points.
pub const DEFAULT_CORRIDOR_SLOP_PX: f32 = 2.0;
/// Default stylus/pen micro-movement jitter deadzone in logical points.
pub const DEFAULT_CORRIDOR_PEN_SLOP_PX: f32 = 4.0;
/// Default dwell timeout in milliseconds when the pointer pauses inside the corridor.
pub const DEFAULT_CORRIDOR_DWELL_MS: u32 = 140;

/// Converts an engine [`LayoutRect`] into an overlay [`Rect`].
#[inline]
pub const fn layout_to_rect(r: LayoutRect) -> Rect {
    Rect::new(r.x, r.y, r.width, r.height)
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
    pub dwell_ms: u32,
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
            dwell_ms: DEFAULT_CORRIDOR_DWELL_MS,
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
    pub pointer_id: u32,
    /// `NV_POINTER_TYPE_*` device discriminant (`MOUSE`, `PEN`, `TOUCH`).
    pub pointer_type: u8,
    /// Monotonic event timestamp in microseconds.
    pub timestamp_us: u64,
}

impl PointerSample {
    /// Creates a primary mouse sample.
    #[inline]
    pub const fn mouse(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            timestamp_us,
        }
    }

    /// Creates a primary pen/stylus sample.
    #[inline]
    pub const fn pen(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_PEN,
            timestamp_us,
        }
    }

    /// Creates a primary touch sample.
    #[inline]
    pub const fn touch(x: f32, y: f32, timestamp_us: u64) -> Self {
        Self {
            pos: Point::new(x, y),
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            timestamp_us,
        }
    }

    /// Extracts a [`PointerSample`] from a [`ValidatedEvent`].
    #[inline]
    pub const fn from_event(ev: &ValidatedEvent<'_>) -> Self {
        Self {
            pos: Point::new(ev.x(), ev.y()),
            pointer_id: ev.pointer_id(),
            pointer_type: ev.pointer_type(),
            timestamp_us: ev.timestamp().raw(),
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
    pointer_id: u32,
    pointer_type: u8,
    anchor: Point,
    last_progress_pos: Point,
    last_progress_us: u64,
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
            pointer_id: 0,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            anchor: Point::new(0.0, 0.0),
            last_progress_pos: Point::new(0.0, 0.0),
            last_progress_us: 0,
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
                dwell_ms: self.remaining_dwell_ms(sample.timestamp_us),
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
            return self.check_dwell_or_hold(sample.timestamp_us);
        };

        if tr.contains_point(sample.pos) {
            self.active = false;
            return CorridorDecision::InsideTarget;
        }

        let in_poly =
            point_in_buffered_safe_polygon(sample.pos, self.anchor, tr, self.config.buffer_px);
        if !in_poly {
            if dist_points(sample.pos, self.last_progress_pos) <= slop {
                return self.check_dwell_or_hold(sample.timestamp_us);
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
                dwell_ms: self.config.dwell_ms,
                reset_dwell: true,
            };
        }

        if self.config.require_intent && cur_dist > prev_dist + slop {
            self.active = false;
            return CorridorDecision::CommitNow;
        }

        self.check_dwell_or_hold(sample.timestamp_us)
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
        let dwell_us = u64::from(self.config.dwell_ms).saturating_mul(1_000);
        if now_us == 0 || now_us.saturating_sub(self.last_progress_us) >= dwell_us {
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
        let dwell_us = u64::from(self.config.dwell_ms).saturating_mul(1_000);
        let elapsed = now_us.saturating_sub(self.last_progress_us);
        let rem_us = dwell_us.saturating_sub(elapsed);
        ((rem_us + 999) / 1_000).min(u64::from(u32::MAX)) as u32
    }

    #[inline]
    fn check_dwell_or_hold(&mut self, now_us: u64) -> CorridorDecision {
        let dwell_us = u64::from(self.config.dwell_ms).saturating_mul(1_000);
        if self.config.dwell_ms == 0 || now_us.saturating_sub(self.last_progress_us) >= dwell_us {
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

/// Reactive cancellable dwell-timer controller wrapping [`HoverCorridor`].
///
/// Automatically cancels any pending timer when the owning reactive scope disposes.
#[derive(Clone, Copy)]
pub struct HoverCorridorController {
    corridor: StoredValue<HoverCorridor>,
    dwell_task: StoredValue<Option<Task>>,
    dwell_gen: StoredValue<u64>,
}

impl HoverCorridorController {
    /// Creates a new scope-bound controller with automatic cleanup on unmount.
    pub fn new(config: CorridorConfig) -> Self {
        let corridor = StoredValue::new(HoverCorridor::new(config));
        let dwell_task = StoredValue::new(Option::<Task>::None);
        let dwell_gen = StoredValue::new(0u64);
        on_cleanup(move || {
            let _ = dwell_task.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
        });
        Self {
            corridor,
            dwell_task,
            dwell_gen,
        }
    }

    /// Returns `true` when the corridor is currently active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.corridor.with(|c| c.is_active())
    }

    /// Cancels any active corridor and pending dwell timer.
    pub fn cancel(&self) {
        self.cancel_timer();
        let _ = self.corridor.try_write(HoverCorridor::reset);
    }

    /// Arms the corridor and schedules the initial dwell timer invoking `on_commit` on expiry.
    pub fn arm(
        &self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
        on_commit: Callback<()>,
    ) -> bool {
        self.cancel_timer();
        let dwell_ms = self.corridor.with(|c| c.config().dwell_ms);
        if dwell_ms == 0 {
            let _ = self.corridor.try_write(HoverCorridor::reset);
            return false;
        }
        let armed = self
            .corridor
            .with_mut(|c| c.arm(sample, trigger_rect, target_rect));
        if armed {
            self.schedule_dwell(dwell_ms, on_commit);
        }
        armed
    }

    /// Feeds a pointer movement sample and manages the dwell timer automatically.
    pub fn on_pointer_move(
        &self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
        descendant_rects: &[Rect],
        on_commit: Callback<()>,
    ) -> CorridorDecision {
        let decision = self.corridor.with_mut(|c| {
            c.on_pointer_move(sample, trigger_rect, target_rect, descendant_rects)
        });
        match decision {
            CorridorDecision::Hold {
                dwell_ms,
                reset_dwell: true,
            } => {
                self.schedule_dwell(dwell_ms, on_commit);
            }
            CorridorDecision::InsideTarget | CorridorDecision::CommitNow => {
                self.cancel_timer();
            }
            CorridorDecision::Inactive | CorridorDecision::Hold { reset_dwell: false, .. } => {}
        }
        decision
    }

    /// Click / `PointerDown` preemption.
    pub fn on_pointer_down(&self, pointer_id: u32) -> CorridorDecision {
        self.cancel_timer();
        self.corridor.with_mut(|c| c.on_pointer_down(pointer_id))
    }

    /// Keyboard navigation preemption.
    pub fn on_key_down(&self) -> CorridorDecision {
        self.cancel_timer();
        self.corridor.with_mut(HoverCorridor::on_key_down)
    }

    fn cancel_timer(&self) {
        let _ = self.dwell_gen.try_write(|g| *g = g.wrapping_add(1));
        let _ = self.dwell_task.try_write(|slot| {
            if let Some(t) = slot.take() {
                t.cancel();
            }
        });
    }

    fn schedule_dwell(&self, dwell_ms: u32, on_commit: Callback<()>) {
        self.cancel_timer();
        if dwell_ms == 0 {
            let _ = self.corridor.try_write(HoverCorridor::reset);
            let _ = on_commit.try_call(());
            return;
        }
        let expected_gen = self.dwell_gen.with(|g| *g);
        let corridor = self.corridor;
        let dwell_task = self.dwell_task;
        let dwell_gen = self.dwell_gen;
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(dwell_ms).await;
            let current_gen = dwell_gen.try_with(|g| *g).unwrap_or(expected_gen.wrapping_add(1));
            if current_gen != expected_gen {
                return;
            }
            let _ = dwell_task.try_write(|slot| {
                slot.take();
            });
            let should_commit = corridor
                .try_write(|c| c.on_dwell_timeout(0) == CorridorDecision::CommitNow)
                .unwrap_or(false);
            if should_commit {
                let _ = on_commit.try_call(());
            }
        });
        let _ = self.dwell_task.try_write(|slot| {
            *slot = task;
        });
    }
}
