//! Configuration, state, trigger, and action types for [`super::AnchorEngine`].

use crate::estimator::ItemKey;
use crate::layout::ScrollAlign;
use crate::px::{Px16, Px16Sum};

/// Active user scroll gesture state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UserScrollState {
    /// Scroll view is at rest; anchoring and convergence may adjust scroll offset.
    #[default]
    Idle,
    /// User is actively dragging (touch/pointer); never yank scroll offset.
    Dragging,
    /// Inertial momentum fling is active; never yank for routine measurements.
    Flinging,
    /// User is dragging the scrollbar thumb; never yank scroll offset.
    Scrubbing,
}

/// Initial scroll positioning applied before revealing the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InitialAnchor {
    /// Start at offset `0` (revealed immediately).
    #[default]
    Start,
    /// Start anchored at the end (un-inverted chat / timeline bottom).
    End,
    /// Start anchored at a specific item index and alignment.
    Index(usize, ScrollAlign),
    /// Start anchored at a previously captured semantic [`AnchorSnapshot`].
    Snapshot(AnchorSnapshot),
}

/// Pre-reveal settling state machine for non-zero [`InitialAnchor`] targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RevealPhase {
    /// Converging on the initial anchor; hosts may hide opacity until [`RevealPhase::Revealed`].
    Settling,
    /// Initial position reached (or user interacted); content should be visible.
    #[default]
    Revealed,
}

/// Maintain Visible Content Position (MVCP) configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MvcpConfig {
    /// Enables key-based anchor preservation across mutations and above-fold resizes.
    pub enabled: bool,
    /// Minimum item index eligible to serve as the visible anchor (default `0`).
    pub min_index_for_visible: usize,
    /// When `true`, anchors the end edge of the last visible item instead of the start edge of
    /// the first visible item.
    pub anchor_end_edge: bool,
    /// Allows explicit structural prepends to compensate scroll offset during an inertial fling
    /// (never during [`UserScrollState::Dragging`] or [`UserScrollState::Scrubbing`]).
    pub compensate_prepend_while_flinging: bool,
}

impl Default for MvcpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_index_for_visible: 0,
            anchor_end_edge: false,
            compensate_prepend_while_flinging: true,
        }
    }
}

/// Multi-frame Web anchor lock configuration for asynchronous `ResizeObserver` settling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebAnchorLockConfig {
    /// Enables multi-frame anchor locking after structural mutations.
    pub enabled: bool,
    /// Consecutive zero-delta reconcile passes required before releasing the lock (default `2`).
    pub quiet_passes_required: u8,
    /// Maximum lock duration in milliseconds before forced release (default `300 ms`).
    pub ttl_ms: u32,
}

impl Default for WebAnchorLockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            quiet_passes_required: 2,
            ttl_ms: 300,
        }
    }
}

impl WebAnchorLockConfig {
    /// Recommended preset for browser hosts (`enabled = true`, 2 quiet passes, 300 ms TTL).
    pub const fn web_default() -> Self {
        Self {
            enabled: true,
            quiet_passes_required: 2,
            ttl_ms: 300,
        }
    }
}

/// Un-inverted chat stick-to-end configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickToEndConfig {
    /// Enables automatic end-following when within `threshold_px16` of the bottom.
    pub enabled: bool,
    /// Distance from end within which stick-to-end engages (default `48 px`).
    pub threshold_px16: Px16,
    /// Follow newly appended items when stuck to end.
    pub on_append: bool,
    /// Follow growing tail items (e.g. streaming chat tokens) when stuck to end.
    pub on_tail_grow: bool,
}

impl Default for StickToEndConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_px16: Px16::from_px_u32(48),
            on_append: true,
            on_tail_grow: true,
        }
    }
}

/// Top-level configuration for [`super::AnchorEngine`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnchorConfig {
    /// Initial anchor target before reveal.
    pub initial_anchor: InitialAnchor,
    /// MVCP anchor preservation settings.
    pub mvcp: MvcpConfig,
    /// Web multi-frame anchor lock settings.
    pub web_lock: WebAnchorLockConfig,
    /// Un-inverted chat stick-to-end behavior.
    pub stick_to_end: StickToEndConfig,
    /// Push items toward the end edge when `total_extent < viewport_main`.
    pub align_items_at_end: bool,
}

/// Captured key-based anchor relative to the viewport scroll offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorSnapshot {
    /// Stable identity key of the anchored item.
    pub key: ItemKey,
    /// Last known index hint for O(1) resolution when unshifted.
    pub last_index: usize,
    /// Signed distance `item_edge - scroll_offset` in `px16`.
    pub edge_offset_px16: i64,
    /// `false` = anchored to item start edge; `true` = anchored to item end edge.
    pub anchor_end_edge: bool,
}

/// Live scroll container geometry and active gesture state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollSession {
    /// Current user gesture state.
    pub user_state: UserScrollState,
    /// Signed scroll offset in `px16` (may be `< 0` or `> max_scroll` during rubber-band bounce).
    pub scroll_signed_px16: i64,
    /// Viewport length along the main scroll axis.
    pub viewport_main_px16: Px16,
    /// Total scrollable content extent along the main axis.
    pub total_extent_px16: Px16Sum,
}

impl ScrollSession {
    /// Maximum legal in-bounds scroll offset (`max(0, total_extent - viewport_main)`).
    #[inline(always)]
    pub const fn max_scroll(&self) -> Px16Sum {
        self.total_extent_px16
            .saturating_sub_px16(self.viewport_main_px16)
    }

    /// Scroll offset clamped to `0..=max_scroll`.
    #[inline(always)]
    pub const fn scroll_clamped(&self) -> Px16Sum {
        if self.scroll_signed_px16 <= 0 {
            Px16Sum::ZERO
        } else {
            let raw = self.scroll_signed_px16 as u64;
            let max = self.max_scroll().raw();
            if raw > max { Px16Sum(max) } else { Px16Sum(raw) }
        }
    }

    /// Returns `true` when the scroll container is in rubber-band overscroll (`< 0` or `> max`).
    #[inline(always)]
    pub const fn is_bouncing(&self) -> bool {
        if self.scroll_signed_px16 < 0 {
            return true;
        }
        (self.scroll_signed_px16 as u64) > self.max_scroll().raw()
    }

    /// Distance from the end of the scrollable range (`0` when at or past the end).
    #[inline(always)]
    pub const fn distance_from_end(&self) -> Px16Sum {
        self.max_scroll().saturating_sub(self.scroll_clamped())
    }
}

/// Event that triggered [`super::AnchorEngine::reconcile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconcileTrigger {
    /// Routine item measurement refinement or dynamic height change.
    Measurement,
    /// Items were prepended at index `0`.
    Prepend {
        /// Number of prepended items.
        count: usize,
    },
    /// Items were appended at the tail.
    Append {
        /// Number of appended items.
        count: usize,
    },
    /// Tail item grew (e.g. streaming chat response).
    TailGrow,
    /// Mid-list insert, delete, or reorder.
    Mutation,
    /// Cross-axis viewport resize or text scale change.
    CrossAxisResize,
    /// Regular frame tick (settling initial anchor, `scroll_to_index`, or Web lock check).
    Tick,
}

/// Cause of an emitted scroll adjustment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjustmentReason {
    /// Initial pre-reveal anchor positioning.
    InitialAnchor,
    /// Multi-step programmatic `scroll_to_index` convergence.
    ScrollToIndex,
    /// Un-inverted chat stick-to-end follow.
    StickToEnd,
    /// Key-based MVCP preservation.
    Mvcp,
    /// Multi-frame Web anchor lock re-application.
    WebAnchorLock,
    /// Content shrunk past current scroll; compensating predicted native clamp.
    NativeClampShrink,
}

/// Action returned by [`super::AnchorEngine::reconcile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorAction {
    /// No scroll offset change needed.
    None,
    /// Apply scroll adjustment to `target_scroll_px16`.
    Adjust {
        /// Target logical scroll offset after adjustment.
        target_scroll_px16: Px16Sum,
        /// Full signed delta from previous logical scroll (`target - previous`).
        delta_px16: i64,
        /// Delta relative to the platform's predicted clamped scroll (`target - min(prev, max)`).
        clamped_delta_px16: i64,
        /// Subsystem that requested the adjustment.
        reason: AdjustmentReason,
    },
    /// Deferred because the container is currently in rubber-band overscroll.
    DeferredBounce,
    /// Suppressed because the user has an active scroll/drag/fling/scrub gesture.
    SuppressedActiveGesture,
}
