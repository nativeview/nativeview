//! Pure deterministic timing, warm-group skip, and hover-grace bridge state machine for
//! [`super::tooltip::Tooltip`].

use std::cell::Cell;

#[cfg(feature = "overlays")]
use nativeview_primitives::hover_corridor::{
    CorridorConfig, CorridorDecision, HoverCorridor, PointerSample,
};
#[cfg(feature = "overlays")]
use nativeview_primitives::positioning::Rect;

/// Default hover open delay before showing a cold tooltip (W3C / desktop standard).
pub const DEFAULT_OPEN_DELAY_MS: u32 = 350;
/// Window after the most recent tooltip close during which a sibling tooltip opens with 0ms delay.
pub const WARM_GROUP_WINDOW_MS: u32 = 400;
/// Hover-grace window allowing the pointer to travel from trigger into tooltip content (WCAG 1.4.13).
pub const HOVER_GRACE_MS: u32 = 100;

thread_local! {
    /// Timestamp (ms) when any tooltip in this thread last closed, enabling 0ms warm-group hover.
    static LAST_TOOLTIP_CLOSE_MS: Cell<Option<f64>> = const { Cell::new(None) };
}

#[inline]
pub(crate) fn last_tooltip_close_ms() -> Option<f64> {
    LAST_TOOLTIP_CLOSE_MS.with(Cell::get)
}

#[inline]
pub(crate) fn record_tooltip_close_ms(now_ms: f64) {
    LAST_TOOLTIP_CLOSE_MS.with(|c| c.set(Some(now_ms)));
}

#[cfg(test)]
pub(crate) fn reset_tooltip_warm_group_for_test() {
    LAST_TOOLTIP_CLOSE_MS.with(|c| c.set(None));
}

/// Tracks active pointer/keyboard reasons for showing a [`super::tooltip::Tooltip`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TooltipTriggerState {
    /// `true` while the pointer is inside the trigger bounds.
    pub pointer_over_trigger: bool,
    /// `true` while the pointer is inside the tooltip bubble bounds.
    pub pointer_over_bubble: bool,
    /// `true` while keyboard focus rests on the trigger control.
    pub keyboard_focus: bool,
}

impl TooltipTriggerState {
    /// Returns `true` when the pointer is over either the trigger or the tooltip bubble.
    #[inline]
    pub const fn pointer_over_any(self) -> bool {
        self.pointer_over_trigger || self.pointer_over_bubble
    }

    /// Returns `true` when any hover or keyboard-focus condition is active.
    #[inline]
    pub const fn any_active(self) -> bool {
        self.pointer_over_any() || self.keyboard_focus
    }
}

/// Host timer/visibility instruction returned by [`TooltipDelayState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooltipDelayAction {
    /// Open immediately and cancel any pending timers.
    OpenNow,
    /// Schedule an open timer after `ms` milliseconds.
    ScheduleOpen(u32),
    /// Schedule a hover-grace close timer after `ms` milliseconds.
    ScheduleClose(u32),
    /// Close immediately and cancel any pending timers.
    CloseNow,
    /// Keep current visibility and cancel any pending timers.
    CancelTimers,
}

/// Pure deterministic tooltip visibility and delay state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TooltipDelayState {
    /// Whether the tooltip bubble is currently visible.
    pub is_open: bool,
    /// Cold-hover open delay in milliseconds.
    pub open_delay_ms: u32,
    /// Warm-group skip window after another tooltip closes, in milliseconds.
    pub warm_window_ms: u32,
    /// Grace period for moving the pointer from trigger to bubble, in milliseconds.
    pub hover_grace_ms: u32,
    /// Current pointer and keyboard trigger state.
    pub trigger: TooltipTriggerState,
    /// Optional safe-polygon hover corridor bridging pointer travel from trigger to bubble/card.
    #[cfg(feature = "overlays")]
    pub corridor: HoverCorridor,
}

impl TooltipDelayState {
    /// Creates a closed delay state with the given `open_delay_ms` and `hover_grace_ms`.
    #[inline]
    pub const fn new(open_delay_ms: u32, hover_grace_ms: u32) -> Self {
        Self {
            is_open: false,
            open_delay_ms,
            warm_window_ms: WARM_GROUP_WINDOW_MS,
            hover_grace_ms,
            trigger: TooltipTriggerState {
                pointer_over_trigger: false,
                pointer_over_bubble: false,
                keyboard_focus: false,
            },
            #[cfg(feature = "overlays")]
            corridor: HoverCorridor::new(CorridorConfig {
                buffer_px: 2.0,
                slop_px: 2.0,
                pen_slop_px: 4.0,
                dwell_ms: hover_grace_ms,
                require_intent: true,
            }),
        }
    }

    #[inline]
    fn is_warm(&self, now_ms: f64, last_close_ms: Option<f64>) -> bool {
        let Some(prev) = last_close_ms else {
            return false;
        };
        let elapsed = now_ms - prev;
        elapsed.is_finite() && elapsed >= 0.0 && elapsed <= f64::from(self.warm_window_ms)
    }

    /// Pointer entered the trigger element.
    pub fn on_trigger_enter(&mut self, now_ms: f64, last_close_ms: Option<f64>) -> TooltipDelayAction {
        self.trigger.pointer_over_trigger = true;
        #[cfg(feature = "overlays")]
        self.corridor.reset();
        if self.is_open {
            return TooltipDelayAction::CancelTimers;
        }
        if self.open_delay_ms == 0 || self.is_warm(now_ms, last_close_ms) {
            self.is_open = true;
            TooltipDelayAction::OpenNow
        } else {
            TooltipDelayAction::ScheduleOpen(self.open_delay_ms)
        }
    }

    /// Pointer left the trigger element.
    pub fn on_trigger_leave(&mut self) -> TooltipDelayAction {
        self.trigger.pointer_over_trigger = false;
        self.reconcile_pointer_leave()
    }

    /// Pointer left the trigger element with live coordinates and optional trigger/bubble rects,
    /// arming the safe-polygon hover corridor so diagonal travel stays open while moving away
    /// closes promptly.
    #[cfg(feature = "overlays")]
    pub fn on_trigger_leave_at(
        &mut self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        bubble_rect: Option<Rect>,
    ) -> TooltipDelayAction {
        self.trigger.pointer_over_trigger = false;
        if self.trigger.any_active() {
            self.corridor.reset();
            return TooltipDelayAction::CancelTimers;
        }
        if self.is_open {
            let mut cfg = self.corridor.config();
            cfg.dwell_ms = self.hover_grace_ms;
            self.corridor = HoverCorridor::new(cfg);
            let _ = self.corridor.arm(sample, trigger_rect, bubble_rect);
            if self.hover_grace_ms > 0 {
                TooltipDelayAction::ScheduleClose(self.hover_grace_ms)
            } else {
                self.corridor.reset();
                self.is_open = false;
                TooltipDelayAction::CloseNow
            }
        } else {
            TooltipDelayAction::CancelTimers
        }
    }

    /// Evaluates a pointer movement sample while the safe-polygon corridor is active.
    #[cfg(feature = "overlays")]
    pub fn on_pointer_move(
        &mut self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        bubble_rect: Option<Rect>,
    ) -> Option<TooltipDelayAction> {
        if !self.is_open || !self.corridor.is_active() {
            return None;
        }
        match self
            .corridor
            .on_pointer_move(sample, trigger_rect, bubble_rect, &[])
        {
            CorridorDecision::Hold {
                dwell_ms,
                reset_dwell: true,
            } => Some(TooltipDelayAction::ScheduleClose(dwell_ms)),
            CorridorDecision::Hold {
                reset_dwell: false,
                ..
            }
            | CorridorDecision::Inactive => None,
            CorridorDecision::InsideTarget => Some(TooltipDelayAction::CancelTimers),
            CorridorDecision::CommitNow => {
                self.is_open = false;
                Some(TooltipDelayAction::CloseNow)
            }
        }
    }

    /// Pointer entered the tooltip bubble (WCAG 1.4.13 hoverable content bridge).
    pub fn on_bubble_enter(&mut self) -> TooltipDelayAction {
        self.trigger.pointer_over_bubble = true;
        #[cfg(feature = "overlays")]
        self.corridor.reset();
        TooltipDelayAction::CancelTimers
    }

    /// Pointer left the tooltip bubble.
    pub fn on_bubble_leave(&mut self) -> TooltipDelayAction {
        self.trigger.pointer_over_bubble = false;
        self.reconcile_pointer_leave()
    }

    fn reconcile_pointer_leave(&mut self) -> TooltipDelayAction {
        if self.trigger.any_active() {
            return TooltipDelayAction::CancelTimers;
        }
        if self.is_open {
            if self.hover_grace_ms > 0 {
                TooltipDelayAction::ScheduleClose(self.hover_grace_ms)
            } else {
                self.is_open = false;
                TooltipDelayAction::CloseNow
            }
        } else {
            TooltipDelayAction::CancelTimers
        }
    }

    /// Keyboard focus entered the real trigger control (opens immediately with 0ms delay).
    pub fn on_focus(&mut self) -> TooltipDelayAction {
        self.trigger.keyboard_focus = true;
        self.is_open = true;
        TooltipDelayAction::OpenNow
    }

    /// Keyboard focus left the real trigger control.
    pub fn on_blur(&mut self) -> TooltipDelayAction {
        self.trigger.keyboard_focus = false;
        if self.trigger.pointer_over_any() {
            return TooltipDelayAction::CancelTimers;
        }
        if self.is_open {
            self.is_open = false;
            TooltipDelayAction::CloseNow
        } else {
            TooltipDelayAction::CancelTimers
        }
    }

    /// `Escape` dismissed the tooltip without moving focus.
    pub fn on_escape(&mut self) -> TooltipDelayAction {
        self.trigger = TooltipTriggerState::default();
        #[cfg(feature = "overlays")]
        self.corridor.reset();
        self.is_open = false;
        TooltipDelayAction::CloseNow
    }

    /// Scheduled open delay elapsed.
    pub fn on_open_timer(&mut self) -> TooltipDelayAction {
        if self.trigger.pointer_over_trigger {
            self.is_open = true;
            TooltipDelayAction::OpenNow
        } else {
            TooltipDelayAction::CancelTimers
        }
    }

    /// Scheduled hover-grace close timer elapsed.
    pub fn on_close_timer(&mut self) -> TooltipDelayAction {
        if self.trigger.any_active() {
            TooltipDelayAction::CancelTimers
        } else {
            self.is_open = false;
            TooltipDelayAction::CloseNow
        }
    }
}

/// Shared reactive delay-action executor for [`super::tooltip::Tooltip`] and
/// [`crate::components::overlays::hover_card::HoverCard`].
#[cfg(feature = "overlays")]
pub(crate) fn make_delay_action_callback(
    pending: nativeview_reactive::StoredValue<Option<nativeview_reactive::Task>>,
    delay_state: nativeview_reactive::StoredValue<TooltipDelayState>,
    set_open: nativeview_reactive::Callback<bool>,
) -> nativeview_reactive::Callback<TooltipDelayAction> {
    nativeview_reactive::Callback::new(move |action: TooltipDelayAction| {
        if let Some(task) = pending.with_mut(|slot| slot.take()) {
            task.cancel();
        }
        let (delay_ms, opening) = match action {
            TooltipDelayAction::OpenNow => {
                let _ = set_open.try_call(true);
                return;
            }
            TooltipDelayAction::CloseNow => {
                let _ = set_open.try_call(false);
                return;
            }
            TooltipDelayAction::CancelTimers => return,
            TooltipDelayAction::ScheduleOpen(ms) => (ms, true),
            TooltipDelayAction::ScheduleClose(ms) => (ms, false),
        };
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            let _ = pending.try_write(|slot| {
                slot.take();
            });
            let fired = delay_state.try_write(|st| {
                if opening {
                    st.on_open_timer()
                } else {
                    st.on_close_timer()
                }
            });
            match fired {
                Ok(TooltipDelayAction::OpenNow) => {
                    let _ = set_open.try_call(true);
                }
                Ok(TooltipDelayAction::CloseNow) => {
                    let _ = set_open.try_call(false);
                }
                _ => {}
            }
        });
        pending.with_mut(|slot| *slot = task);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_state_enforces_cold_delay_warm_group_skip_and_hover_grace_bridge() {
        reset_tooltip_warm_group_for_test();
        let mut s = TooltipDelayState::new(DEFAULT_OPEN_DELAY_MS, HOVER_GRACE_MS);

        // Cold hover schedules 350ms open delay; leaving before it fires cancels cleanly.
        assert_eq!(
            s.on_trigger_enter(1000.0, None),
            TooltipDelayAction::ScheduleOpen(350)
        );
        assert!(!s.is_open);
        assert_eq!(s.on_trigger_leave(), TooltipDelayAction::CancelTimers);
        assert_eq!(s.on_open_timer(), TooltipDelayAction::CancelTimers);
        assert!(!s.is_open);

        // Cold hover firing open timer opens tooltip.
        assert_eq!(
            s.on_trigger_enter(1500.0, None),
            TooltipDelayAction::ScheduleOpen(350)
        );
        assert_eq!(s.on_open_timer(), TooltipDelayAction::OpenNow);
        assert!(s.is_open);

        // Moving pointer from trigger into bubble cancels 100ms hover-grace close.
        assert_eq!(s.on_trigger_leave(), TooltipDelayAction::ScheduleClose(100));
        assert!(s.is_open);
        assert_eq!(s.on_bubble_enter(), TooltipDelayAction::CancelTimers);
        assert_eq!(s.on_close_timer(), TooltipDelayAction::CancelTimers);
        assert!(s.is_open);

        // Leaving bubble schedules 100ms close, which closes on expiry.
        assert_eq!(s.on_bubble_leave(), TooltipDelayAction::ScheduleClose(100));
        assert_eq!(s.on_close_timer(), TooltipDelayAction::CloseNow);
        assert!(!s.is_open);

        // Warm-group sibling within 400ms opens with 0ms delay!
        let mut sibling = TooltipDelayState::new(DEFAULT_OPEN_DELAY_MS, HOVER_GRACE_MS);
        assert_eq!(
            sibling.on_trigger_enter(2200.0, Some(2000.0)),
            TooltipDelayAction::OpenNow
        );
        assert!(sibling.is_open);

        // After 400ms window expires, cold delay resumes.
        let mut cold = TooltipDelayState::new(DEFAULT_OPEN_DELAY_MS, HOVER_GRACE_MS);
        assert_eq!(
            cold.on_trigger_enter(2500.0, Some(2000.0)),
            TooltipDelayAction::ScheduleOpen(350)
        );
        assert!(!cold.is_open);

        // Keyboard focus opens immediately with 0 delay and ignores pointer leave.
        assert_eq!(cold.on_focus(), TooltipDelayAction::OpenNow);
        assert_eq!(cold.on_trigger_leave(), TooltipDelayAction::CancelTimers);
        assert!(cold.is_open);
        assert_eq!(cold.on_escape(), TooltipDelayAction::CloseNow);
        assert!(!cold.is_open);
    }

    #[cfg(feature = "overlays")]
    #[test]
    fn corridor_holds_diagonal_travel_and_closes_immediately_when_moving_away() {
        use nativeview_primitives::hover_corridor::PointerSample;
        use nativeview_primitives::positioning::Rect;

        let trigger = Rect::new(180.0, 30.0, 80.0, 28.0);
        let card = Rect::new(100.0, 72.0, 280.0, 160.0);
        let mut s = TooltipDelayState::new(0, 160);
        assert_eq!(s.on_trigger_enter(1000.0, None), TooltipDelayAction::OpenNow);

        // Leave bottom edge of trigger heading diagonally toward left side of wide card.
        assert_eq!(
            s.on_trigger_leave_at(PointerSample::mouse(210.0, 58.0, 0), Some(trigger), Some(card)),
            TooltipDelayAction::ScheduleClose(160)
        );
        // Moving diagonally across the gap toward card resets grace timer and stays open.
        assert_eq!(
            s.on_pointer_move(
                PointerSample::mouse(165.0, 66.0, 16_000),
                Some(trigger),
                Some(card),
            ),
            Some(TooltipDelayAction::ScheduleClose(160))
        );
        assert!(s.is_open);

        // Entering the card cancels timers and stays open.
        assert_eq!(
            s.on_pointer_move(
                PointerSample::mouse(155.0, 85.0, 32_000),
                Some(trigger),
                Some(card),
            ),
            Some(TooltipDelayAction::CancelTimers)
        );
        assert!(s.is_open);

        // Re-arm and move UP (away from card below): closes immediately (0ms), no 160ms lag.
        assert_eq!(
            s.on_trigger_leave_at(PointerSample::mouse(210.0, 30.0, 50_000), Some(trigger), Some(card)),
            TooltipDelayAction::ScheduleClose(160)
        );
        assert_eq!(
            s.on_pointer_move(
                PointerSample::mouse(210.0, 15.0, 66_000),
                Some(trigger),
                Some(card),
            ),
            Some(TooltipDelayAction::CloseNow)
        );
        assert!(!s.is_open);
    }
}
