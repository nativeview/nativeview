//! Pointer activation distance threshold, touch long-press disambiguation, composable
//! `nativeview-gestures` integration, and target-scoped single-use trailing-click suppression.

use nativeview_abi::{NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::is_within_subtree;
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::view::Gesture;
use nativeview_gestures::{GestureSpec, LongPressConfig, LongPressEvent, PanConfig, PointerKinds};
use nativeview_store::{NodeId, NodeStore};

use super::geometry::{DndPoint, DndRect};

/// Default pointer movement threshold in logical pixels before a mouse drag activates.
pub const DEFAULT_POINTER_ACTIVATION_DISTANCE_PX: f32 = 5.0;

/// Default hold duration in milliseconds before a touch contact activates drag instead of scroll.
pub const DEFAULT_TOUCH_LONG_PRESS_MS: u32 = 250;

/// Default movement tolerance in logical pixels during a pending touch long-press before cancelling
/// in favor of native scroll.
pub const DEFAULT_TOUCH_MOVE_TOLERANCE_PX: f32 = 8.0;

/// Maximum window in milliseconds for suppressing the single trailing `Press` on the dragged item.
const POST_DRAG_CLICK_SUPPRESS_MS: u64 = 160;

/// Configuration governing when a pointer or touch contact transitions from press to active drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerActivationConfig {
    /// Minimum mouse movement distance in logical pixels before drag activates.
    pub distance_px: f32,
    /// Minimum pen/stylus movement distance in logical pixels before drag activates.
    pub pen_distance_px: f32,
    /// Hold duration in milliseconds before a touch contact activates drag.
    pub touch_long_press_ms: u32,
    /// Maximum touch drift in logical pixels allowed while waiting for `touch_long_press_ms`.
    pub touch_move_tolerance_px: f32,
}

impl Default for PointerActivationConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerActivationConfig {
    /// Standard desktop + touch defaults (`5.0` px pointer distance, `250` ms touch hold, `8.0` px
    /// touch drift tolerance).
    #[inline]
    pub const fn new() -> Self {
        Self {
            distance_px: DEFAULT_POINTER_ACTIVATION_DISTANCE_PX,
            pen_distance_px: DEFAULT_POINTER_ACTIVATION_DISTANCE_PX,
            touch_long_press_ms: DEFAULT_TOUCH_LONG_PRESS_MS,
            touch_move_tolerance_px: DEFAULT_TOUCH_MOVE_TOLERANCE_PX,
        }
    }

    /// Sets the mouse activation distance in logical pixels (clamped `>= 0.0`).
    #[inline]
    pub const fn distance_px(mut self, px: f32) -> Self {
        self.distance_px = if px.is_finite() && px >= 0.0 {
            px
        } else {
            DEFAULT_POINTER_ACTIVATION_DISTANCE_PX
        };
        self
    }

    /// Sets the pen/stylus activation distance in logical pixels (clamped `>= 0.0`).
    #[inline]
    pub const fn pen_distance_px(mut self, px: f32) -> Self {
        self.pen_distance_px = if px.is_finite() && px >= 0.0 {
            px
        } else {
            DEFAULT_POINTER_ACTIVATION_DISTANCE_PX
        };
        self
    }

    /// Sets the touch long-press activation delay in milliseconds (`0` activates immediately on move).
    #[inline]
    pub const fn touch_long_press_ms(mut self, ms: u32) -> Self {
        self.touch_long_press_ms = ms;
        self
    }

    /// Sets the touch drift tolerance in logical pixels while waiting for long-press.
    #[inline]
    pub const fn touch_move_tolerance_px(mut self, px: f32) -> Self {
        self.touch_move_tolerance_px = if px.is_finite() && px >= 0.0 {
            px
        } else {
            DEFAULT_TOUCH_MOVE_TOLERANCE_PX
        };
        self
    }

    /// Sanitizes all float thresholds against `NaN`, infinities, and negative values.
    #[inline]
    pub const fn sanitized(self) -> Self {
        Self {
            distance_px: sanitize_non_neg(self.distance_px, DEFAULT_POINTER_ACTIVATION_DISTANCE_PX),
            pen_distance_px: sanitize_non_neg(
                self.pen_distance_px,
                DEFAULT_POINTER_ACTIVATION_DISTANCE_PX,
            ),
            touch_long_press_ms: self.touch_long_press_ms,
            touch_move_tolerance_px: sanitize_non_neg(
                self.touch_move_tolerance_px,
                DEFAULT_TOUCH_MOVE_TOLERANCE_PX,
            ),
        }
    }
}

#[inline]
const fn sanitize_non_neg(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        v
    } else {
        fallback
    }
}

/// Builds a scroll-safe [`nativeview_gestures::GestureSpec`] matching `config`:
/// - Mouse pan past `distance_px`
/// - Pen pan past `pen_distance_px`
/// - Touch long-press (`touch_long_press_ms`, `touch_move_tolerance_px`), which derives
///   `TouchAction::MANIPULATION` rather than `TouchAction::NONE` so native touch scrolling works
///   freely until the hold matures.
pub fn dnd_gesture_spec(config: PointerActivationConfig) -> GestureSpec {
    let config = config.sanitized();
    let mouse = PanConfig::new()
        .pointer_kinds(PointerKinds::MOUSE)
        .min_distance_dp(config.distance_px);
    let pen = PanConfig::new()
        .pointer_kinds(PointerKinds::PEN)
        .min_distance_dp(config.pen_distance_px);
    let touch = LongPressConfig::new()
        .pointer_kinds(PointerKinds::TOUCH)
        .min_duration_ms(config.touch_long_press_ms.max(1))
        .max_distance_dp(config.touch_move_tolerance_px);
    GestureSpec::exclusive([
        GestureSpec::pan(mouse),
        GestureSpec::pan(pen),
        GestureSpec::long_press(touch),
    ])
}

/// Builds a scroll-safe touch [`Gesture<LongPressEvent>`] for attaching directly via
/// `NodeGestureExt::gesture(...)`, keeping `derived_touch_action` at `TouchAction::MANIPULATION`
/// so native scrolling works freely until long-press activates drag.
pub fn dnd_touch_gesture(
    config: PointerActivationConfig,
    on_activate: impl Fn(&LongPressEvent) + 'static,
    on_cancel: impl Fn(&LongPressEvent) + 'static,
) -> Gesture<LongPressEvent> {
    let config = config.sanitized();
    Gesture::long_press()
        .pointer_kinds(PointerKinds::TOUCH)
        .min_duration_ms(config.touch_long_press_ms.max(1))
        .max_distance_dp(config.touch_move_tolerance_px)
        .on_start(on_activate)
        .on_cancel(on_cancel)
}

/// Current phase of [`PointerActivator`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivationPhase {
    /// No pointer contact tracked.
    #[default]
    Idle = 0,
    /// Mouse or pen button pressed; awaiting travel beyond `distance_px`.
    PendingPointer = 1,
    /// Touch contact held; awaiting `touch_long_press_ms` without exceeding drift tolerance.
    PendingTouch = 2,
    /// Drag is active and tracking 1:1 with the pointer.
    Active = 3,
}

/// Outcome returned by [`PointerActivator`] transitions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActivationDecision {
    /// No state transition visible to the coordinator.
    None,
    /// Activation threshold or touch long-press satisfied; drag begins now.
    Activated {
        /// Pointer coordinate at activation.
        point: DndPoint,
        /// Offset from the dragged item's top-left corner to the pointer grab point.
        grab_offset: DndPoint,
    },
    /// Active drag moved to `point`.
    Moved {
        /// Current pointer coordinate.
        point: DndPoint,
        /// Incremental delta since the previous move sample.
        delta: DndPoint,
    },
    /// Active drag released normally at `point`.
    Dropped {
        /// Final pointer coordinate.
        point: DndPoint,
    },
    /// Pending or active drag cancelled (touch drifted into scroll, pointer cancel, capture loss).
    Cancelled {
        /// `true` if a live drag was already active when cancelled.
        was_active: bool,
    },
}

/// Zero-allocation, `Copy` pointer/touch activation state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerActivator {
    config: PointerActivationConfig,
    phase: ActivationPhase,
    pointer_id: u32,
    pointer_type: u8,
    start: DndPoint,
    current: DndPoint,
    /// Where the item was when people pressed it, or `None` if nobody knew.
    item_origin: Option<DndPoint>,
    start_ms: u64,
    suppress_click_node: NodeId,
    suppress_click_until_ms: u64,
}

impl Default for PointerActivator {
    fn default() -> Self {
        Self::new(PointerActivationConfig::default())
    }
}

impl PointerActivator {
    /// Creates an idle activator with sanitized `config`.
    #[inline]
    pub const fn new(config: PointerActivationConfig) -> Self {
        Self {
            config: config.sanitized(),
            phase: ActivationPhase::Idle,
            pointer_id: 0,
            pointer_type: 0,
            start: DndPoint::ZERO,
            current: DndPoint::ZERO,
            item_origin: None,
            start_ms: 0,
            suppress_click_node: NodeId::NULL,
            suppress_click_until_ms: 0,
        }
    }

    /// Returns the active configuration.
    #[inline]
    pub const fn config(&self) -> PointerActivationConfig {
        self.config
    }

    /// Updates the activation configuration (sanitizing non-finite or negative floats).
    #[inline]
    pub fn set_config(&mut self, config: PointerActivationConfig) {
        self.config = config.sanitized();
    }

    /// Returns the current [`ActivationPhase`].
    #[inline]
    pub const fn phase(&self) -> ActivationPhase {
        self.phase
    }

    /// Returns `true` when drag is currently active.
    #[inline]
    pub const fn is_active(&self) -> bool {
        matches!(self.phase, ActivationPhase::Active)
    }

    /// Returns `true` when waiting on mouse distance or touch long-press.
    #[inline]
    pub const fn is_pending(&self) -> bool {
        matches!(
            self.phase,
            ActivationPhase::PendingPointer | ActivationPhase::PendingTouch
        )
    }

    /// Returns the owning pointer ID when pending or active.
    #[inline]
    pub const fn pointer_id(&self) -> Option<u32> {
        if matches!(self.phase, ActivationPhase::Idle) {
            None
        } else {
            Some(self.pointer_id)
        }
    }

    /// Pointer ids are unique only within a device kind.
    pub(super) fn pointer_key(&self) -> Option<PointerKey> {
        let id = self.pointer_id()?;
        Some(PointerKey::new(PointerType::try_from_u8(self.pointer_type)?, id))
    }

    /// Returns the frame-clock deadline (`now_ms`) when a pending touch long-press expires.
    #[inline]
    pub const fn next_deadline_ms(&self) -> Option<u64> {
        if matches!(self.phase, ActivationPhase::PendingTouch) {
            Some(
                self.start_ms
                    .saturating_add(self.config.touch_long_press_ms as u64),
            )
        } else {
            None
        }
    }

    /// Returns `true` when a trailing click immediately following a drag is still armed.
    #[inline]
    pub const fn should_suppress_click(&self, now_ms: u64) -> bool {
        self.suppress_click_until_ms != 0 && now_ms <= self.suppress_click_until_ms
    }

    /// Arms single-use trailing-click suppression scoped to `drag_node` (or any descendant of it).
    #[inline]
    pub fn arm_click_suppression(&mut self, drag_node: NodeId, now_ms: u64) {
        self.suppress_click_node = drag_node;
        self.suppress_click_until_ms = now_ms.saturating_add(POST_DRAG_CLICK_SUPPRESS_MS);
    }

    /// Consumes armed click suppression if `press_node` targets the dragged item (or its subtree)
    /// within the post-drag window, returning `true` at most once.
    pub fn consume_suppressed_click(
        &mut self,
        store: &NodeStore,
        press_node: NodeId,
        now_ms: u64,
    ) -> bool {
        if self.suppress_click_until_ms == 0 {
            return false;
        }
        if now_ms > self.suppress_click_until_ms {
            self.suppress_click_until_ms = 0;
            self.suppress_click_node = NodeId::NULL;
            return false;
        }
        let target = self.suppress_click_node;
        let matches = !target.is_null()
            && (press_node == target || is_within_subtree(store, press_node, target));
        if matches {
            self.suppress_click_until_ms = 0;
            self.suppress_click_node = NodeId::NULL;
            true
        } else {
            false
        }
    }

    /// The item that people press is somewhere else now, or was from the start.
    pub(super) fn item_moved(&mut self, by: DndPoint) {
        self.item_origin = self.item_origin.map(|origin| origin.add(by));
    }

    /// Where people hold the item, from its top left corner.
    fn grab_offset(&self) -> DndPoint {
        self.start.sub(self.item_origin.unwrap_or(self.start))
    }

    /// Clears all pending/active state without arming click suppression.
    #[inline]
    pub fn reset(&mut self) {
        self.phase = ActivationPhase::Idle;
    }

    /// Begins tracking a primary pointer contact.
    pub fn on_pointer_down(
        &mut self,
        pointer_id: u32,
        pointer_type: u8,
        point: DndPoint,
        item_rect: DndRect,
        now_ms: u64,
    ) -> ActivationDecision {
        if !point.is_finite() || !matches!(self.phase, ActivationPhase::Idle) {
            return ActivationDecision::None;
        }
        self.suppress_click_until_ms = 0;
        self.suppress_click_node = NodeId::NULL;
        self.pointer_id = pointer_id;
        self.pointer_type = pointer_type;
        self.start = point;
        self.current = point;
        self.item_origin = item_rect.is_valid().then(|| DndPoint::new(item_rect.x, item_rect.y));
        self.start_ms = now_ms;

        if pointer_type == NV_POINTER_TYPE_TOUCH && self.config.touch_long_press_ms > 0 {
            self.phase = ActivationPhase::PendingTouch;
            ActivationDecision::None
        } else {
            let threshold = self.threshold_for(pointer_type);
            if threshold <= 0.0 {
                self.phase = ActivationPhase::Active;
                ActivationDecision::Activated {
                    point,
                    grab_offset: self.grab_offset(),
                }
            } else {
                self.phase = ActivationPhase::PendingPointer;
                ActivationDecision::None
            }
        }
    }

    /// Feeds a pointer movement sample.
    pub fn on_pointer_move(
        &mut self,
        pointer_id: u32,
        point: DndPoint,
        now_ms: u64,
    ) -> ActivationDecision {
        if !point.is_finite() || matches!(self.phase, ActivationPhase::Idle) {
            return ActivationDecision::None;
        }
        if pointer_id != self.pointer_id {
            return ActivationDecision::None;
        }
        match self.phase {
            ActivationPhase::Idle => ActivationDecision::None,
            ActivationPhase::PendingPointer => {
                self.current = point;
                let threshold = self.threshold_for(self.pointer_type);
                if self.start.distance_sq(point) >= threshold * threshold {
                    self.phase = ActivationPhase::Active;
                    ActivationDecision::Activated {
                        point,
                        grab_offset: self.grab_offset(),
                    }
                } else {
                    ActivationDecision::None
                }
            }
            ActivationPhase::PendingTouch => self.evaluate_pending_touch(point, now_ms),
            ActivationPhase::Active => {
                let delta = point.sub(self.current);
                self.current = point;
                ActivationDecision::Moved { point, delta }
            }
        }
    }

    /// Activates a pending touch contact when the host gesture arena's `LongPress` recognizer
    /// fires `on_start`, re-checking the live `touch_long_press_ms` and drift tolerance through
    /// the shared pending-touch transition.
    pub fn force_activate_touch(&mut self, point: DndPoint, now_ms: u64) -> ActivationDecision {
        self.evaluate_pending_touch(point, now_ms)
    }

    /// Cancels a pending (not yet active) touch contact when host scroll takes over.
    pub fn cancel_pending_touch(&mut self) -> bool {
        if matches!(self.phase, ActivationPhase::PendingTouch) {
            self.phase = ActivationPhase::Idle;
            true
        } else {
            false
        }
    }

    /// Advances the frame clock to evaluate whether a pending touch long-press has matured or
    /// drifted past an updated `touch_move_tolerance_px`.
    pub fn tick(&mut self, now_ms: u64) -> ActivationDecision {
        self.evaluate_pending_touch(self.current, now_ms)
    }

    /// Single shared pending-touch transition enforcing both live drift tolerance and live hold
    /// deadline across `on_pointer_move`, `force_activate_touch`, and `tick`.
    fn evaluate_pending_touch(&mut self, point: DndPoint, now_ms: u64) -> ActivationDecision {
        if !matches!(self.phase, ActivationPhase::PendingTouch) {
            return ActivationDecision::None;
        }
        let pt = if point.is_finite() {
            point
        } else {
            self.current
        };
        self.current = pt;
        let tol = self.config.touch_move_tolerance_px;
        if self.start.distance_sq(pt) > tol * tol {
            self.phase = ActivationPhase::Idle;
            return ActivationDecision::Cancelled { was_active: false };
        }
        if now_ms.saturating_sub(self.start_ms) >= self.config.touch_long_press_ms as u64 {
            self.phase = ActivationPhase::Active;
            ActivationDecision::Activated {
                point: pt,
                grab_offset: self.grab_offset(),
            }
        } else {
            ActivationDecision::None
        }
    }

    /// Handles primary pointer release.
    pub fn on_pointer_up(
        &mut self,
        pointer_id: u32,
        point: DndPoint,
        now_ms: u64,
    ) -> ActivationDecision {
        if matches!(self.phase, ActivationPhase::Idle) || pointer_id != self.pointer_id {
            return ActivationDecision::None;
        }
        let was_active = matches!(self.phase, ActivationPhase::Active);
        self.phase = ActivationPhase::Idle;
        if was_active {
            self.suppress_click_until_ms = now_ms.saturating_add(POST_DRAG_CLICK_SUPPRESS_MS);
            let final_pt = if point.is_finite() {
                point
            } else {
                self.current
            };
            ActivationDecision::Dropped { point: final_pt }
        } else {
            ActivationDecision::None
        }
    }

    /// Handles pointer cancellation or pointer capture loss.
    pub fn on_pointer_cancel(&mut self, pointer_id: u32) -> ActivationDecision {
        if matches!(self.phase, ActivationPhase::Idle) || pointer_id != self.pointer_id {
            return ActivationDecision::None;
        }
        let was_active = matches!(self.phase, ActivationPhase::Active);
        self.phase = ActivationPhase::Idle;
        ActivationDecision::Cancelled { was_active }
    }

    #[inline]
    fn threshold_for(&self, pointer_type: u8) -> f32 {
        if pointer_type == NV_POINTER_TYPE_PEN {
            self.config.pen_distance_px
        } else {
            self.config.distance_px
        }
    }
}
