//! Pointer-gated overscroll pull-to-refresh state machine with refresh-ticket identity, guarded
//! completion/failure, threshold-crossing notification, reactive cancellation, and Undo snapshot
//! retention across aborted pulls.

mod undo;

pub use undo::{PullToRefreshHandle, RefreshSnapshot, RefreshUndoStore, use_pull_to_refresh};

use nativeview_abi::NV_POINTER_TYPE_TOUCH;
use nativeview_interop::traits::PointerKind;

/// Returns `true` when overscroll pull-to-refresh should be enabled for the given input modality.
#[inline]
pub const fn should_allow_pull(
    pointer_kind: PointerKind,
    event_pointer_type: Option<u8>,
    allow_fine_pointer: bool,
) -> bool {
    if let Some(pt) = event_pointer_type {
        if pt == NV_POINTER_TYPE_TOUCH {
            return true;
        }
        return allow_fine_pointer;
    }
    match pointer_kind {
        PointerKind::Coarse => true,
        PointerKind::Fine
        | PointerKind::None
        | PointerKind::Remote
        | PointerKind::Crown
        | PointerKind::Gaze => allow_fine_pointer,
    }
}

/// Monotonic non-zero token uniquely identifying one in-flight refresh cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RefreshId(u64);

impl RefreshId {
    /// Raw monotonic refresh generation (`>= 1`).
    #[inline]
    pub const fn id(self) -> u64 {
        self.0
    }
}

/// Lifecycle phase of a [`PullToRefreshState`] gesture and its post-refresh Undo window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PullPhase {
    /// Resting at top or scrolled inside the list.
    #[default]
    Idle,
    /// User is pulling downward below the trigger threshold.
    Pulling,
    /// Pull distance has crossed `threshold_px`: releasing now will trigger refresh.
    Armed,
    /// Async refresh request is in flight.
    Refreshing,
    /// Refresh finished and an Undo snapshot is available to restore previous items + scroll.
    UndoAvailable,
}

/// Configuration for [`PullToRefreshState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullToRefreshConfig {
    /// Damped pull distance in logical pixels required to arm refresh (default `64.0`).
    pub threshold_px: f32,
    /// Asymptotic rubber-band ceiling in logical pixels (default `120.0`).
    pub max_pull_px: f32,
    /// Initial damping slope (`0.05..=1.0`, default `0.5`).
    pub resistance: f32,
    /// Duration in milliseconds the Undo snapshot remains offered after refresh finishes
    /// (`0` keeps Undo open until manually dismissed or replaced).
    pub undo_window_ms: u64,
    /// Opt-in flag allowing mouse/trackpad fine pointers to trigger pull-to-refresh (default
    /// `false`).
    pub allow_fine_pointer: bool,
}

impl Default for PullToRefreshConfig {
    #[inline]
    fn default() -> Self {
        Self {
            threshold_px: 64.0,
            max_pull_px: 120.0,
            resistance: 0.5,
            undo_window_ms: 6_000,
            allow_fine_pointer: false,
        }
    }
}

/// Outcome returned by [`PullToRefreshState`] pointer updates (strictly `Copy`, 0-alloc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PullDecision {
    /// Gesture was ignored (not at top, fine pointer gated, or already refreshing).
    Ignored,
    /// Pull distance updated continuously during active touch tracking.
    Updated {
        /// Rubber-banded visual pull offset in logical pixels.
        pull_px: f32,
        /// Normalized progress (`0.0..=1.0+`) toward `threshold_px`.
        progress: f32,
        /// `true` once `pull_px >= threshold_px`.
        armed: bool,
        /// `true` on the exact update that crossed the arming threshold (ideal trigger for haptics).
        crossed_threshold: bool,
    },
    /// User released while armed: caller should snapshot items + scroll offset and start refresh
    /// using this [`RefreshId`].
    TriggerRefresh(RefreshId),
    /// User pulled back or cancelled before arming; indicator returns cleanly to `0`.
    Cancelled,
}

/// Pure, `Copy`, zero-allocation overscroll pull-to-refresh state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PullToRefreshState {
    config: PullToRefreshConfig,
    phase: PullPhase,
    pull_px: f32,
    progress: f32,
    active_refresh: Option<RefreshId>,
    next_refresh_id: u64,
    undo_expires_at_ms: Option<u64>,
    had_undo_before_pull: bool,
}

impl Default for PullToRefreshState {
    #[inline]
    fn default() -> Self {
        Self::new(PullToRefreshConfig::default())
    }
}

impl PullToRefreshState {
    /// Creates a new idle [`PullToRefreshState`].
    #[inline]
    pub const fn new(config: PullToRefreshConfig) -> Self {
        Self {
            config,
            phase: PullPhase::Idle,
            pull_px: 0.0,
            progress: 0.0,
            active_refresh: None,
            next_refresh_id: 1,
            undo_expires_at_ms: None,
            had_undo_before_pull: false,
        }
    }

    /// Returns the active [`PullPhase`].
    #[inline]
    pub const fn phase(&self) -> PullPhase {
        self.phase
    }

    /// Returns the active in-flight [`RefreshId`], if refreshing.
    #[inline]
    pub const fn active_refresh(&self) -> Option<RefreshId> {
        self.active_refresh
    }

    /// Returns the current damped pull distance in logical pixels.
    #[inline]
    pub const fn pull_px(&self) -> f32 {
        self.pull_px
    }

    /// Returns normalized pull progress (`0.0` at rest, `>= 1.0` when armed).
    #[inline]
    pub const fn progress(&self) -> f32 {
        self.progress
    }

    /// Returns `true` when an Undo action is currently offered.
    #[inline]
    pub const fn can_undo(&self) -> bool {
        matches!(self.phase, PullPhase::UndoAvailable)
    }

    /// Begins a pull gesture if the container is at the top, not already refreshing, and the
    /// pointer modality passes [`should_allow_pull`]. Preserves any existing Undo availability so
    /// an aborted pull returns to [`PullPhase::UndoAvailable`] instead of wiping Undo.
    pub fn on_pull_start(
        &mut self,
        at_scroll_top: bool,
        pointer_kind: PointerKind,
        event_pointer_type: Option<u8>,
    ) -> bool {
        if !at_scroll_top
            || matches!(
                self.phase,
                PullPhase::Pulling | PullPhase::Armed | PullPhase::Refreshing
            )
            || !should_allow_pull(
                pointer_kind,
                event_pointer_type,
                self.config.allow_fine_pointer,
            )
        {
            return false;
        }
        self.had_undo_before_pull = self.phase == PullPhase::UndoAvailable;
        self.phase = PullPhase::Pulling;
        self.pull_px = 0.0;
        self.progress = 0.0;
        true
    }

    /// Updates the damped rubber-band pull distance for a positive downward `raw_pull_px`.
    pub fn on_pull_delta(&mut self, raw_pull_px: f32) -> PullDecision {
        if !matches!(self.phase, PullPhase::Pulling | PullPhase::Armed) {
            return PullDecision::Ignored;
        }
        let raw = if raw_pull_px.is_finite() && raw_pull_px > 0.0 {
            raw_pull_px
        } else {
            0.0
        };
        let max_pull = if self.config.max_pull_px.is_finite() {
            self.config.max_pull_px.max(1.0)
        } else {
            120.0
        };
        let threshold = if self.config.threshold_px.is_finite() {
            self.config.threshold_px.clamp(1.0, max_pull)
        } else {
            64.0_f32.min(max_pull)
        };
        let resistance = if self.config.resistance.is_finite() {
            self.config.resistance.clamp(0.05, 1.0)
        } else {
            0.5
        };

        let was_armed = self.phase == PullPhase::Armed;
        let damped = max_pull * (1.0 - (-raw * resistance / max_pull).exp());
        let progress = damped / threshold;
        let armed = damped >= threshold;

        self.pull_px = damped;
        self.progress = progress;
        self.phase = if armed {
            PullPhase::Armed
        } else {
            PullPhase::Pulling
        };

        PullDecision::Updated {
            pull_px: damped,
            progress,
            armed,
            crossed_threshold: armed != was_armed,
        }
    }

    /// Completes the finger release: triggers refresh when [`PullPhase::Armed`], otherwise cancels
    /// (restoring [`PullPhase::UndoAvailable`] if an Undo snapshot was still valid).
    pub fn on_pull_end(&mut self) -> PullDecision {
        match self.phase {
            PullPhase::Armed => {
                let id = RefreshId(self.next_refresh_id.max(1));
                self.next_refresh_id = id.0.wrapping_add(1).max(1);
                self.active_refresh = Some(id);
                self.phase = PullPhase::Refreshing;
                self.pull_px = if self.config.threshold_px.is_finite() {
                    self.config.threshold_px.max(0.0)
                } else {
                    64.0
                };
                self.progress = 1.0;
                PullDecision::TriggerRefresh(id)
            }
            PullPhase::Pulling => {
                self.phase = if self.had_undo_before_pull {
                    PullPhase::UndoAvailable
                } else {
                    PullPhase::Idle
                };
                self.had_undo_before_pull = false;
                self.pull_px = 0.0;
                self.progress = 0.0;
                PullDecision::Cancelled
            }
            _ => PullDecision::Ignored,
        }
    }

    /// Aborts an in-progress pull gesture (restoring prior Undo availability if present).
    pub fn cancel(&mut self) -> bool {
        if matches!(self.phase, PullPhase::Pulling | PullPhase::Armed) {
            self.phase = if self.had_undo_before_pull {
                PullPhase::UndoAvailable
            } else {
                PullPhase::Idle
            };
            self.had_undo_before_pull = false;
            self.pull_px = 0.0;
            self.progress = 0.0;
            return true;
        }
        false
    }

    /// Completes an in-flight refresh ONLY if `refresh_id` matches the active refresh.
    pub fn finish_refresh(
        &mut self,
        refresh_id: RefreshId,
        now_ms: u64,
        has_snapshot: bool,
    ) -> bool {
        if self.phase != PullPhase::Refreshing || self.active_refresh != Some(refresh_id) {
            return false;
        }
        self.active_refresh = None;
        self.had_undo_before_pull = false;
        self.pull_px = 0.0;
        self.progress = 0.0;
        if has_snapshot {
            self.phase = PullPhase::UndoAvailable;
            self.undo_expires_at_ms = (self.config.undo_window_ms > 0)
                .then(|| now_ms.saturating_add(self.config.undo_window_ms));
        } else {
            self.phase = PullPhase::Idle;
            self.undo_expires_at_ms = None;
        }
        true
    }

    /// Marks an in-flight refresh as failed if `refresh_id` matches, restoring prior Undo
    /// availability if a previous committed snapshot is still retained.
    pub fn fail_refresh(&mut self, refresh_id: RefreshId, retain_prior_undo: bool) -> bool {
        if self.phase != PullPhase::Refreshing || self.active_refresh != Some(refresh_id) {
            return false;
        }
        self.active_refresh = None;
        self.pull_px = 0.0;
        self.progress = 0.0;
        if retain_prior_undo && self.had_undo_before_pull {
            self.phase = PullPhase::UndoAvailable;
        } else {
            self.phase = PullPhase::Idle;
            self.undo_expires_at_ms = None;
        }
        self.had_undo_before_pull = false;
        true
    }

    /// Advances the Undo expiration timer independently of the active gesture phase.
    ///
    /// Returns `true` if a pending or active Undo window expired (clearing `had_undo_before_pull`
    /// as well so cancelling/failing an in-flight replacement pull/refresh never revives an
    /// already-expired Undo banner).
    pub fn tick(&mut self, now_ms: u64) -> bool {
        if let Some(deadline) = self.undo_expires_at_ms
            && now_ms >= deadline
        {
            self.undo_expires_at_ms = None;
            self.had_undo_before_pull = false;
            if self.phase == PullPhase::UndoAvailable {
                self.phase = PullPhase::Idle;
            }
            return true;
        }
        false
    }

    /// Consumes the Undo affordance, returning `true` if the caller should restore the snapshot.
    pub fn consume_undo(&mut self) -> bool {
        if self.phase != PullPhase::UndoAvailable {
            return false;
        }
        self.phase = PullPhase::Idle;
        self.undo_expires_at_ms = None;
        true
    }
}
