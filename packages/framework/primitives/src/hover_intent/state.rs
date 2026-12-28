//! Pure, deterministic hover-intent state machine: open delay, warm-group skip & peer handoff,
//! instant vs. delayed entrance classification, close grace, and the safe-polygon
//! [`HoverCorridor`] bridging pointer travel from a trigger to its floating content. Every timer
//! decision is returned as a [`HoverIntentAction`] for the caller to run.

use nativeview_abi::NV_POINTER_TYPE_TOUCH;

use crate::hover_corridor::{
    CorridorConfig, CorridorDecision, DEFAULT_CORRIDOR_BUFFER_PX, DEFAULT_CORRIDOR_PEN_SLOP_PX,
    DEFAULT_CORRIDOR_SLOP_PX, HoverCorridor, PointerSample,
};
use crate::positioning::Rect;

/// Window after the most recent hover-intent close during which another trigger opens with 0ms
/// delay and skips entrance animations (moving along a toolbar of tooltips shows each one at once).
pub const WARM_GROUP_WINDOW_MS: u32 = 400;

/// Window after an overlay closes during which programmatic focus restoration back onto a trigger
/// does not falsely open its tooltip (e.g. `Escape` closing a `Dialog` / `Popover`).
pub const FOCUS_RETURN_SUPPRESS_MS: f64 = 180.0;

/// Kind of hover-triggered overlay used to isolate default warm groups (tooltips vs. hover cards).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HoverIntentKind {
    /// Plain tooltip (`Tooltip`, `tooltip::Root`).
    #[default]
    Tooltip,
    /// Rich interactive hover card (`HoverCard`, `hover_card::Root`).
    HoverCard,
}

/// Whether the current open transition was cold (delayed, plays entrance animation) or warm
/// (sibling handoff / within `warm_window_ms`, skips open delay and entrance animation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HoverOpenKind {
    /// Cold open: play the entrance animation.
    #[default]
    Delayed,
    /// Warm-group handoff: skip open delay and entrance animation.
    Instant,
}

impl HoverOpenKind {
    /// `true` when the open should skip entrance animations.
    #[inline]
    pub const fn is_instant(self) -> bool {
        matches!(self, Self::Instant)
    }
}

/// Point-in-time warm-group state seen by a single member of a hover group.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WarmGroupSnapshot {
    /// Another member of the same hover group is currently open.
    pub peer_open: bool,
    /// Monotonic time (ms) at which a member of this group last closed naturally.
    pub last_close_ms: Option<f64>,
}

impl WarmGroupSnapshot {
    /// Cold group: no active peer and no recent close.
    #[inline]
    pub const fn cold() -> Self {
        Self {
            peer_open: false,
            last_close_ms: None,
        }
    }

    /// Another peer in the same group is currently open.
    #[inline]
    pub const fn peer_open() -> Self {
        Self {
            peer_open: true,
            last_close_ms: None,
        }
    }

    /// No peer is open, but a member closed naturally at `ms`.
    #[inline]
    pub const fn closed_at(ms: f64) -> Self {
        Self {
            peer_open: false,
            last_close_ms: Some(ms),
        }
    }
}

/// Pure, deterministic coordinator state for a group of hover-intent overlays.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HoverGroupState {
    active_member: Option<u64>,
    last_close_ms: Option<f64>,
}

impl HoverGroupState {
    /// Creates a cold, empty group state.
    #[inline]
    pub const fn new() -> Self {
        Self {
            active_member: None,
            last_close_ms: None,
        }
    }

    /// Currently active open member ID, if any.
    #[inline]
    pub const fn active_member(&self) -> Option<u64> {
        self.active_member
    }

    /// Monotonic time (ms) of the last natural close in this group, if any.
    #[inline]
    pub const fn last_close_ms(&self) -> Option<f64> {
        self.last_close_ms
    }

    /// Returns the warm-group snapshot from `member_id`'s perspective.
    #[inline]
    pub const fn snapshot_for(&self, member_id: u64) -> WarmGroupSnapshot {
        WarmGroupSnapshot {
            peer_open: match self.active_member {
                Some(active) => active != member_id,
                None => false,
            },
            last_close_ms: self.last_close_ms,
        }
    }

    /// Marks `member_id` as the active open member and returns any *different* previously active
    /// member ID that must be dismissed immediately for a clean handoff.
    #[inline]
    pub fn activate(&mut self, member_id: u64) -> Option<u64> {
        let prev = self.active_member.filter(|&id| id != member_id);
        self.active_member = Some(member_id);
        prev
    }

    /// Records a natural close of `member_id` at `now_ms`, starting the warm-group window.
    #[inline]
    pub fn deactivate(&mut self, member_id: u64, now_ms: f64) {
        if self.active_member == Some(member_id) {
            self.active_member = None;
        }
        self.last_close_ms = Some(now_ms);
    }

    /// Records an explicit dismissal (`Escape` / light dismiss) of `member_id`, cooling the group.
    #[inline]
    pub fn dismiss(&mut self, member_id: u64) {
        if self.active_member == Some(member_id) {
            self.active_member = None;
        }
        self.last_close_ms = None;
    }

    /// Unregisters `member_id` without changing `last_close_ms` (unmount / external close).
    #[inline]
    pub fn unregister(&mut self, member_id: u64) {
        if self.active_member == Some(member_id) {
            self.active_member = None;
        }
    }

    /// Records a close timestamp directly without changing `active_member`.
    #[inline]
    pub fn record_close_ms(&mut self, now_ms: f64) {
        self.last_close_ms = Some(now_ms);
    }

    /// Resets both active member and warm-window timestamp.
    #[inline]
    pub fn reset(&mut self) {
        self.active_member = None;
        self.last_close_ms = None;
    }
}

/// Why a hover-intent overlay currently wants to stay open.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HoverReasons {
    /// The pointer is inside the trigger.
    pub over_trigger: bool,
    /// The pointer is inside the floating content.
    pub over_content: bool,
    /// Keyboard focus rests on the trigger.
    pub focus: bool,
}

impl HoverReasons {
    /// The pointer is over the trigger or the content.
    #[inline]
    pub const fn pointer_over_any(self) -> bool {
        self.over_trigger || self.over_content
    }

    /// Any pointer or focus reason is active.
    #[inline]
    pub const fn any(self) -> bool {
        self.pointer_over_any() || self.focus
    }
}

/// Timer / visibility instruction returned by [`HoverIntent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverIntentAction {
    /// Open now and cancel pending timers.
    OpenNow,
    /// Open after `ms` milliseconds unless cancelled.
    ScheduleOpen(u32),
    /// Close after `ms` milliseconds unless cancelled.
    ScheduleClose(u32),
    /// Close now and cancel pending timers.
    CloseNow,
    /// Keep the current visibility and cancel pending timers.
    CancelTimers,
}

/// Hover-intent visibility state of one trigger + floating content pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverIntent {
    /// Whether the content is visible.
    pub is_open: bool,
    /// Whether the current (or most recent) open was cold (`Delayed`) or warm-group (`Instant`).
    pub open_kind: HoverOpenKind,
    /// Cold-hover open delay in milliseconds.
    pub open_delay_ms: u32,
    /// Warm-group window in milliseconds (`0` disables the warm skip).
    pub warm_window_ms: u32,
    /// Close grace in milliseconds: how long the pointer may be outside both trigger and content
    /// (and how long it may pause inside the corridor) before the content closes.
    pub close_delay_ms: u32,
    /// Active pointer / focus reasons.
    pub reasons: HoverReasons,
    /// Safe-polygon corridor from the leave point toward the content.
    pub corridor: HoverCorridor,
}

impl HoverIntent {
    /// A closed state with `open_delay_ms` and `close_delay_ms`.
    #[inline]
    pub const fn new(open_delay_ms: u32, close_delay_ms: u32) -> Self {
        Self {
            is_open: false,
            open_kind: HoverOpenKind::Delayed,
            open_delay_ms,
            warm_window_ms: WARM_GROUP_WINDOW_MS,
            close_delay_ms,
            reasons: HoverReasons {
                over_trigger: false,
                over_content: false,
                focus: false,
            },
            corridor: HoverCorridor::new(corridor_config(close_delay_ms)),
        }
    }

    #[inline]
    fn is_warm(&self, now_ms: f64, group: WarmGroupSnapshot) -> bool {
        if self.warm_window_ms == 0 {
            return false;
        }
        if group.peer_open {
            return true;
        }
        let Some(prev) = group.last_close_ms else {
            return false;
        };
        let elapsed = now_ms - prev;
        elapsed.is_finite() && elapsed >= 0.0 && elapsed <= f64::from(self.warm_window_ms)
    }

    /// Applies an externally driven visibility change (controlled `open`, light dismiss): closing
    /// clears every reason and the corridor so a later hover starts fresh.
    pub fn sync_open(&mut self, open: bool) {
        if !open && self.is_open {
            self.reasons = HoverReasons::default();
            self.corridor.reset();
        }
        self.is_open = open;
    }

    /// The pointer entered the trigger at `now_ms`.
    pub fn on_trigger_enter(&mut self, now_ms: f64, group: WarmGroupSnapshot) -> HoverIntentAction {
        self.reasons.over_trigger = true;
        self.corridor.reset();
        if self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        if self.is_warm(now_ms, group) {
            self.is_open = true;
            self.open_kind = HoverOpenKind::Instant;
            HoverIntentAction::OpenNow
        } else if self.open_delay_ms == 0 {
            self.is_open = true;
            self.open_kind = HoverOpenKind::Delayed;
            HoverIntentAction::OpenNow
        } else {
            HoverIntentAction::ScheduleOpen(self.open_delay_ms)
        }
    }

    /// The pointer left the trigger at `sample`: arms the corridor toward `content_rect` so
    /// diagonal travel keeps the content open while moving away closes it promptly.
    pub fn on_trigger_leave(
        &mut self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        content_rect: Option<Rect>,
    ) -> HoverIntentAction {
        self.reasons.over_trigger = false;
        if self.reasons.any() {
            self.corridor.reset();
            return HoverIntentAction::CancelTimers;
        }
        if !self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        if self.close_delay_ms == 0 {
            self.corridor.reset();
            self.is_open = false;
            return HoverIntentAction::CloseNow;
        }
        self.corridor = HoverCorridor::new(corridor_config(self.close_delay_ms));
        let _ = self.corridor.arm(sample, trigger_rect, content_rect);
        HoverIntentAction::ScheduleClose(self.close_delay_ms)
    }

    /// A pointer move while open: progress toward the content inside the corridor restarts the
    /// grace, entering the content keeps it open, and leaving the corridor closes at once.
    pub fn on_pointer_move(
        &mut self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        content_rect: Option<Rect>,
    ) -> Option<HoverIntentAction> {
        if !self.is_open || !self.corridor.is_active() {
            return None;
        }
        match self
            .corridor
            .on_pointer_move(sample, trigger_rect, content_rect, &[])
        {
            CorridorDecision::Hold {
                dwell_ms,
                reset_dwell: true,
            } => Some(HoverIntentAction::ScheduleClose(dwell_ms)),
            CorridorDecision::Hold {
                reset_dwell: false, ..
            }
            | CorridorDecision::Inactive => None,
            CorridorDecision::InsideTarget => Some(HoverIntentAction::CancelTimers),
            CorridorDecision::CommitNow => {
                if self.reasons.any() {
                    return Some(HoverIntentAction::CancelTimers);
                }
                self.is_open = false;
                Some(HoverIntentAction::CloseNow)
            }
        }
    }

    /// The pointer entered the floating content (WCAG 1.4.13 hoverable content).
    pub fn on_content_enter(&mut self) -> HoverIntentAction {
        self.reasons.over_content = true;
        self.corridor.reset();
        HoverIntentAction::CancelTimers
    }

    /// The pointer left the floating content.
    pub fn on_content_leave(&mut self) -> HoverIntentAction {
        self.reasons.over_content = false;
        if self.reasons.any() || !self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        if self.close_delay_ms == 0 {
            self.is_open = false;
            HoverIntentAction::CloseNow
        } else {
            HoverIntentAction::ScheduleClose(self.close_delay_ms)
        }
    }

    /// Keyboard focus entered the trigger: opens at once, skipping entrance animation when the
    /// group is already warm (e.g. Tabbing across a toolbar).
    pub fn on_focus(&mut self, now_ms: f64, group: WarmGroupSnapshot) -> HoverIntentAction {
        self.on_focus_checked(now_ms, group, false)
    }

    /// Keyboard focus entered the trigger with an optional `suppress_focus_open` guard
    /// (e.g. focus returned after `Escape` closed an overlay, or pointer-initiated focus on click).
    /// When suppressed and closed, no tooltip opens.
    pub fn on_focus_checked(
        &mut self,
        now_ms: f64,
        group: WarmGroupSnapshot,
        suppress_focus_open: bool,
    ) -> HoverIntentAction {
        if suppress_focus_open && !self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        self.reasons.focus = true;
        if self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        self.open_kind = if self.is_warm(now_ms, group) {
            HoverOpenKind::Instant
        } else {
            HoverOpenKind::Delayed
        };
        self.is_open = true;
        HoverIntentAction::OpenNow
    }

    /// Keyboard focus left the trigger: closes at once unless the pointer still hovers.
    pub fn on_blur(&mut self) -> HoverIntentAction {
        self.reasons.focus = false;
        if self.reasons.pointer_over_any() || !self.is_open {
            return HoverIntentAction::CancelTimers;
        }
        self.is_open = false;
        HoverIntentAction::CloseNow
    }

    /// A press (or activation key) toggled the content explicitly.
    pub fn on_toggle(&mut self) -> HoverIntentAction {
        if self.is_open {
            self.on_dismiss()
        } else {
            self.open_kind = HoverOpenKind::Delayed;
            self.is_open = true;
            HoverIntentAction::OpenNow
        }
    }

    /// `Escape`, light dismiss, or another close request: closes without moving focus.
    pub fn on_dismiss(&mut self) -> HoverIntentAction {
        self.reasons = HoverReasons::default();
        self.corridor.reset();
        self.open_kind = HoverOpenKind::Delayed;
        self.is_open = false;
        HoverIntentAction::CloseNow
    }

    /// Immediate close triggered because a sibling in the same hover group opened.
    pub fn on_peer_handoff_close(&mut self) -> HoverIntentAction {
        self.reasons = HoverReasons::default();
        self.corridor.reset();
        self.is_open = false;
        HoverIntentAction::CloseNow
    }

    /// The scheduled open delay elapsed.
    pub fn on_open_timer(&mut self) -> HoverIntentAction {
        if self.reasons.over_trigger {
            self.open_kind = HoverOpenKind::Delayed;
            self.is_open = true;
            HoverIntentAction::OpenNow
        } else {
            HoverIntentAction::CancelTimers
        }
    }

    /// The scheduled close grace elapsed.
    pub fn on_close_timer(&mut self) -> HoverIntentAction {
        if self.reasons.any() {
            return HoverIntentAction::CancelTimers;
        }
        self.corridor.reset();
        self.is_open = false;
        HoverIntentAction::CloseNow
    }
}

/// Whether a pointer event of `pointer_type` counts as hover (touch contacts never do: a tap
/// fires enter/leave around the press, which must neither open nor close hover content).
#[inline]
pub const fn is_hover_pointer(pointer_type: u8) -> bool {
    pointer_type != NV_POINTER_TYPE_TOUCH
}

#[inline]
const fn corridor_config(dwell_ms: u32) -> CorridorConfig {
    CorridorConfig {
        buffer_px: DEFAULT_CORRIDOR_BUFFER_PX,
        slop_px: DEFAULT_CORRIDOR_SLOP_PX,
        pen_slop_px: DEFAULT_CORRIDOR_PEN_SLOP_PX,
        dwell_ms: nativeview_abi::DurationMs(dwell_ms),
        require_intent: true,
    }
}
